//! Ritocco di un'immagine per Anteprima (docs/anteprima.md): ruota, disegna, ritaglia, rimpicciolisce e
//! converte. L'app non vede i pixel: manda i comandi, il sistema salva una copia nuova in Immagini e
//! l'originale non si tocca.
use crate::fs::{Fs, Id, Kind};
use crate::paint::Bitmap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use prisma::image::{self, jpeg, ops, Format};

/// Scrive un file in Immagini sul disco (casa della persona); la mette il kernel.
pub static mut ARCHIVIO: Option<fn(&str, &[u8]) -> bool> = None;

/// La foto intera: dal disco, se c'è, altrimenti i pixel che il sistema ha già.
pub(crate) fn piena(fs: &Fs, id: Id) -> Option<(Bitmap, Option<jpeg::Exif>)> {
    if let Some(Ok(d)) = fs.dal_disco(id) {
        return crate::importa::apri(&d).ok();
    }
    let Kind::Image { scene, seed, w, h, cap } = fs.node(id).kind else { return None };
    let b = if cap > 0 { crate::foto_casa::pixel(fs, id, cap, i32::MAX)?.into_owned() } else { crate::art::photo(scene, seed, w as i32, h as i32, 0) };
    Some((b, None))
}

/// Pennarello rosso lungo i punti, spesso quanto basta per la misura della foto.
fn disegna(img: &mut prisma::Image, pts: &[(i32, i32)]) {
    let (w, h) = (img.w as i32, img.h as i32);
    let r = (w.max(h) / 300).max(2);
    for (i, &a) in pts.iter().enumerate() {
        let b = *pts.get(i + 1).unwrap_or(&a);
        let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) / r.max(1)) * 2 + 1;
        for k in 0..=n {
            let (cx, cy) = (a.0 + (b.0 - a.0) * k / n, a.1 + (b.1 - a.1) * k / n);
            for y in (cy - r).max(0)..(cy + r + 1).min(h) {
                for x in (cx - r).max(0)..(cx + r + 1).min(w) {
                    if (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r {
                        img.px[(y * w + x) as usize] = 0xFFE5_484D;
                    }
                }
            }
        }
    }
}

/// `d`: quarti di giro u8, formato u8 (0 come l'originale, 1 JPEG, 2 PNG), lato lungo u16 (0 = com'è),
/// ritaglio x, y, w, h e poi i tratti (n u16, n punti x, y): u16 in diecimillesimi dell'immagine ruotata.
/// Torna il nome della copia salvata.
pub fn copia(fs: &mut Fs, id: Id, d: &[u8], now: u32) -> Option<String> {
    let u = |k: usize| d.get(k..k + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as i32);
    let (&q, &fmt, lato) = (d.first()?, d.get(1)?, u(2)?);
    let crop = [u(4)?, u(6)?, u(8)?, u(10)?].map(|v| v.min(10_000));
    let name = fs.node(id).name.clone();
    let (mut b, ex) = piena(fs, id)?;
    if q % 4 != 0 {
        b = crate::apps::photos::rotate(&b, q % 4);
    }
    let (w, h) = (b.w, b.h);
    let at = |v: i32, l: i32| (v as i64 * l as i64 / 10_000) as i32;
    let mut img = prisma::Image { w: w as u32, h: h as u32, px: b.px.into_vec() };
    let mut i = 12;
    while let Some(n) = u(i) {
        let pts: Vec<(i32, i32)> = (0..n as usize).map_while(|k| Some((at(u(i + 2 + 4 * k)?.min(10_000), w), at(u(i + 4 + 4 * k)?.min(10_000), h)))).collect();
        disegna(&mut img, &pts);
        i += 2 + 4 * n as usize;
    }
    if crop != [0, 0, 10_000, 10_000] {
        img = ops::crop(&img, at(crop[0], w) as u32, at(crop[1], h) as u32, at(crop[2], w).max(1) as u32, at(crop[3], h).max(1) as u32);
    }
    let l = img.w.max(img.h);
    if lato > 0 && l > lato as u32 {
        let k = |v: u32| (v as u64 * lato as u64 / l as u64).max(1) as u32;
        img = ops::resize(&img, k(img.w), k(img.h), ops::Filter::Lanczos3);
    }
    let png = fmt == 2 || fmt == 0 && name.to_ascii_lowercase().ends_with(".png");
    let mut out = image::encode(&img, if png { Format::Png } else { Format::Jpeg }, 90).ok()?;
    if let (false, Some(mut e)) = (png, ex) {
        e.orientation = 1;
        out = jpeg::with_exif(&out, &e);
    }
    let stem = name.rsplit_once('.').map_or(name.as_str(), |a| a.0);
    let dir = fs.pictures;
    let new = fs.free_name(dir, &format!("{stem} (modificata).{}", if png { "png" } else { "jpg" }));
    // SAFETY: scritta una volta all'avvio, prima che la scrivania legga.
    let salva = unsafe { *core::ptr::addr_of!(ARCHIVIO) };
    // Senza casa su disco (prova dalla chiavetta) la copia resta in memoria, e si dice.
    let nota = if salva.is_some_and(|f| !f(&new, &out)) { " (fino allo spegnimento)" } else { "" };
    crate::importa::import_photo(fs, dir, &new, &out, now).ok()?;
    Some(new + nota)
}
