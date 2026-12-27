//! Barre di scorrimento: quelle ai bordi di una finestra e quelle da sole (`SCROLLBAR`). Senza frecce, come le nostre.
use crate::ctl::{base, painting, repaint, style};
use crate::look::*;
use crate::msg::{self, modal, send, SetTimer};
use crate::wnd::*;
use crate::*;

/// Una barra. Nella finestra stanno in fila come le chiama Windows: 0 di sotto, 1 di lato, 2 lei stessa.
#[derive(Clone, Copy, PartialEq)]
pub struct Bar {
    min: i32,
    max: i32,
    page: i32,
    pub pos: i32,
    /// Dov'è il cursore mentre lo si trascina.
    track: i32,
    drag: bool,
    off: bool,
}
impl Default for Bar {
    fn default() -> Bar {
        Bar { min: 0, max: 100, page: 0, pos: 0, track: 0, drag: false, off: false }
    }
}

impl Bar {
    /// La posizione più in fondo.
    fn last(&self) -> i32 {
        (self.max - (self.page - 1).max(0)).max(self.min)
    }
    /// Il cursore in una corsia lunga `len`: dove comincia e quanto è lungo.
    fn thumb(&self, len: i32) -> (i32, i32) {
        let all = self.max as i64 - self.min as i64 + 1;
        let n = if self.page > 0 { (len as i64 * self.page as i64 / all.max(1)) as i32 } else { 0 }.max(24).min(len * 3 / 4);
        let at = if self.drag { self.track } else { self.pos };
        (((len - n) as i64 * (at as i64 - self.min as i64) / (self.last() as i64 - self.min as i64).max(1)) as i32, n)
    }
    fn at(&self, from: i32, len: i32) -> i32 {
        let room = (len - self.thumb(len).1).max(1) as i64;
        self.min + ((from.clamp(0, room as i32) as i64 * (self.last() as i64 - self.min as i64) + room / 2) / room) as i32
    }
}

/// Il posto di una barra nella finestra, bordo compreso.
fn place(w: &Wnd, i: usize) -> Rect {
    let c = w.client();
    match i {
        0 => Rect::new(c.l, c.b, c.r, c.b + BAR),
        1 => Rect::new(c.r, c.t, c.r + BAR, c.b),
        _ => c,
    }
}
fn upright(w: &Wnd, i: usize) -> bool {
    i == 1 || i == 2 && w.style & 1 != 0
}

/// Disegna una barra della finestra (`i` 0 o 1), o quella da sola nel contesto `d`.
pub unsafe fn draw(h: Hwnd, i: usize, d: usize) {
    let Some((r, up, b, on)) = st(|s| s.wnds.get(h).map(|w| (place(w, i), upright(w, i), w.bars[i], i == 2 || w.style & [WS_HSCROLL, WS_VSCROLL][i] != 0))) else { return };
    if !on {
        return;
    }
    let own = if d == 0 { paint::GetWindowDC(h) } else { d };
    st(|s| s.draw(own, |j, _| {
        let o = r.at(j.org.0, j.org.1);
        if i == 2 { slab(&j.pen(), o, 4.0, 0xE3_E4E5, 0xE3_E4E5, 0.0) } else { j.pen().fill(o, &draw::Ink::Solid(FACE)) }
        if !b.off && b.last() > b.min {
            let (at, n) = b.thumb(if up { o.h() } else { o.w() });
            let t = if up { Rect::new(o.l + 3, o.t + at + 2, o.r - 3, o.t + at + n - 2) } else { Rect::new(o.l + at + 2, o.t + 3, o.l + at + n - 2, o.b - 3) };
            slab(&j.pen(), t, 4.0, if b.drag { GREY } else { DARK }, if b.drag { GREY } else { DARK }, 0.0);
        }
        r
    }));
    if d == 0 {
        paint::ReleaseDC(h, own);
    }
}

unsafe fn show(h: Hwnd, i: usize) {
    if i == 2 { repaint(h) } else if st(|s| paint::visible(s, h)) { draw(h, i, 0) }
}

/// Chi scorre: la finestra stessa, o chi contiene la barra.
unsafe fn tell(h: Hwnd, i: usize, code: usize, pos: i32) {
    let Some((to, up)) = st(|s| s.wnds.get(h).map(|w| (if i == 2 { w.parent } else { h }, upright(w, i)))) else { return };
    send(to, 0x114 + up as u32, code | (pos as u16 as usize) << 16, if i == 2 { h as isize } else { 0 });
}

/// Il tasto del mouse è giù sulla barra `i`, in `at` (schermo): si segue finché non torna su.
pub unsafe fn track(h: Hwnd, i: usize, at: (i32, i32)) {
    // La corsia sullo schermo: da dove comincia e quanto è lunga.
    let lane = || st(|s| s.wnds.get(h).map(|w| {
        let (o, c, r, up) = (paint::on_screen(s, h), w.client(), place(w, i), upright(w, i));
        (if up { o.1 - c.t + r.t } else { o.0 - c.l + r.l }, if up { r.h() } else { r.w() }, up, w.bars[i])
    }));
    let Some((from, len, up, b)) = lane() else { return };
    if b.off || b.last() <= b.min {
        return;
    }
    let along = |p: (i32, i32)| if up { p.1 } else { p.0 };
    let (start, n) = b.thumb(len);
    let press = along(at) - from;
    SetCapture(h);
    if (start..start + n).contains(&press) {
        let grab = press - start;
        let mut last = b.pos;
        let set = |drag: bool, to: i32| { st(|s| if let Some(w) = s.wnds.get_mut(h) { (w.bars[i].drag, w.bars[i].track) = (drag, to) }); show(h, i) };
        set(true, last);
        modal(h, |m| {
            if let Some(m) = m.filter(|m| m.msg == 0x200) {
                let to = lane().map_or(last, |l| l.3.at(along(m.pt) - l.0 - grab, l.1));
                if to != last {
                    last = to;
                    set(true, to);
                    tell(h, i, 5, to);
                }
            }
            !m.is_some_and(|m| m.msg == 0x202)
        });
        tell(h, i, 4, last);
        set(false, last);
    } else {
        // Una pagina alla volta, finché il cursore non arriva sotto il puntatore.
        let (mut p, code) = (press, if press < start { 2 } else { 3 });
        let step = |p: i32| lane().is_some_and(|(_, len, _, b)| { let (a, n) = b.thumb(len); let go = if code == 2 { p < a } else { p >= a + n }; if go { tell(h, i, code, 0) } go });
        step(p);
        let mut next = GetTickCount64() + 400;
        SetTimer(h, TIMER, 50, 0);
        modal(h, |m| {
            match m {
                Some(m) if m.msg == 0x200 => p = along(m.pt) - from,
                Some(m) if m.msg == 0x202 => return false,
                _ => {}
            }
            if GetTickCount64() >= next {
                next += 50;
                step(p);
            }
            true
        });
        msg::KillTimer(h, TIMER);
    }
    if st(|s| s.capture == h) {
        ReleaseCapture();
    }
    tell(h, i, 8, 0);
}
const TIMER: usize = 0xFFFF_0001;

/// `SCROLLINFO`, dopo la misura.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Info {
    pub size: u32,
    pub mask: u32,
    pub min: i32,
    pub max: i32,
    pub page: i32,
    pub pos: i32,
    pub track: i32,
}

pub unsafe fn set(h: Hwnd, i: usize, p: Info, redraw: bool) -> i32 {
    let Some((old, b, on)) = st(|s| {
        let w = s.wnds.get_mut(h)?;
        let on = i < 2 && w.style & [WS_HSCROLL, WS_VSCROLL][i] != 0;
        let b = &mut w.bars[i];
        let old = *b;
        if p.mask & 1 != 0 { (b.min, b.max) = (p.min, p.max.max(p.min)); }
        if p.mask & 2 != 0 { b.page = p.page; }
        if p.mask & 4 != 0 { b.pos = p.pos; }
        b.page = b.page.clamp(0, (b.max as i64 - b.min as i64 + 1).min(i32::MAX as i64) as i32);
        b.pos = b.pos.clamp(b.min, b.last());
        if p.mask & 3 != 0 { b.off = p.mask & 8 != 0 && b.last() <= b.min; }
        Some((old, *b, on))
    }) else { return 0 };
    // Una barra che non serve sparisce, e torna quando serve.
    let need = b.last() > b.min;
    if i < 2 && p.mask & 3 != 0 && p.mask & 8 == 0 && need != on {
        ShowScrollBar(h, i as i32, need as i32);
    } else if redraw && old != b {
        show(h, i);
    }
    b.pos
}

/// La procedura della barra da sola.
pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    match m {
        // Il quadratino in basso a destra: la scrivania ha già il suo.
        0xF | 0x318 if style(h) & 0x18 != 0 => painting(h, w, |d, c| { dc::FillRect(d, &c, dc::GetSysColorBrush(15)); }),
        0xF | 0x318 => painting(h, w, |d, _| draw(h, 2, d)),
        0x201 | 0x203 if style(h) & 0x18 == 0 => {
            let mut p = (l as i16 as i32, (l >> 16) as i16 as i32);
            if style(h) & 0x1_0000 != 0 { SetFocus(h); }
            ClientToScreen(h, &mut p);
            track(h, 2, p);
        }
        0x100 => {
            let code = match w { 0x25 | 0x26 => 0, 0x27 | 0x28 => 1, 0x21 => 2, 0x22 => 3, 0x24 => 6, 0x23 => 7, _ => return 0 };
            tell(h, 2, code, 0);
            tell(h, 2, 8, 0);
        }
        0x87 => return 1,
        0xE0 => return SetScrollPos(h, 2, w as i32, l as i32) as isize,
        0xE1 => return GetScrollPos(h, 2) as isize,
        0xE2 | 0xE6 => return SetScrollRange(h, 2, w as i32, l as i32, (m == 0xE6) as i32) as isize,
        0xE3 => return GetScrollRange(h, 2, w as *mut i32, l as *mut i32) as isize,
        0xE4 => return EnableScrollBar(h, 2, w as u32) as isize,
        0xE9 => return SetScrollInfo(h, 2, l as *const Info, w as i32) as isize,
        0xEA => return GetScrollInfo(h, 2, l as *mut Info) as isize,
        _ => return base(h, m, w, l),
    }
    0
}

w! {
    fn SetScrollInfo(h: Hwnd, i: i32, p: *const Info, redraw: i32) -> i32 { set(h, (i as usize).min(2), *p, redraw != 0) }
    fn GetScrollInfo(h: Hwnd, i: i32, p: *mut Info) -> i32 {
        let Some(b) = st(|s| s.wnds.get(h).map(|w| w.bars[(i as usize).min(2)])) else { return 0 };
        let m = (*p).mask;
        if m & 1 != 0 { ((*p).min, (*p).max) = (b.min, b.max); }
        if m & 2 != 0 { (*p).page = b.page; }
        if m & 4 != 0 { (*p).pos = b.pos; }
        if m & 16 != 0 { (*p).track = if b.drag { b.track } else { b.pos }; }
        1
    }
    /// Dove sta la barra sullo schermo, no: la risposta è «non c'è», e chi chiede usa le misure di sempre.
    fn GetScrollBarInfo(_h: Hwnd, _i: i32, _o: usize) -> i32 { 0 }
    fn SetScrollPos(h: Hwnd, i: i32, pos: i32, redraw: i32) -> i32 { let old = GetScrollPos(h, i); SetScrollInfo(h, i, &Info { size: 28, mask: 4, min: 0, max: 0, page: 0, pos, track: 0 }, redraw); old }
    fn GetScrollPos(h: Hwnd, i: i32) -> i32 { st(|s| s.wnds.get(h).map_or(0, |w| w.bars[(i as usize).min(2)].pos)) }
    fn SetScrollRange(h: Hwnd, i: i32, min: i32, max: i32, redraw: i32) -> i32 { SetScrollInfo(h, i, &Info { size: 28, mask: 1, min, max, page: 0, pos: 0, track: 0 }, redraw); 1 }
    fn GetScrollRange(h: Hwnd, i: i32, min: *mut i32, max: *mut i32) -> i32 { let b = st(|s| s.wnds.get(h).map_or(Bar::default(), |w| w.bars[(i as usize).min(2)])); (*min, *max) = (b.min, b.max); 1 }
    fn EnableScrollBar(h: Hwnd, i: u32, how: u32) -> i32 {
        st(|s| if let Some(w) = s.wnds.get_mut(h) { (0..3).filter(|&k| i == 3 && k < 2 || i == k as u32).for_each(|k| w.bars[k].off = how & 3 == 3) });
        (0..3).filter(|&k| i == 3 && k < 2 || i == k as u32).for_each(|k| show(h, k));
        1
    }
    fn ShowScrollBar(h: Hwnd, i: i32, on: i32) -> i32 {
        if i == 2 {
            return ShowWindow(h, if on != 0 { 5 } else { 0 });
        }
        let bits = [WS_HSCROLL, WS_VSCROLL, 0, WS_HSCROLL | WS_VSCROLL][i as usize & 3];
        if st(|s| s.wnds.get_mut(h).is_some_and(|w| { let old = w.style; w.style = if on != 0 { old | bits } else { old & !bits }; old != w.style })) {
            SetWindowPos(h, 0, 0, 0, 0, 0, 0x37);
        }
        1
    }
}
