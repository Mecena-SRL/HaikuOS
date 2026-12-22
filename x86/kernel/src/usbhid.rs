//! Tastiere e mouse USB (classe HID, protocollo boot) sui controller xHCI (`xhci.rs`): servono
//! sui PC e sui Mac senza PS/2. I rapporti diventano byte PS/2 (set 1 e pacchetti mouse), così
//! la decodifica resta una sola (`input::byte`). Polling dal core 0. Dispositivi sulle
//! porte del controller, anche collegati a macchina accesa, e dietro gli hub USB 2 (non SuperSpeed): di un
//! hub si vede ciò che ha quando lo si collega, non ciò che gli si attacca dopo. Ripetizione dei tasti in software (500 ms, poi 30 al secondo).
//! Accetta anche i rapporti della tastiera e del trackpad interni dei Mac col T2 (`feed`, `bce.rs`).
//! Sugli stessi controller tiene le webcam (`uvc.rs`) e fa partire le schede audio (`usbsnd.rs`): un
//! controller ha un solo padrone.
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::pci;
use crate::xhci::{Dev, Hc, Ring, DEV_BUF, EP_RING, EVT_PORT, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

/// Un'interfaccia HID boot: endpoint interrupt IN con il suo anello.
struct Ep {
    dci: u32,
    ring: Ring,
    buf: u64,
    mouse: bool,
}

struct Host {
    // `hc` per primo: si ferma il controller prima di liberare la memoria dei dispositivi.
    hc: Hc,
    devs: Vec<(Dev, Vec<Ep>)>,
    cams: Vec<crate::uvc::Cam>,
    /// Aperti per i dispositivi che hanno dietro.
    hubs: Vec<Dev>,
    /// Schede audio: porta del controller, e il segno che dice al driver se è ancora attaccata.
    sounds: Vec<(usize, Arc<AtomicBool>)>,
    /// Porte (un bit l'una) con un dispositivo già guardato, e porte cambiate da guardare a `at`.
    seen: u64,
    moved: u64,
    at: u64,
}

struct State {
    hosts: Vec<Host>,
    /// Schede audio trovate e non ancora date al motore: controller, dispositivo, configurazione.
    sounds: Vec<(usize, Dev, Vec<u8>, Arc<AtomicBool>)>,
    q: VecDeque<(u8, bool)>,
    /// Tasto tenuto (set 1, bit 7 = prefisso E0) e prossima ripetizione.
    held: u8,
    at: u64,
    /// Il decodificatore aspetta pacchetti mouse da 4 byte (rotella).
    wheel: bool,
    /// Ultimo rapporto della tastiera (una sola tastiera alla volta).
    last_kbd: [u8; 8],
    /// Configurazione PCI dei controller durante S3.
    kept: Vec<(pci::Dev, [u32; 3])>,
}

static mut STATE: Option<State> = None;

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

impl State {
    fn new(hosts: Vec<Host>) -> State {
        State { hosts, sounds: Vec::new(), q: VecDeque::with_capacity(64), held: 0, at: 0, wheel: false, last_kbd: [0; 8], kept: Vec::new() }
    }

    fn key(&mut self, code: u8, up: bool) {
        if code & 0x80 != 0 {
            self.q.push_back((0xE0, false));
        }
        self.q.push_back((code & 0x7F | (up as u8) << 7, false));
    }

    fn keyboard(&mut self, new: [u8; 8]) {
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
        let code = |u: u8| if (4..=0x65).contains(&u) { SET1[u as usize - 4] } else { 0 };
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
                self.key(code(u), false);
                self.held = code(u);
                self.at = crate::timer::now_us() + 500_000;
            }
        }
        self.last_kbd = new;
    }

    fn mouse(&mut self, r: &[u8]) {
        let (dx, dy) = (r[1] as i8, (r[2] as i8).saturating_neg());
        let b0 = 0x08 | r[0] & 7 | ((dx < 0) as u8) << 4 | ((dy < 0) as u8) << 5;
        for b in [b0, dx as u8, dy as u8] {
            self.q.push_back((b, true));
        }
        if self.wheel {
            let z = r.get(3).map_or(0, |&w| (w as i8).saturating_neg().clamp(-8, 7));
            self.q.push_back((z as u8 & 0x0F, true));
        }
    }
}

impl Host {
    fn new(hc: Hc) -> Host {
        Host { hc, devs: Vec::new(), cams: Vec::new(), hubs: Vec::new(), sounds: Vec::new(), seen: 0, moved: 0, at: 0 }
    }
}

impl State {
    /// Guarda la porta `p` del controller `h`: chi se n'è andato lascia il posto, chi arriva si avvia.
    fn change(&mut self, h: usize, p: usize) {
        let host = &mut self.hosts[h];
        if p == 0 || p > host.hc.ports {
            return;
        }
        let (on, moved) = host.hc.port(p);
        let seen = host.seen >> p & 1 != 0;
        if seen && (!on || moved) {
            host.seen &= !(1 << p);
            while let Some(k) = host.devs.iter().position(|d| d.0.path.root == p) {
                let (d, _eps) = host.devs.remove(k);
                host.hc.disable(d);
            }
            while let Some(k) = host.cams.iter().position(|c| c.d.path.root == p) {
                let c = host.cams.remove(k);
                host.hc.free_slot(c.d.slot);
            }
            // Gli hub per ultimi, dal più lontano: chi stava dietro è già via.
            while let Some(k) = host.hubs.iter().rposition(|d| d.path.root == p) {
                let d = host.hubs.remove(k);
                host.hc.disable(d);
            }
            // La scheda la toglie il motore, che poi libera lo slot.
            host.sounds.retain(|x| x.0 != p || {
                x.1.store(false, Relaxed);
                false
            });
            crate::kprintln!("[usb] staccato un dispositivo");
            // I tasti che aveva giù non restano premuti.
            self.keyboard([0; 8]);
        }
        if on && (!seen || moved) {
            self.plug(h, p);
        }
    }

    /// Avvia ciò che c'è sulla porta `p`, anche dietro agli hub. Ritorna quanti tasti e mouse.
    fn plug(&mut self, h: usize, p: usize) -> usize {
        let host = &mut self.hosts[h];
        host.seen |= 1u64.checked_shl(p as u32).unwrap_or(0);
        let mut n = 0;
        // Hub trovati e ancora da aprire, anche dietro altri hub.
        let mut queue = VecDeque::new();
        let mut next = host.hc.address(p);
        loop {
            if let Some(d) = next.take() {
                match attach(&mut host.hc, d) {
                    Some(Found::Hid(d, eps)) => {
                        n += eps.len();
                        host.devs.push((d, eps));
                    }
                    Some(Found::Cam(c)) => host.cams.push(c),
                    Some(Found::Sound(d, c)) => {
                        let here = Arc::new(AtomicBool::new(true));
                        host.sounds.push((p, here.clone()));
                        self.sounds.push((h, d, c, here));
                    }
                    Some(Found::Hub(mut d, cfg)) => match host.hc.open_hub(&mut d, cfg) {
                        Some(ports) => {
                            crate::console::puts(&alloc::format!("[usb] porta {}: hub a {} porte\n", d.path, ports));
                            queue.push_back((d, 1..=ports));
                        }
                        None => host.hc.disable(d),
                    },
                    None => {}
                }
            }
            let Some((d, ports)) = queue.front_mut() else { return n };
            match ports.next() {
                Some(q) => next = host.hc.address_behind(d, q),
                None => host.hubs.extend(queue.pop_front().map(|h| h.0)),
            }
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
                    let mps = (u16::from_le_bytes([x[4], x[5]]) & 0x7FF).clamp(1, 64) as u32;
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
    /// Hub, con la configurazione da scegliere.
    Hub(Dev, u8),
    Cam(crate::uvc::Cam),
    /// Scheda audio, con la sua configurazione: parte quando il controller è al suo posto.
    Sound(Dev, Vec<u8>),
}

/// Configura un dispositivo con interfacce HID boot (tastiera e/o mouse) o una webcam; riconosce gli hub.
fn attach(hc: &mut Hc, mut d: Dev) -> Option<Found> {
    let hub = hc.control(&mut d, 0x80, 6, 0x0100, 0, 18) == Some(18) && hc.ctrl_buf(18)[4] == 9;
    let Some(n) = hc.config_desc(&mut d, 0) else {
        hc.disable(d);
        return None;
    };
    let c = hc.ctrl_buf(n).to_vec();
    if hub {
        // Gli hub SuperSpeed (metà USB 3 di un hub) no: tastiere e mouse stanno sulla metà USB 2.
        if n >= 9 && d.path.speed <= 3 && d.path.depth < haiku_usbhost::hub::MAX_DEPTH {
            return Some(Found::Hub(d, c[5]));
        }
        hc.disable(d);
        return None;
    }
    // Scoperta in sola lettura e piano di atomi (`usbatom.rs`, docs/atomic-protocols.md): tastiera e
    // mouse boot partono solo se il piano li dà completi; mass storage e grezzo li attiva `usbatom`.
    let plan = crate::usbatom::plan(hc, &mut d);
    let ifs = match &plan {
        Some((_, pl)) if crate::usbatom::has_boot_hid(pl) => boot_ifs(&c),
        _ => Vec::new(),
    };
    if let Some((f, pl)) = &plan {
        if !ifs.is_empty() {
            crate::usbatom::record(f, pl, &[]);
        } else if crate::usbsnd::is_audio(&c) && !crate::usbatom::has_video(pl) {
            crate::usbatom::record(f, pl, &[]);
        } else if !crate::usbatom::has_video(pl) {
            crate::usbatom::activate(hc, d, f, pl);
            return None;
        }
    }
    if ifs.is_empty() {
        return match crate::uvc::attach(hc, d, &c) {
            Ok(cam) => Some(Found::Cam(cam)),
            Err(mut d) => {
                if crate::usbsnd::is_audio(&c) && hc.configure(&mut d, c[5], &[]) {
                    return Some(Found::Sound(d, c));
                }
                hc.disable(d);
                None
            }
        };
    }
    let config = c[5];
    // Velocità dal contesto di slot: high/super speed contano l'intervallo in microframe.
    let hs = d.high();
    let mut eps = Vec::new();
    let mut cfg = Vec::new();
    for (k, &(_, mouse, addr, mps, int)) in ifs.iter().enumerate() {
        let ring = Ring::new(d.at(EP_RING[k]));
        cfg.push((addr, 7, mps, crate::xhci::interval(hs, int), ring.base() as u64));
        eps.push(Ep { dci: 2 * (addr & 0xF) as u32 + 1, ring, buf: (d.at(DEV_BUF) + 64 * k) as u64, mouse });
    }
    if !hc.configure(&mut d, config, &cfg) {
        hc.disable(d);
        return None;
    }
    for (k, e) in eps.iter_mut().enumerate() {
        // Protocollo boot, rapporti solo quando cambiano (la ripetizione la facciamo noi).
        let _ = hc.control(&mut d, 0x21, 0x0B, 0, ifs[k].0 as u16, 0);
        let _ = hc.control(&mut d, 0x21, 0x0A, 0, ifs[k].0 as u16, 0);
        e.ring.push(e.buf, 8, TRB_NORMAL << 10 | ISP | IOC);
        hc.ring_db(d.slot, e.dci);
    }
    Some(Found::Hid(d, eps))
}

/// Avvia le periferiche di ogni controller libero. I controller senza niente di nostro restano liberi
/// per chi viene dopo (Wi-Fi, rete USB). Ritorna quante tastiere e mouse.
pub fn init() -> usize {
    find(true, false)
}

/// Dopo gli altri driver: i controller che nessuno ha voluto, per chi si collega più tardi.
pub fn adopt() {
    find(false, true);
}

fn find(plug: bool, keep: bool) -> usize {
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
            if on && plug {
                n += s.plug(h, p);
            } else if on {
                s.hosts[h].seen |= 1u64.checked_shl(p as u32).unwrap_or(0);
            }
        }
        let x = &s.hosts[h];
        if !keep && x.devs.is_empty() && x.cams.is_empty() && x.sounds.is_empty() {
            s.hosts.pop();
        }
        false
    });
    n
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

/// Prima di S3 i controller si spengono: al risveglio non ricorderebbero niente.
pub fn sleep() {
    let Some(s) = state() else { return };
    s.hosts.iter().flat_map(|h| &h.sounds).for_each(|x| x.1.store(false, Relaxed));
    // Le schede audio si chiudono finché il controller risponde.
    crate::snd::with(|e| e.rest());
    s.sounds.clear();
    s.hosts.clear();
    s.keyboard([0; 8]);
    pci::scan(|d| if (d.class, d.sub, d.prog_if) == (0x0C, 3, 0x30) { s.kept.push((d, pci::save(d))) });
}

pub fn wake() {
    for (d, r) in state().map(|s| core::mem::take(&mut s.kept)).unwrap_or_default() {
        pci::restore(d, r);
    }
    find(true, true);
    sounds();
}

/// Il controller numero `i`, per chi ha un dispositivo suo sopra (audio).
pub fn hc<R>(i: usize, f: impl FnOnce(&mut Hc) -> R) -> Option<R> {
    state()?.hosts.get_mut(i).map(|h| f(&mut h.hc))
}

/// Rapporto boot da un altro driver (tastiera e trackpad del T2, `bce.rs`). Crea lo stato se
/// non c'erano dispositivi xHCI.
pub fn feed(mouse: bool, r: &[u8]) {
    // SAFETY: solo il core 0 legge l'ingresso.
    let s = unsafe { (*core::ptr::addr_of_mut!(STATE)).get_or_insert_with(|| State::new(Vec::new())) };
    match (mouse, r.len()) {
        (_, 0..=2) => {}
        (true, _) => s.mouse(r),
        (false, n) => {
            let mut k = [0u8; 8];
            k[..n.min(8)].copy_from_slice(&r[..n.min(8)]);
            s.keyboard(k);
        }
    }
}

/// Il decodificatore della scrivania vuole pacchetti mouse da 4 byte.
pub fn set_wheel(on: bool) {
    if let Some(s) = state() {
        s.wheel = on;
    }
}

/// Prossimo byte PS/2 dai dispositivi USB: `(byte, mouse)`.
pub fn byte() -> Option<(u8, bool)> {
    if state().is_none_or(|s| s.q.is_empty()) {
        crate::bce::poll();
        crate::usbbus::poll();
        if let Some(s) = state() {
            poll(s);
        }
    }
    state()?.q.pop_front()
}

fn poll(s: &mut State) {
    for h in 0..s.hosts.len() {
        while let Some(e) = s.hosts[h].hc.event() {
            let host = &mut s.hosts[h];
            if e.kind() == EVT_PORT {
                // Si guarda quando il contatto ha smesso di ballare.
                host.moved |= 1u64.checked_shl(e.param as u32 >> 24).unwrap_or(0);
                host.at = crate::timer::now_us() + 150_000;
            }
            if e.kind() != EVT_TRANSFER {
                continue;
            }
            if let Some(c) = host.cams.iter_mut().find(|c| c.d.slot == e.slot()) {
                c.event(&mut host.hc, &e);
                continue;
            }
            let Some((d, eps)) = host.devs.iter_mut().find(|d| d.0.slot == e.slot()) else { continue };
            let Some(ep) = eps.iter_mut().find(|p| p.dci == e.ep()) else { continue };
            let got = 8usize.saturating_sub((e.status & 0xFF_FFFF) as usize);
            let mut r = [0u8; 8];
            // SAFETY: buffer DMA del dispositivo, 64 byte per endpoint.
            unsafe { core::ptr::copy_nonoverlapping(ep.buf as *const u8, r.as_mut_ptr(), 8) };
            let ok = matches!(e.code(), 1 | 13);
            ep.ring.push(ep.buf, 8, TRB_NORMAL << 10 | ISP | IOC);
            host.hc.ring_db(d.slot, ep.dci);
            let mouse = ep.mouse;
            if cfg!(feature = "usb-test") && ok && got >= 3 {
                trace(mouse, &r[..got]);
            }
            match (ok, mouse) {
                (true, true) if got >= 3 => s.mouse(&r[..got]),
                (true, false) if got >= 3 => s.keyboard(r),
                _ => {}
            }
        }
    }
    let now = crate::timer::now_us();
    for h in 0..s.hosts.len() {
        while s.hosts[h].moved != 0 && now >= s.hosts[h].at {
            let p = s.hosts[h].moved.trailing_zeros() as usize;
            s.hosts[h].moved &= !(1 << p);
            s.change(h, p);
        }
    }
    if s.held != 0 && crate::timer::now_us() >= s.at {
        s.key(s.held, false);
        s.at = crate::timer::now_us() + 33_000;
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
