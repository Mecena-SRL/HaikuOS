//! Il codec SBC e la scheda delle cuffie Bluetooth, contro una cuffia finta.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::Arc;

use haudio::blue::{Air, Blue, Path};
use haudio::engine::{Dev, Engine, Source, To};
use haudio::fmt::Fmt;
use haudio::hal::{Config, Kind};
use haudio::pipe::Pipe;
use haudio::sbc::*;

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

struct Bench {
    now: Arc<AtomicU64>,
    e: Engine,
    air: Arc<Air>,
    path: Path,
    conf: Conf,
    r: Reader,
    part: Vec<u8>,
    seq: Option<u16>,
    /// Suono letto, e messaggi saltati.
    got: Vec<f64>,
    lost: usize,
}

const OUT: Dev = Dev { card: 0, port: 0 };

impl Bench {
    fn new(conf: Conf, mtu: usize, acl: usize) -> Bench {
        let (now, air, path) = (Arc::new(AtomicU64::new(5_000_000)), Air::new(), Path { handle: 0x2A, cid: 0x41, mtu, acl });
        let mut e = Engine::new();
        let t = now.clone();
        e.add_card(Box::new(Blue::new("Cuffie".into(), conf, path, air.clone(), Box::new(move || t.load(Relaxed)), || _ = KICKS.fetch_add(1, Relaxed))));
        Bench { now, e, air, path, conf, r: Reader::new(), part: Vec::new(), seq: None, got: Vec::new(), lost: 0 }
    }
    fn tick(&mut self) {
        self.now.fetch_add(1000, Relaxed);
        self.e.tick(1000);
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
            assert!(m.len() == 4 + len && len <= self.path.mtu && m[2..6] == [0x41, 0, 0x80, 96]);
            let seq = u16::from_be_bytes([m[6], m[7]]);
            self.lost += self.seq.map_or(0, |s| seq.wrapping_sub(s + 1) as usize);
            self.seq = Some(seq);
            let mut at = 17;
            for _ in 0..m[16] {
                let (c, x, n) = self.r.frame(&m[at..]).expect("blocco rovinato");
                assert_eq!(c, self.conf);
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
    for acl in [1021, 310] {
        let mut b = Bench::new(JOINT, 895, acl);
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
        assert!((190_000..240_000).contains(&b.e.status(id).unwrap().delay_us), "{:?}", b.e.status(id));
        assert_eq!((b.lost, b.e.health(OUT).unwrap().xruns), (0, 0));
        // Dove comincia: il silenzio prima del suono è l'anticipo del motore.
        let from = b.got.iter().position(|x| x.abs() > 0.02).unwrap() / 2;
        let best = (from.saturating_sub(90)..from + 10).map(|l| snr(&unit(&pcm)[..40_000 * 2], &b.got, 2, l, 500)).fold(f64::MIN, f64::max);
        assert!(best > 50.0, "{best:.1} dB");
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
    let mut b = Bench::new(JOINT, 895, 1021);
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
