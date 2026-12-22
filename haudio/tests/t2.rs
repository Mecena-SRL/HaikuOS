//! Il driver dell'audio del T2 contro un T2 finto e severo: ogni messaggio deve avere l'ordine e la lunghezza
//! giusti, ogni ora va confermata, e ciò che il T2 ha già suonato o non ha ancora scritto è veleno.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use haudio::bce::{Bell, Cq, Mail, Sq};
use haudio::conform;
use haudio::engine::{Dev as Seat, Engine, Play, Source, To};
use haudio::fmt::Fmt;
use haudio::hal::{Card, Config, Kind, Mem};
use haudio::pipe::Pipe;
use haudio::t2::{Link, T2};

const SIGN: u32 = 0x1987_0423;
const BASE: usize = 0x100;
const SEAT: usize = 48_620;
const RINGS: usize = BASE + 16 + 20 * SEAT + 20;
const LAP: usize = 16_384;
const POISON: f32 = 0.7;

fn tag(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}
fn r32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn r64(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

struct Dev {
    id: u64,
    name: &'static str,
    input: bool,
    rate: u32,
    ch: usize,
    /// Fotogrammi fra l'ora che dà e ciò che tocca davvero, e se lo sa dire.
    ahead: u64,
    says: bool,
    ring: usize,
    jack: Option<bool>,
    listened: bool,
    ranged: bool,
    start: Option<u64>,
    laps: u64,
    done: u64,
    owed: Option<[u8; 4]>,
    ear: Vec<f32>,
}

struct Model {
    now: u64,
    ppm: i64,
    /// L'ora che manda è di un altro orologio.
    alien: bool,
    mem: Vec<u64>,
    ours: Vec<Vec<u64>>,
    inbox: VecDeque<(u64, Vec<u8>)>,
    devs: Vec<Dev>,
    up: bool,
    remote: bool,
    mute: bool,
    /// Non ritira la posta. E quante conferme ha avuto.
    lazy: bool,
    replies: u32,
    sends: u32,
    stamps: u32,
    lose: u32,
    wrong: Vec<String>,
}

impl Model {
    fn new() -> Model {
        let mut m = Model { now: 5_000_000_000, ppm: 120, alien: false, mem: vec![0; 3 << 17], ours: vec![], inbox: VecDeque::new(), devs: vec![], up: false, remote: false, mute: false, lazy: false, replies: 0, sends: 0, stamps: 0, lose: 0, wrong: vec![] };
        let d = |id, name, input, ch, ahead, says, jack| Dev { id, name, input, rate: 48_000, ch, ahead, says, ring: 0, jack, listened: false, ranged: false, start: None, laps: 0, done: 0, owed: None, ear: vec![] };
        m.devs = vec![
            d(0x31, "Speaker", false, 6, 200, true, None),
            d(0x32, "Digital Mic", true, 3, 300, false, None),
            d(0x33, "Codec Output", false, 2, 450, false, Some(false)),
            d(0x34, "Codec Input", true, 1, 100, true, Some(false)),
            d(0x35, "Bridge Loopback", false, 2, 0, false, None),
        ];
        m.w32(BASE, 3);
        m.w32(BASE + 4, SIGN);
        // Nella memoria ci sono solo le uscite e il primo microfono: l'altro posto lo aggiunge il driver.
        let mut at = RINGS;
        for (k, i) in [0, 1, 2, 4].into_iter().enumerate() {
            let s = BASE + 16 + k * SEAT;
            let name = m.devs[i].name;
            m.bytes()[s..s + name.len()].copy_from_slice(name.as_bytes());
            m.bytes()[s + name.len() + 1] = 0xEE;
            if !m.devs[i].input {
                let f = s + 132 + 5 * 4836;
                m.devs[i].ring = at;
                m.bytes()[s + 129] = 1;
                m.w32(f, 1);
                m.w32(f + 4, at as u32);
                m.w32(f + 12, (LAP * m.devs[i].ch * 4) as u32);
                at += LAP * m.devs[i].ch * 4;
            }
        }
        m.w32(BASE + 12, 4);
        m
    }

    fn bytes(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.mem.as_mut_ptr().cast(), self.mem.len() * 8) }
    }
    fn w32(&mut self, at: usize, v: u32) {
        self.bytes()[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn say(&mut self, after: u64, tag: [u8; 4], kind: u8, dev: u64, msg: u32, status: u32, data: &[u8]) {
        let mut b = tag.to_vec();
        b.push(kind);
        b.extend(dev.to_le_bytes());
        b.extend(msg.to_le_bytes());
        b.extend(status.to_le_bytes());
        b.extend(data);
        self.inbox.push_back((self.now + after, b));
    }

    /// Porta il mondo a `now`: giri, ore, campioni suonati e registrati.
    fn go(&mut self) {
        let now = self.now;
        for i in 0..self.devs.len() {
            let Some(start) = self.devs[i].start.filter(|s| *s <= now) else { continue };
            let d = &self.devs[i];
            let hz = d.rate as f64 * (1.0 + self.ppm as f64 / 1e6);
            let at = ((now - start) as f64 * hz / 1e9) as u64;
            let size = if d.input { 16_640 } else { LAP as u64 };
            if at >= d.laps * size {
                let when = start + (d.laps as f64 * size as f64 * 1e9 / hz) as u64;
                if d.owed.is_some() {
                    self.wrong.push(format!("{}: ora non confermata", d.name));
                }
                self.stamps += 1;
                let t = format!("{:04}", self.stamps % 10_000).into_bytes().try_into().unwrap();
                let id = d.id;
                (self.devs[i].laps, self.devs[i].owed) = (d.laps + 1, Some(t));
                let when = if self.alien || self.devs[i].input { when / 3 } else { when };
                let data = [when.to_le_bytes(), 7u64.to_le_bytes()].concat();
                if self.stamps == self.lose {
                    self.devs[i].owed = None; // perso per strada
                } else {
                    self.say(200_000, t, 1, id, 4, 0, &data);
                }
            }
            let (ch, ring) = (self.devs[i].ch, self.devs[i].ring);
            if self.devs[i].input {
                let mem = self.tape(i);
                let d = &mut self.devs[i];
                while d.done + d.ahead < at {
                    for c in 0..ch {
                        let k = (d.done % size) as usize * ch + c;
                        mem[k] = ((d.done * 8 + c as u64) % 800_000) as f32 / 1_000_000.0;
                        // Ciò che viene dopo non è ancora scritto.
                        mem[(k + d.ahead as usize / 2 * ch) % (size as usize * ch)] = POISON;
                    }
                    d.done += 1;
                }
            } else {
                while self.devs[i].done < at + self.devs[i].ahead {
                    let k = ring + (self.devs[i].done % size) as usize * ch * 4;
                    for c in 0..ch {
                        let v = f32::from_bits(r32(self.bytes(), k + c * 4));
                        self.devs[i].ear.push(v);
                        self.w32(k + c * 4, POISON.to_bits());
                    }
                    self.devs[i].done += 1;
                }
            }
        }
    }

    /// L'anello di un ingresso, dove il driver ha scritto che sta.
    fn tape(&mut self, i: usize) -> &'static mut [f32] {
        let (name, ch) = (self.devs[i].name, self.devs[i].ch);
        let n = r32(self.bytes(), BASE + 12) as usize & 0xFF;
        let s = (0..n).map(|k| BASE + 16 + k * SEAT).find(|&s| self.bytes()[s..].starts_with(name.as_bytes()) && self.bytes()[s + name.len()] == 0).expect("dispositivo senza posto");
        assert_eq!((self.bytes()[s + 128], self.bytes()[s + 132]), (1, 1), "{name}: flussi e anelli");
        let (at, len) = (r64(self.bytes(), s + 136), r64(self.bytes(), s + 144) as usize);
        assert_eq!(len, 16_640 * ch * 4);
        assert!(self.ours.iter().any(|v| v.as_ptr() as u64 == at && v.len() * 8 >= len), "anello fuori dalla memoria data");
        unsafe { std::slice::from_raw_parts_mut(at as *mut f32, len / 4) }
    }

    fn hear(&mut self, b: &[u8]) {
        let (t, kind, dev, msg): ([u8; 4], _, _, _) = (b[..4].try_into().unwrap(), b[4], r64(b, 5), r32(b, 13));
        let data = &b[21..];
        let i = self.devs.iter().position(|d| d.id == dev);
        if r32(b, 17) != 0 {
            self.wrong.push(format!("stato in partenza nel messaggio {msg}"));
        }
        if kind == 2 {
            self.replies += 1;
            let d = self.devs.iter_mut().find(|d| d.owed == Some(t));
            match d {
                Some(d) if msg == 34 && data.is_empty() => d.owed = None,
                _ => self.wrong.push(format!("risposta {msg} a niente")),
            }
            return;
        }
        if kind == 3 {
            if msg != 100 || dev != 0 || data != [1, 0, 0, 0, 3, 0, 0, 0] {
                self.wrong.push("saluto sbagliato".into());
            }
            self.up = true;
            return self.say(1_000_000, *b"0000", 3, 0, 100, 0, data);
        }
        if kind != 1 || !self.up || t[0] != b'S' {
            return self.wrong.push(format!("messaggio {msg} di tipo {kind} prima del saluto"));
        }
        let no = u32::from_be_bytes(*b"who?");
        let list = |v: &[u64]| [(v.len() as u64).to_le_bytes().to_vec(), v.iter().flat_map(|i| i.to_le_bytes()).collect()].concat();
        let (status, out) = match (msg, i) {
            (101, None) if data.is_empty() => (0, list(&self.devs.iter().map(|d| d.id).collect::<Vec<_>>())),
            (32, None) if data == 2u64.to_le_bytes() => {
                self.remote = true;
                (0, vec![])
            }
            (24 | 26, Some(i)) if data.is_empty() => {
                let d = &self.devs[i];
                (0, if d.input == (msg == 24) { list(&[d.id + 0x100]) } else { list(&[]) })
            }
            (18, Some(i)) if data.is_empty() && self.devs[i].input => {
                self.tape(i);
                self.devs[i].ranged = true;
                (0, vec![])
            }
            (7, Some(i)) if data.len() == 28 && r64(data, 20) == 0 && r32(data, 8) == 0 => {
                let d = &self.devs[i];
                let (of, scope, what) = (r64(data, 0), r32(data, 12), r32(data, 16));
                let mine = tag(if d.input { b"inpt" } else { b"outp" });
                let v = if of == d.id && scope == tag(b"glob") && what == tag(b"uid ") {
                    Some([d.name.as_bytes(), &[0]].concat())
                } else if of == d.id + 0x100 && scope == tag(b"glob") && what == tag(b"pft ") {
                    let f = 4 * d.ch as u32;
                    let words = [tag(b"lpcm"), 9, f, 1, f, d.ch as u32, 32, 0];
                    Some([(d.rate as f64).to_le_bytes().to_vec(), words.iter().flat_map(|w| w.to_le_bytes()).collect()].concat())
                } else if of == d.id && scope == mine && what == tag(b"saft") && d.says {
                    Some((d.ahead as u32).to_le_bytes().to_vec())
                } else if of == d.id && scope == mine && what == tag(b"jack") {
                    d.jack.map(|j| (j as u32).to_le_bytes().to_vec())
                } else {
                    None
                };
                match v {
                    Some(v) => (0, [&data[..20], &(v.len() as u64).to_le_bytes(), &v].concat()),
                    None => (no, vec![]),
                }
            }
            (11, Some(i)) if data.len() == 20 && r32(data, 16) == tag(b"jack") => {
                self.devs[i].listened = true;
                (0, data.to_vec())
            }
            (0, Some(i)) if data.is_empty() => {
                let ok = self.remote && self.devs[i].start.is_none() && (!self.devs[i].input || self.devs[i].ranged);
                if ok {
                    if !self.devs[i].input {
                        // Partendo sporca l'inizio.
                        let (at, n) = (self.devs[i].ring, 256 * self.devs[i].ch);
                        (0..n).for_each(|k| self.w32(at + k * 4, POISON.to_bits()));
                    }
                    let now = self.now + 300_000;
                    let d = &mut self.devs[i];
                    (d.start, d.laps, d.done, d.owed) = (Some(now), 0, 0, None);
                    d.ear.clear();
                } else {
                    self.wrong.push(format!("avvio di {dev:#x} fuori posto"));
                }
                (if ok { 0 } else { no }, vec![])
            }
            (2, Some(i)) if data.is_empty() => {
                if self.devs[i].start.take().is_none() {
                    self.wrong.push(format!("fermato {dev:#x} che era fermo"));
                }
                self.devs[i].owed = None;
                (0, vec![])
            }
            _ => {
                self.wrong.push(format!("messaggio {msg} per {dev:#x} con {} byte", data.len()));
                (no, vec![])
            }
        };
        self.say(100_000, t, 2, 0, msg + 1, status, &out);
    }
}

/// Il lato del T2 delle tre code: legge le voci fino al campanello, copia i messaggi, scrive i completamenti.
struct Queues {
    /// Campanelli (code 0, 1 e 2), completamenti, voci in partenza e in arrivo.
    bells: Vec<u32>,
    done: Vec<u64>,
    out: Vec<u64>,
    inn: Vec<u64>,
    letters: Vec<Vec<u64>>,
    at: [usize; 3],
}

const SLOTS: usize = Mail::SLOTS as usize;

impl Queues {
    fn new() -> Queues {
        Queues { bells: vec![0; 3], done: vec![0; Mail::DONE as usize * 3], out: vec![0; SLOTS * 4], inn: vec![0; SLOTS * 4], letters: vec![vec![0; Mail::BYTES / 8]; 2], at: [0; 3] }
    }
    fn mail(&self) -> Mail {
        let at = |v: &Vec<u64>| v.as_ptr() as u64;
        Mail::new(Bell(self.bells.as_ptr() as usize), Cq::new(0, at(&self.done), Mail::DONE), Sq::new(1, at(&self.out), Mail::SLOTS, 32), Sq::new(2, at(&self.inn), Mail::SLOTS, 32), at(&self.letters[0]), at(&self.letters[1]))
    }
    fn bell(&self, q: usize) -> usize {
        unsafe { self.bells.as_ptr().add(q).read_volatile() as usize }
    }
    fn finish(&mut self, q: usize, slot: usize, size: usize) {
        let k = self.at[0];
        assert_ne!((k + 1) % Mail::DONE as usize, self.bell(0), "completamenti pieni: nessuno dice di averli letti");
        self.done[k * 3 + 1] = size as u64;
        self.done[k * 3 + 2] = q as u64 | (slot as u64) << 16 | 0x8000 << 48;
        self.at[0] = (k + 1) % Mail::DONE as usize;
    }
    /// Il prossimo messaggio del Mac.
    fn take(&mut self) -> Option<Vec<u8>> {
        let k = self.at[1];
        if k == self.bell(1) {
            return None;
        }
        self.at[1] = (k + 1) % SLOTS;
        let (len, at) = (self.out[k * 4] as usize, self.out[k * 4 + 1] as usize);
        assert!(at == self.letters[0].as_ptr() as usize + k * 4096 && len <= 4096);
        let b = unsafe { std::slice::from_raw_parts(at as *const u8, len) }.to_vec();
        self.finish(1, k, len);
        Some(b)
    }
    /// Un messaggio per il Mac, se ha lasciato un posto.
    fn give(&mut self, b: &[u8]) -> bool {
        let k = self.at[2];
        if k == self.bell(2) {
            return false;
        }
        self.at[2] = (k + 1) % SLOTS;
        assert_eq!((self.inn[k * 4], self.inn[k * 4 + 1]), (4096, self.letters[1].as_ptr() as u64 + k as u64 * 4096));
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), self.inn[k * 4 + 1] as *mut u8, b.len()) };
        self.finish(2, k, b.len());
        true
    }
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Model>>);

/// Il collegamento come nel kernel: la posta vera, e dietro il T2 finto.
struct Wire {
    fake: Fake,
    mail: Mail,
    q: Queues,
}

impl Wire {
    fn work(&mut self) {
        let mut m = self.fake.0.lock().unwrap();
        // Il T2 è lento: ritira la posta un messaggio ogni tanto.
        m.sends += 1;
        if m.sends % 3 != 0 && !m.lazy {
            if let Some(b) = self.q.take() {
                if !m.mute {
                    m.hear(&b);
                }
            }
        }
        m.go();
        let now = m.now;
        while let Some(k) = m.inbox.iter().position(|x| x.0 <= now) {
            if !self.q.give(&m.inbox[k].1) {
                break;
            }
            m.inbox.remove(k);
        }
    }
}

impl Link for Wire {
    fn reg(&self, n: usize) -> u32 {
        [3, SIGN, BASE as u32][n]
    }
    fn send(&mut self, b: &[u8]) -> bool {
        self.mail.send(b)
    }
    fn recv(&mut self, to: &mut [u8]) -> Option<usize> {
        self.work();
        self.mail.recv(to)
    }
    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        let v = vec![0u64; bytes.div_ceil(8)];
        let at = v.as_ptr() as usize;
        self.fake.0.lock().unwrap().ours.push(v);
        Some(Mem { at, bus: at as u64, len: bytes })
    }
    fn now(&self) -> u64 {
        self.fake.now()
    }
}

impl Fake {
    fn new(f: impl FnOnce(&mut Model)) -> Fake {
        let mut m = Model::new();
        f(&mut m);
        Fake(Arc::new(Mutex::new(m)))
    }
    fn now(&self) -> u64 {
        let mut m = self.0.lock().unwrap();
        m.now += 2_000;
        m.now
    }
    fn shared(&self) -> Mem {
        let mut m = self.0.lock().unwrap();
        let b = m.bytes();
        Mem { at: b.as_ptr() as usize, bus: 0xD000_0000, len: b.len() }
    }
    fn try_card(&self) -> Result<T2, &'static str> {
        let q = Queues::new();
        T2::new(Box::new(Wire { fake: self.clone(), mail: q.mail(), q }), self.shared())
    }
    fn card(&self) -> T2 {
        self.try_card().unwrap()
    }
    /// Un secondo di giri del motore, a passi storti intorno al millesimo.
    fn turns(&self, e: &mut Engine, ms: u64) {
        for i in 0..ms {
            let us = 1000 + [0, 70, 30, 0, 400][i as usize % 5];
            self.0.lock().unwrap().now += us * 1000;
            e.tick(us);
            if i % 50 == 0 {
                e.rest();
            }
        }
    }
    fn fine(&self) {
        let m = self.0.lock().unwrap();
        assert!(m.wrong.is_empty(), "{:?}", m.wrong);
    }
    fn ear(&self, dev: usize) -> Vec<f32> {
        self.0.lock().unwrap().devs[dev].ear.clone()
    }
}

struct Tone(f64, f64, u64);
impl Play for Tone {
    fn play(&mut self, out: &mut [i32], ch: usize) -> bool {
        for f in out.chunks_exact_mut(ch) {
            let s = |hz: f64| ((self.2 as f64 * hz * std::f64::consts::TAU / 48_000.0).sin() * 0.4 * i32::MAX as f64) as i32;
            f[0] = s(self.0);
            f[1] = s(self.1);
            self.2 += 1;
        }
        true
    }
}

/// Quanto di `x` non è una nota a `hz` (dB), e l'ampiezza della nota.
fn tone(x: impl Iterator<Item = f32>, hz: f64) -> (f64, f64) {
    let x: Vec<f64> = x.map(|v| v as f64).collect();
    let w = |i: usize| i as f64 * hz * std::f64::consts::TAU / 48_000.0;
    let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0., 0., 0., 0., 0.);
    for (i, v) in x.iter().enumerate() {
        let (s, c) = w(i).sin_cos();
        (ss, cc, sc, xs, xc) = (ss + s * s, cc + c * c, sc + s * c, xs + v * s, xc + v * c);
    }
    let det = ss * cc - sc * sc;
    let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
    let bad = x.iter().enumerate().map(|(i, v)| (v - a * w(i).sin() - b * w(i).cos()).powi(2)).sum::<f64>();
    let amp = a.hypot(b);
    (10.0 * (bad / x.len() as f64 / (amp * amp / 2.0)).log10(), amp)
}

#[test]
fn dice_che_cosa_ha_e_va_al_suo_passo() {
    let f = Fake::new(|m| m.say(0, *b"0000", 3, 0, 104, 0, &[]));
    let mut c = f.card();
    let p: Vec<_> = c.ports().iter().map(|p| (p.kind, p.input, 32 - p.ch.leading_zeros(), p.plugged)).collect();
    assert_eq!(p, [(Kind::Speaker, false, 2, true), (Kind::Mic, true, 3, true), (Kind::Headphones, false, 2, false), (Kind::Mic, true, 1, false)]);
    for port in 0..4 {
        let g = f.clone();
        let r = conform::run(&mut c, port, 900, &move || g.now() / 1000).unwrap_or_else(|e| panic!("porta {port}: {e:?}"));
        assert!(r.tried == 1 && r.jump < 100 && r.ppm < 1500, "porta {port}: {r:?}");
        f.fine();
    }
    assert!(f.0.lock().unwrap().devs.iter().all(|d| d.start.is_none() && d.listened == d.jack.is_some()));
}

#[test]
fn le_cuffie_suonano_pulite_anche_con_un_orologio_storto() {
    for (ppm, alien) in [(-300, false), (0, false), (300, false), (150, true)] {
        let f = Fake::new(|m| (m.ppm, m.alien, m.lose) = (ppm, alien, 4));
        let mut e = Engine::new();
        let card = e.add_card(Box::new(f.card()));
        e.attach(0, To::Port(Seat { card, port: 2 }), Config::new(48_000, 2, Fmt::S32), Source::Live(Box::new(Tone(997.0, 3001.0, 0))), false).unwrap();
        f.turns(&mut e, 3000);
        f.fine();
        let ear = f.ear(2);
        let half = || ear[48_000 * 2 / 2..].chunks_exact(2);
        let (l, r) = (tone(half().map(|x| x[0]), 997.0), tone(half().map(|x| x[1]), 3001.0));
        assert!(l.0 < -120.0 && r.0 < -120.0 && (l.1 - 0.4).abs() < 1e-3, "{ppm} {alien}: {l:?} {r:?}");
        // Anche in partenza niente di sporco: il filtro del T2 non perdona.
        assert!(ear.iter().all(|v| v.abs() < 0.41), "{ppm}");
        let h = e.health(Seat { card, port: 2 }).unwrap();
        assert_eq!(h.xruns, 0);
        assert!(h.delay_us < 28_000, "{h:?}");
        // Chiusa, nella memoria del T2 non resta suono vecchio.
        e.sleep();
        f.fine();
        let mut m = f.0.lock().unwrap();
        let ring = m.devs[2].ring;
        assert!(m.bytes()[ring..ring + LAP * 8].iter().all(|b| *b == 0));
    }
}

#[test]
fn i_sei_altoparlanti_si_dividono_il_suono() {
    let f = Fake::new(|_| {});
    let mut e = Engine::new();
    let card = e.add_card(Box::new(f.card()));
    // A sinistra un basso, a destra un acuto.
    e.attach(0, To::Out, Config::new(48_000, 2, Fmt::S32), Source::Live(Box::new(Tone(120.0, 8000.0, 0))), false).unwrap();
    assert!(e.health(Seat { card, port: 0 }).is_some());
    f.turns(&mut e, 2500);
    f.fine();
    let ear = f.ear(0);
    let ch = |c: usize, hz| tone(ear[48_000 * 6..].iter().skip(c).step_by(6).copied(), hz);
    let (w, t) = (ch(0, 120.0), ch(5, 8000.0));
    assert!(w.0 < -90.0 && t.0 < -90.0, "{w:?} {t:?}");
    assert!((0.15..0.25).contains(&w.1) && (0.12..0.2).contains(&t.1), "{w:?} {t:?}");
    assert_eq!(ch(0, 120.0).1, ch(1, 120.0).1);
    assert!(ch(2, 120.0).1 < 1e-5 && ch(3, 8000.0).1 < 1e-3, "{:?} {:?}", ch(2, 120.0), ch(3, 8000.0));
}

#[test]
fn il_microfono_non_perde_e_non_legge_troppo_presto() {
    let f = Fake::new(|_| {});
    let mut e = Engine::new();
    let card = e.add_card(Box::new(f.card()));
    let p = Pipe::new(1 << 20);
    e.attach(0, To::Port(Seat { card, port: 1 }), Config::new(48_000, 3, Fmt::F32), Source::Pipe(p.clone()), false).unwrap();
    f.turns(&mut e, 1600);
    f.fine();
    let mut b = vec![0; p.len()];
    p.read(&mut b);
    let x: Vec<u64> = b.chunks_exact(4).map(|v| (f32::from_le_bytes(v.try_into().unwrap()) as f64 * 1e6).round() as u64).collect();
    assert!(x.len() > 3 * 70_000, "{}", x.len());
    // Ogni campione dice il suo fotogramma e il suo canale.
    for (i, w) in x.chunks_exact(3).enumerate() {
        assert_eq!(w, [0, 1, 2].map(|c| (i as u64 * 8 + c) % 800_000), "fotogramma {i}");
    }
}

#[test]
fn attaccando_le_cuffie_il_suono_ci_va() {
    let f = Fake::new(|_| {});
    let mut e = Engine::new();
    let card = e.add_card(Box::new(f.card()));
    e.attach(0, To::Out, Config::new(48_000, 2, Fmt::S32), Source::Live(Box::new(Tone(440.0, 440.0, 0))), false).unwrap();
    f.turns(&mut e, 300);
    for (on, port) in [(true, 2), (false, 0), (true, 2)] {
        {
            let mut m = f.0.lock().unwrap();
            m.devs[2].jack = Some(on);
            let data = [0x33u64.to_le_bytes().to_vec(), [0, tag(b"outp"), tag(b"jack")].iter().flat_map(|w| w.to_le_bytes()).collect()].concat();
            m.say(0, *b"0001", 1, 0x33, 13, 0, &data);
        }
        f.turns(&mut e, 200);
        assert_eq!(e.default_port(false), Some(Seat { card, port }));
        f.turns(&mut e, 500);
        // Il woofer di destra, o la cuffia.
        let (skip, step) = if port == 0 { (2, 6) } else { (0, 2) };
        assert!(tone(f.ear(port as usize).iter().rev().skip(skip).step_by(step).take(4800).copied(), 440.0).1 > 0.03);
    }
    f.fine();
}

#[test]
fn chi_non_risponde_o_dice_sciocchezze_non_blocca() {
    let new = |f: &Fake| f.try_card().err();
    assert_eq!(new(&Fake::new(|m| m.mute = true)), Some("nessuna risposta al saluto"));
    assert_eq!(new(&Fake::new(|m| m.w32(BASE + 4, 7))), Some("firma della memoria condivisa"));
    assert_eq!(new(&Fake::new(|m| m.devs.clear())), Some("nessun dispositivo che sappiamo usare"));
    // Anelli fuori dalla memoria: quell'uscita non c'è, il resto sì.
    let f = Fake::new(|m| m.w32(BASE + 16 + 132 + 5 * 4836 + 4, 0xFFFF_FF00));
    assert_eq!(f.card().ports().len(), 3);
    // Messaggi a caso, mentre suona.
    let f = Fake::new(|_| {});
    let mut e = Engine::new();
    let card = e.add_card(Box::new(f.card()));
    e.attach(0, To::Port(Seat { card, port: 2 }), Config::new(48_000, 2, Fmt::S32), Source::Live(Box::new(Tone(440.0, 440.0, 0))), false).unwrap();
    let mut x = 9u64;
    let mut rnd = || {
        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        x >> 33
    };
    for _ in 0..4000 {
        let n = rnd() as usize % 60;
        let mut b: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
        if n > 21 {
            (b[4], b[13]) = (rnd() as u8 % 4, [4, 13, 34, 100, 104, 1, 8][rnd() as usize % 7]);
            b[14..17].fill(0);
            b[5..13].copy_from_slice(&[0x33u64, 0, rnd()][rnd() as usize % 3].to_le_bytes());
        }
        let mut m = f.0.lock().unwrap();
        let now = m.now;
        m.inbox.push_back((now, b));
        drop(m);
        f.turns(&mut e, 1);
    }
    // Una raffica mentre il T2 non ritira le conferme: aspettano in coda e poi arrivano tutte.
    let f = Fake::new(|_| {});
    let mut c = f.card();
    {
        let mut m = f.0.lock().unwrap();
        m.lazy = true;
        (0..60u32).for_each(|i| m.say(0, i.to_le_bytes(), 1, 0x33, 4, 0, &[0; 16]));
    }
    (0..200).for_each(|_| assert!(!c.poll()));
    assert!(c.open(2, Config::new(48_000, 2, Fmt::S32)).is_err());
    assert_eq!(f.0.lock().unwrap().replies, 0);
    f.0.lock().unwrap().lazy = false;
    (0..200).for_each(|_| assert!(!c.poll()));
    assert_eq!(f.0.lock().unwrap().replies, 60);
    // Il T2 si zittisce: la porta si dichiara persa, non resta ad aspettare.
    let f = Fake::new(|_| {});
    let mut c = f.card();
    c.open(2, Config::new(48_000, 2, Fmt::S32)).unwrap();
    f.0.lock().unwrap().mute = true;
    f.0.lock().unwrap().devs[2].start = None;
    f.0.lock().unwrap().now += 3_000_000_000;
    assert!(c.pos(2).is_err());
    c.wake();
    assert!(!c.alive() && c.open(2, Config::new(48_000, 2, Fmt::S32)).is_err());
}
