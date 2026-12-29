//! Quello che il programma porta nelle sue risorse: icone, puntatori, immagini, testi, tasti rapidi.
use crate::dc::{Bitmap, Gdi};
use crate::draw::*;
use crate::*;
use alloc::vec;

#[path = "../../../office/src/inflate.rs"]
mod inflate;

#[link(name = "kernel32")]
extern "system" {
    fn FindResourceW(m: usize, n: usize, t: usize) -> usize;
    fn LoadResource(m: usize, r: usize) -> *const u8;
    fn SizeofResource(m: usize, r: usize) -> u32;
}

/// Una risorsa: i suoi byte, che restano nel programma.
pub unsafe fn find(m: usize, n: usize, t: usize) -> Option<&'static [u8]> {
    let r = FindResourceW(m, n, t);
    (r != 0).then(|| core::slice::from_raw_parts(LoadResource(m, r), SizeofResource(m, r) as usize))
}
pub fn u16_at(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as u32)
}
pub fn u32_at(b: &[u8], o: usize) -> u32 {
    u16_at(b, o) | u16_at(b, o + 2) << 16
}
/// Un nome stretto come largo; un numero resta un numero.
pub unsafe fn wname(n: *const u8) -> (usize, Vec<u16>) {
    if is_num(n as usize) {
        return (n as usize, Vec::new());
    }
    let v: Vec<u16> = wide(bytes(n)).into_iter().chain([0]).collect();
    (v.as_ptr() as usize, v)
}

/// Un'icona o un puntatore: punti già moltiplicati per la loro trasparenza.
pub struct Icon {
    b: Bitmap,
    hot: (i32, i32),
    cursor: bool,
}
/// Icone e puntatori già pronti del sistema: il numero di Windows con davanti questi.
pub const STOCK: usize = 0x8001_0000;
const ARROWS: usize = 0x8000_0000;

/// Un'icona da `w` per `h` punti 0xAARRGGBB.
pub fn made(w: i32, h: i32, px: &[u32]) -> usize {
    keep(pixels(w, h, px, (w / 2, h / 2), false))
}
fn pixels(w: i32, h: i32, px: &[u32], hot: (i32, i32), cursor: bool) -> Option<Icon> {
    let b = Bitmap::new(w, h, 32, false, true)?;
    let to = b.bits as *mut u32;
    for (i, p) in px.iter().take((w * h) as usize).enumerate() {
        let a = p >> 24;
        let m = |s: u32| (p >> s & 255) * a / 255 << s;
        // SAFETY: `w * h` punti da 4 byte, appena presi.
        unsafe { to.add(i).write(a << 24 | m(16) | m(8) | m(0)) };
    }
    Some(Icon { b, hot, cursor })
}
/// Un'immagine di icona: PNG, o `BITMAPINFO` alto il doppio con la maschera in fondo.
fn icon(d: &[u8], cursor: bool) -> Option<Icon> {
    let (hot, d) = if cursor { ((u16_at(d, 0) as i32, u16_at(d, 2) as i32), d.get(4..)?) } else { ((0, 0), d) };
    if d.starts_with(b"\x89PNG") {
        let (w, h, px) = plus::read(d)?;
        return pixels(w, h, &px, if cursor { hot } else { (w / 2, h / 2) }, cursor);
    }
    let (w, h, bpp) = (u32_at(d, 4) as usize, u32_at(d, 8) as usize / 2, u16_at(d, 14) as usize);
    if w == 0 || h == 0 || w > 1024 || h > 1024 || u32_at(d, 0) != 40 || !matches!(bpp, 1 | 4 | 8 | 24 | 32) {
        return None;
    }
    let n = if bpp > 8 { 0 } else { match u32_at(d, 32) as usize { 0 => 1 << bpp, n => n.min(1 << bpp) } };
    let (step, mstep, at) = ((w * bpp).div_ceil(32) * 4, w.div_ceil(32) * 4, 40 + 4 * n);
    let mask = at + step * h;
    // A 32 bit la trasparenza è nei punti; se è zero ovunque, vale la maschera.
    let alpha = bpp == 32 && (0..w * h).any(|i| d.get(at + 4 * i + 3).is_some_and(|a| *a != 0));
    let mut px = Vec::with_capacity(w * h);
    for y in (0..h).rev() {
        for x in 0..w {
            let o = at + y * step;
            let c = match bpp {
                32 => u32_at(d, o + 4 * x),
                24 => u32_at(d, o + 3 * x),
                _ => u32_at(d, 40 + 4 * (*d.get(o + x * bpp / 8)? as usize >> (8 - bpp - x * bpp % 8) & ((1 << bpp) - 1))),
            };
            let hole = d.get(mask + y * mstep + x / 8).is_some_and(|b| b >> (7 - x % 8) & 1 != 0);
            px.push(if alpha { c } else { c & 0xFF_FFFF | if hole { 0 } else { 0xFF00_0000 } });
        }
    }
    pixels(w as i32, h as i32, &px, if cursor { hot } else { (w as i32 / 2, h as i32 / 2) }, cursor)
}
/// Fra le immagini di un gruppo (`voce` byte l'una), quella più adatta a `want` punti: il suo posto.
fn best(d: &[u8], voce: usize, want: i32, cursor: bool) -> Option<usize> {
    let n = u16_at(d, 4) as usize;
    (0..n).filter(|i| 6 + (i + 1) * voce <= d.len()).max_by_key(|i| {
        let o = 6 + i * voce;
        let w = if cursor && voce == 14 { u16_at(d, o) as i32 } else { match d[o] { 0 => 256, w => w as i32 } };
        // Meglio la più vicina, mai più piccola se si può; poi più colori.
        (if w >= want { 1000 - w } else { w - 1000 }, if cursor { 0 } else { u16_at(d, o + 6) })
    }).map(|i| 6 + i * voce)
}
/// L'icona `h` proprio di quella misura: ogni punto è la media di quelli che copre.
fn fit(h: usize, w: i32, t: i32) -> usize {
    let new = st(|s| {
        let i = s.icons.get(h)?;
        let (bw, bh) = (i.b.w, i.b.h);
        let (w, t) = (if w > 0 { w } else { bw }, if t > 0 { t } else { bh });
        if (w, t) == (bw, bh) { return None; }
        let b = Bitmap::new(w, t, 32, false, true)?;
        for y in 0..t {
            for x in 0..w {
                let (x0, y0) = (x * bw / w, y * bh / t);
                let (x1, y1) = (((x + 1) * bw / w).max(x0 + 1), ((y + 1) * bh / t).max(y0 + 1));
                let (mut sum, n) = ([0u32; 4], ((x1 - x0) * (y1 - y0)) as u32);
                // SAFETY: i due disegni hanno 4 byte a punto, e si sta dentro.
                unsafe {
                    for k in (y0..y1).flat_map(|v| (x0..x1).map(move |u| v * bw + u)) {
                        let c = (i.b.bits as *const u32).add(k as usize).read();
                        for (j, s) in sum.iter_mut().enumerate() { *s += c >> (8 * j) & 255; }
                    }
                    (b.bits as *mut u32).add((y * w + x) as usize).write(sum.iter().enumerate().fold(0, |c, (j, s)| c | s / n << (8 * j)));
                }
            }
        }
        Some(Icon { b, hot: (i.hot.0 * w / bw, i.hot.1 * t / bh), cursor: i.cursor })
    });
    let Some(new) = new else { return h };
    st(|s| s.icons.remove(h));
    keep(Some(new))
}
fn keep(i: Option<Icon>) -> usize {
    i.map_or(0, |i| st(|s| s.icons.add(i)))
}
unsafe fn load(inst: usize, n: usize, want: i32, cursor: bool) -> usize {
    if inst == 0 {
        return if !is_num(n) { 0 } else if cursor { ARROWS | n } else { STOCK | n };
    }
    let group = find(inst, n, if cursor { 12 } else { 14 });
    let one = group.and_then(|g| Some((g, best(g, 14, want, cursor)?))).and_then(|(g, o)| find(inst, u16_at(g, o + 12) as usize, if cursor { 1 } else { 3 }));
    let h = keep(one.and_then(|d| icon(d, cursor)));
    if h == 0 { SetLastError(1814); }
    h
}
unsafe fn file(p: *const u16) -> Vec<u8> {
    let h = CreateFileW(p, 0x8000_0000, 7, 0, 3, 0, 0);
    let (mut b, mut d, mut k) = (Vec::new(), [0; 4096], 0);
    while h != !0 && ReadFile(h, d.as_mut_ptr(), 4096, &mut k, 0) != 0 && k > 0 && b.len() < 1 << 26 {
        b.extend_from_slice(&d[..k as usize]);
    }
    if h != !0 { CloseHandle(h); }
    b
}
/// Un'immagine `BITMAPINFO` coi punti subito dopo (o a `at`), nei colori dello schermo.
unsafe fn picture(d: &[u8], at: Option<usize>, section: bool) -> usize {
    if d.len() < 16 { return 0; }
    let Some((w, h, bpp, after, _)) = dc::info(d.as_ptr(), None) else { return 0 };
    let bits = at.unwrap_or(after);
    let need = ((w.max(0) as usize * bpp as usize).div_ceil(32) * 4).saturating_mul(h.unsigned_abs() as usize);
    if d.len() < bits.saturating_add(need) { return 0; }
    if section {
        let mut to = core::ptr::null_mut();
        let b = dc::CreateDIBSection(0, d.as_ptr(), 0, &mut to, 0, 0);
        if b != 0 { core::ptr::copy_nonoverlapping(d[bits..].as_ptr(), to, need); }
        return b;
    }
    let b = if bpp == 1 { dc::CreateBitmap(w, h.abs(), 1, 1, core::ptr::null()) } else { dc::CreateCompatibleBitmap(0, w, h.abs()) };
    dc::SetDIBits(0, b, 0, h.unsigned_abs(), d[bits..].as_ptr(), d.as_ptr(), 0);
    b
}

/// Le icone dei file (`files.rs`): un foglio, una cartella, un archivio, un disco. Un programma è quella di Windows.
pub const KINDS: [usize; 5] = [STOCK | 0x7E00, STOCK | 0x7E01, STOCK | 32512, STOCK | 0x7E02, STOCK | 0x7E03];
/// Le figure del sistema: avvisi, domande, errori, un programma qualunque.
unsafe fn stock_icon(h: usize, r: Rect, n: usize, mask: bool) {
    let (c, t) = match n {
        32513 => (0xC7_362F, "×"),
        32514 => (0x2B_59E8, "?"),
        32515 => (0xC9_7A00, "!"),
        32516 => (0x2B_59E8, "i"),
        _ => (0x5C_6673, ""),
    };
    // La maschera è la stessa figura, tutta nera.
    let ink = |c: u32| Ink::Solid(if mask { 0 } else { c });
    let k = r.w() as f32 / 16.0;
    st(|s| s.draw(h, |j, d| {
        let o = d.r(r.l, r.t, r.r, r.b).at(j.org.0, j.org.1);
        let [x0, y0, x1, y1] = [o.l, o.t, o.r, o.b].map(|v| v as f32);
        let p = j.pen();
        let part = |a: f32, b: f32, c: f32, d: f32, g: f32, v: u32| p.path(&round(x0 + a * k, y0 + b * k, x0 + c * k, y0 + d * k, g * k, g * k), &ink(v));
        if n >= 0x7E00 && n < 0x7E04 {
            match n & 3 {
                1 => { part(1.0, 2.5, 8.0, 8.0, 1.5, 0xD9_9A2B); part(1.0, 4.5, 15.0, 13.5, 1.5, 0xF2_BC4B); }
                3 => { part(1.0, 4.0, 15.0, 12.0, 2.0, 0x5C_6673); part(2.0, 5.0, 14.0, 8.5, 1.0, 0xC9_CBCF); part(11.0, 9.5, 13.0, 11.0, 0.5, 0x3F_B27F); }
                _ => {
                    part(2.5, 1.0, 13.5, 15.0, 1.5, 0x9F_A4AB);
                    part(3.5, 2.0, 12.5, 14.0, 1.0, 0xFF_FFFF);
                    if n & 3 == 2 { part(7.0, 2.0, 9.0, 9.0, 0.5, 0x5C_6673); part(6.0, 9.0, 10.0, 12.0, 0.5, 0x5C_6673); } else { (0..3).for_each(|i| part(5.0, 5.0 + 2.5 * i as f32, 11.0, 6.0 + 2.5 * i as f32, 0.0, 0xC9_CBCF)); }
                }
            }
        } else if t.is_empty() {
            p.path(&round(x0 + k, y0 + 2.0 * k, x1 - k, y1 - 2.0 * k, 2.0 * k, 2.0 * k), &ink(c));
            p.path(&round(x0 + 2.0 * k, y0 + 5.0 * k, x1 - 2.0 * k, y1 - 3.0 * k, k, k), &ink(0xFF_FFFF));
        } else {
            p.path(&ellipse(x0, y0, x1, y1), &ink(c));
        }
        r
    }));
    if !t.is_empty() && !mask {
        let name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        let f = text::CreateFontW(-(r.h() * 11 / 16), 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, name.as_ptr());
        let (old, fg, bk) = (dc::SelectObject(h, f), dc::SetTextColor(h, 0xFF_FFFF), dc::SetBkMode(h, 1));
        let u: Vec<u16> = t.encode_utf16().collect();
        text::draw(h, &u, &mut { r }, 0x25, 8);
        dc::SelectObject(h, old);
        dc::SetTextColor(h, fg);
        dc::SetBkMode(h, bk);
        dc::DeleteObject(f);
    }
}
/// `BITMAP` di un'icona come immagine di colori, e maschera bianca e nera.
unsafe fn split(i: &Icon) -> (Bitmap, Bitmap) {
    let (w, h) = (i.b.w, i.b.h);
    let (Some(c), Some(m)) = (Bitmap::new(w, h, 32, false, false), Bitmap::new(w, h, 1, false, false)) else { ExitProcess(3) };
    let ms = (w as usize).div_ceil(32) * 4;
    for k in 0..(w * h) as usize {
        let p = *(i.b.bits as *const u32).add(k);
        *(c.bits as *mut u32).add(k) = p;
        if p >> 24 < 128 { *m.bits.add(k / w as usize * ms + k % w as usize / 8) |= 0x80 >> (k % w as usize % 8); }
    }
    (c, m)
}

w! {
    fn LoadIconW(inst: usize, n: usize) -> usize { load(inst, n, 32, false) }
    fn LoadIconA(inst: usize, n: *const u8) -> usize { let k = wname(n); load(inst, k.0, 32, false) }
    fn LoadCursorW(inst: usize, n: usize) -> usize { load(inst, n, 32, true) }
    fn LoadCursorA(inst: usize, n: *const u8) -> usize { let k = wname(n); load(inst, k.0, 32, true) }
    fn LoadCursorFromFileW(_n: *const u16) -> usize { ARROWS | 32512 }
    fn LoadBitmapW(inst: usize, n: usize) -> usize {
        if (inst, n) == (0, 32759) {
            // `OBM_CHECKBOXES`: caselle, tondi e caselle a tre stati, da 13 punti; vuoti, segnati, premuti, segnati e premuti.
            let (d, b) = (dc::CreateCompatibleDC(0), dc::CreateCompatibleBitmap(0, 52, 39));
            let old = dc::SelectObject(d, b);
            dc::PatBlt(d, 0, 0, 52, 39, 0xFF_0062);
            for i in 0..12 {
                let r = Rect::size(13, 13).at(i % 4 * 13, i / 4 * 13);
                look::DrawFrameControl(d, &r, 4, [0, 4, 8][i as usize / 4] | [0, 0x400, 0x200, 0x600][i as usize % 4]);
            }
            dc::SelectObject(d, old);
            dc::DeleteDC(d);
            return b;
        }
        find(inst, n, 2).filter(|_| inst != 0).map_or(0, |d| picture(d, None, false))
    }
    fn LoadBitmapA(inst: usize, n: *const u8) -> usize { let k = wname(n); LoadBitmapW(inst, k.0) }
    fn LoadIconMetric(inst: usize, n: usize, big: i32, o: *mut usize) -> u32 { let s = if big == 0 { 16 } else { 32 }; LoadIconWithScaleDown(inst, n, s, s, o) }
    fn LoadIconWithScaleDown(inst: usize, n: usize, w: i32, h: i32, o: *mut usize) -> u32 { *o = LoadImageW(inst, n, 1, w, h, 0); if *o == 0 { 0x8007_0715 } else { 0 } }
    fn LoadImageW(inst: usize, n: usize, kind: u32, w: i32, h: i32, f: u32) -> usize {
        if kind == 0 && (w | h) != 0 {
            // Un'immagine chiesta grande tanto.
            let b = LoadImageW(inst, n, 0, 0, 0, f);
            let same = st(|s| s.bitmap(b).is_none_or(|b| (w == 0 || w == b.w) && (h == 0 || h == b.h)));
            return if same { b } else { CopyImage(b, 0, w, h, 8) };
        }
        let want = if w != 0 { w } else if h != 0 { h } else { 32 };
        if f & 0x10 != 0 {
            let d = file(n as *const u16);
            return match kind {
                0 => if d.starts_with(b"BM") { picture(&d[14.min(d.len())..], Some((u32_at(&d, 10) as usize).saturating_sub(14)), f & 0x2000 != 0) } else { 0 },
                _ => keep(best(&d, 16, want, kind == 2).and_then(|o| {
                    let at = u32_at(&d, o + 12) as usize;
                    let b = d.get(at..at.checked_add(u32_at(&d, o + 8) as usize)?)?;
                    // In un file `.cur` il punto che tocca sta nell'elenco, non nell'immagine.
                    if kind == 2 { icon(&[&d[o + 4..o + 8], b].concat(), true) } else { icon(b, false) }
                })),
            };
        }
        match kind {
            0 => find(inst, n, 2).filter(|_| inst != 0).map_or(0, |d| picture(d, None, f & 0x2000 != 0)),
            _ => { let i = load(inst, n, want, kind == 2); if kind == 1 && (w | h) != 0 { fit(i, w, h) } else { i } }
        }
    }
    fn LoadImageA(inst: usize, n: *const u8, kind: u32, w: i32, h: i32, f: u32) -> usize { let k = wname(n); LoadImageW(inst, k.0, kind, w, h, f) }
    fn CreateIconFromResourceEx(d: *const u8, n: u32, is_icon: i32, _v: u32, _w: i32, _h: i32, _f: u32) -> usize { keep(icon(core::slice::from_raw_parts(d, n as usize), is_icon == 0)) }
    fn CreateIconFromResource(d: *const u8, n: u32, is_icon: i32, v: u32) -> usize { CreateIconFromResourceEx(d, n, is_icon, v, 0, 0, 0) }
    fn LookupIconIdFromDirectoryEx(d: *const u8, is_icon: i32, w: i32, _h: i32, _f: u32) -> i32 {
        let g = core::slice::from_raw_parts(d, 6 + 14 * *(d.add(4) as *const u16) as usize);
        best(g, 14, if w == 0 { 32 } else { w }, is_icon == 0).map_or(0, |o| u16_at(g, o + 12) as i32)
    }
    fn LookupIconIdFromDirectory(d: *const u8, is_icon: i32) -> i32 { LookupIconIdFromDirectoryEx(d, is_icon, 32, 32, 0) }
    fn CreateIconIndirect(p: *const C5<i32, i32, i32, usize, usize>) -> usize {
        // `ICONINFO`: icona, punto che tocca, maschera, colori.
        let C5(is_icon, x, y, m, c) = *p;
        let made = st(|s| {
            let mask = s.bitmap(m)?.surf();
            let color = s.bitmap(c).map(|b| b.surf());
            let (w, h) = (mask.w, if color.is_some() { mask.h } else { mask.h / 2 });
            let at = |f: &Surf, x, y| if x < f.w && y < f.h { f.raw(x, y) } else { 0 };
            let alpha = color.is_some_and(|f| f.bpp == 32 && (0..h * w).any(|i| at(&f, i % w, i / w) >> 24 != 0));
            let px: Vec<u32> = (0..h * w).map(|i| {
                let (x, y) = (i % w, i / w);
                let c = match &color { Some(f) => at(f, x, y), None => at(&mask, x, y + h) };
                if alpha { c } else { c & 0xFF_FFFF | if at(&mask, x, y) & 1 != 0 { 0 } else { 0xFF00_0000 } }
            }).collect();
            pixels(w, h, &px, (x, y), is_icon == 0)
        });
        keep(made)
    }
    fn CreateIcon(_i: usize, w: i32, h: i32, planes: u8, bpp: u8, and: *const u8, xor: *const u8) -> usize {
        let (m, c) = (dc::CreateBitmap(w, h, 1, 1, and), dc::CreateBitmap(w, h, 1, planes as u32 * bpp as u32, xor));
        let r = CreateIconIndirect(&C5(1, w / 2, h / 2, m, c));
        dc::DeleteObject(m);
        dc::DeleteObject(c);
        r
    }
    fn CreateCursor(_i: usize, _x: i32, _y: i32, _w: i32, _h: i32, _and: *const u8, _xor: *const u8) -> usize { ARROWS | 32512 }
    fn DestroyIcon(h: usize) -> i32 { st(|s| s.icons.remove(h)); 1 }
    fn DestroyCursor(h: usize) -> i32 { DestroyIcon(h) }
    fn CopyIcon(h: usize) -> usize {
        if h >= ARROWS { return h; }
        let c = st(|s| { let i = s.icons.get(h)?; let b = Bitmap::new(i.b.w, i.b.h, 32, false, true)?; core::ptr::copy_nonoverlapping(i.b.bits, b.bits, (b.w * b.h * 4) as usize); Some(Icon { b, hot: i.hot, cursor: i.cursor }) });
        keep(c)
    }
    fn CopyImage(h: usize, kind: u32, w: i32, t: i32, f: u32) -> usize {
        if kind != 0 { return fit(CopyIcon(h), w, t); }
        let Some((bw, bh)) = st(|s| s.bitmap(h).map(|b| (b.w, b.h))) else { return 0 };
        let (w, t) = (if w == 0 { bw } else { w }, if t == 0 { bh } else { t });
        let (a, b) = (dc::CreateCompatibleDC(0), dc::CreateCompatibleDC(0));
        let n = dc::CreateCompatibleBitmap(0, w, t);
        let (oa, ob) = (dc::SelectObject(a, h), dc::SelectObject(b, n));
        dc::StretchBlt(b, 0, 0, w, t, a, 0, 0, bw, bh, 0xCC_0020);
        dc::SelectObject(a, oa);
        dc::SelectObject(b, ob);
        dc::DeleteDC(a);
        dc::DeleteDC(b);
        if f & 8 != 0 { dc::DeleteObject(h); }
        n
    }
    fn GetIconInfo(h: usize, o: *mut C5<i32, i32, i32, usize, usize>) -> i32 {
        let made = st(|s| {
            let i = s.icons.get(h)?;
            let (is_icon, hot, (c, m)) = (!i.cursor as i32, i.hot, split(i));
            Some(C5(is_icon, hot.0, hot.1, s.gdi.add(Gdi::Bitmap(m)), s.gdi.add(Gdi::Bitmap(c))))
        });
        // Quelle del sistema non hanno punti: vuote, della misura solita.
        *o = made.unwrap_or_else(|| { let m = dc::CreateBitmap(32, 32, 1, 1, core::ptr::null()); C5(((h & !0xFFFF) == STOCK) as i32, 16, 16, m, dc::CreateCompatibleBitmap(0, 32, 32)) });
        1
    }
    fn DrawIconEx(h: usize, x: i32, y: i32, i: usize, w: i32, t: i32, _step: u32, brush: usize, f: u32) -> i32 {
        let size = st(|s| s.icons.get(i).map(|i| (i.b.w, i.b.h))).unwrap_or((32, 32));
        let std = f & 8 != 0;
        let (w, t) = (if w != 0 { w } else if std { 32 } else { size.0 }, if t != 0 { t } else if std { 32 } else { size.1 });
        let r = Rect::size(w, t).at(x, y);
        if brush != 0 { dc::FillRect(h, &r, brush); }
        // `DI_MASK` da solo: bianco dove si vede sotto, nero la figura.
        let mask = f & 3 == 1;
        if mask { dc::PatBlt(h, x, y, w, t, 0xFF_0062); }
        if i & !0xFFFF == STOCK {
            stock_icon(h, r, i & 0xFFFF, mask);
            return 1;
        }
        st(|s| {
            let Some(i) = s.icons.get(i) else { return 0 };
            let (from, sr) = (i.b.surf(), i.b.surf().rect());
            let m = mask.then(|| split(i).1);
            s.draw(h, |j, d| {
                let q = d.r(r.l, r.t, r.r, r.b);
                if let Some(m) = &m { blit(&j.pen(), q.at(j.org.0, j.org.1), m.surf(), sr, false, Mix::Rop(0xCC, &Ink::Solid(0))); return q; }
                blit(&j.pen(), q.at(j.org.0, j.org.1), from, sr, true, Mix::Alpha(255, true));
                q
            })
        })
    }
    fn DrawIcon(h: usize, x: i32, y: i32, i: usize) -> i32 { DrawIconEx(h, x, y, i, 32, 32, 0, 0, 3) }

    // ---- Testi ----
    fn LoadStringW(inst: usize, id: u32, o: *mut u16, n: i32) -> i32 {
        // Blocchi di sedici: ogni testo ha davanti la sua lunghezza.
        let Some(b) = find(inst, (id as usize & 0xFFFF) / 16 + 1, 6) else { return 0 };
        let at = (0..id % 16).fold(0, |o, _| o + 2 + 2 * u16_at(b, o) as usize);
        let len = u16_at(b, at) as usize;
        let Some(t) = b.get(at + 2..at + 2 + 2 * len) else { return 0 };
        if n == 0 {
            *(o as *mut *const u8) = t.as_ptr();
            return len as i32;
        }
        let t: Vec<u16> = t.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        copy(&t, o, n as usize) as i32
    }
    fn LoadStringA(inst: usize, id: u32, o: *mut u8, n: i32) -> i32 {
        let mut p = core::ptr::null::<u16>();
        let k = LoadStringW(inst, id, &raw mut p as *mut u16, 0);
        copy(&narrow(core::slice::from_raw_parts(if k == 0 { [0u16].as_ptr() } else { p }, k as usize)), o, n.max(0) as usize) as i32
    }

    // ---- Tasti rapidi: `ACCEL` è tasti da premere insieme, tasto o carattere, comando ----
    fn LoadAcceleratorsW(inst: usize, n: usize) -> usize {
        let Some(d) = find(inst, n, 9) else { return 0 };
        let v = d.chunks_exact(8).map(|e| [e[0] as u16, u16_at(e, 2) as u16, u16_at(e, 4) as u16]).collect();
        st(|s| s.accels.add(v))
    }
    fn LoadAcceleratorsA(inst: usize, n: *const u8) -> usize { let k = wname(n); LoadAcceleratorsW(inst, k.0) }
    fn CreateAcceleratorTableW(p: *const [u16; 3], n: i32) -> usize { let v = core::slice::from_raw_parts(p, n.max(0) as usize).to_vec(); st(|s| s.accels.add(v)) }
    fn CreateAcceleratorTableA(p: *const [u16; 3], n: i32) -> usize { CreateAcceleratorTableW(p, n) }
    fn DestroyAcceleratorTable(h: usize) -> i32 { st(|s| s.accels.remove(h).is_some() as i32) }
    fn CopyAcceleratorTableW(h: usize, o: *mut [u16; 3], n: i32) -> i32 {
        st(|s| s.accels.get(h).map_or(0, |v| if o.is_null() { v.len() as i32 } else { v.iter().take(n.max(0) as usize).enumerate().map(|(i, a)| *o.add(i) = *a).count() as i32 }))
    }
    fn TranslateAcceleratorW(h: Hwnd, t: usize, m: *const msg::Msg) -> i32 {
        let (m, k) = (&*m, (*m).w as u16);
        let down = |v: i32| msg::GetKeyState(v) < 0;
        let mods = down(16) as u16 * 4 | down(17) as u16 * 8 | down(18) as u16 * 16;
        let hit = st(|s| s.accels.get(t)?.iter().find(|a| match m.msg {
            0x100 | 0x104 => a[0] & 1 != 0 && a[1] == k && a[0] & 0x1C == mods,
            0x102 | 0x106 => a[0] & 1 == 0 && a[1] == k && (a[0] & 16 != 0) == (m.msg == 0x106),
            _ => false,
        }).map(|a| a[2]));
        let Some(id) = hit else { return 0 };
        msg::send(h, 0x111, 1 << 16 | id as usize, 0);
        1
    }
    fn TranslateAcceleratorA(h: Hwnd, t: usize, m: *const msg::Msg) -> i32 { TranslateAcceleratorW(h, t, m) }
}

/// Il numero di Windows del puntatore `c`, per la scrivania: quelli disegnati dal programma sono la freccia.
pub fn arrow(c: usize) -> usize {
    if c == 0 { 0 } else if c & !0xFFFF == ARROWS { c & 0xFFFF } else { 32512 }
}
