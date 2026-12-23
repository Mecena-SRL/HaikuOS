//! Il disco ISO 9660, che usa chi fa i `.dmg` da Linux: nomi lunghi, permessi e collegamenti sono nelle aggiunte «Rock Ridge».
use super::*;

pub fn apri(d: &mut dyn Disco, max: usize) -> Esito<Aperto> {
    let s = d.leggi(0x8000, 2048)?;
    let mut a = Aperto { nome: String::from_utf8_lossy(s.get(40..72).ok_or(ROTTO)?).trim().into(), ..Aperto::default() };
    let (mut da, mut tot, mut giri) = (Vec::from([(l32(&s, 158).ok_or(ROTTO)?, l32(&s, 166).ok_or(ROTTO)?, String::new())]), 0, 0);
    while let Some((at, n, su)) = da.pop() {
        if n > 64 << 20 { return Err(ROTTO); }
        let b = d.leggi(at as u64 * 2048, n)?;
        let mut i = 0;
        while i < b.len() {
            let k = b[i] as usize;
            // Una voce non sta mai fra due settori.
            if k == 0 { i = (i / 2048 + 1) * 2048; continue; }
            let r = b.get(i..i + k).ok_or(ROTTO)?;
            i += k;
            giri += 1;
            if giri > FILE_MAX { return Err(ROTTO); }
            let Some(v) = voce(r) else { return Err(ROTTO) };
            if v.nome.is_empty() || su.is_empty() && v.nome.starts_with('.') { continue; }
            let p = [&*su, &v.nome].concat();
            if v.dir { da.push((v.at, v.n, p + "/")); continue; }
            if let Some(l) = v.link { a.roba.push((p, Cosa::Link(l))); continue; }
            tot += v.n;
            if tot > max { return Err(crate::TROPPO); }
            a.roba.push((p, Cosa::File { byte: d.leggi(v.at as u64 * 2048, v.n)?, esegue: v.esegue }));
        }
    }
    Ok(a)
}

#[derive(Default)]
struct Voce { nome: String, at: usize, n: usize, dir: bool, esegue: bool, link: Option<String> }
fn voce(r: &[u8]) -> Option<Voce> {
    let k = *r.get(32)? as usize;
    let nome = r.get(33..33 + k)?;
    let mut v = Voce { at: l32(r, 2)?, n: l32(r, 10)?, dir: r.get(25)? & 2 != 0, ..Voce::default() };
    // La cartella stessa e quella sopra.
    if matches!(nome, [0] | [1]) { return Some(v); }
    let mut i = 33 + k + (k + 1) % 2;
    while let Some(e) = r.get(i..).filter(|e| e.len() > 4 && e[2] >= 4) {
        let d = e.get(4..e[2] as usize)?;
        match &e[..2] {
            b"NM" => v.nome += &String::from_utf8_lossy(d.get(1..)?),
            b"PX" => v.esegue = l32(d, 0)? & 0o111 != 0,
            b"SL" => {
                let (l, mut j) = (v.link.get_or_insert_default(), 1);
                while let Some(&[f, n]) = d.get(j..j + 2) {
                    if !l.is_empty() && !l.ends_with('/') { l.push('/'); }
                    match f & 14 { 2 => l.push('.'), 4 => *l += "..", 8 => l.push('/'), _ => *l += &String::from_utf8_lossy(d.get(j + 2..j + 2 + n as usize)?) }
                    j += 2 + n as usize;
                }
            }
            _ => {}
        }
        i += e[2] as usize;
    }
    if v.nome.is_empty() { v.nome = String::from_utf8_lossy(nome).split(';').next()?.trim_end_matches('.').into(); }
    Some(v)
}
