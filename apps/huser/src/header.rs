//! `SysHeader32`: i nomi delle colonne sopra un elenco (`view.rs`), da stringere e allargare.
use crate::common::{give, given, notify};
use crate::ctl::*;
use crate::look::*;
use crate::msg::modal;
use crate::wnd::*;
use crate::*;

pub const TALL: i32 = 28;

#[derive(Default)]
struct Col { text: Vec<u16>, w: i32, fmt: u32, image: i32, param: isize }
#[derive(Default)]
struct Head {
    v: Vec<Col>,
    /// Le colonne come si vedono da sinistra.
    order: Vec<usize>,
    images: usize,
    hot: Option<usize>,
    down: Option<usize>,
}
impl Head {
    fn rects(&self) -> Vec<Rect> {
        let mut r = alloc::vec![Rect::default(); self.v.len()];
        let mut x = 0;
        for &i in &self.order {
            r[i] = Rect::size(self.v[i].w, TALL).at(x, 0);
            x += self.v[i].w;
        }
        r
    }
}

/// `HDITEM`.
#[repr(C)]
#[derive(Default)]
pub struct Item { pub mask: u32, pub w: i32, pub text: usize, pub bmp: usize, pub cap: i32, pub fmt: u32, pub param: isize, pub image: i32, pub order: i32 }

/// Il posto e il formato di ogni colonna.
pub fn cols(h: Hwnd) -> Vec<(Rect, u32)> {
    with(h, |_, x: &mut Head| x.rects().into_iter().zip(x.v.iter().map(|c| c.fmt)).collect()).unwrap_or_default()
}
pub fn text(h: Hwnd, i: usize) -> Vec<u16> {
    with(h, |_, x: &mut Head| x.v.get(i).map(|c| c.text.clone())).flatten().unwrap_or_default()
}
/// Cambia la larghezza della colonna `i`: chi contiene i nomi lo sa, e può dire di no.
pub unsafe fn widen(h: Hwnd, i: usize, w: i32) -> bool {
    let w = w.max(0);
    let old = with(h, |_, x: &mut Head| x.v.get(i).map(|c| c.w)).flatten();
    if old.is_none() || old == Some(w) { return old.is_some(); }
    if tell(h, 0, i, 0, w) != 0 { return false; }
    with(h, |_, x: &mut Head| x.v[i].w = w);
    repaint(h);
    tell(h, 1, i, 0, w);
    true
}
/// Gli avvisi vanno coi numeri stretti o larghi: 0 cambia, 1 cambiata, 2 premuta, 3 due volte, 5 due volte sul bordo, 6 si tira, 7 lasciata.
unsafe fn tell(h: Hwnd, what: i32, i: usize, button: u32, w: i32) -> isize {
    let item = Item { mask: 1, w, ..Item::default() };
    notify(h, if common::thin(h) { -300 } else { -320 } - what, &pack(&[D(i as u32), D(button), Q(&item as *const Item as usize)]))
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    // La colonna sotto il punto, e quella di cui si tocca il bordo destro.
    let hit = |p: (i32, i32)| with(h, |_, x: &mut Head| {
        let r = x.rects();
        let edge = x.order.iter().rev().copied().find(|&i| (p.0 - r[i].r).abs() <= 4 && p.1 >= 0 && p.1 < TALL);
        (r.iter().position(|r| r.has(p.0, p.1)), edge)
    }).unwrap_or((None, None));
    let get = |f: &dyn Fn(&mut Head) -> isize| with(h, |_, x: &mut Head| f(x)).unwrap_or(0);
    match m {
        0x81 => { born(h, Head::default()); return base(h, m, w, l) }
        0x1200 => return get(&|x| x.v.len() as isize),
        // Aggiunge e cambia, coi testi stretti e con quelli larghi.
        0x1201 | 0x1204 | 0x120A | 0x120C => {
            let i = &*(l as *const Item);
            let new = matches!(m, 0x1201 | 0x120A);
            let t = (i.mask & 2 != 0).then(|| given(i.text, m >= 0x120A).unwrap_or_default());
            let at = with(h, |_, x: &mut Head| {
                let at = if new { w.min(x.v.len()) } else { w };
                if new {
                    x.v.insert(at, Col { image: -1, ..Col::default() });
                    x.order.iter_mut().for_each(|o| *o += (*o >= at) as usize);
                    x.order.insert(at.min(x.order.len()), at);
                }
                let c = x.v.get_mut(at)?;
                if i.mask & 1 != 0 { c.w = i.w.max(0); }
                if let Some(t) = t { c.text = t; }
                if i.mask & 4 != 0 { c.fmt = i.fmt; }
                if i.mask & 8 != 0 { c.param = i.param; }
                if i.mask & 32 != 0 { c.image = i.image; }
                if i.mask & 128 != 0 { x.order.retain(|&o| o != at); let to = (i.order.max(0) as usize).min(x.order.len()); x.order.insert(to, at); }
                Some(at)
            }).flatten();
            repaint(h);
            if !new && at.is_some() && i.mask & 1 != 0 { tell(h, 1, w, 0, i.w); }
            return if new { at.map_or(-1, |a| a as isize) } else { at.is_some() as isize };
        }
        0x1202 => {
            let ok = get(&|x| (w < x.v.len()).then(|| { x.v.remove(w); x.order.retain(|&o| o != w); x.order.iter_mut().for_each(|o| *o -= (*o > w) as usize); x.hot = None }).is_some() as isize);
            repaint(h);
            return ok;
        }
        0x1203 | 0x120B => {
            let i = &mut *(l as *mut Item);
            let Some((t, cw, fmt, param, image, order)) = with(h, |_, x: &mut Head| x.v.get(w).map(|c| (c.text.clone(), c.w, c.fmt, c.param, c.image, x.order.iter().position(|&o| o == w)))).flatten() else { return 0 };
            if i.mask & 1 != 0 { i.w = cw; }
            if i.mask & 2 != 0 { give(&t, i.text, i.cap as usize, m == 0x120B); }
            if i.mask & 4 != 0 { i.fmt = fmt; }
            if i.mask & 8 != 0 { i.param = param; }
            if i.mask & 32 != 0 { i.image = image; }
            if i.mask & 128 != 0 { i.order = order.unwrap_or(0) as i32; }
            return 1;
        }
        // `HDLAYOUT`: in cima a chi li contiene.
        0x1205 => {
            let p = *(l as *const (*mut Rect, *mut Pos));
            let r = *p.0;
            *p.1 = Pos { hwnd: h, after: 0, x: r.l, y: r.t, w: r.w(), h: TALL, flags: 0x14 };
            (*p.0).t += TALL;
            return 1;
        }
        0x1206 => {
            let p = &mut *(l as *mut (i32, i32, u32, i32));
            let (i, edge) = hit((p.0, p.1));
            (p.2, p.3) = match (edge, i) { (Some(e), _) => (4, e as i32), (_, Some(i)) => (2, i as i32), _ => (1, -1) };
            return p.3 as isize;
        }
        0x1207 => return get(&|x| x.rects().get(w).map(|r| *(l as *mut Rect) = *r).is_some() as isize),
        0x1208 => { let old = get(&|x| core::mem::replace(&mut x.images, l as usize) as isize); repaint(h); return old }
        0x1209 => return get(&|x| x.images as isize),
        0x120F => return get(&|x| x.order.get(w).map_or(0, |&i| i as isize)),
        0x1211 => { get(&|x| { x.order.iter().take(w).enumerate().for_each(|(k, &i)| *(l as *mut i32).add(k) = i as i32); 0 }); return 1 }
        0x1212 => {
            let v: Vec<usize> = core::slice::from_raw_parts(l as *const i32, w).iter().map(|&i| i as usize).collect();
            // Solo se le nomina tutte, una volta sola.
            let ok = get(&|x| { let ok = v.len() == x.v.len() && (0..v.len()).all(|i| v.contains(&i)); if ok { x.order = v.clone(); } ok as isize });
            repaint(h);
            return ok;
        }
        0x20 if l as i16 == 1 => {
            let mut p = st(|s| s.mouse);
            ScreenToClient(h, &mut p);
            SetCursor(res::LoadCursorW(0, if hit(p).1.is_some() { 32644 } else { 32512 }));
            return 1;
        }
        0x200 => {
            let i = hit(point(l)).0;
            if with(h, |_, x: &mut Head| core::mem::replace(&mut x.hot, i)) != Some(i) { repaint(h); }
            TrackMouseEvent(&C4(24, 2, h, 0));
        }
        0x2A3 => { get(&|x| { x.hot = None; 0 }); repaint(h) }
        0x201 | 0x203 => {
            let p = point(l);
            let (i, edge) = hit(p);
            if let Some(e) = edge {
                if m == 0x203 { tell(h, 5, e, 0, 0); return 0; }
                let from = with(h, |_, x: &mut Head| x.v[e].w).unwrap_or(0);
                if tell(h, 6, e, 0, from) != 0 { return 0; }
                SetCapture(h);
                modal(h, |m| {
                    match m {
                        Some(m) if m.msg == 0x200 => _ = widen(h, e, from + point(m.l).0 - p.0),
                        Some(m) if m.msg == 0x202 => return false,
                        _ => {}
                    }
                    true
                });
                if GetCapture() == h { ReleaseCapture(); }
                tell(h, 7, e, 0, with(h, |_, x: &mut Head| x.v.get(e).map_or(0, |c| c.w)).unwrap_or(0));
                return 0;
            }
            // Un clic su un nome: di solito mette in ordine.
            let Some(i) = i.filter(|_| style(h) & 2 != 0) else { return 0 };
            let press = |on: bool| if with(h, |_, x: &mut Head| core::mem::replace(&mut x.down, on.then_some(i))) != Some(on.then_some(i)) { repaint(h) };
            SetCapture(h);
            press(true);
            let mut inside = true;
            modal(h, |m| {
                match m {
                    Some(m) if m.msg == 0x200 => { inside = hit(point(m.l)).0 == Some(i); press(inside) }
                    Some(m) if m.msg == 0x202 => return false,
                    _ => {}
                }
                true
            });
            press(false);
            if GetCapture() == h { ReleaseCapture(); }
            if inside && m == 0x203 { tell(h, 3, i, 0, 0); }
            if inside { tell(h, 2, i, 0, 0); }
        }
        0xF | 0x318 => painting(h, w, |d, c| {
            let ground = |r: Rect, k: u32| { look(d, r, |j, o| j.pen().fill(o, &draw::Ink::Solid(k))); };
            ground(c, FACE);
            ground(Rect { t: c.b - 1, ..c }, LINE);
            let Some((v, images, hot, down)) = with(h, |_, x: &mut Head| (x.rects().into_iter().zip(x.v.iter().map(|c| (c.text.clone(), c.fmt, c.image))).collect::<Vec<_>>(), x.images, x.hot, x.down)) else { return };
            for (i, (r, (t, fmt, image))) in v.into_iter().enumerate().filter(|x| x.1 .0.w() > 0) {
                if down == Some(i) || hot == Some(i) && style(h) & 2 != 0 { look(d, Rect { r: r.r - 2, b: r.b - 3, ..r }.grow(-2, -3), |j, o| { let k = if down == Some(i) { 0xDD_DEE0 } else { 0xE9_E8E6 }; slab(&j.pen(), o, 6.0, k, k, 0.0) }); }
                ground(Rect::new(r.r - 1, r.t + 7, r.r, r.b - 8), LINE);
                let mut q = r.grow(-8, 0);
                if fmt & 0x600 != 0 { q.r -= 12; look(d, Rect { l: q.r, r: q.r + 14, ..r }, |j, o| arrow(j, o, if fmt & 0x400 != 0 { 0 } else { 1 }, GREY)); }
                if let Some((iw, ih)) = st(|s| s.lists.get(images).map(|l| (l.w, l.h))).filter(|_| fmt & 0x800 != 0 && image >= 0) {
                    common::ImageList_Draw(images, image, d, q.l, (r.h() - ih) / 2, 1);
                    q.l += iw + 4;
                }
                color(d, INK);
                write(d, &t, q, 0x8824 | match fmt & 3 { 1 => 2, 2 => 1, _ => 0 });
            }
        }),
        _ => return base(h, m, w, l),
    }
    0
}
