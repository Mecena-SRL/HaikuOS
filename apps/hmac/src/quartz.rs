//! CoreGraphics: geometria, colori, immagini, tracciati, e il disegno su una tela di punti. Dalla documentazione pubblica.
//! Le y vanno in su, come sul Mac; in memoria la prima riga è quella in alto. I colori si prendono tutti per sRGB.
use crate::cf::{self, data, list, made, names, string, Body::Data};
use crate::coll::{field, write};
use crate::found::{auto, Point, Rect, Size};
use crate::objc::*;
use crate::*;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;
use libm::{ceil, floor, hypot, sqrt};

#[repr(C)] #[derive(Clone, Copy, PartialEq, Debug)]
pub struct Affine { pub a: f64, pub b: f64, pub c: f64, pub d: f64, pub x: f64, pub y: f64 }
pub const SAME: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, x: 0.0, y: 0.0 };
impl Affine {
    pub fn of(self, p: Point) -> Point { Point { x: p.x * self.a + p.y * self.c + self.x, y: p.x * self.b + p.y * self.d + self.y } }
    // Prima lei, poi `n`.
    pub fn then(self, n: Affine) -> Affine { let o = n.of(Point { x: self.x, y: self.y }); Affine { a: self.a * n.a + self.b * n.c, b: self.a * n.b + self.b * n.d, c: self.c * n.a + self.d * n.c, d: self.c * n.b + self.d * n.d, x: o.x, y: o.y } }
    pub fn back(self) -> Affine { let k = self.a * self.d - self.b * self.c; if k == 0.0 { return self; } Affine { a: self.d / k, b: -self.b / k, c: -self.c / k, d: self.a / k, x: (self.c * self.y - self.d * self.x) / k, y: (self.b * self.x - self.a * self.y) / k } }
    pub fn scale(self) -> f64 { sqrt((self.a * self.d - self.b * self.c).abs()) }
    pub fn frame(self, r: Rect) -> Rect { hull(corners(r).map(|p| self.of(p))) }
}
pub fn moved(x: f64, y: f64) -> Affine { Affine { x, y, ..SAME } }
pub fn sized(a: f64, d: f64) -> Affine { Affine { a, d, ..SAME } }
fn turned(r: f64) -> Affine { let (s, c) = libm::sincos(r); Affine { a: c, b: s, c: -s, d: c, x: 0.0, y: 0.0 } }

pub const NONE: Rect = rect(f64::INFINITY, f64::INFINITY, 0.0, 0.0);
pub const fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect { Rect { at: Point { x, y }, size: Size { w, h } } }
impl Rect {
    pub fn right(&self) -> f64 { self.at.x + self.size.w.max(0.0) }
    pub fn top(&self) -> f64 { self.at.y + self.size.h.max(0.0) }
    pub fn plain(self) -> Rect { let (x, w) = if self.size.w < 0.0 { (self.at.x + self.size.w, -self.size.w) } else { (self.at.x, self.size.w) }; let (y, h) = if self.size.h < 0.0 { (self.at.y + self.size.h, -self.size.h) } else { (self.at.y, self.size.h) }; rect(x, y, w, h) }
    pub fn null(&self) -> bool { self.at.x == f64::INFINITY }
    pub fn void(&self) -> bool { self.null() || self.size.w == 0.0 || self.size.h == 0.0 }
    pub fn both(self, o: Rect) -> Rect { let (a, b) = (self.plain(), o.plain()); let (x, y) = (a.at.x.max(b.at.x), a.at.y.max(b.at.y)); let (r, t) = (a.right().min(b.right()), a.top().min(b.top())); if a.null() || b.null() || r < x || t < y { NONE } else { rect(x, y, r - x, t - y) } }
    pub fn all(self, o: Rect) -> Rect { if self.null() { return o; } if o.null() { return self; } let (a, b) = (self.plain(), o.plain()); let (x, y) = (a.at.x.min(b.at.x), a.at.y.min(b.at.y)); rect(x, y, a.right().max(b.right()) - x, a.top().max(b.top()) - y) }
    pub fn has(self, p: Point) -> bool { let r = self.plain(); !r.null() && p.x >= r.at.x && p.y >= r.at.y && p.x < r.right() && p.y < r.top() }
    pub fn inset(self, x: f64, y: f64) -> Rect { let r = self.plain(); if r.size.w < 2.0 * x || r.size.h < 2.0 * y { NONE } else { rect(r.at.x + x, r.at.y + y, r.size.w - 2.0 * x, r.size.h - 2.0 * y) } }
    // I punti interi che tocca.
    pub fn whole(self) -> Rect { if self.null() { return self; } let r = self.plain(); let (x, y) = (floor(r.at.x), floor(r.at.y)); rect(x, y, ceil(r.right()) - x, ceil(r.top()) - y) }
    pub fn moved(self, x: f64, y: f64) -> Rect { rect(self.at.x + x, self.at.y + y, self.size.w, self.size.h) }
}
fn corners(r: Rect) -> [Point; 4] { let r = r.plain(); [r.at, Point { x: r.right(), y: r.at.y }, Point { x: r.right(), y: r.top() }, Point { x: r.at.x, y: r.top() }] }
fn hull(v: impl IntoIterator<Item = Point>) -> Rect { let mut o: Option<[f64; 4]> = None; for p in v { let k = o.get_or_insert([p.x, p.y, p.x, p.y]); *k = [k[0].min(p.x), k[1].min(p.y), k[2].max(p.x), k[3].max(p.y)]; } o.map_or(NONE, |k| rect(k[0], k[1], k[2] - k[0], k[3] - k[1])) }

data! { NSZeroPoint: Point = Point { x: 0.0, y: 0.0 }; NSZeroSize: Size = Size { w: 0.0, h: 0.0 }; NSZeroRect: Rect = rect(0.0, 0.0, 0.0, 0.0); CGPointZero: Point = Point { x: 0.0, y: 0.0 }; CGSizeZero: Size = Size { w: 0.0, h: 0.0 }; CGRectZero: Rect = rect(0.0, 0.0, 0.0, 0.0); CGRectNull: Rect = NONE; CGAffineTransformIdentity: Affine = SAME;
    CGRectInfinite: Rect = rect(-f64::MAX / 2.0, -f64::MAX / 2.0, f64::MAX, f64::MAX); }
c! {
    fn CGAffineTransformMake(a: f64, b: f64, c: f64, d: f64, x: f64, y: f64) -> Affine { Affine { a, b, c, d, x, y } }
    fn CGAffineTransformMakeScale(x: f64, y: f64) -> Affine { sized(x, y) } fn CGAffineTransformMakeTranslation(x: f64, y: f64) -> Affine { moved(x, y) } fn CGAffineTransformMakeRotation(r: f64) -> Affine { turned(r) }
    fn CGAffineTransformScale(m: Affine, x: f64, y: f64) -> Affine { sized(x, y).then(m) } fn CGAffineTransformTranslate(m: Affine, x: f64, y: f64) -> Affine { moved(x, y).then(m) } fn CGAffineTransformRotate(m: Affine, r: f64) -> Affine { turned(r).then(m) }
    fn CGAffineTransformConcat(a: Affine, b: Affine) -> Affine { a.then(b) } fn CGAffineTransformInvert(a: Affine) -> Affine { a.back() } fn CGAffineTransformIsIdentity(a: Affine) -> bool { a == SAME } fn CGAffineTransformEqualToTransform(a: Affine, b: Affine) -> bool { a == b }
    fn CGPointApplyAffineTransform(p: Point, m: Affine) -> Point { m.of(p) } fn CGSizeApplyAffineTransform(p: Size, m: Affine) -> Size { let p = Affine { x: 0.0, y: 0.0, ..m }.of(Point { x: p.w, y: p.h }); Size { w: p.x, h: p.y } } fn CGRectApplyAffineTransform(r: Rect, m: Affine) -> Rect { m.frame(r) }
    fn CGPointEqualToPoint(a: Point, b: Point) -> bool { a == b } fn CGSizeEqualToSize(a: Size, b: Size) -> bool { a == b } fn CGRectEqualToRect(a: Rect, b: Rect) -> bool { a.plain() == b.plain() }
    fn CGRectGetMinX(r: Rect) -> f64 { r.plain().at.x } fn CGRectGetMinY(r: Rect) -> f64 { r.plain().at.y } fn CGRectGetMaxX(r: Rect) -> f64 { r.plain().right() } fn CGRectGetMaxY(r: Rect) -> f64 { r.plain().top() }
    fn CGRectGetMidX(r: Rect) -> f64 { r.at.x + r.size.w / 2.0 } fn CGRectGetMidY(r: Rect) -> f64 { r.at.y + r.size.h / 2.0 } fn CGRectGetWidth(r: Rect) -> f64 { r.size.w.abs() } fn CGRectGetHeight(r: Rect) -> f64 { r.size.h.abs() }
    fn CGRectStandardize(r: Rect) -> Rect { r.plain() } fn CGRectIsEmpty(r: Rect) -> bool { r.void() } fn CGRectIsNull(r: Rect) -> bool { r.null() } fn CGRectIsInfinite(r: Rect) -> bool { r.size.w == f64::MAX }
    fn CGRectInset(r: Rect, x: f64, y: f64) -> Rect { r.inset(x, y) } fn CGRectIntegral(r: Rect) -> Rect { r.whole() } fn CGRectUnion(a: Rect, b: Rect) -> Rect { a.all(b) } fn CGRectIntersection(a: Rect, b: Rect) -> Rect { a.both(b) } fn CGRectOffset(r: Rect, x: f64, y: f64) -> Rect { r.moved(x, y) }
    fn CGRectContainsPoint(r: Rect, p: Point) -> bool { r.has(p) } fn CGRectContainsRect(a: Rect, b: Rect) -> bool { a.all(b) == a.plain() } fn CGRectIntersectsRect(a: Rect, b: Rect) -> bool { !a.both(b).null() }
    fn NSUnionRect(a: Rect, b: Rect) -> Rect { if a.void() { b } else if b.void() { a } else { a.all(b) } } fn NSIntersectionRect(a: Rect, b: Rect) -> Rect { let r = a.both(b); if r.void() { rect(0.0, 0.0, 0.0, 0.0) } else { r } } fn NSIntegralRect(r: Rect) -> Rect { r.whole() }
    fn NSDivideRect(r: Rect, a: *mut Rect, b: *mut Rect, n: f64, edge: usize) { CGRectDivide(r, a, b, n, edge as u32) }
    fn CGRectDivide(r: Rect, a: *mut Rect, b: *mut Rect, n: f64, edge: u32) {
        let r = CGRectStandardize(r);
        let (n, w, h) = (n.max(0.0), r.size.w, r.size.h);
        let (x, y) = (n.min(w), n.min(h));
        let at = |i: f64, j: f64, w: f64, h: f64| rect(r.at.x + i, r.at.y + j, w, h);
        (*a, *b) = match edge { 0 => (at(0.0, 0.0, x, h), at(x, 0.0, w - x, h)), 1 => (at(0.0, 0.0, w, y), at(0.0, y, w, h - y)), 2 => (at(w - x, 0.0, x, h), at(0.0, 0.0, w - x, h)), _ => (at(0.0, h - y, w, y), at(0.0, 0.0, w, h - y)) };
    }
    fn NSEqualRects(a: Rect, b: Rect) -> bool { a == b } fn NSEqualPoints(a: Point, b: Point) -> bool { a == b } fn NSEqualSizes(a: Size, b: Size) -> bool { a == b } fn NSIsEmptyRect(r: Rect) -> bool { !(r.size.w > 0.0 && r.size.h > 0.0) } fn NSInsetRect(r: Rect, x: f64, y: f64) -> Rect { rect(r.at.x + x, r.at.y + y, r.size.w - 2.0 * x, r.size.h - 2.0 * y) }
    fn NSOffsetRect(r: Rect, x: f64, y: f64) -> Rect { r.moved(x, y) } fn NSPointInRect(p: Point, r: Rect) -> bool { r.has(p) } fn NSMouseInRect(p: Point, r: Rect, _flip: bool) -> bool { r.has(p) } fn NSContainsRect(a: Rect, b: Rect) -> bool { !b.void() && a.all(b) == a } fn NSIntersectsRect(a: Rect, b: Rect) -> bool { !a.both(b).void() }
}

// Gli oggetti: una classe per genere, col suo valore di Rust nel primo posto.
pub unsafe extern "C" fn gone<T>(o: Ref) { lose::<T>(o, 1) }
pub unsafe fn thing<T>(c: &'static Pair, v: T) -> Ref { let o = make(&raw const c.class as *mut _, 0); write(o, 1, Box::into_raw(Box::new(v)) as usize); o }
pub unsafe fn inside<'a, T>(o: Ref, c: &'static Pair) -> Option<&'a mut T> { if o != 0 && !cf::fixed(o) && core::ptr::eq(*(o as *const *const Class), &raw const c.class) { (field(o, 1) as *mut T).as_mut() } else { None } }
macro_rules! kinds { ($($n:ident $t:ty, $id:literal $keep:ident $drop:ident $type:ident;)*) => {
    $( class! { $n: NSObject, 1 dies gone::<$t>; } c! { fn $keep(r: Ref) -> Ref { objc_retain(r) } fn $drop(r: Ref) { objc_release(r) } fn $type() -> usize { $id } } )*
    // Il genere, per `CFGetTypeID`.
    pub unsafe fn kind(r: Ref) -> usize { let c = *(r as *const *const Class); $( if core::ptr::eq(c, &raw const $n.class) { return $id; } )* 1 << 16 }
} }
kinds! {
    CGColor Color, 256 CGColorRetain CGColorRelease CGColorGetTypeID; CGColorSpace Space, 257 CGColorSpaceRetain CGColorSpaceRelease CGColorSpaceGetTypeID; CGImage Image, 258 CGImageRetain CGImageRelease CGImageGetTypeID; CGPath Path, 259 CGPathRetain CGPathRelease CGPathGetTypeID;
    CGContext Canvas, 260 CGContextRetain CGContextRelease CGContextGetTypeID; CGDataProvider Bytes, 261 CGDataProviderRetain CGDataProviderRelease CGDataProviderGetTypeID; CGPattern Tile, 262 CGPatternRetain CGPatternRelease CGPatternGetTypeID;
    CGGradient Ramp, 263 CGGradientRetain CGGradientRelease CGGradientGetTypeID; CGShading Shading, 264 CGShadingRetain CGShadingRelease CGShadingGetTypeID; CGFunction Function, 265 CGFunctionRetain CGFunctionRelease CGFunctionGetTypeID; CGDataConsumer Sink, 266 CGDataConsumerRetain CGDataConsumerRelease CGDataConsumerGetTypeID;
    CGFont text::Face, 267 CGFontRetain CGFontRelease CGFontGetTypeID; CGDisplayMode [f64; 2], 268 CGDisplayModeRetain CGDisplayModeRelease CGDisplayModeGetTypeID; CGLayer Ref, 269 CGLayerRetain CGLayerRelease CGLayerGetTypeID;
}

// I colori.
/// Il modello (0 grigi, 1 RGB, 2 CMYK, 5 tabella, 6 disegni), il nome, e la tabella coi suoi colori.
#[derive(Default)] pub struct Space { model: i32, name: Ref, table: Vec<u8> }
#[derive(Default, Clone)] pub struct Color { space: Ref, pub v: Vec<f64>, tile: Ref }
names! { kCGColorSpaceSRGB "kCGColorSpaceSRGB"; kCGColorSpaceGenericRGB "kCGColorSpaceGenericRGB"; kCGColorSpaceGenericRGBLinear "kCGColorSpaceGenericRGBLinear"; kCGColorSpaceGenericGray "kCGColorSpaceGenericGray"; kCGColorSpaceGenericGrayGamma2_2 "kCGColorSpaceGenericGrayGamma2_2"; kCGColorSpaceGenericCMYK "kCGColorSpaceGenericCMYK";
    kCGColorSpaceDisplayP3 "kCGColorSpaceDisplayP3"; kCGColorSpaceExtendedSRGB "kCGColorSpaceExtendedSRGB"; kCGColorSpaceExtendedLinearSRGB "kCGColorSpaceExtendedLinearSRGB"; kCGColorSpaceLinearSRGB "kCGColorSpaceLinearSRGB"; kCGColorSpaceAdobeRGB1998 "kCGColorSpaceAdobeRGB1998"; kCGColorSpaceITUR_709 "kCGColorSpaceITUR_709"; kCGColorWhite "kCGColorWhite"; kCGColorBlack "kCGColorBlack"; kCGColorClear "kCGColorClear"; }
/// Gli spazi soliti sono sempre gli stessi oggetti.
pub unsafe fn space(model: i32) -> Ref { static mut KNOWN: [Ref; 7] = [0; 7]; let p = &mut (*&raw mut KNOWN)[model.clamp(0, 6) as usize]; if *p == 0 { *p = thing(&CGColorSpace, Space { model, name: [kCGColorSpaceGenericGrayGamma2_2, kCGColorSpaceSRGB, kCGColorSpaceGenericCMYK].get(model as usize).map_or(0, |n| *n as *const _ as Ref), table: Vec::new() }); } *p }
unsafe fn model(s: Ref) -> i32 { inside::<Space>(s, &CGColorSpace).map_or(1, |s| s.model) }
fn many(model: i32) -> usize { match model { 0 | 5 => 1, 2 => 4, 6 => 0, _ => 3 } }
/// Rosso, verde, blu e quanto copre.
fn rgb(model: i32, v: &[f64]) -> [f64; 4] {
    let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
    let a = v.get(many(model)).copied().unwrap_or(1.0);
    match model { 0 => [g(0), g(0), g(0), a], 2 => { let k = 1.0 - g(3); [(1.0 - g(0)) * k, (1.0 - g(1)) * k, (1.0 - g(2)) * k, a] } _ => [g(0), g(1), g(2), a] }
}
/// Un punto: ARGB, già moltiplicato per quanto copre.
pub fn dot(c: [f64; 4]) -> u32 { let a = c[3].clamp(0.0, 1.0); let b = |v: f64| (v.clamp(0.0, 1.0) * a * 255.0 + 0.5) as u32; ((a * 255.0 + 0.5) as u32) << 24 | b(c[0]) << 16 | b(c[1]) << 8 | b(c[2]) }
pub unsafe fn shade(r: Ref) -> [f64; 4] { inside::<Color>(r, &CGColor).map_or([0.0; 4], |c| rgb(model(c.space), &c.v)) }
pub unsafe fn color(model: i32, v: &[f64]) -> Ref { thing(&CGColor, Color { space: space(model), v: v.to_vec(), tile: 0 }) }
c! {
    fn CGColorSpaceCreateDeviceRGB() -> Ref { objc_retain(space(1)) } fn CGColorSpaceCreateDeviceGray() -> Ref { objc_retain(space(0)) } fn CGColorSpaceCreateDeviceCMYK() -> Ref { objc_retain(space(2)) } fn CGColorSpaceCreatePattern(_b: Ref) -> Ref { objc_retain(space(6)) }
    fn CGColorSpaceCreateWithName(n: Ref) -> Ref { let t = string(n); objc_retain(space(if t.contains("Gray") { 0 } else if t.contains("CMYK") { 2 } else { 1 })) }
    fn CGColorSpaceCreateWithICCProfile(d: Ref) -> Ref { CGColorSpaceCreateWithICCData(d) }
    // Il profilo dice di che colori parla ai byte 16-19; per il resto è sRGB.
    fn CGColorSpaceCreateWithICCData(d: Ref) -> Ref { objc_retain(space(match data(d).get(16..20) { Some(b"GRAY") => 0, Some(b"CMYK") => 2, _ => 1 })) }
    fn CGColorSpaceCreateICCBased(n: usize, _r: usize, _p: Ref, _o: Ref) -> Ref { objc_retain(space(match n { 1 => 0, 4 => 2, _ => 1 })) }
    fn CGColorSpaceCreateCalibratedRGB(_w: usize, _b: usize, _g: usize, _m: usize) -> Ref { objc_retain(space(1)) } fn CGColorSpaceCreateCalibratedGray(_w: usize, _b: usize, _g: f64) -> Ref { objc_retain(space(0)) }
    fn CGColorSpaceCreateIndexed(base: Ref, last: usize, t: *const u8) -> Ref { let m = model(base); let n = many(m); let table = (0..=last).flat_map(|i| { let v: Vec<f64> = (0..n).map(|k| *t.add(i * n + k) as f64 / 255.0).collect(); dot(rgb(m, &v)).to_ne_bytes() }).collect(); thing(&CGColorSpace, Space { model: 5, name: 0, table }) }
    fn CGColorSpaceGetModel(s: Ref) -> i32 { model(s) } fn CGColorSpaceGetNumberOfComponents(s: Ref) -> usize { many(model(s)) } fn CGColorSpaceIsWideGamutRGB(_s: Ref) -> bool { false } fn CGColorSpaceSupportsOutput(_s: Ref) -> bool { true } fn CGColorSpaceUsesExtendedRange(_s: Ref) -> bool { false }
    fn CGColorSpaceGetName(s: Ref) -> Ref { inside::<Space>(s, &CGColorSpace).map_or(0, |s| s.name) } fn CGColorSpaceCopyName(s: Ref) -> Ref { objc_retain(CGColorSpaceGetName(s)) } fn CGColorSpaceCopyPropertyList(s: Ref) -> Ref { objc_retain(CGColorSpaceGetName(s)) } fn CGColorSpaceCopyICCData(_s: Ref) -> Ref { 0 } fn CGColorSpaceCopyICCProfile(_s: Ref) -> Ref { 0 }

    fn CGColorCreate(s: Ref, v: *const f64) -> Ref { objc_retain(s); thing(&CGColor, Color { space: s, v: core::slice::from_raw_parts(v, many(model(s)) + 1).to_vec(), tile: 0 }) }
    fn CGColorCreateGenericRGB(r: f64, g: f64, b: f64, a: f64) -> Ref { color(1, &[r, g, b, a]) } fn CGColorCreateSRGB(r: f64, g: f64, b: f64, a: f64) -> Ref { color(1, &[r, g, b, a]) } fn CGColorCreateGenericGray(g: f64, a: f64) -> Ref { color(0, &[g, a]) } fn CGColorCreateGenericCMYK(c: f64, m: f64, y: f64, k: f64, a: f64) -> Ref { color(2, &[c, m, y, k, a]) }
    fn CGColorCreateCopy(c: Ref) -> Ref { objc_retain(c) }
    fn CGColorCreateCopyWithAlpha(c: Ref, a: f64) -> Ref { let Some(c) = inside::<Color>(c, &CGColor) else { return 0 }; let mut n = c.clone(); objc_retain(n.space); if let Some(l) = n.v.last_mut() { *l = a; } thing(&CGColor, n) }
    fn CGColorCreateCopyByMatchingToColorSpace(s: Ref, _i: i32, c: Ref, _o: Ref) -> Ref { let v = shade(c); if model(s) == 0 { color(0, &[v[0] * 0.3 + v[1] * 0.59 + v[2] * 0.11, v[3]]) } else { color(1, &v) } }
    fn CGColorCreateWithPattern(s: Ref, p: Ref, v: *const f64) -> Ref { objc_retain(s); objc_retain(p); thing(&CGColor, Color { space: s, v: alloc::vec![if v.is_null() { 1.0 } else { *v }], tile: p }) }
    fn CGColorGetColorSpace(c: Ref) -> Ref { inside::<Color>(c, &CGColor).map_or(0, |c| c.space) } fn CGColorGetNumberOfComponents(c: Ref) -> usize { inside::<Color>(c, &CGColor).map_or(0, |c| c.v.len()) } fn CGColorGetComponents(c: Ref) -> *const f64 { inside::<Color>(c, &CGColor).map_or(core::ptr::null(), |c| c.v.as_ptr()) }
    fn CGColorGetAlpha(c: Ref) -> f64 { inside::<Color>(c, &CGColor).and_then(|c| c.v.last().copied()).unwrap_or(0.0) } fn CGColorGetPattern(c: Ref) -> Ref { inside::<Color>(c, &CGColor).map_or(0, |c| c.tile) }
    fn CGColorEqualToColor(a: Ref, b: Ref) -> bool { a == b || a != 0 && b != 0 && shade(a) == shade(b) }
    fn CGColorGetConstantColor(n: Ref) -> Ref { static mut KNOWN: [Ref; 3] = [0; 3]; let i = match &*string(n) { "kCGColorWhite" => 0, "kCGColorBlack" => 1, _ => 2 }; let p = &mut (*&raw mut KNOWN)[i]; if *p == 0 { *p = color(0, &[[1.0, 1.0], [0.0, 1.0], [0.0, 0.0]][i]); } *p }
}

// Byte presi e dati.
/// Un pezzo di memoria e come renderlo: la funzione, il suo dato, che cosa passarle.
pub enum Bytes { Theirs(*const u8, usize, usize, usize), Ours(Ref) }
impl Drop for Bytes { fn drop(&mut self) { unsafe { match *self { Bytes::Theirs(p, n, f, i) => if f != 0 { core::mem::transmute::<usize, extern "C" fn(usize, *const u8, usize)>(arm::to(f))(i, p, n) }, Bytes::Ours(d) => objc_release(d) } } } }
impl Bytes { pub unsafe fn all(&self) -> &[u8] { match *self { Bytes::Theirs(p, n, ..) => if p.is_null() { &[] } else { core::slice::from_raw_parts(p, n) }, Bytes::Ours(d) => { let (p, n): (*const u8, usize) = (send!(d, "bytes" => *const u8), send!(d, "length")); if p.is_null() { &[] } else { core::slice::from_raw_parts(p, n) } } } } }
pub enum Sink { Data(Ref), Calls(usize, usize, usize) }
impl Sink { pub unsafe fn put(&self, b: &[u8]) { match *self { Sink::Data(d) => cf::CFDataAppendBytes(d, b.as_ptr(), b.len() as isize), Sink::Calls(i, f, _) => { core::mem::transmute::<usize, extern "C" fn(usize, *const u8, usize) -> usize>(arm::to(f))(i, b.as_ptr(), b.len()); } } } }
impl Drop for Sink { fn drop(&mut self) { unsafe { match *self { Sink::Data(d) => objc_release(d), Sink::Calls(i, _, f) => if f != 0 { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(f))(i) } } } } }
unsafe fn owned(b: Vec<u8>) -> Ref { thing(&CGDataProvider, Bytes::Ours(made(Data(b)))) }
c! {
    fn CGDataProviderCreateWithData(i: usize, p: *const u8, n: usize, free: usize) -> Ref { thing(&CGDataProvider, Bytes::Theirs(p, n, free, i)) }
    fn CGDataProviderCreateWithCFData(d: Ref) -> Ref { if d == 0 { return 0; } thing(&CGDataProvider, Bytes::Ours(objc_retain(d))) }
    fn CGDataProviderCreateWithURL(u: Ref) -> Ref { folder::slurp(&alloc::string::String::from_utf8_lossy(&cf::path(u))).map_or(0, |b| owned(b)) }
    fn CGDataProviderCreateWithFilename(p: *const u8) -> Ref { folder::slurp(&text(p)).map_or(0, |b| owned(b)) }
    // `version, getBytes, skip, rewind, release`: si legge tutto subito.
    fn CGDataProviderCreateSequential(i: usize, c: *const usize) -> Ref {
        let (read, free) = (core::mem::transmute::<usize, extern "C" fn(usize, *mut u8, usize) -> usize>(arm::to(*c.add(1))), *c.add(4));
        let (mut v, mut b) = (Vec::new(), alloc::vec![0u8; 65536]);
        loop { let n = read(i, b.as_mut_ptr(), b.len()); if n == 0 { break; } v.extend_from_slice(&b[..n.min(65536)]); }
        if free != 0 { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(free))(i); }
        owned(v)
    }
    // `version, getBytePointer, releaseBytePointer, getBytesAtPosition, releaseInfo`.
    fn CGDataProviderCreateDirect(i: usize, n: i64, c: *const usize) -> Ref {
        let n = n.max(0) as usize;
        let v = if *c.add(1) != 0 { let p = core::mem::transmute::<usize, extern "C" fn(usize) -> *const u8>(arm::to(*c.add(1)))(i); let v = core::slice::from_raw_parts(p, n).to_vec(); if *c.add(2) != 0 { core::mem::transmute::<usize, extern "C" fn(usize, *const u8)>(arm::to(*c.add(2)))(i, p); } v }
            else { let mut v = alloc::vec![0; n]; core::mem::transmute::<usize, extern "C" fn(usize, *mut u8, i64, usize) -> usize>(arm::to(*c.add(3)))(i, v.as_mut_ptr(), 0, n); v };
        if *c.add(4) != 0 { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(*c.add(4)))(i); }
        owned(v)
    }
    fn CGDataProviderCopyData(p: Ref) -> Ref { match inside::<Bytes>(p, &CGDataProvider) { Some(b) => made(Data(b.all().to_vec())), None => 0 } }
    fn CGDataConsumerCreateWithCFData(d: Ref) -> Ref { thing(&CGDataConsumer, Sink::Data(objc_retain(d))) }
    fn CGDataConsumerCreate(i: usize, c: *const usize) -> Ref { thing(&CGDataConsumer, Sink::Calls(i, *c, *c.add(1))) }
}

// Le immagini.
/// Come stanno i punti in memoria: byte per punto, dove stanno rosso, verde, blu e copertura, e se i colori sono già moltiplicati.
#[derive(Clone, Copy, Default, PartialEq)] struct Form { step: usize, at: [usize; 4], alpha: u8, wide: bool }
const PRE: u8 = 1;
const POST: u8 = 2;
/// Quella che usa anche lo schermo.
const NATIVE: Form = Form { step: 4, at: [2, 1, 0, 3], alpha: PRE, wide: false };
fn form(depth: usize, bits: usize, model: i32, info: u32) -> Form {
    let (n, step, kind) = (many(model), bits / 8, info & 0x1F);
    let wide = depth == 16;
    let alpha = match kind { 1 | 2 => PRE, 3 | 4 | 7 => POST, _ => 0 };
    let first = matches!(kind, 2 | 4 | 6);
    // Dei colori a 16 bit si guarda la metà alta.
    let k = |i: usize| if wide { i * 2 + (info & 0x7000 == 0x1000) as usize } else { i };
    if kind == 7 { return Form { step: 1, at: [0; 4], alpha: 3, wide: false }; }
    let c = |i: usize| i + first as usize;
    let mut at = if n == 1 { [c(0), c(0), c(0), if first { 0 } else { 1 }] } else { [c(0), c(1), c(2), if first { 0 } else { n }] };
    if step == 4 && !wide && info & 0x7000 == 0x2000 { at = at.map(|i| 3 - i); }
    Form { step: step.max(1), at: at.map(k), alpha, wide }
}
impl Form {
    fn get(&self, p: &[u8]) -> u32 {
        if *self == NATIVE { return u32::from_le_bytes([p[0], p[1], p[2], p[3]]); }
        let b = |i: usize| p.get(self.at[i]).copied().unwrap_or(0) as u32;
        match self.alpha { 3 => (p[0] as u32) << 24, 0 => 255 << 24 | b(0) << 16 | b(1) << 8 | b(2), PRE => b(3) << 24 | b(0) << 16 | b(1) << 8 | b(2), _ => { let a = b(3); let m = |v: u32| (v * a + 127) / 255; a << 24 | m(b(0)) << 16 | m(b(1)) << 8 | m(b(2)) } }
    }
    fn put(&self, p: &mut [u8], v: u32) {
        if *self == NATIVE { p[..4].copy_from_slice(&v.to_le_bytes()); return; }
        let a = v >> 24;
        if self.alpha == 3 { p[0] = a as u8; return; }
        let u = |s: u32| { let c = v >> s & 255; if self.alpha == POST && a != 0 { ((c * 255 + a / 2) / a).min(255) as u8 } else { c as u8 } };
        if self.at[0] == self.at[1] { p[self.at[0]] = ((u(16) as u32 * 77 + u(8) as u32 * 150 + u(0) as u32 * 29) >> 8) as u8; } else { for (i, s) in [16, 8, 0].into_iter().enumerate() { p[self.at[i]] = u(s); } }
        if self.alpha != 0 { p[self.at[3]] = a as u8; }
    }
}
pub struct Image { pub w: usize, pub h: usize, depth: usize, bits: usize, step: usize, space: Ref, info: u32, from: Ref, pub stencil: bool, flip: bool, smooth: bool, veil: Ref, seen: Option<Rc<Vec<u32>>> }
impl Drop for Image { fn drop(&mut self) { unsafe { objc_release(self.space); objc_release(self.from); objc_release(self.veil); } } }
impl Image {
    // I suoi punti, tutti nella nostra forma. Uno stampo dà quanto copre.
    pub unsafe fn dots(&mut self) -> Rc<Vec<u32>> {
        if let Some(s) = &self.seen { return s.clone(); }
        let b = match inside::<Bytes>(self.from, &CGDataProvider) { Some(b) => b.all(), None => &[] };
        let m = model(self.space);
        let mut v = Vec::with_capacity(self.w * self.h);
        let f = form(self.depth, self.bits, if self.stencil { 0 } else { m }, if self.stencil { 0 } else { self.info });
        let table: &[u8] = inside::<Space>(self.space, &CGColorSpace).map_or(&[], |s| &s.table);
        for y in 0..self.h {
            let row = b.get(y * self.step..).unwrap_or(&[]);
            for x in 0..self.w {
                // Meno di un byte per punto: grigi, tabelle, stampi.
                let small = |x: usize| { let i = x * self.bits; row.get(i / 8).map_or(0, |b| (*b as usize >> (8 - self.bits - i % 8)) & ((1 << self.bits) - 1)) };
                v.push(if self.stencil || self.bits < 8 || m == 5 {
                    let i = if self.bits < 8 { small(x) } else { row.get(x * f.step).copied().unwrap_or(0) as usize };
                    if m == 5 && !self.stencil { table.get(i * 4..i * 4 + 4).map_or(0, |c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])) } else {
                        let g = (i * 255 / ((1usize << self.bits.min(8)) - 1)) as u32;
                        let g = if self.flip { 255 - g } else { g };
                        if self.stencil { (255 - g) << 24 } else { 255 << 24 | g * 0x10101 }
                    }
                } else { row.get(x * f.step..(x + 1) * f.step).map_or(0, |p| f.get(p)) });
            }
        }
        if let Some(k) = inside::<Image>(self.veil, &CGImage) {
            let (d, kw, kh, st) = (k.dots(), k.w, k.h, k.stencil);
            for (i, p) in v.iter_mut().enumerate() { let q = d[(i / self.w * kh / self.h) * kw + i % self.w * kw / self.w]; *p = part(*p, if st { q >> 24 } else { gray(q) }); }
        }
        let v = Rc::new(v);
        // I byte del programma non cambiano finché l'immagine vive: basta guardarli una volta.
        self.seen = Some(v.clone());
        v
    }
}
fn gray(p: u32) -> u32 { ((p >> 16 & 255) * 77 + (p >> 8 & 255) * 150 + (p & 255) * 29) >> 8 }
/// Un'immagine dai nostri punti.
pub unsafe fn picture(w: usize, h: usize, v: Vec<u32>) -> Ref { let v = Rc::new(v); thing(&CGImage, Image { w, h, depth: 8, bits: 32, step: w * 4, space: objc_retain(space(1)), info: 0x2002, from: owned(core::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 4).to_vec()), stencil: false, flip: false, smooth: true, veil: 0, seen: Some(v) }) }
pub unsafe fn image<'a>(r: Ref) -> Option<&'a mut Image> { inside(r, &CGImage) }
c! {
    fn CGImageCreate(w: usize, h: usize, depth: usize, bits: usize, step: usize, s: Ref, info: u32, from: Ref, dec: *const f64, smooth: bool, _i: i32) -> Ref { if w == 0 || h == 0 { return 0; } thing(&CGImage, Image { w, h, depth, bits, step, space: objc_retain(s), info, from: objc_retain(from), stencil: false, flip: !dec.is_null() && *dec > *dec.add(1), smooth, veil: 0, seen: None }) }
    fn CGImageMaskCreate(w: usize, h: usize, depth: usize, bits: usize, step: usize, from: Ref, dec: *const f64, smooth: bool) -> Ref { if w == 0 || h == 0 { return 0; } thing(&CGImage, Image { w, h, depth, bits, step, space: 0, info: 0, from: objc_retain(from), stencil: true, flip: !dec.is_null() && *dec > *dec.add(1), smooth, veil: 0, seen: None }) }
    fn CGImageCreateCopy(i: Ref) -> Ref { objc_retain(i) }
    fn CGImageCreateCopyWithColorSpace(i: Ref, _s: Ref) -> Ref { objc_retain(i) }
    fn CGImageCreateWithMask(i: Ref, k: Ref) -> Ref { let Some(o) = image(i) else { return 0 }; thing(&CGImage, Image { w: o.w, h: o.h, depth: o.depth, bits: o.bits, step: o.step, space: objc_retain(o.space), info: o.info, from: objc_retain(o.from), stencil: o.stencil, flip: o.flip, smooth: o.smooth, veil: objc_retain(k), seen: None }) }
    fn CGImageCreateWithImageInRect(i: Ref, r: Rect) -> Ref { let Some(o) = image(i) else { return 0 }; let r = r.whole().both(rect(0.0, 0.0, o.w as f64, o.h as f64)); if r.void() { return 0; } let (d, x, y, w, h) = (o.dots(), r.at.x as usize, r.at.y as usize, r.size.w as usize, r.size.h as usize); picture(w, h, (y..y + h).flat_map(|k| d[k * o.w + x..k * o.w + x + w].iter().copied()).collect()) }
    fn CGImageGetWidth(i: Ref) -> usize { image(i).map_or(0, |i| i.w) } fn CGImageGetHeight(i: Ref) -> usize { image(i).map_or(0, |i| i.h) } fn CGImageGetBitsPerComponent(i: Ref) -> usize { image(i).map_or(0, |i| i.depth) } fn CGImageGetBitsPerPixel(i: Ref) -> usize { image(i).map_or(0, |i| i.bits) } fn CGImageGetBytesPerRow(i: Ref) -> usize { image(i).map_or(0, |i| i.step) }
    fn CGImageGetColorSpace(i: Ref) -> Ref { image(i).map_or(0, |i| i.space) } fn CGImageGetBitmapInfo(i: Ref) -> u32 { image(i).map_or(0, |i| i.info) } fn CGImageGetAlphaInfo(i: Ref) -> u32 { image(i).map_or(0, |i| i.info & 0x1F) } fn CGImageGetDataProvider(i: Ref) -> Ref { image(i).map_or(0, |i| i.from) } fn CGImageIsMask(i: Ref) -> bool { image(i).is_some_and(|i| i.stencil) } fn CGImageGetShouldInterpolate(i: Ref) -> bool { image(i).is_some_and(|i| i.smooth) } fn CGImageGetRenderingIntent(_i: Ref) -> i32 { 0 } fn CGImageGetDecode(_i: Ref) -> usize { 0 }
}

// I tracciati.
#[derive(Clone, Copy, PartialEq)] pub enum Seg { M(Point), L(Point), Q(Point, Point), C(Point, Point, Point), Z }
use Seg::*;
#[derive(Clone, Default, PartialEq)] pub struct Path(pub Vec<Seg>);
fn p(x: f64, y: f64) -> Point { Point { x, y } }
impl Path {
    pub fn through(&self, m: Affine) -> Path { Path(self.0.iter().map(|s| match *s { M(a) => M(m.of(a)), L(a) => L(m.of(a)), Q(a, b) => Q(m.of(a), m.of(b)), C(a, b, c) => C(m.of(a), m.of(b), m.of(c)), Z => Z }).collect()) }
    fn points(&self) -> impl Iterator<Item = Point> + '_ { self.0.iter().flat_map(|s| { let (n, v) = s.list(); v.into_iter().take(n) }) }
    pub fn frame(&self) -> Rect { hull(self.points()) }
    // Dove si è arrivati; dopo una chiusura, dove era cominciato.
    fn here(&self) -> Option<Point> { match *self.0.last()? { M(a) | L(a) | Q(_, a) | C(_, _, a) => Some(a), Z => self.0.iter().rev().find_map(|s| if let M(a) = s { Some(*a) } else { None }) } }
    pub fn rect(&mut self, r: Rect) { let c = corners(r); self.0.extend([M(c[0]), L(c[1]), L(c[2]), L(c[3]), Z]); }
    fn curve(&mut self, m: Affine, a: f64, b: f64) {
        // Pezzi di un quarto di giro al massimo, ognuno una curva.
        let n = ceil((b - a).abs() / 1.5708).max(1.0) as usize;
        let k = (b - a) / n as f64;
        let h = 4.0 / 3.0 * libm::tan(k / 4.0);
        for i in 0..n { let (t, u) = (a + k * i as f64, a + k * (i + 1) as f64); let ((s, c), (z, w)) = (libm::sincos(t), libm::sincos(u)); self.0.push(C(m.of(p(c - h * s, s + h * c)), m.of(p(w + h * z, z - h * w)), m.of(p(w, z)))); }
    }
    fn arc(&mut self, m: Affine, c: Point, r: f64, a: f64, mut b: f64, clock: bool) {
        let turn = core::f64::consts::TAU;
        if !clock { while b < a { b += turn; } if b - a > turn { b = a + (b - a) % turn; } } else { while b > a { b -= turn; } if a - b > turn { b = a - (a - b) % turn; } }
        let m = sized(r, r).then(moved(c.x, c.y)).then(m);
        let (s, k) = libm::sincos(a);
        let from = m.of(p(k, s));
        self.0.push(if self.0.is_empty() { M(from) } else { L(from) });
        self.curve(m, a, b);
    }
    pub fn oval(&mut self, m: Affine, r: Rect) { let r = r.plain(); let m = sized(r.size.w / 2.0, r.size.h / 2.0).then(moved(r.at.x + r.size.w / 2.0, r.at.y + r.size.h / 2.0)).then(m); self.0.push(M(m.of(p(1.0, 0.0)))); self.curve(m, 0.0, core::f64::consts::TAU); self.0.push(Z); }
    pub fn round(&mut self, m: Affine, r: Rect, w: f64, h: f64) {
        let r = r.plain();
        let (w, h) = (w.min(r.size.w / 2.0), h.min(r.size.h / 2.0));
        if w <= 0.0 || h <= 0.0 { let mut q = Path::default(); q.rect(r); self.0.extend(q.through(m).0); return; }
        let q = core::f64::consts::FRAC_PI_2;
        self.0.push(M(m.of(p(r.right(), r.at.y + h))));
        for (i, (x, y)) in [(r.right() - w, r.top() - h), (r.at.x + w, r.top() - h), (r.at.x + w, r.at.y + h), (r.right() - w, r.at.y + h)].into_iter().enumerate() { let k = sized(w, h).then(moved(x, y)).then(m); let (s, c) = libm::sincos(q * i as f64); self.0.push(L(k.of(p(c, s)))); self.curve(k, q * i as f64, q * (i + 1) as f64); }
        self.0.push(Z);
    }
    // Spezzate, e se si chiudono.
    fn flat(&self, m: Affine) -> Vec<(Vec<Point>, bool)> {
        let mut o: Vec<(Vec<Point>, bool)> = Vec::new();
        let mut first = p(0.0, 0.0);
        for s in &self.0 {
            if let M(a) = *s { first = m.of(a); o.push((alloc::vec![first], false)); continue; }
            if o.last().is_none_or(|l| l.1) { o.push((alloc::vec![first], false)); }
            let Some((v, shut)) = o.last_mut() else { continue };
            let from = v[v.len() - 1];
            let far = |a: Point, b: Point| hypot(a.x - b.x, a.y - b.y);
            match *s {
                L(a) => v.push(m.of(a)),
                Q(a, b) => { let (a, b) = (m.of(a), m.of(b)); let n = steps(far(from, a) + far(a, b)); v.extend((1..=n).map(|i| { let t = i as f64 / n as f64; let u = 1.0 - t; let k = [u * u, 2.0 * u * t, t * t]; p(from.x * k[0] + a.x * k[1] + b.x * k[2], from.y * k[0] + a.y * k[1] + b.y * k[2]) })); }
                C(a, b, c) => { let (a, b, c) = (m.of(a), m.of(b), m.of(c)); let n = steps(far(from, a) + far(a, b) + far(b, c)); v.extend((1..=n).map(|i| { let t = i as f64 / n as f64; let u = 1.0 - t; let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t]; p(from.x * k[0] + a.x * k[1] + b.x * k[2] + c.x * k[3], from.y * k[0] + a.y * k[1] + b.y * k[2] + c.y * k[3]) })); }
                _ => *shut = true,
            }
        }
        o
    }
}
fn steps(far: f64) -> usize { (sqrt(far) * 1.3) as usize % 200 + 2 }
impl Seg { fn list(&self) -> (usize, [Point; 3]) { let z = p(0.0, 0.0); match *self { M(a) | L(a) => (1, [a, z, z]), Q(a, b) => (2, [a, b, z]), C(a, b, c) => (3, [a, b, c]), Z => (0, [z; 3]) } } }
pub unsafe fn path<'a>(r: Ref) -> Option<&'a mut Path> { inside(r, &CGPath) }
unsafe fn by(m: *const Affine) -> Affine { if m.is_null() { SAME } else { *m } }
unsafe fn made_path(f: impl FnOnce(&mut Path)) -> Ref { let mut q = Path::default(); f(&mut q); thing(&CGPath, q) }
macro_rules! on { ($r:ident $q:ident $b:expr) => { if let Some($q) = path($r) { $b; } } }
c! {
    fn CGPathCreateMutable() -> Ref { thing(&CGPath, Path::default()) } fn CGPathCreateCopy(r: Ref) -> Ref { path(r).map_or(0, |q| thing(&CGPath, q.clone())) } fn CGPathCreateMutableCopy(r: Ref) -> Ref { CGPathCreateCopy(r) } fn CGPathCreateCopyByTransformingPath(r: Ref, m: *const Affine) -> Ref { path(r).map_or(0, |q| thing(&CGPath, q.through(by(m)))) } fn CGPathCreateMutableCopyByTransformingPath(r: Ref, m: *const Affine) -> Ref { CGPathCreateCopyByTransformingPath(r, m) }
    fn CGPathCreateWithRect(r: Rect, m: *const Affine) -> Ref { made_path(|q| CGPathAddRectTo(q, by(m), r)) } fn CGPathCreateWithEllipseInRect(r: Rect, m: *const Affine) -> Ref { made_path(|q| q.oval(by(m), r)) } fn CGPathCreateWithRoundedRect(r: Rect, w: f64, h: f64, m: *const Affine) -> Ref { made_path(|q| q.round(by(m), r, w, h)) }
    fn CGPathCreateCopyByStrokingPath(r: Ref, m: *const Affine, w: f64, cap: i32, join: i32, limit: f64) -> Ref { path(r).map_or(0, |q| made_path(|o| for v in stroke(&q.flat(SAME), w, cap, join, limit) { for (i, a) in v.iter().enumerate() { let a = by(m).of(*a); o.0.push(if i == 0 { M(a) } else { L(a) }); } o.0.push(Z); })) }
    fn CGPathCreateCopyByDashingPath(r: Ref, m: *const Affine, phase: f64, v: *const f64, n: usize) -> Ref { path(r).map_or(0, |q| made_path(|o| for (l, _) in dashes(q.flat(SAME), phase, core::slice::from_raw_parts(v, n)) { for (i, a) in l.iter().enumerate() { let a = by(m).of(*a); o.0.push(if i == 0 { M(a) } else { L(a) }); } })) }
    fn CGPathMoveToPoint(r: Ref, m: *const Affine, x: f64, y: f64) { on!(r q q.0.push(M(by(m).of(p(x, y))))) } fn CGPathAddLineToPoint(r: Ref, m: *const Affine, x: f64, y: f64) { on!(r q q.0.push(L(by(m).of(p(x, y))))) }
    fn CGPathAddQuadCurveToPoint(r: Ref, m: *const Affine, a: f64, b: f64, x: f64, y: f64) { let m = by(m); on!(r q q.0.push(Q(m.of(p(a, b)), m.of(p(x, y))))) } fn CGPathAddCurveToPoint(r: Ref, m: *const Affine, a: f64, b: f64, c: f64, d: f64, x: f64, y: f64) { let m = by(m); on!(r q q.0.push(C(m.of(p(a, b)), m.of(p(c, d)), m.of(p(x, y))))) }
    fn CGPathCloseSubpath(r: Ref) { on!(r q if q.0.last().is_some_and(|l| *l != Z) { q.0.push(Z) }) } fn CGPathAddRect(r: Ref, m: *const Affine, k: Rect) { on!(r q CGPathAddRectTo(q, by(m), k)) } fn CGPathAddRects(r: Ref, m: *const Affine, k: *const Rect, n: usize) { on!(r q for i in 0..n { CGPathAddRectTo(q, by(m), *k.add(i)) }) }
    fn CGPathAddLines(r: Ref, m: *const Affine, v: *const Point, n: usize) { on!(r q for i in 0..n { let a = by(m).of(*v.add(i)); q.0.push(if i == 0 { M(a) } else { L(a) }) }) } fn CGPathAddEllipseInRect(r: Ref, m: *const Affine, k: Rect) { on!(r q q.oval(by(m), k)) } fn CGPathAddRoundedRect(r: Ref, m: *const Affine, k: Rect, w: f64, h: f64) { on!(r q q.round(by(m), k, w, h)) }
    fn CGPathAddArc(r: Ref, m: *const Affine, x: f64, y: f64, d: f64, a: f64, b: f64, clock: bool) { on!(r q q.arc(by(m), p(x, y), d, a, b, clock)) } fn CGPathAddRelativeArc(r: Ref, m: *const Affine, x: f64, y: f64, d: f64, a: f64, k: f64) { on!(r q q.arc(by(m), p(x, y), d, a, a + k, k < 0.0)) } fn CGPathAddArcToPoint(r: Ref, m: *const Affine, a: f64, b: f64, x: f64, y: f64, d: f64) { on!(r q bend(q, by(m), p(a, b), p(x, y), d)) }
    fn CGPathAddPath(r: Ref, m: *const Affine, o: Ref) { let Some(o) = path(o).map(|o| o.through(by(m))) else { return }; on!(r q q.0.extend(o.0)) }
    fn CGPathIsEmpty(r: Ref) -> bool { path(r).is_none_or(|q| q.0.is_empty()) } fn CGPathEqualToPath(a: Ref, b: Ref) -> bool { match (path(a), path(b)) { (Some(a), Some(b)) => a == b, _ => a == b } } fn CGPathGetCurrentPoint(r: Ref) -> Point { path(r).and_then(|q| q.here()).unwrap_or(p(0.0, 0.0)) }
    fn CGPathGetBoundingBox(r: Ref) -> Rect { path(r).map_or(NONE, |q| q.frame()) } fn CGPathGetPathBoundingBox(r: Ref) -> Rect { path(r).map_or(NONE, |q| hull(q.flat(SAME).into_iter().flat_map(|l| l.0))) } fn CGPathIsRect(r: Ref, to: *mut Rect) -> bool { let Some(q) = path(r) else { return false }; let k = q.frame(); let mut s = Path::default(); s.rect(k); let is = q.0.len() == 5 && q.points().all(|a| (a.x == k.at.x || a.x == k.right()) && (a.y == k.at.y || a.y == k.top())); if is && !to.is_null() { *to = k; } is }
    fn CGPathContainsPoint(r: Ref, m: *const Affine, at: Point, even: bool) -> bool { path(r).is_some_and(|q| within(&q.flat(SAME), by(m).of(at), even)) }
    // A ogni pezzo: che cosa è (0 vai, 1 linea, 2 e 3 curve, 4 chiudi) e i suoi punti.
    fn CGPathApply(r: Ref, i: usize, f: extern "C" fn(usize, *const (i32, *const Point))) { let f = arm::fun(f); on!(r q for s in q.clone().0 { let v = s.list().1; f(i, &(kind_of(&s), v.as_ptr())) }) }
    fn CGPathApplyWithBlock(r: Ref, b: usize) { let f = core::mem::transmute::<usize, extern "C" fn(usize, *const (i32, *const Point))>(arm::to((*(b as *const block::Block)).run)); CGPathApply(r, b, f) }
}
fn kind_of(s: &Seg) -> i32 { match s { M(_) => 0, L(_) => 1, Q(..) => 2, C(..) => 3, Z => 4 } }
#[allow(non_snake_case)] fn CGPathAddRectTo(q: &mut Path, m: Affine, r: Rect) { let mut k = Path::default(); k.rect(r); q.0.extend(k.through(m).0); }
/// Un angolo smussato con un arco di raggio `d` fra dove si è, `a` e `b`.
fn bend(q: &mut Path, m: Affine, a: Point, b: Point, d: f64) {
    let Some(o) = q.here().map(|h| m.back().of(h)) else { return };
    let unit = |u: Point, v: Point| { let l = hypot(v.x - u.x, v.y - u.y).max(1e-9); p((v.x - u.x) / l, (v.y - u.y) / l) };
    let (u, v) = (unit(a, o), unit(a, b));
    let cross = u.x * v.y - u.y * v.x;
    if cross.abs() < 1e-6 || d <= 0.0 { q.0.push(L(m.of(a))); return; }
    let half = libm::acos((u.x * v.x + u.y * v.y).clamp(-1.0, 1.0)) / 2.0;
    let (l, h) = (d / libm::tan(half), d / libm::sin(half));
    let w = unit(p(0.0, 0.0), p(u.x + v.x, u.y + v.y));
    let c = p(a.x + w.x * h, a.y + w.y * h);
    let (s, e) = (p(a.x + u.x * l, a.y + u.y * l), p(a.x + v.x * l, a.y + v.y * l));
    q.arc(m, c, d, libm::atan2(s.y - c.y, s.x - c.x), libm::atan2(e.y - c.y, e.x - c.x), cross > 0.0);
}
fn within(v: &[(Vec<Point>, bool)], a: Point, even: bool) -> bool {
    let mut n = 0;
    for (l, _) in v { for (i, s) in l.iter().enumerate() { let e = l[(i + 1) % l.len()]; if (s.y <= a.y) != (e.y <= a.y) && s.x + (a.y - s.y) / (e.y - s.y) * (e.x - s.x) > a.x { n += if e.y > s.y { 1 } else { -1 }; } } }
    if even { n & 1 != 0 } else { n != 0 }
}
fn dashes(v: Vec<(Vec<Point>, bool)>, phase: f64, d: &[f64]) -> Vec<(Vec<Point>, bool)> {
    let total: f64 = d.iter().sum();
    if d.is_empty() || total <= 0.0 { return v; }
    let mut o = Vec::new();
    for (mut l, shut) in v {
        if shut { l.push(l[0]); }
        let (mut i, mut left) = (0, phase % (total * 2.0));
        if left < 0.0 { left += total * 2.0; }
        while left >= d[i % d.len()] { left -= d[i % d.len()]; i += 1; }
        let mut left = d[i % d.len()] - left;
        let mut now = alloc::vec![l[0]];
        for w in l.windows(2) {
            let (far, mut done) = (hypot(w[1].x - w[0].x, w[1].y - w[0].y), 0.0);
            while far - done > left {
                done += left;
                let t = done / far;
                let a = p(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
                now.push(a);
                if i % 2 == 0 { o.push((core::mem::take(&mut now), false)); }
                now = alloc::vec![a];
                i += 1;
                left = d[i % d.len()].max(1e-3);
            }
            left -= far - done;
            now.push(w[1]);
        }
        if i % 2 == 0 && now.len() > 1 { o.push((now, false)); }
    }
    o
}
/// Il contorno di una linea spessa: un poligono per tratto, per angolo, per punta, tutti girati dalla stessa parte.
fn stroke(v: &[(Vec<Point>, bool)], w: f64, cap: i32, join: i32, limit: f64) -> Vec<Vec<Point>> {
    let mut o: Vec<Vec<Point>> = Vec::new();
    let r = w / 2.0;
    let mut add = |mut v: Vec<Point>| { let a: f64 = (0..v.len()).map(|i| { let (a, b) = (v[i], v[(i + 1) % v.len()]); a.x * b.y - b.x * a.y }).sum(); if a < 0.0 { v.reverse(); } o.push(v); };
    let disc = |c: Point| { let n = (steps(r * 6.0) * 2).max(8); (0..n).map(|i| { let (s, k) = libm::sincos(core::f64::consts::TAU * i as f64 / n as f64); p(c.x + k * r, c.y + s * r) }).collect::<Vec<_>>() };
    for (l, shut) in v {
        let mut l: Vec<Point> = l.iter().enumerate().filter(|(i, a)| *i == 0 || l[i - 1] != **a).map(|e| *e.1).collect();
        if *shut && l.len() > 1 && l[0] == l[l.len() - 1] { l.pop(); }
        if l.len() < 2 { if cap == 1 { add(disc(l[0])); } else if cap == 2 { let c = l[0]; add(corners(rect(c.x - r, c.y - r, w, w)).to_vec()); } continue; }
        let n = l.len();
        let dir = |i: usize| { let (a, b) = (l[i], l[(i + 1) % n]); let k = hypot(b.x - a.x, b.y - a.y); p((b.x - a.x) / k, (b.y - a.y) / k) };
        let last = if *shut { n } else { n - 1 };
        for i in 0..last {
            let (mut a, mut b, d) = (l[i], l[(i + 1) % n], dir(i));
            if cap == 2 && !shut { if i == 0 { a = p(a.x - d.x * r, a.y - d.y * r); } if i + 1 == last { b = p(b.x + d.x * r, b.y + d.y * r); } }
            let (x, y) = (-d.y * r, d.x * r);
            add(alloc::vec![p(a.x + x, a.y + y), p(b.x + x, b.y + y), p(b.x - x, b.y - y), p(a.x - x, a.y - y)]);
            if i + 1 == last && !shut { continue; }
            // L'angolo con il tratto dopo.
            let (c, e) = (l[(i + 1) % n], dir((i + 1) % n));
            let cross = d.x * e.y - d.y * e.x;
            if join == 1 { if w > 1.0 { add(disc(c)); } continue; }
            let s = if cross > 0.0 { -r } else { r };
            let (u, z) = (p(c.x - d.y * s, c.y + d.x * s), p(c.x - e.y * s, c.y + e.x * s));
            let half = sqrt(((1.0 + d.x * e.x + d.y * e.y) / 2.0).max(0.0));
            if join == 0 && half > 1e-6 && 1.0 / half <= limit { let m = p((u.x + z.x) / 2.0 - c.x, (u.y + z.y) / 2.0 - c.y); let k = 1.0 / (half * half); add(alloc::vec![c, u, p(c.x + m.x * k, c.y + m.y * k), z]); } else { add(alloc::vec![c, u, z]); }
        }
        if cap == 1 && !shut { add(disc(l[0])); add(disc(l[n - 1])); }
    }
    o
}

// La tela.
/// Quanto è coperto ogni punto di un rettangolo; vuoto: del tutto.
#[derive(Clone)] pub struct Cover { x: i32, y: i32, w: i32, h: i32, a: Option<Rc<Vec<u8>>> }
impl Cover {
    fn at(&self, x: i32, y: i32) -> u32 { match &self.a { None => 255, Some(a) => a[((y - self.y) * self.w + x - self.x) as usize] as u32 } }
    fn meet(&self, o: &Cover) -> Cover {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (w, h) = (((self.x + self.w).min(o.x + o.w) - x).max(0), ((self.y + self.h).min(o.y + o.h) - y).max(0));
        let a = (self.a.is_some() || o.a.is_some()).then(|| Rc::new((y..y + h).flat_map(|j| (x..x + w).map(move |i| (i, j))).map(|(i, j)| ((self.at(i, j) * o.at(i, j) + 127) / 255) as u8).collect()));
        Cover { x, y, w, h, a }
    }
}
/// Riempie dei poligoni: 16 righe sottili per punto se è piccolo, 4 se è grande; di lato la misura è esatta.
fn cover<'a>(v: impl Iterator<Item = &'a [Point]> + Clone, even: bool, hard: bool, within: &Cover) -> Cover {
    let r = hull(v.clone().flatten().copied()).whole();
    let none = Cover { x: 0, y: 0, w: 0, h: 0, a: None };
    if r.null() { return none; }
    let (x0, y0) = (r.at.x.clamp(-1e6, 1e6) as i32, r.at.y.clamp(-1e6, 1e6) as i32);
    let k = Cover { x: x0, y: y0, w: (r.right().clamp(-1e6, 1e6) as i32) - x0, h: (r.top().clamp(-1e6, 1e6) as i32) - y0, a: None }.meet(&Cover { a: None, ..within.clone() });
    if k.w <= 0 || k.h <= 0 { return none; }
    // Un rettangolo a punti interi è già la sua misura: è il caso di quasi tutte le finestre.
    let mut l = v.clone();
    if let (Some([a, b, c, d]), None) = (l.next().map(|l| if l.len() == 5 && l[0] == l[4] { &l[..4] } else { l }), l.next()) {
        let whole = |v: f64| (v - libm::rint(v)).abs() < 1e-4;
        if [a.x, a.y, c.x, c.y].into_iter().all(whole) && (a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y || a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x) { return if within.a.is_some() { k.meet(within) } else { k }; }
    }
    let sub = if hard { 1 } else if k.h <= 64 { 16 } else { 4 };
    let mut e: Vec<[f64; 4]> = Vec::new();
    for l in v { for (i, a) in l.iter().enumerate() { let b = l[(i + 1) % l.len()]; if a.y < b.y { e.push([a.x, a.y, b.x, b.y]); } else if b.y < a.y { e.push([b.x, b.y, -a.x, a.y]); let n = e.len() - 1; e[n] = [b.x, -1e9 - b.y, a.x, a.y]; } } }
    // Chi scende ha la prima y nascosta sotto -1e9: così il verso non chiede un campo in più.
    let mut e: Vec<([f64; 4], i32)> = e.into_iter().map(|q| if q[1] < -5e8 { ([q[0], -1e9 - q[1], q[2], q[3]], -1) } else { (q, 1) }).collect();
    e.sort_unstable_by(|a, b| a.0[1].total_cmp(&b.0[1]));
    let mut out = alloc::vec![0u8; (k.w * k.h) as usize];
    let (mut next, mut live, mut hits) = (0, Vec::<([f64; 4], i32)>::new(), Vec::<(f64, i32)>::new());
    let mut row = alloc::vec![0f32; k.w as usize + 2];
    for j in 0..k.h {
        row.fill(0.0);
        for s in 0..sub {
            let y = (k.y + j) as f64 + (s as f64 + 0.5) / sub as f64;
            while next < e.len() && e[next].0[1] <= y { live.push(e[next]); next += 1; }
            live.retain(|q| q.0[3] > y);
            hits.clear();
            hits.extend(live.iter().map(|(q, d)| (q[0] + (y - q[1]) / (q[3] - q[1]) * (q[2] - q[0]), *d)));
            hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut n = 0;
            for i in 0..hits.len().saturating_sub(1) {
                n += hits[i].1;
                if if even { i & 1 != 0 } else { n == 0 } { continue; }
                let (a, b) = ((hits[i].0 - k.x as f64).clamp(0.0, k.w as f64) as f32, (hits[i + 1].0 - k.x as f64).clamp(0.0, k.w as f64) as f32);
                let (a, b) = if hard { (libm::ceilf(a - 0.5), libm::ceilf(b - 0.5)) } else { (a, b) };
                if b <= a { continue; }
                let (p, q) = (a as usize, b as usize);
                if p == q { row[p] += b - a; row[p + 1] -= b - a; } else { let (c, d) = ((p + 1) as f32 - a, b - q as f32); row[p] += c; row[p + 1] += 1.0 - c; row[q] += d - 1.0; row[q + 1] -= d; }
            }
        }
        let mut sum = 0.0;
        for (o, r) in out[(j * k.w) as usize..].iter_mut().zip(&row[..k.w as usize]) { sum += r; *o = (sum * 255.0 / sub as f32 + 0.5) as u8; }
    }
    let k = Cover { a: Some(Rc::new(out)), ..k };
    if within.a.is_some() { k.meet(within) } else { k }
}

/// `v` per `a` su 255.
pub fn part(v: u32, a: u32) -> u32 { if a >= 255 { return v; } let two = |x: u32| { let t = x * a + 0x80_0080; (t + (t >> 8 & 0xFF_00FF)) >> 8 & 0xFF_00FF }; two(v & 0xFF_00FF) | two(v >> 8 & 0xFF_00FF) << 8 }
fn add(a: u32, b: u32) -> u32 { let mut o = 0; for s in [0, 8, 16, 24] { o |= ((a >> s & 255) + (b >> s & 255)).min(255) << s; } o }
pub fn over(d: u32, s: u32) -> u32 { match s >> 24 { 255 => s, 0 if s == 0 => d, a => add(s, part(d, 255 - a)) } }
/// I modi di mescolare: i primi moltiplicano, schiariscono e così via; dal 16 in poi contano solo le due coperture.
fn blend(mode: i32, d: u32, s: u32) -> u32 {
    let (a, b) = (s >> 24, d >> 24);
    match mode {
        0 => over(d, s), 16 => 0, 17 => s, 18 => part(s, b), 19 => part(s, 255 - b), 20 => add(part(s, b), part(d, 255 - a)), 21 => over(s, d), 22 => part(d, a), 23 => part(d, 255 - a), 24 => add(part(s, 255 - b), part(d, a)), 25 => add(part(s, 255 - b), part(d, 255 - a)), 26 | 27 => add(s, d),
        _ => {
            let mut o = (a + b - a * b / 255) << 24;
            for k in [0, 8, 16] {
                let (x, y) = ((s >> k & 255) as f32 / 255.0, (d >> k & 255) as f32 / 255.0);
                let (p, q) = (a as f32 / 255.0, b as f32 / 255.0);
                // `u` e `v` i colori nudi.
                let (u, v) = (if p > 0.0 { x / p } else { 0.0 }, if q > 0.0 { y / q } else { 0.0 });
                let hard = |u: f32, v: f32| if u <= 0.5 { 2.0 * u * v } else { 1.0 - 2.0 * (1.0 - u) * (1.0 - v) };
                let m = match mode { 1 => u * v, 2 => u + v - u * v, 3 => hard(v, u), 4 => u.min(v), 5 => u.max(v), 6 => if u >= 1.0 { 1.0 } else { (v / (1.0 - u)).min(1.0) }, 7 => if u <= 0.0 { 0.0 } else { 1.0 - ((1.0 - v) / u).min(1.0) }, 8 => if u <= 0.5 { v - (1.0 - 2.0 * u) * v * (1.0 - v) } else { v + (2.0 * u - 1.0) * (libm::sqrtf(v) - v) }, 9 => hard(u, v), 10 => (u - v).abs(), 11 => u + v - 2.0 * u * v, _ => u };
                o |= (((x * (1.0 - q) + y * (1.0 - p) + p * q * m) * 255.0 + 0.5) as u32).min(255) << k;
            }
            o
        }
    }
}

/// Un riempimento: un colore, un'immagine ripetuta (`CGPattern`).
#[derive(Clone)] struct Ink { v: [f64; 4], tile: Ref, model: i32 }
#[derive(Clone)] struct State { m: Affine, clip: Cover, fill: Ink, line: Ink, w: f64, cap: i32, join: i32, limit: f64, dash: (f64, Vec<f64>), alpha: f64, mode: i32, smooth: i32, soft: bool, font: Ref, size: f64, text: i32, space: f64, shift: (f64, f64) }
/// Una tela: i suoi punti (nostri o del programma), come sono scritti, e quello che si è scelto finora.
pub struct Canvas { pub at: *mut u8, pub w: usize, pub h: usize, pub step: usize, form: Form, own: Vec<u32>, info: u32, depth: usize, bits: usize, space: Ref, s: State, old: Vec<State>, path: Path, tm: Affine, layers: Vec<(Vec<u32>, *mut u8, usize, Form)>, free: (usize, usize) }
const BLACK: Ink = Ink { v: [0.0, 0.0, 0.0, 1.0], tile: 0, model: 0 };
impl Drop for Canvas { fn drop(&mut self) { unsafe { objc_release(self.space); if self.free.0 != 0 { core::mem::transmute::<usize, extern "C" fn(usize, *mut u8)>(arm::to(self.free.0))(self.free.1, self.at); } } } }
unsafe fn canvas(at: *mut u8, w: usize, h: usize, depth: usize, bits: usize, step: usize, sp: Ref, info: u32) -> Canvas {
    let step = if step == 0 { (w * bits).div_ceil(8).next_multiple_of(4) } else { step };
    let mut own = Vec::new();
    let at = if at.is_null() { own = alloc::vec![0u32; (step * h).div_ceil(4)]; own.as_mut_ptr() as *mut u8 } else { at };
    let clip = Cover { x: 0, y: 0, w: w as i32, h: h as i32, a: None };
    let s = State { m: SAME, clip, fill: BLACK, line: BLACK, w: 1.0, cap: 0, join: 0, limit: 10.0, dash: (0.0, Vec::new()), alpha: 1.0, mode: 0, smooth: 0, soft: true, font: 0, size: 12.0, text: 0, space: 0.0, shift: (0.0, 0.0) };
    Canvas { at, w, h, step, form: form(depth, bits, if sp == 0 { 0 } else { model(sp) }, info), own, info, depth, bits, space: objc_retain(sp), s, old: Vec::new(), path: Path::default(), tm: SAME, layers: Vec::new(), free: (0, 0) }
}
/// Una tela nella forma dello schermo, sui punti dati o sui suoi.
pub unsafe fn sheet(at: *mut u8, w: usize, h: usize) -> Ref { thing(&CGContext, canvas(at, w, h, 8, 32, w * 4, space(1), 0x2002)) }
pub unsafe fn ctx<'a>(r: Ref) -> Option<&'a mut Canvas> { inside(r, &CGContext) }
/// Da dove viene il colore di ogni punto.
enum From<'a> { Flat(u32), Each(&'a dyn Fn(i32, i32) -> u32) }

impl Canvas {
    // Dalle misure del programma ai punti in memoria.
    pub fn m(&self) -> Affine { self.s.m.then(Affine { a: 1.0, b: 0.0, c: 0.0, d: -1.0, x: 0.0, y: self.h as f64 }) }
    pub fn save(&mut self) { self.old.push(self.s.clone()); }
    pub fn back(&mut self) { if let Some(s) = self.old.pop() { self.s = s; } }
    pub fn turn(&mut self, m: Affine) { self.s.m = m.then(self.s.m); }
    pub fn color(&mut self, v: [f64; 4]) { self.s.fill = Ink { v, tile: 0, model: 1 }; self.s.line = self.s.fill.clone(); }
    /// I suoi punti si possono usare così come sono.
    fn plain(&self) -> bool { self.form == NATIVE && (self.at as usize | self.step) & 3 == 0 }
    /// Un pezzo di riga di una tela nella nostra forma.
    unsafe fn row(&mut self, x: i32, y: i32, n: i32) -> &mut [u32] { core::slice::from_raw_parts_mut((self.at.add(y as usize * self.step) as *mut u32).add(x as usize), n as usize) }
    unsafe fn paint(&mut self, k: &Cover, from: From) {
        let mode = self.s.mode;
        let (al, f) = ((self.s.alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u32, self.form);
        if let (0 | 17, 255, true, None, From::Flat(c)) = (mode, al, self.plain(), &k.a, &from) { if mode == 17 || c >> 24 == 255 { for y in k.y..k.y + k.h { self.row(k.x, y, k.w).fill(*c); } return; } }
        for y in k.y..k.y + k.h {
            let row = core::slice::from_raw_parts_mut(self.at.add(y as usize * self.step), self.step);
            for x in k.x..k.x + k.w {
                let c = k.at(x, y);
                if c == 0 { continue; }
                let s = part(match &from { From::Flat(c) => *c, From::Each(g) => g(x, y) }, al);
                let q = &mut row[x as usize * f.step..];
                // Dove si vede solo in parte: il nuovo per quella parte, il resto com'era.
                let n = if mode == 0 { let s = part(s, c); if s == 0 { continue; } if s >> 24 == 255 { s } else { over(f.get(q), s) } } else { let d = f.get(q); let b = blend(mode, d, s); if c == 255 { b } else { add(part(b, c), part(d, 255 - c)) } };
                f.put(q, n);
            }
        }
    }
    unsafe fn ink(&mut self, k: Cover, i: &Ink) {
        if k.w <= 0 || k.h <= 0 { return; }
        if i.tile == 0 { return self.paint(&k, From::Flat(dot(i.v))); }
        let Some(t) = inside::<Tile>(i.tile, &CGPattern) else { return };
        // Un pezzo disegnato una volta, grande come sullo schermo, e poi ripetuto.
        let m = t.m.then(Affine { a: 1.0, b: 0.0, c: 0.0, d: -1.0, x: self.s.shift.0, y: self.h as f64 - self.s.shift.1 });
        let z = m.scale().max(0.01);
        let (sx, sy) = (t.step.w.abs().max(1.0), t.step.h.abs().max(1.0));
        let (w, h) = (ceil(sx * z).clamp(1.0, 4096.0) as usize, ceil(sy * z).clamp(1.0, 4096.0) as usize);
        let own = sheet(core::ptr::null_mut(), w, h);
        let Some(c) = ctx(own) else { return };
        let (kx, ky) = (w as f64 / sx, h as f64 / sy);
        c.s.m = moved(-t.at.at.x, -t.at.at.y).then(sized(kx, ky));
        if !t.colored { c.color(i.v); }
        if t.draw != 0 { core::mem::transmute::<usize, extern "C" fn(usize, Ref)>(arm::to(t.draw))(t.info, own); }
        let back = m.back();
        let fold = |v: f64, n: usize| { let n = n as f64; (v - floor(v / n) * n) as usize };
        let px = &c.own;
        self.paint(&k, From::Each(&|x, y| { let q = back.of(p(x as f64 + 0.5, y as f64 + 0.5)); px[(h - 1 - fold((q.y - t.at.at.y) * ky, h).min(h - 1)) * w + fold((q.x - t.at.at.x) * kx, w).min(w - 1)] }));
        objc_release(own);
    }
    // Riempie un tracciato già in misure della tela (y in su).
    unsafe fn fill(&mut self, q: &Path, even: bool) { let k = self.cover(q, even); let i = self.s.fill.clone(); self.ink(k, &i) }
    fn cover(&self, q: &Path, even: bool) -> Cover { let v = q.flat(self.down()); cover(v.iter().map(|l| &l.0[..]), even, !self.s.soft, &self.s.clip) }
    fn down(&self) -> Affine { Affine { d: -1.0, y: self.h as f64, ..SAME } }
    unsafe fn line(&mut self, q: &Path) {
        let v = dashes(q.through(self.s.m.back()).flat(SAME), self.s.dash.0, &self.s.dash.1);
        let (m, w) = (self.m(), self.s.w.max(1.0 / self.s.m.scale().max(1e-6)));
        // Le curve si spezzano nelle misure del programma: se è molto ingrandito non basta, ma si vede poco.
        let v: Vec<Vec<Point>> = stroke(&v, w, self.s.cap, self.s.join, self.s.limit).into_iter().map(|l| l.into_iter().map(|a| m.of(a)).collect()).collect();
        let k = cover(v.iter().map(|l| &l[..]), false, !self.s.soft, &self.s.clip);
        let i = self.s.line.clone();
        self.ink(k, &i)
    }
    pub unsafe fn fill_path(&mut self, q: &Path) { let q = q.through(self.s.m); self.fill(&q, false) }
    pub unsafe fn fill_rect(&mut self, r: Rect) { let mut q = Path::default(); q.rect(r); self.fill_path(&q) }
    pub unsafe fn stroke_path(&mut self, q: &Path, w: f64) { self.s.w = w; let q = q.through(self.s.m); self.line(&q) }
    unsafe fn clip_to(&mut self, q: &Path, even: bool) {
        // Un rettangolo coi lati sui punti interi non ha bisogno di una maschera.
        let r = self.down().frame(q.frame());
        if q.0.len() == 5 && r.whole() == r && q.points().all(|a| (a.x == q.frame().at.x || a.x == q.frame().right()) && (a.y == q.frame().at.y || a.y == q.frame().top())) {
            let lim = |v: f64| v.clamp(-1e6, 1e6) as i32;
            self.s.clip = self.s.clip.meet(&Cover { x: lim(r.at.x), y: lim(r.at.y), w: lim(r.size.w), h: lim(r.size.h), a: None });
        } else { self.s.clip = self.cover(q, even); }
    }
    pub unsafe fn clip_rect(&mut self, r: Rect) { let mut q = Path::default(); q.rect(r); let q = q.through(self.s.m); self.clip_to(&q, false) }
    fn round(&self) -> Affine { self.m().back() }
    // Un'immagine in un rettangolo: la riga in alto sta in alto. `flip`: capovolta.
    pub unsafe fn image(&mut self, r: Rect, i: &mut Image, from: Rect, flip: bool) {
        let (d, w, h) = (i.dots(), i.w as i32, i.h as i32);
        let r = r.plain();
        if r.void() || from.void() { return; }
        // Dai punti dell'immagine (y in giù) alle misure del programma.
        let (kx, ky) = (r.size.w / from.size.w, r.size.h / from.size.h);
        let m = moved(-from.at.x, -from.at.y).then(if flip { sized(kx, ky).then(moved(r.at.x, r.at.y)) } else { sized(kx, -ky).then(moved(r.at.x, r.top())) }).then(self.m());
        let mut q = Path::default();
        q.rect(from);
        let v = q.flat(m);
        let k = cover(v.iter().map(|l| &l.0[..]), false, false, &self.s.clip);
        if k.w <= 0 || k.h <= 0 { return; }
        let b = m.back();
        let z = m.scale();
        let ink = dot(self.s.fill.v);
        let tint = |c: u32| if i.stencil { part(ink, c >> 24) } else { c };
        let get = |x: i32, y: i32| d[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
        // Grande uguale e al suo posto: si copia a righe.
        if (b.a - 1.0).abs() < 1e-6 && b.b == 0.0 && b.c == 0.0 && (b.d.abs() - 1.0).abs() < 1e-6 && k.a.is_none() && self.plain() && self.s.mode == 0 && self.s.alpha >= 1.0 && !i.stencil {
            let at = |x: i32, y: i32| { let q = b.of(p(x as f64 + 0.5, y as f64 + 0.5)); (floor(q.x) as i32, floor(q.y) as i32) };
            let ((x, y0), (_, y1)) = (at(k.x, k.y), at(k.x, k.y + k.h - 1));
            if (b.x - libm::rint(b.x)).abs() < 1e-3 && (b.y - libm::rint(b.y)).abs() < 1e-3 && x >= 0 && x + k.w <= w && y0.min(y1) >= 0 && y0.max(y1) < h {
                for y in 0..k.h {
                    let from = &d[((if y1 < y0 { y0 - y } else { y0 + y }) * w + x) as usize..][..k.w as usize];
                    for (q, s) in self.row(k.x, k.y + y, k.w).iter_mut().zip(from) { *q = over(*q, *s); }
                }
                return;
            }
        }
        if self.s.smooth == 1 || !i.smooth || (z - 1.0).abs() < 1e-3 && b.b == 0.0 && b.c == 0.0 && (b.x - libm::rint(b.x)).abs() < 1e-3 && (b.y - libm::rint(b.y)).abs() < 1e-3 { return self.paint(&k, From::Each(&|x, y| { let q = b.of(p(x as f64 + 0.5, y as f64 + 0.5)); tint(get(floor(q.x) as i32, floor(q.y) as i32)) })); }
        // Rimpicciolita: la media dei punti che ci cadono dentro; ingrandita: fra i quattro vicini.
        let n = (1.0 / z).clamp(1.0, 16.0);
        let c = ceil(n) as i32;
        self.paint(&k, From::Each(&|x, y| {
            let mut t = [0f64; 4];
            for j in 0..c { for i in 0..c {
                let q = b.of(p(x as f64 + (i as f64 + 0.5) / c as f64, y as f64 + (j as f64 + 0.5) / c as f64));
                let (u, v) = (q.x - 0.5, q.y - 0.5);
                let (fx, fy) = (floor(u), floor(v));
                let (a, e) = (u - fx, v - fy);
                for (dx, dy, k) in [(0, 0, (1.0 - a) * (1.0 - e)), (1, 0, a * (1.0 - e)), (0, 1, (1.0 - a) * e), (1, 1, a * e)] { if k > 0.0 { let c = get(fx as i32 + dx, fy as i32 + dy); for (s, t) in t.iter_mut().enumerate() { *t += k * (c >> (s * 8) & 255) as f64; } } }
            } }
            tint(t.iter().enumerate().fold(0, |o, (s, t)| o | ((t / (c * c) as f64 + 0.5) as u32).min(255) << (s * 8)))
        }))
    }
    // Punti di altri (`IOSurface`), `step` per riga: `part` da 0 a 1, dentro `r`. Alla stessa misura si copiano le righe.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn lay(&mut self, px: *const u32, w: usize, h: usize, step: usize, part: Rect, r: Rect, solid: bool) {
        let from = rect(part.at.x * w as f64, part.at.y * h as f64, part.size.w * w as f64, part.size.h * h as f64);
        let t = self.m().frame(r);
        if t.void() || from.void() { return; }
        let (kx, ky) = (from.size.w / t.size.w, from.size.h / t.size.h);
        let get = |x: usize, y: usize| { let c = *px.add(y.min(h - 1) * step + x.min(w - 1)); if solid { c | 0xFF00_0000 } else { c } };
        let c = &self.s.clip;
        let (tx, ty) = (libm::rint(t.at.x) as i32, libm::rint(t.at.y) as i32);
        let near = |a: f64, b: f64| (a - b).abs() < 1.0;
        if c.a.is_none() && self.s.alpha >= 1.0 && self.s.mode == 0 && near(from.size.w, t.size.w) && near(from.size.h, t.size.h) {
            let (fx, fy) = (from.at.x as i32, from.at.y as i32);
            for y in c.y.max(ty)..(c.y + c.h).min(ty + from.size.h as i32) {
                let row = (self.at as *mut u32).add(y as usize * self.step / 4);
                for x in c.x.max(tx)..(c.x + c.w).min(tx + from.size.w as i32) { let d = row.add(x as usize); *d = over(*d, get((x - tx + fx) as usize, (y - ty + fy) as usize)); }
            }
            return;
        }
        let mut q = Path::default();
        q.rect(t);
        let v = q.flat(SAME);
        let k = cover(v.iter().map(|l| &l.0[..]), false, false, c);
        self.paint(&k, From::Each(&|x, y| get((from.at.x + (x as f64 + 0.5 - t.at.x) * kx).max(0.0) as usize, (from.at.y + (y as f64 + 0.5 - t.at.y) * ky).max(0.0) as usize)))
    }
    // Sfuma lungo `a`-`b` (o fra due cerchi, se hanno un raggio) coi colori di `f`; `how`: 1 e 2, continua prima e dopo.
    unsafe fn ramp(&mut self, c: &[u32], a: Point, ra: f64, b: Point, rb: f64, round: bool, how: u32) {
        let k = self.s.clip.clone();
        let back = self.round();
        let (dx, dy, dr) = (b.x - a.x, b.y - a.y, rb - ra);
        let all = dx * dx + dy * dy;
        let last = (c.len() - 1) as f64;
        self.paint(&k, From::Each(&|x, y| {
            let q = back.of(p(x as f64 + 0.5, y as f64 + 0.5));
            let (qx, qy) = (q.x - a.x, q.y - a.y);
            let t = if !round { if all == 0.0 { 0.0 } else { (qx * dx + qy * dy) / all } } else {
                // Il cerchio più avanti che passa di qui: `|q - t d| = ra + t dr`.
                let (e, f, g) = (all - dr * dr, qx * dx + qy * dy + ra * dr, qx * qx + qy * qy - ra * ra);
                let good = |t: f64| ra + t * dr >= 0.0 && (t >= 0.0 || how & 1 != 0) && (t <= 1.0 || how & 2 != 0);
                if e.abs() < 1e-9 { let t = g / (2.0 * f); if f == 0.0 || !good(t) { return 0; } t } else { let s = f * f - e * g; if s < 0.0 { return 0; } let s = sqrt(s); let (u, v) = ((f + s) / e, (f - s) / e); let (u, v) = (u.max(v), u.min(v)); if good(u) { u } else if good(v) { v } else { return 0; } }
            };
            if t < 0.0 && how & 1 == 0 || t > 1.0 && how & 2 == 0 { return 0; }
            c[(t.clamp(0.0, 1.0) * last + 0.5) as usize]
        }))
    }
    // Una lettera del carattere scelto, con la sua misura e il suo posto già in `m`.
    unsafe fn glyph(&mut self, q: &Path, m: Affine) {
        let mut m = m.then(self.s.m);
        // Una riga di testo dritta poggia su un punto intero, come sul Mac: chi disegna una lettera per volta (Qt) ci conta.
        if m.b == 0.0 && m.c == 0.0 { m.y = libm::floor(m.y + 1e-4); }
        let q = q.through(m);
        if matches!(self.s.text, 0 | 2 | 4 | 6) { self.fill(&q, false); }
        if matches!(self.s.text, 1 | 2 | 5 | 6) { self.line(&q); }
    }
    pub unsafe fn glyphs(&mut self, f: &text::Face, size: f64, g: &[u16], at: impl Fn(usize) -> Point) { let k = size / f.em(); for (i, &g) in g.iter().enumerate() { let a = at(i); self.glyph(&f.shape(g), sized(k, k).then(moved(a.x, a.y)).then(self.tm)); } }
    /// L'impronta dei suoi punti: cambia se cambiano.
    pub unsafe fn mark(&self) -> usize { let n = self.step * self.h / 8; (0..n).fold(n, |h, i| (h ^ (self.at as *const usize).add(i).read_unaligned()).rotate_left(5).wrapping_mul(0x9E37_79B9_7F4A_7C15)) }
    pub unsafe fn picture(&self) -> Ref { let f = self.form; picture(self.w, self.h, (0..self.h).flat_map(|y| { let row = core::slice::from_raw_parts(self.at.add(y * self.step), self.step); (0..self.w).map(move |x| f.get(&row[x * f.step..])) }).collect()) }
}

pub struct Tile { info: usize, at: Rect, m: Affine, step: Size, colored: bool, draw: usize, free: usize }
impl Drop for Tile { fn drop(&mut self) { if self.free != 0 { unsafe { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(self.free))(self.info) } } } }
/// 256 colori in fila.
pub struct Ramp(Vec<u32>);
pub struct Function { info: usize, outputs: usize, range: [f64; 2], call: usize, free: usize }
impl Drop for Function { fn drop(&mut self) { if self.free != 0 { unsafe { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(self.free))(self.info) } } } }
pub struct Shading { c: Vec<u32>, a: Point, ra: f64, b: Point, rb: f64, round: bool, how: u32 }
/// I colori di una sfumatura: dove stanno, e in mezzo si mescola.
pub unsafe fn blendings(c: &[[f64; 4]], at: impl Fn(usize) -> f64) -> Ref {
    let v = (0..256).map(|i| { let t = i as f64 / 255.0; let k = (0..c.len()).rposition(|k| at(k) <= t).unwrap_or(0); let n = (k + 1).min(c.len() - 1); let s = at(n) - at(k); let u = if s <= 0.0 { 0.0 } else { ((t - at(k)) / s).clamp(0.0, 1.0) }; let mut o = [0.0; 4]; for (j, o) in o.iter_mut().enumerate() { *o = c[k][j] + (c[n][j] - c[k][j]) * u; } dot(o) }).collect();
    thing(&CGGradient, Ramp(v))
}
unsafe fn shading(s: Ref, f: Ref, a: Point, ra: f64, b: Point, rb: f64, round: bool, how: u32) -> Ref {
    let Some(f) = inside::<Function>(f, &CGFunction) else { return 0 };
    let m = model(s);
    let c = (0..256).map(|i| { let t = f.range[0] + (f.range[1] - f.range[0]) * i as f64 / 255.0; let mut o = alloc::vec![1.0; f.outputs.max(5)]; core::mem::transmute::<usize, extern "C" fn(usize, *const f64, *mut f64)>(arm::to(f.call))(f.info, &t, o.as_mut_ptr()); dot(rgb(m, &o[..f.outputs])) }).collect();
    thing(&CGShading, Shading { c, a, ra, b, rb, round, how })
}
macro_rules! draw { ($($n:ident($c:ident $(, $a:ident: $t:ty)*) $b:block)*) => { c! { $( fn $n(r: Ref $(, $a: $t)*) { if let Some($c) = ctx(r) $b } )* } } }
draw! {
    CGContextSaveGState(c) { c.save() } CGContextRestoreGState(c) { c.back() } CGContextScaleCTM(c, x: f64, y: f64) { c.turn(sized(x, y)) } CGContextTranslateCTM(c, x: f64, y: f64) { c.turn(moved(x, y)) } CGContextRotateCTM(c, a: f64) { c.turn(turned(a)) } CGContextConcatCTM(c, m: Affine) { c.turn(m) } CGContextSetCTM(c, m: Affine) { c.s.m = m } CGContextSetBaseCTM(_c, _m: Affine) {}
    CGContextSetLineWidth(c, w: f64) { c.s.w = w } CGContextSetLineCap(c, k: i32) { c.s.cap = k } CGContextSetLineJoin(c, k: i32) { c.s.join = k } CGContextSetMiterLimit(c, k: f64) { c.s.limit = k } CGContextSetLineDash(c, phase: f64, v: *const f64, n: usize) { c.s.dash = (phase, if v.is_null() { Vec::new() } else { core::slice::from_raw_parts(v, n).to_vec() }) } CGContextSetFlatness(_c, _k: f64) {}
    CGContextSetAlpha(c, a: f64) { c.s.alpha = a } CGContextSetBlendMode(c, m: i32) { c.s.mode = m } CGContextSetInterpolationQuality(c, q: i32) { c.s.smooth = q } CGContextSetShouldAntialias(c, on: bool) { c.s.soft = on } CGContextSetAllowsAntialiasing(_c, _on: bool) {} CGContextSetShouldSmoothFonts(_c, _on: bool) {} CGContextSetAllowsFontSmoothing(_c, _on: bool) {} CGContextSetShouldSubpixelPositionFonts(_c, _on: bool) {} CGContextSetAllowsFontSubpixelPositioning(_c, _on: bool) {} CGContextSetShouldSubpixelQuantizeFonts(_c, _on: bool) {} CGContextSetAllowsFontSubpixelQuantization(_c, _on: bool) {} CGContextSetRenderingIntent(_c, _i: i32) {} CGContextSetFontSmoothingStyle(_c, _i: i32) {}
    CGContextSetShadow(_c, _o: Size, _b: f64) {} CGContextSetShadowWithColor(_c, _o: Size, _b: f64, _k: Ref) {} CGContextFlush(_c) {} CGContextSynchronize(_c) {} CGContextBeginPage(_c, _r: *const Rect) {} CGContextEndPage(_c) {} CGContextSetPatternPhase(c, s: Size) { c.s.shift = (s.w, s.h) }
    CGContextSetFillColorWithColor(c, k: Ref) { c.s.fill = ink_of(k) } CGContextSetStrokeColorWithColor(c, k: Ref) { c.s.line = ink_of(k) } CGContextSetFillColorSpace(c, s: Ref) { c.s.fill = Ink { model: model(s), ..BLACK } } CGContextSetStrokeColorSpace(c, s: Ref) { c.s.line = Ink { model: model(s), ..BLACK } }
    CGContextSetFillColor(c, v: *const f64) { let m = c.s.fill.model; c.s.fill = Ink { v: rgb(m, core::slice::from_raw_parts(v, many(m) + 1)), tile: 0, model: m } } CGContextSetStrokeColor(c, v: *const f64) { let m = c.s.line.model; c.s.line = Ink { v: rgb(m, core::slice::from_raw_parts(v, many(m) + 1)), tile: 0, model: m } }
    CGContextSetRGBFillColor(c, r: f64, g: f64, b: f64, a: f64) { c.s.fill = Ink { v: [r, g, b, a], tile: 0, model: 1 } } CGContextSetRGBStrokeColor(c, r: f64, g: f64, b: f64, a: f64) { c.s.line = Ink { v: [r, g, b, a], tile: 0, model: 1 } } CGContextSetGrayFillColor(c, g: f64, a: f64) { c.s.fill = Ink { v: [g, g, g, a], tile: 0, model: 0 } } CGContextSetGrayStrokeColor(c, g: f64, a: f64) { c.s.line = Ink { v: [g, g, g, a], tile: 0, model: 0 } }
    CGContextSetFillPattern(c, t: Ref, v: *const f64) { c.s.fill = Ink { v: [0.0, 0.0, 0.0, if v.is_null() { 1.0 } else { *v }], tile: objc_autorelease(objc_retain(t)), model: 6 } } CGContextSetStrokePattern(c, t: Ref, v: *const f64) { c.s.line = Ink { v: [0.0, 0.0, 0.0, if v.is_null() { 1.0 } else { *v }], tile: objc_autorelease(objc_retain(t)), model: 6 } }
    CGContextBeginPath(c) { c.path.0.clear() } CGContextClosePath(c) { if c.path.0.last().is_some_and(|l| *l != Z) { c.path.0.push(Z) } } CGContextMoveToPoint(c, x: f64, y: f64) { let a = c.s.m.of(p(x, y)); c.path.0.push(M(a)) } CGContextAddLineToPoint(c, x: f64, y: f64) { let a = c.s.m.of(p(x, y)); c.path.0.push(L(a)) } CGContextAddQuadCurveToPoint(c, a: f64, b: f64, x: f64, y: f64) { let m = c.s.m; c.path.0.push(Q(m.of(p(a, b)), m.of(p(x, y)))) } CGContextAddCurveToPoint(c, a: f64, b: f64, d: f64, e: f64, x: f64, y: f64) { let m = c.s.m; c.path.0.push(C(m.of(p(a, b)), m.of(p(d, e)), m.of(p(x, y)))) }
    CGContextAddRect(c, k: Rect) { let m = c.s.m; CGPathAddRectTo(&mut c.path, m, k) } CGContextAddRects(c, k: *const Rect, n: usize) { let m = c.s.m; for i in 0..n { CGPathAddRectTo(&mut c.path, m, *k.add(i)) } } CGContextAddLines(c, v: *const Point, n: usize) { for i in 0..n { let a = c.s.m.of(*v.add(i)); c.path.0.push(if i == 0 { M(a) } else { L(a) }) } } CGContextAddEllipseInRect(c, k: Rect) { let m = c.s.m; c.path.oval(m, k) } CGContextAddArc(c, x: f64, y: f64, d: f64, a: f64, b: f64, clock: i32) { let m = c.s.m; c.path.arc(m, p(x, y), d, a, b, clock != 0) } CGContextAddArcToPoint(c, a: f64, b: f64, x: f64, y: f64, d: f64) { let m = c.s.m; bend(&mut c.path, m, p(a, b), p(x, y), d) } CGContextAddPath(c, q: Ref) { if let Some(q) = path(q) { let q = q.through(c.s.m); c.path.0.extend(q.0) } }
    CGContextFillPath(c) { let q = core::mem::take(&mut c.path); c.fill(&q, false) } CGContextEOFillPath(c) { let q = core::mem::take(&mut c.path); c.fill(&q, true) } CGContextStrokePath(c) { let q = core::mem::take(&mut c.path); c.line(&q) } CGContextDrawPath(c, how: i32) { let q = core::mem::take(&mut c.path); if matches!(how, 0 | 1 | 3 | 4) { c.fill(&q, how == 1 || how == 4) } if how >= 2 { c.line(&q) } } CGContextReplacePathWithStrokedPath(c) { let q = core::mem::take(&mut c.path).through(c.s.m.back()); let v = stroke(&dashes(q.flat(SAME), c.s.dash.0, &c.s.dash.1), c.s.w, c.s.cap, c.s.join, c.s.limit); for l in v { for (i, a) in l.into_iter().enumerate() { let a = c.s.m.of(a); c.path.0.push(if i == 0 { M(a) } else { L(a) }) } c.path.0.push(Z) } }
    CGContextFillRect(c, k: Rect) { c.fill_rect(k) } CGContextFillRects(c, k: *const Rect, n: usize) { for i in 0..n { c.fill_rect(*k.add(i)) } } CGContextStrokeRect(c, k: Rect) { let mut q = Path::default(); q.rect(k); let w = c.s.w; c.stroke_path(&q, w) } CGContextStrokeRectWithWidth(c, k: Rect, w: f64) { let mut q = Path::default(); q.rect(k); let old = c.s.w; c.stroke_path(&q, w); c.s.w = old } CGContextClearRect(c, k: Rect) { let m = core::mem::replace(&mut c.s.mode, 16); c.fill_rect(k); c.s.mode = m }
    CGContextFillEllipseInRect(c, k: Rect) { let mut q = Path::default(); q.oval(SAME, k); c.fill_path(&q) } CGContextStrokeEllipseInRect(c, k: Rect) { let mut q = Path::default(); q.oval(SAME, k); let w = c.s.w; c.stroke_path(&q, w) } CGContextStrokeLineSegments(c, v: *const Point, n: usize) { let mut q = Path::default(); for i in 0..n { q.0.push(if i % 2 == 0 { M(*v.add(i)) } else { L(*v.add(i)) }) } let w = c.s.w; c.stroke_path(&q, w) }
    CGContextClip(c) { let q = core::mem::take(&mut c.path); c.clip_to(&q, false) } CGContextEOClip(c) { let q = core::mem::take(&mut c.path); c.clip_to(&q, true) } CGContextClipToRect(c, k: Rect) { c.clip_rect(k) } CGContextClipToRects(c, k: *const Rect, n: usize) { let mut q = Path::default(); for i in 0..n { q.rect((*k.add(i)).plain()) } let q = q.through(c.s.m); c.clip_to(&q, false) } CGContextResetClip(c) { c.s.clip = Cover { x: 0, y: 0, w: c.w as i32, h: c.h as i32, a: None } }
    CGContextClipToMask(c, k: Rect, i: Ref) { let Some(i) = image(i) else { return }; let own = sheet(core::ptr::null_mut(), c.w, c.h); if let Some(t) = ctx(own) { t.s.m = c.s.m; let st = i.stencil; t.image(k, i, rect(0.0, 0.0, i.w as f64, i.h as f64), false); let a = t.own.iter().map(|&v| if st { (v >> 24) as u8 } else { gray(v) as u8 }).collect(); c.s.clip = c.s.clip.meet(&Cover { x: 0, y: 0, w: c.w as i32, h: c.h as i32, a: Some(Rc::new(a)) }); } objc_release(own); }
    CGContextDrawImage(c, k: Rect, i: Ref) { if let Some(i) = image(i) { let (w, h) = (i.w as f64, i.h as f64); c.image(k, i, rect(0.0, 0.0, w, h), false) } } CGContextDrawTiledImage(c, k: Rect, i: Ref) { if let Some(i) = image(i) { let b = c.round().frame(rect(c.s.clip.x as f64, c.s.clip.y as f64, c.s.clip.w as f64, c.s.clip.h as f64)); let (w, h) = (i.w as f64, i.h as f64); if k.void() { return; } let mut y = k.at.y + floor((b.at.y - k.at.y) / k.size.h) * k.size.h; while y < b.top() { let mut x = k.at.x + floor((b.at.x - k.at.x) / k.size.w) * k.size.w; while x < b.right() { c.image(rect(x, y, k.size.w, k.size.h), i, rect(0.0, 0.0, w, h), false); x += k.size.w; } y += k.size.h; } } }
    CGContextDrawLinearGradient(c, g: Ref, a: Point, b: Point, how: u32) { if let Some(g) = inside::<Ramp>(g, &CGGradient) { c.ramp(&g.0, a, 0.0, b, 0.0, false, how) } } CGContextDrawRadialGradient(c, g: Ref, a: Point, ra: f64, b: Point, rb: f64, how: u32) { if let Some(g) = inside::<Ramp>(g, &CGGradient) { c.ramp(&g.0, a, ra, b, rb, true, how) } } CGContextDrawShading(c, s: Ref) { if let Some(s) = inside::<Shading>(s, &CGShading) { c.ramp(&s.c, s.a, s.ra, s.b, s.rb, s.round, s.how) } }
    CGContextBeginTransparencyLayer(c, _i: Ref) { let mut v = alloc::vec![0u32; c.w * c.h]; let at = core::mem::replace(&mut c.at, v.as_mut_ptr() as *mut u8); let (step, f) = (core::mem::replace(&mut c.step, c.w * 4), core::mem::replace(&mut c.form, NATIVE)); c.layers.push((v, at, step, f)); c.save(); (c.s.alpha, c.s.mode) = (1.0, 0); }
    CGContextEndTransparencyLayer(c) { if let Some((v, at, step, f)) = c.layers.pop() { (c.at, c.step, c.form) = (at, step, f); c.back(); let (w, k) = (c.w, c.s.clip.clone()); c.paint(&Cover { a: None, ..k }, From::Each(&|x, y| v[y as usize * w + x as usize])) } }
    CGContextSetFont(c, f: Ref) { c.s.font = f } CGContextSetFontSize(c, s: f64) { c.s.size = s } CGContextSetTextMatrix(c, m: Affine) { c.tm = m } CGContextSetTextPosition(c, x: f64, y: f64) { (c.tm.x, c.tm.y) = (x, y) } CGContextSetTextDrawingMode(c, m: i32) { c.s.text = m } CGContextSetCharacterSpacing(c, s: f64) { c.s.space = s }
    CGContextShowGlyphsAtPositions(c, g: *const u16, at: *const Point, n: usize) { if let Some(f) = inside::<text::Face>(c.s.font, &CGFont) { let s = c.s.size; c.glyphs(f, s, core::slice::from_raw_parts(g, n), |i| *at.add(i)) } } CGContextShowGlyphsWithAdvances(c, g: *const u16, by: *const Size, n: usize) { if let Some(f) = inside::<text::Face>(c.s.font, &CGFont) { let s = c.s.size; let mut v = alloc::vec![p(0.0, 0.0)]; for i in 0..n { let (l, a) = (v[i], *by.add(i)); v.push(p(l.x + a.w, l.y + a.h)); } c.glyphs(f, s, core::slice::from_raw_parts(g, n), |i| v[i]); let e = c.tm.of(v[n]); (c.tm.x, c.tm.y) = (e.x, e.y); } }
}
also! { "CGContextBeginTransparencyLayerWithRect" begin_layer; }
unsafe extern "C" fn begin_layer(r: Ref, _k: Rect, i: Ref) { CGContextBeginTransparencyLayer(r, i) }
unsafe fn ink_of(k: Ref) -> Ink { match inside::<Color>(k, &CGColor) { Some(c) if c.tile != 0 => Ink { v: [0.0, 0.0, 0.0, c.v[0]], tile: c.tile, model: 6 }, _ => Ink { v: shade(k), tile: 0, model: 1 } } }
c! {
    fn CGBitmapContextCreate(at: *mut u8, w: usize, h: usize, depth: usize, step: usize, s: Ref, info: u32) -> Ref { CGBitmapContextCreateWithData(at, w, h, depth, step, s, info, 0, 0) }
    fn CGBitmapContextCreateWithData(at: *mut u8, w: usize, h: usize, depth: usize, step: usize, s: Ref, info: u32, free: usize, i: usize) -> Ref {
        // Quanti bit prende un punto lo dicono lo spazio e la copertura.
        let n = many(if s == 0 { 0 } else { model(s) });
        let bits = if info & 0x1F == 7 { 8 } else { depth * match (n, info & 0x1F) { (n, 0) => n, (n, _) => n + 1 } };
        if w == 0 || h == 0 || !matches!(depth, 8 | 16) { return 0; }
        let mut c = canvas(at, w, h, depth, bits, step, s, info);
        c.free = (free, i);
        thing(&CGContext, c)
    }
    fn CGBitmapContextCreateImage(r: Ref) -> Ref { ctx(r).map_or(0, |c| c.picture()) } fn CGBitmapContextGetData(r: Ref) -> *mut u8 { ctx(r).map_or(core::ptr::null_mut(), |c| c.at) } fn CGBitmapContextGetWidth(r: Ref) -> usize { ctx(r).map_or(0, |c| c.w) } fn CGBitmapContextGetHeight(r: Ref) -> usize { ctx(r).map_or(0, |c| c.h) } fn CGBitmapContextGetBytesPerRow(r: Ref) -> usize { ctx(r).map_or(0, |c| c.step) }
    fn CGBitmapContextGetBitsPerComponent(r: Ref) -> usize { ctx(r).map_or(0, |c| c.depth) } fn CGBitmapContextGetBitsPerPixel(r: Ref) -> usize { ctx(r).map_or(0, |c| c.bits) } fn CGBitmapContextGetColorSpace(r: Ref) -> Ref { ctx(r).map_or(0, |c| c.space) } fn CGBitmapContextGetBitmapInfo(r: Ref) -> u32 { ctx(r).map_or(0, |c| c.info) } fn CGBitmapContextGetAlphaInfo(r: Ref) -> u32 { ctx(r).map_or(0, |c| c.info & 0x1F) }
    fn CGContextGetCTM(r: Ref) -> Affine { ctx(r).map_or(SAME, |c| c.s.m) } fn CGContextGetUserSpaceToDeviceSpaceTransform(r: Ref) -> Affine { CGContextGetCTM(r) } fn CGContextGetTextMatrix(r: Ref) -> Affine { ctx(r).map_or(SAME, |c| c.tm) } fn CGContextGetTextPosition(r: Ref) -> Point { ctx(r).map_or(p(0.0, 0.0), |c| p(c.tm.x, c.tm.y)) } fn CGContextGetInterpolationQuality(r: Ref) -> i32 { ctx(r).map_or(0, |c| c.s.smooth) }
    fn CGContextGetClipBoundingBox(r: Ref) -> Rect { ctx(r).map_or(NONE, |c| { let k = &c.s.clip; c.round().frame(rect(k.x as f64, k.y as f64, k.w as f64, k.h as f64)) }) } fn CGContextIsPathEmpty(r: Ref) -> bool { ctx(r).is_none_or(|c| c.path.0.is_empty()) } fn CGContextGetPathBoundingBox(r: Ref) -> Rect { ctx(r).map_or(NONE, |c| c.s.m.back().frame(c.path.frame())) } fn CGContextGetPathCurrentPoint(r: Ref) -> Point { ctx(r).and_then(|c| c.path.here().map(|a| c.s.m.back().of(a))).unwrap_or(p(0.0, 0.0)) } fn CGContextCopyPath(r: Ref) -> Ref { ctx(r).map_or(0, |c| thing(&CGPath, c.path.through(c.s.m.back()))) } fn CGContextPathContainsPoint(r: Ref, a: Point, how: i32) -> bool { ctx(r).is_some_and(|c| within(&c.path.flat(SAME), c.s.m.of(a), how == 1 || how == 4)) }
    fn CGContextConvertRectToDeviceSpace(r: Ref, k: Rect) -> Rect { CGContextGetCTM(r).frame(k) } fn CGContextConvertRectToUserSpace(r: Ref, k: Rect) -> Rect { CGContextGetCTM(r).back().frame(k) } fn CGContextConvertPointToDeviceSpace(r: Ref, a: Point) -> Point { CGContextGetCTM(r).of(a) } fn CGContextConvertPointToUserSpace(r: Ref, a: Point) -> Point { CGContextGetCTM(r).back().of(a) }
    fn CGPatternCreate(info: usize, at: Rect, m: Affine, x: f64, y: f64, _how: i32, colored: bool, c: *const usize) -> Ref { thing(&CGPattern, Tile { info, at, m, step: Size { w: x, h: y }, colored, draw: *c.add(1), free: *c.add(2) }) }
    fn CGGradientCreateWithColors(_s: Ref, l: Ref, at: *const f64) -> Ref { let v: Vec<[f64; 4]> = list(l).0.iter().map(|&c| shade(c)).collect(); if v.is_empty() { return 0; } let n = (v.len() - 1).max(1) as f64; blendings(&v, |i| if at.is_null() { i as f64 / n } else { *at.add(i) }) }
    fn CGGradientCreateWithColorComponents(s: Ref, c: *const f64, at: *const f64, n: usize) -> Ref { let (m, k) = (model(s), many(model(s)) + 1); let v: Vec<[f64; 4]> = (0..n).map(|i| rgb(m, core::slice::from_raw_parts(c.add(i * k), k))).collect(); if v.is_empty() { return 0; } let n = (n - 1).max(1) as f64; blendings(&v, |i| if at.is_null() { i as f64 / n } else { *at.add(i) }) }
    fn CGFunctionCreate(info: usize, _i: usize, dom: *const f64, outputs: usize, _r: *const f64, c: *const usize) -> Ref { thing(&CGFunction, Function { info, outputs, range: if dom.is_null() { [0.0, 1.0] } else { [*dom, *dom.add(1)] }, call: *c.add(1), free: *c.add(2) }) }
    fn CGShadingCreateAxial(s: Ref, a: Point, b: Point, f: Ref, pre: bool, post: bool) -> Ref { shading(s, f, a, 0.0, b, 0.0, false, pre as u32 | (post as u32) << 1) } fn CGShadingCreateRadial(s: Ref, a: Point, ra: f64, b: Point, rb: f64, f: Ref, pre: bool, post: bool) -> Ref { shading(s, f, a, ra, b, rb, true, pre as u32 | (post as u32) << 1) }
    fn CGLayerCreateWithContext(_r: Ref, s: Size, _i: Ref) -> Ref { thing(&CGLayer, sheet(core::ptr::null_mut(), ceil(s.w).max(1.0) as usize, ceil(s.h).max(1.0) as usize)) } fn CGLayerGetContext(l: Ref) -> Ref { inside::<Ref>(l, &CGLayer).map_or(0, |c| *c) } fn CGLayerGetSize(l: Ref) -> Size { ctx(CGLayerGetContext(l)).map_or(Size { w: 0.0, h: 0.0 }, |c| Size { w: c.w as f64, h: c.h as f64 }) }
    fn CGContextDrawLayerInRect(r: Ref, k: Rect, l: Ref) { if let Some(c) = ctx(CGLayerGetContext(l)) { CGContextDrawImage(r, k, auto(c.picture())) } } fn CGContextDrawLayerAtPoint(r: Ref, a: Point, l: Ref) { CGContextDrawLayerInRect(r, Rect { at: a, size: CGLayerGetSize(l) }, l) }
}
