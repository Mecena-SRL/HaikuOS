//! Il codec SBC e la scheda delle cuffie Bluetooth, in SBC e in AAC, contro una cuffia finta.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::Arc;

use haudio::blue::{Air, Blue, Music, Path};
use haudio::engine::{Dev, Engine, Source, To};
use haudio::fmt::Fmt;
use haudio::hal::{Config, Kind};
use haudio::pipe::Pipe;
use haudio::sbc::*;
use prisma::audio::aac::{enc::DELAY, AacDecoder};

mod cuffia;
use cuffia::*;

/// Il filtro, andata e ritorno.
const LATE: usize = 73;

/// Tre note per canale, diverse.
fn notes(rate: u32, ch: usize, n: usize) -> Vec<i32> {
    let w = |t: usize, f: f64| (t as f64 * f * std::f64::consts::TAU / rate as f64).sin();
    (0..n * ch).map(|i| {
        let (t, k) = (i / ch, (i % ch) as f64);
        ((w(t, 220.0 + 110.0 * k) + w(t, 1397.0 - 300.0 * k) * 0.5 + w(t, 5200.0 + 900.0 * k) * 0.2) * 0.4 * i32::MAX as f64) as i32
    }).collect()
}

fn unit(v: &[i32]) -> Vec<f64> {
    v.iter().map(|v| *v as f64 / 2f64.powi(31)).collect()
}

#[test]
fn si_legge_ciò_che_si_scrive() {
    let conf = |rate, mode, blocks, bitpool| Conf { rate, mode, blocks, bitpool };
    for (c, db) in [
        (conf(44_100, Mode::Joint, 16, 53), 50.0),
        (conf(48_000, Mode::Joint, 16, 51), 50.0),
        (conf(48_000, Mode::Stereo, 16, 51), 45.0),
        (conf(44_100, Mode::Dual, 8, 40), 50.0),
        (conf(48_000, Mode::Mono, 12, 31), 45.0),
        (conf(16_000, Mode::Mono, 16, 31), 40.0),
        (conf(32_000, Mode::Joint, 4, 35), 35.0),
    ] {
        let (mut w, mut r) = (Sbc::new(c), Reader::new());
        let pcm = notes(c.rate, c.ch(), c.frames() * 100);
        let mut b = vec![0xAA; MAX_FRAME];
        let mut got = Vec::new();
        for p in pcm.chunks(c.frames() * c.ch()) {
            let n = w.frame(p, &mut b);
            assert_eq!(n, c.bytes());
            let (is, x, _) = r.frame(&b[..n]).expect("blocco rovinato");
            assert_eq!(is, c);
            got.extend(x);
        }
        let x = snr(&unit(&pcm), &got, c.ch(), LATE, 500);
        assert!(x > db, "{c:?}: {x:.1} dB");
    }
}

/// La voce: blocchi da 57 byte, e un lettore che dice le stesse cose di quello di prova. Un blocco perso non scrocchia.
#[test]
fn voce_a_16_khz() {
    let c = Conf::VOICE;
    assert_eq!((c.frames(), c.bytes()), (VOICE_FRAMES, VOICE_BYTES));
    let (mut w, mut r, mut e) = (Sbc::new(c), Reader::new(), Ear::default());
    // Una voce: 220 Hz e le sue armoniche.
    let pcm: Vec<i32> = (0..120 * 200).map(|t| ((1..12).map(|k| (t as f64 * 220.0 * k as f64 * std::f64::consts::TAU / 16e3).sin() / k as f64).sum::<f64>() * 0.3 * i32::MAX as f64) as i32).collect();
    let (mut b, mut got, mut lost, mut worst) = ([0xAA; 57], Vec::new(), Vec::new(), 0f64);
    let mut deaf = Ear::default();
    for (k, p) in pcm.chunks(120).enumerate() {
        assert_eq!(w.frame(p, &mut b), 57);
        assert_eq!(b[..3], [0xAD, 0, 0]);
        let (_, x, _) = r.frame(&b).expect("blocco rovinato");
        let mut y = [0; 120];
        assert!(e.frame(&b, &mut y));
        worst = x.iter().zip(unit(&y)).fold(worst, |w, (a, b)| w.max((a - b).abs()));
        got.extend(unit(&y));
        if k % 50 == 25 {
            b[5] ^= 0x10;
        }
        assert_eq!(deaf.frame(&b, &mut y), k % 50 != 25);
        lost.extend(unit(&y));
    }
    assert!(worst < 1e-5, "{worst}");
    let x = snr(&unit(&pcm), &got, 1, LATE, 500);
    assert!(x > 25.0, "{x:.1} dB");
    // Lo scalino più alto fra due campioni resta quello della voce.
    let step = |v: &[f64]| v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    assert!(step(&lost) < step(&got) * 1.3, "{} {}", step(&lost), step(&got));
    assert!(!e.frame(&[], &mut [0; 120]) && !e.frame(&[0xAD; 57], &mut [0; 120]));
}

#[test]
fn accordo() {
    assert_eq!(Conf::a2dp([0x21, 0x15, 53, 53]), JOINT);
    assert_eq!(Conf::a2dp([0x18, 0x45, 20, 20]), Conf { rate: 48_000, mode: Mode::Mono, blocks: 8, bitpool: 20 });
}

/// Il silenzio resta silenzio, e il suono più forte che c'è non fa il giro.
#[test]
fn estremi() {
    let c = Conf { rate: 48_000, mode: Mode::Joint, blocks: 16, bitpool: 51 };
    let (mut w, mut r) = (Sbc::new(c), Reader::new());
    let mut b = vec![0; MAX_FRAME];
    let mut run = |f: &dyn Fn(usize) -> i32| {
        (0..20).flat_map(|k| {
            let pcm: Vec<i32> = (0..256).map(|i| f(k * 256 + i)).collect();
            let n = w.frame(&pcm, &mut b);
            r.frame(&b[..n]).unwrap().1
        }).collect::<Vec<f64>>()
    };
    assert!(run(&|_| 0).iter().all(|x| x.abs() < 1e-3));
    let loud = run(&|i| if i / 2 / 40 % 2 == 0 { i32::MAX } else { i32::MIN });
    assert!(loud[600..].iter().enumerate().all(|(i, x)| x.abs() < 1.5 && ((i + 600 - LATE * 2) / 2 % 40 > 34 || (i + 600 - LATE * 2) / 2 % 40 < 5 || x.abs() > 0.6)));
    assert!(run(&|_| 0)[400..].iter().all(|x| x.abs() < 1e-3));
}

static KICKS: AtomicUsize = AtomicUsize::new(0);

/// Conta la memoria presa da ogni filo: in un giro del motore non se ne prende.
struct Count;
thread_local!(static TAKEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
unsafe impl std::alloc::GlobalAlloc for Count {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        _ = TAKEN.try_with(|t| t.set(t.get() + 1));
        unsafe { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(p, l) }
    }
}
#[global_allocator]
static COUNT: Count = Count;

/// Come vuole la musica la cuffia finta.
#[derive(Clone, Copy)]
enum Want {
    Sbc(Conf),
    Aac([u8; 6]),
}
/// 44,1 kHz stereo, fino a 256 kbit/s.
const AAC: Want = Want::Aac([0x80, 1, 4, 0x83, 0xE8, 0]);

struct Bench {
    now: Arc<AtomicU64>,
    e: Engine,
    air: Arc<Air>,
    path: Path,
    want: Want,
    r: Reader,
    aac: Option<AacDecoder>,
    /// Il messaggio più lungo, e quanti byte in tutto.
    long: usize,
    all: usize,
    part: Vec<u8>,
    seq: Option<u16>,
    /// Suono letto, e messaggi saltati.
    got: Vec<f64>,
    lost: usize,
}

const OUT: Dev = Dev { card: 0, port: 0 };

impl Bench {
    fn new(want: Want, mtu: usize, acl: usize) -> Bench {
        let music = match want {
            Want::Sbc(c) => Music::sbc(c),
            Want::Aac(b) => Music::aac(b, mtu).unwrap(),
        };
        let (now, air, path) = (Arc::new(AtomicU64::new(5_000_000)), Air::new(), Path { handle: 0x2A, cid: 0x41, mtu, acl });
        let mut e = Engine::new();
        let t = now.clone();
        e.add_card(Box::new(Blue::new("Cuffie".into(), music, path, air.clone(), Box::new(move || t.load(Relaxed)), || _ = KICKS.fetch_add(1, Relaxed))));
        Bench { now, e, air, path, want, r: Reader::new(), aac: None, long: 0, all: 0, part: Vec::new(), seq: None, got: Vec::new(), lost: 0 }
    }
    fn tick(&mut self) {
        self.now.fetch_add(1000, Relaxed);
        let was = TAKEN.get();
        self.e.tick(1000);
        assert_eq!(TAKEN.get(), was, "memoria presa in un giro");
    }
    /// La cuffia prende tutto quello che c'è nel tubo.
    fn hear(&mut self) {
        while !self.air.pipe.is_empty() {
            let mut h = [0; 4];
            assert_eq!(self.air.pipe.read(&mut h), 4);
            let (a, n) = (u16::from_le_bytes([h[0], h[1]]), u16::from_le_bytes([h[2], h[3]]) as usize);
            assert!(n <= self.path.acl && a & 0xFFF == self.path.handle);
            assert_eq!(a >> 12, if self.part.is_empty() { 2 } else { 1 });
            let mut x = vec![0; n];
            assert_eq!(self.air.pipe.read(&mut x), n);
            self.part.extend(x);
            let len = u16::from_le_bytes([self.part[0], self.part[1]]) as usize;
            if self.part.len() < 4 + len {
                continue;
            }
            let m = std::mem::take(&mut self.part);
            let sbc = matches!(self.want, Want::Sbc(_));
            assert!(m.len() == 4 + len && len <= self.path.mtu && m[2..6] == [0x41, 0, 0x80, if sbc { 96 } else { 0x80 | 96 }]);
            (self.long, self.all) = (self.long.max(len), self.all + len);
            let seq = u16::from_be_bytes([m[6], m[7]]);
            self.lost += self.seq.map_or(0, |s| seq.wrapping_sub(s + 1) as usize);
            self.seq = Some(seq);
            let Want::Sbc(conf) = self.want else {
                let (asc, data) = latm(&m[16..]).expect("messaggio rovinato");
                let mut out = Vec::new();
                self.aac.get_or_insert_with(|| AacDecoder::new(&asc).unwrap()).decode(&data, &mut out).unwrap();
                self.got.extend(unit(&out));
                continue;
            };
            let mut at = 17;
            for _ in 0..m[16] {
                let (c, x, n) = self.r.frame(&m[at..]).expect("blocco rovinato");
                assert_eq!(c, conf);
                self.got.extend(x);
                at += n;
            }
            assert_eq!(at, m.len());
        }
    }
}

const JOINT: Conf = Conf { rate: 44_100, mode: Mode::Joint, blocks: 16, bitpool: 53 };

#[test]
fn dal_motore_alla_cuffia() {
    // Controller con pacchetti grandi, e uno che spezza.
    for (want, acl) in [(Want::Sbc(JOINT), 1021), (Want::Sbc(JOINT), 310), (AAC, 1021), (AAC, 310)] {
        let sbc = matches!(want, Want::Sbc(_));
        let mut b = Bench::new(want, 895, acl);
        let d = b.e.default_port(false).unwrap();
        assert_eq!((d, b.e.ports().next().unwrap().2.kind), (OUT, Kind::Bluetooth));
        let pcm = notes(44_100, 2, 44_100);
        let p = Pipe::new(pcm.len() * 4);
        p.write(&pcm.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        let id = b.e.attach(1, To::Port(OUT), Config::new(44_100, 2, Fmt::S32), Source::Pipe(p)).unwrap();
        // La cuffia dorme ancora mezzo secondo: l'inizio la aspetta.
        assert!(b.air.want.load(Relaxed));
        for _ in 0..500 {
            b.tick();
            b.hear();
        }
        assert!(b.got.is_empty());
        b.air.live.store(true, Relaxed);
        b.air.late.store(180_000, Relaxed);
        for _ in 0..1200 {
            b.tick();
            b.hear();
        }
        // Il ritardo dichiarato conta la cuffia e il messaggio da riempire, non solo l'anticipo del motore.
        let own = if sbc { 0 } else { 45_000 };
        assert!((190_000 + own..240_000 + own).contains(&b.e.status(id).unwrap().delay_us), "{:?}", b.e.status(id));
        assert_eq!((b.lost, b.e.health(OUT).unwrap().xruns), (0, 0));
        // Dove comincia: il silenzio prima del suono è l'anticipo del motore.
        let from = b.got.iter().position(|x| x.abs() > 0.02).unwrap() / 2;
        let best = (from.saturating_sub(90)..from + 90).map(|l| snr(&unit(&pcm)[..40_000 * 2], &b.got, 2, l, 500)).fold(f64::MIN, f64::max);
        assert!(best > if sbc { 50.0 } else { 40.0 }, "{best:.1} dB");
        if !sbc {
            // Il silenzio prima della nota è quello del codec e dell'anticipo; e un blocco sta in una trasmissione.
            assert!((DELAY..DELAY + 1024).contains(&from) && b.long <= 895 && b.all / 675 < b.got.len() / 2048, "{from} {} {}", b.long, b.all);
        }
        b.e.detach(id);
        for _ in 0..5000 {
            b.tick();
            b.e.rest();
        }
        assert!(!b.air.want.load(Relaxed), "la cuffia non riposa");
    }
    assert!(KICKS.load(Relaxed) > 0);
}

/// La radio si ferma per un secondo: si perde quel secondo e basta, senza ritardo in più.
#[test]
fn radio_ferma() {
    let mut b = Bench::new(Want::Sbc(JOINT), 895, 1021);
    b.air.live.store(true, Relaxed);
    let p = Pipe::new(4096);
    b.e.attach(1, To::Port(OUT), Config::new(44_100, 2, Fmt::S32), Source::Pipe(p.clone())).unwrap();
    for t in 0..3000 {
        p.write(&[0; 45 * 8]);
        b.tick();
        if !(1000..2000).contains(&t) {
            b.hear();
        }
    }
    // Nel tubo ce ne stanno 13, uno ogni 14,5 ms.
    assert!((50..62).contains(&b.lost), "{}", b.lost);
    // Se ne va: il motore toglie la scheda.
    b.air.gone.store(true, Relaxed);
    b.tick();
    b.e.rest();
    assert!(b.e.ports().next().is_none() || b.e.default_port(false).is_none());
}

/// Una cuffia che parla e ascolta: la radio ha un orologio suo (`ppm`) e pezzi suoi, e di ciò che arriva controlla tutto.
struct Radio {
    wide: bool,
    ppm: i64,
    /// Byte per pezzo sul filo, tempo passato, pezzi fatti.
    size: usize,
    at: f64,
    done: usize,
    enc: Sbc,
    /// Da dire, e quanti campioni detti.
    out: Vec<u8>,
    t: usize,
    /// Sentito: byte non ancora letti, e suono.
    part: Vec<u8>,
    r: Reader,
    got: Vec<f64>,
    seq: Option<u8>,
    /// Pezzi che non c'erano quando servivano; il più che ha aspettato.
    late: usize,
    most: usize,
    /// Il filo tiene ciò che lei dice, e poi lo dà tutto insieme.
    held: Option<Vec<u8>>,
}

impl Radio {
    fn new(wide: bool, size: usize, ppm: i64) -> Radio {
        // Comincia a metà di un blocco, come capita.
        Radio { wide, ppm, size, at: 0.0, done: 0, enc: Sbc::new(Conf::VOICE), out: vec![0x55; if wide { 23 } else { 0 }], t: 0, part: Vec::new(), r: Reader::new(), got: Vec::new(), seq: None, late: 0, most: 0, held: None }
    }

    fn say(&mut self) {
        let hz = if self.wide { 16_000.0 } else { 8_000.0 };
        let pcm: Vec<i32> = (0..120).map(|i| ((((self.t + i) as f64) * 500.0 * std::f64::consts::TAU / hz).sin() * 0.5 * i32::MAX as f64) as i32).collect();
        self.t += 120;
        if self.wide {
            let mut b = [0; 57];
            self.enc.frame(&pcm, &mut b);
            self.out.extend([1, [0x08, 0x38, 0xC8, 0xF8][self.t / 120 % 4]]);
            self.out.extend(b);
            self.out.push(0);
        } else {
            self.out.extend(pcm.iter().flat_map(|v| ((v >> 16) as i16).to_le_bytes()));
        }
    }

    /// Un millesimo dell'orologio del computer. Falso: per questo giro non parte niente.
    fn tick(&mut self, air: &Air, loses: bool) {
        self.at += (if self.wide { 8.0 } else { 16.0 }) * (1.0 + self.ppm as f64 / 1e6);
        while (self.done + 1) as f64 * self.size as f64 <= self.at {
            self.done += 1;
            while self.out.len() < self.size {
                self.say();
            }
            let b: Vec<u8> = self.out.drain(..self.size).collect();
            if let Some(h) = &mut self.held {
                h.extend(b);
            } else if !loses {
                assert_eq!(air.heard.write(&b), b.len(), "nessuno ascolta");
            }
            let mut b = vec![0; self.size];
            self.most = self.most.max(air.said.len());
            if air.said.len() < self.size {
                self.late += self.got.len().min(1);
                continue;
            }
            air.said.read(&mut b);
            self.part.extend(b);
        }
        // Meno di 6 ms in coda: chi manda lo dice.
        if air.said.len() < if self.wide { 48 } else { 96 } {
            air.dry.store(true, Relaxed);
        }
        while self.wide && self.part.len() >= 60 {
            let b: Vec<u8> = self.part.drain(..60).collect();
            let seq = [0x08, 0x38, 0xC8, 0xF8].iter().position(|s| *s == b[1]).expect("segno") as u8;
            assert!(b[0] == 1 && b[59] == 0 && self.seq.is_none_or(|s| (s + 1) % 4 == seq));
            self.seq = Some(seq);
            self.got.extend(self.r.frame(&b[2..59]).expect("blocco rovinato").1);
        }
        if !self.wide {
            self.got.extend(self.part.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f64 / 32768.0));
            self.part.clear();
        }
    }
}

/// Campioni che non somigliano a quelli di `n` prima, dove la nota c'è.
fn bent(v: &[f64], n: usize) -> usize {
    (n..v.len()).filter(|&i| (v[i] - v[i - n]).abs() > 0.02).count()
}

#[test]
fn dalla_musica_alla_voce_e_ritorno() {
    let sbc = Want::Sbc(JOINT);
    for (want, wide, size, ppm) in [(sbc, true, 24, 300), (sbc, true, 60, -300), (sbc, false, 48, 300), (sbc, false, 48, -300), (AAC, true, 60, 300), (AAC, false, 48, -300)] {
        let mut b = Bench::new(want, 895, 1021);
        // Senza microfono la porta c'è ma è vuota.
        assert!(b.e.ports().any(|(_, _, p)| p.input && !p.plugged) && !b.e.rest());
        b.air.mic.store(true, Relaxed);
        assert!(b.e.rest() && b.e.ports().all(|(_, _, p)| p.plugged));
        b.air.live.store(true, Relaxed);
        // Una nota nelle cuffie: 1 kHz da una parte e dall'altra.
        let note = Pipe::new(1 << 20);
        let mut t = 0u64;
        let mut play = |p: &Pipe, now: u64| {
            while t * 1000 < (now + 50_000) * 441 / 10 {
                let v = ((t as f64 * 1000.0 * std::f64::consts::TAU / 44_100.0).sin() * 0.5 * i32::MAX as f64) as i32;
                if p.room() >= 8 {
                    p.write(&[v.to_le_bytes(), v.to_le_bytes()].concat());
                }
                t += 1;
            }
        };
        let from = b.now.load(Relaxed);
        let out = b.e.attach(1, To::Port(OUT), Config::new(44_100, 2, Fmt::S32), Source::Pipe(note.clone())).unwrap();
        let music = |b: &mut Bench, play: &mut dyn FnMut(&Pipe, u64)| {
            b.got.clear();
            for _ in 0..1000 {
                play(&note, b.now.load(Relaxed) - from);
                b.tick();
                b.hear();
            }
            let left: Vec<f64> = b.got.iter().step_by(2).copied().collect();
            assert!(left.len() > 40_000 && bent(&left[8_000..], 441) == 0, "{} {}", left.len(), bent(&left[8_000..], 441));
        };
        music(&mut b, &mut play);
        // Qualcuno ascolta: la cuffia si prepara per mezzo secondo, e chi registra riceve silenzio ma a tempo.
        let ear = Pipe::new(1 << 20);
        let id = b.e.attach(1, To::In, Config::new(48_000, 1, Fmt::S32), Source::Pipe(ear.clone())).unwrap();
        assert!(b.air.ear.load(Relaxed));
        let mut mic = Vec::new();
        let mut take = |ear: &Pipe| {
            let mut x = vec![0; ear.len()];
            ear.read(&mut x);
            mic.extend(x.chunks(4).map(|c| i32::from_le_bytes(c.try_into().unwrap()) as f64 / 2f64.powi(31)));
            mic.len()
        };
        b.air.live.store(false, Relaxed);
        for _ in 0..500 {
            play(&note, b.now.load(Relaxed) - from);
            b.tick();
            b.hear();
        }
        assert!((23_000..24_100).contains(&take(&ear)));
        b.air.voice.store(1 + wide as u8, Relaxed);
        let mut r = Radio::new(wide, size, ppm);
        for k in 0..20_000 {
            play(&note, b.now.load(Relaxed) - from);
            // Un giro ogni tanto arriva tardi.
            if k % 97 > 2 {
                b.e.tick(1000);
            }
            // E ogni tanto un pezzo della radio si perde sul filo: chi ascolta la cuffia non se ne accorge.
            r.tick(&b.air, k % 3000 == 2999);
            b.now.fetch_add(1000, Relaxed);
            take(&ear);
        }
        assert_eq!((r.late, b.e.health(OUT).unwrap().xruns, b.air.pipe.is_empty()), (0, 0, true), "{wide} {size} {ppm}");
        // Più di 35 ms in attesa di partire non ce ne sono mai.
        assert!(r.most <= 35 * if wide { 8 } else { 16 }, "{}", r.most);
        let hz = if wide { 16 } else { 8 };
        assert!(bent(&r.got[500 * hz..], hz) == 0, "{} storti di {}", bent(&r.got[500 * hz..], hz), r.got.len());
        assert!(r.got[500 * hz..].iter().fold(0f64, |m, v| m.max(v.abs())) > 0.45);
        let n = take(&ear);
        assert!((n as i64 - 48 * 20_500).abs() < 48 * 40 + 48 * 20_500 * ppm.abs() / 1_000_000, "{n}");
        // Dal microfono: intero, salvo dove il filo ha perso.
        assert!(bent(&mic[26_000..], 96) < 7 * 48 * 25, "{}", bent(&mic[26_000..], 96));
        assert_eq!((bent(&mic[26_000..160_000], 96), b.e.status(id).unwrap().starved), (0, 0));
        // Dalla radio non arriva niente per mezzo secondo: il microfono tace e basta, poi tutto riprende.
        let was = mic.len();
        for k in 0..2_000 {
            play(&note, b.now.load(Relaxed) - from);
            r.tick(&b.air, (500..1000).contains(&k));
            b.tick();
            ear.clear();
        }
        r.late = 0;
        r.got.clear();
        for _ in 0..3_000 {
            play(&note, b.now.load(Relaxed) - from);
            r.tick(&b.air, false);
            b.tick();
        }
        assert!(was > 0 && r.late == 0 && bent(&r.got[hz * 100..], hz) == 0 && r.most <= 35 * if wide { 8 } else { 16 }, "{} {}", r.late, r.most);
        // Nessuno ascolta più: torna la musica.
        b.e.detach(id);
        b.air.voice.store(0, Relaxed);
        for _ in 0..3500 {
            play(&note, b.now.load(Relaxed) - from);
            b.tick();
            b.e.rest();
        }
        assert!(!b.air.ear.load(Relaxed));
        b.air.live.store(true, Relaxed);
        music(&mut b, &mut play);
        b.e.detach(out);
    }
}

/// Come fanno i controller all'inizio, e gli emulatori sempre: per un po' dalla radio non arriva niente, poi tutto
/// insieme, mentre lei intanto prende. Il suono che parte non ha buchi.
#[test]
fn la_voce_arriva_a_mucchi() {
    for (wide, size) in [(true, 24), (true, 60), (false, 48)] {
        let mut b = Bench::new(Want::Sbc(JOINT), 895, 1021);
        (b.air.mic.store(true, Relaxed), b.air.live.store(true, Relaxed));
        b.e.rest();
        let note = Pipe::new(1 << 20);
        (0..100_000).for_each(|i| _ = note.write(&[(((i as f64 * 1000.0 * std::f64::consts::TAU / 44_100.0).sin() * 0.5 * i32::MAX as f64) as i32); 2].map(i32::to_le_bytes).concat()));
        b.e.attach(1, To::Port(OUT), Config::new(44_100, 2, Fmt::S32), Source::Pipe(note)).unwrap();
        b.e.attach(1, To::In, Config::new(48_000, 1, Fmt::S32), Source::Pipe(Pipe::new(1 << 10))).unwrap();
        (0..100).for_each(|_| b.tick());
        b.air.voice.store(1 + wide as u8, Relaxed);
        let mut r = Radio::new(wide, size, 0);
        for k in 0..2000 {
            match k % 700 {
                0 => r.held = Some(Vec::new()),
                60 => _ = r.held.take().map(|h| b.air.heard.write(&h)),
                _ => {}
            }
            r.tick(&b.air, false);
            b.tick();
        }
        let hz = if wide { 16 } else { 8 };
        let bad: Vec<usize> = (40 * hz..r.got.len()).filter(|&i| (r.got[i] - r.got[i - hz]).abs() > 0.02).collect();
        assert!(bad.is_empty() && r.got.len() > 1900 * hz, "{wide} {size}: {} storti, il primo a {:?}, {} in ritardo, {} suoni", bad.len(), bad.first(), r.late, r.got.len());
    }
}

/// I nostri messaggi AAC letti da ffmpeg, se c'è: la stessa nota.
#[test]
fn latm_come_ffmpeg() {
    use std::process::Command;
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let mut b = Bench::new(AAC, 895, 1021);
    b.air.live.store(true, Relaxed);
    let pcm = notes(44_100, 2, 44_100);
    let p = Pipe::new(pcm.len() * 4);
    p.write(&pcm.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
    b.e.attach(1, To::Port(OUT), Config::new(44_100, 2, Fmt::S32), Source::Pipe(p)).unwrap();
    let mut file = Vec::new();
    for _ in 0..1100 {
        b.tick();
        while !b.air.pipe.is_empty() {
            let mut h = [0; 4];
            b.air.pipe.read(&mut h);
            let mut m = vec![0; u16::from_le_bytes([h[2], h[3]]) as usize];
            b.air.pipe.read(&mut m);
            // In un file, davanti a ogni messaggio: 11 bit di segno e 13 di lunghezza (LOAS).
            let m = &m[16..];
            file.extend([0x56, 0xE0 | (m.len() >> 8) as u8, m.len() as u8]);
            file.extend(m);
        }
    }
    let name = std::env::temp_dir().join(format!("haudio-latm-{}", std::process::id()));
    std::fs::write(&name, file).unwrap();
    let o = Command::new("ffmpeg").args(["-v", "error", "-xerror", "-f", "loas", "-i"]).arg(&name).args(["-f", "f64le", "-"]).output().unwrap();
    _ = std::fs::remove_file(&name);
    assert!(o.status.success() && o.stderr.is_empty(), "{}", String::from_utf8_lossy(&o.stderr));
    let got: Vec<f64> = o.stdout.chunks_exact(8).map(|b| f64::from_le_bytes(b.try_into().unwrap())).collect();
    let best = (0..3 * 1024).map(|l| snr(&unit(&pcm)[..38_000 * 2], &got, 2, l, 500)).fold(f64::MIN, f64::max);
    assert!(best > 40.0, "{best:.1} dB");
}
