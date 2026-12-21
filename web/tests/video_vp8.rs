//! VP8 contro il decodificatore di ffmpeg (bit-exact con libvpx). Clip in `testdata/video`, fatte con
//! `ffmpeg -f lavfi -i <sorgente> -c:v libvpx ... x.ivf`; per ogni fotogramma mostrato il `.fnv` ha l'hash
//! FNV-1a 64 dell'I420 di `ffmpeg -c:v vp8 -i x.ivf -fps_mode passthrough -pix_fmt yuv420p`.
//! - base: testsrc 64×48, keyframe ogni 30
//! - dispari: testsrc2 50×38 (bordi non multipli di 16)
//! - altref: mandelbrot a 2 passate, `-auto-alt-ref 1 -lag-in-frames 10` (fotogrammi nascosti, sign bias)
//! - partizioni: testsrc2 96×80, `-slices 4` (4 partizioni di token)
//! - bilineare / pixelpieno: `-profile:v 1` e `3` (filtro semplice, moto bilineare, croma a pixel interi)
//! - segmenti: realtime `-cpu-used 8 -error-resilient 1` (segmentazione, probabilità non persistenti)
//! - panoramica: crop mobile 72×40 di testsrc2, `-sharpness 3` (vettori che escono dal fotogramma)

use web::image::ImageError;
use web::video::vp8::Decoder;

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

const CLIP: [&str; 8] = ["base", "dispari", "altref", "partizioni", "bilineare", "pixelpieno", "segmenti", "panoramica"];

#[test]
fn yuv_identico_a_ffmpeg() {
    for n in CLIP {
        let d = file(&format!("{n}.ivf"));
        let want: Vec<u64> = String::from_utf8(file(&format!("{n}.fnv"))).unwrap().lines().map(|l| u64::from_str_radix(l, 16).unwrap()).collect();
        let (mut dec, mut got, mut hidden) = (Decoder::new(), Vec::new(), 0);
        let t = std::time::Instant::now();
        let fr = ivf(&d);
        for f in &fr {
            match dec.decode(f).unwrap() {
                Some(_) => got.push(fnv(&dec.yuv420().unwrap())),
                None => hidden += 1,
            }
        }
        println!("{n}: {} fotogrammi, {:.3} ms l'uno", fr.len(), t.elapsed().as_secs_f64() * 1e3 / fr.len() as f64);
        assert_eq!(got, want, "{n}");
        assert_eq!(hidden, if n == "altref" { 2 } else { 0 }, "{n}");
    }
}

/// RGBA contro swscale (croma replicato): l'ultimo fotogramma, dopo tutta la catena di riferimenti.
#[test]
fn rgba_vicino_a_ffmpeg() {
    for n in ["dispari", "panoramica"] {
        let mut dec = Decoder::new();
        let img = ivf(&file(&format!("{n}.ivf"))).iter().filter_map(|f| dec.decode(f).unwrap()).last().unwrap();
        let r = file(&format!("{n}_ultimo.rgba"));
        assert_eq!(r.len(), img.pixels.len() * 4);
        let mut sum = 0u64;
        for (p, w) in img.pixels.iter().zip(r.chunks(4)) {
            assert_eq!(p >> 24, 255);
            for (k, sh) in [16, 8, 0].iter().enumerate() {
                sum += (((p >> sh) & 255) as i32 - w[k] as i32).unsigned_abs() as u64;
            }
        }
        let e = sum as f64 / (img.pixels.len() * 3) as f64;
        assert!(e < 1.5, "{n} {e}");
    }
}

#[test]
fn errori_senza_panico() {
    let d = file("panoramica.ivf");
    let fr = ivf(&d);
    // interframe senza keyframe, fotogramma vuoto, troppo grande (4000×4000)
    assert_eq!(Decoder::new().decode(fr[1]).err(), Some(ImageError::Corrupt));
    assert!(Decoder::new().decode(&[]).is_err());
    let big = [0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0xa0, 0x0f, 0xa0, 0x0f];
    assert_eq!(Decoder::new().decode(&big).err(), Some(ImageError::TooLarge));
    // troncati e corrotti: errore o immagine qualsiasi, mai panico; poi il keyframe successivo riparte
    for n in ["altref", "partizioni", "segmenti"] {
        let d = file(&format!("{n}.ivf"));
        let mut dec = Decoder::new();
        let mut seed = 1u32;
        for (i, f) in ivf(&d).iter().enumerate() {
            let mut x = f.to_vec();
            for _ in 0..1 + i % 4 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let k = (seed >> 8) as usize % x.len();
                x[k] ^= (seed >> 24) as u8 | 1;
            }
            let _ = dec.decode(&x);
            let _ = dec.decode(&f[..f.len() / 2]);
        }
        let mut dec = Decoder::new();
        assert!(ivf(&d).iter().all(|f| dec.decode(f).is_ok()));
    }
}
