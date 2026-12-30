//! Un controller e un dispositivo LE simulati (tastiera o mouse): l'altro capo di ricerca, abbinamento, GATT.
use haiku_bt::host::*;
use haiku_bt::input::Input;
use haiku_bt::smp::{self, rev, Pair};
use haiku_bt::*;
use std::cell::Cell;
use std::collections::VecDeque;

const ME: [u8; 6] = [1, 2, 3, 4, 5, 6];
const KBD_MAP: [u8; 65] = [
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75,
    0x08, 0x81, 0x01, 0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x01, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65,
    0x15, 0x00, 0x25, 0x65, 0x75, 0x08, 0x95, 0x06, 0x81, 0x00, 0xC0,
];
/// Pulsanti (8), X e Y da 16 bit, rotella da 8.
const MOUSE_MAP: [u8; 55] = [
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x08, 0x15, 0x00, 0x25, 0x01, 0x95, 0x08, 0x75, 0x01, 0x81, 0x02, 0x05, 0x01,
    0x09, 0x30, 0x09, 0x31, 0x16, 0x01, 0x80, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x02, 0x81, 0x06, 0x09, 0x38, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06, 0xC0, 0xC0, 0x00,
];

fn rnd() -> [u8; 32] {
    std::thread_local!(static N: Cell<u64> = const { Cell::new(7) });
    core::array::from_fn(|_| {
        N.set(N.get().wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407));
        (N.get() >> 40) as u8
    })
}

fn n16() -> [u8; 16] {
    rnd()[..16].try_into().unwrap()
}

#[derive(Default)]
struct Peer {
    addr: [u8; 6],
    kind: u8,
    adv: Vec<u8>,
    map: Vec<u8>,
    io: u8,
    modern: bool,
    /// Numero scritto da chi la usa: aggiunto a quello giusto.
    slip: u32,
    irk: Option<[u8; 16]>,
    id: ([u8; 6], u8),
    /// Chi è (0x2A50), e ciò che gli si scrive senza aspettare risposta.
    pnp: Option<[u8; 7]>,
    told: Vec<Vec<u8>>,
    /// Annuncia, si collega.
    awake: bool,
    // Abbinamento.
    pair: Option<Pair>,
    his: Option<([u8; 32], [u8; 32])>,
    req: [u8; 7],
    res: [u8; 7],
    code: u32,
    round: u32,
    conf: [u8; 16],
    na: [u8; 16],
    nb: [u8; 16],
    ltk: Option<[u8; 26]>,
    stk: Option<[u8; 16]>,
    crypt: bool,
    switches: Vec<u16>,
}

struct World {
    h: Host,
    p: Peer,
    now: u64,
    events: VecDeque<Vec<u8>>,
    scan: Option<bool>,
    active: bool,
    up: bool,
    part: Vec<u8>,
    trying: Option<[u8; 6]>,
    inquiries: usize,
}

fn full(k: u8, a: [u8; 6]) -> [u8; 7] {
    let mut o = [k; 7];
    o[1..].copy_from_slice(&rev(a));
    o
}

impl World {
    fn new(p: Peer, bonds: Vec<Bond>) -> World {
        let mut i = Init::default();
        (i.addr, i.acl) = (ME, (27, 4));
        World { h: Host::new(&i, rnd, bonds), p, now: 0, events: VecDeque::new(), scan: None, active: false, up: false, part: Vec::new(), trying: None, inquiries: 0 }
    }

    fn ev(&mut self, code: u8, p: &[u8]) {
        let mut v = vec![code, p.len() as u8];
        v.extend_from_slice(p);
        self.events.push_back(v);
    }

    /// Un messaggio dal dispositivo, a pezzi da 27 byte.
    fn say(&mut self, cid: u16, m: &[u8]) {
        let mut p = (m.len() as u16).to_le_bytes().to_vec();
        p.extend_from_slice(&cid.to_le_bytes());
        p.extend_from_slice(m);
        for (i, x) in p.chunks(27).enumerate() {
            let mut a = (0x40 | if i == 0 { 2u16 << 12 } else { 1 << 12 }).to_le_bytes().to_vec();
            a.extend_from_slice(&(x.len() as u16).to_le_bytes());
            a.extend_from_slice(x);
            self.h.acl(&a);
        }
    }

    fn drop_link(&mut self, reason: u8) {
        self.up = false;
        self.ev(0x05, &[0, 0x40, 0, reason]);
    }

    fn command(&mut self, c: &[u8]) {
        let (op, p) = (u16::from_le_bytes([c[0], c[1]]), &c[3..]);
        assert_eq!(p.len(), c[2] as usize);
        let status = matches!(op, op::LE_CREATE_CONNECTION | op::LE_START_ENCRYPTION | op::DISCONNECT | op::INQUIRY | op::LE_CONNECTION_UPDATE);
        let [a, b] = op.to_le_bytes();
        if status { self.ev(0x0F, &[0, 1, a, b]) } else { self.ev(0x0E, &[1, a, b, 0]) }
        match op {
            op::LE_SET_SCAN_PARAMS => {
                assert_eq!(self.scan, None, "parametri a ricerca accesa");
                self.active = p[0] == 1;
            }
            op::LE_SET_SCAN_ENABLE => {
                assert_ne!(self.scan.is_some(), p[0] == 1, "ricerca due volte");
                self.scan = (p[0] == 1).then_some(self.active);
            }
            op::INQUIRY => {
                self.inquiries += 1;
                let mut e = vec![1, 9, 9, 9, 9, 9, 9, 1, 0, 0x04, 0x04, 0x24, 0, 0, 0xC0, 6, 9, b'C', b'a', b's', b's', b'e'];
                e.push(0);
                self.ev(0x2F, &e);
                self.ev(0x01, &[0]);
            }
            op::LE_CREATE_CONNECTION => {
                assert!(self.scan.is_none() && !self.up && self.trying.is_none());
                assert_eq!(p.len(), 25);
                self.trying = Some(p[6..12].try_into().unwrap());
            }
            op::LE_CREATE_CANCEL => {
                self.trying = None;
                self.ev(0x3E, &[&[1, 2][..], &[0; 17]].concat());
            }
            op::LE_START_ENCRYPTION => {
                let k: [u8; 26] = p[2..].try_into().unwrap();
                let first = self.p.stk.take().map(|s| [&[0; 10][..], &s].concat());
                let ok = first.as_deref() == Some(&k[..]) || self.p.ltk == Some(k);
                self.p.crypt = ok;
                self.ev(0x08, &[if ok { 0 } else { 6 }, 0x40, 0, ok as u8]);
                if first.is_some() && ok {
                    self.keys();
                }
            }
            op::DISCONNECT if self.up => self.drop_link(0x16),
            _ => {}
        }
    }

    /// Dopo la cifratura, le chiavi: nel modo vecchio anche quella per dopo.
    fn keys(&mut self) {
        if !self.p.modern {
            let k = [&[8, 7, 6, 5, 4, 3, 2, 1, 0x34, 0x12][..], &n16()].concat();
            self.say(6, &[&[6][..], &k[10..]].concat());
            self.say(6, &[&[7][..], &k[8..10], &k[..8]].concat());
            self.p.ltk = Some(k.try_into().unwrap());
        }
        if let Some(irk) = self.p.irk {
            self.say(6, &[&[8][..], &irk].concat());
            self.say(6, &[&[9, self.p.id.1][..], &self.p.id.0].concat());
        }
    }

    fn smp(&mut self, m: &[u8]) {
        let (ia, ra) = (full(0, ME), full(self.p.kind, self.p.addr));
        let b16 = |m: &[u8]| -> [u8; 16] { rev(m[1..17].try_into().unwrap()) };
        // Il numero lo dice la schermata; chi scrive può sbagliare.
        if let Some(Step::Type(n) | Step::Compare(n)) = self.h.pairing.as_ref().map(|p| p.step) {
            self.p.code = n + self.p.slip;
        }
        let typed = self.p.io == 2;
        let bit = if typed { 0x80 | (self.p.code >> self.p.round & 1) as u8 } else { 0 };
        let mut tk = [0; 16];
        if typed {
            tk[12..].copy_from_slice(&self.p.code.to_be_bytes());
        }
        let (r, q) = (self.p.res, self.p.req);
        match m[0] {
            1 => {
                self.p.req = m.try_into().unwrap();
                self.p.res = [2, self.p.io, 0, if self.p.modern { 0x0D } else { 5 }, 16, 0, 1 | (self.p.irk.is_some() as u8) << 1];
                self.p.round = 0;
                let r = self.p.res;
                self.say(6, &r);
            }
            0x0C => {
                let me = Pair::new(rnd()).unwrap();
                self.p.his = Some((core::array::from_fn(|i| m[32 - i]), core::array::from_fn(|i| m[64 - i])));
                self.say(6, &[&[0x0C][..], &rev(me.x), &rev(me.y)].concat());
                self.p.pair = Some(me);
                self.p.nb = n16();
                if !typed {
                    let c = smp::f4(&self.p.pair.as_ref().unwrap().x, &self.p.his.unwrap().0, &self.p.nb, 0);
                    self.say(6, &[&[3][..], &rev(c)].concat());
                }
            }
            3 => {
                self.p.conf = b16(m);
                self.p.nb = n16();
                let c = match &self.p.pair {
                    Some(p) if self.p.modern => smp::f4(&p.x, &self.p.his.unwrap().0, &self.p.nb, bit),
                    _ => smp::c1(&tk, &self.p.nb, &rev(q), &rev(r), &ia, &ra),
                };
                self.say(6, &[&[3][..], &rev(c)].concat());
            }
            4 => {
                self.p.na = b16(m);
                let good = match &self.p.pair {
                    Some(p) if self.p.modern => !typed || smp::f4(&self.p.his.unwrap().0, &p.x, &self.p.na, bit) == self.p.conf,
                    _ => smp::c1(&tk, &self.p.na, &rev(q), &rev(r), &ia, &ra) == self.p.conf,
                };
                if !good {
                    return self.say(6, &[5, 4]);
                }
                let nb = rev(self.p.nb);
                self.say(6, &[&[4][..], &nb].concat());
                self.p.round += 1;
                if !self.p.modern {
                    self.p.stk = Some(rev(smp::s1(&tk, &self.p.nb, &self.p.na)));
                }
            }
            0x0D => {
                let (x, y) = self.p.his.unwrap();
                let w = self.p.pair.as_ref().unwrap().shared(&x, &y).unwrap();
                let (mac, ltk) = smp::f5(&w, &self.p.na, &self.p.nb, &ia, &ra);
                let e = smp::f6(&mac, &self.p.na, &self.p.nb, &tk, &[q[3], q[2], q[1]], &ia, &ra);
                assert_eq!(e, b16(m));
                let e = smp::f6(&mac, &self.p.nb, &self.p.na, &tk, &[r[3], r[2], r[1]], &ra, &ia);
                self.say(6, &[&[0x0D][..], &rev(e)].concat());
                self.p.stk = Some(rev(ltk));
                self.p.ltk = Some([&[0; 10][..], &rev(ltk)].concat().try_into().unwrap());
            }
            5 => {}
            x => panic!("SMP {x:x}"),
        }
    }

    /// Attributi: servizio HID 10-19: mappa 12, rapporto d'ingresso 15 (16 interruttore, 17 chi è), uscita 19-20.
    fn att(&mut self, m: &[u8]) {
        assert!(self.p.crypt, "GATT senza cifratura");
        let g = |i: usize| u16::from_le_bytes([m[i], m[i + 1]]);
        let id = self.p.map[7..].starts_with(&[1]) as u8 & (self.p.map[6] == 0x85) as u8;
        let r = match m[0] {
            2 => vec![3, 60, 0],
            6 if g(1) <= 10 => vec![7, 10, 0, 20, 0],
            8 if m[5..] == [3, 0x28] && g(1) <= 11 => vec![9, 7, 11, 0, 2, 12, 0, 0x4B, 0x2A, 14, 0, 0x12, 15, 0, 0x4D, 0x2A],
            8 if m[5..] == [3, 0x28] && g(1) <= 18 => vec![9, 7, 18, 0, 0x0A, 19, 0, 0x4D, 0x2A],
            8 if m[5..] == [0x19, 0x2A] => vec![9, 3, 40, 0, 77],
            8 if m[5..] == [0, 0x2A] => [&[9, 9, 3, 0][..], b"Senza n"].concat(),
            4 if g(1) == 16 => vec![5, 1, 16, 0, 2, 0x29, 17, 0, 8, 0x29],
            4 if g(1) == 20 => vec![5, 1, 20, 0, 8, 0x29],
            0x0A if g(1) == 12 => [&[0x0B][..], &self.p.map[..self.p.map.len().min(59)]].concat(),
            0x0C if g(1) == 12 => [&[0x0D][..], &self.p.map[(g(3) as usize).min(self.p.map.len())..]].concat(),
            0x0A if g(1) == 17 => vec![0x0B, id, 1],
            0x0A if g(1) == 20 => vec![0x0B, if self.p.pnp.is_some() { 3 } else { 1 }, 2],
            8 if m[5..] == [0x50, 0x2A] && self.p.pnp.is_some() => [&[9, 9, 50, 0][..], &self.p.pnp.unwrap()].concat(),
            0x52 => return self.p.told.push(m[1..].to_vec()),
            0x12 => {
                self.p.switches.push(g(1));
                vec![0x13]
            }
            0x1E => return,
            op => vec![1, op, m[1], m[2], 0x0A],
        };
        self.say(4, &r);
    }

    fn turn(&mut self) {
        self.now += 10;
        // Annunci: attiva o in ascolto, solo con la ricerca accesa.
        if self.p.awake && !self.up && self.now % 100 == 0 {
            if self.scan.is_some() {
                let (k, a) = (self.p.kind, self.p.addr);
                let adv = self.p.adv.clone();
                self.ev(0x3E, &[&[2, 1, 0, k][..], &a, &[adv.len() as u8], &adv, &[0xC4]].concat());
                self.ev(0x3E, &[&[2, 1, 4, k][..], &a, &[6, 5, 9], b"Tast", &[0xC4]].concat());
            }
            if self.trying.take_if(|a| *a == self.p.addr).is_some() {
                (self.up, self.p.crypt) = (true, false);
                let (k, a) = (self.p.kind, self.p.addr);
                self.ev(0x3E, &[&[1, 0, 0x40, 0, 0, k][..], &a, &[0; 7]].concat());
            }
        }
        for _ in 0..200 {
            while let Some(e) = self.events.pop_front() {
                self.h.event(&e);
            }
            self.h.tick(self.now);
            let Some(o) = self.h.out() else { break };
            match o {
                Out::Command(c) => self.command(&c),
                Out::Data(d) => {
                    assert!(d.len() <= 31 && d[0] == 0x40);
                    self.ev(0x13, &[1, 0x40, 0, 1, 0]);
                    if d[1] >> 4 == 0 {
                        self.part.clear();
                    }
                    self.part.extend_from_slice(&d[4..]);
                    let m = self.part.clone();
                    if m.len() == 4 + u16::from_le_bytes([m[0], m[1]]) as usize && self.up {
                        match m[2] {
                            4 => self.att(&m[4..]),
                            6 => self.smp(&m[4..]),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    fn until(&mut self, what: &str, mut f: impl FnMut(&mut World) -> bool) {
        for _ in 0..9000 {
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

    /// Cerca, trova e abbina: dà l'ultimo passo.
    fn pair(&mut self) -> Step {
        self.h.search();
        self.until("trovata", |w| w.h.near.iter().any(|n| n.name == "Tast"));
        let a = self.p.addr;
        self.h.pair(&a);
        self.until("abbinata", |w| matches!(w.step(), Some(Step::Done | Step::Failed(_) | Step::Compare(_))));
        self.step().unwrap()
    }
}

fn keyboard() -> Peer {
    Peer { addr: [0xA1, 2, 3, 4, 5, 0xC6], kind: 1, adv: vec![3, 3, 0x12, 0x18, 3, 0x19, 0xC1, 3], map: KBD_MAP.to_vec(), io: 2, modern: true, awake: true, ..Default::default() }
}

fn mouse() -> Peer {
    Peer { addr: [0xB1, 2, 3, 4, 5, 0x46], map: MOUSE_MAP[..54].to_vec(), io: 3, irk: Some(core::array::from_fn(|i| i as u8)), id: ([7; 6], 0), adv: vec![3, 3, 0x12, 0x18], ..keyboard() }
}

#[test]
fn tastiera_con_codice() {
    let mut w = World::new(keyboard(), Vec::new());
    w.h.search();
    w.until("ricerca finita", |w| !w.h.searching());
    let n = &w.h.near;
    assert_eq!((n.len(), n[0].what, n[1].le, n[1].name.as_str(), w.inquiries), (2, What::Keyboard, false, "Casse", 1));
    assert_eq!(w.pair(), Step::Done);
    let b = w.h.bonds()[0].clone();
    assert_eq!((b.addr, b.what, w.h.state(&b.addr)), (w.p.addr, What::Keyboard, (true, Some(77))));
    assert_eq!(w.p.switches, [16]);
    // Ctrl+A, poi il collegamento cade con il tasto giù.
    w.say(4, &[0x1B, 15, 0, 1, 0, 4, 0, 0, 0, 0, 0]);
    w.turn();
    assert_eq!(w.h.input.drain(..).collect::<Vec<_>>(), [Input::Keys([1, 0, 4, 0, 0, 0, 0, 0])]);
    w.p.awake = false;
    w.drop_link(8);
    w.turn();
    assert_eq!(w.h.input.pop_front(), Some(Input::Keys([0; 8])));
    // Si risveglia: torna da sola, senza ricerca né codice; anche dopo un riavvio, dalla riga salvata.
    w.p.awake = true;
    w.until("tornata", |w| w.h.state(&w.p.addr).0);
    assert!(w.h.changed() && !w.h.changed());
    let l = b.line();
    assert!(Bond::parse(&l) == Some(b) && Bond::parse(&l[..40]).is_none() && Bond::parse("").is_none());
    let mut w = World::new(Peer { ltk: w.p.ltk, ..keyboard() }, vec![Bond::parse(&l).unwrap()]);
    w.until("dopo il riavvio", |w| w.h.state(&w.p.addr).0);
    // Spento: lascia tutti e tace; riacceso torna. Dimenticata: non torna più.
    w.h.power(false);
    w.until("spento", |w| w.h.quiet() && !w.up && w.scan.is_none());
    w.h.power(true);
    w.until("riacceso", |w| w.h.state(&w.p.addr).0);
    let a = w.p.addr;
    w.h.forget(&a);
    w.until("dimenticata", |w| w.h.quiet() && !w.up);
    assert!(w.h.bonds().is_empty() && w.h.changed());
}

#[test]
fn controller_xbox() {
    use haiku_gamepad::btn::*;
    // Rapporto 1: due leve da 8 bit, croce, quindici pulsanti.
    let map = [
        0x05, 1, 0x09, 5, 0xA1, 1, 0x85, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 2, 0x81, 2, 0x09, 0x39, 0x15, 1, 0x25, 8, 0x75, 4, 0x95, 1, 0x81, 0x42, 0x05, 9, 0x19, 1, 0x29,
        15, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 15, 0x81, 2, 0x95, 5, 0x81, 3, 0xC0,
    ];
    let p = Peer { map: map.to_vec(), adv: vec![3, 3, 0x12, 0x18, 3, 0x19, 0xC4, 3], pnp: Some([2, 0x5E, 4, 0x13, 0x0B, 9, 5]), ..mouse() };
    let mut w = World::new(p, vec![]);
    assert_eq!(w.pair(), Step::Done);
    assert_eq!(w.h.bonds()[0].what, What::Gamepad);
    // Leva a destra e il primo pulsante, senza il numero del rapporto.
    w.say(4, &[0x1B, 15, 0, 255, 128, 0x10, 0, 0]);
    w.turn();
    let mut seen = vec![];
    w.h.pads(|_, g| {
        seen.push((g.kind.name(), g.pad.buttons, g.pad.lx));
        g.rumble(65535, 0);
    });
    assert_eq!(seen, [("Xbox", A, 32767)]);
    assert!(w.h.input.is_empty());
    // Il rapporto 3 si scrive al suo attributo.
    w.until("vibra", |w| !w.p.told.is_empty());
    assert_eq!(w.p.told[0], [19, 0, 3, 0, 0, 100, 0, 255, 0, 255]);
}

#[test]
fn mouse_che_cambia_indirizzo() {
    for modern in [true, false] {
        let mut w = World::new(Peer { modern, ..mouse() }, Vec::new());
        assert_eq!(w.pair(), Step::Done);
        let b = &w.h.bonds()[0];
        assert_eq!((b.addr, b.kind, b.what), ([7; 6], 0, What::Mouse));
        w.say(4, &[0x1B, 15, 0, 1, 0x2C, 1, 0xFE, 0xFF, 1]);
        w.turn();
        let got: Vec<_> = w.h.input.drain(..).collect();
        assert_eq!(got, [Input::Mouse([1, 127, 0xFE, 1, 0, 0, 0, 0]), Input::Mouse([1, 127, 0, 0, 0, 0, 0, 0]), Input::Mouse([1, 46, 0, 0, 0, 0, 0, 0])]);
        // Nuovo indirizzo, ma la chiave dice che è lui; uno qualunque no.
        w.p.awake = false;
        w.drop_link(8);
        w.turn();
        w.p.addr = [1, 1, 1, 9, 9, 0x49];
        w.p.awake = true;
        for _ in 0..300 {
            w.turn();
        }
        assert!(!w.up);
        let h = smp::ah(&rev(w.p.irk.unwrap()), [0x49, 9, 9]);
        w.p.addr = [h[2], h[1], h[0], 9, 9, 0x49];
        w.until("tornato", |w| w.h.state(&[7; 6]).0);
    }
}

#[test]
fn codice_sbagliato_e_confronto() {
    for modern in [true, false] {
        let mut w = World::new(Peer { slip: 1, modern, ..keyboard() }, Vec::new());
        assert_eq!(w.pair(), Step::Failed("il codice non è giusto"));
        w.until("lasciata", |w| !w.up);
        assert!(w.h.bonds().is_empty());
    }
    for yes in [true, false] {
        let mut w = World::new(Peer { io: 1, ..keyboard() }, Vec::new());
        assert!(matches!(w.pair(), Step::Compare(n) if n < 1_000_000));
        w.h.answer(yes);
        w.until("risposto", |w| matches!(w.step(), Some(Step::Done | Step::Failed(_))));
        assert_eq!((w.step() == Some(Step::Done), w.h.bonds().len()), (yes, yes as usize));
    }
}

#[test]
fn guasti() {
    // Ha dimenticato la chiave: non si insiste, e la ricerca la fa abbinare di nuovo.
    let mut w = World::new(keyboard(), Vec::new());
    assert_eq!(w.pair(), Step::Done);
    let (a, b) = (w.p.addr, w.h.bonds().to_vec());
    let mut w = World::new(keyboard(), b.clone());
    w.until("ha dimenticato", |w| w.h.stale(&a) && !w.up);
    assert_eq!(w.pair(), Step::Done);
    assert!(!w.h.stale(&a) && w.h.bonds().len() == 1);
    // Sparita prima di collegarsi.
    let mut w = World::new(keyboard(), Vec::new());
    w.h.search();
    w.until("trovata", |w| !w.h.near.is_empty());
    w.p.awake = false;
    w.h.pair(&a);
    w.until("sparita", |w| matches!(w.step(), Some(Step::Failed(_))));
    w.until("radio ferma", |w| w.h.quiet() && w.trying.is_none());
    // Un abbinamento chiesto mentre si torna da un'altra: prima si lascia quella.
    let mut w = World::new(keyboard(), Vec::new());
    w.h.search();
    w.until("trovata", |w| !w.h.near.is_empty());
    w.h.pair(&a);
    w.until("ci prova", |w| w.trying.is_some() || w.up);
    w.h.answer(false);
    w.until("annullato", |w| w.h.quiet() && !w.up);
    assert_eq!(w.step(), None);
    // Dati a caso: nessun panico.
    let mut w = World::new(keyboard(), Vec::new());
    assert_eq!(w.pair(), Step::Done);
    for _ in 0..3000 {
        let r = rnd();
        let cid = [4, 5, 6][r[0] as usize % 3];
        let m = r[2..3 + r[1] as usize % 29].to_vec();
        w.say(cid, &m);
        w.h.acl(&r[..r[1] as usize % 32]);
        let mut e = r;
        e[1] = 30;
        w.h.event(&e);
        w.now += 10;
        w.h.tick(w.now);
        w.h.out();
    }
}
