//! Il carattere per numero di disegno, e il suo file: per chi il testo lo mette in fila e lo colora da sé, come Qt.
use crate::font::Face;
use crate::text::face;
use crate::*;

/// Da qui in su una lettera è già il numero del suo disegno nel carattere scelto.
pub const GID: u32 = 1 << 23;

/// Le misure di un disegno: riquadro, da dove parte (y in su), avanzamento.
unsafe fn sizes(s: &mut State, f: &Face, c: u32) -> ([i32; 4], i32) {
    let g = s.fonts.glyph(f, c);
    let (m, w) = (&g.mask, g.mask.w.max(0) as usize);
    let ink = |x: usize, y: usize| m.a[y * w + x] != 0;
    let row = |y: &usize| (0..w).any(|x| ink(x, *y));
    let all = m.h.max(0) as usize;
    let Some((t, b)) = (0..all).find(row).zip((0..all).rev().find(row)).filter(|_| w > 0) else { return ([1, 1, 0, 0], g.adv) };
    let col = |x: &usize| (t..=b).any(|y| ink(*x, y));
    let (l, r) = ((0..w).find(col).unwrap_or(0), (0..w).rev().find(col).unwrap_or(0));
    ([(r - l + 1) as i32, (b - t + 1) as i32, m.ox + l as i32, -(m.oy + t as i32)], g.adv)
}

w! {
    /// Una tabella del file del carattere (0: tutto il file) da `at` in poi.
    fn GetFontData(h: usize, tag: u32, at: u32, to: *mut u8, n: u32) -> u32 {
        let Some(b) = st(|s| face(s, h).and_then(|(f, _)| s.fonts.bytes(&f, tag))) else { return !0 };
        let b = b.get(at as usize..).unwrap_or_default();
        if to.is_null() || n == 0 { return b.len() as u32; }
        let n = b.len().min(n as usize);
        core::ptr::copy_nonoverlapping(b.as_ptr(), to, n);
        n as u32
    }
    /// `how` 1: chi manca è 0xFFFF, se no 0 (il quadratino).
    fn GetGlyphIndicesW(h: usize, t: *const u16, n: i32, to: *mut u16, how: u32) -> u32 {
        st(|s| {
            let Some((f, _)) = face(s, h) else { return !0 };
            for (i, &c) in core::slice::from_raw_parts(t, n.max(0) as usize).iter().enumerate() {
                let g = s.fonts.index(&f, c as u32);
                *to.add(i) = if g == 0 && how & 1 != 0 { 0xFFFF } else { g };
            }
            n as u32
        })
    }
    fn GetCharABCWidthsI(h: usize, from: u32, n: u32, g: *const u16, to: *mut [i32; 3]) -> i32 {
        let id = |i: u32| if g.is_null() { from + i } else { *g.add(i as usize) as u32 };
        st(|s| face(s, h).map_or(0, |(f, _)| {
            for i in 0..n {
                let ([w, _, x, _], adv) = sizes(s, &f, GID | id(i) & 0xFFFF);
                *to.add(i as usize) = [x, w, adv - x - w];
            }
            1
        }))
    }
    fn GetCharWidthI(h: usize, from: u32, n: u32, g: *const u16, to: *mut i32) -> i32 {
        let id = |i: u32| if g.is_null() { from + i } else { *g.add(i as usize) as u32 };
        st(|s| face(s, h).map_or(0, |(f, _)| { (0..n).for_each(|i| *to.add(i as usize) = s.fonts.adv(&f, GID | id(i) & 0xFFFF)); 1 }))
    }
    fn GetTextExtentPointI(h: usize, g: *const u16, n: i32, to: *mut (i32, i32)) -> i32 {
        st(|s| face(s, h).map_or(0, |(f, e)| {
            *to = (core::slice::from_raw_parts(g, n.max(0) as usize).iter().map(|&g| s.fonts.adv(&f, GID | g as u32) + e).sum(), f.asc + f.desc);
            1
        }))
    }
    /// Le misure di una lettera (`how` 0), i suoi punti in grigio (4, 5, 6: fino a 4, 16 o 64) o neri (1), o le sue curve (2).
    fn GetGlyphOutlineW(h: usize, c: u32, how: u32, m: *mut u8, n: u32, to: *mut u8, _turn: usize) -> u32 {
        let c = if how & 0x80 != 0 { GID | c & 0xFFFF } else { c };
        st(|s| {
            let Some((f, _)) = face(s, h) else { return !0 };
            let ([w, t, x, y], adv) = sizes(s, &f, c);
            [w, t, x, y].iter().enumerate().for_each(|(i, v)| (m.add(4 * i) as *mut i32).write_unaligned(*v));
            (m.add(16) as *mut i32).write_unaligned(adv & 0xFFFF);
            let out: Vec<u8> = match how & 0xF {
                0 => return 0,
                2 | 3 => s.fonts.curves(&f, c),
                k => {
                    let g = &s.fonts.glyph(&f, c).mask;
                    if g.w <= 0 { return 0; }
                    let top = match k { 4 => 4, 5 => 16, 6 => 64, _ => 1 };
                    let step = if k == 1 { (w as usize).div_ceil(32) * 4 } else { (w as usize).next_multiple_of(4) };
                    let mut v = alloc::vec![0u8; step * t as usize];
                    for j in 0..t {
                        for i in 0..w {
                            let a = g.a[((-y - g.oy + j) * g.w + x - g.ox + i) as usize] as u32;
                            let (i, r) = (i as usize, &mut v[j as usize * step..]);
                            if k == 1 { r[i / 8] |= ((a > 127) as u8) << (7 - i % 8) } else { r[i] = ((a * top + 127) / 255) as u8 }
                        }
                    }
                    v
                }
            };
            if to.is_null() || n == 0 { return out.len() as u32; }
            if (n as usize) < out.len() { return !0; }
            core::ptr::copy_nonoverlapping(out.as_ptr(), to, out.len());
            out.len() as u32
        })
    }
    /// I caratteri che un programma porta con sé: per ora si usano i nostri.
    fn AddFontMemResourceEx(_p: usize, _n: u32, _r: usize, k: *mut u32) -> usize { if !k.is_null() { *k = 0 } 0 }
    fn RemoveFontMemResourceEx(_h: usize) -> i32 { 0 }
}
