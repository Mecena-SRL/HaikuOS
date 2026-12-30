//! Schede audio USB sui controller xHCI: il lato controller di `haudio::usb`. Ogni scheda ha un anello
//! di eventi suo, così il giro del motore accoda e ritira pacchetti dall'interrupt senza toccare il
//! resto (tastiere, webcam). I comandi al controller restano al ciclo principale (`usbhid::hc`).
use alloc::{boxed::Box, format, string::String, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use haiku_usb::desc::Transfer;
use haiku_usb::setup::{self, Setup};
use haudio::hal::Mem;
use haudio::usb::{Done, Host, Pipe, Usb};

use crate::blkdev::{Dma, Mem as Pool};
use crate::{snd, sndhw};
use crate::xhci::{Dev, Events, Hc, Ring, CHAIN, EVT_TRANSFER, IOC, ISP, RING, SIA, TRB_ISOCH, TRB_NORMAL};

/// Un endpoint acceso: anello, e di ogni TRB il numero del pacchetto e i byte chiesti.
struct Line {
    ep: u8,
    iso: bool,
    dci: u32,
    /// Byte del pacchetto più piccolo sul filo, e quanti per intervallo.
    max: u32,
    ring: Ring,
    _mem: Dma,
    tags: Box<[(u32, u32); RING]>,
}

struct Link {
    host: usize,
    /// Falso quando il dispositivo viene staccato.
    here: Arc<AtomicBool>,
    /// Di una webcam è in comune con la Fotocamera (`uvc.rs`).
    d: Arc<Dev>,
    high: bool,
    door: usize,
    ir: u32,
    events: Events,
    _mem: Dma,
    /// Dati delle richieste.
    buf: Dma,
    lines: Vec<Line>,
    /// Il posto dopo l'ultima richiesta. Se la rifiutano, quella dopo aspetta (`mend`).
    after: u64,
    /// Da dove viene la memoria che il controller vede; se è una finestra, i pezzi dati alla scheda.
    pool: Pool,
    given: Vec<Dma>,
    /// Eventi che si possono ancora leggere in questo millesimo, e quale millesimo è.
    left: (usize, usize),
    held: Option<(Setup, [u8; 8])>,
}

/// Eventi letti al massimo in un millesimo da un controller esterno. Una scheda ne manda poche decine.
const EVENTS: usize = 512;

fn dci(ep: u8) -> u32 {
    2 * (ep & 0xF) as u32 + (ep >> 7) as u32
}

impl Link {
    fn ring(&self, target: u32) {
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        // SAFETY: registro del campanello di questo slot.
        unsafe { (self.door as *mut u32).write_volatile(target) };
    }
}

impl Host for Link {
    fn high(&self) -> bool {
        self.high
    }

    fn control(&mut self, s: Setup, data: &mut [u8]) -> Option<usize> {
        crate::usbhid::hc(self.host, |hc| {
            let n = data.len().min(s.length as usize);
            if !s.is_in() {
                hc.ctrl_buf_mut(n).copy_from_slice(&data[..n]);
            }
            let got = hc.control(&self.d, s.request_type, s.request, s.value, s.index, s.length)?.min(n);
            if s.is_in() {
                data[..got].copy_from_slice(hc.ctrl_buf(got));
            }
            Some(got)
        })?
    }

    fn ask(&mut self, s: Setup, data: &[u8]) {
        let mut b = [0; 8];
        b[..data.len()].copy_from_slice(data);
        if self.d.broken.load(Relaxed) != 0 {
            self.held = Some((s, b));
            return;
        }
        self.buf.bytes()[..8].copy_from_slice(&b);
        self.after = self.d.request(s.to_bytes(), self.buf.phys, self.ir).1;
        self.ring(1);
    }

    fn pipes(&mut self, add: &[Pipe], drop: &[u8]) -> bool {
        let mut eps = Vec::new();
        let mut new = Vec::new();
        for p in add {
            let Some(mem) = self.pool.alloc(0) else { return false };
            let input = p.ep & 0x80 != 0;
            // Isocrono a full speed: 2^(n-1) millesimi; a high speed 2^(n-1) micro-frame.
            let (kind, every) = match p.kind {
                Transfer::Bulk => (2, 0),
                Transfer::Interrupt => (3, crate::xhci::interval(self.high, p.interval)),
                _ => (1, p.interval.clamp(1, 16) as u32 - 1 + if self.high { 0 } else { 3 }),
            };
            let ring = Ring::new(mem.phys as usize);
            eps.push((p.ep, kind + 4 * input as u32, p.max as u32, every, ring.base() as u64));
            new.push(Line { ep: p.ep, iso: kind == 1, dci: dci(p.ep), max: (p.max as u32 & 0x7FF).max(1), ring, _mem: mem, tags: Box::new([(0, 0); RING]) });
        }
        let ok = crate::usbhid::hc(self.host, |hc| hc.endpoints(&self.d, &eps, drop)).unwrap_or(false);
        self.lines.retain(|l| !drop.contains(&l.ep));
        if ok {
            self.lines.extend(new);
        }
        ok
    }

    fn send(&mut self, ep: u8, parts: &[(u64, u32)], tag: u32, tell: bool) {
        let Some(l) = self.lines.iter_mut().find(|l| l.ep == ep) else { return };
        let all: u32 = parts.iter().map(|p| p.1).sum();
        // Pacchetti sul filo: tutti in un gruppo solo (`TLBPC` = quanti meno uno).
        let wire = all.div_ceil(l.max).max(1);
        let mut left = all;
        for (i, &(at, len)) in parts.iter().enumerate() {
            left -= len;
            let last = i + 1 == parts.len();
            let head = if i == 0 && l.iso { TRB_ISOCH << 10 | SIA | (wire - 1 & 0xF) << 16 } else { TRB_NORMAL << 10 };
            let tail = if !last { CHAIN } else if tell { IOC } else { 0 };
            let status = len | left.div_ceil(l.max).min(31) << 17 | self.ir << 22;
            let trb = l.ring.push(at, status, head | tail | if ep & 0x80 != 0 { ISP } else { 0 });
            if let Some(k) = l.ring.index(trb) {
                l.tags[k] = (tag, len);
            }
        }
    }

    fn kick(&mut self, ep: u8) {
        self.ring(dci(ep));
    }

    fn done(&mut self) -> Option<Done> {
        loop {
            if self.pool.external() {
                // Siamo in un interrupt: un controller che non smette di mandare eventi non ci tiene qui.
                let now = crate::apic::APIC_TICKS.load(Relaxed);
                if self.left.1 != now {
                    self.left = (EVENTS, now);
                }
                self.left.0 = self.left.0.checked_sub(1)?;
            }
            let e = self.events.next()?;
            // 1 finito, 13 più corto del chiesto. 14, 15 coda svuotata e 26-28 endpoint fermato: di nessun pacchetto.
            let ok = matches!(e.code(), 1 | 13);
            if e.kind() != EVT_TRANSFER || matches!(e.code(), 14 | 15 | 26..=28) {
                continue;
            }
            if e.ep() == 1 {
                if !ok {
                    self.d.broken.store(self.after, Relaxed);
                }
                return Some(Done { ep: 0, tag: 0, len: 0, ok });
            }
            let Some(l) = self.lines.iter().find(|l| l.dci == e.ep()) else { continue };
            let Some(k) = l.ring.index(e.param) else { continue };
            let (tag, len) = l.tags[k];
            return Some(Done { ep: l.ep, tag, len: len.saturating_sub(e.status & 0xFF_FFFF) as usize, ok });
        }
    }

    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        if !self.pool.external() {
            return sndhw::dma(bytes);
        }
        let d = self.pool.alloc(bytes.div_ceil(4096).next_power_of_two().trailing_zeros() as usize)?;
        let m = Mem { at: d.phys as usize, bus: d.phys, len: d.len() };
        self.given.push(d);
        Some(m)
    }

    fn free(&mut self, m: Mem) {
        if !self.pool.external() {
            return sndhw::free(m);
        }
        self.given.retain(|d| d.phys != m.bus);
    }

    fn alive(&self) -> bool {
        self.here.load(Relaxed)
    }

    fn mend(&mut self) {
        if self.d.broken.load(Relaxed) != 0 {
            crate::usbhid::hc(self.host, |hc| hc.mend(&self.d));
        }
        if let Some((s, b)) = self.held.take() {
            self.ask(s, &b[..s.length as usize]);
        }
    }
}

impl Drop for Link {
    /// Il controller smette di scrivere nella memoria della scheda prima che torni libera.
    fn drop(&mut self) {
        let eps: Vec<u8> = self.lines.iter().map(|l| l.ep).collect();
        crate::usbhid::hc(self.host, |hc| {
            hc.leave(&self.d, &eps);
            hc.end_lane(self.ir);
        });
    }
}

/// Il dispositivo ha qualcosa da suonare o da registrare, o prese MIDI.
pub fn is_audio(cfg: &[u8]) -> bool {
    haiku_uac::Device::parse(cfg).is_ok_and(|d| !d.midi.is_empty() || d.streams.iter().any(|s| s.pcm))
}

/// Il nome che il dispositivo dice di sé (prodotto), o i suoi numeri.
fn name(l: &mut Link) -> String {
    let mut b = [0u8; 255];
    let mut get = |kind, i, lang| l.control(setup::get_descriptor(kind, i, lang, if kind == 1 { 18 } else { 255 }), &mut b).map(|n| b[..n].to_vec()).unwrap_or_default();
    let dev = get(1, 0, 0);
    let i = dev.get(15).copied().unwrap_or(0);
    let lang = if i != 0 { get(3, 0, 0) } else { Vec::new() };
    let lang = lang.get(2..4).map_or(0x0409, |l| u16::from_le_bytes([l[0], l[1]]));
    let text = if i != 0 { get(3, i, lang) } else { Vec::new() };
    let utf: Vec<u16> = text.get(2..).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let s: String = String::from_utf16_lossy(&utf).trim().chars().filter(|c| !c.is_control()).take(48).collect();
    match (s.is_empty(), dev.get(8..12)) {
        (false, _) => s,
        (_, Some(v)) => format!("Scheda USB {:02x}{:02x}:{:02x}{:02x}", v[1], v[0], v[3], v[2]),
        _ => "Scheda USB".into(),
    }
}

/// Dispositivo già configurato sul controller `host`: diventa una scheda del motore.
pub fn start(host: usize, d: Arc<Dev>, cfg: &[u8], here: Arc<AtomicBool>) {
    let Some(pool) = crate::usbhid::pool(host) else { return };
    let Some((mem, buf)) = pool.alloc(3).zip(pool.alloc(0)) else {
        crate::usbhid::hc(host, |hc| hc.leave(&d, &[]));
        return kprintln!("[avviso] audio USB: memoria finita");
    };
    let Some(Some((ir, events, door))) = crate::usbhid::hc(host, |hc: &mut Hc| hc.lane(&mem).map(|(n, e)| (n, e, hc.doorbell(d.slot)))) else {
        crate::usbhid::hc(host, |hc| hc.leave(&d, &[]));
        return kprintln!("[avviso] audio USB: il controller non ha un anello di eventi libero");
    };
    let mut l = Link { host, here, high: d.high(), d, door, ir, events, _mem: mem, buf, lines: Vec::new(), after: 0, pool, given: Vec::new(), left: (0, 0), held: None };
    let name = name(&mut l);
    match Usb::new(Box::new(l), cfg, name) {
        Ok(u) => snd::add(Box::new(u)),
        Err(_) => kprintln!("[avviso] audio USB: niente che sappia suonare"),
    }
}
