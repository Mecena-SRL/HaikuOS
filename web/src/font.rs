//! Caratteri web (`@font-face`): regole lette dal CSS, scelta della sorgente, WOFF 1 → sfnt.
//! Si accettano TrueType (`glyf`), anche dentro WOFF; WOFF2 e CFF restano al carattere di sistema.

use crate::css::syntax::{Cv, Tok};
use alloc::string::String;
use alloc::vec::Vec;

/// Carattere scaricato: famiglia in minuscolo, varianti, byte sfnt.
#[derive(Debug, Clone, PartialEq)]
pub struct WebFont {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub data: Vec<u8>,
}

/// Regola `@font-face`: famiglia, varianti, URL usabile (già scelto).
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub url: String,
}

/// Le regole `@font-face` di un foglio, con la prima sorgente che sappiamo leggere.
pub fn faces(css: &str) -> Vec<Face> {
    let mut out = Vec::new();
    let mut rest = css;
    while let Some(i) = rest.find("@font-face") {
        rest = &rest[i + 10..];
        let Some(end) = rest.find('}') else { break };
        let Some(open) = rest[..end].find('{') else { continue };
        let body = &rest[open + 1..end];
        rest = &rest[end..];
        let (mut f, mut src) = (Face { family: String::new(), bold: false, italic: false, url: String::new() }, None);
        for d in crate::css::syntax::parse_declarations(body) {
            let word = d.value.iter().find_map(|c| match c {
                Cv::Tok(Tok::Ident(s) | Tok::Str(s)) => Some(s.to_ascii_lowercase()),
                Cv::Tok(Tok::Number(n, _)) => Some(alloc::format!("{n}")),
                _ => None,
            });
            match d.name.as_str() {
                "font-family" => f.family = word.unwrap_or_default(),
                "font-weight" => f.bold = word.is_some_and(|w| w == "bold" || w.parse::<f32>().is_ok_and(|n| n >= 600.0)),
                "font-style" => f.italic = word.is_some_and(|w| w != "normal"),
                "src" => src = pick_src(&d.value),
                _ => {}
            }
        }
        if let (false, Some(u)) = (f.family.is_empty(), src) {
            f.url = u;
            out.push(f);
        }
    }
    out
}

/// Primo `url()` in formato TrueType/OpenType/WOFF (non WOFF2).
fn pick_src(v: &[Cv]) -> Option<String> {
    let mut url: Option<String> = None;
    let mut fmt: Option<String> = None;
    let mut best = None;
    let mut flush = |url: &mut Option<String>, fmt: &mut Option<String>| {
        if let Some(u) = url.take() {
            let f = fmt.take().unwrap_or_default().to_ascii_lowercase();
            let l = u.to_ascii_lowercase();
            let l = l.split(['?', '#']).next().unwrap_or("");
            let ok = if f.is_empty() { l.ends_with(".ttf") || l.ends_with(".otf") || l.ends_with(".woff") } else { matches!(f.as_str(), "truetype" | "opentype" | "woff") };
            if ok && best.is_none() {
                best = Some(u);
            }
        }
    };
    for c in v {
        match c {
            Cv::Tok(Tok::Url(u)) => url = Some(u.clone()),
            Cv::Func(n, a) if n.eq_ignore_ascii_case("url") => url = a.iter().find_map(|x| match x { Cv::Tok(Tok::Str(s)) => Some(s.clone()), _ => None }),
            Cv::Func(n, a) if n.eq_ignore_ascii_case("format") => fmt = a.iter().find_map(|x| match x { Cv::Tok(Tok::Str(s) | Tok::Ident(s)) => Some(s.clone()), _ => None }),
            Cv::Tok(Tok::Comma) => flush(&mut url, &mut fmt),
            _ => {}
        }
    }
    flush(&mut url, &mut fmt);
    best
}

fn be16(d: &[u8], o: usize) -> Option<u32> {
    Some(u16::from_be_bytes([*d.get(o)?, *d.get(o + 1)?]) as u32)
}
fn be32(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

/// Byte sfnt di un carattere: TrueType così com'è, WOFF 1 decompresso; altro `None`.
pub fn sfnt(d: &[u8], limit: usize) -> Option<Vec<u8>> {
    if d.starts_with(&[0, 1, 0, 0]) || d.starts_with(b"true") {
        return Some(d.to_vec());
    }
    if !d.starts_with(b"wOFF") {
        return None;
    }
    let n = be16(d, 12)? as usize;
    let mut out = Vec::new();
    out.extend_from_slice(d.get(4..8)?);
    let (mut p, mut sel) = (1u32, 0u32);
    while p * 2 <= n as u32 {
        p *= 2;
        sel += 1;
    }
    for v in [n as u32, p * 16, sel, n as u32 * 16 - p * 16] {
        out.extend_from_slice(&(v as u16).to_be_bytes());
    }
    let mut body: Vec<u8> = Vec::new();
    let mut dir = Vec::new();
    let start = 12 + 16 * n;
    for i in 0..n {
        let r = 44 + 20 * i;
        let (off, clen, olen) = (be32(d, r + 4)? as usize, be32(d, r + 8)? as usize, be32(d, r + 12)? as usize);
        let raw = d.get(off..off.checked_add(clen)?)?;
        let t = if clen < olen { crate::inflate::zlib_decompress(raw, olen).ok()? } else { raw.to_vec() };
        if t.len() != olen || start + body.len() + olen > limit {
            return None;
        }
        dir.extend_from_slice(d.get(r..r + 4)?);
        dir.extend_from_slice(d.get(r + 16..r + 20)?);
        dir.extend_from_slice(&((start + body.len()) as u32).to_be_bytes());
        dir.extend_from_slice(&(olen as u32).to_be_bytes());
        body.extend_from_slice(&t);
        while body.len() % 4 != 0 {
            body.push(0);
        }
    }
    out.extend_from_slice(&dir);
    out.extend_from_slice(&body);
    Some(out)
}

/// Indice (da 1) del carattere per le famiglie richieste e le varianti; 0 = di sistema.
pub fn choose(fonts: &[WebFont], families: &[String], bold: bool, italic: bool) -> u8 {
    for fam in families {
        let fam = fam.to_ascii_lowercase();
        let mut best: Option<(usize, u8)> = None;
        for (i, f) in fonts.iter().enumerate().filter(|(_, f)| f.family == fam) {
            let score = (f.bold == bold) as u8 * 2 + (f.italic == italic) as u8;
            if best.is_none_or(|b| score > b.1) {
                best = Some((i, score));
            }
        }
        if let Some((i, _)) = best {
            return (i + 1).min(255) as u8;
        }
    }
    0
}

/// `true` se il carattere ha contorni TrueType (tabella `glyf`), gli unici che sappiamo disegnare.
pub fn has_glyf(d: &[u8]) -> bool {
    let n = be16(d, 4).unwrap_or(0) as usize;
    (0..n).any(|i| d.get(12 + 16 * i..16 + 16 * i) == Some(b"glyf"))
}
