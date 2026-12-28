//! Un `.AppImage`: un programma che apre un disco compresso (SquashFS 4) che si porta in coda. Il programma non si lancia:
//! il disco lo leggiamo noi, e i suoi file diventano quelli dell'app. Le librerie che dà per scontate sono quelle di Ubuntu.
use crate::progetto::{di_ubuntu, elf, pulito, troppo_nuovo, Elf, Progetto};
use crate::Res;
use haiku_pkg::{EXEC, LINK};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

/// Librerie che un AppImage si aspetta dal sistema, anche quando ne tiene una copia di riserva.
const DI_CASA: &[&str] = &["libfontconfig.so.1", "libfreetype.so.6", "libharfbuzz.so.0", "libfribidi.so.0", "libexpat.so.1", "libz.so.1", "libuuid.so.1", "libgcc_s.so.1", "libstdc++.so.6", "libGL.so.1", "libEGL.so.1", "libX11.so.6", "libxcb.so.1", "libdrm.so.2", "libgbm.so.1", "libasound.so.2", "libSM.so.6", "libICE.so.6", "libgpg-error.so.0", "libcom_err.so.2"];

/// Un file più grande di così non si tiene aperto: si riprende dal disco quando si scrive l'app.
const LONTANO: usize = 1 << 20;
/// Tutti i file insieme.
const PIENO: u64 = 32 << 30;

pub struct Disco {
    /// L'AppImage intero, e dove comincia il disco.
    b: Vec<u8>,
    base: usize,
    come: u16,
    blocco: usize,
    /// Dove sta l'elenco dei pezzi in comune.
    pezzi: usize,
    /// Blocchi di indice già aperti: dove cominciano, cosa c'è dentro, dove comincia il prossimo.
    indici: BTreeMap<usize, (Vec<u8>, usize)>,
    /// L'ultimo pezzo in comune fra file piccoli.
    comune: (usize, Vec<u8>),
}

/// Dove sta il contenuto di un file nel disco.
pub struct Nodo {
    da: usize,
    pub len: usize,
    misure: Vec<usize>,
    pezzo: usize,
    dove: usize,
    pub sha256: [u8; 32],
}

/// Un file del disco: quello che c'è dentro o, se è grande, dove riprenderlo.
struct Voce {
    nome: String,
    b: Vec<u8>,
    flags: u32,
    elf: Option<Elf>,
    lontano: Option<Nodo>,
}

fn n(b: &[u8], o: usize, k: usize) -> Option<usize> {
    Some(b.get(o..o.checked_add(k)?)?.iter().rev().fold(0, |a, &c| a << 8 | c as usize))
}

impl Disco {
    fn nuovo(b: Vec<u8>, base: usize) -> Option<Disco> {
        let d = b.get(base..)?;
        let blocco = n(d, 12, 4).filter(|k| (4096..=1 << 20).contains(k))?;
        let (come, pezzi) = (n(d, 20, 2)? as u16, n(d, 80, 8)?);
        Some(Disco { b, base, come, blocco, pezzi, indici: BTreeMap::new(), comune: (0, Vec::new()) })
    }

    fn b(&self) -> &[u8] {
        &self.b[self.base..]
    }

    fn apri(&self, da: usize, len: usize, intero: bool, max: usize) -> Option<Vec<u8>> {
        let b = self.b().get(da..da.checked_add(len)?)?;
        let mut v = Vec::new();
        match self.come {
            _ if intero => v = b.to_vec(),
            1 => v = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(b, max).ok()?,
            4 => _ = lzma_rust2::XzReader::new(b, false).take(max as u64).read_to_end(&mut v).ok()?,
            _ => _ = ruzstd::decoding::StreamingDecoder::new(b).ok()?.take(max as u64).read_to_end(&mut v).ok()?,
        }
        Some(v)
    }

    /// `len` byte di un indice, dal punto `o` del blocco che comincia a `da`.
    fn indice(&mut self, mut da: usize, mut o: usize, len: usize) -> Option<Vec<u8>> {
        let mut v = Vec::new();
        while v.len() < len {
            if !self.indici.contains_key(&da) {
                let h = n(self.b(), da, 2)?;
                let b = self.apri(da + 2, h & 0x7FFF, h & 0x8000 != 0, 8192)?;
                self.indici.insert(da, (b, da + 2 + (h & 0x7FFF)));
            }
            let (b, poi) = &self.indici[&da];
            let p = b.get(o..)?;
            if p.is_empty() && b.is_empty() {
                return None;
            }
            v.extend(&p[..p.len().min(len - v.len())]);
            (da, o) = (*poi, 0);
        }
        Some(v)
    }

    /// Il contenuto di un file: blocchi in fila, e in fondo un pezzo di quello in comune.
    pub fn file(&mut self, f: &Nodo) -> Option<Vec<u8>> {
        let (blocco, len, mut da) = (self.blocco, f.len, f.da);
        let mut v = Vec::new();
        v.try_reserve_exact(len).ok()?;
        for m in &f.misure {
            let (k, intero) = (m & 0xFF_FFFF, m & 0x100_0000 != 0);
            if k == 0 {
                v.resize((v.len() + blocco).min(len), 0);
            } else {
                v.extend(self.apri(da, k, intero, blocco)?);
            }
            da += k;
        }
        if f.pezzo != 0xFFFF_FFFF {
            let i = n(self.b(), self.pezzi.checked_add(f.pezzo / 512 * 8)?, 8)?;
            let e = self.indice(i, f.pezzo % 512 * 16, 16)?;
            let (da, k) = (n(&e, 0, 8)?, n(&e, 8, 4)?);
            if self.comune.0 != da || self.comune.1.is_empty() {
                self.comune = (da, self.apri(da, k & 0xFF_FFFF, k & 0x100_0000 != 0, blocco)?);
            }
            v.extend(self.comune.1.get(f.dove..f.dove + len.checked_sub(v.len())?)?);
        }
        (v.len() == len).then_some(v)
    }
}

/// Tutti i file di un disco SquashFS.
fn leggi(d: &mut Disco) -> Option<Vec<Voce>> {
    let (radice, nodi, cartelle) = (n(d.b(), 32, 8)?, n(d.b(), 64, 8)?, n(d.b(), 72, 8)?);
    let (mut v, mut coda, mut peso) = (Vec::new(), vec![(radice, String::new())], 0);
    let mut visti = 0;
    while let Some((r, nome)) = coda.pop() {
        visti += 1;
        if visti > 200_000 || nome.len() > 1000 {
            return None;
        }
        let (da, o) = (nodi.checked_add(r >> 16)?, r & 0xFFFF);
        let h = d.indice(da, o, 16)?;
        let mut campi = |k| d.indice(da, o, k);
        match n(&h, 0, 2)? {
            tipo @ (1 | 8) => {
                let c = campi(40)?;
                let (inizio, len, dove) = if tipo == 1 { (n(&c, 16, 4)?, n(&c, 24, 2)?, n(&c, 26, 2)?) } else { (n(&c, 24, 4)?, n(&c, 20, 4)?, n(&c, 34, 2)?) };
                let l = d.indice(cartelle.checked_add(inizio)?, dove, len.checked_sub(3)?)?;
                let mut p = 0;
                while p + 12 <= l.len() {
                    let (quanti, su) = (n(&l, p, 4)? + 1, n(&l, p + 4, 4)?);
                    p += 12;
                    for _ in 0..quanti {
                        let k = n(&l, p + 6, 2)? + 1;
                        let f = std::str::from_utf8(l.get(p + 8..p + 8 + k)?).ok()?;
                        let f = if nome.is_empty() { f.to_string() } else { format!("{nome}/{f}") };
                        if haiku_pkg::safe_path(f.as_bytes()).is_ok() {
                            coda.push((su << 16 | n(&l, p, 2)?, f));
                        }
                        p += 8 + k;
                    }
                }
            }
            tipo @ (2 | 9) => {
                let c = campi(if tipo == 2 { 32 } else { 56 })?;
                let (inizio, len, pezzo, dove, k) = if tipo == 2 { (n(&c, 16, 4)?, n(&c, 28, 4)?, n(&c, 20, 4)?, n(&c, 24, 4)?, 32) } else { (n(&c, 16, 8)?, n(&c, 24, 8)?, n(&c, 44, 4)?, n(&c, 48, 4)?, 56) };
                peso += len as u64;
                if peso > PIENO {
                    return None;
                }
                let quanti = if pezzo == 0xFFFF_FFFF { len.div_ceil(d.blocco) } else { len / d.blocco };
                let misure = d.indice(da, o, k + quanti * 4)?[k..].chunks(4).filter_map(|c| n(c, 0, 4)).collect();
                let mut f = Nodo { da: inizio, len, misure, pezzo, dove, sha256: [0; 32] };
                let b = d.file(&f)?;
                let (flags, elf) = ((b.starts_with(b"\x7fELF") || b.starts_with(b"#!")) as u32 * EXEC, elf(&b).filter(|e| !e.piccolo));
                v.push(if len > LONTANO {
                    f.sha256 = Sha256::digest(&b).into();
                    Voce { nome, b: Vec::new(), flags, elf, lontano: Some(f) }
                } else {
                    Voce { nome, b, flags, elf, lontano: None }
                });
            }
            3 | 10 => {
                let k = n(&campi(24)?, 20, 4).filter(|&k| k < 4096)?;
                v.push(Voce { nome, b: campi(24 + k)?[24..].to_vec(), flags: LINK, elf: None, lontano: None });
            }
            _ => {}
        }
    }
    Some(v)
}

pub fn apri(file: &str, b: Vec<u8>) -> Res<Progetto> {
    let rotto = "Il file è rovinato, o non è un AppImage.";
    if elf(&b).is_none_or(|e| e.piccolo) {
        return Err(if b.starts_with(b"\x7fELF") { "È per un altro tipo di computer: ne serve uno per x86_64." } else { rotto }.into());
    }
    // Il disco comincia dove finisce il programma.
    let fine = n(&b, 40, 8).zip(n(&b, 58, 2)).zip(n(&b, 60, 2)).and_then(|((a, k), q)| a.checked_add(k * q)).ok_or(rotto)?;
    let d = b.get(fine..).filter(|d| d.starts_with(b"hsqs")).ok_or(rotto)?;
    if !matches!(n(d, 20, 2), Some(1 | 4 | 6)) {
        return Err("È compresso in un modo che qui non si legge.".into());
    }
    let grande = "Il file è rovinato, o è troppo grande.";
    let mut disco = Disco::nuovo(b, fine).ok_or(grande)?;
    let v = leggi(&mut disco).ok_or(grande)?;
    if !v.iter().any(|f| f.nome == "AppRun") {
        return Err(rotto.into());
    }
    let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_string();
    let nome: String = pulito(file.rsplit_once('.').map_or(file, |f| f.0)).to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let nome = if nome.is_empty() { "app".into() } else { nome };
    let mut p = Progetto { versione: file.split(['-', '_']).find(|k| k.starts_with(|c: char| c.is_ascii_digit()) && k.contains('.')).unwrap_or("1").trim_end_matches(".AppImage").into(), ..Progetto::default() };
    // La scheda e l'icona vanno dove le cercano tutti.
    let scheda = |f: &&Voce| f.nome.ends_with(".desktop") && f.flags != LINK;
    if let Some(s) = v.iter().find(|f| !f.nome.contains('/') && scheda(f)).or_else(|| v.iter().find(scheda)) {
        let t = String::from_utf8_lossy(&s.b);
        let riga = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("").trim().to_string();
        (p.cosa, p.versione) = (riga("Comment="), Some(riga("X-AppImage-Version=")).filter(|v| v.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(p.versione));
        let t: String = t.lines().filter(|l| !l.starts_with("TryExec=")).map(|l| if l.starts_with("Exec=") { format!("Exec={nome}\n") } else { format!("{l}\n") }).collect();
        p.pezzi.push((format!("usr/share/applications/{nome}.desktop"), t.into_bytes(), 0));
        let icona = riga("Icon=");
        let disegni = v.iter().filter(|f| f.flags != LINK && f.lontano.is_none() && [".png", ".svg"].iter().any(|e| f.nome.strip_suffix(e).is_some_and(|n| base(n) == icona)));
        if let Some(f) = disegni.max_by_key(|f| (f.b.len(), f.nome.len())) {
            p.pezzi.push((format!("usr/share/pixmaps/{nome}.{}", &f.nome[f.nome.len() - 3..]), f.b.clone(), 0));
        }
    }
    // Chromium: la sua sandbox è già la nostra, e la finestra la disegna il processore.
    let chromium = v.iter().any(|f| base(&f.nome) == "chrome_100_percent.pak");
    let come = if chromium { "--no-sandbox --ozone-platform=wayland --disable-gpu " } else { "" };
    p.pezzi.push((format!("usr/bin/{nome}"), format!("#!/bin/sh\nexport APPDIR=/opt/{nome}\nexec /opt/{nome}/AppRun {come}\"$@\"\n").into_bytes(), EXEC));
    let sue: BTreeSet<String> = v.iter().map(|f| base(&f.nome)).collect();
    for (f, e) in v.iter().filter_map(|f| Some((f, f.elf.as_ref()?))) {
        let serve = e.serve.iter().filter(|l| !sue.contains(*l) || DI_CASA.contains(&&l[..])).cloned();
        // Quello che vuole un pezzo in più (un plugin) si prende se c'è.
        if e.programma && !f.nome.contains(".so") {
            troppo_nuovo(e)?;
            p.librerie.extend(serve);
        } else {
            p.anche.extend(serve.flat_map(|l| di_ubuntu(&l)));
        }
    }
    for f in v {
        let n = format!("opt/{nome}/{}", f.nome);
        match f.lontano {
            Some(d) => p.lontani.push((n, d, f.flags)),
            None => p.pezzi.push((n, f.b, f.flags)),
        }
    }
    p.disco = Some(disco);
    p.anche.sort();
    p.anche.dedup();
    p.nome = nome;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un disco fatto da `mksquashfs` (se c'è), nei tre modi: file grandi, piccoli, vuoti, collegamenti e cartelle.
    #[test]
    fn dischi() {
        let d = std::env::temp_dir().join(format!("sq-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("a/b/c")).unwrap();
        let grande: Vec<u8> = (0..700_000u32).flat_map(|i| (i / 7).to_le_bytes()).collect();
        for (f, b) in [("a/grande", &grande[..]), ("a/b/uno", b"uno"), ("a/b/c/zeri", &[0; 400_000]), ("a/vuoto", b""), ("a/script", b"#!/bin/sh\n")] {
            std::fs::write(d.join(f), b).unwrap();
        }
        (0..600).for_each(|i| std::fs::write(d.join(format!("a/b/c/{i}")), format!("file {i}")).unwrap());
        std::os::unix::fs::symlink("b/uno", d.join("a/link")).unwrap();
        for come in ["gzip", "xz", "zstd"] {
            let o = d.join(come);
            let Ok(r) = std::process::Command::new("mksquashfs").args([d.join("a").as_os_str(), o.as_os_str()]).args(["-comp", come, "-quiet", "-no-progress"]).status() else { return };
            assert!(r.success());
            let b = std::fs::read(&o).unwrap();
            let mut q = Disco::nuovo(b.clone(), 0).unwrap();
            let v: BTreeMap<String, (Vec<u8>, u32)> = leggi(&mut q).unwrap().into_iter().map(|f| {
                let lontano = f.lontano.map(|n| { let b = q.file(&n).unwrap(); assert!(b.len() > LONTANO && Sha256::digest(&b)[..] == n.sha256); b });
                (f.nome, (lontano.unwrap_or(f.b), f.flags))
            }).collect();
            assert_eq!(v.len(), 606);
            assert!(v["grande"].0 == grande && v["b/c/zeri"].0 == [0; 400_000] && v["vuoto"].0.is_empty());
            assert_eq!((&v["b/uno"], &v["link"], v["script"].1, &v["b/c/599"].0[..]), (&(b"uno".to_vec(), 0), &(b"b/uno".to_vec(), LINK), EXEC, &b"file 599"[..]));
            // Rovinato in qualunque punto non deve far cadere l'officina.
            for i in 0..300 {
                let mut c = b.clone();
                let k = if i % 2 == 0 { i * 7 % 96 } else { b.len() - 1 - i * 37 % 9000 };
                c[k] ^= 1 << (i % 8);
                let _ = Disco::nuovo(c, 0).and_then(|mut d| leggi(&mut d));
            }
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
