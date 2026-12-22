//! JPEG, GIF e WebP contro i pixel decodificati da una libreria di riferimento (vedi `testdata/img`).

use web::image::{decode, gif, jpeg};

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

/// WebP: il decoder è di `prisma`, che lo prova contro libwebp.
#[test]
fn webp() {
    let d = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../prisma/tests/data/webp_vp8_alfa.webp")).unwrap();
    let img = decode(&d).unwrap();
    assert_eq!((img.width, img.height, img.pixels.len()), (33, 25, 33 * 25));
    assert!(img.pixels.iter().any(|p| p >> 24 < 255));
    assert!(decode(&d[..d.len() / 2]).is_none() && decode(b"RIFF").is_none());
}
