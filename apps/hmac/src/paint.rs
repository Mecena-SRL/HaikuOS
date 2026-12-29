//! La parte di AppKit che disegna: colori, immagini, tracciati, puntatore, e la tela del momento (`NSGraphicsContext`). Sotto c'è `quartz.rs`.
//! I colori di sistema sono quelli di HaikuOS di giorno (docs/manuale-design.md), non quelli del Mac.
use crate::cf::{self, data, list, made, names, string, Body::*};
use crate::coll::{at, field, keep, listing, things};
use crate::found::{auto, words, Point, Rect, Size};
use crate::objc::*;
use crate::quartz::{self, color, ctx, inside, path, picture, rect, shade, sheet, thing, Affine, CGColor, CGPath, Path, Seg::*, SAME};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

/// Un colore: il modello (0 grigi, 1 RGB, 2 CMYK), i suoi numeri, il nome se è di sistema, il disegno se è fatto di un'immagine.
#[derive(Clone, Default)] pub struct Tint { model: i32, v: Vec<f64>, name: Option<&'static str>, tile: Ref, cg: Ref }
impl Drop for Tint { fn drop(&mut self) { unsafe { objc_release(self.tile); objc_release(self.cg); } } }
const fn hex(c: u32) -> [f64; 4] { [(c >> 16 & 255) as f64 / 255.0, (c >> 8 & 255) as f64 / 255.0, (c & 255) as f64 / 255.0, 1.0] }
unsafe fn tint(model: i32, v: &[f64]) -> Ref { auto(thing(&NSColor, Tint { model, v: v.to_vec(), ..Tint::default() })) }
/// I colori di sistema si fanno una volta.
unsafe fn named(name: &'static str, c: u32, a: f64) -> Ref {
    static mut KNOWN: Vec<(&str, Ref)> = Vec::new();
    let k = &mut *&raw mut KNOWN;
    if let Some(e) = k.iter().find(|e| e.0 == name) { return e.1; }
    let mut v = hex(c).to_vec();
    v[3] = a;
    let o = thing(&NSColor, Tint { model: 1, v, name: Some(name), ..Tint::default() });
    k.push((name, o));
    o
}
unsafe fn col<'a>(o: Ref) -> &'a mut Tint { static mut NONE: Tint = Tint { model: 1, v: Vec::new(), name: None, tile: 0, cg: 0 }; inside(o, &NSColor).unwrap_or(&mut *&raw mut NONE) }
/// È uno dei colori di sistema.
pub unsafe fn is_named(o: Ref) -> bool { col(o).name.is_some() }
/// `CGColor` di un colore; vive quanto lui.
pub unsafe fn cg(o: Ref) -> Ref { if o == 0 { return 0; } if inside::<quartz::Color>(o, &CGColor).is_some() { return o; } let c = col(o); if c.cg == 0 { c.cg = color(c.model, &c.v); } c.cg }
pub unsafe fn rgba(o: Ref) -> [f64; 4] { shade(cg(o)) }
macro_rules! colors { ($($n:literal $c:literal $a:literal;)*) => { more! { NSColor; $( + $n(_c) -> Ref { named($n, $c, $a) } )* } } }
colors! {
    "blackColor" 0x000000 1.0; "whiteColor" 0xFFFFFF 1.0; "grayColor" 0x808080 1.0; "darkGrayColor" 0x555555 1.0; "lightGrayColor" 0xAAAAAA 1.0; "redColor" 0xFF0000 1.0; "greenColor" 0x00FF00 1.0; "blueColor" 0x0000FF 1.0; "cyanColor" 0x00FFFF 1.0; "yellowColor" 0xFFFF00 1.0; "magentaColor" 0xFF00FF 1.0; "orangeColor" 0xFF8000 1.0; "purpleColor" 0x800080 1.0; "brownColor" 0x996633 1.0; "clearColor" 0x000000 0.0;
    "controlTextColor" 0x0D1B2E 1.0; "labelColor" 0x0D1B2E 1.0; "textColor" 0x0D1B2E 1.0; "windowFrameTextColor" 0x0D1B2E 1.0; "headerTextColor" 0x0D1B2E 1.0; "selectedTextColor" 0x0D1B2E 1.0; "selectedControlTextColor" 0x0D1B2E 1.0; "unemphasizedSelectedTextColor" 0x0D1B2E 1.0; "secondaryLabelColor" 0x505966 1.0; "tertiaryLabelColor" 0x636A75 1.0; "placeholderTextColor" 0x636A75 1.0; "quaternaryLabelColor" 0xA6A9AD 1.0; "disabledControlTextColor" 0xA6A9AD 1.0;
    "windowBackgroundColor" 0xFFFCF7 1.0; "controlColor" 0xFFFCF7 1.0; "underPageBackgroundColor" 0xF2ECE4 1.0; "headerColor" 0x848990 1.0; "unemphasizedSelectedContentBackgroundColor" 0xE0DFDD 1.0; "unemphasizedSelectedTextBackgroundColor" 0xE0DFDD 1.0; "textBackgroundColor" 0xFFFFFF 1.0; "controlBackgroundColor" 0xFFFFFF 1.0; "gridColor" 0xE0DFDD 1.0; "separatorColor" 0xE0DFDD 1.0; "scrollBarColor" 0xF2ECE4 1.0; "windowFrameColor" 0xE0DFDD 1.0;
    "controlAccentColor" 0x2B59E8 1.0; "selectedContentBackgroundColor" 0x2B59E8 1.0; "alternateSelectedControlColor" 0x2B59E8 1.0; "selectedMenuItemColor" 0x2B59E8 1.0; "linkColor" 0x2B59E8 1.0; "keyboardFocusIndicatorColor" 0x2B59E8 0.5; "selectedControlColor" 0xC8D5FA 1.0; "selectedTextBackgroundColor" 0xC8D5FA 1.0; "alternateSelectedControlTextColor" 0xFFFFFF 1.0; "selectedMenuItemTextColor" 0xFFFFFF 1.0; "highlightColor" 0xFFFFFF 1.0; "findHighlightColor" 0xEFCE8C 1.0; "shadowColor" 0x000000 1.0; "knobColor" 0x848990 1.0; "controlHighlightColor" 0xFFFFFF 1.0; "controlLightHighlightColor" 0xFFFFFF 1.0; "controlShadowColor" 0x848990 1.0; "controlDarkShadowColor" 0x505966 1.0;
    "systemRedColor" 0xC03A20 1.0; "systemOrangeColor" 0xC97C14 1.0; "systemYellowColor" 0xD9A441 1.0; "systemGreenColor" 0x208F5A 1.0; "systemMintColor" 0x0F7768 1.0; "systemTealColor" 0x0F7768 1.0; "systemCyanColor" 0x33C8F5 1.0; "systemBlueColor" 0x2B59E8 1.0; "systemIndigoColor" 0x2B6FD8 1.0; "systemPurpleColor" 0x7653D6 1.0; "systemPinkColor" 0xC03A20 1.0; "systemBrownColor" 0xB8955A 1.0; "systemGrayColor" 0x848990 1.0;
}
names! { NSCalibratedWhiteColorSpace "NSCalibratedWhiteColorSpace"; NSCalibratedRGBColorSpace "NSCalibratedRGBColorSpace"; NSDeviceWhiteColorSpace "NSDeviceWhiteColorSpace"; NSDeviceRGBColorSpace "NSDeviceRGBColorSpace"; NSDeviceCMYKColorSpace "NSDeviceCMYKColorSpace"; NSNamedColorSpace "NSNamedColorSpace"; NSPatternColorSpace "NSPatternColorSpace"; }
type Out = *mut f64;
unsafe fn out(v: &[f64], p: &[Out]) { for (v, p) in v.iter().zip(p) { if !p.is_null() { **p = *v; } } }
fn to_hsb([r, g, b, a]: [f64; 4]) -> [f64; 4] { let (x, n) = (r.max(g).max(b), r.min(g).min(b)); let d = x - n; let h = if d == 0.0 { 0.0 } else if x == r { (g - b) / d } else if x == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } / 6.0; [if h < 0.0 { h + 1.0 } else { h }, if x == 0.0 { 0.0 } else { d / x }, x, a] }
fn from_hsb(h: f64, s: f64, v: f64) -> [f64; 3] { [5.0, 3.0, 1.0].map(|n| { let k = (n + h * 6.0) % 6.0; v - v * s * k.min(4.0 - k).clamp(0.0, 1.0) }) }
/// Lo stesso colore in un altro modello.
unsafe fn turned(o: Ref, model: i32) -> Ref { let c = col(o); if c.model == model && c.name.is_none() { return o; } let [r, g, b, a] = rgba(o); match model { 0 => tint(0, &[r * 0.3 + g * 0.59 + b * 0.11, a]), 2 => { let k = 1.0 - r.max(g).max(b); let d = (1.0 - k).max(1e-9); tint(2, &[(1.0 - r - k) / d, (1.0 - g - k) / d, (1.0 - b - k) / d, k, a]) } _ => tint(1, &[r, g, b, a]) } }
class! { NSColor: NSObject, 1 dies quartz::gone::<Tint>;
    + "colorWithCalibratedRed:green:blue:alpha:"(_c, r: f64, g: f64, b: f64, a: f64) -> Ref { tint(1, &[r, g, b, a]) } + "colorWithDeviceRed:green:blue:alpha:"(_c, r: f64, g: f64, b: f64, a: f64) -> Ref { tint(1, &[r, g, b, a]) } + "colorWithSRGBRed:green:blue:alpha:"(_c, r: f64, g: f64, b: f64, a: f64) -> Ref { tint(1, &[r, g, b, a]) } + "colorWithRed:green:blue:alpha:"(_c, r: f64, g: f64, b: f64, a: f64) -> Ref { tint(1, &[r, g, b, a]) } + "colorWithDisplayP3Red:green:blue:alpha:"(_c, r: f64, g: f64, b: f64, a: f64) -> Ref { tint(1, &[r, g, b, a]) }
    + "colorWithCalibratedWhite:alpha:"(_c, w: f64, a: f64) -> Ref { tint(0, &[w, a]) } + "colorWithDeviceWhite:alpha:"(_c, w: f64, a: f64) -> Ref { tint(0, &[w, a]) } + "colorWithWhite:alpha:"(_c, w: f64, a: f64) -> Ref { tint(0, &[w, a]) } + "colorWithGenericGamma22White:alpha:"(_c, w: f64, a: f64) -> Ref { tint(0, &[w, a]) } + "colorWithDeviceCyan:magenta:yellow:black:alpha:"(_c, c: f64, m: f64, y: f64, k: f64, a: f64) -> Ref { tint(2, &[c, m, y, k, a]) }
    + "colorWithCalibratedHue:saturation:brightness:alpha:"(_c, h: f64, s: f64, b: f64, a: f64) -> Ref { let v = from_hsb(h, s, b); tint(1, &[v[0], v[1], v[2], a]) } + "colorWithDeviceHue:saturation:brightness:alpha:"(_c, h: f64, s: f64, b: f64, a: f64) -> Ref { let v = from_hsb(h, s, b); tint(1, &[v[0], v[1], v[2], a]) } + "colorWithHue:saturation:brightness:alpha:"(_c, h: f64, s: f64, b: f64, a: f64) -> Ref { let v = from_hsb(h, s, b); tint(1, &[v[0], v[1], v[2], a]) }
    + "colorWithCGColor:"(_c, c: Ref) -> Ref { if c == 0 { return 0; } tint(1, &shade(c)) } + "colorWithColorSpace:components:count:"(_c, s: Ref, v: *const f64, n: isize) -> Ref { tint(field(s, 1) as i32, core::slice::from_raw_parts(v, n.max(0) as usize)) } + "colorWithPatternImage:"(_c, i: Ref) -> Ref { auto(thing(&NSColor, Tint { model: 6, tile: objc_retain(i), v: [0.5, 0.5, 0.5, 1.0].to_vec(), ..Tint::default() })) }
    + "colorWithCatalogName:colorName:"(_c, _l: Ref, _n: Ref) -> Ref { 0 } + "colorNamed:"(_c, n: Ref) -> Ref { assets::color(&string(n)).map_or(0, |c| knobs::tint(c)) } + "colorNamed:bundle:"(c, n: Ref, _b: Ref) -> Ref { send!(c, "colorNamed:", n) } + "colorForControlTint:"(_c, _t: usize) -> Ref { send!(&raw const NSColor as Ref, "controlAccentColor") } + "currentControlTint"(_c) -> usize { 1 } + "ignoresAlpha"(_c) -> bool { false } + "setIgnoresAlpha:"(_c, _i: bool) {}
    + "controlAlternatingRowBackgroundColors"(_c) -> Ref { listing([named("textBackgroundColor", 0xFFFFFF, 1.0), named("carta", 0xFFFCF7, 1.0)]) } + "alternatingContentBackgroundColors"(_c) -> Ref { listing([named("textBackgroundColor", 0xFFFFFF, 1.0), named("carta", 0xFFFCF7, 1.0)]) }
    - "redComponent"(o) -> f64 { rgba(o)[0] } - "greenComponent"(o) -> f64 { rgba(o)[1] } - "blueComponent"(o) -> f64 { rgba(o)[2] } - "alphaComponent"(o) -> f64 { rgba(o)[3] } - "whiteComponent"(o) -> f64 { col(turned(o, 0)).v[0] } - "hueComponent"(o) -> f64 { to_hsb(rgba(o))[0] } - "saturationComponent"(o) -> f64 { to_hsb(rgba(o))[1] } - "brightnessComponent"(o) -> f64 { to_hsb(rgba(o))[2] } - "numberOfComponents"(o) -> isize { col(o).v.len() as isize }
    - "getRed:green:blue:alpha:"(o, r: Out, g: Out, b: Out, a: Out) { out(&rgba(o), &[r, g, b, a]) } - "getWhite:alpha:"(o, w: Out, a: Out) { out(&col(turned(o, 0)).v, &[w, a]) } - "getHue:saturation:brightness:alpha:"(o, h: Out, s: Out, b: Out, a: Out) { out(&to_hsb(rgba(o)), &[h, s, b, a]) } - "getCyan:magenta:yellow:black:alpha:"(o, c: Out, m: Out, y: Out, k: Out, a: Out) { out(&col(turned(o, 2)).v, &[c, m, y, k, a]) } - "getComponents:"(o, p: Out) { let v = &col(o).v; core::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len()) }
    - "colorUsingColorSpaceName:"(o, n: Ref) -> Ref { let t = string(n); if t.starts_with("NSPattern") { if col(o).model == 6 { o } else { 0 } } else if t.starts_with("NSNamed") { if col(o).name.is_some() { o } else { 0 } } else if col(o).model == 6 { 0 } else { turned(o, if t.contains("White") || t.contains("Black") { 0 } else if t.contains("CMYK") { 2 } else { 1 }) } } - "colorUsingColorSpaceName:device:"(o, n: Ref, _d: Ref) -> Ref { send!(o, "colorUsingColorSpaceName:", n) } - "colorUsingColorSpace:"(o, s: Ref) -> Ref { if col(o).model == 6 { 0 } else { turned(o, field(s, 1) as i32) } }
    // 0 numeri, 1 disegno, 2 catalogo.
    - "type"(o) -> isize { let c = col(o); if c.model == 6 { 1 } else if c.name.is_some() { 2 } else { 0 } } - "colorUsingType:"(o, t: isize) -> Ref { let c = col(o); match t { 0 if c.model != 6 => turned(o, if c.name.is_some() { 1 } else { c.model }), 1 if c.model == 6 => o, 2 if c.name.is_some() => o, _ => 0 } } - "colorSpaceName"(o) -> Ref { let c = col(o); (if c.model == 6 { NSPatternColorSpace } else if c.name.is_some() { NSNamedColorSpace } else { [NSCalibratedWhiteColorSpace, NSCalibratedRGBColorSpace, NSDeviceCMYKColorSpace][c.model.clamp(0, 2) as usize] }) as *const _ as Ref } - "colorSpace"(o) -> Ref { space_of(col(o).model) } - "patternImage"(o) -> Ref { col(o).tile } - "catalogNameComponent"(_o) -> Ref { words("System") } - "colorNameComponent"(o) -> Ref { words(col(o).name.unwrap_or("")) } - "localizedColorNameComponent"(o) -> Ref { words(col(o).name.unwrap_or("")) }
    - "colorWithAlphaComponent:"(o, a: f64) -> Ref { let mut v = col(o).v.clone(); if let Some(l) = v.last_mut() { *l = a; } tint(col(o).model, &v) } - "blendedColorWithFraction:ofColor:"(o, k: f64, b: Ref) -> Ref { let (x, y) = (rgba(o), rgba(b)); let v: Vec<f64> = (0..4).map(|i| x[i] + (y[i] - x[i]) * k).collect(); tint(1, &v) } - "shadowWithLevel:"(o, k: f64) -> Ref { send!(o, "blendedColorWithFraction:ofColor:", k, named("blackColor", 0, 1.0)) } - "highlightWithLevel:"(o, k: f64) -> Ref { send!(o, "blendedColorWithFraction:ofColor:", k, named("whiteColor", 0xFFFFFF, 1.0)) } - "colorWithSystemEffect:"(o, _e: isize) -> Ref { o }
    - "CGColor"(o) -> Ref { cg(o) } - "set"(o) { send!(o, "setFill" => ()); send!(o, "setStroke" => ()) } - "setFill"(o) { let c = here(); if col(o).model == 6 { if let Some(t) = tile(col(o).tile) { quartz::CGContextSetFillColorWithColor(c, auto(t)) } } else { quartz::CGContextSetFillColorWithColor(c, cg(o)) } } - "setStroke"(o) { quartz::CGContextSetStrokeColorWithColor(here(), cg(o)) } - "drawSwatchInRect:"(o, r: Rect) { send!(o, "set" => ()); NSRectFill(r) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) } - "isEqual:"(o, b: Ref) -> bool { o == b || is_kind(b, &NSColor.class) && col(o).model == col(b).model && col(o).v == col(b).v && col(o).name == col(b).name && col(o).tile == col(b).tile } - "hash"(o) -> usize { quartz::dot(rgba(o)) as usize } - "description"(o) -> Ref { words(&alloc::format!("NSColor {:?}", col(o).v)) }
}
/// Il disegno ripetuto di un'immagine, come colore.
unsafe fn tile(i: Ref) -> Option<Ref> {
    let g = send!(i, "CGImageForProposedRect:context:hints:", 0usize, 0usize, 0usize);
    let k = quartz::image(g)?;
    extern "C" fn draw(i: usize, c: Ref) { unsafe { if let Some(k) = quartz::image(i) { quartz::CGContextDrawImage(c, rect(0.0, 0.0, k.w as f64, k.h as f64), i) } } }
    let (w, h) = (k.w as f64, k.h as f64);
    let p = quartz::CGPatternCreate(objc_retain(g), rect(0.0, 0.0, w, h), SAME, w, h, 0, true, [0, draw as *const () as usize, objc_release as *const () as usize].as_ptr());
    let c = quartz::CGColorCreateWithPattern(quartz::space(6), p, core::ptr::null());
    objc_release(p);
    Some(c)
}
unsafe fn space_of(model: i32) -> Ref { static mut KNOWN: [Ref; 3] = [0; 3]; let p = &mut (*&raw mut KNOWN)[model.clamp(0, 2) as usize]; if *p == 0 { *p = notes::new(&NSColorSpace); coll::write(*p, 1, model.clamp(0, 2) as usize); } *p }
class! { NSColorSpace: NSObject, 1;
    + "sRGBColorSpace"(_c) -> Ref { space_of(1) } + "genericRGBColorSpace"(_c) -> Ref { space_of(1) } + "deviceRGBColorSpace"(_c) -> Ref { space_of(1) } + "displayP3ColorSpace"(_c) -> Ref { space_of(1) } + "extendedSRGBColorSpace"(_c) -> Ref { space_of(1) } + "adobeRGB1998ColorSpace"(_c) -> Ref { space_of(1) } + "genericGrayColorSpace"(_c) -> Ref { space_of(0) } + "genericGamma22GrayColorSpace"(_c) -> Ref { space_of(0) } + "deviceGrayColorSpace"(_c) -> Ref { space_of(0) } + "genericCMYKColorSpace"(_c) -> Ref { space_of(2) } + "deviceCMYKColorSpace"(_c) -> Ref { space_of(2) }
    - "initWithCGColorSpace:"(o, s: Ref) -> Ref { objc_release(o); objc_retain(space_of(quartz::CGColorSpaceGetModel(s))) } - "initWithICCProfileData:"(o, d: Ref) -> Ref { objc_release(o); objc_retain(space_of(quartz::CGColorSpaceGetModel(auto(quartz::CGColorSpaceCreateWithICCData(d))))) } - "CGColorSpace"(o) -> Ref { quartz::space(field(o, 1) as i32) } - "ICCProfileData"(_o) -> Ref { 0 } - "numberOfColorComponents"(o) -> isize { [1, 3, 4][field(o, 1).min(2)] } - "colorSpaceModel"(o) -> isize { field(o, 1) as isize } - "localizedName"(o) -> Ref { words(["Grigi", "sRGB", "CMYK"][field(o, 1).min(2)]) }
}

// La tela del momento.
/// La tela di `NSGraphicsContext`, se le y vanno in giù, e il carattere scelto; sotto, quelle messe da parte.
static mut NOW: Ref = 0;
static mut OLD: Vec<Ref> = Vec::new();
pub unsafe fn here() -> Ref { if NOW == 0 { 0 } else { field(NOW, 1) } }
class! { NSGraphicsContext: NSObject, 3 dies gone3;
    + "currentContext"(_c) -> Ref { NOW } + "setCurrentContext:"(_c, g: Ref) { objc_storeStrong(&raw mut NOW, g) } + "saveGraphicsState"(_c) { (*&raw mut OLD).push(objc_retain(NOW)); quartz::CGContextSaveGState(here()) } + "restoreGraphicsState"(_c) { if let Some(g) = (*&raw mut OLD).pop() { quartz::CGContextRestoreGState(here()); objc_storeStrong(&raw mut NOW, g); objc_release(g); } } + "currentContextDrawingToScreen"(_c) -> bool { true }
    + "graphicsContextWithCGContext:flipped:"(_c, c: Ref, f: bool) -> Ref { if c == 0 { return 0; } let o = notes::new(&NSGraphicsContext); keep(o, 1, c); coll::write(o, 2, f as usize); auto(o) } + "graphicsContextWithGraphicsPort:flipped:"(c, p: Ref, f: bool) -> Ref { send!(c, "graphicsContextWithCGContext:flipped:", p, f) } + "graphicsContextWithBitmapImageRep:"(c, b: Ref) -> Ref { send!(c, "graphicsContextWithCGContext:flipped:", rep_canvas(b), false) } + "graphicsContextWithWindow:"(c, w: Ref) -> Ref { send!(c, "graphicsContextWithCGContext:flipped:", view::canvas(w), false) }
    - "CGContext"(o) -> Ref { field(o, 1) } - "graphicsPort"(o) -> Ref { field(o, 1) } - "isFlipped"(o) -> bool { field(o, 2) != 0 } - "isDrawingToScreen"(_o) -> bool { true } - "saveGraphicsState"(o) { quartz::CGContextSaveGState(field(o, 1)) } - "restoreGraphicsState"(o) { quartz::CGContextRestoreGState(field(o, 1)) } - "flushGraphics"(_o) {} - "attributes"(_o) -> Ref { 0 }
    - "setShouldAntialias:"(o, a: bool) { quartz::CGContextSetShouldAntialias(field(o, 1), a) } - "shouldAntialias"(_o) -> bool { true } - "setImageInterpolation:"(o, q: usize) { quartz::CGContextSetInterpolationQuality(field(o, 1), q as i32) } - "imageInterpolation"(o) -> usize { quartz::CGContextGetInterpolationQuality(field(o, 1)) as usize } - "setCompositingOperation:"(o, k: usize) { quartz::CGContextSetBlendMode(field(o, 1), mode(k)) } - "compositingOperation"(_o) -> usize { 2 } - "setPatternPhase:"(o, p: Point) { quartz::CGContextSetPatternPhase(field(o, 1), Size { w: p.x, h: p.y }) } - "patternPhase"(_o) -> Point { Point { x: 0.0, y: 0.0 } } - "colorRenderingIntent"(_o) -> isize { 0 } - "setColorRenderingIntent:"(_o, _i: isize) {}
}
unsafe extern "C" fn gone3(o: Ref) { objc_release(field(o, 1)); objc_release(field(o, 3)); }
/// Disegna dentro `c` finché dura `f`.
pub unsafe fn on(c: Ref, flip: bool, f: impl FnOnce()) { let was = objc_retain(NOW); let g = send!(&raw const NSGraphicsContext as Ref, "graphicsContextWithCGContext:flipped:", c, flip); objc_storeStrong(&raw mut NOW, g); f(); objc_storeStrong(&raw mut NOW, was); objc_release(was); }
pub unsafe fn flipped() -> bool { NOW != 0 && field(NOW, 2) != 0 }
/// `NSCompositingOperation` coi numeri di `CGBlendMode`.
fn mode(k: usize) -> i32 { match k { 0 => 16, 1 => 17, 2 => 0, 3 => 18, 4 => 19, 5 => 20, 6 => 21, 7 => 22, 8 => 23, 9 => 24, 10 => 25, 11 => 26, 13 => 27, 14..=28 => k as i32 - 13, _ => 0 } }
/// Una riga di testo coll'angolo in `p`.
pub unsafe fn print(l: &text::Line, p: Point) {
    let c = here();
    let Some(k) = ctx(c) else { return };
    k.save();
    k.color([0.05, 0.1, 0.18, 1.0]);
    if flipped() { k.turn(Affine { a: 1.0, b: 0.0, c: 0.0, d: -1.0, x: p.x, y: p.y + l.asc }); } else { k.turn(quartz::moved(p.x, p.y + l.desc)); }
    text::show(l, c, Point { x: 0.0, y: 0.0 });
    k.back();
}
/// Un testo a capo dentro `r`, dall'alto; allineato come dice il suo stile.
pub unsafe fn paragraph(s: Ref, r: Rect) {
    let v = text::wrap(s, r.size.w);
    let st = if send!(s, "length") > 0 { text::get(send!(s, "attributesAtIndex:effectiveRange:", 0usize, 0usize), text::NSParagraphStyleAttributeName) } else { 0 };
    let side = if st == 0 { 0 } else { send!(st, "alignment" => usize) };
    let mut y = 0.0;
    for l in v { let h = libm::ceil(l.asc + l.desc); let x = r.at.x + match side { 1 => r.size.w - l.w, 2 => (r.size.w - l.w) / 2.0, _ => 0.0 }; print(&l, Point { x, y: if flipped() { r.at.y + y } else { r.top() - y - h } }); y += h; }
}
class! { NSParagraphStyle: NSObject, 6;
    + "defaultParagraphStyle"(_c) -> Ref { auto(notes::new(&NSMutableParagraphStyle)) } + "defaultWritingDirectionForLanguage:"(_c, _l: Ref) -> isize { 0 }
    - "alignment"(o) -> usize { field(o, 1) } - "lineBreakMode"(o) -> usize { field(o, 2) } - "lineSpacing"(o) -> f64 { f64::from_bits(field(o, 3) as u64) } - "paragraphSpacing"(o) -> f64 { f64::from_bits(field(o, 4) as u64) } - "headIndent"(o) -> f64 { f64::from_bits(field(o, 5) as u64) } - "firstLineHeadIndent"(o) -> f64 { f64::from_bits(field(o, 6) as u64) } - "tailIndent"(_o) -> f64 { 0.0 } - "tabStops"(_o) -> Ref { listing([]) } - "minimumLineHeight"(_o) -> f64 { 0.0 } - "maximumLineHeight"(_o) -> f64 { 0.0 } - "baseWritingDirection"(_o) -> isize { 0 }
    - "copyWithZone:"(o, _z: usize) -> Ref { let n = notes::new(&NSMutableParagraphStyle); for i in 1..=6 { coll::write(n, i, field(o, i)); } n } - "mutableCopyWithZone:"(o, _z: usize) -> Ref { send!(o, "copy") }
}
class! { NSMutableParagraphStyle: NSParagraphStyle, 0; - "setAlignment:"(o, a: usize) { coll::write(o, 1, a) } - "setLineBreakMode:"(o, a: usize) { coll::write(o, 2, a) } - "setLineSpacing:"(o, a: f64) { coll::write(o, 3, a.to_bits() as usize) } - "setParagraphSpacing:"(o, a: f64) { coll::write(o, 4, a.to_bits() as usize) } - "setHeadIndent:"(o, a: f64) { coll::write(o, 5, a.to_bits() as usize) } - "setFirstLineHeadIndent:"(o, a: f64) { coll::write(o, 6, a.to_bits() as usize) } - "setTailIndent:"(_o, _a: f64) {} - "setTabStops:"(_o, _a: Ref) {} - "setMinimumLineHeight:"(_o, _a: f64) {} - "setMaximumLineHeight:"(_o, _a: f64) {} - "setBaseWritingDirection:"(_o, _a: isize) {} - "setLineHeightMultiple:"(_o, _a: f64) {} - "setDefaultTabInterval:"(_o, _a: f64) {} }
data! { NSBlack: f64 = 0.0; NSDarkGray: f64 = 1.0 / 3.0; NSLightGray: f64 = 2.0 / 3.0; NSWhite: f64 = 1.0; }
c! {
    fn NSRectFill(r: Rect) { NSRectFillUsingOperation(r, 1) } fn NSRectFillUsingOperation(r: Rect, k: usize) { let c = here(); quartz::CGContextSaveGState(c); quartz::CGContextSetBlendMode(c, mode(k)); quartz::CGContextFillRect(c, r); quartz::CGContextRestoreGState(c) } fn NSRectFillList(r: *const Rect, n: isize) { for i in 0..n { NSRectFill(*r.offset(i)) } } fn NSRectFillListWithColors(r: *const Rect, k: *const Ref, n: isize) { for i in 0..n { send!(*k.offset(i), "setFill" => ()); NSRectFill(*r.offset(i)) } }
    fn NSDrawThreePartImage(r: Rect, a: Ref, b: Ref, c: Ref, down: bool, k: usize, alpha: f64, flip: bool) { three(r, [a, b, c], down, k, alpha, flip) }
    fn NSDisableScreenUpdates() {} fn NSEnableScreenUpdates() {}
    fn NSEraseRect(r: Rect) { send!(named("whiteColor", 0xFFFFFF, 1.0), "setFill" => ()); NSRectFill(r) } fn NSFrameRect(r: Rect) { NSFrameRectWithWidth(r, 1.0) } fn NSFrameRectWithWidth(r: Rect, w: f64) { for k in [rect(r.at.x, r.at.y, r.size.w, w), rect(r.at.x, r.top() - w, r.size.w, w), rect(r.at.x, r.at.y, w, r.size.h), rect(r.right() - w, r.at.y, w, r.size.h)] { NSRectFill(k) } } fn NSFrameRectWithWidthUsingOperation(r: Rect, w: f64, _k: usize) { NSFrameRectWithWidth(r, w) }
    fn NSRectClip(r: Rect) { quartz::CGContextClipToRect(here(), r) } fn NSRectClipList(r: *const Rect, n: isize) { quartz::CGContextClipToRects(here(), r, n.max(0) as usize) } fn NSDrawWindowBackground(r: Rect) { send!(named("windowBackgroundColor", 0xFFFCF7, 1.0), "setFill" => ()); NSRectFill(r) } fn NSSetFocusRingStyle(_k: usize) {}
    fn NSBestDepth(_n: Ref, _s: isize, _p: isize, _l: bool, _e: *mut bool) -> i32 { 520 } fn NSBitsPerSampleFromDepth(_d: i32) -> isize { 8 } fn NSBitsPerPixelFromDepth(_d: i32) -> isize { 24 } fn NSColorSpaceFromDepth(_d: i32) -> Ref { NSCalibratedRGBColorSpace as *const _ as Ref } fn NSPlanarFromDepth(_d: i32) -> bool { false } fn NSNumberOfColorComponents(n: Ref) -> isize { let t = string(n); if t.contains("White") { 1 } else if t.contains("CMYK") { 4 } else { 3 } }
}
class! { NSShadow: NSObject, 1; - "setShadowColor:"(_o, _c: Ref) {} - "setShadowOffset:"(_o, _s: Size) {} - "setShadowBlurRadius:"(_o, _r: f64) {} - "set"(_o) {} - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) } }
class! { NSGradient: NSObject, 1 dies die1;
    - "initWithStartingColor:endingColor:"(o, a: Ref, b: Ref) -> Ref { coll::write(o, 1, quartz::blendings(&[rgba(a), rgba(b)], |i| i as f64)); o } - "initWithColors:"(o, l: Ref) -> Ref { let v: Vec<_> = things(l).into_iter().map(|c| rgba(c)).collect(); let n = (v.len().max(2) - 1) as f64; coll::write(o, 1, quartz::blendings(&v, |i| i as f64 / n)); o } - "initWithColors:atLocations:colorSpace:"(o, l: Ref, p: *const f64, _s: Ref) -> Ref { let v: Vec<_> = things(l).into_iter().map(|c| rgba(c)).collect(); coll::write(o, 1, quartz::blendings(&v, |i| *p.add(i))); o }
    - "drawInRect:angle:"(o, r: Rect, a: f64) { let c = here(); quartz::CGContextSaveGState(c); quartz::CGContextClipToRect(c, r); let (s, k) = libm::sincos(a.to_radians()); let (mx, my) = (r.at.x + r.size.w / 2.0, r.at.y + r.size.h / 2.0); let l = (r.size.w * k.abs() + r.size.h * s.abs()) / 2.0; quartz::CGContextDrawLinearGradient(c, field(o, 1), Point { x: mx - k * l, y: my - s * l }, Point { x: mx + k * l, y: my + s * l }, 3); quartz::CGContextRestoreGState(c) }
    - "drawInBezierPath:angle:"(o, p: Ref, a: f64) { let c = here(); quartz::CGContextSaveGState(c); send!(p, "addClip" => ()); let r = quartz::CGPathGetBoundingBox(field(p, 1)); send!(o, "drawInRect:angle:", r, a => ()); quartz::CGContextRestoreGState(c) } - "drawFromPoint:toPoint:options:"(o, a: Point, b: Point, k: usize) { quartz::CGContextDrawLinearGradient(here(), field(o, 1), a, b, k as u32) }
}
/// Colori e punti, uno dopo l'altro, fino al primo colore che manca.
unsafe extern "C" fn v_gradient(o: Ref, _s: Sel, mut c: Ref, va: fmt::Va) -> Ref { let (mut v, mut at) = (Vec::new(), Vec::new()); while c != 0 { v.push(rgba(c)); at.push(fmt::real_arg(va, false)); c = fmt::next(va) as Ref; } if !v.is_empty() { coll::write(o, 1, quartz::blendings(&v, |i| at[i])); } o }
variadic! { _hmac_gradient 3 v_gradient; }
crate::found::loose! { NSGradient; - "initWithColorsAndLocations:" "Ref|Ref|Sel|Ref" _hmac_gradient; }
unsafe extern "C" fn die1(o: Ref) { objc_release(field(o, 1)) }

// I tracciati: un `CGPath`, e come si disegna la linea.
#[derive(Clone)] struct Pen { w: f64, cap: usize, join: usize, limit: f64, even: usize, dash: (f64, Vec<f64>) }
impl Default for Pen { fn default() -> Pen { Pen { w: 1.0, cap: 0, join: 0, limit: 10.0, even: 0, dash: (0.0, Vec::new()) } } }
unsafe fn bez<'a>(o: Ref) -> &'a mut Path { if field(o, 1) == 0 { coll::write(o, 1, thing(&CGPath, Path::default())); } &mut *(field(field(o, 1), 1) as *mut Path) }
unsafe fn pen<'a>(o: Ref) -> &'a mut Pen { state::<Pen>(o, 2) }
unsafe extern "C" fn gone_bez(o: Ref) { objc_release(field(o, 1)); lose::<Pen>(o, 2) }
unsafe fn trace(o: Ref) -> Ref { bez(o); let (c, p) = (here(), pen(o)); quartz::CGContextSetLineWidth(c, p.w); quartz::CGContextSetLineCap(c, p.cap as i32); quartz::CGContextSetLineJoin(c, p.join as i32); quartz::CGContextSetMiterLimit(c, p.limit); quartz::CGContextSetLineDash(c, p.dash.0, p.dash.1.as_ptr(), p.dash.1.len()); quartz::CGContextBeginPath(c); quartz::CGContextAddPath(c, field(o, 1)); c }
class! { NSBezierPath: NSObject, 2 dies gone_bez;
    + "bezierPath"(c) -> Ref { auto(send!(c, "new")) } + "bezierPathWithRect:"(c, r: Rect) -> Ref { let o = auto(send!(c, "new")); bez(o).rect(r); o } + "bezierPathWithOvalInRect:"(c, r: Rect) -> Ref { let o = auto(send!(c, "new")); bez(o).oval(SAME, r); o } + "bezierPathWithRoundedRect:xRadius:yRadius:"(c, r: Rect, x: f64, y: f64) -> Ref { let o = auto(send!(c, "new")); bez(o).round(SAME, r, x, y); o } + "bezierPathWithCGPath:"(c, p: Ref) -> Ref { let o = auto(send!(c, "new")); if let Some(p) = path(p) { *bez(o) = p.clone(); } o }
    + "fillRect:"(_c, r: Rect) { NSRectFillUsingOperation(r, 2) } + "strokeRect:"(_c, r: Rect) { quartz::CGContextStrokeRect(here(), r) } + "clipRect:"(_c, r: Rect) { quartz::CGContextClipToRect(here(), r) } + "strokeLineFromPoint:toPoint:"(_c, a: Point, b: Point) { quartz::CGContextStrokeLineSegments(here(), [a, b].as_ptr(), 2) } + "setDefaultLineWidth:"(_c, _w: f64) {} + "defaultLineWidth"(_c) -> f64 { 1.0 }
    - "moveToPoint:"(o, a: Point) { bez(o).0.push(M(a)) } - "lineToPoint:"(o, a: Point) { bez(o).0.push(L(a)) } - "curveToPoint:controlPoint1:controlPoint2:"(o, c: Point, a: Point, b: Point) { bez(o).0.push(C(a, b, c)) } - "closePath"(o) { bez(o).0.push(Z) } - "removeAllPoints"(o) { bez(o).0.clear() } - "relativeMoveToPoint:"(o, a: Point) { let h = quartz::CGPathGetCurrentPoint(field(o, 1)); bez(o).0.push(M(Point { x: h.x + a.x, y: h.y + a.y })) } - "relativeLineToPoint:"(o, a: Point) { let h = quartz::CGPathGetCurrentPoint(field(o, 1)); bez(o).0.push(L(Point { x: h.x + a.x, y: h.y + a.y })) }
    - "appendBezierPath:"(o, p: Ref) { let v = bez(p).0.clone(); bez(o).0.extend(v) } - "appendBezierPathWithRect:"(o, r: Rect) { bez(o).rect(r) } - "appendBezierPathWithOvalInRect:"(o, r: Rect) { bez(o).oval(SAME, r) } - "appendBezierPathWithRoundedRect:xRadius:yRadius:"(o, r: Rect, x: f64, y: f64) { bez(o).round(SAME, r, x, y) } - "appendBezierPathWithPoints:count:"(o, p: *const Point, n: isize) { for i in 0..n { let a = *p.offset(i); let q = bez(o); q.0.push(if q.0.is_empty() { M(a) } else { L(a) }) } }
    - "appendBezierPathWithArcWithCenter:radius:startAngle:endAngle:clockwise:"(o, c: Point, r: f64, a: f64, b: f64, k: bool) { bez(o); quartz::CGPathAddArc(field(o, 1), core::ptr::null(), c.x, c.y, r, a.to_radians(), b.to_radians(), k) } - "appendBezierPathWithArcWithCenter:radius:startAngle:endAngle:"(o, c: Point, r: f64, a: f64, b: f64) { bez(o); quartz::CGPathAddArc(field(o, 1), core::ptr::null(), c.x, c.y, r, a.to_radians(), b.to_radians(), false) } - "appendBezierPathWithArcFromPoint:toPoint:radius:"(o, a: Point, b: Point, r: f64) { bez(o); quartz::CGPathAddArcToPoint(field(o, 1), core::ptr::null(), a.x, a.y, b.x, b.y, r) }
    - "fill"(o) { let c = trace(o); if pen(o).even != 0 { quartz::CGContextEOFillPath(c) } else { quartz::CGContextFillPath(c) } } - "stroke"(o) { quartz::CGContextStrokePath(trace(o)) } - "addClip"(o) { let c = trace(o); if pen(o).even != 0 { quartz::CGContextEOClip(c) } else { quartz::CGContextClip(c) } } - "setClip"(o) { send!(o, "addClip" => ()) }
    - "setLineWidth:"(o, w: f64) { pen(o).w = w } - "lineWidth"(o) -> f64 { pen(o).w } - "setLineCapStyle:"(o, k: usize) { pen(o).cap = k } - "lineCapStyle"(o) -> usize { pen(o).cap } - "setLineJoinStyle:"(o, k: usize) { pen(o).join = k } - "lineJoinStyle"(o) -> usize { pen(o).join } - "setMiterLimit:"(o, k: f64) { pen(o).limit = k } - "miterLimit"(o) -> f64 { pen(o).limit } - "setWindingRule:"(o, k: usize) { pen(o).even = k } - "windingRule"(o) -> usize { pen(o).even } - "setFlatness:"(_o, _k: f64) {} - "setLineDash:count:phase:"(o, v: *const f64, n: isize, f: f64) { pen(o).dash = (f, if v.is_null() { Vec::new() } else { core::slice::from_raw_parts(v, n.max(0) as usize).to_vec() }) }
    - "isEmpty"(o) -> bool { bez(o).0.is_empty() } - "bounds"(o) -> Rect { bez(o); quartz::CGPathGetPathBoundingBox(field(o, 1)) } - "controlPointBounds"(o) -> Rect { bez(o).frame() } - "currentPoint"(o) -> Point { bez(o); quartz::CGPathGetCurrentPoint(field(o, 1)) } - "containsPoint:"(o, p: Point) -> bool { bez(o); quartz::CGPathContainsPoint(field(o, 1), core::ptr::null(), p, pen(o).even != 0) } - "elementCount"(o) -> isize { bez(o).0.len() as isize } - "CGPath"(o) -> Ref { bez(o); field(o, 1) }
    - "elementAtIndex:associatedPoints:"(o, i: isize, p: *mut Point) -> usize { let (k, v) = match bez(o).0[i as usize] { M(a) => (0, alloc::vec![a]), L(a) => (1, alloc::vec![a]), Q(a, b) => (2, alloc::vec![a, a, b]), C(a, b, c) => (2, alloc::vec![a, b, c]), Z => (3, Vec::new()) }; if !p.is_null() { for (i, a) in v.into_iter().enumerate() { *p.add(i) = a; } } k } - "elementAtIndex:"(o, i: isize) -> usize { send!(o, "elementAtIndex:associatedPoints:", i, 0usize) }
    - "transformUsingAffineTransform:"(o, t: Ref) { let mut m = SAME; send!(t, "getTransform:", &mut m as *mut Affine => ()); *bez(o) = bez(o).through(m) } - "copyWithZone:"(o, _z: usize) -> Ref { let n = notes::new(&NSBezierPath); *bez(n) = bez(o).clone(); *pen(n) = pen(o).clone(); n }
}
unsafe fn mat<'a>(o: Ref) -> &'a mut Affine { &mut *((o + 8) as *mut Affine) }
class! { NSAffineTransform: NSObject, 6;
    + "transform"(c) -> Ref { auto(send!(c, "new")) } - "init"(o) -> Ref { *mat(o) = SAME; o } - "initWithTransform:"(o, t: Ref) -> Ref { *mat(o) = *mat(t); o } - "copyWithZone:"(o, _z: usize) -> Ref { let n = notes::new(&NSAffineTransform); *mat(n) = *mat(o); n } - "getTransform:"(o, p: *mut Affine) { *p = *mat(o) } - "setTransform:"(o, p: *const Affine) { *mat(o) = *p }
    - "translateXBy:yBy:"(o, x: f64, y: f64) { *mat(o) = quartz::moved(x, y).then(*mat(o)) } - "scaleBy:"(o, k: f64) { *mat(o) = quartz::sized(k, k).then(*mat(o)) } - "scaleXBy:yBy:"(o, x: f64, y: f64) { *mat(o) = quartz::sized(x, y).then(*mat(o)) } - "rotateByDegrees:"(o, a: f64) { *mat(o) = quartz::CGAffineTransformMakeRotation(a.to_radians()).then(*mat(o)) } - "rotateByRadians:"(o, a: f64) { *mat(o) = quartz::CGAffineTransformMakeRotation(a).then(*mat(o)) } - "appendTransform:"(o, t: Ref) { *mat(o) = mat(o).then(*mat(t)) } - "prependTransform:"(o, t: Ref) { *mat(o) = mat(t).then(*mat(o)) } - "invert"(o) { *mat(o) = mat(o).back() } - "concat"(o) { quartz::CGContextConcatCTM(here(), *mat(o)) } - "set"(o) { quartz::CGContextSetCTM(here(), *mat(o)) }
    - "transformPoint:"(o, p: Point) -> Point { mat(o).of(p) } - "transformSize:"(o, s: Size) -> Size { quartz::CGSizeApplyAffineTransform(s, *mat(o)) }
}

// Le immagini.
/// La misura, i pezzi (`NSImageRep`), il nome, se è un disegno di sistema (si colora da sé), la tela mentre ci si disegna, il blocco che la disegna.
#[derive(Default)] struct Pic { size: Size, reps: Vec<Ref>, name: Ref, template: bool, canvas: Ref, flip: bool, draw: usize, caps: [f64; 4] }
impl Drop for Pic { fn drop(&mut self) { unsafe { for &r in &self.reps { objc_release(r); } objc_release(self.name); objc_release(self.canvas); if self.draw != 0 { block::_Block_release(self.draw as *mut _); } } } }
unsafe fn pic<'a>(o: Ref) -> &'a mut Pic { state::<Pic>(o, 1) }
unsafe extern "C" fn gone_pic(o: Ref) { lose::<Pic>(o, 1) }
/// La sua immagine in punti, dalla parte più grande.
pub unsafe fn bits(o: Ref) -> Ref {
    if o == 0 { return 0; }
    let p = pic(o);
    let best = p.reps.iter().copied().map(|r| (r, send!(r, "CGImage"))).filter(|r| r.1 != 0).max_by_key(|r| quartz::CGImageGetWidth(r.1));
    if let Some(b) = best { return b.1; }
    if p.draw != 0 && p.size.w > 0.0 {
        let (w, h) = (libm::ceil(p.size.w) as usize, libm::ceil(p.size.h) as usize);
        let c = sheet(core::ptr::null_mut(), w, h);
        let (r, f, flip) = (rect(0.0, 0.0, p.size.w, p.size.h), p.draw, p.flip);
        if flip { if let Some(k) = ctx(c) { k.turn(Affine { a: 1.0, b: 0.0, c: 0.0, d: -1.0, x: 0.0, y: h as f64 }); } }
        on(c, flip, || { core::mem::transmute::<usize, extern "C" fn(usize, Rect) -> bool>(arm::method((*(f as *const block::Block)).run, c"B@{CGRect=dddd}".as_ptr().cast()))(f, r); });
        let g = quartz::CGBitmapContextCreateImage(c);
        objc_release(c);
        add_rep(o, g);
        objc_release(g);
        return bits(o);
    }
    0
}
unsafe fn add_rep(o: Ref, g: Ref) { let r = rep(g); pic(o).reps.push(r); let k = pic(o); if k.size.w == 0.0 { k.size = Size { w: quartz::CGImageGetWidth(g) as f64, h: quartz::CGImageGetHeight(g) as f64 }; } }
/// Legge un file d'immagine: per ora PNG, ICNS e BMP (gli altri: `None`).
pub unsafe fn decode(b: &[u8]) -> Option<Ref> { let (w, h, v) = shots::read(b)?; Some(picture(w, h, v)) }
unsafe fn load(o: Ref, b: &[u8]) -> Ref { if b.starts_with(b"%PDF") { if let Some((s, g)) = pdf::page(b) { pic(o).size = s; add_rep(o, g); objc_release(g); return o; } } match decode(b) { Some(g) => { add_rep(o, g); objc_release(g); o } None => { objc_release(o); 0 } } }
/// Un simbolo di sistema chiesto per nome. Se non lo conosciamo: un tondo quando `any`, che il programma ci conta, se no niente.
unsafe fn symbol(n: &str, any: bool) -> Ref {
    let ring: &[i16] = &[1, 12, 384, 256, 367, 320, 320, 367, 256, 384, 192, 367, 145, 320, 128, 256, 145, 192, 192, 145, 256, 128, 320, 145, 367, 192];
    let Some(d) = band::sign(n).or(if any { Some(ring) } else { None }) else { return 0 };
    let key = alloc::format!("segno {n}");
    if let Some(e) = (*&raw const IMAGES).iter().find(|e| e.0 == key) { return e.1; }
    let (o, g) = (notes::new(&NSImage), band::stamp(d, 72));
    (pic(o).size, pic(o).template, pic(o).name) = (Size { w: 18.0, h: 18.0 }, true, cf::new(n));
    add_rep(o, g);
    objc_release(g);
    (*&raw mut IMAGES).push((key, o));
    o
}
static mut IMAGES: Vec<(String, Ref)> = Vec::new();
class! { NSImage: NSObject, 1 dies gone_pic;
    + "imageNamed:"(_c, n: Ref) -> Ref {
        let t = string(n);
        if let Some(e) = (*&raw const IMAGES).iter().find(|e| e.0 == t) { return e.1; }
        let p = folder::main_pack();
        let find = |t: &str| ["png", "icns", "pdf", "tiff", "jpg", "bmp"].iter().find_map(|x| { let r = send!(p, "pathForResource:ofType:", words(t), words(x)); (r != 0).then(|| string(r)) });
        // L'icona del programma sta nel suo `Info.plist`.
        let f = if t == "NSApplicationIcon" { let i = send!(p, "objectForInfoDictionaryKey:", words("CFBundleIconFile")); if i == 0 { None } else { find(string(i).trim_end_matches(".icns")) } } else { find(&t).or_else(|| find(found::cut_ext(&t).0)) };
        if f.is_none() {
            if let Some((g, k, mask)) = assets::image(&t) {
                let o = notes::new(&NSImage);
                pic(o).size = Size { w: quartz::CGImageGetWidth(g) as f64 / k, h: quartz::CGImageGetHeight(g) as f64 / k };
                (pic(o).name, pic(o).template) = (objc_retain(n), mask || t.ends_with("Template"));
                add_rep(o, g);
                objc_release(g);
                (*&raw mut IMAGES).push((t, o));
                return o;
            }
            if t.starts_with("NS") { return symbol(&t, false); }
        }
        let o = match f.and_then(|f| folder::slurp(&f).ok()) { Some(b) => load(notes::new(&NSImage), &b), None => 0 };
        if o != 0 { pic(o).name = objc_retain(n); pic(o).template = t.ends_with("Template"); (*&raw mut IMAGES).push((t, o)); }
        o
    }
    + "imageWithSize:flipped:drawingHandler:"(_c, s: Size, f: bool, b: usize) -> Ref { let o = auto(notes::new(&NSImage)); let p = pic(o); (p.size, p.flip, p.draw) = (s, f, block::_Block_copy(b as *mut _) as usize); o } + "imageWithSystemSymbolName:accessibilityDescription:"(_c, n: Ref, _d: Ref) -> Ref { symbol(&string(n), true) } + "imageWithSystemSymbolName:variableValue:accessibilityDescription:"(_c, n: Ref, _v: f64, _d: Ref) -> Ref { symbol(&string(n), true) } + "imageWithSymbolName:bundle:variableValue:"(_c, n: Ref, _b: Ref, _v: f64) -> Ref { symbol(&string(n), true) } - "imageWithSymbolConfiguration:"(o, _k: Ref) -> Ref { o } + "imageTypes"(_c) -> Ref { listing([words("public.png"), words("com.apple.icns"), words("com.microsoft.bmp")]) } + "imageFileTypes"(_c) -> Ref { listing([words("png"), words("icns"), words("bmp")]) } + "imageUnfilteredTypes"(c) -> Ref { send!(c, "imageTypes") } + "canInitWithPasteboard:"(_c, _p: Ref) -> bool { false }
    - "init"(o) -> Ref { pic(o); o } - "initWithSize:"(o, s: Size) -> Ref { pic(o).size = s; o } - "initWithCGImage:size:"(o, g: Ref, s: Size) -> Ref { pic(o).size = s; if g != 0 { add_rep(o, g); } o } - "initWithData:"(o, d: Ref) -> Ref { load(o, data(d)) } - "initWithContentsOfFile:"(o, p: Ref) -> Ref { match folder::slurp(&string(p)) { Ok(b) => load(o, &b), Err(_) => { objc_release(o); 0 } } } - "initByReferencingFile:"(o, p: Ref) -> Ref { send!(o, "initWithContentsOfFile:", p) } - "initWithContentsOfURL:"(o, u: Ref) -> Ref { send!(o, "initWithContentsOfFile:", send!(u, "path")) } - "initWithPasteboard:"(o, _p: Ref) -> Ref { objc_release(o); 0 }
    - "size"(o) -> Size { pic(o).size } - "setSize:"(o, s: Size) { pic(o).size = s } - "isTemplate"(o) -> bool { pic(o).template } - "setTemplate:"(o, t: bool) { pic(o).template = t } - "name"(o) -> Ref { pic(o).name } - "setName:"(o, n: Ref) -> bool { objc_storeStrong(&mut pic(o).name, n); if n != 0 { (*&raw mut IMAGES).push((string(n), objc_retain(o))); } true } - "representations"(o) -> Ref { listing(pic(o).reps.iter().copied()) } - "addRepresentation:"(o, r: Ref) { pic(o).reps.push(objc_retain(r)); if pic(o).size.w == 0.0 { pic(o).size = send!(r, "size" => Size); } } - "addRepresentations:"(o, l: Ref) { for r in things(l) { send!(o, "addRepresentation:", r => ()) } } - "removeRepresentation:"(o, r: Ref) { if let Some(i) = pic(o).reps.iter().position(|x| *x == r) { objc_release(pic(o).reps.remove(i)); } } - "bestRepresentationForRect:context:hints:"(o, _r: Rect, _c: Ref, _h: Ref) -> Ref { bits(o); pic(o).reps.last().copied().unwrap_or(0) }
    - "isValid"(o) -> bool { bits(o) != 0 || pic(o).size.w > 0.0 } - "isFlipped"(o) -> bool { pic(o).flip } - "setFlipped:"(o, f: bool) { pic(o).flip = f } - "setCacheMode:"(_o, _m: usize) {} - "capInsets"(o) -> [f64; 4] { pic(o).caps } - "setCapInsets:"(o, c: Rect) { pic(o).caps = [c.at.x, c.at.y, c.size.w, c.size.h] } - "setResizingMode:"(_o, _m: isize) {} - "resizingMode"(_o) -> isize { 1 } - "setScalesWhenResized:"(_o, _m: bool) {} - "setMatchesOnMultipleResolution:"(_o, _m: bool) {} - "setAccessibilityDescription:"(_o, _d: Ref) {} - "accessibilityDescription"(_o) -> Ref { 0 } - "recache"(_o) {} - "alignmentRect"(o) -> Rect { let s = pic(o).size; rect(0.0, 0.0, s.w, s.h) } - "setAlignmentRect:"(_o, _r: Rect) {} - "delegate"(_o) -> Ref { 0 } - "setDelegate:"(_o, _d: Ref) {}
    - "TIFFRepresentation"(o) -> Ref { let g = bits(o); if g == 0 { 0 } else { auto(made(Data(shots::png(g)))) } } - "CGImageForProposedRect:context:hints:"(o, _r: usize, _c: Ref, _h: Ref) -> Ref { bits(o) } - "layerContentsForContentsScale:"(o, _s: f64) -> Ref { bits(o) } - "recommendedLayerContentsScale:"(_o, s: f64) -> f64 { s }
    - "lockFocus"(o) { let p = pic(o); let (w, h) = (libm::ceil(p.size.w).max(1.0) as usize, libm::ceil(p.size.h).max(1.0) as usize); let g = bits(o); let c = sheet(core::ptr::null_mut(), w, h); if g != 0 { quartz::CGContextDrawImage(c, rect(0.0, 0.0, w as f64, h as f64), g); } objc_release(core::mem::replace(&mut p.canvas, c)); (*&raw mut OLD).push(objc_retain(NOW)); objc_storeStrong(&raw mut NOW, send!(&raw const NSGraphicsContext as Ref, "graphicsContextWithCGContext:flipped:", c, false)); } - "lockFocusFlipped:"(o, _f: bool) { send!(o, "lockFocus" => ()) }
    - "unlockFocus"(o) { let p = pic(o); if p.canvas == 0 { return; } for r in p.reps.drain(..) { objc_release(r); } let g = quartz::CGBitmapContextCreateImage(p.canvas); objc_release(core::mem::take(&mut p.canvas)); add_rep(o, g); objc_release(g); if let Some(g) = (*&raw mut OLD).pop() { objc_storeStrong(&raw mut NOW, g); objc_release(g); } }
    - "drawInRect:fromRect:operation:fraction:respectFlipped:hints:"(o, r: Rect, from: Rect, k: usize, a: f64, f: bool, _h: Ref) { draw(o, r, from, k, a, f && flipped()) } - "drawInRect:fromRect:operation:fraction:"(o, r: Rect, from: Rect, k: usize, a: f64) { draw(o, r, from, k, a, false) } - "drawInRect:"(o, r: Rect) { draw(o, r, rect(0.0, 0.0, 0.0, 0.0), 2, 1.0, flipped()) } - "drawAtPoint:fromRect:operation:fraction:"(o, p: Point, from: Rect, k: usize, a: f64) { let s = if from.size.w > 0.0 { from.size } else { pic(o).size }; draw(o, Rect { at: p, size: s }, from, k, a, false) } - "compositeToPoint:operation:"(o, p: Point, k: usize) { draw(o, Rect { at: p, size: pic(o).size }, rect(0.0, 0.0, 0.0, 0.0), k, 1.0, flipped()) } - "drawRepresentation:inRect:"(o, _r: Ref, r: Rect) -> bool { draw(o, r, rect(0.0, 0.0, 0.0, 0.0), 2, 1.0, false); true }
    - "copyWithZone:"(o, _z: usize) -> Ref { let n = notes::new(&NSImage); let (a, b) = (pic(n), pic(o)); (a.size, a.template, a.flip, a.caps) = (b.size, b.template, b.flip, b.caps); a.reps = b.reps.iter().map(|&r| objc_retain(r)).collect(); if b.draw != 0 { a.draw = block::_Block_copy(b.draw as *mut _) as usize; } n }
}
/// Disegna la parte `from` (vuota: tutta) in `r`; `flip` la tiene dritta dove le y vanno in giù.
unsafe fn draw(o: Ref, r: Rect, from: Rect, k: usize, a: f64, flip: bool) {
    let (g, s) = (bits(o), pic(o).size);
    let (Some(i), Some(c)) = (quartz::image(g), ctx(here())) else { return };
    let (kx, ky) = (i.w as f64 / s.w.max(1e-9), i.h as f64 / s.h.max(1e-9));
    let f = if from.void() { rect(0.0, 0.0, i.w as f64, i.h as f64) } else { rect(from.at.x * kx, (s.h - from.top()) * ky, from.size.w * kx, from.size.h * ky) };
    let r = if r.void() { Rect { at: r.at, size: s } } else { r };
    c.save();
    quartz::CGContextSetBlendMode(here(), mode(k));
    if a < 1.0 { quartz::CGContextSetAlpha(here(), a); }
    let p = pic(o).caps;
    if from.void() && p != [0.0; 4] {
        // I bordi tengono la loro misura, si allunga il mezzo: nove pezzi, contati dall'alto a sinistra.
        let cuts = |a: f64, z: f64, all: f64| [0.0, a, (all - z).max(a), all];
        let (x, y, dx, dy) = (cuts(p[1], p[3], s.w), cuts(p[0], p[2], s.h), cuts(p[1], p[3], r.size.w), cuts(p[0], p[2], r.size.h));
        for n in 0..9 {
            let (a, b) = (n % 3, n / 3);
            let (w, h) = (dx[a + 1] - dx[a], dy[b + 1] - dy[b]);
            let to = rect(r.at.x + dx[a], if flip { r.at.y + dy[b] } else { r.top() - dy[b + 1] }, w, h);
            let of = rect(x[a] * kx, y[b] * ky, (x[a + 1] - x[a]) * kx, (y[b + 1] - y[b]) * ky);
            if !to.void() && !of.void() { c.image(to, i, of, flip); }
        }
    } else { c.image(r, i, f, flip); }
    c.back();
}
/// Tre immagini in fila (o in colonna): i capi come sono, quella di mezzo allungata.
unsafe fn three(r: Rect, v: [Ref; 3], down: bool, k: usize, a: f64, flip: bool) {
    let long = |o: Ref| if o == 0 { 0.0 } else if down { pic(o).size.h } else { pic(o).size.w };
    let (s, e, all) = (long(v[0]), long(v[2]), if down { r.size.h } else { r.size.w });
    for (o, at, n) in [(v[0], 0.0, s), (v[1], s, all - s - e), (v[2], all - e, e)] {
        if o == 0 || n <= 0.0 { continue; }
        let to = if down { rect(r.at.x, if flip { r.at.y + at } else { r.top() - at - n }, r.size.w, n) } else { rect(r.at.x + at, r.at.y, n, r.size.h) };
        draw(o, to, rect(0.0, 0.0, 0.0, 0.0), k, a, flip);
    }
}
/// Un `NSBitmapImageRep`: l'immagine (1), o la tela (2) se il programma ci scrive. L'immagine si rifà
/// dalla tela solo se i punti sono cambiati (3, la loro impronta): chi disegna può farlo a pezzi, mentre già si vede.
unsafe fn rep(g: Ref) -> Ref { let o = notes::new(&NSBitmapImageRep); keep(o, 1, g); o }
unsafe fn rep_canvas(o: Ref) -> Ref { if field(o, 2) == 0 { let g = field(o, 1); let (w, h) = (quartz::CGImageGetWidth(g), quartz::CGImageGetHeight(g)); let c = sheet(core::ptr::null_mut(), w.max(1), h.max(1)); quartz::CGContextDrawImage(c, rect(0.0, 0.0, w as f64, h as f64), g); coll::write(o, 2, c); } field(o, 2) }
unsafe extern "C" fn die2(o: Ref) { objc_release(field(o, 1)); objc_release(field(o, 2)); }
class! { NSImageRep: NSObject, 4 dies die2; - "size"(o) -> Size { let g = send!(o, "CGImage"); Size { w: quartz::CGImageGetWidth(g) as f64, h: quartz::CGImageGetHeight(g) as f64 } } - "setSize:"(_o, _s: Size) {} - "pixelsWide"(o) -> isize { quartz::CGImageGetWidth(send!(o, "CGImage")) as isize } - "pixelsHigh"(o) -> isize { quartz::CGImageGetHeight(send!(o, "CGImage")) as isize } - "hasAlpha"(_o) -> bool { true } - "bitsPerSample"(_o) -> isize { 8 } - "colorSpaceName"(_o) -> Ref { NSCalibratedRGBColorSpace as *const _ as Ref } - "drawInRect:"(o, r: Rect) -> bool { quartz::CGContextDrawImage(here(), r, send!(o, "CGImage")); true } - "draw"(o) -> bool { send!(o, "drawInRect:", Rect { at: Point { x: 0.0, y: 0.0 }, size: send!(o, "size" => Size) } => bool) } - "CGImageForProposedRect:context:hints:"(o, _r: usize, _c: Ref, _h: Ref) -> Ref { send!(o, "CGImage") } }
class! { NSBitmapImageRep: NSImageRep, 0;
    + "imageRepWithData:"(c, d: Ref) -> Ref { auto(send!(send!(c, "alloc"), "initWithData:", d)) } + "imageRepsWithData:"(c, d: Ref) -> Ref { let r = send!(c, "imageRepWithData:", d); if r == 0 { listing([]) } else { listing([r]) } } + "representationOfImageRepsInArray:usingType:properties:"(_c, l: Ref, _t: usize, _p: Ref) -> Ref { things(l).first().map_or(0, |r| auto(made(Data(shots::png(send!(*r, "CGImage")))))) }
    - "initWithData:"(o, d: Ref) -> Ref { match decode(data(d)) { Some(g) => { coll::write(o, 1, g); o } None => { objc_release(o); 0 } } } - "initWithCGImage:"(o, g: Ref) -> Ref { keep(o, 1, g); o } - "initWithFocusedViewRect:"(o, r: Rect) -> Ref { let g = quartz::CGBitmapContextCreateImage(here()); let k = quartz::CGImageCreateWithImageInRect(g, r); objc_release(g); coll::write(o, 1, k); o }
    // Una tela di punti RGBA in fila, come quasi tutti la chiedono; altre forme no.
    - "initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:"(o, p: *const *mut u8, w: isize, h: isize, b: isize, n: isize, a: bool, planar: bool, _s: Ref, row: isize, x: isize) -> Ref { if planar || w <= 0 || h <= 0 || b != 8 { objc_release(o); return 0; } let at = if p.is_null() { core::ptr::null_mut() } else { *p }; let c = quartz::CGBitmapContextCreate(at, w as usize, h as usize, 8, if row > 0 { row as usize } else { (w * n.max(x / 8)) as usize }, quartz::space(if n < 3 { 0 } else { 1 }), if a { 1 } else if x > n * 8 { 5 } else { 0 }); if c == 0 { objc_release(o); return 0; } coll::write(o, 2, c); o }
    - "initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bitmapFormat:bytesPerRow:bitsPerPixel:"(o, p: *const *mut u8, w: isize, h: isize, b: isize, n: isize, a: bool, planar: bool, _s: Ref, f: usize, row: isize, x: isize) -> Ref { if planar || w <= 0 || h <= 0 || b != 8 { objc_release(o); return 0; } let at = if p.is_null() { core::ptr::null_mut() } else { *p }; let k = if !a { if x <= n * 8 { 0 } else { 5 + (f & 1) as u32 } } else { match f & 3 { 0 => 1, 1 => 2, 2 => 3, _ => 4 } }; let c = quartz::CGBitmapContextCreate(at, w as usize, h as usize, 8, if row > 0 { row as usize } else { (w * n.max(x / 8)) as usize }, quartz::space(if n < 3 { 0 } else { 1 }), k); if c == 0 { objc_release(o); return 0; } coll::write(o, 2, c); o }
    - "CGImage"(o) -> Ref { if let Some(c) = ctx(field(o, 2)) { let k = c.mark(); if field(o, 1) == 0 || k != field(o, 3) { objc_release(field(o, 1)); coll::write(o, 1, c.picture()); coll::write(o, 3, k); } } field(o, 1) } - "bitmapData"(o) -> *mut u8 { quartz::CGBitmapContextGetData(rep_canvas(o)) } - "bytesPerRow"(o) -> isize { quartz::CGBitmapContextGetBytesPerRow(rep_canvas(o)) as isize } - "bitsPerPixel"(o) -> isize { quartz::CGBitmapContextGetBitsPerPixel(rep_canvas(o)) as isize } - "samplesPerPixel"(o) -> isize { quartz::CGBitmapContextGetBitsPerPixel(rep_canvas(o)) as isize / 8 } - "bitmapFormat"(_o) -> usize { 0 } - "isPlanar"(_o) -> bool { false }
    - "colorAtX:y:"(o, x: isize, y: isize) -> Ref { let g = send!(o, "CGImage"); match quartz::image(g) { Some(i) if x >= 0 && y >= 0 && (x as usize) < i.w && (y as usize) < i.h => { let c = i.dots()[y as usize * i.w + x as usize]; let a = (c >> 24) as f64; let f = |s: u32| if a == 0.0 { 0.0 } else { (c >> s & 255) as f64 / a }; tint(1, &[f(16), f(8), f(0), a / 255.0]) } _ => 0 } }
    - "representationUsingType:properties:"(o, _t: usize, _p: Ref) -> Ref { auto(made(Data(shots::png(send!(o, "CGImage"))))) } - "TIFFRepresentation"(o) -> Ref { auto(made(Data(shots::png(send!(o, "CGImage"))))) } - "setProperty:withValue:"(_o, _k: Ref, _v: Ref) {}
}

// Il puntatore: la forma, coi numeri di `wp_cursor_shape`.
static mut CURSOR: Ref = 0;
static mut HIDDEN: i32 = 0;
unsafe fn cursor(k: usize) -> Ref { static mut KNOWN: Vec<(usize, Ref)> = Vec::new(); let v = &mut *&raw mut KNOWN; if let Some(e) = v.iter().find(|e| e.0 == k) { return e.1; } let o = notes::new(&NSCursor); coll::write(o, 1, k); v.push((k, o)); o }
class! { NSCursor: NSObject, 2;
    + "arrowCursor"(_c) -> Ref { cursor(1) } + "contextualMenuCursor"(_c) -> Ref { cursor(2) } + "pointingHandCursor"(_c) -> Ref { cursor(4) } + "crosshairCursor"(_c) -> Ref { cursor(8) } + "IBeamCursor"(_c) -> Ref { cursor(9) } + "IBeamCursorForVerticalLayout"(_c) -> Ref { cursor(10) } + "dragLinkCursor"(_c) -> Ref { cursor(11) } + "dragCopyCursor"(_c) -> Ref { cursor(12) } + "operationNotAllowedCursor"(_c) -> Ref { cursor(15) } + "openHandCursor"(_c) -> Ref { cursor(16) } + "closedHandCursor"(_c) -> Ref { cursor(17) } + "resizeRightCursor"(_c) -> Ref { cursor(26) } + "resizeLeftCursor"(_c) -> Ref { cursor(26) } + "resizeLeftRightCursor"(_c) -> Ref { cursor(26) } + "resizeUpCursor"(_c) -> Ref { cursor(27) } + "resizeDownCursor"(_c) -> Ref { cursor(27) } + "resizeUpDownCursor"(_c) -> Ref { cursor(27) } + "disappearingItemCursor"(_c) -> Ref { cursor(1) }
    + "currentCursor"(_c) -> Ref { if CURSOR == 0 { cursor(1) } else { CURSOR } } + "currentSystemCursor"(c) -> Ref { send!(c, "currentCursor") } + "hide"(_c) { HIDDEN += 1; way::cursor(0) } + "unhide"(_c) { HIDDEN = (HIDDEN - 1).max(0); if HIDDEN == 0 { way::cursor(if CURSOR == 0 { 1 } else { field(CURSOR, 1) as u32 }) } } + "setHiddenUntilMouseMoves:"(_c, _h: bool) {} + "pop"(_c) { way::cursor(1) }
    // Un puntatore disegnato dal programma: si tiene la freccia, o niente se il disegno è vuoto.
    - "initWithImage:hotSpot:"(o, i: Ref, _p: Point) -> Ref { let g = bits(i); let empty = quartz::image(g).is_some_and(|g| g.dots().iter().all(|p| p >> 24 == 0)); coll::write(o, 1, if empty { 0 } else { 1 }); o } - "set"(o) { objc_storeStrong(&raw mut CURSOR, o); if HIDDEN == 0 { way::cursor(field(o, 1) as u32) } } - "push"(o) { send!(o, "set" => ()) } - "pop"(_o) { way::cursor(1) } - "image"(_o) -> Ref { 0 } - "hotSpot"(_o) -> Point { Point { x: 0.0, y: 0.0 } } - "setOnMouseEntered:"(_o, _s: bool) {} - "mouseEntered:"(o, _e: Ref) { send!(o, "set" => ()) }
}
#[allow(dead_code)] pub unsafe fn info(d: Ref, k: &str) -> Ref { if d == 0 { 0 } else { at(d, k) } }
#[allow(unused_imports)] use {cf as _, list as _};
