//! File compressi dal file system (`decmpfs`). Dalla descrizione pubblica del formato.
use super::lzfse::{lzfse, lzvn};
use super::*;
use web::inflate;

/// `c`: l'attributo `com.apple.decmpfs`; `r`: la «resource fork», dove stanno i file più grandi, a pezzi di 64 KB.
pub fn apri(c: &[u8], r: &[u8], max: usize) -> Esito<Vec<u8>> {
    let (tipo, n) = (l32(c, 4).ok_or(ROTTO)?, l64(c, 8).ok_or(ROTTO)? as usize);
    if n > max { return Err(crate::TROPPO); }
    let uno = |d: &[u8], n: usize| -> Option<Vec<u8>> {
        // Un pezzo che non si stringeva è scritto com'era, dopo un byte che lo dice.
        Some(match tipo {
            3 | 4 => if d.first()? & 15 == 15 { d[1..].to_vec() } else { inflate::zlib_decompress(d, n).ok()? },
            7 | 8 => if *d.first()? == 6 { d[1..].to_vec() } else { let mut o = Vec::new(); lzvn(d, n, &mut o)?; o },
            11 | 12 => if d.first() == Some(&0xFF) { d[1..].to_vec() } else { lzfse(d, n)? },
            _ => return None,
        })
    };
    let tutto = || -> Option<Vec<u8>> {
        match tipo {
            1 => return c.get(16..).map(Into::into),
            3 | 7 | 11 => return uno(&c[16..], n),
            _ => {}
        }
        let mut o = Vec::with_capacity(n);
        let (base, tab) = if tipo == 4 { (b32(r, 0)?.checked_add(4)?, true) } else { (0, false) };
        let quanti = if tab { l32(r, base)? } else { l32(r, 0)? / 4 - 1 };
        for i in 0..quanti {
            let (a, b) = if tab { let a = l32(r, base + 4 + 8 * i)?; (a, a.checked_add(l32(r, base + 8 + 8 * i)?)?) } else { (l32(r, 4 * i)?, l32(r, 4 * i + 4)?) };
            if o.len() >= n { break; }
            o.extend(uno(r.get(base + a..base + b)?, (n - o.len()).min(65536))?);
        }
        Some(o)
    };
    tutto().filter(|o| o.len() == n).ok_or(ROTTO)
}
