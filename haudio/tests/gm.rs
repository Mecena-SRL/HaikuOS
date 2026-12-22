//! I suoni General MIDI: tutti suonano, intonati, allo stesso volume, e quelli tenuti girano senza scatti.
#![cfg(feature = "gm")]

use std::sync::Arc;

use haudio::engine::Play;
use haudio::gm;
use haudio::midi::Msg;
use haudio::synth::{Synth, Zone, DRUMS, RATE};

fn note(key: u16, zones: &[Arc<Zone>], k: u8, secs: f64, off: f64) -> Vec<f64> {
    let mut s = Synth::new();
    s.add(key, zones.iter().cloned());
    let ch = if key & DRUMS != 0 { 9 } else { 0 };
    s.midi(Msg::new(&[0xB0 | ch, 91, 0]));
    s.midi(Msg::new(&[0xC0 | ch, key as u8 & 127]));
    s.midi(Msg::new(&[0x90 | ch, k, 100]));
    let mut o = vec![0i32; (secs * RATE as f64) as usize * 2];
    let (a, b) = o.split_at_mut(((off * RATE as f64) as usize * 2).min((secs * RATE as f64) as usize * 2));
    s.play(a, 2);
    s.midi(Msg::new(&[0x80 | ch, k, 0]));
    s.play(b, 2);
    o.chunks(2).map(|f| (f[0] as f64 + f[1] as f64) / 2f64.powi(32)).collect()
}

fn loud(x: &[f64]) -> f64 {
    let w = RATE as usize / 10;
    10.0 * x.chunks(w).map(|c| c.iter().map(|v| v * v).sum::<f64>() / w as f64).fold(1e-12, f64::max).log10()
}

/// Altezza (Hz) vicino a `f`: il periodo che somiglia di più a sé stesso, con la parabola.
fn pitch(x: &[f64], f: f64) -> f64 {
    let p = RATE as f64 / f;
    // Due periodi: chi ha un oscillatore un'ottava sotto torna uguale solo lì.
    let n = 2.0;
    let c = |lag: usize| x[..4800].iter().zip(&x[lag..]).map(|(a, b)| a * b).sum::<f64>() / (x[lag..lag + 4800].iter().map(|v| v * v).sum::<f64>()).sqrt();
    let (lo, hi) = ((p * n * 0.975) as usize, (p * n * 1.025) as usize + 1);
    let best = (lo..=hi).max_by(|&a, &b| c(a).total_cmp(&c(b))).unwrap();
    let (a, b, d) = (c(best - 1), c(best), c(best + 1));
    RATE as f64 * n / (best as f64 + 0.5 * (a - d) / (a - 2.0 * b + d))
}

#[test]
fn tutti_i_suoni() {
    // Senza altezza precisa: campane, rumori, effetti, tamburi.
    let vague = |p: u16| matches!(p, 14 | 47 | 55 | 86 | 93 | 97 | 98 | 101 | 103 | 112 | 113 | 115..=127);
    let done = std::sync::Mutex::new(Vec::new());
    let next = std::sync::atomic::AtomicU16::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let p = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if p >= 128 {
                    break;
                }
                let t = std::time::Instant::now();
                let zones: Vec<Arc<Zone>> = (0..gm::count(p)).map(|n| Arc::new(gm::bake(p, n))).collect();
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let kb = zones.iter().map(|z| z.pcm.len() * 2).sum::<usize>() / 1024;
                let mut bad = Vec::new();
                // Ogni tasto ha la sua zona, una sola.
                for k in 0..128u8 {
                    if zones.iter().filter(|z| (z.keys.0..=z.keys.1).contains(&k)).count() != 1 {
                        bad.push(format!("tasto {k} scoperto"));
                    }
                }
                let mut cents: f64 = 0.0;
                let mut lv = (0f64, -99f64);
                for z in &zones {
                    let x = note(p, &zones, z.root, 2.0, 1.8);
                    let l = loud(&x);
                    lv = (lv.0.min(l), lv.1.max(l));
                    if !vague(p) && z.root < 90 {
                        let c = 1200.0 * (pitch(&x[9600..], 440.0 * 2f64.powf((z.root as f64 - 69.0) / 12.0)) / (440.0 * 2f64.powf((z.root as f64 - 69.0) / 12.0))).log2();
                        cents = if c.abs() > cents.abs() { c } else { cents };
                    }
                    // Il giro: dove ricomincia, il salto non è più grande di quelli normali.
                    if let Some((a, b)) = z.looped {
                        let (a, b) = (a as usize, b as usize);
                        let step = z.pcm.windows(2).map(|w| (w[1] as i32 - w[0] as i32).abs()).max().unwrap();
                        let jump = (z.pcm[a] as i32 - z.pcm[b - 1] as i32).abs();
                        if jump > step {
                            bad.push(format!("scatto {jump} su {step} (radice {})", z.root));
                        }
                    }
                }
                done.lock().unwrap().push((p, zones.len(), ms, kb, lv, cents, bad));
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|d| d.0);
    let mut fail = Vec::new();
    for (p, n, ms, kb, lv, c, bad) in &done {
        println!("{p:3} zone {n:2} {ms:6.0} ms {kb:5} KB  {:6.1}..{:5.1} dB  {c:6.1} cent {bad:?}", lv.0, lv.1);
        if !bad.is_empty() || c.abs() > 35.0 || (lv.0 < -37.0 && *p != 119) || lv.1 > -22.0 {
            fail.push(*p);
        }
    }
    println!("in tutto {:.0} MB", done.iter().map(|d| d.3).sum::<usize>() as f64 / 1024.0);
    assert!(fail.is_empty(), "da rivedere: {fail:?}");
}

#[test]
fn batterie() {
    for kit in [0, 24, 25, 26, 40] {
        let key = DRUMS | kit;
        assert_eq!(gm::base(key), key);
        let zones: Vec<Arc<Zone>> = (0..gm::count(key)).map(|n| Arc::new(gm::bake(key, n))).collect();
        for k in 35..=81 {
            let l = loud(&note(key, &zones, k, 0.5, 0.01));
            assert!((-43.0..-10.0).contains(&l), "batteria {kit}, tasto {k}: {l} dB");
        }
        println!("batteria {kit}: {} zone, {} KB", zones.len(), zones.iter().map(|z| z.pcm.len() * 2).sum::<usize>() / 1024);
    }
}
