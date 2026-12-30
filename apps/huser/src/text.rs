//! Testo: scelta del carattere, misure, `TextOut` e `DrawText`. Si lavora per lettere Unicode, non per pezzi di UTF-16.
use crate::dc::{Gdi, Job};
use crate::draw::Ink;
use crate::font::Face;
use crate::*;

fn chars(t: &[u16]) -> impl Iterator<Item = u32> + '_ {
    char::decode_utf16(t.iter().copied()).map(|c| c.map_or(0xFFFD, |c| c as u32))
}

/// Da un `LOGFONTW`.
pub fn font(s: &mut State, l: &[u8; 92]) -> Gdi {
    let g = |o: usize| i32::from_le_bytes([l[o], l[o + 1], l[o + 2], l[o + 3]]);
    let name: Vec<u16> = l[28..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    let f = s.fonts.choose(&name, g(0), g(16), l[27]);
    Gdi::Font(Face { italic: l[20] != 0, under: l[21] != 0, strike: l[22] != 0, ..f }, *l)
}

/// Il carattere scelto in un contesto, alla misura dei suoi punti.
pub fn face(s: &mut State, h: usize) -> Option<(Face, i32)> {
    let d = s.dcs.get(h)?;
    let (k, extra) = (d.len(1024), d.a.extra);
    let f = match s.gdi.get(d.a.font) {
        Some(Gdi::Font(f, _)) => *f,
        _ => return None,
    };
    if k.abs() == 1024 {
        return Some((f, extra));
    }
    // Coordinate ingrandite: il carattere segue.
    let px = (f.px * k.abs() / 1024).max(1);
    Some((Face { px, asc: f.asc * px / f.px.max(1), desc: f.desc * px / f.px.max(1), ..f }, extra))
}

pub fn width(s: &mut State, f: &Face, t: &[u16], extra: i32) -> i32 {
    chars(t).map(|c| s.fonts.adv(f, c) + extra).sum()
}

/// Scrive `t` con la linea di base in (x, y), punti della superficie; `dx`: quanto avanza ogni pezzo di UTF-16.
fn run(s: &mut State, j: &Job, f: &Face, c: u32, mut x: i32, y: i32, t: &[u32], extra: i32, dx: Option<&[i32]>) -> i32 {
    let (ink, from, mut i) = (Ink::Solid(c), x, 0);
    for &c in t {
        let g = s.fonts.glyph(f, c);
        if g.mask.w > 0 {
            j.pen().mask(&g.mask, x, y, &ink);
        }
        let n = if c > 0xFFFF { 2 } else { 1 };
        x += match dx.and_then(|d| d.get(i..i + n)) {
            Some(d) => d.iter().sum(),
            None => g.adv + extra,
        };
        i += n;
    }
    let thin = (f.px / 14).max(1);
    for (on, at) in [(f.under, y + thin + 1), (f.strike, y - f.asc * 3 / 10)] {
        if on {
            j.pen().fill(Rect::new(from, at, x, at + thin), &ink);
        }
    }
    x - from
}

const CALC: u32 = 0x400;
const SINGLE: u32 = 0x20;

/// Una riga di `DrawText`: da dove a dove, e quanto è larga.
fn lines(s: &mut State, f: &Face, t: &[u16], w: i32, how: u32, tab: i32) -> Vec<(usize, usize, i32)> {
    let mut v = Vec::new();
    let (mut from, mut i, mut x, mut gap) = (0, 0, 0, None);
    while i < t.len() {
        let c = t[i];
        if how & SINGLE == 0 && (c == 10 || c == 13) {
            v.push((from, i, x));
            i += if c == 13 && t.get(i + 1) == Some(&10) { 2 } else { 1 };
            (from, x, gap) = (i, 0, None);
            if i == t.len() {
                return v;
            }
            continue;
        }
        let n = if (0xD800..0xDC00).contains(&c) && i + 1 < t.len() { 2 } else { 1 };
        let a = if c == 9 && how & 0x40 != 0 { tab - x % tab } else { width(s, f, &t[i..i + n], 0) };
        if how & 0x10 != 0 && how & SINGLE == 0 && x + a > w && i > from && c != 32 {
            // A capo dopo l'ultimo spazio, se c'è; se no la parola resta intera (o si spezza, `DT_EDITCONTROL`).
            if let Some((g, gw)) = gap {
                v.push((from, g, gw));
                (from, gap) = (g + 1, None);
                x = width(s, f, &t[from..i], 0);
                continue;
            } else if how & 0x2000 != 0 {
                v.push((from, i, x));
                (from, x) = (i, 0);
                continue;
            }
        }
        if c == 32 {
            gap = Some((i, x));
        }
        x += a;
        i += n;
    }
    v.push((from, t.len(), x));
    v
}

/// `DrawText`: scrive in `r`, o dice solo quanto serve. Dà l'altezza.
pub unsafe fn draw(h: usize, text: &[u16], r: &mut Rect, how: u32, tab: i32) -> i32 {
    // `&` sottolinea la lettera dopo; `&&` è una e commerciale.
    let (mut t, mut mark) = (Vec::with_capacity(text.len()), None);
    let mut i = 0;
    while i < text.len() {
        if text[i] == b'&' as u16 && how & 0x800 == 0 {
            i += 1;
            if i < text.len() && text[i] != b'&' as u16 {
                mark = Some(t.len());
            }
        }
        t.extend(text.get(i));
        i += 1;
    }
    st(|s| {
        let Some((f, _)) = face(s, h) else { return 0 };
        let Some(q) = s.dcs.get(h).map(|d| d.r(r.l, r.t, r.r, r.b)) else { return 0 };
        let line = f.asc + f.desc;
        let tab = s.fonts.average(&f).max(1) * tab;
        let mut rows = lines(s, &f, &t, q.w(), how, tab);
        // Quello che non ci sta finisce con dei puntini.
        if how & 0x4_C000 != 0 && how & CALC == 0 {
            let dots = [b'.' as u16; 3];
            let d = width(s, &f, &dots, 0);
            let last = rows.len() - 1;
            let (a, mut b, mut w) = rows[last];
            if w > q.w() {
                while b > a && w + d > q.w() {
                    b -= 1;
                    w -= width(s, &f, &t[b..b + 1], 0);
                }
                t.truncate(b);
                t.extend(dots);
                rows[last] = (a, b + 3, w + d);
            }
        }
        let (tall, wide) = (rows.len() as i32 * line, rows.iter().map(|l| l.2).max().unwrap_or(0));
        if how & CALC != 0 {
            // Una riga sola, o più: la larghezza è quella vera; con l'andata a capo resta, se basta.
            r.r = r.l + if how & 0x10 != 0 && how & SINGLE == 0 { wide.max(if rows.len() > 1 { r.w() } else { 0 }) } else { wide };
            r.b = r.t + tall;
            return tall;
        }
        let Some(mut j) = s.job(h) else { return 0 };
        let o = q.at(j.org.0, j.org.1);
        if how & 0x100 == 0 {
            j.clip.clip(&o);
        }
        let Some((fg, bg)) = s.dcs.get(h).map(|d| (d.a.fg, d.a.opaque.then_some(d.a.bg))) else { return 0 };
        let mut y = match how {
            _ if how & SINGLE == 0 => o.t,
            _ if how & 4 != 0 => o.t + (o.h() - tall) / 2,
            _ if how & 8 != 0 => o.b - tall,
            _ => o.t,
        };
        for (a, b, w) in rows {
            let mut x = match how & 3 { 1 => o.l + (o.w() - w) / 2, 2 => o.r - w, _ => o.l };
            if let Some(bg) = bg {
                j.pen().fill(Rect::new(x, y, x + w, y + line), &Ink::Solid(bg));
            }
            let from = x;
            for (k, part) in t[a..b].split(|&c| c == 9 && how & 0x40 != 0).enumerate() {
                if k > 0 {
                    x += tab - (x - from) % tab;
                }
                x += run(s, &j, &f, fg, x, y + f.asc, &chars(part).collect::<Vec<u32>>(), 0, None);
            }
            if let Some(m) = mark.filter(|&m| m >= a && m < b && how & 0x10_0000 == 0) {
                let at = from + width(s, &f, &t[a..m], 0);
                let w = width(s, &f, &t[m..m + 1], 0);
                j.pen().fill(Rect::new(at, y + f.asc + 1, at + w, y + f.asc + 2), &Ink::Solid(fg));
            }
            y += line;
        }
        s.done(h, if how & 0x100 == 0 { q } else { q.grow(wide, tall) });
        tall
    })
}

/// `TEXTMETRICW`, come numeri.
fn metrics(s: &mut State, f: &Face) -> ([i32; 11], u8) {
    let (ave, max) = (s.fonts.average(f), s.fonts.adv(f, 'W' as u32));
    let inner = (f.asc + f.desc - f.px).max(0);
    ([f.asc + f.desc, f.asc, f.desc, inner, 0, ave, max, if f.bold { 700 } else { 400 }, 0, 96, 96], if f.file == 1 || s.fonts.near(f).is_some_and(|d| d.mono) { 0x36 } else { 0x27 })
}

unsafe fn outline(h: usize, n: u32, to: *mut u8, wide: bool) -> u32 {
    // Le misure del testo, poi quelle del disegno: salita, discesa, altezza, spessore e posto delle righe.
    let base = if wide { 60 } else { 56 };
    let size = off(232, 156 + base) as u32;
    if to.is_null() || n < size { return if to.is_null() { size } else { 0 }; }
    core::ptr::write_bytes(to, 0, size as usize);
    *(to as *mut u32) = size;
    if wide { GetTextMetricsW(h, to.add(4)) } else { GetTextMetricsA(h, to.add(4)) };
    let m = |i: usize| *(to.add(4 + 4 * i) as *const i32);
    let (tall, up, down) = (m(0), m(1), m(2));
    let put = |i: usize, v: i32| *(to.add(4 + base + 4 * i) as *mut i32) = v;
    // Pendenza, quadrato, salita, discesa, maiuscole, minuscole, riquadro, di nuovo salita e discesa, il più piccolo; barrato e
    // sottolineato: spessore e posto.
    let thin = (tall / 16).max(1);
    let em = st(|s| face(s, h).map_or(tall, |(f, _)| s.fonts.upem(&f)));
    for (i, v) in [(5, 1), (8, em), (9, up), (10, -down), (12, up * 7 / 10), (13, up / 2), (15, up), (16, m(6)), (17, -down), (18, up), (19, -down), (21, 8), (30, thin), (31, up / 3), (32, thin), (33, -(down / 2).max(1))] { put(i, v); }
    size
}

unsafe fn text_metrics<C: Copy>(h: usize, to: *mut u8, cs: [C; 4]) -> i32 {
    st(|s| {
        let Some((f, _)) = face(s, h) else { return 0 };
        let (m, pitch) = metrics(s, &f);
        core::ptr::copy_nonoverlapping(m.as_ptr() as *const u8, to, 44);
        let c = to.add(44) as *mut C;
        (0..4).for_each(|i| c.add(i).write_unaligned(cs[i]));
        let b = to.add(44 + 4 * core::mem::size_of::<C>());
        [f.italic as u8, f.under as u8, f.strike as u8, pitch, 0].into_iter().enumerate().for_each(|(i, v)| *b.add(i) = v);
        1
    })
}

pub unsafe fn log_a(p: *const u8) -> [u8; 92] {
    let mut l = [0; 92];
    core::ptr::copy_nonoverlapping(p, l.as_mut_ptr(), 28);
    for (i, c) in wide_ptr(p.add(28)).into_iter().take(31).enumerate() {
        l[28 + 2 * i..30 + 2 * i].copy_from_slice(&c.to_le_bytes());
    }
    l
}

unsafe fn slice<'a, T>(p: *const T, n: i32) -> &'a [T] {
    if p.is_null() || n <= 0 { &[] } else { core::slice::from_raw_parts(p, n as usize) }
}
/// Testo largo di `n` pezzi, o fino allo zero se `n` è -1.
unsafe fn text<'a>(p: *const u16, n: i32) -> &'a [u16] {
    if n < 0 { units(p) } else { slice(p, n) }
}
pub unsafe fn text_a(p: *const u8, n: i32) -> Vec<u16> {
    let mut v = wide(if n < 0 { bytes(p) } else { slice(p, n) });
    v.pop();
    v
}

/// I caratteri che si possono scegliere, coi nomi che i programmi conoscono, e che forma hanno (1: largo fisso).
pub const FAMILIES: [(&str, u8); 6] = [("Segoe UI", 0x22), ("Arial", 0x22), ("Consolas", 0x31), ("Courier New", 0x31), ("Times New Roman", 0x12), ("Comic Sans MS", 0x42)];

w! {
    fn GrayStringW(d: usize, _b: usize, f: usize, p: isize, n: i32, x: i32, y: i32, w: i32, t: i32) -> i32 {
        let old = dc::SetTextColor(d, dc::GetSysColor(17));
        let r = if f != 0 { core::mem::transmute::<usize, extern "system" fn(usize, isize, i32) -> i32>(f)(d, p, n) } else { draw(d, if n == 0 { units(p as *const u16) } else { core::slice::from_raw_parts(p as *const u16, n as usize) }, &mut Rect::size(w.max(1), t.max(1)).at(x, y), 0x900, 8) };
        dc::SetTextColor(d, old);
        r
    }
    fn CreateFontIndirectW(l: *const [u8; 92]) -> usize { let l = *l; st(|s| { let f = font(s, &l); s.gdi.add(f) }) }
    fn CreateFontIndirectA(l: *const u8) -> usize { CreateFontIndirectW(&log_a(l)) }
    fn CreateFontIndirectExW(l: *const [u8; 92]) -> usize { CreateFontIndirectW(l) }
    fn CreateFontW(h: i32, w: i32, e: i32, o: i32, weight: i32, i: u32, u: u32, k: u32, set: u32, a: u32, b: u32, c: u32, pitch: u32, name: *const u16) -> usize {
        let mut l = [0u8; 92];
        for (n, v) in [h, w, e, o, weight].into_iter().enumerate() {
            l[4 * n..4 * n + 4].copy_from_slice(&v.to_le_bytes());
        }
        l[20..28].copy_from_slice(&[i as u8, u as u8, k as u8, set as u8, a as u8, b as u8, c as u8, pitch as u8]);
        for (n, c) in units(name).iter().take(31).enumerate() {
            l[28 + 2 * n..30 + 2 * n].copy_from_slice(&c.to_le_bytes());
        }
        CreateFontIndirectW(&l)
    }
    fn CreateFontA(h: i32, w: i32, e: i32, o: i32, weight: i32, i: u32, u: u32, k: u32, set: u32, a: u32, b: u32, c: u32, pitch: u32, name: *const u8) -> usize {
        CreateFontW(h, w, e, o, weight, i, u, k, set, a, b, c, pitch, wide_ptr(name).as_ptr())
    }
    fn GetTextMetricsW(h: usize, to: *mut u8) -> i32 { text_metrics(h, to, [32u16, 0xFFFC, 0xFFFD, 32]) }
    fn GetTextMetricsA(h: usize, to: *mut u8) -> i32 { text_metrics(h, to, [32u8, 255, 63, 32]) }
    fn GetTextFaceW(h: usize, n: i32, to: *mut u16) -> i32 {
        let mut l = [0u16; 46];
        dc::GetObjectW(dc::GetCurrentObject(h, 6), 92, l.as_mut_ptr() as *mut u8);
        let name = &l[14..];
        let k = name.iter().position(|&c| c == 0).unwrap_or(32);
        if to.is_null() { k as i32 + 1 } else { copy(&name[..k], to, n.max(0) as usize) as i32 + 1 }
    }
    fn GetTextExtentPoint32W(h: usize, t: *const u16, n: i32, to: *mut (i32, i32)) -> i32 {
        st(|s| {
            let Some((f, x)) = face(s, h) else { return 0 };
            *to = (width(s, &f, slice(t, n), x), f.asc + f.desc);
            if let Some(k) = s.dcs.get(h).map(|d| d.len(1024)).filter(|&k| k != 1024 && k != 0) {
                *to = ((*to).0 * 1024 / k.abs(), (*to).1 * 1024 / k.abs());
            }
            1
        })
    }
    fn GetTextExtentPointW(h: usize, t: *const u16, n: i32, to: *mut (i32, i32)) -> i32 { GetTextExtentPoint32W(h, t, n, to) }
    fn GetTextExtentPoint32A(h: usize, t: *const u8, n: i32, to: *mut (i32, i32)) -> i32 { let v = text_a(t, n.max(0)); GetTextExtentPoint32W(h, v.as_ptr(), v.len() as i32, to) }
    fn GetTextExtentPointA(h: usize, t: *const u8, n: i32, to: *mut (i32, i32)) -> i32 { GetTextExtentPoint32A(h, t, n, to) }
    fn GetTextExtentExPointW(h: usize, t: *const u16, n: i32, max: i32, fit: *mut i32, dx: *mut i32, to: *mut (i32, i32)) -> i32 {
        let t = slice(t, n);
        st(|s| {
            let Some((f, e)) = face(s, h) else { return 0 };
            let (mut x, mut k) = (0, 0);
            for i in 0..t.len() {
                x += if (0xDC00..0xE000).contains(&t[i]) { 0 } else { width(s, &f, &t[i..(i + 2).min(t.len())][..if (0xD800..0xDC00).contains(&t[i]) { 2.min(t.len() - i) } else { 1 }], e) };
                if !fit.is_null() && x > max {
                    break;
                }
                if !dx.is_null() {
                    *dx.add(i) = x;
                }
                k += 1;
            }
            if !fit.is_null() {
                *fit = k;
            }
            if !to.is_null() {
                *to = (width(s, &f, t, e), f.asc + f.desc);
            }
            1
        })
    }
    fn GetCharWidth32W(h: usize, a: u32, b: u32, to: *mut i32) -> i32 {
        st(|s| face(s, h).map_or(0, |(f, _)| { (a..=b.min(a.saturating_add(0xFFFF))).for_each(|c| *to.add((c - a) as usize) = s.fonts.adv(&f, c)); 1 }))
    }
    fn GetCharWidth32A(h: usize, a: u32, b: u32, to: *mut i32) -> i32 { GetCharWidth32W(h, a, b, to) }
    fn GetCharWidthW(h: usize, a: u32, b: u32, to: *mut i32) -> i32 { GetCharWidth32W(h, a, b, to) }
    fn GetCharWidthA(h: usize, a: u32, b: u32, to: *mut i32) -> i32 { GetCharWidth32W(h, a, b, to) }
    fn GetCharABCWidthsW(h: usize, a: u32, b: u32, to: *mut [i32; 3]) -> i32 {
        st(|s| face(s, h).map_or(0, |(f, _)| { (a..=b.min(a.saturating_add(0xFFFF))).for_each(|c| *to.add((c - a) as usize) = [0, s.fonts.adv(&f, c), 0]); 1 }))
    }
    fn GetCharABCWidthsA(h: usize, a: u32, b: u32, to: *mut [i32; 3]) -> i32 { GetCharABCWidthsW(h, a, b, to) }
    fn GetCharABCWidthsFloatW(h: usize, a: u32, b: u32, to: *mut [f32; 3]) -> i32 {
        st(|s| face(s, h).map_or(0, |(f, _)| { (a..=b.min(a.saturating_add(0xFFFF))).for_each(|c| *to.add((c - a) as usize) = [0.0, s.fonts.adv(&f, c) as f32, 0.0]); 1 }))
    }
    fn GetCharABCWidthsFloatA(h: usize, a: u32, b: u32, to: *mut [f32; 3]) -> i32 { GetCharABCWidthsFloatW(h, a, b, to) }
    fn GetTextExtentExPointA(h: usize, t: *const u8, n: i32, max: i32, fit: *mut i32, dx: *mut i32, to: *mut (i32, i32)) -> i32 {
        // Di un testo stretto contano i byte: ogni lettera li tiene tutti, il suo passo è sull'ultimo.
        let b = slice(t, n);
        let v = text_a(t, n.max(0));
        let mut d = Vec::from_iter(core::iter::repeat_n(0, v.len()));
        let mut k = 0;
        let r = GetTextExtentExPointW(h, v.as_ptr(), v.len() as i32, max, if fit.is_null() { fit } else { &mut k }, d.as_mut_ptr(), to);
        let (mut at, mut n) = (0, 0);
        for c in char::decode_utf16(testo(b)).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)) {
            if !fit.is_null() && at >= k as usize { break; }
            at += c.len_utf16();
            for _ in 0..c.len_utf8().min(b.len() - n) {
                if !dx.is_null() { *dx.add(n) = d[(at - 1).min(d.len() - 1)]; }
                n += 1;
            }
        }
        if !fit.is_null() { *fit = n as i32; }
        r
    }
    /// `OUTLINETEXTMETRIC`: i numeri, senza i nomi in fondo.
    fn GetOutlineTextMetricsW(h: usize, n: u32, to: *mut u8) -> u32 { outline(h, n, to, true) }
    fn GetOutlineTextMetricsA(h: usize, n: u32, to: *mut u8) -> u32 { outline(h, n, to, false) }
    /// `GCP_RESULTS`: ogni lettera al suo posto, nell'ordine in cui è scritta.
    fn GetCharacterPlacementW(h: usize, t: *const u16, n: i32, _max: i32, r: *mut u8, _how: u32) -> u32 {
        let t = slice(t, n);
        let room = (*(r.add(7 * P) as *const u32) as usize).min(t.len());
        let field = |i: usize| *(r.add(P * i) as *const *mut u8);
        let (mut z, mut d) = ((0, 0), Vec::from_iter(core::iter::repeat_n(0i32, t.len())));
        GetTextExtentExPointW(h, t.as_ptr(), t.len() as i32, 0, core::ptr::null_mut(), d.as_mut_ptr(), &mut z);
        let mut x = 0;
        for i in 0..room {
            // Testo, ordine, passi, posti, genere, lettere: chi non serve è nullo.
            if !field(1).is_null() { *(field(1) as *mut u16).add(i) = t[i]; }
            if !field(2).is_null() { *(field(2) as *mut u32).add(i) = i as u32; }
            if !field(3).is_null() { *(field(3) as *mut i32).add(i) = d[i] - x; }
            if !field(4).is_null() { *(field(4) as *mut i32).add(i) = x; }
            if !field(5).is_null() { *field(5).add(i) = 1; }
            if !field(6).is_null() { *(field(6) as *mut u16).add(i) = t[i]; }
            x = d[i];
        }
        *(r.add(7 * P) as *mut u32) = room as u32;
        *(r.add(7 * P + 4) as *mut i32) = room as i32;
        z.0 as u32 & 0xFFFF | (z.1 as u32) << 16
    }
    /// `CHARSETINFO` di un insieme di lettere: da noi un testo stretto è sempre UTF-8.
    fn TranslateCharsetInfo(what: usize, to: *mut [u32; 8], how: u32) -> i32 {
        *to = [if how == 1 { what as u32 } else { 0 }, 65001, 0, 0, 0, 0, 1, 0];
        1
    }
    fn GetFontUnicodeRanges(_h: usize, _p: *mut u8) -> u32 { 0 }
    fn GetTextCharset(_h: usize) -> i32 { 0 }
    fn GetKerningPairsW(_h: usize, _n: u32, _p: *mut u8) -> u32 { 0 }
    fn AddFontResourceExW(p: *const u16, _f: u32, _r: usize) -> i32 { let p = units(p).to_vec(); st(|s| s.fonts.add(&p)) as i32 }
    fn RemoveFontResourceExW(_p: *const u16, _f: u32, _r: usize) -> i32 { 0 }

    fn ExtTextOutW(h: usize, x: i32, y: i32, how: u32, r: *const Rect, t: *const u16, n: u32, dx: *const i32) -> i32 {
        let t = slice(t, n as i32);
        // Con `ETO_PDY` ogni passo ha anche il suo in giù: si tiene solo quello di lato.
        let dx: Option<Vec<i32>> = (!dx.is_null()).then(|| (0..t.len()).map(|i| *dx.add(if how & 0x2000 != 0 { 2 * i } else { i })).collect());
        st(|s| {
            let Some((f, e)) = face(s, h) else { return 0 };
            let Some(mut j) = s.job(h) else { return 0 };
            let Some(d) = s.dcs.get(h) else { return 0 };
            let (a, k) = (d.a.clone(), d.len(1024));
            let p = if a.align & 1 != 0 { a.pos } else { (x, y) };
            let p = d.p(p.0, p.1);
            let q = r.as_ref().map(|r| d.r(r.l, r.t, r.r, r.b));
            let dx: Option<Vec<i32>> = dx.map(|v| v.into_iter().map(|v| v * k.abs() / 1024).collect());
            // `ETO_GLYPH_INDEX`: non lettere, ma i numeri dei loro disegni.
            let t: Vec<u32> = if how & 0x10 != 0 { t.iter().map(|&g| glyph::GID | g as u32).collect() } else { chars(t).collect() };
            let w: i32 = dx.as_ref().map_or_else(|| t.iter().map(|&c| s.fonts.adv(&f, c) + e).sum(), |d| d.iter().sum());
            let x = match a.align & 6 { 2 => p.0 - w, 6 => p.0 - w / 2, _ => p.0 };
            let base = match a.align & 0x18 { 0x18 => p.1, 8 => p.1 - f.desc, _ => p.1 + f.asc };
            let line = Rect::new(x, base - f.asc, x + w, base + f.desc);
            if let Some(q) = q {
                if how & 2 != 0 {
                    j.pen().fill(q.at(j.org.0, j.org.1), &Ink::Solid(a.bg));
                }
                if how & 4 != 0 {
                    j.clip.clip(&q.at(j.org.0, j.org.1));
                }
            }
            if a.opaque && how & 2 == 0 {
                j.pen().fill(line.at(j.org.0, j.org.1), &Ink::Solid(a.bg));
            }
            if s.dcs.get(h).is_some_and(|d| d.recording()) {
                let mut at = x + j.org.0;
                for (i, &c) in t.iter().enumerate() {
                    for v in s.fonts.lines(&f, c, at, base + j.org.1) { s.dcs.get_mut(h).map(|d| d.record(&v, true)); }
                    at += dx.as_ref().map_or_else(|| s.fonts.adv(&f, c) + e, |d| d.get(i).copied().unwrap_or(0));
                }
                return 1;
            }
            run(s, &j, &f, a.fg, x + j.org.0, base + j.org.1, &t, e, dx.as_deref());
            if a.align & 1 != 0 {
                if let Some(d) = s.dcs.get_mut(h) {
                    d.a.pos.0 += if k == 0 { w } else { w * 1024 / k.abs() };
                }
            }
            s.done(h, line.grow(f.px / 2, 2).or(&q.unwrap_or_default()));
            1
        })
    }
    fn ExtTextOutA(h: usize, x: i32, y: i32, how: u32, r: *const Rect, t: *const u8, n: u32, dx: *const i32) -> i32 {
        let v = text_a(t, n as i32);
        // I passi valgono per byte: vanno bene solo se ogni lettera è un byte.
        ExtTextOutW(h, x, y, how, r, v.as_ptr(), v.len() as u32, if v.len() == n as usize { dx } else { core::ptr::null() })
    }
    fn TextOutW(h: usize, x: i32, y: i32, t: *const u16, n: i32) -> i32 { ExtTextOutW(h, x, y, 0, core::ptr::null(), t, n as u32, core::ptr::null()) }
    fn TextOutA(h: usize, x: i32, y: i32, t: *const u8, n: i32) -> i32 { ExtTextOutA(h, x, y, 0, core::ptr::null(), t, n as u32, core::ptr::null()) }
    fn TabbedTextOutW(h: usize, x: i32, y: i32, t: *const u16, n: i32, _k: i32, _p: *const i32, _o: i32) -> i32 {
        let mut r = Rect::new(x, y, x + 1, y + 1);
        draw(h, text(t, n), &mut r, 0x960, 8);
        GetTabbedTextExtentW(h, t, n, 0, core::ptr::null()) as i32
    }
    fn GetTabbedTextExtentW(h: usize, t: *const u16, n: i32, _k: i32, _p: *const i32) -> u32 {
        let mut r = Rect::default();
        draw(h, text(t, n), &mut r, 0xC60, 8);
        (r.b as u32) << 16 | r.r as u32 & 0xFFFF
    }
    fn DrawTextW(h: usize, t: *const u16, n: i32, r: *mut Rect, how: u32) -> i32 { draw(h, text(t, n), &mut *r, how & !0x80, if how & 0x80 != 0 { (how >> 8 & 255) as i32 } else { 8 }) }
    fn DrawTextA(h: usize, t: *const u8, n: i32, r: *mut Rect, how: u32) -> i32 { let v = text_a(t, n); DrawTextW(h, v.as_ptr(), v.len() as i32, r, how) }
    fn DrawTextExW(h: usize, t: *const u16, n: i32, r: *mut Rect, how: u32, _p: *mut u8) -> i32 { DrawTextW(h, t, n, r, how) }
    fn DrawTextExA(h: usize, t: *const u8, n: i32, r: *mut Rect, how: u32, _p: *mut u8) -> i32 { DrawTextA(h, t, n, r, how) }

    /// I caratteri che si possono scegliere: i nomi di Windows che hanno un nostro equivalente.
    fn EnumFontFamiliesW(h: usize, face: *const u16, f: extern "system" fn(*const u8, *const u8, u32, isize) -> i32, arg: isize) -> i32 { let mut l = [0u8; 92]; copy(units(face), l.as_mut_ptr().add(28) as *mut u16, 32); EnumFontFamiliesExW(h, &l, f, arg, 0) }
    fn EnumFontFamiliesExW(_h: usize, l: *const [u8; 92], f: extern "system" fn(*const u8, *const u8, u32, isize) -> i32, arg: isize, _x: u32) -> i32 {
        let want = lower(units(l.cast::<u16>().add(14)));
        // Nome, forma, peso, inclinato: di ogni famiglia uno solo, o tutti quelli della famiglia chiesta.
        let mut all: Vec<(Vec<u16>, u8, u32, bool)> = Vec::new();
        for (n, pitch) in FAMILIES {
            all.push((n.encode_utf16().collect(), pitch, 400, false));
            if pitch == 0x22 && !want.is_empty() { all.push((n.encode_utf16().collect(), pitch, 700, false)); }
        }
        st(|s| for (n, v) in s.fonts.own() {
            all.extend(v.iter().take(if want.is_empty() { 1 } else { v.len() }).map(|d| (n.clone(), if d.mono { 0x31 } else { 0x22 }, d.weight, d.italic)));
        });
        all.retain(|f| want.is_empty() || want == lower(&f.0));
        let mut r = 1;
        for (n, pitch, weight, tilt) in all {
            let bold = weight >= 600;
            // `ENUMLOGFONTEXW`: il carattere, poi nome intero, stile e scrittura.
            let mut e = [0u8; 348];
            e[..4].copy_from_slice(&16i32.to_le_bytes());
            e[4..8].copy_from_slice(&7i32.to_le_bytes());
            e[16..20].copy_from_slice(&weight.to_le_bytes());
            e[20] = tilt as u8;
            e[27] = pitch;
            for (k, c) in n.iter().take(31).enumerate() {
                [28, 92].into_iter().for_each(|o| e[o + 2 * k..o + 2 * k + 2].copy_from_slice(&c.to_le_bytes()));
            }
            for (o, t) in [(220, ["Regular", "Italic", "Bold", "Bold Italic"][2 * bold as usize + tilt as usize]), (284, "Western")] {
                t.bytes().enumerate().for_each(|(k, c)| e[o + 2 * k] = c);
            }
            let mut m = [0u8; 104];
            for (k, v) in [16, 13, 3, 3, 0, 7, 14, weight as i32, 0, 96, 96].into_iter().enumerate() {
                m[4 * k..4 * k + 4].copy_from_slice(&i32::to_le_bytes(v));
            }
            // Com'è fatto (dritto, il suo quadrato), e che scritture sa: latino, greco, cirillico.
            for (o, v) in [(60, if bold { 0x20 } else { 0x40 * !tilt as i32 } | tilt as i32), (64, 2048), (68, 2478), (72, 1000), (76, 0x2000_028F), (92, 0x1F)] {
                m[o..o + 4].copy_from_slice(&i32::to_le_bytes(v));
            }
            m[52] = tilt as u8;
            m[55] = pitch & 0xF0 | 6 | (pitch & 3 == 2) as u8;
            r = f(e.as_ptr(), m.as_ptr(), 4, arg);
            if r == 0 {
                break;
            }
        }
        r
    }
}
