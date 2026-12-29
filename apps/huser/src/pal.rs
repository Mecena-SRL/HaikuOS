//! Le tavolozze dei tempi dei 256 colori. Lo schermo li ha tutti, ma i programmi le tengono coi loro colori e le usano per le immagini.
use crate::dc::Gdi;
use crate::draw::swap;
use crate::*;

/// I colori fissi del sistema: dieci in testa e dieci in coda a ogni tavolozza (`COLORREF`).
const FIXED: [u32; 20] = [
    0, 0x80, 0x8000, 0x8080, 0x80_0000, 0x80_0080, 0x80_8000, 0xC0_C0C0, 0xC0_DCC0, 0xF0_CAA6, 0xF0_FBFF, 0xA4_A0A0, 0x80_8080, 0xFF, 0xFF00, 0xFFFF, 0xFF_0000, 0xFF_00FF, 0xFF_FF00, 0xFF_FFFF,
];
pub fn fixed() -> Gdi { Gdi::Palette(FIXED.to_vec()) }

fn with<R>(p: usize, f: impl FnOnce(&mut Vec<u32>) -> R) -> Option<R> {
    st(|s| match s.gdi.get_mut(p) { Some(Gdi::Palette(v)) => Some(f(v)), _ => None })
}
/// I colori (0xRRGGBB) a cui portano i numeri di un `BITMAPINFO` con `DIB_PAL_COLORS`; niente se i colori li ha lui.
pub fn of(h: usize, rgb: u32) -> Option<Vec<u32>> {
    let p = (rgb == 1).then(|| st(|s| s.dcs.get(h).map(|d| d.a.pal)))?.unwrap_or(0);
    Some(with(p, |v| v.iter().map(|c| swap(*c)).collect()).unwrap_or_default())
}
unsafe fn put(v: &mut [u32], i: u32, n: u32, e: *const u32) -> u32 {
    let to = v.iter_mut().skip(i as usize).take(n as usize);
    to.enumerate().map(|(k, c)| *c = e.add(k).read_unaligned()).count() as u32
}

w! {
    /// `LOGPALETTE`: versione, quanti, e i colori.
    fn CreatePalette(p: *const u16) -> usize {
        let e = p.add(2) as *const u32;
        let v = (0..*p.add(1) as usize).map(|i| e.add(i).read_unaligned()).collect();
        st(|s| s.gdi.add(Gdi::Palette(v)))
    }
    /// I fissi e un cubo di 6 per 6 per 6.
    fn CreateHalftonePalette(_h: usize) -> usize {
        let cube = (0..216).map(|i| i % 6 * 51 | i / 6 % 6 * 51 << 8 | i / 36 * 51 << 16);
        let v = FIXED[..10].iter().copied().chain(cube).chain((1..21).map(|i| i * 12 * 0x01_0101)).chain(FIXED[10..].iter().copied()).collect();
        st(|s| s.gdi.add(Gdi::Palette(v)))
    }
    fn GetPaletteEntries(p: usize, i: u32, n: u32, o: *mut u32) -> u32 {
        with(p, |v| {
            if o.is_null() { return v.len() as u32; }
            v.iter().skip(i as usize).take(n as usize).enumerate().map(|(k, c)| o.add(k).write_unaligned(*c)).count() as u32
        }).unwrap_or(0)
    }
    fn SetPaletteEntries(p: usize, i: u32, n: u32, e: *const u32) -> u32 { with(p, |v| put(v, i, n, e)).unwrap_or(0) }
    fn AnimatePalette(p: usize, i: u32, n: u32, e: *const u32) -> i32 { with(p, |v| put(v, i, n, e)).is_some() as i32 }
    fn ResizePalette(p: usize, n: u32) -> i32 { with(p, |v| v.resize(n.min(1024) as usize, 0)).is_some() as i32 }
    fn GetNearestPaletteIndex(p: usize, c: u32) -> u32 {
        let far = |a: u32| (0..3).map(|k| ((a >> (8 * k) & 255) as i32 - (c >> (8 * k) & 255) as i32).pow(2)).sum::<i32>();
        with(p, |v| (0..v.len()).min_by_key(|&i| far(v[i])).map_or(!0, |i| i as u32)).unwrap_or(!0)
    }
    fn SelectPalette(h: usize, p: usize, _back: i32) -> usize {
        if with(p, |_| ()).is_none() { return 0; }
        st(|s| s.dcs.get_mut(h).map_or(0, |d| core::mem::replace(&mut d.a.pal, p)))
    }
    // I colori ci sono già tutti: non se ne aggiunge nessuno.
    fn RealizePalette(_h: usize) -> u32 { 0 }
    fn UnrealizeObject(_p: usize) -> i32 { 1 }
    fn UpdateColors(_h: usize) -> i32 { 1 }
    fn GetNearestColor(_h: usize, c: u32) -> u32 { c & 0xFF_FFFF }
    fn GetSystemPaletteEntries(_h: usize, _i: u32, _n: u32, _o: usize) -> u32 { 0 }
    fn GetSystemPaletteUse(_h: usize) -> u32 { 1 }
    fn SetSystemPaletteUse(_h: usize, _u: u32) -> u32 { 1 }
}
