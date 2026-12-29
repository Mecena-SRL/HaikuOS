//! I temi di Windows (`uxtheme`): chi si disegna i controlli da sé chiede qui l'aspetto di ogni pezzo, e riceve il nostro.
//! Pezzi e stati hanno i numeri di `vsstyle.h`; un tipo che non conosciamo non ha tema, e il programma fa come senza.
use crate::dc::Job;
use crate::look::*;
use crate::*;
use alloc::boxed::Box;

/// I tipi di controllo, e fino a che numero vanno i loro pezzi.
const KINDS: [(&str, i32); 17] = [
    ("button", 7), ("edit", 9), ("combobox", 8), ("tab", 10), ("scrollbar", 10), ("progress", 12), ("trackbar", 10), ("header", 7), ("treeview", 4),
    ("listview", 10), ("listbox", 5), ("menu", 20), ("toolbar", 7), ("rebar", 8), ("spin", 4), ("status", 3), ("tooltip", 7),
];
const BASE: usize = 0x7E3E_0000;
const NONE: i32 = 0x8007_0490u32 as i32;
const BAD: i32 = 0x8007_0006u32 as i32;
const HOT: u32 = 0xE9_E8E6;
const PRESSED: u32 = 0xDD_DEE0;
const PICKED: u32 = 0xDD_E5FB;
const PALE: u32 = 0xE3_E4E5;
const GROOVE: u32 = 0xD8_DADD;

/// Un disegno a parte, a colori con la trasparenza, di una zona di `to`.
pub struct Aside { d: usize, b: usize, to: usize, r: Rect, bits: *mut u8, blend: Option<u32> }
unsafe fn fill(p: *const Aside, r: *const Rect, f: impl Fn(u32) -> u32) -> i32 {
    let Some(p) = p.as_ref() else { return BAD };
    let r = r.as_ref().copied().unwrap_or(p.r);
    st(|s| {
        let Some(b) = s.bitmap(p.b).filter(|b| b.bpp == 32).map(|b| b.surf()) else { return };
        for y in (r.t - p.r.t).max(0)..(r.b - p.r.t).min(b.h) {
            for x in (r.l - p.r.l).max(0)..(r.r - p.r.l).min(b.w) { b.set(x, y, f(b.raw(x, y))); }
        }
    });
    0
}

fn kind(t: usize) -> &'static str {
    KINDS.get(t.wrapping_sub(BASE + 1)).map_or("", |k| k.0)
}
/// Normale, sopra, premuto, spento: l'ordine di quasi tutti gli stati.
fn how(state: i32) -> How {
    How { hot: state == 2, down: state == 3, off: state == 4, ..How::default() }
}
/// Una casella di testo, secondo il pezzo: chi ha il cursore e chi è spenta hanno numeri diversi.
fn typing(kind: &str, part: i32, state: i32) -> How {
    let (focus, off) = match (kind, part) {
        ("edit", 1) => (5, 4),
        ("edit", 3 | 5) | ("combobox", 3) => (4, 3),
        ("listbox", _) => (2, 4),
        ("combobox", 2 | 5) => (0, 4),
        _ => (3, 4),
    };
    How { focus: state == focus, off: state == off, ..How::default() }
}
/// Una riga scelta, sfiorata, o scelta mentre si scrive altrove.
fn row(state: [i32; 4]) -> impl Fn(i32) -> Option<u32> {
    move |s| if s == 0 { None } else if s == state[0] { Some(HOT) } else if s == state[1] || s == state[2] { Some(PICKED) } else if s == state[3] { Some(PALE) } else { None }
}
/// Spento, e quindi scritto in grigio.
fn off(kind: &str, part: i32, state: i32) -> bool {
    match (kind, part) {
        ("button", 2 | 3) => state > 0 && state % 4 == 0,
        ("button", 4) => state == 2,
        ("edit" | "combobox" | "listbox", _) => typing(kind, part, state).off,
        ("menu", 8) => state >= 4,
        ("menu", 14) => state >= 3,
        ("menu", _) => state == 2,
        ("trackbar", _) => state == 5,
        ("scrollbar", 1) => state <= 16 && state % 4 == 0,
        ("header" | "progress" | "tooltip", _) => false,
        _ => state == 4,
    }
}

fn paint(j: &Job, kind: &str, part: i32, state: i32, o: Rect) {
    let p = j.pen();
    let fill = |r: Rect, c: u32| p.fill(r, &draw::Ink::Solid(c));
    let pill = |r: Rect, k: f32, c: u32| slab(&p, r, k, c, c, 0.0);
    let ink = if off(kind, part, state) { GREY } else { INK };
    let middle = |n: i32, up: bool| if up { Rect { l: (o.l + o.r - n) / 2, r: (o.l + o.r + n) / 2, ..o } } else { Rect { t: (o.t + o.b - n) / 2, b: (o.t + o.b + n) / 2, ..o } };
    let touched = |s: i32| match s { 2 => Some(HOT), 3 => Some(PRESSED), _ => None };
    match (kind, part) {
        // Quello di Windows lascia un punto libero tutt'intorno, e c'è chi ne tiene conto.
        ("button", 1) => { button(j, o.grow(-1, -1), How { focus: state >= 5, ..how(state) }); }
        ("button", 2 | 3) if state > 0 => check(j, o, part == 2, How { on: [0, 1, 2, 1, 2][((state - 1) / 4).min(4) as usize], ..how((state - 1) % 4 + 1) }),
        ("button", 4) => outline(&p, o, LINE),
        ("button", 6) => if let Some(c) = touched(state) { pill(o, 6.0, c) } else if state >= 5 { outline(&p, o, BLUE) },
        ("button", 7) => arrow(j, o, 3, if state == 4 { GREY } else { BLUE }),
        ("edit", 1 | 3 | 5..=9) | ("combobox", 2..=5) | ("listbox", 1..=4) => field(j, o, typing(kind, part, state)),
        ("combobox", 1 | 6 | 7) | ("header", 5..=7) | ("rebar", 4 | 5) | ("toolbar", 7) => {
            if let Some(c) = touched(state).filter(|_| kind != "toolbar") { pill(o.grow(-2, -2), 3.0, c); }
            arrow(j, o, 1, ink);
        }
        ("tab", 1..=8) => if let Some(c) = row([2, 3, 5, 0])(state) { pill(o.grow(-2, -2), 8.0, c) },
        ("tab", 9) => ring(&p, o, 6.0, &draw::Ink::Solid(FACE), LINE),
        ("tab", 10) | ("scrollbar", 4..=7 | 10) | ("rebar", 6) | ("status", 0) | ("toolbar" | "rebar", 0) | ("menu", 7) => fill(o, FACE),
        ("scrollbar", 1) => {
            fill(o, FACE);
            let way = if state > 16 { state - 17 } else { (state - 1).max(0) / 4 };
            arrow(j, o, way as u8, if off(kind, part, state) { LINE } else if state <= 16 && state % 4 == 3 { INK } else { GREY });
        }
        ("scrollbar", 2 | 3) => { fill(o, FACE); pill(if part == 2 { o.grow(-2, -3) } else { o.grow(-3, -2) }, 4.0, if state == 3 { GREY } else if state == 4 { LINE } else { DARK }); }
        ("progress", 1..=6 | 11 | 12) => pill(middle(8, matches!(part, 2 | 4 | 6 | 12)).and(&o), 4.0, match (part, state) { (1 | 2 | 11 | 12, _) => GROOVE, (_, 2) => 0xD1_3B3B, (_, 3) => 0xE0_A100, _ => BLUE }),
        ("trackbar", 1 | 2) => pill(o, 2.0, GROOVE),
        ("trackbar", 3..=8) => { let n = o.w().min(o.h()); let q = Rect::size(n, n).at((o.l + o.r - n) / 2, (o.t + o.b - n) / 2); slab(&p, q, n as f32 / 2.0, if state == 3 { PRESSED } else { PAPER }, if state == 4 { BLUE } else { DARK }, if state == 4 { 2.0 } else { 1.0 }); }
        ("trackbar", _) => fill(o, DARK),
        ("header", 0..=3) => {
            fill(o, FACE);
            fill(Rect { t: o.b - 1, ..o }, LINE);
            if part > 0 {
                if let Some(c) = touched((state - 1) % 3 + 1) { pill(Rect { r: o.r - 2, b: o.b - 3, ..o }.grow(-2, -3), 6.0, c); }
                fill(Rect::new(o.r - 1, o.t + 7, o.r, o.b - 8), LINE);
            }
        }
        ("header", 4) => arrow(j, o, if state == 1 { 0 } else { 1 }, GREY),
        ("treeview", 2 | 4) => arrow(j, o, if state == 2 { 1 } else { 3 }, GREY),
        ("treeview" | "listview", 1) => if let Some(c) = row([2, 3, 6, 5])(state) { pill(o, 6.0, c) },
        ("listview", 7) => fill(middle(1, false), LINE),
        ("listview", 8 | 9) => arrow(j, o, if part == 8 { 1 } else { 0 }, GREY),
        ("listbox", 5) => if let Some(c) = row([1, 2, 3, 4])(state) { pill(o, 6.0, c) },
        ("menu", 8) => if let 2 | 3 = state { pill(o, 6.0, if state == 3 { PICKED } else { HOT }) },
        ("menu", 9) => fill(o, PAPER),
        ("menu", 10) => outline(&p, o, LINE),
        ("menu", 11) => if state > 2 { pill(o.grow(-o.w() / 3, -o.h() / 3), 99.0, ink) } else { tick(j, o, ink) },
        ("menu", 14) => if state == 2 { pill(o, 6.0, PICKED) },
        ("menu", 15) | ("toolbar", 6) => fill(middle(1, false), LINE),
        ("menu", 16) => arrow(j, o, 3, ink),
        ("toolbar", 1..=4) => {
            if let Some(c) = match state { 2 | 7 | 8 => Some(PALE), 3 | 5 | 6 => Some(PICKED), _ => None } { pill(o, 6.0, c); }
            if part == 4 { arrow(j, o, 1, ink); }
        }
        ("toolbar", 5) | ("rebar", 7) => fill(middle(1, true).grow(0, -4), LINE),
        ("rebar", 8) => fill(middle(1, false).grow(-4, 0), LINE),
        ("spin", 1..=4) => { if state == 3 { pill(o.grow(-1, -1), 3.0, PRESSED); } arrow(j, o, [0, 1, 3, 2][part as usize - 1], ink); }
        ("tooltip", 1..=4) => slab(&p, o, 4.0, PAPER, LINE, 1.0),
        _ => {}
    }
}

/// Il pezzo nel contesto `h`. Su un'immagine a 32 bit resta anche la trasparenza, che chi compone le sue finestre guarda.
unsafe fn show(t: usize, h: usize, part: i32, state: i32, r: Rect, clip: Option<Rect>) -> i32 {
    if kind(t).is_empty() { return BAD; }
    st(|s| {
        let Some(mut j) = s.job(h) else { return BAD };
        let Some(d) = s.dcs.get(h) else { return BAD };
        let place = |r: Rect| d.r(r.l, r.t, r.r, r.b);
        (j.keep, j.rop) = (j.s.bpp == 32 && d.wnd == 0, 13);
        if let Some(c) = clip { j.clip = j.clip.and(&region::Region::of(place(c).at(j.org.0, j.org.1))); }
        let q = place(r);
        if !q.empty() { paint(&j, kind(t), part, state, q.at(j.org.0, j.org.1)); }
        s.done(h, q);
        0
    })
}
/// Quanto posto lasciano i bordi di un pezzo, a sinistra, destra, sopra e sotto.
fn margins(kind: &str, part: i32) -> [i32; 4] {
    match (kind, part) {
        ("button", 1) | ("toolbar", 1..=4) => [4; 4],
        ("button", 4) | ("tab", 9) => [6; 4],
        ("edit" | "combobox" | "listbox", _) => [2; 4],
        ("tab", 1..=8) => [8, 8, 4, 4],
        ("header", 1..=3) => [8, 8, 3, 4],
        ("menu", 8 | 14) => [6, 6, 3, 3],
        ("menu", 11) => [3; 4],
        ("tooltip", 1..=4) => [6, 6, 4, 4],
        _ => [0; 4],
    }
}
/// La misura giusta di un pezzo che ne ha una.
fn natural(kind: &str, part: i32) -> (i32, i32) {
    match (kind, part) {
        ("button", 1) => (20, 20),
        ("button", 2 | 3) | ("treeview", 2 | 4) | ("rebar", 4 | 5) | ("status", 3) => (16, 16),
        ("button", 7) | ("listview", 8 | 9) => (20, 20),
        ("combobox", 1 | 6 | 7) | ("scrollbar", _) => (17, 17),
        ("spin", _) => (17, 11),
        ("trackbar", 3..=8) => (16, 16),
        ("trackbar", 9) | ("toolbar", 5) => (1, 4),
        ("trackbar", 10) | ("toolbar", 6) | ("menu", 15) | ("listview", 7) => (4, 1),
        ("trackbar", _) => (4, 4),
        ("progress", 3..=6) => (6, 8),
        ("header", 4) | ("toolbar", 4 | 7) => (12, 12),
        ("menu", 11 | 12 | 16..=20) => (16, 16),
        ("rebar", 1 | 7) => (6, 20),
        ("rebar", 2 | 8) => (20, 6),
        _ => { let m = margins(kind, part); (m[0] + m[1], m[2] + m[3]) }
    }
}
fn ink(kind: &str, part: i32, state: i32) -> u32 {
    if off(kind, part, state) { GREY } else if kind == "tab" && matches!(state, 3 | 5) { BLUE } else { INK }
}
/// Scrive col colore del pezzo, o con quello chiesto.
unsafe fn write(h: usize, t: *const u16, n: i32, r: &mut Rect, how: u32, c: u32) -> i32 {
    let (fg, bk) = (dc::SetTextColor(h, c), dc::SetBkMode(h, 1));
    text::DrawTextW(h, t, n, r, how);
    dc::SetTextColor(h, fg);
    dc::SetBkMode(h, bk);
    0
}

w! {
    fn IsThemeActive() -> i32 { 1 }
    fn IsAppThemed() -> i32 { 1 }
    fn IsCompositionActive() -> i32 { 0 }
    fn GetThemeAppProperties() -> u32 { 7 }
    fn SetThemeAppProperties(_f: u32) {}
    /// Un elenco di tipi separati da `;`, ognuno anche con il nome di un'app davanti (`Explorer::TreeView`): vale il primo che c'è.
    fn OpenThemeData(_h: Hwnd, list: *const u16) -> usize {
        let list = String::from_utf16_lossy(units(list)).to_lowercase();
        let t = list.split(';').find_map(|c| KINDS.iter().position(|k| k.0 == c.rsplit("::").next().unwrap_or("").trim()));
        t.map_or_else(|| { SetLastError(NONE as u32); 0 }, |i| BASE + 1 + i)
    }
    fn OpenThemeDataForDpi(h: Hwnd, list: *const u16, _dpi: u32) -> usize { OpenThemeData(h, list) }
    fn OpenThemeDataEx(h: Hwnd, list: *const u16, _f: u32) -> usize { OpenThemeData(h, list) }
    fn CloseThemeData(_t: usize) -> i32 { 0 }
    fn GetWindowTheme(_h: Hwnd) -> usize { 0 }
    fn SetWindowTheme(_h: Hwnd, _a: usize, _b: usize) -> i32 { 0 }
    fn SetWindowThemeAttribute(_h: Hwnd, _k: i32, _p: usize, _n: u32) -> i32 { 0 }
    fn EnableThemeDialogTexture(_h: Hwnd, _f: u32) -> i32 { 0 }
    fn IsThemePartDefined(t: usize, part: i32, _s: i32) -> i32 { KINDS.get(t.wrapping_sub(BASE + 1)).is_some_and(|k| (1..=k.1).contains(&part)) as i32 }
    fn IsThemeBackgroundPartiallyTransparent(t: usize, part: i32, _s: i32) -> i32 { !matches!((kind(t), part), ("scrollbar", _) | ("tab" | "rebar" | "header", 10 | 6 | 1..=3) | ("menu", 7 | 9 | 13)) as i32 }

    fn DrawThemeBackground(t: usize, h: usize, part: i32, state: i32, r: *const Rect, clip: *const Rect) -> i32 { show(t, h, part, state, *r, clip.as_ref().copied()) }
    /// `DTBGOPTS`: misura, che cosa vale, zona.
    fn DrawThemeBackgroundEx(t: usize, h: usize, part: i32, state: i32, r: *const Rect, o: *const (u32, u32, Rect)) -> i32 { show(t, h, part, state, *r, o.as_ref().filter(|o| o.1 & 1 != 0).map(|o| o.2)) }
    fn DrawThemeEdge(_t: usize, h: usize, _p: i32, _s: i32, r: *const Rect, edge: u32, f: u32, inner: *mut Rect) -> i32 {
        let mut q = *r;
        look::DrawEdge(h, &mut q, edge, f);
        if !inner.is_null() { *inner = q; }
        0
    }
    /// Dietro a un controllo si vede chi lo contiene: glielo si fa disegnare qui, spostato.
    fn DrawThemeParentBackground(h: Hwnd, d: usize, r: *const Rect) -> i32 {
        let p = wnd::GetParent(h);
        if p == 0 { return 0; }
        let (mut at, mut old) = ((0, 0), (0, 0));
        wnd::MapWindowPoints(h, p, &mut at, 1);
        let n = dc::SaveDC(d);
        if let Some(r) = r.as_ref() { dc::IntersectClipRect(d, r.l, r.t, r.r, r.b); }
        dc::OffsetViewportOrgEx(d, -at.0, -at.1, &mut old);
        msg::send(p, 0x14, d, 0);
        msg::send(p, 0x318, d, 4);
        dc::RestoreDC(d, n);
        0
    }
    // ---- Disegnare a parte e portare tutto insieme (`BufferedPaint`) ----
    fn BufferedPaintInit() -> i32 { 0 }
    fn BufferedPaintUnInit() -> i32 { 0 }
    fn BeginBufferedPaint(to: usize, r: *const Rect, form: u32, p: *const C4<u32, u32, *const Rect, *const u32>, out: *mut usize) -> *mut Aside {
        let r = *r;
        let top = if form == 1 { r.h() } else { -r.h() };
        let head = [40, r.w() as u32, top as u32, if form == 3 { 0x1_0001 } else { 0x20_0001 }, 0, 0, 0, 0, 0, 0, 0, 0xFF_FFFF];
        let mut bits = core::ptr::null_mut();
        let b = dc::CreateDIBSection(to, head.as_ptr() as _, 0, &mut bits, 0, 0);
        if b == 0 { *out = 0; return core::ptr::null_mut(); }
        let d = dc::CreateCompatibleDC(to);
        dc::SelectObject(d, b);
        dc::SelectObject(d, dc::GetCurrentObject(to, 6));
        dc::SetViewportOrgEx(d, -r.l, -r.t, core::ptr::null_mut());
        *out = d;
        Box::into_raw(Box::new(Aside { d, b, to, r, bits, blend: p.as_ref().and_then(|p| p.3.as_ref()).copied() }))
    }
    fn EndBufferedPaint(p: *mut Aside, show: i32) -> i32 {
        if p.is_null() { return BAD; }
        let Aside { d, b, to, r, blend, .. } = *Box::from_raw(p);
        if show != 0 {
            match blend {
                Some(f) => dc::AlphaBlend(to, r.l, r.t, r.w(), r.h(), d, r.l, r.t, r.w(), r.h(), f),
                None => dc::BitBlt(to, r.l, r.t, r.w(), r.h(), d, r.l, r.t, 0xCC_0020),
            };
        }
        dc::DeleteDC(d);
        dc::DeleteObject(b);
        0
    }
    fn GetBufferedPaintDC(p: *const Aside) -> usize { p.as_ref().map_or(0, |p| p.d) }
    fn GetBufferedPaintTargetDC(p: *const Aside) -> usize { p.as_ref().map_or(0, |p| p.to) }
    fn GetBufferedPaintTargetRect(p: *const Aside, o: *mut Rect) -> i32 { p.as_ref().map_or(BAD, |p| { *o = p.r; 0 }) }
    fn GetBufferedPaintBits(p: *const Aside, o: *mut *mut u8, row: *mut i32) -> i32 { p.as_ref().map_or(BAD, |p| { (*o, *row) = (p.bits, p.r.w()); 0 }) }
    fn BufferedPaintClear(p: *const Aside, r: *const Rect) -> i32 { fill(p, r, |_| 0) }
    fn BufferedPaintSetAlpha(p: *const Aside, r: *const Rect, a: u32) -> i32 { fill(p, r, |c| c & 0xFF_FFFF | (a & 255) << 24) }
    // Il passaggio da un aspetto all'altro finisce subito: si disegna solo quello d'arrivo.
    fn BeginBufferedAnimation(_h: Hwnd, to: usize, r: *const Rect, form: u32, p: *const C4<u32, u32, *const Rect, *const u32>, _a: usize, from: *mut usize, out: *mut usize) -> *mut Aside { *from = 0; BeginBufferedPaint(to, r, form, p, out) }
    fn EndBufferedAnimation(p: *mut Aside, show: i32) -> i32 { EndBufferedPaint(p, show) }
    fn BufferedPaintRenderAnimation(_h: Hwnd, _d: usize) -> i32 { 0 }
    fn BufferedPaintStopAllAnimations(_h: Hwnd) -> i32 { 0 }

    fn DrawThemeParentBackgroundEx(h: Hwnd, d: usize, _f: u32, r: *const Rect) -> i32 { DrawThemeParentBackground(h, d, r) }
    fn DrawThemeText(t: usize, h: usize, part: i32, state: i32, s: *const u16, n: i32, how: u32, gray: u32, r: *const Rect) -> i32 {
        write(h, s, n, &mut { *r }, how, draw::swap(if gray & 1 != 0 { GREY } else { ink(kind(t), part, state) }))
    }
    /// `DTTOPTS`: misura, che cosa vale, colore.
    fn DrawThemeTextEx(t: usize, h: usize, part: i32, state: i32, s: *const u16, n: i32, how: u32, r: *mut Rect, o: *const [u32; 3]) -> i32 {
        let own = o.as_ref().filter(|o| o[1] & 1 != 0).map(|o| o[2]);
        write(h, s, n, &mut *r, how | if o.as_ref().is_some_and(|o| o[1] & 0x200 != 0) { 0x400 } else { 0 }, own.unwrap_or(draw::swap(ink(kind(t), part, state))))
    }
    fn GetThemeTextExtent(_t: usize, h: usize, _p: i32, _s: i32, s: *const u16, n: i32, how: u32, r: *const Rect, to: *mut Rect) -> i32 {
        *to = r.as_ref().copied().unwrap_or_default();
        text::DrawTextW(h, s, n, to, how | 0x400);
        0
    }
    fn GetThemeTextMetrics(_t: usize, h: usize, _p: i32, _s: i32, to: *mut u8) -> i32 { text::GetTextMetricsW(h, to); 0 }

    fn GetThemeBackgroundContentRect(t: usize, _h: usize, part: i32, _s: i32, r: *const Rect, to: *mut Rect) -> i32 {
        let m = margins(kind(t), part);
        *to = Rect::new((*r).l + m[0], (*r).t + m[2], (*r).r - m[1], (*r).b - m[3]);
        0
    }
    fn GetThemeBackgroundExtent(t: usize, _h: usize, part: i32, _s: i32, r: *const Rect, to: *mut Rect) -> i32 {
        let m = margins(kind(t), part);
        *to = Rect::new((*r).l - m[0], (*r).t - m[2], (*r).r + m[1], (*r).b + m[3]);
        0
    }
    fn GetThemeBackgroundRegion(_t: usize, _h: usize, _p: i32, _s: i32, r: *const Rect, to: *mut usize) -> i32 { *to = dc::CreateRectRgnIndirect(r); 0 }
    fn HitTestThemeBackground(_t: usize, _h: usize, _p: i32, _s: i32, _f: u32, r: *const Rect, _g: usize, at: (i32, i32), to: *mut u16) -> i32 { *to = (*r).has(at.0, at.1) as u16; 0 }
    /// La misura giusta, o quella del posto se si chiede come verrà disegnato.
    fn GetThemePartSize(t: usize, _h: usize, part: i32, _s: i32, r: *const Rect, what: i32, to: *mut (i32, i32)) -> i32 {
        *to = r.as_ref().filter(|_| what == 2).map_or(natural(kind(t), part), |r| (r.w(), r.h()));
        0
    }
    fn GetThemeMargins(t: usize, _h: usize, part: i32, _s: i32, _p: i32, _r: *const Rect, to: *mut [i32; 4]) -> i32 { *to = margins(kind(t), part); 0 }
    /// Testo, riempimento, bordo: gli altri colori non li abbiamo.
    fn GetThemeColor(t: usize, part: i32, state: i32, what: i32, to: *mut u32) -> i32 {
        let k = kind(t);
        *to = draw::swap(match what {
            3803 => ink(k, part, state),
            3802 | 3821 => if matches!(k, "edit" | "combobox" | "listbox" | "listview" | "treeview" | "menu" | "tooltip") && !off(k, part, state) { PAPER } else { FACE },
            3801 | 3822 | 3804..=3808 => if matches!(k, "edit" | "combobox" | "button") { DARK } else { LINE },
            _ => return NONE,
        });
        0
    }
    fn GetThemeSysColor(_t: usize, i: i32) -> u32 { dc::GetSysColor(i) }
    fn GetThemeSysColorBrush(_t: usize, i: i32) -> usize { dc::GetSysColorBrush(i) }
    fn GetThemeSysSize(_t: usize, i: i32) -> i32 { wnd::GetSystemMetrics(i) }
    fn GetThemeFont(_t: usize, _h: usize, _p: i32, _s: i32, _w: i32, _to: *mut u8) -> i32 { NONE }
    fn GetThemeSysFont(_t: usize, _i: i32, to: *mut u8) -> i32 { dc::GetObjectW(dc::GetStockObject(17), 92, to); 0 }
    /// Il bordo è di un punto; i pezzetti delle barre d'avanzamento, attaccati.
    fn GetThemeInt(_t: usize, _p: i32, _s: i32, what: i32, to: *mut i32) -> i32 { *to = match what { 2403 => 1, 2411 => 6, 2412 => 0, _ => return NONE }; 0 }
    fn GetThemeMetric(t: usize, _h: usize, p: i32, s: i32, what: i32, to: *mut i32) -> i32 { GetThemeInt(t, p, s, what, to) }
    fn GetThemeBool(t: usize, p: i32, s: i32, what: i32, to: *mut i32) -> i32 { *to = if what == 2201 { IsThemeBackgroundPartiallyTransparent(t, p, s) } else { return NONE }; 0 }
    /// Lo sfondo è un disegno a riempimento con il bordo, non un'immagine.
    fn GetThemeEnumValue(_t: usize, _p: i32, _s: i32, what: i32, to: *mut i32) -> i32 { *to = if what == 4001 { 1 } else { return NONE }; 0 }
    fn GetThemePropertyOrigin(_t: usize, _p: i32, _s: i32, _w: i32, to: *mut i32) -> i32 { *to = 4; 0 }
    fn GetThemeTransitionDuration(_t: usize, _p: i32, _a: i32, _b: i32, _w: i32, to: *mut u32) -> i32 { *to = 0; 0 }
    fn GetCurrentThemeName(name: *mut u16, n: i32, color: *mut u16, cn: i32, size: *mut u16, sn: i32) -> i32 {
        for (s, to, n) in [("C:\\Windows\\Resources\\Themes\\Aero\\Aero.msstyles", name, n), ("NormalColor", color, cn), ("NormalSize", size, sn)] {
            copy(&s.encode_utf16().collect::<Vec<_>>(), to, n.max(0) as usize);
        }
        0
    }
}
