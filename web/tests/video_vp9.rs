//! VP9 contro il decodificatore di ffmpeg (bit-exact con libvpx). Clip in `testdata/video/vp9_*`, fatte con
//! `ffmpeg -f lavfi -i <sorgente> -c:v libvpx-vp9 -frame-parallel 0 ... x.ivf` (adattamento delle probabilità
//! attivo); per ogni fotogramma mostrato il `.fnv` ha l'hash FNV-1a 64 dell'I420 di
//! `ffmpeg -c:v vp9 -i x.ivf -fps_mode passthrough -pix_fmt yuv420p`.
//! - chiave: testsrc 64×48, solo keyframe (`-g 1`)
//! - altref: mandelbrot 96×80 a 2 passate, `-auto-alt-ref 1 -lag-in-frames 16` (superframe con altref
//!   nascosti, predizione composta, filtri commutabili)
//! - tile: testsrc2 512×128, `-tile-columns 2` (2 colonne di tile, trasformate fino a 32×32)
//! - senzaperdita: `-lossless 1` (Walsh-Hadamard)
//! - dispari: testsrc2 50×38 (bordi non multipli di 8)
//! - realtime: `-deadline realtime -cpu-used 8 -error-resilient 1 -row-mt 1`
//! - panoramica: crop mobile 72×40 di testsrc2 (vettori che escono dal fotogramma)
//! - segmenti: realtime `-aq-mode 1` (segmentazione con mappa temporale e qindex per segmento)
//! - intrasolo: testsrc2 96×80 `-g 10` con le keyframe 10 e 20 riscritte in intra-only nascoste (refresh
//!   0xff e poi 0x01, reset dei contesti) seguite da `show_existing_frame` (slot 0, poi 1)

use web::image::ImageError;
use web::video::vp9::Decoder;
use web::video::{webm, Player};

fn file(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/testdata/video/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Fotogrammi di un file IVF: 32 byte di intestazione, poi 12 byte (dimensione LE, pts) per fotogramma.
fn ivf(d: &[u8]) -> Vec<&[u8]> {
    let (mut p, mut v) = (32, Vec::new());
    while p + 12 <= d.len() {
        let n = u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize;
        v.push(&d[p + 12..p + 12 + n]);
        p += 12 + n;
    }
    v
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, &x| (h ^ x as u64).wrapping_mul(0x100_0000_01b3))
}

const CLIP: [&str; 9] = ["chiave", "altref", "tile", "senzaperdita", "dispari", "realtime", "panoramica", "segmenti", "intrasolo"];

#[test]
fn yuv_identico_a_ffmpeg() {
    for n in CLIP {
        let d = file(&format!("vp9_{n}.ivf"));
        let want: Vec<u64> = String::from_utf8(file(&format!("vp9_{n}.fnv"))).unwrap().lines().map(|l| u64::from_str_radix(l, 16).unwrap()).collect();
        let (mut dec, mut got, mut hidden) = (Decoder::new(), Vec::new(), 0);
        let t = std::time::Instant::now();
        let fr = ivf(&d);
        for f in &fr {
            match dec.decode(f).unwrap() {
                Some(_) => got.push(fnv(&dec.yuv420().unwrap())),
                None => hidden += 1,
            }
        }
        println!("{n}: {} pacchetti, {:.3} ms l'uno", fr.len(), t.elapsed().as_secs_f64() * 1e3 / fr.len() as f64);
        assert_eq!(got, want, "{n}");
        assert_eq!(hidden, if n == "intrasolo" { 2 } else { 0 }, "{n}");
    }
    // l'altref nascosto viaggia in superframe (indice in coda) insieme al fotogramma mostrato
    let d = file("vp9_altref.ivf");
    assert!(ivf(&d).iter().filter(|f| f[f.len() - 1] & 0xe0 == 0xc0).count() >= 2);
}

/// RGBA contro swscale (croma replicato): l'ultimo fotogramma.
#[test]
fn rgba_vicino_a_ffmpeg() {
    let mut dec = Decoder::new();
    let img = ivf(&file("vp9_dispari.ivf")).iter().filter_map(|f| dec.decode(f).unwrap()).last().unwrap();
    let r = file("vp9_dispari_ultimo.rgba");
    assert_eq!((img.width, img.height, r.len()), (50, 38, img.pixels.len() * 4));
    let mut sum = 0u64;
    for (p, w) in img.pixels.iter().zip(r.chunks(4)) {
        assert_eq!(p >> 24, 255);
        for (k, sh) in [16, 8, 0].iter().enumerate() {
            sum += (((p >> sh) & 255) as i32 - w[k] as i32).unsigned_abs() as u64;
        }
    }
    let e = sum as f64 / (img.pixels.len() * 3) as f64;
    assert!(e < 1.5, "{e}");
}

#[test]
fn webm_vp9_nel_player() {
    let d = file("vp9_prova.webm");
    let w = webm::parse(&d).unwrap();
    assert!(w.vp9 && (w.width, w.height, w.frames.len()) == (64, 48, 10));
    let mut dec = Decoder::new();
    let last = w.frames.iter().filter_map(|f| dec.decode(&d[f.at..f.at + f.len]).unwrap()).last().unwrap();
    let (mut p, first) = Player::open("v".into(), d).unwrap();
    assert_eq!((first.width, first.height), (64, 48));
    p.playing = true;
    assert_eq!(p.advance(10_000).unwrap().pixels, last.pixels);
}

#[test]
fn errori_senza_panico() {
    let d = file("vp9_panoramica.ivf");
    let fr = ivf(&d);
    // interframe senza riferimenti, vuoto, profilo 1, troppo grande (4000×4000)
    assert_eq!(Decoder::new().decode(fr[1]).err(), Some(ImageError::Corrupt));
    assert!(Decoder::new().decode(&[]).is_err());
    assert_eq!(Decoder::new().decode(&[0xa2, 0x49, 0x83, 0x42]).err(), Some(ImageError::Unsupported));
    let big = [0x82, 0x49, 0x83, 0x42, 0x00, 0xf9, 0xf0, 0xf9, 0xf0, 0x00];
    assert_eq!(Decoder::new().decode(&big).err(), Some(ImageError::TooLarge));
    // troncati e corrotti (anche nell'intestazione, quindi cambi di dimensione con riferimenti scalati):
    // errore o immagine qualsiasi, mai panico; poi il flusso intatto si decodifica da capo
    for n in ["altref", "tile", "segmenti", "intrasolo"] {
        let d = file(&format!("vp9_{n}.ivf"));
        let mut dec = Decoder::new();
        let mut seed = 1u32;
        for (i, f) in ivf(&d).iter().enumerate() {
            let mut x = f.to_vec();
            for _ in 0..1 + i % 4 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let k = (seed >> 8) as usize % if i % 2 == 0 { x.len().min(16) } else { x.len() };
                x[k] ^= (seed >> 24) as u8 | 1;
            }
            let _ = dec.decode(&x);
            let _ = dec.decode(&f[..f.len() / 2]);
        }
        let mut dec = Decoder::new();
        assert!(ivf(&d).iter().all(|f| dec.decode(f).is_ok()));
    }
}
