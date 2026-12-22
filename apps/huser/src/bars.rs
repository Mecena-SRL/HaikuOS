//! Quattro controlli di `comctl32`: la barra di stato, quella di avanzamento, le due frecce accanto a un numero
//! (`UPDOWN`) e il cursore su una corsia (`TRACKBAR`).
use crate::common::{notify, CLICK};
use crate::ctl::*;
use crate::look::*;
use crate::msg::{modal, send, KillTimer, SetTimer};
use crate::wnd::*;
use crate::*;

const TIMER: usize = 0xFFFF_0002;

fn flat(d: usize, r: Rect, c: u32) {
    look(d, r, |j, o| j.pen().fill(o, &draw::Ink::Solid(c)));
}
/// Due numeri con segno in uno, come `MAKELONG`.
fn pair(l: isize) -> (i32, i32) {
    (l as i16 as i32, (l >> 16) as i16 as i32)
}

// ---- Barra di stato ----

#[derive(Default)]
struct Part {
    text: Vec<u16>,
    /// Il posto e il numero dati dal programma: come si disegna, icona, dato per chi la disegna da sé.
    how: u32,
    icon: usize,
    data: usize,
    end: i32,
}
struct Status {
    parts: Vec<Part>,
    /// Una riga sola, al posto delle parti, finché dura (l'aiuto di un menu).
    simple: Option<Part>,
    line: Part,
    min: i32,
}

impl Status {
    fn part(&mut self, i: usize) -> Option<&mut Part> {
        if i == 255 { Some(self.simple.as_mut().unwrap_or(&mut self.line)) } else { self.parts.get_mut(i) }
    }
    /// Il riquadro della parte `i` in una barra grande `c`.
    fn place(&self, i: usize, c: Rect) -> Rect {
        let end = |i: usize| match self.parts[i].end { -1 => c.r, e => e.min(c.r) };
        Rect { l: if i == 0 { 0 } else { end(i - 1) }, r: end(i), ..c }
    }
}

pub unsafe extern "system" fn status(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let part = |f: &dyn Fn(&mut Part) -> isize| with(h, |_, s: &mut Status| s.part(w & 0xFF).map_or(0, f)).unwrap_or(0);
    match m {
        0x81 => {
            born(h, Status { parts: alloc::vec![Part { end: -1, ..Part::default() }], simple: None, line: Part::default(), min: 0 });
            let c = &*(l as *const Create);
            if !is_num(c.name) { part(&|p| { p.text = units(c.name as *const u16).to_vec(); 0 }); }
            return base(h, m, w, l);
        }
        // Sta in fondo a chi la contiene, larga quanto lui.
        1 | 5 | 0x30 | 0x408 => {
            if m == 0x408 { with(h, |_, s: &mut Status| s.min = w as i32); }
            if m == 0x30 { base(h, m, w, l); }
            let (f, min) = (style(h), with(h, |_, s: &mut Status| s.min).unwrap_or(0));
            if f & 0xC == 0 {
                let p = area(GetParent(h));
                let t = 24.max(min + 4);
                SetWindowPos(h, 0, 0, p.b - t, p.r, t, 0x14);
            }
        }
        0xC => { with(h, |_, s: &mut Status| if let Some(p) = s.part(0) { p.text = units(l as *const u16).to_vec() }); repaint(h); return 1 }
        0xD => return with(h, |_, s: &mut Status| s.part(0).map_or(0, |p| copy(&p.text, l as *mut u16, w))).unwrap_or(0) as isize,
        0xE => return with(h, |_, s: &mut Status| s.part(0).map_or(0, |p| p.text.len())).unwrap_or(0) as isize,
        0x401 | 0x40B => {
            let how = w as u32 & 0xFF00;
            let t = if how & 0x1000 != 0 || is_num(l as usize) { Vec::new() } else if m == 0x401 { units(wide_ptr(l as *const u8).as_ptr()).to_vec() } else { units(l as *const u16).to_vec() };
            part(&|p| { (p.text, p.how, p.data) = (t.clone(), how, l as usize); 0 });
            repaint(h);
            return 1;
        }
        0x402 | 0x40D => return part(&|p| (if m == 0x40D { copy(&p.text, l as *mut u16, 1 << 16) } else { copy(&narrow(&p.text), l as *mut u8, 1 << 16) }) as isize | (p.how as isize) << 16),
        0x403 | 0x40C => return part(&|p| (if m == 0x40C { p.text.len() } else { narrow(&p.text).len() }) as isize | (p.how as isize) << 16),
        0x404 => {
            let e = core::slice::from_raw_parts(l as *const i32, w.min(256));
            with(h, |_, s: &mut Status| { s.parts.resize_with(e.len().max(1), Part::default); s.parts.iter_mut().zip(e).for_each(|(p, e)| p.end = *e) });
            repaint(h);
            return 1;
        }
        0x406 => return with(h, |_, s: &mut Status| { if l != 0 { s.parts.iter().take(w).enumerate().for_each(|(i, p)| *(l as *mut i32).add(i) = p.end) } s.parts.len() as isize }).unwrap_or(0),
        0x407 => { *(l as *mut [i32; 3]) = [0, 2, 0]; return 1 }
        0x409 => { with(h, |_, s: &mut Status| if w != 0 { let t = core::mem::take(&mut s.line); s.simple.get_or_insert(t); } else if let Some(t) = s.simple.take() { s.line = t }); repaint(h) }
        0x40A => { let c = area(h); return with(h, |_, s: &mut Status| (w < s.parts.len()).then(|| *(l as *mut Rect) = s.place(w, c)).is_some() as isize).unwrap_or(0) }
        0x40E => return with(h, |_, s: &mut Status| s.simple.is_some() as isize).unwrap_or(0),
        0x40F => { part(&|p| { p.icon = l as usize; 0 }); repaint(h); return 1 }
        0x202 | 0x203 | 0x205 => {
            let (c, p) = (area(h), point(l));
            let i = with(h, |_, s: &mut Status| if s.simple.is_some() { 255 } else { (0..s.parts.len()).find(|&i| s.place(i, c).has(p.0, p.1)).unwrap_or(0) }).unwrap_or(0);
            return notify(h, match m { 0x202 => CLICK, 0x203 => CLICK - 1, _ => CLICK - 3 }, &[i, 0, (p.0 as u32 as usize) | (p.1 as u32 as usize) << 32, 0]);
        }
        0xF | 0x318 => painting(h, w, |d, c| {
            flat(d, c, FACE);
            flat(d, Rect { b: 1, ..c }, LINE);
            let Some((n, one)) = with(h, |_, s: &mut Status| (s.parts.len(), s.simple.is_some())) else { return };
            for i in if one { 255..256 } else { 0..n } {
                let Some((r, t, how, icon, data)) = with(h, |_, s: &mut Status| { let r = if one { c } else { s.place(i, c) }; s.part(i).map(|p| (r, p.text.clone(), p.how, p.icon, p.data)) }).flatten() else { continue };
                if how & 0x1000 != 0 {
                    let id = st(|s| s.wnds.get(h).map_or(0, |w| w.id));
                    send(GetParent(h), 0x2B, id, &DrawItem { kind: 0, id: id as u32, item: i as u32, action: 1, state: 0, hwnd: h, dc: d, r: r.grow(-2, -2), data } as *const DrawItem as isize);
                    continue;
                }
                if !one && i > 0 && how & 0x100 == 0 { flat(d, Rect::new(r.l, r.t + 6, r.l + 1, r.b - 5), LINE); }
                let mut q = Rect { l: r.l + 8, t: r.t + 1, r: r.r - 4, ..r };
                if icon != 0 { res::DrawIconEx(d, q.l, q.t + (q.h() - 16) / 2, icon, 16, 16, 0, 0, 3); q.l += 20; }
                // Un «tab» manda quello che segue al centro, il secondo a destra.
                // L'angolo per tirare la finestra resta libero.
                if style(h) & 0x100 != 0 && (one || i + 1 == n) { q.r -= 14; }
                for (k, t) in t.split(|&c| c == 9).take(3).enumerate() {
                    write(d, t, q, 0x24 | 0x800 | [0, 1, 2][k]);
                }
            }
        }),
        _ => return base(h, m, w, l),
    }
    0
}

// ---- Avanzamento ----

struct Progress { min: i32, max: i32, pos: i32, step: i32, color: u32, back: u32, state: usize }

pub unsafe extern "system" fn progress(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let set = |f: &dyn Fn(&mut Progress) -> isize| {
        let r = with(h, |_, p: &mut Progress| { let old = p.pos; let r = f(p); p.pos = p.pos.clamp(p.min, p.max); (r, old != p.pos) }).unwrap_or((0, false));
        if r.1 || !matches!(m, 0x402 | 0x403 | 0x405) { repaint(h); }
        r.0
    };
    match m {
        0x81 => { born(h, Progress { min: 0, max: 100, pos: 0, step: 10, color: BLUE, back: 0xE3_E4E5, state: 1 }); return base(h, m, w, l) }
        0x401 => return set(&|p| { let old = p.min & 0xFFFF | p.max << 16; (p.min, p.max) = (l as i32 & 0xFFFF, (l >> 16) as i32 & 0xFFFF); old as isize }),
        0x406 => return set(&|p| { let old = p.min & 0xFFFF | p.max << 16; (p.min, p.max) = (w as i32, (l as i32).max(w as i32)); old as isize }),
        0x402 => return set(&|p| core::mem::replace(&mut p.pos, l.max(w as isize) as i32 * (w != 0) as i32) as isize),
        0x403 => return set(&|p| { let old = p.pos; p.pos = old.saturating_add(w as i32); old as isize }),
        0x404 => return with(h, |_, p: &mut Progress| core::mem::replace(&mut p.step, w as i32) as isize).unwrap_or(0),
        // Arrivata in fondo ricomincia.
        0x405 => return set(&|p| { let old = p.pos; p.pos += p.step; if p.pos > p.max { p.pos = p.min + (p.pos - p.max) } old as isize }),
        0x407 => return with(h, |_, p: &mut Progress| { if l != 0 { *(l as *mut [i32; 2]) = [p.min, p.max]; } (if w != 0 { p.min } else { p.max }) as isize }).unwrap_or(0),
        0x408 => return with(h, |_, p: &mut Progress| p.pos as isize).unwrap_or(0),
        // Il colore predefinito è il nostro.
        0x409 => return set(&|p| core::mem::replace(&mut p.color, if l as u32 == 0xFF00_0000 { BLUE } else { draw::swap(l as u32) }) as isize),
        0x2001 => return set(&|p| core::mem::replace(&mut p.back, if l as u32 == 0xFF00_0000 { 0xE3_E4E5 } else { draw::swap(l as u32) }) as isize),
        0x40A => { if w != 0 { SetTimer(h, TIMER, 40, 0); } else { KillTimer(h, TIMER); repaint(h); } return 1 }
        0x113 if w == TIMER => repaint(h),
        0x40D => return with(h, |_, p: &mut Progress| p.step as isize).unwrap_or(0),
        0x410 => return set(&|p| core::mem::replace(&mut p.state, w) as isize),
        0x411 => return with(h, |_, p: &mut Progress| p.state as isize).unwrap_or(0),
        0xF | 0x318 => painting(h, w, |d, c| {
            let (up, wait) = (style(h) & 4 != 0, style(h) & 8 != 0);
            let Some((at, color, back)) = with(h, |_, p: &mut Progress| ((p.pos as i64 - p.min as i64) as f32 / (p.max as i64 - p.min as i64).max(1) as f32, match p.state { 2 => 0xD1_3B3B, 3 => 0xE0_A100, _ => p.color }, p.back)) else { return };
            flat(d, c, FACE);
            // Una riga tonda, al centro se il posto è più alto.
            let thick = (if up { c.w() } else { c.h() }).min(8);
            let r = if up { Rect { l: (c.r - thick) / 2, r: (c.r + thick) / 2, ..c } } else { Rect { t: (c.b - thick) / 2, b: (c.b + thick) / 2, ..c } };
            let k = thick as f32 / 2.0;
            look(d, r, |j, o| {
                slab(&j.pen(), o, k, back, back, 0.0);
                let len = if up { o.h() } else { o.w() };
                let (a, n) = if wait { let t = (GetTickCount64() / 8 % 160) as i32 - 40; (len * t / 100, len * 2 / 5) } else { (0, (len as f32 * at) as i32) };
                let (a, z) = (a.clamp(0, len), (a + n).clamp(0, len));
                if z - a >= thick.min(len) || z > a && !wait {
                    let z = z.max(a + thick).min(len);
                    let q = if up { Rect { t: o.b - z, b: o.b - a, ..o } } else { Rect { l: o.l + a, r: o.l + z, ..o } };
                    slab(&j.pen(), q, k, color, color, 0.0);
                }
            });
        }),
        _ => return base(h, m, w, l),
    }
    0
}

// ---- Frecce ----

struct Updown { min: i32, max: i32, pos: i32, buddy: Hwnd, hex: bool, down: Option<bool>, accel: Vec<(u32, u32)> }

/// Un passo su o giù: chi contiene le frecce può dire di no.
unsafe fn step(h: Hwnd, up: bool, by: i32) {
    let wrap = style(h) & 1 != 0;
    read(h);
    let Some((pos, d)) = with(h, |_, u: &mut Updown| (u.pos, if up == (u.max >= u.min) { by } else { -by })) else { return };
    let more = [pos as u32 as usize | (d as u32 as usize) << 32];
    let mut b = common::packet(h, -722, &more);
    if send(GetParent(h), 0x4E, b[1], b.as_mut_ptr() as isize) != 0 {
        return;
    }
    let d = (b[3] >> 32) as i32;
    let to = with(h, |_, u: &mut Updown| {
        let (lo, hi) = (u.min.min(u.max), u.min.max(u.max));
        let to = pos.saturating_add(d);
        u.pos = if wrap && to > hi { lo } else if wrap && to < lo { hi } else { to.clamp(lo, hi) };
        u.pos
    }).unwrap_or(0);
    tell_pos(h, to);
}
unsafe fn tell_pos(h: Hwnd, to: i32) {
    show(h);
    let kind = 0x115 - (style(h) & 0x40 != 0) as u32;
    send(GetParent(h), kind, 4 | (to as u16 as usize) << 16, h as isize);
    send(GetParent(h), kind, 8, h as isize);
}
/// Scrive il numero nella casella accanto, se è compito suo.
unsafe fn show(h: Hwnd) {
    let Some((b, pos, hex)) = with(h, |_, u: &mut Updown| (u.buddy, u.pos, u.hex)) else { return };
    if style(h) & 2 == 0 || b == 0 {
        return;
    }
    let mut t = if hex { alloc::format!("0x{pos:04X}") } else { alloc::format!("{pos}") };
    if !hex && style(h) & 0x80 == 0 {
        let first = (pos < 0) as usize;
        let mut i = t.len();
        while i > first + 3 { i -= 3; t.insert(i, '.'); }
    }
    let t = wide(t.as_bytes());
    if t[..t.len() - 1] != text_of(b)[..] { SetWindowTextW(b, t.as_ptr()); }
}
unsafe fn text_of(h: Hwnd) -> Vec<u16> {
    let mut b = [0u16; 64];
    let n = GetWindowTextW(h, b.as_mut_ptr(), 64).max(0) as usize;
    b[..n].to_vec()
}
/// Quello che la persona ha scritto nella casella accanto.
unsafe fn read(h: Hwnd) -> bool {
    let Some((b, hex)) = with(h, |_, u: &mut Updown| (u.buddy, u.hex)) else { return false };
    if style(h) & 2 == 0 || b == 0 {
        return true;
    }
    let t: String = String::from_utf16_lossy(&text_of(b)).chars().filter(|c| !matches!(c, '.' | ',' | ' ')).collect();
    let v = if hex { i32::from_str_radix(t.trim_start_matches("0x"), 16) } else { t.parse() };
    let Ok(v) = v else { return false };
    with(h, |_, u: &mut Updown| { let ok = (u.min.min(u.max)..=u.min.max(u.max)).contains(&v); if ok { u.pos = v } ok }).unwrap_or(false)
}
/// I tasti della casella accanto.
unsafe extern "system" fn beside(b: Hwnd, m: u32, w: usize, l: isize, _id: usize, h: usize) -> isize {
    match m {
        0x100 if matches!(w, 0x26 | 0x28) && style(h) & 0x20 != 0 => { step(h, w == 0x26, 1); return 0 }
        0x20A if style(h) & 0x20 != 0 => { step(h, (w >> 16) as i16 > 0, 1); return 0 }
        0x82 => { common::RemoveWindowSubclass(b, beside as *const () as usize, h); }
        _ => {}
    }
    common::DefSubclassProc(b, m, w, l)
}
/// Si mette accanto alla casella `b`, stringendola.
unsafe fn join(h: Hwnd, b: Hwnd) -> Hwnd {
    let old = with(h, |_, u: &mut Updown| core::mem::replace(&mut u.buddy, b)).unwrap_or(0);
    if old != 0 { common::RemoveWindowSubclass(old, beside as *const () as usize, h); }
    if b == 0 {
        return old;
    }
    common::SetWindowSubclass(b, beside as *const () as usize, h, h);
    let side = style(h) & 0xC;
    if side != 0 {
        let mut r = Rect::default();
        GetWindowRect(b, &mut r);
        let mut p = (r.l, r.t);
        ScreenToClient(GetParent(h), &mut p);
        let (w, n) = (18, r.w());
        let left = side & 8 != 0;
        SetWindowPos(b, 0, p.0 + if left { w } else { 0 }, p.1, n - w, r.h(), 0x14);
        SetWindowPos(h, 0, if left { p.0 } else { p.0 + n - w }, p.1, w, r.h(), 0x14);
    }
    show(h);
    old
}

pub unsafe extern "system" fn updown(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let side = style(h) & 0x40 != 0;
    // Quale metà c'è sotto il punto: vero quella che cresce.
    let half = |l: isize| { let (c, p) = (area(h), point(l)); c.has(p.0, p.1).then_some(if side { p.0 >= c.r / 2 } else { p.1 < c.b / 2 }) };
    let put = |to: i32| { let old = with(h, |_, u: &mut Updown| { let (a, z) = (u.min.min(u.max), u.min.max(u.max)); core::mem::replace(&mut u.pos, to.clamp(a, z)) }).unwrap_or(0); show(h); old as isize };
    match m {
        0x81 => { born(h, Updown { min: 100, max: 0, pos: 0, buddy: 0, hex: false, down: None, accel: alloc::vec![(0, 1), (2, 5), (5, 20)] }); return base(h, m, w, l) }
        1 => if style(h) & 0x10 != 0 { let b = GetWindow(h, 3); if b != 0 { join(h, b); } },
        0x201 | 0x203 => {
            let Some(up) = half(l) else { return 0 };
            let set = |d: Option<bool>| { with(h, |_, u: &mut Updown| u.down = d); repaint(h) };
            let b = with(h, |_, u: &mut Updown| u.buddy).unwrap_or(0);
            if b != 0 && is(b, "edit") { SetFocus(b); }
            SetCapture(h);
            set(Some(up));
            step(h, up, 1);
            // Tenuto giù va avanti da solo, sempre più in fretta.
            let start = GetTickCount64();
            let mut next = start + 400;
            SetTimer(h, TIMER, 50, 0);
            modal(h, |m| {
                if m.is_some_and(|m| m.msg == 0x202) {
                    return false;
                }
                let t = GetTickCount64();
                if t >= next {
                    next = t + 50;
                    let by = with(h, |_, u: &mut Updown| u.accel.iter().rev().find(|a| a.0 as u64 * 1000 <= t - start).map_or(1, |a| a.1)).unwrap_or(1);
                    step(h, up, by as i32);
                }
                true
            });
            KillTimer(h, TIMER);
            set(None);
            if GetCapture() == h { ReleaseCapture(); }
        }
        0x465 => { with(h, |_, u: &mut Updown| (u.max, u.min) = pair(l)); repaint(h) }
        0x466 => return with(h, |_, u: &mut Updown| (u.max as u16 as u32 | (u.min as u32) << 16) as isize).unwrap_or(0),
        0x46F => { with(h, |_, u: &mut Updown| (u.min, u.max) = (w as i32, l as i32)); repaint(h) }
        0x470 => { with(h, |_, u: &mut Updown| { if w != 0 { *(w as *mut i32) = u.min; } if l != 0 { *(l as *mut i32) = u.max; } }); }
        0x467 => return put(l as i16 as i32),
        0x471 => return put(l as i32),
        // Il numero, e se quello scritto accanto non va bene.
        0x468 => { let ok = read(h); return with(h, |_, u: &mut Updown| u.pos as u16 as isize | (!ok as isize) << 16).unwrap_or(0) }
        0x472 => { let ok = read(h); if l != 0 { *(l as *mut i32) = !ok as i32; } return with(h, |_, u: &mut Updown| u.pos as isize).unwrap_or(0) }
        0x469 => return join(h, w) as isize,
        0x46A => return with(h, |_, u: &mut Updown| u.buddy as isize).unwrap_or(0),
        0x46B => { let v = core::slice::from_raw_parts(l as *const (u32, u32), w.min(16)).to_vec(); return with(h, |_, u: &mut Updown| if !v.is_empty() { u.accel = v }).is_some() as isize }
        0x46C => return with(h, |_, u: &mut Updown| { u.accel.iter().take(w).enumerate().for_each(|(i, a)| *(l as *mut (u32, u32)).add(i) = *a); u.accel.len() as isize }).unwrap_or(0),
        0x46D => { let old = with(h, |_, u: &mut Updown| core::mem::replace(&mut u.hex, w == 16)); show(h); return if old == Some(true) { 16 } else { 10 } }
        0x46E => return with(h, |_, u: &mut Updown| if u.hex { 16 } else { 10 }).unwrap_or(0),
        0xF | 0x318 => painting(h, w, |d, c| {
            let (down, off) = (with(h, |_, u: &mut Updown| u.down).flatten(), style(h) & WS_DISABLED != 0);
            flat(d, c, FACE);
            look(d, c, |j, o| {
                slab(&j.pen(), o, 4.0, PAPER, if off { LINE } else { DARK }, 1.0);
                for up in [true, false] {
                    let q = if side { if up { Rect { l: (o.l + o.r) / 2, ..o } } else { Rect { r: (o.l + o.r) / 2, ..o } } } else if up { Rect { b: (o.t + o.b) / 2, ..o } } else { Rect { t: (o.t + o.b) / 2, ..o } };
                    if down == Some(up) { slab(&j.pen(), q.grow(-1, -1), 3.0, 0xDD_DEE0, 0xDD_DEE0, 0.0); }
                    arrow(j, q, match (side, up) { (false, true) => 0, (false, false) => 1, (true, false) => 2, _ => 3 }, if off { GREY } else { INK });
                }
            });
        }),
        _ => return base(h, m, w, l),
    }
    0
}

// ---- Cursore ----

struct Track { min: i32, max: i32, pos: i32, page: i32, line: i32, every: i32, tics: Vec<i32>, held: bool }

/// Mezzo cursore: la corsia comincia e finisce così lontano dal bordo.
const HALF: i32 = 8;

impl Track {
    fn at(&self, pos: i32, len: i32) -> i32 {
        HALF + ((len - 2 * HALF) as i64 * (pos as i64 - self.min as i64) / (self.max as i64 - self.min as i64).max(1)) as i32
    }
    fn pos_at(&self, x: i32, len: i32) -> i32 {
        let (n, room) = ((self.max as i64 - self.min as i64).max(0), (len - 2 * HALF).max(1) as i64);
        self.min + (((x - HALF).clamp(0, room as i32) as i64 * n + room / 2) / room) as i32
    }
}

pub unsafe extern "system" fn track(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let up = style(h) & 2 != 0;
    let get = |f: &dyn Fn(&mut Track) -> i32| with(h, |_, t: &mut Track| f(t)).unwrap_or(0) as isize;
    let set = |f: &dyn Fn(&mut Track) -> i32| { let r = get(&|t| { let r = f(t); t.max = t.max.max(t.min); t.pos = t.pos.clamp(t.min, t.max); r }); repaint(h); r };
    let tell = |code: usize| { let p = get(&|t| t.pos); send(GetParent(h), 0x114 + up as u32, code | if matches!(code, 4 | 5) { (p as u16 as usize) << 16 } else { 0 }, h as isize); };
    let len = |c: Rect| if up { c.b } else { c.r };
    let thumb = |c: Rect| { let a = get(&|t| t.at(t.pos, len(c))) as i32; let k = (if up { c.r } else { c.b }) / 2; let k = k.min(14); if up { Rect::new(k - HALF, a - HALF, k + HALF, a + HALF) } else { Rect::new(a - HALF, k - HALF, a + HALF, k + HALF) } };
    let go = |by: i32, code: usize| { set(&|t| { t.pos = t.pos.saturating_add(by); 0 }); tell(code) };
    match m {
        0x81 => { born(h, Track { min: 0, max: 100, pos: 0, page: 20, line: 1, every: 1, tics: Vec::new(), held: false }); return base(h, m, w, l) }
        0x400 => return get(&|t| t.pos),
        0x401 => return get(&|t| t.min),
        0x402 => return get(&|t| t.max),
        0x403 => return get(&|t| t.tics.get(w).copied().unwrap_or(-1)),
        0x404 => { set(&|t| { t.tics.push(l as i32); 0 }); return 1 }
        0x405 | 0x422 => { set(&|t| { t.pos = l as i32; 0 }); }
        0x406 => { set(&|t| { (t.min, t.max) = pair(l); t.page = ((t.max - t.min) / 5).max(1); 0 }); }
        0x407 => { set(&|t| { t.min = l as i32; 0 }); }
        0x408 => { set(&|t| { t.max = l as i32; t.page = (t.max.saturating_sub(t.min) / 5).max(1); 0 }); }
        0x409 => { set(&|t| { t.tics.clear(); 0 }); }
        0x410 => return get(&|t| 2 + t.tics.len() as i32),
        0x414 => { set(&|t| { t.every = (w as i32).max(1); 0 }); }
        0x415 => return set(&|t| core::mem::replace(&mut t.page, l as i32)),
        0x416 => return get(&|t| t.page),
        0x417 => return set(&|t| core::mem::replace(&mut t.line, l as i32)),
        0x418 => return get(&|t| t.line),
        0x419 => *(l as *mut Rect) = thumb(area(h)),
        0x41A => { let c = area(h); *(l as *mut Rect) = Rect::new(HALF, 12, len(c) - HALF, 16) }
        0x41C => return 2 * HALF as isize,
        0x87 => return 1,
        7 | 8 => repaint(h),
        0x100 => {
            let (line, page, min, max) = with(h, |_, t: &mut Track| (t.line, t.page, t.min, t.max)).unwrap_or_default();
            match w {
                0x25 | 0x26 => go(-line, 0),
                0x27 | 0x28 => go(line, 1),
                0x21 => go(-page, 2),
                0x22 => go(page, 3),
                0x24 => { set(&|t| { t.pos = min; 0 }); tell(6) }
                0x23 => { set(&|t| { t.pos = max; 0 }); tell(7) }
                _ => return base(h, m, w, l),
            }
            tell(8);
        }
        0x20A => { let n = get(&|t| t.line) as i32; go(if (w >> 16) as i16 > 0 { -n } else { n }, if (w >> 16) as i16 > 0 { 0 } else { 1 }); tell(8) }
        0x201 | 0x203 => {
            SetFocus(h);
            let (c, p) = (area(h), point(l));
            let q = thumb(c);
            let (x, a) = if up { (p.1, q.t + HALF) } else { (p.0, q.l + HALF) };
            // Sulla corsia va dove si preme; sul cursore lo si trascina da dov'è.
            let grab = if (x - a).abs() <= HALF { x - a } else { 0 };
            SetCapture(h);
            let mut last = get(&|t| { t.held = true; t.pos });
            let mut to = |x: i32| { let n = set(&|t| { t.pos = t.pos_at(x - grab, len(c)); t.pos }); if n != last { last = n; tell(5) } };
            to(x);
            repaint(h);
            modal(h, |m| {
                match m {
                    Some(m) if m.msg == 0x200 => { let p = point(m.l); to(if up { p.1 } else { p.0 }) }
                    Some(m) if m.msg == 0x202 => return false,
                    _ => {}
                }
                true
            });
            get(&|t| { t.held = false; 0 });
            repaint(h);
            if GetCapture() == h { ReleaseCapture(); }
            tell(4);
            tell(8);
        }
        0xF | 0x318 => painting(h, w, |d, c| {
            let b = brush(h, 0x138, d);
            dc::FillRect(d, &c, b);
            let (n, q, f) = (len(c), thumb(c), style(h));
            let k = if up { (q.l + q.r) / 2 } else { (q.t + q.b) / 2 };
            let lane = |a: i32, z: i32| if up { Rect::new(k - 2, a, k + 2, z) } else { Rect::new(a, k - 2, z, k + 2) };
            let Some((at, held, tics)) = with(h, |_, t: &mut Track| {
                let mut v = t.tics.clone();
                if f & 1 != 0 && (t.max as i64 - t.min as i64) / t.every as i64 <= n as i64 / 3 { v.extend((t.min..=t.max).step_by(t.every as usize)); }
                (t.at(t.pos, n), t.held, v.into_iter().map(|p| t.at(p, n)).collect::<Vec<_>>())
            }) else { return };
            let (focus, off) = (st(|s| s.focus == h), f & WS_DISABLED != 0);
            if f & 0x10 == 0 {
                let e = q.b.max(q.r - q.l) + 2;
                for a in tics.into_iter().chain([HALF, n - HALF]) {
                    flat(d, if up { Rect::new(e, a, e + 4, a + 1) } else { Rect::new(a, e, a + 1, e + 4) }, DARK);
                }
            }
            look(d, lane(HALF, n - HALF), |j, o| slab(&j.pen(), o, 2.0, 0xD8_DADD, 0xD8_DADD, 0.0));
            if at > HALF { look(d, lane(HALF, at), |j, o| slab(&j.pen(), o, 2.0, if off { DARK } else { BLUE }, 0, 0.0)); }
            look(d, q, |j, o| slab(&j.pen(), o, HALF as f32, if held { 0xDD_DEE0 } else { PAPER }, if focus { BLUE } else { DARK }, if focus { 2.0 } else { 1.0 }));
        }),
        _ => return base(h, m, w, l),
    }
    0
}

w! {
    fn CreateStatusWindowW(style: u32, t: *const u16, p: Hwnd, id: u32) -> Hwnd { let n = wide(b"msctls_statusbar32"); CreateWindowExW(0, n.as_ptr(), t, style, 0, 0, 0, 0, p, id as usize, 0, 0) }
    fn CreateStatusWindowA(style: u32, t: *const u8, p: Hwnd, id: u32) -> Hwnd { CreateStatusWindowW(style, wide_ptr(t).as_ptr(), p, id) }
    fn DrawStatusTextW(d: usize, r: *const Rect, t: *const u16, _f: u32) { write(d, units(t), Rect { l: (*r).l + 8, ..*r }, 0x824); }
    fn DrawStatusTextA(d: usize, r: *const Rect, t: *const u8, f: u32) { DrawStatusTextW(d, r, wide_ptr(t).as_ptr(), f) }
    fn CreateUpDownControl(style: u32, x: i32, y: i32, w: i32, h: i32, p: Hwnd, id: i32, inst: usize, buddy: Hwnd, max: i32, min: i32, pos: i32) -> Hwnd {
        let n = wide(b"msctls_updown32");
        let u = CreateWindowExW(0, n.as_ptr(), core::ptr::null(), style, x, y, w, h, p, id as usize, inst, 0);
        send(u, 0x469, buddy, 0);
        send(u, 0x46F, min as usize, max as isize);
        send(u, 0x471, 0, pos as isize);
        u
    }
}
