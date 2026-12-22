//! Atomi di protocollo USB sul kernel x86-64 (docs/atomic-protocols.md). Qui solo I/O: i tubi di un
//! dispositivo xHCI (`Port`, che implementa `haiku_usb::pipe::Pipes`). Scoperta, piano, mass
//! storage e registro sono nel crate `haiku-usb`. `usbhid.rs` chiama `plan` per ogni dispositivo:
//! tastiera e mouse boot partono solo se il piano li dà completi; mass storage e grezzo li attiva
//! `activate`. Gli hub li tiene `usbhid.rs`.
use alloc::boxed::Box;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, Ordering};

use haiku_usb::atom::AtomId;
use haiku_usb::compose::{self, Plan, Unit};
use haiku_usb::discover::{self, Found};
use haiku_usb::pipe::{Pipes, XferError};
use haiku_usb::setup::Setup;
use haiku_usb::{msc, registry};

use crate::xhci::{Dev, Hc, Ring, DEV_BUF, EP_RING, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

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

/// Tubi di un dispositivo indirizzato: EP0 e fino a due endpoint bulk con i loro anelli.
pub struct Port<'a> {
    hc: &'a mut Hc,
    d: &'a mut Dev,
    eps: [Option<(u8, Ring)>; 2],
}

fn dci(ep: u8) -> u32 {
    2 * (ep & 0xF) as u32 + (ep >> 7) as u32
}

impl<'a> Port<'a> {
    /// Solo le richieste di controllo (schede di rete: i dati li muove `usbnet.rs`).
    pub fn control(hc: &'a mut Hc, d: &'a mut Dev) -> Port<'a> {
        Port { hc, d, eps: [None, None] }
    }
}

impl Port<'_> {
    fn bulk(&mut self, ep: u8, len: usize) -> Result<usize, XferError> {
        let k = self.eps.iter().position(|e| e.as_ref().is_some_and(|e| e.0 == ep)).ok_or(XferError::Io)?;
        let buf = self.d.at(DEV_BUF) as u64;
        let (slot, target) = (self.d.slot, dci(ep));
        let ring = &mut self.eps[k].as_mut().ok_or(XferError::Io)?.1;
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
        let len = data.len().min(BULK_BUF);
        let n = self.bulk(ep, len)?.min(len);
        // SAFETY: memoria DMA del dispositivo, `BULK_BUF` byte da `DEV_BUF`.
        unsafe { core::ptr::copy_nonoverlapping(self.d.at(DEV_BUF) as *const u8, data.as_mut_ptr(), n) };
        Ok(n)
    }

    fn bulk_out(&mut self, ep: u8, data: &[u8]) -> Result<usize, XferError> {
        let len = data.len().min(BULK_BUF);
        // SAFETY: come sopra.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), self.d.at(DEV_BUF) as *mut u8, len) };
        self.bulk(ep, len)
    }

    fn reset_endpoint(&mut self, ep: u8) -> Result<(), XferError> {
        let Some((_, ring)) = self.eps.iter().flatten().find(|e| e.0 == ep) else { return Err(XferError::Io) };
        if self.hc.reset_endpoint(self.d, dci(ep), ring) {
            Ok(())
        } else {
            Err(XferError::Io)
        }
    }
}

/// Scoperta (sola lettura) e piano di un dispositivo appena indirizzato.
pub fn plan(hc: &mut Hc, d: &mut Dev) -> Option<(Box<Found>, Plan)> {
    let port = d.path;
    let mut p = Port { hc, d, eps: [None, None] };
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

/// Attiva le funzioni che non sono HID né video: mass storage (lettura del settore 0) e grezzo
/// (solo elenco degli endpoint). Poi scrive il registro e spegne il dispositivo.
pub fn activate(hc: &mut Hc, mut d: Dev, f: &Found, plan: &Plan) {
    let mut text = [0u8; 96];
    let mut cap = 0;
    for u in plan.ready() {
        match u.class_atom() {
            // Un solo disco per dispositivo (i suoi anelli sono quelli di `EP_RING`).
            Some(AtomId::Scsi) | Some(AtomId::MscBot) if cap == 0 => {
                cap = mass_storage(hc, &mut d, f, u, &mut text).unwrap_or(0);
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
    hc.disable(d);
}

/// Apre il disco, legge il settore 0. Scrive in `text` la riga di capacità per il registro; ne dà la lunghezza.
fn mass_storage(hc: &mut Hc, d: &mut Dev, f: &Found, u: &Unit, text: &mut [u8; 96]) -> Option<usize> {
    let (i, o) = (u.ep(AtomId::BulkIn)?, u.ep(AtomId::BulkOut)?);
    let rings = [Ring::new(d.at(EP_RING[0])), Ring::new(d.at(EP_RING[1]))];
    let cfg = f.config().ok()?.value;
    let eps = [(i.addr, 6, i.max_packet as u32, 0, rings[0].base() as u64), (o.addr, 2, o.max_packet as u32, 0, rings[1].base() as u64)];
    if !hc.configure(d, cfg, &eps) {
        let _ = writeln!(Out, "[usb] mass storage: configurazione degli endpoint fallita");
        return None;
    }
    let [r0, r1] = rings;
    let mut p = Port { hc, d, eps: [Some((i.addr, r0)), Some((o.addr, r1))] };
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
    let mut s = [0u8; 2048];
    let bs = (disk.block_size as usize).min(s.len());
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
    Some(w.n)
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
