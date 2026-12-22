//! Le finestre dentro la finestra di Windows (MDI). Qui se ne vede una alla volta, grande quanto il posto che c'è, come
//! le schede: si passa dall'una all'altra dal menu Finestra, con Ctrl+Tab, o con le schede del programma se le ha.
use crate::ctl::{area, born, with};
use crate::msg::{send, Msg};
use crate::wnd::*;
use crate::*;

/// `WS_EX_MDICHILD`: una di loro.
pub const CHILD: u32 = 0x40;
const MAXIMIZED: u32 = 0x0100_0000;

/// La zona che le contiene (`MDICLIENT`).
#[derive(Default)]
struct Client {
    /// Il menu Finestra, e il numero della prima voce con una finestra.
    menu: usize,
    first: u32,
    /// In ordine di nascita.
    all: Vec<Hwnd>,
    active: Hwnd,
    /// Il titolo della finestra grande, senza quello di chi è davanti.
    title: Vec<u16>,
}

/// `MDICREATESTRUCT`
#[repr(C)]
struct New {
    class: *const u16,
    title: *const u16,
    owner: usize,
    r: [i32; 4],
    style: u32,
    param: isize,
}

fn active(h: Hwnd) -> Hwnd {
    with(h, |_, c: &mut Client| c.active).unwrap_or(0)
}
fn words(h: Hwnd) -> Vec<u16> {
    st(|s| s.wnds.get(h).map_or(Vec::new(), |w| w.text.clone()))
}

/// `k` va davanti (0: nessuna).
unsafe fn front(h: Hwnd, k: Hwnd) {
    let Some(old) = with(h, |_, c: &mut Client| core::mem::replace(&mut c.active, k)).filter(|&o| o != k) else { return };
    if IsWindow(old) != 0 {
        send(old, 0x86, 0, 0);
        send(old, 0x222, old, k as isize);
    }
    if IsWindow(k) != 0 {
        SetWindowPos(k, 0, 0, 0, 0, 0, 0x13);
        send(k, 0x86, 1, 0);
        send(k, 0x222, old, k as isize);
        if GetFocus() == h { SetFocus(k); } else if GetActiveWindow() == GetAncestor(h, 2) { SetFocus(h); }
    }
    names(h);
}
/// Quella prima o dopo di `k`, fra quelle che si vedono.
fn near(h: Hwnd, k: Hwnd, back: bool) -> Hwnd {
    let v = with(h, |s, c: &mut Client| c.all.iter().copied().filter(|&x| x == k || s.wnds.get(x).is_some_and(|w| w.style & WS_VISIBLE != 0)).collect::<Vec<_>>()).unwrap_or_default();
    v.iter().position(|&x| x == k).map_or(0, |i| v[(i + if back { v.len() - 1 } else { 1 }) % v.len()])
}
/// `k` sta per sparire: davanti ne va un'altra.
unsafe fn leave(h: Hwnd, k: Hwnd) {
    if active(h) == k {
        let next = near(h, k, true);
        front(h, if next == k { 0 } else { next });
    }
    with(h, |_, c: &mut Client| c.all.retain(|&x| x != k));
    names(h);
}
/// L'elenco nel menu Finestra e il titolo di quella grande.
unsafe fn names(h: Hwnd) {
    let Some((menu, first, all, active, base)) = with(h, |_, c: &mut Client| (c.menu, c.first, c.all.clone(), c.active, c.title.clone())) else { return };
    let frame = GetParent(h);
    if menu != 0 {
        let n = menu::GetMenuItemCount(menu);
        if let Some(i) = (0..n).find(|&i| menu::GetMenuItemID(menu, i) == first) {
            // Il filo che c'è davanti è nostro.
            (i - 1..n).for_each(|_| { menu::RemoveMenu(menu, i as u32 - 1, 0x400); });
        }
        for (i, &k) in all.iter().enumerate().take(20) {
            if i == 0 { menu::AppendMenuW(menu, 0x800, 0, 0); }
            let mut t = words(k);
            t.push(0);
            menu::AppendMenuW(menu, if k == active { 8 } else { 0 }, first as usize + i, t.as_ptr() as usize);
        }
        menu::bar(frame);
    }
    for (i, &k) in all.iter().enumerate() {
        st(|s| if let Some(w) = s.wnds.get_mut(k) { w.id = first as usize + i });
    }
    let t = words(active);
    let mut v = base.clone();
    if !t.is_empty() && !base.windows(t.len()).any(|x| x == t) {
        v.extend(" - [".encode_utf16().chain(t).chain([0x5D]));
    }
    if !base.is_empty() && v != words(frame) {
        v.push(0);
        DefWindowProcW(frame, 0xC, 0, v.as_ptr() as isize);
    }
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    match m {
        1 => {
            // `CLIENTCREATESTRUCT`
            let p = (*(l as *const Create)).param as *const C3<usize, u32, u32>;
            let (menu, first) = if p.is_null() { (0, 0xFF00) } else { ((*p).0, (*p).1) };
            born(h, Client { menu, first, title: words(GetParent(h)), ..Client::default() });
        }
        5 => {
            let r = area(h);
            with(h, |_, c: &mut Client| c.all.clone()).into_iter().flatten().for_each(|k| { SetWindowPos(k, 0, 0, 0, r.w(), r.h(), 0x14); });
        }
        7 => { SetFocus(active(h)); }
        0x220 => {
            let c = &*(l as *const New);
            // `MDIS_ALLCHILDSTYLES`: lo stile è tutto del programma, anche nascere nascosta.
            let style = if ctl::style(h) & 1 != 0 { c.style } else { c.style & 0x3130_0000 | WS_VISIBLE | 0xCF_0000 };
            // Nasce più piccola e poi si allarga, come su Windows: i programmi contano su due `WM_SIZE`.
            let r = area(h);
            let k = CreateWindowExW(CHILD, c.class, c.title, style | WS_CHILD | WS_CLIPSIBLINGS | MAXIMIZED, 0, 0, r.w() * 3 / 4, r.h() * 3 / 4, h, 0, c.owner, l as usize);
            SetWindowPos(k, 0, 0, 0, r.w(), r.h(), 0x14);
            return k as isize;
        }
        0x221 => { if IsWindow(w) != 0 { leave(h, w); DestroyWindow(w); } }
        0x222 => front(h, w),
        0x224 => front(h, near(h, if w != 0 { w } else { active(h) }, l != 0)),
        0x229 => { if l != 0 { *(l as *mut i32) = 1; } return active(h) as isize; }
        // `WM_MDISETMENU`: il menu della finestra grande, e quale è il menu Finestra.
        0x230 => {
            let frame = GetParent(h);
            let old = menu::GetMenu(frame);
            if l != 0 { with(h, |_, c: &mut Client| c.menu = l as usize); }
            if w != 0 { menu::SetMenu(frame, w); }
            names(h);
            return old as isize;
        }
        0x234 => { names(h); return menu::GetMenu(GetParent(h)) as isize; }
        _ => return DefWindowProcW(h, m, w, l),
    }
    0
}

/// Una finestra dentro è nata.
pub unsafe fn born_in(h: Hwnd, k: Hwnd) {
    with(h, |_, c: &mut Client| c.all.push(k));
    names(h);
}

w! {
    fn DefFrameProcW(f: Hwnd, h: Hwnd, m: u32, w: usize, l: isize) -> isize {
        if h == 0 { return DefWindowProcW(f, m, w, l); }
        match m {
            0xC => { let t = units(l as *const u16).to_vec(); with(h, |_, c: &mut Client| c.title = t); DefWindowProcW(f, m, w, l); names(h); return 1; }
            5 => { MoveWindow(h, 0, 0, l as i16 as i32, (l >> 16) as i16 as i32, 1); }
            7 => { SetFocus(h); }
            0x86 => { send(active(h), m, w, 0); return 1; }
            0x111 if l == 0 => {
                if let Some(k) = with(h, |_, c: &mut Client| c.all.get((w & 0xFFFF).wrapping_sub(c.first as usize)).copied()).flatten() { front(h, k); }
            }
            _ => return DefWindowProcW(f, m, w, l),
        }
        0
    }
    fn DefFrameProcA(f: Hwnd, h: Hwnd, m: u32, w: usize, l: isize) -> isize { if m == 0xC { DefFrameProcW(f, h, m, w, wide_ptr(l as *const u8).as_ptr() as isize) } else { DefFrameProcW(f, h, m, w, l) } }
    fn DefMDIChildProcW(k: Hwnd, m: u32, w: usize, l: isize) -> isize {
        let h = GetParent(k);
        match m {
            2 => leave(h, k),
            7 | 0x22 => front(h, k),
            0xC => { DefWindowProcW(k, m, w, l); names(h); return 1; }
            0x10 => { send(h, 0x221, k, 0); }
            // Chi le cambia misura la trova sempre grande quanto il posto che c'è.
            0x46 if (*(l as *const Pos)).flags & 3 != 3 => { let (p, r) = (&mut *(l as *mut Pos), area(h)); (p.x, p.y, p.w, p.h) = (0, 0, r.w(), r.h()); p.flags &= !3; }
            0x112 if matches!(w & 0xFFF0, 0xF040 | 0xF050) => { send(h, 0x224, k, (w & 0xFFF0 == 0xF050) as isize); }
            _ => return DefWindowProcW(k, m, w, l),
        }
        0
    }
    fn DefMDIChildProcA(k: Hwnd, m: u32, w: usize, l: isize) -> isize { ansi::to_wide(DefMDIChildProcW, k, m, w, l) }
    /// Ctrl+F4 chiude, Ctrl+Tab e Ctrl+F6 vanno alla prossima.
    fn TranslateMDISysAccel(h: Hwnd, m: *const Msg) -> i32 {
        let k = active(h);
        if !matches!((*m).msg, 0x100 | 0x104) || k == 0 || msg::GetKeyState(0x11) >= 0 || msg::GetKeyState(0x12) < 0 { return 0; }
        let what = match (*m).w { 0x73 => 0xF060, 9 | 0x75 => if msg::GetKeyState(0x10) < 0 { 0xF050 } else { 0xF040 }, _ => return 0 };
        send(k, 0x112, what, (*m).w as isize);
        1
    }
    fn CreateMDIWindowW(class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, t: i32, h: Hwnd, owner: usize, param: isize) -> Hwnd {
        send(h, 0x220, 0, &New { class, title, owner, r: [x, y, w, t], style, param } as *const New as isize) as Hwnd
    }
    fn CreateMDIWindowA(class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, t: i32, h: Hwnd, owner: usize, param: isize) -> Hwnd {
        msg::SendMessageA(h, 0x220, 0, &New { class, title, owner, r: [x, y, w, t], style, param } as *const New as isize) as Hwnd
    }
    fn CascadeWindows(_h: Hwnd, _f: u32, _r: usize, _n: u32, _k: usize) -> u16 { 0 }
    fn TileWindows(_h: Hwnd, _f: u32, _r: usize, _n: u32, _k: usize) -> u16 { 0 }
    fn ArrangeIconicWindows(_h: Hwnd) -> u32 { 0 }
}
