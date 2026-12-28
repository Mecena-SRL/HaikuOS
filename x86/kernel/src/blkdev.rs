//! Dischi a blocchi del kernel x86-64 dietro un'unica interfaccia (`haiku_blk::Block`).
//!
//! Qui solo I/O e colla: registri MMIO, memoria DMA, registro dei dischi, prova all'avvio e
//! calibrazione delle manopole del profilo. La logica (code, tag, PRP/PRDT, IDENTIFY, schema
//! di prova, varianti) sta nel crate puro `blk/`, testato sull'host. Regole:
//! docs/storage-atoms.md.
//!
//! Sicurezza dei dati: si scrive solo nell'area di prova marcata nell'ultimo settore del disco
//! (`haiku_blk::area`). Senza marcatore un disco si legge e basta.

use alloc::boxed::Box;
use alloc::format;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU64, Ordering};

use haiku_blk::pump::{Done, Engine, Req};
use haiku_blk::{area, tune, Block, Error, Info, Kind, Tuning};
use haiku_profile::tune::{KnobId, Tuner};

use crate::console::puts;
use crate::{ata, mem, timer};

/// Attesa massima di una richiesta senza novità dal controller.
pub const IO_TIMEOUT_US: u64 = 5_000_000;

fn log(s: &str) {
    puts(s);
    puts("\n");
}

// ---------------------------------------------------------------- MMIO e DMA

/// Finestra di registri in memoria (BAR). Il kernel ha la mappa identità su 0..1 GB e 3..4 GB.
#[derive(Clone, Copy)]
pub struct Mmio(pub usize);

impl Mmio {
    pub fn r32(&self, off: usize) -> u32 {
        unsafe { core::ptr::read_volatile((self.0 + off) as *const u32) }
    }
    pub fn w32(&self, off: usize, v: u32) {
        unsafe { core::ptr::write_volatile((self.0 + off) as *mut u32, v) }
    }
    pub fn r64(&self, off: usize) -> u64 {
        self.r32(off) as u64 | (self.r32(off + 4) as u64) << 32
    }
    pub fn w64(&self, off: usize, v: u64) {
        self.w32(off, v as u32);
        self.w32(off + 4, (v >> 32) as u32);
    }
}

/// Un indirizzo fisico è usabile se cade nella mappa identità del kernel: 0..1 e 3..4 GB dello
/// stage 2, tutti i primi 4 GB dopo `paging::harden`.
pub fn mapped(phys: u64, len: u64) -> bool {
    let end = phys.saturating_add(len);
    end <= 1 << 30 || (end <= 4 << 30 && (phys >= 3 << 30 || crate::paging::low4g()))
}

/// Dove il kernel vede una BAR: al suo indirizzo se è sotto 4 GB, se no (firmware con "Above 4G
/// decoding") in `paging::map_mmio`. Zero = BAR assente. Solo all'avvio, prima di `smp::start`.
pub fn window(phys: u64, len: u64) -> Option<usize> {
    if mapped(phys, len) { (phys != 0).then_some(phys as usize) } else { crate::paging::map_mmio(phys, len) }
}

/// Pagine fisiche contigue azzerate per il DMA (2^order pagine). Indirizzo fisico = virtuale.
pub struct Dma {
    pub phys: u64,
    order: usize,
    /// Presa da una finestra concessa a un dispositivo esterno, non dalla memoria di sistema.
    from: Option<Arc<Arena>>,
}

/// Pagine di una finestra DMA già concessa, date a pezzi ai driver dei dispositivi esterni. Sono di
/// chi ha concesso la finestra: qui si segna solo quali sono in uso.
pub struct Arena {
    base: u64,
    pages: usize,
    used: [AtomicU64; 16],
}

impl Arena {
    /// `base`: `pages` pagine contigue (al massimo 1024) concesse al dispositivo.
    pub fn new(base: u64, pages: usize) -> Arena {
        Arena { base, pages: pages.min(1024), used: [const { AtomicU64::new(0) }; 16] }
    }
    fn taken(&self, p: usize) -> bool {
        self.used[p / 64].load(Ordering::Relaxed) & 1 << (p % 64) != 0
    }
    fn mark(&self, at: usize, n: usize, on: bool) {
        for p in at..at + n {
            let (w, b) = (&self.used[p / 64], 1 << (p % 64));
            if on { w.fetch_or(b, Ordering::Relaxed) } else { w.fetch_and(!b, Ordering::Relaxed) };
        }
    }
    /// Nessun driver ne tiene un pezzo: le pagine si possono riusare.
    pub fn idle(&self) -> bool {
        self.used.iter().all(|w| w.load(Ordering::Relaxed) == 0)
    }
}

/// Da dove un driver prende la memoria DMA.
#[derive(Clone)]
pub enum Mem {
    System,
    Window(Arc<Arena>),
}

impl Mem {
    pub fn alloc(&self, order: usize) -> Option<Dma> {
        let Mem::Window(a) = self else { return Dma::new(order) };
        let n = 1usize << order;
        let at = (0..a.pages).step_by(n).find(|&i| i + n <= a.pages && (i..i + n).all(|p| !a.taken(p)))?;
        a.mark(at, n, true);
        let mut d = Dma { phys: a.base + at as u64 * 4096, order, from: Some(a.clone()) };
        d.bytes().fill(0);
        Some(d)
    }
    /// Memoria di un dispositivo collegato da fuori: non gli si crede.
    pub fn external(&self) -> bool {
        matches!(self, Mem::Window(_))
    }
}

impl Dma {
    pub fn new(order: usize) -> Option<Dma> {
        let phys = mem::alloc_pages(order)?;
        let d = Dma { phys, order, from: None };
        unsafe { core::ptr::write_bytes(phys as *mut u8, 0, d.len()) };
        Some(d)
    }
    pub fn len(&self) -> usize {
        4096 << self.order
    }
    pub fn bytes(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.phys as *mut u8, self.len()) }
    }
}

impl Drop for Dma {
    fn drop(&mut self) {
        match &self.from {
            Some(a) => a.mark(((self.phys - a.base) / 4096) as usize, 1 << self.order, false),
            None => mem::free_pages(self.phys, self.order),
        }
    }
}

/// Indirizzo fisico di un buffer del kernel (mappa identità), controllato.
pub fn phys_of(p: *const u8, len: usize, align: u64) -> Result<u64, Error> {
    let a = p as u64;
    if a % align != 0 || !mapped(a, len as u64) {
        return Err(Error::Misaligned);
    }
    Ok(a)
}

/// Lettura e scrittura volatile di una dword in memoria condivisa con un controller.
pub fn mem_w32(addr: u64, v: u32) {
    unsafe { core::ptr::write_volatile(addr as *mut u32, v) }
}
pub fn mem_r32(addr: u64) -> u32 {
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

/// Toglie il bus master: da qui il dispositivo non può più toccare la memoria. Ultima difesa quando
/// un controller non si ferma da sé.
pub fn no_dma(d: &crate::pci::Dev) {
    let cmd = crate::pci::read(d.bus, d.dev, d.func, 0x04);
    crate::pci::write(d.bus, d.dev, d.func, 0x04, cmd & 0xFFFF & !0b100);
}

/// Aspetta che `ok()` diventi vero entro `us` microsecondi.
pub fn wait_until(us: u64, mut ok: impl FnMut() -> bool) -> bool {
    let end = timer::now_us() + us;
    loop {
        if ok() {
            return true;
        }
        if timer::now_us() > end {
            return false;
        }
        core::hint::spin_loop();
    }
}

/// Segna l'ultimo progresso di un motore: `poll` vuoto dopo IO_TIMEOUT_US = scaduto.
pub struct Watch {
    last: u64,
    look: u64,
}

/// Ogni quanto, senza novità, si guarda se il controller è ancora vivo (lettura MMIO, lenta).
const LOOK_US: u64 = 10_000;

impl Watch {
    pub fn new() -> Watch {
        let t = timer::now_us();
        Watch { last: t, look: t + LOOK_US }
    }
    pub fn progress(&mut self) {
        *self = Watch::new();
    }
    /// Nessuna novità: errore se il tempo è scaduto o se `alive` dice che il controller è guasto.
    pub fn idle(&mut self, alive: impl FnOnce() -> bool) -> Result<(), Error> {
        let t = timer::now_us();
        if t >= self.look {
            self.look = t + LOOK_US;
            if !alive() {
                return Err(Error::Controller);
            }
        }
        if t > self.last + IO_TIMEOUT_US { Err(Error::Timeout) } else { Ok(()) }
    }
}

// ---------------------------------------------------------------- sospensione e spegnimento

/// Quante volte i dischi sono stati addormentati. Un driver che ne ha vista una in meno deve
/// rimettere in servizio il suo prima di usarlo (`Recover::stale`).
static SLEEPS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

pub fn sleeps() -> u32 {
    SLEEPS.load(core::sync::atomic::Ordering::Relaxed)
}

/// Prima di togliere corrente (S3, S5, riavvio): ogni disco svuota la cache e si ferma. Non deve
/// esserci I/O in corso. Se la corrente poi resta, i dischi ripartono da soli al primo uso.
pub fn sleep() {
    crate::nvme::sleep();
    crate::ahci::sleep();
    SLEEPS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
}

// ---------------------------------------------------------------- IDE (base, invariato)

/// Disco IDE del canale primario in PIO, sopra `ata.rs`: una richiesta alla volta.
pub struct Ide {
    slave: bool,
    info: Info,
}

impl Ide {
    pub fn probe(slave: bool) -> Option<Ide> {
        let raw = ata::identify(slave)?;
        let id = haiku_blk::ata::identify(&raw);
        // ata.rs usa LBA28 e settori da 512 byte.
        let sectors = id.sectors.min(1 << 28);
        if sectors == 0 {
            return None;
        }
        let info = Info { kind: Kind::Ide, sectors, sector_size: 512, max_depth: 1, max_req: 64 * 1024, model: id.model, serial: id.serial, rotational: id.rotational, trim: false, trim_zeroes: false }; // ata.rs (PIO) non manda TRIM
        Some(Ide { slave, info })
    }
}

struct IdeIo<'a> {
    slave: bool,
    buf: *mut u8,
    done: u64,
    _l: core::marker::PhantomData<&'a mut [u8]>,
}

impl Engine for IdeIo<'_> {
    fn submit(&mut self, r: Req) -> Result<(), Error> {
        for s in 0..r.count as usize {
            let lba = (r.lba + s as u64) as u32;
            let p = unsafe { &mut *(self.buf.add(r.offset + s * 512) as *mut [u8; 512]) };
            let ok = if r.write { ata::write_sector_on(self.slave, lba, p) } else { ata::read_sector_on(self.slave, lba, p) };
            if !ok {
                return Err(Error::Device(0));
            }
        }
        self.done |= 1 << r.tag;
        Ok(())
    }
    fn poll(&mut self) -> Result<Done, Error> {
        let mask = core::mem::take(&mut self.done);
        Ok(Done { mask, error: None })
    }
}

impl Block for Ide {
    fn info(&self) -> &Info {
        &self.info
    }
    fn tuning(&self) -> Tuning {
        Tuning { depth: 1, req_bytes: 64 * 1024 } // come in read/write: 64 KB, settore per settore
    }
    fn set_tuning(&mut self, _: Tuning) {}
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        let n = self.info.check(lba, buf.len())?;
        let mut e = IdeIo { slave: self.slave, buf: buf.as_mut_ptr(), done: 0, _l: core::marker::PhantomData };
        haiku_blk::pump::run(&mut e, false, lba, n, 512, Tuning { depth: 1, req_bytes: 64 * 1024 }, 4).map(|_| ())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        let n = self.info.check(lba, buf.len())?;
        let mut e = IdeIo { slave: self.slave, buf: buf.as_ptr() as *mut u8, done: 0, _l: core::marker::PhantomData };
        haiku_blk::pump::run(&mut e, true, lba, n, 512, Tuning { depth: 1, req_bytes: 64 * 1024 }, 4).map(|_| ())
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(()) // ogni scrittura PIO di ata.rs termina già con FLUSH CACHE
    }
}

// ---------------------------------------------------------------- registro dei dischi

struct Disk {
    name: [u8; 8],
    name_len: usize,
    dev: Box<dyn Block>,
}

impl Disk {
    fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len]).unwrap_or("?")
    }
}

struct Reg {
    disks: Vec<Disk>,
    /// Manopole per famiglia: (profondità, dimensione) nell'ordine di KINDS.
    knobs: [Option<(KnobId, KnobId)>; 2],
}

struct Global(UnsafeCell<Reg>);
// Kernel a un solo core, senza interrupt che usano i dischi: un solo accesso alla volta.
unsafe impl Sync for Global {}

static R: Global = Global(UnsafeCell::new(Reg { disks: Vec::new(), knobs: [None; 2] }));

fn reg() -> &'static mut Reg {
    unsafe { &mut *R.0.get() }
}

/// Famiglie con manopole; l'IDE resta sempre sulla base.
const KINDS: [Kind; 2] = [Kind::Nvme, Kind::Ahci];
const KNOB_NAMES: [(&str, &str); 2] = [("nvme.coda", "nvme.blocco"), ("ahci.coda", "ahci.blocco")];

// ---------------------------------------------------------------- canale mk

/// Codici del canale disco.
const RD: u8 = 1;
const WR: u8 = 2;
const FL: u8 = 3;
const DISC: u8 = 4;
const SET: u8 = 5;
const HEALTH: u8 = 6;

fn e2u(e: Error) -> u32 {
    match e {
        Error::Timeout => 1,
        Error::OutOfRange => 2,
        Error::Misaligned => 3,
        Error::Full => 4,
        Error::Controller => 5,
        Error::BadTag => 6,
        Error::Device(c) => 0x1_0000 | c as u32,
    }
}

fn u2e(u: u32) -> Error {
    match u {
        1 => Error::Timeout,
        2 => Error::OutOfRange,
        3 => Error::Misaligned,
        4 => Error::Full,
        6 => Error::BadTag,
        c if c >> 16 == 1 => Error::Device(c as u16),
        _ => Error::Controller,
    }
}

/// Il disco vero, lato driver: vede solo il buffer concesso per la chiamata in corso.
struct BlkDev(Box<dyn Block>);

impl haiku_mk::chan::Device for BlkDev {
    fn call(&mut self, code: u8, arg: u64, buf: &mut [u8], _: usize) -> Result<usize, u32> {
        let d = &mut self.0;
        match code {
            RD => d.read(arg, buf),
            FL => d.flush(),
            DISC => d.discard(arg, u64::from_le_bytes(buf[..8].try_into().unwrap())),
            SET => {
                d.set_tuning(Tuning { depth: arg as u8, req_bytes: (arg >> 8) as u32 });
                Ok(())
            }
            // La salute torna codificata nel buffer concesso; 0 byte = nessun dato.
            HEALTH => {
                return match d.health() {
                    Ok(Some(h)) if buf.len() >= haiku_blk::health::ENCODED => {
                        buf[..haiku_blk::health::ENCODED].copy_from_slice(&h.encode());
                        Ok(haiku_blk::health::ENCODED)
                    }
                    Ok(_) => Ok(0),
                    Err(e) => Err(e2u(e)),
                };
            }
            _ => Err(Error::Controller),
        }
        .map(|_| 0)
        .map_err(e2u)
    }
    fn call_ro(&mut self, code: u8, arg: u64, buf: &[u8]) -> Result<usize, u32> {
        if code != WR {
            return Err(e2u(Error::Controller));
        }
        self.0.write(arg, buf).map(|_| 0).map_err(e2u)
    }
}

/// Disco dietro il canale mk: file system e prove parlano solo con messaggi e concessioni.
struct MkBlock {
    info: Info,
    /// Copia della regolazione: `tuning(&self)` non può chiamare il canale.
    tuned: Tuning,
    ch: Box<haiku_mk::chan::Chan<BlkDev, 8, 2>>,
}

impl Block for MkBlock {
    fn info(&self) -> &Info {
        &self.info
    }
    fn tuning(&self) -> Tuning {
        self.tuned
    }
    fn set_tuning(&mut self, t: Tuning) {
        if self.ch.call(SET, t.depth as u64 | (t.req_bytes as u64) << 8, &[], &mut []).is_ok() {
            self.tuned = t;
        }
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        self.ch.call_rw(RD, lba, buf).map(|_| ()).map_err(u2e)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        self.ch.call_ro(WR, lba, buf).map(|_| ()).map_err(u2e)
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.ch.call(FL, 0, &[], &mut []).map(|_| ()).map_err(u2e)
    }
    fn discard(&mut self, lba: u64, sectors: u64) -> Result<(), Error> {
        self.ch.call(DISC, lba, &sectors.to_le_bytes(), &mut []).map(|_| ()).map_err(u2e)
    }
    fn health(&mut self) -> Result<Option<haiku_blk::health::Health>, Error> {
        let mut b = [0u8; haiku_blk::health::ENCODED];
        let n = self.ch.call_rw(HEALTH, 0, &mut b).map_err(u2e)?;
        Ok(if n == 0 { None } else { haiku_blk::health::Health::decode(&b) })
    }
}

/// Mette il driver dietro il canale mk.
pub fn channel(dev: Box<dyn Block>) -> Box<dyn Block> {
    Box::new(MkBlock { info: *dev.info(), tuned: dev.tuning(), ch: Box::new(haiku_mk::chan::Chan::new(BlkDev(dev))) })
}

/// Aggiunge un disco; il nome è famiglia + numero (nvme0, ahci1, ide0).
pub fn register(dev: Box<dyn Block>) {
    let dev = channel(dev);
    let r = reg();
    let kind = dev.info().kind;
    let n = r.disks.iter().filter(|d| d.dev.info().kind == kind).count();
    let s = format!("{}{}", kind.name(), n);
    let mut name = [0u8; 8];
    let len = s.len().min(8);
    name[..len].copy_from_slice(&s.as_bytes()[..len]);
    let i = dev.info();
    log(&format!(
        "[blk] {}: {} (serie {}), {} MB, settore {} B, coda max {}, richiesta max {} KB, {}{}",
        s,
        i.model.as_str(),
        i.serial.as_str(),
        i.bytes() >> 20,
        i.sector_size,
        i.max_depth,
        i.max_req / 1024,
        match i.rotational {
            Some(true) => "rotante",
            Some(false) => "stato solido",
            None => "rotazione non dichiarata",
        },
        if i.trim_zeroes { ", TRIM (rilegge zeri)" } else if i.trim { ", TRIM" } else { "" }
    ));
    r.disks.push(Disk { name, name_len: len, dev });
}

/// Consegna al file system di sistema i dischi NVMe e AHCI **senza** area di prova: escono dal
/// registro (niente prove né calibrazione su di loro) e tornano con il loro nome (nvme0, ahci1).
/// L'IDE resta qui: il file system lo usa già tramite ata.rs. Il file system decide se e
/// quando formattare; questo modulo non scrive mai su quei dischi.
#[allow(dead_code)] // lo chiama il file system di sistema (kfs.rs), collegato a parte
pub fn take_for_fs() -> Vec<(alloc::string::String, Box<dyn Block>)> {
    let r = reg();
    let mut out = Vec::new();
    let mut keep = Vec::new();
    for mut d in r.disks.drain(..) {
        if d.dev.info().kind != Kind::Ide && test_area(&mut *d.dev).is_none() {
            out.push((alloc::string::String::from(d.name()), d.dev));
        } else {
            keep.push(d);
        }
    }
    r.disks = keep;
    out
}

/// Disco di scambio della memoria unificata: un NVMe o AHCI con il marcatore `area::SWAP_MAGIC`
/// nell'ultimo settore. Esce dal registro: da qui lo usa solo `unimem.rs`. L'IDE no: un errore di
/// pagina potrebbe arrivare a metà di un trasferimento dell'altro disco sullo stesso canale.
/// Torna (disco, primo settore, settori per pagina, pagine).
pub fn take_swap() -> Option<(Box<dyn Block>, u64, u64, u64)> {
    let r = reg();
    for i in 0..r.disks.len() {
        let d = &mut r.disks[i].dev;
        let info = *d.info();
        let ss = info.sector_size as usize;
        if info.kind == Kind::Ide || info.sectors < 2 || !matches!(ss, 512 | 4096) {
            continue;
        }
        let Some(mut b) = Dma::new(0) else { continue };
        if d.read(info.sectors - 1, &mut b.bytes()[..ss]).is_err() {
            continue;
        }
        let Some(a) = area::parse_as(area::SWAP_MAGIC, &b.bytes()[..ss], info.sectors) else { continue };
        let per = 4096 / ss as u64;
        let start = a.start.next_multiple_of(per);
        let n = (a.start + a.count).saturating_sub(start) / per;
        if n > 0 {
            return Some((r.disks.remove(i).dev, start, per, n));
        }
    }
    None
}

// ---------------------------------------------------------------- profilo macchina

/// Registra le manopole per le famiglie presenti (prima di caricare il profilo).
pub fn knobs(t: &mut Tuner) {
    let r = reg();
    for (k, kind) in KINDS.iter().enumerate() {
        let Some(d) = r.disks.iter().find(|d| d.dev.info().kind == *kind) else { continue };
        let i = d.dev.info();
        let (qn, sn) = KNOB_NAMES[k];
        if let (Ok(q), Ok(s)) = (t.add(qn, tune::depth_variants(i)), t.add(sn, tune::size_variants(i))) {
            r.knobs[k] = Some((q, s));
        }
    }
}

/// Mescola nell'impronta del profilo l'identità dei dischi con manopole (modello, serie, taglia).
pub fn fingerprint(mut fp: u32) -> u32 {
    for d in reg().disks.iter().filter(|d| d.dev.info().kind != Kind::Ide) {
        let i = d.dev.info();
        fp = haiku_blk::fnv1a(fp, i.model.as_bytes());
        fp = haiku_blk::fnv1a(fp, i.serial.as_bytes());
        fp = haiku_blk::fnv1a(fp, &i.sectors.to_le_bytes());
    }
    fp
}

/// Applica le scelte del profilo a tutti i dischi della famiglia.
pub fn apply(t: &Tuner) {
    let r = reg();
    for (k, kind) in KINDS.iter().enumerate() {
        let Some((q, s)) = r.knobs[k] else { continue };
        for d in r.disks.iter_mut().filter(|d| d.dev.info().kind == *kind) {
            let tu = tune::tuning(d.dev.info(), t.chosen(q), t.chosen(s));
            d.dev.set_tuning(tu);
        }
    }
}

/// Buffer DMA da `bytes` (potenza di 2 di pagine), riducendo se la RAM non basta.
fn dma_up_to(bytes: usize, min: usize) -> Option<Dma> {
    let mut order = (bytes.max(4096) / 4096).next_power_of_two().trailing_zeros() as usize;
    loop {
        if let Some(d) = Dma::new(order) {
            return Some(d);
        }
        if (4096 << order) <= min || order == 0 {
            return None;
        }
        order -= 1;
    }
}

/// Area di prova di un disco (marcatore nell'ultimo settore), se c'è.
fn test_area(dev: &mut dyn Block) -> Option<area::Area> {
    let i = *dev.info();
    let mut sec = Dma::new(0)?;
    let ss = i.sector_size as usize;
    dev.read(i.sectors - 1, &mut sec.bytes()[..ss]).ok()?;
    area::parse(&sec.bytes()[..ss], i.sectors)
}

/// Calibra le manopole di ogni famiglia sul primo disco con area di prova: scrive lo schema
/// nell'area, poi misura letture verificate per ogni variante. Budget in microsecondi.
pub fn calibrate(t: &mut Tuner, budget_us: u64) {
    let r = reg();
    for (k, kind) in KINDS.iter().enumerate() {
        let Some((q, s)) = r.knobs[k] else { continue };
        let found = r.disks.iter_mut().find_map(|d| {
            if d.dev.info().kind != *kind {
                return None;
            }
            test_area(&mut *d.dev).map(|a| (d, a))
        });
        let Some((d, a)) = found else {
            log(&format!("[profilo] {}: nessuna area di prova, resto sulla base", kind.name()));
            continue;
        };
        let info = *d.dev.info();
        let ss = info.sector_size as u64;
        let window = (a.count * ss).min(4 << 20) as usize;
        let Some(mut buf) = dma_up_to(window, 64 * 1024) else { continue };
        let window = window.min(buf.len()) / ss as usize * ss as usize;
        let seed = timer::now_us() as u32 | 1;
        area::fill(seed, a.start, info.sector_size, &mut buf.bytes()[..window]);
        d.dev.set_tuning(info.clamp(Tuning { depth: 32, req_bytes: 128 * 1024 }));
        if d.dev.write(a.start, &buf.bytes()[..window]).and_then(|_| d.dev.flush()).is_err() {
            log(&format!("[errore] {}: scrittura dell'area di prova fallita, resto sulla base", d.name()));
            continue;
        }
        let mut measure = |tu: Tuning| -> Option<u32> {
            d.dev.set_tuning(tu);
            let mut best = u64::MAX;
            for _ in 0..3 {
                buf.bytes()[..window].fill(0);
                let t0 = timer::now_us();
                d.dev.read(a.start, &mut buf.bytes()[..window]).ok()?;
                let dt = timer::now_us() - t0;
                if area::check(seed, a.start, info.sector_size, &buf.bytes()[..window]).is_some() {
                    return None;
                }
                best = best.min(dt.max(1));
            }
            Some(best.min(u32::MAX as u64) as u32)
        };
        // Prima la dimensione (una richiesta alla volta), poi la coda con la dimensione scelta.
        let cs = t.calibrate(s, budget_us, |v| measure(tune::tuning(&info, 0, v)));
        let sv = t.chosen(s);
        let cq = t.calibrate(q, budget_us, |v| measure(tune::tuning(&info, v, sv)));
        let ch = tune::tuning(&info, t.chosen(q), sv);
        log(&format!(
            "[profilo] calibrazione {}: {} varianti provate, scelta {} KB, scartate {}",
            KNOB_NAMES[k].1,
            cs.tested,
            ch.req_bytes / 1024,
            cs.discarded
        ));
        log(&format!(
            "[profilo] calibrazione {}: {} varianti provate, scelta {}, scartate {} (su {}, {} KB letti per prova)",
            KNOB_NAMES[k].0,
            cq.tested,
            ch.depth,
            cq.discarded,
            d.name(),
            window / 1024
        ));
    }
    apply(t);
}

// ---------------------------------------------------------------- prova all'avvio

/// Byte di prova per famiglia: l'IDE in PIO è lento sotto emulazione.
fn test_bytes(kind: Kind) -> u64 {
    match kind {
        Kind::Ide => 256 * 1024,
        _ => 8 << 20,
    }
}

fn speed(bytes: u64, us: u64) -> alloc::string::String {
    let v = tune::mb10_per_s(bytes, us);
    format!("{}.{} MB/s", v / 10, v % 10)
}

/// TRIM nell'area di prova, già scritta e verificata: scarta fino a 1 MB da `start`, poi
/// rilegge. Se il disco garantisce zeri dopo lo scarto, li controlla. `buf` è un buffer DMA.
fn trim_test(dev: &mut dyn Block, name: &str, start: u64, buf: &mut [u8]) -> bool {
    let ss = dev.info().sector_size as usize;
    let len = buf.len().min(1 << 20) / ss * ss;
    let sectors = (len / ss) as u64;
    let t0 = timer::now_us();
    let r = dev.discard(start, sectors).and_then(|_| dev.flush());
    let dt = timer::now_us() - t0;
    if let Err(e) = r {
        log(&format!("[errore] {}: TRIM nell'area di prova: {:?}", name, e));
        return false;
    }
    if !dev.info().trim_zeroes {
        log(&format!("[blk] {}: TRIM di {} KB riuscito in {} us (zeri non garantiti: nessuna verifica)", name, len / 1024, dt));
        return true;
    }
    buf[..len].fill(0xA5);
    if let Err(e) = dev.read(start, &mut buf[..len]) {
        log(&format!("[errore] {}: rilettura dopo TRIM: {:?}", name, e));
        return false;
    }
    match buf[..len].iter().position(|b| *b != 0) {
        None => {
            log(&format!("[blk] {}: TRIM di {} KB riuscito in {} us, rilettura a zeri ok", name, len / 1024, dt));
            true
        }
        Some(off) => {
            log(&format!("[errore] {}: dopo TRIM byte {} non a zero", name, off));
            false
        }
    }
}

/// Una riga di log con la salute del disco (SMART), se il disco la dà.
fn log_health(name: &str, h: Result<Option<haiku_blk::health::Health>, Error>) {
    let h = match h {
        Ok(Some(h)) => h,
        Ok(None) => return log(&format!("[blk] {}: salute: nessun dato", name)),
        Err(e) => return log(&format!("[errore] {}: lettura della salute: {:?}", name, e)),
    };
    let mut s = format!("[blk] {}: salute {}", name, if h.ok { "ok" } else { "CON AVVISI" });
    for w in haiku_blk::health::warning_names(h.warnings) {
        s += &format!(" [{}]", w);
    }
    if let Some(t) = h.temperature_c {
        s += &format!(", {} C", t);
    }
    if let Some(p) = h.percent_used {
        s += &format!(", usura {}%", p);
    }
    if let Some(o) = h.power_on_hours {
        s += &format!(", {} ore di accensione", o);
    }
    if let Some(e) = h.media_errors {
        s += &format!(", errori del supporto {}", e);
    }
    log(&s);
}

/// Prova ogni disco: con area di prova scrive, rilegge, verifica e misura; senza, legge il
/// settore 0 e basta.
pub fn selftest() {
    let r = reg();
    if r.disks.is_empty() {
        log("[blk] nessun disco");
        return;
    }
    let (mut ok, mut tot) = (0, 0);
    for d in r.disks.iter_mut() {
        tot += 1;
        let info = *d.dev.info();
        let ss = info.sector_size as u64;
        let h = d.dev.health();
        log_health(d.name(), h);
        let Some(a) = test_area(&mut *d.dev) else {
            let res = Dma::new(0).ok_or(Error::Controller).and_then(|mut b| d.dev.read(0, &mut b.bytes()[..ss as usize]));
            match res {
                Ok(()) => {
                    ok += 1;
                    log(&format!("[blk] {}: settore 0 letto; nessuna area di prova: nessuna scrittura", d.name()));
                }
                Err(e) => log(&format!("[errore] {}: lettura del settore 0: {:?}", d.name(), e)),
            }
            continue;
        };
        let want = (a.count * ss).min(test_bytes(info.kind)) as usize;
        let (Some(mut w), Some(mut rb)) = (dma_up_to(want, 64 * 1024), dma_up_to(want, 64 * 1024)) else {
            log(&format!("[errore] {}: memoria DMA insufficiente", d.name()));
            continue;
        };
        let n = want.min(w.len()).min(rb.len()) / ss as usize * ss as usize;
        let seed = (timer::now_us() as u32).rotate_left(7) | 1;
        area::fill(seed, a.start, info.sector_size, &mut w.bytes()[..n]);
        let t0 = timer::now_us();
        let wr = d.dev.write(a.start, &w.bytes()[..n]).and_then(|_| d.dev.flush());
        let t1 = timer::now_us();
        let rd = wr.and_then(|_| d.dev.read(a.start, &mut rb.bytes()[..n]));
        let t2 = timer::now_us();
        let tu = d.dev.tuning();
        match rd {
            Err(e) => log(&format!("[errore] {}: prova nell'area: {:?}", d.name(), e)),
            Ok(()) => match area::check(seed, a.start, info.sector_size, &rb.bytes()[..n]) {
                Some(off) => log(&format!("[errore] {}: verifica fallita al byte {}", d.name(), off)),
                None => {
                    ok += 1;
                    log(&format!(
                        "[blk] {}: area di prova {} KB a LBA {}: scrittura {}, lettura {}, verifica ok (coda {}, richieste {} KB)",
                        d.name(),
                        n / 1024,
                        a.start,
                        speed(n as u64, t1 - t0),
                        speed(n as u64, t2 - t1),
                        tu.depth,
                        tu.req_bytes / 1024
                    ));
                    let name = alloc::string::String::from(d.name());
                    if info.trim && !trim_test(&mut *d.dev, &name, a.start, &mut rb.bytes()[..n]) {
                        ok -= 1;
                    }
                }
            },
        }
    }
    log(&format!("[blk] prova: {} dischi su {} ok", ok, tot));
}

/// Avviso nel log: un disco azzerato o fuori servizio.
pub fn warn(what: &str) {
    log(&format!("[avviso] {}", what));
}

/// Testo per i log quando un controller non parte.
pub fn fail(what: &str, e: Error) {
    log(&format!("[errore] {}: {:?}", what, e));
}


/// Prova dell'IOMMU: il disco AHCI isolato non può scrivere in una pagina vietata.
/// `None` = niente VT-d o niente AHCI.
#[cfg(feature = "iommu")]
pub fn iommu_selftest() -> Option<bool> {
    if !crate::iommu::init() {
        return None;
    }
    let mut bdf = None;
    crate::pci::scan(|d| {
        if d.class == 1 && d.sub == 6 && bdf.is_none() {
            bdf = Some((d.dev, d.func));
        }
    });
    let (dev, func) = bdf?;
    let d = reg().disks.iter_mut().find(|d| d.dev.info().kind == Kind::Ahci)?;
    let (mut bad, mut good) = (Dma::new(0)?, Dma::new(0)?);
    bad.bytes().fill(0xAB);
    while crate::iommu::take_fault().is_some() {}
    if !crate::iommu::isolate(dev, func, bad.phys, 4096) {
        return Some(false);
    }
    let _ = d.dev.read(0, &mut bad.bytes()[..512]);
    let untouched = bad.bytes()[..512].iter().all(|b| *b == 0xAB);
    let src = (dev as u16) << 3 | func as u16;
    let fault = crate::iommu::take_fault();
    let blocked = matches!(fault, Some((s, _, a, true)) if s == src && a == bad.phys);
    let inside = d.dev.read(0, &mut good.bytes()[..512]).is_ok() && good.bytes()[510..512] == [0x55, 0xAA];
    crate::iommu::isolate(dev, func, 0, 0);
    if !(untouched && blocked && inside) {
        log(&format!("[iommu] intatta {} guasto {:?} dentro {}", untouched, fault, inside));
    }
    Some(untouched && blocked && inside)
}
