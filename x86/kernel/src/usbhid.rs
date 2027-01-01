//! Tastiere e mouse USB (classe HID, protocollo boot) sui controller xHCI (`xhci.rs`): servono
//! sui PC e sui Mac senza PS/2. I rapporti diventano byte PS/2 (set 1 e pacchetti mouse), così
//! la decodifica resta una sola (`input::byte`). Polling dal core 0. Dispositivi sulle
//! porte del controller o dietro hub (fino a cinque in fila), anche collegati a macchina accesa. Ripetizione dei tasti in software (500 ms, poi 30 al secondo).
//! Accetta anche i rapporti della tastiera e del trackpad interni dei Mac col T2 (`feed`, `bce.rs`).
//! Sugli stessi controller tiene le webcam (`uvc.rs`) e fa partire le schede audio (`usbsnd.rs`), di rete (`usbnet.rs`), Wi-Fi (`ar9271.rs`) e Bluetooth (`btusb.rs`): un
//! controller ha un solo padrone.
use alloc::collections::{BTreeSet, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};

use haiku_desk::input::Dito;
use haiku_gamepad::nav::Nav;
use haiku_touch::apple::{Switch, Trackpad};
use haiku_usb::hub::Hub;

use crate::pci;
use crate::usbatom::Port;
use crate::xhci::{Dev, Hc, Ring, DEV_BUF, EP_RING, EVT_PORT, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

/// L'ultimo tasto premuto su una tastiera di Apple (µs): i palmi sul trackpad.
pub static TYPED: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Il rapporto feature 2 che chiede i dati grezzi ai trackpad nuovi.
pub const NEW_MODE: [u8; 2] = [2, 1];

/// Un'interfaccia HID boot: endpoint interrupt IN con il suo anello.
struct Ep {
    dci: u32,
    ring: Ring,
    buf: u64,
    mouse: bool,
    /// Di Apple: i tasti speciali del Mac (`mac.rs`).
    apple: bool,
    /// Trackpad Apple coi dati grezzi delle dita.
    pad: Option<alloc::boxed::Box<Trackpad>>,
    /// La sua interfaccia.
    intf: u8,
    /// Schermo a tocco o puntatore assoluto, coi report suoi e non quelli boot.
    touch: Option<alloc::boxed::Box<crate::usbtouch::Touch>>,
    /// Tasti multimediali (interfaccia HID in più della tastiera): report descriptor e tasti giù.
    media: Option<(Vec<u8>, u8)>,
}

/// Un hub: le sue porte sono posti come quelle del controller (`place`).
struct HubDev {
    d: Dev,
    hub: Hub,
    dci: u32,
    ring: Ring,
    buf: u64,
    /// Byte chiesti a ogni avviso (il pacchetto intero dell'endpoint).
    len: u32,
    /// Avviso arrivato: se ne chiede un altro quando le porte sono state guardate.
    idle: bool,
    /// L'avviso era un errore: l'endpoint è fermo.
    halted: bool,
    /// È cambiato qualcosa dell'hub intero.
    own: bool,
}

/// Posto della porta `port` dell'hub con lo slot `slot`.
fn place(slot: u8, port: usize) -> usize {
    (slot as usize) << 8 | port
}

struct Host {
    /// Come lo chiamano i dispositivi che hanno un driver altrove: non cambia se un altro se ne va.
    id: usize,
    // `hc` per primo: si ferma il controller prima di liberare la memoria dei dispositivi.
    hc: Hc,
    devs: Vec<(Dev, Vec<Ep>)>,
    cams: Vec<crate::uvc::Cam>,
    hubs: Vec<HubDev>,
    /// Dischi accesi, solo da leggere: i loro file li mostra `usbvol.rs`.
    disks: Vec<crate::usbatom::Msc>,
    /// Schede audio: posto, e il segno che dice al driver se è ancora attaccata.
    sounds: Vec<(usize, Arc<AtomicBool>)>,
    /// Schede di rete: posto, numero in `usbnet.rs`, segno di guasto.
    nets: Vec<(usize, usize, Arc<AtomicBool>)>,
    /// Wi-Fi e Bluetooth: posto e nome (`Radio::id`).
    radios: Vec<(usize, usize)>,
    /// Fotocamere e telefoni con la sessione aperta.
    ptps: Vec<crate::usbptp::Ptp>,
    prints: Vec<crate::usbprint::Printer>,
    /// Controller di gioco.
    pads: Vec<crate::usbpad::Pads>,
    /// I tasti rimasti giù di un controller staccato, da lasciare.
    up: Vec<Nav>,
    /// Telefoni col debug USB, anche quelli che sono già in `ptps`.
    phones: Vec<crate::usbadb::Phone>,
    serials: Vec<crate::usbser::Ser>,
    /// Posti con un dispositivo già guardato, e posti cambiati da guardare a `at`.
    seen: BTreeSet<usize>,
    moved: BTreeSet<usize>,
    at: u64,
}

struct State {
    hosts: Vec<Host>,
    /// Schede audio trovate e non ancora date al motore: controller, dispositivo, configurazione.
    sounds: Vec<(usize, Arc<Dev>, Vec<u8>, Arc<AtomicBool>)>,
    /// Wi-Fi e Bluetooth trovati e non ancora avviati.
    radios: Vec<(usize, Dev, Vec<u8>, (u16, u16))>,
    q: VecDeque<(u8, bool)>,
    /// Dita e puntatori assoluti, per la scrivania.
    dita: VecDeque<Dito>,
    /// Tasto tenuto (set 1, bit 7 = prefisso E0) e prossima ripetizione.
    held: u8,
    at: u64,
    /// Tasti del suono premuti (usage della pagina «consumer»), quello tenuto e la prossima ripetizione.
    media: VecDeque<u16>,
    louder: u16,
    again: u64,
    /// Ultimo rapporto della tastiera (una sola tastiera alla volta).
    last_kbd: [u8; 8],
    /// Configurazione PCI dei controller durante S3.
    kept: Vec<(pci::Dev, pci::Kept)>,
}

static mut STATE: Option<State> = None;

/// Attesa e passo della ripetizione dei tasti, in microsecondi.
static DELAY: AtomicU32 = AtomicU32::new(500_000);
static EVERY: AtomicU32 = AtomicU32::new(33_000);

pub fn repeat(ritardo_ms: u32, al_secondo: u32) {
    DELAY.store(ritardo_ms * 1000, Relaxed);
    EVERY.store(1_000_000 / al_secondo.max(1), Relaxed);
}

/// Le scelte delle Impostazioni › Trackpad, per ogni touchpad che conta le dita: qui, dietro il T2 e su I2C.
/// Vero se ce n'è uno.
pub fn scelte(c: haiku_touch::pad::Scelte) -> bool {
    let pads = state().into_iter().flat_map(|s| s.hosts.iter_mut()).flat_map(|h| h.devs.iter_mut()).flat_map(|d| d.1.iter_mut());
    let usb = pads.filter_map(|e| e.pad.as_mut()).map(|p| p.scelte(c)).count() > 0;
    usb | crate::bce::scelte(c) | crate::i2chid::scelte(c)
}

fn state() -> Option<&'static mut State> {
    // SAFETY: solo il core 0 legge l'ingresso (scrivania e shell).
    unsafe { (*core::ptr::addr_of_mut!(STATE)).as_mut() }
}

/// Usage HID 0x04..=0x65 → codice set 1 (bit 7 = prefisso E0, 0 = ignorato).
const SET1: [u8; 98] = [
    0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19, // a-p
    0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C, // q-z
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, // 1-0
    0x1C, 0x01, 0x0E, 0x0F, 0x39, 0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27, 0x28, 0x29, 0x33, 0x34, 0x35, 0x3A,
    0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58, // F1-F12
    0xB7, 0x46, 0, 0xD2, 0xC7, 0xC9, 0xD3, 0xCF, 0xD1, 0xCD, 0xCB, 0xD0, 0xC8, // Stamp, Ins..frecce
    0x45, 0xB5, 0x37, 0x4A, 0x4E, 0x9C, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52, 0x53, // tastierino
    0x56, 0xDD,
];
/// Modificatori del byte 0: Ctrl, Shift, Alt, Win a sinistra, poi a destra.
const MODS: [u8; 8] = [0x1D, 0x2A, 0x38, 0xDB, 0x9D, 0x36, 0xB8, 0xDC];

/// Chi non legge (un gioco, l'installazione) non fa crescere la coda: si ricomincia da capo.
fn metti(dita: &mut VecDeque<Dito>, e: Dito) {
    if dita.len() >= 256 {
        dita.clear();
        dita.push_back(Dito::Via);
    }
    dita.push_back(e);
}

impl State {
    fn new(hosts: Vec<Host>) -> State {
        State { hosts, sounds: Vec::new(), radios: Vec::new(), q: VecDeque::with_capacity(64), dita: VecDeque::new(), held: 0, at: 0, media: VecDeque::new(), louder: 0, again: 0, last_kbd: [0; 8], kept: Vec::new() }
    }

    fn key(&mut self, code: u8, up: bool) {
        if code & 0x80 != 0 {
            self.q.push_back((0xE0, false));
        }
        self.q.push_back((code & 0x7F | (up as u8) << 7, false));
    }

    fn keyboard(&mut self, new: [u8; 8], apple: bool) {
        if new[2] == 1 {
            return; // troppi tasti insieme: rapporto senza tasti validi
        }
        let old = self.last_kbd;
        let changed = old[0] ^ new[0];
        for (b, &m) in MODS.iter().enumerate() {
            if changed >> b & 1 != 0 {
                self.key(m, new[0] >> b & 1 == 0);
            }
        }
        let code = |u: u8| match u {
            4..=0x65 => SET1[u as usize - 4],
            // Muto e volume dalla pagina della tastiera.
            0x7F..=0x81 => [0xA0, 0xB0, 0xAE][u as usize - 0x7F],
            _ => 0,
        };
        for &u in &old[2..] {
            if code(u) != 0 && !new[2..].contains(&u) {
                self.key(code(u), true);
                if code(u) == self.held {
                    self.held = 0;
                }
            }
        }
        for &u in &new[2..] {
            if code(u) != 0 && !old[2..].contains(&u) {
                if apple && new[0] == 0 && crate::mac::key(u) {
                    continue;
                }
                if apple {
                    TYPED.store(crate::timer::now_us(), Relaxed);
                }
                self.key(code(u), false);
                self.held = code(u);
                self.at = crate::timer::now_us() + DELAY.load(Relaxed) as u64;
            }
        }
        self.last_kbd = new;
    }

    /// Un controller di gioco usato come tastiera e mouse.
    fn nav(&mut self, n: Nav) {
        match n {
            Nav::Mouse(m) => self.mouse(&m),
            Nav::Key(k, up) => {
                self.key(k, up);
                // Le frecce si ripetono, come sulla tastiera.
                if matches!(k, 0xC8 | 0xD0 | 0xCB | 0xCD) {
                    if !up {
                        (self.held, self.at) = (k, crate::timer::now_us() + DELAY.load(Relaxed) as u64);
                    } else if self.held == k {
                        self.held = 0;
                    }
                }
            }
        }
    }

    /// I tasti multimediali passati da `old` a `new` (bit di `hid::MEDIA`), come quelli della tastiera.
    fn media(&mut self, old: u8, new: u8) {
        for (b, &(_, code)) in haiku_usb::hid::MEDIA.iter().enumerate() {
            if (old ^ new) >> b & 1 != 0 {
                let up = new >> b & 1 == 0;
                self.key(code, up);
                // Si ripete solo il volume: play tenuto giù non deve alternare.
                if !up && matches!(code, 0xB0 | 0xAE) {
                    self.held = code;
                    self.at = crate::timer::now_us() + DELAY.load(Relaxed) as u64;
                } else if self.held == code {
                    self.held = 0;
                }
            }
        }
    }

    /// Un rapporto dai gesti di un touchpad (`haiku_touch::pad`), tradotto in quello che la scrivania conosce.
    fn gesture(&mut self, r: &[u8; 4]) {
        use haiku_touch::pad::{PINCH, SIDE, TO_LEFT, TO_RIGHT, UP};
        // Tre dita: come i tasti di macOS, ⌃↑ e ⌃←/→. Il bit alto dice «col prefisso E0».
        let gesto: &[u8] = match r[0] & (UP | TO_LEFT | TO_RIGHT) {
            UP => &[0x1D, 0x48 | 0x80],
            TO_LEFT => &[0x1D, 0x4B | 0x80],
            TO_RIGHT => &[0x1D, 0x4D | 0x80],
            _ => &[],
        };
        gesto.iter().for_each(|&c| self.key(c, false));
        gesto.iter().rev().for_each(|&c| self.key(c, true));
        // Il pizzico è Ctrl e rotella; di lato è Maiusc e rotella, come su ogni sistema.
        let with = match r[0] & (PINCH | SIDE) {
            0 => None,
            _ if !WHEEL.load(Relaxed) => return,
            SIDE => Some(0x2A),
            _ => Some(0x1D),
        };
        if let Some(k) = with {
            self.key(k, false);
        }
        self.mouse(r);
        if let Some(k) = with {
            self.key(k, true);
        }
    }

    fn mouse(&mut self, r: &[u8]) {
        let (dx, dy) = (r[1] as i8, (r[2] as i8).saturating_neg());
        let b0 = 0x08 | r[0] & 7 | ((dx < 0) as u8) << 4 | ((dy < 0) as u8) << 5;
        for b in [b0, dx as u8, dy as u8] {
            self.q.push_back((b, true));
        }
        if WHEEL.load(Relaxed) {
            let z = r.get(3).map_or(0, |&w| (w as i8).saturating_neg().clamp(-8, 7));
            self.q.push_back((z as u8 & 0x0F, true));
        }
    }
}

impl Host {
    fn new(hc: Hc) -> Host {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Host { id: NEXT.fetch_add(1, Relaxed), hc, devs: Vec::new(), cams: Vec::new(), hubs: Vec::new(), disks: Vec::new(), sounds: Vec::new(), nets: Vec::new(), radios: Vec::new(), ptps: Vec::new(), prints: Vec::new(), pads: Vec::new(), up: Vec::new(), phones: Vec::new(), serials: Vec::new(), seen: BTreeSet::new(), moved: BTreeSet::new(), at: 0 }
    }

    fn hub(&self, p: usize) -> Option<usize> {
        self.hubs.iter().position(|h| h.d.slot as usize == p >> 8)
    }

    /// Il posto `p`: c'è qualcosa, e se da allora è stato staccato o collegato.
    fn port(&mut self, p: usize) -> (bool, bool) {
        if p >> 8 == 0 {
            return self.hc.port(p);
        }
        let Some(k) = self.hub(p) else { return (false, false) };
        let h = &mut self.hubs[k];
        h.hub.port(&mut Port::control(&mut self.hc, &mut h.d), p as u8)
    }

    /// Reset e indirizzo del dispositivo al posto `p`.
    fn open(&mut self, p: usize) -> Option<Dev> {
        if p >> 8 == 0 {
            return self.hc.address(p);
        }
        let k = self.hub(p)?;
        let h = &mut self.hubs[k];
        let speed = h.hub.reset(&mut Port::control(&mut self.hc, &mut h.d), p as u8, &mut |ms| {
            crate::blkdev::wait_until(ms as u64 * 1000, || false);
        })?;
        let Some(path) = h.d.path.child(h.d.slot, p as u8, speed) else {
            crate::kprintln!("[avviso] USB: troppi hub in fila");
            return None;
        };
        self.hc.open(path, p)
    }

    /// Toglie ciò che c'era al posto `p`; per un hub, prima tutto quello che ha sotto.
    fn drop_at(&mut self, p: usize) {
        self.seen.remove(&p);
        let hub = self.hubs.iter().position(|h| h.d.port == p).map(|k| self.hubs.remove(k));
        if let Some(h) = &hub {
            let below = place(h.d.slot, 0)..=place(h.d.slot, 255);
            self.moved.retain(|p| !below.contains(p));
            while let Some(&q) = self.seen.range(below.clone()).next() {
                self.drop_at(q);
            }
        }
        while let Some(k) = self.devs.iter().position(|d| d.0.port == p) {
            let (d, mut eps) = self.devs.remove(k);
            for p in eps.iter_mut().filter_map(|e| e.pad.as_mut()) {
                p.release(&mut |m| self.up.push(Nav::Mouse(m)));
            }
            self.hc.disable(d);
        }
        while let Some(k) = self.cams.iter().position(|c| c.d.port == p) {
            self.cams.remove(k).end(&mut self.hc);
        }
        while let Some(k) = self.disks.iter().position(|m| m.d.port == p) {
            // Lo slot si spegne prima di liberare gli anelli e il buffer.
            let m = self.disks.remove(k);
            self.hc.free_slot(m.d.slot);
        }
        // Si butta in fondo, a slot spento: il controller usa la sua memoria fino ad allora.
        let mut phone = self.phones.iter().position(|x| x.port == p).map(|k| self.phones.remove(k));
        if let Some(d) = phone.as_mut().and_then(|x| x.own.take()) {
            self.hc.disable(d);
        }
        while let Some(k) = self.ptps.iter().position(|c| c.d.port == p) {
            let c = self.ptps.remove(k);
            self.hc.disable(c.d);
        }
        while let Some(k) = self.prints.iter().position(|c| c.d.port == p) {
            // Lo slot si spegne prima di liberare gli anelli e i buffer.
            let c = self.prints.remove(k);
            self.hc.free_slot(c.d.slot);
        }
        while let Some(k) = self.pads.iter().position(|c| c.d.port == p) {
            let mut c = self.pads.remove(k);
            c.gone(&mut |n| self.up.push(n));
            self.hc.free_slot(c.d.slot);
        }
        while let Some(k) = self.serials.iter().position(|c| c.d.port == p) {
            let c = self.serials.remove(k);
            self.hc.free_slot(c.d.slot);
        }
        while let Some(k) = self.nets.iter().position(|n| n.0 == p) {
            let n = self.nets.remove(k);
            crate::usbnet::stop(&mut self.hc, n.1);
        }
        while let Some(k) = self.radios.iter().position(|r| r.0 == p) {
            let r = self.radios.remove(k);
            crate::wifi::stop(&mut self.hc, r.1, false);
            crate::btusb::stop(&mut self.hc, r.1);
        }
        // La scheda la toglie il motore, che poi libera lo slot.
        self.sounds.retain(|x| x.0 != p || {
            x.1.store(false, Relaxed);
            false
        });
        crate::kprintln!(if hub.is_some() { "[usb] staccato un hub" } else { "[usb] staccato un dispositivo" });
        if let Some(h) = hub {
            self.hc.disable(h.d);
        }
    }

    /// Gli hub con le porte già guardate possono avvisare di nuovo.
    fn arm(&mut self) {
        for h in self.hubs.iter_mut().filter(|h| h.idle) {
            if core::mem::take(&mut h.halted) && !self.hc.reset_endpoint(&h.d, h.dci, &h.ring) {
                h.halted = true;
                self.at = crate::timer::now_us() + 1_000_000;
                continue;
            }
            if core::mem::take(&mut h.own) {
                h.hub.quiet(&mut Port::control(&mut self.hc, &mut h.d));
            }
            h.idle = false;
            h.ring.push(h.buf, h.len, TRB_NORMAL << 10 | ISP | IOC);
            self.hc.ring_db(h.d.slot, h.dci);
        }
    }
}

impl State {
    /// Guarda il posto `p` del controller `h`: chi se n'è andato lascia il posto, chi arriva si avvia.
    fn change(&mut self, h: usize, p: usize) {
        let host = &mut self.hosts[h];
        if p == 0 || p >> 8 == 0 && p > host.hc.ports {
            return;
        }
        let (on, moved) = host.port(p);
        let seen = host.seen.contains(&p);
        // Una scheda di rete ferma si spegne e si riaccende.
        let moved = moved || host.nets.iter().any(|n| n.0 == p && n.2.load(Relaxed));
        if seen && (!on || moved) {
            // I tasti che un controller di gioco teneva giù tornano su.
            host.drop_at(p);
            let nav = core::mem::take(&mut host.up);
            nav.into_iter().for_each(|n| self.nav(n));
            // I tasti che aveva giù non restano premuti.
            self.held = 0;
            self.keyboard([0; 8], false);
            self.dita.push_back(Dito::Via);
        }
        if on && (!seen || moved) {
            self.plug(h, p);
        }
    }

    /// Avvia ciò che c'è al posto `p`. Le porte di un hub si guardano dopo, quando sono accese.
    fn plug(&mut self, h: usize, p: usize) {
        let host = &mut self.hosts[h];
        host.seen.insert(p);
        // Al primo giro qualche dispositivo non risponde.
        let Some(d) = host.open(p).or_else(|| host.open(p)) else { return };
        let player = host.pads.iter().map(|p| p.count()).sum::<usize>() as u8 + crate::btusb::players();
        let mut sound = |host: &mut Host, d, c| {
            let here = Arc::new(AtomicBool::new(true));
            host.sounds.push((p, here.clone()));
            self.sounds.push((host.id, d, c, here));
        };
        match attach(&mut host.hc, d, player) {
            Some(Found::Hid(d, eps)) => host.devs.push((d, eps)),
            Some(Found::Hub(x)) => {
                host.moved.extend((1..=x.hub.ports as usize).map(|q| place(x.d.slot, q)));
                host.at = crate::timer::now_us() + (x.hub.wait_ms as u64 + 100) * 1000;
                host.hubs.push(x);
            }
            Some(Found::Cam(cam, c)) => {
                if crate::usbsnd::is_audio(&c) {
                    sound(host, cam.d.clone(), c);
                }
                host.cams.push(cam);
            }
            Some(Found::Disk(m)) => host.disks.push(m),
            Some(Found::Ptp(c, x)) => {
                host.ptps.push(c);
                host.phones.extend(x);
            }
            Some(Found::Phone(x)) => host.phones.push(x),
            Some(Found::Serial(x)) => host.serials.push(x),
            Some(Found::Print(c)) => host.prints.push(c),
            Some(Found::Pads(c)) => host.pads.push(c),
            Some(Found::Net(k, broken)) => host.nets.push((p, k, broken)),
            Some(Found::Radio(d, c, id)) => {
                host.radios.push((p, host.hc.doorbell(d.slot)));
                self.radios.push((host.id, d, c, id));
            }
            Some(Found::Sound(d, c)) => sound(host, Arc::new(d), c),
            None => {}
        }
    }

    /// I posti cambiati del controller `h`, se è ora.
    fn look(&mut self, h: usize) {
        while crate::timer::now_us() >= self.hosts[h].at {
            let Some(p) = self.hosts[h].moved.pop_first() else { return self.hosts[h].arm() };
            self.change(h, p);
        }
    }
}

/// Interfacce HID boot (al massimo 2) di un descrittore di configurazione:
/// (interfaccia, mouse, endpoint interrupt IN, pacchetto max, bInterval). Serve anche a `bce.rs`.
pub fn boot_ifs(c: &[u8]) -> Vec<(u8, bool, u8, u32, u8)> {
    let mut ifs = Vec::new();
    let (mut i, mut cur) = (0, None);
    while i + 2 <= c.len() && ifs.len() < 2 {
        let len = c[i] as usize;
        if len < 2 || i + len > c.len() {
            break;
        }
        let x = &c[i..i + len];
        match x[1] {
            4 if len >= 9 => cur = (x[5] == 3 && x[6] == 1 && matches!(x[7], 1 | 2)).then_some((x[2], x[7] == 2)),
            5 if len >= 7 && x[2] & 0x80 != 0 && x[3] & 3 == 3 => {
                if let Some((intf, mouse)) = cur.take() {
                    let mps = (u16::from_le_bytes([x[4], x[5]]) & 0x7FF).clamp(1, 1024) as u32;
                    ifs.push((intf, mouse, x[2], mps, x[6]));
                }
            }
            _ => {}
        }
        i += len;
    }
    ifs
}

enum Found {
    Hid(Dev, Vec<Ep>),
    Hub(HubDev),
    /// Con la sua configurazione: può avere anche un microfono.
    Cam(crate::uvc::Cam, Vec<u8>),
    Disk(crate::usbatom::Msc),
    /// Fotocamera o telefono, e il suo debug USB se è acceso.
    Ptp(crate::usbptp::Ptp, Option<crate::usbadb::Phone>),
    Phone(crate::usbadb::Phone),
    Print(crate::usbprint::Printer),
    Pads(crate::usbpad::Pads),
    Serial(crate::usbser::Ser),
    /// Scheda di rete accesa: posto in `usbnet.rs` e segno di guasto.
    Net(usize, Arc<AtomicBool>),
    /// Wi-Fi o Bluetooth, con la sua configurazione e i suoi numeri (produttore, prodotto): parte come l'audio.
    Radio(Dev, Vec<u8>, (u16, u16)),
    /// Scheda audio, con la sua configurazione: parte quando il controller è al suo posto.
    Sound(Dev, Vec<u8>),
}

/// Accende un hub, con l'endpoint che avvisa quando cambia una porta.
fn hub(hc: &mut Hc, mut d: Dev, e: haiku_usb::desc::Endpoint, config: u8) -> Option<HubDev> {
    let (ring, len) = (Ring::new(d.at(EP_RING[0])), (e.max_packet as u32 & 0x7FF).clamp(1, 64));
    let ep = (e.addr, 7, len, crate::xhci::interval(d.high(), e.interval), ring.base() as u64);
    let path = d.path;
    let x = if hc.configure(&mut d, config, &[ep]) { Hub::open(&mut Port::control(hc, &mut d), &path).ok() } else { None };
    // Il controller deve sapere che è un hub prima di parlare a chi ci sta sotto.
    if let Some(x) = x {
        d.hub = Some((x.ports, x.think));
        if hc.endpoints(&mut d, &[], &[]) {
            crate::kprintln!(&alloc::format!("[ok] hub USB alla porta {path}: {} porte", x.ports));
            let (dci, buf) = (2 * (e.addr & 0xF) as u32 + 1, d.at(DEV_BUF) as u64);
            return Some(HubDev { d, hub: x, dci, ring, buf, len, idle: true, halted: false, own: false });
        }
    }
    crate::kprintln!(&alloc::format!("[avviso] hub USB alla porta {path}: non si accende"));
    hc.disable(d);
    None
}

/// Configura un dispositivo con interfacce HID boot (tastiera e/o mouse), un hub, una rete o una webcam.
fn attach(hc: &mut Hc, mut d: Dev, player: u8) -> Option<Found> {
    let Some(n) = hc.config_desc(&mut d, 0) else {
        hc.disable(d);
        return None;
    };
    let c = hc.ctrl_buf(n).to_vec();
    // Scoperta in sola lettura e piano di atomi (`usbatom.rs`, docs/atomic-protocols.md): tastiera e
    // mouse boot partono solo se il piano li dà completi; mass storage e grezzo li attiva `usbatom`.
    let plan = crate::usbatom::plan(hc, &mut d);
    if let Some((f, pl, e)) = plan.as_ref().and_then(|(f, pl)| Some((f, pl, crate::usbatom::hub(pl)?))) {
        crate::usbatom::record(f, pl, &[]);
        return hub(hc, d, e, c[5]).map(Found::Hub);
    }
    // Controller di gioco. Quelli conosciuti prima di tutto: qualcuno fa anche tastiera e mouse, o audio.
    // Quelli che si descrivono da sé dopo gli schermi a tocco, e mai al posto di una tastiera.
    let pads = plan.as_ref().map(|(f, _)| haiku_gamepad::find((f.dev.vendor, f.dev.product), &c)).unwrap_or_default();
    let (mine, plain): (Vec<_>, Vec<_>) = pads.into_iter().partition(|p| !p.kind.described());
    let game = |hc: &mut Hc, d: Dev, v: &[haiku_gamepad::Found]| {
        let Some((f, pl)) = plan.as_ref().filter(|_| !v.is_empty()) else { return Err(d) };
        let p = crate::usbpad::open(hc, d, c[5], (f.dev.vendor, f.dev.product), v, player)?;
        crate::usbatom::record(f, pl, &[]);
        Ok(Found::Pads(p))
    };
    d = match game(hc, d, &mine) {
        Ok(p) => return Some(p),
        Err(d) => d,
    };
    if let Some((f, pl)) = &plan {
        if let Some((at, t, fields)) = crate::usbtouch::find(hc, &mut d, &c) {
            crate::usbatom::record(f, pl, &[]);
            return boot(hc, d, &c, &boot_ifs(&c), None, Some((at, t, fields)));
        }
    }
    if boot_ifs(&c).is_empty() {
        d = match game(hc, d, &plain) {
            Ok(p) => return Some(p),
            Err(d) => d,
        };
    }
    let ifs = match &plan {
        Some((_, pl)) if crate::usbatom::has_boot_hid(pl) => boot_ifs(&c),
        _ => Vec::new(),
    };
    if let Some((f, pl)) = plan.as_ref().filter(|_| ifs.is_empty()) {
        let id = (f.dev.vendor, f.dev.product);
        if crate::ar9271::is(id) || crate::btusb::is(id.0, (f.dev.class, f.dev.sub, f.dev.proto), &c) {
            crate::usbatom::record(f, pl, &[]);
            return Some(Found::Radio(d, c, id));
        }
    }
    // Stampanti prima della rete e dei dischi: molte hanno anche lo scanner, il fax o il lettore di schede.
    if let Some((f, pl)) = plan.as_ref().filter(|_| ifs.is_empty()) {
        d = match crate::usbprint::open(hc, d, &c, f.product.as_str()) {
            Ok(p) => {
                crate::usbatom::record(f, pl, &[]);
                return Some(Found::Print(p));
            }
            Err(d) => d,
        };
    }
    // Rete prima dell'audio e del grezzo: gli adattatori offrono anche una configurazione privata.
    if let Some((f, pl)) = plan.as_ref().filter(|(_, pl)| ifs.is_empty() && !crate::usbatom::has_video(pl)) {
        if let Some(e) = crate::usbnet::find(hc, &mut d, f.dev.configs) {
            crate::usbatom::record(f, pl, &[]);
            return crate::usbnet::start(hc, d, e, (f.dev.vendor, f.dev.product)).map(|(k, b)| Found::Net(k, b));
        }
    }
    let adb = haiku_adb::usb::find(&c);
    if let Some((f, pl)) = &plan {
        if !ifs.is_empty() {
            crate::usbatom::record(f, pl, &[]);
        } else if let Some(u) = crate::usbatom::ptp(pl).filter(|_| !crate::usbatom::has_video(pl)) {
            crate::usbatom::record(f, pl, &[]);
            return match crate::usbptp::open(hc, d, f, u) {
                Ok(mut p) => {
                    let x = adb.and_then(|a| crate::usbadb::open(hc, &mut p.d, a, &p.name));
                    Some(Found::Ptp(p, x))
                }
                Err(d) => phone(hc, d, c[5], adb, f.product.as_str()),
            };
        } else if adb.is_some() && !crate::usbatom::has_video(pl) {
            crate::usbatom::record(f, pl, &[]);
            return phone(hc, d, c[5], adb, f.product.as_str());
        } else if crate::usbsnd::is_audio(&c) && !crate::usbatom::has_video(pl) {
            crate::usbatom::record(f, pl, &[]);
        } else if !crate::usbatom::has_video(pl) {
            // Prima il disco, se c'è anche quello: un dispositivo qui fa una cosa sola.
            let port = f.config().ok().and_then(|c| haiku_usb::serial::find((f.dev.vendor, f.dev.product), &c));
            if let Some(port) = port.filter(|_| !crate::usbatom::has_disk(pl)) {
                crate::usbatom::record(f, pl, &[]);
                match crate::usbser::attach(hc, d, c[5], port, f.product.as_str()) {
                    Ok(s) => return Some(Found::Serial(s)),
                    Err(x) => d = x,
                }
            }
            return crate::usbatom::activate(hc, d, f, pl).map(Found::Disk);
        }
    }
    if ifs.is_empty() {
        return match crate::uvc::attach(hc, d, &c) {
            Ok(cam) => Some(Found::Cam(cam, c)),
            Err(mut d) => {
                if crate::usbsnd::is_audio(&c) && hc.configure(&mut d, c[5], &[]) {
                    return Some(Found::Sound(d, c));
                }
                hc.disable(d);
                None
            }
        };
    }
    let apple = plan.as_ref().filter(|(f, _)| f.dev.vendor == 0x05AC).map(|(f, _)| f.dev.product);
    boot(hc, d, &c, &ifs, apple, None)
}

/// Un telefono col solo debug USB. Senza, il dispositivo si spegne.
fn phone(hc: &mut Hc, mut d: Dev, config: u8, a: Option<haiku_adb::usb::AdbInterface>, name: &str) -> Option<Found> {
    let x = a.filter(|_| hc.configure(&mut d, config, &[])).and_then(|a| crate::usbadb::open(hc, &mut d, a, name));
    match x {
        Some(mut x) => {
            x.own = Some(d);
            Some(Found::Phone(x))
        }
        None => {
            hc.disable(d);
            None
        }
    }
}

type Touching = (crate::usbtouch::Place, alloc::boxed::Box<crate::usbtouch::Touch>, Vec<haiku_hid::Field>);

/// Accende tastiere e mouse boot (`apple`: il prodotto, se è di Apple), e prima di loro lo schermo a tocco.
/// Due endpoint in tutto.
fn boot(hc: &mut Hc, mut d: Dev, c: &[u8], ifs: &[(u8, bool, u8, u32, u8)], apple: Option<u16>, touch: Option<Touching>) -> Option<Found> {
    let mut all: Vec<_> = touch.iter().map(|t| (t.0 .0, false, t.0 .1, t.0 .2, t.0 .3)).chain(ifs.iter().copied()).collect();
    all.truncate(EP_RING.len());
    let ifs = all;
    let mut touch = touch.map(|t| (t.1, t.2));
    let config = c[5];
    // Velocità dal contesto di slot: high/super speed contano l'intervallo in microframe.
    let hs = d.high();
    let mut eps = Vec::new();
    let mut cfg = Vec::new();
    for (k, &(intf, mouse, addr, mps, int)) in ifs.iter().enumerate() {
        let ring = Ring::new(d.at(EP_RING[k]));
        cfg.push((addr, 7, mps, crate::xhci::interval(hs, int), ring.base() as u64));
        let pad = apple.filter(|_| mouse).and_then(Trackpad::new).map(alloc::boxed::Box::new);
        // Accanto a uno schermo a tocco ognuno ha lo spazio di un suo report.
        let buf = (d.at(DEV_BUF) + if pad.is_some() { 0x200 } else if touch.is_some() { crate::usbtouch::MAX_REPORT * k } else { 64 * k }) as u64;
        eps.push(Ep { dci: 2 * (addr & 0xF) as u32 + 1, ring, buf, mouse, apple: apple.is_some(), pad, intf, touch: None, media: None });
    }
    // Con la sola tastiera il secondo anello è libero: i tasti multimediali stanno in un'interfaccia a parte.
    let extra = (apple.is_none() && touch.is_none() && ifs.len() == 1 && !ifs[0].1).then(|| haiku_usb::hid::extra_if(c, &[ifs[0].0])).flatten();
    if let Some((_, addr, mps, int, _)) = extra {
        let ring = Ring::new(d.at(EP_RING[1]));
        cfg.push((addr, 7, mps, crate::xhci::interval(hs, int), ring.base() as u64));
        let buf = (d.at(DEV_BUF) + 64) as u64;
        eps.push(Ep { dci: 2 * (addr & 0xF) as u32 + 1, ring, buf, mouse: false, apple: false, pad: None, intf: extra.map_or(0, |e| e.0), touch: None, media: Some((Vec::new(), 0)) });
    }
    if !hc.configure(&mut d, config, &cfg) {
        hc.disable(d);
        return None;
    }
    for (k, e) in eps.iter_mut().enumerate() {
        // Il trackpad grezzo; se non ci sta, resta un mouse come gli altri.
        // Un modello nuovo può rispondere più tardi: ci si riprova al primo rapporto, che è da mouse.
        if let Some(s) = e.pad.as_ref().map(|p| p.switch) {
            if !raw_mode(hc, &mut d, s, e.intf) && s == Switch::Old {
                e.pad = None;
            }
        }
        if let Some(m) = &mut e.media {
            if let Some((intf, .., n)) = extra {
                // Il report descriptor, poi rapporti solo quando cambiano.
                if let Some(got) = hc.control(&mut d, 0x81, 6, 0x2200, intf as u16, n.min(1024)) {
                    m.0 = hc.ctrl_buf(got).to_vec();
                }
                let _ = hc.control(&mut d, 0x21, 0x0A, 0, intf as u16, 0);
            }
        } else if let Some((t, fields)) = touch.take() {
            t.start(hc, &mut d, ifs[k].0, &fields);
            e.touch = Some(t);
        } else if e.pad.is_none() {
            // Protocollo boot, rapporti solo quando cambiano (la ripetizione la facciamo noi).
            let _ = hc.control(&mut d, 0x21, 0x0B, 0, ifs[k].0 as u16, 0);
            let _ = hc.control(&mut d, 0x21, 0x0A, 0, ifs[k].0 as u16, 0);
        }
        e.ring.push(e.buf, e.len(), TRB_NORMAL << 10 | ISP | IOC);
        hc.ring_db(d.slot, e.dci);
    }
    Some(Found::Hid(d, eps))
}

/// Chiede i dati grezzi al trackpad (`haiku_touch::apple`).
fn raw_mode(hc: &mut Hc, d: &mut Dev, s: Switch, intf: u8) -> bool {
    match s {
        Switch::None => true,
        // Prima il modo mouse (8) e poi quello grezzo (1): dopo un reset uno solo non sempre basta.
        Switch::Old => [8, 1].into_iter().all(|m| {
            if hc.control(d, 0xA1, 0x01, 0x0300, 0, 8) != Some(8) {
                return false;
            }
            hc.ctrl_buf_mut(8)[0] = m;
            let ok = hc.control(d, 0x21, 0x09, 0x0300, 0, 8).is_some();
            crate::blkdev::wait_until(1_000, || false);
            ok
        }),
        Switch::New => {
            hc.ctrl_buf_mut(2).copy_from_slice(&NEW_MODE);
            hc.control(d, 0x21, 0x09, 0x0302, intf as u16, 2).is_some()
        }
    }
}

impl Ep {
    fn len(&self) -> u32 {
        match (&self.pad, &self.touch) {
            (Some(_), _) => haiku_touch::apple::BUF as u32,
            (_, Some(t)) => t.len,
            _ if self.media.is_some() => 64,
            _ => 8,
        }
    }
}

/// Prende ogni controller e avvia le periferiche, anche dietro gli hub. Ritorna quante tastiere e mouse.
pub fn init() -> usize {
    // SAFETY: solo il core 0 legge l'ingresso.
    let s = unsafe { (*core::ptr::addr_of_mut!(STATE)).get_or_insert_with(|| State::new(Vec::new())) };
    let mut n = 0;
    Hc::each(|base| {
        let Some(hc) = Hc::init(base) else { return false };
        let ports = hc.ports;
        let h = s.hosts.len();
        s.hosts.push(Host::new(hc));
        for p in 1..=ports {
            let (on, _) = s.hosts[h].hc.port(p);
            if on {
                s.plug(h, p);
            }
        }
        // Gli hub, anche in fila: si guarda finché non ce n'è altri.
        while !s.hosts[h].moved.is_empty() {
            let at = s.hosts[h].at;
            crate::blkdev::wait_until(at.saturating_sub(crate::timer::now_us()), || false);
            s.look(h);
        }
        n += s.hosts[h].devs.iter().map(|d| d.1.len()).sum::<usize>();
        false
    });
    n
}

/// Controller arrivato a sistema acceso: avvia ciò che ha attaccato (gli hub li guarda `poll`).
/// Torna il suo nome, per [`unplug`].
pub fn hot(hc: Hc) -> usize {
    // SAFETY: solo il core 0 legge l'ingresso.
    let s = unsafe { (*core::ptr::addr_of_mut!(STATE)).get_or_insert_with(|| State::new(Vec::new())) };
    let ports = hc.ports;
    let host = Host::new(hc);
    let id = host.id;
    s.hosts.push(host);
    let h = s.hosts.len() - 1;
    for p in 1..=ports {
        if s.hosts[h].hc.port(p).0 {
            s.plug(h, p);
        }
    }
    id
}

/// Il controller `id` se ne va: si fermano i suoi dispositivi, poi lui.
pub fn unplug(id: usize) {
    let Some(s) = state() else { return };
    s.radios.retain(|r| r.0 != id);
    s.sounds.retain(|x| x.0 != id);
    let Some(h) = s.hosts.iter().position(|h| h.id == id) else { return };
    while let Some(p) = s.hosts[h].seen.first().copied() {
        s.hosts[h].drop_at(p);
    }
    // Il motore lascia subito le schede staccate, coi giri fermi: dopo di qui l'interrupt del suono non
    // tocca più né i registri del controller né la sua memoria.
    crate::snd::with(|e| e.rest());
    let Some(s) = state() else { return };
    s.hosts.remove(h);
    s.keyboard([0; 8], false);
}

/// Tastiere e mouse accesi (prove).
#[cfg(feature = "pcie-test")]
pub fn inputs() -> usize {
    state().map_or(0, |s| s.hosts.iter().flat_map(|h| &h.devs).map(|d| d.1.len()).sum())
}

/// Memoria DMA per i dispositivi del controller `i`.
pub fn pool(i: usize) -> Option<crate::blkdev::Mem> {
    hc(i, |h| h.pool.clone())
}

/// Dà al motore audio le schede trovate: dopo il timer, che lo fa girare. Vero se ce n'era.
pub fn sounds() -> bool {
    let new = state().map(|s| core::mem::take(&mut s.sounds)).unwrap_or_default();
    let any = !new.is_empty();
    for (h, d, c, here) in new {
        crate::usbsnd::start(h, d, &c, here);
    }
    any
}

/// Avvia Wi-Fi e Bluetooth trovati.
pub fn radios() {
    for (h, d, c, id) in state().map(|s| core::mem::take(&mut s.radios)).unwrap_or_default() {
        if crate::ar9271::is(id) {
            crate::wifi::start(h, d, &c);
        } else {
            crate::btusb::start(h, d, &c, id);
        }
    }
}

/// Prima di S3 i controller si spengono: al risveglio non ricorderebbero niente.
pub fn sleep() {
    let Some(s) = state() else { return };
    s.hosts.iter().flat_map(|h| &h.sounds).for_each(|x| x.1.store(false, Relaxed));
    // Le schede audio si chiudono finché il controller risponde.
    crate::snd::with(|e| e.rest());
    s.sounds.clear();
    s.radios.clear();
    for h in &mut s.hosts {
        for n in core::mem::take(&mut h.nets) {
            crate::usbnet::stop(&mut h.hc, n.1);
        }
        for r in core::mem::take(&mut h.radios) {
            crate::wifi::stop(&mut h.hc, r.1, true);
            crate::btusb::stop(&mut h.hc, r.1);
        }
    }
    s.hosts.clear();
    s.keyboard([0; 8], false);
    s.dita.push_back(Dito::Via);
    pci::scan(|d| if (d.class, d.sub, d.prog_if) == (0x0C, 3, 0x30) { s.kept.push((d, pci::save(d))) });
}

pub fn wake() {
    for (d, r) in state().map(|s| core::mem::take(&mut s.kept)).unwrap_or_default() {
        pci::restore(d, r);
    }
    init();
    sounds();
    radios();
}

/// Il controller numero `i`, per chi ha un dispositivo suo sopra (audio).
pub fn hc<R>(i: usize, f: impl FnOnce(&mut Hc) -> R) -> Option<R> {
    state()?.hosts.iter_mut().find(|h| h.id == i).map(|h| f(&mut h.hc))
}

fn always() -> &'static mut State {
    // SAFETY: solo il core 0 legge l'ingresso.
    unsafe { (*core::ptr::addr_of_mut!(STATE)).get_or_insert_with(|| State::new(Vec::new())) }
}

/// Rapporto dai gesti di un touchpad di un altro driver.
pub fn gesture(r: [u8; 4]) {
    always().gesture(&r);
}

/// Rapporto boot da un altro driver (tastiera e trackpad del T2, `bce.rs`). Crea lo stato se
/// non c'erano dispositivi xHCI.
pub fn feed(mouse: bool, r: &[u8]) {
    let s = always();
    match (mouse, r.len()) {
        (_, 0..=2) => {}
        (true, _) => s.mouse(r),
        (false, n) => {
            let mut k = [0u8; 8];
            k[..n.min(8)].copy_from_slice(&r[..n.min(8)]);
            s.keyboard(k, true);
        }
    }
}

/// Un controller di gioco Bluetooth usato come tastiera e mouse.
pub fn feed_nav(n: Nav) {
    always().nav(n);
}

/// Vale anche per chi arriva dopo: lo stato può nascere più tardi, da `feed`.
static WHEEL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Un tasto del suono (tastiere e cuffie Bluetooth), giù o su.
pub fn feed_media(usage: u16, down: bool) {
    // SAFETY: come `feed`.
    let s = unsafe { (*core::ptr::addr_of_mut!(STATE)).get_or_insert_with(|| State::new(Vec::new())) };
    if down && s.media.len() < 32 {
        s.media.push_back(usage);
    }
    // Si ripete solo il volume, come i tasti normali.
    if down && matches!(usage, 0xE9 | 0xEA) {
        (s.louder, s.again) = (usage, crate::timer::now_us() + 500_000);
    } else if s.louder == usage {
        s.louder = 0;
    }
}

/// Il prossimo tasto del suono, per la scrivania.
pub fn media() -> Option<u16> {
    let s = state()?;
    let now = crate::timer::now_us();
    if s.louder != 0 && now >= s.again {
        s.again = now + 100_000;
        s.media.push_back(s.louder);
    }
    s.media.pop_front()
}

/// Il decodificatore della scrivania vuole pacchetti mouse da 4 byte.
pub fn set_wheel(on: bool) {
    WHEEL.store(on, Relaxed);
}

/// Ci sono byte già pronti: vanno presi prima di altri, per non spezzare un pacchetto.
pub fn queued() -> bool {
    state().is_some_and(|s| !s.q.is_empty())
}

/// Dito su uno schermo: da qui, o da uno su I2C (`i2chid.rs`).
pub fn tocca(e: Dito) {
    // SAFETY: come in `feed`.
    let s = unsafe { (*core::ptr::addr_of_mut!(STATE)).get_or_insert_with(|| State::new(Vec::new())) };
    metti(&mut s.dita, e);
}

/// Prossimo evento di uno schermo a tocco. Li raccoglie `byte`, che va chiamata prima.
pub fn dito() -> Option<Dito> {
    state()?.dita.pop_front()
}

/// Prossimo byte PS/2 dai dispositivi USB: `(byte, mouse)`.
pub fn byte() -> Option<(u8, bool)> {
    if state().is_none_or(|s| s.q.is_empty()) {
        crate::bce::poll();
        crate::i2chid::poll();
        crate::usbbus::poll();
        if let Some(s) = state() {
            poll(s);
        }
        radios();
        crate::wifi::tick();
        crate::btusb::tick();
    }
    state()?.q.pop_front()
}

fn poll(s: &mut State) {
    for h in 0..s.hosts.len() {
        // Un numero massimo per giro: il resto al prossimo, anche se il controller non smette mai.
        for _ in 0..4096 {
            let Some(e) = s.hosts[h].hc.event() else { break };
            let host = &mut s.hosts[h];
            if e.kind() == EVT_PORT {
                // Si guarda quando il contatto ha smesso di ballare.
                host.moved.insert(e.param as usize >> 24 & 0xFF);
                host.at = crate::timer::now_us() + 150_000;
            }
            if e.kind() != EVT_TRANSFER {
                continue;
            }
            if let Some(c) = host.cams.iter_mut().find(|c| c.d.slot == e.slot()) {
                c.event(&mut host.hc, &e);
                continue;
            }
            if let Some(p) = host.phones.iter_mut().find(|p| p.mine(&e)) {
                p.event(&host.hc, &e);
                continue;
            }
            if let Some(p) = host.serials.iter_mut().find(|p| p.d.slot == e.slot()) {
                p.event(&host.hc, &e);
                continue;
            }
            if let Some(p) = host.prints.iter_mut().find(|p| p.d.slot == e.slot()) {
                p.event(&mut host.hc, &e);
                continue;
            }
            if let Some(p) = host.pads.iter_mut().find(|p| p.d.slot == e.slot()) {
                p.event(&mut host.hc, &e);
                continue;
            }
            if let Some(x) = host.hubs.iter_mut().find(|x| x.d.slot == e.slot() && x.dci == e.ep()) {
                x.idle = true;
                x.halted = !matches!(e.code(), 1 | 13);
                let got = x.len.saturating_sub(e.status & 0xFF_FFFF) as usize;
                // SAFETY: buffer DMA dell'hub, `len` byte al massimo; il controller ha finito di scriverlo.
                let bits = if x.halted { &[][..] } else { unsafe { core::slice::from_raw_parts(x.buf as *const u8, got) } };
                let on = |q: usize| bits.get(q / 8).is_some_and(|b| b >> (q % 8) & 1 != 0);
                x.own |= on(0);
                host.moved.extend((1..=x.hub.ports as usize).filter(|&q| on(q)).map(|q| place(x.d.slot, q)));
                host.at = crate::timer::now_us() + if x.halted { 1_000_000 } else { 150_000 };
                continue;
            }
            let Some((d, eps)) = host.devs.iter_mut().find(|d| d.0.slot == e.slot()) else { continue };
            let Some(ep) = eps.iter_mut().find(|p| p.dci == e.ep()) else { continue };
            let got = ep.len().saturating_sub(e.status & 0xFF_FFFF) as usize;
            if let Some(pad) = &mut ep.pad {
                let mut out = Vec::new();
                if matches!(e.code(), 1 | 13) {
                    // SAFETY: buffer DMA del trackpad, `got` byte scritti dal controller.
                    let r = unsafe { core::slice::from_raw_parts(ep.buf as *const u8, got) };
                    pad.typing(TYPED.load(Relaxed));
                    pad.feed(r, crate::timer::now_us(), &mut |m| out.push(m));
                }
                ep.ring.push(ep.buf, ep.len(), TRB_NORMAL << 10 | ISP | IOC);
                host.hc.ring_db(d.slot, ep.dci);
                out.into_iter().for_each(|m| s.gesture(&m));
                continue;
            }
            let len = ep.len();
            if let Some((desc, down)) = &mut ep.media {
                let mut new = None;
                if matches!(e.code(), 1 | 13) {
                    // SAFETY: buffer DMA di questo endpoint, 64 byte; il controller ha finito di scriverlo.
                    let r = unsafe { core::slice::from_raw_parts(ep.buf as *const u8, got) };
                    new = haiku_usb::hid::media(desc, r);
                }
                let old = *down;
                *down = new.unwrap_or(old);
                ep.ring.push(ep.buf, len, TRB_NORMAL << 10 | ISP | IOC);
                host.hc.ring_db(d.slot, ep.dci);
                new.into_iter().for_each(|new| s.media(old, new));
                continue;
            }
            let mut boot = None;
            if let Some(t) = &mut ep.touch {
                if matches!(e.code(), 1 | 13) {
                    // SAFETY: buffer DMA di questo endpoint, `MAX_REPORT` byte; il controller ha finito di scriverlo.
                    let r = unsafe { core::slice::from_raw_parts(ep.buf as *const u8, got) };
                    boot = t.boot(r);
                    if boot.is_none() {
                        t.report(r, |x| metti(&mut s.dita, x));
                    }
                }
                ep.ring.push(ep.buf, len, TRB_NORMAL << 10 | ISP | IOC);
                host.hc.ring_db(d.slot, ep.dci);
                if cfg!(feature = "usb-test") {
                    match &boot {
                        Some(crate::usbtouch::Boot::Keys(k)) => trace(false, k),
                        Some(crate::usbtouch::Boot::Mouse(v)) => v.iter().for_each(|m| trace(true, m)),
                        _ => {}
                    }
                }
                match boot {
                    Some(crate::usbtouch::Boot::Keys(k)) => s.keyboard(k, false),
                    Some(crate::usbtouch::Boot::Mouse(v)) => v.iter().for_each(|m| s.mouse(m)),
                    Some(crate::usbtouch::Boot::Media(old, new)) => s.media(old, new),
                    _ => {}
                }
                continue;
            }
            let mut r = [0u8; 8];
            // SAFETY: buffer DMA del dispositivo, 64 byte per endpoint.
            unsafe { core::ptr::copy_nonoverlapping(ep.buf as *const u8, r.as_mut_ptr(), 8) };
            let ok = matches!(e.code(), 1 | 13);
            ep.ring.push(ep.buf, ep.len(), TRB_NORMAL << 10 | ISP | IOC);
            host.hc.ring_db(d.slot, ep.dci);
            let (mouse, apple) = (ep.mouse, ep.apple);
            if cfg!(feature = "usb-test") && ok && got >= 3 {
                trace(mouse, &r[..got]);
            }
            match (ok, mouse) {
                (true, true) if got >= 3 => s.mouse(&r[..got]),
                (true, false) if got >= 3 => s.keyboard(r, apple),
                _ => {}
            }
        }
    }
    let now = crate::timer::now_us();
    let (mut nav, mut gesti) = (Vec::new(), Vec::new());
    crate::usbadb::tick();
    for h in &mut s.hosts {
        for p in &mut h.pads {
            p.tick(&mut h.hc, now, &mut |n| nav.push(n));
        }
        for p in &mut h.prints {
            p.tick(&mut h.hc, now);
        }
        for (d, eps) in &mut h.devs {
            for e in eps {
                let Some(p) = &mut e.pad else { continue };
                if p.tick(now, &mut |m| gesti.push(m)) && !raw_mode(&mut h.hc, d, p.switch, e.intf) {
                    p.switch = Switch::None;
                }
            }
        }
        for p in &mut h.phones {
            p.tick(&h.hc, now);
        }
        for m in &mut h.disks {
            m.look(&mut h.hc);
        }
        // Una alla volta al secondo: un dispositivo guasto non ferma la scrivania.
        for n in h.nets.iter().filter(|n| n.2.load(Relaxed)) {
            if h.moved.insert(n.0) {
                h.at = now + 1_000_000;
            }
        }
    }
    crate::hotnet::watch();
    nav.into_iter().for_each(|n| s.nav(n));
    gesti.into_iter().for_each(|m| s.gesture(&m));
    for h in 0..s.hosts.len() {
        s.look(h);
    }
    if s.held != 0 && crate::timer::now_us() >= s.at {
        s.key(s.held, false);
        s.at = crate::timer::now_us() + EVERY.load(Relaxed) as u64;
    }
}

/// Prova in QEMU (`usb-test`, scripts/test-usb.sh): i primi rapporti sulla seriale.
fn trace(mouse: bool, r: &[u8]) {
    use core::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    if N.fetch_add(1, Ordering::Relaxed) >= 16 {
        return;
    }
    let hex = |b: u8| {
        let d = b"0123456789abcdef";
        [d[(b >> 4) as usize], d[(b & 15) as usize]]
    };
    crate::console::puts(if mouse { "[usb-hid] mouse: rapporto" } else { "[usb-hid] tastiera: rapporto" });
    for &b in r {
        let h = hex(b);
        crate::console::puts(" ");
        crate::console::puts(core::str::from_utf8(&h).unwrap_or("??"));
    }
    crate::console::puts("\n");
}

/// I dischi USB accesi: numero, byte per settore, settori.
pub fn disks() -> Vec<(u32, u32, u64)> {
    let Some(s) = state() else { return Vec::new() };
    s.hosts.iter().flat_map(|h| &h.disks).flat_map(|m| m.disks()).collect()
}

/// Il disco USB numero `id` con il suo controller. `None`: è stato staccato. Come l'ingresso, solo
/// dal core 0.
pub fn with_disk<R>(id: u32, f: impl FnOnce(&mut Hc, &mut crate::usbatom::Msc) -> R) -> Option<R> {
    for h in &mut state()?.hosts {
        if let Some(m) = h.disks.iter_mut().find_map(|m| m.pick(id).then_some(m)) {
            return Some(f(&mut h.hc, m));
        }
    }
    None
}

/// Tutti i controller di gioco attaccati.
pub fn pads(f: impl FnMut(&mut crate::usbpad::Pads)) {
    state().into_iter().flat_map(|s| &mut s.hosts).flat_map(|h| &mut h.pads).for_each(f);
}

/// Tutte le stampanti attaccate, ognuna con il suo controller.
pub fn prints(mut f: impl FnMut(&mut Hc, &mut crate::usbprint::Printer)) {
    for h in state().into_iter().flat_map(|s| &mut s.hosts) {
        for p in &mut h.prints {
            f(&mut h.hc, p);
        }
    }
}

/// La stampante `id`, se è ancora attaccata.
pub fn with_print<R>(id: u32, f: impl FnOnce(&mut Hc, &mut crate::usbprint::Printer) -> R) -> Option<R> {
    let h = state()?.hosts.iter_mut().find(|h| h.prints.iter().any(|p| p.id == id))?;
    let p = h.prints.iter_mut().find(|p| p.id == id)?;
    Some(f(&mut h.hc, p))
}

/// Tutti i telefoni col debug USB, ognuno con il suo controller.
pub fn phones(mut f: impl FnMut(&mut Hc, &mut crate::usbadb::Phone)) {
    for h in state().into_iter().flat_map(|s| &mut s.hosts) {
        for p in &mut h.phones {
            f(&mut h.hc, p);
        }
    }
}

/// Tutte le seriali USB, ognuna con il suo controller.
pub fn serials(mut f: impl FnMut(&mut Hc, &mut crate::usbser::Ser)) {
    for h in state().into_iter().flat_map(|s| &mut s.hosts) {
        for c in &mut h.serials {
            f(&mut h.hc, c);
        }
    }
}

/// Tutte le fotocamere accese, ognuna con il suo controller.
pub fn ptps(mut f: impl FnMut(&mut Hc, &mut crate::usbptp::Ptp)) {
    for h in state().into_iter().flat_map(|s| &mut s.hosts) {
        for c in &mut h.ptps {
            f(&mut h.hc, c);
        }
    }
}

/// La fotocamera `id`, se è ancora attaccata.
pub fn with_ptp<R>(id: u32, f: impl FnOnce(&mut Hc, &mut crate::usbptp::Ptp) -> R) -> Option<R> {
    let h = state()?.hosts.iter_mut().find(|h| h.ptps.iter().any(|c| c.id == id))?;
    let c = h.ptps.iter_mut().find(|c| c.id == id)?;
    Some(f(&mut h.hc, c))
}

/// La prima webcam con il suo controller (per la Fotocamera).
fn cam<R>(f: impl FnOnce(&mut Hc, &mut crate::uvc::Cam) -> R) -> Option<R> {
    let h = state()?.hosts.iter_mut().find(|h| !h.cams.is_empty())?;
    Some(f(&mut h.hc, &mut h.cams[0]))
}

/// Ganci della Fotocamera (`haiku_desk::apps::camera::set_sorgente`).
/// Flusso a `w`×`h` e `fps` fotogrammi; 0 = spento.
pub fn cam_modo(w: u16, h: u16, fps: u32) -> bool {
    cam(|hc, c| if w > 0 { c.start(hc, w, h, fps) } else { c.stop(hc); false }).unwrap_or(false)
}
pub fn cam_frame() -> Option<haiku_desk::apps::camera::Fotogramma> {
    if let Some(s) = state() {
        poll(s);
    }
    cam(|_, c| c.frame()).flatten()
}
pub fn cam_regola(r: [i32; 4]) {
    cam(|hc, c| c.regola(hc, r));
}
pub fn cam_fps(w: u16, h: u16) -> u32 {
    cam(|_, c| c.info.fps_a(w, h)).unwrap_or(0)
}
