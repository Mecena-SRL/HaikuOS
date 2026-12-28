//! Un progetto GitHub, dal suo link: chi è, e il programma che l'autore pubblica già pronto per Linux a 64 bit.
use crate::app::{sgonfia, TAR_MAX};
use crate::appimage::{Disco, Nodo};
use crate::rete::Rete;
use crate::{passo, Res};
use crate::catalogo::{Catalogo, I386};
use crate::cantiere::{guarda, Come};
use haiku_pkg::{EXEC, LINK};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Dove sta GitHub: `HAIKU_GITHUB` ne mette uno finto, per le prove.
fn sito(vero: &str) -> String {
    std::env::var("HAIKU_GITHUB").unwrap_or(vero.into())
}

/// JSON, quanto ne serve.
#[derive(Debug, PartialEq)]
pub enum J {
    Nulla,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    pub fn leggi(t: &str) -> Option<J> {
        let mut c = t.as_bytes();
        let j = J::valore(&mut c, 0)?;
        c.trim_ascii_start().is_empty().then_some(j)
    }
    fn valore(c: &mut &[u8], giu: u32) -> Option<J> {
        *c = c.trim_ascii_start();
        let sep = |c: &mut &[u8], fine: u8| -> Option<bool> {
            *c = c.trim_ascii_start();
            let (&x, r) = c.split_first()?;
            *c = r;
            if x == fine { Some(false) } else { (x == b',').then_some(true) }
        };
        let vuoto = |c: &mut &[u8], fine: u8| {
            let t = c.trim_ascii_start();
            t.first() == Some(&fine) && { *c = &t[1..]; true }
        };
        match *c.first().filter(|_| giu < 64)? {
            b'{' => {
                *c = &c[1..];
                let mut v = Vec::new();
                while v.is_empty() && !vuoto(c, b'}') || !v.is_empty() && sep(c, b'}')? {
                    *c = c.trim_ascii_start();
                    let J::Str(k) = J::valore(c, giu + 1)? else { return None };
                    *c = c.trim_ascii_start().strip_prefix(b":")?;
                    v.push((k, J::valore(c, giu + 1)?));
                }
                Some(J::Obj(v))
            }
            b'[' => {
                *c = &c[1..];
                let mut v = Vec::new();
                while v.is_empty() && !vuoto(c, b']') || !v.is_empty() && sep(c, b']')? {
                    v.push(J::valore(c, giu + 1)?);
                }
                Some(J::Arr(v))
            }
            b'"' => {
                let (mut s, mut i) = (Vec::new(), 1);
                loop {
                    match *c.get(i)? {
                        b'"' => break,
                        b'\\' => {
                            let quattro = |i: usize| u32::from_str_radix(std::str::from_utf8(c.get(i..i + 4)?).ok()?, 16).ok();
                            match *c.get(i + 1)? {
                                b'u' => {
                                    let mut u = quattro(i + 2)?;
                                    i += 4;
                                    if (0xD800..0xDC00).contains(&u) && c.get(i + 2..i + 4) == Some(b"\\u") {
                                        u = 0x10000 + ((u - 0xD800) << 10) + quattro(i + 4)?.checked_sub(0xDC00)?;
                                        i += 6;
                                    }
                                    s.extend(char::from_u32(u).unwrap_or('\u{FFFD}').to_string().bytes());
                                }
                                x => s.push(match x { b'n' => b'\n', b't' => b'\t', b'r' => b'\r', b'b' => 8, b'f' => 12, x => x }),
                            }
                            i += 2;
                        }
                        x => {
                            s.push(x);
                            i += 1;
                        }
                    }
                }
                *c = &c[i + 1..];
                Some(J::Str(String::from_utf8(s).ok()?))
            }
            _ => {
                let n = c.iter().position(|b| b",]} \t\r\n".contains(b)).unwrap_or(c.len());
                let t = std::str::from_utf8(&c[..n]).ok()?;
                *c = &c[n..];
                Some(match t { "null" => J::Nulla, "true" => J::Bool(true), "false" => J::Bool(false), t => J::Num(t.parse().ok()?) })
            }
        }
    }
    pub fn di(&self, k: &str) -> &J {
        match self {
            J::Obj(v) => v.iter().find(|x| x.0 == k).map_or(&J::Nulla, |x| &x.1),
            _ => &J::Nulla,
        }
    }
    pub fn str(&self) -> &str {
        if let J::Str(s) = self { s } else { "" }
    }
    pub fn lista(&self) -> &[J] {
        if let J::Arr(v) = self { v } else { &[] }
    }
}

/// Chi, cosa, e la versione voluta, da un link: `https://github.com/chi/cosa/releases/tag/v1`.
pub fn link(t: &str) -> Option<(String, String, Option<String>)> {
    let t = t.trim().trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
    let t = t.strip_prefix("github.com/")?.split(['?', '#']).next()?;
    let v: Vec<&str> = t.split('/').filter(|p| !p.is_empty()).collect();
    let buono = |s: &str| s.len() <= 100 && s != "." && s != ".." && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c));
    let (o, r) = (*v.first()?, v.get(1)?.trim_end_matches(".git"));
    let tag = match v.get(2..) { Some(["releases", "tag", t, ..] | ["releases", "download", t, ..]) => Some(t.to_string()), _ => None };
    (buono(o) && buono(r) && !r.is_empty() && tag.as_deref().is_none_or(buono)).then(|| (o.into(), r.into(), tag))
}

/// Quanto va bene un file pubblicato, dal suo nome. `None`: non è per noi.
fn punti(nome: &str) -> Option<i32> {
    let n = nome.to_ascii_lowercase();
    let ha = |v: &[&str]| v.iter().any(|x| n.contains(x));
    let altro = ha(&["darwin", "macos", "apple", "windows", "win32", "win64", ".exe", ".msi", ".dmg", "freebsd", "openbsd", "netbsd", "android", "illumos", "solaris", "wasm"])
        || ha(&["arm", "aarch64", "i386", "i686", "386", "x86_32", "x32", "32bit", "riscv", "ppc", "powerpc", "s390", "mips", "sparc", "loong"])
        || ha(&[".sha", ".md5", ".sig", ".asc", ".pem", ".sbom", ".json", ".txt", ".rpm", ".apk", ".flatpak", ".snap", ".zsync", ".b3", ".minisig", ".crt", ".bz2", ".pkg.tar", ".vsix", "source", "-src", "debug", "dbgsym"]);
    let nostro = ha(&["x86_64", "x86-64", "amd64", "x64", "64bit", "linux64", "linux-64"]);
    if altro || !(ha(&["linux"]) || n.ends_with(".deb") || n.ends_with(".appimage")) || !nostro && ha(&["_all.deb"]) {
        return None;
    }
    let forma = if ha(&[".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.zst"]) { 30 } else if n.ends_with(".zip") { 25 } else if n.ends_with(".deb") { 10 } else if n.ends_with(".appimage") { 5 } else if n.ends_with(".gz") || n.ends_with(".xz") || n.ends_with(".zst") || !n.rsplit('/').next()?.split(['-', '_']).next_back()?.contains('.') { 20 } else { return None };
    Some(forma + if nostro { 40 } else { 0 } + if ha(&["musl", "static"]) { 10 } else { 0 } - if ha(&["-server", "nightly", "-lib", "-dev", "plugin"]) { 30 } else { 0 } - n.len() as i32 / 8)
}

/// Programma o libreria per Linux a 64 bit: cosa le serve (`DT_NEEDED`), se è un programma, il suo nome da libreria.
pub struct Elf {
    pub serve: Vec<String>,
    pub programma: bool,
    /// La glibc più nuova che chiede: 39 è la 2.39.
    glibc: u32,
    /// A 32 bit.
    pub piccolo: bool,
}

/// Quella di Ubuntu 24.04, che finisce nelle app.
const GLIBC: u32 = 39;

pub fn troppo_nuovo(e: &Elf) -> Res<()> {
    if e.glibc > GLIBC { Err(format!("È fatto per un Linux più nuovo (glibc 2.{}): le librerie di qui arrivano alla 2.{GLIBC}.", e.glibc)) } else { Ok(()) }
}

pub fn elf(b: &[u8]) -> Option<Elf> {
    let n = |o: usize, k: usize| b.get(o..o + k).map(|x| x.iter().rev().fold(0u64, |a, &c| a << 8 | c as u64) as usize);
    let piccolo = b.starts_with(b"\x7fELF\x01\x01") && n(18, 2)? == 3;
    if !piccolo && (!b.starts_with(b"\x7fELF\x02\x01") || n(18, 2)? != 62) {
        return None;
    }
    // Quanto è lungo un indirizzo, e dove stanno nella scheda di una parte: file, memoria, misura, permessi.
    let (w, scheda, [da, a, m, x]) = if piccolo { (4, 32, [4, 8, 16, 24]) } else { (8, 56, [8, 16, 32, 4]) };
    let (ph, quanti) = if piccolo { (n(28, 4)?, n(44, 2)?) } else { (n(32, 8)?, n(56, 2)?) };
    let parti: Vec<[usize; 5]> = (0..quanti).filter_map(|i| { let p = ph.checked_add(i * scheda)?; Some([n(p, 4)?, n(p + da, w)?, n(p + a, w)?, n(p + m, w)?, n(p + x, 4)?]) }).collect();
    let a_file = |v: usize| parti.iter().find(|p| p[0] == 1 && (p[2]..p[2].saturating_add(p[3])).contains(&v)).map(|p| v - p[2] + p[1]);
    let din: Vec<(usize, usize)> = parti.iter().filter(|p| p[0] == 2).flat_map(|p| (0..p[3] / (2 * w)).map_while(|i| Some((n(p[1] + i * 2 * w, w)?, n(p[1] + (i * 2 + 1) * w, w)?)))).take_while(|d| d.0 != 0).collect();
    let str_ = din.iter().find(|d| d.0 == 5).and_then(|d| a_file(d.1));
    let testo = |o: usize| { let r = b.get(str_? + o..)?; Some(String::from_utf8_lossy(&r[..r.iter().take(256).position(|&c| c == 0)?]).into_owned()) };
    let pie = din.iter().any(|d| d.0 == 0x6fff_fffb && d.1 & 0x0800_0000 != 0);
    let nomi = str_.zip(din.iter().find(|d| d.0 == 10)).and_then(|(o, d)| b.get(o..o.checked_add(d.1)?)).unwrap_or(&[]);
    let glibc = nomi.split(|&c| c == 0).filter_map(|s| std::str::from_utf8(s.strip_prefix(b"GLIBC_2.")?).ok()?.split('.').next()?.parse().ok()).max().unwrap_or(0);
    Some(Elf { glibc, piccolo, serve: din.iter().filter(|d| d.0 == 1).filter_map(|d| testo(d.1)).collect(), programma: n(16, 2)? == 2 || parti.iter().any(|p| p[0] == 3) || pie })
}

/// I programmi e le librerie fra `v`. Quelli a 32 bit contano solo dove non ce n'è a 64.
pub fn elfi(v: &[Pezzo]) -> Vec<Elf> {
    let mut e: Vec<Elf> = v.iter().filter_map(|f| elf(&f.1)).collect();
    let grande = e.iter().any(|e| !e.piccolo);
    e.retain(|e| !(grande && e.piccolo));
    e
}

/// I pacchetti Ubuntu che possono portare la libreria `so`: quelli scritti in `librerie.txt` (di oggi, del 2018 e del 2005), o il nome
/// che decide la Debian Policy (`libfoo.so.3` sta in `libfoo3`).
pub fn di_ubuntu(so: &str) -> Vec<String> {
    let mut v: Vec<String> = include_str!("librerie.txt").lines().find_map(|l| l.strip_prefix(so)?.strip_prefix(' ')).map_or(Vec::new(), |l| l.split(' ').map(String::from).collect());
    if let Some((n, ver)) = so.split_once(".so.") {
        let n = n.to_ascii_lowercase().replace('_', "-");
        // `libfoo2.so.1`: fra due cifre ci va un trattino.
        let (a, b) = (format!("{n}{ver}"), format!("{n}-{ver}"));
        v.extend(if n.ends_with(|c: char| c.is_ascii_digit()) { [b, a] } else { [a, b] });
        // `libgstreamer-1.0.so.0`: davanti alla versione il trattino a volte c'è, a volte no.
        v.extend(n.rsplit_once('-').filter(|(_, v)| v.starts_with(|c: char| c.is_ascii_digit())).map(|(n, v)| format!("{n}{v}-{ver}")));
    }
    // Quello che si aggiunge al nome quando cambia il compilatore o l'orologio.
    v.iter().flat_map(|x| ["t64", "", "v5", "c2", "c2a"].map(|c| format!("{x}{c}"))).collect()
}

/// Le librerie `serve` di un programma a 32 bit: i pacchetti che le portano, a cominciare da quelli di oggi; e dove una non c'è più ma
/// quella dopo va bene lo stesso, il suo nome e quello dell'altra.
pub fn a_32_bit(cat: &mut Catalogo, serve: &BTreeSet<String>) -> Res<(String, Vec<(String, String)>)> {
    // I primi sono nomi che dava solo Red Hat.
    const UGUALI: [(&str, &str); 6] = [("libcom_err.so.3", "libcom_err.so.2"), ("libcrypto.so.4", "libcrypto.so.0.9.7"), ("libssl.so.4", "libssl.so.0.9.7"), ("libexpat.so.0", "libexpat.so.1"), ("libSDL-1.1.so.0", "libSDL-1.2.so.0"), ("libstdc++-libc6.1-1.so.2", "libstdc++-libc6.2-2.so.3")];
    // Prima di glibc (1997): di quelle librerie Ubuntu teneva solo le prime, e quelle di dopo non vanno d'accordo.
    const LIBC5: [&str; 5] = ["libc.so.5", "libm.so.5", "libdl.so.1", "libgnumalloc.so.5", "ld-linux.so.1"];
    if let (true, Some(l)) = (serve.contains(LIBC5[0]), serve.iter().find(|l| !LIBC5.contains(&l.as_str()))) {
        return Err(format!("È un programma di prima del 1998 e vuole {l} di allora, che non si trova più."));
    }
    cat.a_ritroso(0, |cat| {
        let (mut v, mut nomi) = (Vec::new(), Vec::new());
        for l in serve {
            let so = UGUALI.iter().find(|u| u.0 == l).map_or(&l[..], |u| u.1);
            if so != l {
                nomi.push((l.clone(), so.to_string()));
            }
            let forse = if LIBC5.contains(&so) { vec!["libc5".into()] } else { [vec![l.clone()], di_ubuntu(so)].concat() };
            let chi = forse.into_iter().map(|n| n + I386).find(|n| cat.p.contains_key(n));
            v.push(chi.ok_or_else(|| format!("Le serve la libreria {l}, che non c'è più nemmeno fra quelle di una volta."))?);
        }
        let v = v.join(",");
        cat.dipendenze(&[], &v, &[]).map(|_| (v, nomi))
    })
}

/// `fd-v10.2.0-x86_64-unknown-linux-musl` è `fd`.
pub fn pulito(nome: &str) -> String {
    let n = nome.trim_end_matches(".gz").trim_end_matches(".xz").trim_end_matches(".zst");
    let di_troppo = |p: &str| {
        let p = p.to_ascii_lowercase();
        ["linux", "x86", "x64", "amd64", "x86_64", "musl", "gnu", "unknown", "static", "64bit", "linux64", "linux-amd64"].contains(&p.as_str()) || p.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit())
    };
    let mut fine = n.len();
    for (i, _) in n.match_indices(['-', '_', '.']) {
        if n[i + 1..].split(['-', '_', '.']).next().is_some_and(di_troppo) {
            fine = i;
            break;
        }
    }
    n[..fine].to_string()
}

/// Un file del progetto: dove va nell'app, cosa c'è dentro (o dove porta), `EXEC` o `LINK`.
pub type Pezzo = (String, Vec<u8>, u32);

/// Quello che si installerebbe.
#[derive(Default)]
pub struct Progetto {
    pub nome: String,
    pub versione: String,
    pub cosa: String,
    pub pezzi: Vec<Pezzo>,
    /// Comandi, e dove portano.
    pub comandi: Vec<(String, String)>,
    /// Librerie che nei suoi file non ci sono, o i pacchetti Ubuntu che le portano.
    pub librerie: BTreeSet<String>,
    /// O un `.deb` fatto da loro, che dice tutto da sé.
    pub deb: Option<Vec<u8>>,
    /// Script che il pacchetto vorrebbe eseguire dopo l'installazione, e altri pacchetti che chiede, se ci sono.
    pub dopo: String,
    pub anche: Vec<String>,
    /// I file grandi di un AppImage, e dove si leggono.
    pub lontani: Vec<(String, Nodo, u32)>,
    /// Si sa già se vive in una finestra o nel Terminale.
    pub finestre: Option<bool>,
    pub disco: Option<Disco>,
}

/// I file di un archivio (o il programma da solo), senza la cartella che li contiene tutti.
fn apri(nome: &str, b: Vec<u8>, cosa: &str) -> Res<Vec<Pezzo>> {
    let rotto = "Il file pubblicato è rovinato.";
    let n = nome.to_ascii_lowercase();
    let buono = |p: &str| haiku_pkg::safe_path(p.as_bytes()).is_ok();
    let exec = |b: &[u8]| (b.starts_with(b"\x7fELF") || b.starts_with(b"#!")) as u32 * EXEC;
    let mut v: Vec<Pezzo> = Vec::new();
    if n.ends_with(".zip") {
        v = zip(&b, |n| buono(n).then(|| n.into())).ok_or(rotto)?.into_iter().map(|(p, b)| { let x = exec(&b); (p, b, x) }).collect();
    } else {
        let forma = if n.ends_with("gz") { "gz" } else if n.ends_with(".bz2") { "bz2" } else if n.ends_with("xz") { "xz" } else if n.ends_with(".zst") { "zst" } else { "" };
        let b = if forma.is_empty() { b } else { sgonfia(&b, forma).ok_or(rotto)? };
        if n.contains(".tar") || n.ends_with(".tgz") || n.ends_with(".txz") {
            archivio(&b, |p, d, f| v.push((p.into(), d.to_vec(), if f == LINK { LINK } else { exec(d) }))).ok_or(rotto)?;
            v.retain(|f| buono(&f.0));
        } else {
            v.push((cosa.into(), b, EXEC));
        }
    }
    let su = v.first().and_then(|f| f.0.split_once('/')).map(|x| format!("{}/", x.0)).unwrap_or_default();
    if !su.is_empty() && !["bin/", "usr/", "lib/", "share/"].contains(&su.as_str()) && v.iter().all(|f| f.0.starts_with(&su)) {
        v.iter_mut().for_each(|f| f.0 = f.0[su.len()..].into());
    }
    Ok(v)
}

/// Scorre un tar com'è fatto oggi (POSIX coi nomi lunghi, GNU): `f` riceve percorso, contenuto (o dove porta), `LINK`.
/// Un secondo nome dello stesso file arriva come collegamento.
pub fn archivio(b: &[u8], mut f: impl FnMut(&str, &[u8], u32)) -> Option<()> {
    let s = |b: &[u8]| String::from_utf8_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]).into_owned();
    let (mut at, mut nome, mut porta) = (0, None, None);
    while let Some(h) = b.get(at..at + 512).filter(|h| h[0] != 0 || h[156] != 0) {
        let len = usize::from_str_radix(s(&h[124..136]).trim(), 8).ok()?;
        let d = b.get(at + 512..(at + 512).checked_add(len)?)?;
        at += 512 + len.next_multiple_of(512);
        match h[156] {
            b'L' => nome = Some(s(d)),
            b'K' => porta = Some(s(d)),
            b'x' => {
                // Righe `lunghezza chiave=valore`.
                let mut r = d;
                while let Some(k) = r.iter().position(|&c| c == b' ') {
                    let n: usize = std::str::from_utf8(&r[..k]).ok()?.parse().ok()?;
                    let v = String::from_utf8_lossy(r.get(k + 1..n.checked_sub(1)?)?).into_owned();
                    match v.split_once('=') {
                        Some(("path", v)) => nome = Some(v.into()),
                        Some(("linkpath", v)) => porta = Some(v.into()),
                        _ => {}
                    }
                    r = &r[n..];
                }
            }
            b'g' => {}
            tipo => {
                let pre = if h[257..262] == *b"ustar" && h[262] == 0 { s(&h[345..500]) } else { String::new() };
                let n = nome.take().unwrap_or_else(|| if pre.is_empty() { s(&h[..100]) } else { format!("{pre}/{}", s(&h[..100])) });
                let l = porta.take().unwrap_or_else(|| s(&h[157..257]));
                let n = n.trim_start_matches("./");
                match tipo {
                    b'0' | 0 | b'7' if !n.is_empty() && !n.ends_with('/') => f(n, d, 0),
                    b'2' => f(n, l.as_bytes(), LINK),
                    // Dalla cartella del nuovo si torna in cima, poi giù fino al file.
                    b'1' => f(n, format!("{}{}", "../".repeat(n.matches('/').count()), l.trim_start_matches("./")).as_bytes(), LINK),
                    _ => {}
                }
            }
        }
    }
    Some(())
}

/// Un file dentro uno ZIP: dove comincia, quanto è lungo chiuso e aperto.
pub struct Chiuso {
    pub nome: String,
    da: usize,
    pieno: usize,
    pub size: usize,
    come: usize,
    pub link: bool,
}

impl Chiuso {
    /// Quello che c'è dentro; `b` è lo ZIP.
    pub fn apri(&self, b: &[u8]) -> Option<Vec<u8>> {
        let d = b.get(self.da..self.da + self.pieno)?;
        match self.come {
            0 => Some(d.to_vec()),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(d, self.size).ok(),
            _ => None,
        }
    }
}

/// L'elenco dei file di uno ZIP, dall'indice in fondo, senza le cartelle.
pub fn indice(b: &[u8]) -> Option<Vec<Chiuso>> {
    let n = |o: usize, k: usize| b.get(o..o + k).map(|x| x.iter().rev().fold(0usize, |a, &c| a << 8 | c as usize));
    let fine = (0..=b.len().checked_sub(22)?).rev().take(65558).find(|&i| b[i..].starts_with(b"PK\x05\x06"))?;
    let (quanti, mut p) = (n(fine + 10, 2)?, n(fine + 16, 4)?);
    let mut v = Vec::new();
    for _ in 0..quanti {
        if !b.get(p..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (come, pieno, size, nl, modo, l) = (n(p + 10, 2)?, n(p + 20, 4)?, n(p + 24, 4)?, n(p + 28, 2)?, n(p + 38, 4)?, n(p + 42, 4)?);
        let nome = String::from_utf8_lossy(b.get(p + 46..p + 46 + nl)?).into_owned();
        p += 46 + nl + n(p + 30, 2)? + n(p + 32, 2)?;
        if !nome.ends_with(['/', '\\']) {
            v.push(Chiuso { nome, da: l + 30 + n(l + 26, 2)? + n(l + 28, 2)?, pieno, size, come, link: modo >> 28 == 0o12 });
        }
    }
    Some(v)
}

/// I file di uno ZIP. `dove` dice dove mettere ognuno, o che non serve.
pub fn zip(b: &[u8], dove: impl Fn(&str) -> Option<String>) -> Option<Vec<(String, Vec<u8>)>> {
    let mut tot = 0u64;
    indice(b)?.into_iter().filter_map(|f| Some((dove(&f.nome)?, f))).map(|(n, f)| {
        tot += f.size as u64;
        if tot > TAR_MAX { None } else { Some((n, f.apri(b)?)) }
    }).collect()
}

pub enum Trovato {
    Pronto(Progetto),
    /// Va compilato: progetto, sorgenti, come.
    Sorgenti(Progetto, Vec<Pezzo>, Come),
}

/// Guarda il progetto e prende il programma pronto o, se non c'è, i sorgenti.
pub fn prendi(rete: &mut Rete, (chi, cosa, tag): (String, String, Option<String>)) -> Res<Trovato> {
    passo(1, "Guardo il progetto");
    let api = format!("{}/repos/{chi}/{cosa}", sito("https://api.github.com"));
    let dice = |n: u16| match n {
        403 | 429 => "GitHub chiede di aspettare: troppe richieste da questa rete. Riprova fra un'ora.".to_string(),
        n => format!("GitHub ha risposto {n}."),
    };
    let mut json = |p: String| match rete.prendi(&format!("{api}{p}"), None, |_| {}) {
        Ok(b) => J::leggi(&String::from_utf8_lossy(&b)).map(Some).ok_or("GitHub ha risposto in modo strano.".to_string()),
        Err(Ok(404)) => Ok(None),
        Err(e) => Err(e.map_or_else(|t| t, dice)),
    };
    let io = json(String::new())?.ok_or("Questo progetto non c'è, o è privato.")?;
    let rel = json(match &tag { Some(t) => format!("/releases/tags/{t}"), None => "/releases/latest".into() })?.unwrap_or(J::Nulla);
    let versione = Some(rel.di("tag_name").str()).filter(|t| !t.is_empty()).map(String::from).or(tag);
    let mut p = Progetto { nome: cosa.to_ascii_lowercase(), cosa: io.di("description").str().replace(['\n', '\t', '\r'], " "), ..Progetto::default() };
    p.versione = versione.as_deref().unwrap_or("").trim_start_matches(|c: char| !c.is_ascii_digit()).into();
    let mut scarica = |url: &str, len: u64, f: &str| {
        let (mut fatti, testo) = (0u64, format!("Scarico {f}"));
        rete.prendi(url, (len > 0).then_some(len), |n| {
            fatti = fatti.wrapping_add(n);
            passo(3 + (fatti * 6 / len.max(20 << 20)).min(6), &testo);
        }).map_err(|e| e.map_or_else(|t| t, dice))
    };
    let Some((_, file)) = rel.di("assets").lista().iter().filter_map(|a| Some((punti(a.di("name").str())?, a))).max_by_key(|x| x.0) else {
        let ramo = versione.unwrap_or_else(|| io.di("default_branch").str().into());
        if p.versione.is_empty() {
            // Senza versioni, vale il giorno dell'ultima modifica.
            p.versione = io.di("pushed_at").str().split('T').next().unwrap_or("").replace('-', ".");
        }
        let v = apri("s.tar.gz", scarica(&format!("{api}/tarball/{ramo}"), 0, "i sorgenti")?, &cosa)?;
        let l = io.di("language").str();
        let come = guarda(&v).ok_or_else(|| format!("L'autore non pubblica un programma già pronto per Linux, e i sorgenti{} non so compilarli.", if l.is_empty() { String::new() } else { format!(" (in {l})") }))?;
        return Ok(Trovato::Sorgenti(p, v, come));
    };
    let f = file.di("name").str();
    let b = scarica(file.di("browser_download_url").str(), if let J::Num(n) = file.di("size") { *n as u64 } else { 0 }, f)?;
    // L'impronta che GitHub ha preso quando l'autore ha caricato il file, se c'è.
    if let Some(sha) = file.di("digest").str().strip_prefix("sha256:") {
        if Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect::<String>() != sha {
            return Err("Il file scaricato non è quello pubblicato: riprova più tardi.".into());
        }
    }
    if f.to_ascii_lowercase().ends_with(".deb") {
        p.deb = Some(b);
        return Ok(Trovato::Pronto(p));
    }
    if f.to_ascii_lowercase().ends_with(".appimage") {
        let a = crate::appimage::apri(f, b)?;
        return Ok(Trovato::Pronto(Progetto { nome: a.nome, versione: if p.versione.is_empty() { a.versione } else { p.versione }, cosa: if p.cosa.is_empty() { a.cosa } else { p.cosa }, ..a }));
    }
    sistema(p, apri(f, b, &cosa)?).map(Trovato::Pronto)
}

/// Un file della persona: un archivio con un programma già pronto, o il programma da solo.
pub fn da_file(f: &str, b: Vec<u8>) -> Res<Trovato> {
    let stelo = f.trim_end_matches(".tgz").split(".tar").next().unwrap_or(f);
    let nome: String = pulito(stelo).to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let nome = nome.trim_matches('-');
    let p = Progetto { nome: if nome.is_empty() { "programma".into() } else { nome.into() }, versione: stelo.split(['-', '_']).find(|p| p.starts_with(|c: char| c.is_ascii_digit())).unwrap_or("1.0").into(), ..Default::default() };
    let v = apri(f, b, &p.nome)?;
    if v.iter().all(|f| elf(&f.1).is_none()) {
        return Err("Qui dentro non c'è un programma per Linux: aprilo con Archivi.".into());
    }
    sistema(p, v).map(Trovato::Pronto)
}

/// Mette i file sotto `opt/nome` e ne ricava comandi e librerie.
fn sistema(mut p: Progetto, v: Vec<Pezzo>) -> Res<Progetto> {
    let nome = p.nome.clone();
    let mut visti: Vec<Option<Elf>> = v.iter().map(|f| elf(&f.1)).collect();
    if visti.iter().flatten().any(|e| !e.piccolo) {
        visti.iter_mut().filter(|e| e.as_ref().is_some_and(|e| e.piccolo)).for_each(|e| *e = None);
    }
    if v.iter().any(|f| f.1.starts_with(b"\x7fELF")) && visti.iter().all(Option::is_none) {
        return Err("Il programma pubblicato è per un altro tipo di computer.".into());
    }
    visti.iter().flatten().try_for_each(troppo_nuovo)?;
    let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_string();
    // Un collegamento nella stessa cartella: di solito è un secondo nome del programma.
    let bersaglio = |i: usize| { let to = format!("{}{}", v[i].0.rsplit_once('/').map_or(String::new(), |x| format!("{}/", x.0)), String::from_utf8_lossy(&v[i].1)); v.iter().position(|f| f.0 == to) };
    let programma = |i: usize| visti[i].as_ref().map_or(v[i].2 == EXEC && v[i].1.starts_with(b"#!") || v[i].2 == LINK && bersaglio(i).is_some_and(|k| visti[k].as_ref().is_some_and(|e| e.programma)), |e| e.programma) && !v[i].0.contains(".so");
    let mut k: Vec<usize> = (0..v.len()).filter(|&i| programma(i) && ["", "bin", "usr/bin"].contains(&v[i].0.rsplit_once('/').map_or("", |x| x.0))).collect();
    if k.iter().all(|&i| visti[i].is_none()) {
        // Più in fondo, ma allora solo i programmi veri.
        k.extend((0..v.len()).filter(|&i| visti[i].is_some() && programma(i)));
    }
    p.comandi = k.iter().map(|&i| (pulito(&base(&v[i].0)), format!("opt/{nome}/{}", v[i].0))).filter(|c| !c.0.is_empty() && !["install", "uninstall", "configure", "setup"].contains(&c.0.trim_end_matches(".sh"))).collect();
    if p.comandi.is_empty() {
        return Err("In quello che l'autore pubblica non c'è un programma da avviare.".into());
    }
    let sue: BTreeSet<String> = v.iter().map(|f| base(&f.0)).collect();
    p.librerie = visti.iter().flatten().flat_map(|e| e.serve.iter().cloned()).filter(|l| !sue.contains(l)).collect();
    p.pezzi = v.into_iter().map(|f| (format!("opt/{nome}/{}", f.0), f.1, f.2)).collect();
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_e_link() {
        let j = J::leggi(r#" {"a": [1, -2.5e1, {"b":"x\n\"\u00e8\ud83d\ude00"}, []], "c": null, "d":true, "e": {} } "#).unwrap();
        assert_eq!(j.di("a").lista()[2].di("b").str(), "x\n\"è😀");
        assert_eq!((j.di("a").lista()[1] == J::Num(-25.0), j.di("d"), j.di("e"), j.di("z")), (true, &J::Bool(true), &J::Obj(vec![]), &J::Nulla));
        for t in ["", "{", "[1", "{\"a\"}", "\"\\u12", "[1 2]", "nulla", &"[".repeat(100_000)] {
            assert_eq!(J::leggi(t), None, "{t:.20}");
        }
        let l = |t: &str| link(t).map(|x| format!("{} {} {:?}", x.0, x.1, x.2));
        assert_eq!(l("https://github.com/sharkdp/fd").unwrap(), "sharkdp fd None");
        assert_eq!(l(" github.com/a/b.c.git?x=1#y ").unwrap(), "a b.c None");
        assert_eq!(l("https://www.github.com/a/b/releases/tag/v1.2").unwrap(), "a b Some(\"v1.2\")");
        for t in ["htop", "https://gitlab.com/a/b", "github.com/a", "github.com/a/../..", "github.com/a/b%20c", "github.com//"] {
            assert_eq!(l(t), None, "{t}");
        }
    }

    #[test]
    fn sceglie_il_file_giusto() {
        let meglio = |v: &[&str]| v.iter().filter_map(|n| Some((punti(n)?, n.to_string()))).max_by_key(|x| x.0).map(|x| x.1);
        assert_eq!(meglio(&["fd-v10-aarch64-unknown-linux-gnu.tar.gz", "fd-v10-x86_64-apple-darwin.tar.gz", "fd-v10-x86_64-unknown-linux-gnu.tar.gz", "fd-v10-x86_64-unknown-linux-musl.tar.gz", "fd-musl_10_amd64.deb", "fd-v10-x86_64-pc-windows-msvc.zip"]).unwrap(), "fd-v10-x86_64-unknown-linux-musl.tar.gz");
        assert_eq!(meglio(&["yq_linux_amd64", "yq_linux_amd64.tar.gz", "yq_linux_arm64", "checksums", "yq_windows_amd64.exe"]).unwrap(), "yq_linux_amd64.tar.gz");
        assert_eq!(meglio(&["jq-linux-amd64", "jq-linux-arm64", "jq-linux64", "jq-macos-amd64", "sha256sum.txt"]).unwrap(), "jq-linux64");
        assert_eq!(meglio(&["lazygit_0.44_Linux_x86_64.tar.gz", "lazygit_0.44_Linux_32-bit.tar.gz", "lazygit_0.44_Linux_armv6.tar.gz"]).unwrap(), "lazygit_0.44_Linux_x86_64.tar.gz");
        assert_eq!(meglio(&["app-1.0-aarch64.AppImage", "app-1.0.x86_64.rpm", "app-1.0-src.tar.gz", "app.tar.gz"]), None);
        assert_eq!(meglio(&["app-1.0-aarch64.AppImage", "app-1.0-x86_64.AppImage", "app-1.0-src.tar.gz"]).unwrap(), "app-1.0-x86_64.AppImage");
        assert_eq!(meglio(&["app_1.0_amd64.deb", "app-1.0-x86_64.AppImage"]).unwrap(), "app_1.0_amd64.deb");
        for (a, b) in [("fd-v10.2.0-x86_64-unknown-linux-musl", "fd"), ("jq-linux64", "jq"), ("yq_linux_amd64", "yq"), ("cloudflared-linux-amd64", "cloudflared"), ("git-lfs", "git-lfs"), ("k9s", "k9s"), ("tool.sh", "tool.sh")] {
            assert_eq!(pulito(a), b);
        }
        for (so, p) in [("libncursesw.so.6", "libncursesw6"), ("libgit2.so.1.7", "libgit2-1.7"), ("libssl.so.3", "libssl3t64"), ("libgstreamer-1.0.so.0", "libgstreamer1.0-0"), ("libc.so.6", "libc6"), ("libm.so.6", "libc6"), ("libgcc_s.so.1", "libgcc-s1"), ("libapr-1.so.0", "libapr1t64"), ("libnss3.so", "libnss3"), ("libXm.so.2", "lesstif2")] {
            assert!(di_ubuntu(so).iter().any(|x| x == p), "{so}");
        }
        assert_eq!(di_ubuntu("libm.so"), [""; 0]);
    }

    #[test]
    fn programmi_e_archivi() {
        let io = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let e = elf(&io).unwrap();
        assert!(e.programma && e.serve.iter().any(|s| s == "libc.so.6"), "{:?}", e.serve);
        for k in 0..2000 {
            elf(&io[..k]);
        }
        let mut rotto = io[..4096].to_vec();
        for k in 32..1000 {
            rotto[k] = rotto[k].wrapping_mul(31).wrapping_add(7);
        }
        elf(&rotto);
        // Uno ZIP con un file compresso e uno no.
        let mut z = Vec::new();
        let mut ind = Vec::new();
        for (n, d) in [("cosa-1.0/bin/cosa", &io[..]), ("cosa-1.0/LEGGIMI", b"ciao")] {
            let (come, c) = if d.len() > 100 { (8u16, miniz_oxide::deflate::compress_to_vec(d, 1)) } else { (0, d.to_vec()) };
            let testa = |firma: &[u8], ver: &[u8]| [firma, ver, &[0, 0], &come.to_le_bytes(), &[0; 8], &(c.len() as u32).to_le_bytes(), &(d.len() as u32).to_le_bytes(), &(n.len() as u16).to_le_bytes(), &[0, 0]].concat();
            ind.extend([&testa(b"PK\x01\x02", &[20, 0, 20, 0])[..], &[0; 10], &(z.len() as u32).to_le_bytes(), n.as_bytes()].concat());
            z.extend([&testa(b"PK\x03\x04", &[20, 0])[..], n.as_bytes(), &c].concat());
        }
        let da = z.len() as u32;
        z.extend(&ind);
        z.extend([&b"PK\x05\x06\0\0\0\0"[..], &2u16.to_le_bytes(), &2u16.to_le_bytes(), &(ind.len() as u32).to_le_bytes(), &da.to_le_bytes(), &[0, 0]].concat());
        let v = apri("cosa-1.0-x86_64-linux.zip", z.clone(), "cosa").unwrap();
        assert_eq!(v.iter().map(|f| (f.0.as_str(), f.1.len(), f.2)).collect::<Vec<_>>(), [("bin/cosa", io.len(), EXEC), ("LEGGIMI", 4, 0)]);
        let p = |v| sistema(Progetto { nome: "cosa".into(), ..Progetto::default() }, v);
        let q = p(v).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(q.comandi, [("cosa".to_string(), "opt/cosa/bin/cosa".to_string())]);
        assert!(q.librerie.contains("libc.so.6"));
        assert!(p(vec![("LEGGIMI".into(), b"x".to_vec(), 0)]).is_err());
        for k in 0..z.len().min(3000) {
            zip(&z[k..], |n| Some(n.into()));
            zip(&z[..z.len() - k], |n| Some(n.into()));
        }
    }

    #[test]
    fn programmi_di_una_volta() {
        let (piccolo, grande) = (include_bytes!("../../bin/hgtk-i386.so"), include_bytes!("../../bin/hgtk-x86_64.so"));
        let f = |b: &[u8]| ("a".to_string(), b.to_vec(), 0);
        // Dove ci sono tutti e due, valgono solo quelli a 64 bit.
        assert_eq!([vec![f(piccolo)], vec![f(piccolo), f(grande)]].map(|v| elfi(&v).iter().map(|e| e.piccolo).collect::<Vec<_>>()), [vec![true], vec![false]]);
        for k in 0..piccolo.len().min(3000) {
            elf(&piccolo[..k]);
        }
        let v = ["libc.so.5", "libX11.so.6"].map(String::from).into();
        assert!(a_32_bit(&mut Catalogo::default(), &v).unwrap_err().contains("libX11.so.6"));
    }
}
