//! Le icone in PDF: la prima pagina, disegnata in un'immagine grande il doppio. Tracciati, ritagli, colori piatti e immagini; testi e
//! sfumature no.
use crate::objc::*;
use crate::found::Size;
use crate::quartz::*;
use crate::*;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use prisma::image::zlib;
use V::*;

const MAX: usize = 32 << 20;
/// Un valore; `Op` è un comando di disegno (o una parola come `obj`).
#[derive(Clone, Default, PartialEq)]
enum V { #[default] Nil, Num(f64), Name(String), List(Vec<V>), Dict(BTreeMap<String, V>), Of(u32), Op(String) }
impl V {
    fn num(&self) -> f64 { if let Num(n) = self { *n } else { 0.0 } }
    fn name(&self) -> &str { match self { Name(n) => n, List(l) => l.first().map_or("", |v| v.name()), _ => "" } }
    fn nums(&self) -> Vec<f64> { if let List(l) = self { l.iter().map(V::num).collect() } else { Vec::new() } }
}
struct Read<'a>(&'a [u8], usize);
impl Read<'_> {
    fn peek(&self) -> u8 { self.0.get(self.1).copied().unwrap_or(0) }
    fn next(&mut self) -> Option<V> {
        loop { let c = *self.0.get(self.1)?; if c == b'%' { while !matches!(self.0.get(self.1), None | Some(b'\r' | b'\n')) { self.1 += 1; } } else if c <= 32 { self.1 += 1; } else { break; } }
        let (c, two) = (self.peek(), self.0.get(self.1 + 1).copied());
        self.1 += 1;
        Some(match c {
            b'/' => Name(self.word().into()),
            b'[' => { let mut l = Vec::new(); loop { match self.next()? { Op(e) if e == "]" => break List(l), v => l.push(v) } } }
            b'<' if two == Some(b'<') => { self.1 += 1; let mut d = BTreeMap::new(); loop { match self.next()? { Name(k) => { let v = self.next()?; d.insert(k, v); } Op(e) if e == ">" => { self.1 += 1; break Dict(d); } _ => {} } } }
            b'<' => { while self.next()? != Op(">".into()) {} Nil }
            b'(' => { let mut deep = 1; while deep > 0 { match *self.0.get(self.1)? { b'\\' => self.1 += 1, b'(' => deep += 1, b')' => deep -= 1, _ => {} } self.1 += 1; } Nil }
            b']' | b'>' | b'{' | b'}' | b')' => Op((c as char).into()),
            _ => {
                self.1 -= 1;
                let w: String = self.word().into();
                let Ok(n) = w.parse::<f64>() else { return Some(Op(w)) };
                // «12 0 R»: un oggetto da un'altra parte.
                let was = self.1;
                if n >= 0.0 && self.peek() <= 32 { self.1 += 1; if self.word().parse::<u16>().is_ok() && self.peek() <= 32 { self.1 += 1; if self.word() == "R" { return Some(Of(n as u32)); } } }
                self.1 = was;
                Num(n)
            }
        })
    }
    fn word(&mut self) -> &str { let a = self.1; while self.0.get(self.1).is_some_and(|c| *c > 32 && !b"()<>[]{}/%".contains(c)) { self.1 += 1; } core::str::from_utf8(&self.0[a..self.1]).unwrap_or("") }
}
fn find(b: &[u8], w: &[u8], from: usize) -> Option<usize> { b.get(from..)?.windows(w.len()).position(|x| x == w).map(|i| i + from) }

/// Gli oggetti per numero: il valore e i byte che ha dietro.
struct Doc(BTreeMap<u32, (V, Vec<u8>)>);
impl Doc {
    fn new(b: &[u8]) -> Doc {
        let mut d = Doc(BTreeMap::new());
        let mut at = 0;
        // L'indice in fondo può mancare o sbagliare: si cercano gli oggetti uno per uno.
        while let Some(i) = find(b, b" obj", at) {
            at = i + 4;
            let dig = |mut k: usize| { let z = k; while k > 0 && b[k - 1].is_ascii_digit() { k -= 1; } (k, core::str::from_utf8(&b[k..z]).ok().and_then(|t| t.parse::<u32>().ok())) };
            let (k, Some(_)) = dig(i) else { continue };
            let (_, Some(n)) = dig(k.saturating_sub(1)) else { continue };
            let mut r = Read(b, at);
            let Some(v) = r.next() else { break };
            let mut data = Vec::new();
            at = r.1;
            if let (Dict(k), Some(Op(w))) = (&v, r.next()) { if w == "stream" {
                let from = r.1 + if r.peek() == b'\r' { 2 } else { 1 };
                let n = k.get("Length").map_or(0.0, V::num) as usize;
                let to = Some(from + n).filter(|t| n > 0 && find(b, b"endstream", *t).is_some_and(|e| e < t + 4)).or_else(|| find(b, b"endstream", from)).unwrap_or(b.len());
                data = b[from.min(to)..to].to_vec();
                at = to;
            } }
            d.0.insert(n, (v, data));
        }
        // Oggetti chiusi dentro un altro.
        for n in d.0.keys().copied().collect::<Vec<_>>() {
            if d.get(&Of(n), "Type").name() != "ObjStm" { continue; }
            let (b, first) = (d.data(n), d.get(&Of(n), "First").num() as usize);
            let mut r = Read(&b, 0);
            for _ in 0..d.get(&Of(n), "N").num() as usize { let (Some(Num(k)), Some(Num(o))) = (r.next(), r.next()) else { break }; if let Some(v) = Read(&b, first + o as usize).next() { d.0.insert(k as u32, (v, Vec::new())); } }
        }
        d
    }
    fn at(&self, v: &V) -> V { let mut v = v.clone(); for _ in 0..8 { let Of(n) = v else { break }; v = self.0.get(&n).map_or(Nil, |o| o.0.clone()); } v }
    fn get(&self, v: &V, k: &str) -> V { if let Dict(d) = self.at(v) { d.get(k).map_or(Nil, |v| self.at(v)) } else { Nil } }
    /// Il valore com'è, senza seguirlo.
    fn link(&self, v: &V, k: &str) -> V { if let Dict(d) = self.at(v) { d.get(k).cloned().unwrap_or(Nil) } else { Nil } }
    /// I byte di un oggetto, sciolti.
    fn data(&self, n: u32) -> Vec<u8> {
        let Some((_, b)) = self.0.get(&n) else { return Vec::new() };
        if self.get(&Of(n), "Filter").name() != "FlateDecode" { return b.clone(); }
        let mut b = zlib::decompress(b, MAX).unwrap_or_default();
        let p = match self.get(&Of(n), "DecodeParms") { List(l) => l.first().cloned().unwrap_or(Nil), v => v };
        let or = |k: &str, d: usize| match self.get(&p, k) { Num(n) => n as usize, _ => d };
        let (kind, px) = (or("Predictor", 1), (or("Colors", 1) * or("BitsPerComponent", 8)).div_ceil(8));
        let row = (or("Columns", 1) * or("Colors", 1) * or("BitsPerComponent", 8)).div_ceil(8);
        if kind == 2 { for r in b.chunks_mut(row) { for i in px..r.len() { r[i] = r[i].wrapping_add(r[i - px]); } } }
        if kind < 10 { return b; }
        // Righe filtrate come nei PNG.
        let mut out: Vec<u8> = Vec::with_capacity(b.len());
        for r in b.chunks(row + 1) {
            let top = out.len();
            for (i, &x) in r[1..].iter().enumerate() {
                let old = |back: usize, up: usize| if i < back || top < up { 0 } else { out[top + i - back - up] as i32 };
                let (a, u, c) = (old(px, 0), old(0, row), old(px, row));
                let add = match r[0] { 1 => a, 2 => u, 3 => (a + u) / 2, 4 => { let (p, q, s) = ((u - c).abs(), (a - c).abs(), (a + u - 2 * c).abs()); if p <= q && p <= s { a } else if q <= s { u } else { c } } _ => 0 };
                out.push(x.wrapping_add(add as u8));
            }
        }
        out
    }
    /// Un'immagine: larga, alta, i punti già moltiplicati per quanto coprono.
    fn image(&self, x: &V) -> Option<(usize, usize, Vec<u32>)> {
        let &Of(n) = x else { return None };
        let (w, h) = (self.get(x, "Width").num() as usize, self.get(x, "Height").num() as usize);
        if w == 0 || h == 0 || w * h > MAX / 4 { return None; }
        let (w, h, mut v) = if self.get(x, "Filter").name() == "DCTDecode" { shots::read(&self.0.get(&n)?.1)? } else {
            let b = self.data(n);
            let k = b.len() / (w * h);
            if !matches!(k, 1 | 3 | 4) { return None; }
            (w, h, b.chunks_exact(k).take(w * h).map(|c| { let c = match k { 1 => [c[0]; 3], 3 => [c[0], c[1], c[2]], _ => [0, 1, 2].map(|i| 255 - (c[i] as u32 + c[3] as u32).min(255) as u8) }; 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32 }).collect())
        };
        if let Some((mw, mh, m)) = self.image(&self.link(x, "SMask")) { for (i, p) in v.iter_mut().enumerate() { let a = m[(i / w) * mh / h * mw + (i % w) * mw / w] & 255; let f = |s: u32| ((*p >> s & 255) * a + 127) / 255; *p = a << 24 | f(16) << 16 | f(8) << 8 | f(0); } }
        Some((w, h, v))
    }
}

/// Un colore dalle sue componenti; `tint`: un inchiostro solo, che scurisce.
fn color(v: &[f64], tint: bool) -> [f64; 3] { match v { [g] => [if tint { 1.0 - g } else { *g }; 3], [r, g, b] => [*r, *g, *b], [c, m, y, k] => [c, m, y].map(|x| (1.0 - x) * (1.0 - k)), _ => [0.0; 3] } }
unsafe fn draw(d: &Doc, code: &[u8], res: &V, c: Ref, deep: usize) {
    let mut r = Read(code, 0);
    let mut a: Vec<V> = Vec::new();
    // Colori e trasparenze, pieno e linea; il ritaglio che aspetta la fine del tracciato; dove si è.
    let (mut ink, mut old) = (([[0.0; 3]; 2], [1.0; 2], [false; 2]), Vec::new());
    let (mut cut, mut here) = (0, [0.0; 2]);
    while let Some(v) = r.next() {
        let Op(op) = v else { a.push(v); continue };
        let n: Vec<f64> = a.iter().map(V::num).collect();
        let g = |i: usize| n.get(i).copied().unwrap_or(0.0);
        let own = |k: &str| d.link(&d.get(res, k), a.last().map_or("", V::name));
        match &*op {
            "q" => { CGContextSaveGState(c); old.push(ink); } "Q" => if let Some(o) = old.pop() { CGContextRestoreGState(c); ink = o; }
            "cm" => CGContextConcatCTM(c, Affine { a: g(0), b: g(1), c: g(2), d: g(3), x: g(4), y: g(5) }),
            "m" => { CGContextMoveToPoint(c, g(0), g(1)); here = [g(0), g(1)]; } "l" => { CGContextAddLineToPoint(c, g(0), g(1)); here = [g(0), g(1)]; }
            "c" => { CGContextAddCurveToPoint(c, g(0), g(1), g(2), g(3), g(4), g(5)); here = [g(4), g(5)]; }
            "v" => { CGContextAddCurveToPoint(c, here[0], here[1], g(0), g(1), g(2), g(3)); here = [g(2), g(3)]; } "y" => { CGContextAddCurveToPoint(c, g(0), g(1), g(2), g(3), g(2), g(3)); here = [g(2), g(3)]; }
            "h" => CGContextClosePath(c), "re" => { CGContextAddRect(c, rect(g(0), g(1), g(2), g(3))); here = [g(0), g(1)]; }
            "W" => cut = 1, "W*" => cut = 2,
            "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n" => {
                if matches!(&*op, "s" | "b" | "b*") { CGContextClosePath(c); }
                let path = if cut > 0 { CGContextCopyPath(c) } else { 0 };
                let k = match &*op { "n" => -1, "S" | "s" => 2, "f" | "F" => 0, "f*" => 1, "B" | "b" => 3, _ => 4 };
                let ([f, l], [x, y], _) = ink;
                CGContextSetRGBFillColor(c, f[0], f[1], f[2], x); CGContextSetRGBStrokeColor(c, l[0], l[1], l[2], y);
                if k >= 0 { CGContextDrawPath(c, k); }
                CGContextBeginPath(c);
                if path != 0 { CGContextAddPath(c, path); objc_release(path); if cut == 1 { CGContextClip(c) } else { CGContextEOClip(c) } }
                cut = 0;
            }
            "w" => CGContextSetLineWidth(c, g(0)), "J" => CGContextSetLineCap(c, g(0) as i32), "j" => CGContextSetLineJoin(c, g(0) as i32), "M" => CGContextSetMiterLimit(c, g(0)),
            "d" => { let v = a.first().map_or(Vec::new(), V::nums); CGContextSetLineDash(c, g(1), v.as_ptr(), v.len()); }
            "g" | "rg" | "k" => { ink.0[0] = color(&n, false); ink.2[0] = false; } "G" | "RG" | "K" => { ink.0[1] = color(&n, false); ink.2[1] = false; }
            "cs" | "CS" => { let i = (op == "CS") as usize; ink.2[i] = d.at(&own("ColorSpace")).name() == "Separation"; ink.0[i] = [0.0; 3]; }
            "sc" | "scn" => ink.0[0] = color(&n, ink.2[0]), "SC" | "SCN" => ink.0[1] = color(&n, ink.2[1]),
            "gs" => { let s = own("ExtGState"); for (i, k) in ["ca", "CA"].into_iter().enumerate() { if let Num(v) = d.get(&s, k) { ink.1[i] = v; } } }
            "Do" => {
                let x = own("XObject");
                CGContextSaveGState(c);
                if d.get(&x, "Subtype").name() == "Form" { if let (Of(n), true) = (&x, deep < 8) {
                    let m = d.get(&x, "Matrix").nums();
                    if let [a, b, k, e, x, y] = m[..] { CGContextConcatCTM(c, Affine { a, b, c: k, d: e, x, y }); }
                    if let [x, y, z, w] = d.get(&x, "BBox").nums()[..] { CGContextClipToRect(c, rect(x, y, z - x, w - y)); }
                    let own = d.get(&x, "Resources");
                    CGContextSetAlpha(c, ink.1[0]);
                    draw(d, &d.data(*n), if own == Nil { res } else { &own }, c, deep + 1);
                } } else if let Some((w, h, v)) = d.image(&x) { let g = picture(w, h, v); CGContextSetAlpha(c, ink.1[0]); CGContextDrawImage(c, rect(0.0, 0.0, 1.0, 1.0), g); objc_release(g); }
                CGContextRestoreGState(c);
            }
            // Un'immagine scritta in mezzo ai comandi: si salta.
            "ID" => r.1 = find(code, b"EI", r.1).map_or(code.len(), |i| i + 2),
            _ => {}
        }
        a.clear();
    }
    for _ in old { CGContextRestoreGState(c); }
}
/// La prima pagina: quanto è grande e com'è.
pub unsafe fn page(b: &[u8]) -> Option<(Size, Ref)> {
    let d = Doc::new(b);
    let n = d.0.keys().copied().find(|n| d.get(&Of(*n), "Type").name() == "Page")?;
    let own = |k: &str| { let mut p = Of(n); for _ in 0..16 { let v = d.get(&p, k); if v != Nil { return v; } p = d.link(&p, "Parent"); } Nil };
    let &[x, y, z, w] = &[own("CropBox"), own("MediaBox")].iter().map(V::nums).find(|v| v.len() == 4)?[..] else { return None };
    let s = Size { w: z - x, h: w - y };
    if !(1.0..4096.0).contains(&s.w) || !(1.0..4096.0).contains(&s.h) { return None; }
    let c = sheet(core::ptr::null_mut(), libm::ceil(s.w * 2.0) as usize, libm::ceil(s.h * 2.0) as usize);
    CGContextScaleCTM(c, 2.0, 2.0);
    CGContextTranslateCTM(c, -x, -y);
    let all = match d.link(&Of(n), "Contents") { Of(k) if matches!(d.at(&Of(k)), List(_)) => d.at(&Of(k)), v => v };
    let code: Vec<u8> = match all { List(l) => l, v => alloc::vec![v] }.iter().flat_map(|v| { let mut b = if let Of(n) = v { d.data(*n) } else { Vec::new() }; b.push(b'\n'); b }).collect();
    draw(&d, &code, &own("Resources"), c, 0);
    let g = CGBitmapContextCreateImage(c);
    objc_release(c);
    Some((s, g))
}
