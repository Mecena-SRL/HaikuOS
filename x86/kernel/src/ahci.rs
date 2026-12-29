//! Controller SATA AHCI: rileva le porte con un disco, le avvia e registra ogni disco dietro
//! l'interfaccia comune. Con NCQ tiene più comandi in volo (uno per slot); senza NCQ uno alla
//! volta con READ/WRITE DMA EXT. Polling, senza interrupt.
//!
//! FIS, intestazioni, PRDT, IDENTIFY, tag e motore delle richieste: atomi di `haiku_blk`.
//! Provato solo in QEMU (`-device ahci`). Hardware reale: **da verificare**.
use alloc::boxed::Box;
use alloc::vec::Vec;

use haiku_blk::ata::{self as atom, AhciCap};
use haiku_blk::dma::prdt;
use haiku_blk::pump::{self, Done, Engine, Req};
use haiku_blk::recover::{guarded, Recover};
use haiku_blk::tags::ahci_done;
use haiku_blk::{Block, Error, Info, Kind, Tuning};

use crate::blkdev::{self, mem_w32, wait_until, Dma, Mmio, Watch};
use crate::console;
use crate::pci::{self, Dev};

const HBA_GHC_AE: u32 = 1 << 31;

// Registri di porta.
const P_CLB: usize = 0x00;
const P_FB: usize = 0x08;
const P_IS: usize = 0x10;
const P_IE: usize = 0x14;
const P_CMD: usize = 0x18;
const P_TFD: usize = 0x20;
const P_SIG: usize = 0x24;
const P_SSTS: usize = 0x28;
const P_SCTL: usize = 0x2C;
const P_SERR: usize = 0x30;
const P_SACT: usize = 0x34;
const P_CI: usize = 0x38;

const CMD_ST: u32 = 1;
/// Alimentazione e avvio del disco (senza effetto se l'HBA non li gestisce).
const CMD_SPIN: u32 = 1 << 1 | 1 << 2;
const CMD_FRE: u32 = 1 << 4;
const CMD_FR: u32 = 1 << 14;
const CMD_CR: u32 = 1 << 15;

/// Memoria di una porta (16 KB): lista dei comandi a 0, FIS ricevuti a 1 KB, tabelle dei
/// comandi da 4 KB (256 byte per slot: FIS, poi fino a 8 voci PRDT a +0x80).
const FB_OFF: u64 = 1024;
const CT_OFF: u64 = 4096;
const CT_SIZE: u64 = 256;
const PRDT_MAX: usize = 8;

pub struct Port {
    p: Mmio,
    mem: Dma,
    ncq: bool,
    /// Blocchi da 512 byte di intervalli per comando TRIM (al massimo una pagina).
    trim_blocks: u16,
    /// Settori per comando TRIM, al massimo.
    trim_sectors: u64,
    /// SMART presente e acceso (IDENTIFY 82 e 85). Il driver non lo accende mai da sé.
    smart: bool,
    issued: u32,
    hba: Mmio,
    /// Comando e BAR5: S3 li cancella.
    cfg: [u32; 2],
    /// `blkdev::sleeps()` visto all'ultimo avvio della porta.
    slept: u32,
    pci: Dev,
    offline: bool,
    info: Info,
    tuning: Tuning,
}

impl Port {
    fn stop(&self) -> bool {
        let p = self.p;
        p.w32(P_CMD, p.r32(P_CMD) & !CMD_ST);
        let a = wait_until(500_000, || p.r32(P_CMD) & CMD_CR == 0);
        p.w32(P_CMD, p.r32(P_CMD) & !CMD_FRE);
        a && wait_until(500_000, || p.r32(P_CMD) & CMD_FR == 0)
    }

    fn start(&self, wait_us: u64) -> bool {
        let p = self.p;
        p.w32(P_SERR, u32::MAX);
        p.w32(P_IS, u32::MAX);
        p.w32(P_IE, 0);
        p.w32(P_CMD, p.r32(P_CMD) | CMD_FRE);
        // Il disco deve essere libero (né BSY né DRQ) prima di avviare il motore dei comandi.
        let ready = wait_until(wait_us, || p.r32(P_TFD) & (atom::ST_BSY | atom::ST_DRQ) as u32 == 0);
        p.w32(P_CMD, p.r32(P_CMD) | CMD_ST);
        ready
    }

    fn init(p: Mmio, hba: Mmio, pci: Dev) -> Result<Port, Error> {
        let mem = Dma::new(2).ok_or(Error::Controller)?;
        let empty = haiku_blk::Text::empty();
        let port = Port {
            p,
            mem,
            ncq: false,
            trim_blocks: 1,
            trim_sectors: u64::MAX,
            smart: false,
            issued: 0,
            hba,
            cfg: [4, 0x24].map(|r| pci::read(pci.bus, pci.dev, pci.func, r)),
            slept: blkdev::sleeps(),
            pci,
            offline: false,
            info: Info { kind: Kind::Ahci, sectors: 0, sector_size: 512, max_depth: 1, max_req: 4096, model: empty, serial: haiku_blk::Text::empty(), rotational: None, trim: false, trim_zeroes: false },
            tuning: Tuning::BASE,
        };
        if !port.stop() {
            return Err(Error::Timeout);
        }
        port.program();
        if !port.start(1_000_000) {
            return Err(Error::Timeout);
        }
        Ok(port)
    }

    /// Dove l'HBA trova comandi e FIS ricevuti. Solo a porta ferma.
    fn program(&self) {
        self.p.w64(P_CLB, self.mem.phys);
        self.p.w64(P_FB, self.mem.phys + FB_OFF);
    }

    /// Prepara lo slot `tag`: FIS, PRDT e intestazione. Non lo emette.
    fn build(&mut self, tag: u8, fis: &[u8; 20], write: bool, buf: u64, len: usize) -> Result<(), Error> {
        let mut prd = [[0u32; 4]; PRDT_MAX];
        let n = if len == 0 { 0 } else { prdt(buf, len, &mut prd)? };
        put(self.mem.phys, tag, fis, write, &prd[..n]);
        Ok(())
    }

    fn issue(&mut self, tag: u8, ncq: bool) {
        if ncq {
            self.p.w32(P_SACT, 1 << tag);
        }
        self.p.w32(P_CI, 1 << tag);
        self.issued |= 1 << tag;
    }

    /// COMRESET: il disco dimentica le richieste in volo. Poi `det` in PxSCTL: 0 = collegamento
    /// libero di ripartire, 4 = spento.
    fn comreset(&self, det: u32) {
        let ctl = self.p.r32(P_SCTL) & !0xF;
        self.p.w32(P_SCTL, ctl | 1);
        let t = crate::timer::now_us() + 2_000; // almeno 1 ms
        wait_until(10_000, || crate::timer::now_us() >= t);
        self.p.w32(P_SCTL, ctl);
        if det != 0 {
            self.p.w32(P_SCTL, ctl | det);
        }
    }

    /// Porta spenta per sempre: motori fermi, richieste in volo annullate, collegamento spento. Solo
    /// dopo si può liberare la memoria: fermare i motori da solo non annulla una lettura già partita
    /// (visto in QEMU: scriveva in una pagina riusata). `false`: i motori non si fermano.
    fn halt(&self) -> bool {
        self.stop();
        self.comreset(4);
        self.stop()
    }

    /// Ferma la porta (azzera PxCI e PxSACT) e la riavvia. `link`: azzera anche il collegamento
    /// (COMRESET). Serve dopo un errore NCQ, perché il disco rifiuta ogni comando finché non lo si
    /// azzera (o non si legge il log 10h), e quando il disco tace. `false`: porta non ripartita.
    fn restart(&mut self, link: bool) -> bool {
        let stopped = self.stop();
        if link || !stopped {
            let p = self.p;
            p.w32(P_CMD, p.r32(P_CMD) | CMD_SPIN);
            self.comreset(0);
            if !wait_until(1_000_000, || atom::link_up(p.r32(P_SSTS))) || !self.stop() {
                return false;
            }
        }
        self.program();
        self.issued = 0;
        self.start(if link { 10_000_000 } else { 1_000_000 })
    }

    /// Errore segnalato dal disco o dall'HBA: codice, e porta di nuovo pronta. Se non riparte,
    /// `Controller`: la regola di ripresa decide.
    fn recover(&mut self, ncq: bool) -> Error {
        let code = atom::tfd_code(self.p.r32(P_TFD));
        if self.restart(ncq) { Error::Device(code) } else { Error::Controller }
    }

    /// Comando senza coda sullo slot 0, sincrono.
    fn sync(&mut self, fis: &[u8; 20], write: bool, buf: u64, len: usize) -> Result<(), Error> {
        guarded(self, |d| d.sync_once(fis, write, buf, len))
    }

    fn sync_once(&mut self, fis: &[u8; 20], write: bool, buf: u64, len: usize) -> Result<(), Error> {
        self.build(0, fis, write, buf, len)?;
        self.issue(0, false);
        let p = self.p;
        let ok = wait_until(blkdev::IO_TIMEOUT_US, || p.r32(P_CI) & 1 == 0 || p.r32(P_IS) & atom::IS_ERRORS != 0);
        if p.r32(P_IS) & atom::IS_ERRORS != 0 {
            return Err(self.recover(false));
        }
        p.w32(P_IS, p.r32(P_IS));
        if !ok {
            return Err(Error::Timeout); // `issued` resta: la regola di ripresa azzera la porta
        }
        self.issued = 0;
        Ok(())
    }

    fn identify(&mut self, cap: &AhciCap) -> Result<(), Error> {
        let mut page = Dma::new(0).ok_or(Error::Controller)?;
        self.sync(&atom::fis_h2d(atom::IDENTIFY, 0, 0, 0, 0), false, page.phys, 512)?;
        let raw: &[u8; 512] = page.bytes()[..512].try_into().map_err(|_| Error::Controller)?;
        let id = atom::identify(raw);
        if !id.lba48 || id.sectors == 0 {
            return Err(Error::Controller);
        }
        let pci = pci::read(self.pci.bus, self.pci.dev, self.pci.func, 0);
        let odd = haiku_blk::odd::disk(id.model.as_str(), id.firmware.as_str(), (pci as u16, (pci >> 16) as u16));
        self.ncq = id.ncq_depth > 1 && cap.ncq && !odd.no_ncq;
        let depth = if self.ncq { id.ncq_depth.min(cap.slots).min(32) } else { 1 };
        // PRDT_MAX voci da 4 MB al massimo; i comandi ATA a 48 bit fino a 65535 settori.
        let most = if odd.max_sectors > 0 { odd.max_sectors } else { atom::MAX_SECTORS_48 };
        let max = (most as u64 * id.sector_size as u64).min(4 << 20);
        let trim = id.trim && !odd.no_trim;
        self.info = Info { kind: Kind::Ahci, sectors: id.sectors, sector_size: id.sector_size, max_depth: depth, max_req: max as u32, model: id.model, serial: id.serial, rotational: id.rotational, trim, trim_zeroes: trim && id.trim_zeroes && odd.zeroes };
        self.trim_blocks = id.trim_blocks.clamp(1, 8);
        if odd.trim_sectors > 0 {
            self.trim_sectors = odd.trim_sectors;
        }
        self.smart = id.smart && id.smart_enabled;
        self.tuning = self.info.clamp(Tuning::USUAL);
        Ok(())
    }

    fn transfer(&mut self, write: bool, lba: u64, ptr: *const u8, len: usize) -> Result<(), Error> {
        let n = self.info.check(lba, len)?;
        let base = blkdev::phys_of(ptr, len, 2)?;
        let ss = self.info.sector_size;
        guarded(self, |d| {
            let t = d.tuning; // dopo un azzeramento è quella prudente
            let mut e = Io { d, base, watch: Watch::new() };
            pump::run(&mut e, write, lba, n, ss, t, u32::MAX).map(|_| ())
        })
    }

    fn transfer_many(&mut self, write: bool, n: usize, buf: &[u8]) -> Result<(), Error> {
        let len = haiku_blk::batch::check(&self.info, buf, n)?;
        let base = blkdev::phys_of(buf.as_ptr(), len, 2)?;
        let ss = self.info.sector_size;
        guarded(self, |d| {
            let t = d.tuning; // dopo un azzeramento è quella prudente
            let mut e = Io { d, base, watch: Watch::new() };
            pump::run_many(&mut e, write, (0..n).filter_map(|i| haiku_blk::batch::seg(buf, n, i)), ss, t, u32::MAX).map(|_| ())
        })
    }
}

impl Recover for Port {
    fn offline(&self) -> bool {
        self.offline
    }
    fn in_flight(&self) -> bool {
        self.issued != 0
    }
    fn stale(&self) -> bool {
        self.slept != blkdev::sleeps()
    }
    fn reset(&mut self) -> bool {
        if self.stale() {
            let d = self.pci;
            pci::write(d.bus, d.dev, d.func, 0x24, self.cfg[1]);
            pci::write(d.bus, d.dev, d.func, 0x04, self.cfg[0] & 0xFFFF);
            self.hba.w32(0x04, self.hba.r32(0x04) | HBA_GHC_AE);
            self.slept = blkdev::sleeps();
        } else {
            blkdev::warn("ahci: il disco non risponde, azzero il collegamento");
            self.tuning = self.info.clamp(Tuning::BASE);
        }
        self.restart(true)
    }
    fn shut(&mut self) {
        // Il bus master è di tutto il controller: si toglie solo se la porta non si ferma.
        if !self.halt() {
            blkdev::no_dma(&self.pci);
        }
        self.issued = 0;
        self.offline = true;
        forget(self.p);
        blkdev::warn("ahci: disco fuori servizio");
    }
}

/// Prima di liberare la memoria della porta il motore dei comandi deve essere fermo.
impl Drop for Port {
    fn drop(&mut self) {
        forget(self.p);
        if !self.halt() {
            blkdev::no_dma(&self.pci);
        }
    }
}

/// Porte in servizio (registri, memoria della porta), per svuotarle prima di togliere corrente.
static mut LIVE: Vec<(Mmio, u64)> = Vec::new();

fn live() -> &'static mut Vec<(Mmio, u64)> {
    // SAFETY: usata solo dal core di avvio, fuori dagli interrupt (avvio, sospensione, guasti).
    unsafe { &mut *core::ptr::addr_of_mut!(LIVE) }
}

fn forget(p: Mmio) {
    live().retain(|l| l.0 .0 != p.0);
}

/// Ogni disco svuota la cache, poi mette a riposo le testine. Un passo alla volta su tutti insieme.
/// Nessun trasferimento in volo: lo slot 0 è libero.
pub fn sleep() {
    for cmd in [atom::FLUSH_EXT, atom::STANDBY_NOW] {
        for &(p, mem) in live().iter() {
            put(mem, 0, &atom::fis_h2d(cmd, 0, 0, 0, 0x40), false, &[]);
            p.w32(P_CI, 1);
        }
        let done = |p: Mmio| p.r32(P_CI) & 1 == 0;
        let failed = |p: Mmio| p.r32(P_IS) & atom::IS_ERRORS != 0;
        if !wait_until(blkdev::IO_TIMEOUT_US, || live().iter().all(|l| done(l.0) || failed(l.0))) || live().iter().any(|l| failed(l.0)) {
            blkdev::warn("ahci: spegnimento non confermato da un disco");
        }
    }
}

/// Scrive lo slot `tag` nella memoria `mem` di una porta: FIS, PRDT, intestazione.
fn put(mem: u64, tag: u8, fis: &[u8; 20], write: bool, prd: &[[u32; 4]]) {
    let ct = mem + CT_OFF + tag as u64 * CT_SIZE;
    for (i, c) in fis.chunks(4).enumerate() {
        mem_w32(ct + 4 * i as u64, u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
    }
    for (i, e) in prd.iter().enumerate() {
        for (k, w) in e.iter().enumerate() {
            mem_w32(ct + 0x80 + 16 * i as u64 + 4 * k as u64, *w);
        }
    }
    let h = atom::cmd_header(write, prd.len() as u16, ct);
    for (k, w) in h.iter().enumerate() {
        mem_w32(mem + tag as u64 * 32 + 4 * k as u64, *w);
    }
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
}

/// Motore di un trasferimento: tag = slot di comando (e tag NCQ).
struct Io<'a> {
    d: &'a mut Port,
    base: u64,
    watch: Watch,
}

impl Engine for Io<'_> {
    fn submit(&mut self, r: Req) -> Result<(), Error> {
        let d = &mut *self.d;
        let bytes = r.count as usize * d.info.sector_size as usize;
        let fis = if d.ncq { atom::fis_ncq(r.write, r.tag, r.lba, r.count as u16) } else { atom::fis_dma(r.write, r.lba, r.count as u16) };
        d.build(r.tag, &fis, r.write, self.base + r.offset as u64, bytes)?;
        let ncq = d.ncq;
        d.issue(r.tag, ncq);
        self.watch.progress();
        Ok(())
    }

    fn poll(&mut self) -> Result<Done, Error> {
        let d = &mut *self.d;
        let is = d.p.r32(P_IS);
        if is & atom::IS_ERRORS != 0 {
            let mask = d.issued as u64;
            let ncq = d.ncq;
            let e = d.recover(ncq);
            if e == Error::Controller {
                return Err(e);
            }
            return Ok(Done { mask, error: Some(e) });
        }
        if is != 0 {
            d.p.w32(P_IS, is);
        }
        let done = ahci_done(d.issued, d.p.r32(P_CI), d.p.r32(P_SACT));
        d.issued &= !done;
        if done != 0 {
            self.watch.progress();
        } else {
            let p = d.p;
            self.watch.idle(|| atom::link_up(p.r32(P_SSTS)))?;
        }
        Ok(Done { mask: done as u64, error: None })
    }
}

impl Block for Port {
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
        self.sync(&atom::fis_h2d(atom::FLUSH_EXT, 0, 0, 0, 0x40), false, 0, 0)
    }

    /// DATA SET MANAGEMENT con TRIM: intervalli in una pagina DMA, `trim_blocks` blocchi per
    /// comando. Senza IDENTIFY 169 bit 0 non invia nulla.
    fn discard(&mut self, lba: u64, sectors: u64) -> Result<(), Error> {
        let bytes = usize::try_from(sectors.saturating_mul(self.info.sector_size as u64)).map_err(|_| Error::OutOfRange)?;
        self.info.check(lba, bytes)?;
        if !self.info.trim || sectors == 0 {
            return Ok(());
        }
        let page = Dma::new(0).ok_or(Error::Controller)?;
        let per = self.trim_blocks as usize * atom::TRIM_PER_BLOCK;
        let ranges = unsafe { core::slice::from_raw_parts_mut(page.phys as *mut u64, per) };
        let (mut at, mut left) = (lba, sectors);
        while left > 0 {
            ranges.fill(0);
            let (n, done) = atom::trim_ranges(at, left.min(self.trim_sectors), ranges);
            let blocks = n.div_ceil(atom::TRIM_PER_BLOCK);
            self.sync(&atom::fis_trim(blocks as u16), true, page.phys, blocks * 512)?;
            at += done;
            left -= done;
        }
        Ok(())
    }

    /// Salute SMART: RETURN STATUS (esito nella FIS D2H ricevuta, LBA mid/high), poi READ DATA
    /// per gli attributi. Solo se SMART è presente e acceso; nessun comando che lo cambia.
    fn health(&mut self) -> Result<Option<haiku_blk::health::Health>, Error> {
        use haiku_blk::health;
        if !self.smart {
            return Ok(None);
        }
        // FIS D2H a +0x40 nell'area dei FIS ricevuti: si azzera per non leggere un esito vecchio.
        let d2h = self.mem.phys + FB_OFF + 0x40;
        for k in 0..5 {
            mem_w32(d2h + 4 * k, 0);
        }
        self.sync(&atom::fis_smart(atom::SMART_RETURN_STATUS), false, 0, 0)?;
        let w = crate::blkdev::mem_r32(d2h + 4);
        let healthy = health::ata_status((w >> 8) as u8, (w >> 16) as u8).ok_or(Error::Device(0))?;
        let mut page = Dma::new(0).ok_or(Error::Controller)?;
        let data = match self.sync(&atom::fis_smart(atom::SMART_READ_DATA), false, page.phys, 512) {
            Ok(()) => Some(*<&[u8; 512]>::try_from(&page.bytes()[..512]).map_err(|_| Error::Controller)?),
            Err(_) => None, // senza attributi resta l'esito di RETURN STATUS
        };
        Ok(Some(health::ata(healthy, data.as_ref())))
    }
}

/// Cerca i controller AHCI (classe 01h, sottoclasse 06h, interfaccia 01h), stampa le porte e
/// registra i dischi SATA avviati. Ritorna il numero di dischi SATA pronti.
pub fn probe() -> u32 {
    let mut devs = [None; 4];
    let mut n = 0;
    pci::scan(|d| {
        if d.class == 0x01 && d.sub == 0x06 && d.prog_if == 0x01 && n < devs.len() {
            devs[n] = Some(d);
            n += 1;
        }
    });
    if n == 0 {
        console::puts("[ahci] nessun controller AHCI\n");
    }
    devs.iter().flatten().map(|d| probe_one(*d)).sum()
}

fn probe_one(d: Dev) -> u32 {
    // BAR5 (ABAR): registri del controller, in memoria.
    let abar = (pci::read(d.bus, d.dev, d.func, 0x24) & 0xFFFF_FFF0) as u64;
    // Abilita memoria (bit 1) e bus master (bit 2); interrupt INTx spenti (bit 10).
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04);
    pci::write(d.bus, d.dev, d.func, 0x04, cmd & 0xFFFF | 0b110 | 1 << 10);
    let Some(abar) = blkdev::window(abar, 0x1100) else {
        console::puts("[ahci] BAR5 non valido\n");
        return 0;
    };
    let hba = Mmio(abar);
    let mut dischi = 0;
    // GHC.AE: abilita la modalità AHCI.
    hba.w32(0x04, hba.r32(0x04) | HBA_GHC_AE);
    let cap: AhciCap = atom::ahci_cap(hba.r32(0x00));
    let pi = hba.r32(0x0C); // porte implementate
    for i in 0..32usize {
        if pi & (1 << i) == 0 {
            continue;
        }
        let p = Mmio(abar + 0x100 + 0x80 * i);
        let ssts = p.r32(P_SSTS);
        let present = atom::link_up(ssts) && (ssts >> 8) & 0xF == 1; // dispositivo e collegamento attivi
        if !present {
            continue;
        }
        let sig = p.r32(P_SIG);
        let tipo = match sig {
            atom::SIG_ATA => "disco SATA",
            atom::SIG_ATAPI => "unita' ATAPI",
            _ => "altro",
        };
        console::puts("[ahci] porta ");
        console::put_dec(i as u32);
        console::puts(": ");
        console::puts(tipo);
        console::puts("\n");
        if sig != atom::SIG_ATA {
            continue;
        }
        match Port::init(p, hba, d).and_then(|mut port| port.identify(&cap).map(|_| port)) {
            Ok(port) => {
                console::puts(if port.ncq { "[ahci] NCQ attivo\n" } else { "[ahci] senza NCQ: un comando alla volta\n" });
                live().push((port.p, port.mem.phys));
                blkdev::register(Box::new(port));
                dischi += 1;
            }
            Err(e) => blkdev::fail("ahci: avvio della porta", e),
        }
    }
    dischi
}
