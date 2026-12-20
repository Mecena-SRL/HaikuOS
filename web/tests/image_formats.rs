//! JPEG, GIF e WebP contro i pixel decodificati da una libreria di riferimento (vedi `testdata/img`).

use web::image::{decode, gif, jpeg, webp};

fn file(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/testdata/img/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Differenza media per canale tra l'immagine e i byte RGB di riferimento.
fn diff(img: &web::image::Image, rgb: &[u8]) -> f64 {
    let mut sum = 0u64;
    for (i, p) in img.pixels.iter().enumerate() {
        for (k, sh) in [16, 8, 0].iter().enumerate() {
            sum += (((p >> sh) & 255) as i32 - rgb[i * 3 + k] as i32).unsigned_abs() as u64;
        }
    }
    sum as f64 / (img.pixels.len() * 3) as f64
}

#[test]
fn jpeg_senza_sottocampionamento() {
    let img = jpeg::decode(&file("rgb444.jpg")).unwrap();
    assert_eq!((img.width, img.height), (37, 29));
    assert!(diff(&img, &file("rgb444.rgb")) < 1.0);
}

#[test]
fn jpeg_sottocampionato_420_e_422() {
    for n in ["rgb420", "rgb422"] {
        let img = jpeg::decode(&file(&format!("{n}.jpg"))).unwrap();
        let d = diff(&img, &file(&format!("{n}.rgb")));
        assert!(d < 6.0, "{n} {d}");
    }
}

#[test]
fn jpeg_grigio_e_riavvii() {
    assert!(diff(&jpeg::decode(&file("gray.jpg")).unwrap(), &file("gray.rgb")) < 1.0);
    assert!(diff(&jpeg::decode(&file("rst.jpg")).unwrap(), &file("rst.rgb")) < 1.0);
}

#[test]
fn jpeg_rotto_senza_panico() {
    let mut d = file("rgb444.jpg");
    let _ = jpeg::decode(&d[..d.len() / 2]); // niente panico su file troncato
    d[2..].fill(0);
    assert!(jpeg::decode(&d).is_err());
    assert_eq!(jpeg::decode(b"xx"), Err(jpeg::JpegError::Signature));
}

fn gif_esatto(n: &str) {
    let img = gif::decode(&file(&format!("{n}.gif"))).unwrap();
    let rgba = file(&format!("{n}.rgba"));
    for (i, p) in img.pixels.iter().enumerate() {
        let r = &rgba[i * 4..i * 4 + 4];
        let want = (r[3] as u32) << 24 | (r[0] as u32) << 16 | (r[1] as u32) << 8 | r[2] as u32;
        let want = if r[3] == 0 { 0 } else { want };
        assert_eq!(*p, want, "{n} pixel {i}");
    }
}

#[test]
fn gif_semplice_interlacciata_e_trasparente() {
    for n in ["plain", "inter", "trans"] {
        gif_esatto(n);
    }
}

#[test]
fn decode_sceglie_dalla_firma() {
    assert!(decode(&file("plain.gif")).is_some());
    assert!(decode(&file("rgb444.jpg")).is_some());
    assert!(decode(b"GIF89a").is_none());
}

#[test]
fn jpeg_progressivo() {
    for (n, tol) in [("prog444", 1.0), ("prog420", 7.0), ("proggray", 1.0), ("prog444rst", 1.0)] {
        let img = jpeg::decode(&file(&format!("{n}.jpg"))).unwrap();
        assert_eq!((img.width, img.height), (61, 45));
        let d = diff(&img, &file(&format!("{n}.rgb")));
        assert!(d < tol, "{n} {d}");
    }
}

#[test]
fn jpeg_progressivo_troncato_tiene_il_decodificato() {
    let d = file("prog444.jpg");
    // Tagliato a metà: le prime scansioni (DC e AC grossolani) bastano per un'immagine.
    assert!(jpeg::decode(&d[..d.len() * 2 / 3]).is_ok());
}

#[test]
fn svg_forme_e_tracciati() {
    use web::image::svg;
    let img = svg::decode(&file("forme.svg")).unwrap();
    assert_eq!((img.width, img.height), (120, 80));
    // Cerchio blu (fill #2b59e8, opacità 0.9) nel centro di (14,14) → pixel (28,28).
    let p = img.get(28, 28);
    assert_eq!(p >> 24, 0xFF);
    assert!(((p >> 16) & 255) < 0x60 && (p & 255) > 0xC0, "{p:#x}");
    // Fuori da tutto, dentro il rettangolo: carta (#fffcf7).
    assert_eq!(img.get(110, 6) & 0x00FF_FFFF, 0xFFFCF7);
    // `defs` non si disegna: nessun rosso puro.
    assert!(!img.pixels.iter().any(|&p| p == 0xFFFF_0000));
    // Il bordo del rettangolo è scuro e l'esterno degli angoli arrotondati è trasparente.
    assert_eq!(img.get(0, 0) >> 24, 0);
    assert!(img.get(60, 2) & 255 < 0x80);
    assert!(web::image::decode(&file("forme.svg")).is_some());
    assert!(svg::decode(b"<html></html>").is_err());
}

/// WebP contro libwebp (via PIL): lossless, palette, lossy con filtro normale/semplice, alfa VP8L e grezza.
/// Tolleranza zero: anche l'upsampling "fancy" del lossy è quello di libwebp.
#[test]
fn webp_identico_a_libwebp() {
    for n in ["wl", "wla", "wpal", "wpal2", "wy", "wys", "wya", "wyr"] {
        let img = decode(&file(&format!("{n}.webp"))).unwrap();
        assert_eq!((img.width, img.height), (33, 25), "{n}");
        for (i, (p, r)) in img.pixels.iter().zip(file(&format!("{n}.rgba")).chunks(4)).enumerate() {
            let want = (r[3] as u32) << 24 | (r[0] as u32) << 16 | (r[1] as u32) << 8 | r[2] as u32;
            assert_eq!(*p, want, "{n} pixel {i}");
        }
    }
}

#[test]
fn webp_animato_rifiutato_e_file_rotti() {
    let mut anim = b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0\x1f\0\0\x1f\0\0".to_vec();
    assert_eq!(webp::decode(&anim), Err(webp::WebpError::Unsupported));
    anim.truncate(14);
    assert!(decode(&anim).is_none() && decode(b"RIFF").is_none());
    for n in ["wl", "wya", "wy", "wpal"] {
        let d = file(&format!("{n}.webp"));
        for k in [20, d.len() / 2, d.len() - 3] {
            assert!(decode(&d[..k]).is_none(), "{n} {k}"); // niente panico su file troncato
        }
        let mut x = d.clone();
        x[30..].iter_mut().for_each(|b| *b ^= 0x5A);
        let _ = decode(&x);
    }
}
