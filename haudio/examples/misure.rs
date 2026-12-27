//! Quanto costa e quanto è preciso il motore: `cargo run --release --example misure`.
//! Il tempo è di un core di questa macchina, con le istruzioni di ogni PC a 64 bit (SSE2), come nel kernel.
use std::f64::consts::PI;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;

use haudio::engine::*;
use haudio::fmt::{Dither, Fmt};
use haudio::hal::Config;
use haudio::pipe::Pipe;
use haudio::rate::Rate;
use haudio::soft::Soft;

/// Tiene pieno il tubo di ogni suono e conta solo il tempo dei giri: µs per millesimo di suono.
fn cost(card: Config, app: Config, n: usize, vol: i32, input: bool, us: u64) -> f64 {
    let now: Arc<AtomicU64> = Arc::default();
    let mut e = Engine::new();
    e.add_card(Box::new(Soft::new(now.clone(), 0, 1)));
    e.grant(1, Quota { streams: 64, bytes: 1 << 24 });
    let port = To::Port(Dev { card: 0, port: input as u8 });
    // Il primo suono decide come lavora la scheda.
    let first = e.attach(1, port, card, Source::Pipe(Pipe::new(1 << 16))).unwrap();
    let pipes: Vec<_> = (0..n)
        .map(|_| {
            let p = Pipe::new((app.rate as usize / 20 * app.frame()).max(4096));
            let id = e.attach(1, port, app, Source::Pipe(p.clone())).unwrap();
            e.volume(id, vol);
            p
        })
        .collect();
    e.detach(first);
    let noise: Vec<u8> = (0..1 << 21).scan(1u32, |x, _| { *x = x.wrapping_mul(1664525).wrapping_add(1013904223); Some((*x >> 24) as u8) }).collect();
    let mut bin = vec![0; 1 << 21];
    let (mut spent, mut turns) = (0, 0);
    for t in 0..3_000_000 / us {
        for p in &pipes {
            if input { p.read(&mut bin); } else { p.write(&noise[..p.room() / app.frame() * app.frame()]); }
        }
        now.fetch_add(us, Relaxed);
        let t0 = Instant::now();
        e.tick(us);
        if t * us > 1_000_000 {
            (spent, turns) = (spent + t0.elapsed().as_nanos(), turns + 1);
        }
        if t % 50 == 0 { e.rest(); }
    }
    spent as f64 / turns as f64 / us as f64
}

fn tone(hz: f64, rate: u32, n: usize) -> Vec<i32> {
    (0..n).map(|i| ((2.0 * PI * hz * i as f64 / rate as f64).sin() * 2.0f64.powi(30)) as i32).collect()
}

fn convert(x: &[i32], from: u32, to: u32) -> Vec<i32> {
    let mut r = Rate::new(1, from, to).unwrap();
    let (mut out, mut i, mut b) = (Vec::new(), 0, [0; 48]);
    while i + r.need(48) <= x.len() {
        i += r.run(&x[i..], &mut b);
        out.extend(b.map(|v| 2 * v));
    }
    out.split_off(300 * to.max(from) as usize / from as usize)
}

/// Ampiezza della sinusoide a `hz` e quanto supera tutto il resto (dB), coi minimi quadrati.
fn fit(x: &[i32], hz: f64, rate: u32) -> (f64, f64) {
    let w = 2.0 * PI * hz / rate as f64;
    let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        let ((s, c), v) = ((w * i as f64).sin_cos(), v as f64);
        (ss, cc, sc, xs, xc) = (ss + s * s, cc + c * c, sc + s * c, xs + v * s, xc + v * c);
    }
    let det = ss * cc - sc * sc;
    let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
    let e: f64 = x.iter().enumerate().map(|(i, &v)| (v as f64 - a * (w * i as f64).sin() - b * (w * i as f64).cos()).powi(2)).sum();
    let amp = (a * a + b * b).sqrt();
    (amp / 2.0f64.powi(30), 10.0 * (amp * amp / 2.0 * x.len() as f64 / e.max(1e-9)).log10())
}

fn main() {
    let c = Config::new;
    let hd = c(48_000, 2, Fmt::S32);
    println!("## Costo del giro (µs di processore per millesimo di suono: 10 = 1%)\n");
    for (name, card, app, n, vol, input, us) in [
        ("1 suono stereo, stessa frequenza", hd, hd, 1, UNITY, false, 1000),
        ("1 suono stereo, giri da un quarto di millesimo", hd, hd, 1, UNITY, false, 250),
        ("8 suoni stereo a 16 bit col volume abbassato", hd, c(48_000, 2, Fmt::S16), 8, UNITY / 2, false, 1000),
        ("1 suono da 44,1 a 48 kHz", hd, c(44_100, 2, Fmt::S16), 1, UNITY, false, 1000),
        ("8 suoni da 44,1 a 48 kHz", hd, c(44_100, 2, Fmt::S16), 8, UNITY, false, 1000),
        ("1 suono da 96 a 48 kHz", hd, c(96_000, 2, Fmt::S24), 1, UNITY, false, 1000),
        ("un film 7.1 su due casse", hd, c(48_000, 8, Fmt::S32), 1, UNITY, false, 1000),
        ("un film 7.1 da 44,1 kHz su otto casse", c(48_000, 8, Fmt::S32), c(44_100, 8, Fmt::S32), 1, UNITY, false, 1000),
        ("32 canali in uscita a 96 kHz", c(96_000, 32, Fmt::S24), c(96_000, 32, Fmt::S24), 1, UNITY, false, 1000),
        ("32 canali registrati a 96 kHz", c(96_000, 32, Fmt::S24), c(96_000, 32, Fmt::S24), 1, UNITY, true, 1000),
        ("uscita a 16 bit con rumore di copertura", c(48_000, 2, Fmt::S16), hd, 1, UNITY / 2, false, 1000),
        ("virgola mobile a 64 bit, 192 kHz", c(192_000, 2, Fmt::S32), c(192_000, 2, Fmt::F64), 1, UNITY, false, 1000),
    ] {
        let mut v: Vec<f64> = (0..3).map(|_| cost(card, app, n, vol, input, us)).collect();
        v.sort_by(f64::total_cmp);
        println!("{name:50} {:7.2}", v[0]);
    }

    println!("\n## Precisione del cambio di frequenza (dB)\n");
    println!("{:>7} {:>7} {:>10} {:>10} {:>12} {:>14} {:>10}", "da", "a", "997 Hz", "acuti", "a 20 kHz", "cio' che piega", "attesa ms");
    for (from, to) in [(44_100, 48_000), (48_000, 44_100), (96_000, 48_000), (192_000, 48_000), (48_000, 96_000), (22_050, 48_000), (8_000, 48_000)] {
        let (n, low) = (from as usize / 2, from.min(to));
        let mid = fit(&convert(&tone(997.0, from, n), from, to), 997.0, to).1;
        let hz = 0.42 * low as f64;
        let high = fit(&convert(&tone(hz, from, n), from, to), hz, to).1;
        let top = (0.4535 * low as f64).min(20_000.0); // 20 kHz a 44,1
        let edge = 20.0 * fit(&convert(&tone(top, from, n), from, to), top, to).0.log10();
        // Ciò che sta oltre la metà di `to` non deve tornare indietro; salendo, le immagini sono negli acuti.
        let fold = (1..20)
            .map(|k| to as f64 * (0.5 + 0.05 * k as f64) * 1.09)
            .filter(|&hz| hz < from as f64 / 2.0)
            .map(|hz| convert(&tone(hz, from, n), from, to).iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / to as f64 * 2.0)
            .map(|p| 10.0 * (p / 2.0f64.powi(59)).max(1e-20).log10())
            .fold(f64::NEG_INFINITY, f64::max);
        let fold = if fold.is_finite() { format!("{fold:.1}") } else { "-".into() };
        println!("{from:7} {to:7} {mid:10.1} {high:10.1} {edge:12.3} {fold:>14} {:10.2}", Rate::new(1, from, to).unwrap().delay() as f64 * 1000.0 / from as f64);
    }

    println!("\n## Formati: rumore aggiunto a una nota da 997 Hz (dB sotto il massimo)\n");
    let x = tone(997.0, 48_000, 48_000);
    for f in Fmt::ALL {
        let (mut b, mut y) = (vec![0; x.len() * f.bytes()], vec![0; x.len()]);
        f.write(&x, &mut b, &mut Dither::new());
        f.read(&b, &mut y);
        let e: f64 = x.iter().zip(&y).map(|(a, b)| (*a as f64 - *b as f64).powi(2)).sum::<f64>() / x.len() as f64;
        println!("{:6} {:7.1}", format!("{f:?}"), 10.0 * (e.max(1e-3) / 2.0f64.powi(61)).log10());
    }
}
