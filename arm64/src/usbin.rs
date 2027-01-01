//! Tastiere, mouse, schermi a tocco, puntatori assoluti e controller di gioco USB per la scrivania
//! ARM64, sulle porte dei controller xHCI (PCI) o dietro hub, anche collegati a macchina accesa. Il driver del controller
//! (`xhci.rs`), gli schermi a tocco (`usbtouch.rs`) e i controller di gioco (`usbpad.rs`) sono quelli del kernel x86-64; il suo `usbhid.rs` tiene anche
//! dischi, telefoni e radio, che qui non ci sono ancora. In polling, dal core di avvio.
use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use haiku_gamepad::nav::Nav;
use haiku_desk::input::{Dito, Event, Ps2};
use haiku_usb::desc::{self, Transfer};
use haiku_usb::hid::{self, KeyEv, Keys};
use haiku_usb::hub::Hub;
use haiku_usb::pipe::{Pipes, XferError};
use haiku_usb::setup::Setup;

use crate::blkdev::wait_until;
use crate::timer::now_us;
use crate::usbpad::{self, Pads};
use crate::usbtouch::{self, Boot, Touch};
use crate::xhci::{interval, Dev, Hc, Ring, DEV_BUF, EP_RING, EVT_PORT, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

/// Ripetizione dei tasti: prima attesa e passo, in µs.
const DELAY: u64 = 500_000;
const EVERY: u64 = 33_000;

pub enum Input {
    Event(Event),
    Dito(Dito),
}

enum Kind {
    Keys(Keys),
    /// I pulsanti giù.
    Mouse(u8),
    /// Schermo, puntatore, o tastiera e mouse senza protocollo boot (i tasti giù e i pulsanti).
    Touch(Box<Touch>, Keys, u8),
    /// Tasti del suono: descrittore dei report e tasti giù.
    Media(Vec<u8>, u8),
}

/// Un endpoint interrupt IN col suo anello.
struct Ep {
    dci: u32,
    ring: Ring,
    buf: u64,
    len: u32,
    kind: Kind,
}

impl Ep {
    fn ask(&mut self, hc: &Hc, slot: u8) {
        self.ring.push(self.buf, self.len, TRB_NORMAL << 10 | ISP | IOC);
        hc.ring_db(slot, self.dci);
    }
}

/// Un hub: il suo endpoint avvisa quando cambia una porta.
struct HubDev {
    d: Dev,
    hub: Hub,
    ep: Ep,
    /// Avviso arrivato: se ne chiede un altro dopo aver guardato le porte.
    idle: bool,
    /// L'avviso era un errore: l'endpoint è fermo.
    halted: bool,
    /// È cambiato qualcosa dell'hub intero.
    own: bool,
}

/// Le richieste di controllo di un dispositivo.
struct Control<'a>(&'a mut Hc, &'a mut Dev);

impl Pipes for Control<'_> {
    fn control(&mut self, s: Setup, data: &mut [u8]) -> Result<usize, XferError> {
        let len = (s.length as usize).min(data.len()).min(4096);
        if !s.is_in() {
            self.0.ctrl_buf_mut(len).copy_from_slice(&data[..len]);
        }
        let n = self.0.control(self.1, s.request_type, s.request, s.value, s.index, len as u16).ok_or(XferError::Stall)?.min(len);
        if s.is_in() {
            data[..n].copy_from_slice(self.0.ctrl_buf(n));
        }
        Ok(n)
    }
    fn bulk_in(&mut self, _: u8, _: &mut [u8]) -> Result<usize, XferError> {
        Err(XferError::Refused)
    }
    fn bulk_out(&mut self, _: u8, _: &[u8]) -> Result<usize, XferError> {
        Err(XferError::Refused)
    }
    fn reset_endpoint(&mut self, _: u8) -> Result<(), XferError> {
        Err(XferError::Refused)
    }
}

/// Un controller. I posti sono le porte del controller da 1, o `slot dell'hub << 8 | porta`.
struct Host {
    // `hc` per primo: si ferma prima di liberare la memoria dei dispositivi.
    hc: Hc,
    devs: Vec<(Dev, Vec<Ep>)>,
    hubs: Vec<HubDev>,
    pads: Vec<Pads>,
    /// Posti occupati, e posti cambiati da guardare a `at`.
    seen: BTreeSet<usize>,
    moved: BTreeSet<usize>,
    at: u64,
}

/// Ciò che diventa evento: un decodificatore solo per tutte le tastiere.
struct Out {
    ps2: Ps2,
    /// Pulsanti del mouse giù, per i controller di gioco.
    pad: u8,
    /// Tasto tenuto (codice set 1, bit 7 = prefisso E0) e prossima ripetizione.
    held: u8,
    at: u64,
}

pub struct Usb {
    hosts: Vec<Host>,
    out: Out,
}

impl Out {
    fn key(&mut self, code: u8, up: bool, on: &mut dyn FnMut(Input)) {
        if code == 0 {
            return;
        }
        if code & 0x80 != 0 {
            self.ps2.key(0xE0);
        }
        if let Some(e) = self.ps2.key(code & 0x7F | (up as u8) << 7) {
            on(Input::Event(e));
        }
    }

    /// Un tasto che si ripete finché è giù.
    fn repeat(&mut self, code: u8, up: bool, on: &mut dyn FnMut(Input)) {
        self.key(code, up, on);
        if !up {
            (self.held, self.at) = (code, now_us() + DELAY);
        } else if self.held == code {
            self.held = 0;
        }
    }

    fn keyboard(&mut self, k: &mut Keys, r: &[u8], on: &mut dyn FnMut(Input)) {
        let mut ev = [KeyEv { usage: 0, down: false }; 40];
        let n = k.update(&hid::BOOT_KBD, r, &mut ev);
        for e in &ev[..n] {
            let code = hid::set1(e.usage);
            // I modificatori non si ripetono.
            if e.usage >= 0xE0 || code == 0 {
                self.key(code, !e.down, on);
            } else {
                self.repeat(code, !e.down, on);
            }
        }
    }

    /// Un report boot: pulsanti, spostamento (y in giù), rotella se c'è.
    fn mouse(&mut self, down: &mut u8, r: &[u8], on: &mut dyn FnMut(Input)) {
        let &[b, x, y, ref rest @ ..] = r else { return };
        if (x, y) != (0, 0) {
            on(Input::Event(Event::Motion(x as i8 as i32, y as i8 as i32)));
        }
        if b & 7 != *down {
            *down = b & 7;
            on(Input::Event(Event::Button { left: b & 1 != 0, right: b & 2 != 0, middle: b & 4 != 0 }));
        }
        if let Some(&w) = rest.first().filter(|w| **w != 0) {
            on(Input::Event(Event::Wheel(w as i8 as i32)));
        }
    }

    /// Un controller di gioco che fa da tastiera e mouse. Si ripetono solo le frecce.
    fn nav(&mut self, n: Nav, on: &mut dyn FnMut(Input)) {
        match n {
            Nav::Key(code @ (0xC8 | 0xD0 | 0xCB | 0xCD), up) => self.repeat(code, up, on),
            Nav::Key(code, up) => self.key(code, up, on),
            Nav::Mouse(r) => {
                let mut down = self.pad;
                self.mouse(&mut down, &r, on);
                self.pad = down;
            }
        }
    }

    /// Tasti multimediali: bit di `hid::MEDIA` prima e dopo.
    fn media(&mut self, old: u8, new: u8, on: &mut dyn FnMut(Input)) {
        for (b, &(_, code)) in hid::MEDIA.iter().enumerate().filter(|(b, _)| (old ^ new) >> b & 1 != 0) {
            let up = new >> b & 1 == 0;
            // Si ripete solo il volume.
            if matches!(code, 0xB0 | 0xAE) { self.repeat(code, up, on) } else { self.key(code, up, on) }
        }
    }

    fn report(&mut self, kind: &mut Kind, r: &[u8], on: &mut dyn FnMut(Input)) {
        match kind {
            Kind::Keys(k) => self.keyboard(k, r, on),
            Kind::Mouse(down) => self.mouse(down, r, on),
            Kind::Touch(t, keys, down) => match t.boot(r) {
                None => t.report(r, |d| on(Input::Dito(d))),
                Some(Boot::Keys(k)) => self.keyboard(keys, &k, on),
                Some(Boot::Mouse(v)) => v.iter().for_each(|m| self.mouse(down, m, on)),
                Some(Boot::Media(old, new)) => self.media(old, new, on),
                Some(Boot::None) => {}
            },
            Kind::Media(desc, down) => {
                let Some(new) = hid::media(desc, r) else { return };
                let old = core::mem::replace(down, new);
                self.media(old, new, on);
            }
        }
    }

    /// Il dispositivo non c'è più: ciò che teneva giù torna su.
    fn release(&mut self, kind: &mut Kind, on: &mut dyn FnMut(Input)) {
        match kind {
            Kind::Keys(k) => self.keyboard(k, &[0; 8], on),
            Kind::Mouse(down) => self.mouse(down, &[0; 3], on),
            Kind::Touch(_, keys, down) => {
                self.keyboard(keys, &[0; 8], on);
                self.mouse(down, &[0; 3], on);
                on(Input::Dito(Dito::Via));
            }
            Kind::Media(..) => {}
        }
        self.held = 0;
    }
}

enum Found {
    Hid(Dev, Vec<Ep>),
    Hub(HubDev),
    Pads(Pads),
}

/// Riconosce e accende il dispositivo; quelli che non servono si spengono.
fn attach(hc: &mut Hc, mut d: Dev, player: u8) -> Option<Found> {
    let Some(n) = hc.config_desc(&mut d, 0) else {
        hc.disable(d);
        return None;
    };
    let c = hc.ctrl_buf(n).to_vec();
    // I controller di gioco conosciuti per primi: qualcuno fa anche tastiera e mouse.
    let id = match hc.control(&d, 0x80, 6, 0x0100, 0, 18) {
        Some(18..) => {
            let b = hc.ctrl_buf(12);
            (u16::from_le_bytes([b[8], b[9]]), u16::from_le_bytes([b[10], b[11]]))
        }
        _ => (0, 0),
    };
    let (plain, known): (Vec<_>, Vec<_>) = haiku_gamepad::find(id, &c).into_iter().partition(|p| p.kind.described());
    if !known.is_empty() {
        d = match usbpad::open(hc, d, c[5], id, &known, player) {
            Ok(p) => return Some(Found::Pads(p)),
            Err(d) => d,
        };
    }
    let found = (|| {
        let cfg = desc::parse_config(&c).ok()?;
        let input = |i: &desc::Interface| i.find(Transfer::Interrupt, true);
        if let Some(e) = cfg.primary().find(|i| i.class == 9).and_then(input) {
            return hub(hc, &mut d, &e, cfg.value).map(|(h, ep)| (Some(h), alloc::vec![ep]));
        }
        // Lo schermo a tocco, poi tastiere e mouse boot, poi i tasti del suono: due endpoint in tutto.
        // (interfaccia, endpoint, pacchetto, intervallo, byte da chiedere, che cos'è)
        let mut all = Vec::new();
        let mut fields = Vec::new();
        if let Some(((i, addr, mps, int), t, f)) = usbtouch::find(hc, &mut d, &c) {
            fields = f;
            all.push((i, addr, mps, int, t.len, Kind::Touch(t, Keys::new(), 0)));
        }
        for i in cfg.primary().filter(|i| (i.class, i.sub) == (3, 1) && matches!(i.proto, 1 | 2)) {
            let Some(e) = input(i) else { continue };
            let kind = if i.proto == 1 { Kind::Keys(Keys::new()) } else { Kind::Mouse(0) };
            all.push((i.number, e.addr, (e.max_packet as u32 & 0x7FF).clamp(1, 64), e.interval, 8, kind));
        }
        if let [(i, .., Kind::Keys(_))] = all[..] {
            if let Some((i, addr, mps, int, n)) = hid::extra_if(&c, &[i]) {
                let got = hc.control(&mut d, 0x81, 6, 0x2200, i as u16, n.min(1024));
                all.extend(got.map(|got| (i, addr, mps, int, 64, Kind::Media(hc.ctrl_buf(got).to_vec(), 0))));
            }
        }
        all.truncate(EP_RING.len());
        if all.is_empty() {
            return None;
        }
        let mut eps = Vec::new();
        let mut open = Vec::new();
        let mut faces = Vec::new();
        for (k, (i, addr, mps, int, len, kind)) in all.into_iter().enumerate() {
            let ring = Ring::new(d.at(EP_RING[k]));
            open.push((addr, 7, mps, interval(d.high(), int), ring.base() as u64));
            faces.push(i as u16);
            eps.push(Ep { dci: 2 * (addr & 0xF) as u32 + 1, ring, buf: (d.at(DEV_BUF) + usbtouch::MAX_REPORT * k) as u64, len, kind });
        }
        if !hc.configure(&mut d, cfg.value, &open) {
            return None;
        }
        for (e, i) in eps.iter_mut().zip(faces) {
            match &e.kind {
                Kind::Touch(t, ..) => t.start(hc, &mut d, i as u8, &fields),
                kind => {
                    if !matches!(kind, Kind::Media(..)) {
                        let _ = hc.control(&mut d, 0x21, 0x0B, 0, i, 0); // protocollo boot
                    }
                    let _ = hc.control(&mut d, 0x21, 0x0A, 0, i, 0); // report solo quando cambiano
                    kprintln!(match kind {
                        Kind::Keys(_) => "[ok] tastiera USB",
                        Kind::Mouse(_) => "[ok] mouse USB",
                        _ => "[ok] tasti del suono USB",
                    });
                }
            }
            e.ask(hc, d.slot);
        }
        Some((None, eps))
    })();
    match found {
        Some((None, eps)) => Some(Found::Hid(d, eps)),
        Some((Some(hub), mut eps)) => Some(Found::Hub(HubDev { d, hub, ep: eps.pop()?, idle: true, halted: false, own: false })),
        None => {
            // Quelli che si descrivono da sé per ultimi, mai al posto di uno schermo o di una tastiera.
            if !plain.is_empty() {
                d = match usbpad::open(hc, d, c[5], id, &plain, player) {
                    Ok(p) => return Some(Found::Pads(p)),
                    Err(d) => d,
                };
            }
            hc.disable(d);
            None
        }
    }
}

/// Accende un hub e lo dice al controller, che deve saperlo prima di parlare a chi ci sta sotto.
fn hub(hc: &mut Hc, d: &mut Dev, e: &desc::Endpoint, config: u8) -> Option<(Hub, Ep)> {
    let (ring, len) = (Ring::new(d.at(EP_RING[0])), (e.max_packet as u32 & 0x7FF).clamp(1, 64));
    let ep = (e.addr, 7, len, interval(d.high(), e.interval), ring.base() as u64);
    let path = d.path;
    if !hc.configure(d, config, &[ep]) {
        return None;
    }
    let h = Hub::open(&mut Control(hc, d), &path).ok()?;
    d.hub = Some((h.ports, h.think));
    if !hc.endpoints(d, &[], &[]) {
        return None;
    }
    kprintln!(&alloc::format!("[ok] hub USB alla porta {path}: {} porte", h.ports));
    Some((h, Ep { dci: 2 * (e.addr & 0xF) as u32 + 1, ring, buf: d.at(DEV_BUF) as u64, len, kind: Kind::Mouse(0) }))
}

impl Host {
    /// Il posto `p`: c'è qualcosa, e se da allora è stato staccato o collegato.
    fn port(&mut self, p: usize) -> (bool, bool) {
        if p >> 8 == 0 {
            return self.hc.port(p);
        }
        let Some(h) = self.hubs.iter_mut().find(|h| h.d.slot as usize == p >> 8) else { return (false, false) };
        h.hub.port(&mut Control(&mut self.hc, &mut h.d), p as u8)
    }

    /// Reset e indirizzo del dispositivo al posto `p`.
    fn open(&mut self, p: usize) -> Option<Dev> {
        if p >> 8 == 0 {
            return self.hc.address(p);
        }
        let h = self.hubs.iter_mut().find(|h| h.d.slot as usize == p >> 8)?;
        let speed = h.hub.reset(&mut Control(&mut self.hc, &mut h.d), p as u8, &mut |ms| {
            wait_until(ms as u64 * 1000, || false);
        })?;
        let path = h.d.path.child(h.d.slot, p as u8, speed)?;
        self.hc.open(path, p)
    }

    /// Toglie ciò che c'era al posto `p`; per un hub, prima tutto quello che ha sotto.
    fn drop_at(&mut self, p: usize, out: &mut Out, on: &mut dyn FnMut(Input)) {
        self.seen.remove(&p);
        if let Some(k) = self.hubs.iter().position(|h| h.d.port == p) {
            let h = self.hubs.remove(k);
            let below = (h.d.slot as usize) << 8..=(h.d.slot as usize) << 8 | 255;
            self.moved.retain(|p| !below.contains(p));
            while let Some(&q) = self.seen.range(below.clone()).next() {
                self.drop_at(q, out, on);
            }
            self.hc.disable(h.d);
        }
        if let Some(k) = self.devs.iter().position(|d| d.0.port == p) {
            let (d, mut eps) = self.devs.remove(k);
            eps.iter_mut().for_each(|e| out.release(&mut e.kind, on));
            self.hc.disable(d);
        }
        if let Some(k) = self.pads.iter().position(|c| c.d.port == p) {
            let mut c = self.pads.remove(k);
            c.gone(&mut |n| out.nav(n, on));
            out.held = 0;
            self.hc.disable(c.d);
        }
        kprintln!("[usb] staccato un dispositivo");
    }

    /// Guarda il posto `p`: chi se n'è andato lascia il posto, chi arriva si accende.
    fn change(&mut self, p: usize, out: &mut Out, on: &mut dyn FnMut(Input)) {
        if p == 0 || p >> 8 == 0 && p > self.hc.ports {
            return;
        }
        let ((here, moved), seen) = (self.port(p), self.seen.contains(&p));
        if seen && (!here || moved) {
            self.drop_at(p, out, on);
        }
        if !here || seen && !moved {
            return;
        }
        self.seen.insert(p);
        // Al primo giro qualche dispositivo non risponde.
        let Some(d) = self.open(p).or_else(|| self.open(p)) else { return };
        let player = self.pads.iter().map(|p| p.count()).sum::<usize>() as u8;
        match attach(&mut self.hc, d, player) {
            Some(Found::Pads(p)) => self.pads.push(p),
            Some(Found::Hid(d, eps)) => self.devs.push((d, eps)),
            Some(Found::Hub(h)) => {
                // Le sue porte si guardano quando sono accese.
                self.moved.extend((1..=h.hub.ports as usize).map(|q| (h.d.slot as usize) << 8 | q));
                self.at = now_us() + (h.hub.wait_ms as u64 + 100) * 1000;
                self.hubs.push(h);
            }
            None => {}
        }
    }

    /// I posti cambiati, se è ora; poi gli hub possono avvisare di nuovo.
    fn look(&mut self, out: &mut Out, on: &mut dyn FnMut(Input)) {
        while now_us() >= self.at {
            if let Some(p) = self.moved.pop_first() {
                self.change(p, out, on);
                continue;
            }
            for h in self.hubs.iter_mut().filter(|h| h.idle) {
                if h.halted && !self.hc.reset_endpoint(&h.d, h.ep.dci, &h.ep.ring) {
                    self.at = now_us() + 1_000_000;
                    continue;
                }
                h.halted = false;
                if core::mem::take(&mut h.own) {
                    h.hub.quiet(&mut Control(&mut self.hc, &mut h.d));
                }
                h.idle = false;
                h.ep.ask(&self.hc, h.d.slot);
            }
            return;
        }
    }

    fn events(&mut self, out: &mut Out, on: &mut dyn FnMut(Input)) {
        while let Some(e) = self.hc.event() {
            if e.kind() == EVT_PORT {
                // Si guarda quando il contatto ha smesso di ballare.
                self.moved.insert(e.param as usize >> 24 & 0xFF);
                self.at = now_us() + 150_000;
            }
            if e.kind() != EVT_TRANSFER {
                continue;
            }
            let ok = matches!(e.code(), 1 | 13);
            if let Some(p) = self.pads.iter_mut().find(|p| p.d.slot == e.slot()) {
                p.event(&mut self.hc, &e);
                continue;
            }
            // SAFETY: buffer DMA di quell'endpoint, `len` byte; il controller ha finito di scriverlo.
            let data = |ep: &Ep| unsafe { core::slice::from_raw_parts(ep.buf as *const u8, if ok { ep.len.saturating_sub(e.status & 0xFF_FFFF) as usize } else { 0 }) };
            if let Some(h) = self.hubs.iter_mut().find(|h| h.d.slot == e.slot() && h.ep.dci == e.ep()) {
                let bits = data(&h.ep);
                let on = |q: usize| bits.get(q / 8).is_some_and(|b| b >> (q % 8) & 1 != 0);
                (h.idle, h.halted) = (true, !ok);
                h.own |= on(0);
                self.moved.extend((1..=h.hub.ports as usize).filter(|&q| on(q)).map(|q| (h.d.slot as usize) << 8 | q));
                self.at = now_us() + if ok { 150_000 } else { 1_000_000 };
                continue;
            }
            let Some((d, eps)) = self.devs.iter_mut().find(|d| d.0.slot == e.slot()) else { continue };
            let Some(ep) = eps.iter_mut().find(|p| p.dci == e.ep()) else { continue };
            if ok {
                let r = data(ep);
                out.report(&mut ep.kind, r, on);
            }
            ep.ask(&self.hc, d.slot);
        }
    }
}

impl Usb {
    /// Prende i controller e accende ciò che è già attaccato, anche dietro gli hub.
    pub fn new() -> Usb {
        let mut u = Usb { hosts: Vec::new(), out: Out { ps2: Ps2::new(), pad: 0, held: 0, at: 0 } };
        Hc::each(|base| {
            if let Some(hc) = Hc::init(base) {
                let moved = (1..=hc.ports).collect();
                u.hosts.push(Host { hc, devs: Vec::new(), hubs: Vec::new(), pads: Vec::new(), seen: BTreeSet::new(), moved, at: 0 });
            }
            false
        });
        if !u.hosts.is_empty() {
            // Le porte del controller si accendono con lui: chi è attaccato ci mette un attimo.
            wait_until(100_000, || false);
        }
        for h in &mut u.hosts {
            while !h.moved.is_empty() {
                wait_until(h.at.saturating_sub(now_us()), || false);
                h.look(&mut u.out, &mut |_| {});
            }
        }
        u
    }

    /// Controller, e dispositivi accesi.
    pub fn count(&self) -> (usize, usize) {
        (self.hosts.len(), self.hosts.iter().map(|h| h.devs.len() + h.pads.len()).sum())
    }

    /// Gli eventi arrivati, le porte cambiate, la ripetizione dei tasti.
    pub fn poll(&mut self, on: &mut dyn FnMut(Input)) {
        for h in &mut self.hosts {
            h.events(&mut self.out, on);
            h.look(&mut self.out, on);
            for p in &mut h.pads {
                p.tick(&mut h.hc, now_us(), &mut |n| self.out.nav(n, on));
            }
        }
        if self.out.held != 0 && now_us() >= self.out.at {
            self.out.key(self.out.held, false, on);
            self.out.at = now_us() + EVERY;
        }
    }
}
