//! Gli elenchi di Windows (`LISTBOX`), anche quello che si apre da un menu a tendina (`combo.rs`).
use crate::ctl::*;
use crate::edit::face;
use crate::msg::send;
use crate::wnd::*;
use crate::*;

const SORT: u32 = 2;
const MULTI: u32 = 8;
const DRAWN: u32 = 0x30;
const VARIABLE: u32 = 0x20;
const STRINGS: u32 = 0x40;
const TABS: u32 = 0x80;
const EXTENDED: u32 = 0x800;
const KEEP_BAR: u32 = 0x1000;
const NO_SEL: u32 = 0x4000;
const ERR: isize = -1;

#[derive(Default)]
struct Item {
    t: Vec<u16>,
    data: usize,
    on: bool,
    /// Alta così, se ognuna ha la sua misura.
    tall: i32,
}

#[derive(Default)]
pub struct List {
    items: Vec<Item>,
    /// La voce scelta, o quella col contorno se se ne scelgono tante; `ERR` se nessuna.
    cur: isize,
    anchor: isize,
    top: usize,
    tall: i32,
    /// Larghezza da scorrere di lato.
    wide: i32,
    left: i32,
    held: bool,
    /// Vuole la barra di lato (`WS_VSCROLL`).
    bar: bool,
    /// Il menu a tendina di cui è l'elenco, e se è aperto sopra a tutto.
    pub combo: Hwnd,
    pub open: bool,
}

impl List {
    pub fn forget(&mut self) {
        self.cur = ERR;
    }
    fn h(&self, i: usize) -> i32 {
        self.items.get(i).map(|i| i.tall).filter(|&h| h > 0).unwrap_or(self.tall).max(1)
    }
    fn y(&self, i: usize) -> i32 {
        if i >= self.top { (self.top..i).map(|k| self.h(k)).sum() } else { -(i..self.top).map(|k| self.h(k)).sum::<i32>() }
    }
    /// La voce all'altezza `y`.
    fn at(&self, y: i32) -> Option<usize> {
        let mut t = 0;
        (self.top..self.items.len()).find(|&i| { t += self.h(i); y < t }).filter(|_| y >= 0)
    }
    /// Quante ce ne stanno intere, da `top` in giù.
    fn fit(&self, tall: i32) -> usize {
        let mut t = 0;
        (self.top..).take_while(|&i| { t += self.h(i); t <= tall }).take(10_000).count().max(1)
    }
    /// La prima voce in vista, quando in vista c'è l'ultima.
    fn last(&self, tall: i32) -> usize {
        let mut t = 0;
        self.items.len() - (0..self.items.len()).rev().take_while(|&i| { t += self.h(i); t <= tall }).count().max(1).min(self.items.len())
    }
}

/// Chi riceve gli avvisi e disegna: chi lo contiene, che genere di controllo, il suo numero, la finestra.
fn who(h: Hwnd) -> (Hwnd, u32, usize, Hwnd) {
    st(|s| {
        let combo = s.wnds.get(h).and_then(|w| w.data.as_ref()).and_then(|d| d.downcast_ref::<List>()).map_or(0, |l| l.combo);
        let w = if combo != 0 { combo } else { h };
        s.wnds.get(w).map_or((0, 0, 0, 0), |x| (x.parent, if combo != 0 { 3 } else { 2 }, x.id, w))
    })
}
/// Le voci sono testi, o numeri che conosce solo il programma.
pub fn strings(st_: u32) -> bool {
    st_ & DRAWN == 0 || st_ & STRINGS != 0
}

/// Alta quanto dice il programma (`WM_MEASUREITEM`).
unsafe fn ask(h: Hwnd, i: usize, data: usize) -> i32 {
    let (p, kind, id, _) = who(h);
    let line = with(h, |s, _: &mut List| { let f = face(s, h); f.asc + f.desc }).unwrap_or(16);
    let mut m = pack(&[D(kind), D(id as u32), D(i as u32), D(area(h).w() as u32), D(line as u32), Q(data)]);
    send(p, 0x2C, id, m.as_mut_ptr() as isize);
    (*(m.as_ptr() as *const i32).add(4)).clamp(1, 4096)
}

/// Le barre seguono le voci.
unsafe fn bars(h: Hwnd) {
    let c = area(h);
    let Some((n, page, top, wide, left)) = with(h, |_, l: &mut List| { l.top = l.top.min(l.last(c.h())); (l.items.len(), l.fit(c.h()), l.top, l.wide, l.left) }) else { return };
    let keep = if style(h) & KEEP_BAR != 0 { 8 } else { 0 };
    let bar = |max, page, pos| scroll::Info { size: 28, mask: 7 | keep, min: 0, max, page, pos, track: 0 };
    // Solo se la barra è stata chiesta: quando non serve sparisce, ma torna.
    if with(h, |_, l: &mut List| l.bar) == Some(true) {
        scroll::set(h, 1, bar(n as i32 - 1, page as i32, top as i32), true);
    }
    if wide > 0 || style(h) & 0x10_0000 != 0 {
        scroll::set(h, 0, bar(wide, c.w(), left), true);
    }
    repaint(h);
}

unsafe fn see(h: Hwnd, i: isize) {
    let c = area(h).h();
    with(h, |_, l: &mut List| if i >= 0 && (i as usize) < l.items.len() {
        let i = i as usize;
        if i < l.top { l.top = i; }
        while i > l.top && l.y(i) + l.h(i) > c { l.top += 1; }
    });
    bars(h);
}

/// Dove va una voce nuova in un elenco in ordine.
unsafe fn sorted(h: Hwnd, t: &[u16], data: usize) -> usize {
    let st_ = style(h);
    let n = with(h, |_, l: &mut List| l.items.len()).unwrap_or(0);
    if st_ & SORT == 0 {
        return n;
    }
    if strings(st_) {
        let k = lower(t);
        return with(h, |_, l: &mut List| l.items.partition_point(|i| lower(&i.t) <= k)).unwrap_or(n);
    }
    // Voci che conosce solo il programma: le confronta lui.
    let (p, kind, id, me) = who(h);
    let (mut a, mut b) = (0, n);
    while a < b {
        let k = (a + b) / 2;
        let d = with(h, |_, l: &mut List| l.items.get(k).map_or(0, |i| i.data)).unwrap_or(0);
        let c = pack(&[D(kind), D(id as u32), Q(me), D(k as u32), Q(d), D(!0), Q(data), D(0x410)]);
        if send(p, 0x39, id, c.as_ptr() as isize) <= 0 { a = k + 1 } else { b = k }
    }
    a
}

unsafe fn insert(h: Hwnd, at: Option<usize>, l: isize) -> isize {
    let text = strings(style(h));
    let t = if text { units(l as *const u16).to_vec() } else { Vec::new() };
    let data = if text { 0 } else { l as usize };
    let i = match at { Some(i) => i, None => sorted(h, &t, data) };
    let ok = with(h, |_, l: &mut List| {
        if i > l.items.len() { return false; }
        l.items.insert(i, Item { t, data, ..Item::default() });
        if l.cur >= i as isize { l.cur += 1; }
        true
    });
    if ok != Some(true) {
        return ERR;
    }
    if style(h) & VARIABLE != 0 {
        let tall = ask(h, i, data);
        with(h, |_, l: &mut List| if let Some(x) = l.items.get_mut(i) { x.tall = tall });
    }
    bars(h);
    i as isize
}

/// `WM_DELETEITEM`, per chi ha dati suoi nelle voci.
unsafe fn gone(h: Hwnd, v: Vec<(usize, usize)>) {
    let (p, kind, id, me) = who(h);
    let drawn = !strings(style(h));
    for (i, data) in v {
        if drawn || data != 0 {
            let d = pack(&[D(kind), D(id as u32), D(i as u32), Q(me), Q(data)]);
            send(p, 0x2D, id, d.as_ptr() as isize);
        }
    }
}

/// La prossima voce dopo `from` che comincia con `t`, o che è uguale.
unsafe fn find(h: Hwnd, from: isize, p: isize, whole: bool) -> isize {
    let text = strings(style(h));
    let t = if text { lower(units(p as *const u16)) } else { Vec::new() };
    with(h, |_, l: &mut List| {
        let n = l.items.len();
        (1..=n).map(|k| ((from + k as isize).rem_euclid(n as isize)) as usize).find(|&i| match () {
            _ if !text => l.items[i].data == p as usize,
            _ if whole => lower(&l.items[i].t) == t,
            _ => lower(&l.items[i].t).starts_with(&t),
        }).map_or(ERR, |i| i as isize)
    }).unwrap_or(ERR)
}

unsafe fn notify(h: Hwnd, code: u32) {
    let combo = with(h, |_, l: &mut List| l.combo).unwrap_or(0);
    if combo != 0 { combo::from_list(combo, code) } else if style(h) & 1 != 0 { tell(h, code); }
}

/// La persona sceglie la voce `i`, col mouse o con la tastiera.
unsafe fn pick(h: Hwnd, i: isize, shift: bool, ctrl: bool, mouse: bool) {
    let st_ = style(h);
    let changed = with(h, |_, l: &mut List| {
        let n = l.items.len() as isize;
        let i = i.clamp(ERR, n - 1);
        if st_ & (MULTI | EXTENDED) == 0 {
            return core::mem::replace(&mut l.cur, i) != i;
        }
        l.cur = i;
        let Some(on) = l.items.get(i.max(0) as usize).map(|x| x.on) else { return false };
        if st_ & EXTENDED == 0 {
            // A scelta multipla: un clic accende o spegne.
            if mouse { l.items[i as usize].on = !on; }
            return mouse;
        }
        if shift {
            let (a, b) = (l.anchor.max(0).min(i), l.anchor.max(0).max(i));
            l.items.iter_mut().enumerate().for_each(|(k, x)| x.on = (a..=b).contains(&(k as isize)));
        } else {
            if ctrl { if mouse { l.items[i as usize].on = !on; } } else { l.items.iter_mut().enumerate().for_each(|(k, x)| x.on = k as isize == i); }
            l.anchor = i;
        }
        true
    }) == Some(true);
    see(h, i);
    if changed { notify(h, 1); }
}

unsafe fn draw(h: Hwnd, d: usize, c: Rect) {
    let st_ = style(h);
    let (p, kind, id, me) = who(h);
    let b = brush(if kind == 3 { me } else { h }, 0x134, d);
    dc::FillRect(d, &c, b);
    let off = st_ & WS_DISABLED != 0;
    if off { color(d, look::GREY); }
    let many = st_ & (MULTI | EXTENDED) != 0;
    let Some((rows, left, focus)) = with(h, |s, l: &mut List| {
        let mut y = 0;
        let mut v = Vec::new();
        for i in l.top..l.items.len() {
            if y >= c.h() { break; }
            let x = &l.items[i];
            v.push((i, Rect::new(c.l, y, c.r, y + l.h(i)), x.t.clone(), x.data, if many { x.on } else { l.cur == i as isize }, l.cur == i as isize));
            y += l.h(i);
        }
        (v, l.left, s.focus == h)
    }) else { return };
    let (fg, bg) = (dc::GetTextColor(d), dc::GetBkColor(d));
    for (i, r, t, data, on, cur) in rows {
        let on = on && st_ & NO_SEL == 0;
        dc::SetTextColor(d, if on { 0xFF_FFFF } else { fg });
        dc::SetBkColor(d, if on { dc::GetSysColor(13) } else { bg });
        if st_ & DRAWN != 0 {
            dc::SetBkMode(d, 2);
            let state = on as u32 | (off as u32) << 2 | ((cur && focus) as u32) << 4;
            let x = DrawItem { kind, id: id as u32, item: i as u32, action: 1, state, hwnd: me, dc: d, r, data };
            send(p, 0x2B, id, &x as *const DrawItem as isize);
            continue;
        }
        if on { dc::FillRect(d, &r, dc::GetSysColorBrush(13)); }
        write(d, &t, Rect { l: r.l + 4 - left, r: r.r.max(r.l + 1), ..r }, 0x924 | if st_ & TABS != 0 { 0x40 } else { 0 });
        if cur && focus && many && !on { ctl::look(d, r, |j, o| look::outline(&j.pen(), o, look::BLUE)); }
    }
}

pub unsafe fn key(h: Hwnd, w: usize) -> bool {
    let (shift, ctrl) = (msg::GetKeyState(0x10) < 0, msg::GetKeyState(0x11) < 0);
    let page = area(h).h();
    let Some((cur, n, page)) = with(h, |_, l: &mut List| (l.cur, l.items.len() as isize, l.fit(page) as isize - 1)) else { return false };
    let to = match w {
        0x26 | 0x25 => (cur - 1).max(0),
        0x28 | 0x27 => cur + 1,
        0x21 => (cur - page.max(1)).max(0),
        0x22 => cur + page.max(1),
        0x24 => 0,
        0x23 => n - 1,
        0x20 if style(h) & (MULTI | EXTENDED) != 0 => { pick(h, cur, false, true, true); return true }
        _ => return false,
    };
    if n > 0 { pick(h, to.min(n - 1), shift, ctrl, false); }
    true
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let st_ = style(h);
    let many = st_ & (MULTI | EXTENDED) != 0;
    let get = |f: &dyn Fn(&mut List) -> isize| with(h, |_, l: &mut List| f(l)).unwrap_or(ERR);
    let i = w as i32 as isize;
    let good = |i: isize| i >= 0 && get(&|l| l.items.len() as isize) > i;
    match m {
        0x81 => {
            born(h, List { cur: ERR, anchor: ERR, bar: st_ & WS_VSCROLL != 0, ..List::default() });
            return 1;
        }
        1 => {
            let combo = (*(l as *const Create)).param;
            with(h, |s, x: &mut List| { if st_ & 0x8000 != 0 { x.combo = combo; } let f = face(s, h); x.tall = f.asc + f.desc + 4 });
            if st_ & 0x10 != 0 { let t = ask(h, 0, 0); with(h, |_, x: &mut List| x.tall = t); }
        }
        0x87 => return 0x81,
        0xF | 0x318 => painting(h, w, |d, c| draw(h, d, c)),
        5 => bars(h),
        0x30 => { base(h, m, w, l); if st_ & DRAWN == 0 { with(h, |s, x: &mut List| { let f = face(s, h); x.tall = f.asc + f.desc + 4 }); } bars(h); }
        7 | 8 => { repaint(h); st(|s| if let Some(w) = s.wnds.get_mut(h) { w.frame = true }); notify(h, m - 3); }
        0x100 => {
            // `LBS_WANTKEYBOARDINPUT`: prima il programma.
            if st_ & 0x400 != 0 {
                let r = send(GetParent(h), 0x2E, w | (get(&|l| l.cur) as usize & 0xFFFF) << 16, h as isize);
                if r == -2 { return 0; }
                if r >= 0 { pick(h, r, false, false, false); return 0; }
            }
            if !key(h, w) { return DefWindowProcW(h, m, w, l); }
        }
        // Una lettera va alla prossima voce che comincia così.
        0x102 if w > 32 => { let t = [w as u16, 0]; let to = if strings(st_) { find(h, get(&|l| l.cur), t.as_ptr() as isize, false) } else { ERR }; if to >= 0 { pick(h, to, false, false, false); } }
        0x102 => {}
        0x201 | 0x203 => {
            let (p, open) = (point(l), with(h, |_, x: &mut List| x.open) == Some(true));
            let (c, bar) = (area(h), st_ & WS_VSCROLL != 0);
            if open && !c.has(p.0, p.1) {
                // Aperto da un menu a tendina: sulla barra scorre, fuori si chiude.
                if bar && p.0 >= c.r && p.0 < c.r + BAR && p.1 >= 0 && p.1 < c.b {
                    let mut q = p;
                    ClientToScreen(h, &mut q);
                    with(h, |_, x: &mut List| x.open = false);
                    scroll::track(h, 1, q);
                    with(h, |_, x: &mut List| x.open = true);
                    SetCapture(h);
                } else {
                    let combo = with(h, |_, x: &mut List| x.combo).unwrap_or(0);
                    combo::close(combo, false);
                }
                return 0;
            }
            if !open {
                SetFocus(h);
                SetCapture(h);
            }
            with(h, |_, x: &mut List| x.held = true);
            let to = get(&|l| l.at(p.1).map_or(ERR, |i| i as isize));
            if to >= 0 { pick(h, to, w & 4 != 0, w & 8 != 0, true); }
            if m == 0x203 && to >= 0 && !open { with(h, |_, x: &mut List| x.held = false); ReleaseCapture(); notify(h, 2); }
        }
        0x200 => {
            let (p, c) = (point(l), area(h));
            let Some((held, open, cur)) = with(h, |_, x: &mut List| (x.held, x.open, x.cur)) else { return 0 };
            if open && c.has(p.0, p.1) || held && !open && st_ & MULTI == 0 {
                let to = get(&|l| l.at(p.1.clamp(0, c.h() - 1)).map_or(ERR, |i| i as isize));
                let to = if held && p.1 < 0 { (cur - 1).max(0) } else if held && p.1 >= c.h() { cur + 1 } else { to };
                if to >= 0 && to != cur && good(to) {
                    // Sopra un elenco aperto la voce si illumina, ma non è ancora scelta.
                    if open { with(h, |_, x: &mut List| x.cur = to); repaint(h); } else { pick(h, to, many, false, false); }
                }
            }
        }
        0x202 => {
            let Some((held, open, combo)) = with(h, |_, x: &mut List| (core::mem::take(&mut x.held), x.open, x.combo)) else { return 0 };
            let p = point(l);
            if open && area(h).has(p.0, p.1) { combo::close(combo, true); } else if held && !open { ReleaseCapture(); }
        }
        0x215 => { let c = with(h, |_, x: &mut List| { x.held = false; if x.open { x.combo } else { 0 } }).unwrap_or(0); if c != 0 { combo::close(c, false); } }
        0x20A => {
            let c = area(h).h();
            let by = (w as i32 >> 16) / 40;
            let moved = with(h, |_, x: &mut List| { let old = x.top; x.top = (old as i32 - by).clamp(0, x.last(c) as i32) as usize; x.top != old }) == Some(true);
            if moved { bars(h); } else if !with(h, |_, x: &mut List| x.open).unwrap_or(false) { return DefWindowProcW(h, m, w, l); }
        }
        0x115 | 0x114 => {
            let v = (m & 1) as i32;
            let mut p = scroll::Info { size: 28, mask: 16, min: 0, max: 0, page: 0, pos: 0, track: 0 };
            scroll::GetScrollInfo(h, v, &mut p);
            let c = area(h);
            with(h, |_, x: &mut List| {
                let (at, page, end) = if v == 1 { (x.top as i32, x.fit(c.h()) as i32, x.last(c.h()) as i32) } else { (x.left, c.w(), (x.wide - c.w()).max(0)) };
                let one = if v == 1 { 1 } else { 16 };
                let to = match w & 0xFFFF { 0 => at - one, 1 => at + one, 2 => at - page, 3 => at + page, 4 | 5 => p.track, 6 => 0, 7 => end, _ => at }.clamp(0, end);
                if v == 1 { x.top = to as usize } else { x.left = to }
            });
            bars(h);
        }
        // Voci: aggiunge, inserisce, toglie, svuota.
        0x180 => return insert(h, None, l),
        0x181 => return insert(h, if i < 0 { Some(get(&|l| l.items.len() as isize) as usize) } else { Some(w) }, l),
        0x182 => {
            if !good(i) { return ERR; }
            let data = with(h, |_, x: &mut List| { let d = x.items.remove(w).data; if x.cur == i { x.cur = ERR } else if x.cur > i { x.cur -= 1 } d }).unwrap_or(0);
            gone(h, Vec::from([(w, data)]));
            bars(h);
            return get(&|l| l.items.len() as isize);
        }
        0x184 | 2 => {
            let v = with(h, |_, x: &mut List| { let v = x.items.iter().enumerate().map(|(i, x)| (i, x.data)).collect(); (x.items, x.cur, x.anchor, x.top, x.left) = (Vec::new(), ERR, ERR, 0, 0); v }).unwrap_or_default();
            gone(h, v);
            if m == 0x184 { bars(h); }
        }
        // Scelta.
        0x185 | 0x183 | 0x19B => {
            let (on, a, b) = match m { 0x185 => (w != 0, l as i32 as isize, l as i32 as isize), 0x183 => (l >= i, i.min(l), i.max(l)), _ => (w != 0, l & 0xFFFF, l >> 16 & 0xFFFF) };
            if !many { return ERR; }
            with(h, |_, x: &mut List| x.items.iter_mut().enumerate().for_each(|(k, x)| if a < 0 || (a..=b).contains(&(k as isize)) { x.on = on }));
            repaint(h);
        }
        0x186 => {
            if many || i >= 0 && !good(i) { with(h, |_, x: &mut List| if !many { x.cur = ERR }); repaint(h); return ERR; }
            with(h, |_, x: &mut List| x.cur = i.max(ERR));
            see(h, i);
            return i.max(ERR);
        }
        0x187 => return if !good(i) { ERR } else { get(&|l| if many { l.items[w].on as isize } else { (l.cur == i) as isize }) },
        0x188 => return get(&|l| l.cur),
        0x18C => { let k = find(h, i, l, false); return if k >= 0 { proc(h, 0x186, k as usize, 0) } else { ERR } }
        0x190 => return if many { get(&|l| l.items.iter().filter(|x| x.on).count() as isize) } else { ERR },
        0x191 => return if many { get(&|x| x.items.iter().enumerate().filter(|x| x.1.on).take(w).enumerate().map(|(k, x)| *(l as *mut i32).add(k) = x.0 as i32).count() as isize) } else { ERR },
        0x19C => { with(h, |_, x: &mut List| x.anchor = i); }
        0x19D => return get(&|l| l.anchor),
        0x19E => { with(h, |_, x: &mut List| x.cur = i); see(h, i); }
        0x19F => return get(&|l| l.cur.max(0)),
        // Testi e dati.
        0x189 => return if !good(i) { ERR } else if strings(st_) { get(&|x| copy(&x.items[w].t, l as *mut u16, usize::MAX) as isize) } else { *(l as *mut usize) = get(&|x| x.items[w].data as isize) as usize; P as isize },
        0x18A => return if !good(i) { ERR } else if strings(st_) { get(&|x| x.items[w].t.len() as isize) } else { P as isize },
        0x18B => return get(&|l| l.items.len() as isize),
        0x18F => return find(h, i, l, false),
        0x1A2 => return find(h, i, l, true),
        0x199 => return if good(i) { get(&|x| x.items[w].data as isize) } else { ERR },
        0x19A => { if i < 0 { with(h, |_, x: &mut List| x.items.iter_mut().for_each(|x| x.data = l as usize)); } else if good(i) { with(h, |_, x: &mut List| x.items[w].data = l as usize); } else { return ERR } }
        0x1A7 => { with(h, |_, x: &mut List| x.items.resize_with(w, Item::default)); bars(h); }
        // Misure e posto.
        0x18E => return get(&|l| l.top as isize),
        0x197 => { with(h, |_, x: &mut List| x.top = w.min(x.items.len())); bars(h); }
        0x193 => return get(&|l| l.wide as isize),
        0x194 => { with(h, |_, x: &mut List| x.wide = w as i32); bars(h); }
        0x198 => { let c = area(h); *(l as *mut Rect) = with(h, |_, x: &mut List| { let y = x.y(w.min(x.items.len())); Rect::new(c.l, y, c.r, y + x.h(w)) }).unwrap_or_default(); return if good(i) { 1 } else { ERR } }
        0x1A0 => { with(h, |_, x: &mut List| if st_ & VARIABLE != 0 { if let Some(x) = x.items.get_mut(w) { x.tall = l as i32 & 0xFFFF } } else { x.tall = (l as i32 & 0xFFFF).max(1) }); bars(h); }
        0x1A1 => return get(&|l| l.h(if st_ & VARIABLE != 0 { w } else { usize::MAX }) as isize),
        0x1A9 => { let (p, c) = (point(l), area(h)); let k = get(&|x| x.at(p.1).unwrap_or(x.items.len().max(1) - 1) as isize); return k | (!c.has(p.0, p.1) as isize) << 16 }
        0x18D => return ERR,
        0x1A8 => return w as isize,
        _ => return base(h, m, w, l),
    }
    0
}
