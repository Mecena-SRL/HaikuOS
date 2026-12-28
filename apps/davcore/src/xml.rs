//! Quel tanto di XML che serve a leggere un «multistatus»: elementi per nome locale (il prefisso non
//! conta), testo con entità e CDATA. Niente DTD: un server ostile non fa espandere nulla.
use alloc::string::String;
use alloc::vec::Vec;

pub enum Pezzo<'a> {
    /// Apre `nome`; `attr` è il resto del tag.
    Apre(&'a str, &'a str),
    Chiude(&'a str),
    Testo(String),
}

fn locale(t: &str) -> &str {
    let n = t.split(|c: char| c.is_ascii_whitespace() || c == '/').next().unwrap_or("");
    n.rsplit(':').next().unwrap_or(n)
}

/// `&amp;`, `&#13;`, `&#xD;`…
fn sciogli(mut s: &str, o: &mut String) {
    while let Some(i) = s.find('&') {
        o.push_str(&s[..i]);
        s = &s[i..];
        let Some(f) = s.find(';').filter(|&f| f < 12) else {
            o.push('&');
            s = &s[1..];
            continue;
        };
        let e = &s[1..f];
        let c = match e {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => e.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16)).or_else(|| e.strip_prefix('#').map(str::parse)).and_then(Result::ok).and_then(char::from_u32),
        };
        match c {
            Some(c) => o.push(c),
            None => o.push_str(&s[..=f]),
        }
        s = &s[f + 1..];
    }
    o.push_str(s);
}

pub fn pezzi(mut s: &str) -> Vec<Pezzo<'_>> {
    let mut v = Vec::new();
    let mut testo = String::new();
    while !s.is_empty() {
        let i = s.find('<').unwrap_or(s.len());
        sciogli(&s[..i], &mut testo);
        s = &s[i..];
        if s.is_empty() {
            break;
        }
        if let Some(r) = s.strip_prefix("<![CDATA[") {
            let f = r.find("]]>").unwrap_or(r.len());
            testo.push_str(&r[..f]);
            s = r.get(f + 3..).unwrap_or("");
            continue;
        }
        let fine = if s.starts_with("<!--") { "-->" } else { ">" };
        let Some(f) = s.find(fine) else { break };
        let t = &s[1..f];
        s = &s[f + fine.len()..];
        if t.starts_with(['?', '!']) {
            continue;
        }
        if !testo.trim().is_empty() {
            v.push(Pezzo::Testo(core::mem::take(&mut testo)));
        }
        testo.clear();
        if let Some(n) = t.strip_prefix('/') {
            v.push(Pezzo::Chiude(locale(n)));
        } else {
            let n = locale(t);
            v.push(Pezzo::Apre(n, t));
            if t.ends_with('/') {
                v.push(Pezzo::Chiude(n));
            }
        }
    }
    v
}

/// Testo dentro un XML.
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
