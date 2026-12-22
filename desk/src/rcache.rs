//! Cache dei disegni su disco (docs/render-cache.md).
//!
//! Il primo disegno è vettoriale o procedurale (sfondo, foto e copertine generate). Il risultato
//! resta in memoria e, con questo modulo, diventa un file piccolo: al riavvio si ricarica invece
//! di ricalcolarlo. I pixel sono compressi senza perdite (righe RLE, con o senza differenza dalla
//! riga sopra). Il file vale solo per lo stesso codice di disegno: `ART_HASH` cambia con `art.rs`
//! e `geom.rs`, e un file vecchio viene ignorato.
use alloc::vec::Vec;

include!(concat!(env!("OUT_DIR"), "/art_hash.rs"));

const MAGIC: &[u8; 4] = b"HKDC";
const VERSION: u32 = 1;

/// Comprime `px` (`w` pixel per riga). Pixel opachi: 3 byte per pixel nei letterali.
pub fn encode(px: &[u32], w: usize, out: &mut Vec<u8>) {
    let opaque = px.iter().all(|p| p >> 24 == 0xFF);
    out.push(opaque as u8);
    let mut row = Vec::with_capacity(w);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for (y, line) in px.chunks(w.max(1)).enumerate() {
        a.clear();
        rle(line, opaque, &mut a);
        let up = y > 0;
        if up {
            row.clear();
            let prev = &px[(y - 1) * w..y * w];
            row.extend(line.iter().zip(prev).map(|(p, q)| p ^ q));
            b.clear();
            rle(&row, opaque, &mut b);
        }
        if up && b.len() < a.len() {
            out.push(1);
            out.extend_from_slice(&b);
        } else {
            out.push(0);
            out.extend_from_slice(&a);
        }
    }
}

/// Token: `n` < 128 = `n + 1` pixel letterali; `n` ≥ 128 = `n - 126` copie del pixel che segue.
fn rle(v: &[u32], opaque: bool, out: &mut Vec<u8>) {
    let put = |out: &mut Vec<u8>, p: u32| {
        let b = p.to_le_bytes();
        out.extend_from_slice(if opaque { &b[..3] } else { &b });
    };
    let mut i = 0;
    while i < v.len() {
        let mut r = 1;
        while i + r < v.len() && v[i + r] == v[i] && r < 129 {
            r += 1;
        }
        if r >= 2 {
            out.push((r + 126) as u8);
            put(out, v[i]);
            i += r;
            continue;
        }
        let mut l = 1;
        while i + l < v.len() && l < 128 && !(i + l + 1 < v.len() && v[i + l] == v[i + l + 1]) {
            l += 1;
        }
        out.push((l - 1) as u8);
        for &p in &v[i..i + l] {
            put(out, p);
        }
        i += l;
    }
}

/// Decomprime `w`×`h` pixel; restituisce i pixel e i byte letti.
pub fn decode(data: &[u8], w: usize, h: usize) -> Option<(Vec<u32>, usize)> {
    let opaque = *data.first()? != 0;
    let pb = if opaque { 3 } else { 4 };
    let mut at = 1;
    let mut px: Vec<u32> = Vec::with_capacity(w * h);
    for y in 0..h {
        let up = *data.get(at)? == 1;
        at += 1;
        let start = px.len();
        while px.len() - start < w {
            let n = *data.get(at)? as usize;
            at += 1;
            let mut pix = || -> Option<u32> {
                let s = data.get(at..at + pb)?;
                at += pb;
                // Pixel opaco: alfa piena; nella differenza dalla riga sopra l'alfa è zero.
                let a = if opaque { if up { 0 } else { 0xFF } } else { s[3] as u32 };
                Some(s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16 | a << 24)
            };
            if n >= 128 {
                let p = pix()?;
                px.extend(core::iter::repeat_n(p, n - 126));
            } else {
                for _ in 0..=n {
                    let p = pix()?;
                    px.push(p);
                }
            }
        }
        if px.len() - start != w {
            return None;
        }
        if up {
            if y == 0 {
                return None;
            }
            for x in 0..w {
                px[start + x] ^= px[start + x - w];
            }
        }
    }
    Some((px, at))
}

/// Un disegno salvato: chiave (tipo e parametri), misure, pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: [u32; 6],
    pub w: u32,
    pub h: u32,
    pub px: Vec<u32>,
}

/// Scrive il file della cache.
pub fn save(entries: &[(&[u32; 6], u32, u32, &[u32])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&ART_HASH.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (key, w, h, px) in entries {
        for k in key.iter() {
            out.extend_from_slice(&k.to_le_bytes());
        }
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        let mut body = Vec::new();
        encode(px, *w as usize, &mut body);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
    }
    out
}

/// Legge il file della cache. File di un'altra versione o di un altro codice di disegno: vuoto.
pub fn load(data: &[u8]) -> Vec<Entry> {
    let mut v = Vec::new();
    let u32_at = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if data.get(..4) != Some(MAGIC) || u32_at(4) != Some(VERSION) || data.get(8..16).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8]))) != Some(ART_HASH) {
        return v;
    }
    let n = u32_at(16).unwrap_or(0);
    let mut at = 20;
    for _ in 0..n {
        let mut key = [0u32; 6];
        for (i, k) in key.iter_mut().enumerate() {
            let Some(x) = u32_at(at + 4 * i) else { return v };
            *k = x;
        }
        at += 24;
        let (Some(w), Some(h), Some(len)) = (u32_at(at), u32_at(at + 4), u32_at(at + 8)) else { return v };
        at += 12;
        let Some(body) = data.get(at..at + len as usize) else { return v };
        at += len as usize;
        if (w as u64) * (h as u64) > 4096 * 4096 {
            return v;
        }
        match decode(body, w as usize, h as usize) {
            Some((px, used)) if used == body.len() => v.push(Entry { key, w, h, px }),
            _ => return v,
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art;

    #[test]
    fn compressione_senza_perdite() {
        for (w, h, hour) in [(320, 200, 12 * 16), (97, 61, 2 * 16)] {
            let b = art::wallpaper(w, h, hour);
            let mut out = Vec::new();
            encode(&b.px, w as usize, &mut out);
            assert!(out.len() < b.px.len() * 4 / 4, "almeno 4 volte più piccolo: {} byte", out.len());
            let (px, used) = decode(&out, w as usize, h as usize).unwrap();
            assert_eq!(used, out.len());
            assert_eq!(px, b.px[..]);
        }
        // Alfa non piena, rumore: deve restare uguale.
        let px: Vec<u32> = (0..999u32).map(|i| i.wrapping_mul(2_654_435_761) ^ (i / 7)).collect();
        let mut out = Vec::new();
        encode(&px, 37, &mut out);
        assert_eq!(decode(&out, 37, 27).unwrap().0, px);
    }

    #[test]
    fn file_e_versione() {
        let a = art::photo(art::Scene::Beach, 3, 64, 40, 0);
        let k = [1, 2, 3, 4, 5, 6];
        let f = save(&[(&k, 64, 40, &a.px)]);
        let e = load(&f);
        assert_eq!(e, [Entry { key: k, w: 64, h: 40, px: a.px.to_vec() }]);
        let mut g = f.clone();
        g[8] ^= 1; // altro codice di disegno
        assert!(load(&g).is_empty());
        assert!(load(&f[..f.len() - 3]).is_empty(), "file troncato");
    }
}
