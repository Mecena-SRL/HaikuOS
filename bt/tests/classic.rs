//! Un controller e una cuffia classica simulati: ricerca, abbinamento, canali, suono, tasti, volume.
use haiku_bt::host::*;
use haiku_bt::*;
use std::collections::VecDeque;

const ME: [u8; 6] = [1, 2, 3, 4, 5, 6];
const HIM: [u8; 6] = [0xC1, 2, 3, 4, 5, 0x20];
const H: u16 = 0x0B;
/// SBC: che cosa legge la cuffia (tutto, fino a 53 bit) e che cosa ci si aspetta di scegliere.
const CAN: [u8; 4] = [0xFF, 0xFF, 2, 53];
const PICK: [u8; 4] = [0x21, 0x15, 53, 53];

fn rnd() -> [u8; 32] {
    [7; 32]
}

/// Com'è fatta la cuffia: di suo, di quelle comuni.
#[derive(Clone)]
struct Kind {
    /// Schermo: 3 niente, 1 col numero.
    io: u8,
    /// Di prima del 2007: codice 0000, e capacità chieste alla vecchia.
    old: bool,
    /// Il nome non lo dice subito.
    shy: bool,
    key: Option<[u8; 16]>,
    key_size: u8,
    can: [u8; 4],
    /// Sa prendere il volume da qui.
    volume: bool,
    /// Uscita già presa da un altro.
    busy: bool,
    /// Non dice che cos'è: lo si scopre dai servizi.
    vague: bool,
}

impl Default for Kind {
    fn default() -> Kind {
        Kind { io: 3, old: false, shy: false, key: None, key_size: 16, can: CAN, volume: true, busy: false, vague: false }
    }
}

struct Chan {
    psm: u16,
    /// Da lui, e da noi.
    his: u16,
    ours: u16,
    ok: (bool, bool),
}

struct World {
    h: Host,
    flow: Flow,
    k: Kind,
    now: u64,
    awake: bool,
    up: bool,
    crypt: bool,
    listens: bool,
    events: VecDeque<Vec<u8>>,
    /// Collegamento chiesto, e fino a quando si prova.
    paging: Option<u64>,
    chans: Vec<Chan>,
    part: Vec<u8>,
    id: u8,
    log: Vec<&'static str>,
    set: Option<[u8; 4]>,
    /// Risposte ai suoi comandi AVDTP, e messaggi AVRCP arrivati.
    replies: Vec<Vec<u8>>,
    keys: Vec<Vec<u8>>,
    vol: u8,
    /// Etichetta di chi vuole sapere del volume.
    told: Option<u8>,
    pairings: usize,
}

fn le(w: &[u16]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn at(m: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([m[i], m[i + 1]])
}

impl World {
    fn new(k: Kind, bonds: Vec<Bond>) -> World {
        let mut i = Init::default();
        (i.addr, i.acl, i.le_acl) = (ME, (310, 4), Some((27, 2)));
        World {
            h: Host::new(&i, rnd, bonds), flow: Flow::new(&i), k, now: 0, awake: true, up: false, crypt: false, listens: false, events: VecDeque::new(), paging: None, chans: Vec::new(),
            part: Vec::new(), id: 0, log: Vec::new(), set: None, replies: Vec::new(), keys: Vec::new(), vol: 64, told: None, pairings: 0,
        }
    }

    fn ev(&mut self, code: u8, p: &[&[u8]]) {
        let p = p.concat();
        self.events.push_back([&[code, p.len() as u8][..], &p].concat());
    }

    fn connected(&mut self) {
        (self.up, self.crypt, self.log) = (true, false, Vec::new());
        self.chans.clear();
        self.ev(3, &[&[0], &H.to_le_bytes(), &HIM, &[1, 0]]);
    }

    /// La cuffia se ne va, o la si spegne.
    fn leave(&mut self) {
        self.up = false;
        self.chans.clear();
        self.ev(5, &[&[0], &H.to_le_bytes(), &[0x13]]);
    }

    fn call(&mut self) {
        assert!(self.listens, "nessuno ascolta");
        self.ev(4, &[&HIM, &[4, 4, 0x24, 1]]);
    }

    fn command(&mut self, c: &[u8]) {
        let (op, p) = (at(c, 0), c[3..].to_vec());
        assert_eq!(p.len(), c[2] as usize);
        let o = op.to_le_bytes();
        if matches!(op, op::INQUIRY | op::REMOTE_NAME | op::CREATE_CONNECTION | op::ACCEPT_CONNECTION | op::REJECT_CONNECTION | op::AUTHENTICATE | op::ENCRYPT | op::DISCONNECT) {
            self.ev(0x0F, &[&[0, 1], &o]);
        } else if op == op::READ_KEY_SIZE {
            self.ev(0x0E, &[&[1], &o, &[0], &p, &[self.k.key_size]]);
        } else {
            self.ev(0x0E, &[&[1], &o, &[0]]);
        }
        match op {
            op::INQUIRY => {
                let (dev, name) = ([&HIM[..], &[1, 0, 0x04, 0x04, 0x24, 0, 0, 0xC0]].concat(), [&[3, 3, 0x0B, 0x11, 7, 9][..], b"Cuffia"].concat());
                if self.k.vague {
                    let dev = [&HIM[..], &[1, 0, 0, 0x1F, 0, 0, 0, 0xC0]].concat();
                    self.ev(0x2F, &[&[1], &dev, &[7, 9], b"Cuffia", &[0]]);
                } else if self.k.shy { self.ev(0x22, &[&[1], &dev]) } else { self.ev(0x2F, &[&[1], &dev, &name, &[0]]) }
                self.ev(1, &[&[0]]);
            }
            op::REMOTE_NAME => self.ev(7, &[&[0], &HIM, b"Cuffia", &[0; 30]]),
            op::WRITE_SCAN_ENABLE => self.listens = p[0] == 2,
            op::CREATE_CONNECTION => {
                assert_eq!((&p[..6], p.len()), (&HIM[..], 13));
                self.paging = Some(self.now + 5_000);
            }
            op::CREATE_CONNECTION_CANCEL => {
                self.paging = None;
                self.ev(3, &[&[2], &[0, 0], &HIM, &[1, 0]]);
            }
            op::ACCEPT_CONNECTION => self.connected(),
            op::REJECT_CONNECTION => self.ev(3, &[&[0x0F], &[0, 0], &HIM, &[1, 0]]),
            op::AUTHENTICATE => self.ev(0x17, &[&HIM]),
            op::LINK_KEY_REPLY => {
                let st = match self.k.key {
                    Some(k) if k == p[6..] => 0,
                    Some(_) => 5,
                    None => 6,
                };
                self.ev(6, &[&[st], &H.to_le_bytes()]);
            }
            op::LINK_KEY_NONE => self.ev(if self.k.old { 0x16 } else { 0x31 }, &[&HIM]),
            op::PIN_REPLY => {
                assert_eq!(&p[6..11], b"\x040000");
                self.paired();
            }
            op::IO_REPLY => {
                assert_eq!(p[6..], [1, 0, 5]);
                self.ev(0x32, &[&HIM, &[self.k.io, 0, 4]]);
                self.ev(0x33, &[&HIM, &123_456u32.to_le_bytes()]);
            }
            op::CONFIRM => self.paired(),
            op::CONFIRM_NONE | op::PIN_NONE | op::IO_NONE => self.ev(6, &[&[5], &H.to_le_bytes()]),
            op::ENCRYPT => {
                self.crypt = true;
                self.ev(8, &[&[0], &H.to_le_bytes(), &[1]]);
            }
            op::DISCONNECT => self.leave(),
            _ => {}
        }
    }

    fn paired(&mut self) {
        self.pairings += 1;
        let k = [self.pairings as u8; 16];
        self.k.key = Some(k);
        self.ev(0x18, &[&HIM, &k, &[4]]);
        self.ev(6, &[&[0], &H.to_le_bytes()]);
    }

    /// Un messaggio dalla cuffia sul nostro canale `cid`, in due pezzi.
    fn say(&mut self, cid: u16, m: &[u8]) {
        let p = [&(m.len() as u16).to_le_bytes(), &cid.to_le_bytes(), m].concat();
        for (i, x) in p.chunks(p.len().div_ceil(2)).enumerate() {
            self.h.acl(&[&(H | if i == 0 { 2 } else { 1 } << 12).to_le_bytes(), &(x.len() as u16).to_le_bytes(), x].concat());
        }
    }

    fn signal(&mut self, code: u8, id: u8, d: &[u8]) {
        self.say(1, &[&[code, id], &(d.len() as u16).to_le_bytes()[..], d].concat());
    }

    /// La cuffia apre un canale.
    fn open(&mut self, psm: u16) {
        self.id += 1;
        let his = 0x70 + self.id as u16;
        self.chans.push(Chan { psm, his, ours: 0, ok: (false, false) });
        self.signal(2, self.id, &le(&[psm, his]));
        self.settle();
    }

    fn chan(&self, psm: u16, n: usize) -> Option<&Chan> {
        self.chans.iter().filter(|c| c.psm == psm && c.ok == (true, true)).nth(n)
    }

    /// Manda sul canale `n` di `psm`, e lascia che ci si risponda.
    fn on(&mut self, psm: u16, m: &[u8]) {
        let c = self.chan(psm, 0).expect("canale").ours;
        self.say(c, m);
        self.settle();
    }

    fn signals(&mut self, m: &[u8]) {
        let (code, id, d) = (m[0], m[1], m[4..].to_vec());
        assert_eq!(at(m, 2) as usize, d.len());
        let config = |w: &mut World, ours: u16| w.signal(4, 99, &[&le(&[ours, 0])[..], &[1, 2], &le(&[895])].concat());
        match code {
            2 => {
                assert!(self.crypt, "canale prima della cifratura");
                self.id += 1;
                let (psm, ours, his) = (at(&d, 0), at(&d, 2), 0x70 + self.id as u16);
                self.chans.push(Chan { psm, his, ours, ok: (false, false) });
                self.signal(3, id, &le(&[0, ours, 1, 2]));
                self.signal(3, id, &le(&[his, ours, 0, 0]));
                config(self, ours);
            }
            3 => {
                let (ours, his, result) = (at(&d, 0), at(&d, 2), at(&d, 4));
                if result == 0 {
                    self.chans.iter_mut().find(|c| c.his == his).unwrap().ours = ours;
                    config(self, ours);
                } else if result > 1 {
                    self.chans.retain(|c| c.his != his);
                    self.log.push("rifiutato");
                }
            }
            4 => {
                assert_eq!(d[4..], [1, 2, 0xA0, 2]);
                let c = self.chans.iter_mut().find(|c| c.his == at(&d, 0)).unwrap();
                c.ok.0 = true;
                let ours = c.ours;
                self.signal(5, id, &le(&[ours, 0, 0]));
            }
            5 => {
                assert_eq!(at(&d, 4), 0);
                self.chans.iter_mut().find(|c| c.his == at(&d, 0)).unwrap().ok.1 = true;
            }
            6 => {
                self.signal(7, id, &d);
                self.chans.retain(|c| c.his != at(&d, 0));
            }
            _ => {}
        }
    }

    fn avdtp(&mut self, ours: u16, m: &[u8]) {
        if m[0] & 3 != 0 {
            return self.replies.push(m.to_vec());
        }
        let (h, p) = (m[0], &m[2..]);
        let yes = |d: &[u8]| [&[h | 2, m[1]], d].concat();
        let r = match m[1] {
            // Un'uscita che non legge SBC, poi quella buona.
            1 => yes(&[1 << 2, 8, 2 << 2 | (self.k.busy as u8) << 1, 8]),
            12 if self.k.old => vec![h | 1, 12],
            2 | 12 if p[0] >> 2 == 1 => yes(&[1, 0, 7, 8, 0, 2, 0x80, 1, 0x8C, 0x84, 0xE2, 0]),
            2 | 12 => yes(&[&[1, 0, 7, 6, 0, 0], &self.k.can[..], &[8, 0][..if m[1] == 12 { 2 } else { 0 }]].concat()),
            3 => {
                assert_eq!(p[..8], [2 << 2, 1 << 2, 1, 0, 7, 6, 0, 0]);
                self.set = Some(p[8..12].try_into().unwrap());
                assert_eq!(p.len(), if self.k.old { 12 } else { 14 });
                yes(&[])
            }
            6 | 7 | 9 => {
                assert_eq!(p, [if self.log.contains(&"suo") { 3 << 2 } else { 2 << 2 }]);
                self.log.push(["apri", "suona", "", "ferma"][m[1] as usize - 6]);
                yes(&[])
            }
            _ => panic!("{m:?}"),
        };
        self.say(ours, &r);
        if m[1] == 6 && !self.k.old {
            // 180 ms, in decimi.
            self.say(ours, &[0x50, 13, 1 << 2, 7, 8]);
        }
    }

    fn avctp(&mut self, ours: u16, m: &[u8]) {
        assert_eq!(m[1..3], [0x11, 0x0E]);
        let r = |kind: u8, d: &[u8]| [&[m[0] | 2, 0x11, 0x0E, kind, 0x48, 0, 0, 0x19, 0x58], d].concat();
        match (m[0] & 2, m.get(9)) {
            (0, Some(0x10)) if self.k.volume => self.say(ours, &r(0x0C, &[0x10, 0, 0, 3, 3, 1, 0x0D])),
            (0, Some(0x10)) => self.say(ours, &r(0x0A, &[0x10, 0, 0, 1, 0])),
            (0, Some(0x31)) => {
                assert_eq!((m[3], m[13]), (3, 0x0D));
                self.told = Some(m[0]);
                self.say(ours, &r(0x0F, &[0x31, 0, 0, 2, 0x0D, self.vol]));
            }
            (0, Some(0x50)) => {
                self.vol = m[13];
                self.say(ours, &r(9, &[0x50, 0, 0, 1, m[13]]));
            }
            (2, _) => self.keys.push(m[3..].to_vec()),
            _ => panic!("{m:?}"),
        }
    }

    fn turn(&mut self) {
        self.now += 10;
        if let Some(t) = self.paging {
            if self.awake || self.now >= t {
                self.paging = None;
                if self.awake { self.connected() } else { self.ev(3, &[&[4], &[0, 0], &HIM, &[1, 0]]) }
            }
        }
        self.settle();
    }

    fn settle(&mut self) {
        for _ in 0..200 {
            while let Some(e) = self.events.pop_front() {
                if !self.flow.event(&e) {
                    self.h.event(&e);
                }
            }
            self.h.tick(self.now);
            let Some(o) = self.h.out() else { break };
            match o {
                Out::Command(c) => self.command(&c),
                Out::Data(d) => {
                    assert!(d.len() <= 314);
                    if self.flow.take(&d) != Some(true) || !self.up {
                        continue;
                    }
                    self.ev(0x13, &[&[1], &H.to_le_bytes(), &[1, 0]]);
                    let a = at(&d, 0);
                    assert_eq!((a & 0xFFF, a >> 12), (H, if self.part.is_empty() { 2 } else { 1 }));
                    self.part.extend_from_slice(&d[4..]);
                    if self.part.len() < 4 + at(&self.part, 0) as usize {
                        continue;
                    }
                    let m = std::mem::take(&mut self.part);
                    let cid = at(&m, 2);
                    if cid == 1 {
                        self.signals(&m[4..]);
                        continue;
                    }
                    let c = self.chans.iter().find(|c| c.his == cid).expect("canale che non c'è");
                    let (psm, ours) = (c.psm, c.ours);
                    match psm {
                        0x19 => self.avdtp(ours, &m[4..]),
                        0x17 => self.avctp(ours, &m[4..]),
                        1 if self.k.vague => {
                            // Il servizio «uscita audio» sì, gli altri no.
                            let m = &m[4..];
                            let list: &[u8] = if m.windows(3).any(|x| x == [0x19, 0x11, 0x0B]) { &[0x35, 10, 0x35, 8, 9, 0, 1, 0x35, 3, 0x19, 0x11, 0x0B] } else { &[0x35, 0] };
                            let n = list.len() as u8;
                            self.say(ours, &[&[7, m[1], m[2], 0, n + 3, 0, n], list, &[0]].concat());
                        }
                        _ => self.replies.push(m[4..].to_vec()),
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
        panic!("{what}: {:?} {:?} {:?}", self.h.pairing, self.h.near, self.log);
    }

    fn step(&self) -> Option<Step> {
        self.h.pairing.as_ref().map(|p| p.step)
    }

    fn pair(&mut self) -> Step {
        self.h.search();
        self.until("trovata", |w| !w.h.searching() && w.h.near.iter().any(|n| n.name == "Cuffia"));
        assert_eq!(self.h.near[0].what, if self.k.vague { What::Unsure } else { What::Sound });
        self.h.pair(&HIM);
        self.until("abbinata", |w| matches!(w.step(), Some(Step::Done | Step::Failed(_) | Step::Compare(_))));
        self.step().unwrap()
    }

    fn sound(&self) -> Option<Sound> {
        self.h.sounds().next().map(|s| s.1)
    }

    /// Suona e smette: si sveglia e riposa quando serve.
    fn plays(&mut self) {
        assert_eq!(self.h.play(&HIM, true).0, false);
        self.until("suona", |w| w.h.play(&HIM, true).0);
        self.h.play(&HIM, false);
        self.until("ferma", |w| w.log.last() == Some(&"ferma"));
        assert!(!self.h.play(&HIM, true).0);
    }
}

#[test]
fn abbina_e_suona() {
    for k in [Kind::default(), Kind { old: true, shy: true, volume: false, ..Kind::default() }, Kind { vague: true, ..Kind::default() }] {
        let old = k.old;
        let mut w = World::new(k, Vec::new());
        assert_eq!(w.pair(), Step::Done);
        let b = w.h.bonds()[0].clone();
        assert_eq!((b.addr, b.what, b.name.as_str(), w.h.changed()), (HIM, What::Sound, "Cuffia", true));
        assert_eq!((w.set, w.sound()), (Some(PICK), Some(Sound { handle: H, cid: w.chan(0x19, 1).unwrap().his, mtu: 895, sbc: PICK })));
        w.plays();
        assert_eq!(w.h.play(&HIM, false).1, (!old).then_some(180_000));
        // Spenta e riaccesa: chiama lei, e torna. Da spento nessuno ascolta.
        w.leave();
        w.until("sparita", |w| w.sound().is_none());
        w.call();
        w.until("tornata", |w| w.sound().is_some());
        assert_eq!((w.pairings, w.h.state(&HIM).0), (1, true));
        w.plays();
        w.h.power(false);
        w.until("spento", |w| w.h.quiet() && !w.up && !w.listens);
        // Riacceso, o dopo un riavvio: si va a vedere se c'è già.
        w.h.power(true);
        w.until("riacceso", |w| w.sound().is_some());
        let mut w = World::new(w.k.clone(), vec![Bond::parse(&b.line()).unwrap()]);
        w.until("dopo il riavvio", |w| w.sound().is_some());
        w.h.forget(&HIM);
        w.until("dimenticata", |w| !w.up && !w.listens && w.h.quiet());
        assert!(w.h.bonds().is_empty() && w.h.changed());
    }
}

/// Un'auto o un televisore mostrano un numero: si confronta.
#[test]
fn confronto() {
    for yes in [true, false] {
        let mut w = World::new(Kind { io: 1, ..Kind::default() }, Vec::new());
        assert_eq!(w.pair(), Step::Compare(123_456));
        w.h.answer(yes);
        w.until("risposto", |w| matches!(w.step(), Some(Step::Done | Step::Failed(_))));
        assert_eq!((w.step() == Some(Step::Done), w.h.bonds().len()), (yes, yes as usize));
        w.until("lasciata", |w| w.up == yes);
    }
}

fn paired(k: Kind) -> World {
    let mut w = World::new(k, Vec::new());
    assert_eq!(w.pair(), Step::Done);
    w
}

/// Si collega da sé e fa tutto lei: cifratura, canali, scelta del suono.
#[test]
fn fa_tutto_lei() {
    let mut w = paired(Kind::default());
    w.leave();
    w.turn();
    w.call();
    w.turn();
    // Prima della cifratura: il cartellino si legge, il resto aspetta.
    w.open(1);
    assert!(w.chan(1, 0).is_some());
    w.open(0x19);
    assert!(w.chan(0x19, 0).is_none());
    w.crypt = true;
    w.ev(8, &[&[0], &H.to_le_bytes(), &[1]]);
    w.until("canale", |w| w.chan(0x19, 0).is_some());
    w.log.push("suo");
    let ask = |w: &mut World, m: &[u8]| {
        w.on(0x19, m);
        w.replies.pop().unwrap()
    };
    assert_eq!(ask(&mut w, &[0x10, 1]), [0x12, 1, 4, 0]);
    assert_eq!(ask(&mut w, &[0x20, 12, 4]), [0x22, 12, 1, 0, 7, 6, 0, 0, 0x3F, 0xF5, 2, 53, 8, 0]);
    assert_eq!(ask(&mut w, &[0x20, 2, 8])[0], 0x23);
    // Bande che non sappiamo fare, poi una scelta buona: 48 kHz stereo.
    assert_eq!(ask(&mut w, &[0x30, 3, 4, 3 << 2, 1, 0, 7, 6, 0, 0, 0x12, 0x19, 2, 40]), [0x33, 3, 7, 0x29]);
    assert_eq!(ask(&mut w, &[0x30, 3, 4, 3 << 2, 1, 0, 7, 6, 0, 0, 0x12, 0x15, 2, 40]), [0x32, 3]);
    assert_eq!(ask(&mut w, &[0x40, 1]), [0x42, 1, 6, 0]);
    // Il canale del suono solo dopo «apri».
    w.open(0x19);
    assert_eq!(w.log.pop(), Some("rifiutato"));
    assert_eq!(ask(&mut w, &[0x50, 6, 4]), [0x52, 6]);
    w.open(0x19);
    w.until("suono", |w| w.sound().is_some());
    assert_eq!(w.sound().unwrap().sbc, [0x12, 0x15, 40, 40]);
    w.plays();
    // Una telefonata: ferma lei, e non si insiste subito.
    w.until("suona", |w| w.h.play(&HIM, true).0);
    w.log.retain(|l| *l == "suo");
    assert_eq!(ask(&mut w, &[0x60, 9, 4]), [0x62, 9]);
    let t = w.now;
    w.until("riprende", |w| w.h.play(&HIM, true).0);
    assert!(w.now - t >= 5_000);
    // Chiude il flusso: lo si rifà.
    w.log.clear();
    assert_eq!(ask(&mut w, &[0x70, 8, 4]), [0x72, 8]);
    let (his, ours) = w.chan(0x19, 1).map(|c| (c.his, c.ours)).unwrap();
    w.signal(6, 7, &le(&[ours, his]));
    w.chans.retain(|c| c.his != his);
    w.turn();
    assert_eq!(w.sound(), None);
    w.until("rifatto", |w| w.sound().is_some());
    assert_eq!(ask(&mut w, &[0x70, 0x3E])[0], 0x71);
}

#[test]
fn tasti_e_volume() {
    let mut w = paired(Kind::default());
    w.until("volume", |w| w.h.volume(&HIM, None) == Some(64));
    // Dal computer, e dalla cuffia.
    w.h.volume(&HIM, Some(100));
    w.turn();
    assert_eq!((w.vol, w.h.volume(&HIM, None)), (100, Some(100)));
    let told = w.told.take().unwrap();
    w.on(0x17, &[told | 2, 0x11, 0x0E, 0x0D, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 2, 0x0D, 30]);
    assert!(w.told.is_some(), "non chiede più del volume");
    w.on(0x17, &[0x10, 0x11, 0x0E, 0, 0x48, 0x7C, 0x4B, 0]);
    w.on(0x17, &[0x10, 0x11, 0x0E, 0, 0x48, 0x7C, 0xCB, 0]);
    w.on(0x17, &[0x20, 0x11, 0x0E, 0, 0x48, 0x7C, 0x46, 0]);
    assert_eq!(std::mem::take(&mut w.h.keys), [Key::Next, Key::Play]);
    assert_eq!(w.keys.pop().unwrap(), [9, 0x48, 0x7C, 0x46, 0]);
    w.keys.clear();
    // Vuole sapere quando si suona: subito «fermo», poi il cambio, una volta.
    w.on(0x17, &[0x30, 0x11, 0x0E, 3, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 5, 1, 0, 0, 0, 0]);
    assert_eq!(w.keys.pop().unwrap(), [0x0F, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 2, 1, 2]);
    w.until("suona", |w| w.h.play(&HIM, true).0);
    assert_eq!(w.keys.pop().unwrap(), [0x0D, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 2, 1, 1]);
    // Altro che non sappiamo: rifiutato, non taciuto.
    w.on(0x17, &[0x40, 0x11, 0x0E, 1, 0x48, 0, 0, 0x19, 0x58, 0x20, 0, 0, 0]);
    assert_eq!(w.keys.pop().unwrap()[0], 0x0A);
    let w = paired(Kind { volume: false, ..Kind::default() });
    assert_eq!(w.h.sounds().count(), 1);
}

/// Il nostro cartellino, chiesto intero e a pezzi.
#[test]
fn cartellino() {
    let mut w = paired(Kind::default());
    w.open(1);
    // Chi è una sorgente del suono, e con che versione.
    let q = |max: u8, cont: &[u8]| [&[6, 0, 9, 0, 14 + cont.len() as u8 - 1, 0x35, 3, 0x19, 0x11, 0x0A, 0, max, 0x35, 5, 0x0A, 0, 0, 0xFF, 0xFF], cont].concat();
    w.on(1, &q(0xFF, &[0]));
    let r = w.replies.pop().unwrap();
    assert_eq!((r[0], r[2], at(&[r[4], r[3]], 0) as usize, *r.last().unwrap()), (7, 9, r.len() - 5, 0));
    assert!(r.windows(6).any(|x| x == [0x19, 0x11, 0x0D, 9, 1, 3]));
    let whole = r[7..r.len() - 1].to_vec();
    let (mut got, mut cont) = (Vec::new(), vec![0]);
    loop {
        w.on(1, &q(20, &cont));
        let r = w.replies.pop().unwrap();
        let n = r[6] as usize;
        got.extend_from_slice(&r[7..7 + n]);
        cont = r[7 + n..].to_vec();
        if cont == [0] {
            break;
        }
    }
    assert_eq!(got, whole);
    // Per nome lungo (128 bit), e uno che non abbiamo.
    let base = [0x1C, 0, 0, 0x11, 0x0A, 0, 0, 0x10, 0, 0x80, 0, 0, 0x80, 0x5F, 0x9B, 0x34, 0xFB];
    w.on(1, &[&[2, 0, 1, 0, 22, 0x35, 17], &base[..], &[0, 5, 0]].concat());
    assert_eq!(w.replies.pop().unwrap()[5..], [0, 1, 0, 1, 0, 1, 0, 1, 0]);
    w.on(1, &[2, 0, 1, 0, 8, 0x35, 3, 0x19, 0x11, 0x0B, 0, 5, 0]);
    assert_eq!(w.replies.pop().unwrap()[5..], [0, 0, 0, 0, 0]);
    w.on(1, &[9, 0, 1, 0, 0]);
    assert_eq!(w.replies.pop().unwrap()[0], 1);
}

#[test]
fn guasti() {
    let fails = |k: Kind| {
        let mut w = World::new(k, Vec::new());
        let s = w.pair();
        w.until("lasciata", |w| !w.up && w.h.quiet());
        assert!(w.h.bonds().is_empty());
        s
    };
    assert_eq!(fails(Kind { key_size: 1, ..Kind::default() }), Step::Failed("non sa fare un abbinamento sicuro"));
    assert_eq!(fails(Kind { busy: true, ..Kind::default() }), Step::Failed("non ha un'uscita per la musica"));
    assert_eq!(fails(Kind { can: [0xFF, 0xFA, 2, 53], ..Kind::default() }), Step::Failed("non ha un'uscita per la musica"));
    // Bit più bassi, un canale solo.
    let w = paired(Kind { can: [0x18, 0x55, 2, 20], ..Kind::default() });
    assert_eq!(w.set, Some([0x18, 0x15, 20, 20]));
    // Ha dimenticato la chiave: non si insiste, e abbinandola di nuovo torna.
    let mut w = paired(Kind::default());
    let b = w.h.bonds().to_vec();
    let mut w2 = World::new(Kind::default(), b);
    w2.until("ha dimenticato", |w| w.h.stale(&HIM) && !w.up);
    assert_eq!(w2.pair(), Step::Done);
    assert!(!w2.h.stale(&HIM) && w2.h.bonds().len() == 1);
    // Spenta mentre la si cerca; e poi la si cerca a mano.
    w.leave();
    w.awake = false;
    w.turn();
    w.h.connect(&HIM, true);
    w.until("ci prova", |w| w.paging.is_some());
    w.until("niente", |w| w.h.quiet());
    w.awake = true;
    w.h.connect(&HIM, true);
    w.until("eccola", |w| w.sound().is_some());
    // Annullata mentre la si chiama.
    let mut w = World::new(Kind::default(), Vec::new());
    w.h.search();
    w.until("trovata", |w| !w.h.searching() && !w.h.near.is_empty());
    w.awake = false;
    w.h.pair(&HIM);
    w.until("chiama", |w| w.paging.is_some());
    w.h.answer(false);
    w.until("annullata", |w| w.h.quiet() && w.paging.is_none());
    // Uno che non conosciamo non entra.
    w.listens = true;
    w.call();
    w.until("rifiutato", |w| w.h.quiet());
    assert!(!w.up);
    // Dati a caso su ogni canale: nessun panico.
    let mut w = paired(Kind::default());
    w.open(1);
    let mut x = 1u32;
    let mut r = move || {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        (x >> 16) as u8
    };
    let cids: Vec<u16> = [1].into_iter().chain(w.chans.iter().map(|c| c.ours)).collect();
    for _ in 0..20_000 {
        let m: Vec<u8> = (0..1 + r() as usize % 40).map(|i| if i < 4 && r() < 200 { r() % 16 } else { r() }).collect();
        let cid = cids[r() as usize % cids.len()];
        let p = [&(m.len() as u16).to_le_bytes(), &cid.to_le_bytes()[..], &m].concat();
        w.h.acl(&[&(H | 2 << 12).to_le_bytes(), &(p.len() as u16).to_le_bytes()[..], &p].concat());
        let e: Vec<u8> = [[3, 4, 6, 7, 0x16, 0x17, 0x18, 0x22, 0x2F, 0x31, 0x32, 0x33, 0x3B][r() as usize % 13], 20].into_iter().chain((0..20).map(|_| r())).collect();
        w.h.event(&e);
        w.now += 10;
        w.h.tick(w.now);
        while w.h.out().is_some() {}
    }
}
