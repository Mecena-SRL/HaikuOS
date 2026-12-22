//! Le «property list» del Mac, scritte in XML o in binario (`bplist00`): il minimo per leggere `Info.plist` e l'indice di un `.dmg`.
use super::{b16, b32};
use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq)]
pub enum Valore {
    Testo(String),
    Dati(Vec<u8>),
    Lista(Vec<Valore>),
    Mappa(Vec<(String, Valore)>),
    /// Numeri, date, sì e no: com'erano scritti.
    Altro(String),
}

impl Valore {
    pub fn get(&self, k: &str) -> Option<&Valore> {
        match self { Valore::Mappa(m) => m.iter().find(|v| v.0 == k).map(|v| &v.1), _ => None }
    }
    pub fn testo(&self, k: &str) -> Option<&str> {
        match self.get(k)? { Valore::Testo(t) => Some(t), _ => None }
    }
    pub fn lista(&self) -> &[Valore] {
        match self { Valore::Lista(l) => l, _ => &[] }
    }
}

pub fn leggi(b: &[u8]) -> Option<Valore> {
    if b.starts_with(b"bplist0") { return binario(b); }
    let mut x = Xml { t: core::str::from_utf8(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)).ok()? };
    loop {
        let g = x.segno()?;
        if g == "plist" { let g = x.segno()?.to_owned(); return x.valore(&g, 0); }
    }
}

/// Un XML letto un segno per volta. Attributi e commenti non servono.
pub struct Xml<'a> { pub t: &'a str }
impl<'a> Xml<'a> {
    /// Il prossimo `<…>` senza gli attributi; quello che c'è prima si salta. `/` in fondo: è già chiuso.
    pub fn segno(&mut self) -> Option<&'a str> { self.intero().map(|g| if g.ends_with('/') { g } else { g.split_whitespace().next().unwrap_or("") }) }
    /// Con gli attributi.
    pub fn intero(&mut self) -> Option<&'a str> {
        loop {
            let i = self.t.find('<')?;
            let r = &self.t[i + 1..];
            if let Some(c) = r.strip_prefix("!--") { self.t = &c[c.find("-->")? + 3..]; continue; }
            let f = r.find('>')?;
            self.t = &r[f + 1..];
            if !r.starts_with(['?', '!']) { return Some(&r[..f]); }
        }
    }
    /// Il testo fino al prossimo segno.
    pub fn testo(&self) -> String { pulito(&self.t[..self.t.find('<').unwrap_or(self.t.len())]) }
    fn valore(&mut self, g: &str, giu: u32) -> Option<Valore> {
        if giu > 32 { return None; }
        let nome = g.trim_end_matches('/').split_whitespace().next()?;
        if g.ends_with('/') {
            return Some(match nome { "string" => Valore::Testo(String::new()), "array" => Valore::Lista(Vec::new()), "dict" => Valore::Mappa(Vec::new()), "data" => Valore::Dati(Vec::new()), n => Valore::Altro(n.into()) });
        }
        Some(match nome {
            "dict" => {
                let mut m = Vec::new();
                loop {
                    let k = self.segno()?;
                    if k == "/dict" { break; }
                    if k != "key" { return None; }
                    let k = self.testo();
                    self.segno()?;
                    let g = self.segno()?.to_owned();
                    m.push((k, self.valore(&g, giu + 1)?));
                }
                Valore::Mappa(m)
            }
            "array" => {
                let mut l = Vec::new();
                loop {
                    let g = self.segno()?.to_owned();
                    if g == "/array" { break; }
                    l.push(self.valore(&g, giu + 1)?);
                }
                Valore::Lista(l)
            }
            n => {
                let t = self.testo();
                self.segno()?;
                match n { "string" => Valore::Testo(t), "data" => Valore::Dati(base64(&t)), _ => Valore::Altro(t) }
            }
        })
    }
}

/// Testo con le `&…;` sciolte.
pub fn pulito(t: &str) -> String {
    let (mut o, mut t) = (String::new(), t);
    while let Some(i) = t.find('&') {
        o += &t[..i];
        t = &t[i..];
        let Some(f) = t.find(';').filter(|&f| f < 12) else { o.push('&'); t = &t[1..]; continue };
        match &t[1..f] {
            "lt" => o.push('<'), "gt" => o.push('>'), "amp" => o.push('&'), "quot" => o.push('"'), "apos" => o.push('\''),
            n => o.extend(n.strip_prefix('#').and_then(|n| match n.strip_prefix('x') { Some(h) => u32::from_str_radix(h, 16).ok(), None => n.parse().ok() }).and_then(char::from_u32)),
        }
        t = &t[f + 1..];
    }
    o + t
}

pub fn base64(t: &str) -> Vec<u8> {
    let (mut o, mut n, mut k) = (Vec::with_capacity(t.len() / 4 * 3), 0u32, 0);
    for c in t.bytes() {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' => 62, b'/' => 63, _ => continue };
        (n, k) = (n << 6 | v as u32, k + 6);
        if k >= 8 { k -= 8; o.push((n >> k) as u8); }
    }
    o
}

fn binario(b: &[u8]) -> Option<Valore> {
    let f = b.len().checked_sub(32)?;
    let (po, pr) = (*b.get(f + 6)? as usize, *b.get(f + 7)? as usize);
    let (n, cima, tab) = (b32(b, f + 12)?, b32(b, f + 20)?, b32(b, f + 28)?);
    let b = Bin { b, po, pr, n, tab };
    b.valore(cima, &mut 0)
}
struct Bin<'a> { b: &'a [u8], po: usize, pr: usize, n: usize, tab: usize }
impl Bin<'_> {
    fn num(&self, at: usize, k: usize) -> Option<usize> { if k > 8 { return None; } Some(self.b.get(at..at.checked_add(k)?)?.iter().fold(0, |a, &c| a << 8 | c as usize)) }
    /// `fatti` conta le cose lette: un file che gira in tondo si ferma.
    fn valore(&self, i: usize, fatti: &mut u32) -> Option<Valore> {
        *fatti += 1;
        if i >= self.n || *fatti > 20_000 { return None; }
        let at = self.num(self.tab.checked_add(i.checked_mul(self.po)?)?, self.po)?;
        let c = *self.b.get(at)?;
        let (mut at, mut k) = (at + 1, c as usize & 15);
        if k == 15 && c >> 4 >= 4 { let w = 1 << (*self.b.get(at)? & 15).min(3); k = self.num(at + 1, w)?; at += 1 + w; }
        let voce = |j: usize| self.num(at.checked_add(j.checked_mul(self.pr)?)?, self.pr);
        Some(match c >> 4 {
            1 => Valore::Altro(alloc::format!("{}", self.num(at, 1 << k.min(3))?)),
            4 => Valore::Dati(self.b.get(at..at.checked_add(k)?)?.to_vec()),
            5 => Valore::Testo(String::from_utf8_lossy(self.b.get(at..at.checked_add(k)?)?).into_owned()),
            6 => { let v: Option<Vec<u16>> = (0..k.min(self.b.len())).map(|j| b16(self.b, at + 2 * j).map(|c| c as u16)).collect(); Valore::Testo(String::from_utf16_lossy(&v?)) }
            10 => { let mut l = Vec::new(); for j in 0..k { l.push(self.valore(voce(j)?, fatti)?); } Valore::Lista(l) }
            13 => {
                let mut m = Vec::new();
                for j in 0..k { let Valore::Testo(t) = self.valore(voce(j)?, fatti)? else { return None }; m.push((t, self.valore(voce(j + k)?, fatti)?)); }
                Valore::Mappa(m)
            }
            _ => Valore::Altro(alloc::format!("{c}")),
        })
    }
}
