//! Il driver USB Audio contro schede finte: una cuffia UAC1 full speed e un'interfaccia UAC2 high speed
//! asincrona, ognuna col suo orologio storto. La memoria e i pacchetti sono quelli veri.
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use haiku_usb::desc::Transfer;
use haiku_usb::setup::Setup;
use haudio::conform;
use haudio::engine::{Dev, Ear, Engine, Play, Quota, Source, To};
use haudio::fmt::{Dither, Fmt};
use haudio::hal::{Card, Config, Kind, Mem};
use haudio::synth::Synth;
use haudio::midi::{Heard, Msg};
use haudio::pipe::Pipe as Tube;
use haudio::usb::{Done, Host, Pipe, Usb};

const SYSTEM: u16 = 0;

type Packet = (Vec<(u64, u32)>, u32, bool);

#[derive(Default)]
struct Ep {
    interval: u8,
    iso: bool,
    q: VecDeque<Packet>,
    /// Prossimo istante sul filo, in µs/8, e fotogrammi dell'orologio della scheda già contati.
    next: u64,
    frames: u64,
    from: u64,
}

struct Model {
    high: bool,
    /// Quanto corre l'orologio della scheda, in milionesimi.
    ppm: i64,
    /// Frequenza di ogni endpoint (UAC1) o di tutti (UAC2, chiave 0).
    hz: HashMap<u8, u32>,
    frame: HashMap<u8, u64>,
    range: Vec<[u32; 3]>,
    eps: HashMap<u8, Ep>,
    done: VecDeque<Done>,
    asked: Vec<([u8; 8], Vec<u8>)>,
    ask_at: Option<u64>,
    heard: Vec<u8>,
    /// Fotogrammi in pancia alla scheda: quanti ne arrivano meno quanti ne suona.
    level: (i64, i64),
    mouth: u32,
    pages: Vec<Vec<u64>>,
    gone: bool,
    /// MIDI: pacchetti che i tasti mandano, ciò che è arrivato, e il prossimo trasferimento da far fallire.
    typed: VecDeque<Vec<u8>>,
    told: Vec<u8>,
    fail: bool,
}

impl Model {
    fn hz(&self, ep: u8) -> u128 {
        *self.hz.get(&ep).or(self.hz.get(&0)).unwrap_or(&48_000) as u128
    }
    fn clock(&self, ep: u8, us8: u64) -> u64 {
        (us8 as u128 * self.hz(ep) * (1_000_000 + self.ppm) as u128 / 8_000_000 / 1_000_000) as u64
    }
    /// Porta il mondo all'istante `now` (µs).
    fn go(&mut self, now: u64) {
        let now = now * 8;
        if self.ask_at.is_some_and(|t| now >= t) {
            self.ask_at = None;
            self.done.push_back(Done { ep: 0, tag: 0, len: 0, ok: true });
        }
        let mut ids: Vec<u8> = self.eps.keys().copied().collect();
        ids.sort();
        for id in ids {
            let mut ep = self.eps.remove(&id).unwrap();
            while !ep.iso && !ep.q.is_empty() && (id & 0x80 == 0 || self.fail || !self.typed.is_empty()) {
                let (parts, tag, _) = ep.q.pop_front().unwrap();
                let (at, len) = parts[0];
                let ok = !std::mem::take(&mut self.fail);
                let len = if !ok {
                    0
                } else if id & 0x80 != 0 {
                    let b = self.typed.pop_front().unwrap();
                    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), at as *mut u8, b.len()) };
                    b.len()
                } else {
                    self.told.extend(unsafe { std::slice::from_raw_parts(at as *const u8, len as usize) });
                    len as usize
                };
                self.done.push_back(Done { ep: id, tag, len, ok });
                if !ok {
                    ep.q.clear();
                }
            }
            if !ep.iso {
                self.eps.insert(id, ep);
                continue;
            }
            let step = if self.high { 1000 } else { 8000 } << (ep.interval - 1);
            // Coda vuota: il controller aspetta il prossimo campanello.
            while ep.next + step <= now && !ep.q.is_empty() {
                ep.next += step;
                let (parts, tag, tell) = ep.q.pop_front().unwrap();
                let bytes: u32 = parts.iter().map(|p| p.1).sum();
                for p in &parts {
                    assert!(p.0 >> 16 == (p.0 + p.1.max(1) as u64 - 1) >> 16, "pezzo a cavallo di 64 KB");
                }
                let frame = *self.frame.get(&id).unwrap_or(&1);
                let due = self.clock(id, ep.next - ep.from);
                let mut len = bytes as usize;
                if id == 0x81 && frame == 1 {
                    // Ritorno: fotogrammi per micro-frame, 16.16.
                    let v = (self.hz(id) * (1_000_000 + self.ppm) as u128 * 65536 / 8000 / 1_000_000) as u32;
                    unsafe { (parts[0].0 as *mut [u8; 4]).write_volatile(v.to_le_bytes()) };
                    len = 4;
                } else if id & 0x80 != 0 {
                    let n = due - ep.frames;
                    len = (n * frame) as usize;
                    assert!(len <= bytes as usize, "{len} byte in un posto da {bytes}");
                    // Una rampa di campioni a 32 bit (o 16): si vede se manca qualcosa.
                    for i in 0..n {
                        for c in 0..frame / 4 {
                            unsafe { ((parts[0].0 + i * frame + c * 4) as *mut u32).write_unaligned(self.mouth << 8) };
                        }
                        self.mouth += 1;
                    }
                } else {
                    for p in &parts {
                        self.heard.extend(unsafe { std::slice::from_raw_parts(p.0 as *const u8, p.1 as usize) });
                    }
                    let l = (self.heard.len() as u64 / frame) as i64 - due as i64;
                    self.level = (self.level.0.min(l), self.level.1.max(l));
                }
                ep.frames = due;
                if tell {
                    self.done.push_back(Done { ep: id, tag, len, ok: true });
                }
            }
            if ep.q.is_empty() {
                ep.next = ep.next.max(now / step * step);
            }
            self.eps.insert(id, ep);
        }
    }
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Model>>, Arc<AtomicU64>);

impl Host for Fake {
    fn high(&self) -> bool {
        self.0.lock().unwrap().high
    }
    fn control(&mut self, s: Setup, data: &mut [u8]) -> Option<usize> {
        let mut m = self.0.lock().unwrap();
        let out = if s.is_in() { vec![] } else { data.to_vec() };
        m.asked.push((s.to_bytes(), out));
        if !s.is_in() {
            return Some(data.len());
        }
        let all: Vec<u8> = match (s.request, s.value >> 8, data.len()) {
            (2, 1, _) => (m.range.len() as u16).to_le_bytes().into_iter().chain(m.range.iter().flatten().flat_map(|v| v.to_le_bytes())).collect(),
            // Volume massimo: +6 dB in UAC2, -3 in UAC1.
            (2, 2, _) => [1u16, 0x8000, 0x0600, 1].iter().flat_map(|v| v.to_le_bytes()).collect(),
            (0x83, 2, _) => (-0x300i16).to_le_bytes().to_vec(),
            _ => return None,
        };
        let n = all.len().min(data.len());
        data[..n].copy_from_slice(&all[..n]);
        Some(n)
    }
    fn ask(&mut self, s: Setup, data: &[u8]) {
        let mut m = self.0.lock().unwrap();
        assert!(m.ask_at.is_none(), "due richieste insieme");
        m.asked.push((s.to_bytes(), data.to_vec()));
        if data.len() >= 3 {
            let ep = if s.request_type == 0x22 { s.index as u8 } else { 0 };
            m.hz.insert(ep, u32::from_le_bytes([data[0], data[1], data[2], 0]));
        }
        m.ask_at = Some((self.1.load(Relaxed) + 2000) * 8);
    }
    fn pipes(&mut self, add: &[Pipe], drop: &[u8]) -> bool {
        let mut m = self.0.lock().unwrap();
        for d in drop {
            assert!(m.eps.remove(d).is_some(), "spento due volte");
        }
        for p in add {
            assert!(m.eps.insert(p.ep, Ep { interval: p.interval, iso: p.kind == Transfer::Isochronous, ..Default::default() }).is_none(), "acceso due volte");
        }
        true
    }
    fn send(&mut self, ep: u8, parts: &[(u64, u32)], tag: u32, tell: bool) {
        let mut m = self.0.lock().unwrap();
        let q = &mut m.eps.get_mut(&ep).expect("endpoint spento").q;
        q.push_back((parts.to_vec(), tag, tell));
        assert!(q.len() <= 160);
    }
    fn kick(&mut self, ep: u8) {
        let now = self.1.load(Relaxed) * 8;
        let mut m = self.0.lock().unwrap();
        let e = m.eps.get_mut(&ep).unwrap();
        if e.from == 0 {
            (e.from, e.next) = (now, now);
        }
    }
    fn done(&mut self) -> Option<Done> {
        let mut m = self.0.lock().unwrap();
        m.go(self.1.load(Relaxed));
        m.done.pop_front()
    }
    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        let mut m = self.0.lock().unwrap();
        m.pages.push(vec![0; bytes / 8 + 1024]);
        let at = (m.pages.last().unwrap().as_ptr() as usize).next_multiple_of(4096);
        Some(Mem { at, bus: at as u64, len: bytes })
    }
    fn free(&mut self, _: Mem) {}
    fn alive(&self) -> bool {
        !self.0.lock().unwrap().gone
    }
}

fn total(mut c: Vec<u8>) -> Vec<u8> {
    let n = c.len() as u16;
    c[2..4].copy_from_slice(&n.to_le_bytes());
    c
}

/// Cuffia UAC1: uscita stereo a 16 o 24 bit, microfono mono. L'uscita a 24 bit non arriva a 96 kHz.
fn headset() -> Vec<u8> {
    let mut c = vec![9, 2, 0, 0, 3, 1, 0, 0x80, 50];
    c.extend([9, 4, 0, 0, 0, 1, 1, 0, 0]);
    c.extend([12, 0x24, 2, 1, 1, 1, 0, 2, 3, 0, 0, 0, 10, 0x24, 6, 5, 1, 1, 1, 2, 2, 0, 9, 0x24, 3, 2, 2, 3, 0, 5, 0]);
    c.extend([12, 0x24, 2, 3, 1, 2, 0, 1, 0, 0, 0, 0, 9, 0x24, 3, 4, 1, 1, 0, 3, 0]);
    for (alt, bytes, hz2, max) in [(1u8, 2u8, 96_000u32, 384u16), (2, 3, 44_100, 288)] {
        c.extend([9, 4, 1, alt, 1, 1, 2, 0, 0, 7, 0x24, 1, 1, 1, 1, 0, 14, 0x24, 2, 1, 2, bytes, 8 * bytes, 2, 0x80, 0xBB, 0]);
        c.extend(&hz2.to_le_bytes()[..3]);
        c.extend([9, 5, 0x01, 0x09, max as u8, (max >> 8) as u8, 1, 0, 0, 7, 0x25, 1, 1, 0, 0, 0]);
    }
    c.extend([9, 4, 2, 1, 1, 1, 2, 0, 0, 7, 0x24, 1, 4, 1, 1, 0, 11, 0x24, 2, 1, 1, 2, 16, 1, 0x80, 0xBB, 0]);
    c.extend([9, 5, 0x82, 0x05, 100, 0, 1, 0, 0]);
    total(c)
}

/// Interfaccia da studio UAC2: quattro uscite e quattro ingressi a 32 bit, un clock solo. Con `back`
/// l'uscita ha l'endpoint di ritorno, se no deve andare al passo dell'ingresso.
fn studio(back: bool) -> Vec<u8> {
    let mut c = vec![9, 2, 0, 0, 3, 1, 0, 0x80, 50];
    c.extend([9, 4, 0, 0, 0, 1, 1, 0x20, 0]);
    c.extend([8, 0x24, 0x0A, 10, 3, 7, 0, 0]);
    c.extend([17, 0x24, 2, 1, 1, 1, 0, 10, 4, 0, 0, 0, 0, 0, 0, 0, 0, 12, 0x24, 3, 2, 3, 6, 0, 1, 10, 0, 0, 0]);
    c.extend([17, 0x24, 2, 3, 3, 6, 0, 10, 4, 0, 0, 0, 0, 0, 0, 0, 0, 12, 0x24, 3, 4, 1, 1, 0, 3, 10, 0, 0, 0]);
    for (iface, term, ep) in [(1u8, 1u8, 0x01u8), (2, 4, 0x82)] {
        let two = back && ep == 1;
        c.extend([9, 4, iface, 1, 1 + two as u8, 1, 2, 0x20, 0, 16, 0x24, 1, term, 0, 1, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0, 6, 0x24, 2, 1, 4, 24]);
        c.extend([7, 5, ep, 0x05, 0x00, 0x04, 1]);
        if two {
            c.extend([7, 5, 0x81, 0x11, 4, 0, 4]);
        }
    }
    total(c)
}

fn plug(cfg: Vec<u8>, high: bool, ppm: i64) -> (Fake, Usb) {
    let frame = if high { [(1, 16), (0x82, 16)] } else { [(1, 4), (0x82, 2)] };
    let m = Model {
        high, ppm, hz: HashMap::new(), frame: frame.into_iter().collect(),
        range: vec![[44_100, 44_100, 0], [48_000, 48_000, 0], [96_000, 192_000, 96_000]],
        eps: HashMap::new(), done: VecDeque::new(), asked: vec![], ask_at: None, heard: vec![], level: (0, 0), mouth: 1, pages: vec![], gone: false, typed: VecDeque::new(), told: vec![], fail: false,
    };
    let f = Fake(Arc::new(Mutex::new(m)), Arc::new(AtomicU64::new(1000)));
    let u = Usb::new(Box::new(f.clone()), &cfg, format!("Prova {}", cfg.len())).map_err(|_| "non è audio").unwrap();
    (f, u)
}

#[test]
fn cuffia_porte_e_volumi() {
    let (f, u) = plug(headset(), false, 0);
    let got: Vec<_> = u.ports().iter().map(|p| (p.input, p.kind, p.ch, p.fmts)).collect();
    assert_eq!(got, [(false, Kind::Usb, 0b10, Fmt::S16.bit() | Fmt::S24.bit()), (true, Kind::Usb, 0b1, Fmt::S16.bit())]);
    // Muto generale spento, i due canali al massimo che la scheda ha: -3 dB.
    let set: Vec<_> = f.0.lock().unwrap().asked.iter().filter(|a| a.0[0] & 0x80 == 0).map(|a| (a.0[3], a.0[2], a.0[5], a.1.clone())).collect();
    assert_eq!(set, [(1, 0, 5, vec![0]), (2, 1, 5, vec![0, 0xFD]), (2, 2, 5, vec![0, 0xFD])]);
    // Le combinazioni che non esistono non si promettono: a 96 kHz ci sono solo 16 bit.
    let c = Config::new;
    assert_eq!(u.fit(0, c(96_000, 2, Fmt::S24)), Some(c(96_000, 2, Fmt::S16)));
    assert_eq!(u.fit(0, c(48_000, 2, Fmt::S24)), Some(c(48_000, 2, Fmt::S24)));
    assert_eq!(u.fit(0, c(22_050, 1, Fmt::U8)), Some(c(44_100, 2, Fmt::S24)));
}

#[test]
fn passa_la_prova_dei_driver() {
    for (cfg, high) in [(headset(), false), (studio(true), true), (studio(false), true)] {
        let (f, mut u) = plug(cfg, high, 300);
        let now = f.1.clone();
        for p in 0..2 {
            let r = conform::run(&mut u, p, 300, &|| now.fetch_add(100, Relaxed));
            assert!(r.is_ok_and(|r| r.tried >= 1 && r.ppm < 6000), "porta {p}: {r:?}");
        }
        let m = f.0.lock().unwrap();
        assert!(m.eps.is_empty(), "chiusa, non lascia niente acceso");
        assert_eq!(m.asked.last().unwrap().0[..5], [1, 11, 0, 0, 2], "alla fine l'interfaccia è a riposo");
    }
}

/// Un'ora di deriva in piccolo: la pancia della scheda non si svuota e non trabocca, con l'orologio
/// storto di 500 milionesimi, sia col ritorno sia seguendo l'ingresso. Ciò che esce è intero.
#[test]
fn segue_l_orologio_della_scheda() {
    for back in [true, false] {
        let (f, u) = plug(studio(back), true, 500);
        let mut e = Engine::new();
        e.grant(SYSTEM, Quota { streams: 8, bytes: 64 << 20 });
        e.add_card(Box::new(u));
        let ramp: Vec<i32> = (1..=48_000 * 20i32).flat_map(|i| [i << 8; 4]).collect();
        let mut raw = vec![0; ramp.len() * 4];
        Fmt::S32.write(&ramp, &mut raw, &mut Dither::new());
        let p = Tube::new(raw.len());
        p.write(&raw);
        e.attach(SYSTEM, To::Out, Config::new(48_000, 4, Fmt::S32), Source::Pipe(p), false).unwrap();
        for t in 0..20_000 {
            f.1.fetch_add(1000, Relaxed);
            e.tick(1000);
            if t == 2000 {
                f.0.lock().unwrap().level = (i64::MAX, i64::MIN);
            }
        }
        let m = f.0.lock().unwrap();
        // In 18 secondi a 500 ppm sarebbero 432 fotogrammi di deriva.
        assert!(m.level.1 - m.level.0 < 60, "ritorno {back}: pancia {:?}", m.level);
        let mut v = vec![0; m.heard.len() / 4];
        Fmt::S32.read(&m.heard, &mut v);
        let first = v.iter().position(|x| *x != 0).unwrap();
        let bad = v[first..].chunks_exact(4).enumerate().find(|(i, f)| f.iter().any(|x| *x != (*i as i32 + 1) << 8));
        assert!(bad.is_none_or(|(i, _)| i > 48_000 * 19), "ritorno {back}: rotto al fotogramma {bad:?}");
    }
}

/// Si registra ogni campione, mentre la stessa scheda suona; le due porte dividono il clock.
#[test]
fn registra_e_suona_insieme() {
    let (f, mut u) = plug(studio(true), true, -400);
    u.open(1, u.fit(1, Config::new(96_000, 4, Fmt::S32)).unwrap()).unwrap();
    assert_eq!(u.fit(0, Config::new(48_000, 2, Fmt::S16)), Some(Config::new(96_000, 4, Fmt::S32)), "il clock è già preso");
    u.close(1);
    let mut e = Engine::new();
    e.grant(SYSTEM, Quota { streams: 8, bytes: 64 << 20 });
    e.add_card(Box::new(u));
    let (rec, play) = (Tube::new(4 << 20), Tube::new(1 << 20));
    let c = Config::new(48_000, 4, Fmt::S32);
    e.attach(SYSTEM, To::Out, c, Source::Pipe(play), false).unwrap();
    e.attach(SYSTEM, To::In, c, Source::Pipe(rec.clone()), false).unwrap();
    for _ in 0..2000 {
        f.1.fetch_add(1000, Relaxed);
        e.tick(1000);
    }
    let mut raw = vec![0; rec.len()];
    rec.read(&mut raw);
    let v: Vec<u32> = raw.chunks_exact(16).map(|b| u32::from_le_bytes([b[4], b[5], b[6], b[7]]) >> 8).collect();
    assert!(v.len() > 48_000 * 19 / 10, "{}", v.len());
    assert!(v.windows(2).all(|w| w[1] == w[0] + 1), "manca un campione");
}

#[test]
fn staccata_lo_dice() {
    let (f, mut u) = plug(studio(true), true, 0);
    u.open(0, u.fit(0, Config::new(48_000, 2, Fmt::S16)).unwrap()).unwrap();
    f.0.lock().unwrap().gone = true;
    assert!(u.pos(0).is_err() && u.open(1, Config::new(48_000, 4, Fmt::S32)).is_err());
    u.close(0);
}

/// Una tastiera MIDI e basta: due cavi in ingresso, uno in uscita.
fn keyboard() -> Vec<u8> {
    let mut c = vec![9, 2, 0, 0, 2, 1, 0, 0x80, 50, 9, 4, 0, 0, 0, 1, 1, 0, 0, 9, 0x24, 1, 0, 1, 9, 0, 1, 1];
    c.extend([9, 4, 1, 0, 2, 1, 3, 0, 0, 7, 0x24, 1, 0, 1, 7, 0]);
    c.extend([9, 5, 0x03, 2, 64, 0, 0, 0, 0, 5, 0x25, 1, 1, 1, 9, 5, 0x83, 2, 64, 0, 0, 0, 0, 6, 0x25, 1, 2, 3, 4]);
    total(c)
}

/// Uno strumento che suona un gradino alto quanto le note giù.
struct Step(Arc<AtomicU64>);

impl Play for Step {
    fn play(&mut self, out: &mut [i32], _: usize) -> bool {
        out.fill((self.0.load(Relaxed) as i32) << 24);
        true
    }
    fn midi(&mut self, m: Msg) {
        match m.bytes() {
            [0x90, _, 1..=127] => _ = self.0.fetch_add(1, Relaxed),
            [0x80 | 0x90, ..] => _ = self.0.fetch_sub(1, Relaxed),
            [0xB0, 123, _] => self.0.store(0, Relaxed),
            _ => {}
        }
    }
}

/// Un tasto suona nel giro in cui arriva; le app lo leggono con la sua ora; ciò che si manda parte. Un
/// trasferimento fallito si rifà, e se la tastiera si stacca nessuna nota resta giù.
#[test]
fn tastiera_midi() {
    let (k, keys) = plug(keyboard(), false, 0);
    let (_, card) = plug(headset(), false, 0);
    assert_eq!(keys.keys(), [false, true, true]);
    let mut e = Engine::new();
    e.add_card(Box::new(card));
    let c = e.add_card(Box::new(keys));
    let down = Arc::new(AtomicU64::new(0));
    let id = e.attach(SYSTEM, To::Out, Config::new(48_000, 2, Fmt::S32), Source::Live(Box::new(Step(down.clone()))), false).unwrap();
    e.listen(SYSTEM, None, Ear::Live(id)).unwrap();
    let ear = Tube::new(1024);
    e.listen(SYSTEM, Some(Dev { card: c, port: 2 }), Ear::Pipe(ear.clone())).unwrap();
    let tick = |e: &mut Engine, n| (0..n).for_each(|_| { k.1.fetch_add(1000, Relaxed); e.tick(1000) });
    tick(&mut e, 5);
    // Cavo 0 e cavo 1 nello stesso pacchetto, più riempitivo.
    let chord = vec![0x09, 0x90, 60, 100, 0x19, 0x90, 64, 90, 0, 0, 0, 0];
    k.0.lock().unwrap().typed.push_back(chord.clone());
    tick(&mut e, 1);
    assert_eq!(down.load(Relaxed), 2);
    assert_eq!(Heard::take(&ear), Some(Heard { at_us: 6000, from: Dev { card: c, port: 2 }, msg: Msg::new(&[0x90, 64, 90]) }));
    assert_eq!(Heard::take(&ear), None);
    // In uscita: tutto in un pacchetto, nel giro dopo.
    assert!((0..5).all(|n| e.say(Dev { card: c, port: 0 }, Msg::new(&[0x90, n, 1]))));
    assert!(!e.say(Dev { card: c, port: 1 }, Msg::new(&[0xF8])), "da un ingresso non si manda");
    tick(&mut e, 1);
    assert_eq!(k.0.lock().unwrap().told.chunks(4).map(|p| p[2]).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    // Un errore ferma l'endpoint finché `rest` non lo rifà.
    k.0.lock().unwrap().fail = true;
    tick(&mut e, 2);
    e.rest();
    k.0.lock().unwrap().typed.push_back(chord);
    tick(&mut e, 3);
    assert_eq!(down.load(Relaxed), 4);
    k.0.lock().unwrap().gone = true;
    e.rest();
    assert_eq!((down.load(Relaxed), e.cards().count(), e.keys().count()), (0, 1, 0));
}

/// Le tastiere suonano lo strumento di casa; quando un'app le ascolta, solo lei.
#[test]
fn strumento_di_casa() {
    let (k, keys) = plug(keyboard(), false, 0);
    let (_, card) = plug(headset(), false, 0);
    let mut e = Engine::new();
    e.add_card(Box::new(card));
    e.add_card(Box::new(keys));
    let down = Arc::new(AtomicU64::new(0));
    let id = e.attach(SYSTEM, To::Out, Config::new(48_000, 2, Fmt::S32), Source::Live(Box::new(Step(down.clone()))), false).unwrap();
    e.house(Some(id));
    assert!(e.live::<Step>(id).is_some() && e.live::<Synth>(id).is_none());
    let press = |e: &mut Engine| {
        k.0.lock().unwrap().typed.push_back(vec![0x09, 0x90, 60, 100]);
        (0..2).for_each(|_| { k.1.fetch_add(1000, Relaxed); e.tick(1000) });
        down.load(Relaxed)
    };
    assert_eq!(press(&mut e), 1);
    let ear = Tube::new(1024);
    let app = e.listen(7, None, Ear::Pipe(ear.clone())).unwrap();
    // Il tasto rimasto giù si spegne, il prossimo va all'app.
    assert_eq!(press(&mut e), 0);
    assert!(Heard::take(&ear).is_some());
    e.detach(app);
    assert_eq!(press(&mut e), 1);
}

/// Staccata e riattaccata: il suono va sulla scheda che resta, poi torna alla sua.
#[test]
fn torna_al_suo_posto() {
    let (_, other) = plug(headset(), false, 0);
    let (f, u) = plug(studio(true), true, 0);
    let mut e = Engine::new();
    e.add_card(Box::new(other));
    let c = e.add_card(Box::new(u));
    let port = Dev { card: c, port: 0 };
    let id = e.attach(SYSTEM, To::Port(port), Config::new(48_000, 2, Fmt::S16), Source::Live(Box::new(Step(Arc::default()))), false).unwrap();
    assert!(e.health(port).is_some());
    f.0.lock().unwrap().gone = true;
    assert!(e.rest());
    assert!(e.health(port).is_none() && e.health(Dev { card: 0, port: 0 }).is_some() && e.status(id).is_some());
    let (_, again) = plug(studio(true), true, 0);
    assert_eq!(e.add_card(Box::new(again)), c);
    assert!(e.health(port).is_some(), "di nuovo sulla sua porta");
}
