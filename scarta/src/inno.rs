//! I programmi di installazione fatti con Inno Setup (jrsoftware.org), dalla 5.5 Unicode alla 6.5. Le sue tabelle cambiano a ogni
//! versione, quindi non si leggono dall'inizio: si cercano le voci dei file, che si riconoscono perché stanno tutte in fila.
use crate::{giunta, lzma, n32, Esito, Voce, TROPPO};
use alloc::string::String;
use alloc::vec::Vec;

const ROTTO: &str = "Il programma di installazione è rovinato.";
const FIRMA: &[u8] = b"rDlPtS\xCD\xE6\xD7\x7B\x0B\x2A";

/// Dove stanno le tabelle e i dati.
fn posti(b: &[u8]) -> Option<(usize, usize)> {
    let da = b.starts_with(b"MZ").then(|| b.windows(12).rposition(|w| w == FIRMA))?? + 12;
    let (t, d) = if n32(b, da)? == 1 { (n32(b, da + 20)?, n32(b, da + 24)?) } else { (n32(b, da + 28)?, n32(b, da + 36)?) };
    b.get(t..)?.starts_with(b"Inno Setup Setup Data (").then_some((t, d))
}
pub fn riconosci(b: &[u8]) -> bool {
    posti(b).is_some()
}

/// Un blocco delle tabelle, e dove finisce: controllo, misura, se è compresso, poi pezzi da 4 KB col loro controllo.
fn blocco(b: &[u8], da: usize, max: usize) -> Option<(Vec<u8>, usize)> {
    // Le versioni nuove hanno qualcosa prima: comincia dove il controllo torna.
    let (da, l) = (da..da + 200).find_map(|i| [5, 9].into_iter().find(|&l| b.get(i + 4..i + 4 + l).is_some_and(|x| Some(web::inflate::crc32(x) as usize) == n32(b, i))).map(|l| (i + 4, l)))?;
    let fine = (da + l).checked_add(n32(b, da)?)?;
    let d: Vec<u8> = b.get(da + l..fine)?.chunks(4100).flat_map(|c| c.get(4..).unwrap_or(&[])).copied().collect();
    Some((if b[da + l - 1] == 0 { d } else { lzma::apri(&d, max)? }, fine))
}

/// `n` parole in fila da `at`: misura in byte e testo in UTF-16. Dove finiscono, e le prime tre.
fn parole(d: &[u8], mut at: usize, n: usize) -> Option<(usize, [&[u8]; 3])> {
    let mut v = [&[][..]; 3];
    for i in 0..n {
        let l = n32(d, at).filter(|l| l % 2 == 0 && *l <= 8192)?;
        let t = d.get(at + 4..at + 4 + l)?;
        if t.chunks_exact(2).any(|c| c[1] == 0 && c[0] < 32 && !b"\t\r\n".contains(&c[0])) { return None; }
        if let Some(v) = v.get_mut(i) { *v = t; }
        at += 4 + l;
    }
    Some((at, v))
}
fn testo(t: &[u8]) -> String {
    char::decode_utf16(t.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))).map(|c| c.unwrap_or('?')).collect()
}
/// Dove metterebbe un file.
fn posto(t: &[u8]) -> String {
    let t = testo(t).replace('\\', "/");
    let (dove, resto) = t.strip_prefix('{').and_then(|t| t.split_once('}')).unwrap_or(("", &t));
    giunta(match dove { "app" => "$INSTDIR", "sys" | "syswow64" | "sysnative" => "$System", _ => "$Altro" }, resto)
}

/// Le voci dei file: quante parole, quanto occupa il resto, e lì dentro il numero del file nei dati.
const FORME: [(usize, usize, usize); 2] = [(10, 43, 20), (15, 81, 57)];

/// La fila più lunga di voci: percorso e numero, e dove finisce.
fn voci(d: &[u8]) -> (Vec<(&[u8], usize)>, usize) {
    let (mut meglio, mut fine, mut at) = (Vec::new(), 0, 0);
    while at + 10 < d.len() {
        // Una parola vuota e una che comincia con `{`.
        if d[at..at + 4] != [0; 4] || d[at + 6..at + 10] != [0, 0, b'{', 0] {
            at += 1;
            continue;
        }
        let (mut v, mut q) = (Vec::new(), at);
        for (n, resto, dove) in FORME {
            let (mut w, mut p) = (Vec::new(), at);
            while let Some((e, [da, a, _])) = parole(d, p, n) {
                // Quelli che stanno fuori dal programma non hanno numero.
                match n32(d, e + dove) {
                    Some(0xFFFF_FFFF) => {}
                    Some(i) if da.is_empty() && i < 1 << 20 && d.len() >= e + resto => w.push((a, i)),
                    _ => break,
                }
                p = e + resto;
            }
            if w.len() > v.len() { (v, q) = (w, p); }
        }
        // Dentro una fila già letta non ne comincia una più lunga.
        at = q.max(at + 1);
        if v.len() > meglio.len() { (meglio, fine) = (v, q); }
    }
    (meglio, fine)
}

pub fn apri(b: &[u8], max: usize) -> Esito<Voce> {
    leggi(b, max).ok_or(ROTTO)?
}
fn leggi(b: &[u8], max: usize) -> Option<Esito<Voce>> {
    let (tab, dati) = posti(b)?;
    let (d, fine) = blocco(b, tab + 64, max)?;
    let (luoghi, _) = blocco(b, fine, max)?;
    let (file, dopo) = voci(&d);
    let quanti = file.iter().map(|f| f.1 + 1).max().unwrap_or(0);
    if quanti == 0 || luoghi.len() % quanti != 0 {
        return Some(Err("È fatto con una versione di Inno Setup che HaikuOS non conosce."));
    }
    // Di ogni file: disco, inizio del suo gruppo, posto lì dentro, misura, misura del gruppo; in fondo i segni.
    let l = luoghi.len() / quanti;
    let nuovo = l >= 89;
    let (cambiato, chiuso) = if nuovo { (4, 8) } else { (16, 64) };
    let segni = if nuovo { l - 1 } else if l >= 81 { 84 } else { 72 };
    if l < 74 { return None; }
    let mut v = Voce::default();
    let mut p = 0;
    for i in 0..10 {
        let (e, t) = parole(&d, p, 1)?;
        if i == 0 { v.nome = testo(t[0]) } else if i == 9 { v.versione = testo(t[0]) }
        p = e;
    }
    // Gruppo, misura del gruppo, posto lì dentro, misura, se il codice è cambiato, percorso.
    let mut ordine: Vec<(usize, usize, usize, usize, bool, String)> = Vec::new();
    for (t, i) in file {
        let r = &luoghi[i * l..(i + 1) * l];
        let q = if nuovo { 16 } else { 12 };
        if n32(r, 0)? > 0 || n32(r, 4)? > 0 { return Some(Err("È diviso in più file: per ora non si apre.")); }
        if r[segni] & chiuso != 0 { return Some(Err("È chiuso con una password.")); }
        ordine.push((n32(r, 8)?, n32(r, q + 16)?, n32(r, q)?, n32(r, q + 8)?, r[segni] & cambiato != 0, posto(t)));
    }
    ordine.sort_by_key(|x| x.0);
    let mut tot = 0;
    for g in ordine.chunk_by(|a, b| a.0 == b.0) {
        let c = b.get(dati.checked_add(g[0].0)?..)?.get(..4 + g[0].1)?.strip_prefix(b"zlb\x1A")?;
        let resta = max - tot;
        let o = match c.first()? {
            0x5D => lzma::apri(c, resta),
            0x78 => web::inflate::zlib_decompress(c, resta).ok(),
            0..=40 => lzma::apri2(c, resta),
            _ => return Some(Err("È compresso in un modo che HaikuOS non conosce.")),
        };
        let Some(o) = o else { return Some(Err(TROPPO)) };
        for (.., da, n, cambiato, p) in g {
            tot += n;
            if tot > max { return Some(Err(TROPPO)); }
            let mut f = o.get(*da..da.checked_add(*n)?)?.to_vec();
            if *cambiato { chiamate(&mut f); }
            v.file.push((p.clone(), f));
        }
    }
    // I collegamenti vengono subito dopo: nome, programma, argomenti.
    let mut p = dopo;
    while p + 10 < d.len().min(dopo + (1 << 16)) {
        match parole(&d, p, 3) {
            Some((e, [n, f, a])) if n.starts_with(b"{\0") && f.starts_with(b"{\0a\0p\0p\0") && a.is_empty() => {
                v.menu.push(posto(f));
                p = e;
            }
            _ => p += 1,
        }
    }
    Some(Ok(v))
}

/// Le chiamate del codice x86 erano state cambiate per comprimerle meglio: 64 KB per volta.
fn chiamate(b: &mut [u8]) {
    for (k, b) in b.chunks_mut(1 << 16).enumerate() {
        let mut i = 0;
        while i + 4 < b.len() {
            if b[i] | 1 != 0xE9 {
                i += 1;
                continue;
            }
            i += 1;
            if matches!(b[i + 3], 0 | 0xFF) {
                let r = (b[i] as usize | (b[i + 1] as usize) << 8 | (b[i + 2] as usize) << 16).wrapping_sub((k << 16) + i + 4);
                if r & 0x80_0000 != 0 { b[i + 3] = !b[i + 3]; }
                (b[i], b[i + 1], b[i + 2]) = (r as u8, (r >> 8) as u8, (r >> 16) as u8);
            }
            i += 4;
        }
    }
}
