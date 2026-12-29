//! I menu di Windows. Il programma li costruisce qui; a mostrarli è la scrivania, coi suoi: la barra di una finestra sta
//! dove stanno i menu di ogni app, e quelli del tasto destro si aprono come gli altri. Le voci disegnate dal programma si
//! vedono come testo.
use crate::msg::{self, send, Msg};
use crate::wnd::*;
use crate::*;

const POPUP: u32 = 0x10;
const SEPARATOR: u32 = 0x800;
const OWNER_DRAW: u32 = 0x100;
const BY_POSITION: u32 = 0x400;
/// I pezzi di `MF_…` che sono il genere di una voce, e quelli che sono come sta.
const KIND: u32 = 0x6B64;
const STATE: u32 = 0x108B;

#[derive(Clone, Default)]
pub struct Item {
    kind: u32,
    state: u32,
    id: u32,
    sub: usize,
    data: usize,
    text: Vec<u16>,
    marks: [usize; 2],
    bmp: usize,
}
#[derive(Default)]
pub struct Menu {
    v: Vec<Item>,
    /// Come `MENUINFO`: stile e dato del programma.
    style: u32,
    data: usize,
}
/// Dov'è una voce: il menu e il posto.
pub type Spot = (usize, usize);

/// La voce `i` di `m`: per posto, o per comando anche nei menu dentro.
fn find(s: &State, m: usize, i: u32, how: u32) -> Option<Spot> {
    fn deep(s: &State, m: usize, id: u32, left: u8) -> Option<Spot> {
        let v = &s.menus.get(m)?.v;
        v.iter().position(|x| x.id == id && x.sub == 0).map(|p| (m, p)).or_else(|| v.iter().filter(|x| x.sub != 0 && left > 0).find_map(|x| deep(s, x.sub, id, left - 1)))
            .or_else(|| v.iter().position(|x| x.id == id).map(|p| (m, p)))
    }
    if how & BY_POSITION != 0 { s.menus.get(m).filter(|k| (i as usize) < k.v.len()).map(|_| (m, i as usize)) } else { deep(s, m, i, 8) }
}
fn item(m: usize, i: u32, how: u32) -> Option<Item> {
    st(|s| find(s, m, i, how).map(|(m, p)| s.menus.get(m).unwrap().v[p].clone()))
}
fn change<T>(m: usize, i: u32, how: u32, f: impl FnOnce(&mut Item) -> T) -> Option<T> {
    st(|s| { let (m, p) = find(s, m, i, how)?; Some(f(&mut s.menus.get_mut(m)?.v[p])) })
}
/// Mette una voce prima di `i` (in fondo se non c'è).
fn insert(m: usize, i: u32, how: u32, x: Item) -> i32 {
    st(|s| {
        let (m, p) = find(s, m, i, how).unwrap_or((m, usize::MAX));
        s.menus.get_mut(m).map_or(0, |k| { k.v.insert(p.min(k.v.len()), x); 1 })
    })
}
/// Una voce detta con `MF_…`.
unsafe fn simple(f: u32, id: usize, t: usize, wide: bool) -> Item {
    let mut x = Item { kind: f & KIND, state: f & STATE, id: id as u32, ..Item::default() };
    if f & POPUP != 0 { x.sub = id; }
    match () {
        _ if f & OWNER_DRAW != 0 => x.data = t,
        _ if f & 4 != 0 => x.bmp = t,
        _ if f & SEPARATOR == 0 => x.text = text(t, wide),
        _ => {}
    }
    if t == 0 && f & (POPUP | OWNER_DRAW | 4) == 0 && id == 0 { x.kind |= SEPARATOR; }
    x
}
unsafe fn text(t: usize, wide: bool) -> Vec<u16> {
    if wide { units(t as *const u16).to_vec() } else { let mut v = wide_ptr(t as *const u8); v.pop(); v }
}
fn destroy(s: &mut State, m: usize) -> bool {
    let k = s.menus.remove(m);
    k.map(|k| k.v.iter().filter(|x| x.sub != 0).for_each(|x| { destroy(s, x.sub); })).is_some()
}
pub fn gone(s: &mut State, w: &Wnd) {
    [w.id, w.system].into_iter().filter(|&m| m != 0).for_each(|m| { destroy(s, m); });
}

// ---- Verso la scrivania ----

/// Le voci in fila, ognuna col suo livello: `0` e il livello, `@` e com'è (1 spenta, 2 con la spunta, 4 un filo, 8 ha un
/// menu dentro), il testo.
fn list(s: &State, m: usize, level: u16, out: &mut Vec<u16>, spots: &mut Vec<Spot>, which: fn(&Item) -> bool) {
    let Some(k) = s.menus.get(m) else { return };
    for (p, x) in k.v.iter().enumerate().filter(|x| which(x.1)) {
        let line = x.kind & SEPARATOR != 0;
        out.push(0x30 + level);
        out.push(0x40 + (x.state & 3 != 0) as u16 + 2 * (x.state & 8 != 0) as u16 + 4 * line as u16 + 8 * (x.sub != 0) as u16);
        // `&` segna la lettera per la tastiera, `&&` è lui.
        let mut and = false;
        out.extend(x.text.iter().copied().filter(|&c| { and = c == 0x26 && !and; !and && (c >= 0x20 || c == 9) }));
        out.push(10);
        spots.push((m, p));
        if x.sub != 0 && level < 8 {
            list(s, x.sub, level + 1, out, spots, |_| true);
        }
    }
}
/// Il programma mette a posto i menu prima che si vedano (`WM_INITMENUPOPUP`).
unsafe fn ready(h: Hwnd, m: usize, level: u8) {
    for p in 0.. {
        let Some(sub) = st(|s| s.menus.get(m).and_then(|k| k.v.get(p)).map(|x| x.sub)) else { return };
        if sub != 0 && level < 8 {
            send(h, 0x117, sub, p as isize);
            ready(h, sub, level + 1);
        }
    }
}
/// Dà alla scrivania la barra dei menu di `h`, con in fondo quello che il programma ha aggiunto al menu di sistema.
pub unsafe fn bar(h: Hwnd) {
    let more = if dlg::italian() { "0HAltro\n" } else { "0HMore\n" };
    let t = st(|s| {
        let w = s.wnds.get(h).filter(|w| w.parent == 0 && w.open)?;
        let (menu, system, had) = (w.id, w.system, !w.spots.is_empty());
        let (mut t, mut spots) = (Vec::new(), Vec::new());
        list(s, menu, 0, &mut t, &mut spots, |_| true);
        if s.menus.get(system).is_some_and(|k| k.v.iter().any(extra)) {
            spots.push((0, 0));
            t.extend(more.encode_utf16());
            list(s, system, 1, &mut t, &mut spots, extra);
        }
        let any = had || !spots.is_empty();
        s.wnds.get_mut(h)?.spots = spots;
        any.then_some(t)
    });
    if let Some(t) = t { HaikuWindow(h as u32, 8, t.as_ptr() as usize, t.len()); }
}
/// Una voce del menu di sistema messa dal programma: le altre le ha già la scrivania.
fn extra(x: &Item) -> bool {
    x.id < 0xF000 && x.kind & SEPARATOR == 0
}

/// Dalla scrivania: 0 la barra di `t` sta per aprirsi, 0xFFFF il menu si è chiuso senza scegliere, o la voce scelta (da 1).
pub unsafe fn event(t: Hwnd, n: usize) -> Option<Msg> {
    if n == 0 {
        let m = st(|s| s.wnds.get(t).map_or(0, |w| w.id));
        if m != 0 { send(t, 0x116, m, 0); ready(t, m, 0); }
        bar(t);
        return None;
    }
    if st(|s| s.pick == Some(0) && { s.pick = Some(n); true }) {
        // Un messaggio vuoto, per svegliare `track`.
        return Some(Msg::default());
    }
    let spot = st(|s| s.wnds.get(t).filter(|w| w.style & WS_DISABLED == 0).and_then(|w| w.spots.get(n - 1).copied()))?;
    let system = st(|s| s.wnds.get(t).is_some_and(|w| w.system == spot.0));
    chosen(t, spot, system)
}
/// Il messaggio per una voce scelta.
fn chosen(h: Hwnd, (m, p): Spot, system: bool) -> Option<Msg> {
    st(|s| {
        let k = s.menus.get(m)?;
        let x = k.v.get(p).filter(|x| x.state & 3 == 0 && x.sub == 0)?;
        Some(match () {
            _ if system => Msg { hwnd: h, msg: 0x112, w: x.id as usize, ..Msg::default() },
            _ if k.style & 0x800_0000 != 0 => Msg { hwnd: h, msg: 0x126, w: p, l: m as isize, ..Msg::default() },
            _ => Msg { hwnd: h, msg: 0x111, w: x.id as usize & 0xFFFF, ..Msg::default() },
        })
    })
}
/// Apre `m` nel punto dello schermo e aspetta la scelta.
pub unsafe fn track(m: usize, f: u32, x: i32, y: i32, h: Hwnd) -> i32 {
    let t = st(|s| paint::top(s, h));
    if st(|s| s.menus.get(m).is_none() || s.pick.is_some() || s.wnds.get(t).is_none()) {
        return 0;
    }
    send(h, 0x211, 1, 0);
    if f & 0x80 == 0 { send(h, 0x116, m, 0); }
    send(h, 0x117, m, 0);
    ready(h, m, 0);
    let (mut v, mut spots): (Vec<u16>, _) = (alloc::format!("{x} {y}\n").encode_utf16().collect(), Vec::new());
    st(|s| { list(s, m, 0, &mut v, &mut spots, |_| true); s.pick = Some(0) });
    HaikuWindow(t as u32, 10, v.as_ptr() as usize, v.len());
    let mut g = Msg::default();
    while st(|s| s.pick == Some(0) && s.wnds.get(h).is_some()) {
        if msg::get(&mut g, 0, 0, 0) == 0 {
            msg::PostQuitMessage(g.w as i32);
            break;
        }
        msg::dispatch(&g, true);
    }
    let n = st(|s| s.pick.take()).unwrap_or(0);
    send(h, 0x125, m, 0);
    send(h, 0x212, 1, 0);
    let g = n.checked_sub(1).and_then(|n| spots.get(n)).and_then(|&p| chosen(h, p, false));
    match g {
        Some(g) if f & 0x100 != 0 => if g.msg == 0x126 { item(m, g.w as u32, BY_POSITION).map_or(0, |x| x.id as i32) } else { g.w as i32 },
        Some(g) => { msg::PostMessageW(h, g.msg, g.w, g.l); 1 }
        None => (f & 0x100 == 0) as i32,
    }
}

// ---- Risorse ----

/// Un menu dal suo modello: quello di sempre, o `MENUEX`.
unsafe fn template(d: &[u8]) -> usize {
    use res::{u16_at, u32_at};
    unsafe fn sub(d: &[u8], at: &mut usize, ex: bool) -> usize {
        let mut v = Vec::new();
        let mut last = false;
        while !last && *at + 4 <= d.len() {
            let mut x = Item::default();
            let more;
            if ex {
                *at = (*at + 3) & !3;
                (x.kind, x.state, x.id) = (u32_at(d, *at), u32_at(d, *at + 4), u32_at(d, *at + 8));
                let r = u16_at(d, *at + 12);
                *at += 14;
                (more, last) = (r & 1 != 0, r & 0x80 != 0);
            } else {
                let f = u16_at(d, *at);
                *at += 2;
                (more, last) = (f & POPUP != 0, f & 0x80 != 0);
                (x.kind, x.state) = (f & KIND, f & 0xB);
                if !more { x.id = u16_at(d, *at); *at += 2; }
            }
            while *at + 2 <= d.len() {
                let c = u16_at(d, *at) as u16;
                *at += 2;
                if c == 0 { break; }
                x.text.push(c);
            }
            if more {
                if ex { *at = ((*at + 3) & !3) + 4; }
                x.sub = sub(d, at, ex);
            } else if x.text.is_empty() && x.id == 0 {
                x.kind |= SEPARATOR;
            }
            v.push(x);
        }
        st(|s| s.menus.add(Menu { v, ..Menu::default() }))
    }
    let mut at = 4 + u16_at(d, 2) as usize;
    sub(d, &mut at, u16_at(d, 0) == 1)
}

/// `MENUITEMINFO`; `size` dice se c'è anche l'ultimo.
#[repr(C)]
pub struct Info {
    size: u32,
    mask: u32,
    kind: u32,
    state: u32,
    id: u32,
    sub: usize,
    marks: [usize; 2],
    data: usize,
    text: usize,
    n: u32,
    bmp: usize,
}
unsafe fn fill(x: &mut Item, i: &Info, wide: bool) {
    let has = |b: u32| i.mask & b != 0;
    if has(1) { x.state = i.state; }
    if has(2) { x.id = i.id; }
    if has(4) { x.sub = i.sub; }
    if has(8) { x.marks = i.marks; }
    if has(0x20) { x.data = i.data; }
    if has(0x110) { x.kind = i.kind; }
    if has(0x10) && i.kind & 4 != 0 { x.bmp = i.text; } else if has(0x50) && i.kind & (SEPARATOR | OWNER_DRAW) * has(0x10) as u32 == 0 { x.text = text(i.text, wide); }
    if has(0x80) && i.size as usize >= size_of::<Info>() { x.bmp = i.bmp; }
}
unsafe fn info(m: usize, i: u32, by: i32, o: *mut Info, wide: bool) -> i32 {
    let (Some(x), o) = (item(m, i, if by != 0 { BY_POSITION } else { 0 }), &mut *o) else { return 0 };
    let has = |b: u32| o.mask & b != 0;
    if has(1) { o.state = x.state; }
    if has(2) { o.id = x.id; }
    if has(4) { o.sub = x.sub; }
    if has(8) { o.marks = x.marks; }
    if has(0x20) { o.data = x.data; }
    if has(0x110) { o.kind = x.kind; }
    if has(0x50) {
        o.n = match (o.text, wide) {
            (0, true) => x.text.len(),
            (0, false) => narrow(&x.text).len(),
            (t, true) => copy(&x.text, t as *mut u16, o.n as usize),
            (t, false) => copy(&narrow(&x.text), t as *mut u8, o.n as usize),
        } as u32;
    }
    if has(0x80) && o.size as usize >= size_of::<Info>() { o.bmp = x.bmp; }
    1
}

w! {
    fn CreateMenu() -> usize { st(|s| s.menus.add(Menu::default())) }
    fn CreatePopupMenu() -> usize { CreateMenu() }
    fn DestroyMenu(m: usize) -> i32 { st(|s| destroy(s, m)) as i32 }
    fn IsMenu(m: usize) -> i32 { st(|s| s.menus.get(m).is_some()) as i32 }
    fn LoadMenuW(inst: usize, n: usize) -> usize { res::find(inst, n, 4).map_or(0, |d| template(d)) }
    fn LoadMenuA(inst: usize, n: *const u8) -> usize { let k = res::wname(n); LoadMenuW(inst, k.0) }
    fn LoadMenuIndirectW(p: *const u8) -> usize { if p.is_null() { 0 } else { template(core::slice::from_raw_parts(p, 1 << 16)) } }
    fn LoadMenuIndirectA(p: *const u8) -> usize { LoadMenuIndirectW(p) }

    fn AppendMenuW(m: usize, f: u32, id: usize, t: usize) -> i32 { insert(m, !0, BY_POSITION, simple(f, id, t, true)) }
    fn AppendMenuA(m: usize, f: u32, id: usize, t: usize) -> i32 { insert(m, !0, BY_POSITION, simple(f, id, t, false)) }
    fn InsertMenuW(m: usize, i: u32, f: u32, id: usize, t: usize) -> i32 { insert(m, i, f, simple(f & !BY_POSITION, id, t, true)) }
    fn InsertMenuA(m: usize, i: u32, f: u32, id: usize, t: usize) -> i32 { insert(m, i, f, simple(f & !BY_POSITION, id, t, false)) }
    fn ModifyMenuW(m: usize, i: u32, f: u32, id: usize, t: usize) -> i32 { let x = simple(f & !BY_POSITION, id, t, true); change(m, i, f, |o| *o = x).is_some() as i32 }
    fn ModifyMenuA(m: usize, i: u32, f: u32, id: usize, t: usize) -> i32 { let x = simple(f & !BY_POSITION, id, t, false); change(m, i, f, |o| *o = x).is_some() as i32 }
    fn InsertMenuItemW(m: usize, i: u32, by: i32, p: *const Info) -> i32 { let mut x = Item::default(); fill(&mut x, &*p, true); insert(m, i, if by != 0 { BY_POSITION } else { 0 }, x) }
    fn InsertMenuItemA(m: usize, i: u32, by: i32, p: *const Info) -> i32 { let mut x = Item::default(); fill(&mut x, &*p, false); insert(m, i, if by != 0 { BY_POSITION } else { 0 }, x) }
    fn SetMenuItemInfoW(m: usize, i: u32, by: i32, p: *const Info) -> i32 { change(m, i, if by != 0 { BY_POSITION } else { 0 }, |x| fill(x, &*p, true)).is_some() as i32 }
    fn SetMenuItemInfoA(m: usize, i: u32, by: i32, p: *const Info) -> i32 { change(m, i, if by != 0 { BY_POSITION } else { 0 }, |x| fill(x, &*p, false)).is_some() as i32 }
    fn GetMenuItemInfoW(m: usize, i: u32, by: i32, p: *mut Info) -> i32 { info(m, i, by, p, true) }
    fn GetMenuItemInfoA(m: usize, i: u32, by: i32, p: *mut Info) -> i32 { info(m, i, by, p, false) }
    fn RemoveMenu(m: usize, i: u32, f: u32) -> i32 { st(|s| { let Some((m, p)) = find(s, m, i, f) else { return 0 }; s.menus.get_mut(m).unwrap().v.remove(p); 1 }) }
    fn DeleteMenu(m: usize, i: u32, f: u32) -> i32 { let sub = item(m, i, f).map_or(0, |x| x.sub); let r = RemoveMenu(m, i, f); if sub != 0 { DestroyMenu(sub); } r }
    fn GetMenuItemCount(m: usize) -> i32 { st(|s| s.menus.get(m).map_or(-1, |k| k.v.len() as i32)) }
    fn GetMenuItemID(m: usize, p: i32) -> u32 { item(m, p as u32, BY_POSITION).filter(|x| x.sub == 0).map_or(!0, |x| x.id) }
    fn GetSubMenu(m: usize, p: i32) -> usize { item(m, p as u32, BY_POSITION).map_or(0, |x| x.sub) }
    fn GetMenuStringW(m: usize, i: u32, o: *mut u16, n: i32, f: u32) -> i32 {
        let Some(x) = item(m, i, f) else { return 0 };
        if o.is_null() || n == 0 { x.text.len() as i32 } else { copy(&x.text, o, n as usize) as i32 }
    }
    fn GetMenuStringA(m: usize, i: u32, o: *mut u8, n: i32, f: u32) -> i32 {
        let Some(x) = item(m, i, f) else { return 0 };
        let t = narrow(&x.text);
        if o.is_null() || n == 0 { t.len() as i32 } else { copy(&t, o, n as usize) as i32 }
    }
    fn GetMenuState(m: usize, i: u32, f: u32) -> u32 {
        let Some(x) = item(m, i, f) else { return !0 };
        (x.kind | x.state) & 0xFFFF | if x.sub != 0 { POPUP | (GetMenuItemCount(x.sub) as u32 & 0xFF) << 8 } else { 0 }
    }
    fn EnableMenuItem(m: usize, i: u32, f: u32) -> i32 { change(m, i, f, |x| { let old = x.state; x.state = old & !3 | f & 3; old as i32 & 3 }).unwrap_or(-1) }
    fn CheckMenuItem(m: usize, i: u32, f: u32) -> u32 { change(m, i, f, |x| { let old = x.state; x.state = old & !8 | f & 8; old & 8 }).unwrap_or(!0) }
    fn CheckMenuRadioItem(m: usize, a: u32, b: u32, on: u32, f: u32) -> i32 {
        (a..=b.min(a.saturating_add(0xFFFF))).for_each(|i| { change(m, i, f, |x| { x.kind |= 0x200; x.state = x.state & !8 | if i == on { 8 } else { 0 } }); });
        1
    }
    fn HiliteMenuItem(_h: Hwnd, _m: usize, _i: u32, _f: u32) -> i32 { 1 }
    fn SetMenuDefaultItem(m: usize, i: u32, by: u32) -> i32 {
        st(|s| if let Some(k) = s.menus.get_mut(m) { k.v.iter_mut().for_each(|x| x.state &= !0x1000) });
        (i == !0 || change(m, i, if by != 0 { BY_POSITION } else { 0 }, |x| x.state |= 0x1000).is_some()) as i32
    }
    fn GetMenuDefaultItem(m: usize, by: u32, _f: u32) -> u32 { st(|s| s.menus.get(m).and_then(|k| k.v.iter().enumerate().find(|x| x.1.state & 0x1000 != 0).map(|(p, x)| if by != 0 { p as u32 } else { x.id }))).unwrap_or(!0) }
    fn SetMenuItemBitmaps(m: usize, i: u32, f: u32, off: usize, on: usize) -> i32 { change(m, i, f, |x| x.marks = [on, off]).is_some() as i32 }
    fn GetMenuCheckMarkDimensions() -> i32 { 0x10_0010 }
    // `MENUINFO`: misura, che cosa, stile, altezza, fondo, aiuto, dato.
    fn SetMenuInfo(m: usize, p: *const C7<u32, u32, u32, u32, usize, u32, usize>) -> i32 { let i = &*p; st(|s| s.menus.get_mut(m).map_or(0, |k| { if i.1 & 0x10 != 0 { k.style = i.2; } if i.1 & 8 != 0 { k.data = i.6; } 1 })) }
    fn GetMenuInfo(m: usize, p: *mut C7<u32, u32, u32, u32, usize, u32, usize>) -> i32 { st(|s| s.menus.get(m).map_or(0, |k| { ((*p).2, (*p).6) = (k.style, k.data); 1 })) }
    fn GetMenuContextHelpId(_m: usize) -> u32 { 0 }
    fn SetMenuContextHelpId(_m: usize, _i: u32) -> i32 { 1 }
    fn GetMenuItemRect(_h: Hwnd, _m: usize, _i: u32, r: *mut Rect) -> i32 { *r = Rect::default(); 0 }
    fn MenuItemFromPoint(_h: Hwnd, _m: usize, _p: u64) -> i32 { -1 }
    fn GetMenuBarInfo(_h: Hwnd, _o: i32, _i: i32, _p: *mut u8) -> i32 { 0 }

    fn GetMenu(h: Hwnd) -> usize { st(|s| s.wnds.get(h).filter(|w| w.parent == 0).map_or(0, |w| w.id)) }
    fn SetMenu(h: Hwnd, m: usize) -> i32 {
        let ok = st(|s| s.wnds.get_mut(h).filter(|w| w.parent == 0).map(|w| w.id = m).is_some());
        if ok { bar(h); }
        ok as i32
    }
    fn DrawMenuBar(h: Hwnd) -> i32 { bar(h); 1 }
    fn GetSystemMenu(h: Hwnd, again: i32) -> usize {
        let old = st(|s| s.wnds.get_mut(h).map_or(0, |w| if again != 0 { core::mem::take(&mut w.system) } else { w.system }));
        if again != 0 { DestroyMenu(old); bar(h); return 0; }
        if old != 0 || IsWindow(h) == 0 { return old; }
        let t = if dlg::italian() { ["Ripristina", "Sposta", "Ridimensiona", "Riduci a icona", "Ingrandisci", "", "Chiudi\tAlt+F4"] } else { ["Restore", "Move", "Size", "Minimize", "Maximize", "", "Close\tAlt+F4"] };
        let v = [0xF120, 0xF010, 0xF000, 0xF020, 0xF030, 0, 0xF060].into_iter().zip(t).map(|(id, t)| Item { id, kind: if id == 0 { SEPARATOR } else { 0 }, text: t.encode_utf16().collect(), ..Item::default() }).collect();
        st(|s| { let m = s.menus.add(Menu { v, ..Menu::default() }); if let Some(w) = s.wnds.get_mut(h) { w.system = m; } m })
    }
    fn TrackPopupMenu(m: usize, f: u32, x: i32, y: i32, _z: i32, h: Hwnd, _r: usize) -> i32 { track(m, f, x, y, h) }
    fn TrackPopupMenuEx(m: usize, f: u32, x: i32, y: i32, h: Hwnd, _p: usize) -> i32 { track(m, f, x, y, h) }
    fn EndMenu() -> i32 { st(|s| if s.pick == Some(0) { s.pick = Some(0xFFFF); }); 1 }
}

/// Un menu di cose da fare, col loro nome; quella scelta (0: nessuna). `on`: si può.
pub unsafe fn ask(h: Hwnd, at: (i32, i32), v: &[(u32, &str, bool)]) -> u32 {
    let v = v.iter().map(|&(id, t, on)| Item { id, state: !on as u32, kind: if id == 0 { SEPARATOR } else { 0 }, text: t.encode_utf16().collect(), ..Item::default() }).collect::<Vec<_>>();
    let m = st(|s| s.menus.add(Menu { v, ..Menu::default() }));
    let r = track(m, 0x180, at.0, at.1, h);
    DestroyMenu(m);
    r as u32
}
