//! `tooltips_class32`: il cartellino che spiega un pulsante, quando il puntatore ci si ferma sopra. Chi lo usa dice quali
//! finestre o quali riquadri spiegare; il movimento lo guarda `moved`, per tutti.
use crate::ctl::*;
use crate::look::*;
use crate::msg::{send, KillTimer, SetTimer};
use crate::wnd::*;
use crate::*;

const TIMER: usize = 1;

struct Tool { h: Hwnd, id: usize, flags: u32, r: Rect, text: Text }
enum Text { Own(Vec<u16>), Ask }
struct Tips {
    v: Vec<Tool>,
    /// Quello sotto il puntatore, e se si vede.
    now: Option<usize>,
    shown: Vec<u16>,
    wait: u32,
    wide: i32,
    off: bool,
}

/// `TOOLINFO`
#[repr(C)]
struct Info { size: u32, flags: u32, h: Hwnd, id: usize, r: Rect, inst: usize, text: usize, param: isize }

unsafe fn text(i: &Info, big: bool) -> Text {
    match i.text {
        n if n > 0 && is_num(n) => { let mut b = [0u16; 512]; let k = res::LoadStringW(i.inst, n as u32, b.as_mut_ptr(), 512).max(0) as usize; Text::Own(b[..k].to_vec()) }
        p => common::given(p, big).map_or(Text::Ask, Text::Own),
    }
}

/// I pulsanti di una barra `h`: numero, posto, testo (vuoto: lo dà il programma).
pub fn tools(t: Hwnd, h: Hwnd, v: Vec<(usize, Rect, Vec<u16>)>) {
    with(t, |_, x: &mut Tips| x.v = v.into_iter().map(|(id, r, t)| Tool { h, id, flags: 0, r, text: if t.is_empty() { Text::Ask } else { Text::Own(t) } }).collect());
}

/// Il puntatore si è mosso in `h`, nel punto `p`: ogni cartellino guarda se ha qualcosa da dire. `h` 0: è uscito, o si preme.
pub unsafe fn moved(h: Hwnd, p: (i32, i32)) {
    let all = st(|s| s.tips.clone());
    for t in all {
        let Some((old, new, wait)) = with(t, |_, x: &mut Tips| {
            let new = x.v.iter().position(|v| h != 0 && if v.flags & 1 != 0 { v.id == h } else { v.h == h && v.r.has(p.0, p.1) }).filter(|_| !x.off);
            (core::mem::replace(&mut x.now, new), new, x.wait)
        }) else { continue };
        if old != new {
            hide(t);
            if new.is_some() { SetTimer(t, TIMER, wait, 0); }
        }
    }
}
unsafe fn hide(t: Hwnd) {
    KillTimer(t, TIMER);
    if style(t) & WS_VISIBLE != 0 { ShowWindow(t, 0); }
}

/// Fermo da un po': il testo, chiesto al programma se lo dà solo adesso, e il posto sotto il puntatore.
unsafe fn show(t: Hwnd) {
    let Some((h, id, flags, own, wide_)) = with(t, |_, x: &mut Tips| x.now.and_then(|i| x.v.get(i)).map(|v| (v.h, v.id, v.flags, if let Text::Own(t) = &v.text { Some(t.clone()) } else { None }, x.wide))).flatten() else { return };
    let s = match own {
        Some(s) => s,
        None => {
            // `NMTTDISPINFOW`: testo, 80 lettere di posto, da dove viene.
            let mut b = [0usize; 64];
            (b[0], b[1], b[2]) = (t, id, -530i32 as u32 as usize);
            let own = b.as_ptr() as usize + 4 * P;
            b[3] = own;
            *((own + 160 + P) as *mut u32) = flags;
            send(h, 0x4E, id, b.as_mut_ptr() as isize);
            let s = units(b[3] as *const u16).to_vec();
            if !s.is_empty() { s } else {
                (b[2], b[3]) = (-520i32 as u32 as usize, own);
                *(own as *mut u8) = 0;
                send(h, 0x4E, id, b.as_mut_ptr() as isize);
                let v = wide_ptr(b[3] as *const u8);
                units(v.as_ptr()).to_vec()
            }
        }
    };
    if s.is_empty() || with(t, |_, x: &mut Tips| x.now.is_some()) != Some(true) {
        return;
    }
    let d = paint::GetDC(t);
    let n = measure(d, &s, if wide_ > 0 { wide_ } else { 0 }, if wide_ > 0 { 0x10 } else { 0x20 });
    paint::ReleaseDC(t, d);
    with(t, |_, x: &mut Tips| x.shown = s);
    let at = st(|s| s.mouse);
    SetWindowPos(t, 0, at.0, at.1 + 20, n.w() + 20, n.h() + 12, 0x50);
    repaint(t);
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    // I numeri coi testi stretti e quelli larghi.
    let info = || &*(l as *const Info);
    let same = |v: &Tool, i: &Info| (v.h, v.id) == (i.h, i.id);
    match m {
        0x81 => { born(h, Tips { v: Vec::new(), now: None, shown: Vec::new(), wait: 500, wide: 0, off: false }); st(|s| s.tips.push(h)); return base(h, m, w, l) }
        0x82 => st(|s| s.tips.retain(|&t| t != h)),
        0x401 => { with(h, |_, x: &mut Tips| x.off = w == 0); if w == 0 { hide(h); } }
        0x403 => { if w == 3 || w == 0 { with(h, |_, x: &mut Tips| x.wait = if l <= 0 { 500 } else { (l as u32 & 0xFFFF).min(5000) }); } }
        0x404 | 0x432 => {
            let i = info();
            let t = text(i, m == 0x432);
            with(h, |_, x: &mut Tips| x.v.push(Tool { h: i.h, id: i.id, flags: i.flags, r: i.r, text: t }));
            return 1;
        }
        0x405 | 0x433 => { let i = info(); hide(h); with(h, |_, x: &mut Tips| { x.v.retain(|v| !same(v, i)); x.now = None }); }
        0x406 | 0x434 => { let i = info(); with(h, |_, x: &mut Tips| x.v.iter_mut().filter(|v| same(v, i)).for_each(|v| v.r = i.r)); }
        0x409 | 0x436 | 0x40C | 0x439 => { let i = info(); let t = text(i, m > 0x432); with(h, |_, x: &mut Tips| if let Some(v) = x.v.iter_mut().find(|v| same(v, i)) { v.text = t; }); }
        0x40D => return with(h, |_, x: &mut Tips| x.v.len() as isize).unwrap_or(0),
        0x418 => return with(h, |_, x: &mut Tips| core::mem::replace(&mut x.wide, l as i32) as isize).unwrap_or(0),
        0x41C => hide(h),
        0x113 => { KillTimer(h, TIMER); show(h) }
        0x84 => return -1,
        0xF | 0x318 => painting(h, w, |d, c| {
            let (t, wide_) = with(h, |_, x: &mut Tips| (x.shown.clone(), x.wide)).unwrap_or_default();
            look(d, c, |j, o| { j.pen().fill(o, &draw::Ink::Solid(INK)) });
            color(d, 0xFF_FFFF);
            write(d, &t, c.grow(-10, -6), if wide_ > 0 { 0x10 } else { 0x20 });
        }),
        _ => return base(h, m, w, l),
    }
    0
}
