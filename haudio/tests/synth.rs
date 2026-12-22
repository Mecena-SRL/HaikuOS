//! Il sintetizzatore: intonazione, volumi, pedali, voci, velocità; e i file MIDI.

use std::sync::Arc;

use haudio::engine::Play;
use haudio::midi::Msg;
use haudio::smf::{Player, Song};
use haudio::synth::{Env, Synth, Zone, DRUMS, RATE, VOICES};

/// Una sinusoide a La 440 (tasto 69), un secondo che gira su periodi interi.
fn sine() -> Zone {
    let pcm: Vec<i16> = (0..48_000).map(|i| ((i as f64 * 440.0 / 48_000.0 * std::f64::consts::TAU).sin() * 30_000.0) as i16).collect();
    let mut z = Zone::new(pcm, 48_000, 69);
    z.looped = Some((4800, 43_200));
    z
}

fn synth() -> Synth {
    let mut s = Synth::new();
    s.add(0, [Arc::new(sine())]);
    s.midi(Msg::new(&[0xB0, 91, 0])); // senza riverbero le misure sono pulite
    s
}

fn run(s: &mut dyn Play, frames: usize) -> Vec<f64> {
    let mut o = vec![0i32; frames * 2];
    // Pezzi di lunghezze strane, come li chiede il ricampionatore.
    for (k, c) in o.chunks_mut(2 * 47).enumerate() {
        let at = (k * 7 % 40 + 1) * 2;
        let at = at.min(c.len());
        s.play(&mut c[..at], 2);
        s.play(&mut c[at..], 2);
    }
    o.chunks(2).map(|f| f[0] as f64 / 2f64.powi(31)).collect()
}

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
}

fn db(a: f64) -> f64 {
    20.0 * a.log10()
}

/// Frequenza dai passaggi per lo zero in salita.
fn hz(x: &[f64]) -> f64 {
    let z: Vec<f64> = x.windows(2).enumerate().filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0).map(|(i, w)| i as f64 - w[0] / (w[1] - w[0])).collect();
    (z.len() - 1) as f64 / (z[z.len() - 1] - z[0]) * RATE as f64
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

fn key(k: u8) -> f64 {
    440.0 * 2f64.powf((k as f64 - 69.0) / 12.0)
}

#[test]
fn intonato_su_tutta_la_tastiera() {
    for k in (21..=108).step_by(3) {
        let mut s = synth();
        s.midi(Msg::new(&[0x90, k, 127]));
        let c = cents(hz(&run(&mut s, 24_000)[4000..]), key(k));
        assert!(c.abs() < 0.2, "tasto {k}: {c} centesimi");
    }
    // Pitch bend: due semitoni, poi dodici con RPN 0.
    let mut s = synth();
    s.midi(Msg::new(&[0x90, 69, 127]));
    s.midi(Msg::new(&[0xE0, 127, 127]));
    assert!(cents(hz(&run(&mut s, 24_000)[4000..]), key(71)).abs() < 0.2);
    for m in [[0xB0, 101, 0], [0xB0, 100, 0], [0xB0, 6, 12]] {
        s.midi(Msg::new(&m));
    }
    assert!(cents(hz(&run(&mut s, 24_000)[4000..]), key(81)).abs() < 0.4);
}

#[test]
fn volumi_pedale_e_rilascio() {
    let level = |setup: &[[u8; 3]], vel: u8| {
        let mut s = synth();
        setup.iter().for_each(|m| s.midi(Msg::new(m)));
        s.midi(Msg::new(&[0x90, 69, vel]));
        db(rms(&run(&mut s, 12_000)[4000..]))
    };
    let full = level(&[[0xB0, 7, 127]], 127);
    // Una nota sola: tre quarti del fondo scala.
    assert!((full - (-2.5 - 0.76 - 3.0)).abs() < 0.3, "{full}");
    // General MIDI: 40 log10(v / 127).
    for v in [32u8, 64, 100] {
        let want = 40.0 * (v as f64 / 127.0).log10();
        assert!((level(&[[0xB0, 7, v]], 127) - full - want).abs() < 0.1, "volume {v}");
        assert!((level(&[[0xB0, 7, 127], [0xB0, 11, v]], 127) - full - want).abs() < 0.1, "espressione {v}");
        // L'intensità scurisce anche il tono: a 440 Hz si perde poco.
        assert!((level(&[[0xB0, 7, 127]], v) - full - want).abs() < 0.5, "intensità {v}");
    }
    assert!(level(&[[0xB0, 10, 127]], 127) < -80.0, "tutto a destra: a sinistra niente");

    // Il pedale tiene, poi il rilascio scende di 60 dB nel tempo scelto (200 ms).
    let mut s = synth();
    s.midi(Msg::new(&[0xB0, 64, 127]));
    s.midi(Msg::new(&[0x90, 69, 100]));
    run(&mut s, 4800);
    s.midi(Msg::new(&[0x80, 69, 0]));
    let held = rms(&run(&mut s, 24_000)[12_000..]);
    s.midi(Msg::new(&[0xB0, 64, 0]));
    let x = run(&mut s, 24_000);
    let (a, b) = (db(rms(&x[..480]) / held), db(rms(&x[4800..5280]) / held));
    assert!((b - a + 30.0).abs() < 0.5, "rilascio {a} {b}");
    assert_eq!(s.playing(), 0);
    assert!(rms(&x[20_000..]) == 0.0);
}

#[test]
fn senza_scrocchi_e_senza_distorsione() {
    // La sinusoide deve restare una sinusoide: tolta quella, resta il rumore.
    let mut s = synth();
    s.midi(Msg::new(&[0x90, 69, 127]));
    let x = &run(&mut s, 52_800)[4800..];
    let w = 440.0 / RATE as f64 * std::f64::consts::TAU;
    let (mut a, mut b) = (0.0, 0.0);
    for (i, v) in x.iter().enumerate() {
        a += v * (w * i as f64).sin() * 2.0 / x.len() as f64;
        b += v * (w * i as f64).cos() * 2.0 / x.len() as f64;
    }
    let rest: Vec<f64> = x.iter().enumerate().map(|(i, v)| v - a * (w * i as f64).sin() - b * (w * i as f64).cos()).collect();
    let thd = db(rms(&rest) / rms(x));
    println!("distorsione e rumore: {thd:.0} dB");
    assert!(thd < -80.0, "distorsione e rumore {thd} dB");
    // Dieci note forti insieme: il limitatore tiene sotto il fondo scala.
    let mut s = synth();
    (0..10).for_each(|k| s.midi(Msg::new(&[0x90, 60 + k * 2, 127])));
    let top = run(&mut s, 24_000).iter().fold(0f64, |m, v| m.max(v.abs()));
    assert!((0.5..0.95).contains(&top), "picco {top}");
}

#[test]
fn voci_gruppi_e_suoni_che_mancano() {
    let mut s = synth();
    (0..100).for_each(|k| s.midi(Msg::new(&[0x90, k, 100])));
    run(&mut s, 480);
    assert_eq!(s.playing(), VOICES);
    s.midi(Msg::new(&[0xB0, 120, 0]));
    run(&mut s, 4800);
    assert_eq!(s.playing(), 0);

    // Un programma che non c'è: suona il più vicino, e chi prepara i suoni lo sa.
    assert_eq!(s.want(), None);
    s.midi(Msg::new(&[0xC0, 40]));
    assert_eq!(s.want(), Some(40));
    s.midi(Msg::new(&[0x90, 69, 100]));
    assert!(rms(&run(&mut s, 4800)) > 0.01);
    s.add(40, [Arc::new(sine())]);
    assert_eq!(s.want(), None);

    // Batteria: il charleston chiuso spegne quello aperto; i pezzi suonano anche a tasto alzato.
    s.midi(Msg::new(&[0x99, 46, 100]));
    assert_eq!((s.want(), s.playing()), (Some(DRUMS), 1));
    let hat = |k: u8| Arc::new(Zone { keys: (k, k), choke: 1, whole: true, env: Env { a: 100, d: 1, s: 1 << 16, r: 1 }, ..sine() });
    s.add(DRUMS, [hat(42), hat(46)]);
    s.midi(Msg::new(&[0xB0, 120, 0]));
    s.midi(Msg::new(&[0x99, 46, 100]));
    s.midi(Msg::new(&[0x89, 46, 0]));
    run(&mut s, 4800);
    assert_eq!(s.playing(), 1);
    s.midi(Msg::new(&[0x99, 42, 100]));
    run(&mut s, 4800);
    assert_eq!(s.playing(), 1);
}

#[test]
fn riverbero_si_spegne() {
    let mut s = synth();
    s.midi(Msg::new(&[0xB0, 91, 127]));
    s.midi(Msg::new(&[0x90, 69, 127]));
    run(&mut s, 24_000);
    s.midi(Msg::new(&[0xB0, 123, 0]));
    run(&mut s, 12_000);
    let (a, _) = (rms(&run(&mut s, 4800)), run(&mut s, 43_200));
    let b = rms(&run(&mut s, 4800));
    let t60 = 60.0 / db(a / b);
    assert!((1.0..2.2).contains(&t60), "coda di {t60} s");
    run(&mut s, 200_000);
    assert_eq!(rms(&run(&mut s, 4800)), 0.0);
}

/// Un file MIDI di prova: due tracce, cambio di tempo, stato sottinteso.
fn file() -> Vec<u8> {
    let track = |b: &[u8]| [b"MTrk", &(b.len() as u32).to_be_bytes()[..], b].concat();
    [
        &b"MThd\0\0\0\x06\0\x01\0\x02\0\x60"[..],
        // 96 tick per quarto; 120 battiti, dopo due quarti 60.
        &track(&[0, 0xFF, 0x51, 3, 0x07, 0xA1, 0x20, 0x81, 0x40, 0xFF, 0x51, 3, 0x0F, 0x42, 0x40, 0, 0xFF, 0x2F, 0]),
        &track(&[0, 0xC0, 5, 0, 0xB0, 91, 0, 0, 0xF0, 2, 1, 0xF7, 0, 0x90, 69, 100, 0x60, 69, 0, 0x60, 72, 100, 0x60, 72, 0, 0, 0xFF, 0x2F, 0]),
    ]
    .concat()
}

#[test]
fn file_midi() {
    let song = Song::parse(&file()).unwrap();
    let at: Vec<u64> = song.events.iter().map(|e| e.0).collect();
    assert_eq!(at, [0, 0, 0, 24_000, 48_000, 96_000]);
    assert_eq!((song.len, song.sounds()), (96_000, vec![5]));
    let mut p = Player::new(song);
    p.synth.add(0, [Arc::new(sine())]);
    assert!(rms(&run(&mut p, 4800)) == 0.0, "fermo finché non parte");
    p.run(true);
    let x = run(&mut p, 72_000);
    assert!(cents(hz(&x[4000..23_000]), key(69)).abs() < 0.3 && cents(hz(&x[52_000..71_000]), key(72)).abs() < 0.3);
    // La nota parte al fotogramma giusto (un campione di attacco).
    let first = (48_000 - 200..72_000).find(|&i| x[i].abs() > 1e-3).unwrap();
    assert!((48_000..48_100).contains(&first), "{first}");
    p.seek(48_000);
    assert_eq!(p.at().0, 48_000);
    assert!(rms(&run(&mut p, 24_000)) > 0.01);
    run(&mut p, 96_000);
    assert!(p.done());
}

#[test]
fn file_midi_rotti() {
    let good = file();
    for n in 0..good.len() {
        let _ = Song::parse(&good[..n]);
        for x in [0, 0x7F, 0x80, 0xFF] {
            let mut b = good.clone();
            b[n] = x;
            if let Some(s) = Song::parse(&b) {
                let mut p = Player::new(s);
                p.run(true);
                run(&mut p, 100);
            }
        }
    }
}

#[test]
fn quanto_costa() {
    let mut s = synth();
    (0..VOICES as u8).for_each(|k| s.midi(Msg::new(&[0x90, 30 + k, 100])));
    let t = std::time::Instant::now();
    run(&mut s, RATE as usize);
    let us = t.elapsed().as_micros() as f64 / 1000.0;
    println!("{VOICES} voci: {us:.1} µs per millisecondo di suono");
    assert!(us < 200.0);
}
