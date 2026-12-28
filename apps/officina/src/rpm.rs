//! Un pacchetto `.rpm` (Fedora, Red Hat, openSUSE), aperto come un progetto già pronto: i suoi file stanno dove li
//! vuole lui, le librerie che gli mancano sono quelle di Ubuntu.
use crate::app::sgonfia;
use crate::progetto::{elfi, troppo_nuovo, Progetto};
use crate::Res;
use haiku_pkg::{EXEC, LINK};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Le voci di un'intestazione che comincia a `at`: numero → testi. E dove finisce.
fn voci(b: &[u8], at: usize) -> Option<(BTreeMap<u32, Vec<String>>, usize)> {
    let n = |o: usize| Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize);
    if !b.get(at..)?.starts_with(b"\x8e\xad\xe8\x01") {
        return None;
    }
    let (quante, dati) = (n(at + 8)?, at + 16 + n(at + 8)?.checked_mul(16)?);
    let fine = dati + n(at + 12)?;
    b.get(at..fine)?;
    let mut m = BTreeMap::new();
    for i in 0..quante {
        let e = at + 16 + i * 16;
        // Testo, elenco di testi, testo tradotto (il primo è l'inglese).
        if let (tag, 6 | 8 | 9, o, k) = (n(e)?, n(e + 4)?, n(e + 8)?, n(e + 12)?) {
            let testi = b.get(dati + o..fine)?.split(|&c| c == 0).take(k);
            m.insert(tag as u32, testi.map(|t| String::from_utf8_lossy(t).into_owned()).collect());
        }
    }
    Some((m, fine))
}

/// Scorre un archivio cpio («newc»): `f` riceve percorso, tipo e permessi, contenuto, numero del file.
fn cpio(b: &[u8], mut f: impl FnMut(&str, u32, &[u8], u32)) -> Option<()> {
    let mut at = 0;
    loop {
        let h = b.get(at..at + 110).filter(|h| h.starts_with(b"07070"))?;
        let n = |i: usize| u32::from_str_radix(std::str::from_utf8(&h[6 + i * 8..14 + i * 8]).ok()?, 16).ok();
        let (nome, len) = (n(11)? as usize, n(6)? as usize);
        let p = std::str::from_utf8(b.get(at + 110..(at + 110 + nome).checked_sub(1)?)?).ok()?;
        if p == "TRAILER!!!" {
            return Some(());
        }
        let da = (at + 110 + nome).next_multiple_of(4);
        f(p.trim_start_matches('.').trim_start_matches('/'), n(1)?, b.get(da..da + len)?, n(0)?);
        at = (da + len).next_multiple_of(4);
    }
}

pub fn apri(b: &[u8]) -> Res<Progetto> {
    let rotto = "Il pacchetto è rovinato, o non è un pacchetto Fedora.";
    // 96 byte che non servono più, le firme, la scheda, i file.
    let (_, fine) = b.starts_with(b"\xed\xab\xee\xdb").then(|| voci(b, 96)).flatten().ok_or(rotto)?;
    let (s, dati) = voci(b, fine.next_multiple_of(8)).ok_or(rotto)?;
    let una = |t: u32| s.get(&t).and_then(|v| v.first()).map_or("", String::as_str);
    let arch = una(1022);
    if !matches!(arch, "x86_64" | "noarch" | "i386" | "i486" | "i586" | "i686") {
        return Err(format!("È per un altro tipo di computer ({arch}): ne serve uno per x86_64."));
    }
    let vuole = s.get(&1049).map_or(&[][..], |v| v);
    if vuole.iter().any(|v| v == "python(abi)") {
        return Err("È scritto in Python e vuole quello di Fedora: qui c'è quello di Ubuntu. Prova col suo nome: «apt install».".into());
    }
    // Un altro pezzo dello stesso programma (`vim-common` per `vim-enhanced`); le sue librerie invece le ha Ubuntu.
    let (nome, stessa) = (una(1000), format!("{}-{}", una(1001), una(1002)));
    let solo = |v: &str| v.trim_end_matches("(x86-64)").to_string();
    let suoi = vuole.iter().zip(s.get(&1050).map_or(&[][..], |v| v)).filter(|(_, ver)| ver.ends_with(&stessa)).map(|v| solo(v.0));
    if let Some(altro) = suoi.into_iter().find(|v| v != nome && !v.contains(['(', '/']) && !v.contains("lib")) {
        return Err(format!("È solo una parte del programma: le serve anche «{altro}», che sta in un altro file .rpm."));
    }
    let impronta: String = Sha256::digest(&b[dati..]).iter().map(|x| format!("{x:02x}")).collect();
    if s.get(&5092).is_some_and(|v| v.first() != Some(&impronta)) {
        return Err(rotto.into());
    }
    let forma = match una(1125) { "xz" => "xz", "zstd" => "zst", "bzip2" => "bz2", "" | "gzip" => "gz", f => return Err(format!("È compresso in un modo che qui non si legge ({f}).")) };
    let tar = sgonfia(&b[dati..], forma).ok_or(rotto)?;
    let mut p = Progetto { nome: nome.to_ascii_lowercase(), versione: una(1001).into(), cosa: una(1004).replace(['\n', '\t', '\r'], " "), dopo: una(1024).into(), ..Progetto::default() };
    // I nomi in più dello stesso file: il contenuto è solo nell'ultimo.
    let mut soli: Vec<(u32, String)> = Vec::new();
    cpio(&tar, |n, modo, d, chi| {
        if haiku_pkg::safe_path(n.as_bytes()).is_err() {
            return;
        }
        match modo >> 12 {
            8 if d.is_empty() => soli.push((chi, n.into())),
            8 => {
                let mut i = 0;
                while i < soli.len() {
                    if soli[i].0 == chi { p.pezzi.push((soli.swap_remove(i).1, format!("/{n}").into(), LINK)) } else { i += 1 }
                }
                p.pezzi.push((n.into(), d.into(), if d.starts_with(b"\x7fELF") || d.starts_with(b"#!") { EXEC } else { 0 }));
            }
            10 => p.pezzi.push((n.into(), d.into(), LINK)),
            _ => {}
        }
    }).ok_or(rotto)?;
    p.pezzi.extend(soli.into_iter().map(|(_, n)| (n, Vec::new(), 0)));
    // Il caricatore di Ubuntu non guarda in `usr/lib64`.
    let lib: Vec<_> = p.pezzi.iter().filter_map(|f| f.0.strip_prefix("usr/lib64/").filter(|n| !n.contains('/') && n.contains(".so")).map(|n| (format!("usr/lib/x86_64-linux-gnu/{n}"), format!("/{}", f.0).into_bytes(), LINK))).collect();
    let sue: BTreeSet<&str> = p.pezzi.iter().map(|f| f.0.rsplit('/').next().unwrap_or(&f.0)).collect();
    for e in elfi(&p.pezzi) {
        troppo_nuovo(&e)?;
        p.librerie.extend(e.serve.into_iter().filter(|l| !sue.contains(l.as_str())));
    }
    p.pezzi.extend(lib);
    // Gli altri pacchetti che chiede, se anche Ubuntu li chiama così.
    p.anche = vuole.iter().map(|v| solo(v)).filter(|v| !v.contains(['(', '/'])).collect();
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un `.rpm` vero: `RPM=file cargo test`. Rovinato in qualunque punto non deve mai far cadere l'officina.
    #[test]
    fn rovinati() {
        assert!(apri(b"").is_err() && apri(&[0xed, 0xab, 0xee, 0xdb]).is_err());
        let Ok(f) = std::env::var("RPM") else { return };
        let b = std::fs::read(f).unwrap();
        assert!(!apri(&b).unwrap().pezzi.is_empty());
        for i in 0..4000 {
            let mut c = b.clone();
            c[i * 7 % 28000] ^= 1 << (i % 8);
            let _ = apri(&c);
            c.truncate(i * 31 % b.len());
            assert!(apri(&c).is_err());
        }
    }

    #[test]
    fn archivio() {
        let voce = |n: &str, modo: u32, d: &[u8], ino: u32| {
            let mut v = format!("070701{ino:08x}{modo:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{n}\0", 0, 0, 1, 0, d.len(), 0, 0, 0, 0, n.len() + 1, 0).into_bytes();
            v.resize(v.len().next_multiple_of(4), 0);
            v.extend(d);
            v.resize(v.len().next_multiple_of(4), 0);
            v
        };
        let b = [voce("./usr/bin/a", 0o100755, b"uno", 7), voce("./usr/b", 0o120777, b"bin/a", 8), voce("TRAILER!!!", 0, b"", 0)].concat();
        let mut v = Vec::new();
        cpio(&b, |n, m, d, i| v.push((n.to_string(), m >> 12, d.to_vec(), i))).unwrap();
        assert_eq!(v, [("usr/bin/a".into(), 8, b"uno".to_vec(), 7), ("usr/b".into(), 10, b"bin/a".to_vec(), 8)]);
        assert!(cpio(&b[..b.len() - 130], |_, _, _, _| {}).is_none());
    }
}
