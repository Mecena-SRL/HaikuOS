//! Un controller e ingressi classici simulati (tastiera, mouse) dall'altro capo di abbinamento, L2CAP, SDP e HID.
//! Le cuffie stanno in `classic.rs`.
use haiku_bt::host::*;
use haiku_bt::input::Input;
use haiku_bt::*;
use std::collections::{HashMap, VecDeque};

const HIM: [u8; 6] = [1, 2, 3, 4, 5, 6];
const H: u16 = 0x2A;
/// Tastiera con Report ID 1 e luci, e tasti multimediali con ID 2.
const KBD: [u8; 88] = [
    0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x95, 1, 0x75, 8, 0x81, 1, 0x95, 5, 0x75, 1, 0x05, 8, 0x19, 1,
    0x29, 5, 0x91, 2, 0x95, 1, 0x75, 3, 0x91, 1, 0x05, 7, 0x19, 0, 0x29, 0x65, 0x15, 0, 0x25, 0x65, 0x75, 8, 0x95, 6, 0x81, 0, 0xC0, 0x05, 0x0C, 0x09, 1, 0xA1, 1, 0x85, 2, 0x19, 0,
    0x2A, 0xFF, 3, 0x26, 0xFF, 3, 0x75, 16, 0x95, 1, 0x81, 0, 0xC0,
];

fn rnd() -> [u8; 32] {
    [0x35; 32]
}

#[derive(Default)]
struct Peer {
    class: u32,
    /// Nome nell'annuncio, o solo a chi lo chiede.
    says: bool,
    /// Abbinamento coi numeri (se no col codice), tasti e schermo.
    modern: bool,
    io: u8,
    pin: &'static str,
    map: Vec<u8>,
    /// Numeri di USB, se li dice; e quante volte gli si è chiesto.
    id: Option<(u16, u16)>,
    awake: bool,
    key: Option<[u8; 16]>,
    size: u8,
}

struct World {
    h: Host,
    p: Peer,
    now: u64,
    events: VecDeque<Vec<u8>>,
    up: bool,
    crypt: bool,
    listening: bool,
    part: Vec<u8>,
    /// Canali aperti: numero dell'altro → (servizio, numero nostro, pronti).
    chans: HashMap<u16, (u16, u16, u8)>,
    next: u16,
    leds: Vec<Vec<u8>>,
    /// Messaggi sul canale dei comandi.
    asked: Vec<Vec<u8>>,
    cards: usize,
}

impl World {
    fn new(p: Peer, bonds: Vec<Bond>) -> World {
        let mut i = Init::default();
        (i.addr, i.acl) = ([9; 6], (339, 4));
        World { h: Host::new(&i, rnd, bonds), p, now: 0, events: VecDeque::new(), up: false, crypt: false, listening: false, part: vec![], chans: HashMap::new(), next: 0x70, leds: vec![], asked: vec![], cards: 0 }
    }

    fn ev(&mut self, code: u8, p: &[u8]) {
        self.events.push_back([&[code, p.len() as u8], p].concat());
    }

    fn say(&mut self, cid: u16, m: &[u8]) {
        let p = [&(m.len() as u16).to_le_bytes()[..], &cid.to_le_bytes(), m].concat();
        for (i, x) in p.chunks(339).enumerate() {
            let h = H | if i == 0 { 0x2000 } else { 0x1000 };
            let a = [&h.to_le_bytes()[..], &(x.len() as u16).to_le_bytes(), x].concat();
            self.h.acl(&a);
        }
    }

    fn sig(&mut self, op: u8, id: u8, v: &[u16]) {
        let b: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.say(1, &[&[op, id, b.len() as u8, 0], &b[..]].concat());
    }

    /// Il suo numero di un canale verso `psm`, l'`n`-esimo.
    fn to(&self, psm: u16, n: usize) -> u16 {
        let mut v: Vec<_> = self.chans.iter().filter(|c| c.1 .0 == psm).map(|c| (c.1 .1, *c.0)).collect();
        v.sort();
        v[n].1
    }

    fn dial(&mut self, psm: u16) {
        self.next += 1;
        let mine = self.next;
        self.sig(2, 0x55, &[psm, mine]);
        self.chans.insert(0x1_0000u32.wrapping_sub(mine as u32) as u16, (psm, mine, 0));
    }

    fn arrive(&mut self) {
        (self.up, self.crypt) = (true, false);
        self.chans.clear();
        self.ev(3, &[&[0, H as u8, 0][..], &HIM, &[1, 0]].concat());
    }

    fn leave(&mut self, reason: u8) {
        self.up = false;
        self.ev(5, &[0, H as u8, 0, reason]);
    }

    fn command(&mut self, c: &[u8]) {
        let (op, p) = (u16::from_le_bytes([c[0], c[1]]), &c[3..]);
        let [a, b] = op.to_le_bytes();
        let status = matches!(op, op::INQUIRY | op::CREATE_CONNECTION | op::ACCEPT_CONNECTION | op::REJECT_CONNECTION | op::AUTHENTICATE | op::ENCRYPT | op::DISCONNECT | op::REMOTE_NAME);
        match op {
            _ if status => self.ev(0x0F, &[0, 1, a, b]),
            op::READ_KEY_SIZE => self.ev(0x0E, &[1, a, b, 0, H as u8, 0, self.p.size]),
            _ => self.ev(0x0E, &[1, a, b, 0]),
        }
        let auth = |w: &mut World, s: u8| w.ev(6, &[s, H as u8, 0]);
        match op {
            op::INQUIRY => {
                if self.p.awake {
                    let k = self.p.class.to_le_bytes();
                    let mut e = [&[1][..], &HIM, &[1, 0, k[0], k[1], k[2], 0, 0, 0xC0]].concat();
                    if self.p.says {
                        e.extend_from_slice(&[5, 9, b'C', b'o', b's', b'o', 0]);
                        self.ev(0x2F, &e);
                    } else {
                        self.ev(0x22, &e);
                    }
                }
                self.ev(1, &[0]);
            }
            op::REMOTE_NAME => self.ev(7, &[&[0][..], &HIM, b"Lento\0\0"].concat()),
            op::WRITE_SCAN_ENABLE => self.listening = p[0] == 2,
            op::CREATE_CONNECTION => {
                assert_eq!(p.len(), 13);
                if self.p.awake { self.arrive() } else { self.ev(3, &[&[4, 0, 0][..], &HIM, &[1, 0]].concat()) }
            }
            op::CREATE_CONNECTION_CANCEL => self.ev(3, &[&[2, 0, 0][..], &HIM, &[1, 0]].concat()),
            op::ACCEPT_CONNECTION => self.arrive(),
            op::AUTHENTICATE => self.ev(0x17, &HIM),
            op::LINK_KEY_REPLY => {
                let k = self.p.key.is_some_and(|k| k == p[6..]);
                auth(self, if k { 0 } else { 6 });
            }
            op::LINK_KEY_NONE if self.p.modern => self.ev(0x31, &HIM),
            op::LINK_KEY_NONE => self.ev(0x16, &HIM),
            op::IO_REPLY => {
                assert_eq!((p[6], p[7], p[8] & 4), (1, 0, 4));
                self.ev(0x32, &[&HIM[..], &[self.p.io, 0, 4]].concat());
                let n = 123_456u32.to_le_bytes();
                if self.p.io == 2 {
                    self.ev(0x3B, &[&HIM[..], &n].concat());
                    self.paired();
                } else {
                    self.ev(0x33, &[&HIM[..], &n].concat());
                }
            }
            op::CONFIRM => self.paired(),
            op::CONFIRM_NONE => auth(self, 5),
            op::PIN_REPLY => {
                assert_eq!(p.len(), 23);
                let pin = &p[7..7 + p[6] as usize];
                // Una tastiera vecchia: si scrive ciò che si vede.
                if self.p.pin.is_empty() || pin == self.p.pin.as_bytes() { self.paired() } else { auth(self, 5) }
            }
            op::ENCRYPT => {
                self.crypt = true;
                self.ev(8, &[0, H as u8, 0, 1]);
            }
            op::DISCONNECT if self.up => self.leave(0x16),
            _ => {}
        }
    }

    fn paired(&mut self) {
        self.p.key = Some([0x77; 16]);
        self.ev(0x18, &[&HIM[..], &[0x77; 16], &[5]].concat());
        self.ev(6, &[0, H as u8, 0]);
    }

    /// Un messaggio intero da noi.
    fn hear(&mut self, cid: u16, m: &[u8]) {
        if cid != 1 {
            let (&his, &(psm, ..)) = self.chans.iter().find(|c| c.1 .1 == cid).expect("canale aperto");
            match psm {
                1 => {
                    let hid = m[9..12] == [0x19, 0x11, 0x24] || m[8..11] == [0x19, 0x11, 0x24];
                    let body = match hid {
                        _ if m[9..12] == [0x19, 0x12, 0] || m[8..11] == [0x19, 0x12, 0] => {
                            self.cards += 1;
                            self.p.id.map_or(vec![0x35, 0], |(v, p)| {
                                let n = |a: u16, v: u16| [&[9][..], &a.to_be_bytes(), &[9], &v.to_be_bytes()].concat();
                                let r = [n(0x201, v), n(0x202, p), n(0x205, 2)].concat();
                                [&[0x35, r.len() as u8 + 2, 0x35, r.len() as u8][..], &r].concat()
                            })
                        }
                        true if !self.p.map.is_empty() => {
                            let d = [&[0x35, 0, 8, 0x22, 0x25, self.p.map.len() as u8][..], &self.p.map].concat();
                            let mut d = [&[0x35, 0][..], &d].concat();
                            (d[3], d[1]) = ((d.len() - 4) as u8, (d.len() - 2) as u8);
                            let r = [&[9, 2, 6][..], &d].concat();
                            [&[0x35, r.len() as u8 + 2, 0x35, r.len() as u8][..], &r].concat()
                        }
                        _ => vec![0x35, 0],
                    };
                    // A pezzi da 40.
                    let at = if m.last() == Some(&0) { 0 } else { m[m.len() - 1] as usize };
                    let n = (body.len() - at).min(40);
                    let end = if at + n < body.len() { vec![1, (at + n) as u8] } else { vec![0] };
                    let b = [&[0, n as u8][..], &body[at..at + n], &end].concat();
                    self.say(his, &[&[7, m[1], m[2], 0, b.len() as u8][..], &b].concat());
                }
                0x13 => self.leds.push(m.to_vec()),
                0x11 => self.asked.push(m.to_vec()),
                _ => panic!("canale {psm:x}"),
            }
            return;
        }
        let v = |i: usize| u16::from_le_bytes([m[4 + 2 * i], m[5 + 2 * i]]);
        match m[0] {
            2 => {
                assert!(v(0) == 1 || self.crypt, "canale in chiaro");
                self.next += 1;
                self.chans.insert(v(1), (v(0), self.next, 0));
                self.sig(3, m[1], &[self.next, v(1), 0, 0]);
                self.sig(4, 9, &[v(1), 0, 0x0201, 672]);
            }
            3 if v(2) == 0 => {
                let k = *self.chans.iter().find(|c| c.1 .1 == v(1)).unwrap().0;
                let c = self.chans.remove(&k).unwrap();
                self.chans.insert(v(0), c);
                self.sig(4, 9, &[v(0), 0]);
            }
            3 => {}
            4 => {
                let c = self.chans.iter_mut().find(|c| c.1 .1 == v(0)).unwrap();
                c.1 .2 += 1;
                let his = *c.0;
                self.sig(5, m[1], &[his, 0, 0]);
            }
            5 => assert_eq!(v(2), 0),
            6 => {
                self.chans.retain(|_, c| c.1 != v(0));
                self.sig(7, m[1], &[v(0), v(1)]);
            }
            _ => {}
        }
    }

    fn turn(&mut self) {
        self.now += 10;
        for _ in 0..200 {
            while let Some(e) = self.events.pop_front() {
                self.h.event(&e);
            }
            self.h.tick(self.now);
            let Some(o) = self.h.out() else { break };
            match o {
                Out::Command(c) => self.command(&c),
                Out::Data(d) => {
                    assert!(d.len() <= 343 && d[0] == H as u8);
                    self.ev(0x13, &[1, H as u8, 0, 1, 0]);
                    if d[1] >> 4 == 2 {
                        self.part.clear();
                    }
                    self.part.extend_from_slice(&d[4..]);
                    let m = self.part.clone();
                    if m.len() == 4 + u16::from_le_bytes([m[0], m[1]]) as usize && self.up {
                        self.hear(u16::from_le_bytes([m[2], m[3]]), &m[4..]);
                    }
                }
            }
        }
    }

    fn until(&mut self, what: &str, mut f: impl FnMut(&mut World) -> bool) {
        for _ in 0..12_000 {
            self.turn();
            if f(self) {
                return;
            }
        }
        panic!("{what}: {:?} {:?}", self.h.pairing, self.h.near);
    }

    fn step(&self) -> Option<Step> {
        self.h.pairing.as_ref().map(|p| p.step)
    }

    fn pair(&mut self) -> Step {
        self.h.search();
        self.until("trovato", |w| !w.h.searching() && w.h.near.iter().any(|n| !n.name.is_empty()));
        self.h.pair(&HIM);
        self.until("abbinato", |w| matches!(w.step(), Some(Step::Done | Step::Failed(_) | Step::Compare(_))));
        self.step().unwrap()
    }

    fn input(&mut self) -> Vec<Input> {
        self.h.input.drain(..).collect()
    }
}

fn keyboard() -> Peer {
    Peer { class: 0x2540, says: true, modern: true, io: 2, map: KBD.to_vec(), awake: true, size: 16, ..Default::default() }
}

/// Mouse da tre byte, senza schermo né tasti.
fn mouse() -> Peer {
    let map = [
        0x05, 1, 0x09, 2, 0xA1, 1, 0x05, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1, 0x95, 3, 0x75, 1, 0x81, 2, 0x95, 1, 0x75, 5, 0x81, 1, 0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F,
        0x75, 8, 0x95, 2, 0x81, 6, 0xC0,
    ];
    Peer { class: 0x2580, io: 3, map: map.to_vec(), ..keyboard() }
}

#[test]
fn tastiera_luci_e_ritorno() {
    let mut w = World::new(keyboard(), vec![]);
    assert_eq!(w.pair(), Step::Done);
    assert_eq!((w.h.near.len(), w.h.bonds()[0].what, w.h.bonds()[0].name.as_str()), (0, What::Keyboard, "Coso"));
    let c = w.to(0x13, 0);
    w.say(c, &[0xA1, 1, 2, 0, 4, 0, 0, 0, 0, 0]);
    w.say(c, &[0xA1, 2, 0xE9, 0]);
    w.say(c, &[0xA1, 2, 0, 0]);
    assert_eq!((w.turn(), w.input()), ((), vec![Input::Keys([2, 0, 4, 0, 0, 0, 0, 0]), Input::Media(0xE9, true), Input::Media(0xE9, false)]));
    w.h.leds(2);
    w.turn();
    assert_eq!(w.leds, [[0xA2, 1, 2]]);
    // Si addormenta col tasto giù: si alza. Poi chiama lei, prima di essere riconosciuta apre i canali.
    w.leave(0x13);
    w.turn();
    assert_eq!(w.input(), [Input::Keys([0; 8])]);
    w.until("in ascolto", |w| w.listening);
    let l = w.h.bonds()[0].line();
    assert!(Bond::parse(&l).as_ref() == Some(&w.h.bonds()[0]) && Bond::parse(&(l.clone() + "\t")).is_some() && Bond::parse(&(l.clone() + "0")).is_none());
    let mut w = World::new(Peer { key: w.p.key, awake: false, ..keyboard() }, vec![Bond::parse(&l).unwrap()]);
    w.until("in ascolto", |w| w.listening);
    for _ in 0..600 {
        w.turn();
    }
    w.ev(4, &[&HIM[..], &[0x40, 0x25, 0, 1]].concat());
    w.turn();
    assert!(w.up);
    w.dial(0x11);
    w.dial(0x13);
    w.until("tornata", |w| w.h.state(&HIM).0);
    let c = w.to(0x13, 0);
    w.say(c, &[0xA1, 1, 0, 0, 5]);
    assert_eq!((w.turn(), w.input()), ((), vec![Input::Keys([0, 0, 5, 0, 0, 0, 0, 0])]));
    // Uno sconosciuto che chiama non entra; spento, non si ascolta nessuno.
    w.h.power(false);
    w.until("spento", |w| w.h.quiet() && !w.up && !w.listening);
    w.ev(4, &[7, 7, 7, 7, 7, 7, 0x40, 0x25, 0, 1]);
    w.turn();
    assert!(!w.up);
}

#[test]
fn codice_dei_vecchi_e_confronto() {
    // Tastiera vecchia, che dice il nome solo a chi lo chiede: numero da scrivere.
    let mut w = World::new(Peer { modern: false, says: false, ..keyboard() }, vec![]);
    let mut seen = None;
    w.h.search();
    w.until("nome", |w| w.h.near.iter().any(|n| n.name == "Lento"));
    w.h.pair(&HIM);
    w.until("abbinata", |w| {
        if let Some(Step::Type(n)) = w.step() {
            seen = Some(n);
        }
        w.step() == Some(Step::Done)
    });
    // Mouse vecchi: codice di fabbrica, anche il secondo.
    for pin in ["0000", "1234"] {
        let mut w = World::new(Peer { modern: false, pin, ..mouse() }, vec![]);
        assert_eq!(w.pair(), Step::Done, "{pin}");
    }
    let mut w = World::new(Peer { modern: false, pin: "9999", ..mouse() }, vec![]);
    assert!(matches!(w.pair(), Step::Failed(_)));
    w.until("lasciato", |w| !w.up);
    // Un altro schermo.
    for yes in [true, false] {
        let mut w = World::new(Peer { io: 1, ..keyboard() }, vec![]);
        assert_eq!(w.pair(), Step::Compare(123_456));
        w.h.answer(yes);
        w.until("risposto", |w| matches!(w.step(), Some(Step::Done | Step::Failed(_))));
        assert_eq!((w.step() == Some(Step::Done), w.h.bonds().len()), (yes, yes as usize));
    }
    // Chiave corta, niente di utile, chiave dimenticata.
    let mut w = World::new(Peer { size: 1, ..keyboard() }, vec![]);
    assert_eq!(w.pair(), Step::Failed("non sa fare un abbinamento sicuro"));
    let mut w = World::new(Peer { map: vec![], ..keyboard() }, vec![]);
    assert_eq!(w.pair(), Step::Failed("non sappiamo ancora usarlo"));
    let mut w = World::new(keyboard(), vec![]);
    assert_eq!(w.pair(), Step::Done);
    let mut w = World::new(keyboard(), w.h.bonds().to_vec());
    w.until("dimenticata", |w| w.h.stale(&HIM) && !w.up);
    assert_eq!(w.pair(), Step::Done);
}

#[test]
fn mouse_lasciato_e_richiamato() {
    let mut w = World::new(mouse(), vec![]);
    assert_eq!(w.pair(), Step::Done);
    assert_eq!(w.h.bonds()[0].what, What::Mouse);
    let c = w.to(0x13, 0);
    w.say(c, &[0xA1, 1, 5, 0xFB]);
    assert_eq!((w.turn(), w.input()), ((), vec![Input::Mouse([1, 5, 0xFB, 0, 0, 0, 0, 0])]));
    // Lasciato a mano non torna; richiamato sì; uscito dal raggio lo si richiama.
    w.h.connect(&HIM, false);
    w.until("lasciato", |w| !w.up);
    w.ev(4, &[&HIM[..], &[0x80, 0x25, 0, 1]].concat());
    w.turn();
    assert!(!w.up);
    w.h.connect(&HIM, true);
    w.until("tornato", |w| w.h.state(&HIM).0);
    w.leave(8);
    w.turn();
    assert!(!w.h.state(&HIM).0);
    w.until("richiamato", |w| w.h.state(&HIM).0);
}

/// Un gamepad: due leve, croce, 12 pulsanti, rapporto 1.
fn pad(id: Option<(u16, u16)>) -> Peer {
    let map = [
        0x05, 1, 0x09, 5, 0xA1, 1, 0x85, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 2, 0x81, 2, 0x09, 0x39, 0x15, 0, 0x25, 7, 0x75, 4, 0x95, 1, 0x81, 0x42, 0x05, 9, 0x19, 1, 0x29,
        12, 0x25, 1, 0x75, 1, 0x95, 12, 0x81, 2, 0xC0,
    ];
    Peer { class: 0x2508, io: 3, map: map.to_vec(), id, ..keyboard() }
}

fn pads(w: &mut World) -> Vec<(&'static str, u32, i16)> {
    let mut v = vec![];
    w.h.pads(|_, g| v.push((g.kind.name(), g.pad.buttons, g.pad.lx)));
    v
}

#[test]
fn controller_di_gioco() {
    use haiku_gamepad::btn::*;
    // Uno senza marca: niente tasti, un controller.
    let mut w = World::new(pad(None), vec![]);
    assert_eq!(w.pair(), Step::Done);
    assert_eq!((w.h.bonds()[0].what, pads(&mut w)), (What::Gamepad, vec![("HID", 0, 0)]));
    let c = w.to(0x13, 0);
    w.say(c, &[0xA1, 1, 255, 128, 0x14, 0]);
    w.turn();
    assert_eq!((pads(&mut w), w.input()), (vec![("HID", DOWN | A, 32767)], vec![]));

    // Un DualSense: si sveglia, si accende, vibra. Al ritorno non gli si chiede chi è.
    let mut w = World::new(pad(Some((0x054C, 0x0CE6))), vec![]);
    assert_eq!(w.pair(), Step::Done);
    w.until("acceso", |w| !w.leds.is_empty());
    assert_eq!((&w.asked[..], w.cards), (&[vec![0x43, 5], vec![0x43, 0x20]][..], 1));
    assert_eq!((w.leds[0].len(), &w.leds[0][..4]), (79, &[0xA2, 0x31, 0, 0x10][..]));
    // Il firmware nuovo, dal canale dei comandi.
    let mut fw = vec![0; 65];
    (fw[0], fw[1], fw[45], fw[46]) = (0xA3, 0x20, 0x15, 2);
    let c = w.to(0x11, 0);
    w.say(c, &fw);
    w.turn();
    w.h.pads(|who, g| {
        assert_eq!(who, HIM);
        g.rumble(0x1200, 0);
    });
    w.until("vibra", |w| w.leds.len() == 2);
    assert_eq!(w.leds[1][..8], [0xA2, 0x31, 0x10, 0x10, 2, 0, 0, 0x12]);
    let c = w.to(0x13, 0);
    w.say(c, &[0xA1, 1, 0, 128, 128, 128, 0x28, 0, 0, 0, 0]);
    w.turn();
    assert_eq!(pads(&mut w), [("DualSense", A, -32767)]);
    let l = w.h.bonds()[0].line();
    assert!(l.ends_with("\t054c0ce6") && Bond::parse(&l).as_ref() == Some(&w.h.bonds()[0]));
    w.leave(0x13);
    w.turn();
    assert!(pads(&mut w).is_empty());
    let mut w = World::new(Peer { key: w.p.key, ..pad(Some((0x054C, 0x0CE6))) }, vec![Bond::parse(&l).unwrap()]);
    w.until("tornato", |w| w.h.state(&HIM).0);
    assert_eq!((pads(&mut w), w.cards), (vec![("DualSense", 0, 0)], 0));
    // Un abbinamento di prima, senza numero: glielo si chiede.
    let old = l.rsplit_once('\t').unwrap().0;
    let mut w = World::new(Peer { key: w.p.key, ..pad(Some((0x054C, 0x0CE6))) }, vec![Bond::parse(old).unwrap()]);
    w.until("tornato", |w| w.h.state(&HIM).0);
    assert_eq!((pads(&mut w), w.cards), (vec![("DualSense", 0, 0)], 1));
}

#[test]
fn dati_a_caso() {
    let mut x = 1u64;
    let mut r = move || {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 40) as u8
    };
    for p in [keyboard(), mouse(), pad(None), pad(Some((0x057E, 0x2009)))] {
        let mut w = World::new(p, vec![]);
        assert_eq!(w.pair(), Step::Done);
        for _ in 0..20_000 {
            let mut m: Vec<u8> = (0..1 + r() % 40).map(|_| r()).collect();
            // Metà delle volte qualcosa che somiglia al vero.
            if r() & 1 == 0 && m.len() > 6 {
                (m[0], m[2], m[3]) = (r() % 14, (m.len() - 4) as u8, 0);
            }
            let cid = [1, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45][r() as usize % 7];
            w.say(cid, &m);
            w.now += 10;
            w.h.tick(w.now);
            w.h.event(&[&[r(), m.len() as u8], &m[..]].concat());
            w.h.out();
        }
    }
}
