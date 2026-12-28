//! Atomi di protocollo USB sul kernel x86-64 (docs/atomic-protocols.md). Qui solo I/O: i tubi di un
//! dispositivo xHCI (`Port`, che implementa `haiku_usb::pipe::Pipes`). Scoperta, piano, mass
//! storage e registro sono nel crate `haiku-usb`. `usbhid.rs` chiama `plan` per ogni dispositivo:
//! tastiera e mouse boot partono solo se il piano li dà completi; mass storage e grezzo li attiva
//! `activate`. Un disco USB resta acceso (`Msc`, lo tiene `usbhid.rs`): si scrive solo dopo
//! `Msc::enable_write`, e i suoi file li tiene `usbvol.rs`. Gli hub li tiene `usbhid.rs`.
use alloc::boxed::Box;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use haiku_usb::atom::AtomId;
use haiku_usb::compose::{self, Plan, Unit};
use haiku_usb::discover::{self, Found};
use haiku_usb::pipe::{Pipes, XferError};
use haiku_usb::setup::Setup;
use haiku_usb::{msc, registry};

use crate::blkdev::Dma;
use crate::xhci::{Dev, Hc, Ring, CHAIN, EP_RING, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

/// Atomi che questo kernel sa eseguire. Mancano (e quindi restano spenti, fail closed):
/// hid-report (report protocol), cdc-acm (codice nel crate, mai provato qui), trasporto in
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
    AtomId::MscBot,
    AtomId::Scsi,
    AtomId::Video,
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
}

/// Un TRB non attraversa un confine di 64 KB.
const TRB_MAX: usize = 64 << 10;
/// Alla scoperta un dispositivo muto non deve fermare la scrivania; a disco aperto invece una
/// chiavetta che riordina la sua memoria può tacere per secondi.
const WAIT_OPEN: u64 = 2_000_000;
const WAIT_DISK: u64 = 10_000_000;

fn dci(ep: u8) -> u32 {
    2 * (ep & 0xF) as u32 + (ep >> 7) as u32
}

impl<'a> Port<'a> {
    /// Solo le richieste di controllo (schede di rete: i dati li muove `usbnet.rs`).
    pub fn control(hc: &'a mut Hc, d: &'a mut Dev) -> Port<'a> {
        Port { hc, d, eps: None, buf: (0, 0), wait: WAIT_OPEN }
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

/// Un disco USB acceso. `msc::Disk` nasce in sola lettura: si scrive solo dopo `enable_write`.
pub struct Msc {
    pub d: Dev,
    /// Numero mai riusato: un disco staccato e ricollegato ne ha uno nuovo.
    pub id: u32,
    eps: [(u8, Ring); 2],
    disk: msc::Disk,
    /// 256 KB (64 se la memoria manca), allineati alla propria misura.
    buf: Dma,
    /// Un trasferimento non è mai finito: il controller può ancora avere in coda i suoi pezzi, e
    /// riusare la memoria manderebbe al disco dati sbagliati. Da qui non si legge né si scrive più.
    dead: bool,
}

impl Msc {
    pub fn sector_size(&self) -> u32 {
        self.disk.block_size
    }
    pub fn sectors(&self) -> u64 {
        self.disk.blocks
    }

    /// Un comando su `len` byte da `lba`, se stanno nel disco.
    fn run<R>(&mut self, hc: &mut Hc, lba: u64, len: usize, f: impl FnOnce(&mut msc::Disk, &mut Port, usize) -> Result<R, msc::Error>) -> Result<R, msc::Error> {
        let ss = self.disk.block_size as usize;
        let end = lba.checked_add((len / ss) as u64).ok_or(msc::Error::Short)?;
        // READ(10) e WRITE(10) indirizzano 2^32 settori: oltre i 2 TB (con settori da 512) niente.
        if self.dead || len % ss != 0 || end > self.disk.blocks || end > u32::MAX as u64 {
            return Err(msc::Error::Short);
        }
        let mut p = Port { hc, d: &mut self.d, eps: Some(&mut self.eps), buf: (self.buf.phys, self.buf.len()), wait: WAIT_DISK };
        let r = f(&mut self.disk, &mut p, self.buf.len());
        self.dead = matches!(r, Err(msc::Error::Xfer(XferError::Timeout)));
        r
    }

    /// Legge `out` (settori interi) da `lba`.
    pub fn read(&mut self, hc: &mut Hc, lba: u64, out: &mut [u8]) -> Result<(), msc::Error> {
        self.run(hc, lba, out.len(), |disk, p, max| {
            let step = (max / disk.block_size as usize) as u32;
            out.chunks_mut(max).zip(0u32..).try_for_each(|(b, k)| disk.read(p, lba as u32 + k * step, b).map(|_| ()))
        })
    }

    /// Scrive `data` (settori interi) da `lba`. Prima serve `enable_write`.
    pub fn write(&mut self, hc: &mut Hc, lba: u64, data: &[u8]) -> Result<(), msc::Error> {
        self.run(hc, lba, data.len(), |disk, p, max| {
            let step = (max / disk.block_size as usize) as u32;
            data.chunks(max).zip(0u32..).try_for_each(|(b, k)| disk.write(p, lba as u32 + k * step, b))
        })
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
            Some(AtomId::Scsi) | Some(AtomId::MscBot) if open.is_none() => open = mass_storage(hc, &mut d, f, u, &mut text),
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
    let Some((eps, disk, buf, n)) = open else {
        record(f, plan, &[]);
        hc.disable(d);
        return None;
    };
    record(f, plan, &[core::str::from_utf8(&text[..n]).unwrap_or("")]);
    static ID: AtomicU32 = AtomicU32::new(0);
    Some(Msc { d, id: ID.fetch_add(1, Ordering::Relaxed), eps, disk, buf, dead: false })
}

type Open = ([(u8, Ring); 2], msc::Disk, Dma, usize);

/// Apre il disco e ne legge il settore 0. In `text` la riga di capacità per il registro.
fn mass_storage(hc: &mut Hc, d: &mut Dev, f: &Found, u: &Unit, text: &mut [u8; 96]) -> Option<Open> {
    let (i, o) = (u.ep(AtomId::BulkIn)?, u.ep(AtomId::BulkOut)?);
    let mut eps = [(i.addr, Ring::new(d.at(EP_RING[0]))), (o.addr, Ring::new(d.at(EP_RING[1])))];
    let cfg = f.config().ok()?.value;
    let add = [(i.addr, 6, i.max_packet as u32 | (i.ss_burst as u32) << 16, 0, eps[0].1.base() as u64), (o.addr, 2, o.max_packet as u32 | (o.ss_burst as u32) << 16, 0, eps[1].1.base() as u64)];
    if !hc.configure(d, cfg, &add) {
        let _ = writeln!(Out, "[usb] mass storage: configurazione degli endpoint fallita");
        return None;
    }
    let Some(buf) = hc.pool.alloc(4) else {
        let _ = writeln!(Out, "[usb] mass storage: memoria DMA insufficiente");
        return None;
    };
    let mut p = Port { hc, d, eps: Some(&mut eps), buf: (buf.phys, buf.len()), wait: WAIT_OPEN };
    // Una chiavetta vera può metterci un paio di secondi a essere pronta.
    let mut tries = 0;
    let mut disk = loop {
        match msc::open(&mut p, u.iface, i.addr, o.addr) {
            Ok(k) => break k,
            Err(msc::Error::NotReady) if tries < 10 => {
                tries += 1;
                crate::blkdev::wait_until(200_000, || false);
            }
            Err(e) => {
                let _ = writeln!(Out, "[usb] mass storage: apertura fallita ({:?})", e);
                return None;
            }
        }
    };
    let _ = writeln!(
        Out,
        "[usb] disco USB: \"{}\" \"{}\", {} blocchi da {} byte, LUN max {}",
        msc::ascii(&disk.info.vendor),
        msc::ascii(&disk.info.product),
        disk.blocks,
        disk.block_size,
        disk.max_lun
    );
    let mut pages = [0u8; 16];
    let np = disk.vpd_pages(&mut p, &mut pages);
    let mut s = [0u8; 4096];
    let bs = disk.block_size as usize;
    if bs > s.len() {
        let _ = writeln!(Out, "[usb] disco USB: settori da {} byte, troppo grandi", bs);
        return None;
    }
    match disk.read(&mut p, 0, &mut s[..bs]) {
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
    let mut w = Cur { b: text, n: 0 };
    let _ = write!(w, "blocchi {}x{} vpd {}", disk.blocks, disk.block_size, np);
    let n = w.n;
    Some((eps, disk, buf, n))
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
