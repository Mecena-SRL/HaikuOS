//! La casella di testo di Windows (`EDIT`), a una riga o a molte. Il testo resta com'è, con i suoi `\r\n`; `rows` dice
//! dove comincia ogni riga sullo schermo, e a ogni modifica si rifà solo da lì in giù.
use crate::ctl::*;
use crate::font::Face;
use crate::look::*;
use crate::msg::send;
use crate::wnd::*;
use crate::*;

const MULTI: u32 = 4;
const UPPER: u32 = 8;
const LOWER: u32 = 0x10;
const HSCROLL: u32 = 0x80;
const KEEP: u32 = 0x100;
const READONLY: u32 = 0x800;
const RETURN: u32 = 0x1000;
const NUMBER: u32 = 0x2000;

#[derive(Default)]
pub struct Edit {
    pub t: Vec<u16>,
    rows: Vec<usize>,
    /// Dove è cominciata la selezione, e dov'è il cursore.
    from: usize,
    at: usize,
    /// Prima riga in vista, e punti usciti a sinistra.
    top: usize,
    left: i32,
    /// L'ultima modifica: dove, quanto è lungo adesso, che cosa c'era.
    undo: Option<(usize, usize, Vec<u16>)>,
    /// Si sta scrivendo di seguito: le lettere si annullano insieme.
    typing: bool,
    pub limit: usize,
    dirty: bool,
    /// Il segno al posto delle lettere, o 0.
    pass: u16,
    tab: i32,
    margin: (i32, i32),
    /// `EM_SETRECT`
    rect: Option<Rect>,
    cue: Vec<u16>,
    /// La colonna da tenere andando su e giù.
    goal: Option<i32>,
    /// La riga più larga, se non si va a capo.
    wide: i32,
    held: bool,
    /// `EM_GETHANDLE`
    handle: usize,
    /// Il menu a tendina che la contiene.
    pub combo: Hwnd,
    /// È una `RichEdit` (`rich.rs`).
    pub rich: Option<rich::Rich>,
}

/// Il carattere di un controllo.
pub fn face(s: &mut State, h: Hwnd) -> Face {
    let f = s.wnds.get(h).map_or(0, |w| w.font);
    let std = dc::stock(s, 13);
    match s.gdi.get(f).or(s.gdi.get(std)) {
        Some(dc::Gdi::Font(f, _)) => *f,
        _ => s.fonts.choose(&[], -13, 400, 0),
    }
}

/// Quello che serve per misurare: carattere, stile, zona del testo.
struct View {
    f: Face,
    st: u32,
    r: Rect,
    /// Le righe lunghe vanno a capo.
    wrap: bool,
}

pub fn is_word(c: u16) -> bool {
    char::from_u32(c as u32).is_none_or(|c| c.is_alphanumeric() || c == '_')
}

impl Edit {
    fn view(&self, s: &mut State, h: Hwnd) -> View {
        let f = face(s, h);
        let (st, c) = s.wnds.get(h).map_or((0, Rect::default()), |w| (w.style, w.client()));
        let mut r = self.rect.filter(|_| st & MULTI != 0).unwrap_or(Rect::new(3 + self.margin.0, 1, c.w() - 3 - self.margin.1, c.h()));
        let line = f.asc + f.desc;
        if st & MULTI == 0 {
            // Una riga sola sta in mezzo.
            r = Rect::size(r.w(), line).at(r.l, ((c.h() - line) / 2).max(0));
        }
        let wrap = st & MULTI != 0 && self.rich.as_ref().map_or(st & (HSCROLL | WS_HSCROLL) == 0, |r| r.wrap);
        View { f, st, wrap, r: Rect { r: r.r.max(r.l + 1), ..r } }
    }
    /// La fine di una riga, senza l'a capo.
    fn end(&self, row: usize) -> usize {
        let (a, mut b) = (self.rows[row], self.rows.get(row + 1).copied().unwrap_or(self.t.len()));
        if row + 1 < self.rows.len() && b > a && self.t[b - 1] == 10 {
            b -= 1;
            if b > a && self.t[b - 1] == 13 { b -= 1; }
        }
        b
    }
    fn row(&self, at: usize) -> usize {
        self.rows.partition_point(|&r| r <= at).max(1) - 1
    }
    /// Quanto avanza la lettera in `i`, che comincia a `x` dall'inizio della riga.
    fn adv(&self, s: &mut State, v: &View, i: usize, x: i32) -> i32 {
        match self.t[i] {
            _ if self.pass != 0 => s.fonts.adv(&v.f, self.pass as u32),
            9 => { let t = if self.tab > 0 { self.tab } else { 8 * s.fonts.average(&v.f) }.max(1); t - x % t }
            c if c < 32 => 0,
            c @ 0xD800..0xDC00 => { let l = self.t.get(i + 1).map_or(0, |&l| l as u32 & 0x3FF); s.fonts.adv(&v.f, 0x1_0000 + ((c as u32 & 0x3FF) << 10) + l) }
            0xDC00..0xE000 => 0,
            c => s.fonts.adv(&v.f, c as u32),
        }
    }
    fn x(&self, s: &mut State, v: &View, a: usize, b: usize) -> i32 {
        (a..b).fold(0, |x, i| x + self.adv(s, v, i, x))
    }
    /// Dove comincia una riga che non è larga come la zona: al centro o a destra.
    fn shift(&self, s: &mut State, v: &View, row: usize) -> i32 {
        if v.st & 3 == 0 {
            return 0;
        }
        let w = v.r.w() - self.x(s, v, self.rows[row], self.end(row));
        (if v.st & 3 == 1 { w / 2 } else { w - 1 }).max(0)
    }
    /// La lettera più vicina a `x` (dall'inizio del testo) in una riga.
    fn near(&self, s: &mut State, v: &View, row: usize, x: i32) -> usize {
        let (a, b) = (self.rows[row], self.end(row));
        let (mut p, x) = (0, x - self.shift(s, v, row));
        for i in a..b {
            let w = self.adv(s, v, i, p);
            if x < p + w / 2 && w > 0 {
                return i;
            }
            p += w;
        }
        // In fondo a una riga spezzata si resta su quella riga.
        if row + 1 < self.rows.len() && b == self.rows[row + 1] && b > a { b - 1 } else { b }
    }
    /// L'inizio della riga dopo quella che comincia in `a`.
    fn next(&self, s: &mut State, v: &View, a: usize) -> Option<usize> {
        if v.st & MULTI == 0 {
            return None;
        }
        if !v.wrap {
            return self.t[a..].iter().position(|&c| c == 10).map(|i| a + i + 1);
        }
        let (mut x, mut gap) = (0, None);
        for i in a..self.t.len() {
            let c = self.t[i];
            if c == 10 {
                return Some(i + 1);
            }
            let w = self.adv(s, v, i, x);
            if x + w > v.r.w() && i > a && c != 32 && c != 13 {
                return Some(gap.unwrap_or(i));
            }
            if c == 32 || c == 9 {
                gap = Some(i + 1);
            }
            x += w;
        }
        None
    }
    /// Rifà le righe dopo che in `at` `del` lettere sono diventate `ins`.
    fn flow(&mut self, s: &mut State, v: &View, at: usize, del: usize, ins: usize) {
        let old = core::mem::take(&mut self.rows);
        // La parola nuova può stare in fondo alla riga prima.
        let keep = old.partition_point(|&r| r <= at).saturating_sub(1).max(1).min(old.len());
        self.rows = old[..keep].to_vec();
        if self.rows.is_empty() { self.rows.push(0); }
        while let Some(n) = self.next(s, v, self.rows[self.rows.len() - 1]) {
            if n > at + ins {
                if let Ok(i) = old.binary_search(&(n + del - ins)) {
                    self.rows.extend(old[i..].iter().map(|r| r + ins - del));
                    break;
                }
            }
            self.rows.push(n);
        }
        if v.st & MULTI != 0 && !v.wrap {
            let all = ins == self.t.len();
            let rows = if all { 0..self.rows.len() } else { self.row(at)..self.row(at + ins) + 1 };
            let w = rows.map(|r| self.x(s, v, self.rows[r], self.end(r))).max().unwrap_or(0);
            self.wide = if all { w } else { w.max(self.wide) };
        }
        self.top = self.top.min(self.rows.len() - 1);
    }
    pub fn sel(&self) -> (usize, usize) {
        (self.from.min(self.at), self.from.max(self.at))
    }
    /// Un passo di una lettera, senza fermarsi in mezzo a `\r\n` o a una lettera doppia.
    fn step(&self, at: usize, on: bool) -> usize {
        let t = &self.t;
        let two = |i: usize| i + 1 < t.len() && (t[i] == 13 && t[i + 1] == 10 || (0xD800..0xDC00).contains(&t[i]));
        if on { (at + 1 + two(at) as usize).min(t.len()) } else { at.saturating_sub(1 + (at > 1 && two(at - 2)) as usize) }
    }
    fn word(&self, mut at: usize, on: bool) -> usize {
        if on {
            while at < self.t.len() && is_word(self.t[at]) { at += 1; }
            while at < self.t.len() && !is_word(self.t[at]) { at += 1; }
        } else {
            while at > 0 && !is_word(self.t[at - 1]) { at -= 1; }
            while at > 0 && is_word(self.t[at - 1]) { at -= 1; }
        }
        at
    }
    fn lines(&self, v: &View) -> usize {
        (v.r.h() / (v.f.asc + v.f.desc).max(1)).max(1) as usize
    }
    /// Dov'è una lettera nella zona interna.
    fn spot(&self, s: &mut State, v: &View, at: usize) -> (i32, i32) {
        let r = self.row(at);
        let x = self.x(s, v, self.rows[r], at.min(self.end(r))) + self.shift(s, v, r);
        (v.r.l + x - self.left, v.r.t + (r as i32 - self.top as i32) * (v.f.asc + v.f.desc))
    }
    /// La lettera sotto un punto.
    fn hit(&self, s: &mut State, v: &View, p: (i32, i32)) -> usize {
        let row = (self.top as i32 + (p.1 - v.r.t).div_euclid((v.f.asc + v.f.desc).max(1))).clamp(0, self.rows.len() as i32 - 1);
        self.near(s, v, row as usize, p.0 - v.r.l + self.left)
    }
}

fn ed<T>(h: Hwnd, f: impl FnOnce(&mut State, &mut Edit, View) -> T) -> Option<T> {
    with(h, |s, e: &mut Edit| { let v = e.view(s, h); f(s, e, v) })
}

/// Porta il cursore in vista (`to`), mette a posto le barre e ridisegna.
pub unsafe fn show(h: Hwnd, to: bool) {
    let Some((bars, spot, on, line)) = ed(h, |s, e, v| {
        let (n, r) = (e.lines(&v), e.row(e.at));
        if to {
            e.top = e.top.clamp((r + 1).saturating_sub(n), r);
            let x = e.spot(s, &v, e.at).0 - v.r.l + e.left;
            // Il testo si sposta di un quarto, non di una lettera alla volta.
            let q = v.r.w() / 4;
            if v.st & MULTI == 0 || !v.wrap {
                if x < e.left { e.left = (x - q).max(0); }
                if x > e.left + v.r.w() - 1 { e.left = x - v.r.w() + 1 + if v.st & MULTI != 0 { q } else { 0 }; }
            }
            if v.st & MULTI == 0 {
                let w = e.x(s, &v, 0, e.t.len());
                e.left = e.left.min((w + 1 - v.r.w()).max(0));
            }
        }
        e.top = e.top.min(e.rows.len().saturating_sub(n));
        let bar = |mask: u32, max, page, pos| scroll::Info { size: 28, mask: 7 | mask, min: 0, max, page, pos, track: 0 };
        // Le barre di una casella ricca si vedono solo se servono.
        let (stay, on) = match &e.rich { Some(r) => (0, r.bars), None => (8, v.st) };
        let b = [bar(stay, if v.wrap { 0 } else { e.wide + v.r.w() / 4 }, v.r.w(), e.left), bar(stay, e.rows.len() as i32 - 1, n as i32, e.top as i32)];
        (b, e.spot(s, &v, e.at), if v.st & MULTI != 0 { on } else { 0 }, v.f.asc + v.f.desc)
    }) else { return };
    for (i, b) in bars.into_iter().enumerate() {
        if on & [WS_HSCROLL, WS_VSCROLL][i] != 0 { scroll::set(h, i, b, true); }
    }
    if st(|s| s.focus == h) {
        // Fuori dalla zona del testo il cursore non si vede.
        let (r, on) = ed(h, |_, _, v| (v.r, spot.0 >= v.r.l - 1 && spot.0 <= v.r.r)).unwrap_or_default();
        paint::SetCaretPos(if on { spot.0 } else { -100 }, if spot.1 >= r.t && spot.1 + line <= r.b.max(r.t + line) { spot.1 } else { -100 });
    }
    repaint(h);
}

/// Mette `t` al posto di `a..b`. Chi scrive o incolla passa di qui, e anche chi annulla (`undo` falso).
pub unsafe fn replace(h: Hwnd, a: usize, b: usize, t: &[u16], undo: bool) {
    let mut t = t.to_vec();
    let Some(cut) = ed(h, |s, e, v| {
        let (a, b) = (a.min(e.t.len()), b.min(e.t.len()).max(a));
        if e.rich.is_some() { t = rich::single(&t); }
        if v.st & MULTI == 0 {
            if let Some(n) = t.iter().position(|&c| c == 10 || c == 13) { t.truncate(n); }
        }
        if v.st & UPPER != 0 { t = alloc::string::String::from_utf16_lossy(&t).to_uppercase().encode_utf16().collect(); }
        if v.st & LOWER != 0 { t = lower(&t); }
        let room = e.limit.saturating_sub(e.t.len() - (b - a));
        let cut = undo && t.len() > room;
        if cut { t.truncate(room); }
        let old: Vec<u16> = e.t.splice(a..b, t.iter().copied()).collect();
        if undo {
            // Una lettera dopo l'altra: è la stessa modifica.
            match &mut e.undo {
                Some((p, n, _)) if e.typing && *p + *n == a && old.is_empty() => *n += t.len(),
                u => *u = Some((a, t.len(), old)),
            }
        }
        (e.from, e.at, e.dirty, e.goal) = (a + t.len(), a + t.len(), true, None);
        e.flow(s, &v, a, b - a, t.len());
        cut
    }) else { return };
    show(h, true);
    if cut { tell(h, 0x501); }
    tell(h, 0x400);
    tell(h, 0x300);
}
unsafe fn typed(h: Hwnd, t: &[u16]) {
    let Some((a, b)) = with(h, |_, e: &mut Edit| e.sel()) else { return };
    replace(h, a, b, t, true);
    with(h, |_, e: &mut Edit| e.typing = true);
}

/// Sposta il cursore; con `more` la selezione si allunga.
unsafe fn go(h: Hwnd, to: usize, more: bool) {
    with(h, |_, e: &mut Edit| { e.at = to.min(e.t.len()); if !more { e.from = e.at; } e.typing = false });
    show(h, true);
}

pub unsafe fn set_text(h: Hwnd, t: &[u16]) {
    ed(h, |s, e, v| {
        e.t = if e.rich.is_some() { rich::single(t) } else { t.to_vec() };
        if v.st & MULTI == 0 {
            if let Some(n) = e.t.iter().position(|&c| c == 10 || c == 13) { e.t.truncate(n); }
        }
        if v.st & UPPER != 0 { e.t = alloc::string::String::from_utf16_lossy(&e.t).to_uppercase().encode_utf16().collect(); }
        if v.st & LOWER != 0 { e.t = lower(&e.t); }
        (e.from, e.at, e.top, e.left, e.undo, e.dirty, e.goal) = (0, 0, 0, 0, None, false, None);
        e.rows.clear();
        let n = e.t.len();
        e.flow(s, &v, 0, 0, n);
    });
    show(h, true);
}

unsafe fn copy_out(h: Hwnd) -> bool {
    let Some(t) = with(h, |_, e: &mut Edit| { let (a, b) = e.sel(); if e.pass != 0 { Vec::new() } else if e.rich.is_some() { rich::double(&e.t[a..b]) } else { e.t[a..b].to_vec() } }).filter(|t| !t.is_empty()) else { return false };
    clip::put(h, &t);
    true
}

unsafe fn key(h: Hwnd, k: usize) -> bool {
    let (shift, ctrl) = (msg::GetKeyState(0x10) < 0, msg::GetKeyState(0x11) < 0);
    let write = style(h) & READONLY == 0;
    let Some((at, sel, page)) = ed(h, |_, e, v| (e.at, e.sel(), e.lines(&v).max(2) as i32 - 1)) else { return false };
    let vertical = |n: i32| ed(h, |s, e, v| {
        let r = e.row(e.at);
        let x = match e.goal { Some(x) => x, None => e.spot(s, &v, e.at).0 - v.r.l + e.left };
        let to = (r as i32 + n).clamp(0, e.rows.len() as i32 - 1) as usize;
        e.at = if to == r { e.at } else { e.near(s, &v, to, x) };
        if !shift { e.from = e.at; }
        (e.goal, e.typing) = (Some(x), false);
    });
    let to = match k {
        0x25 | 0x27 if !shift && !ctrl && sel.0 != sel.1 => if k == 0x25 { sel.0 } else { sel.1 },
        0x25 | 0x27 => with(h, |_, e: &mut Edit| if ctrl { e.word(at, k == 0x27) } else { e.step(at, k == 0x27) }).unwrap_or(at),
        0x24 if ctrl => 0,
        0x23 if ctrl => usize::MAX,
        0x24 => with(h, |_, e: &mut Edit| e.rows[e.row(at)]).unwrap_or(0),
        0x23 => ed(h, |s, e, v| { let r = e.row(at); e.near(s, &v, r, i32::MAX / 2) }).unwrap_or(0),
        0x26 | 0x28 | 0x21 | 0x22 => {
            vertical(match k { 0x26 => -1, 0x28 => 1, 0x21 => -page, _ => page });
            show(h, true);
            return true;
        }
        // Canc, e Maiusc+Canc che taglia.
        0x2E if write => {
            if sel.0 != sel.1 {
                if shift { copy_out(h); }
                replace(h, sel.0, sel.1, &[], true);
            } else if !shift {
                let to = with(h, |_, e: &mut Edit| if ctrl { let end = e.end(e.row(at)); if end > at { end } else { e.step(at, true) } } else { e.step(at, true) }).unwrap_or(at);
                if to != at { replace(h, at, to, &[], true); }
            }
            return true;
        }
        0x2D if ctrl => { copy_out(h); return true }
        0x2D if shift => { send(h, 0x302, 0, 0); return true }
        _ => return false,
    };
    with(h, |_, e: &mut Edit| e.goal = None);
    go(h, to, shift);
    true
}

unsafe fn char(h: Hwnd, c: u16) {
    let st_ = style(h);
    let write = st_ & READONLY == 0;
    match c {
        1 => { with(h, |_, e: &mut Edit| e.from = 0); go(h, usize::MAX, true); }
        3 | 22 | 24 | 26 => { send(h, match c { 3 => 0x301, 22 => 0x302, 24 => 0x300, _ => 0x304 }, 0, 0); }
        8 | 0x7F if write => {
            let Some((a, b)) = with(h, |_, e: &mut Edit| { let (a, b) = e.sel(); if a != b { (a, b) } else { (if c == 8 { e.step(a, false) } else { e.word(a, false) }, a) } }) else { return };
            if a != b { replace(h, a, b, &[], true); }
        }
        13 | 10 if st_ & MULTI != 0 && write => typed(h, &[13, 10]),
        9 if st_ & MULTI != 0 && write => typed(h, &[9]),
        0..32 => {}
        _ if !write => {}
        _ if st_ & NUMBER != 0 && !(0x30..0x3A).contains(&c) => { MessageBeep(0); }
        _ => typed(h, &[c]),
    }
}

unsafe fn draw(h: Hwnd, d: usize, c: Rect) {
    let st_ = style(h);
    let off = st_ & WS_DISABLED != 0;
    if let Some((paper, ink)) = with(h, |_, e: &mut Edit| e.rich.as_ref().map(|r| (r.paper, r.ink))).flatten() {
        // Una casella ricca decide lei i suoi colori.
        dc::SetBkColor(d, paper.unwrap_or(dc::GetSysColor(5)));
        text::ExtTextOutW(d, 0, 0, 2, &c, core::ptr::null(), 0, core::ptr::null());
        color(d, ink.unwrap_or(dc::GetSysColor(8)));
    } else {
        let b = brush(h, if off || st_ & READONLY != 0 { 0x138 } else { 0x133 }, d);
        dc::FillRect(d, &c, b);
    }
    if off { color(d, GREY); }
    let Some((rows, r, line, cue)) = ed(h, |s, e, v| {
        let line = v.f.asc + v.f.desc;
        let (a, z) = if s.focus == h || st_ & KEEP != 0 { e.sel() } else { (0, 0) };
        let mut out = Vec::new();
        // Un pezzo per colore: prima, dentro e dopo la selezione; i tab li dividono ancora.
        for row in e.top..(e.top + e.lines(&v) + 1).min(e.rows.len()) {
            let (from, to) = (e.rows[row], e.end(row));
            let y = v.r.t + (row - e.top) as i32 * line;
            let base = v.r.l - e.left + e.shift(s, &v, row);
            let (mut x, mut i) = (0, from);
            while i < to {
                let on = (a..z).contains(&i);
                let mut j = i;
                let start = x;
                while j < to && (a..z).contains(&j) == on && (e.t[j] != 9 || j == i) {
                    x += e.adv(s, &v, j, x);
                    j += 1;
                    if e.t[j - 1] == 9 { break; }
                }
                if base + x >= v.r.l && base + start <= v.r.r {
                    let t: Vec<u16> = if e.pass != 0 { alloc::vec![e.pass; j - i] } else { e.t[i..j].iter().copied().filter(|&c| c >= 32).collect() };
                    out.push((Rect::new(base + start, y, base + x, y + line), t, on));
                }
                i = j;
            }
            // L'a capo selezionato si vede.
            if to >= a && to < z && row + 1 < e.rows.len() { out.push((Rect::new(base + x, y, base + x + 5, y + line), Vec::new(), true)); }
        }
        (out, v.r, line, if e.t.is_empty() && s.focus != h { e.cue.clone() } else { Vec::new() })
    }) else { return };
    dc::SetBkMode(d, 1);
    dc::IntersectClipRect(d, r.l, r.t.min(0), r.r, if st_ & MULTI != 0 { r.b } else { c.b });
    let fg = dc::GetTextColor(d);
    for (r, t, on) in rows {
        if on { dc::FillRect(d, &r, dc::GetSysColorBrush(13)); }
        dc::SetTextColor(d, if on { 0xFF_FFFF } else { fg });
        text::ExtTextOutW(d, r.l, r.t, 0, core::ptr::null(), t.as_ptr(), t.len() as u32, core::ptr::null());
    }
    if !cue.is_empty() {
        color(d, GREY);
        write(d, &cue, Rect::size(r.w(), line).at(r.l, r.t), 0x4_0820 | st_ & 3);
    }
}

unsafe fn wheel(h: Hwnd, by: i32) -> bool {
    let moved = ed(h, |_, e, v| { let old = e.top; e.top = (old as i32 - by).clamp(0, e.rows.len().saturating_sub(e.lines(&v)) as i32) as usize; e.top != old }) == Some(true);
    if moved { show(h, false); tell(h, 0x602); }
    moved
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let st_ = style(h);
    let get = |f: &dyn Fn(&mut State, &mut Edit, View) -> isize| ed(h, |s, e, v| f(s, e, v)).unwrap_or(0);
    let write = st_ & READONLY == 0;
    match m {
        0x81 => {
            let c = &*(l as *const Create);
            born(h, Edit { limit: 30_000 << (st_ & MULTI), pass: if st_ & 0x20 != 0 { 0x2022 } else { 0 }, rows: Vec::from([0]), ..Edit::default() });
            if !is_num(c.name) { set_text(h, units(c.name as *const u16)); }
            return 1;
        }
        // Dentro un dialogo: le frecce e le lettere sono sue, Invio solo se va a capo.
        0x87 => {
            let all = st_ & MULTI != 0 && (l == 0 || { let k = &*(l as *const msg::Msg); k.w == 13 && (st_ & RETURN != 0 || msg::GetKeyState(0x11) < 0) });
            let combo = with(h, |_, e: &mut Edit| e.combo).unwrap_or(0);
            return 0x89 | if all { 4 } else { 0 } | if combo != 0 { send(combo, m, w, l) & 4 } else { 0 };
        }
        0xF | 0x318 => painting(h, w, |d, c| draw(h, d, c)),
        5 => {
            // Più stretta o più larga: le righe si spezzano altrove.
            ed(h, |s, e, v| if v.wrap { e.rows.clear(); let n = e.t.len(); e.flow(s, &v, 0, 0, n) });
            show(h, false);
        }
        0x30 => { base(h, m, w, l); ed(h, |s, e, v| { e.rows.clear(); let n = e.t.len(); e.flow(s, &v, 0, 0, n) }); if GetFocus() == h { proc(h, 8, 0, 0); proc(h, 7, 0, 0); } show(h, false); }
        0xC => { set_text(h, units(l as *const u16)); if st_ & MULTI == 0 { tell(h, 0x400); tell(h, 0x300); } return 1 }
        0xD => return with(h, |_, e: &mut Edit| copy(&e.t, l as *mut u16, w) as isize).unwrap_or(0),
        0xE => return get(&|_, e, _| e.t.len() as isize),
        7 => {
            let line = get(&|_, _, v| (v.f.asc + v.f.desc) as isize) as i32;
            paint::CreateCaret(h, 0, 1, line);
            paint::ShowCaret(h);
            show(h, false);
            st(|s| if let Some(w) = s.wnds.get_mut(h) { w.frame = true });
            tell(h, 0x100);
        }
        8 => {
            paint::DestroyCaret();
            with(h, |_, e: &mut Edit| (e.typing, e.held) = (false, false));
            repaint(h);
            tell(h, 0x200);
        }
        0x100 => {
            let combo = with(h, |_, e: &mut Edit| e.combo).unwrap_or(0);
            if combo != 0 && combo::key(combo, w, l) || key(h, w) {
                return 0;
            }
            return DefWindowProcW(h, m, w, l);
        }
        0x104 if with(h, |_, e: &mut Edit| e.combo).is_some_and(|c| c != 0 && combo::key(c, w, l)) => {}
        0x102 => char(h, w as u16),
        0x201 => {
            if st(|s| s.focus != h) { SetFocus(h); }
            let at = get(&|s, e, v| { (e.held, e.goal) = (true, None); e.hit(s, &v, point(l)) as isize }) as usize;
            SetCapture(h);
            go(h, at, w & 4 != 0);
        }
        // Doppio clic: una parola.
        0x203 => {
            ed(h, |s, e, v| { let p = e.hit(s, &v, point(l)); e.from = if p > 0 && is_word(e.t[p - 1]) { e.word(p, false) } else { p }; e.at = e.from; while e.at < e.t.len() && is_word(e.t[e.at]) { e.at += 1; } });
            show(h, true);
        }
        0x200 => if with(h, |_, e: &mut Edit| e.held) == Some(true) && GetCapture() == h {
            let at = get(&|s, e, v| e.hit(s, &v, point(l)) as isize) as usize;
            if with(h, |_, e: &mut Edit| e.at) != Some(at) { go(h, at, true); }
        },
        0x202 => if with(h, |_, e: &mut Edit| core::mem::take(&mut e.held)) == Some(true) { ReleaseCapture(); },
        0x20A => if st_ & MULTI == 0 || !wheel(h, (w as i32 >> 16) / 40) { return DefWindowProcW(h, m, w, l) },
        0x115 => {
            let (n, top) = ed(h, |_, e, v| (e.lines(&v) as i32, e.top as i32)).unwrap_or((1, 0));
            let mut p = scroll::Info { size: 28, mask: 16, min: 0, max: 0, page: 0, pos: 0, track: 0 };
            scroll::GetScrollInfo(h, 1, &mut p);
            let by = match w & 0xFFFF { 0 => -1, 1 => 1, 2 => 1 - n, 3 => n - 1, 4 | 5 => p.track - top, 6 => -top, 7 => i32::MAX / 2, _ => 0 };
            wheel(h, -by);
        }
        0x114 => {
            let mut p = scroll::Info { size: 28, mask: 16, min: 0, max: 0, page: 0, pos: 0, track: 0 };
            scroll::GetScrollInfo(h, 0, &mut p);
            ed(h, |_, e, v| { let n = v.r.w(); e.left = match w & 0xFFFF { 0 => e.left - 16, 1 => e.left + 16, 2 => e.left - n, 3 => e.left + n, 4 | 5 => p.track, 6 => 0, _ => e.left }.clamp(0, (e.wide + n / 4 - n).max(0)) });
            show(h, false);
        }
        // Taglia, copia, incolla, cancella, annulla.
        0x300 | 0x303 => { let sel = with(h, |_, e: &mut Edit| e.sel()).unwrap_or_default(); if write && sel.0 != sel.1 && (m == 0x303 || copy_out(h)) { replace(h, sel.0, sel.1, &[], true); } }
        0x301 => { copy_out(h); }
        0x302 => if write { if let Some(t) = clip::text(h) {
            // Windows vuole `\r\n`; da un altro programma può arrivare solo `\n`.
            let mut v = Vec::with_capacity(t.len());
            for (i, &c) in t.iter().enumerate() { if c == 10 && (i == 0 || t[i - 1] != 13) { v.push(13); } v.push(c); }
            send(h, 0xC2, 1, { v.push(0); v.as_ptr() } as isize);
        } },
        // Tasto destro.
        0x7B => {
            let mut at = ctl::point(l);
            if l == -1 { at = (8, 8); ClientToScreen(h, &mut at); }
            SetFocus(h);
            let (sel, undo, any, secret) = with(h, |_, e: &mut Edit| { let s = e.sel(); (s.0 != s.1, e.undo.is_some(), !e.t.is_empty(), e.pass != 0) }).unwrap_or_default();
            let t = if dlg::italian() { ["Annulla", "Taglia", "Copia", "Incolla", "Elimina", "Seleziona tutto"] } else { ["Undo", "Cut", "Copy", "Paste", "Delete", "Select all"] };
            let v = [(0x304, t[0], write && undo), (0, "", false), (0x300, t[1], write && sel && !secret), (0x301, t[2], sel && !secret), (0x302, t[3], write && clip::text(h).is_some()), (0x303, t[4], write && sel), (0, "", false), (0xB1, t[5], any)];
            let id = menu::ask(h, at, &v);
            if id != 0 && IsWindow(h) != 0 { send(h, id, 0, if id == 0xB1 { -1 } else { 0 }); }
        }
        0x304 | 0xC7 => {
            let Some((at, n, old)) = with(h, |_, e: &mut Edit| e.undo.take()).flatten() else { return 0 };
            let now = with(h, |_, e: &mut Edit| e.t[at..at + n].to_vec()).unwrap_or_default();
            // Annullare due volte rifà.
            with(h, |_, e: &mut Edit| e.undo = Some((at, old.len(), now)));
            replace(h, at, at + n, &old, false);
            return 1;
        }
        0xB0 => { let (a, b) = with(h, |_, e: &mut Edit| e.sel()).unwrap_or_default(); for (p, v) in [(w as *mut u32, a), (l as *mut u32, b)] { if !p.is_null() { *p = v as u32; } } return (a.min(0xFFFF) | b.min(0xFFFF) << 16) as isize }
        0xB1 => {
            with(h, |_, e: &mut Edit| {
                let n = e.t.len();
                (e.from, e.at) = if w as i32 == -1 { (e.at, e.at) } else { ((w as u32 as usize).min(n), if (l as i32) < 0 { n } else { (l as usize).min(n) }) };
                (e.typing, e.goal) = (false, None);
            });
            show(h, st_ & MULTI == 0);
        }
        0xB2 => *(l as *mut Rect) = ed(h, |_, _, v| v.r).unwrap_or_default(),
        0xB3 | 0xB4 => {
            let r = (l as *const Rect).as_ref().copied();
            ed(h, |s, e, _| { e.rect = r; let v = e.view(s, h); e.rows.clear(); let n = e.t.len(); e.flow(s, &v, 0, 0, n) });
            show(h, false);
        }
        0xB5 => { proc(h, 0x115, w, 0); }
        0xB6 => { wheel(h, -(l as i32)); return 1 }
        0xB7 => show(h, true),
        0xB8 => return get(&|_, e, _| e.dirty as isize),
        0xB9 => { with(h, |_, e: &mut Edit| e.dirty = w != 0); }
        0xBA => return get(&|_, e, _| e.rows.len() as isize),
        0xBB => return get(&|_, e, _| if w as i32 == -1 { e.rows[e.row(e.at)] as isize } else { e.rows.get(w).map_or(-1, |&r| r as isize) }),
        // Il testo in un pezzo di memoria del programma, come lo voleva il vecchio Blocco note.
        0xBC => { let t = units(w as *const u16).to_vec(); set_text(h, &t); with(h, |_, e: &mut Edit| e.handle = w); }
        0xBD => {
            let (t, old) = with(h, |_, e: &mut Edit| (e.t.clone(), e.handle)).unwrap_or_default();
            LocalFree(old as *mut u8);
            let p = LocalAlloc(0, 2 * t.len() + 2) as *mut u16;
            copy(&t, p, t.len() + 1);
            with(h, |_, e: &mut Edit| e.handle = p as usize);
            return p as isize;
        }
        0xC1 => return get(&|_, e, _| if w as i32 == -1 { 0 } else { let r = e.row(w); (e.end(r) - e.rows[r]) as isize }),
        0xC2 => { let (a, b) = with(h, |_, e: &mut Edit| e.sel()).unwrap_or_default(); let t = units(l as *const u16).to_vec(); if w == 0 { with(h, |_, e: &mut Edit| e.undo = None); } replace(h, a, b, &t, true); }
        // La riga chiesta: il posto è scritto nella prima parola, e non c'è uno zero in fondo.
        0xC4 => { let to = l as *mut u16; let cap = *to as usize; return get(&|_, e, _| { if w >= e.rows.len() { return 0; } let t = &e.t[e.rows[w]..e.end(w)]; let n = t.len().min(cap); core::ptr::copy_nonoverlapping(t.as_ptr(), to, n); if n < cap { *to.add(n) = 0; } n as isize }) }
        0xC5 => { with(h, |_, e: &mut Edit| e.limit = if w == 0 { 0x7FFF_FFFE } else { w as u32 as usize }); }
        0xC6 => return get(&|_, e, _| e.undo.is_some() as isize),
        0xC9 => return get(&|_, e, _| e.row(if w as i32 == -1 { e.sel().0 } else { w }) as isize),
        0xCB => { with(h, |s, e: &mut Edit| { let f = face(s, h); let q = s.fonts.average(&f); e.tab = if w == 1 && l != 0 { *(l as *const i32) * q / 4 } else { 0 } }); show(h, false); return 1 }
        0xCC => { with(h, |_, e: &mut Edit| e.pass = if w == 0 { 0 } else { 0x2022 }); show(h, true); }
        0xCD => { with(h, |_, e: &mut Edit| e.undo = None); }
        0xCE => return get(&|s, e, v| if v.st & MULTI != 0 { e.top as isize } else { e.near(s, &v, 0, e.left) as isize }),
        0xCF => { st(|s| if let Some(x) = s.wnds.get_mut(h) { x.style = if w != 0 { x.style | READONLY } else { x.style & !READONLY } }); repaint(h); return 1 }
        0xD2 => return get(&|_, e, _| e.pass as isize),
        0xD3 => { with(h, |_, e: &mut Edit| { let v = |x: isize| if x & 0xFFFF == 0xFFFF { 0 } else { (x & 0xFFFF) as i32 }; if w & 1 != 0 { e.margin.0 = v(l); } if w & 2 != 0 { e.margin.1 = v(l >> 16); } }); show(h, false); }
        0xD4 => return get(&|_, e, _| (e.margin.0 | e.margin.1 << 16) as isize),
        0xD5 => return get(&|_, e, _| e.limit as isize),
        0xD6 => return get(&|s, e, v| { let at = if (l as usize) < e.t.len() + 1 && is_num(w) { l as usize } else { w }; if at > e.t.len() { return -1; } let p = e.spot(s, &v, at); (p.0 & 0xFFFF | p.1 << 16) as isize }),
        0xD7 => return get(&|s, e, v| { let p = e.hit(s, &v, point(l)); (p.min(0xFFFF) | e.row(p) << 16) as isize }),
        0x1501 => { let t = units(l as *const u16).to_vec(); with(h, |_, e: &mut Edit| e.cue = t); repaint(h); return 1 }
        0x82 => { let old = with(h, |_, e: &mut Edit| e.handle).unwrap_or(0); LocalFree(old as *mut u8); }
        _ => return base(h, m, w, l),
    }
    0
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalAlloc(f: u32, n: usize) -> *mut u8;
    fn LocalFree(p: *mut u8) -> *mut u8;
}
