//! Un progetto GitHub, dal suo link: chi è, e il programma che l'autore pubblica già pronto per Linux a 64 bit.
use crate::app::{sgonfia, TAR_MAX};
use crate::rete::Rete;
use crate::{no, passo, Res};
use haiku_debpkg::{tar_walk, Entry};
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
        || ha(&[".sha", ".md5", ".sig", ".asc", ".pem", ".sbom", ".json", ".txt", ".rpm", ".apk", ".appimage", ".flatpak", ".snap", ".zsync", ".b3", ".minisig", ".crt", ".bz2", ".pkg.tar", ".vsix", "source", "-src", "debug", "dbgsym"]);
    let nostro = ha(&["x86_64", "x86-64", "amd64", "x64", "64bit", "linux64", "linux-64"]);
    if altro || !(ha(&["linux"]) || n.ends_with(".deb")) || !nostro && ha(&["_all.deb"]) {
        return None;
    }
    let forma = if ha(&[".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.zst"]) { 30 } else if n.ends_with(".zip") { 25 } else if n.ends_with(".deb") { 10 } else if n.ends_with(".gz") || n.ends_with(".xz") || n.ends_with(".zst") || !n.rsplit('/').next()?.split(['-', '_']).next_back()?.contains('.') { 20 } else { return None };
    Some(forma + if nostro { 40 } else { 0 } + if ha(&["musl", "static"]) { 10 } else { 0 } - if ha(&["-server", "nightly", "-lib", "-dev", "plugin"]) { 30 } else { 0 } - n.len() as i32 / 8)
}

/// Programma o libreria per Linux a 64 bit: cosa le serve (`DT_NEEDED`), se è un programma, il suo nome da libreria.
pub struct Elf {
    pub serve: Vec<String>,
    pub programma: bool,
}

pub fn elf(b: &[u8]) -> Option<Elf> {
    let n = |o: usize, k: usize| b.get(o..o + k).map(|x| x.iter().rev().fold(0u64, |a, &c| a << 8 | c as u64) as usize);
    if !b.starts_with(b"\x7fELF\x02\x01") || n(18, 2)? != 62 {
        return None;
    }
    let (ph, quanti) = (n(32, 8)?, n(56, 2)?);
    let parti: Vec<[usize; 5]> = (0..quanti).filter_map(|i| { let p = ph.checked_add(i * 56)?; Some([n(p, 4)?, n(p + 8, 8)?, n(p + 16, 8)?, n(p + 32, 8)?, n(p + 4, 4)?]) }).collect();
    let a_file = |v: usize| parti.iter().find(|p| p[0] == 1 && (p[2]..p[2].saturating_add(p[3])).contains(&v)).map(|p| v - p[2] + p[1]);
    let din: Vec<(usize, usize)> = parti.iter().filter(|p| p[0] == 2).flat_map(|p| (0..p[3] / 16).map_while(|i| Some((n(p[1] + i * 16, 8)?, n(p[1] + i * 16 + 8, 8)?)))).take_while(|d| d.0 != 0).collect();
    let str_ = din.iter().find(|d| d.0 == 5).and_then(|d| a_file(d.1));
    let testo = |o: usize| { let r = b.get(str_? + o..)?; Some(String::from_utf8_lossy(&r[..r.iter().take(256).position(|&c| c == 0)?]).into_owned()) };
    let pie = din.iter().any(|d| d.0 == 0x6fff_fffb && d.1 & 0x0800_0000 != 0);
    Some(Elf { serve: din.iter().filter(|d| d.0 == 1).filter_map(|d| testo(d.1)).collect(), programma: n(16, 2)? == 2 || parti.iter().any(|p| p[0] == 3) || pie })
}

/// Il pacchetto Ubuntu che porta la libreria `so`: il nome lo decide la Debian Policy (`libfoo.so.3` sta in `libfoo3`).
pub fn di_ubuntu(so: &str) -> Vec<String> {
    let v = |x: &[&str]| x.iter().map(|x| x.to_string()).collect();
    match so.split(".so").next().unwrap_or("") {
        "libc" | "libm" | "libdl" | "libpthread" | "librt" | "libutil" | "libresolv" | "libanl" | "libnsl" | "ld-linux-x86-64" => return v(&["libc6"]),
        "libgcc_s" => return v(&["libgcc-s1"]),
        "libz" => return v(&["zlib1g"]),
        "libcrypto" => return v(&["libssl3t64"]),
        "libcrypt" => return v(&["libcrypt1"]),
        "libbz2" => return v(&["libbz2-1.0"]),
        "libpcre2-8" => return v(&["libpcre2-8-0"]),
        "libcurl" => return v(&["libcurl4t64"]),
        "libasound" => return v(&["libasound2t64"]),
        _ => {}
    }
    let Some((n, ver)) = so.split_once(".so.") else { return Vec::new() };
    let n = n.to_ascii_lowercase().replace('_', "-");
    // `libfoo2.so.1`: fra due cifre ci va un trattino.
    let (a, b) = (format!("{n}{ver}"), format!("{n}-{ver}"));
    let (a, b) = if n.ends_with(|c: char| c.is_ascii_digit()) { (b, a) } else { (a, b) };
    [a, b].iter().flat_map(|x| [format!("{x}t64"), x.clone()]).collect()
}

/// `fd-v10.2.0-x86_64-unknown-linux-musl` è `fd`.
fn pulito(nome: &str) -> String {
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

/// Un file del progetto: dove va nell'app, com'è fatto.
pub type Pezzo = (String, Vec<u8>, bool);

/// Quello che si installerebbe.
pub struct Progetto {
    pub nome: String,
    pub versione: String,
    pub cosa: String,
    pub pezzi: Vec<Pezzo>,
    /// Comandi, e dove portano.
    pub comandi: Vec<(String, String)>,
    /// Librerie che nei suoi file non ci sono.
    pub librerie: BTreeSet<String>,
    /// O un `.deb` fatto da loro, che dice tutto da sé.
    pub deb: Option<Vec<u8>>,
}

/// I file di un archivio (o il programma da solo), senza la cartella che li contiene tutti.
fn apri(nome: &str, b: Vec<u8>, cosa: &str) -> Res<Vec<Pezzo>> {
    let rotto = "Il file pubblicato è rovinato.";
    let n = nome.to_ascii_lowercase();
    let buono = |p: &str| haiku_pkg::safe_path(p.as_bytes()).is_ok();
    let exec = |b: &[u8]| b.starts_with(b"\x7fELF") || b.starts_with(b"#!");
    let mut v: Vec<Pezzo> = Vec::new();
    if n.ends_with(".zip") {
        v = zip(&b).ok_or(rotto)?.into_iter().filter(|f| buono(&f.0)).map(|(p, b)| { let x = exec(&b); (p, b, x) }).collect();
    } else {
        let forma = if n.ends_with("gz") { "gz" } else if n.ends_with("xz") { "xz" } else if n.ends_with(".zst") { "zst" } else { "" };
        let b = if forma.is_empty() { b } else { sgonfia(&b, forma).ok_or(rotto)? };
        if n.contains(".tar") || n.ends_with(".tgz") || n.ends_with(".txz") {
            let mut link = Vec::new();
            tar_walk(&b, |e| match e {
                Entry::File(p, d) => if let Ok(p) = std::str::from_utf8(p) { v.push((p.into(), d.to_vec(), exec(d))) },
                Entry::Link(p, to) | Entry::Hard(p, to) => link.push((p.to_vec(), to.to_vec())),
                _ => {}
            }).map_err(no(rotto))?;
            // Un collegamento nella stessa cartella diventa una copia: di solito è un secondo nome del programma.
            for (p, to) in link {
                let (Ok(p), Ok(to)) = (String::from_utf8(p), String::from_utf8(to)) else { continue };
                let vero = if to.contains('/') { to } else { p.rsplit_once('/').map_or(to.clone(), |(d, _)| format!("{d}/{to}")) };
                if let Some(f) = v.iter().find(|f| f.0 == vero).cloned() {
                    v.push((p, f.1, f.2));
                }
            }
            v.retain(|f| buono(&f.0));
        } else {
            v.push((cosa.into(), b, true));
        }
    }
    let su = v.first().and_then(|f| f.0.split_once('/')).map(|x| format!("{}/", x.0)).unwrap_or_default();
    if !su.is_empty() && !["bin/", "usr/", "lib/", "share/"].contains(&su.as_str()) && v.iter().all(|f| f.0.starts_with(&su)) {
        v.iter_mut().for_each(|f| f.0 = f.0[su.len()..].into());
    }
    Ok(v)
}

/// I file di uno ZIP: si parte dall'indice in fondo.
fn zip(b: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let n = |o: usize, k: usize| b.get(o..o + k).map(|x| x.iter().rev().fold(0usize, |a, &c| a << 8 | c as usize));
    let fine = (0..=b.len().checked_sub(22)?).rev().take(65558).find(|&i| b[i..].starts_with(b"PK\x05\x06"))?;
    let (quanti, mut p) = (n(fine + 10, 2)?, n(fine + 16, 4)?);
    let (mut v, mut tot) = (Vec::new(), 0u64);
    for _ in 0..quanti {
        if !b.get(p..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (come, pieno, vuoto, nl, l) = (n(p + 10, 2)?, n(p + 20, 4)?, n(p + 24, 4)?, n(p + 28, 2)?, n(p + 42, 4)?);
        let nome = String::from_utf8_lossy(b.get(p + 46..p + 46 + nl)?).into_owned();
        p += 46 + nl + n(p + 30, 2)? + n(p + 32, 2)?;
        tot += vuoto as u64;
        if nome.ends_with('/') || tot > TAR_MAX {
            continue;
        }
        let da = l + 30 + n(l + 26, 2)? + n(l + 28, 2)?;
        let d = b.get(da..da + pieno)?;
        v.push((nome, match come {
            0 => d.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(d, vuoto).ok()?,
            _ => return None,
        }));
    }
    Some(v)
}

/// Guarda il progetto e prende il programma pronto.
pub fn prendi(rete: &mut Rete, (chi, cosa, tag): (String, String, Option<String>)) -> Res<Progetto> {
    passo(1, "Guardo il progetto");
    let api = sito("https://api.github.com");
    let mut json = |p: String| match rete.prendi(&format!("{api}/repos/{chi}/{cosa}{p}"), None, |_| {}) {
        Ok(b) => J::leggi(&String::from_utf8_lossy(&b)).map(Some).ok_or("GitHub ha risposto in modo strano.".to_string()),
        Err(Ok(404)) => Ok(None),
        Err(Ok(403 | 429)) => Err("GitHub chiede di aspettare: troppe richieste da questa rete. Riprova fra un'ora.".into()),
        Err(Ok(n)) => Err(format!("GitHub ha risposto {n}.")),
        Err(Err(e)) => Err(e),
    };
    let io = json(String::new())?.ok_or("Questo progetto non c'è, o è privato.")?;
    let rel = json(match &tag { Some(t) => format!("/releases/tags/{t}"), None => "/releases/latest".into() })?;
    let nessuno = || {
        let l = io.di("language").str();
        let di = if l.is_empty() { String::new() } else { format!(" (è scritto in {l})") };
        format!("L'autore non pubblica un programma già pronto per Linux{di}: per ora questi non si possono installare.")
    };
    let rel = rel.ok_or_else(nessuno)?;
    let file = rel.di("assets").lista().iter().filter_map(|a| Some((punti(a.di("name").str())?, a))).max_by_key(|x| x.0).ok_or_else(nessuno)?.1;
    let (f, url) = (file.di("name").str(), file.di("browser_download_url").str());
    let len = if let J::Num(n) = file.di("size") { *n as u64 } else { 0 };
    let (mut fatti, testo) = (0u64, format!("Scarico {f}"));
    let b = rete.prendi(url, (len > 0).then_some(len), |n| {
        fatti = fatti.wrapping_add(n);
        passo(3 + fatti * 9 / len.max(1), &testo);
    }).map_err(|e| e.map_or_else(|t| t, |n| format!("GitHub ha risposto {n}.")))?;
    // L'impronta che GitHub ha preso quando l'autore ha caricato il file, se c'è.
    if let Some(sha) = file.di("digest").str().strip_prefix("sha256:") {
        if Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect::<String>() != sha {
            return Err("Il file scaricato non è quello pubblicato: riprova più tardi.".into());
        }
    }
    let nome = cosa.to_ascii_lowercase();
    let mut p = Progetto { nome: nome.clone(), versione: rel.di("tag_name").str().trim_start_matches(|c: char| !c.is_ascii_digit()).into(), cosa: io.di("description").str().replace(['\n', '\t', '\r'], " "), pezzi: Vec::new(), comandi: Vec::new(), librerie: BTreeSet::new(), deb: None };
    if f.to_ascii_lowercase().ends_with(".deb") {
        p.deb = Some(b);
        return Ok(p);
    }
    sistema(p, apri(f, b, &cosa)?)
}

/// Mette i file sotto `opt/nome` e ne ricava comandi e librerie.
fn sistema(mut p: Progetto, v: Vec<Pezzo>) -> Res<Progetto> {
    let nome = p.nome.clone();
    let visti: Vec<Option<Elf>> = v.iter().map(|f| elf(&f.1)).collect();
    if v.iter().any(|f| f.1.starts_with(b"\x7fELF")) && visti.iter().all(Option::is_none) {
        return Err("Il programma pubblicato è per un altro tipo di computer.".into());
    }
    let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_string();
    let programma = |i: usize| visti[i].as_ref().map_or(v[i].2 && v[i].1.starts_with(b"#!"), |e| e.programma) && !v[i].0.contains(".so");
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
        assert_eq!(meglio(&["app-1.0-x86_64.AppImage", "app-1.0.x86_64.rpm", "app-1.0-src.tar.gz", "app.tar.gz"]), None);
        assert_eq!(meglio(&["app_1.0_amd64.deb", "app-1.0-x86_64.AppImage"]).unwrap(), "app_1.0_amd64.deb");
        for (a, b) in [("fd-v10.2.0-x86_64-unknown-linux-musl", "fd"), ("jq-linux64", "jq"), ("yq_linux_amd64", "yq"), ("cloudflared-linux-amd64", "cloudflared"), ("git-lfs", "git-lfs"), ("k9s", "k9s"), ("tool.sh", "tool.sh")] {
            assert_eq!(pulito(a), b);
        }
        assert_eq!(di_ubuntu("libncursesw.so.6")[1], "libncursesw6");
        assert_eq!(di_ubuntu("libgit2.so.1.7")[1], "libgit2-1.7");
        assert_eq!(di_ubuntu("libssl.so.3")[0], "libssl3t64");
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
        assert_eq!(v.iter().map(|f| (f.0.as_str(), f.1.len(), f.2)).collect::<Vec<_>>(), [("bin/cosa", io.len(), true), ("LEGGIMI", 4, false)]);
        let p = |v| sistema(Progetto { nome: "cosa".into(), versione: "v1".into(), cosa: String::new(), pezzi: vec![], comandi: vec![], librerie: BTreeSet::new(), deb: None }, v);
        let q = p(v).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(q.comandi, [("cosa".to_string(), "opt/cosa/bin/cosa".to_string())]);
        assert!(q.librerie.contains("libc.so.6"));
        assert!(p(vec![("LEGGIMI".into(), b"x".to_vec(), false)]).is_err());
        for k in 0..z.len().min(3000) {
            zip(&z[k..]);
            zip(&z[..z.len() - k]);
        }
    }
}
