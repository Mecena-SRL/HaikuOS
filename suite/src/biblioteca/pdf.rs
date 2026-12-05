//! PDF in lettura: testo delle pagine, in ordine, con le righe riunite in paragrafi e i corpi
//! grandi come titoli. Oggetti sparsi e flussi di oggetti (`/ObjStm`), albero delle pagine,
//! FlateDecode, font semplici (WinAnsi) e con `ToUnicode` (anche Identity-H a 2 byte).
//! Portato da `office/src/pdf.rs` con allocazioni. Niente cifratura, grafica né immagini.
use super::doc::{Block, Doc, Kind, Span};
use alloc::{collections::{BTreeMap, BTreeSet}, string::String, vec::Vec};
use prisma::image::zlib;

const MAX: usize = 32 << 20;

fn find(h: &[u8], pat: &[u8], from: usize) -> Option<usize> {
    h.get(from..)?.windows(pat.len()).position(|w| w == pat).map(|p| p + from)
}
fn delim(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%') || b.is_ascii_whitespace()
}
fn ws(h: &[u8], mut i: usize) -> usize {
    while h.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    i
}
fn num(h: &[u8], i: &mut usize) -> Option<u32> {
    let s = *i;
    while h.get(*i).is_some_and(u8::is_ascii_digit) {
        *i += 1;
    }
    core::str::from_utf8(&h[s..*i]).ok()?.parse().ok()
}
/// "N G R" da `i`.
fn rf(h: &[u8], i: usize) -> Option<u32> {
    let mut i = ws(h, i);
    let n = num(h, &mut i)?;
    i = ws(h, i);
    num(h, &mut i)?;
    (h.get(ws(h, i)) == Some(&b'R')).then_some(n)
}
/// Riferimenti dopo una chiave: uno solo o un array.
fn refs(h: &[u8], key: &[u8]) -> Vec<u32> {
    let Some(p) = find(h, key, 0) else { return Vec::new() };
    let i = ws(h, p + key.len());
    if h.get(i) == Some(&b'[') {
        let e = find(h, b"]", i).unwrap_or(h.len());
        let mut v = Vec::new();
        let mut k = i + 1;
        while k < e {
            if let Some(n) = rf(h, k) {
                v.push(n);
                k = find(h, b"R", k).map_or(e, |r| r + 1);
            } else {
                k += 1;
            }
        }
        v
    } else {
        rf(h, i).into_iter().collect()
    }
}

/// Tutti gli oggetti: numero → corpo.
struct Objs {
    map: BTreeMap<u32, Vec<u8>>,
}

impl Objs {
    fn scan(pdf: &[u8]) -> Objs {
        let mut map = BTreeMap::new();
        let mut from = 0;
        while let Some(p) = find(pdf, b" obj", from) {
            from = p + 4;
            // all'indietro: "N G obj"
            let mut s = p;
            while s > 0 && pdf[s - 1].is_ascii_digit() {
                s -= 1;
            }
            if s == p || s < 2 || pdf[s - 1] != b' ' {
                continue;
            }
            let mut a = s - 1;
            while a > 0 && pdf[a - 1].is_ascii_digit() {
                a -= 1;
            }
            let mut k = a;
            let Some(n) = num(pdf, &mut k) else { continue };
            let end = find(pdf, b"endobj", from).unwrap_or(pdf.len());
            map.insert(n, pdf[from..end].to_vec());
            from = end;
        }
        let mut o = Objs { map };
        // flussi di oggetti: "n1 off1 n2 off2 ..." poi i corpi da /First
        let stms: Vec<(Vec<u8>, usize)> = o.map.values().filter(|b| find(b, b"/ObjStm", 0).is_some()).filter_map(|b| Some((o.stream(b)?, int_after(b, b"/First")?))).collect();
        for (data, first) in &stms {
            let (mut i, mut pairs) = (0, Vec::new());
            while i < (*first).min(data.len()) {
                i = ws(data, i);
                let Some(n) = num(data, &mut i) else { break };
                i = ws(data, i);
                let Some(off) = num(data, &mut i) else { break };
                pairs.push((n, first + off as usize));
            }
            for (w, &(n, s)) in pairs.iter().enumerate() {
                let e = pairs.get(w + 1).map_or(data.len(), |p| p.1);
                if let Some(b) = data.get(s..e.max(s)) {
                    o.map.entry(n).or_insert_with(|| b.to_vec());
                }
            }
        }
        o
    }
    fn get(&self, n: u32) -> &[u8] {
        self.map.get(&n).map_or(&[], |v| v)
    }
    /// Dati decompressi del flusso nel corpo `b`.
    fn stream(&self, b: &[u8]) -> Option<Vec<u8>> {
        let (dict, data) = raw(b)?;
        if find(dict, b"/Filter", 0).is_none() {
            return Some(data.to_vec());
        }
        if find(dict, b"FlateDecode", 0).is_none() {
            return None;
        }
        zlib::decompress(data, MAX).ok().or_else(|| zlib::inflate(data.get(2..)?, MAX).ok())
    }
    /// Valore di una chiave: dizionario in linea `<<…>>` o oggetto riferito.
    fn dict<'a>(&'a self, b: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
        let p = find(b, key, 0)? + key.len();
        let i = ws(b, p);
        if b.get(i..i + 2) == Some(b"<<") {
            let mut depth = 0;
            let mut k = i;
            while k + 1 < b.len() {
                match &b[k..k + 2] {
                    b"<<" => (depth, k) = (depth + 1, k + 2),
                    b">>" => {
                        depth -= 1;
                        k += 2;
                        if depth == 0 {
                            return Some(&b[i..k]);
                        }
                    }
                    _ => k += 1,
                }
            }
            return Some(&b[i..]);
        }
        rf(b, i).map(|n| self.get(n))
    }
}

/// Dizionario e byte grezzi di un flusso.
fn raw(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let s = find(b, b"stream", 0)?;
    let mut d = s + 6;
    d += (b.get(d) == Some(&b'\r')) as usize;
    d += (b.get(d) == Some(&b'\n')) as usize;
    let e = find(b, b"endstream", d).unwrap_or(b.len());
    Some((&b[..s], &b[d..e]))
}

fn int_after(b: &[u8], key: &[u8]) -> Option<usize> {
    let mut i = ws(b, find(b, key, 0)? + key.len());
    num(b, &mut i).map(|n| n as usize)
}

/// Font: mappa ToUnicode (codice → testo) e byte per codice.
#[derive(Default)]
struct Font {
    map: BTreeMap<u32, String>,
    two: bool,
}

fn hex(t: &[u8]) -> (u32, usize) {
    let d: Vec<u8> = t.iter().filter_map(|&c| (c as char).to_digit(16).map(|v| v as u8)).collect();
    (d.iter().fold(0u32, |a, &v| a.wrapping_mul(16).wrapping_add(v as u32)), d.len().div_ceil(2))
}
fn utf16(t: &[u8]) -> String {
    let d: Vec<u8> = t.iter().filter_map(|&c| (c as char).to_digit(16).map(|v| v as u8)).collect();
    let u: Vec<u16> = d.chunks(4).map(|c| c.iter().fold(0u16, |a, &v| a << 4 | v as u16)).collect();
    char::decode_utf16(u).map(|c| c.unwrap_or('\u{fffd}')).collect()
}

fn cmap(src: &[u8]) -> BTreeMap<u32, String> {
    let mut m = BTreeMap::new();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < src.len() {
        i = ws(src, i);
        let s = i;
        match src.get(i) {
            Some(b'<') => i = find(src, b">", i).map_or(src.len(), |e| e + 1),
            Some(b'[' | b']') => i += 1,
            Some(_) => {
                while i < src.len() && !delim(src[i]) {
                    i += 1;
                }
                i += (i == s) as usize;
            }
            None => break,
        }
        toks.push(&src[s..i.min(src.len())]);
    }
    let mut k = 0;
    let mut mode = 0;
    while k < toks.len() {
        match toks[k] {
            b"beginbfchar" => mode = 1,
            b"beginbfrange" => mode = 2,
            b"endbfchar" | b"endbfrange" => mode = 0,
            t if mode == 1 && t.starts_with(b"<") && k + 1 < toks.len() => {
                m.insert(hex(t).0, utf16(toks[k + 1]));
                k += 1;
            }
            t if mode == 2 && t.starts_with(b"<") && k + 2 < toks.len() => {
                let (lo, hi) = (hex(t).0, hex(toks[k + 1]).0);
                if toks[k + 2] == b"[" {
                    let mut j = k + 3;
                    for c in lo..=hi {
                        match toks.get(j) {
                            Some(t) if t.starts_with(b"<") => _ = m.insert(c, utf16(t)),
                            _ => break,
                        }
                        j += 1;
                    }
                    k = j;
                } else {
                    let base: Vec<u16> = utf16(toks[k + 2]).encode_utf16().collect();
                    for (o, c) in (lo..=hi.min(lo + 0xFFFF)).enumerate() {
                        let mut u = base.clone();
                        if let Some(l) = u.last_mut() {
                            *l = l.wrapping_add(o as u16);
                        }
                        m.insert(c, char::decode_utf16(u).map(|c| c.unwrap_or('?')).collect());
                    }
                    k += 2;
                }
            }
            _ => {}
        }
        k += 1;
    }
    m
}

/// WinAnsi: 0x80..0x9F secondo Windows-1252, il resto Latin-1.
fn winansi(b: u8) -> char {
    const W: [char; 32] = ['€', '?', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '?', 'Ž', '?', '?', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '?', 'ž', 'Ÿ'];
    if (0x80..0xA0).contains(&b) {
        W[b as usize - 0x80]
    } else {
        b as char
    }
}

impl Font {
    fn decode(&self, s: &[u8], out: &mut String) {
        if self.map.is_empty() {
            out.extend(s.iter().map(|&b| winansi(b)));
        } else if self.two {
            for c in s.chunks(2) {
                let code = c.iter().fold(0u32, |a, &b| a << 8 | b as u32);
                out.push_str(self.map.get(&code).map_or("", |s| s));
            }
        } else {
            for &b in s {
                match self.map.get(&(b as u32)) {
                    Some(t) => out.push_str(t),
                    None => out.push(winansi(b)),
                }
            }
        }
    }
}

/// Riga di testo sulla pagina: altezza, corpo, larghezza stimata, testo.
struct Line {
    y: f32,
    size: f32,
    x0: f32,
    w: f32,
    text: String,
}

/// Interpreta un flusso di contenuto: righe con posizione e corpo.
fn content(c: &[u8], fonts: &BTreeMap<Vec<u8>, Font>, lines: &mut Vec<Line>) {
    let none = Font::default();
    let (mut font, mut size, mut lead) = (&none, 12.0f32, 0.0f32);
    let (mut tm, mut lm) = ([1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0], [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let mut nums: Vec<f32> = Vec::new();
    let mut strs: Vec<(Vec<u8>, f32)> = Vec::new(); // stringa e spostamento TJ prima
    let mut name: Vec<u8> = Vec::new();
    let mut i = 0;
    let mut kern = 0.0;
    let show = |lines: &mut Vec<Line>, font: &Font, strs: &[(Vec<u8>, f32)], tm: &[f32; 6], size: f32| {
        let (y, x, sz) = (tm[5], tm[4], size * if tm[3] != 0.0 { tm[3].abs() } else { tm[0].abs().max(0.01) });
        let mut t = String::new();
        for (s, k) in strs {
            if *k < -180.0 && !t.ends_with(' ') {
                t.push(' ');
            }
            font.decode(s, &mut t);
        }
        if t.is_empty() {
            return;
        }
        let w = t.chars().count() as f32 * sz * 0.5;
        match lines.last_mut() {
            Some(l) if (l.y - y).abs() < sz * 0.4 => {
                if x > l.x0 + l.w + sz * 0.15 && !l.text.ends_with(' ') && !t.starts_with(' ') {
                    l.text.push(' ');
                }
                l.text.push_str(&t);
                l.w = (x + w - l.x0).max(l.w + w * 0.5);
                l.size = l.size.max(sz);
            }
            _ => lines.push(Line { y, size: sz, x0: x, w, text: t }),
        }
    };
    while i < c.len() {
        let b = c[i];
        match b {
            b'%' => i = find(c, b"\n", i).unwrap_or(c.len()),
            b'(' => {
                let mut s = Vec::new();
                let mut depth = 1;
                i += 1;
                while i < c.len() && depth > 0 {
                    let ch = c[i];
                    i += 1;
                    match ch {
                        b'\\' => {
                            let Some(&e) = c.get(i) else { break };
                            i += 1;
                            s.push(match e {
                                b'n' => b'\n',
                                b'r' => b'\r',
                                b't' => b'\t',
                                b'b' => 8,
                                b'f' => 12,
                                b'0'..=b'7' => {
                                    let mut v = (e - b'0') as u32;
                                    for _ in 0..2 {
                                        match c.get(i) {
                                            Some(&d @ b'0'..=b'7') => (v, i) = (v * 8 + (d - b'0') as u32, i + 1),
                                            _ => break,
                                        }
                                    }
                                    v as u8
                                }
                                b'\r' | b'\n' => continue,
                                _ => e,
                            });
                        }
                        b'(' => (depth, _) = (depth + 1, s.push(ch)),
                        b')' => {
                            depth -= 1;
                            if depth > 0 {
                                s.push(ch);
                            }
                        }
                        _ => s.push(ch),
                    }
                }
                strs.push((s, kern));
                kern = 0.0;
            }
            b'<' if c.get(i + 1) == Some(&b'<') => i += 2,
            b'>' => i += 1,
            b'<' => {
                let e = find(c, b">", i).unwrap_or(c.len());
                let d: Vec<u8> = c[i + 1..e].iter().filter_map(|&x| (x as char).to_digit(16).map(|v| v as u8)).collect();
                strs.push((d.chunks(2).map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0)).collect(), kern));
                kern = 0.0;
                i = e + 1;
            }
            b'/' => {
                let s = i + 1;
                i = s;
                while i < c.len() && !delim(c[i]) {
                    i += 1;
                }
                name = c[s..i].to_vec();
            }
            b'[' | b']' | b'{' | b'}' | b')' => i += 1,
            _ if b.is_ascii_whitespace() => i += 1,
            _ => {
                let s = i;
                while i < c.len() && !delim(c[i]) {
                    i += 1;
                }
                if i == s {
                    i += 1;
                    continue;
                }
                let tok = &c[s..i];
                if tok[0].is_ascii_digit() || matches!(tok[0], b'-' | b'.' | b'+') {
                    let v = core::str::from_utf8(tok).ok().and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
                    if strs.is_empty() || nums.len() < 8 {
                        nums.push(v);
                    }
                    kern = v;
                    continue;
                }
                let n = |k: usize| nums.len().checked_sub(k).and_then(|j| nums.get(j)).copied().unwrap_or(0.0);
                match tok {
                    b"BT" => (tm, lm) = ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
                    b"Tf" => {
                        size = n(1);
                        font = fonts.get(&name).unwrap_or(&none);
                    }
                    b"TL" => lead = n(1),
                    b"Td" | b"TD" => {
                        let (tx, ty) = (n(2), n(1));
                        if tok == b"TD" {
                            lead = -ty;
                        }
                        lm[4] += tx * lm[0] + ty * lm[2];
                        lm[5] += tx * lm[1] + ty * lm[3];
                        tm = lm;
                    }
                    b"Tm" if nums.len() >= 6 => {
                        lm = [n(6), n(5), n(4), n(3), n(2), n(1)];
                        tm = lm;
                    }
                    b"T*" | b"'" | b"\"" => {
                        lm[5] -= lead * lm[3];
                        lm[4] -= lead * lm[2];
                        tm = lm;
                    }
                    _ => {}
                }
                if matches!(tok, b"Tj" | b"TJ" | b"'" | b"\"") {
                    show(lines, font, &strs, &tm, size);
                    // il punto avanza più o meno della stringa (per le stringhe consecutive)
                    let chars: usize = strs.iter().map(|s| s.0.len() / if font.two { 2 } else { 1 }).sum();
                    tm[4] += chars as f32 * size * tm[0] * 0.5;
                }
                nums.clear();
                strs.clear();
                kern = 0.0;
            }
        }
    }
}

/// Font della pagina (risorse anche ereditate dai genitori).
fn fonts(o: &Objs, page: &[u8]) -> BTreeMap<Vec<u8>, Font> {
    let mut out = BTreeMap::new();
    let mut node = page;
    for _ in 0..8 {
        if let Some(fd) = o.dict(node, b"/Resources").and_then(|r| o.dict(r, b"/Font")) {
            let mut i = 0;
            while let Some(p) = find(fd, b"/", i) {
                let s = p + 1;
                let mut e = s;
                while e < fd.len() && !delim(fd[e]) {
                    e += 1;
                }
                i = e;
                let Some(n) = rf(fd, e) else { continue };
                let fb = o.get(n);
                let mut f = Font { two: find(fb, b"/Type0", 0).is_some() || find(fb, b"Identity-H", 0).is_some(), ..Default::default() };
                if let Some(tu) = refs(fb, b"/ToUnicode").first() {
                    f.map = o.stream(o.get(*tu)).map(|s| cmap(&s)).unwrap_or_default();
                }
                out.entry(fd[s..e].to_vec()).or_insert(f);
            }
            return out;
        }
        match refs(node, b"/Parent").first() {
            Some(&p) => node = o.get(p),
            None => break,
        }
    }
    out
}

/// Pagine in ordine dall'albero (`/Root` → `/Pages` → `/Kids`).
fn pages(pdf: &[u8], o: &Objs) -> Vec<u32> {
    let root = find(pdf, b"/Root", 0).and_then(|p| rf(pdf, p + 5)).or_else(|| o.map.iter().find(|(_, b)| find(b, b"/Catalog", 0).is_some()).map(|(&n, _)| n));
    let mut out = Vec::new();
    let mut stack: Vec<u32> = root.map(|r| refs(o.get(r), b"/Pages")).unwrap_or_default();
    // ogni nodo una volta sola: un /Kids che punta a sé stesso non deve esplodere
    let mut seen = BTreeSet::new();
    while let Some(n) = stack.pop() {
        if !seen.insert(n) {
            continue;
        }
        let b = o.get(n);
        let kids = refs(b, b"/Kids");
        if kids.is_empty() {
            if find(b, b"/Contents", 0).is_some() || find(b, b"/Page", 0).is_some() {
                out.push(n);
            }
        } else {
            stack.extend(kids.into_iter().rev());
        }
    }
    if out.is_empty() {
        out = o.map.iter().filter(|(_, b)| find(b, b"/Type", 0).is_some() && find(b, b"/Page", 0).is_some() && find(b, b"/Pages", 0).is_none() && find(b, b"/Contents", 0).is_some()).map(|(&n, _)| n).collect();
    }
    out
}

/// Stringa letterale del dizionario Info (`/Title (…)`, `/Author (…)`), se c'è.
fn info(pdf: &[u8], key: &[u8]) -> String {
    let Some(p) = find(pdf, key, 0) else { return String::new() };
    let i = ws(pdf, p + key.len());
    if pdf.get(i) != Some(&b'(') {
        return String::new();
    }
    let e = find(pdf, b")", i).unwrap_or(i + 1);
    pdf[i + 1..e].iter().map(|&b| winansi(b)).collect::<String>().trim().into()
}

/// Immagini delle pagine (PDF di scansioni: fumetti, riviste): per pagina la più grande, già
/// codificata. JPEG (DCTDecode) così com'è; Flate a 8 bit RGB o grigi come PNM. Le pagine
/// senza immagini si saltano.
pub fn images(pdf: &[u8]) -> Vec<Vec<u8>> {
    if !pdf.starts_with(b"%PDF") || find(pdf, b"/Encrypt", 0).is_some() {
        return Vec::new();
    }
    let o = Objs::scan(pdf);
    let mut out = Vec::new();
    for p in pages(pdf, &o) {
        let mut node = o.get(p);
        let mut best: Option<(usize, Vec<u8>)> = None;
        for _ in 0..8 {
            if let Some(xo) = o.dict(node, b"/Resources").and_then(|r| o.dict(r, b"/XObject")) {
                let mut i = 0;
                while let Some(q) = find(xo, b"/", i) {
                    let mut e = q + 1;
                    while e < xo.len() && !delim(xo[e]) {
                        e += 1;
                    }
                    i = e;
                    if let Some(im) = rf(xo, e).and_then(|n| image(&o, o.get(n))) {
                        if best.as_ref().is_none_or(|b| im.0 > b.0) {
                            best = Some(im);
                        }
                    }
                }
                break;
            }
            match refs(node, b"/Parent").first() {
                Some(&p) => node = o.get(p),
                None => break,
            }
        }
        out.extend(best.map(|b| b.1));
    }
    out
}

/// Un'immagine XObject: (pixel, byte codificati).
fn image(o: &Objs, b: &[u8]) -> Option<(usize, Vec<u8>)> {
    let (dict, data) = raw(b)?;
    find(dict, b"/Image", 0)?;
    let (w, h) = (int_after(dict, b"/Width")?, int_after(dict, b"/Height")?);
    if find(dict, b"/DCTDecode", 0).is_some() {
        return Some((w * h, data.to_vec()));
    }
    if int_after(dict, b"/BitsPerComponent") != Some(8) || find(dict, b"/Predictor", 0).is_some() {
        return None;
    }
    let gray = find(dict, b"/DeviceGray", 0).is_some();
    let n = w.checked_mul(h)?.checked_mul(if gray { 1 } else { 3 })?;
    let px = o.stream(b)?;
    let mut v = alloc::format!("P{}\n{w} {h}\n255\n", if gray { 5 } else { 6 }).into_bytes();
    v.extend_from_slice(px.get(..n)?);
    Some((w * h, v))
}

/// Legge un PDF.
pub fn read(pdf: &[u8]) -> Result<Doc, String> {
    if !pdf.starts_with(b"%PDF") {
        return Err("non è un PDF / not a PDF".into());
    }
    if find(pdf, b"/Encrypt", 0).is_some() {
        return Err("PDF cifrato / encrypted PDF".into());
    }
    let o = Objs::scan(pdf);
    let mut per_page: Vec<Vec<Line>> = Vec::new();
    for p in pages(pdf, &o) {
        let pb = o.get(p);
        let f = fonts(&o, pb);
        let mut lines = Vec::new();
        for c in refs(pb, b"/Contents") {
            if let Some(s) = o.stream(o.get(c)) {
                content(&s, &f, &mut lines);
            }
        }
        per_page.push(lines);
    }
    // corpo del testo: il più usato (a caratteri)
    let mut sizes: BTreeMap<u32, usize> = BTreeMap::new();
    for l in per_page.iter().flatten() {
        *sizes.entry((l.size * 2.0) as u32).or_default() += l.text.len();
    }
    let body = sizes.iter().max_by_key(|e| e.1).map_or(12.0, |e| *e.0 as f32 / 2.0).max(1.0);
    let mut d = Doc::default();
    for (n, lines) in per_page.iter().enumerate() {
        d.blocks.push(Block { kind: Kind::Page(n as u32 + 1), spans: Vec::new() });
        let full = lines.iter().map(|l| l.w).fold(0.0, f32::max) * 0.8;
        let mut prev: Option<&Line> = None;
        for l in lines {
            let r = l.size / body;
            let kind = if r >= 1.7 { Kind::H(1) } else if r >= 1.35 { Kind::H(2) } else if r >= 1.25 && l.text.chars().count() < 80 { Kind::H(3) } else { Kind::P };
            let t = l.text.trim();
            if t.is_empty() {
                continue;
            }
            let near = prev.is_some_and(|p| (p.y - l.y) < l.size.max(p.size) * 1.65 && p.y > l.y);
            let same = d.blocks.last().is_some_and(|b| b.kind == kind) && near;
            match d.blocks.last_mut() {
                Some(b) if same => {
                    let s = &mut b.spans[0].text;
                    let wide = prev.is_some_and(|p| p.w >= full) || matches!(kind, Kind::H(_));
                    if wide && s.ends_with('-') {
                        s.pop();
                    } else {
                        s.push(if wide { ' ' } else { '\n' });
                    }
                    s.push_str(t);
                }
                _ => d.blocks.push(Block { kind, spans: alloc::vec![Span { text: t.into(), st: 0, link: String::new() }] }),
            }
            prev = Some(l);
        }
    }
    if !d.blocks.iter().any(|b| !b.spans.is_empty()) {
        return Err("nessun testo nel PDF (forse è solo immagini) / no text".into());
    }
    d.author = info(pdf, b"/Author");
    match d.blocks.iter().find(|b| matches!(b.kind, Kind::H(_))) {
        Some(t) => d.title = t.text().replace('\n', " "),
        None => d.title = info(pdf, b"/Title"),
    }
    // l'indice del PDF: i titoli, altrimenti le pagine
    let mut d = d.finish();
    if d.toc.is_empty() {
        d.toc = d.blocks.iter().enumerate().filter_map(|(i, b)| match b.kind {
            Kind::Page(n) => Some(super::doc::Toc { level: 1, title: alloc::format!("Pagina {n}"), block: i as u32 }),
            _ => None,
        }).collect();
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_fixtures() {
        let d = read(include_bytes!("../../../office/tests/fixtures/simple.pdf")).unwrap();
        assert!(d.plain().contains("Haiku office PDF"), "{}", d.plain());
        assert!(d.plain().contains("Ciao (mondo)"));
        let d = read(include_bytes!("../../../office/tests/fixtures/sample.pdf")).unwrap();
        assert!(d.plain().contains("Haiku office prova"), "{}", d.plain());
    }

    #[test]
    fn hostile() {
        for t in [&b"%PDF"[..], b"%PDF 1 0 obj << /Root 1 0 R /Pages 1 0 R /Kids [1 0 R] >> endobj", b"%PDF 2 0 obj<</Contents 3 0 R>>endobj 3 0 obj<</Filter /FlateDecode>>stream\nxx\nendstream endobj", b"%PDF 9 0 obj ( ((( \\"] {
            let _ = read(t);
        }
        // /Kids che elenca sé stesso migliaia di volte: una visita per nodo
        let kids = "1 0 R ".repeat(3000);
        let t = alloc::format!("%PDF 9 0 obj<</Root 8 0 R>>endobj 8 0 obj<</Pages 1 0 R>>endobj 1 0 obj<</Kids [{kids}]>>endobj");
        let _ = read(t.as_bytes());
        // tag aperto in fondo, anche prima di un carattere multibyte
        for s in ["a<", "a<è", "<"] {
            let _ = super::super::epub::tokens(s).count();
        }
    }
}
