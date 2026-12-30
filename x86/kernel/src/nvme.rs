//! Driver NVMe minimo: coda admin, IDENTIFY, una coppia di code I/O, lettura, scrittura e
//! flush in polling (senza interrupt). Codifica dei comandi, anelli SQ/CQ, PRP e motore delle
//! richieste vengono dagli atomi di `haiku_blk`; qui restano registri, memoria e attese.
//!
//! Provato solo in QEMU (`-device nvme`). Hardware reale: **da verificare**.

use alloc::boxed::Box;

use haiku_blk::dma::{prp, PRP_PER_PAGE};
use haiku_blk::nvme::{self, Cqe, Sqe};
use haiku_blk::pump::{self, Done, Engine, Req};
use haiku_blk::recover::{guarded, Recover};
use haiku_blk::ring::{doorbell, Cq, Sq};
use haiku_blk::{Block, Error, Info, Kind, Tuning};

use crate::blkdev::{self, Mem, mem_r32, mem_w32, wait_until, Dma, Mmio, Watch};
use crate::pci;

/// Voci della coda admin e (al massimo) delle code I/O.
const ADMIN_Q: u16 = 32;
const IO_Q: u16 = 64;
/// Richieste in volo al massimo: una pagina di lista PRP per ognuna.
const MAX_TAGS: u8 = 32;
/// CID delle richieste I/O = tag + IO_CID; i comandi admin usano 0..ADMIN_Q. Mai uguali: i controller
/// Apple col T2 si spengono se admin e I/O usano lo stesso CID (quirk "shared tags" di Linux).
const IO_CID: u16 = ADMIN_Q;

/// Una coppia SQ/CQ in memoria: anelli logici dal crate, memoria e doorbell qui.
struct Pair {
    qid: u16,
    sq: Sq,
    cq: Cq,
    sq_mem: Dma,
    cq_mem: Dma,
    /// Voce della SQ = 1 << shift byte: 64 standard, 128 sulle code I/O Apple T2.
    shift: u32,
}

impl Pair {
    fn new(mem: &Mem, qid: u16, size: u16, shift: u32) -> Option<Pair> {
        let order = ((size as usize) << shift).div_ceil(4096).next_power_of_two().trailing_zeros() as usize;
        Some(Pair { qid, sq: Sq::new(size), cq: Cq::new(size), sq_mem: mem.alloc(order)?, cq_mem: mem.alloc(0)?, shift })
    }

    /// Code vuote come appena create. Solo a controller spento.
    fn reset(&mut self) {
        self.sq = Sq::new(self.sq.size());
        self.cq = Cq::new(self.cq.size());
        self.sq_mem.bytes().fill(0);
        self.cq_mem.bytes().fill(0);
    }

    fn push(&mut self, regs: Mmio, dstrd: u8, c: &Sqe) -> Result<(), Error> {
        let i = self.sq.push().ok_or(Error::Full)? as u64;
        let at = self.sq_mem.phys + (i << self.shift);
        for (k, w) in c.iter().enumerate() {
            mem_w32(at + 4 * k as u64, *w);
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        regs.w32(doorbell(dstrd, self.qid, false), self.sq.tail() as u32);
        Ok(())
    }

    /// Legge i completamenti nuovi; chiama `f` per ognuno e aggiorna il doorbell della CQ.
    fn drain(&mut self, regs: Mmio, dstrd: u8, mut f: impl FnMut(Cqe)) -> u32 {
        let mut n = 0;
        // Al massimo un giro di coda: un controller rotto o ostile che scrive senza sosta non ci tiene qui.
        while n < self.cq.size() as u32 {
            let at = self.cq_mem.phys + self.cq.head() as u64 * 16;
            let dw3 = mem_r32(at + 12);
            let c = nvme::cqe(mem_r32(at + 8), dw3);
            if !self.cq.is_new(c.phase) {
                break;
            }
            self.sq.set_head(c.sq_head);
            self.cq.advance();
            f(c);
            n += 1;
        }
        if n > 0 {
            regs.w32(doorbell(dstrd, self.qid, true), self.cq.head() as u32);
        }
        n
    }
}

pub struct Nvme {
    regs: Mmio,
    dstrd: u8,
    nsid: u32,
    vwc: bool,
    info: Info,
    tuning: Tuning,
    admin: Pair,
    io: Pair,
    /// Una pagina di lista PRP per tag.
    prp_lists: Dma,
    cid: u16,
    pci: pci::Dev,
    /// Comando e BAR0: S3 li cancella.
    cfg: pci::Kept,
    /// `blkdev::sleeps()` visto all'ultimo avvio del controller.
    slept: u32,
    /// Attesa massima per accendere o spegnere il controller (CAP.TO), µs.
    to: u64,
    /// Attesa dopo lo spegnimento, per i controller che non sopportano domande subito.
    settle_ms: u32,
    /// Richieste inviate e non ancora completate.
    flying: u32,
    offline: bool,
    mem: Mem,
}

/// Attesa massima per accendere un controller esterno: il valore dichiarato arriva a 127 s, e
/// intanto la scrivania è ferma. **Da verificare** con SSD veri lenti ad accendersi.
const HOT_TO_US: u64 = 5_000_000;

impl Nvme {
    /// Vivo: registri leggibili (non tutti 1, cioè tolto dal bus) e nessun guasto fatale.
    fn alive(regs: Mmio) -> bool {
        let v = regs.r32(nvme::REG_CSTS);
        v != u32::MAX && !nvme::csts(v).fatal
    }

    /// Spegne il controller: con RDY = 0 non tocca più la memoria e le richieste in volo sono perse.
    fn disable(&mut self) -> Result<(), Error> {
        let regs = self.regs;
        if regs.r32(nvme::REG_CSTS) == u32::MAX {
            return Err(Error::Controller);
        }
        regs.w32(nvme::REG_CC, regs.r32(nvme::REG_CC) & !1);
        if self.settle_ms > 0 {
            wait_until(self.settle_ms as u64 * 1000, || false);
        }
        if !wait_until(self.to, || !nvme::csts(regs.r32(nvme::REG_CSTS)).ready) {
            return Err(Error::Timeout);
        }
        self.flying = 0;
        Ok(())
    }

    /// Da spento ad acceso, con code admin e I/O vuote.
    fn enable(&mut self) -> Result<(), Error> {
        self.disable()?;
        self.admin.reset();
        self.io.reset();
        let regs = self.regs;
        let aq = self.admin.sq.size();
        regs.w32(nvme::REG_AQA, nvme::aqa(aq, aq));
        regs.w64(nvme::REG_ASQ, self.admin.sq_mem.phys);
        regs.w64(nvme::REG_ACQ, self.admin.cq_mem.phys);
        regs.w32(nvme::REG_CC, nvme::CC_ENABLE);
        if !wait_until(self.to, || nvme::csts(regs.r32(nvme::REG_CSTS)).ready) {
            return Err(Error::Timeout);
        }
        if Nvme::alive(regs) { Ok(()) } else { Err(Error::Controller) }
    }

    fn create_io(&mut self) -> Result<(), Error> {
        let qs = self.io.sq.size();
        self.admin(nvme::create_cq(0, 1, qs, self.io.cq_mem.phys))?;
        self.admin(nvme::create_sq(0, 1, qs, 1, self.io.sq_mem.phys))
    }

    /// Comando admin sincrono.
    fn admin(&mut self, mut c: Sqe) -> Result<(), Error> {
        self.cid = (self.cid + 1) % ADMIN_Q;
        c[0] = c[0] & 0xFFFF | (self.cid as u32) << 16;
        let (regs, dstrd, cid) = (self.regs, self.dstrd, self.cid);
        self.admin.push(regs, dstrd, &c)?;
        let mut res = None;
        let admin = &mut self.admin;
        let ok = wait_until(blkdev::IO_TIMEOUT_US, || {
            admin.drain(regs, dstrd, |e| {
                if e.cid == cid {
                    res = Some(e.result());
                }
            });
            res.is_some()
        });
        if !ok {
            return Err(Error::Timeout);
        }
        res.unwrap_or(Err(Error::Timeout))
    }

    fn init(regs: Mmio, pci: pci::Dev) -> Result<Nvme, Error> {
        Nvme::init_in(regs, pci, Mem::System, u64::MAX)
    }

    /// Controller collegato a caldo: memoria DMA solo da `mem`, valori dichiarati non creduti.
    /// `len`: byte della BAR 0.
    pub fn hot(regs: Mmio, len: u64, pci: pci::Dev, mem: Mem) -> Result<Nvme, Error> {
        Nvme::init_in(regs, pci, mem, len)
    }

    fn init_in(regs: Mmio, pci: pci::Dev, mem: Mem, len: u64) -> Result<Nvme, Error> {
        // I dischi dei Mac sono **da verificare** su un Mac.
        let id = pci::read(pci.bus, pci.dev, pci.func, 0);
        let odd = nvme::quirks(id as u16, (id >> 16) as u16);
        let cap = nvme::cap(regs.r64(nvme::REG_CAP));
        if !cap.nvm || cap.mps_min != 0 {
            return Err(Error::Controller);
        }
        // Il passo dei doorbell lo dichiara il disco: fuori dalla BAR scriveremmo su un altro dispositivo.
        if doorbell(cap.dstrd, 1, true) as u64 + 4 > len || cap.mqes < 2 && odd.queue.is_none() {
            return Err(Error::Controller);
        }
        let mut to = (cap.timeout_ms as u64 * 1000).max(500_000);
        if mem.external() {
            to = to.min(HOT_TO_US);
        }
        let declared = if cap.mqes < 2 { 64 } else { cap.mqes.min(4096) as u16 };
        let aq = ADMIN_Q.min(declared);
        let admin = Pair::new(&mem, 0, aq, 6).ok_or(Error::Controller)?;
        let qs = IO_Q.min(declared).min(odd.queue.unwrap_or(IO_Q));
        let io = Pair::new(&mem, 1, qs, if odd.wide { 7 } else { 6 }).ok_or(Error::Controller)?;
        let prp_lists = mem.alloc(5).ok_or(Error::Controller)?;
        // Prima di `d`: se l'avvio fallisce, `d` si ferma (Drop) prima che questa pagina si liberi.
        let mut page = mem.alloc(0).ok_or(Error::Controller)?;
        let empty = haiku_blk::Text::empty();
        let mut d = Nvme {
            regs,
            dstrd: cap.dstrd,
            nsid: 1,
            vwc: false,
            info: Info { kind: Kind::Nvme, sectors: 0, sector_size: 512, max_depth: 1, max_req: 4096, model: empty, serial: haiku_blk::Text::empty(), rotational: Some(false), trim: false, trim_zeroes: false },
            tuning: Tuning::BASE,
            admin,
            io,
            prp_lists,
            cid: 0,
            pci,
            cfg: pci::save(pci),
            slept: blkdev::sleeps(),
            to,
            settle_ms: odd.settle_ms,
            flying: 0,
            offline: false,
            mem,
        };
        d.enable()?;
        let pb = page.phys;
        d.admin(nvme::identify(0, 1, 0, pb))?;
        let ctrl = nvme::ctrl((&*page.bytes()).try_into().map_err(|_| Error::Controller)?);
        page.bytes().fill(0);
        if !odd.no_list && d.admin(nvme::identify(0, 2, 0, pb)).is_ok() {
            let n = nvme::first_ns((&*page.bytes()).try_into().map_err(|_| Error::Controller)?);
            if n != 0 {
                d.nsid = n;
            }
        }
        page.bytes().fill(0);
        d.admin(nvme::identify(0, 0, d.nsid, pb))?;
        let ns = nvme::ns((&*page.bytes()).try_into().map_err(|_| Error::Controller)?);
        if ns.block_size == 0 || ns.meta != 0 || ns.blocks == 0 {
            return Err(Error::Controller);
        }
        d.create_io()?;
        let prp_max = (PRP_PER_PAGE as u64 + 1) * 4096;
        let max_req = nvme::max_transfer(ctrl.mdts, cap.mps_min).min(prp_max).min(65536 * ns.block_size as u64);
        d.vwc = ctrl.volatile_cache;
        d.info = Info {
            kind: Kind::Nvme,
            sectors: ns.blocks,
            sector_size: ns.block_size,
            max_depth: MAX_TAGS.min((qs - 1) as u8),
            max_req: max_req as u32,
            model: ctrl.model,
            serial: ctrl.serial,
            rotational: Some(false),
            trim: ctrl.dsm,
            trim_zeroes: ctrl.dsm && ns.dealloc_zeroes,
        };
        d.tuning = d.info.clamp(Tuning::USUAL);
        Ok(d)
    }

    fn transfer(&mut self, write: bool, lba: u64, ptr: *const u8, len: usize) -> Result<(), Error> {
        let n = self.info.check(lba, len)?;
        let base = blkdev::phys_of(ptr, len, 4)?;
        let ss = self.info.sector_size;
        guarded(self, |d| {
            let t = d.tuning; // dopo un azzeramento è quella prudente
            let mut e = Io { d, base, watch: Watch::new() };
            pump::run(&mut e, write, lba, n, ss, t, u32::MAX).map(|_| ())
        })
    }

    fn transfer_many(&mut self, write: bool, n: usize, buf: &[u8]) -> Result<(), Error> {
        let len = haiku_blk::batch::check(&self.info, buf, n)?;
        let base = blkdev::phys_of(buf.as_ptr(), len, 4)?;
        let ss = self.info.sector_size;
        guarded(self, |d| {
            let t = d.tuning; // dopo un azzeramento è quella prudente
            let mut e = Io { d, base, watch: Watch::new() };
            pump::run_many(&mut e, write, (0..n).filter_map(|i| haiku_blk::batch::seg(buf, n, i)), ss, t, u32::MAX).map(|_| ())
        })
    }
}

impl Recover for Nvme {
    fn offline(&self) -> bool {
        self.offline
    }
    fn in_flight(&self) -> bool {
        self.flying > 0
    }
    fn stale(&self) -> bool {
        self.slept != blkdev::sleeps()
    }
    fn reset(&mut self) -> bool {
        if self.stale() {
            pci::restore(self.pci, self.cfg);
            self.slept = blkdev::sleeps();
        } else {
            blkdev::warn("nvme: il disco non risponde, azzero il controller");
            self.tuning = self.info.clamp(Tuning::BASE);
        }
        self.enable().and_then(|_| self.create_io()).is_ok()
    }
    fn shut(&mut self) {
        if self.disable().is_err() {
            blkdev::no_dma(&self.pci);
        }
        self.offline = true;
        forget(self.regs);
        blkdev::warn("nvme: disco fuori servizio");
    }
}

/// Prima di liberare code e pagine il controller deve essere fermo.
impl Drop for Nvme {
    fn drop(&mut self) {
        forget(self.regs);
        if self.disable().is_err() {
            blkdev::no_dma(&self.pci);
        }
    }
}

/// Controller in servizio, per avvisarli prima di togliere corrente. Solo dal core di avvio.
static mut LIVE: [Option<Mmio>; 4] = [None; 4];

fn live() -> &'static mut [Option<Mmio>; 4] {
    // SAFETY: usata solo dal core di avvio, fuori dagli interrupt (avvio, sospensione, guasti).
    unsafe { &mut *core::ptr::addr_of_mut!(LIVE) }
}

fn forget(regs: Mmio) {
    for l in live().iter_mut().filter(|l| l.is_some_and(|r| r.0 == regs.0)) {
        *l = None;
    }
}

/// Spegnimento normale di ogni controller: tutti insieme, poi si aspetta (al massimo 5 s in tutto).
pub fn sleep() {
    for r in live().iter().flatten() {
        r.w32(nvme::REG_CC, nvme::cc_shutdown(r.r32(nvme::REG_CC)));
    }
    let done = || live().iter().flatten().all(|r| nvme::shutdown_done(r.r32(nvme::REG_CSTS)));
    if !wait_until(blkdev::IO_TIMEOUT_US, done) {
        blkdev::warn("nvme: spegnimento non confermato dal disco");
    }
}

/// Motore per un trasferimento: buffer fisico `base`, tag = CID.
struct Io<'a> {
    d: &'a mut Nvme,
    base: u64,
    watch: Watch,
}

impl Engine for Io<'_> {
    fn submit(&mut self, r: Req) -> Result<(), Error> {
        let d = &mut *self.d;
        let lp = d.prp_lists.phys + r.tag as u64 * 4096;
        let list = unsafe { core::slice::from_raw_parts_mut(lp as *mut u64, PRP_PER_PAGE) };
        let bytes = r.count as usize * d.info.sector_size as usize;
        let p = prp(self.base + r.offset as u64, bytes, list, lp)?;
        let c = nvme::rw(r.write, r.tag as u16 + IO_CID, d.nsid, r.lba, r.count, p.prp1, p.prp2);
        d.io.push(d.regs, d.dstrd, &c)?;
        d.flying += 1;
        self.watch.progress();
        Ok(())
    }

    fn poll(&mut self) -> Result<Done, Error> {
        let d = &mut *self.d;
        let mut done = Done::default();
        let n = d.io.drain(d.regs, d.dstrd, |c| {
            done.mask |= 1u64 << (c.cid.wrapping_sub(IO_CID) & 63);
            if let Err(e) = c.result() {
                done.error.get_or_insert(e);
            }
        });
        d.flying = d.flying.saturating_sub(n);
        if n > 0 {
            self.watch.progress();
        } else {
            let regs = d.regs;
            self.watch.idle(|| Nvme::alive(regs))?;
        }
        Ok(done)
    }
}

impl Block for Nvme {
    fn info(&self) -> &Info {
        &self.info
    }
    fn tuning(&self) -> Tuning {
        self.tuning
    }
    fn set_tuning(&mut self, t: Tuning) {
        self.tuning = self.info.clamp(t);
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        self.transfer(false, lba, buf.as_ptr(), buf.len())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        self.transfer(true, lba, buf.as_ptr(), buf.len())
    }
    fn read_many(&mut self, n: usize, buf: &mut [u8]) -> Result<(), Error> {
        self.transfer_many(false, n, buf)
    }
    fn write_many(&mut self, n: usize, buf: &[u8]) -> Result<(), Error> {
        self.transfer_many(true, n, buf)
    }
    fn flush(&mut self) -> Result<(), Error> {
        if !self.vwc {
            return Ok(());
        }
        self.io_sync(nvme::flush(0, self.nsid))
    }

    /// Dataset Management con Deallocate, 256 intervalli per comando. Senza ONCS bit 2 non invia nulla.
    fn discard(&mut self, lba: u64, sectors: u64) -> Result<(), Error> {
        let bytes = usize::try_from(sectors.saturating_mul(self.info.sector_size as u64)).map_err(|_| Error::OutOfRange)?;
        self.info.check(lba, bytes)?;
        if !self.info.trim || sectors == 0 {
            return Ok(());
        }
        let page = self.mem.alloc(0).ok_or(Error::Controller)?;
        let ranges = unsafe { core::slice::from_raw_parts_mut(page.phys as *mut [u32; 4], nvme::DSM_MAX_RANGES) };
        let (mut at, mut left) = (lba, sectors);
        while left > 0 {
            ranges.fill([0; 4]);
            let (n, done) = nvme::dsm_ranges(at, left, ranges);
            self.io_sync(nvme::dsm(0, self.nsid, n, page.phys))?;
            at += done;
            left -= done;
        }
        Ok(())
    }

    /// Salute dal log SMART (Get Log Page 02h, tutto il controller). Solo lettura.
    fn health(&mut self) -> Result<Option<haiku_blk::health::Health>, Error> {
        let mut page = self.mem.alloc(0).ok_or(Error::Controller)?;
        let at = page.phys;
        guarded(self, |d| d.admin(nvme::get_log(0, nvme::LOG_SMART, nvme::NSID_ALL, 512, at)))?;
        let log: &[u8; 512] = page.bytes()[..512].try_into().map_err(|_| Error::Controller)?;
        Ok(Some(haiku_blk::health::nvme_log(log)))
    }
}

impl Nvme {
    /// Un comando sulla coda I/O, sincrono (nessun trasferimento in volo in quel momento).
    fn io_sync(&mut self, mut c: Sqe) -> Result<(), Error> {
        c[0] = c[0] & 0xFFFF | (IO_CID as u32) << 16;
        guarded(self, |d| d.io_once(&c))
    }

    fn io_once(&mut self, c: &Sqe) -> Result<(), Error> {
        let (regs, dstrd) = (self.regs, self.dstrd);
        self.io.push(regs, dstrd, c)?;
        self.flying = 1;
        let mut res = None;
        let io = &mut self.io;
        if !wait_until(blkdev::IO_TIMEOUT_US, || {
            io.drain(regs, dstrd, |c| res = Some(c.result()));
            res.is_some()
        }) {
            return Err(Error::Timeout);
        }
        self.flying = 0;
        res.unwrap_or(Err(Error::Timeout))
    }
}

/// Cerca i controller NVMe (`haiku_blk::nvme::is`) sul bus 0, li avvia e
/// registra il namespace di ognuno. Torna il numero di dischi NVMe pronti.
pub fn probe() -> u32 {
    let mut devs = [None; 4];
    let mut n = 0;
    pci::scan(|d| {
        let device = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
        if n < devs.len() && nvme::is(d.vendor, device, [d.class, d.sub, d.prog_if]) {
            devs[n] = Some(d);
            n += 1;
        }
    });
    let mut ready = 0;
    for d in devs.iter().flatten() {
        let lo = pci::read(d.bus, d.dev, d.func, 0x10);
        let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, 0x14) } else { 0 };
        let Some(bar) = blkdev::window((hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64, 0x2000) else {
            blkdev::fail("nvme: BAR0 fuori dalla mappa del kernel", Error::Controller);
            continue;
        };
        // Memoria e bus master; interrupt INTx spenti (si lavora in polling).
        let cmd = pci::read(d.bus, d.dev, d.func, 0x04);
        pci::write(d.bus, d.dev, d.func, 0x04, cmd & 0xFFFF | 0b110 | 1 << 10);
        match Nvme::init(Mmio(bar), *d) {
            Ok(nv) => {
                if let Some(l) = live().iter_mut().find(|l| l.is_none()) {
                    *l = Some(nv.regs);
                }
                blkdev::register(Box::new(nv));
                ready += 1;
            }
            Err(e) => blkdev::fail("nvme: avvio del controller", e),
        }
    }
    ready
}
