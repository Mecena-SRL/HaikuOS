//! Gli archivi `.cab` di Microsoft ([MS-CAB]), con MSZIP e LZX.
use crate::bit::{Bit, Codici};
use crate::{n16, n32, testo, Esito};
use alloc::string::String;
use alloc::vec::Vec;

const ROTTO: &str = "L'archivio dentro il programma di installazione è rovinato.";

/// I file di `b`, col nome che hanno lì.
pub fn apri(b: &[u8], max: usize) -> Esito<Vec<(String, Vec<u8>)>> {
    leggi(b, max).ok_or(ROTTO)?
}
fn leggi(b: &[u8], max: usize) -> Option<Esito<Vec<(String, Vec<u8>)>>> {
    if !b.starts_with(b"MSCF") {
        return None;
    }
    let (cartelle, file, segni) = (n16(b, 26)?, n16(b, 28)?, n16(b, 30)?);
    // Posti riservati in più in testa, in ogni cartella e in ogni blocco.
    let (mut at, per_cartella, per_blocco) = if segni & 4 != 0 { (40 + n16(b, 36)?, *b.get(38)? as usize, *b.get(39)? as usize) } else { (36, 0, 0) };
    if segni & 3 != 0 {
        return Some(Err("Il programma è diviso in più archivi: per ora non si apre."));
    }
    let mut dati = Vec::new();
    let mut tot = 0;
    for _ in 0..cartelle {
        let (mut p, blocchi, tipo) = (n32(b, at)?, n16(b, at + 4)?, n16(b, at + 6)?);
        at += 8 + per_cartella;
        let (mut o, mut lzx) = (Vec::new(), Vec::new());
        let mut attesi = 0;
        for _ in 0..blocchi {
            let (n, fuori) = (n16(b, p + 4)?, n16(b, p + 6)?);
            p += 8 + per_blocco;
            let d = b.get(p..p + n)?;
            p += n;
            attesi += fuori;
            tot += fuori;
            if tot > max {
                return Some(Err(crate::TROPPO));
            }
            match tipo & 15 {
                0 => o.extend(d),
                // Ogni blocco comincia da capo, ma si ricorda di quelli prima.
                1 => {
                    web::inflate::inflate_dopo(&mut o, d.strip_prefix(b"CK")?, attesi).ok()?;
                }
                3 => lzx.extend(d),
                _ => return Some(Err("È compresso in un modo che HaikuOS non conosce.")),
            }
        }
        if tipo & 15 == 3 {
            o = slzx(&lzx, tipo >> 8 & 31, attesi)?;
        }
        if o.len() != attesi {
            return None;
        }
        dati.push(o);
    }
    let mut at = n32(b, 16)?;
    let (mut v, mut tot) = (Vec::new(), 0usize);
    for _ in 0..file {
        let (n, da, c) = (n32(b, at)?, n32(b, at + 4)?, n16(b, at + 8)?);
        tot += n;
        if tot > max {
            return Some(Err(crate::TROPPO));
        }
        let nome = b.get(at + 16..)?.split(|&c| c == 0).next()?;
        v.push((testo(nome), dati.get(c)?.get(da..da.checked_add(n)?)?.to_vec()));
        at += 17 + nome.len();
    }
    Some(Ok(v))
}

/// Lunghezze dei codici, scritte come differenze da quelle di prima.
fn lunghezze(b: &mut Bit, l: &mut [u8]) -> Option<()> {
    let mut p = [0u8; 20];
    for x in &mut p {
        *x = b.prendi(4)? as u8;
    }
    let p = Codici::new(&p)?;
    let mut i = 0;
    while i < l.len() {
        let mut quante = 1;
        let nuova = |vecchia: u8, z: usize| ((vecchia as usize + 17 - z) % 17) as u8;
        let v = match p.leggi(b)? {
            17 => { quante = 4 + b.prendi(4)?; 0 }
            18 => { quante = 20 + b.prendi(5)?; 0 }
            19 => { quante = 4 + b.prendi(1)?; let z = p.leggi(b).filter(|&z| z < 17)?; nuova(l[i], z) }
            z => nuova(l[i], z),
        };
        l.get_mut(i..i + quante)?.fill(v);
        i += quante;
    }
    Some(())
}

/// LZX con una finestra di 2^`f` byte: `n` byte.
fn slzx(d: &[u8], f: usize, n: usize) -> Option<Vec<u8>> {
    let posti = *[30, 32, 34, 36, 38, 42, 50].get(f.checked_sub(15)?)?;
    let mut b = Bit::new(d, true);
    let mut o: Vec<u8> = Vec::new();
    o.try_reserve_exact(n).ok()?;
    let (mut r, mut princ, mut lung) = ([1usize; 3], [0u8; 256 + 8 * 50], [0u8; 249]);
    let princ = &mut princ[..256 + 8 * posti];
    // Le chiamate del codice x86 sono state cambiate per comprimerle meglio.
    let chiamate = if b.prendi(1)? == 1 { b.prendi(16)? << 16 | b.prendi(16)? } else { 0 };
    let (mut tipo, mut resta, mut dispari) = (0, 0usize, false);
    let (mut cp, mut cl, mut ca) = (None, None, None);
    while o.len() < n {
        // Ogni 32 KB si riparte da un confine di 16 bit.
        let fine = (o.len() + 32768).min(n);
        while o.len() < fine {
            if resta == 0 {
                if dispari {
                    b.at += 1;
                    dispari = false;
                }
                tipo = b.prendi(3)?;
                resta = b.prendi(16)? << 8 | b.prendi(8)?;
                if tipo == 3 {
                    if b.prendi(1).is_some() { b.allinea(); }
                    b.byte();
                    for r in &mut r {
                        *r = n32(d, b.at)?;
                        b.at += 4;
                    }
                    dispari = resta % 2 == 1;
                } else {
                    if tipo == 2 {
                        let mut a = [0u8; 8];
                        for x in &mut a {
                            *x = b.prendi(3)? as u8;
                        }
                        ca = Some(Codici::new(&a)?);
                    }
                    lunghezze(&mut b, &mut princ[..256])?;
                    lunghezze(&mut b, &mut princ[256..])?;
                    lunghezze(&mut b, &mut lung)?;
                    (cp, cl) = (Some(Codici::new(princ)?), Some(Codici::new(&lung)?));
                }
                if resta == 0 { return None; }
            }
            if tipo == 3 {
                let k = resta.min(fine - o.len());
                o.extend(d.get(b.at..b.at + k)?);
                (b.at, resta) = (b.at + k, resta - k);
                continue;
            }
            let s = cp.as_ref()?.leggi(&mut b)?;
            let Some(s) = s.checked_sub(256) else {
                o.push(s as u8);
                resta -= 1;
                continue;
            };
            let k = 2 + if s % 8 == 7 { 7 + cl.as_ref()?.leggi(&mut b)? } else { s % 8 };
            let lontano = match s / 8 {
                p @ 0..3 => { r.swap(0, p); r[0] }
                p => {
                    let e = if p < 4 { 0 } else { (p as u32 / 2 - 1).min(17) };
                    let base = if p < 4 { p } else if p < 36 { (2 + p % 2) << e } else { (p - 34) << 17 };
                    let extra = match &ca {
                        Some(ca) if tipo == 2 && e >= 3 => (b.prendi(e - 3)? << 3) + ca.leggi(&mut b)?,
                        _ => b.prendi(e)?,
                    };
                    r = [base + extra - 2, r[0], r[1]];
                    r[0]
                }
            };
            let da = o.len().checked_sub(lontano).filter(|_| lontano > 0)?;
            for i in da..da + k {
                o.push(o[i]);
            }
            resta = resta.checked_sub(k)?;
        }
        if tipo != 3 { b.allinea(); }
    }
    if o.len() != n { return None; }
    if chiamate > 0 {
        for (i, f) in o.chunks_mut(32768).enumerate().take(32768) {
            let mut j = 0;
            while j + 10 < f.len() {
                if f[j] != 0xE8 {
                    j += 1;
                    continue;
                }
                let (qui, a) = ((i * 32768 + j) as i32, i32::from_le_bytes([f[j + 1], f[j + 2], f[j + 3], f[j + 4]]));
                if a >= -qui && a < chiamate as i32 {
                    f[j + 1..j + 5].copy_from_slice(&(if a >= 0 { a - qui } else { a + chiamate as i32 }).to_le_bytes());
                }
                j += 5;
            }
        }
    }
    Some(o)
}
