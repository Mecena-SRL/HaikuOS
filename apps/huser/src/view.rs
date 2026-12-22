//! `SysListView32`: gli elenchi a colonne, a icone o in fila. Le voci le tiene lui, o le chiede al programma una per volta
//! (`LVS_OWNERDATA`). I nomi delle colonne sono una finestra a parte (`header.rs`).
use crate::common::{custom, give, given, named, notify, packet, rename, thin, Paint, NAMED};
use crate::ctl::*;
use crate::look::*;
use crate::msg::{modal, send, GetKeyState, KillTimer, SetTimer};
use crate::wnd::*;
use crate::*;

/// Com'è messo: 0 icone, 1 colonne, 2 icone piccole, 3 in fila.
const REPORT: u32 = 1;
const LIST: u32 = 3;
const SINGLE: u32 = 4;
const ALWAYS: u32 = 8;
const OWNER: u32 = 0x1000;
const DRAWN: u32 = 0x400;
/// Lo stato di una voce: col contorno, scelta, il numero della figurina (la spunta).
const FOCUS: u32 = 1;
const ON: u32 = 2;
const MARK: u32 = 0xF000;
/// Stile esteso: righe, spunte, scelta su tutta la riga.
const GRID: u32 = 1;
const CHECKS: u32 = 4;
const FULL: u32 = 0x20;
/// `I_IMAGECALLBACK`, `CLR_NONE`
const ASK: i32 = -1;
const NONE: u32 = u32::MAX;
const RENAME: usize = 7;

/// Una casella: il testo (niente: lo dice il programma) e la figura.
#[derive(Clone)]
struct Cell { text: Option<Vec<u16>>, image: i32 }
const EMPTY: Cell = Cell { text: Some(Vec::new()), image: -2 };
struct Row { v: Vec<Cell>, param: isize, indent: i32 }

#[derive(Default)]
struct View {
    rows: Vec<Row>,
    /// Ce n'è uno per voce anche quando le voci le ha il programma; il contorno sta in `cur`.
    state: Vec<u32>,
    cur: i32,
    /// Da dove comincia una scelta con le maiuscole.
    mark: i32,
    off: (i32, i32),
    tall: i32,
    /// Larghezza di una voce in fila, 0 se va misurata; posto di un'icona.
    wide: i32,
    space: (i32, i32),
    /// Immagini grandi, piccole, dello stato.
    images: [usize; 3],
    /// Fondo, testo, fondo del testo.
    colors: [u32; 3],
    head: Hwnd,
    ex: u32,
    asks: u32,
    /// La casella che cambia un nome, e di quale voce.
    edit: (Hwnd, i32),
    /// Le lettere premute per cercare, e quando.
    typed: (Vec<u16>, u64),
    band: Option<Rect>,
    busy: bool,
}

/// `LVITEM`, fino a dove serve.
#[repr(C)]
#[derive(Default)]
struct Item { mask: u32, i: i32, sub: i32, state: u32, which: u32, text: usize, cap: i32, image: i32, param: isize, indent: i32 }

/// Come sono messe le voci adesso: genere, zona sotto i nomi, colonne, misura delle figure.
struct Geo { kind: u32, c: Rect, cols: Vec<(Rect, u32)>, icon: (i32, i32) }

unsafe fn geo(h: Hwnd) -> Geo {
    let (kind, mut c) = (style(h) & 3, area(h));
    let Some((head, icon)) = with(h, |s, x: &mut View| (x.head, s.lists.get(x.images[(kind != 0) as usize]).map_or((0, 0), |l| (l.w, l.h)))) else { return Geo { kind, c, cols: Vec::new(), icon: (0, 0) } };
    let cols = if kind == REPORT { header::cols(head) } else { Vec::new() };
    if kind == REPORT && style(head) & WS_VISIBLE != 0 { c.t += header::TALL; }
    Geo { kind, c, cols, icon }
}

impl View {
    fn n(&self) -> i32 {
        self.state.len() as i32
    }
    fn cell(&self, g: &Geo) -> (i32, i32) {
        match g.kind {
            0 => self.space,
            REPORT => (g.cols.iter().map(|c| c.0.r).max().unwrap_or(0), self.tall),
            _ => (self.wide.max(16), self.tall),
        }
    }
    /// Quante voci prima di andare a capo.
    fn per(&self, g: &Geo) -> i32 {
        let z = self.cell(g);
        match g.kind { REPORT => 1, LIST => g.c.h() / z.1, _ => g.c.w() / z.0 }.max(1)
    }
    fn size(&self, g: &Geo) -> (i32, i32) {
        let (z, per) = (self.cell(g), self.per(g));
        let lines = (self.n() + per - 1) / per;
        if g.kind == LIST { (lines * z.0, 0) } else { (if g.kind == REPORT { z.0 } else { 0 }, lines.saturating_mul(z.1)) }
    }
    fn place(&self, g: &Geo, i: i32) -> Rect {
        let (z, per) = (self.cell(g), self.per(g));
        let (a, b) = (i / per, i % per);
        let (x, y) = if g.kind == LIST { (a, b) } else { (b, a) };
        Rect::size(z.0, z.1).at(x * z.0 - self.off.0, g.c.t + y * z.1 - self.off.1)
    }
    fn at(&self, g: &Geo, p: (i32, i32)) -> Option<i32> {
        let (z, per) = (self.cell(g), self.per(g));
        let (x, y) = (p.0 + self.off.0, p.1 - g.c.t + self.off.1);
        if !g.c.has(p.0, p.1) || x >= z.0 * if g.kind == LIST { i32::MAX / z.0.max(1) } else { per } || z.0 == 0 { return None; }
        let (x, y) = (x / z.0, y / z.1);
        let i = if g.kind == LIST { x * per + y } else { y * per + x };
        (i < self.n() && (g.kind != LIST || y < per)).then_some(i)
    }
    /// Le voci in vista.
    fn seen(&self, g: &Geo) -> core::ops::Range<i32> {
        let (z, per) = (self.cell(g), self.per(g));
        let (a, n) = if g.kind == LIST { (self.off.0 / z.0, g.c.w() / z.0 + 2) } else { (self.off.1 / z.1, g.c.h() / z.1 + 2) };
        (a * per).min(self.n())..((a + n) * per).min(self.n())
    }
    /// I pezzi di una voce: tutta, la spunta, la figura, il nome.
    fn parts(&self, g: &Geo, i: i32) -> [Rect; 4] {
        let r = self.place(g, i);
        let marks = self.images[2] != 0 || self.ex & CHECKS != 0;
        if g.kind == 0 {
            let icon = Rect::size(g.icon.0, g.icon.1).at(r.l + (r.w() - g.icon.0) / 2, r.t + 4);
            return [r, if marks { Rect::size(16, 16).at(icon.l - 18, icon.b - 16) } else { Rect::default() }, icon, Rect { t: icon.b + 4, ..r.grow(-4, 0) }];
        }
        let first = g.cols.first().map_or(r, |c| Rect { l: r.l + c.0.l, r: r.l + c.0.r, ..r });
        let mut l = first.l + 4 + self.rows.get(i as usize).map_or(0, |r| r.indent) * g.icon.0;
        let mut take = |w: i32, h: i32| { let q = Rect::size(w, h).at(l, r.t + (r.h() - h) / 2); if w > 0 { l += w + 4; } q };
        let (mark, icon) = (if marks { take(16, 16) } else { Rect::default() }, take(g.icon.0, g.icon.1));
        [r, mark, icon, Rect { l: l.min(first.r), ..first }]
    }
    fn full(&self, i: i32) -> u32 {
        self.state.get(i as usize).map_or(0, |s| s | (self.cur == i) as u32)
    }
    fn param(&self, i: i32) -> isize {
        self.rows.get(i as usize).map_or(0, |r| r.param)
    }
}

/// `NMLISTVIEW`, e `NMITEMACTIVATE` che è uguale fino a qui.
unsafe fn event(h: Hwnd, code: i32, i: i32, sub: i32, now: u32, old: u32, p: (i32, i32)) -> isize {
    let two = |a: u32, b: u32| a as usize | (b as usize) << 32;
    let param = with(h, |_, x: &mut View| x.param(i)).unwrap_or(0);
    notify(h, code, &[two(i as u32, sub as u32), two(now, old), two(if now != old { 8 } else { 0 }, p.0 as u32), p.1 as u32 as usize, param as usize, 0])
}

/// Un avviso con una voce dentro (`NMLVDISPINFO`): il testo va e viene. Senza testo è un nome lasciato com'era.
unsafe fn info(h: Hwnd, codes: (i32, i32), mask: u32, i: i32, sub: i32, text: Option<&[u16]>) -> (isize, Option<Vec<u16>>, i32) {
    let big = !thin(h);
    let param = with(h, |_, x: &mut View| x.param(i)).unwrap_or(0);
    let mut b = alloc::vec![0u16; 520];
    let room = b.as_mut_ptr() as usize;
    let mut p = packet(h, if big { codes.1 } else { codes.0 }, &[0; 16]);
    let at = p.as_mut_ptr().add(3) as *mut Item;
    at.write(Item { mask, i, sub, param, text: text.map_or(0, |t| { give(t, room, 520, big); room }), cap: 260, image: -2, ..Item::default() });
    let r = send(GetParent(h), 0x4E, p[1], p.as_mut_ptr() as isize);
    (r, given((*at).text, big), (*at).image)
}

/// Testo e figura di una casella, chiesti al programma se li sa solo lui, o se non li ha mai detti.
unsafe fn cell(h: Hwnd, i: i32, sub: i32) -> Cell {
    let own = with(h, |_, x: &mut View| x.rows.get(i as usize).and_then(|r| r.v.get(sub as usize).cloned())).flatten();
    let c = own.unwrap_or(Cell { text: None, image: if sub == 0 { ASK } else { -2 } });
    let mask = c.text.is_none() as u32 | (c.image == ASK) as u32 * 2;
    if mask == 0 {
        return c;
    }
    let (_, t, image) = info(h, (-150, -177), mask, i, sub, Some(&[]));
    Cell { text: Some(c.text.or(t).unwrap_or_default()), image: if c.image == ASK { image } else { c.image } }
}

/// Rimette a posto misure, nomi delle colonne e barre.
unsafe fn lay(h: Hwnd) {
    if with(h, |_, x: &mut View| core::mem::replace(&mut x.busy, true)) != Some(false) {
        return;
    }
    let f = style(h);
    let line = with(h, |s, _: &mut View| { let f = edit::face(s, h); f.asc + f.desc }).unwrap_or(16);
    let mut g = geo(h);
    if f & DRAWN == 0 { with(h, |_, x: &mut View| x.tall = (line + 8).max(if g.kind == 0 { 0 } else { g.icon.1 + 4 })); }
    if g.kind >= 2 && with(h, |_, x: &mut View| x.wide) == Some(0) {
        let n = with(h, |_, x: &mut View| x.n().min(1000)).unwrap_or(0);
        let mut v = Vec::new();
        for i in 0..n { v.push(cell(h, i, 0).text.unwrap_or_default()); }
        let w = sizing(h, |d| v.iter().map(|t| measure(d, t, 0, 0x820).w()).max().unwrap_or(0));
        if n > 0 { with(h, |_, x: &mut View| x.wide = w + 16 + g.icon.0 + if x.ex & CHECKS != 0 || x.images[2] != 0 { 20 } else { 0 }); }
    }
    // Una barra che compare stringe la zona, e la zona stretta può volerne un'altra.
    for _ in 0..2 {
        let Some((z, off, step, bar)) = with(h, |_, x: &mut View| {
            let (z, tall) = (x.size(&g), if g.kind == REPORT { x.tall } else { 1 });
            let end = (z.1 - g.c.h() / tall * tall).max(0);
            x.off = (x.off.0.clamp(0, (z.0 - g.c.w()).max(0)), x.off.1.clamp(0, end) / tall * tall);
            (z, x.off, tall, f & 0x2000 == 0)
        }) else { break };
        if bar {
            let b = |max: i32, page: i32, pos: i32| scroll::Info { size: 28, mask: 7, min: 0, max: (max - 1).max(0), page, pos, track: 0 };
            scroll::set(h, 1, b(z.1 / step, g.c.h() / step, off.1 / step), true);
            scroll::set(h, 0, b(z.0, g.c.w(), off.0), true);
        }
        g = geo(h);
    }
    let Some((head, off)) = with(h, |_, x: &mut View| (x.head, x.off.0)) else { return };
    if head != 0 {
        let r = Rect::size(g.c.w() + off, header::TALL).at(-off, 0);
        if st(|s| s.wnds.get(head).is_some_and(|w| w.r != r)) { SetWindowPos(head, 0, r.l, r.t, r.w(), r.h(), 0x14); }
    }
    with(h, |_, x: &mut View| x.busy = false);
    repaint(h);
}

unsafe fn see(h: Hwnd, i: i32) {
    let g = geo(h);
    with(h, |_, x: &mut View| if i >= 0 && i < x.n() {
        let r = x.place(&g, i);
        if g.kind == LIST {
            let z = x.wide.max(16);
            if r.l < 0 { x.off.0 += r.l } else if r.r > g.c.r { x.off.0 += (r.r - g.c.r + z - 1) / z * z }
        } else if r.t < g.c.t { x.off.1 += r.t - g.c.t } else if r.b > g.c.b {
            let k = if g.kind == REPORT { x.tall } else { 1 };
            x.off.1 += (r.b - g.c.b + k - 1) / k * k;
        }
    });
    lay(h);
}

/// Cambia lo stato della voce `i`: il programma lo sa prima, e può dire di no, e dopo.
unsafe fn set(h: Hwnd, i: i32, new: u32, which: u32) {
    let Some((old, cur)) = with(h, |_, x: &mut View| (i >= 0 && i < x.n()).then(|| (x.full(i), x.cur))).flatten() else { return };
    let now = old & !which | new & which;
    if now == old || event(h, -100, i, 0, now & which, old & which, (0, 0)) != 0 {
        return;
    }
    if now & !old & FOCUS != 0 && cur >= 0 { set(h, cur, 0, FOCUS); }
    if now & !old & ON != 0 && style(h) & SINGLE != 0 { alone(h, i); }
    with(h, |_, x: &mut View| if i < x.n() {
        x.state[i as usize] = now & !FOCUS;
        if now & FOCUS != 0 { x.cur = i } else if x.cur == i { x.cur = -1 }
    });
    repaint(h);
    event(h, -101, i, 0, now & which, old & which, (0, 0));
}
unsafe fn chosen(h: Hwnd) -> Vec<i32> {
    with(h, |_, x: &mut View| x.state.iter().enumerate().filter(|s| s.1 & ON != 0).map(|s| s.0 as i32).collect()).unwrap_or_default()
}
/// Nessun'altra scelta che `i`.
unsafe fn alone(h: Hwnd, i: i32) {
    for k in chosen(h) { if k != i { set(h, k, 0, ON); } }
}
/// La persona va sulla voce `i`: da sola, fino a lì (maiuscole), o senza toccare le altre (Ctrl).
unsafe fn pick(h: Hwnd, i: i32, shift: bool, ctrl: bool) {
    let mark = with(h, |_, x: &mut View| if x.mark < 0 { i } else { x.mark }).unwrap_or(i);
    if shift && style(h) & SINGLE == 0 {
        let (a, b) = (mark.min(i), mark.max(i));
        for k in chosen(h) { if k < a || k > b { set(h, k, 0, ON); } }
        for k in a..=b { set(h, k, ON, ON); }
        set(h, i, FOCUS, FOCUS);
    } else {
        if !ctrl { alone(h, i); }
        set(h, i, if ctrl { FOCUS } else { FOCUS | ON }, if ctrl { FOCUS } else { FOCUS | ON });
        with(h, |_, x: &mut View| x.mark = i);
    }
    see(h, i);
}
/// Accende o spegne la spunta.
unsafe fn check(h: Hwnd, i: i32) {
    let on = with(h, |_, x: &mut View| x.full(i) & MARK == 0x2000) == Some(true);
    set(h, i, if on { 0x1000 } else { 0x2000 }, MARK);
}

/// La voce sotto un punto, che pezzo è (`LVHT_…`) e in che colonna.
unsafe fn hit(h: Hwnd, p: (i32, i32)) -> (i32, u32, i32) {
    let g = geo(h);
    with(h, |_, x: &mut View| {
        let Some(i) = x.at(&g, p) else { return (-1, if p.1 < g.c.t { 8 } else if p.1 >= g.c.b { 0x10 } else if p.0 >= g.c.r { 0x20 } else if p.0 < 0 { 0x40 } else { 1 }, 0) };
        let v = x.parts(&g, i);
        let sub = g.cols.iter().position(|c| (c.0.l..c.0.r).contains(&(p.0 + x.off.0))).unwrap_or(0) as i32;
        let what = if sub > 0 { 4 } else { [(1, 8), (2, 2), (3, 4)].into_iter().find(|&(k, _): &(usize, u32)| v[k].has(p.0, p.1)).map_or(if g.kind == 0 { 1 } else { 4 }, |x| x.1) };
        if what == 1 { (-1, 1, 0) } else { (i, what, sub) }
    }).unwrap_or((-1, 1, 0))
}

/// La prossima voce da `from` che piace a `f`, girando dalla fine all'inizio.
unsafe fn find(h: Hwnd, from: i32, wrap: bool, f: impl Fn(&[u16]) -> bool) -> i32 {
    let n = with(h, |_, x: &mut View| x.n()).unwrap_or(0);
    for k in 0..n {
        let i = from + k;
        if i >= n && !wrap { break; }
        if f(&lower(&cell(h, i.rem_euclid(n), 0).text.unwrap_or_default())) { return i.rem_euclid(n); }
    }
    -1
}

/// Comincia a cambiare il nome della voce `i`.
unsafe fn begin(h: Hwnd, i: i32) -> Hwnd {
    if with(h, |_, x: &mut View| i >= 0 && i < x.n()) != Some(true) {
        return 0;
    }
    SetFocus(h);
    let t = cell(h, i, 0).text.unwrap_or_default();
    if info(h, (-105, -175), 1, i, 0, Some(&t)).0 != 0 {
        return 0;
    }
    see(h, i);
    let g = geo(h);
    let r = with(h, |_, x: &mut View| x.parts(&g, i)[3]).unwrap_or_default();
    let w = sizing(h, |d| measure(d, &t, 0, 0x820).w()) + 40;
    let e = rename(h, Rect { l: r.l - 2, r: (r.l + w).min(g.c.r).max(r.l + 60), t: r.t, b: r.t + with(h, |_, x: &mut View| x.tall).unwrap_or(24) }, &t);
    with(h, |_, x: &mut View| x.edit = (e, i));
    e
}

unsafe fn item(h: Hwnd, p: &Item, i: i32, big: bool) -> bool {
    let t = (p.mask & 1 != 0).then(|| given(p.text, big));
    let ok = with(h, |_, x: &mut View| {
        let r = x.rows.get_mut(i as usize)?;
        if p.mask & 3 != 0 {
            while r.v.len() <= p.sub.clamp(0, 255) as usize { r.v.push(Cell { text: None, image: -2 }); }
            let c = &mut r.v[p.sub.clamp(0, 255) as usize];
            if let Some(t) = t { c.text = t; }
            if p.mask & 2 != 0 { c.image = p.image; }
        }
        if p.mask & 4 != 0 { r.param = p.param; }
        if p.mask & 16 != 0 { r.indent = p.indent; }
        Some(())
    }).flatten().is_some();
    if p.mask & 8 != 0 { set(h, i, p.state, p.which); }
    repaint(h);
    ok
}

unsafe fn insert(h: Hwnd, p: &Item, big: bool) -> i32 {
    let f = style(h);
    if p.sub != 0 || f & OWNER != 0 {
        return -1;
    }
    let mut at = p.i.max(0);
    if f & 0x30 != 0 {
        let k = lower(&given(p.text, big).unwrap_or_default());
        let n = find(h, 0, false, |t| if f & 0x10 != 0 { t > &k[..] } else { t < &k[..] });
        at = if n < 0 { i32::MAX } else { n };
    }
    let at = with(h, |_, x: &mut View| {
        let at = at.min(x.n());
        x.rows.insert(at as usize, Row { v: Vec::from([EMPTY]), param: 0, indent: 0 });
        x.state.insert(at as usize, if x.ex & CHECKS != 0 { 0x1000 } else { 0 });
        if x.cur >= at { x.cur += 1; }
        if x.mark >= at { x.mark += 1; }
        if x.n() == 1 { x.wide = 0; }
        at
    }).unwrap_or(-1);
    item(h, &Item { which: if p.mask & 8 != 0 { p.which } else { 0 }, ..core::ptr::read(p) }, at, big);
    event(h, -102, at, 0, 0, 0, (0, 0));
    lay(h);
    at
}

unsafe fn columns(h: Hwnd) -> Hwnd {
    let head = with(h, |_, x: &mut View| x.head).unwrap_or(0);
    if head != 0 {
        return head;
    }
    let f = style(h);
    // Con i nomi, che si premono, se il programma non dice di no.
    let show = if f & 0x4003 == REPORT { WS_VISIBLE } else { 0 };
    let head = CreateWindowExW(0, wide(b"SysHeader32").as_ptr(), core::ptr::null(), 0x4000_0000 | show | if f & 0x8000 != 0 { 0 } else { 2 }, 0, 0, 0, header::TALL, h, 0, 0, 0);
    send(head, 0x30, send(h, 0x31, 0, 0) as usize, 0);
    with(h, |_, x: &mut View| x.head = head);
    head
}

/// Larga quanto il testo più lungo, e con `named` anche quanto il suo nome.
unsafe fn fit(h: Hwnd, col: usize, name: bool) -> i32 {
    let n = with(h, |_, x: &mut View| x.n().min(5000)).unwrap_or(0);
    let mut v = Vec::new();
    for i in 0..n { v.push(cell(h, i, col as i32).text.unwrap_or_default()); }
    let g = geo(h);
    let more = 16 + if col == 0 { with(h, |_, x: &mut View| if n > 0 { x.parts(&g, 0)[3].l - x.place(&g, 0).l - 4 } else { 0 }).unwrap_or(0) } else { 0 };
    let head = if name { header::text(with(h, |_, x: &mut View| x.head).unwrap_or(0), col) } else { Vec::new() };
    sizing(h, |d| v.iter().map(|t| measure(d, t, 0, 0x820).w() + more).max().unwrap_or(16).max(measure(d, &head, 0, 0x820).w() + 28))
}

unsafe fn draw(h: Hwnd, d: usize, c: Rect) {
    let (g, f) = (geo(h), style(h));
    let Some((seen, colors, images, ex, cur, band)) = with(h, |_, x: &mut View| (if x.cell(&g).0 > 0 { x.seen(&g) } else { 0..0 }, x.colors, x.images, x.ex, x.cur, x.band)) else { return };
    let ink = |c: u32| draw::Ink::Solid(draw::swap(c));
    let ground = |r: Rect, k: u32| { look(d, r, |j, o| j.pen().fill(o, &ink(k))); };
    if colors[0] == NONE { let b = brush(h, 0x138, d); dc::FillRect(d, &c, b); } else { ground(c, colors[0]); }
    let all = custom(h, 1, d, c, 0, 0, 0, (colors[1], colors[2]), 0);
    if all.reply & 4 != 0 {
        return;
    }
    let focus = st(|s| s.focus == h);
    let line = draw::swap(LINE);
    for i in seen {
        let Some((v, state, param)) = with(h, |_, x: &mut View| (x.parts(&g, i), x.full(i), x.param(i))) else { return };
        let r = v[0];
        let on = state & ON != 0 && (focus || f & ALWAYS != 0);
        let how = on as u32 | ((cur == i && focus) as u32) << 4;
        if f & DRAWN != 0 {
            let id = st(|s| s.wnds.get(h).map_or(0, |w| w.id));
            send(GetParent(h), 0x2B, id, &DrawItem { kind: 102, id: id as u32, item: i as u32, action: 1, state: how, hwnd: h, dc: d, r, data: param as usize } as *const DrawItem as isize);
            continue;
        }
        let me = if all.reply & 0x20 != 0 { custom(h, 0x1_0001, d, r, i as usize, how, param, (colors[1], colors[2]), 0) } else { Paint { reply: 0, fg: colors[1], bg: colors[2] } };
        if me.reply & 4 != 0 {
            continue;
        }
        let wide = g.kind == REPORT && ex & FULL != 0;
        let sel = if wide { r.grow(-2, 0) } else if g.kind == 0 { v[3] } else { Rect { l: v[3].l - 4, ..v[3] } };
        let many = if g.kind == REPORT { g.cols.len() } else { 1 };
        let mut paints = Vec::new();
        for k in 0..many {
            let q = if g.kind == REPORT { let c = g.cols[k].0; Rect { l: r.l + c.l, r: r.l + c.r, ..r } } else { r };
            if q.w() <= 0 || q.r <= 0 || q.l >= c.r { continue; }
            let p = if me.reply & 0x20 != 0 { custom(h, 0x3_0001, d, q, i as usize, how, param, (me.fg, me.bg), k as i32) } else { Paint { ..me } };
            if p.bg != NONE && p.bg != colors[0] && !(on && (wide || k == 0)) && p.reply & 4 == 0 { ground(q, p.bg); }
            paints.push((k, q, p));
        }
        if on { look(d, sel, |j, o| slab(&j.pen(), o, 6.0, if focus { 0xDD_E5FB } else { 0xE3_E4E5 }, if focus { 0xDD_E5FB } else { 0xE3_E4E5 }, 0.0)); }
        if cur == i && focus && !on { look(d, sel, |j, o| outline(&j.pen(), o, BLUE)); }
        if state & 8 != 0 { look(d, sel, |j, o| outline(&j.pen(), o, BLUE)); }
        for (k, q, p) in paints {
            if p.reply & 4 != 0 { continue; }
            let c = cell(h, i, k as i32);
            let mut t = if k == 0 { v[3] } else { q.grow(-6, 0) };
            if k == 0 {
                if v[1].w() > 0 {
                    let n = (state & MARK) >> 12;
                    if images[2] != 0 { common::ImageList_Draw(images[2], n as i32 - 1, d, v[1].l, v[1].t, 1); }
                    else if n > 0 { look(d, v[1], |j, o| look::check(j, o, false, How { on: (n == 2) as u8, ..How::default() })); }
                }
                common::ImageList_Draw(images[(g.kind != 0) as usize], c.image, d, v[2].l, v[2].t, 1);
                t.r -= 4;
            } else if ex & 2 != 0 && c.image >= 0 {
                common::ImageList_Draw(images[1], c.image, d, t.l, q.t + (q.h() - g.icon.1) / 2, 1);
                t.l += g.icon.0 + 4;
            }
            dc::SetTextColor(d, if state & 4 != 0 { draw::swap(GREY) } else { p.fg });
            let fmt = g.cols.get(k).map_or(0, |c| c.1 & 3);
            let how = if g.kind == 0 { 0x8811 } else { 0x8824 | [0, 2, 1, 0][fmt as usize] };
            write(d, &c.text.unwrap_or_default(), t, how);
            if p.reply & 0x10 != 0 && me.reply & 0x20 != 0 { custom(h, 0x3_0002, d, q, i as usize, 0, param, (p.fg, p.bg), k as i32); }
        }
        if me.reply & 0x10 != 0 { custom(h, 0x1_0002, d, r, i as usize, how, param, (me.fg, me.bg), 0); }
        if g.kind == REPORT && ex & GRID != 0 {
            ground(Rect { t: r.b - 1, ..r }, line);
            for c in &g.cols { ground(Rect { l: r.l + c.0.r - 1, r: r.l + c.0.r, ..r }, line); }
        }
    }
    if let Some(b) = band { look(d, b, |j, o| outline(&j.pen(), o, BLUE)); }
    if all.reply & 0x10 != 0 { custom(h, 2, d, c, 0, 0, 0, (colors[1], colors[2]), 0); }
}

/// Dal vuoto si tira un riquadro: dentro è scelto.
unsafe fn band(h: Hwnd, from: (i32, i32)) {
    SetCapture(h);
    modal(h, |m| {
        match m {
            Some(m) if m.msg == 0x200 => {
                let p = point(m.l);
                let b = Rect::new(from.0.min(p.0), from.1.min(p.1), from.0.max(p.0), from.1.max(p.1));
                let g = geo(h);
                let v = with(h, |_, x: &mut View| { x.band = Some(b); x.seen(&g).map(|i| { let v = x.parts(&g, i); (i, !v[2].or(&v[3]).and(&b).empty()) }).collect::<Vec<_>>() }).unwrap_or_default();
                for (i, on) in v { set(h, i, if on { ON } else { 0 }, ON); }
                repaint(h);
            }
            Some(m) if m.msg == 0x202 => return false,
            _ => {}
        }
        true
    });
    if GetCapture() == h { ReleaseCapture(); }
    with(h, |_, x: &mut View| x.band = None);
    repaint(h);
}

unsafe fn press(h: Hwnd, m: u32, w: usize, l: isize) {
    let (p, right, twice) = (point(l), m >= 0x204, matches!(m, 0x203 | 0x206));
    let (shift, ctrl) = (w & 4 != 0, w & 8 != 0);
    KillTimer(h, RENAME);
    let (i, what, sub) = hit(h, p);
    let had = GetFocus() == h;
    SetFocus(h);
    // Fuori dal nome una riga si sceglie solo se il programma lo vuole.
    let ex = with(h, |_, x: &mut View| x.ex).unwrap_or(0);
    let i_ = if sub > 0 && ex & FULL == 0 { -1 } else { i };
    let was = with(h, |_, x: &mut View| x.full(i_)).unwrap_or(0);
    let many = style(h) & SINGLE == 0;
    if i_ < 0 {
        if !(shift || ctrl) { alone(h, -1); }
        if many && !right && !twice { band(h, p); }
    } else if what == 8 && ex & CHECKS != 0 && !right {
        check(h, i_);
        if style(h) & SINGLE != 0 || was & ON == 0 { pick(h, i_, false, false); }
    } else if ctrl && !shift && many && !right {
        pick(h, i_, false, true);
        set(h, i_, !was & ON, ON);
    } else if was & ON == 0 || shift || !many {
        pick(h, i_, shift && !right, false);
    } else {
        set(h, i_, FOCUS, FOCUS);
    }
    if !right {
        let mut dragged = false;
        if i_ >= 0 && st(|s| s.keys[1] & 0x80 != 0) {
            SetCapture(h);
            modal(h, |m| {
                match m {
                    Some(m) if m.msg == 0x200 => { let q = point(m.l); dragged = (q.0 - p.0).abs() > 4 || (q.1 - p.1).abs() > 4; !dragged }
                    Some(m) if m.msg == 0x202 => false,
                    _ => true,
                }
            });
            if GetCapture() == h { ReleaseCapture(); }
        }
        if dragged {
            event(h, -109, i_, sub, 0, 0, p);
            return;
        }
        // Una fra tante già scelte resta sola quando si lascia il tasto.
        if i_ >= 0 && was & ON != 0 && !(shift || ctrl) && what != 8 { alone(h, i_); }
        event(h, if twice { -3 } else { -2 }, i, sub, 0, 0, p);
        if twice && i >= 0 { event(h, -114, i, sub, 0, 0, p); }
        // Un altro clic sul nome della voce già scelta, se non diventa un doppio clic, lo cambia.
        if !twice && had && was & 3 == 3 && what == 4 && sub == 0 && style(h) & 0x200 != 0 { SetTimer(h, RENAME, 500, 0); }
    }
}

unsafe fn key(h: Hwnd, w: usize) -> bool {
    let (shift, ctrl) = (GetKeyState(0x10) < 0, GetKeyState(0x11) < 0);
    let g = geo(h);
    let Some((cur, n, per, page)) = with(h, |_, x: &mut View| { let z = x.cell(&g); (x.cur, x.n(), x.per(&g), if g.kind == LIST { x.per(&g) * (g.c.w() / z.0).max(1) } else { x.per(&g) * (g.c.h() / z.1 - 1).max(1) }) }) else { return false };
    // Quanto spostano le quattro frecce.
    let step = match g.kind { REPORT => [0, -1, 0, 1], LIST => [-per, -1, per, 1], _ => [-1, -per, 1, per] };
    let to = match w {
        0x25 | 0x27 if g.kind == REPORT => { send(h, 0x114, (w == 0x27) as usize, 0); return true }
        0x25..=0x28 => cur + step[w - 0x25],
        0x21 => cur - page,
        0x22 => cur + page,
        0x24 => 0,
        0x23 => n - 1,
        0x20 if with(h, |_, x: &mut View| x.ex & CHECKS != 0 && x.typed.0.is_empty()) == Some(true) => { check(h, cur); return true }
        0x20 if ctrl => { let on = with(h, |_, x: &mut View| x.full(cur)).unwrap_or(0) & ON; set(h, cur, !on & ON, ON); return true }
        0x0D => { notify(h, -4, &[]); if cur >= 0 { event(h, -114, cur, 0, 0, 0, (0, 0)); } return true }
        0x71 if style(h) & 0x200 != 0 => { begin(h, cur); return true }
        _ => return false,
    };
    let to = if matches!(w, 0x25..=0x28) && !(0..n).contains(&to) { cur } else { to.clamp(0, (n - 1).max(0)) };
    if n > 0 { pick(h, to.max(0), shift, ctrl && !shift); }
    true
}

/// Toglie la voce `i`; `-1` tutte. Il programma lo sa prima: di solito libera i suoi dati.
unsafe fn remove(h: Hwnd, i: i32) -> bool {
    let n = with(h, |_, x: &mut View| x.n()).unwrap_or(0);
    if i >= n || i < -1 {
        return false;
    }
    if i >= 0 { event(h, -103, i, 0, 0, 0, (0, 0)); } else if n > 0 && event(h, -104, -1, 0, 0, 0, (0, 0)) == 0 && style(h) & OWNER == 0 {
        for k in 0..n { event(h, -103, k, 0, 0, 0, (0, 0)); }
    }
    with(h, |_, x: &mut View| if i < 0 {
        (x.rows, x.state, x.cur, x.mark, x.off, x.wide) = (Vec::new(), Vec::new(), -1, -1, (0, 0), 0);
    } else {
        if (i as usize) < x.rows.len() { x.rows.remove(i as usize); }
        x.state.remove(i as usize);
        let last = x.n() - 1;
        for k in [&mut x.cur, &mut x.mark] { if *k > i { *k -= 1 } *k = (*k).min(last); }
    });
    lay(h);
    true
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let get = |f: &dyn Fn(&mut View) -> isize| with(h, |_, x: &mut View| f(x)).unwrap_or(0);
    let i = w as i32;
    // I numeri coi testi larghi diventano quelli coi testi stretti.
    let (m, big) = match [(0x104B, 0x1005), (0x104C, 0x1006), (0x104D, 0x1007), (0x1053, 0x100D), (0x1057, 0x1011), (0x105F, 0x1019), (0x1060, 0x101A), (0x1061, 0x101B), (0x1073, 0x102D), (0x1074, 0x102E), (0x1076, 0x1017)].into_iter().find(|x| x.0 == m) { Some(x) => (x.1, true), None => (m, false) };
    match m {
        0x81 => {
            born(h, View { cur: -1, mark: -1, tall: 24, space: (75, 75), colors: [dc::GetSysColor(5), dc::GetSysColor(8), dc::GetSysColor(5)], ..View::default() });
            st(|s| if let Some(w) = s.wnds.get_mut(h) { w.style |= WS_CLIPCHILDREN });
            return base(h, m, w, l);
        }
        1 => {
            if style(h) & 3 == REPORT { columns(h); }
            if style(h) & DRAWN != 0 {
                let id = st(|s| s.wnds.get(h).map_or(0, |w| w.id));
                let mut q = [102, id as u32, 0, 0, 24, 0, 0, 0];
                send(GetParent(h), 0x2C, id, q.as_mut_ptr() as isize);
                get(&|x| { x.tall = (q[4] as i32).clamp(8, 512); 0 });
            }
            lay(h);
        }
        2 => { remove(h, -1); }
        5 => lay(h),
        0x30 => { base(h, m, w, l); let head = get(&|x| { x.wide = 0; x.head as isize }) as usize; if head != 0 { send(head, m, w, l); } lay(h) }
        0xB => { base(h, m, w, l); if w != 0 { lay(h); } }
        // Uno stile nuovo: per esempio da colonne a icone.
        0x7D => {
            if style(h) & 3 == REPORT { columns(h); }
            let head = get(&|x| x.head as isize) as usize;
            if head != 0 { ShowWindow(head, if style(h) & 0x4003 == REPORT { 5 } else { 0 }); }
            get(&|x| { x.off = (0, 0); x.wide = 0; 0 });
            lay(h);
        }
        0x87 => return 0x81,
        7 | 8 => {
            if m == 7 && get(&|x| (x.cur < 0 && x.n() > 0) as isize) != 0 { set(h, 0, FOCUS, FOCUS); }
            repaint(h);
            notify(h, -(m as i32), &[]);
        }
        0xF | 0x318 => painting(h, w, |d, c| draw(h, d, c)),
        // I nomi delle colonne: una premuta mette in ordine, una tirata sposta le altre. Il programma li sente anche lui.
        0x4E => {
            let p = l as *const usize;
            let (from, code, col) = (*p, *p.add(2) as i32, *p.add(3) as u32);
            if get(&|x| (x.head == from) as isize) != 0 {
                match code {
                    -301 | -321 => lay(h),
                    -302 | -322 => { event(h, -108, -1, col as i32, 0, 0, (0, 0)); }
                    -305 | -325 => { header::widen(from, col as usize, fit(h, col as usize, false)); }
                    _ => {}
                }
            }
            return send(GetParent(h), 0x4E, w, l);
        }
        NAMED => {
            let (e, i) = with(h, |_, x: &mut View| core::mem::take(&mut x.edit)).unwrap_or_default();
            if e != 0 {
                let t = named(e);
                let t = (w != 0).then_some(&t[..]);
                if info(h, (-106, -176), 1, i, 0, t).0 != 0 {
                    if let Some(t) = t { with(h, |_, x: &mut View| if let Some(c) = x.rows.get_mut(i as usize).and_then(|r| r.v.first_mut()).filter(|c| c.text.is_some()) { c.text = Some(t.to_vec()) }); }
                }
                repaint(h);
            }
        }
        0x113 if w == RENAME => { KillTimer(h, RENAME); begin(h, get(&|x| x.cur as isize) as i32); }
        0x201 | 0x203 | 0x204 | 0x206 => press(h, m, w, l),
        0x205 => { let (i, _, sub) = hit(h, point(l)); if event(h, -5, i, sub, 0, 0, point(l)) == 0 { return base(h, m, w, l); } }
        0x100 => {
            if notify(h, -155, &[w & 0xFFFF]) != 0 { return 0; }
            if !key(h, w) { return base(h, m, w, l); }
        }
        // Le lettere cercano la voce che comincia così; la stessa premuta più volte passa alla prossima.
        0x102 if w >= 32 => {
            let now = GetTickCount64();
            let Some((t, cur)) = with(h, |_, x: &mut View| {
                if now - x.typed.1 > 1000 { x.typed.0.clear(); }
                if w == 32 && x.typed.0.is_empty() { return None; }
                x.typed.0.push(w as u16);
                x.typed.1 = now;
                Some((lower(&x.typed.0), x.cur))
            }).flatten() else { return 0 };
            let same = t.iter().all(|c| *c == t[0]);
            let to = find(h, cur.max(0) + (same && cur >= 0) as i32, true, |x| x.starts_with(if same { &t[..1] } else { &t }));
            if to >= 0 { pick(h, to, false, false); }
        }
        0x20A => { send(h, 0x1014, 0, -(i >> 16) as isize * 3 * get(&|x| x.tall as isize) / 120); }
        0x114 | 0x115 => {
            let v = (m & 1) as i32;
            let mut p = scroll::Info { size: 28, mask: 23, min: 0, max: 0, page: 0, pos: 0, track: 0 };
            scroll::GetScrollInfo(h, v, &mut p);
            let kind = style(h) & 3;
            let (one, unit) = if v == 1 { if kind == REPORT { (1, get(&|x| x.tall as isize) as i32) } else { (24, 1) } } else { (if kind == LIST { get(&|x| x.wide as isize) as i32 } else { 16 }, 1) };
            let to = match w & 0xFFFF { 0 => p.pos - one, 1 => p.pos + one, 2 => p.pos - p.page, 3 => p.pos + p.page, 4 | 5 => p.track, 6 => 0, 7 => p.max, _ => p.pos };
            get(&|x| { if v == 1 { x.off.1 = to.max(0).saturating_mul(unit) } else { x.off.0 = to } 0 });
            lay(h);
        }
        // Colori: fondo, testo, fondo del testo.
        0x1000 | 0x1023 | 0x1025 => return get(&|x| x.colors[(m as usize & 0x7F).saturating_sub(0x21) / 2] as isize),
        0x1001 | 0x1024 | 0x1026 => { get(&|x| { x.colors[(m as usize & 0x7F).saturating_sub(0x22) / 2] = l as u32; 0 }); repaint(h); return 1 }
        0x1002 => return get(&|x| x.images.get(w).map_or(0, |&i| i as isize)),
        0x1003 => {
            let old = get(&|x| x.images.get_mut(w).map_or(0, |i| core::mem::replace(i, l as usize) as isize));
            if w == 0 { let z = st(|s| s.lists.get(l as usize).map_or((32, 32), |i| (i.w, i.h))); get(&|x| { x.space = (z.0 + 43, z.1 + 43); 0 }); }
            get(&|x| { x.wide = 0; 0 });
            lay(h);
            return old;
        }
        // Voci.
        0x1004 => return get(&|x| x.n() as isize),
        0x1005 => {
            let p = &mut *(l as *mut Item);
            if get(&|x| (p.i >= 0 && p.i < x.n()) as isize) == 0 { return 0; }
            if p.mask & 3 != 0 {
                let c = cell(h, p.i, p.sub);
                if p.mask & 1 != 0 { give(&c.text.unwrap_or_default(), p.text, p.cap.max(0) as usize, big); }
                if p.mask & 2 != 0 { p.image = c.image; }
            }
            if p.mask & 8 != 0 { p.state = get(&|x| x.full(p.i) as isize) as u32 & p.which; }
            if p.mask & 4 != 0 { p.param = get(&|x| x.param(p.i)); }
            if p.mask & 16 != 0 { p.indent = get(&|x| x.rows.get(p.i as usize).map_or(0, |r| r.indent as isize)) as i32; }
            return 1;
        }
        0x1006 => { let p = &*(l as *const Item); return item(h, p, p.i, big) as isize }
        0x1007 => return insert(h, &*(l as *const Item), big) as isize,
        0x1008 => return remove(h, i.max(-2)) as isize * (i >= 0) as isize,
        0x1009 => return remove(h, -1) as isize,
        0x100A => return get(&|x| x.asks as isize),
        0x100B => { get(&|x| { x.asks = w as u32; 0 }); return 1 }
        // La prossima voce con uno stato, da `w` in giù, o nella direzione che si dice.
        0x100C => {
            let g = geo(h);
            return with(h, |_, x: &mut View| {
                let (n, per, f) = (x.n(), x.per(&g), l as u32);
                let step = match f >> 8 & 15 { 1 => if g.kind == LIST { -1 } else { -per }, 2 => if g.kind == LIST { 1 } else { per }, 4 => if g.kind == LIST { -per } else { -1 }, 8 => if g.kind == LIST { per } else { 1 }, _ => 1 };
                let mut k = i.max(-1) + step;
                while (0..n).contains(&k) { if x.full(k) & f & 15 == f & 15 { return k as isize; } k += step; }
                -1
            }).unwrap_or(-1);
        }
        0x100D => {
            let p = l as *const usize;
            let (f, param) = (*p as u32, *p.add(2) as isize);
            if f & 1 != 0 { return with(h, |_, x: &mut View| (i + 1..x.n()).find(|&k| x.param(k) == param)).flatten().map_or(-1, |k| k as isize); }
            let t = lower(&given(*p.add(1), big).unwrap_or_default());
            return find(h, i + 1, f & 0x20 != 0, |x| if f & 12 != 0 { x.starts_with(&t) } else { x == t }) as isize;
        }
        0x100E | 0x1038 => {
            let r = &mut *(l as *mut Rect);
            let (code, sub) = (r.l, if m == 0x1038 { r.t } else { 0 });
            let g = geo(h);
            return with(h, |_, x: &mut View| {
                if i < 0 || i >= x.n() { return 0; }
                let v = x.parts(&g, i);
                *r = match code {
                    _ if sub > 0 => g.cols.get(sub as usize).map_or(v[0], |c| Rect { l: v[0].l + c.0.l, r: v[0].l + c.0.r, ..v[0] }),
                    1 => v[2],
                    2 => v[3],
                    3 if g.kind == REPORT => Rect { l: v[2].l, ..v[3] },
                    _ => v[0],
                };
                1
            }).unwrap_or(0);
        }
        0x1010 => { let g = geo(h); return with(h, |_, x: &mut View| { let r = x.place(&g, i); *(l as *mut (i32, i32)) = (r.l + x.off.0, r.t + x.off.1); 1 }).unwrap_or(0) }
        0x100F | 0x1031 => return 1,
        0x1011 => { let t = given(l as usize, big).unwrap_or_default(); return sizing(h, |d| measure(d, &t, 0, 0x820).w()) as isize }
        // `LVHITTESTINFO`
        0x1012 | 0x1039 => {
            let p = &mut *(l as *mut (i32, i32, u32, i32, i32));
            let (i, what, sub) = hit(h, (p.0, p.1));
            let miss = m == 0x1012 && sub > 0 && get(&|x| (x.ex & FULL) as isize) == 0;
            (p.2, p.3) = if miss { (1, -1) } else { (what, i) };
            if m == 0x1039 { p.4 = sub; }
            return p.3 as isize;
        }
        0x1013 => { see(h, i); return 1 }
        0x1014 => { get(&|x| { x.off.0 += w as i32; let k = l as i32; x.off.1 += if k > 0 { (k + x.tall - 1) / x.tall * x.tall } else { k / x.tall * x.tall - if k % x.tall != 0 { x.tall } else { 0 } }; 0 }); lay(h); return 1 }
        0x1015 | 0x102A => { repaint(h); return 1 }
        0x1016 => { lay(h); return 1 }
        0x1017 => return if i < 0 { let e = get(&|x| x.edit.0 as isize) as usize; if e != 0 { send(h, NAMED, 0, 0); } 0 } else { begin(h, i) as isize },
        0x1018 => return get(&|x| x.edit.0 as isize),
        // Colonne: `LVCOLUMN` diventa `HDITEM`.
        0x1019 | 0x101A | 0x101B => {
            #[repr(C)]
            struct Col { mask: u32, fmt: u32, w: i32, text: usize, cap: i32, sub: i32, image: i32, order: i32 }
            let c = &mut *(l as *mut Col);
            let mask = [(1, 4), (2, 1), (4, 2), (0x10, 0x20), (0x20, 0x80)].iter().filter(|x| c.mask & x.0 != 0).map(|x| x.1).sum::<u32>();
            let mut q = header::Item { mask, w: c.w, text: c.text, cap: c.cap, fmt: c.fmt | 0x4000, image: c.image, order: c.order, ..header::Item::default() };
            let head = columns(h);
            let r = send(head, if m == 0x101B { 0x1201 } else if m == 0x101A { 0x1204 } else { 0x1203 } + if big { if m == 0x101B { 9 } else { 8 } } else { 0 }, w, &mut q as *mut header::Item as isize);
            if m == 0x1019 { if c.mask & 1 != 0 { c.fmt = q.fmt & !0x4000; } if c.mask & 2 != 0 { c.w = q.w; } if c.mask & 0x10 != 0 { c.image = q.image; } if c.mask & 0x20 != 0 { c.order = q.order; } return r; }
            if m == 0x101B { let at = r as usize; with(h, |_, x: &mut View| if at > 0 { x.rows.iter_mut().filter(|r| r.v.len() > at).for_each(|r| r.v.insert(at, EMPTY)) }); }
            lay(h);
            return r;
        }
        0x101C => { let r = send(get(&|x| x.head as isize) as usize, 0x1202, w, 0); if r != 0 { with(h, |_, x: &mut View| x.rows.iter_mut().filter(|r| r.v.len() > w.max(1)).for_each(|r| _ = r.v.remove(w))); } lay(h); return r }
        0x101D => return if style(h) & 3 == REPORT { header::cols(get(&|x| x.head as isize) as usize).get(w).map_or(0, |c| c.0.w() as isize) } else { get(&|x| x.wide as isize) },
        0x101E => {
            let to = l as i16 as i32;
            if style(h) & 3 != REPORT { get(&|x| { x.wide = to.max(0); 0 }); lay(h); return 1; }
            let head = get(&|x| x.head as isize) as usize;
            // Da sola: quanto serve; l'ultima, fino al bordo.
            let to = match to {
                -1 => fit(h, w, false),
                -2 => { let (v, c) = (header::cols(head), geo(h).c); let rest = v.iter().enumerate().filter(|x| x.0 != w).map(|x| x.1 .0.w()).sum::<i32>(); fit(h, w, true).max(if w + 1 == v.len() { c.w() - rest } else { 0 }) }
                n => n,
            };
            let ok = header::widen(head, w, to);
            lay(h);
            return ok as isize;
        }
        0x101F => return get(&|x| x.head as isize),
        0x1022 => { let g = geo(h); let z = with(h, |_, x: &mut View| (x.size(&g), x.off)).unwrap_or_default(); *(l as *mut Rect) = Rect::size(z.0 .0.max(g.c.w()), z.0 .1).at(-z.1 .0, g.c.t - z.1 .1); return 1 }
        0x1027 => return get(&|x| if x.tall > 0 && x.off.1 > 0 { (x.off.1 / x.tall) as isize } else { 0 }),
        0x1028 => { let g = geo(h); return with(h, |_, x: &mut View| match g.kind { REPORT => g.c.h() / x.tall, LIST => x.per(&g) * (g.c.w() / x.wide.max(16)), _ => x.n() }).unwrap_or(0) as isize }
        0x1029 => { *(l as *mut (i32, i32)) = with(h, |_, x: &mut View| x.off).unwrap_or_default(); return 1 }
        0x102B => {
            let p = &*(l as *const Item);
            if i >= 0 { set(h, i, p.state, p.which); return 1; }
            if style(h) & OWNER != 0 {
                // Tutte insieme, con un avviso solo.
                get(&|x| { x.state.iter_mut().for_each(|s| *s = *s & !p.which | p.state & p.which & !FOCUS); 0 });
                event(h, -101, -1, 0, p.state & p.which, !p.state & p.which, (0, 0));
                repaint(h);
            } else {
                for k in 0..get(&|x| x.n() as isize) as i32 { set(h, k, p.state, p.which); }
            }
            return 1;
        }
        0x102C => return get(&|x| x.full(i) as isize & l),
        0x102D => { let p = &*(l as *const Item); return give(&cell(h, i, p.sub).text.unwrap_or_default(), p.text, p.cap.max(0) as usize, big) as isize }
        0x102E => { let p = &*(l as *const Item); return item(h, &Item { mask: 1, sub: p.sub, text: p.text, ..Item::default() }, i, big) as isize }
        0x102F => {
            if style(h) & OWNER != 0 {
                get(&|x| { x.state.resize(w.min(100_000_000), 0); x.cur = x.cur.min(x.n() - 1); x.mark = x.mark.min(x.n() - 1); 0 });
                lay(h);
            }
            return 1;
        }
        // Le mette in ordine con la funzione del programma, che riceve i suoi dati o le posizioni.
        0x1030 | 0x1051 => {
            let f: unsafe extern "system" fn(isize, isize, isize) -> i32 = core::mem::transmute(l);
            let v: Vec<isize> = with(h, |_, x: &mut View| if m == 0x1030 { x.rows.iter().map(|r| r.param).collect() } else { (0..x.n() as isize).collect() }).unwrap_or_default();
            let to = common::order(v.len(), |a, b| f(v[a], v[b], w as isize) > 0);
            with(h, |_, x: &mut View| if x.rows.len() == to.len() {
                let mut rows: Vec<Option<Row>> = core::mem::take(&mut x.rows).into_iter().map(Some).collect();
                x.rows = to.iter().filter_map(|&i| rows[i].take()).collect();
                x.state = to.iter().map(|&i| x.state[i]).collect();
                for k in [&mut x.cur, &mut x.mark] { *k = to.iter().position(|&i| i as i32 == *k).map_or(-1, |i| i as i32); }
            });
            repaint(h);
            return 1;
        }
        0x1032 => return get(&|x| x.state.iter().filter(|s| *s & ON != 0).count() as isize),
        0x1033 | 0x1035 => {
            let old = get(&|x| (x.space.0 | x.space.1 << 16) as isize);
            if m == 0x1035 { let p = point(l); get(&|x| { if p.0 > 0 { x.space.0 = p.0 } if p.1 > 0 { x.space.1 = p.1 } 0 }); lay(h); }
            return old;
        }
        0x1036 => {
            let old = get(&|x| {
                let old = x.ex;
                x.ex = if w == 0 { l as u32 } else { old & !(w as u32) | l as u32 & w as u32 };
                if x.ex & !old & CHECKS != 0 { x.state.iter_mut().for_each(|s| *s = *s & !MARK | 0x1000); }
                old as isize
            });
            lay(h);
            return old;
        }
        0x1037 => return get(&|x| x.ex as isize),
        0x103A => { let r = send(columns(h), 0x1212, w, l); lay(h); return r }
        0x103B => return send(columns(h), 0x1211, w, l),
        0x1040 => { let g = geo(h); return with(h, |_, x: &mut View| (x.cell(&g).0 & 0xFFFF | (if i < 0 { x.n() } else { i }).saturating_mul(x.tall).saturating_add(g.c.t).min(0xFFFF) << 16) as isize).unwrap_or(0) }
        0x1042 => return get(&|x| x.mark as isize),
        0x1043 => return get(&|x| core::mem::replace(&mut x.mark, l as i32) as isize),
        0x108E => { let k = [0, 1, 2, 3, 0][w.min(4)]; SetWindowLongPtrW(h, -16, (style(h) & !3 | k) as isize); return 1 }
        0x108F => return (style(h) & 3) as isize,
        _ => return base(h, m, w, l),
    }
    0
}
