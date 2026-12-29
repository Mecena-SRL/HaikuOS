//! `SysTreeView32`: gli alberi, coi rami che si aprono e si chiudono.
use crate::common::{custom, give, given, named, notify, packet, rename, thin, NAMED};
use crate::ctl::*;
use crate::look::*;
use crate::msg::{modal, send, KillTimer, SetTimer};
use crate::wnd::*;
use crate::*;
use alloc::boxed::Box;

/// Stili: le frecce, anche alle voci in cima, i nomi si cambiano, la scelta si vede sempre, le spunte, tutta la riga.
const BUTTONS: u32 = 1;
const AT_ROOT: u32 = 4;
const EDITS: u32 = 8;
const ALWAYS: u32 = 0x20;
const CHECKS: u32 = 0x100;
const FULL: u32 = 0x1000;
/// Lo stato di una voce: scelta, tagliata, sotto un trascinamento, in neretto, aperta, aperta almeno una volta, la figurina.
const ON: u32 = 2;
const CUT: u32 = 4;
const OPEN: u32 = 0x20;
const ONCE: u32 = 0x40;
const MARK: u32 = 0xF000;
const RENAME: usize = 7;
const LATER: usize = 8;

#[derive(Default)]
struct Node {
    /// Niente: lo dice il programma. Lo stesso per le figure (-1) e per «ha qualcosa dentro» (-1).
    text: Option<Vec<u16>>,
    image: i32,
    chosen: i32,
    inside: i32,
    state: u32,
    param: isize,
    up: usize,
    v: Vec<usize>,
    /// Larghezza del nome, 0 se va misurata.
    wide: i32,
}
struct Tree {
    /// Il primo è la radice, che non si vede. Il posto di una voce tolta non si riusa: il programma può averne ancora il numero.
    v: Vec<Option<Box<Node>>>,
    /// Le voci in vista se l'albero fosse alto abbastanza, e quanto sono dentro.
    rows: Vec<(usize, i32)>,
    stale: bool,
    cur: usize,
    drop: usize,
    tall: i32,
    fixed: i32,
    indent: i32,
    off: (i32, i32),
    images: [usize; 3],
    /// Fondo e testo.
    colors: [u32; 2],
    edit: (Hwnd, usize),
    typed: (Vec<u16>, u64),
    tips: usize,
    ex: u32,
    busy: bool,
}

/// `TVITEM`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Item { mask: u32, h: usize, state: u32, which: u32, text: usize, cap: i32, image: i32, chosen: i32, inside: i32, param: isize }
const WORDS: usize = size_of::<Item>() / P;

impl Tree {
    fn get(&self, i: usize) -> Option<&Node> {
        self.v.get(i)?.as_deref()
    }
    fn get_mut(&mut self, i: usize) -> Option<&mut Node> {
        self.v.get_mut(i)?.as_deref_mut()
    }
    /// Il numero che ne ha il programma; `TVI_ROOT` e 0 sono la radice.
    fn find(&self, h: usize) -> usize {
        if h % 8 == 0 && h / 8 < self.v.len() && self.v[h / 8].is_some() { h / 8 } else { 0 }
    }
    fn rows(&mut self) -> &[(usize, i32)] {
        if core::mem::take(&mut self.stale) {
            self.rows.clear();
            let mut todo = Vec::from([(0, -1)]);
            while let Some((i, deep)) = todo.pop() {
                if i > 0 { self.rows.push((i, deep)); }
                let Some(n) = self.get(i) else { continue };
                if i == 0 || n.state & OPEN != 0 { let v: Vec<_> = n.v.iter().rev().map(|&k| (k, deep + 1)).collect(); todo.extend(v); }
            }
        }
        &self.rows
    }
    fn row(&mut self, i: usize) -> Option<usize> {
        self.rows().iter().position(|r| r.0 == i)
    }
    /// Il vicino di `i` fra i fratelli.
    fn near(&self, i: usize, by: isize) -> usize {
        let Some(v) = self.get(i).and_then(|n| self.get(n.up)).map(|p| &p.v) else { return 0 };
        v.iter().position(|&k| k == i).and_then(|p| v.get(p.checked_add_signed(by)?)).copied().unwrap_or(0)
    }
    fn under(&self, mut i: usize, top: usize) -> bool {
        while i != 0 && i != top { i = self.get(i).map_or(0, |n| n.up); }
        i == top
    }
    /// Quello che il programma riceve negli avvisi.
    fn pack(&self, i: usize) -> Item {
        self.get(i).filter(|_| i > 0).map_or(Item::default(), |n| Item { mask: 0x7E, h: i * 8, state: n.state, which: u32::MAX, image: n.image, chosen: n.chosen, inside: n.inside, param: n.param, ..Item::default() })
    }
}

/// `NMTREEVIEW`: la voce di prima e quella di adesso.
unsafe fn event(h: Hwnd, codes: (i32, i32), action: u32, old: usize, new: usize, p: (i32, i32)) -> isize {
    let Some((a, b)) = with(h, |_, x: &mut Tree| (x.pack(old), x.pack(new))) else { return 0 };
    let mut m = packet(h, if thin(h) { codes.0 } else { codes.1 }, &[0; 3 + 2 * WORDS]);
    m[3] = action as usize;
    (m.as_mut_ptr().add(4) as *mut [Item; 2]).write([a, b]);
    (m.as_mut_ptr().add(4 + 2 * WORDS) as *mut [i32; 2]).write([p.0, p.1]);
    send(GetParent(h), 0x4E, m[1], m.as_mut_ptr() as isize)
}
/// `NMTVDISPINFO`: il testo va e viene.
unsafe fn info(h: Hwnd, codes: (i32, i32), mask: u32, i: usize, text: Option<&[u16]>) -> (isize, Option<Vec<u16>>, Item) {
    let big = !thin(h);
    let mut b = alloc::vec![0u16; 520];
    let room = b.as_mut_ptr() as usize;
    let own = with(h, |_, x: &mut Tree| x.pack(i)).unwrap_or_default();
    let mut p = packet(h, if big { codes.1 } else { codes.0 }, &[0; WORDS]);
    let at = p.as_mut_ptr().add(3) as *mut Item;
    at.write(Item { mask, text: text.map_or(0, |t| { give(t, room, 520, big); room }), cap: 260, ..own });
    let r = send(GetParent(h), 0x4E, p[1], p.as_mut_ptr() as isize);
    (r, given((*at).text, big), *at)
}
/// Testo, figura, figura quando è scelta, e se ha qualcosa dentro.
unsafe fn known(h: Hwnd, i: usize) -> (Vec<u16>, i32, i32, bool) {
    let Some((t, a, b, k)) = with(h, |_, x: &mut Tree| x.get(i).map(|n| (n.text.clone(), n.image, n.chosen, if n.v.is_empty() { n.inside } else { 1 }))).flatten() else { return (Vec::new(), -2, -2, false) };
    let mask = t.is_none() as u32 | (a == -1) as u32 * 2 | (b == -1) as u32 * 0x20 | (k == -1) as u32 * 0x40;
    if mask == 0 {
        return (t.unwrap_or_default(), a, b, k != 0);
    }
    let (_, got, x) = info(h, (-403, -452), mask, i, Some(&[]));
    (t.or(got).unwrap_or_default(), x.image, x.chosen, x.inside != 0)
}

/// Rimette a posto misure e barre.
unsafe fn lay(h: Hwnd) {
    if with(h, |_, x: &mut Tree| core::mem::replace(&mut x.busy, true)) != Some(false) {
        return;
    }
    KillTimer(h, LATER);
    let new = with(h, |s, x: &mut Tree| {
        let f = edit::face(s, h);
        x.tall = if x.fixed > 0 { x.fixed } else { (f.asc + f.desc + 8).max(s.lists.get(x.images[0]).map_or(0, |l| l.h + 4)) };
        let v = x.rows().to_vec();
        v.into_iter().map(|r| r.0).filter(|&i| x.get(i).is_some_and(|n| n.wide == 0)).take(2000).collect::<Vec<_>>()
    }).unwrap_or_default();
    let mut w = Vec::new();
    for i in new { w.push((i, known(h, i).0)); }
    let w: Vec<_> = sizing(h, |d| w.into_iter().map(|(i, t)| (i, measure(d, &t, 0, 0x820).w().max(1))).collect());
    with(h, |_, x: &mut Tree| for (i, w) in w { if let Some(n) = x.get_mut(i) { n.wide = w; } });
    for _ in 0..2 {
        let c = area(h);
        let Some((n, wide, off, tall)) = with(h, |s, x: &mut Tree| {
            let v = x.rows().to_vec();
            let wide = v.iter().map(|&(i, deep)| left(s, x, h, deep) + x.get(i).map_or(0, |n| n.wide) + 8).max().unwrap_or(0);
            let (n, tall) = (v.len() as i32, x.tall);
            x.off = (x.off.0.clamp(0, (wide - c.w()).max(0)), x.off.1.clamp(0, (n - c.h() / tall).max(0)));
            (n, wide, x.off, tall)
        }) else { break };
        if style(h) & 0x2000 == 0 {
            let b = |max: i32, page: i32, pos: i32| scroll::Info { size: 28, mask: 7, min: 0, max: (max - 1).max(0), page, pos, track: 0 };
            scroll::set(h, 1, b(n, c.h() / tall, off.1), true);
            scroll::set(h, 0, b(wide, c.w(), off.0), true);
        }
    }
    with(h, |_, x: &mut Tree| x.busy = false);
    repaint(h);
}
/// Le voci sono cambiate: si rimette a posto fra poco, una volta sola anche se ne arrivano mille.
unsafe fn later(h: Hwnd) {
    if with(h, |_, x: &mut Tree| core::mem::replace(&mut x.stale, true)) == Some(false) { SetTimer(h, LATER, 1, 0); }
    repaint(h);
}

/// Dove comincia il nome di una voce a quella profondità.
fn left(s: &State, x: &Tree, h: Hwnd, deep: i32) -> i32 {
    let f = s.wnds.get(h).map_or(0, |w| w.style);
    let icon = s.lists.get(x.images[0]).map_or(0, |l| l.w + 4);
    4 + (deep + (f & AT_ROOT != 0) as i32) * x.indent + icon + if x.images[2] != 0 || f & CHECKS != 0 { 20 } else { 0 }
}
/// I pezzi della riga `k`: tutta, la freccia, la spunta, la figura, il nome.
fn parts(s: &State, x: &mut Tree, h: Hwnd, k: usize, c: Rect) -> Option<[Rect; 5]> {
    let (i, deep) = *x.rows().get(k)?;
    let f = s.wnds.get(h)?.style;
    let icon = s.lists.get(x.images[0]).map_or((0, 0), |l| (l.w, l.h));
    let r = Rect::size(c.w(), x.tall).at(0, (k as i32 - x.off.1) * x.tall);
    let l = left(s, x, h, deep) - x.off.0;
    let mid = |l: i32, w: i32, h: i32| Rect::size(w, h).at(l, r.t + (r.h() - h) / 2);
    let pic = if icon.0 > 0 { l - icon.0 - 4 } else { l };
    let marks = x.images[2] != 0 || f & CHECKS != 0;
    let mark = if marks { pic - 20 } else { pic };
    Some([r, if f & BUTTONS != 0 && mark >= x.indent - x.off.0 { mid(mark - 18, 16, 16) } else { Rect::default() }, if marks { mid(mark, 16, 16) } else { Rect::default() }, mid(pic, icon.0, icon.1), Rect { l, r: l + x.get(i)?.wide + 8, ..r }])
}
/// La voce sotto un punto e che pezzo è (`TVHT_…`).
unsafe fn hit(h: Hwnd, p: (i32, i32)) -> (usize, u32) {
    let c = area(h);
    with(h, |s, x: &mut Tree| {
        if !c.has(p.0, p.1) { return (0, if p.1 < 0 { 0x100 } else if p.1 >= c.b { 0x200 } else if p.0 < 0 { 0x800 } else { 0x400 }); }
        let k = (p.1 / x.tall + x.off.1) as usize;
        let Some(v) = parts(s, x, h, k, c) else { return (0, 1) };
        let what = [(1, 0x10), (2, 0x40), (3, 2), (4, 4)].into_iter().find(|&(k, _): &(usize, u32)| v[k].has(p.0, p.1)).map_or(if p.0 < v[4].l { 8 } else { 0x20 }, |x| x.1);
        (x.rows()[k].0, what)
    }).unwrap_or((0, 1))
}

unsafe fn see(h: Hwnd, i: usize) {
    // Chi la contiene si apre.
    let mut up = with(h, |_, x: &mut Tree| x.get(i).map_or(0, |n| n.up)).unwrap_or(0);
    while up != 0 {
        expand(h, up, 2, false);
        up = with(h, |_, x: &mut Tree| x.get(up).map_or(0, |n| n.up)).unwrap_or(0);
    }
    let c = area(h);
    with(h, |_, x: &mut Tree| if let Some(k) = x.row(i) { x.off.1 = x.off.1.min(k as i32).max(k as i32 + 1 - (c.h() / x.tall).max(1)); });
    lay(h);
}
/// Sceglie `i`; `how` 1 col mouse, 2 coi tasti. Il programma può dire di no.
unsafe fn choose(h: Hwnd, i: usize, how: u32) -> bool {
    let old = with(h, |_, x: &mut Tree| x.cur).unwrap_or(0);
    if old != i {
        if event(h, (-401, -450), how, old, i, (0, 0)) != 0 {
            return false;
        }
        with(h, |_, x: &mut Tree| {
            if let Some(n) = x.get_mut(old) { n.state &= !ON; }
            if let Some(n) = x.get_mut(i).filter(|_| i > 0) { n.state |= ON; }
            x.cur = i;
        });
        repaint(h);
        event(h, (-402, -451), how, old, i, (0, 0));
    }
    if i > 0 { see(h, i); }
    true
}
/// Apre (2), chiude (1) o cambia (3); con 0x8000 toglie anche quello che ha dentro. `user`: lo fa la persona.
unsafe fn expand(h: Hwnd, i: usize, how: u32, user: bool) -> bool {
    let Some(state) = with(h, |_, x: &mut Tree| x.get(i).map(|n| n.state)).flatten().filter(|_| i > 0) else { return false };
    let open = match how & 3 { 3 => state & OPEN == 0, k => k == 2 };
    if open == (state & OPEN != 0) || open && !known(h, i).3 {
        return false;
    }
    let act = if open { 2 } else { 1 };
    let say = user || state & ONCE == 0 || !open;
    if say && event(h, (-405, -454), act, 0, i, (0, 0)) != 0 {
        return false;
    }
    if !open && with(h, |_, x: &mut Tree| x.cur != i && x.under(x.cur, i)) == Some(true) { choose(h, i, 0); }
    with(h, |_, x: &mut Tree| { if let Some(n) = x.get_mut(i) { n.state = if open { n.state | OPEN | ONCE } else { n.state & !OPEN } } x.stale = true });
    if how & 0x8000 != 0 && !open {
        for k in with(h, |_, x: &mut Tree| x.get(i).map(|n| n.v.clone())).flatten().unwrap_or_default() { remove(h, k); }
        with(h, |_, x: &mut Tree| if let Some(n) = x.get_mut(i) { n.state &= !ONCE });
    }
    lay(h);
    if say { event(h, (-406, -455), act, 0, i, (0, 0)); }
    true
}
unsafe fn check(h: Hwnd, i: usize) {
    with(h, |_, x: &mut Tree| if let Some(n) = x.get_mut(i) { n.state = n.state & !MARK | if n.state & MARK == 0x2000 { 0x1000 } else { 0x2000 } });
    repaint(h);
}

/// Toglie una voce con tutto quello che ha dentro; la radice: tutte.
unsafe fn remove(h: Hwnd, i: usize) {
    let next = with(h, |_, x: &mut Tree| if x.cur != 0 && x.under(x.cur, i) { Some(match () { _ if i == 0 => 0, _ if x.near(i, 1) != 0 => x.near(i, 1), _ if x.near(i, -1) != 0 => x.near(i, -1), _ => x.get(i).map_or(0, |n| n.up) }) } else { None }).flatten();
    if let Some(n) = next { if !choose(h, n, 0) { with(h, |_, x: &mut Tree| x.cur = 0); } }
    // Prima le più interne.
    let mut all = Vec::from([i]);
    let mut k = 0;
    while k < all.len() {
        all.extend(with(h, |_, x: &mut Tree| x.get(all[k]).map(|n| n.v.clone())).flatten().unwrap_or_default());
        k += 1;
    }
    for &k in all.iter().rev().filter(|&&k| k != 0) { event(h, (-409, -458), 0, k, 0, (0, 0)); }
    with(h, |_, x: &mut Tree| {
        let up = x.get(i).map_or(0, |n| n.up);
        if let Some(p) = x.get_mut(up) { if i == 0 { p.v.clear() } else { p.v.retain(|&k| k != i) } if p.v.is_empty() { p.state &= !OPEN; p.inside = 0; } }
        for &k in all.iter().filter(|&&k| k != 0) { x.v[k] = None; if x.drop == k { x.drop = 0; } }
    });
    later(h);
}

/// Mette o cambia una voce coi campi che il programma ha riempito.
unsafe fn fill(h: Hwnd, i: usize, p: &Item, big: bool) -> bool {
    let t = (p.mask & 1 != 0).then(|| given(p.text, big));
    let ok = with(h, |_, x: &mut Tree| {
        let n = x.get_mut(i).filter(|_| i > 0)?;
        if let Some(t) = t { n.text = t; n.wide = 0; }
        if p.mask & 2 != 0 { n.image = p.image; }
        if p.mask & 4 != 0 { n.param = p.param; }
        if p.mask & 8 != 0 { let which = p.which & !ON; n.state = n.state & !which | p.state & which; }
        if p.mask & 0x20 != 0 { n.chosen = p.chosen; }
        if p.mask & 0x40 != 0 { n.inside = p.inside; }
        Some(())
    }).flatten().is_some();
    if p.mask & 9 != 0 { later(h) } else { repaint(h) }
    ok
}
unsafe fn sort(h: Hwnd, up: usize, mut after: impl FnMut(usize, usize) -> bool) {
    let v = with(h, |_, x: &mut Tree| x.get(up).map(|n| n.v.clone())).flatten().unwrap_or_default();
    let to = common::order(v.len(), |a, b| after(v[a], v[b]));
    with(h, |_, x: &mut Tree| if let Some(n) = x.get_mut(up) { if n.v.len() == to.len() { n.v = to.iter().map(|&k| v[k]).collect(); } });
    later(h);
}

unsafe fn begin(h: Hwnd, i: usize) -> Hwnd {
    if i == 0 {
        return 0;
    }
    SetFocus(h);
    let t = known(h, i).0;
    if info(h, (-410, -459), 1, i, Some(&t)).0 != 0 {
        return 0;
    }
    see(h, i);
    let c = area(h);
    let r = with(h, |s, x: &mut Tree| { let k = x.row(i)?; parts(s, x, h, k, c) }).flatten().map_or(Rect::default(), |v| v[4]);
    let e = rename(h, Rect { r: (r.r + 40).min(c.r).max(r.l + 60), ..r }, &t);
    with(h, |_, x: &mut Tree| x.edit = (e, i));
    e
}

unsafe fn draw(h: Hwnd, d: usize, c: Rect) {
    let f = style(h);
    let Some((colors, images, cur, drop, from, tall)) = with(h, |_, x: &mut Tree| (x.colors, x.images, x.cur, x.drop, x.off.1 as usize, x.tall)) else { return };
    let ground = |r: Rect, k: u32| { look(d, r, |j, o| j.pen().fill(o, &draw::Ink::Solid(draw::swap(k)))); };
    ground(c, colors[0]);
    let all = custom(h, 1, d, c, 0, 0, 0, (colors[1], colors[0]), 0);
    let focus = st(|s| s.focus == h);
    for k in from..from + (c.h() / tall) as usize + 1 {
        let Some((i, deep, v, state, param)) = with(h, |s, x: &mut Tree| { let v = parts(s, x, h, k, c)?; let (i, deep) = x.rows()[k]; x.get(i).map(|n| (i, deep, v, n.state, n.param)) }).flatten() else { return };
        let on = i == cur && (focus || f & ALWAYS != 0);
        let how = on as u32 | ((i == cur && focus) as u32) << 4;
        let p = if all.reply & 0x20 != 0 { custom(h, 0x1_0001, d, v[0], i * 8, how, param, (colors[1], colors[0]), deep) } else { common::Paint { reply: 0, fg: colors[1], bg: colors[0] } };
        if p.reply & 4 != 0 {
            continue;
        }
        let (t, image, chosen, inside) = known(h, i);
        let sel = if f & FULL != 0 { v[0].grow(-2, 0) } else { Rect { l: v[4].l - 4, ..v[4] } };
        if on { look(d, sel, |j, o| slab(&j.pen(), o, 6.0, if focus { 0xDD_E5FB } else { 0xE3_E4E5 }, if focus { 0xDD_E5FB } else { 0xE3_E4E5 }, 0.0)); } else if p.bg != colors[0] && p.bg != u32::MAX { ground(sel, p.bg); }
        if i == drop { look(d, sel, |j, o| outline(&j.pen(), o, BLUE)); }
        if inside && v[1].w() > 0 { look(d, v[1], |j, o| arrow(j, o, if state & OPEN != 0 { 1 } else { 3 }, GREY)); }
        if v[2].w() > 0 {
            let n = (state & MARK) >> 12;
            if images[2] != 0 { common::ImageList_Draw(images[2], n as i32, d, v[2].l, v[2].t, 1); }
            else if n > 0 { look(d, v[2], |j, o| look::check(j, o, false, How { on: (n == 2) as u8, ..How::default() })); }
        }
        common::ImageList_Draw(images[0], if i == cur { chosen } else { image }, d, v[3].l, v[3].t, 1);
        dc::SetTextColor(d, if state & CUT != 0 { draw::swap(GREY) } else { p.fg });
        write(d, &t, Rect { r: v[4].r + 200, ..v[4] }, 0x824);
        // Il neretto: una seconda passata, un punto più in là.
        if state & 0x10 != 0 { write(d, &t, Rect { l: v[4].l + 1, r: v[4].r + 200, ..v[4] }, 0x824); }
        if p.reply & 0x10 != 0 { custom(h, 0x1_0002, d, v[0], i * 8, how, param, (p.fg, p.bg), deep); }
    }
}

unsafe fn key(h: Hwnd, w: usize) -> bool {
    let page = area(h).h();
    let Some((cur, k, n, page, open)) = with(h, |_, x: &mut Tree| { let k = x.row(x.cur); (x.cur, k.unwrap_or(0) as i32, x.rows().len() as i32, (page / x.tall - 1).max(1), x.get(x.cur).is_some_and(|n| n.state & OPEN != 0)) }) else { return false };
    let to = match w {
        0x26 => k - 1,
        0x28 => k + 1,
        0x21 => k - page,
        0x22 => k + page,
        0x24 => 0,
        0x23 => n - 1,
        // A sinistra si chiude, o si va a chi la contiene; a destra si apre, o si entra.
        0x25 | 8 => {
            if w == 0x25 && open { return expand(h, cur, 1, true); }
            let up = with(h, |_, x: &mut Tree| x.get(cur).map_or(0, |n| n.up)).unwrap_or(0);
            return up == 0 || choose(h, up, 2);
        }
        0x27 if !open => { expand(h, cur, 2, true); return true }
        0x27 => k + 1,
        0x6B => { expand(h, cur, 2, true); return true }
        0x6D => { expand(h, cur, 1, true); return true }
        0x0D => { notify(h, -4, &[]); return true }
        0x20 if style(h) & CHECKS != 0 => { check(h, cur); return true }
        _ => return false,
    };
    let i = with(h, |_, x: &mut Tree| x.rows().get(to.clamp(0, (n - 1).max(0)) as usize).map_or(0, |r| r.0)).unwrap_or(0);
    if i != 0 { choose(h, i, 2); }
    true
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let get = |f: &dyn Fn(&mut Tree) -> isize| with(h, |_, x: &mut Tree| f(x)).unwrap_or(0);
    // La voce che il programma nomina.
    let of = |n: usize| with(h, |_, x: &mut Tree| x.find(n)).unwrap_or(0);
    let (m, big) = match m { 0x1132 => (0x1100, true), 0x113E => (0x110C, true), 0x113F => (0x110D, true), 0x1141 => (0x110E, true), m => (m, false) };
    match m {
        0x81 => {
            let root = Node { state: OPEN, ..Node::default() };
            born(h, Tree { v: Vec::from([Some(Box::new(root))]), rows: Vec::new(), stale: false, cur: 0, drop: 0, tall: 24, fixed: 0, indent: 19, off: (0, 0), images: [0; 3], colors: [dc::GetSysColor(5), dc::GetSysColor(8)], edit: (0, 0), typed: (Vec::new(), 0), tips: 0, ex: 0, busy: false });
            st(|s| if let Some(w) = s.wnds.get_mut(h) { w.style |= WS_CLIPCHILDREN });
            return base(h, m, w, l);
        }
        2 => remove(h, 0),
        5 | 0x7D => lay(h),
        0x30 => { base(h, m, w, l); with(h, |_, x: &mut Tree| x.v.iter_mut().flatten().for_each(|n| n.wide = 0)); lay(h) }
        0xB => { base(h, m, w, l); if w != 0 { lay(h); } }
        0x87 => return 0x81,
        7 | 8 => {
            // Con la tastiera si parte dalla prima.
            if m == 7 { let i = get(&|x| if x.cur == 0 { x.rows().first().map_or(0, |r| r.0 as isize) } else { 0 }); if i != 0 { choose(h, i as usize, 0); } }
            repaint(h);
            notify(h, -(m as i32), &[]);
        }
        0xF | 0x318 => painting(h, w, |d, c| draw(h, d, c)),
        NAMED => {
            let (e, i) = with(h, |_, x: &mut Tree| core::mem::take(&mut x.edit)).unwrap_or_default();
            if e != 0 {
                let t = named(e);
                let t = (w != 0).then_some(&t[..]);
                if let (1.., Some(t)) = (info(h, (-411, -460), 1, i, t).0, t) { with(h, |_, x: &mut Tree| if let Some(n) = x.get_mut(i).filter(|n| n.text.is_some()) { (n.text, n.wide) = (Some(t.to_vec()), 0) }); }
                lay(h);
            }
        }
        0x113 if w == LATER => lay(h),
        0x113 if w == RENAME => { KillTimer(h, RENAME); begin(h, get(&|x| x.cur as isize) as usize); }
        0x201 | 0x203 => {
            KillTimer(h, RENAME);
            let p = point(l);
            let (i, what) = hit(h, p);
            let (had, was) = (GetFocus() == h, get(&|x| x.cur as isize) as usize == i && i != 0);
            SetFocus(h);
            let body = what & 6 != 0 || style(h) & FULL != 0 && what & 0x28 != 0;
            if what == 0x10 && known(h, i).3 { expand(h, i, 3, true); return 0; }
            if m == 0x203 {
                if notify(h, -3, &[]) == 0 && body { expand(h, i, 3, true); }
                return 0;
            }
            if what == 0x40 && style(h) & CHECKS != 0 { if notify(h, -2, &[]) == 0 { check(h, i); } return 0; }
            if body {
                // Un trascinamento lo guida il programma; se no la voce si sceglie.
                let mut dragged = false;
                if st(|s| s.keys[1] & 0x80 != 0) && style(h) & 0x10 == 0 {
                    SetCapture(h);
                    modal(h, |m| match m {
                        Some(m) if m.msg == 0x200 => { let q = point(m.l); dragged = (q.0 - p.0).abs() > 4 || (q.1 - p.1).abs() > 4; !dragged }
                        Some(m) if m.msg == 0x202 => false,
                        _ => true,
                    });
                    if GetCapture() == h { ReleaseCapture(); }
                }
                if dragged { event(h, (-407, -456), 0, 0, i, p); return 0; }
                choose(h, i, 1);
            }
            if notify(h, -2, &[]) == 0 && had && was && what == 4 && style(h) & EDITS != 0 { SetTimer(h, RENAME, 500, 0); }
        }
        // Col tasto destro la voce si segna, ma la scelta resta dov'era.
        0x204 => { let i = hit(h, point(l)).0; SetFocus(h); get(&|x| { x.drop = i; 0 }); repaint(h); }
        0x205 => {
            let r = if notify(h, -5, &[]) == 0 { base(h, m, w, l) } else { 0 };
            get(&|x| { x.drop = 0; 0 });
            repaint(h);
            return r;
        }
        0x100 => {
            if notify(h, -412, &[w & 0xFFFF]) != 0 { return 0; }
            if !key(h, w) { return base(h, m, w, l); }
        }
        0x102 if w > 32 => {
            let now = GetTickCount64();
            let Some((t, k, v)) = with(h, |_, x: &mut Tree| {
                if now - x.typed.1 > 1000 { x.typed.0.clear(); }
                x.typed.0.push(w as u16);
                x.typed.1 = now;
                (lower(&x.typed.0), x.row(x.cur).unwrap_or(0), x.rows().iter().map(|r| r.0).collect::<Vec<_>>())
            }) else { return 0 };
            let same = t.iter().all(|c| *c == t[0]);
            for i in 0..v.len() {
                let i = v[(k + i + same as usize) % v.len()];
                if lower(&known(h, i).0).starts_with(if same { &t[..1] } else { &t }) { choose(h, i, 2); break; }
            }
        }
        0x102 => {}
        0x20A => { let by = (w as i32 >> 16) / 40; get(&|x| { x.off.1 -= by; 0 }); lay(h) }
        0x114 | 0x115 => {
            let v = (m & 1) as i32;
            let mut p = scroll::Info { size: 28, mask: 23, min: 0, max: 0, page: 0, pos: 0, track: 0 };
            scroll::GetScrollInfo(h, v, &mut p);
            let one = if v == 1 { 1 } else { 16 };
            let to = match w & 0xFFFF { 0 => p.pos - one, 1 => p.pos + one, 2 => p.pos - p.page, 3 => p.pos + p.page, 4 | 5 => p.track, 6 => 0, 7 => p.max, _ => p.pos };
            get(&|x| { if v == 1 { x.off.1 = to } else { x.off.0 = to } 0 });
            lay(h);
        }
        // `TVINSERTSTRUCT`: dentro a chi, dopo di chi, la voce.
        0x1100 => {
            let (up, after) = *(l as *const (usize, usize));
            let p = &*((l + 2 * P as isize) as *const Item);
            let up = of(up);
            let t = if after as i32 == -0xFFFD { Some(lower(&given(p.text, big).unwrap_or_default())) } else { None };
            // In ordine: davanti alla prima che viene dopo.
            let mut at = usize::MAX;
            if let Some(t) = t {
                for (k, i) in with(h, |_, x: &mut Tree| x.get(up).map(|n| n.v.clone())).flatten().unwrap_or_default().into_iter().enumerate() {
                    if lower(&known(h, i).0) > t { at = k; break; }
                }
            }
            let checks = style(h) & CHECKS != 0;
            let i = with(h, |_, x: &mut Tree| {
                let i = x.v.len();
                let a = x.find(after);
                x.v.push(Some(Box::new(Node { text: Some(Vec::new()), up, state: if checks { 0x1000 } else { 0 }, ..Node::default() })));
                let n = x.get_mut(up)?;
                let at = if after as i32 == -0xFFFF { 0 } else if at != usize::MAX { at } else { n.v.iter().position(|&k| k == a).map_or(n.v.len(), |k| k + 1) };
                n.v.insert(at, i);
                Some(i)
            }).flatten().unwrap_or(0);
            fill(h, i, p, big);
            later(h);
            return (i * 8) as isize;
        }
        0x1101 => { let i = of(l as usize); if i == 0 && l != 0 && l as i32 != -0x1_0000 { return 0; } remove(h, i); return 1 }
        0x1102 => return expand(h, of(l as usize), w as u32, false) as isize,
        0x1104 => {
            let i = of(*(l as *const usize));
            let c = area(h);
            let v = with(h, |s, x: &mut Tree| { let k = x.row(i)?; parts(s, x, h, k, c) }).flatten();
            return v.map(|v| *(l as *mut Rect) = if w != 0 { v[4] } else { v[0] }).is_some() as isize;
        }
        0x1105 => return get(&|x| x.v.iter().skip(1).flatten().count() as isize),
        0x1106 => return get(&|x| x.indent as isize),
        0x1107 => { get(&|x| { x.indent = (w as i32).clamp(8, 200); 0 }); lay(h) }
        0x1108 => return get(&|x| x.images.get(w).map_or(0, |&i| i as isize)),
        0x1109 => { let old = get(&|x| x.images.get_mut(w).map_or(0, |i| core::mem::replace(i, l as usize) as isize)); lay(h); return old }
        // Un'altra voce, partendo da questa.
        0x110A => {
            let page = area(h).h();
            return get(&|x| {
                let i = x.find(l as usize);
                let row = |x: &mut Tree, by: isize| x.row(i).and_then(|k| x.rows().get(k.checked_add_signed(by)?).map(|r| r.0)).unwrap_or(0);
                8 * match w {
                    0 => x.get(0).and_then(|n| n.v.first().copied()).unwrap_or(0),
                    1 => x.near(i, 1),
                    2 => x.near(i, -1),
                    3 => x.get(i).map_or(0, |n| n.up),
                    4 => x.get(i).and_then(|n| n.v.first().copied()).unwrap_or(0),
                    5 => { let k = x.off.1 as usize; x.rows().get(k).map_or(0, |r| r.0) }
                    6 => row(x, 1),
                    7 => row(x, -1),
                    8 => x.drop,
                    9 => x.cur,
                    10 => { let _ = page; x.rows().last().map_or(0, |r| r.0) }
                    _ => 0,
                } as isize
            });
        }
        0x110B => {
            let i = of(l as usize);
            match w & 0xF {
                9 => return choose(h, i, 0) as isize,
                8 => { get(&|x| { x.drop = i; 0 }); repaint(h) }
                5 => { see(h, i); get(&|x| { x.off.1 = x.row(i).unwrap_or(0) as i32; 0 }); lay(h) }
                _ => return 0,
            }
            return 1;
        }
        0x110C => {
            let p = &mut *(l as *mut Item);
            let i = of(p.h);
            if i == 0 { return 0; }
            let own = with(h, |_, x: &mut Tree| x.pack(i)).unwrap_or_default();
            if p.mask & 0x63 != 0 {
                let (t, a, b, k) = known(h, i);
                if p.mask & 1 != 0 { give(&t, p.text, p.cap.max(0) as usize, big); }
                if p.mask & 2 != 0 { p.image = a; }
                if p.mask & 0x20 != 0 { p.chosen = b; }
                if p.mask & 0x40 != 0 { p.inside = k as i32; }
            }
            if p.mask & 4 != 0 { p.param = own.param; }
            if p.mask & 8 != 0 { p.state = own.state & if p.which == 0 { u32::MAX } else { p.which }; }
            return 1;
        }
        0x110D => { let p = &*(l as *const Item); let i = of(p.h); return fill(h, i, p, big) as isize }
        0x110E => return begin(h, of(l as usize)) as isize,
        0x110F => return get(&|x| x.edit.0 as isize),
        0x1110 => { let n = area(h).h(); return get(&|x| (n / x.tall) as isize) }
        0x1111 => {
            #[repr(C)]
            struct Hit { p: (i32, i32), what: u32, h: usize }
            let p = &mut *(l as *mut Hit);
            let (i, what) = hit(h, p.p);
            (p.h, p.what) = (i * 8, what);
            return p.h as isize;
        }
        0x1113 => { sort(h, of(l as usize), |a, b| lower(&known(h, a).0) > lower(&known(h, b).0)); return 1 }
        0x1114 => { let i = of(l as usize); if i != 0 { see(h, i); } return 1 }
        0x1115 => {
            let (up, f, data) = *(l as *const (usize, usize, isize));
            let f: unsafe extern "system" fn(isize, isize, isize) -> i32 = core::mem::transmute(f);
            let param = |i: usize| with(h, |_, x: &mut Tree| x.get(i).map_or(0, |n| n.param)).unwrap_or(0);
            sort(h, of(up), |a, b| f(param(a), param(b), data) > 0);
            return 1;
        }
        0x1116 => { let e = get(&|x| x.edit.0 as isize) as usize; if e != 0 { send(h, NAMED, (w == 0) as usize, 0); } return 1 }
        0x1118 => return get(&|x| core::mem::replace(&mut x.tips, w) as isize),
        0x1119 => return get(&|x| x.tips as isize),
        0x111B => { let old = get(&|x| core::mem::replace(&mut x.fixed, (w as i16 as i32).clamp(0, 512)) as isize); lay(h); return old }
        0x111C => return get(&|x| x.tall as isize),
        // Colori: fondo e testo; -1 quello di sempre.
        0x111D | 0x111E => { let k = (m == 0x111E) as usize; let c = if l as i32 == -1 { dc::GetSysColor([5, 8][k]) } else { l as u32 }; let old = get(&|x| core::mem::replace(&mut x.colors[k], c) as isize); repaint(h); return old }
        0x111F | 0x1120 => return get(&|x| x.colors[(m == 0x1120) as usize] as isize),
        0x1127 => { let i = of(w); return get(&|x| x.get(i).map_or(0, |n| n.state as isize)) & l }
        0x112C => return get(&|x| { let old = x.ex; x.ex = if w == 0 { l as u32 } else { old & !(w as u32) | l as u32 & w as u32 }; old as isize }),
        0x112D => return get(&|x| x.ex as isize),
        _ => return base(h, m, w, l),
    }
    0
}
