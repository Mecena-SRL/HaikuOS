//! La miniatura che molti programmi mettono dentro i loro file: la barra spaziatrice la mostra anche senza averli
//! (docs/anteprima.md). Nessun formato si legge davvero: si va dritti all'immagine, e se qualcosa non torna non ce n'è.
use crate::{archivi::sgonfia, fornitori::immagine, paint::Bitmap};
use alloc::vec::Vec;
use haiku_office::zip;

/// Dove la tengono i file che sono uno ZIP: dalla più grande.
const POSTI: [&str; 9] = [
    "mergedimage.png",            // Krita, OpenRaster (Drawpile, MyPaint)
    "preview.png",                // Krita
    "QuickLook/Preview.png",      // Pixelmator
    "preview.jpg",                // Pages, Numbers, Keynote
    "previews/preview.png",       // Sketch
    "thumbnails/Thumbnail.png",   // FreeCAD
    "Metadata/thumbnail.png",     // stampa 3D (3MF)
    "docProps/thumbnail.jpeg",    // Word, Excel, PowerPoint
    "Thumbnails/thumbnail.png",   // LibreOffice, OpenRaster
];

pub fn dentro(b: &[u8]) -> Option<Bitmap> {
    match b {
        [b'P', b'K', 3, 4, ..] => {
            // Una troppo grande o rovinata non conta: si guarda la prossima.
            let mut v = Vec::new();
            zip::voci(b, |e| {
                let k = POSTI.iter().position(|p| p.as_bytes() == e.nome).filter(|_| e.size <= 8 << 20);
                v.extend(k.map(|k| (k, e.dati, e.metodo, e.size, e.crc)));
                false
            })?;
            v.sort_by_key(|x| x.0);
            v.iter().find_map(|x| immagine(&sgonfia(x.1, x.2, x.3, x.4)?))
        }
        [b'8', b'B', b'P', b'S', ..] => immagine(photoshop(b)?),
        [b'A', b'C', b'1', b'0', ..] => immagine(&autocad(b)?),
        [b'B', b'L', b'E', b'N', b'D', b'E', b'R', ..] => blender(b),
        _ => None,
    }
}

/// Photoshop: fra le «risorse», la 1036 è una JPEG dopo 28 byte di misure. I numeri cominciano dal byte più grande.
fn photoshop(b: &[u8]) -> Option<&[u8]> {
    let n = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
    let da = 30 + n(26)?;
    let fine = (da + 4).checked_add(n(da)?)?.min(b.len());
    let mut i = da + 4;
    while i + 12 <= fine && b[i..].starts_with(b"8BIM") {
        // Un nome (lunghezza e lettere, pari), poi quanto è lunga (pari anche lei).
        let dati = i + 6 + (b[i + 6] as usize + 2 & !1) + 4;
        let k = n(dati - 4)?;
        if b[i + 4..i + 6] == 1036u16.to_be_bytes() {
            return b.get(dati + 28..dati.checked_add(k)?);
        }
        i = dati.checked_add(k + 1 & !1)?;
    }
    None
}

/// AutoCAD (DWG): dal 13° byte, dove sta l'anteprima; lì un segno di 16 byte, la lunghezza, e quante ce ne sono: tipo (2 BMP
/// senza capo, 6 PNG), dove, quanto.
fn autocad(b: &[u8]) -> Option<Vec<u8>> {
    let n = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
    let da = n(13)?;
    if !b.get(da..)?.starts_with(&[0x1F, 0x25, 0x6D, 0x07, 0xD4, 0x36, 0x28, 0x28]) {
        return None;
    }
    (0..*b.get(da + 20)? as usize).find_map(|k| {
        let e = da + 21 + k * 9;
        let d = b.get(n(e + 1)?..n(e + 1)?.checked_add(n(e + 5)?)?)?;
        match b[e] {
            6 => Some(d.to_vec()),
            2 => {
                // Il capo che manca: `BM`, quanto è lungo tutto, dove cominciano i punti (dopo misure e colori).
                let (bit, usati) = (*d.get(14)? as u32, u32::from_le_bytes(d.get(32..36)?.try_into().ok()?));
                let colori = if usati > 0 || bit > 8 { usati.min(256) } else { 1 << bit };
                let mut v = b"BM".to_vec();
                [d.len() as u32 + 14, 0, 14 + d[0] as u32 + colori * 4].iter().for_each(|x| v.extend(x.to_le_bytes()));
                v.extend(d);
                Some(v)
            }
            _ => None,
        }
    })
}

/// Blender: pezzi col loro nome; `TEST` è l'anteprima, coi punti com'è, dal basso. Vale fino alla 4: dalla 5 il capo è diverso, e
/// quelli compressi li apre solo lui.
fn blender(b: &[u8]) -> Option<Bitmap> {
    let capo = match b.get(7)? { b'-' => 24, b'_' => 20, _ => return None };
    let n = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
    let mut i = 12;
    for _ in 0..8 {
        let dati = b.get(i + capo..)?.get(..n(i + 4)?)?;
        if b[i..].starts_with(b"TEST") {
            let (w, h) = (n(i + capo)?, n(i + capo + 4)?);
            let px = dati.get(8..).filter(|p| (1..=1024).contains(&w) && (1..=1024).contains(&h) && p.len() >= w * h * 4)?;
            let punto = |p: &[u8]| u32::from_le_bytes([p[2], p[1], p[0], p[3]]);
            let px: Vec<u32> = px[..w * h * 4].chunks_exact(w * 4).rev().flat_map(|r| r.chunks_exact(4).map(punto)).collect();
            return Some(Bitmap { w: w as i32, h: h as i32, px: px.into() });
        }
        i += capo + dati.len();
    }
    None
}
