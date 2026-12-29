//! `PropertySheet`: le impostazioni a schede. Ogni pagina è un dialogo del programma; la cornice, le schede e i pulsanti sono
//! qui. Una pagina nasce la prima volta che si guarda, e dice lei se si può lasciare e se quello che c'è scritto va bene.
//! Le procedure guidate (`PSH_WIZARD…`) sono le stesse pagine una dopo l'altra, con Indietro, Avanti e Fine.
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
const HELP: usize = 9;
const TABS: usize = 0x3020;
/// Indietro, Avanti e Fine (`ID_WIZ…`), e quando una finestra è una procedura guidata.
const BACK: usize = 0x3023;
const NEXT: usize = 0x3024;
const FINISH: usize = 0x3025;
const WIZARD: u32 = 0x0140_6020;
/// Il titolo di una pagina e la riga sotto, in cima (`PSP_USEHEADER…`).
const HEAD: usize = 0x3026;
const HEAD_TALL: i32 = 48;
const EDGE: i32 = 10;

struct Page {
    /// `PROPSHEETPAGE`, una copia.
    p: usize,
    h: Hwnd,
}
struct Sheet {
    v: Vec<Page>,
    cur: usize,
    tabs: Hwnd,
    flags: u32,
    call: usize,
    saved: bool,
}
type Call = unsafe extern "system" fn(Hwnd, u32, usize) -> u32;

unsafe fn sheet<'a>(h: Hwnd) -> &'a mut Sheet {
    match GetWindowLongPtrW(h, dlg::USER) { 0 => ExitProcess(3), p => &mut *(p as *mut Sheet) }
}
pub unsafe fn at<T: Copy>(p: usize, o: usize) -> T {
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
/// `PROPSHEETPAGE`: due numeri e dodici puntatori.
const PAGE: usize = 8 + 12 * P;
/// `CreatePropertySheetPage`: la pagina si copia, perché il programma può buttare la sua.
unsafe fn keep(p: usize) -> usize {
    let n = at::<u32>(p, 0) as usize;
    let mut v = alloc::vec![0usize; n.max(PAGE).div_ceil(P)];
    core::ptr::copy_nonoverlapping(p as *const u8, v.as_mut_ptr() as *mut u8, n);
    alloc::boxed::Box::leak(v.into_boxed_slice()).as_ptr() as usize
}
unsafe fn free(p: usize) {
    if at::<u32>(p, 4) & 0x80 != 0 { core::mem::transmute::<usize, Call>(at(p, 8 + 6 * P))(0, 1, p); }
    let n = (at::<u32>(p, 0) as usize).max(PAGE).div_ceil(P);
    drop(alloc::boxed::Box::from_raw(core::ptr::slice_from_raw_parts_mut(p as *mut usize, n)));
}
unsafe fn template(p: usize) -> *const u8 {
    if at::<u32>(p, 4) & 1 != 0 { at(p, 8 + P) } else {
        let (n, name) = (at::<usize>(p, 8 + P), if sheet_wide(p) { Vec::new() } else { wide_ptr(at(p, 8 + P)) });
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
unsafe fn wizard(h: Hwnd) -> bool { sheet(h).flags & WIZARD != 0 }
/// Il titolo in cima di una pagina, se lo chiede e se non preferisce tutto il posto.
unsafe fn headed(p: usize, flag: u32, o: usize) -> Vec<u16> {
    let f = at::<u32>(p, 4);
    if f & 0x800 != 0 || f & flag == 0 { return Vec::new(); }
    words(at(p, 8), at(p, o), sheet_wide(p))
}
/// Quali pulsanti servono adesso (`PSWIZB_…`: 1 Indietro, 2 Avanti, 4 Fine, 8 Fine spento): Fine prende il posto di Avanti.
unsafe fn steer(h: Hwnd, f: usize) {
    let [back, next, end] = [BACK, NEXT, FINISH].map(|i| GetDlgItem(h, i as i32));
    let (last, both) = (f & 12 != 0, sheet(h).flags & 0x10 != 0);
    EnableWindow(back, (f & 1 != 0) as i32);
    EnableWindow(next, (f & 2 != 0) as i32);
    EnableWindow(end, (f & 4 != 0 || both && f & 8 == 0) as i32);
    ShowWindow(next, if last && !both { 0 } else { 5 });
    ShowWindow(end, if last || both { 5 } else { 0 });
    send(h, 0x401, if last { FINISH } else { NEXT }, 0);
}
/// Il numero di una pagina nel programma: quello del suo modello.
unsafe fn numbered(h: Hwnd, id: usize) -> Option<usize> { sheet(h).v.iter().position(|p| at::<u32>(p.p, 4) & 1 == 0 && at::<usize>(p.p, 8 + P) == id) }
/// Avanti (`NEXT`) o Indietro: la pagina può restare (-1) o dire lei quale viene; quella nuova può farsi saltare.
unsafe fn step(h: Hwnd, way: usize) {
    let r = tell(h, sheet(h).cur, if way == NEXT { -207 } else { -206 }, 0);
    if r == -1 || !may_leave(h) { return; }
    let go = |i: usize| if way == NEXT { Some(i + 1) } else { i.checked_sub(1) };
    let mut to = if r == 0 { go(sheet(h).cur) } else { numbered(h, r as usize) };
    while let Some(i) = to.filter(|&i| i < sheet(h).v.len()) {
        match turn(h, i) { 0 => return, -1 => to = go(i), id => to = numbered(h, id as usize) }
    }
}
/// La pagina davanti al suo posto, sotto i nomi delle schede.
unsafe fn lay(h: Hwnd) {
    let s = sheet(h);
    let mut r = Rect::default();
    if wizard(h) {
        GetClientRect(h, &mut r);
        let p = s.v[s.cur].p;
        let head = [headed(p, 0x1000, 8 + 8 * P), headed(p, 0x2000, 8 + 9 * P)];
        let up = if head[0].is_empty() { 0 } else { HEAD_TALL };
        for (i, mut t) in head.into_iter().enumerate() {
            t.push(0);
            let c = GetDlgItem(h, (HEAD + i) as i32);
            SetWindowTextW(c, t.as_ptr());
            ShowWindow(c, if up > 0 { 5 } else { 0 });
        }
        r = Rect::new(EDGE, EDGE + up, r.r - EDGE, r.b - 2 * EDGE - 30);
    } else {
        GetClientRect(s.tabs, &mut r);
        send(s.tabs, 0x1328, 0, &mut r as *mut Rect as isize);
        r = r.at(EDGE, EDGE);
    }
    SetWindowPos(s.v[s.cur].h, 0, r.l, r.t, r.w(), r.h(), 0x10);
}
/// Porta davanti la pagina `i`. Quello che risponde: 0 va bene.
unsafe fn turn(h: Hwnd, i: usize) -> isize {
    let (old, tabs) = (sheet(h).v.get(sheet(h).cur).map_or(0, |p| p.h), sheet(h).tabs);
    let Some(p) = sheet(h).v.get(i).map(|p| p.p) else { return 0 };
    if sheet(h).v[i].h == 0 {
        let wide = sheet_wide(p);
        if at::<u32>(p, 4) & 0x80 != 0 { core::mem::transmute::<usize, Call>(at(p, 8 + 6 * P))(0, 2, p); }
        let new = dlg::make(at(p, 8), template(p), h, at(p, 8 + 4 * P), p as isize, wide, As::Page);
        sheet(h).v[i].h = new;
    }
    let new = sheet(h).v[i].h;
    sheet(h).cur = i;
    if wizard(h) { if i == 0 { steer(h, 2); } } else { send(tabs, 0x130C, i, 0); }
    lay(h);
    let r = tell(h, i, ENTER, 0);
    if old != new { ShowWindow(old, 0); }
    ShowWindow(new, 5);
    r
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
    let title = if at::<u32>(p, 4) & 8 != 0 { words(at(p, 8), at(p, 8 + 3 * P), sheet_wide(p)) } else { Vec::new() };
    let t = template(p);
    let title = if title.is_empty() && !t.is_null() { dlg::about(t).0 } else { title };
    let mut z = title.clone();
    z.push(0);
    s.v.push(Page { p, h: 0 });
    let (tabs, n) = (s.tabs, s.v.len() - 1);
    if tabs != 0 { send(tabs, 0x133E, n, pack(&[D(1), D(0), D(0), Q(z.as_ptr() as usize), Q(0), Q(0)]).as_ptr() as isize); }
}

unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    // La risposta di un dialogo passa da `DWLP_MSGRESULT`.
    let reply = |r: isize| { SetWindowLongPtrW(h, 0, r); 1 };
    match m {
        0x110 => {
            SetWindowLongPtrW(h, dlg::USER, l);
            let pages = core::mem::take(&mut sheet(h).v);
            let guided = wizard(h);
            if !guided { sheet(h).tabs = add(h, "SysTabControl32", "", 0x1_0000 | 0x400_0000, Rect::size(100, 100).at(EDGE, EDGE), TABS); }
            pages.into_iter().for_each(|p| insert(h, p.p));
            // Grande quanto la pagina più grande, prima che ne nasca una: le pagine si misurano su di noi.
            let (mut a, mut b) = (240, 80);
            for p in &sheet(h).v {
                let t = template(p.p);
                if !t.is_null() { let (_, w, h) = dlg::about(t); (a, b) = (a.max(w), b.max(h)); }
            }
            let tabs = sheet(h).tabs;
            let mut r = Rect::size(a, b);
            if guided {
                if sheet(h).v.iter().any(|p| !headed(p.p, 0x1000, 72).is_empty()) { r.b += HEAD_TALL; }
                let title = add(h, "static", "", 0, Rect::size(a, 20).at(EDGE, EDGE), HEAD);
                send(title, 0x30, text::CreateFontW(-15, 0, 0, 0, 700, 0, 0, 0, 0, 0, 0, 0, 0, core::ptr::null()), 0);
                add(h, "static", "", 0, Rect::size(a, 20).at(EDGE, EDGE + 20), HEAD + 1);
            } else {
                send(tabs, 0x1328, 1, &mut r as *mut Rect as isize);
                MoveWindow(tabs, EDGE, EDGE, r.w(), r.h(), 1);
            }
            let it = dlg::italian();
            // Applica e il punto di domanda ci sono anche quando non si vedono: qualche programma li sposta lo stesso.
            let f = sheet(h).flags;
            let help = ("?", "?", HELP, f & 0x200 != 0);
            let names: &[_] = if guided { &[("Indietro", "Back", BACK, true), ("Avanti", "Next", NEXT, true), ("Fine", "Finish", FINISH, f & 0x10 != 0), ("Annulla", "Cancel", 2, true), help] }
                else { &[("OK", "OK", 1, true), ("Annulla", "Cancel", 2, true), ("Applica", "Apply", NOW, f & 0x80 == 0), help] };
            let n = names.iter().filter(|b| b.3).count() as i32;
            let (wide, y) = (r.w().max(n * 94 - 8), EDGE + r.h() + EDGE);
            let mut x = EDGE + wide - n * 94 + 8;
            for &(t, en, id, seen) in names {
                let c = add(h, "button", if it { t } else { en }, 0x1_0000 | (id == 1) as u32, Rect::size(86, 30).at(if seen { x } else if id == FINISH { x - 94 } else { EDGE + wide - 86 }, y), id);
                if id == NOW { EnableWindow(c, 0); }
                if seen { x += 94; } else { ShowWindow(c, 0); }
            }
            if guided { steer(h, 3); } else { send(h, 0x401, 1, 0); }
            let mut o = Rect::size(wide + 2 * EDGE, y + 30 + EDGE);
            AdjustWindowRectEx(&mut o, ctl::style(h), 0, 0);
            SetWindowPos(h, 0, 0, 0, o.w(), o.h(), 0x16);
            let start = sheet(h).cur;
            turn(h, start);
            if sheet(h).flags & 0x100 != 0 { core::mem::transmute::<usize, Call>(sheet(h).call)(h, 1, 0); }
            1
        }
        0x82 => { let s = alloc::boxed::Box::from_raw(sheet(h)); SetWindowLongPtrW(h, dlg::USER, 0); s.v.iter().for_each(|p| free(p.p)); 0 }
        _ if GetWindowLongPtrW(h, dlg::USER) == 0 => 0,
        0x4E => match *((l as usize + 2 * P) as *const i32) {
            // `TCN_SELCHANGING` e `TCN_SELCHANGE`
            -552 => reply(!may_leave(h) as isize),
            -551 => { let i = send(sheet(h).tabs, 0x130B, 0, 0) as usize; turn(h, i); 1 }
            _ => 0,
        },
        0x111 if w >> 16 == 0 => {
            match w & 0xFFFF {
                1 => if save(h, true) { end(h) },
                NOW => { save(h, false); }
                BACK | NEXT => step(h, w & 0xFFFF),
                FINISH => if tell(h, sheet(h).cur, -208, 0) == 0 { sheet(h).saved = true; end(h) },
                HELP => { tell(h, sheet(h).cur, -205, 0); }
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
        0x470 => { if wizard(h) { steer(h, l as usize); } 1 }
        0x471 => { if let Some(&id) = [BACK, NEXT, FINISH, 1, NOW, 2, HELP].get(w) { dlg::command(h, id); } 1 }
        0x472 => { if let Some(i) = numbered(h, l as usize) { if may_leave(h) { turn(h, i); } } 1 }
        0x473 | 0x479 => {
            // Resta solo Fine, col nome che vuole il programma.
            let t = common::given(l as usize, m == 0x479).unwrap_or_default();
            if !t.is_empty() { SetWindowTextW(GetDlgItem(h, FINISH as i32), [&t[..], &[0]].concat().as_ptr()); }
            steer(h, 4);
            ShowWindow(GetDlgItem(h, BACK as i32), 0);
            1
        }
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
    let (flags, inst, n) = (at::<u32>(p, 4), at::<usize>(p, 8 + P), at::<u32>(p, 8 + 4 * P) as usize);
    if n == 0 || n > 100 { return -1; }
    let mut from = at::<usize>(p, 8 + 6 * P);
    let v: Vec<Page> = (0..n).map(|i| {
        let q = if flags & 8 != 0 { let q = copied(from, wide); from += at::<u32>(from, 0) as usize; q } else { at(from, P * i) };
        Page { p: q, h: 0 }
    }).collect();
    let title = words(inst, at(p, 8 + 3 * P), wide);
    let title = if flags & 1 != 0 { let (a, b): (&[u8], &[u8]) = if dlg::italian() { (b"Propriet\xC3\xA0 - ", b"") } else { (b"", b" Properties") }; [&units(crate::wide(a).as_ptr())[..], &title, units(crate::wide(b).as_ptr())].concat() } else { title };
    let start = if flags & 0x40 != 0 { 0 } else { at::<u32>(p, 8 + 5 * P) as usize }.min(n - 1);
    let s = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Sheet { v, cur: start, tabs: 0, flags, call: at(p, 8 + 7 * P), saved: false })) as isize;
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
