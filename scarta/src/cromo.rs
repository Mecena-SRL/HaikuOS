//! I programmi che si installano come Chrome: tutto sta in un `.7z` fra le risorse dell'`.exe` (`B7`). Edge lo chiude una volta di
//! più dentro a chi lo tiene aggiornato: risorsa `B`, LZMA con il filtro BCJ2, e poi un tar. Chi si apre da solo, come 7-Zip, ha il `.7z` in coda.
use crate::app::{presenta, Pe};
use crate::{lzma, n32, sette, ROTTO, TROPPO, Esito, Voce};
use alloc::borrow::Cow;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

enum Che<'a> {
    Sette(&'a [u8]),
    Chiuso(&'a [u8]),
}

fn dentro(b: &[u8]) -> Option<Che<'_>> {
    let pe = Pe::apri(b)?;
    let r = |t: &str| pe.risorse(t).into_iter().map(|r| r.1);
    r("B7").find(|r| r.starts_with(sette::FIRMA)).map(Che::Sette).or_else(|| r("B").filter(|r| r.starts_with(&[0x5D, 0, 0])).max_by_key(|r| r.len()).map(Che::Chiuso)).or_else(|| {
        // Prima dell'archivio può esserci un testo che dice che cosa fare.
        let c = pe.coda();
        (0..c.len().min(1 << 16)).find(|&i| c[i..].starts_with(sette::FIRMA)).map(|i| Che::Sette(&c[i..]))
    })
}
pub fn riconosci(b: &[u8]) -> bool {
    dentro(b).is_some()
}

pub fn apri(b: &[u8], max: usize) -> Esito<Voce> {
    let a = match dentro(b).ok_or(ROTTO)? {
        Che::Sette(a) => a,
        Che::Chiuso(c) => {
            let t = tar(c, max)?;
            let (at, n) = trova(&t).ok_or("Non contiene nessun programma: forse lo scarica da internet.")?;
            return apri(&t[at..at + n], max);
        }
    };
    let mut file = sette::apri(Cow::Borrowed(a), max)?;
    // Un archivio solo copiato, chiuso dentro a uno compresso.
    if file.len() == 1 && file[0].1.starts_with(sette::FIRMA) {
        file = sette::apri(Cow::Owned(file.remove(0).1), max)?;
    }
    let (nome, v) = presenta(&Pe::apri(b).ok_or(ROTTO)?);
    let file = file.into_iter().map(|(p, b)| (format!("$INSTDIR/{p}"), b)).collect();
    Ok(Voce { nome: nome.unwrap_or_default(), versione: v.map_or(String::new(), |v| v.map(|n| format!("{n}")).join(".")), file, menu: Vec::new() })
}

/// Cinque misure: quanto esce, e quanto sono lunghi i quattro pezzi del filtro che seguono.
fn tar(c: &[u8], max: usize) -> Esito<Vec<u8>> {
    let n = c.get(5..13).map(|b| u64::from_le_bytes(core::array::from_fn(|i| b[i]))).ok_or(ROTTO)?;
    let n = usize::try_from(n).ok().filter(|&n| n <= max).ok_or(TROPPO)?;
    let t = lzma::esatti(c[0], &c[13..], n, 0).ok_or(ROTTO)?;
    let mut m = [0; 5];
    for (i, m) in m.iter_mut().enumerate() { *m = n32(&t, 4 * i).ok_or(ROTTO)?; }
    if m[0] > max { return Err(TROPPO); }
    let mut resto = &t[20..];
    let mut p = [&[][..]; 4];
    for (p, &m) in p.iter_mut().zip(&m[1..]) { (*p, resto) = resto.split_at_checked(m).ok_or(ROTTO)?; }
    sette::bcj2(p[0].to_vec(), p[1], p[2], p[3], m[0]).ok_or(ROTTO)
}

/// Nel tar, il primo file che è a sua volta uno di questi.
fn trova(t: &[u8]) -> Option<(usize, usize)> {
    let mut at = 0usize;
    loop {
        let n = t.get(at + 124..at + 136)?.iter().filter(|c| c.is_ascii_digit()).fold(0usize, |v, c| v.wrapping_mul(8) + (c - b'0') as usize);
        at += 512;
        if matches!(dentro(t.get(at..at.checked_add(n)?)?), Some(Che::Sette(_))) { return Some((at, n)); }
        at = (at + n).next_multiple_of(512);
    }
}
