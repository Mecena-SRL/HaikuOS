//! `SysTabControl32`: le schede. Le pagine le tiene il programma: qui ci sono i nomi, e quale è davanti.
use crate::common::{give, given, notify};
use crate::ctl::*;
use crate::look::*;
use crate::msg::send;
use crate::wnd::*;
use crate::*;

struct Tab { text: Vec<u16>, image: i32, param: isize, state: u32, r: Rect }
struct Tabs {
    v: Vec<Tab>,
    cur: i32,
    images: usize,
    /// Misura fissa e vuoto ai lati, se il programma li dà.
    size: (i32, i32),
    pad: i32,
    /// Quanto vuoto c'è davvero ai lati dei nomi.
    side: i32,
    rows: i32,
    tips: usize,
}

const FIXED: u32 = 0x400;
const MANY: u32 = 0x200;

/// Rimette in fila le schede: più righe se il programma lo vuole, se no si stringono.
unsafe fn lay(h: Hwnd) {
    let c = area(h);
    let t: Vec<_> = with(h, |_, x: &mut Tabs| x.v.iter().map(|t| (t.text.clone(), t.image)).collect()).unwrap_or_default();
    let mut w: Vec<i32> = sizing(h, |d| t.iter().map(|(t, _)| measure(d, t, 0, 0x20).w()).collect());
    let f = style(h);
    with(h, |s, x: &mut Tabs| {
        let icon = s.lists.get(x.images).map_or((0, 0), |l| (l.w, l.h));
        let tall = if x.size.1 > 0 && f & FIXED != 0 { x.size.1 } else { 28.max(icon.1 + 10).max(x.size.1) };
        // Chi le disegna da sé conta anche sul bordo che Windows lascia (WinMerge ci mette la sua ×).
        let edge = if f & 0x2000 != 0 { 10 } else { 0 };
        for (w, (_, i)) in w.iter_mut().zip(&t) {
            *w = if f & FIXED != 0 && x.size.0 > 0 { x.size.0 } else { (*w + 2 * x.pad + edge + if *i >= 0 && icon.0 > 0 { icon.0 + 6 } else { 0 }).max(40) };
        }
        // Se non ci stanno, prima si stringe il vuoto e solo dopo i nomi.
        let over = w.iter().sum::<i32>() - c.r;
        let cut = if f & (MANY | FIXED) == 0 && over > 0 { (over / w.len() as i32 + 1).min(2 * x.pad - 8) } else { 0 }.max(0);
        w.iter_mut().for_each(|w| *w -= cut);
        x.side = (10 - (cut + 1) / 2).max(3);
        let all: i32 = w.iter().sum();
        if f & MANY == 0 && all > c.r && all > 0 { w.iter_mut().for_each(|w| *w = (*w as i64 * c.r as i64 / all as i64) as i32); }
        let (mut at, mut row) = (0, 0);
        for (t, w) in x.v.iter_mut().zip(w) {
            if f & MANY != 0 && at > 0 && at + w > c.r { (at, row) = (0, row + 1); }
            t.r = Rect::size(w, tall).at(at, row * tall);
            at += w;
        }
        x.rows = row + 1;
        // Sotto le schede, se il programma le vuole lì.
        if f & 2 != 0 { let down = c.b - x.rows * tall; x.v.iter_mut().for_each(|t| t.r = t.r.at(0, down)); }
    });
    repaint(h);
}

/// Il posto della pagina in una zona `c`.
fn page(x: &Tabs, c: Rect, below: bool) -> Rect {
    let n = x.rows * x.v.first().map_or(28, |t| t.r.h());
    if below { Rect { b: c.b - n, ..c } } else { Rect { t: c.t + n, ..c } }
}

/// I nomi delle schede, dove sta il mezzo di ognuna, e quale è davanti; `None` se `h` non è un elenco di schede.
pub fn names(h: Hwnd) -> Option<(Vec<(Vec<u16>, i32)>, i32)> {
    with(h, |_, x: &mut Tabs| (x.v.iter().map(|t| (t.text.clone(), (t.r.l + t.r.r) / 2)).collect(), x.cur.max(0)))
}

/// La persona sceglie la scheda `i`: chi contiene le schede può dire di no.
unsafe fn choose(h: Hwnd, i: i32) {
    if with(h, |_, x: &mut Tabs| x.cur) == Some(i) || notify(h, -552, &[]) != 0 {
        return;
    }
    with(h, |_, x: &mut Tabs| x.cur = i);
    repaint(h);
    notify(h, -551, &[]);
}

/// `TCITEM`.
#[repr(C)]
struct Item { mask: u32, state: u32, bits: u32, text: usize, cap: i32, image: i32, param: isize }

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let hit = |l: isize| { let p = point(l); with(h, |_, x: &mut Tabs| x.v.iter().position(|t| t.r.has(p.0, p.1))).flatten() };
    match m {
        0x81 => { born(h, Tabs { v: Vec::new(), cur: -1, images: 0, size: (0, 0), pad: 12, side: 10, rows: 1, tips: 0 }); return base(h, m, w, l) }
        5 | 0x30 => { base(h, m, w, l); lay(h) }
        0x1302 => return with(h, |_, x: &mut Tabs| x.images as isize).unwrap_or(0),
        0x1303 => { let old = with(h, |_, x: &mut Tabs| core::mem::replace(&mut x.images, l as usize)); lay(h); return old.unwrap_or(0) as isize }
        0x1304 => return with(h, |_, x: &mut Tabs| x.v.len() as isize).unwrap_or(0),
        // Leggere, cambiare, aggiungere: i numeri coi testi stretti e quelli larghi.
        0x1305 | 0x133C => {
            let i = &mut *(l as *mut Item);
            let Some((t, image, param, state)) = with(h, |_, x: &mut Tabs| x.v.get(w).map(|t| (t.text.clone(), t.image, t.param, t.state))).flatten() else { return 0 };
            if i.mask & 1 != 0 { give(&t, i.text, i.cap as usize, m == 0x133C); }
            if i.mask & 2 != 0 { i.image = image; }
            if i.mask & 8 != 0 { i.param = param; }
            if i.mask & 16 != 0 { i.state = state; }
            return 1;
        }
        0x1306 | 0x1307 | 0x133D | 0x133E => {
            let i = &*(l as *const Item);
            let (new, big) = (matches!(m, 0x1307 | 0x133E), m >= 0x133D);
            let t = (i.mask & 1 != 0).then(|| given(i.text, big).unwrap_or_default());
            let at = with(h, |_, x: &mut Tabs| {
                let at = if new {
                    let at = w.min(x.v.len());
                    x.v.insert(at, Tab { text: Vec::new(), image: -1, param: 0, state: 0, r: Rect::default() });
                    if x.cur < 0 { x.cur = 0 } else if at as i32 <= x.cur { x.cur += 1 }
                    at
                } else { w };
                let y = x.v.get_mut(at)?;
                if let Some(t) = t { y.text = t; }
                if i.mask & 2 != 0 { y.image = i.image; }
                if i.mask & 8 != 0 { y.param = i.param; }
                Some(at)
            }).flatten();
            lay(h);
            return if new { at.map_or(-1, |a| a as isize) } else { at.is_some() as isize };
        }
        0x1308 => {
            let ok = with(h, |_, x: &mut Tabs| (w < x.v.len()).then(|| { x.v.remove(w); if x.cur == w as i32 { x.cur = -1 } else if x.cur > w as i32 { x.cur -= 1 } })).flatten().is_some();
            lay(h);
            return ok as isize;
        }
        0x1309 => { with(h, |_, x: &mut Tabs| { x.v.clear(); x.cur = -1 }); lay(h); return 1 }
        0x130A => return with(h, |_, x: &mut Tabs| x.v.get(w).map(|t| *(l as *mut Rect) = t.r).is_some() as isize).unwrap_or(0),
        0x130B | 0x132F => return with(h, |_, x: &mut Tabs| x.cur as isize).unwrap_or(-1),
        0x130C | 0x1330 => { let old = with(h, |_, x: &mut Tabs| if w as i32 >= -1 && (w as i32) < x.v.len() as i32 { core::mem::replace(&mut x.cur, w as i32) } else { -1 }); repaint(h); return old.unwrap_or(-1) as isize }
        0x130D => {
            let p = &mut *(l as *mut (i32, i32, u32));
            let i = with(h, |_, x: &mut Tabs| x.v.iter().position(|t| t.r.has(p.0, p.1))).flatten();
            p.2 = if i.is_some() { 6 } else { 1 };
            return i.map_or(-1, |i| i as isize);
        }
        // Dalla finestra alla pagina, o il contrario.
        0x1328 => {
            let r = &mut *(l as *mut Rect);
            let below = style(h) & 2 != 0;
            let n = with(h, |_, x: &mut Tabs| page(x, Rect::default(), below)).unwrap_or_default();
            let k = if w != 0 { -1 } else { 1 };
            *r = Rect { l: r.l + 4 * k, t: r.t + (n.t + 4) * k, r: r.r - 4 * k, b: r.b + (n.b - 4) * k };
        }
        // Fuori dai nomi il mouse è di quello che c'è sotto.
        0x84 => {
            let mut p = point(l);
            ScreenToClient(h, &mut p);
            return if with(h, |_, x: &mut Tabs| x.v.iter().any(|t| t.r.has(p.0, p.1))) == Some(true) { 1 } else { -1 };
        }
        0x1329 => { let old = with(h, |_, x: &mut Tabs| core::mem::replace(&mut x.size, point(l))).unwrap_or((0, 0)); lay(h); return (old.0 & 0xFFFF | old.1 << 16) as isize }
        0x132B => { with(h, |_, x: &mut Tabs| x.pad = point(l).0.max(4)); lay(h) }
        0x132C => return with(h, |_, x: &mut Tabs| x.rows as isize).unwrap_or(0),
        0x132D => return with(h, |_, x: &mut Tabs| x.tips as isize).unwrap_or(0),
        0x132E => { with(h, |_, x: &mut Tabs| x.tips = w); }
        0x87 => return 1,
        7 | 8 => repaint(h),
        0x201 | 0x203 => {
            if let Some(i) = hit(l) {
                if style(h) & 0x8000 == 0 { SetFocus(h); }
                choose(h, i as i32);
            }
            notify(h, common::CLICK, &[]);
        }
        0x100 if matches!(w, 0x25 | 0x27) => {
            let Some((i, n)) = with(h, |_, x: &mut Tabs| (x.cur, x.v.len() as i32)) else { return 0 };
            if n > 0 { choose(h, (i + if w == 0x25 { -1 } else { 1 }).clamp(0, n - 1)); }
        }
        0xF | 0x318 => painting(h, w, |d, c| {
            let b = brush(h, 0x138, d);
            around(h, d);
            dc::FillRect(d, &c, b);
            let below = style(h) & 2 != 0;
            let Some((v, cur, images, pg, side)) = with(h, |_, x: &mut Tabs| (x.v.iter().map(|t| (t.r, t.text.clone(), t.image, t.param)).collect::<Vec<_>>(), x.cur, x.images, page(x, c, below), x.side)) else { return };
            let focus = st(|s| s.focus == h);
            // La pagina, e le schede appoggiate sopra: quella davanti è un tutt'uno con lei.
            if style(h) & 0x100 == 0 { look(d, pg, |j, o| ring(&j.pen(), o, 6.0, &draw::Ink::Solid(FACE), LINE)); }
            for (i, (r, t, image, param)) in v.into_iter().enumerate() {
                let on = i as i32 == cur;
                if style(h) & 0x2000 != 0 {
                    let id = st(|s| s.wnds.get(h).map_or(0, |w| w.id));
                    send(GetParent(h), 0x2B, id, &DrawItem { kind: 101, id: id as u32, item: i as u32, action: 1, state: on as u32, hwnd: h, dc: d, r, data: param as usize } as *const DrawItem as isize);
                    continue;
                }
                if on {
                    let q = if below { Rect { b: r.b - 3, ..r } } else { Rect { t: r.t + 3, ..r } };
                    look(d, q, |j, o| slab(&j.pen(), o.grow(-3, 0), 8.0, 0xDD_E5FB, if focus { BLUE } else { 0xDD_E5FB }, 1.0));
                }
                let mut q = r.grow(-side, 0);
                let icon = st(|s| s.lists.get(images).map(|l| (l.w, l.h)));
                if let Some((iw, ih)) = icon.filter(|_| image >= 0) {
                    common::ImageList_Draw(images, image, d, q.l, r.t + (r.h() - ih) / 2 + 1, 1);
                    q.l += iw + 4;
                }
                color(d, if on { BLUE } else { INK });
                write(d, &t, Rect { t: q.t + 2, ..q }, 0x4_0025);
            }
        }),
        _ => return base(h, m, w, l),
    }
    0
}
