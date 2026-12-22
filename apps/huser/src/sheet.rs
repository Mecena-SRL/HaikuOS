//! `PropertySheet`: le impostazioni a schede. Ogni pagina è un dialogo del programma; la cornice, le schede e i pulsanti sono
//! qui. Una pagina nasce la prima volta che si guarda, e dice lei se si può lasciare e se quello che c'è scritto va bene.
use crate::common::packet;
use crate::dlg::{self, add, As};
use crate::msg::send;
use crate::wnd::*;
use crate::*;

/// `PSN_…`
const ENTER: i32 = -200;
const LEAVE: i32 = -201;
const APPLY: i32 = -202;
const RESET: i32 = -203;
const MAY_CANCEL: i32 = -209;
/// Il pulsante Applica (`ID_APPLY_NOW`), e le schede (`ATL_IDC_TAB_CONTROL`).
const NOW: usize = 0x3021;
const TABS: usize = 0x3020;
const EDGE: i32 = 10;

struct Page {
    /// `PROPSHEETPAGE`, una copia.
    p: usize,
    h: Hwnd,
    title: Vec<u16>,
}
struct Sheet {
    v: Vec<Page>,
    cur: usize,
    tabs: Hwnd,
    wide: bool,
    flags: u32,
    call: usize,
    saved: bool,
}
type Call = unsafe extern "system" fn(Hwnd, u32, usize) -> u32;

unsafe fn sheet<'a>(h: Hwnd) -> &'a mut Sheet {
    match GetWindowLongPtrW(h, 16) { 0 => ExitProcess(3), p => &mut *(p as *mut Sheet) }
}
unsafe fn at<T: Copy>(p: usize, o: usize) -> T {
    ((p + o) as *const T).read_unaligned()
}
/// Un testo del programma, o il numero di uno nelle sue risorse.
unsafe fn words(inst: usize, p: usize, wide: bool) -> Vec<u16> {
    if p == 0 { return Vec::new(); }
    if !is_num(p) { return common::given(p, wide).unwrap_or_default(); }
    let mut b = [0u16; 256];
    let n = res::LoadStringW(inst, p as u32, b.as_mut_ptr(), 256);
    b[..n.max(0) as usize].to_vec()
}
/// `CreatePropertySheetPage`: la pagina si copia, perché il programma può buttare la sua.
unsafe fn keep(p: usize) -> usize {
    let n = at::<u32>(p, 0) as usize;
    let mut v = alloc::vec![0usize; n.max(104).div_ceil(8)];
    core::ptr::copy_nonoverlapping(p as *const u8, v.as_mut_ptr() as *mut u8, n);
    alloc::boxed::Box::leak(v.into_boxed_slice()).as_ptr() as usize
}
unsafe fn free(p: usize) {
    if at::<u32>(p, 4) & 0x80 != 0 { core::mem::transmute::<usize, Call>(at(p, 56))(0, 1, p); }
    let n = (at::<u32>(p, 0) as usize).max(104).div_ceil(8);
    drop(alloc::boxed::Box::from_raw(core::ptr::slice_from_raw_parts_mut(p as *mut usize, n)));
}
unsafe fn template(p: usize) -> *const u8 {
    if at::<u32>(p, 4) & 1 != 0 { at(p, 16) } else {
        let (n, name) = (at::<usize>(p, 16), if sheet_wide(p) { Vec::new() } else { wide_ptr(at(p, 16)) });
        res::find(at(p, 8), if is_num(n) || name.is_empty() { n } else { name.as_ptr() as usize }, 5).map_or(core::ptr::null(), |t| t.as_ptr())
    }
}
/// Dopo la copia, il bit più alto dice se i testi della pagina sono larghi.
const WIDE: u32 = 0x8000_0000;
unsafe fn sheet_wide(p: usize) -> bool { at::<u32>(p, 4) & WIDE != 0 }

/// Lo dice alla pagina `i`, e la sua risposta. Una pagina mai vista non ha niente da dire.
unsafe fn tell(h: Hwnd, i: usize, what: i32, l: usize) -> isize {
    let Some(p) = sheet(h).v.get(i).map(|p| p.h).filter(|&p| p != 0) else { return 0 };
    let mut n = packet(h, what, &[l]);
    n[1] = 0;
    send(p, 0x4E, 0, n.as_mut_ptr() as isize)
}
/// La pagina davanti al suo posto, sotto i nomi delle schede.
unsafe fn lay(h: Hwnd) {
    let s = sheet(h);
    let mut r = Rect::default();
    GetClientRect(s.tabs, &mut r);
    send(s.tabs, 0x1328, 0, &mut r as *mut Rect as isize);
    let r = r.at(EDGE, EDGE);
    SetWindowPos(s.v[s.cur].h, 0, r.l, r.t, r.w(), r.h(), 0x10);
}
/// Porta davanti la pagina `i`.
unsafe fn turn(h: Hwnd, i: usize) {
    let (old, tabs) = (sheet(h).v.get(sheet(h).cur).map_or(0, |p| p.h), sheet(h).tabs);
    let Some(p) = sheet(h).v.get(i).map(|p| p.p) else { return };
    if sheet(h).v[i].h == 0 {
        let wide = sheet_wide(p);
        if at::<u32>(p, 4) & 0x80 != 0 { core::mem::transmute::<usize, Call>(at(p, 56))(0, 2, p); }
        let new = dlg::make(at(p, 8), template(p), h, at(p, 40), p as isize, wide, As::Page);
        sheet(h).v[i].h = new;
    }
    let new = sheet(h).v[i].h;
    sheet(h).cur = i;
    send(tabs, 0x130C, i, 0);
    lay(h);
    tell(h, i, ENTER, 0);
    if old != new { ShowWindow(old, 0); }
    ShowWindow(new, 5);
}
/// La pagina di adesso si può lasciare?
unsafe fn may_leave(h: Hwnd) -> bool { tell(h, sheet(h).cur, LEAVE, 0) == 0 }
/// Salva: ogni pagina vista controlla e scrive le sue scelte. Chi non è contento torna davanti.
unsafe fn save(h: Hwnd, close: bool) -> bool {
    if !may_leave(h) { return false; }
    for i in 0..sheet(h).v.len() {
        if tell(h, i, APPLY, close as usize) as i32 > 0 {
            if i != sheet(h).cur { turn(h, i); }
            return false;
        }
    }
    sheet(h).saved = true;
    EnableWindow(GetDlgItem(h, NOW as i32), 0);
    true
}
unsafe fn insert(h: Hwnd, p: usize) {
    let s = sheet(h);
    let title = if at::<u32>(p, 4) & 8 != 0 { words(at(p, 8), at(p, 32), sheet_wide(p)) } else { Vec::new() };
    let t = template(p);
    let title = if title.is_empty() && !t.is_null() { dlg::about(t, h).0 } else { title };
    let mut z = title.clone();
    z.push(0);
    s.v.push(Page { p, h: 0, title });
    let (tabs, n) = (s.tabs, s.v.len() - 1);
    send(tabs, 0x133E, n, [1usize, 0, z.as_ptr() as usize, 0, 0].as_ptr() as isize);
}

unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    // La risposta di un dialogo passa da `DWLP_MSGRESULT`.
    let reply = |r: isize| { SetWindowLongPtrW(h, 0, r); 1 };
    match m {
        0x110 => {
            SetWindowLongPtrW(h, 16, l);
            let pages = core::mem::take(&mut sheet(h).v);
            sheet(h).tabs = add(h, "SysTabControl32", "", 0x1_0000 | 0x400_0000, Rect::size(100, 100).at(EDGE, EDGE), TABS);
            pages.into_iter().for_each(|p| insert(h, p.p));
            let start = sheet(h).cur;
            turn(h, start);
            // Grande quanto la pagina più grande; le lettere sono quelle della prima.
            let like = sheet(h).v.get(start).map_or(0, |p| p.h);
            let (mut a, mut b) = (240, 80);
            for p in &sheet(h).v {
                let t = template(p.p);
                if !t.is_null() && like != 0 { let (_, w, h) = dlg::about(t, like); (a, b) = (a.max(w), b.max(h)); }
            }
            let tabs = sheet(h).tabs;
            let mut r = Rect::size(a, b);
            send(tabs, 0x1328, 1, &mut r as *mut Rect as isize);
            MoveWindow(tabs, EDGE, EDGE, r.w(), r.h(), 1);
            let it = dlg::italian();
            let names: &[(&str, usize)] = if sheet(h).flags & 0x80 != 0 { &[("OK", 1), ("Annulla", 2)] } else { &[("OK", 1), ("Annulla", 2), ("Applica", NOW)] };
            let (wide, y) = (r.w().max(names.len() as i32 * 94 - 8), EDGE + r.h() + EDGE);
            for (i, (t, id)) in names.iter().enumerate() {
                let t = if it { t } else { match id { 1 => "OK", 2 => "Cancel", _ => "Apply" } };
                let x = EDGE + wide - (names.len() - i) as i32 * 94 + 8;
                let c = add(h, "button", t, 0x1_0000 | (*id == 1) as u32, Rect::size(86, 30).at(x, y), *id);
                if *id == NOW { EnableWindow(c, 0); }
            }
            send(h, 0x401, 1, 0);
            let mut o = Rect::size(wide + 2 * EDGE, y + 30 + EDGE);
            AdjustWindowRectEx(&mut o, ctl::style(h), 0, 0);
            SetWindowPos(h, 0, 0, 0, o.w(), o.h(), 0x16);
            lay(h);
            if sheet(h).flags & 0x100 != 0 { core::mem::transmute::<usize, Call>(sheet(h).call)(h, 1, 0); }
            1
        }
        0x82 => { let s = alloc::boxed::Box::from_raw(sheet(h)); SetWindowLongPtrW(h, 16, 0); s.v.iter().for_each(|p| free(p.p)); 0 }
        _ if GetWindowLongPtrW(h, 16) == 0 => 0,
        0x4E => match *(l as *const i32).add(4) {
            // `TCN_SELCHANGING` e `TCN_SELCHANGE`
            -552 => reply(!may_leave(h) as isize),
            -551 => { let i = send(sheet(h).tabs, 0x130B, 0, 0) as usize; turn(h, i); 1 }
            _ => 0,
        },
        0x111 if w >> 16 == 0 => {
            match w & 0xFFFF {
                1 => if save(h, true) { end(h) },
                NOW => { save(h, false); }
                2 => if tell(h, sheet(h).cur, MAY_CANCEL, 0) == 0 {
                    for i in 0..sheet(h).v.len() { tell(h, i, RESET, 0); }
                    end(h);
                },
                _ => return 0,
            }
            1
        }
        // `PSM_…`
        0x465 => { let s = sheet(h); let i = s.v.iter().position(|p| l != 0 && p.p == l as usize).unwrap_or(w); if may_leave(h) { turn(h, i); } reply(1) }
        0x467 => { insert(h, l as usize); reply(1) }
        0x468 | 0x46D => { EnableWindow(GetDlgItem(h, NOW as i32), (m == 0x468) as i32); 1 }
        0x46B => { let id = GetDlgItem(h, 2); SetWindowTextW(id, wide(if dlg::italian() { b"Chiudi" } else { b"Close" }).as_ptr()); 1 }
        0x46C => { let r = (0..sheet(h).v.len()).map(|i| match sheet(h).v[i].h { 0 => 0, p => send(p, m, w, l) }).find(|&r| r != 0); reply(r.unwrap_or(0)) }
        0x46E => { let ok = save(h, false); reply(ok as isize) }
        0x46F | 0x478 => { let t = common::given(l as usize, m == 0x478).unwrap_or_default(); SetWindowTextW(h, [&t[..], &[0]].concat().as_ptr()); 1 }
        0x471 => { if let Some(&id) = [1, NOW, 2].get(w.wrapping_sub(3)) { dlg::command(h, id); } 1 }
        0x474 => reply(sheet(h).tabs as isize),
        0x476 => reply(sheet(h).v.get(sheet(h).cur).map_or(0, |p| p.h) as isize),
        _ => 0,
    }
}
/// Quella che ferma chi l'ha aperta finisce; l'altra resta nascosta finché il programma non la toglie, e intanto non ha più pagine.
unsafe fn end(h: Hwnd) {
    let r = sheet(h).saved as isize;
    if sheet(h).flags & 0x400 != 0 { sheet(h).cur = usize::MAX; ShowWindow(h, 0); } else { dlg::EndDialog(h, r); }
}

unsafe fn open(p: usize, wide: bool) -> isize {
    let (flags, inst, n) = (at::<u32>(p, 4), at::<usize>(p, 16), at::<u32>(p, 40) as usize);
    // Le procedure guidate (`PSH_WIZARD…`) ancora no.
    if flags & 0x0100_6020 != 0 || n == 0 || n > 100 { return -1; }
    let mut from = at::<usize>(p, 56);
    let v: Vec<Page> = (0..n).map(|i| {
        let q = if flags & 8 != 0 { let q = copied(from, wide); from += at::<u32>(from, 0) as usize; q } else { at(from, 8 * i) };
        Page { p: q, h: 0, title: Vec::new() }
    }).collect();
    let title = words(inst, at(p, 32), wide);
    let title = if flags & 1 != 0 { let (a, b): (&[u8], &[u8]) = if dlg::italian() { (b"Propriet\xC3\xA0 - ", b"") } else { (b"", b" Properties") }; [&units(crate::wide(a).as_ptr())[..], &title, units(crate::wide(b).as_ptr())].concat() } else { title };
    let start = if flags & 0x40 != 0 { 0 } else { at::<u32>(p, 48) as usize }.min(n - 1);
    let s = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Sheet { v, cur: start, tabs: 0, wide, flags, call: at(p, 64), saved: false })) as isize;
    let (t, owner) = (dlg::empty(&title), at::<usize>(p, 8));
    let f = proc as *const () as usize;
    if flags & 0x400 == 0 { return dlg::run(inst, t.as_ptr() as _, owner, f, s, wide); }
    let h = dlg::make(inst, t.as_ptr() as _, owner, f, s, wide, As::Free);
    ShowWindow(h, 1);
    h as isize
}
unsafe fn copied(p: usize, wide: bool) -> usize {
    let q = keep(p);
    if wide { *((q + 4) as *mut u32) |= WIDE; }
    q
}

w! {
    fn PropertySheetW(p: usize) -> isize { open(p, true) }
    fn PropertySheetA(p: usize) -> isize { open(p, false) }
    fn CreatePropertySheetPageW(p: usize) -> usize { copied(p, true) }
    fn CreatePropertySheetPageA(p: usize) -> usize { copied(p, false) }
    fn DestroyPropertySheetPage(p: usize) -> i32 { free(p); 1 }
}
