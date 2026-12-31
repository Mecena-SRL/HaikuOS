//! Controller di gioco sui kernel x86-64 e ARM64: quelli USB, e l'elenco comune con quelli Bluetooth (`btusb.rs`). I protocolli stanno nel crate `haiku-gamepad`; qui ci sono
//! gli endpoint e chi li usa: i programmi Linux e Windows che li aprono (`pads`), e per tutto il resto
//! tasti e mouse (`haiku_gamepad::nav`), così si usano la scrivania e i nostri giochi. Le periferiche le
//! trova `usbhid.rs` (su ARM64 `usbin.rs`).
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use haiku_gamepad::btn::GUIDE;
use haiku_gamepad::nav::{self, Nav};
use haiku_gamepad::{Dev as Game, Found, Out, Pad};

use crate::blkdev::Dma;
use crate::xhci::{interval, Dev, Event, Hc, Ring, IOC, ISP, TRB_NORMAL};

/// Buffer del rapporto in arrivo e di quello in partenza, dopo le pagine dei due anelli.
const IN: usize = 0x2000;
const OUT: usize = 0x2400;
const MAX: usize = 0x400;
/// Un'uscita senza risposta si dà per persa (µs).
const LOST: u64 = 500_000;

struct Slot {
    id: u32,
    game: Game,
    nav: nav::State,
    /// Interfaccia, per chi non ha un endpoint d'uscita.
    iface: u8,
    dci_in: u32,
    dci_out: u32,
    rx: Ring,
    tx: Ring,
    len: u32,
    mem: Dma,
    /// C'è un'uscita in volo, da quando.
    flying: Option<u64>,
    /// L'ingresso si è fermato per un errore: quando riprovare.
    halted: Option<u64>,
    fails: u8,
}

/// Un dispositivo USB con uno o più controller (il ricevitore Xbox ne tiene quattro).
pub struct Pads {
    pub d: Dev,
    slots: Vec<Slot>,
}

static NEXT: AtomicU32 = AtomicU32::new(1);
/// Fin quando i controller sono di un programma, e non fanno da tastiera.
static TAKEN: AtomicU64 = AtomicU64::new(0);

/// Un numero per un controller nuovo.
pub fn number() -> u32 {
    NEXT.fetch_add(1, Relaxed)
}

/// Se il controller non è di un programma ne fa tasti e mouse.
pub fn drive(s: &mut nav::State, pad: &Pad, now: u64, out: &mut dyn FnMut(Nav)) {
    if now < TAKEN.load(Relaxed) {
        // Il pulsante centrale resta del sistema: da un gioco si esce sempre.
        s.feed(&Pad { buttons: pad.buttons & GUIDE, ..Pad::default() }, now, out);
    } else {
        s.feed(pad, now, out);
    }
}

/// Come lo vede un programma: senza il pulsante centrale.
pub fn seen(p: &Pad) -> Pad {
    Pad { buttons: p.buttons & !GUIDE, ..*p }
}

/// Accende i controller `found` del dispositivo; se non sono controller lo ridà.
pub fn open(hc: &mut Hc, mut d: Dev, config: u8, id: (u16, u16), found: &[Found], player: u8) -> Result<Pads, Dev> {
    let mut slots = Vec::new();
    for f in found {
        let n = player + slots.len() as u8;
        let game = if f.kind.described() {
            let Some(got) = hc.control(&mut d, 0x81, 6, 0x2200, f.iface as u16, f.desc) else { continue };
            let mut v = alloc::vec![haiku_hid::Field::default(); 256];
            let Ok(k) = haiku_hid::parse(hc.ctrl_buf(got.min(f.desc as usize)), &mut v) else { continue };
            Game::generic(f, id, &v[..k], n)
        } else {
            Some(Game::new(f, id, n))
        };
        let (Some(game), Some(mem)) = (game, hc.pool.alloc(2)) else { continue };
        slots.push(Slot {
            id: number(),
            game,
            nav: nav::State::default(),
            iface: f.iface,
            dci_in: 2 * (f.input.addr & 0xF) as u32 + 1,
            dci_out: f.output.map_or(0, |o| 2 * (o.addr & 0xF) as u32),
            rx: Ring::new(mem.phys as usize),
            tx: Ring::new(mem.phys as usize + 0x1000),
            // Un rapporto finisce col pacchetto corto: basta un multiplo del pacchetto.
            len: (f.input.mps as u32).max(64).next_multiple_of(f.input.mps as u32).min(MAX as u32),
            mem,
            flying: None,
            halted: None,
            fails: 0,
        });
    }
    if slots.is_empty() {
        return Err(d);
    }
    let hs = d.high();
    let mut eps = Vec::new();
    for s in &slots {
        let Some(f) = found.iter().find(|f| f.iface == s.iface) else { continue };
        eps.push((f.input.addr, 7, f.input.mps as u32, interval(hs, f.input.interval), s.rx.base() as u64));
        if let Some(o) = f.output {
            eps.push((o.addr, 3, o.mps as u32, interval(hs, o.interval), s.tx.base() as u64));
        }
    }
    if !hc.configure(&mut d, config, &eps) {
        return Err(d);
    }
    for s in &mut slots {
        crate::kprintln!(&alloc::format!("[ok] controller di gioco: {}{}", s.game.kind.name(), if s.game.rumbles() { ", con vibrazione" } else { "" }));
        s.listen(hc, d.slot);
    }
    Ok(Pads { d, slots })
}

impl Slot {
    fn listen(&mut self, hc: &Hc, slot: u8) {
        self.rx.push(self.mem.phys + IN as u64, self.len, TRB_NORMAL << 10 | ISP | IOC);
        hc.ring_db(slot, self.dci_in);
    }

    fn send(&mut self, hc: &mut Hc, d: &mut Dev, o: Out, now: u64) {
        match o {
            Out::Send(v) if self.dci_out != 0 => {
                let n = v.len().min(MAX);
                self.mem.bytes()[OUT..OUT + n].copy_from_slice(&v[..n]);
                self.tx.push(self.mem.phys + OUT as u64, n as u32, TRB_NORMAL << 10 | IOC);
                hc.ring_db(d.slot, self.dci_out);
                self.flying = Some(now);
            }
            // Senza endpoint d'uscita: SET_REPORT, col numero anche nei dati.
            Out::Send(v) => put(hc, d, [0x21, 0x09], 0x200 | v.first().copied().unwrap_or(0) as u16, self.iface as u16, &v),
            Out::Put([rt, req], value, index, v) => put(hc, d, [rt, req], value, index, &v),
            Out::Get([rt, req], value, index, len) => {
                if let Some(n) = hc.control(d, rt, req, value, index, len) {
                    self.game.answer(hc.ctrl_buf(n.min(len as usize)));
                }
            }
        }
    }
}

/// Se il controller rifiuta va avanti lo stesso: dei passi facoltativi non tutti li hanno tutti.
fn put(hc: &mut Hc, d: &mut Dev, [rt, req]: [u8; 2], value: u16, index: u16, v: &[u8]) {
    hc.ctrl_buf_mut(v.len()).copy_from_slice(v);
    let _ = hc.control(d, rt, req, value, index, v.len() as u16);
}

impl Pads {
    /// Un trasferimento finito su uno degli endpoint.
    pub fn event(&mut self, hc: &mut Hc, e: &Event) {
        let Some(s) = self.slots.iter_mut().find(|s| s.dci_in == e.ep() || s.dci_out == e.ep()) else { return };
        let ok = matches!(e.code(), 1 | 13);
        if e.ep() == s.dci_out {
            s.flying = None;
            if !ok {
                let _ = hc.reset_endpoint(&self.d, s.dci_out, &s.tx);
            }
            return;
        }
        if !ok {
            // Si riprova con calma, qualche volta: se è stato staccato lo dirà la porta.
            s.fails = s.fails.saturating_add(1);
            s.halted = (s.fails < 10).then(|| crate::timer::now_us() + 100_000);
            return;
        }
        s.fails = 0;
        let n = s.len.saturating_sub(e.status & 0xFF_FFFF) as usize;
        s.game.report(&s.mem.bytes()[IN..IN + n]);
        s.listen(hc, self.d.slot);
    }

    /// A ogni giro: manda ciò che c'è da mandare, e se i controller non sono di un programma ne fa tasti e mouse.
    pub fn tick(&mut self, hc: &mut Hc, now: u64, out: &mut dyn FnMut(Nav)) {
        for s in &mut self.slots {
            if s.halted.is_some_and(|t| now >= t) {
                s.halted = None;
                let _ = hc.reset_endpoint(&self.d, s.dci_in, &s.rx);
                s.listen(hc, self.d.slot);
            }
            if s.flying.is_none_or(|t| now > t + LOST) {
                s.flying = None;
                if let Some(o) = s.game.next(now) {
                    s.send(hc, &mut self.d, o, now);
                }
            }
            drive(&mut s.nav, &s.game.pad, now, out);
        }
    }

    /// Staccato: niente resta premuto.
    pub fn gone(&mut self, out: &mut dyn FnMut(Nav)) {
        self.slots.iter_mut().for_each(|s| s.nav.release(out));
    }

    pub fn count(&self) -> usize {
        self.slots.len()
    }

    fn list(&self) -> impl Iterator<Item = (u32, Pad)> + '_ {
        self.slots.iter().filter(|s| s.game.here).map(|s| (s.id, seen(&s.game.pad)))
    }
}

/// I controller presenti, col loro numero, che resta loro. Con `take` sono del programma che chiama, per
/// un quarto di secondo: chi li usa lo ripete.
#[cfg(not(target_arch = "aarch64"))] // lì non ci sono ancora né i programmi Linux né il Bluetooth
pub fn pads(take: bool) -> Vec<(u32, Pad)> {
    if take {
        TAKEN.store(crate::timer::now_us() + 250_000, Relaxed);
    }
    let mut v = Vec::new();
    crate::usbhid::pads(|p| v.extend(p.list()));
    crate::btusb::pads(|id, g| v.push((id, seen(&g.pad))));
    v
}

/// Motore grande e piccolo del controller `id`.
#[cfg(not(target_arch = "aarch64"))] // lì non ci sono ancora né i programmi Linux né il Bluetooth
pub fn rumble(id: u32, strong: u16, weak: u16) {
    crate::usbhid::pads(|p| p.slots.iter_mut().filter(|s| s.id == id).for_each(|s| s.game.rumble(strong, weak)));
    crate::btusb::pads(|n, g| if n == id { g.rumble(strong, weak) });
}

