//! Atomi di protocollo USB sul kernel x86-64 (docs/atomic-protocols.md). Qui solo I/O: i tubi di un
//! dispositivo xHCI (`Port`, che implementa `haiku_usb::pipe::Pipes`). Scoperta, piano, mass
//! storage e registro sono nel crate `haiku-usb`. `usbhid.rs` chiama `plan` per ogni dispositivo:
//! tastiera e mouse boot partono solo se il piano li dà completi; mass storage e grezzo li attiva
//! `activate`. Il disco USB resta acceso (`Msc`, tenuto dall'host in `usbhid.rs`) e entra nel
//! registro dei dischi come `usb0` (`UsbBlock`), **in sola lettura** e mai al file system di
//! sistema. Gli hub USB 2 li apre `open_hub`; `usbhid.rs` cerca poi i dispositivi a valle.
use alloc::boxed::Box;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, Ordering};

use haiku_usb::atom::AtomId;
use haiku_usb::compose::{self, Plan, Unit};
use haiku_usb::discover::{self, Found};
use haiku_usb::pipe::{Pipes, XferError};
use haiku_usb::setup::Setup;
use haiku_usb::{hub, msc, registry};

use haiku_blk::{Block, Error as BlkError, Info, Kind, Text, Tuning};

use crate::blkdev::Dma;
use crate::xhci::{Dev, Hc, Ring, DEV_BUF, EP_RING, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

/// Atomi che questo kernel sa eseguire. Mancano (e quindi restano spenti, fail closed):
/// hid-report (report protocol) e cdc-acm (codice nel crate, mai provato qui), audio,
/// trasporti in uscita interrupt/isocrono.
pub const AVAILABLE: &[AtomId] = &[
    AtomId::Control,
    AtomId::BulkIn,
    AtomId::BulkOut,
    AtomId::InterruptIn,
    AtomId::IsoIn,
    AtomId::HidDesc,
    AtomId::BootSubclass,
    AtomId::HidBootKeyboard,
    AtomId::HidBootMouse,
    AtomId::MscBot,
    AtomId::Scsi,
    AtomId::Hub,
    AtomId::Video,
    AtomId::Raw,
];

/// Spazio per i dati bulk nella memoria del dispositivo (da `DEV_BUF` all'anello di EP0).
const BULK_BUF: usize = 2048;

struct Out;

impl Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        crate::console::puts(s);
        Ok(())
    }
}

/// Byte per comando di lettura del disco: un TRB, buffer DMA da 64 KB allineato a 64 KB.
const DISK_BUF: usize = 64 * 1024;

/// Tubi di un dispositivo indirizzato: EP0 e, per il disco, due endpoint bulk con i loro anelli.
pub struct Port<'a> {
    hc: &'a mut Hc,
    d: &'a mut Dev,
    /// Indirizzi bulk IN e OUT con i loro anelli (nessuno durante la scoperta).
    eps: Option<([u8; 2], &'a mut [Ring; 2])>,
    /// Buffer dei dati bulk: indirizzo fisico e byte.
    buf: (u64, usize),
}

fn dci(ep: u8) -> u32 {
    2 * (ep & 0xF) as u32 + (ep >> 7) as u32
}

impl Port<'_> {
    fn ring(&mut self, ep: u8) -> Option<&mut Ring> {
        let (addrs, rings) = self.eps.as_mut()?;
        let k = addrs.iter().position(|&a| a == ep)?;
        Some(&mut rings[k])
    }

    fn bulk(&mut self, ep: u8, len: usize) -> Result<usize, XferError> {
        let buf = self.buf.0;
        let (slot, target) = (self.d.slot, dci(ep));
        let ring = self.ring(ep).ok_or(XferError::Io)?;
        ring.push(buf, len as u32, TRB_NORMAL << 10 | ISP | IOC);
        self.hc.ring_db(slot, target);
        let e = self
            .hc
            .wait(2_000_000, |e| e.kind() == EVT_TRANSFER && e.slot() == slot && e.ep() == target)
            .ok_or(XferError::Timeout)?;
        match e.code() {
            1 | 13 => Ok(len.saturating_sub((e.status & 0xFF_FFFF) as usize)),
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
        // SAFETY: memoria DMA del buffer bulk, `self.buf.1` byte.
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
        let target = dci(ep);
        let Some(ring) = self.ring(ep) else { return Err(XferError::Io) };
        let ring: *const Ring = ring;
        // SAFETY: l'anello resta in `self.eps`; `reset_endpoint` ne legge solo la posizione.
        if self.hc.reset_endpoint(self.d, target, unsafe { &*ring }) {
            Ok(())
        } else {
            Err(XferError::Io)
        }
    }
}

/// Scoperta (sola lettura) e piano di un dispositivo appena indirizzato. `port` è il suo posto per
/// il log: la porta del controller, poi quelle degli hub (es. "5.2").
pub fn plan(hc: &mut Hc, d: &mut Dev, port: &str) -> Option<(Box<Found>, Plan)> {
    let buf = (d.at(DEV_BUF) as u64, BULK_BUF);
    let mut p = Port { hc, d, eps: None, buf };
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

/// Il piano ha una funzione video (la configura `uvc.rs`, con il suo parser).
pub fn has_video(plan: &Plan) -> bool {
    plan.units().any(|u| u.class_atom() == Some(AtomId::Video))
}

/// Il piano ha un hub completo.
pub fn has_hub(plan: &Plan) -> bool {
    plan.ready().any(|u| u.class_atom() == Some(AtomId::Hub))
}

fn wait_ms(ms: u32) {
    crate::blkdev::wait_until(ms as u64 * 1000, || false);
}

/// Configura l'hub, accende le porte e lo dichiara al controller. Porte da guardare. L'endpoint
/// delle notifiche non si apre: i dispositivi si cercano solo all'avvio, come sulle porte del
/// controller.
pub fn open_hub(hc: &mut Hc, mut d: Dev, f: &Found, plan: &Plan) -> Option<(Dev, u8)> {
    let mut run = || {
        if !hc.configure(&mut d, f.config().ok()?.value, &[]) {
            return None;
        }
        let high = hc.place(&d).speed == hub::HIGH;
        let desc = hub::open(&mut Port { hc: &mut *hc, d: &mut d, eps: None, buf: (0, 0) }, &mut wait_ms).ok()?;
        let ttt = if high { (desc.characteristics >> 5 & 3) as u8 } else { 0 };
        hc.set_hub(&d, desc.ports, ttt).then_some(desc)
    };
    let Some(h) = run() else {
        let _ = writeln!(Out, "[usb] hub: apertura fallita, resta spento");
        record(f, plan, &[]);
        hc.disable(d);
        return None;
    };
    let mut text = [0u8; 96];
    let mut w = Cur { b: &mut text, n: 0 };
    let _ = write!(w, "porte {}", h.ports);
    let n = w.n;
    record(f, plan, &[core::str::from_utf8(&text[..n]).unwrap_or("")]);
    Some((d, h.ports.min(hub::MAX_PORTS)))
}

/// Dispositivo sulla porta `port` dell'hub `h`: reset, posizione, indirizzo. `None` = porta vuota,
/// o dispositivo che non risponde (con una riga nel log). `label` è il suo posto.
pub fn hub_child(hc: &mut Hc, h: &mut Dev, port: u8, label: &str) -> Option<Dev> {
    let r = hub::reset_port(&mut Port { hc: &mut *hc, d: &mut *h, eps: None, buf: (0, 0) }, port, &mut wait_ms);
    let speed = match r {
        Ok(s) => s?,
        Err(e) => {
            let _ = writeln!(Out, "[usb] porta {}: reset fallito ({:?})", label, e);
            return None;
        }
    };
    let up = hc.place(h);
    let Some(route) = hub::child_route(up.route, hub::tier(up.route), port) else {
        let _ = writeln!(Out, "[usb] porta {}: troppi hub in fila, dispositivo spento", label);
        return None;
    };
    let tt = hub::child_tt(h.slot, up.speed, up.tt, port, speed);
    let d = hc.address_at(crate::xhci::Place { root: up.root, route, speed, tt });
    if d.is_none() {
        let _ = writeln!(Out, "[usb] porta {}: il dispositivo non prende l'indirizzo", label);
    }
    d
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

/// Un disco USB acceso: dispositivo, anelli bulk, stato SCSI, buffer DMA dei dati.
pub struct Msc {
    pub d: Dev,
    rings: [Ring; 2],
    eps: [u8; 2],
    disk: msc::Disk,
    buf: Dma,
    pub info: Info,
}

impl Msc {
    /// Legge `out.len()` byte (multipli del settore) da `lba`, a comandi da 64 KB.
    pub fn read(&mut self, hc: &mut Hc, lba: u64, out: &mut [u8]) -> Result<(), BlkError> {
        let ss = self.disk.block_size as usize;
        if out.len() % ss != 0 {
            return Err(BlkError::Misaligned);
        }
        if lba + (out.len() / ss) as u64 > self.disk.blocks || lba + (out.len() / ss) as u64 > u32::MAX as u64 {
            return Err(BlkError::OutOfRange);
        }
        let Msc { d, rings, eps, disk, buf, .. } = self;
        let mut p = Port { hc, d, eps: Some((*eps, rings)), buf: (buf.phys, buf.len()) };
        let step = (DISK_BUF / ss).max(1) * ss;
        for (k, chunk) in out.chunks_mut(step).enumerate() {
            let at = lba + (k * step / ss) as u64;
            disk.read(&mut p, at as u32, chunk).map_err(|e| match e {
                msc::Error::Xfer(XferError::Timeout) => BlkError::Timeout,
                msc::Error::Failed(Some((key, asc, _))) => BlkError::Device((key as u16) << 8 | asc as u16),
                msc::Error::Short => BlkError::OutOfRange,
                _ => BlkError::Device(0xFFFF),
            })?;
        }
        Ok(())
    }
}

/// Il disco USB nel registro dei dischi: rimanda le letture all'host che lo tiene (`usbhid`).
pub struct UsbBlock {
    host: usize,
    idx: usize,
    info: Info,
}

impl UsbBlock {
    pub fn new(host: usize, idx: usize, m: &Msc) -> UsbBlock {
        UsbBlock { host, idx, info: m.info }
    }
}

impl Block for UsbBlock {
    fn info(&self) -> &Info {
        &self.info
    }
    fn tuning(&self) -> Tuning {
        Tuning { depth: 1, req_bytes: DISK_BUF as u32 }
    }
    fn set_tuning(&mut self, _: Tuning) {}
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        crate::usbhid::with_disk(self.host, self.idx, |hc, m| m.read(hc, lba, buf)).unwrap_or(Err(BlkError::Controller))
    }
    /// Sola lettura: scrivere su un disco USB richiede un'attivazione esplicita, che non c'è.
    fn write(&mut self, _: u64, _: &[u8]) -> Result<(), BlkError> {
        Err(BlkError::ReadOnly)
    }
    fn flush(&mut self) -> Result<(), BlkError> {
        Ok(())
    }
}

/// Attiva le funzioni che non sono HID né video: mass storage (apre il disco, legge il
/// settore 0) e grezzo (solo elenco degli endpoint), poi scrive il registro. Rende il disco
/// acceso se c'è; altrimenti spegne il dispositivo.
pub fn activate(hc: &mut Hc, mut d: Dev, f: &Found, plan: &Plan) -> Option<Msc> {
    let mut text = [0u8; 96];
    let mut cap = 0;
    let mut parts = None;
    for u in plan.ready() {
        match u.class_atom() {
            // Un solo disco per dispositivo (i suoi anelli sono quelli di `EP_RING`).
            Some(AtomId::Scsi) | Some(AtomId::MscBot) if parts.is_none() => {
                if let Some((p, n)) = mass_storage(hc, &mut d, f, u, &mut text) {
                    parts = Some(p);
                    cap = n;
                }
            }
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
    match core::str::from_utf8(&text[..cap]) {
        Ok(t) if cap > 0 => record(f, plan, &[t]),
        _ => record(f, plan, &[]),
    }
    match parts {
        Some((rings, eps, disk, buf, info)) => Some(Msc { d, rings, eps, disk, buf, info }),
        None => {
            hc.disable(d);
            None
        }
    }
}

type Parts = ([Ring; 2], [u8; 2], msc::Disk, Dma, Info);

/// Apre il disco e legge il settore 0. Scrive in `text` la riga di capacità per il registro.
fn mass_storage(hc: &mut Hc, d: &mut Dev, f: &Found, u: &Unit, text: &mut [u8; 96]) -> Option<(Parts, usize)> {
    let (i, o) = (u.ep(AtomId::BulkIn)?, u.ep(AtomId::BulkOut)?);
    let mut rings = [Ring::new(d.at(EP_RING[0])), Ring::new(d.at(EP_RING[1]))];
    let cfg = f.config().ok()?.value;
    let eps = [(i.addr, 6, i.max_packet as u32, 0, rings[0].base() as u64), (o.addr, 2, o.max_packet as u32, 0, rings[1].base() as u64)];
    if !hc.configure(d, cfg, &eps) {
        let _ = writeln!(Out, "[usb] mass storage: configurazione degli endpoint fallita");
        return None;
    }
    // 16 pagine dal buddy: 64 KB allineati a 64 KB, un TRB non attraversa il confine.
    let Some(buf) = Dma::new(4) else {
        let _ = writeln!(Out, "[usb] mass storage: memoria DMA insufficiente");
        return None;
    };
    let addrs = [i.addr, o.addr];
    let mut p = Port { hc, d, eps: Some((addrs, &mut rings)), buf: (buf.phys, buf.len()) };
    let mut disk = match msc::open(&mut p, u.iface, i.addr, o.addr) {
        Ok(k) => k,
        Err(e) => {
            let _ = writeln!(Out, "[usb] mass storage: apertura fallita ({:?})", e);
            return None;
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
        let _ = writeln!(Out, "[usb] disco USB: settore da {} byte, oltre il previsto", bs);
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
    // Modello "vendor prodotto" dall'INQUIRY, serie dal descrittore stringa.
    let mut model = [b' '; 25];
    model[..8].copy_from_slice(&disk.info.vendor);
    model[9..].copy_from_slice(&disk.info.product);
    let info = Info {
        kind: Kind::Usb,
        sectors: disk.blocks,
        sector_size: disk.block_size,
        max_depth: 1,
        max_req: DISK_BUF as u32,
        model: Text::from_ascii(&model),
        serial: Text::from_ascii(f.serial.as_str().as_bytes()),
        rotational: None,
        trim: false,
        trim_zeroes: false,
    };
    // `buf` va con il disco: la sua memoria vive quanto `Msc`.
    Some(((rings, addrs, disk, buf, info), n))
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
