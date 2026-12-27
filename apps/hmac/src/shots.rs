//! Le immagini in un file: ImageIO, e quello che serve a `NSImage`. I formati li leggono e scrivono i lettori di HaikuOS (`prisma`).
use crate::cf::{self, made, names, string, Body::*};
use crate::coll::{empty_map, listing};
use crate::found::{auto, words};
use crate::objc::*;
use crate::quartz::{image, inside, picture, thing, Bytes, CGDataProvider, Sink};
use crate::*;
use alloc::vec::Vec;
use prisma::image::Format;

/// Larghezza, altezza e punti (ARGB, già moltiplicati).
pub fn read(b: &[u8]) -> Option<(usize, usize, Vec<u32>)> {
    // Un'icona del Mac: pezzi con nome e misura; i moderni sono PNG, e si prende il più grande.
    if b.starts_with(b"icns") {
        let (mut i, mut best): (usize, &[u8]) = (8, &[]);
        while let Some(n) = b.get(i + 4..i + 8).map(|n| u32::from_be_bytes([n[0], n[1], n[2], n[3]]) as usize).filter(|n| *n > 8) { let d = b.get(i + 8..i + n)?; if d.starts_with(b"\x89PNG") && d.len() > best.len() { best = d; } i += n; if i + 8 > b.len() { break; } }
        return if best.is_empty() { None } else { read(best) };
    }
    let p = prisma::image::decode(b).ok()?;
    let v = p.px.iter().map(|&c| { let a = c >> 24; let m = |s: u32| ((c >> s & 255) * a + 127) / 255; a << 24 | m(16) << 16 | m(8) << 8 | m(0) }).collect();
    Some((p.w as usize, p.h as usize, v))
}
unsafe fn encode(g: Ref, f: Format, q: u8) -> Vec<u8> {
    let Some(i) = image(g) else { return Vec::new() };
    let px = i.dots().iter().map(|&c| { let a = c >> 24; let m = |s: u32| if a == 0 { 0 } else { ((c >> s & 255) * 255 / a).min(255) }; a << 24 | m(16) << 16 | m(8) << 8 | m(0) }).collect();
    prisma::image::encode(&prisma::Image { w: i.w as u32, h: i.h as u32, px }, f, q).unwrap_or_default()
}
pub unsafe fn png(g: Ref) -> Vec<u8> { encode(g, Format::Png, 100) }

names! {
    kCGImagePropertyPixelWidth "PixelWidth"; kCGImagePropertyPixelHeight "PixelHeight"; kCGImagePropertyDPIWidth "DPIWidth"; kCGImagePropertyDPIHeight "DPIHeight"; kCGImagePropertyOrientation "Orientation"; kCGImagePropertyDepth "Depth"; kCGImagePropertyHasAlpha "HasAlpha"; kCGImagePropertyColorModel "ColorModel"; kCGImageDestinationLossyCompressionQuality "kCGImageDestinationLossyCompressionQuality";
    kUTTypePNG "public.png"; kUTTypeJPEG "public.jpeg"; kUTTypeGIF "com.compuserve.gif"; kUTTypeBMP "com.microsoft.bmp"; kUTTypeTIFF "public.tiff"; kUTTypeAppleICNS "com.apple.icns"; kUTTypeICO "com.microsoft.ico"; kUTTypeImage "public.image";
}
/// Un'immagine letta da un file, o quella da scrivere: dove, che formato, l'immagine, la qualità.
pub struct Source { bytes: Vec<u8>, got: Ref }
pub struct Dest { to: Sink, kind: Format, image: Ref, q: u8 }
impl Drop for Source { fn drop(&mut self) { unsafe { objc_release(self.got) } } }
impl Drop for Dest { fn drop(&mut self) { unsafe { objc_release(self.image) } } }
class! { CGImageSource: NSObject, 1 dies quartz::gone::<Source>; }
class! { CGImageDestination: NSObject, 1 dies quartz::gone::<Dest>; }
unsafe fn source(b: Vec<u8>) -> Ref { thing(&CGImageSource, Source { bytes: b, got: 0 }) }
unsafe fn first(s: Ref) -> Ref { let Some(s) = inside::<Source>(s, &CGImageSource) else { return 0 }; if s.got == 0 { if let Some((w, h, v)) = read(&s.bytes) { s.got = picture(w, h, v); } } s.got }
unsafe fn dest(to: Sink, kind: Ref) -> Ref { let k = match &*string(kind) { "public.jpeg" => Format::Jpeg, "com.compuserve.gif" => Format::Gif, "com.microsoft.bmp" => Format::Bmp, "public.png" => Format::Png, _ => return 0 }; thing(&CGImageDestination, Dest { to, kind: k, image: 0, q: 90 }) }
/// Il tipo, dai primi byte.
fn named(b: &[u8]) -> &'static str { match b { [0x89, b'P', ..] => "public.png", [0xFF, 0xD8, ..] => "public.jpeg", [b'G', b'I', b'F', ..] => "com.compuserve.gif", [b'B', b'M', ..] => "com.microsoft.bmp", [b'i', b'c', b'n', b's', ..] => "com.apple.icns", [b'R', b'I', b'F', b'F', ..] => "org.webmproject.webp", _ => "public.data" } }
c! {
    fn CGImageSourceCreateWithData(d: Ref, _o: Ref) -> Ref { source(cf::data(d).clone()) } fn CGImageSourceCreateWithURL(u: Ref, _o: Ref) -> Ref { folder::slurp(&alloc::string::String::from_utf8_lossy(&cf::path(u))).map_or(0, |b| source(b)) } fn CGImageSourceCreateWithDataProvider(p: Ref, _o: Ref) -> Ref { inside::<Bytes>(p, &CGDataProvider).map_or(0, |b| source(b.all().to_vec())) } fn CGImageSourceCreateIncremental(_o: Ref) -> Ref { source(Vec::new()) } fn CGImageSourceUpdateData(s: Ref, d: Ref, _end: bool) { if let Some(s) = inside::<Source>(s, &CGImageSource) { s.bytes = cf::data(d).clone(); } }
    fn CGImageSourceGetCount(s: Ref) -> usize { (first(s) != 0) as usize } fn CGImageSourceGetStatus(s: Ref) -> i32 { if first(s) != 0 { 0 } else { -1 } } fn CGImageSourceGetPrimaryImageIndex(_s: Ref) -> usize { 0 } fn CGImageSourceGetType(s: Ref) -> Ref { inside::<Source>(s, &CGImageSource).map_or(0, |s| words(named(&s.bytes))) } fn CGImageSourceCreateImageAtIndex(s: Ref, i: usize, _o: Ref) -> Ref { if i == 0 { objc_retain(first(s)) } else { 0 } }
    fn CGImageSourceCreateThumbnailAtIndex(s: Ref, i: usize, o: Ref) -> Ref { CGImageSourceCreateImageAtIndex(s, i, o) }
    fn CGImageSourceCopyPropertiesAtIndex(s: Ref, _i: usize, _o: Ref) -> Ref { let Some(g) = image(first(s)) else { return 0 }; let d = empty_map(); for (k, v) in [(kCGImagePropertyPixelWidth, g.w as i64), (kCGImagePropertyPixelHeight, g.h as i64), (kCGImagePropertyDPIWidth, 72), (kCGImagePropertyDPIHeight, 72), (kCGImagePropertyOrientation, 1), (kCGImagePropertyDepth, 8)] { text::set(d, k, auto(made(Int(v, 4)))); } d } fn CGImageSourceCopyProperties(_s: Ref, _o: Ref) -> Ref { empty_map() }
    fn CGImageSourceCopyTypeIdentifiers() -> Ref { objc_retain(listing(["public.png", "public.jpeg", "com.compuserve.gif", "com.microsoft.bmp", "com.apple.icns", "org.webmproject.webp"].map(|t| words(t)))) } fn CGImageDestinationCopyTypeIdentifiers() -> Ref { objc_retain(listing(["public.png", "public.jpeg", "com.compuserve.gif", "com.microsoft.bmp"].map(|t| words(t)))) }
    fn CGImageDestinationCreateWithData(d: Ref, k: Ref, _n: usize, _o: Ref) -> Ref { dest(Sink::Data(objc_retain(d)), k) }
    fn CGImageDestinationCreateWithDataConsumer(c: Ref, k: Ref, _n: usize, _o: Ref) -> Ref { let Some(s) = inside::<Sink>(c, &quartz::CGDataConsumer) else { return 0 }; let to = match *s { Sink::Data(d) => Sink::Data(objc_retain(d)), Sink::Calls(i, f, _) => Sink::Calls(i, f, 0) }; dest(to, k) }
    fn CGImageDestinationCreateWithURL(u: Ref, k: Ref, _n: usize, _o: Ref) -> Ref { extern "C" fn put(p: usize, b: *const u8, n: usize) -> usize { unsafe { let _ = folder::write(&alloc::string::String::from_utf8_lossy(&cf::path(p)), core::slice::from_raw_parts(b, n), core::ptr::null_mut()); n } } dest(Sink::Calls(objc_retain(u), put as *const () as usize, objc_release as *const () as usize), k) }
    fn CGImageDestinationAddImage(d: Ref, g: Ref, o: Ref) { if let Some(d) = inside::<Dest>(d, &CGImageDestination) { objc_storeStrong(&mut d.image, g); let q = text::get(o, kCGImageDestinationLossyCompressionQuality); if q != 0 { d.q = (found::real(q) * 100.0) as u8; } } } fn CGImageDestinationSetProperties(_d: Ref, _p: Ref) {}
    fn CGImageDestinationFinalize(d: Ref) -> bool { let Some(d) = inside::<Dest>(d, &CGImageDestination) else { return false }; let b = encode(d.image, d.kind, d.q); d.to.put(&b); !b.is_empty() }
}
