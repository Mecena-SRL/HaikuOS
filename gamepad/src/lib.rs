//! Controller di gioco USB e Bluetooth, sans-io: chi legge gli endpoint (o i canali) passa i rapporti a [`Dev::report`] e spedisce
//! ciò che [`Dev::next`] gli dà; ne esce sempre lo stesso [`Pad`], qualunque sia il controller.
//!
//! I protocolli sono riscritti dai fatti letti in Linux 7.4 (`xpad.c`, `hid-playstation.c`,
//! `hid-nintendo.c`, `hid-steam.c`, `hid-microsoft.c`), senza copiarne il codice. Provati solo contro dispositivi finti.
//! Mancano sensori di movimento, batteria, audio dei controller e i Joy-Con.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use haiku_hid::Field;

pub mod evdev;
mod generic;
pub mod nav;
mod nintendo;
mod sony;
mod steam;
mod xbox;

/// Pulsanti di [`Pad::buttons`], per posizione: `A` è quello in basso, comunque si chiami.
pub mod btn {
    pub const A: u32 = 1;
    pub const B: u32 = 1 << 1;
    pub const X: u32 = 1 << 2;
    pub const Y: u32 = 1 << 3;
    pub const LB: u32 = 1 << 4;
    pub const RB: u32 = 1 << 5;
    pub const BACK: u32 = 1 << 6;
    pub const START: u32 = 1 << 7;
    pub const GUIDE: u32 = 1 << 8;
    pub const LS: u32 = 1 << 9;
    pub const RS: u32 = 1 << 10;
    pub const UP: u32 = 1 << 11;
    pub const DOWN: u32 = 1 << 12;
    pub const LEFT: u32 = 1 << 13;
    pub const RIGHT: u32 = 1 << 14;
    /// Cattura, condividi, microfono: il pulsante in più.
    pub const SHARE: u32 = 1 << 15;
    /// Palette dietro: sopra a sinistra e a destra, sotto a sinistra e a destra.
    pub const L4: u32 = 1 << 16;
    pub const R4: u32 = 1 << 17;
    pub const L5: u32 = 1 << 18;
    pub const R5: u32 = 1 << 19;
    /// Superfici a tocco schiacciate.
    pub const LPAD: u32 = 1 << 20;
    pub const RPAD: u32 = 1 << 21;
}

/// Com'è messo un controller. Le leve vanno da -32767 a 32767, y in giù; i grilletti da 0 a 65535.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    pub buttons: u32,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u16,
    pub rt: u16,
    /// Dito sulle superfici a tocco, sinistra e destra.
    pub touch: [Option<(i16, i16)>; 2],
}

/// Che controller è.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Xbox360,
    /// Un posto del ricevitore senza fili dell'Xbox 360: il controller può non esserci.
    Xbox360Radio,
    XboxOne,
    /// Xbox via Bluetooth: si descrive da sé, ma vibra a modo suo.
    XboxAir,
    DualShock4,
    DualSense,
    SwitchPro,
    SteamDeck,
    SteamController,
    /// Uno dei quattro posti del ricevitore dello Steam Controller.
    SteamRadio,
    /// Descritto da sé (HID).
    Generic,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Xbox360 => "Xbox 360",
            Kind::Xbox360Radio => "Xbox 360 senza fili",
            Kind::XboxOne | Kind::XboxAir => "Xbox",
            Kind::DualShock4 => "DualShock 4",
            Kind::DualSense => "DualSense",
            Kind::SwitchPro => "Switch Pro",
            Kind::SteamDeck => "Steam Deck",
            Kind::SteamController | Kind::SteamRadio => "Steam Controller",
            Kind::Generic => "HID",
        }
    }
    /// Il descrittore dei rapporti va letto prima di accenderlo.
    pub fn described(self) -> bool {
        self == Kind::Generic
    }
}

/// Un endpoint interrupt: indirizzo, pacchetto, bInterval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct End {
    pub addr: u8,
    pub mps: u16,
    pub interval: u8,
}

/// Un'interfaccia che è un controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    pub iface: u8,
    pub input: End,
    pub output: Option<End>,
    /// Lunghezza del descrittore dei rapporti (0 se non è HID).
    pub desc: u16,
}

const VALVE: u16 = 0x28DE;

/// Le interfacce da controller della configurazione `c`. Quelle [`Kind::Generic`] sono HID qualunque:
/// se lo sono davvero lo dice il descrittore ([`Dev::generic`]).
pub fn find((vendor, product): (u16, u16), c: &[u8]) -> Vec<Found> {
    let hid = match (vendor, product) {
        (0x054C, 0x05C4 | 0x09CC | 0x0BA0) => Kind::DualShock4,
        (0x054C, 0x0CE6 | 0x0DF2) => Kind::DualSense,
        (0x057E, 0x2009) => Kind::SwitchPro,
        (VALVE, 0x1205) => Kind::SteamDeck,
        (VALVE, 0x1102) => Kind::SteamController,
        (VALVE, 0x1142) => Kind::SteamRadio,
        _ => Kind::Generic,
    };
    let mut out: Vec<Found> = Vec::new();
    // Interfaccia in corso: tipo, numero, endpoint, descrittore.
    let mut cur: Option<(Kind, u8, Option<End>, Option<End>, u16)> = None;
    let mut close = |cur: &mut Option<(Kind, u8, Option<End>, Option<End>, u16)>| {
        if let Some((kind, iface, Some(input), output, desc)) = cur.take() {
            // Quelli Xbox senza endpoint d'uscita non si accendono; un HID senza descrittore non è un HID.
            let xbox = matches!(kind, Kind::Xbox360 | Kind::Xbox360Radio | Kind::XboxOne);
            if if xbox { output.is_some() } else { desc > 0 } {
                out.push(Found { kind, iface, input, output, desc });
            }
        }
    };
    let mut i = 0;
    while let Some(len) = c.get(i).map(|&l| l as usize).filter(|&l| l >= 2 && i + l <= c.len()) {
        let x = &c[i..i + len];
        match x[1] {
            4 if len >= 9 => {
                close(&mut cur);
                let kind = match (x[5], x[6], x[7]) {
                    (0xFF, 0x5D, 1) => Some(Kind::Xbox360),
                    (0xFF, 0x5D, 0x81) => Some(Kind::Xbox360Radio),
                    // Le altre due uguali sono audio e dati.
                    (0xFF, 0x47, 0xD0) if x[2] == 0 => Some(Kind::XboxOne),
                    // Tastiera e mouse che i controller Valve fanno da soli restano fuori.
                    (3, _, p) if vendor == VALVE => (hid != Kind::Generic && p == 0).then_some(hid),
                    (3, s, p) if !(s == 1 && matches!(p, 1 | 2)) => Some(hid),
                    _ => None,
                };
                cur = kind.filter(|_| x[3] == 0).map(|k| (k, x[2], None, None, 0));
            }
            0x21 if len >= 9 && x[6] == 0x22 => {
                if let Some(k) = &mut cur {
                    k.4 = u16::from_le_bytes([x[7], x[8]]);
                }
            }
            5 if len >= 7 && x[3] & 3 == 3 => {
                if let Some(k) = &mut cur {
                    let e = End { addr: x[2], mps: (u16::from_le_bytes([x[4], x[5]]) & 0x7FF).clamp(1, 1024), interval: x[6] };
                    let to = if x[2] & 0x80 != 0 { &mut k.2 } else { &mut k.3 };
                    to.get_or_insert(e);
                }
            }
            _ => {}
        }
        i += len;
    }
    close(&mut cur);
    out
}

/// Qualcosa da mandare al controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Sull'endpoint d'uscita (o con SET_REPORT se non ce l'ha: tipo 2, numero il primo byte).
    Send(Vec<u8>),
    /// Richiesta di controllo con dati: bmRequestType, bRequest, wValue, wIndex.
    Put([u8; 2], u16, u16, Vec<u8>),
    /// Richiesta di controllo che legge tanti byte: la risposta va a [`Dev::answer`].
    Get([u8; 2], u16, u16, u16),
}

/// Rapporto feature `id` da scrivere, coi dati già col loro numero davanti se ce l'ha.
fn put_feature(iface: u8, id: u8, data: Vec<u8>) -> Out {
    Out::Put([0x21, 0x09], 0x300 | id as u16, iface as u16, data)
}

/// Non più spesso di così si cambia la vibrazione (µs): i controller Valve e Nintendo si ingolfano, e
/// per tenerla accesa la vogliono sentire di continuo.
const RUMBLE: u64 = 50_000;

/// Un controller acceso.
pub struct Dev {
    pub kind: Kind,
    pub pad: Pad,
    /// Falso per un posto senza fili vuoto.
    pub here: bool,
    iface: u8,
    id: (u16, u16),
    /// Via Bluetooth: rapporti più lunghi, con la loro somma di controllo.
    air: bool,
    out: VecDeque<Out>,
    seq: u8,
    /// Vibrazione voluta e mandata: motore grande e piccolo.
    want: (u16, u16),
    sent: (u16, u16),
    at: u64,
    /// Numero di giocatore, da 0.
    player: u8,
    layout: Option<generic::Layout>,
    switch: nintendo::Setup,
    /// DualSense: il modo di vibrare dei firmware nuovi. Xbox: quante volte si è riacceso.
    v2: bool,
    tries: u8,
}

impl Dev {
    /// Prepara il controller `f` del dispositivo `id`, giocatore `player` da 0.
    pub fn new(f: &Found, id: (u16, u16), player: u8) -> Dev {
        let here = !matches!(f.kind, Kind::Xbox360Radio | Kind::SteamRadio);
        let mut d = Dev {
            kind: f.kind,
            pad: Pad::default(),
            here,
            iface: f.iface,
            id,
            air: false,
            out: VecDeque::new(),
            seq: 0,
            want: (0, 0),
            sent: (0, 0),
            at: 0,
            player: player % 4,
            layout: None,
            switch: nintendo::Setup::default(),
            v2: false,
            tries: 0,
        };
        d.start();
        d
    }

    fn start(&mut self) {
        let (id, d) = (self.id, self);
        match d.kind {
            Kind::Xbox360 | Kind::Xbox360Radio => xbox::start_360(d),
            Kind::XboxOne => xbox::start_one(d, id),
            Kind::DualShock4 | Kind::DualSense => sony::start(d),
            Kind::SwitchPro => nintendo::start(d),
            Kind::SteamDeck | Kind::SteamController => steam::start(d),
            Kind::SteamRadio => steam::ask(d),
            Kind::Generic | Kind::XboxAir => {}
        }
    }

    /// Un controller Bluetooth, dal suo numero e dal descrittore. I rapporti hanno sempre il loro numero
    /// davanti (se ce l'hanno); [`Out::Send`] va sul canale dei rapporti, [`Out::Get`] su quello dei comandi.
    pub fn radio(id: (u16, u16), fields: &[Field], player: u8) -> Option<Dev> {
        let kind = match id {
            (0x054C, 0x05C4 | 0x09CC) => Kind::DualShock4,
            (0x054C, 0x0CE6 | 0x0DF2) => Kind::DualSense,
            (0x057E, 0x2009) => Kind::SwitchPro,
            (0x045E, 0x02E0 | 0x02FD | 0x0B05 | 0x0B13 | 0x0B20 | 0x0B22) => Kind::XboxAir,
            _ => Kind::Generic,
        };
        let layout = generic::Layout::new(fields).map(|l| if kind == Kind::XboxAir { l.xbox() } else { l });
        if layout.is_none() && matches!(kind, Kind::Generic | Kind::XboxAir) {
            return None;
        }
        let none = End { addr: 0, mps: 64, interval: 0 };
        let mut d = Dev::new(&Found { kind: Kind::Generic, iface: 0, input: none, output: None, desc: 0 }, id, player);
        (d.kind, d.air, d.layout) = (kind, true, layout);
        d.start();
        Some(d)
    }

    /// Un controller HID che si descrive da sé: `None` se il descrittore non è di un controller di gioco.
    pub fn generic(f: &Found, id: (u16, u16), fields: &[Field], player: u8) -> Option<Dev> {
        let layout = generic::Layout::new(fields)?;
        Some(Dev { layout: Some(layout), ..Dev::new(f, id, player) })
    }

    /// Un rapporto dall'endpoint d'ingresso. Vero se qualcosa è cambiato.
    pub fn report(&mut self, r: &[u8]) -> bool {
        let old = (self.pad, self.here);
        match self.kind {
            Kind::Xbox360 => xbox::report_360(self, r),
            Kind::Xbox360Radio => xbox::report_radio(self, r),
            Kind::XboxOne => xbox::report_one(self, r),
            Kind::DualShock4 | Kind::DualSense => sony::report(self, r),
            Kind::SwitchPro => nintendo::report(self, r),
            Kind::SteamDeck | Kind::SteamController | Kind::SteamRadio => steam::report(self, r),
            Kind::Generic | Kind::XboxAir => {
                if let Some(p) = self.layout.as_ref().and_then(|l| l.decode(r)) {
                    self.pad = p;
                }
            }
        }
        if !self.here {
            (self.pad, self.want, self.sent) = (Pad::default(), (0, 0), (0, 0));
        }
        old != (self.pad, self.here)
    }

    /// La risposta a un [`Out::Get`].
    pub fn answer(&mut self, r: &[u8]) {
        if self.kind == Kind::DualSense {
            sony::version(self, r);
        }
    }

    /// Motore grande (basse frequenze) e piccolo, da 0 a 65535. Resta così finché non si cambia.
    pub fn rumble(&mut self, strong: u16, weak: u16) {
        if self.here && self.rumbles() {
            self.want = (strong, weak);
        }
    }

    pub fn rumbles(&self) -> bool {
        !matches!(self.kind, Kind::Generic | Kind::SteamController | Kind::SteamRadio)
    }

    /// La prossima cosa da mandare. Una alla volta: la seguente quando questa è arrivata.
    pub fn next(&mut self, now: u64) -> Option<Out> {
        if self.kind == Kind::SwitchPro {
            nintendo::tick(self, now);
        }
        if let Some(o) = self.out.pop_front() {
            return Some(o);
        }
        // Chi si ferma da solo va tenuto sveglio.
        let again = matches!(self.kind, Kind::SteamDeck | Kind::SwitchPro) && self.want != (0, 0);
        if !self.here || (self.want == self.sent && !again) || now < self.at {
            return None;
        }
        (self.sent, self.at) = (self.want, now + RUMBLE);
        match self.kind {
            Kind::Xbox360 | Kind::Xbox360Radio | Kind::XboxOne => xbox::rumble(self),
            Kind::XboxAir => xbox::rumble_air(self),
            Kind::DualShock4 | Kind::DualSense => sony::rumble(self),
            Kind::SwitchPro => nintendo::rumble(self),
            Kind::SteamDeck => steam::rumble(self),
            _ => {}
        }
        self.out.pop_front()
    }

    fn serial(&mut self) -> u8 {
        let s = self.seq;
        self.seq = s.wrapping_add(1);
        s
    }
}

fn le(r: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([r[at], r[at + 1]])
}

/// Una leva che va da 0 a 255, col riposo a 128.
fn axis8(v: u8) -> i16 {
    ((v as i32 - 128) * 32767 / if v < 128 { 128 } else { 127 }) as i16
}

/// I bit accesi di `from` tradotti: posizione, pulsante.
fn map(from: u32, table: &[(u8, u32)]) -> u32 {
    table.iter().filter(|t| from >> t.0 & 1 != 0).fold(0, |a, t| a | t.1)
}

/// La croce scritta come direzione, da 0 (su) in senso orario; fuori da 0..=7 è ferma.
fn hat(v: u8) -> u32 {
    use btn::*;
    [UP, UP | RIGHT, RIGHT, RIGHT | DOWN, DOWN, DOWN | LEFT, LEFT, LEFT | UP].get(v as usize).copied().unwrap_or(0)
}
