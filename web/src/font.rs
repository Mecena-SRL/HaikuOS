//! Caratteri web (`@font-face`): regole lette dal CSS, scelta della sorgente, WOFF 1 e 2 → sfnt.
//! Si accettano TrueType (`glyf`), anche dentro WOFF o WOFF2; CFF e collezioni restano al
//! carattere di sistema. WOFF2 segue la specifica W3C (glyf/loca e hmtx trasformati compresi).

use crate::css::syntax::{Cv, Tok};
use alloc::string::String;
use alloc::vec::Vec;

/// Carattere scaricato: famiglia in minuscolo, pesi che dichiara, byte sfnt.
#[derive(Debug, Clone, PartialEq)]
pub struct WebFont {
    pub family: String,
    pub weight: (u16, u16),
    pub italic: bool,
    pub data: Vec<u8>,
}

impl WebFont {
    /// Peso dei suoi disegni: di un carattere variabile si usa quello di partenza.
    pub fn drawn(&self) -> u16 {
        400.clamp(self.weight.0, self.weight.1)
    }
}

/// Regola `@font-face`: famiglia, pesi, URL usabile (già scelto), caratteri che copre (vuoto = tutti).
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub family: String,
    pub weight: (u16, u16),
    pub italic: bool,
    pub url: String,
    pub range: Vec<(u32, u32)>,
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
        let (mut f, mut src) = (Face { family: String::new(), weight: (400, 400), italic: false, url: String::new(), range: Vec::new() }, None);
        for d in crate::css::syntax::parse_declarations(body) {
            let word = d.value.iter().find_map(|c| match c {
                Cv::Tok(Tok::Ident(s) | Tok::Str(s)) => Some(s.to_ascii_lowercase()),
                Cv::Tok(Tok::Number(n, _)) => Some(alloc::format!("{n}")),
                _ => None,
            });
            match d.name.as_str() {
                "font-family" => f.family = word.unwrap_or_default(),
                "font-weight" => {
                    let n: Vec<u16> = d.value.iter().filter_map(|c| match c {
                        Cv::Tok(Tok::Number(n, _)) => Some(*n as u16),
                        Cv::Tok(Tok::Ident(s)) if s.eq_ignore_ascii_case("bold") => Some(700),
                        _ => None,
                    }).collect();
                    let lo = n.first().copied().unwrap_or(400);
                    f.weight = (lo, n.last().map_or(lo, |h| lo.max(*h)));
                }
                "unicode-range" => f.range = ranges(body),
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

/// Intervalli di `unicode-range`, letti dal testo della regola (`U+0-FF, U+131, U+4??`).
fn ranges(body: &str) -> Vec<(u32, u32)> {
    let Some(i) = body.find("unicode-range") else { return Vec::new() };
    let v = body[i..].split([';', '}']).next().unwrap_or("");
    v.split(',').filter_map(|r| {
        let r = &r[r.find(['U', 'u'])? + 1..];
        let r = r.rsplit('+').next()?.trim();
        let hex = |s: &str| u32::from_str_radix(s.trim(), 16).ok();
        match r.split_once('-') {
            Some((a, b)) => Some((hex(a)?, hex(b)?)),
            None => Some((hex(&r.replace('?', "0"))?, hex(&r.replace('?', "F"))?)),
        }
    }).collect()
}

/// Primo `url()` in formato TrueType/OpenType/WOFF/WOFF2.
fn pick_src(v: &[Cv]) -> Option<String> {
    let mut url: Option<String> = None;
    let mut fmt: Option<String> = None;
    let mut best = None;
    let mut flush = |url: &mut Option<String>, fmt: &mut Option<String>| {
        if let Some(u) = url.take() {
            let f = fmt.take().unwrap_or_default().to_ascii_lowercase();
            let l = u.to_ascii_lowercase();
            let l = l.split(['?', '#']).next().unwrap_or("");
            let ok = if f.is_empty() {
                [".ttf", ".otf", ".woff", ".woff2"].iter().any(|e| l.ends_with(e))
            } else {
                matches!(f.as_str(), "truetype" | "opentype" | "woff" | "woff2")
            };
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

/// Intestazione sfnt: versione e campi di ricerca binaria per `n` tabelle.
fn offset_table(flavor: &[u8], n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(flavor);
    let (mut p, mut sel) = (1u32, 0u32);
    while p * 2 <= n as u32 {
        p *= 2;
        sel += 1;
    }
    for v in [n as u32, p * 16, sel, n as u32 * 16 - p * 16] {
        out.extend_from_slice(&(v as u16).to_be_bytes());
    }
    out
}

/// Byte sfnt di un carattere: TrueType così com'è, WOFF 1 e WOFF2 decompressi; altro `None`.
pub fn sfnt(d: &[u8], limit: usize) -> Option<Vec<u8>> {
    if d.starts_with(&[0, 1, 0, 0]) || d.starts_with(b"true") {
        return Some(d.to_vec());
    }
    if d.starts_with(b"wOF2") {
        return woff2(d, limit);
    }
    if !d.starts_with(b"wOFF") {
        return None;
    }
    let n = be16(d, 12)? as usize;
    let mut out = offset_table(d.get(4..8)?, n);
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

// --- WOFF2 (https://www.w3.org/TR/WOFF2/) -------------------------------------------------------

/// Tag noti, nell'ordine dell'indice a 6 bit della tabella delle tabelle.
const WOFF2_TAGS: &[u8; 252] = b"cmapheadhheahmtxmaxpnameOS/2postcvt fpgmglyflocaprepCFF VORGEBDTEBLCgasphdmxkern\
LTSHPCLTVDMXvheavmtxBASEGDEFGPOSGSUBEBSCJSTFMATHCBDTCBLCCOLRCPALSVG sbixacntavarbdatblocbslncvarfdscfeatfmtx\
fvargvarhstyjustlcarmortmorxopbdproptrakZapfSilfGlatGlocFeatSill";

/// Cursore big-endian su un flusso.
struct Rd<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.d.get(self.p..self.p.checked_add(n)?)?;
        self.p += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }
    /// UIntBase128: fino a 5 byte da 7 bit, senza zeri in testa.
    fn base128(&mut self) -> Option<u32> {
        let mut v = 0u32;
        for i in 0..5 {
            let b = self.u8()?;
            if (i == 0 && b == 0x80) || v >> 25 != 0 {
                return None;
            }
            v = v << 7 | (b & 0x7f) as u32;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    /// 255UInt16.
    fn u255(&mut self) -> Option<usize> {
        Some(match self.u8()? {
            253 => self.u16()? as usize,
            254 => self.u8()? as usize + 506,
            255 => self.u8()? as usize + 253,
            c => c as usize,
        })
    }
}

/// Spostamento di un punto codificato a "terne" (flag senza il bit di curva, byte dal flusso).
fn triplet(f: u8, g: &mut Rd) -> Option<(i32, i32)> {
    let f = f as i32;
    let sg = |f: i32, v: i32| if f & 1 != 0 { v } else { -v };
    let mut b = || g.u8().map(|b| b as i32);
    Some(match f {
        0..=9 => (0, sg(f, ((f & 14) << 7) + b()?)),
        10..=19 => (sg(f, (((f - 10) & 14) << 7) + b()?), 0),
        20..=83 => {
            let (b0, b1) = (f - 20, b()?);
            (sg(f, 1 + (b0 & 0x30) + (b1 >> 4)), sg(f >> 1, 1 + ((b0 & 0x0c) << 2) + (b1 & 0x0f)))
        }
        84..=119 => {
            let b0 = f - 84;
            (sg(f, 1 + ((b0 / 12) << 8) + b()?), sg(f >> 1, 1 + (((b0 % 12) >> 2) << 8) + b()?))
        }
        120..=123 => {
            let (x, y, z) = (b()?, b()?, b()?);
            (sg(f, (x << 4) + (y >> 4)), sg(f >> 1, ((y & 15) << 8) + z))
        }
        _ => {
            let (x, y) = ((b()? << 8) + b()?, (b()? << 8) + b()?);
            (sg(f, x), sg(f >> 1, y))
        }
    })
}

/// Coordinata relativa nel formato `glyf`: bit di flag (corto, stesso/positivo) e byte.
fn coord(v: i32, short: u8, same: u8, out: &mut Vec<u8>) -> u8 {
    if v == 0 {
        same
    } else if v.abs() < 256 {
        out.push(v.unsigned_abs() as u8);
        short | if v > 0 { same } else { 0 }
    } else {
        out.extend_from_slice(&(v as i16).to_be_bytes());
        0
    }
}

/// Flag ripetuto `rep` volte in più: col bit REPEAT solo se fa risparmiare (come fontTools).
fn run(flags: &mut Vec<u8>, f: Option<u8>, rep: u8) {
    match (f, rep) {
        (None, _) => {}
        (Some(f), 0) => flags.push(f),
        (Some(f), 1) => flags.extend_from_slice(&[f, f]),
        (Some(f), r) => flags.extend_from_slice(&[f | 8, r]),
    }
}

/// `glyf` trasformato (versione 0) → `glyf`, `loca` e xMin di ogni glifo (per `hmtx`).
fn woff2_glyf(t: &[u8], limit: usize) -> Option<(Vec<u8>, Vec<u8>, Vec<i16>)> {
    let mut h = Rd { d: t, p: 2 };
    let (opt, ng, long) = (h.u16()?, h.u16()? as usize, h.u16()? != 0);
    let mut st = h.p + 28;
    let mut take = |n: usize| -> Option<Rd> {
        let d = t.get(st..st.checked_add(n)?)?;
        st += n;
        Some(Rd { d, p: 0 })
    };
    let mut sz = [0usize; 7];
    for s in &mut sz {
        *s = h.u32()? as usize;
    }
    let (mut nc, mut np, mut fl, mut gs) = (take(sz[0])?, take(sz[1])?, take(sz[2])?, take(sz[3])?);
    let (mut cs, mut bb, mut ins) = (take(sz[4])?, take(sz[5])?, take(sz[6])?);
    let overlap = if opt & 1 != 0 { take(ng.div_ceil(8))?.d } else { &[] };
    let bitmap = bb.take(4 * ng.div_ceil(32))?;
    let bit = |m: &[u8], i: usize| m.get(i >> 3).is_some_and(|b| b & (0x80 >> (i & 7)) != 0);
    let (mut glyf, mut offs, mut xmin) = (Vec::new(), Vec::with_capacity(ng + 1), Vec::with_capacity(ng));
    let (mut flags, mut xs, mut ys) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..ng {
        offs.push(glyf.len());
        let n = nc.u16()? as i16;
        let has_box = bit(bitmap, i);
        if n == 0 {
            if has_box {
                return None;
            }
            xmin.push(0);
            continue;
        }
        let start = glyf.len();
        glyf.extend_from_slice(&n.to_be_bytes());
        glyf.extend_from_slice(&[0; 8]);
        let mut bounds = [0i32; 4];
        if n < 0 {
            // Composto: componenti copiati, istruzioni se un componente le annuncia.
            let (c0, mut instr) = (cs.p, false);
            loop {
                let f = cs.u16()?;
                let arg = if f & 1 != 0 { 4 } else { 2 };
                let scale = if f & 8 != 0 { 2 } else if f & 0x40 != 0 { 4 } else if f & 0x80 != 0 { 8 } else { 0 };
                cs.take(2 + arg + scale)?;
                instr |= f & 0x100 != 0;
                if f & 0x20 == 0 {
                    break;
                }
            }
            glyf.extend_from_slice(&cs.d[c0..cs.p]);
            if !has_box {
                return None;
            }
            if instr {
                let l = gs.u255()?;
                glyf.extend_from_slice(&(l as u16).to_be_bytes());
                glyf.extend_from_slice(ins.take(l)?);
            }
        } else {
            // Semplice: fine dei contorni, poi punti dalle terne, ricodificati come in TrueType.
            let mut total = 0usize;
            for _ in 0..n {
                total += np.u255()?;
                glyf.extend_from_slice(&(total.wrapping_sub(1) as u16).to_be_bytes());
            }
            if total > 0xffff {
                return None;
            }
            (flags.clear(), xs.clear(), ys.clear());
            let (mut x, mut y, mut last, mut rep) = (0i32, 0i32, None, 0u8);
            bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
            for (k, &f) in fl.take(total)?.iter().enumerate() {
                let (dx, dy) = triplet(f & 0x7f, &mut gs)?;
                (x, y) = (x + dx, y + dy);
                bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
                let mut tf = (f >> 7 == 0) as u8 | coord(dx, 0x02, 0x10, &mut xs) | coord(dy, 0x04, 0x20, &mut ys);
                if k == 0 && bit(overlap, i) {
                    tf |= 0x40;
                }
                if last == Some(tf) && rep < 255 {
                    rep += 1;
                } else {
                    run(&mut flags, last, rep);
                    (last, rep) = (Some(tf), 0);
                }
            }
            run(&mut flags, last, rep);
            if total == 0 {
                bounds = [0; 4];
            }
            let l = gs.u255()?;
            glyf.extend_from_slice(&(l as u16).to_be_bytes());
            glyf.extend_from_slice(ins.take(l)?);
            glyf.extend_from_slice(&flags);
            glyf.extend_from_slice(&xs);
            glyf.extend_from_slice(&ys);
        }
        if has_box {
            glyf[start + 2..start + 10].copy_from_slice(bb.take(8)?);
        } else {
            for (j, v) in bounds.iter().enumerate() {
                glyf[start + 2 + 2 * j..start + 4 + 2 * j].copy_from_slice(&(*v as i16).to_be_bytes());
            }
        }
        xmin.push(i16::from_be_bytes([glyf[start + 2], glyf[start + 3]]));
        glyf.resize(glyf.len().next_multiple_of(if long { 4 } else { 2 }), 0);
        if glyf.len() > limit {
            return None;
        }
    }
    offs.push(glyf.len());
    let mut loca = Vec::with_capacity(offs.len() * 4);
    for o in offs {
        if long {
            loca.extend_from_slice(&(o as u32).to_be_bytes());
        } else {
            loca.extend_from_slice(&((o / 2) as u16).to_be_bytes());
        }
    }
    if !long && glyf.len() > 0x1fffe {
        return None;
    }
    Some((glyf, loca, xmin))
}

/// `hmtx` trasformato (versione 1): i lsb omessi sono gli xMin dei glifi.
fn woff2_hmtx(t: &[u8], nh: usize, xmin: &[i16]) -> Option<Vec<u8>> {
    let ng = xmin.len();
    let mut r = Rd { d: t, p: 0 };
    let f = r.u8()?;
    if nh == 0 || nh > ng || f & 3 == 0 {
        return None;
    }
    let adv = r.take(2 * nh)?;
    let lp = if f & 1 == 0 { Some(r.take(2 * nh)?) } else { None };
    let lm = if f & 2 == 0 { Some(r.take(2 * (ng - nh))?) } else { None };
    let mut out = Vec::with_capacity(2 * (ng + nh));
    for (i, &x) in xmin.iter().enumerate() {
        if i < nh {
            out.extend_from_slice(&adv[2 * i..2 * i + 2]);
        }
        match if i < nh { lp.map(|l| &l[2 * i..]) } else { lm.map(|l| &l[2 * (i - nh)..]) } {
            Some(l) => out.extend_from_slice(&l[..2]),
            None => out.extend_from_slice(&x.to_be_bytes()),
        }
    }
    Some(out)
}

/// WOFF2 → sfnt: indice delle tabelle, un solo flusso Brotli, ricostruzione delle trasformate.
fn woff2(d: &[u8], limit: usize) -> Option<Vec<u8>> {
    let flavor = d.get(4..8)?;
    if flavor == b"ttcf" {
        return None;
    }
    let (n, csize) = (be16(d, 12)? as usize, be32(d, 20)? as usize);
    let mut r = Rd { d, p: 48 };
    let mut dir = Vec::with_capacity(n);
    let mut total = 0usize;
    for _ in 0..n {
        let f = r.u8()?;
        let tag: [u8; 4] = match (f & 63) as usize {
            63 => r.take(4)?.try_into().ok()?,
            i => WOFF2_TAGS[4 * i..4 * i + 4].try_into().ok()?,
        };
        let orig = r.base128()? as usize;
        // glyf/loca: versione 0 = trasformata; per le altre è la 0 a essere nulla.
        let tr = if &tag == b"glyf" || &tag == b"loca" { f >> 6 == 0 } else { f >> 6 != 0 };
        let len = if tr { r.base128()? as usize } else { orig };
        total = total.checked_add(len)?;
        dir.push((tag, tr, len));
    }
    let raw = crate::brotli::decompress(d.get(r.p..r.p.checked_add(csize)?)?, total.min(limit)).ok()?;
    if raw.len() != total {
        return None;
    }
    let (mut tables, mut off): (Vec<([u8; 4], Vec<u8>)>, usize) = (Vec::with_capacity(n), 0);
    let (mut loca, mut xmin, mut hmtx) = (None, None, None);
    for &(tag, tr, len) in &dir {
        let t = &raw[off..off + len];
        off += len;
        match (&tag, tr) {
            (_, false) => tables.push((tag, t.to_vec())),
            (b"glyf", true) => {
                let (g, l, x) = woff2_glyf(t, limit)?;
                (loca, xmin) = (Some(l), Some(x));
                tables.push((tag, g));
            }
            (b"loca", true) if len == 0 => {}
            (b"hmtx", true) => hmtx = Some(t),
            _ => return None,
        }
    }
    if dir.iter().any(|e| &e.0 == b"loca" && e.1) {
        tables.push((*b"loca", loca?));
    }
    if let Some(t) = hmtx {
        let hhea = &tables.iter().find(|t| &t.0 == b"hhea")?.1;
        tables.push((*b"hmtx", woff2_hmtx(t, be16(hhea, 34)? as usize, xmin.as_deref()?)?));
    }
    tables.sort_by_key(|t| t.0);
    let mut out = offset_table(flavor, tables.len());
    let mut at = 12 + 16 * tables.len();
    for (tag, t) in &tables {
        let sum = t.chunks(4).fold(0u32, |s, c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(w))
        });
        for v in [u32::from_be_bytes(*tag), sum, at as u32, t.len() as u32] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        at += t.len().next_multiple_of(4);
    }
    if at > limit {
        return None;
    }
    for (_, t) in &tables {
        out.extend_from_slice(t);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Some(out)
}

/// Quanto un carattere di peso `has` è lontano da quello chiesto (CSS Fonts 4 §5.2): da un peso
/// leggero si cerca prima verso il basso, da uno forte verso l'alto.
fn far(has: (u16, u16), want: u16) -> u32 {
    let near = want.clamp(has.0, has.1);
    let d = near.abs_diff(want) as u32;
    let first = match want {
        400..=500 => near >= want && near <= 500,
        0..=399 => near <= want,
        _ => near >= want,
    };
    d + if first { 0 } else if matches!(want, 400..=500) && near > want { 2000 } else { 1000 }
}

/// Indice (da 1) del carattere per le famiglie richieste, il peso e l'inclinazione; 0 = di sistema.
pub fn choose(fonts: &[WebFont], families: &[String], weight: u16, italic: bool) -> u8 {
    families.iter().find_map(|fam| {
        let near = |f: &WebFont| far(f.weight, weight) + if f.italic == italic { 0 } else { 10_000 };
        fonts.iter().enumerate().filter(|(_, f)| f.family.eq_ignore_ascii_case(fam)).min_by_key(|(_, f)| near(f)).map(|(i, _)| (i + 1).min(255) as u8)
    }).unwrap_or(0)
}

/// `true` se il carattere ha contorni TrueType (tabella `glyf`), gli unici che sappiamo disegnare.
pub fn has_glyf(d: &[u8]) -> bool {
    let n = be16(d, 4).unwrap_or(0) as usize;
    (0..n).any(|i| d.get(12 + 16 * i..16 + 16 * i) == Some(b"glyf"))
}
