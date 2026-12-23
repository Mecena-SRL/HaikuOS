//! Un controller e dispositivi classici simulati: tastiera, mouse, gamepad e cuffie, dall'altro capo di
//! abbinamento, L2CAP, SDP, HID e A2DP.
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
    sink: bool,
    /// Prepara lui il suono.
    eager: bool,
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
    media: Vec<Vec<u8>>,
    running: bool,
    got: Vec<Vec<u8>>,
}

impl World {
    fn new(p: Peer, bonds: Vec<Bond>) -> World {
        let mut i = Init::default();
        (i.addr, i.acl) = ([9; 6], (339, 4));
        World { h: Host::new(&i, rnd, bonds), p, now: 0, events: VecDeque::new(), up: false, crypt: false, listening: false, part: vec![], chans: HashMap::new(), next: 0x70, leds: vec![], media: vec![], running: false, got: vec![] }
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
        self.running = false;
        self.ev(5, &[0, H as u8, 0, reason]);
    }

    fn command(&mut self, c: &[u8]) {
        let (op, p) = (u16::from_le_bytes([c[0], c[1]]), &c[3..]);
        let [a, b] = op.to_le_bytes();
        let status = matches!(op, op::INQUIRY | op::CREATE_CONNECTION | op::ACCEPT | op::REJECT | op::AUTHENTICATE | op::ENCRYPT | op::DISCONNECT | op::NAME_REQUEST);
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
            op::NAME_REQUEST => self.ev(7, &[&[0][..], &HIM, b"Lento\0\0"].concat()),
            op::WRITE_SCAN_ENABLE => self.listening = p[0] == 2,
            op::CREATE_CONNECTION => {
                assert_eq!(p.len(), 13);
                if self.p.awake { self.arrive() } else { self.ev(3, &[&[4, 0, 0][..], &HIM, &[1, 0]].concat()) }
            }
            op::CREATE_CANCEL => self.ev(3, &[&[2, 0, 0][..], &HIM, &[1, 0]].concat()),
            op::ACCEPT => self.arrive(),
            op::AUTHENTICATE => self.ev(0x17, &HIM),
            op::LINK_KEY => {
                let k = self.p.key.is_some_and(|k| k == p[6..]);
                auth(self, if k { 0 } else { 6 });
            }
            op::LINK_KEY_NO if self.p.modern => self.ev(0x31, &HIM),
            op::LINK_KEY_NO => self.ev(0x16, &HIM),
            op::IO_CAPABILITY => {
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
            op::CONFIRM_NO => auth(self, 5),
            op::PIN => {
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
            let (&his, &(psm, mine, _)) = self.chans.iter().find(|c| c.1 .1 == cid).expect("canale aperto");
            let first = self.chans.iter().filter(|c| c.1 .0 == psm).all(|c| c.1 .1 >= mine);
            match psm {
                1 => {
                    let hid = m[9..12] == [0x19, 0x11, 0x24] || m[8..11] == [0x19, 0x11, 0x24];
                    let body = match hid {
                        true if !self.p.map.is_empty() => {
                            let d = [&[0x35, 0, 8, 0x22, 0x25, self.p.map.len() as u8][..], &self.p.map].concat();
                            let mut d = [&[0x35, 0][..], &d].concat();
                            (d[3], d[1]) = ((d.len() - 4) as u8, (d.len() - 2) as u8);
                            let r = [&[9, 2, 6][..], &d].concat();
                            [&[0x35, r.len() as u8 + 2, 0x35, r.len() as u8][..], &r].concat()
                        }
                        false if self.p.sink => vec![0x35, 10, 0x35, 8, 9, 0, 1, 0x35, 3, 0x19, 0x11, 0x0B],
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
                0x19 if first => {
                    self.got.push(m.to_vec());
                    if m[0] & 3 != 0 {
                        return;
                    }
                    let r: &[u8] = match m[1] {
                        1 => &[0x0A, 8, 0x14, 8],
                        2 => {
                            assert_eq!(m[2], 0x14, "presa occupata");
                            &[1, 0, 4, 2, 2, 0, 7, 6, 0, 0, 0xFF, 0xFF, 2, 40]
                        }
                        3 => {
                            assert_eq!(m[2..], [0x14, 4, 1, 0, 7, 6, 0, 0, 0x21, 0x15, 2, 40]);
                            &[]
                        }
                        _ => &[],
                    };
                    self.running = match m[1] { 7 => true, 9 => false, _ => self.running };
                    self.say(his, &[&[m[0] | 2, m[1]], r].concat());
                }
                0x19 => self.media.push(m.to_vec()),
                _ => self.got.push(m.to_vec()),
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
                    if d[1] >> 4 == 0 {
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
        panic!("{what}: {:?} {:?} {:?}", self.h.pairing, self.h.near, self.got);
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

fn headphones() -> Peer {
    Peer { class: 0x24_0418, io: 3, sink: true, map: vec![], ..keyboard() }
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
    // Mouse e cuffie vecchi: codice di fabbrica, anche il secondo.
    for pin in ["0000", "1234"] {
        let mut w = World::new(Peer { modern: false, pin, ..headphones() }, vec![]);
        assert_eq!(w.pair(), Step::Done, "{pin}");
    }
    let mut w = World::new(Peer { modern: false, pin: "9999", ..headphones() }, vec![]);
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
fn cuffie() {
    let tone = |n: usize| -> Vec<i16> { (0..2 * n).map(|i| ((i / 2 % 100) as i16 - 50) * 300).collect() };
    let mut w = World::new(headphones(), vec![]);
    assert_eq!(w.pair(), Step::Done);
    assert_eq!((w.h.bonds()[0].what, w.h.speaker().map(|b| b.name.as_str())), (What::Audio, Some("Coso")));
    // Finché non si suona, niente parte.
    w.h.sound(&tone(1000));
    assert!(w.media.is_empty() && !w.running);
    w.h.play(true);
    w.until("suona", |w| w.running);
    for _ in 0..20 {
        w.h.sound(&tone(441));
        w.turn();
    }
    let n: usize = w.media.iter().map(|m| m[12] as usize).sum();
    // 68 pezzi da 128, meno quelli che aspettano di riempire un pacchetto.
    assert!((62..=68).contains(&n), "{n} pezzi");
    for (i, m) in w.media.iter().enumerate() {
        let size = (m.len() - 13) / m[12] as usize;
        assert!(m.len() <= 672 && m[..2] == [0x80, 0x60] && m[13..16] == [0x9C, 0xBD, 40] && size == 93);
        assert_eq!(u16::from_be_bytes([m[2], m[3]]), i as u16);
        assert_eq!(u32::from_be_bytes(m[4..8].try_into().unwrap()), i as u32 * m[12] as u32 * 128);
    }
    // Le cuffie chiedono di essere avvisate, premono pausa, e sanno che ci siamo fermati.
    let c = w.to(0x17, 0);
    w.got.clear();
    w.say(c, &[0x30, 0x11, 0x0E, 3, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 5, 1, 0, 0, 0, 0]);
    w.say(c, &[0x40, 0x11, 0x0E, 0, 0x48, 0x7C, 0x46, 0]);
    assert_eq!((w.turn(), w.input()), ((), vec![Input::Media(0xB1, true)]));
    w.h.play(false);
    w.until("ferme", |w| !w.running);
    let v: Vec<_> = w.got.iter().filter(|m| m[1] == 0x11).map(|m| (m[0], m[3], *m.last().unwrap())).collect();
    assert_eq!(v, [(0x32, 0x0F, 1), (0x42, 9, 0), (0x32, 0x0D, 2)]);
    // Lasciate a mano non tornano; richiamate sì; uscite dal raggio le si richiama.
    w.h.connect(&HIM, false);
    w.until("lasciate", |w| !w.up && !w.listening);
    w.ev(4, &[&HIM[..], &[0x18, 4, 0x24, 1]].concat());
    w.turn();
    assert!(!w.up);
    w.h.connect(&HIM, true);
    w.until("tornate", |w| w.h.speaker().is_some());
    w.leave(8);
    w.until("richiamate", |w| w.h.speaker().is_some());
}

#[test]
fn cuffie_che_fanno_da_se() {
    let mut w = World::new(headphones(), vec![]);
    assert_eq!(w.pair(), Step::Done);
    let mut w = World::new(Peer { key: w.p.key, awake: false, eager: true, ..headphones() }, w.h.bonds().to_vec());
    w.until("in ascolto", |w| w.listening);
    for _ in 0..600 {
        w.turn();
    }
    w.ev(4, &[&HIM[..], &[0x18, 4, 0x24, 1]].concat());
    w.turn();
    assert!(w.p.eager && w.up);
    w.dial(0x19);
    w.until("canale", |w| w.crypt && w.chans.values().any(|c| c.2 > 0));
    let c = w.to(0x19, 0);
    for m in [&[0x10, 1][..], &[0x20, 2, 4], &[0x30, 3, 4, 8, 1, 0, 7, 6, 0, 0, 0x21, 0x15, 2, 35], &[0x40, 6, 4]] {
        w.say(c, m);
        w.turn();
    }
    assert_eq!(w.got.iter().map(|m| (m[0], m[1])).collect::<Vec<_>>(), [(0x12, 1), (0x22, 2), (0x32, 3), (0x42, 6)]);
    w.dial(0x19);
    w.until("pronte", |w| w.h.speaker().is_some());
    w.h.play(true);
    w.until("suona", |w| w.running);
}

#[test]
fn dati_a_caso() {
    let mut x = 1u64;
    let mut r = move || {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 40) as u8
    };
    for p in [keyboard(), headphones()] {
        let mut w = World::new(p, vec![]);
        assert_eq!(w.pair(), Step::Done);
        w.h.play(true);
        for _ in 0..20_000 {
            let mut m: Vec<u8> = (0..1 + r() % 40).map(|_| r()).collect();
            // Metà delle volte qualcosa che somiglia al vero.
            if r() & 1 == 0 && m.len() > 6 {
                (m[0], m[2], m[3]) = (r() % 14, (m.len() - 4) as u8, 0);
            }
            let cid = [1, 0x40, 0x41, 0x8040, 0x8041, 0x8042, 0x8043][r() as usize % 7];
            w.say(cid, &m);
            w.now += 10;
            w.h.tick(w.now);
            w.h.sound(&[5; 300]);
            w.h.event(&[&[r(), m.len() as u8], &m[..]].concat());
            w.h.out();
        }
    }
}
