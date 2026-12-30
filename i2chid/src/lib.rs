//! Dispositivi HID su I2C (Microsoft "HID over I2C" 1.0): i touchpad dei portatili moderni, e i mouse
//! e le tastiere fatti allo stesso modo. Sans-io: i registri del controller passano da
//! [`haiku_nicdrv::Hw`] dentro la corazza ([`dw::POLICY`]).
//!
//! Niente interrupt: si chiede al dispositivo a intervalli regolari (la specifica gli fa rispondere
//! "lunghezza 0" quando non ha niente), o quando il piedino dell'interrupt dice che ha un rapporto.
//! Nessun passo aspetta: accensione e reset vanno avanti da soli a ogni [`Bus::poll`].
//!
//! Fatti (attese, dispositivi che si comportano male, controller) da Linux 7.4,
//! `drivers/hid/i2c-hid/` e `drivers/i2c/busses/i2c-designware-*`; codice nostro. Hardware: **da verificare**.
#![no_std]
extern crate alloc;

pub mod dw;
pub mod ids;

use alloc::{vec, vec::Vec};

use dw::Dw;
use haiku_hid::Field;
use haiku_nicdrv::Hw;
use haiku_touch::pad::{Pad, Scelte};
use haiku_touch::{Assembler, Frame, Kind, Layout, Tracker, MAX_EVENTS};
use haiku_usb::hid::{self, KbdLayout, MouseLayout};

/// `_DSM` che dà l'indirizzo del descrittore: revisione 1, funzione 1.
pub const DSM: &str = "3cdff6f7-4267-4555-ad05-b30a3d8938de";
/// Compatibile ACPI dei dispositivi HID su I2C.
pub const CID: &str = "PNP0C50";

/// Dicono di essere HID su I2C ma non lo sono, o disturbano e basta.
pub fn skip(hid: &str) -> bool {
    matches!(hid, "CHPN0001" | "IDEA5002")
}

const ELAN: u16 = 0x04F3;

const RESET: u8 = 1;
const SET_REPORT: u8 = 3;
const SET_POWER: u8 = 8;
const FEATURE: u8 = 3;

/// Attese in µs: dopo l'accensione, dopo il reset, e quanto si insiste perché dica di aver finito.
const POWERED: u64 = 60_000;
const RESETTING: u64 = 100_000;
const ACK: u64 = 500_000;
/// Ogni quanto si chiede: con dita sopra o appena tolte, a riposo, e quando c'è il piedino.
const BUSY: u64 = 7_000;
const REST: u64 = 20_000;
const PIN: u64 = 1_500;
const LOOK: u64 = 100_000;
/// Un dito giù che non manda più niente da tanto si dà per alzato.
const STALE: u64 = 150_000;
const RECENT: u64 = 1_000_000;

/// Quello che un dispositivo produce, nel formato boot dell'USB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Pulsanti, dx, dy (in giù), rotella (su positiva).
    Mouse([u8; 4]),
    /// Modificatori, riservato, sei tasti.
    Keys([u8; 8]),
    /// Dita su uno schermo, da 0 a 65535 nei due versi. I gesti li fa chi legge.
    Touch(haiku_touch::Event),
    /// Lo schermo riparte o se n'è andato: le dita non fanno più niente.
    Gone,
}

/// Il descrittore HID (30 byte).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Desc {
    pub report_len: u16,
    pub report_reg: u16,
    pub input_reg: u16,
    pub input_len: u16,
    pub command: u16,
    pub data: u16,
    pub vendor: u16,
    pub product: u16,
}

impl Desc {
    pub fn parse(b: &[u8]) -> Result<Desc, &'static str> {
        let w = |i: usize| b.get(2 * i..2 * i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        if b.len() < 30 || w(0) != 30 || w(1) != 0x0100 {
            return Err("descrittore HID non valido");
        }
        let d = Desc { report_len: w(2), report_reg: w(3), input_reg: w(4), input_len: w(5), command: w(8), data: w(9), vendor: w(10), product: w(11) };
        if d.report_len == 0 || d.report_len > 4096 || d.input_len < 2 || d.input_len > 1024 {
            return Err("descrittore HID con misure impossibili");
        }
        Ok(d)
    }
}

/// Cosa si è riconosciuto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Dita vere, con i gesti fatti da noi.
    Touchpad,
    Mouse,
    Keyboard,
    Touchscreen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Desc,
    Power,
    Reset,
    Ack { until: u64 },
    Wake,
    Report,
    Feature(usize),
    Run,
    /// Fermo: non si usa.
    Off,
}

struct Touch {
    l: Layout,
    join: Assembler,
    how: Use,
}

/// Le dita muovono il puntatore, o toccano lo schermo.
enum Use {
    Pad(Pad),
    Screen(Tracker),
}

impl Touch {
    fn new(l: Layout) -> Touch {
        let screen = l.kind == Some(Kind::TouchScreen);
        Touch { how: if screen { Use::Screen(Tracker::new()) } else { Use::Pad(Pad::new(&l)) }, join: Assembler::new(), l }
    }
    fn frame(&mut self, f: &Frame, now: u64, out: &mut dyn FnMut(Event)) {
        match &mut self.how {
            Use::Pad(p) => p.frame(f, now, &mut |r| out(Event::Mouse(r))),
            Use::Screen(t) => {
                use haiku_touch::Event::{self as Finger, Down, Move, Up};
                let mut e = [Finger::Up { id: 0, x: 0, y: 0 }; MAX_EVENTS];
                let n = t.update(f, &mut e);
                let at = |x, y| (self.l.norm_x(x) as i32, self.l.norm_y(y) as i32);
                for e in &e[..n] {
                    out(Event::Touch(match *e {
                        Down { id, x, y } => Down { id, x: at(x, y).0, y: at(x, y).1 },
                        Move { id, x, y } => Move { id, x: at(x, y).0, y: at(x, y).1 },
                        Up { id, x, y } => Up { id, x: at(x, y).0, y: at(x, y).1 },
                    }));
                }
            }
        }
    }
    fn tick(&mut self, now: u64, out: &mut dyn FnMut(Event)) {
        match &mut self.how {
            Use::Pad(p) => p.tick(now, &mut |r| out(Event::Mouse(r))),
            Use::Screen(_) => {}
        }
    }
    fn release(&mut self, out: &mut dyn FnMut(Event)) {
        self.join = Assembler::new();
        match &mut self.how {
            Use::Pad(p) => p.release(&mut |r| out(Event::Mouse(r))),
            Use::Screen(t) => {
                if t.down() {
                    *t = Tracker::new();
                    out(Event::Gone);
                }
            }
        }
    }
    fn down(&self) -> bool {
        match &self.how {
            Use::Pad(p) => p.down() > 0,
            Use::Screen(s) => s.down(),
        }
    }
}

pub struct Dev {
    addr: u16,
    /// Registro del descrittore HID (dal `_DSM`).
    reg: u16,
    pub desc: Desc,
    step: Step,
    /// Non prima di: il prossimo passo.
    at: u64,
    /// Quando si è chiesto l'ultima volta.
    asked: u64,
    /// Errori di fila, e ripartenze.
    bad: u32,
    again: u32,
    features: Vec<Vec<u8>>,
    touch: Option<Touch>,
    mouse: Option<MouseLayout>,
    keys: Option<KbdLayout>,
    held: u8,
    typed: bool,
    /// Ultimo rapporto arrivato.
    heard: u64,
    pub error: Option<&'static str>,
    /// Lo stato è cambiato: chi tiene il registro di sistema lo scrive.
    pub news: bool,
}

impl Dev {
    pub fn new(addr: u16, reg: u16) -> Dev {
        Dev {
            addr,
            reg,
            desc: Desc::default(),
            step: Step::Desc,
            at: 0,
            asked: 0,
            bad: 0,
            again: 0,
            features: Vec::new(),
            touch: None,
            mouse: None,
            keys: None,
            held: 0,
            typed: false,
            heard: 0,
            error: None,
            news: false,
        }
    }

    /// Pronto, e che cos'è.
    pub fn role(&self) -> Option<Role> {
        if !matches!(self.step, Step::Run | Step::Off) {
            return None;
        }
        Some(match (&self.touch, &self.mouse, &self.keys) {
            (Some(t), ..) if t.l.kind == Some(Kind::TouchScreen) => Role::Touchscreen,
            (Some(_), ..) => Role::Touchpad,
            (_, Some(_), _) => Role::Mouse,
            (_, _, Some(_)) => Role::Keyboard,
            _ => return None,
        })
    }

    /// Comando: registro, tipo e id del rapporto (o parametro), codice.
    fn command(&self, op: u8, kind: u8, id: u8) -> Vec<u8> {
        let mut b = self.desc.command.to_le_bytes().to_vec();
        if id < 0x0F {
            b.extend([kind << 4 | id, op]);
        } else {
            b.extend([kind << 4 | 0x0F, op, id]);
        }
        b
    }

    /// Cosa mandare e quanto leggere per il passo di adesso.
    fn ask(&self) -> (Vec<u8>, usize) {
        match self.step {
            Step::Desc => (self.reg.to_le_bytes().to_vec(), 30),
            Step::Power | Step::Wake => (self.command(SET_POWER, 0, 0), 0),
            Step::Reset => (self.command(RESET, 0, 0), 0),
            Step::Report => (self.desc.report_reg.to_le_bytes().to_vec(), self.desc.report_len as usize),
            Step::Feature(i) => (self.features[i].clone(), 0),
            Step::Ack { .. } => (Vec::new(), 2),
            Step::Run | Step::Off => (Vec::new(), self.desc.input_len as usize),
        }
    }

    fn go(&mut self, step: Step, at: u64) {
        (self.step, self.at, self.bad) = (step, at, 0);
    }

    fn stop(&mut self, why: &'static str) {
        self.go(Step::Off, u64::MAX);
        (self.error, self.news) = (Some(why), true);
    }

    fn answer(&mut self, r: Result<Vec<u8>, dw::Error>, now: u64, out: &mut dyn FnMut(Event)) {
        let b = match r {
            Ok(b) => b,
            Err(e) => return self.failed(e, now, out),
        };
        match self.step {
            Step::Desc => match Desc::parse(&b) {
                Ok(d) => {
                    self.desc = d;
                    self.go(Step::Power, now);
                }
                Err(e) => self.stop(e),
            },
            Step::Power => self.go(Step::Reset, now + POWERED),
            Step::Reset => self.go(Step::Ack { until: now + ACK }, now + RESETTING),
            // Il reset è finito quando risponde lunghezza 0. Chi non lo dice si usa lo stesso.
            Step::Ack { until } => {
                if b == [0, 0] || now > until {
                    // Riaccendere un ELAN dopo il reset lo blocca.
                    self.go(if self.desc.vendor == ELAN { Step::Report } else { Step::Wake }, now);
                } else {
                    self.at = now + REST;
                }
            }
            Step::Wake => self.go(Step::Report, now + POWERED),
            Step::Report => match self.learn(&b) {
                Ok(()) => self.next(0, now),
                Err(e) => self.stop(e),
            },
            Step::Feature(i) => self.next(i + 1, now),
            Step::Run => self.report(&b, now, out),
            Step::Off => {}
        }
    }

    /// Il prossimo comando di configurazione, o pronti.
    fn next(&mut self, i: usize, now: u64) {
        if i < self.features.len() {
            return self.go(Step::Feature(i), now);
        }
        self.go(Step::Run, now);
        (self.heard, self.again, self.news) = (now, 0, true);
    }

    fn failed(&mut self, e: dw::Error, now: u64, out: &mut dyn FnMut(Event)) {
        self.bad += 1;
        match self.step {
            // Un comando di configurazione rifiutato non toglie il resto.
            Step::Feature(i) if self.bad >= 3 => return self.next(i + 1, now),
            Step::Ack { until } if now > until => return self.go(Step::Wake, now),
            // Mentre si riavvia può non rispondere.
            Step::Ack { .. } => {}
            _ if self.bad >= 5 => {
                // Si ricomincia da capo, sempre più di rado.
                self.release(out);
                self.again += 1;
                if self.again > 5 && self.desc == Desc::default() {
                    return self.stop(match e {
                        dw::Error::Nack => "nessuno risponde all'indirizzo",
                        dw::Error::Lost => "bus occupato da altri",
                        dw::Error::Timeout => "il bus è bloccato",
                    });
                }
                return self.go(Step::Desc, now + 100_000 * (1 << self.again.min(7)));
            }
            _ => {}
        }
        // Certi chip si svegliano al primo tentativo e rispondono al secondo, dopo 400 µs.
        self.at = now + 1_000 * self.bad as u64;
    }

    fn release(&mut self, out: &mut dyn FnMut(Event)) {
        if let Some(t) = &mut self.touch {
            t.release(out);
        }
        if core::mem::take(&mut self.held) != 0 {
            out(Event::Mouse([0; 4]));
        }
        if core::mem::take(&mut self.typed) {
            out(Event::Keys([0; 8]));
        }
    }

    /// Dal descrittore dei rapporti: che cos'è, dove sono i dati, cosa configurare.
    fn learn(&mut self, b: &[u8]) -> Result<(), &'static str> {
        let mut f = vec![Field::default(); 512];
        let n = haiku_hid::parse(b, &mut f).map_err(|_| "descrittore dei rapporti non valido")?;
        f.truncate(n);
        let (keys, mouse) = hid::from_fields(&f);
        (self.keys, self.mouse) = (keys, mouse);
        self.touch = Layout::from_fields(&f).ok().map(Touch::new);
        self.features.clear();
        if let Some(t) = &self.touch {
            // Modo del dispositivo: 3 = touchpad di precisione, 2 = touchscreen.
            let mode = if t.l.kind == Some(Kind::TouchScreen) { 2 } else { 3 };
            let value = |f: &Field| if haiku_touch::is_device_mode(f) { Some(mode) } else { haiku_touch::is_switch(f).then_some(1) };
            let mut done = Vec::new();
            for id in f.iter().filter(|f| f.feature && value(f).is_some()).map(|f| f.report_id) {
                if done.contains(&id) {
                    continue;
                }
                done.push(id);
                let same = || f.iter().filter(|f| f.feature && f.report_id == id);
                let bits = same().map(|f| f.bit + f.size * f.count).max().unwrap_or(0).min(512);
                let mut data = vec![0u8; bits.div_ceil(8) as usize];
                for (f, v) in same().filter_map(|f| value(f).map(|v| (f, v))) {
                    for k in (0..f.size.min(8)).filter(|k| v >> k & 1 != 0 && f.bit + k < bits) {
                        data[((f.bit + k) / 8) as usize] |= 1 << ((f.bit + k) % 8);
                    }
                }
                let mut c = self.command(SET_REPORT, FEATURE, id);
                c.extend(self.desc.data.to_le_bytes());
                let numbered = (id != 0) as usize;
                c.extend((2 + numbered as u16 + data.len() as u16).to_le_bytes());
                c.extend(&[id][..numbered]);
                c.extend(data);
                self.features.push(c);
            }
        }
        if self.touch.is_none() && self.mouse.is_none() && self.keys.is_none() {
            return Err("né touchpad, né mouse, né tastiera");
        }
        Ok(())
    }

    fn report(&mut self, b: &[u8], now: u64, out: &mut dyn FnMut(Event)) {
        let len = u16::from_le_bytes([b[0], b[1]]) as usize;
        self.at = now + if now - self.heard < RECENT { BUSY } else { REST };
        // 0 e 0xFFFF: niente di nuovo. Certi chip dichiarano più byte di quanti ne diano.
        if len <= 2 || len == 0xFFFF {
            return;
        }
        let r = &b[2..len.min(b.len())];
        self.heard = now;
        self.at = now + BUSY;
        if let Some(t) = self.touch.as_mut().filter(|t| t.l.report_id == 0 || r.first() == Some(&t.l.report_id)) {
            if let Ok(Some(f)) = t.join.push(&t.l, r) {
                t.frame(&f, now, out);
            } else {
                // Il resto del fotogramma è già pronto.
                self.at = now;
            }
            return;
        }
        if let Some(e) = self.mouse.as_ref().and_then(|l| hid::mouse(l, r)) {
            if e.buttons & 7 != self.held || (e.dx, e.dy, e.wheel) != (0, 0, 0) {
                self.held = e.buttons & 7;
                let cut = |v: i32| v.clamp(-127, 127) as i8 as u8;
                out(Event::Mouse([self.held, cut(e.dx), cut(e.dy), cut(e.wheel)]));
            }
            return;
        }
        if let Some(l) = self.keys.filter(|l| l.report_id == 0 || r.first() == Some(&l.report_id)) {
            let mut k = [0u8; 8];
            k[0] = hid::bits(r, l.mods_bit, 8).unwrap_or(0) as u8;
            for (i, d) in k[2..].iter_mut().enumerate().take(l.keys as usize) {
                *d = hid::bits(r, l.keys_bit + 8 * i as u32, 8).unwrap_or(0) as u8;
            }
            self.typed = k != [0; 8];
            out(Event::Keys(k));
        }
    }

    fn tick(&mut self, now: u64, out: &mut dyn FnMut(Event)) {
        let quiet = now.saturating_sub(self.heard) > STALE;
        if let (Step::Run, Some(t)) = (self.step, &mut self.touch) {
            if quiet && t.down() {
                t.join = Assembler::new();
                t.frame(&Frame::default(), now, out);
            }
            t.tick(now, out);
        }
    }
}

/// Un controller coi suoi dispositivi: il bus è uno, i trasferimenti si fanno a turno.
pub struct Bus<H: Hw> {
    pub hw: H,
    dw: Dw,
    pub devs: Vec<Dev>,
    /// Chi ha il trasferimento in corso, o a chi tocca.
    turn: usize,
}

impl<H: Hw> Bus<H> {
    pub fn new(hw: H, dw: Dw) -> Bus<H> {
        Bus { hw, dw, devs: Vec::new(), turn: 0 }
    }

    /// È stato premuto un tasto: i tocchi che nascono adesso sono del palmo.
    pub fn typing(&mut self, now: u64) {
        self.devs.iter_mut().filter_map(|d| d.touch.as_mut()).for_each(|t| {
            if let Use::Pad(p) = &mut t.how {
                p.typing(now);
            }
        });
    }

    /// I touchpad seguono le scelte delle Impostazioni. Vero se ce n'è uno.
    pub fn scelte(&mut self, c: Scelte) -> bool {
        let mut any = false;
        for t in self.devs.iter_mut().filter_map(|d| d.touch.as_mut()) {
            if let Use::Pad(p) = &mut t.how {
                (p.scelte, any) = (c, true);
            }
        }
        any
    }

    /// Manda avanti tutto e torna subito. `ready(i)`: cosa dice il piedino del dispositivo `i`, se
    /// si sa leggere; `None` = si chiede a tempo.
    pub fn poll(&mut self, ready: &mut dyn FnMut(usize) -> Option<bool>, out: &mut dyn FnMut(Event)) {
        let n = self.devs.len();
        if n == 0 {
            return;
        }
        if self.dw.busy() {
            let Some(r) = self.dw.step(&mut self.hw) else { return };
            let now = self.hw.now_us();
            self.devs[self.turn].answer(r, now, out);
            self.turn = (self.turn + 1) % n;
        }
        let now = self.hw.now_us();
        self.devs.iter_mut().for_each(|d| d.tick(now, out));
        for k in 0..n {
            let i = (self.turn + k) % n;
            let d = &mut self.devs[i];
            let pin = if d.step == Step::Run && d.bad == 0 { ready(i) } else { None };
            let due = match pin {
                Some(true) => now >= d.asked + PIN,
                // Il piedino dice di no: ogni tanto si chiede lo stesso, se fosse letto male.
                Some(false) => now >= d.asked + LOOK,
                None => now >= d.at,
            };
            if due && d.step != Step::Off {
                let (b, want) = d.ask();
                (self.turn, d.asked) = (i, now);
                self.dw.begin(&mut self.hw, d.addr, &b, want);
                return;
            }
        }
    }

    /// Dopo la sospensione: il controller ha perso tutto e i dispositivi vanno riaccesi.
    pub fn restart(&mut self, out: &mut dyn FnMut(Event)) {
        self.dw.off(&mut self.hw);
        for d in &mut self.devs {
            d.release(out);
            if d.error.is_none() && d.step != Step::Off {
                d.go(Step::Desc, 0);
            }
        }
    }
}
