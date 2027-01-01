//! Atomi di protocollo USB sul kernel x86-64 (docs/atomic-protocols.md). Qui solo I/O: i tubi di un
//! dispositivo xHCI (`Port`, che implementa `haiku_usb::pipe::Pipes`). Scoperta, piano, mass
//! storage e registro sono nel crate `haiku-usb`. `usbhid.rs` chiama `plan` per ogni dispositivo:
//! tastiera e mouse boot partono solo se il piano li dà completi; mass storage e grezzo li attiva
//! `activate`. Un disco USB resta acceso (`Msc`, lo tiene `usbhid.rs`): si scrive solo dopo
//! `Msc::enable_write`, e i suoi file li tiene `usbvol.rs`. Gli hub li tiene `usbhid.rs`.
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use haiku_usb::atom::AtomId;
use haiku_usb::compose::{self, Plan, Unit};
use haiku_usb::discover::{self, Found};
use haiku_usb::pipe::{Pipes, XferError};
use haiku_usb::setup::Setup;
use haiku_usb::uas::{Job, Move, Tubes, DEPTH, JOB_MAX, STATUS_LEN};
use haiku_usb::{msc, registry};

use crate::blkdev::Dma;
use crate::xhci::{Dev, Hc, Ring, CHAIN, EP_RING, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

/// Atomi che questo kernel sa eseguire. Mancano (e quindi restano spenti, fail closed):
/// trasporto in
/// uscita interrupt.
pub const AVAILABLE: &[AtomId] = &[
    AtomId::Control,
    AtomId::BulkIn,
    AtomId::BulkOut,
    AtomId::InterruptIn,
    AtomId::IsoIn,
    AtomId::IsoOut,
    AtomId::Audio,
    AtomId::HidDesc,
    AtomId::BootSubclass,
    AtomId::HidBootKeyboard,
    AtomId::HidBootMouse,
    AtomId::HidReport,
    AtomId::MscBot,
    AtomId::Uas,
    AtomId::Scsi,
    AtomId::Video,
    AtomId::CdcUnionDesc,
    AtomId::CdcAcm,
    AtomId::Raw,
    AtomId::Hub,
    AtomId::Ptp,
    AtomId::IppUsb,
    AtomId::Adb,
];

struct Out;

impl Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        crate::console::puts(s);
        Ok(())
    }
}

/// Tubi di un dispositivo indirizzato: EP0 e, per un disco, due endpoint bulk con i loro anelli.
pub struct Port<'a> {
    hc: &'a mut Hc,
    d: &'a mut Dev,
    /// (endpoint, anello): bulk IN e bulk OUT.
    eps: Option<&'a mut [(u8, Ring); 2]>,
    /// Memoria DMA dei dati bulk: indirizzo e byte.
    buf: (u64, usize),
    /// Attesa massima di un trasferimento bulk, in microsecondi.
    wait: u64,
    uas: Option<&'a mut Uas>,
}

/// Un TRB non attraversa un confine di 64 KB.
const TRB_MAX: usize = 64 << 10;
/// Alla scoperta un dispositivo muto non deve fermare la scrivania; a disco aperto invece una
/// chiavetta che riordina la sua memoria può tacere per secondi.
const WAIT_OPEN: u64 = 2_000_000;
const WAIT_DISK: u64 = 10_000_000;
/// Ogni quanto si guarda se una scheda è stata tolta o messa.
const LOOK: u64 = 2_000_000;

fn dci(ep: u8) -> u32 {
    2 * (ep & 0xF) as u32 + (ep >> 7) as u32
}

impl<'a> Port<'a> {
    /// Solo le richieste di controllo (schede di rete: i dati li muove `usbnet.rs`).
    pub fn control(hc: &'a mut Hc, d: &'a mut Dev) -> Port<'a> {
        Port { hc, d, eps: None, buf: (0, 0), wait: WAIT_OPEN, uas: None }
    }
}

impl Port<'_> {
    fn ring(&mut self, ep: u8) -> Result<&mut Ring, XferError> {
        self.eps.as_mut().and_then(|e| e.iter_mut().find(|e| e.0 == ep)).map(|e| &mut e.1).ok_or(XferError::Io)
    }

    /// Un trasferimento dalla memoria DMA (allineata a 64 KB), in TRB concatenati da 64 KB: il
    /// controller lo porta a termine senza tornare qui tra un pezzo e l'altro.
    fn bulk(&mut self, ep: u8, len: usize) -> Result<usize, XferError> {
        let (slot, target, buf, wait) = (self.d.slot, dci(ep), self.buf.0, self.wait);
        let ring = self.ring(ep)?;
        let n = len.div_ceil(TRB_MAX).max(1);
        let mut trbs = [0u64; 16];
        if n > trbs.len() {
            return Err(XferError::Io);
        }
        for (k, t) in trbs[..n].iter_mut().enumerate() {
            let part = (len - k * TRB_MAX).min(TRB_MAX) as u32;
            // Pacchetti che restano dopo questo pezzo (TD Size): almeno uno, fino a 31.
            let left = if k + 1 < n { 31 << 17 } else { 0 };
            let tail = if k + 1 < n { CHAIN } else { IOC };
            *t = ring.push(buf + (k * TRB_MAX) as u64, part | left, TRB_NORMAL << 10 | ISP | tail);
        }
        self.hc.ring_db(slot, target);
        // L'evento di un trasferimento precedente (un pezzo corto ne può dare due) non è il nostro.
        let ours = |p: u64| trbs[..n].iter().position(|&t| t == p);
        let e = self
            .hc
            .wait(wait, |e| e.kind() == EVT_TRANSFER && e.slot() == slot && e.ep() == target && (ours(e.param).is_some() || !matches!(e.code(), 1 | 13)))
            .ok_or(XferError::Timeout)?;
        match e.code() {
            1 | 13 => {
                let k = ours(e.param).unwrap_or(0);
                Ok(((k + 1) * TRB_MAX).min(len).saturating_sub((e.status & 0xFF_FFFF) as usize))
            }
            6 => Err(XferError::Stall),
            _ => Err(XferError::Io),
        }
    }
}

impl Pipes for Port<'_> {
    fn control(&mut self, s: Setup, data: &mut [u8]) -> Result<usize, XferError> {
        let len = (s.length as usize).min(data.len()).min(4096);
        if !s.is_in() && len > 0 {
            self.hc.ctrl_buf_mut(len).copy_from_slice(&data[..len]);
        }
        // `Hc::control` non distingue stallo e silenzio: entrambi diventano Stall.
        let n = self.hc.control(self.d, s.request_type, s.request, s.value, s.index, len as u16).ok_or(XferError::Stall)?;
        if !s.is_in() {
            return Ok(len);
        }
        let n = n.min(len);
        data[..n].copy_from_slice(self.hc.ctrl_buf(n));
        Ok(n)
    }

    fn bulk_in(&mut self, ep: u8, data: &mut [u8]) -> Result<usize, XferError> {
        let len = data.len().min(self.buf.1);
        let n = self.bulk(ep, len)?.min(len);
        // SAFETY: memoria DMA di chi ha creato il `Port`, `buf.1` byte.
        unsafe { core::ptr::copy_nonoverlapping(self.buf.0 as *const u8, data.as_mut_ptr(), n) };
        Ok(n)
    }

    fn bulk_out(&mut self, ep: u8, data: &[u8]) -> Result<usize, XferError> {
        let len = data.len().min(self.buf.1);
        // SAFETY: come sopra.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), self.buf.0 as *mut u8, len) };
        self.bulk(ep, len)
    }

    fn reset_endpoint(&mut self, ep: u8) -> Result<(), XferError> {
        let (_, ring) = self.eps.as_ref().and_then(|e| e.iter().find(|e| e.0 == ep)).ok_or(XferError::Io)?;
        self.hc.reset_endpoint(self.d, dci(ep), ring).then_some(()).ok_or(XferError::Io)
    }

    fn uas(&mut self, jobs: &mut [Job]) -> Result<(), XferError> {
        self.run_uas(jobs)
    }

    fn uas_depth(&self) -> usize {
        self.uas.as_ref().map_or(1, |u| u.depth)
    }
}

/// I quattro tubi UAS accesi. Con i flussi ogni comando ha i suoi tre anelli (stato, dati in entrata, dati
/// in uscita), scelti dal numero del comando.
struct Uas {
    /// Comandi, stato, dati in entrata, dati in uscita.
    dci: [u32; 4],
    streams: bool,
    depth: usize,
    cmd: Ring,
    rings: [[Ring; 3]; DEPTH],
    /// Tabelle dei flussi, comandi e stati, poi gli anelli.
    mem: Dma,
}

const UAS_CMD: u64 = 0x400;
const UAS_STATUS: u64 = 0x800;
/// Bit 24-27 di `Hc::endpoints`: tabelle da 8 posti (lo 0 non si usa).
const UAS_FLOWS: u32 = 2;

impl Uas {
    /// `None`: SuperSpeed senza abbastanza flussi, o memoria finita. Si resta su Bulk-Only.
    fn new(hc: &Hc, d: &Dev, t: &Tubes, room: usize) -> Option<(Uas, [(u8, u32, u32, u32, u64); 4])> {
        let fast = d.path.speed >= 4;
        if fast && (t.streams() < DEPTH || hc.streams < 2 << UAS_FLOWS) {
            return None;
        }
        let mem = hc.pool.alloc(4)?;
        let page = |k: usize| mem.phys as usize + 0x1000 * (1 + k);
        let cmd = Ring::new(page(0));
        let rings: [[Ring; 3]; DEPTH] = core::array::from_fn(|k| core::array::from_fn(|j| Ring::new(page(1 + 3 * k + j))));
        for (k, r) in rings.iter().enumerate() {
            for (j, r) in r.iter().enumerate() {
                // Posto k + 1 della tabella j: l'anello, flusso primario (1 << 1), ciclo 1.
                let at = mem.phys as usize + 0x100 * j + 16 * (k + 1);
                // SAFETY: memoria DMA appena presa, tutta nostra.
                unsafe { core::ptr::write_volatile(at as *mut u64, r.base() as u64 | 1 << 1 | 1) };
            }
        }
        let e = |e: &haiku_usb::desc::Endpoint, kind: u32, j: usize| {
            let (flows, at) = if fast { (UAS_FLOWS << 24, mem.phys + 0x100 * j as u64) } else { (0, rings[0][j].base() as u64) };
            (e.addr, kind, e.max_packet as u32 | (e.ss_burst as u32) << 16 | flows, 0, at)
        };
        let c = &t.cmd;
        let eps = [
            (c.addr, 2, c.max_packet as u32 | (c.ss_burst as u32) << 16, 0, cmd.base() as u64),
            e(&t.status, 6, 0),
            e(&t.data_in, 6, 1),
            e(&t.data_out, 2, 2),
        ];
        let depth = if fast { DEPTH.min(room / JOB_MAX).max(1) } else { 1 };
        Some((Uas { dci: [dci(t.cmd.addr), dci(t.status.addr), dci(t.data_in.addr), dci(t.data_out.addr)], streams: fast, depth, cmd, rings, mem }, eps))
    }
}

/// Un comando in corso: i TRB dei suoi dati (con quanto finisce prima di ognuno) e quello dello stato.
#[derive(Clone, Copy, Default)]
struct Flight {
    data: [u64; 8],
    n: usize,
    /// 1 dati in entrata, 2 in uscita.
    dir: usize,
    len: usize,
    got: Option<usize>,
    status: u64,
    done: bool,
}

impl Flight {
    /// Mette in coda i dati del comando `k`, che stanno in `at`.
    fn arm(&mut self, hc: &Hc, slot: u8, u: &mut Uas, at: u64, flow: u32, k: usize) {
        self.n = self.len.div_ceil(TRB_MAX);
        for i in 0..self.n {
            let part = (self.len - i * TRB_MAX).min(TRB_MAX) as u32;
            let (left, tail) = if i + 1 < self.n { (31 << 17, CHAIN) } else { (0, IOC) };
            self.data[i] = u.rings[k][self.dir].push(at + (i * TRB_MAX) as u64, part | left, TRB_NORMAL << 10 | ISP | tail);
        }
        if self.n > 0 {
            hc.ring_db(slot, u.dci[1 + self.dir] | flow);
        }
    }
}

impl Port<'_> {
    fn run_uas(&mut self, jobs: &mut [Job]) -> Result<(), XferError> {
        let (buf, room, wait, slot) = (self.buf.0, self.buf.1, self.wait, self.d.slot);
        let u = self.uas.as_mut().ok_or(XferError::Io)?;
        if jobs.len() > u.depth {
            return Err(XferError::Io);
        }
        let each = room / u.depth;
        let streams = u.streams;
        let flow = |k: usize| if streams { (k as u32 + 1) << 16 } else { 0 };
        let mut fl = [Flight::default(); DEPTH];
        for (k, j) in jobs.iter().enumerate() {
            let at = buf + (k * each) as u64;
            let (dir, len) = match &j.data {
                Move::None => (0, 0),
                Move::In(b) => (1, b.len()),
                Move::Out(b) => (2, b.len()),
            };
            if len > each || len.div_ceil(TRB_MAX) > fl[k].data.len() {
                return Err(XferError::Io);
            }
            if let Move::Out(b) = &j.data {
                // SAFETY: memoria DMA di chi ha creato il `Port`, `each` byte per comando.
                unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), at as *mut u8, len) };
            }
            // Prima chi riceve, poi il comando: coi flussi il dispositivo trova già tutto pronto.
            let st = u.mem.phys + UAS_STATUS + (k * 128) as u64;
            fl[k].status = u.rings[k][0].push(st, STATUS_LEN as u32, TRB_NORMAL << 10 | ISP | IOC);
            self.hc.ring_db(slot, u.dci[1] | flow(k));
            (fl[k].dir, fl[k].len) = (dir, len);
            if streams {
                fl[k].arm(self.hc, slot, u, at, flow(k), k);
            }
            let iu = u.mem.phys + UAS_CMD + (k * 32) as u64;
            // SAFETY: come sopra, nella pagina dei comandi.
            unsafe { core::ptr::copy_nonoverlapping(j.cmd.as_ptr(), iu as *mut u8, j.cmd.len()) };
            u.cmd.push(iu, j.cmd.len() as u32, TRB_NORMAL << 10);
            self.hc.ring_db(slot, u.dci[0]);
        }
        let n = jobs.len();
        while fl[..n].iter().any(|f| !f.done) {
            let dci = u.dci;
            let e = self.hc.wait(wait, |e| e.kind() == EVT_TRANSFER && e.slot() == slot && dci.contains(&e.ep())).ok_or(XferError::Timeout)?;
            let short = (e.status & 0xFF_FFFF) as usize;
            match e.code() {
                1 | 13 => {}
                // Fermato da `cancel`: lo si sapeva.
                26..=28 => continue,
                6 => return Err(XferError::Stall),
                _ => return Err(XferError::Io),
            }
            if let Some(k) = fl[..n].iter().position(|f| f.status == e.param) {
                let at = u.mem.phys + UAS_STATUS + (k * 128) as u64;
                let len = STATUS_LEN.saturating_sub(short);
                // SAFETY: la pagina degli stati, 128 byte per comando.
                unsafe { core::ptr::copy_nonoverlapping(at as *const u8, jobs[k].status.as_mut_ptr(), len) };
                jobs[k].status_len = len;
                if !streams && Job::ready_only(&jobs[k].status[..len]) {
                    fl[k].status = u.rings[k][0].push(at, STATUS_LEN as u32, TRB_NORMAL << 10 | ISP | IOC);
                    self.hc.ring_db(slot, u.dci[1]);
                    // Senza flussi i dati si mettono in coda solo adesso: prima il disco non saprebbe di chi sono.
                    if fl[k].n == 0 {
                        fl[k].arm(self.hc, slot, u, buf + (k * each) as u64, 0, k);
                    }
                } else {
                    fl[k].done = true;
                }
            } else if let Some((f, i)) = fl[..n].iter_mut().find_map(|f| f.data[..f.n].iter().position(|&t| t == e.param).map(|i| (f, i))) {
                f.got.get_or_insert(((i + 1) * TRB_MAX).min(f.len).saturating_sub(short));
            }
        }
        for (k, j) in jobs.iter_mut().enumerate() {
            let f = fl[k];
            if f.n > 0 && f.got.is_none() {
                // Errore, o meno dati del previsto: nessuno riempirà più quei TRB.
                if !self.hc.cancel(self.d, u.dci[1 + f.dir], flow(k) >> 16, &u.rings[k][f.dir]) {
                    return Err(XferError::Io);
                }
            }
            j.got = f.got.unwrap_or(0);
            if let Move::In(b) = &mut j.data {
                let at = buf + (k * each) as u64;
                // SAFETY: come sopra; `got` non supera la lunghezza chiesta.
                unsafe { core::ptr::copy_nonoverlapping(at as *const u8, b.as_mut_ptr(), j.got.min(b.len())) };
            }
        }
        Ok(())
    }
}

/// Scoperta (sola lettura) e piano di un dispositivo appena indirizzato.
pub fn plan(hc: &mut Hc, d: &mut Dev) -> Option<(Box<Found>, Plan)> {
    let port = d.path;
    let mut p = Port::control(hc, d);
    let f = match discover::discover(&mut p) {
        Ok(f) => Box::new(f),
        Err(e) => {
            let _ = writeln!(Out, "[usb] porta {}: scoperta fallita ({:?}), dispositivo spento", port, e);
            return None;
        }
    };
    let cfg = f.config().ok()?;
    let plan = compose::compose(&f.dev, &cfg, AVAILABLE);
    let _ = writeln!(
        Out,
        "[usb] porta {}: {:04x}:{:04x} \"{}\", {} funzioni, richieste rifiutate {}",
        port,
        f.dev.vendor,
        f.dev.product,
        f.product.as_str(),
        plan.units().count(),
        f.refused
    );
    for u in plan.units() {
        let _ = write!(Out, "[usb] piano if {} {}: {} -", u.iface, u.function.name(), registry::status(&u.status));
        for s in u.steps() {
            let _ = write!(Out, " {}", haiku_usb::atom::get(s.atom).name);
        }
        let _ = writeln!(Out);
    }
    Some((f, plan))
}

/// Il piano ha una tastiera o un mouse boot completi.
pub fn has_boot_hid(plan: &Plan) -> bool {
    plan.ready().any(|u| matches!(u.class_atom(), Some(AtomId::HidBootKeyboard | AtomId::HidBootMouse)))
}

/// Il piano è di un hub: endpoint interrupt che dice quali porte sono cambiate.
pub fn hub(plan: &Plan) -> Option<haiku_usb::desc::Endpoint> {
    plan.ready().find(|u| u.class_atom() == Some(AtomId::Hub)).and_then(|u| u.ep(AtomId::InterruptIn))
}

/// Il piano ha una funzione video (la configura `uvc.rs`, con il suo parser).
pub fn has_video(plan: &Plan) -> bool {
    plan.units().any(|u| u.class_atom() == Some(AtomId::Video))
}

/// Il piano ha un disco che si sa leggere.
pub fn has_disk(plan: &Plan) -> bool {
    plan.ready().any(|u| u.has(AtomId::Scsi))
}

/// La fotocamera o il telefono (PTP) del piano, se c'è.
pub fn ptp(plan: &Plan) -> Option<&Unit> {
    plan.ready().find(|u| u.class_atom() == Some(AtomId::Ptp))
}

static HEADER: AtomicBool = AtomicBool::new(false);

/// Il blocco del registro sulla seriale, una riga `[usb-reg]` per riga di testo.
/// Persistenza su disco: non ancora (docs/atomic-protocols.md, §8).
pub fn record(f: &Found, plan: &Plan, caps: &[&str]) {
    if !HEADER.swap(true, Ordering::Relaxed) {
        let _ = writeln!(Out, "[usb-reg] {}", registry::HEADER);
    }
    let mut b = [0u8; 2048];
    let Some(n) = registry::write(f, plan, caps, &mut b) else { return };
    for line in core::str::from_utf8(&b[..n]).unwrap_or("").lines() {
        let _ = writeln!(Out, "[usb-reg] {}", line);
    }
}

/// Un'unità del dispositivo: un disco, o una fessura di un lettore di schede.
struct Slot {
    /// Numero mai riusato: un disco ricollegato, o una scheda nuova, ne ha uno nuovo.
    id: u32,
    lun: u8,
    /// `None`: nessuna scheda. Nasce in sola lettura: si scrive solo dopo `enable_write`.
    disk: Option<msc::Disk>,
    /// Una scheda che non si può usare: non la si riapre finché non si stacca il lettore.
    off: bool,
}

fn next_id() -> u32 {
    static ID: AtomicU32 = AtomicU32::new(0);
    ID.fetch_add(1, Ordering::Relaxed)
}

/// Un dispositivo di dischi USB acceso.
pub struct Msc {
    pub d: Dev,
    link: Link,
    bot: Option<Ends>,
    slots: Vec<Slot>,
    /// L'unità scelta con `pick`.
    cur: usize,
    /// Quando guardare se le schede sono cambiate.
    at: u64,
    /// 512 KB in UAS, 256 in Bulk-Only (meno se la memoria manca), allineati alla propria misura.
    buf: Dma,
    /// Produttore e prodotto.
    who: (u16, u16),
    /// Un trasferimento non è mai finito: il controller può ancora avere in coda i suoi pezzi, e
    /// riusare la memoria manderebbe al disco dati sbagliati. Da qui non si legge né si scrive più.
    dead: bool,
}

/// Gli anelli del trasporto.
enum Link {
    Bot([(u8, Ring); 2]),
    Uas(Box<Uas>),
}

impl Link {
    fn port<'a>(&'a mut self, hc: &'a mut Hc, d: &'a mut Dev, buf: &Dma, wait: u64) -> Port<'a> {
        let buf = (buf.phys, buf.len());
        match self {
            Link::Bot(e) => Port { hc, d, eps: Some(e), buf, wait, uas: None },
            Link::Uas(u) => Port { hc, d, eps: None, buf, wait, uas: Some(u) },
        }
    }
}

/// Dischi che in UAS si sono rotti: ricollegati, partono in Bulk-Only. Molti ponti USB-SATA sbagliano UAS.
static AVOID: [AtomicU32; 16] = [const { AtomicU32::new(0) }; 16];

fn who(id: (u16, u16)) -> u32 {
    (id.0 as u32) << 16 | id.1 as u32
}

fn avoid(id: (u16, u16)) {
    let id = who(id);
    if !AVOID.iter().any(|a| a.load(Ordering::Relaxed) == id) {
        if let Some(a) = AVOID.iter().find(|a| a.load(Ordering::Relaxed) == 0) {
            a.store(id, Ordering::Relaxed);
        }
    }
}

impl Msc {
    /// Le unità con qualcosa dentro: numero, byte per settore, settori.
    pub fn disks(&self) -> impl Iterator<Item = (u32, u32, u64)> + '_ {
        self.slots.iter().filter_map(|s| s.disk.as_ref().filter(|d| !d.gone).map(|d| (s.id, d.block_size, d.blocks)))
    }

    /// I prossimi `read` e `write` vanno all'unità `id`. Falso: qui non c'è.
    pub fn pick(&mut self, id: u32) -> bool {
        let k = self.slots.iter().position(|s| s.id == id && s.disk.is_some());
        self.cur = k.unwrap_or(self.cur);
        k.is_some()
    }

    /// Ogni due secondi: i supporti rimovibili sono ancora quelli? Un lettore di schede non avvisa.
    pub fn look(&mut self, hc: &mut Hc) {
        let now = crate::timer::now_us();
        if self.dead || now < self.at {
            return;
        }
        for k in 0..self.slots.len() {
            let mut p = self.link.port(hc, &mut self.d, &self.buf, WAIT_OPEN);
            let s = &mut self.slots[k];
            let r = match &mut s.disk {
                _ if s.off => continue,
                Some(d) if !d.info.removable => continue,
                Some(d) => d.check(&mut p).map(|same| {
                    if !same {
                        let _ = writeln!(Out, "[usb] fessura {}: scheda tolta", s.lun);
                        s.disk = None;
                    }
                }),
                None => open_lun(&mut p, self.bot, s.lun).map(|mut d| match greet(&mut p, &mut d, s.lun) {
                    Some(_) => (s.id, s.disk) = (next_id(), Some(d)),
                    None => s.off = true,
                }),
            };
            // Il resto vuol dire solo che la scheda non c'è, o non è ancora pronta.
            if matches!(r, Err(msc::Error::Xfer(XferError::Timeout))) {
                self.dead = true;
                let _ = writeln!(Out, "[usb] il lettore di schede non risponde più");
                break;
            }
        }
        // Dal momento in cui si è finito: un lettore lento non si prende tutto il tempo.
        self.at = crate::timer::now_us() + LOOK;
    }

    /// Un lavoro sul disco, se `len` byte da `lba` ci stanno.
    fn run<R>(&mut self, hc: &mut Hc, lba: u64, len: usize, f: impl FnOnce(&mut msc::Disk, &mut Port, usize) -> Result<R, msc::Error>) -> Result<R, msc::Error> {
        let disk = self.slots[self.cur].disk.as_mut().ok_or(msc::Error::Changed)?;
        let ss = disk.block_size as usize;
        let end = lba.checked_add((len / ss) as u64).ok_or(msc::Error::Short)?;
        if self.dead || len % ss != 0 || end > disk.blocks {
            return Err(msc::Error::Short);
        }
        let fast = matches!(self.link, Link::Uas(_));
        let mut p = self.link.port(hc, &mut self.d, &self.buf, WAIT_DISK);
        let max = self.buf.len() / p.uas_depth();
        let r = f(disk, &mut p, max);
        // In UAS un errore del trasporto lascia comandi a metà di cui non si sa niente.
        self.dead = match r {
            Err(msc::Error::Xfer(XferError::Timeout)) => true,
            Err(msc::Error::Xfer(_) | msc::Error::Phase) => fast,
            _ => false,
        };
        if self.dead && fast {
            avoid(self.who);
        }
        r
    }

    /// Legge `out` (settori interi) da `lba`.
    pub fn read(&mut self, hc: &mut Hc, lba: u64, out: &mut [u8]) -> Result<(), msc::Error> {
        self.run(hc, lba, out.len(), |disk, p, max| disk.transfer(p, lba, msc::Data::In(out), max))
    }

    /// Scrive `data` (settori interi) da `lba`. Prima serve `enable_write`.
    pub fn write(&mut self, hc: &mut Hc, lba: u64, data: &[u8]) -> Result<(), msc::Error> {
        self.run(hc, lba, data.len(), |disk, p, max| disk.transfer(p, lba, msc::Data::Out(data), max))
    }

    /// Ciò che è scritto passa dalla cache del disco al supporto.
    pub fn flush(&mut self, hc: &mut Hc) -> Result<(), msc::Error> {
        self.run(hc, 0, 0, |disk, p, _| disk.flush(p))
    }

    /// Permette di scrivere, se il disco non è protetto.
    pub fn enable_write(&mut self, hc: &mut Hc) -> bool {
        self.run(hc, 0, 0, |disk, p, _| Ok(disk.enable_write(p))).unwrap_or(false)
    }
}

/// Attiva le funzioni che non sono HID né video: mass storage (apre il disco, legge il
/// settore 0) e grezzo (solo elenco degli endpoint), poi scrive il registro. Rende il disco
/// acceso; senza un disco spegne il dispositivo.
pub fn activate(hc: &mut Hc, mut d: Dev, f: &Found, plan: &Plan) -> Option<Msc> {
    let mut text = [0u8; 96];
    let mut open = None;
    for u in plan.ready() {
        match u.class_atom() {
            // Un solo disco per dispositivo (i suoi anelli sono quelli di `EP_RING`).
            Some(AtomId::Scsi | AtomId::MscBot | AtomId::Uas) if open.is_none() => open = mass_storage(hc, &mut d, f, u, &mut text),
            Some(AtomId::Raw) => {
                let _ = write!(Out, "[usb] if {} grezzo ({}): endpoint", u.iface, u.function.name());
                for s in u.steps() {
                    if let Some(e) = s.ep {
                        let _ = write!(Out, " {:02x} {:?} {}", e.addr, e.transfer(), e.packet());
                    }
                }
                let _ = writeln!(Out, ", nessun significato assegnato");
            }
            _ => {}
        }
    }
    let Some((link, bot, slots, buf, n)) = open else {
        record(f, plan, &[]);
        hc.disable(d);
        return None;
    };
    record(f, plan, &[core::str::from_utf8(&text[..n]).unwrap_or("")]);
    Some(Msc { d, link, bot, slots, cur: 0, at: crate::timer::now_us() + LOOK, buf, who: (f.dev.vendor, f.dev.product), dead: false })
}

/// Interfaccia, endpoint in entrata e in uscita di un disco Bulk-Only.
type Ends = (u8, u8, u8);
type Open = (Link, Option<Ends>, Vec<Slot>, Dma, usize);

/// L'unità `lun`, una volta sola e senza aspettare. In UAS si usa soltanto la prima.
fn open_lun(p: &mut Port, bot: Option<Ends>, lun: u8) -> Result<msc::Disk, msc::Error> {
    match bot {
        Some((iface, i, o)) => msc::open_lun(p, iface, i, o, lun, lun),
        None => msc::open_uas(p),
    }
}

/// Apre le unità fino a `last`. Un lettore vuoto è buono lo stesso: la scheda può arrivare dopo. Una
/// chiavetta vera può metterci un paio di secondi a essere pronta.
fn slots(p: &mut Port, bot: Option<Ends>, last: u8) -> Option<Vec<Slot>> {
    let mut v = Vec::new();
    for lun in 0..=last {
        let mut r = open_lun(p, bot, lun);
        for _ in 0..if last == 0 { 9 } else { 0 } {
            if !matches!(r, Err(msc::Error::NotReady)) {
                break;
            }
            crate::blkdev::wait_until(200_000, || false);
            r = open_lun(p, bot, lun);
        }
        let disk = match r {
            Ok(d) => Some(d),
            Err(msc::Error::NotReady | msc::Error::Failed(Some((2, msc::NO_MEDIUM, _)))) => {
                let _ = writeln!(Out, "[usb] fessura {}: vuota", lun);
                None
            }
            Err(e) => {
                let _ = writeln!(Out, "[usb] mass storage: apertura fallita ({:?})", e);
                if matches!(e, msc::Error::Xfer(_)) {
                    break; // il trasporto non va: chiedere alle altre fa solo perdere secondi
                }
                continue;
            }
        };
        v.push(Slot { id: next_id(), lun, disk, off: false });
    }
    (!v.is_empty()).then_some(v)
}

fn open_uas(hc: &mut Hc, d: &mut Dev, config: u8, t: &Tubes) -> Option<(Link, Option<Ends>, Vec<Slot>, Dma)> {
    let buf = hc.pool.alloc(7).or_else(|| hc.pool.alloc(5))?;
    let (mut u, eps) = Uas::new(hc, d, t, buf.len())?;
    let ok = hc.configure(d, config, &eps) && (t.alt == 0 || hc.control(d, 0x01, 0x0B, t.alt as u16, t.iface as u16, 0).is_some());
    let v = if ok {
        let mut p = Port { hc: &mut *hc, d: &mut *d, eps: None, buf: (buf.phys, buf.len()), wait: WAIT_OPEN, uas: Some(&mut u) };
        slots(&mut p, None, 0)
    } else {
        None
    };
    if v.is_none() {
        // I tubi si spengono prima di liberare la loro memoria.
        hc.endpoints(d, &[], &eps.map(|e| e.0));
    }
    Some((Link::Uas(Box::new(u)), None, v?, buf))
}

fn open_bot(hc: &mut Hc, d: &mut Dev, config: u8, i: &haiku_usb::desc::Interface) -> Option<(Link, Option<Ends>, Vec<Slot>, Dma)> {
    use haiku_usb::desc::Transfer;
    if i.proto != 0x50 {
        return None;
    }
    let (n, o) = (i.find(Transfer::Bulk, true)?, i.find(Transfer::Bulk, false)?);
    let mut eps = [(n.addr, Ring::new(d.at(EP_RING[0]))), (o.addr, Ring::new(d.at(EP_RING[1])))];
    let w = |e: &haiku_usb::desc::Endpoint| e.max_packet as u32 | (e.ss_burst as u32) << 16;
    let add = [(n.addr, 6, w(&n), 0, eps[0].1.base() as u64), (o.addr, 2, w(&o), 0, eps[1].1.base() as u64)];
    if !hc.configure(d, config, &add) {
        let _ = writeln!(Out, "[usb] mass storage: configurazione degli endpoint fallita");
        return None;
    }
    let Some(buf) = hc.pool.alloc(6).or_else(|| hc.pool.alloc(4)) else {
        let _ = writeln!(Out, "[usb] mass storage: memoria DMA insufficiente");
        return None;
    };
    let mut p = Port { hc, d, eps: Some(&mut eps), buf: (buf.phys, buf.len()), wait: WAIT_OPEN, uas: None };
    let last = msc::max_lun(&mut p, i.number);
    let bot = Some((i.number, n.addr, o.addr));
    let v = slots(&mut p, bot, last)?;
    Some((Link::Bot(eps), bot, v, buf))
}

/// Apre il dispositivo e si presenta a ogni disco. In `text` la riga di capacità per il registro.
fn mass_storage(hc: &mut Hc, d: &mut Dev, f: &Found, u: &Unit, text: &mut [u8; 96]) -> Option<Open> {
    let config = f.config().ok()?;
    let id = (f.dev.vendor, f.dev.product);
    let tubes = Tubes::find(&config, u.iface).filter(|_| !AVOID.iter().any(|a| a.load(Ordering::Relaxed) == who(id)));
    let mut open = tubes.and_then(|t| open_uas(hc, d, config.value, &t));
    if open.is_none() {
        if tubes.is_some() {
            let _ = writeln!(Out, "[usb] UAS non parte: si prova Bulk-Only");
        }
        open = open_bot(hc, d, config.value, config.get(u.iface, 0)?);
    }
    let (mut link, bot, mut v, buf) = open?;
    if let Link::Uas(u) = &link {
        let _ = writeln!(Out, "[usb] UAS: {} comandi insieme{}", u.depth, if u.streams { ", con flussi" } else { "" });
    }
    let mut p = link.port(hc, d, &buf, WAIT_OPEN);
    let mut n = 0;
    for x in &mut v {
        let Some(disk) = &mut x.disk else { continue };
        let Some(np) = greet(&mut p, disk, x.lun) else {
            (x.disk, x.off) = (None, true);
            continue;
        };
        if n == 0 {
            let mut w = Cur { b: &mut *text, n: 0 };
            let _ = write!(w, "blocchi {}x{} vpd {}", disk.blocks, disk.block_size, np);
            n = w.n;
        }
    }
    v.iter().any(|x| !x.off).then_some((link, bot, v, buf, n))
}

/// Nome, misura e settore 0 di un disco appena aperto, per il registro. Rende quante pagine VPD ha;
/// `None`: non si può usare.
fn greet(p: &mut Port, disk: &mut msc::Disk, lun: u8) -> Option<usize> {
    let _ = writeln!(
        Out,
        "[usb] disco USB: \"{}\" \"{}\", {} blocchi da {} byte, unità {}",
        msc::ascii(&disk.info.vendor),
        msc::ascii(&disk.info.product),
        disk.blocks,
        disk.block_size,
        lun
    );
    let mut pages = [0u8; 16];
    let np = disk.vpd_pages(p, &mut pages);
    let mut s = [0u8; 4096];
    let bs = disk.block_size as usize;
    if bs > s.len() {
        let _ = writeln!(Out, "[usb] disco USB: settori da {} byte, troppo grandi", bs);
        return None;
    }
    match disk.read(p, 0, &mut s[..bs]) {
        Ok(_) if s[510] == 0x55 && s[511] == 0xAA => {
            // Etichetta OEM del settore di avvio (byte 3..11), se è testo.
            let _ = writeln!(Out, "[usb] disco USB: settore 0 letto, firma 0x55AA presente, etichetta {}", msc::ascii(&s[3..11]));
        }
        Ok(_) => {
            let _ = writeln!(Out, "[usb] disco USB: settore 0 letto, senza firma 0x55AA");
        }
        Err(e) => {
            let _ = writeln!(Out, "[usb] disco USB: lettura del settore 0 fallita ({:?})", e);
        }
    }
    Some(np)
}

struct Cur<'a> {
    b: &'a mut [u8; 96],
    n: usize,
}

impl Write for Cur<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let s = s.as_bytes();
        let end = (self.n + s.len()).min(self.b.len());
        self.b[self.n..end].copy_from_slice(&s[..end - self.n]);
        self.n = end;
        Ok(())
    }
}
