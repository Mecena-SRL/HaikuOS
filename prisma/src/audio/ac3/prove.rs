//! Ogni canale delle clip porta una nota sua (canale k: 220·(k+1) Hz, i bassi 50 Hz): si guarda che stia al suo posto,
//! alla giusta forza e senza altro intorno. Le clip vengono da ffmpeg e da `oxideav-ac3`, a seconda dello strumento.
extern crate std;
use crate::audio::Stream;
use crate::container::demux;
use alloc::vec::Vec;
use core::f64::consts::TAU;

const CLIPS: &[(&str, &[u8], usize, f64)] = &[
    ("5.1", include_bytes!("../../../tests/data/dd_51.ac3"), 6, 50.0),
    ("7.1 in due pezzi", include_bytes!("../../../tests/data/dd_71.eac3"), 8, 50.0),
    ("trasformata doppia", include_bytes!("../../../tests/data/dd_ibrida.eac3"), 6, 50.0),
    ("un blocco per pezzo", include_bytes!("../../../tests/data/dd_uno.eac3"), 2, 50.0),
    ("dentro un TS", include_bytes!("../../../tests/data/dd_51.ts"), 6, 50.0),
    ("dentro un MKV", include_bytes!("../../../tests/data/dd_uno.mkv"), 2, 50.0),
    ("dentro un MP4", include_bytes!("../../../tests/data/dd_uno.mp4"), 2, 50.0),
];

fn all(b: &[u8]) -> (usize, Vec<f64>) {
    let mut s = Stream::track(&mut demux(b).unwrap()).unwrap();
    let mut v = Vec::new();
    while let Some(x) = s.next_q31() {
        v.extend(x.iter().map(|x| *x as f64 / 2147483648.0));
    }
    (s.channels as usize, v)
}

/// Ampiezza della nota a `hz` in `x`, e quanto è più forte del resto in dB.
fn nota(x: &[f64], hz: f64) -> (f64, f64) {
    let w = TAU * hz / 48000.0;
    let (mut a, mut b) = (0.0, 0.0);
    // La nota migliore in due passate: la seconda toglie ciò che la prima ha lasciato.
    for _ in 0..4 {
        let (mut p, mut q) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let (s, c) = (w * i as f64).sin_cos();
            let e = v - a * c - b * s;
            (p, q) = (p + e * c, q + e * s);
        }
        (a, b) = (a + p * 2.0 / x.len() as f64, b + q * 2.0 / x.len() as f64);
    }
    let rest: f64 = x.iter().enumerate().map(|(i, v)| (v - a * (w * i as f64).cos() - b * (w * i as f64).sin()).powi(2)).sum();
    let forza = (a * a + b * b).sqrt();
    (forza, 10.0 * (forza * forza / 2.0 * x.len() as f64 / rest.max(1e-30)).log10())
}

#[test]
fn ogni_canale_la_sua_nota() {
    for (nome, b, ch, db) in CLIPS {
        let (n, v) = all(b);
        assert_eq!(n, *ch, "{nome}");
        let len = v.len() / n;
        for c in 0..n {
            let x: Vec<f64> = (len - 7000..len - 3000).map(|i| v[i * n + c]).collect();
            let (hz, giusta) = if c == 3 { (50.0, 0.4) } else { (220.0 * (c + 1) as f64, 0.25) };
            let (forza, sopra) = nota(&x, hz);
            assert!((forza - giusta).abs() < 0.001 && sopra > *db, "{nome} canale {c}: {forza:.4}, {sopra:.1} dB");
        }
    }
}

/// Dove una nota ferma non basta (colpi, acuti condivisi o ricostruiti) il confronto è con ffmpeg, se c'è.
/// Il rumore di riempimento è a sorte in tutti e due: per questo le soglie sono diverse.
#[test]
fn come_ffmpeg() {
    for (file, db) in [("dd_corti.ac3", 90.0), ("dd_coppia.ac3", 45.0), ("dd_alta.eac3", 50.0)] {
        let path = std::format!("{}/tests/data/{file}", env!("CARGO_MANIFEST_DIR"));
        let (_, a) = all(&std::fs::read(&path).unwrap());
        let Ok(o) = std::process::Command::new("ffmpeg").args(["-v", "error", "-i", &path, "-f", "f64le", "-"]).output() else { return };
        let b: Vec<f64> = o.stdout.chunks_exact(8).map(|b| f64::from_le_bytes(b.try_into().unwrap())).collect();
        assert_eq!(a.len(), b.len(), "{file}");
        let (p, e) = a.iter().zip(&b).fold((0.0, 1e-30), |(p, e), (a, b)| (p + b * b, e + (a - b) * (a - b)));
        let snr = 10.0 * f64::log10(p / e);
        assert!(snr > db, "{file}: {snr:.1} dB");
    }
}
