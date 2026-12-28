//! Le foto di una pagina, dal file ai pixel premoltiplicati, contro quelli di una libreria di riferimento (`testdata/img`).
//! I formati li legge `prisma`, che ha le sue prove: qui misure, trasparenza, giri, animazioni e memoria.

use prisma::image::{encode, encode_frames, Format, Frame};
use std::rc::Rc;
use std::sync::atomic::AtomicUsize;
use web::image::{ImageCache, Photo, Pic};
use web::layout::ApproxMeasure;
use web::mem::{Free, RESERVE};
use web::raster::scale;

fn file(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{n}: {e}"))
}

fn photo(file: Vec<u8>) -> Option<Rc<Photo>> {
    match Pic::load(file, &ApproxMeasure, Default::default())? {
        Pic::Photo(p) => Some(p),
        p => panic!("{p:?}"),
    }
}

/// Larghezza, altezza e pixel, alla misura del file.
fn whole(file: Vec<u8>) -> (u32, u32, Vec<u32>) {
    let p = photo(file).expect("foto");
    (p.width, p.height, p.at(p.width, p.height, Free::default()).expect("memoria"))
}

#[test]
fn jpeg() {
    // Nome, misura, quanto ci si può scostare in media dal riferimento, per canale.
    for (n, size, most) in [
        ("rgb444", (37, 29), 1.0),
        ("rgb420", (37, 29), 6.0),
        ("rgb422", (37, 29), 6.0),
        ("gray", (37, 29), 1.0),
        ("rst", (37, 29), 1.0),
        ("prog444", (61, 45), 1.0),
        ("prog420", (61, 45), 7.0),
        ("proggray", (61, 45), 1.0),
        ("prog444rst", (61, 45), 1.0),
    ] {
        let (w, h, px) = whole(file(&format!("testdata/img/{n}.jpg")));
        assert_eq!((w, h, px.len()), (size.0, size.1, (size.0 * size.1) as usize), "{n}");
        let want = file(&format!("testdata/img/{n}.rgb"));
        let sum: u64 = px.iter().zip(want.chunks(3)).map(|(p, w)| (0..3).map(|k| (p >> (16 - 8 * k) & 255).abs_diff(w[k] as u32) as u64).sum::<u64>()).sum();
        let d = sum as f64 / want.len() as f64;
        assert!(d < most, "{n} {d}");
    }
}

#[test]
fn gif() {
    for n in ["plain", "inter", "trans"] {
        let px = whole(file(&format!("testdata/img/{n}.gif"))).2;
        for (i, (p, w)) in px.iter().zip(file(&format!("testdata/img/{n}.rgba")).chunks(4)).enumerate() {
            let want = if w[3] == 0 { 0 } else { u32::from_be_bytes([w[3], w[0], w[1], w[2]]) };
            assert_eq!(*p, want, "{n} pixel {i}");
        }
    }
}

/// I file vengono da `tools/gen-png-tests.py`: le formule sono le stesse.
#[test]
fn png() {
    let rgb = |x: u32, y: u32| 0xff00_0000 | (x * 19 & 255) << 16 | (y * 37 & 255) << 8 | (x + y) * 11 & 255;
    let gray = |g: u32| 0xff00_0000 | g << 16 | g << 8 | g;
    let check = |n: &str, f: &dyn Fn(u32, u32) -> u32| {
        let (w, h, px) = whole(file(&format!("testdata/png/{n}.png")));
        assert_eq!((w, h), (13, 7));
        for (i, p) in (0..).zip(px) {
            assert_eq!(p, f(i % 13, i / 13), "{n} pixel {i}");
        }
    };
    for n in ["rgb8", "rgb16", "adam7"] {
        check(n, &rgb);
    }
    check("rgba8", &|x, y| scale(rgb(x, y), x * 20 & 255));
    check("gray8", &|x, y| gray(x * 19 + y & 255));
    check("graya8", &|x, y| scale(gray(x * 19 & 255), y * 40 & 255));
    check("gray1", &|x, y| gray((x ^ y & 1) % 2 * 255));
    check("pal4", &|x, y| {
        let i = (x + y) % 16;
        scale(0xff00_0000 | i * 16 << 16 | 255 - i * 16 << 8 | i * 40 & 255, [0, 128].get(i as usize).copied().unwrap_or(255))
    });
}

#[test]
fn webp() {
    let (w, h, px) = whole(file("../prisma/tests/data/webp_vp8_alfa.webp"));
    assert_eq!((w, h, px.len()), (33, 25, 33 * 25));
    assert!(px.iter().any(|p| p >> 24 < 255));
}

#[test]
fn rovinate() {
    for b in [&b"GIF89a"[..], b"RIFF", b"xx", b""] {
        assert!(photo(b.to_vec()).is_none());
    }
    let good = file("testdata/img/rgb444.jpg");
    let mut bad = good.clone();
    bad[2..].fill(0);
    assert!(photo(bad).is_none());
    // Si conosce la misura e non il resto: una foto vuota, da non richiedere.
    let png = file("testdata/png/rgb8.png");
    assert_eq!(whole(png[..40].to_vec()), (13, 7, vec![]));
    // Di una foto progressiva a metà si vede quello che c'è.
    let half = file("testdata/img/prog444.jpg");
    assert_eq!(whole(half[..half.len() * 2 / 3].to_vec()).2.len(), 61 * 45);
}

/// La macchina fotografica scrive com'era tenuta (EXIF, `Orientation`).
#[test]
fn girate() {
    let good = file("testdata/img/rgb444.jpg");
    let (w, h, px) = whole(good.clone());
    let at = |x: u32, y: u32| px[(y * w + x) as usize];
    for n in 1..=8u8 {
        let mut exif = b"\xff\xd8\xff\xe1\0\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
        exif.extend([n, 0, 0, 0, 0, 0, 0]);
        exif.extend(&good[2..]);
        let (tw, th, turned) = whole(exif);
        assert_eq!((tw, th), if n > 4 { (h, w) } else { (w, h) });
        for (i, p) in (0..).zip(turned) {
            let (x, y) = (i % tw, i / tw);
            let want = match n {
                1 => at(x, y),
                2 => at(w - 1 - x, y),
                3 => at(w - 1 - x, h - 1 - y),
                4 => at(x, h - 1 - y),
                5 => at(y, x),
                6 => at(y, h - 1 - x),
                7 => at(w - 1 - y, h - 1 - x),
                _ => at(w - 1 - y, x),
            };
            assert_eq!(p, want, "giro {n} pixel {i}");
        }
    }
}

fn flat(c: u32, w: u32, h: u32) -> prisma::Image {
    prisma::Image { w, h, px: vec![c; (w * h) as usize] }
}

#[test]
fn animate() {
    let (red, blue) = (0xffff_0000, 0xff00_00ff);
    for f in [Format::Gif, Format::Png] {
        let frames = [red, blue].map(|c| Frame { img: flat(c, 8, 8), delay_ms: 50 });
        let p = photo(encode_frames(&frames, f, 100).unwrap()).unwrap();
        let mut cache = ImageCache::default();
        cache.insert("a".into(), Pic::Photo(p.clone()));
        let at = || p.at(4, 4, Free::default()).unwrap()[5];
        // Finché non la si vede sta ferma sul primo fotogramma.
        assert!(p.moves() && !cache.advance(1000) && at() == red);
        p.seen.set(true);
        assert!(cache.advance(0) && at() == red);
        assert!(!cache.advance(49));
        assert!(cache.advance(1) && at() == blue);
        assert!(cache.advance(50) && at() == red);
        cache.unsee();
        assert!(!cache.advance(50));
    }
    // Un fotogramma solo è una foto.
    assert!(!photo(encode_frames(&[Frame { img: flat(red, 8, 8), delay_ms: 50 }], Format::Gif, 100).unwrap()).unwrap().moves());
}

/// Una foto grande si legge in piccolo anche dove intera non ci sta.
#[test]
fn nella_memoria_che_c_e() {
    static POCA: AtomicUsize = AtomicUsize::new(RESERVE + (1 << 20));
    let p = photo(encode(&flat(0xff80_4020, 1600, 1200), Format::Jpeg, 90).unwrap()).unwrap();
    assert!(p.at(1600, 1200, Free(&POCA)).is_none());
    let px = p.at(200, 150, Free(&POCA)).expect("un ottavo");
    assert_eq!(px.len(), 200 * 150);
    assert!([(16, 0x80), (8, 0x40), (0, 0x20)].iter().all(|(s, v)| (px[777] >> s & 255).abs_diff(*v) < 3), "{:x}", px[777]);
}
