//! CoreText, `CGFont`, `NSFont` e i testi con gli attributi: tutti sopra gli stessi caratteri, quelli del sistema (`FONTS`) e quelli che un
//! programma porta con sé (TrueType). `NSFont` e `CTFont` sono lo stesso oggetto, e così i loro descrittori.
use crate::cf::{self, chars, data, list, made, names, string, Body::*, Range};
use crate::coll::{empty_map, field, keep, listed, listing};
use crate::found::{auto, real, words, Point, Rect, Size};
use crate::objc::*;
use crate::quartz::{self, ctx, inside, rect, sized, thing, Affine, CGFont, Path, Seg::*, SAME};
use crate::*;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

/// Dove il sistema li mette per i programmi (`desk/src/linux.rs`).
const FONTS: &str = "/usr/share/fonts/haiku";
/// Un file di caratteri: i byte restano per sempre, un programma ne usa pochi.
#[derive(Clone)] pub struct Face { f: ttf::Font<'static>, pub family: String, pub style: String, pub ps: String, weight: i64, slant: bool, mono: bool, at: String }
static mut FACES: Vec<Face> = Vec::new();

fn be(d: &[u8], o: usize) -> usize { d.get(o..o + 2).map_or(0, |b| (b[0] as usize) << 8 | b[1] as usize) }
/// Un nome del carattere: 1 famiglia, 2 stile, 6 nome per le stampanti; 16 e 17 se la famiglia ha molti pesi.
fn name(d: &[u8], id: usize) -> Option<String> {
    let t = ttf::table(d, b"name")?;
    let all = t + be(d, t + 4);
    (0..be(d, t + 2)).map(|i| t + 6 + i * 12).filter(|&r| be(d, r + 6) == id).find_map(|r| { let b = d.get(all + be(d, r + 10)..)?.get(..be(d, r + 8))?; match be(d, r) { 3 | 0 => Some(String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>())), _ => Some(b.iter().map(|&c| c as char).collect()) } })
}
pub fn open(b: Vec<u8>, at: &str) -> Option<Face> {
    let d: &'static [u8] = Box::leak(b.into_boxed_slice());
    let f = ttf::Font::parse(d)?;
    let family = name(d, 16).or_else(|| name(d, 1)).unwrap_or_else(|| "Senza nome".into());
    let style = name(d, 17).or_else(|| name(d, 2)).unwrap_or_else(|| "Regular".into());
    let os = ttf::table(d, b"OS/2").unwrap_or(d.len());
    let weight = match be(d, os + 4) { 0 => 400, w => w as i64 };
    // Il nostro neretto dice di essere «Regular» come l'altro: chi sceglie per nome prenderebbe l'ultimo dei due.
    let style = match weight { 700.. if style == "Regular" => "Bold".into(), 600.. if style == "Regular" => "Semibold".into(), _ => style };
    let post = ttf::table(d, b"post").unwrap_or(d.len());
    Some(Face { f, ps: name(d, 6).unwrap_or_else(|| [&*family, "-", &*style].concat().replace(' ', "")), slant: be(d, os + 62) & 1 != 0 || style.contains("Italic"), mono: d.get(post + 12..post + 16).is_some_and(|b| b != [0; 4]), family, style, weight, at: at.into() })
}
/// I caratteri del sistema, il primo quello solito.
pub unsafe fn faces() -> &'static mut Vec<Face> {
    let v = &mut *&raw mut FACES;
    if v.is_empty() {
        for n in ["inter", "interb", "mono", "serif", "hand"] { let p = [FONTS, "/", n, ".ttf"].concat(); if let Some(f) = folder::slurp(&p).ok().and_then(|b| open(b, &p)) { v.push(f); } }
        if v.is_empty() { say!("hmac: non trovo i caratteri in {FONTS}\n"); sys::quit(1); }
    }
    v
}
/// Il più vicino a un nome del Mac: quello stesso, o uno dello stesso genere.
unsafe fn choose(n: &str, bold: bool, slant: bool, mono: bool) -> Face {
    let v = faces();
    let n = n.to_lowercase();
    let near = |f: &&Face| (f.weight >= 600) as i32 * 2 + f.slant as i32;
    let want = bold as i32 * 2 + slant as i32;
    let best = |v: Vec<&Face>| v.iter().min_by_key(|f| (near(f) ^ want, f.weight.abs_diff(400))).map(|f| (*f).clone());
    if let Some(f) = v.iter().find(|f| f.ps.to_lowercase() == n) { return f.clone(); }
    if let Some(f) = best(v.iter().filter(|f| f.family.to_lowercase() == n).collect()) { return f; }
    let any = |l: &[&str]| l.iter().any(|x| n.contains(x));
    let i = if mono || any(&["menlo", "monaco", "courier", "mono", "consol"]) { 2 } else if any(&["times", "georgia", "palatino", "baskerville", "garamond", "newyork", "serif"]) && !n.contains("sans") { 3 } else if any(&["comic", "marker", "chalk", "noteworthy", "script"]) { 4 } else { (bold || any(&["bold", "semibold", "emphasized"])) as usize };
    v.get(i).unwrap_or(&v[0]).clone()
}
impl Face {
    pub fn em(&self) -> f64 { self.f.upem as f64 }
    pub fn gid(&self, c: u32) -> u16 { self.f.glyph_id(c) }
    pub fn adv(&self, g: u16) -> f64 { self.f.advance(g) as f64 }
    fn os(&self, o: usize) -> f64 { ttf::table(self.f.d, b"OS/2").map_or(0.0, |t| be(self.f.d, t + o) as i16 as f64) }
    fn table(&self, tag: u32) -> Option<&'static [u8]> { let (d, n) = (self.f.d, be(self.f.d, 4)); (0..n).map(|i| 12 + i * 16).find(|&r| d.get(r..r + 4) == Some(&tag.to_be_bytes()[..])).and_then(|r| d.get(((be(d, r + 8) << 16) | be(d, r + 10))..)?.get(..(be(d, r + 12) << 16) | be(d, r + 14))) }
    // Il disegno di una lettera, in misure del carattere, y in su.
    pub fn shape(&self, g: u16) -> Path {
        let mut o = Path::default();
        let Some(k) = self.f.glyph(g) else { return o };
        let mut from = 0;
        for &end in &k.ends[..k.nc] {
            if end < from || end >= k.n { break; }
            let v = &k.pts[from..=end];
            let n = v.len();
            let pt = |i: usize| (Point { x: v[i % n].x as f64, y: v[i % n].y as f64 }, v[i % n].on);
            let mid = |a: Point, b: Point| Point { x: (a.x + b.x) / 2.0, y: (a.y + b.y) / 2.0 };
            let first = (0..n).find(|&i| v[i].on);
            let start = first.map_or_else(|| mid(pt(0).0, pt(n - 1).0), |i| pt(i).0);
            o.0.push(M(start));
            let mut bend: Option<Point> = None;
            let (a, z) = first.map_or((0, n), |i| (i + 1, i + n));
            for (q, on) in (a..z).map(pt).chain([(start, true)]) {
                match (bend, on) { (Some(c), true) => o.0.push(Q(c, q)), (Some(c), false) => o.0.push(Q(c, mid(c, q))), (None, true) => o.0.push(L(q)), _ => {} }
                bend = (!on).then_some(q);
            }
            o.0.push(Z);
            from = end + 1;
        }
        o
    }
    fn weight(&self) -> f64 { [-0.8, -0.8, -0.6, -0.4, 0.0, 0.23, 0.3, 0.4, 0.56, 0.62][(self.weight / 100).clamp(0, 9) as usize] }
    fn traits(&self) -> i64 { self.slant as i64 | ((self.weight >= 600) as i64) << 1 | (self.mono as i64) << 10 }
    unsafe fn about(&self) -> Ref { let d = auto(empty_map()); for (k, v) in [(kCTFontSymbolicTrait, made(Int(self.traits(), 4))), (kCTFontWeightTrait, made(Real(self.weight(), 6))), (kCTFontSlantTrait, made(Real(if self.slant { 0.07 } else { 0.0 }, 6))), (kCTFontWidthTrait, made(Real(0.0, 6)))] { set(d, k, auto(v)); } d }
}
pub unsafe fn set(d: Ref, k: &'static cf::Fixed, v: Ref) { cf::CFDictionarySetValue(d, k as *const _ as Ref, v) }
pub unsafe fn get(d: Ref, k: &'static cf::Fixed) -> Ref { if d == 0 { 0 } else { cf::CFDictionaryGetValue(d, k as *const _ as Ref) } }

names! {
    kCTFontNameAttribute "NSFontNameAttribute"; NSFontNameAttribute "NSFontNameAttribute"; kCTFontFamilyNameAttribute "NSFontFamilyAttribute"; NSFontFamilyAttribute "NSFontFamilyAttribute"; kCTFontStyleNameAttribute "NSFontFaceAttribute"; NSFontFaceAttribute "NSFontFaceAttribute"; kCTFontDisplayNameAttribute "NSFontVisibleNameAttribute"; NSFontVisibleNameAttribute "NSFontVisibleNameAttribute";
    kCTFontSizeAttribute "NSFontSizeAttribute"; NSFontSizeAttribute "NSFontSizeAttribute"; kCTFontTraitsAttribute "NSCTFontTraitsAttribute"; NSFontTraitsAttribute "NSCTFontTraitsAttribute"; kCTFontURLAttribute "NSCTFontFileURLAttribute"; kCTFontMatrixAttribute "NSCTFontMatrixAttribute"; NSFontMatrixAttribute "NSCTFontMatrixAttribute"; kCTFontLanguagesAttribute "NSCTFontLanguagesAttribute";
    kCTFontCharacterSetAttribute "NSCTFontCharacterSetAttribute"; NSFontCharacterSetAttribute "NSCTFontCharacterSetAttribute"; kCTFontCascadeListAttribute "NSCTFontCascadeListAttribute"; NSFontCascadeListAttribute "NSCTFontCascadeListAttribute"; kCTFontSymbolicTrait "NSCTFontSymbolicTrait"; NSFontSymbolicTrait "NSCTFontSymbolicTrait"; kCTFontWeightTrait "NSCTFontWeightTrait"; NSFontWeightTrait "NSCTFontWeightTrait";
    kCTFontSlantTrait "NSCTFontSlantTrait"; NSFontSlantTrait "NSCTFontSlantTrait"; kCTFontWidthTrait "NSCTFontProportionTrait"; NSFontWidthTrait "NSCTFontProportionTrait"; kCTFontAttributeName "NSFont"; NSFontAttributeName "NSFont"; kCTForegroundColorAttributeName "CTForegroundColor"; NSForegroundColorAttributeName "NSColor"; NSParagraphStyleAttributeName "NSParagraphStyle"; kCTParagraphStyleAttributeName "NSParagraphStyle"; kCTKernAttributeName "NSKern"; NSKernAttributeName "NSKern"; NSUnderlineStyleAttributeName "NSUnderline"; kCTUnderlineStyleAttributeName "NSUnderline"; NSBackgroundColorAttributeName "NSBackgroundColor";
}
data! { NSFontWeightUltraLight: f64 = -0.8; NSFontWeightThin: f64 = -0.6; NSFontWeightLight: f64 = -0.4; NSFontWeightRegular: f64 = 0.0; NSFontWeightMedium: f64 = 0.23; NSFontWeightSemibold: f64 = 0.3; NSFontWeightBold: f64 = 0.4; NSFontWeightHeavy: f64 = 0.56; NSFontWeightBlack: f64 = 0.62; NSFontIdentityMatrix: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]; }

/// Chi apre per nome un carattere di ogni Mac («/System/Library/Fonts/HelveticaNeue.dfont») trova il nostro più vicino.
pub unsafe fn stand_in(p: &str) -> Option<String> {
    let n = p.strip_prefix("/System").unwrap_or(p).strip_prefix("/Library/Fonts/")?;
    Some(choose(n.rsplit('/').next()?.split('.').next()?, false, false, false).at).filter(|p| !p.is_empty()).map(|p| p + "\0")
}
/// Un carattere con la sua misura.
pub struct Font { pub face: Face, pub size: f64, m: Affine, graph: Ref }
/// Come lo si chiede: gli attributi, e il carattere se già si sa.
pub struct Desc { attrs: Ref, face: Option<Face> }
impl Drop for Font { fn drop(&mut self) { unsafe { objc_release(self.graph) } } }
impl Drop for Desc { fn drop(&mut self) { unsafe { objc_release(self.attrs) } } }
pub unsafe fn font(face: Face, size: f64) -> Ref { thing(&NSFont, Font { face, size: if size <= 0.0 { 12.0 } else { size }, m: SAME, graph: 0 }) }
/// Il carattere di un oggetto; se non lo è, quello solito.
pub unsafe fn of<'a>(r: Ref) -> &'a mut Font { static mut USUAL: Ref = 0; match inside::<Font>(r, &NSFont) { Some(f) => f, None => { if USUAL == 0 { USUAL = font(faces()[0].clone(), 13.0); } &mut *(field(USUAL, 1) as *mut Font) } } }
unsafe fn desc(attrs: Ref, face: Option<Face>) -> Ref { thing(&NSFontDescriptor, Desc { attrs: if attrs == 0 { empty_map() } else { send!(attrs, "mutableCopy") }, face }) }
unsafe fn found(d: Ref) -> Face {
    let Some(d) = inside::<Desc>(d, &NSFontDescriptor) else { return faces()[0].clone() };
    let t = get(d.attrs, kCTFontTraitsAttribute);
    let (bits, w) = (real(get(t, kCTFontSymbolicTrait)) as i64, get(t, kCTFontWeightTrait));
    let style = get(d.attrs, kCTFontStyleNameAttribute);
    let style = if style == 0 { String::new() } else { string(style) };
    if let Some(f) = &d.face { return if bits != 0 && bits & 3 != f.traits() & 3 { choose(&f.family, bits & 2 != 0, bits & 1 != 0, false) } else { f.clone() }; }
    let n = [kCTFontNameAttribute, kCTFontFamilyNameAttribute, kCTFontDisplayNameAttribute].into_iter().map(|k| get(d.attrs, k)).find(|v| *v != 0).map_or(String::new(), |v| string(v));
    choose(&n, bits & 2 != 0 || w != 0 && real(w) >= 0.3 || style.contains("Bold"), bits & 1 != 0 || style.contains("Italic"), bits & 0x400 != 0)
}
unsafe fn attr(f: &Face, size: Option<f64>, k: Ref) -> Ref {
    let t = string(k);
    auto(match &*t { "NSFontNameAttribute" => cf::new(&f.ps), "NSFontFamilyAttribute" => cf::new(&f.family), "NSFontFaceAttribute" => cf::new(&f.style), "NSFontVisibleNameAttribute" => cf::new(&[&*f.family, " ", &*f.style].concat()), "NSFontSizeAttribute" => match size { Some(s) => made(Real(s, 6)), None => 0 }, "NSCTFontTraitsAttribute" => objc_retain(f.about()),
        "NSCTFontFileURLAttribute" => if f.at.is_empty() { 0 } else { cf::file_url(f.at.as_bytes(), false) }, "NSCTFontLanguagesAttribute" => listed(["it", "en", "fr", "de", "es", "pt"].iter().map(|l| cf::new(l)).collect()), "NSCTFontCharacterSetAttribute" => { let s = send!(&raw const found::NSMutableCharacterSet as Ref, "new"); for c in (32..0x3000u32).chain(0xFB00..0xFB10) { if f.gid(c) != 0 { send!(s, "addCharactersInRange:", Range { at: c as isize, n: 1 } => ()); } } s } _ => 0 })
}
/// Quanto è alta la riga sopra e sotto, e lo spazio fra due.
impl Font {
    fn k(&self) -> f64 { self.size / self.face.em() }
    pub fn asc(&self) -> f64 { self.face.f.ascender as f64 * self.k() }
    pub fn desc(&self) -> f64 { -self.face.f.descender as f64 * self.k() }
    pub fn gap(&self) -> f64 { self.face.f.line_gap as f64 * self.k() }
    fn frame(&self) -> Rect { let (h, k) = (ttf::table(self.face.f.d, b"head").unwrap_or(0), self.k()); let g = |o: usize| be(self.face.f.d, h + o) as i16 as f64 * k; rect(g(36), g(38), g(40) - g(36), g(42) - g(38)) }
    fn ink(&self, g: u16) -> Rect { let r = self.face.shape(g).frame(); if r.null() { rect(0.0, 0.0, 0.0, 0.0) } else { sized(self.k(), self.k()).then(self.m).frame(r) } }
    fn x(&self) -> f64 { match self.face.os(86) { 0.0 => self.asc() * 0.56, v => v * self.k() } }
    fn cap(&self) -> f64 { match self.face.os(88) { 0.0 => self.asc() * 0.76, v => v * self.k() } }
    fn under(&self) -> (f64, f64) { let p = ttf::table(self.face.f.d, b"post").unwrap_or(usize::MAX - 99); (be(self.face.f.d, p + 8) as i16 as f64 * self.k(), be(self.face.f.d, p + 10) as i16 as f64 * self.k()) }
}
/// Una riga di testo già messa in fila: lettere dello stesso carattere, ognuna col suo posto.
pub struct Run { pub font: Ref, pub attrs: Ref, pub g: Vec<u16>, pub at: Vec<Point>, pub by: Vec<Size>, pub from: Vec<isize>, pub range: Range }
#[derive(Default)] pub struct Line { runs: Vec<Ref>, pub w: f64, pub asc: f64, pub desc: f64, gap: f64, range: (isize, isize), blank: f64 }
impl Drop for Run { fn drop(&mut self) { unsafe { objc_release(self.font); objc_release(self.attrs); } } }
impl Drop for Line { fn drop(&mut self) { for &r in &self.runs { unsafe { objc_release(r) } } } }
class! { CTRun: NSObject, 1 dies quartz::gone::<Run>; }
class! { CTLine: NSObject, 1 dies quartz::gone::<Line>; }
class! { CTTypesetter: NSObject, 1; }
/// Il carattere che ha la lettera `c`: quello chiesto, se no il primo del sistema che ce l'ha.
unsafe fn who(f: Ref, c: u32) -> Ref { let o = of(f); if o.face.gid(c) != 0 { return objc_retain(f); } match faces().iter().find(|k| k.gid(c) != 0) { Some(k) => font(k.clone(), o.size), None => objc_retain(f) } }
/// Mette in fila un testo (`from` è dove comincia nel testo intero).
unsafe fn lay(l: &mut Line, t: &[u16], from: usize, f: Ref, attrs: Ref) {
    let f = if inside::<Font>(f, &NSFont).is_some() { f } else { auto(font(faces()[0].clone(), 12.0)) };
    let kern = real(get(attrs, kCTKernAttributeName));
    let mut i = 0;
    while i < t.len() {
        let c = char::decode_utf16(t[i..].iter().copied()).next().and_then(|c| c.ok()).map_or(0xFFFD, |c| c as u32);
        let n = if c > 0xFFFF { 2 } else { 1 };
        // I segni di controllo non si vedono.
        let blank = c < 32 || c == 0x200B || c == 0xFE0F;
        let w = if blank { objc_retain(f) } else { who(f, c) };
        let k = of(w);
        let same = l.runs.last().and_then(|&r| inside::<Run>(r, &CTRun)).is_some_and(|r| r.attrs == attrs && (r.font == w || of(r.font).face.ps == k.face.ps && of(r.font).size == k.size));
        if !same { l.runs.push(thing(&CTRun, Run { font: objc_retain(w), attrs: objc_retain(attrs), g: Vec::new(), at: Vec::new(), by: Vec::new(), from: Vec::new(), range: Range { at: (from + i) as isize, n: 0 } })); (l.asc, l.desc, l.gap) = (l.asc.max(k.asc()), l.desc.max(k.desc()), l.gap.max(k.gap())); }
        if let Some(r) = l.runs.last().and_then(|&r| inside::<Run>(r, &CTRun)) {
            let g = if blank { k.face.gid(32) } else { k.face.gid(c) };
            let by = if blank { 0.0 } else { k.face.adv(g) * k.k() + kern };
            r.g.push(g); r.at.push(Point { x: l.w, y: 0.0 }); r.by.push(Size { w: by, h: 0.0 }); r.from.push((from + i) as isize);
            r.range.n += n as isize;
            l.w += by;
            l.blank = if matches!(c, 9..=13 | 32) { l.blank + by } else { 0.0 };
        }
        objc_release(w);
        i += n;
    }
    l.range = (l.range.0, l.range.1 + t.len() as isize);
}
impl Line {
    pub fn span(&self) -> (usize, usize) { (self.range.0 as usize, (self.range.0 + self.range.1) as usize) }
    /// Dove comincia la lettera `i`, e la lettera più vicina a `x`.
    pub unsafe fn x(&self, i: isize) -> f64 { self.runs.iter().filter_map(|&r| inside::<Run>(r, &CTRun)).flat_map(|r| r.from.iter().zip(&r.at)).find(|e| *e.0 >= i).map_or(self.w, |e| e.1.x) }
    pub unsafe fn near(&self, x: f64) -> isize { for r in self.runs.iter().filter_map(|&r| inside::<Run>(r, &CTRun)) { for i in 0..r.g.len() { if x < r.at[i].x + r.by[i].w / 2.0 { return r.from[i]; } } } self.range.0 + self.range.1 }
}
pub unsafe fn plain(t: &[u16], f: Ref) -> Line { let mut l = Line::default(); lay(&mut l, t, 0, f, 0); l }
pub unsafe fn wide(t: &str, f: Ref) -> f64 { plain(&t.encode_utf16().collect::<Vec<_>>(), f).w }
/// La disegna con la linea di base in `at`; ogni pezzo col suo colore, se ne ha uno.
pub unsafe fn show(l: &Line, c: Ref, at: Point) {
    let Some(c) = ctx(c) else { return };
    for &r in &l.runs {
        let Some(r) = inside::<Run>(r, &CTRun) else { continue };
        let k = get(r.attrs, kCTForegroundColorAttributeName);
        let k = if k != 0 { k } else { match get(r.attrs, NSForegroundColorAttributeName) { 0 => 0, k => send!(k, "CGColor") } };
        if k != 0 { c.save(); c.color(quartz::shade(k)); }
        let f = of(r.font);
        c.glyphs(&f.face, f.size, &r.g, |i| Point { x: r.at[i].x + at.x, y: r.at[i].y + at.y });
        if k != 0 { c.back(); }
    }
}
/// Una scritta sola, in un colore.
pub unsafe fn write(c: Ref, t: &str, f: Ref, x: f64, y: f64) { show(&plain(&t.encode_utf16().collect::<Vec<_>>(), f), c, Point { x, y }) }
unsafe fn line_of(s: Ref, from: usize, n: usize) -> Line {
    let mut l = Line::default();
    l.range.0 = from as isize;
    let (t, all) = (chars(send!(s, "string")), rows(s));
    let mut a = 0;
    for (z, d) in all { let (b, e) = (a.max(from), z.min(from + n)); if b < e { lay(&mut l, &t[b..e], b, get(d, kCTFontAttributeName), d); } a = z; }
    l
}
unsafe fn kid<'a>(l: Ref) -> &'a mut Line { static mut NONE: Line = Line { runs: Vec::new(), w: 0.0, asc: 0.0, desc: 0.0, gap: 0.0, range: (0, 0), blank: 0.0 }; inside(l, &CTLine).unwrap_or(&mut *&raw mut NONE) }
fn some<T: Copy>(v: &[T], r: Range, to: *mut T) { let a = (r.at.max(0) as usize).min(v.len()); let n = if r.n <= 0 { v.len() - a } else { (r.n as usize).min(v.len() - a) }; unsafe { core::ptr::copy_nonoverlapping(v[a..].as_ptr(), to, n) } }

macro_rules! put { ($p:expr, $v:expr) => { if !$p.is_null() { *$p = $v; } } }
c! {
    fn CTGetCoreTextVersion() -> u32 { 0x000C_0000 }
    fn CTFontGetTypeID() -> usize { 280 } fn CTFontDescriptorGetTypeID() -> usize { 281 } fn CTLineGetTypeID() -> usize { 282 } fn CTRunGetTypeID() -> usize { 283 }
    fn CTFontCreateWithName(n: Ref, s: f64, m: *const Affine) -> Ref { with(font(choose(&string(n), false, false, false), s), m) }
    fn CTFontCreateWithNameAndOptions(n: Ref, s: f64, m: *const Affine, _o: usize) -> Ref { CTFontCreateWithName(n, s, m) }
    fn CTFontCreateWithFontDescriptor(d: Ref, s: f64, m: *const Affine) -> Ref { let k = inside::<Desc>(d, &NSFontDescriptor).map_or(0, |d| get(d.attrs, kCTFontSizeAttribute)); with(font(found(d), if s > 0.0 { s } else { real(k) }), m) }
    fn CTFontCreateWithFontDescriptorAndOptions(d: Ref, s: f64, m: *const Affine, _o: usize) -> Ref { CTFontCreateWithFontDescriptor(d, s, m) }
    fn CTFontCreateWithGraphicsFont(g: Ref, s: f64, m: *const Affine, _d: Ref) -> Ref { let f = inside::<Face>(g, &CGFont).cloned().unwrap_or_else(|| faces()[0].clone()); with(font(f, s), m) }
    // Quali sono: 1 a spaziatura fissa, 3 grassetto, 4 e 5 piccoli, 6 e 7 minuscoli, 8 e 9 viste, 12 menu, 16 bottoni, 26 suggerimenti.
    fn CTFontCreateUIFontForLanguage(k: u32, s: f64, _l: Ref) -> Ref { let v = faces(); let i = match k { 1 => 2, 3 | 5 | 7 | 9 => 1, _ => 0 }; let s = if s > 0.0 { s } else { match k { 4 | 5 | 26 => 11.0, 6 | 7 => 9.0, 0 | 1 | 10 => 12.0, 12..=15 => 14.0, _ => 13.0 } }; font(v.get(i).unwrap_or(&v[0]).clone(), s) }
    fn CTFontCreateCopyWithAttributes(f: Ref, s: f64, m: *const Affine, d: Ref) -> Ref { let o = of(f); let t = inside::<Desc>(d, &NSFontDescriptor).map_or(0, |d| get(get(d.attrs, kCTFontTraitsAttribute), kCTFontSymbolicTrait)); let k = if t != 0 { choose(&o.face.family, real(t) as i64 & 2 != 0, real(t) as i64 & 1 != 0, false) } else { o.face.clone() }; with(font(k, if s > 0.0 { s } else { o.size }), m) }
    fn CTFontCreateCopyWithSymbolicTraits(f: Ref, s: f64, m: *const Affine, v: u32, mask: u32) -> Ref { let o = of(f); let t = o.face.traits() as u32 & !mask | v & mask; with(font(choose(&o.face.family, t & 2 != 0, t & 1 != 0, false), if s > 0.0 { s } else { o.size }), m) }
    fn CTFontCreateCopyWithFamily(f: Ref, s: f64, m: *const Affine, n: Ref) -> Ref { with(font(choose(&string(n), of(f).face.weight >= 600, of(f).face.slant, false), if s > 0.0 { s } else { of(f).size }), m) }
    fn CTFontCreateForString(f: Ref, t: Ref, r: Range) -> Ref { let t = chars(t); let c = cf::part(&t, r); let c = char::decode_utf16(c.iter().copied()).next().and_then(|c| c.ok()).map_or(32, |c| c as u32); who(f, c) }
    fn CTFontCopyFontDescriptor(f: Ref) -> Ref { let o = of(f); let d = auto(empty_map()); set(d, kCTFontNameAttribute, words(&o.face.ps)); set(d, kCTFontSizeAttribute, auto(made(Real(o.size, 6)))); desc(d, Some(o.face.clone())) }
    fn CTFontCopyAttribute(f: Ref, k: Ref) -> Ref { objc_retain(attr(&of(f).face, Some(of(f).size), k)) }
    fn CTFontGetSize(f: Ref) -> f64 { of(f).size } fn CTFontGetMatrix(f: Ref) -> Affine { of(f).m } fn CTFontGetSymbolicTraits(f: Ref) -> u32 { of(f).face.traits() as u32 } fn CTFontCopyTraits(f: Ref) -> Ref { objc_retain(of(f).face.about()) }
    fn CTFontCopyPostScriptName(f: Ref) -> Ref { cf::new(&of(f).face.ps) } fn CTFontCopyFamilyName(f: Ref) -> Ref { cf::new(&of(f).face.family) } fn CTFontCopyFullName(f: Ref) -> Ref { CTFontCopyDisplayName(f) } fn CTFontCopyDisplayName(f: Ref) -> Ref { let k = &of(f).face; cf::new(&[&*k.family, " ", &*k.style].concat()) }
    fn CTFontCopyName(f: Ref, k: Ref) -> Ref { let (o, k) = (&of(f).face, string(k)); let k = &*k; if k.contains("PostScript") { return cf::new(&o.ps); } if k.contains("Family") { return cf::new(&o.family); } if k.contains("Style") || k.contains("SubFamily") { return cf::new(&o.style); } if k.contains("Full") || k.contains("Unique") { return CTFontCopyDisplayName(f); } if k.contains("Copyright") { name(o.f.d, 0) } else if k.contains("Version") { name(o.f.d, 5) } else { None }.map_or(0, |t| cf::new(&t)) }
    fn CTFontGetAscent(f: Ref) -> f64 { of(f).asc() } fn CTFontGetDescent(f: Ref) -> f64 { of(f).desc() } fn CTFontGetLeading(f: Ref) -> f64 { of(f).gap() } fn CTFontGetUnitsPerEm(f: Ref) -> u32 { of(f).face.em() as u32 } fn CTFontGetXHeight(f: Ref) -> f64 { of(f).x() } fn CTFontGetCapHeight(f: Ref) -> f64 { of(f).cap() } fn CTFontGetSlantAngle(f: Ref) -> f64 { if of(f).face.slant { -12.0 } else { 0.0 } }
    fn CTFontGetUnderlinePosition(f: Ref) -> f64 { of(f).under().0 } fn CTFontGetUnderlineThickness(f: Ref) -> f64 { of(f).under().1 } fn CTFontGetBoundingBox(f: Ref) -> Rect { of(f).frame() } fn CTFontGetGlyphCount(f: Ref) -> isize { ttf::table(of(f).face.f.d, b"maxp").map_or(0, |t| be(of(f).face.f.d, t + 4) as isize) } fn CTFontGetStringEncoding(_f: Ref) -> u32 { 0 }
    fn CTFontGetGlyphsForCharacters(f: Ref, t: *const u16, g: *mut u16, n: isize) -> bool {
        let (k, t) = (&of(f).face, core::slice::from_raw_parts(t, n.max(0) as usize));
        let (mut all, mut i) = (true, 0);
        // Una lettera in due pezzi dà un disegno solo: il secondo posto è zero.
        while i < t.len() { let c = char::decode_utf16(t[i..].iter().copied()).next().and_then(|c| c.ok()).map_or(0xFFFD, |c| c as u32); let v = k.gid(c); *g.add(i) = v; all &= v != 0; i += 1; if c > 0xFFFF { *g.add(i) = 0; i += 1; } }
        all
    }
    fn CTFontGetGlyphWithName(_f: Ref, _n: Ref) -> u16 { 0 }
    fn CTFontGetAdvancesForGlyphs(f: Ref, _o: u32, g: *const u16, to: *mut Size, n: isize) -> f64 { let o = of(f); (0..n.max(0) as usize).map(|i| { let w = o.face.adv(*g.add(i)) * o.k(); put!(to.wrapping_add(i * !to.is_null() as usize), Size { w, h: 0.0 }); w }).sum() }
    fn CTFontGetBoundingRectsForGlyphs(f: Ref, _o: u32, g: *const u16, to: *mut Rect, n: isize) -> Rect { let o = of(f); let mut all = quartz::NONE; for i in 0..n.max(0) as usize { let r = o.ink(*g.add(i)); if !to.is_null() { *to.add(i) = r; } if !r.void() { all = all.all(r); } } if all.null() { rect(0.0, 0.0, 0.0, 0.0) } else { all } }
    fn CTFontGetOpticalBoundsForGlyphs(f: Ref, g: *const u16, to: *mut Rect, n: isize, _o: usize) -> Rect { CTFontGetBoundingRectsForGlyphs(f, 0, g, to, n) }
    fn CTFontCreatePathForGlyph(f: Ref, g: u16, m: *const Affine) -> Ref { let o = of(f); let q = o.face.shape(g); if q.0.is_empty() { return 0; } thing(&quartz::CGPath, q.through(sized(o.k(), o.k()).then(o.m).then(if m.is_null() { SAME } else { *m }))) }
    fn CTFontDrawGlyphs(f: Ref, g: *const u16, at: *const Point, n: usize, c: Ref) { if let Some(c) = ctx(c) { let o = of(f); c.glyphs(&o.face, o.size, core::slice::from_raw_parts(g, n), |i| *at.add(i)); } }
    fn CTFontCopyTable(f: Ref, tag: u32, _o: u32) -> Ref { of(f).face.table(tag).map_or(0, |b| made(Data(b.to_vec()))) }
    fn CTFontCopyAvailableTables(f: Ref, _o: u32) -> Ref { let d = of(f).face.f.d; made(List((0..be(d, 4)).map(|i| ((be(d, 12 + i * 16)) << 16) | be(d, 14 + i * 16)).collect(), cf::Keep::default())) }
    fn CTFontCopyGraphicsFont(f: Ref, d: *mut Ref) -> Ref { put!(d, CTFontCopyFontDescriptor(f)); let o = of(f); if o.graph == 0 { o.graph = thing(&CGFont, o.face.clone()); } objc_retain(o.graph) }
    fn CTFontCopyCharacterSet(f: Ref) -> Ref { objc_retain(attr(&of(f).face, None, cf_name(kCTFontCharacterSetAttribute))) } fn CTFontCopySupportedLanguages(f: Ref) -> Ref { objc_retain(attr(&of(f).face, None, cf_name(kCTFontLanguagesAttribute))) } fn CTFontCopyFeatures(_f: Ref) -> Ref { 0 } fn CTFontCopyFeatureSettings(_f: Ref) -> Ref { 0 } fn CTFontCopyVariationAxes(_f: Ref) -> Ref { 0 } fn CTFontCopyVariation(_f: Ref) -> Ref { 0 }
    // Chi chiamare quando una lettera manca: gli altri caratteri del sistema.
    fn CTFontCopyDefaultCascadeListForLanguages(f: Ref, _l: Ref) -> Ref { let me = &of(f).face.ps; listed(faces().iter().filter(|k| k.ps != *me).map(|k| desc_of(k)).collect()) }

    fn CTFontDescriptorCreateWithAttributes(d: Ref) -> Ref { desc(d, None) }
    fn CTFontDescriptorCreateWithNameAndSize(n: Ref, s: f64) -> Ref { let d = auto(empty_map()); set(d, kCTFontNameAttribute, n); if s > 0.0 { set(d, kCTFontSizeAttribute, auto(made(Real(s, 6)))); } desc(d, None) }
    fn CTFontDescriptorCreateCopyWithAttributes(o: Ref, d: Ref) -> Ref { let Some(k) = inside::<Desc>(o, &NSFontDescriptor) else { return desc(d, None) }; let n = desc(k.attrs, k.face.clone()); if let Some(n) = inside::<Desc>(n, &NSFontDescriptor) { send!(n.attrs, "addEntriesFromDictionary:", d); if get(d, kCTFontNameAttribute) != 0 || get(d, kCTFontFamilyNameAttribute) != 0 { n.face = None; } } n }
    fn CTFontDescriptorCreateCopyWithSymbolicTraits(o: Ref, v: u32, mask: u32) -> Ref { let f = found(o); let t = f.traits() as u32 & !mask | v & mask; desc(0, Some(choose(&f.family, t & 2 != 0, t & 1 != 0, false))) }
    fn CTFontDescriptorCreateMatchingFontDescriptor(d: Ref, _k: Ref) -> Ref { objc_retain(list(auto(CTFontDescriptorCreateMatchingFontDescriptors(d, 0))).0.first().copied().unwrap_or(0)) }
    // Tutti quelli che hanno gli attributi chiesti; nessuno, se il nome non c'è.
    fn CTFontDescriptorCreateMatchingFontDescriptors(d: Ref, _k: Ref) -> Ref {
        let Some(o) = inside::<Desc>(d, &NSFontDescriptor) else { return 0 };
        if let Some(f) = &o.face { return listed([desc_of(f)].into()); }
        let ask = |k| { let v = get(o.attrs, k); (v != 0).then(|| string(v).to_lowercase()) };
        let (n, m, s) = (ask(kCTFontNameAttribute), ask(kCTFontFamilyNameAttribute), ask(kCTFontStyleNameAttribute));
        // Le famiglie che ogni Mac ha: qui risponde la nostra che le sostituisce.
        const ALWAYS: [&str; 13] = ["helvetica neue", "helvetica", "arial", "lucida grande", "geneva", "verdana", "tahoma", "menlo", "monaco", "courier", "courier new", "times", "times new roman"];
        let m = m.map(|m| if ALWAYS.contains(&&*m) { choose(&m, false, false, false).family.to_lowercase() } else { m });
        let v: Vec<Ref> = faces().iter().filter(|f| n.as_ref().is_none_or(|n| f.ps.to_lowercase() == *n) && m.as_ref().is_none_or(|m| f.family.to_lowercase() == *m) && s.as_ref().is_none_or(|s| f.style.to_lowercase() == *s)).map(|f| desc_of(f)).collect();
        if v.is_empty() { 0 } else { listed(v) }
    }
    // Una raccolta è l'elenco di quello che si cerca.
    fn CTFontCollectionCreateWithFontDescriptors(v: Ref, _o: Ref) -> Ref { if v == 0 { listed(Vec::new()) } else { objc_retain(v) } } fn CTFontCollectionCreateFromAvailableFonts(_o: Ref) -> Ref { listed(faces().iter().map(|f| desc_of(f)).collect()) }
    fn CTFontCollectionCreateMatchingFontDescriptors(c: Ref) -> Ref { listed(list(c).0.iter().flat_map(|&d| list(auto(CTFontDescriptorCreateMatchingFontDescriptors(d, 0))).0.iter().map(|&k| objc_retain(k)).collect::<Vec<_>>()).collect()) }
    fn CTFontGetVerticalTranslationsForGlyphs(_f: Ref, _g: usize, out: *mut Size, n: usize) { for i in 0..n { out.add(i).write(Size { w: 0.0, h: 0.0 }); } }
    fn CTFontDescriptorCopyAttribute(d: Ref, k: Ref) -> Ref { let Some(o) = inside::<Desc>(d, &NSFontDescriptor) else { return 0 }; let v = cf::CFDictionaryGetValue(o.attrs, k); if v != 0 { return objc_retain(v); } objc_retain(attr(&found(d), None, k)) }
    fn CTFontDescriptorCopyLocalizedAttribute(d: Ref, k: Ref, l: *mut Ref) -> Ref { put!(l, 0); CTFontDescriptorCopyAttribute(d, k) }
    fn CTFontDescriptorCopyAttributes(d: Ref) -> Ref { inside::<Desc>(d, &NSFontDescriptor).map_or(0, |o| send!(o.attrs, "copy")) }
    fn CTFontManagerCopyAvailableFontFamilyNames() -> Ref { let mut v: Vec<&str> = faces().iter().map(|f| &*f.family).collect(); v.sort(); v.dedup(); listed(v.into_iter().map(cf::new).collect()) }
    fn CTFontManagerCopyAvailablePostScriptNames() -> Ref { listed(faces().iter().map(|f| cf::new(&f.ps)).collect()) } fn CTFontManagerCopyAvailableFontURLs() -> Ref { listed(faces().iter().filter(|f| !f.at.is_empty()).map(|f| cf::file_url(f.at.as_bytes(), false)).collect()) }
    fn CTFontManagerCreateFontDescriptorFromData(d: Ref) -> Ref { open(data(d).clone(), "").map_or(0, |f| desc_of(&f)) } fn CTFontManagerCreateFontDescriptorsFromData(d: Ref) -> Ref { listed(open(data(d).clone(), "").iter().map(|f| desc_of(f)).collect()) }
    fn CTFontManagerCreateFontDescriptorsFromURL(u: Ref) -> Ref { file(u).map_or(0, |f| listed([desc_of(&f)].into())) }
    fn CTFontManagerRegisterFontsForURL(u: Ref, _s: u32, e: *mut Ref) -> bool { put!(e, 0); match file(u) { Some(f) => { faces().push(f); true } None => false } } fn CTFontManagerUnregisterFontsForURL(u: Ref, _s: u32, e: *mut Ref) -> bool { put!(e, 0); let p = String::from_utf8_lossy(&cf::path(u)).into_owned(); faces().retain(|f| f.at != p); true }
    fn CTFontManagerRegisterGraphicsFont(g: Ref, e: *mut Ref) -> bool { put!(e, 0); inside::<Face>(g, &CGFont).map(|f| faces().push(f.clone())).is_some() } fn CTFontManagerUnregisterGraphicsFont(g: Ref, e: *mut Ref) -> bool { put!(e, 0); if let Some(g) = inside::<Face>(g, &CGFont) { faces().retain(|f| f.ps != g.ps); } true } fn CTFontManagerIsSupportedFont(_u: Ref) -> bool { true }

    fn CGFontCreateWithDataProvider(p: Ref) -> Ref { inside::<quartz::Bytes>(p, &quartz::CGDataProvider).and_then(|b| open(b.all().to_vec(), "")).map_or(0, |f| thing(&CGFont, f)) } fn CGFontCreateWithFontName(n: Ref) -> Ref { thing(&CGFont, choose(&string(n), false, false, false)) }
    fn CGFontCopyPostScriptName(g: Ref) -> Ref { inside::<Face>(g, &CGFont).map_or(0, |f| cf::new(&f.ps)) } fn CGFontCopyFullName(g: Ref) -> Ref { inside::<Face>(g, &CGFont).map_or(0, |f| cf::new(&[&*f.family, " ", &*f.style].concat())) } fn CGFontCopyTableForTag(g: Ref, t: u32) -> Ref { inside::<Face>(g, &CGFont).and_then(|f| f.table(t)).map_or(0, |b| made(Data(b.to_vec()))) } fn CGFontCopyTableTags(g: Ref) -> Ref { let f = auto(CTFontCreateWithGraphicsFont(g, 0.0, core::ptr::null(), 0)); CTFontCopyAvailableTables(f, 0) }
    fn CGFontGetUnitsPerEm(g: Ref) -> i32 { inside::<Face>(g, &CGFont).map_or(1000, |f| f.em() as i32) } fn CGFontGetAscent(g: Ref) -> i32 { inside::<Face>(g, &CGFont).map_or(0, |f| f.f.ascender) } fn CGFontGetDescent(g: Ref) -> i32 { inside::<Face>(g, &CGFont).map_or(0, |f| f.f.descender) } fn CGFontGetNumberOfGlyphs(g: Ref) -> usize { inside::<Face>(g, &CGFont).and_then(|f| ttf::table(f.f.d, b"maxp").map(|t| be(f.f.d, t + 4))).unwrap_or(0) } fn CGFontGetGlyphWithGlyphName(_g: Ref, _n: Ref) -> u16 { 0 }
    fn CGFontGetGlyphAdvances(g: Ref, v: *const u16, n: usize, to: *mut i32) -> bool { inside::<Face>(g, &CGFont).map(|f| for i in 0..n { *to.add(i) = f.adv(*v.add(i)) as i32; }).is_some() } fn CGFontGetGlyphBBoxes(g: Ref, v: *const u16, n: usize, to: *mut Rect) -> bool { inside::<Face>(g, &CGFont).map(|f| for i in 0..n { let r = f.shape(*v.add(i)).frame(); *to.add(i) = if r.null() { rect(0.0, 0.0, 0.0, 0.0) } else { r }; }).is_some() }

    fn CTLineCreateWithAttributedString(s: Ref) -> Ref { thing(&CTLine, line_of(s, 0, usize::MAX / 2)) }
    fn CTLineGetGlyphRuns(l: Ref) -> Ref { listing(kid(l).runs.iter().copied()) } fn CTLineGetGlyphCount(l: Ref) -> isize { kid(l).runs.iter().map(|&r| CTRunGetGlyphCount(r)).sum() } fn CTLineGetStringRange(l: Ref) -> Range { let l = kid(l); Range { at: l.range.0, n: l.range.1 } } fn CTLineGetTrailingWhitespaceWidth(l: Ref) -> f64 { kid(l).blank }
    fn CTLineGetTypographicBounds(l: Ref, a: *mut f64, d: *mut f64, g: *mut f64) -> f64 { let l = kid(l); put!(a, l.asc); put!(d, l.desc); put!(g, l.gap); l.w } fn CTLineGetBoundsWithOptions(l: Ref, _o: usize) -> Rect { let l = kid(l); rect(0.0, -l.desc, l.w, l.asc + l.desc) } fn CTLineGetImageBounds(l: Ref, _c: Ref) -> Rect { CTLineGetBoundsWithOptions(l, 0) }
    fn CTLineGetOffsetForStringIndex(l: Ref, i: isize, b: *mut f64) -> f64 { let x = kid(l).x(i); put!(b, x); x }
    fn CTLineGetStringIndexForPosition(l: Ref, p: Point) -> isize { kid(l).near(p.x) }
    fn CTLineCreateTruncatedLine(l: Ref, _w: f64, _k: u32, _t: Ref) -> Ref { objc_retain(l) } fn CTLineCreateJustifiedLine(l: Ref, _f: f64, _w: f64) -> Ref { objc_retain(l) }
    fn CTLineDraw(l: Ref, c: Ref) { let at = ctx(c).map_or(Point { x: 0.0, y: 0.0 }, |_| Point { x: 0.0, y: 0.0 }); show(kid(l), c, at) }
    fn CTRunGetGlyphCount(r: Ref) -> isize { inside::<Run>(r, &CTRun).map_or(0, |r| r.g.len() as isize) } fn CTRunGetAttributes(r: Ref) -> Ref { inside::<Run>(r, &CTRun).map_or(0, |r| { let d = auto(if r.attrs == 0 { empty_map() } else { send!(r.attrs, "mutableCopy") }); set(d, kCTFontAttributeName, r.font); d }) } fn CTRunGetStatus(_r: Ref) -> u32 { 0 } fn CTRunGetStringRange(r: Ref) -> Range { inside::<Run>(r, &CTRun).map_or(Range::default(), |r| r.range) } fn CTRunGetTextMatrix(_r: Ref) -> Affine { SAME }
    fn CTRunGetGlyphs(r: Ref, k: Range, to: *mut u16) { if let Some(r) = inside::<Run>(r, &CTRun) { some(&r.g, k, to) } } fn CTRunGetPositions(r: Ref, k: Range, to: *mut Point) { if let Some(r) = inside::<Run>(r, &CTRun) { some(&r.at, k, to) } } fn CTRunGetAdvances(r: Ref, k: Range, to: *mut Size) { if let Some(r) = inside::<Run>(r, &CTRun) { some(&r.by, k, to) } } fn CTRunGetStringIndices(r: Ref, k: Range, to: *mut isize) { if let Some(r) = inside::<Run>(r, &CTRun) { some(&r.from, k, to) } }
    fn CTRunGetGlyphsPtr(r: Ref) -> *const u16 { inside::<Run>(r, &CTRun).map_or(core::ptr::null(), |r| r.g.as_ptr()) } fn CTRunGetPositionsPtr(r: Ref) -> *const Point { inside::<Run>(r, &CTRun).map_or(core::ptr::null(), |r| r.at.as_ptr()) } fn CTRunGetAdvancesPtr(r: Ref) -> *const Size { inside::<Run>(r, &CTRun).map_or(core::ptr::null(), |r| r.by.as_ptr()) } fn CTRunGetStringIndicesPtr(r: Ref) -> *const isize { inside::<Run>(r, &CTRun).map_or(core::ptr::null(), |r| r.from.as_ptr()) }
    fn CTRunGetTypographicBounds(r: Ref, k: Range, a: *mut f64, d: *mut f64, g: *mut f64) -> f64 { let Some(r) = inside::<Run>(r, &CTRun) else { return 0.0 }; let f = of(r.font); put!(a, f.asc()); put!(d, f.desc()); put!(g, f.gap()); let i = k.at.max(0) as usize; r.by.iter().skip(i).take(if k.n <= 0 { usize::MAX } else { k.n as usize }).map(|s| s.w).sum() }
    fn CTTypesetterCreateWithAttributedString(s: Ref) -> Ref { let o = notes::new(&CTTypesetter); keep(o, 1, s); o } fn CTTypesetterCreateWithAttributedStringAndOptions(s: Ref, _o: Ref) -> Ref { CTTypesetterCreateWithAttributedString(s) }
    fn CTTypesetterCreateLine(t: Ref, r: Range) -> Ref { thing(&CTLine, line_of(field(t, 1), r.at.max(0) as usize, if r.n == 0 { usize::MAX / 2 } else { r.n as usize })) } fn CTTypesetterCreateLineWithOffset(t: Ref, r: Range, _o: f64) -> Ref { CTTypesetterCreateLine(t, r) }
    // Quante lettere stanno in `w`: si va a capo dopo uno spazio, o dove capita se la parola è troppo lunga.
    fn CTTypesetterSuggestLineBreak(t: Ref, from: isize, w: f64) -> isize { let s = field(t, 1); let c = chars(send!(s, "string")); let l = line_of(s, from.max(0) as usize, usize::MAX / 2); fits(&c, &l, from as usize, w) as isize }
}
/// Vedi `CTTypesetterSuggestLineBreak`.
unsafe fn fits(c: &[u16], l: &Line, from: usize, w: f64) -> usize {
    let mut good = 0;
    for r in l.runs.iter().filter_map(|&r| inside::<Run>(r, &CTRun)) { for i in 0..r.g.len() {
        let (k, ch) = (r.from[i] as usize, c[r.from[i] as usize]);
        if ch == 10 { return k + 1 - from; }
        if r.at[i].x + r.by[i].w > w && !matches!(ch, 9 | 32) { return if good > 0 { good } else { (k - from).max(1) }; }
        if matches!(ch, 9 | 32 | 45) { good = k + 1 - from; }
    } }
    c.len() - from
}
fn cf_name(k: &'static cf::Fixed) -> Ref { k as *const _ as Ref }
unsafe fn desc_of(f: &Face) -> Ref { let d = auto(empty_map()); set(d, kCTFontNameAttribute, words(&f.ps)); desc(d, Some(f.clone())) }
unsafe fn file(u: Ref) -> Option<Face> { let p = String::from_utf8_lossy(&cf::path(u)).into_owned(); open(folder::slurp(&p).ok()?, &p) }
unsafe fn with(f: Ref, m: *const Affine) -> Ref { if !m.is_null() { of(f).m = *m; } f }

class! { NSFontDescriptor: NSObject, 1 dies quartz::gone::<Desc>;
    + "fontDescriptorWithFontAttributes:"(_c, d: Ref) -> Ref { auto(desc(d, None)) }
    + "fontDescriptorWithName:size:"(_c, n: Ref, s: f64) -> Ref { auto(CTFontDescriptorCreateWithNameAndSize(n, s)) }
    - "initWithFontAttributes:"(o, d: Ref) -> Ref { objc_release(o); desc(d, None) }
    - "fontDescriptorByAddingAttributes:"(o, d: Ref) -> Ref { auto(CTFontDescriptorCreateCopyWithAttributes(o, d)) }
    - "fontDescriptorWithSymbolicTraits:"(o, t: u32) -> Ref { auto(CTFontDescriptorCreateCopyWithSymbolicTraits(o, t, 3)) }
    - "fontDescriptorWithFamily:"(o, n: Ref) -> Ref { let d = auto(empty_map()); set(d, kCTFontFamilyNameAttribute, n); auto(CTFontDescriptorCreateCopyWithAttributes(o, d)) }
    - "fontDescriptorWithSize:"(o, s: f64) -> Ref { let d = auto(empty_map()); set(d, kCTFontSizeAttribute, auto(made(Real(s, 6)))); auto(CTFontDescriptorCreateCopyWithAttributes(o, d)) }
    - "objectForKey:"(o, k: Ref) -> Ref { auto(CTFontDescriptorCopyAttribute(o, k)) }
    - "fontAttributes"(o) -> Ref { auto(CTFontDescriptorCopyAttributes(o)) }
    - "postscriptName"(o) -> Ref { words(&found(o).ps) }
    - "pointSize"(o) -> f64 { real(auto(CTFontDescriptorCopyAttribute(o, cf_name(kCTFontSizeAttribute)))) }
    - "symbolicTraits"(o) -> u32 { found(o).traits() as u32 }
    - "matchingFontDescriptorsWithMandatoryKeys:"(o, _k: Ref) -> Ref { let v = CTFontDescriptorCreateMatchingFontDescriptors(o, 0); if v == 0 { listing([]) } else { auto(v) } }
    - "matchingFontDescriptorWithMandatoryKeys:"(o, _k: Ref) -> Ref { auto(CTFontDescriptorCreateMatchingFontDescriptor(o, 0)) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}
unsafe fn usual(i: usize, s: f64) -> Ref { let v = faces(); auto(font(v.get(i).unwrap_or(&v[0]).clone(), if s > 0.0 { s } else { 13.0 })) }
class! { NSFont: NSObject, 1 dies quartz::gone::<Font>;
    + "fontWithName:size:"(_c, n: Ref, s: f64) -> Ref { if n == 0 { return 0; } auto(CTFontCreateWithName(n, s, core::ptr::null())) }
    + "fontWithDescriptor:size:"(_c, d: Ref, s: f64) -> Ref { auto(CTFontCreateWithFontDescriptor(d, s, core::ptr::null())) }
    + "systemFontOfSize:"(_c, s: f64) -> Ref { usual(0, s) }
    + "systemFontOfSize:weight:"(_c, s: f64, w: f64) -> Ref { usual((w >= 0.23) as usize, s) }
    + "boldSystemFontOfSize:"(_c, s: f64) -> Ref { usual(1, s) }
    + "labelFontOfSize:"(_c, s: f64) -> Ref { usual(0, s) } + "messageFontOfSize:"(_c, s: f64) -> Ref { usual(0, s) } + "menuFontOfSize:"(_c, s: f64) -> Ref { usual(0, if s > 0.0 { s } else { 14.0 }) } + "menuBarFontOfSize:"(_c, s: f64) -> Ref { usual(0, if s > 0.0 { s } else { 14.0 }) } + "titleBarFontOfSize:"(_c, s: f64) -> Ref { usual(1, s) } + "toolTipsFontOfSize:"(_c, s: f64) -> Ref { usual(0, if s > 0.0 { s } else { 11.0 }) } + "paletteFontOfSize:"(_c, s: f64) -> Ref { usual(1, if s > 0.0 { s } else { 11.0 }) } + "controlContentFontOfSize:"(_c, s: f64) -> Ref { usual(0, if s > 0.0 { s } else { 12.0 }) } + "userFontOfSize:"(_c, s: f64) -> Ref { usual(0, if s > 0.0 { s } else { 12.0 }) }
    + "userFixedPitchFontOfSize:"(_c, s: f64) -> Ref { usual(2, if s > 0.0 { s } else { 11.0 }) } + "monospacedSystemFontOfSize:weight:"(_c, s: f64, _w: f64) -> Ref { usual(2, s) } + "monospacedDigitSystemFontOfSize:weight:"(_c, s: f64, w: f64) -> Ref { usual((w >= 0.23) as usize, s) }
    + "systemFontSize"(_c) -> f64 { 13.0 } + "smallSystemFontSize"(_c) -> f64 { 11.0 } + "labelFontSize"(_c) -> f64 { 10.0 } + "systemFontSizeForControlSize:"(_c, k: usize) -> f64 { [13.0, 11.0, 9.0, 15.0][k.min(3)] }
    - "fontName"(o) -> Ref { words(&of(o).face.ps) } - "familyName"(o) -> Ref { words(&of(o).face.family) } - "displayName"(o) -> Ref { auto(CTFontCopyDisplayName(o)) } - "pointSize"(o) -> f64 { of(o).size } - "fontDescriptor"(o) -> Ref { auto(CTFontCopyFontDescriptor(o)) }
    - "ascender"(o) -> f64 { of(o).asc() } - "descender"(o) -> f64 { -of(o).desc() } - "leading"(o) -> f64 { of(o).gap() } - "xHeight"(o) -> f64 { of(o).x() } - "capHeight"(o) -> f64 { of(o).cap() } - "underlinePosition"(o) -> f64 { of(o).under().0 } - "underlineThickness"(o) -> f64 { of(o).under().1 } - "italicAngle"(o) -> f64 { CTFontGetSlantAngle(o) }
    - "boundingRectForFont"(o) -> Rect { of(o).frame() } - "maximumAdvancement"(o) -> Size { let f = of(o); Size { w: ttf::table(f.face.f.d, b"hhea").map_or(0.0, |t| be(f.face.f.d, t + 10) as f64 * f.k()), h: 0.0 } } - "advancementForGlyph:"(o, g: u32) -> Size { let f = of(o); Size { w: f.face.adv(g as u16) * f.k(), h: 0.0 } } - "boundingRectForGlyph:"(o, g: u32) -> Rect { of(o).ink(g as u16) } - "numberOfGlyphs"(o) -> usize { CTFontGetGlyphCount(o) as usize } - "isFixedPitch"(o) -> bool { of(o).face.mono } - "coveredCharacterSet"(o) -> Ref { auto(CTFontCopyCharacterSet(o)) }
    - "matrix"(o) -> *const Affine { &of(o).m } - "set"(o) { keep(send!(&raw const paint::NSGraphicsContext as Ref, "currentContext"), 3, o) } - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) } - "screenFont"(o) -> Ref { o } - "printerFont"(o) -> Ref { o } - "fontWithSize:"(o, s: f64) -> Ref { auto(font(of(o).face.clone(), s)) }
    - "isEqual:"(o, b: Ref) -> bool { o == b || inside::<Font>(b, &NSFont).is_some_and(|b| b.face.ps == of(o).face.ps && b.size == of(o).size) } - "hash"(o) -> usize { of(o).size.to_bits() as usize ^ of(o).face.ps.len() }
    - "description"(o) -> Ref { words(&alloc::format!("\"{} {:.2} pt.\"", of(o).face.ps, of(o).size)) }
}
static mut MANAGER: Ref = 0;
class! { NSFontManager: NSObject, 2;
    + "sharedFontManager"(_c) -> Ref { folder::only(&raw mut MANAGER, &NSFontManager) }
    - "availableFontFamilies"(_o) -> Ref { auto(CTFontManagerCopyAvailableFontFamilyNames()) } - "availableFonts"(_o) -> Ref { auto(CTFontManagerCopyAvailablePostScriptNames()) }
    - "availableMembersOfFontFamily:"(_o, n: Ref) -> Ref { let n = string(n); let v: Vec<Ref> = faces().iter().filter(|f| f.family == n).map(|f| auto(listed([cf::new(&f.ps), cf::new(&f.style), made(Int(f.weight / 100 + 1, 4)), made(Int(f.traits() & 3, 4))].into()))).collect(); if v.is_empty() { 0 } else { listing(v) } }
    - "fontWithFamily:traits:weight:size:"(_o, n: Ref, t: usize, w: isize, s: f64) -> Ref { auto(font(choose(&string(n), t & 2 != 0 || w >= 8, t & 1 != 0, false), s)) }
    - "convertFont:toSize:"(_o, f: Ref, s: f64) -> Ref { auto(font(of(f).face.clone(), s)) } - "convertFont:"(_o, f: Ref) -> Ref { f } - "convertFont:toFamily:"(_o, f: Ref, n: Ref) -> Ref { auto(CTFontCreateCopyWithFamily(f, 0.0, core::ptr::null(), n)) }
    - "convertFont:toHaveTrait:"(_o, f: Ref, t: usize) -> Ref { let k = &of(f).face; auto(font(choose(&k.family, t & 2 != 0 || k.weight >= 600, t & 1 != 0 || k.slant, false), of(f).size)) } - "convertFont:toNotHaveTrait:"(_o, f: Ref, t: usize) -> Ref { let k = &of(f).face; auto(font(choose(&k.family, t & 2 == 0 && k.weight >= 600, t & 1 == 0 && k.slant, false), of(f).size)) } - "convertWeight:ofFont:"(_o, up: bool, f: Ref) -> Ref { auto(font(choose(&of(f).face.family, up, of(f).face.slant, false), of(f).size)) }
    - "traitsOfFont:"(_o, f: Ref) -> usize { let t = of(f).face.traits() as usize; t & 3 | t & 0x400 } - "weightOfFont:"(_o, f: Ref) -> isize { (of(f).face.weight / 100 + 1) as isize } - "localizedNameForFamily:face:"(_o, n: Ref, s: Ref) -> Ref { if s == 0 { n } else { send!(send!(n, "stringByAppendingString:", words(" ")), "stringByAppendingString:", s) } }
    - "setSelectedFont:isMultiple:"(o, f: Ref, _m: bool) { keep(o, 1, f) } - "selectedFont"(o) -> Ref { field(o, 1) } - "setTarget:"(_o, _t: Ref) {} - "setAction:"(_o, _s: Sel) {} - "orderFrontFontPanel:"(_o, _s: Ref) {} - "fontPanel:"(_o, _c: bool) -> Ref { 0 } - "isEnabled"(_o) -> bool { true } - "setEnabled:"(_o, _e: bool) {}
}

// I testi con gli attributi: ogni pezzo dice dove finisce e che cosa porta.
#[derive(Default)] struct Rich { text: Vec<u16>, rows: Vec<(usize, Ref)>, own: Ref }
impl Drop for Rich { fn drop(&mut self) { for r in &self.rows { unsafe { objc_release(r.1) } } } }
unsafe fn rich<'a>(o: Ref) -> &'a mut Rich { state::<Rich>(o, 1) }
unsafe fn rows(o: Ref) -> Vec<(usize, Ref)> { if is_rich(o) { return rich(o).rows.clone(); } let (n, mut v, mut i) = (send!(o, "length"), Vec::new(), 0); while i < n { let mut r = Range::default(); let d = send!(o, "attributesAtIndex:effectiveRange:", i, &mut r as *mut Range); i = ((r.at + r.n) as usize).max(i + 1); v.push((i, d)); } v }
/// La vista che mostra un testo, avvisata quando cambia.
pub unsafe fn own(o: Ref, v: Ref) { if is_rich(o) { rich(o).own = v; } }
pub unsafe fn owner(o: Ref) -> Ref { if is_rich(o) { rich(o).own } else { 0 } }
unsafe fn is_rich(o: Ref) -> bool { is_kind(o, &NSAttributedString.class) && (**(o as *const *const Class)).ours() }
impl Rich {
    // Il pezzo che copre `i`: quale, e dove comincia.
    fn at(&self, i: usize) -> Option<(usize, usize)> { let k = self.rows.iter().position(|r| r.0 > i)?; Some((k, if k == 0 { 0 } else { self.rows[k - 1].0 })) }
    // Fa cominciare un pezzo in `i`.
    unsafe fn cut(&mut self, i: usize) { if let Some((k, _)) = self.at(i).filter(|k| k.1 < i) { let d = objc_retain(self.rows[k].1); self.rows.insert(k, (i, d)); } }
    unsafe fn change(&mut self, r: Range, f: impl Fn(Ref) -> Ref) { let (a, z) = (r.at.max(0) as usize, ((r.at + r.n).max(0) as usize).min(self.text.len())); if a >= z { return; } self.cut(a); self.cut(z); for k in self.rows.iter_mut().filter(|k| k.0 > a && k.0 <= z) { let n = f(k.1); objc_release(core::mem::replace(&mut k.1, n)); } if self.own != 0 { write::stirred(self.own); } }
    unsafe fn swap(&mut self, r: Range, t: &[u16], with: Vec<(usize, Ref)>) {
        let (a, z) = ((r.at.max(0) as usize).min(self.text.len()), ((r.at + r.n).max(0) as usize).min(self.text.len()));
        self.cut(a); self.cut(z);
        // Senza attributi suoi, prende quelli della lettera al suo posto, o di quella prima.
        let own = self.at(a).filter(|_| z > a).or_else(|| self.at(a.wrapping_sub(1))).or_else(|| self.at(a)).map_or(0, |k| self.rows[k.0].1);
        let with = if !with.is_empty() { with.into_iter().map(|w| (w.0, objc_retain(w.1))).collect() } else if t.is_empty() { Vec::new() } else { alloc::vec![(t.len(), if own == 0 { empty_map() } else { objc_retain(own) })] };
        self.text.splice(a..z, t.iter().copied());
        let old = core::mem::take(&mut self.rows);
        let mut n: Vec<(usize, Ref)> = old.iter().filter(|k| k.0 <= a).copied().collect();
        n.extend(with.into_iter().map(|w| (a + w.0, w.1)));
        for k in old { if k.0 > z { n.push((k.0 - (z - a) + t.len(), k.1)); } else if k.0 > a { objc_release(k.1); } }
        self.rows = n;
        if self.own != 0 { write::stirred(self.own); }
    }
}
unsafe fn attributed(c: Ref, t: Vec<u16>, d: Ref) -> Ref { let o = make(c as *mut Class, 0); let r = rich(o); if !t.is_empty() { r.rows.push((t.len(), if d == 0 { empty_map() } else { send!(d, "copy") })); } r.text = t; o }
unsafe fn double(c: Ref, s: Ref, r: Range) -> Ref { let o = make(c as *mut Class, 0); let t = chars(send!(s, "string")); let (a, z) = (r.at.max(0) as usize, ((r.at + r.n) as usize).min(t.len())); let k = rich(o); k.text = t[a.min(z)..z].to_vec(); k.rows = rows(s).into_iter().scan(0, |from, e| { let b = *from; *from = e.0; Some((b, e)) }).filter(|(b, e)| e.0 > a && *b < z).map(|(_, e)| (e.0.min(z) - a, objc_retain(e.1))).collect(); o }
fn everything() -> Range { Range { at: 0, n: isize::MAX / 2 } }
class! { NSAttributedString: NSObject, 2 dies gone_rich;
    + "attributedStringWithAttachment:"(c, _a: Ref) -> Ref { auto(attributed(c, alloc::vec![0xFFFC], 0)) }
    - "initWithString:"(o, t: Ref) -> Ref { let r = attributed(*(o as *const Ref), if t == 0 { Vec::new() } else { chars(t) }, 0); objc_release(o); r }
    - "initWithString:attributes:"(o, t: Ref, d: Ref) -> Ref { let r = attributed(*(o as *const Ref), if t == 0 { Vec::new() } else { chars(t) }, d); objc_release(o); r }
    - "initWithAttributedString:"(o, s: Ref) -> Ref { let r = if s == 0 { attributed(*(o as *const Ref), Vec::new(), 0) } else { double(*(o as *const Ref), s, everything()) }; objc_release(o); r }
    // RTF e HTML non si leggono ancora: se è testo semplice sì.
    - "initWithData:options:documentAttributes:error:"(o, d: Ref, _p: Ref, a: *mut Ref, e: *mut Ref) -> Ref { put!(a, 0); let b = data(d); let bad = b.starts_with(b"{\\rtf") || b.starts_with(b"<"); if bad { folder::oops(e, 259, ""); objc_release(o); return 0; } let r = attributed(*(o as *const Ref), String::from_utf8_lossy(b).encode_utf16().collect(), 0); objc_release(o); r }
    - "string"(o) -> Ref { auto(made(Text(rich(o).text.clone(), Vec::new()))) } - "length"(o) -> usize { rich(o).text.len() } - "mutableString"(o) -> Ref { send!(o, "string") }
    - "attributesAtIndex:effectiveRange:"(o, i: usize, r: *mut Range) -> Ref { let k = rich(o); found::within("NSAttributedString", i as isize, k.text.len().saturating_sub(1)); match k.at(i) { Some((n, from)) => { put!(r, Range { at: from as isize, n: (k.rows[n].0 - from) as isize }); k.rows[n].1 } None => { put!(r, Range::default()); 0 } } }
    - "attribute:atIndex:effectiveRange:"(o, n: Ref, i: usize, r: *mut Range) -> Ref { let d = send!(o, "attributesAtIndex:effectiveRange:", i, r); if d == 0 { 0 } else { cf::CFDictionaryGetValue(d, n) } }
    - "attributesAtIndex:longestEffectiveRange:inRange:"(o, i: usize, r: *mut Range, k: Range) -> Ref { let d = send!(o, "attributesAtIndex:effectiveRange:", i, r); if !r.is_null() { let (a, z) = ((*r).at.max(k.at), ((*r).at + (*r).n).min(k.at + k.n)); *r = Range { at: a, n: (z - a).max(0) }; } d }
    - "attribute:atIndex:longestEffectiveRange:inRange:"(o, n: Ref, i: usize, r: *mut Range, k: Range) -> Ref { let d = send!(o, "attributesAtIndex:longestEffectiveRange:inRange:", i, r, k); if d == 0 { 0 } else { cf::CFDictionaryGetValue(d, n) } }
    - "enumerateAttributesInRange:options:usingBlock:"(o, r: Range, _p: usize, b: usize) { let (mut from, mut stop) = (0, false); let f = core::mem::transmute::<usize, extern "C" fn(usize, Ref, Range, *mut bool)>(arm::to((*(b as *const block::Block)).run)); for (z, d) in rows(o) { let (a, e) = (from.max(r.at as usize), z.min((r.at + r.n) as usize)); from = z; if a < e && !stop { f(b, d, Range { at: a as isize, n: (e - a) as isize }, &mut stop); } } }
    - "enumerateAttribute:inRange:options:usingBlock:"(o, n: Ref, r: Range, _p: usize, b: usize) { let (mut from, mut stop) = (0, false); let f = core::mem::transmute::<usize, extern "C" fn(usize, Ref, Range, *mut bool)>(arm::to((*(b as *const block::Block)).run)); for (z, d) in rows(o) { let (a, e) = (from.max(r.at as usize), z.min((r.at + r.n) as usize)); from = z; if a < e && !stop { f(b, cf::CFDictionaryGetValue(d, n), Range { at: a as isize, n: (e - a) as isize }, &mut stop); } } }
    - "attributedSubstringFromRange:"(o, r: Range) -> Ref { auto(double(&raw const NSAttributedString as Ref, o, r)) }
    - "isEqualToAttributedString:"(o, b: Ref) -> bool { send!(send!(o, "string"), "isEqual:", send!(b, "string") => bool) } - "isEqual:"(o, b: Ref) -> bool { is_kind(b, &NSAttributedString.class) && send!(o, "isEqualToAttributedString:", b => bool) } - "hash"(o) -> usize { rich(o).text.len() }
    - "copyWithZone:"(o, _z: usize) -> Ref { double(&raw const NSAttributedString as Ref, o, everything()) } - "mutableCopyWithZone:"(o, _z: usize) -> Ref { double(&raw const NSMutableAttributedString as Ref, o, everything()) } - "description"(o) -> Ref { send!(o, "string") }
    - "size"(o) -> Size { let l = line_of(o, 0, usize::MAX / 2); Size { w: l.w, h: libm::ceil(l.asc + l.desc + l.gap) } } - "drawAtPoint:"(o, p: Point) { paint::print(&line_of(o, 0, usize::MAX / 2), p) } - "drawInRect:"(o, r: Rect) { paint::paragraph(o, r) } - "boundingRectWithSize:options:"(o, s: Size, _p: usize) -> Rect { let (w, h) = wrapped(o, s.w); rect(0.0, 0.0, w, h) } - "boundingRectWithSize:options:context:"(o, s: Size, _p: usize, _c: Ref) -> Rect { let (w, h) = wrapped(o, s.w); rect(0.0, 0.0, w, h) }
}
unsafe extern "C" fn gone_rich(o: Ref) { lose::<Rich>(o, 1) }
class! { NSMutableAttributedString: NSAttributedString, 0;
    - "replaceCharactersInRange:withString:"(o, r: Range, t: Ref) { rich(o).swap(r, &chars(t), Vec::new()) }
    - "replaceCharactersInRange:withAttributedString:"(o, r: Range, s: Ref) { let t = chars(send!(s, "string")); rich(o).swap(r, &t, rows(s)) }
    - "appendAttributedString:"(o, s: Ref) { let n = rich(o).text.len() as isize; send!(o, "replaceCharactersInRange:withAttributedString:", Range { at: n, n: 0 }, s => ()) } - "insertAttributedString:atIndex:"(o, s: Ref, i: isize) { send!(o, "replaceCharactersInRange:withAttributedString:", Range { at: i, n: 0 }, s => ()) } - "setAttributedString:"(o, s: Ref) { let n = rich(o).text.len() as isize; send!(o, "replaceCharactersInRange:withAttributedString:", Range { at: 0, n }, s => ()) } - "deleteCharactersInRange:"(o, r: Range) { rich(o).swap(r, &[], Vec::new()) }
    - "setAttributes:range:"(o, d: Ref, r: Range) { rich(o).change(r, |_| if d == 0 { empty_map() } else { send!(d, "copy") }) } - "addAttribute:value:range:"(o, k: Ref, v: Ref, r: Range) { rich(o).change(r, |d| { let n = send!(d, "mutableCopy"); cf::CFDictionarySetValue(n, k, v); n }) } - "addAttributes:range:"(o, a: Ref, r: Range) { rich(o).change(r, |d| { let n = send!(d, "mutableCopy"); send!(n, "addEntriesFromDictionary:", a); n }) } - "removeAttribute:range:"(o, k: Ref, r: Range) { rich(o).change(r, |d| { let n = send!(d, "mutableCopy"); cf::CFDictionaryRemoveValue(n, k); n }) }
    - "beginEditing"(_o) {} - "endEditing"(_o) {} - "fixAttributesInRange:"(_o, _r: Range) {}
}
c! {
    fn CFAttributedStringCreate(_a: usize, t: Ref, d: Ref) -> Ref { attributed(&raw const NSAttributedString as Ref, chars(t), d) } fn CFAttributedStringCreateMutable(_a: usize, _n: isize) -> Ref { attributed(&raw const NSMutableAttributedString as Ref, Vec::new(), 0) } fn CFAttributedStringCreateCopy(_a: usize, s: Ref) -> Ref { send!(s, "copy") } fn CFAttributedStringCreateMutableCopy(_a: usize, _n: isize, s: Ref) -> Ref { send!(s, "mutableCopy") } fn CFAttributedStringCreateWithSubstring(_a: usize, s: Ref, r: Range) -> Ref { double(&raw const NSAttributedString as Ref, s, r) }
    fn CFAttributedStringGetString(s: Ref) -> Ref { send!(s, "string") } fn CFAttributedStringGetLength(s: Ref) -> usize { send!(s, "length") } fn CFAttributedStringGetAttributes(s: Ref, i: usize, r: *mut Range) -> Ref { send!(s, "attributesAtIndex:effectiveRange:", i, r) } fn CFAttributedStringGetAttribute(s: Ref, i: usize, n: Ref, r: *mut Range) -> Ref { send!(s, "attribute:atIndex:effectiveRange:", n, i, r) }
    fn CFAttributedStringReplaceString(s: Ref, r: Range, t: Ref) { send!(s, "replaceCharactersInRange:withString:", r, t => ()) } fn CFAttributedStringSetAttribute(s: Ref, r: Range, k: Ref, v: Ref) { send!(s, "addAttribute:value:range:", k, v, r => ()) } fn CFAttributedStringSetAttributes(s: Ref, r: Range, d: Ref, clear: bool) { if clear { send!(s, "setAttributes:range:", d, r => ()) } else { send!(s, "addAttributes:range:", d, r => ()) } } fn CFAttributedStringRemoveAttribute(s: Ref, r: Range, k: Ref) { send!(s, "removeAttribute:range:", k, r => ()) } fn CFAttributedStringBeginEditing(_s: Ref) {} fn CFAttributedStringEndEditing(_s: Ref) {} fn CFAttributedStringGetTypeID() -> usize { 62 }
}
/// Le righe di un testo largo al più `w`.
pub unsafe fn wrap(s: Ref, w: f64) -> Vec<Line> { let c = chars(send!(s, "string")); let (mut v, mut i) = (Vec::new(), 0); while i < c.len() { let n = fits(&c, &line_of(s, i, usize::MAX / 2), i, if w > 0.0 { w } else { f64::MAX }); v.push(line_of(s, i, n)); i += n; } v }
unsafe fn wrapped(s: Ref, w: f64) -> (f64, f64) { let v = wrap(s, w); (v.iter().map(|l| l.w).fold(0.0, f64::max), v.iter().map(|l| libm::ceil(l.asc + l.desc + l.gap)).sum()) }
unsafe fn dressed(t: Ref, d: Ref) -> Ref { auto(attributed(&raw const NSAttributedString as Ref, chars(t), d)) }
more! { NSString_;
    - "sizeWithAttributes:"(o, d: Ref) -> Size { send!(dressed(o, d), "size" => Size) } - "drawAtPoint:withAttributes:"(o, p: Point, d: Ref) { send!(dressed(o, d), "drawAtPoint:", p => ()) } - "drawInRect:withAttributes:"(o, r: Rect, d: Ref) { paint::paragraph(dressed(o, d), r) } - "boundingRectWithSize:options:attributes:"(o, s: Size, _p: usize, d: Ref) -> Rect { let (w, h) = wrapped(dressed(o, d), s.w); rect(0.0, 0.0, w, h) } - "boundingRectWithSize:options:attributes:context:"(o, s: Size, _p: usize, d: Ref, _c: Ref) -> Rect { let (w, h) = wrapped(dressed(o, d), s.w); rect(0.0, 0.0, w, h) }
}
use crate::found::NSString as NSString_;
