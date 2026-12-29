//! Finestre di dialogo: il modello che il programma porta nelle risorse diventa una finestra coi suoi controlli, la
//! tastiera gira fra di loro, e `MessageBox` è un dialogo già pronto.
use crate::ctl::*;
use crate::msg::{call, send, Msg, PostQuitMessage};
use crate::res::{u16_at, u32_at};
use crate::wnd::*;
use crate::*;

const TABSTOP: u32 = 0x1_0000;
/// `WS_EX_CONTROLPARENT`: i controlli dentro contano come quelli del dialogo.
const INSIDE: u32 = 0x1_0000;
const RESULT: i32 = 0;
const PROC: i32 = P as i32;
/// `DWLP_USER`
pub const USER: i32 = 2 * PROC;

#[derive(Default)]
struct Dlg {
    /// Il pulsante che risponde a Invio.
    main: usize,
    /// Chi aveva la tastiera quando un'altra finestra gliel'ha presa.
    focus: Hwnd,
    end: Option<isize>,
    wide: bool,
    font: usize,
    /// Il carattere l'abbiamo fatto noi.
    own: bool,
    /// Le misure di un dialogo sono in quarti e ottavi di una lettera.
    unit: (i32, i32),
}

fn dlg<T>(h: Hwnd, f: impl FnOnce(&mut Dlg) -> T) -> T {
    if st(|s| s.wnds.get(h).is_some_and(|w| w.data.is_none())) {
        born(h, Dlg { unit: (7, 16), ..Dlg::default() });
    }
    let mut none = Dlg::default();
    let mut f = Some(f);
    match with(h, |_, d: &mut Dlg| f.take().map(|f| f(d))).flatten() {
        Some(r) => r,
        // Non è più un dialogo, o non c'è più: si risponde lo stesso.
        None => f.take().map(|f| f(&mut none)).unwrap_or_else(|| unreachable!()),
    }
}

// ---- Dal modello alla finestra ----

/// Un nome del modello: un testo, o un numero dopo 0xFFFF. Dà il puntatore e quanto è lungo.
unsafe fn name(p: *const u8) -> (usize, usize) {
    let w = p as *const u16;
    match w.read_unaligned() {
        0 => (0, 2),
        0xFFFF => (w.add(1).read_unaligned() as usize, 4),
        _ => (p as usize, 2 * units(w).len() + 2),
    }
}

/// Larghezza media e altezza di una lettera, come le conta Windows.
unsafe fn unit(font: usize) -> (i32, i32) {
    let d = dc::CreateCompatibleDC(0);
    if font != 0 { dc::SelectObject(d, font); }
    let t: Vec<u16> = (b'A'..=b'Z').chain(b'a'..=b'z').map(u16::from).collect();
    let mut z = (0, 0);
    text::GetTextExtentPoint32W(d, t.as_ptr(), 52, &mut z);
    dc::DeleteDC(d);
    ((z.0 / 26 + 1) / 2, z.1)
}

/// Come nasce un dialogo: da solo, fermando chi l'ha aperto, o come pagina dentro un altro (`sheet.rs`).
#[derive(Clone, Copy, PartialEq)]
pub enum As { Free, Modal, Page }
/// Titolo e misure di un modello, in punti con le sue lettere.
pub unsafe fn about(t: *const u8) -> (Vec<u16>, i32, i32) {
    let w = |i: usize| (t as *const u16).add(i).read_unaligned();
    let new = w(0) == 1 && w(1) == 0xFFFF;
    let (at, style) = if new { (16, w(6)) } else { (8, w(0)) };
    let mut p = at + 10;
    for _ in 0..2 { p += name(t.add(p)).1; }
    let (title, k) = name(t.add(p));
    let font = if style & 0x40 != 0 { letters(t, p + k, new).0 } else { 0 };
    let u = unit(font);
    if font != 0 { dc::DeleteObject(font); }
    (units(title as *const u16).to_vec(), (w(at / 2 + 3) as i32 * u.0 + 2) / 4, (w(at / 2 + 4) as i32 * u.1 + 4) / 8)
}
/// Le lettere che chiede un modello al posto `p` (0: quelle del sistema), e dove finisce la richiesta.
unsafe fn letters(t: *const u8, p: usize, new: bool) -> (usize, usize) {
    let w = |o: usize| (t.add(p + o) as *const u16).read_unaligned() as i32;
    let size = w(0);
    if size == 0x7FFF { return (0, p + 2); }
    let (weight, italic, o) = if new { (w(2), *t.add(p + 4) as u32, 6) } else { (400, 0, 2) };
    let (face, k) = name(t.add(p + o));
    // I caratteri da 8 punti di una volta qui sono da 9, come quelli del sistema.
    (text::CreateFontW(-(size.max(9) * 96 + 36) / 72, 0, 0, 0, weight, italic, 0, 0, 0, 0, 0, 0, 0, face as *const u16), p + o + k)
}
pub unsafe fn make(inst: usize, t: *const u8, owner: Hwnd, f: usize, param: isize, wide: bool, how: As) -> Hwnd {
    if t.is_null() {
        return 0;
    }
    // Il modello non dice quanto è lungo: si legge finché parla di controlli.
    let b = core::slice::from_raw_parts(t, isize::MAX as usize / 2);
    let new = u32_at(b, 0) == 0xFFFF_0001;
    let (style, ex, mut p) = if new { (u32_at(b, 12), u32_at(b, 8), 16) } else { (u32_at(b, 0), u32_at(b, 4), 8) };
    // Una pagina sta dentro, senza cornice né titolo.
    let (style, ex) = if how == As::Page { (style & 0x3FFF | WS_CHILD, ex & INSIDE) } else { (style, ex) };
    let n = u16_at(b, p);
    let i16_at = |o: usize| u16_at(b, o) as i16 as i32;
    let r = [2, 4, 6, 8].map(|k| i16_at(p + k));
    p += 10;
    let (menu, k) = name(t.add(p));
    p += k;
    let (class, k) = name(t.add(p));
    p += k;
    let (title, k) = name(t.add(p));
    p += k;
    let mut font = 0;
    if style & 0x40 != 0 { (font, p) = letters(t, p, new); }
    let u = unit(font);
    let px = |r: [i32; 4]| [r[0] * u.0 / 4, r[1] * u.1 / 8, (r[2] * u.0 + 2) / 4, (r[3] * u.1 + 4) / 8];
    let q = px(r);
    let mut r = Rect::size(q[2], q[3]);
    AdjustWindowRectEx(&mut r, style, 0, ex);
    let child = style & WS_CHILD != 0;
    let mut at = (q[0], q[1]);
    if !child && owner != 0 { ClientToScreen(owner, &mut at); }
    let std = crate::wide(b"#32770");
    let h = CreateWindowExW(ex | if child { INSIDE } else { 0 }, if class == 0 { std.as_ptr() } else { class as *const u16 }, title as *const u16, style & !WS_VISIBLE, at.0, at.1, r.w(), r.h(), owner, if child || menu == 0 { 0 } else { menu::LoadMenuW(inst, menu) }, inst, 0);
    if h == 0 {
        return 0;
    }
    dlg(h, |d| (d.wide, d.font, d.own, d.unit) = (wide, font, font != 0, u));
    SetWindowLongPtrW(h, PROC, f as isize);
    if font != 0 { send(h, 0x30, font, 0); }
    for _ in 0..n {
        p = (t as usize + p).next_multiple_of(4) - t as usize;
        let (style, ex) = if new { p += 4; (u32_at(b, p + 4), u32_at(b, p)) } else { (u32_at(b, p), u32_at(b, p + 4)) };
        let q = px([8, 10, 12, 14].map(|k| i16_at(p + k)));
        let id = if new { u32_at(b, p + 16) as usize } else { u16_at(b, p + 16) as usize };
        p += if new { 20 } else { 18 };
        let (class, k) = name(t.add(p));
        p += k;
        let (title, k) = name(t.add(p));
        p += k;
        let extra = u16_at(b, p) as usize;
        let data = if extra != 0 { t as usize + p } else { 0 };
        p += 2 + extra;
        let std = crate::wide([&b"button"[..], b"edit", b"static", b"listbox", b"scrollbar", b"combobox"][class.wrapping_sub(0x80).min(5)]);
        // Le caselle di un dialogo hanno il bordo delle caselle.
        let (style, ex) = if style & WS_BORDER != 0 && matches!(class, 0x81 | 0x83 | 0x85) { (style & !WS_BORDER, ex | 0x200) } else { (style, ex) };
        let c = CreateWindowExW(ex | 4, if class < 0x86 { std.as_ptr() } else { class as *const u16 }, title as *const u16, style | WS_CHILD, q[0], q[1], q[2], q[3], h, id, inst, data);
        if c == 0 && dlg(h, |_| ctl::style(h)) & 0x10 == 0 {
            DestroyWindow(h);
            return 0;
        }
        if font != 0 { send(c, 0x30, font, 0); }
        if send(c, 0x87, 0, 0) & 0x10 != 0 { dlg(h, |d| d.main = id); }
    }
    let first = GetNextDlgTabItem(h, 0, 0);
    let set = send(h, 0x110, first, param) != 0;
    if IsWindow(h) == 0 {
        return 0;
    }
    if dlg(h, |d| d.end).is_none() {
        if set && !(child && how != As::Modal) {
            let first = GetNextDlgTabItem(h, 0, 0);
            if first != 0 { enter(first); }
        }
        if how == As::Modal || style & WS_VISIBLE != 0 { ShowWindow(h, if child { 5 } else { 1 }); }
    }
    h
}

/// Il dialogo resta finché il programma non lo chiude, e intanto chi l'ha aperto sta fermo.
pub unsafe fn run(inst: usize, t: *const u8, owner: Hwnd, f: usize, param: isize, wide: bool) -> isize {
    let owner = GetAncestor(owner, 2);
    // Prima il modello: se è sbagliato chi l'ha aperto non deve restare fermo.
    let stop = owner != 0 && EnableWindow(owner, 0) == 0;
    let h = make(inst, t, owner, f, param, wide, As::Modal);
    let mut m = Msg::default();
    let mut quit = false;
    while h != 0 && IsWindow(h) != 0 && dlg(h, |d| d.end).is_none() {
        if msg::get(&mut m, 0, 0, 0) == 0 {
            quit = true;
            break;
        }
        if IsDialogMessageW(h, &m) == 0 {
            msg::TranslateMessage(&m);
            msg::DispatchMessageW(&m);
        }
    }
    if stop { EnableWindow(owner, 1); }
    let r = if h == 0 { -1 } else { dlg(h, |d| d.end).unwrap_or(0) };
    if h != 0 { DestroyWindow(h); }
    if quit { PostQuitMessage(m.w as i32); }
    r
}

// ---- Tastiera ----

/// I controlli del dialogo che si possono usare, in ordine, anche quelli dentro un riquadro che fa parte del dialogo.
fn items(s: &State, h: Hwnd, v: &mut Vec<Hwnd>) {
    for &k in s.wnds.get(h).map_or(&[][..], |w| &w.kids) {
        let Some(w) = s.wnds.get(k).filter(|w| w.style & (WS_VISIBLE | WS_DISABLED) == WS_VISIBLE) else { continue };
        if w.ex & INSIDE != 0 { items(s, k, v) } else { v.push(k) }
    }
}
/// Il prossimo di `v` dopo `h`, o prima.
fn after(v: &[Hwnd], h: Hwnd, back: bool, fits: impl Fn(Hwnd) -> bool) -> Hwnd {
    let n = v.len();
    let i = v.iter().position(|&k| k == h);
    let from = i.unwrap_or(if back { 0 } else { n.max(1) - 1 });
    (1..=n).map(|d| v[(from + if back { n - d } else { d }) % n]).find(|&k| fits(k)).unwrap_or(if i.is_some() { h } else { 0 })
}
/// La tastiera va a `h`; in una casella si sceglie tutto il testo.
unsafe fn enter(h: Hwnd) {
    SetFocus(h);
    if send(h, 0x87, 0, 0) & 8 != 0 { send(h, 0xB1, 0, -1); }
}
fn push(h: Hwnd) -> bool {
    is(h, "button") && matches!(ctl::style(h) & 15, 0 | 1 | 11..=15)
}
/// Il pulsante che adesso risponde a Invio: quello con la tastiera, o quello del dialogo.
pub fn is_main(h: Hwnd) -> bool {
    let (f, near) = st(|s| (s.focus, s.wnds.get(s.focus).map(|w| w.parent) == s.wnds.get(h).map(|w| w.parent)));
    if near && push(f) { f == h && is(st(|s| s.wnds.get(h).map_or(0, |w| w.parent)), "#32770") } else { ctl::style(h) & 13 == 1 }
}
/// Il pulsante o la casella che ha `c` come lettera sottolineata.
unsafe fn letter(h: Hwnd, c: u32) -> bool {
    let Some(c) = char::from_u32(c).filter(|c| c.is_alphanumeric()) else { return false };
    let c = lower(c.encode_utf16(&mut [0; 2]));
    let mut v = Vec::new();
    st(|s| items(s, h, &mut v));
    let from = GetFocus();
    let hit = after(&v, from, false, |k| {
        let t = lower(&st(|s| s.wnds.get(k).map_or(Vec::new(), |w| w.text.clone())));
        (is(k, "button") || is(k, "static") && ctl::style(k) & 0x80 == 0) && t.windows(1 + c.len()).enumerate().any(|(i, x)| x[0] == b'&' as u16 && x[1..] == c[..] && (i == 0 || t[i - 1] != b'&' as u16))
    });
    if hit == 0 || hit == from && !is(hit, "button") {
        return false;
    }
    // Il nome di una casella porta alla casella.
    if is(hit, "static") || ctl::style(hit) & 15 == 7 { enter(GetNextDlgTabItem(h, hit, 0)) } else { SetFocus(hit); send(hit, 0xF5, 0, 0); }
    true
}

pub unsafe fn command(h: Hwnd, id: usize) {
    let c = GetDlgItem(h, id as i32);
    if c == 0 || IsWindowEnabled(c) != 0 { send(h, 0x111, id & 0xFFFF, c as isize); }
}

// ---- Avvisi ----

pub struct Ask {
    pub text: Vec<u16>,
    pub icon: usize,
    /// I pulsanti, quello che vale con Invio, e il numero che dà Esc (0: niente).
    pub keys: Vec<(usize, Vec<u16>)>,
    pub main: usize,
    pub esc: isize,
    /// Le caselle sopra ai pulsanti: numero, nome, com'è fatta, se è accesa.
    pub more: Vec<(usize, Vec<u16>, u32, bool)>,
}
/// Il nome dei pulsanti di Windows, da `IDOK` in poi.
pub fn named(i: usize) -> Vec<u16> {
    let names = if italian() { ["OK", "Annulla", "Interrompi", "Riprova", "Ignora", "Sì", "No", "Chiudi", "?", "Riprova", "Continua"] } else { ["OK", "Cancel", "Abort", "Retry", "Ignore", "Yes", "No", "Close", "Help", "Try again", "Continue"] };
    names[i - 1].encode_utf16().collect()
}
pub fn italian() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultLangID() -> u16;
    }
    // SAFETY: solo un numero.
    unsafe { GetUserDefaultLangID() & 0x3FF == 0x10 }
}

pub unsafe extern "system" fn ask(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    match m {
        0x110 => {
            let a = &*(l as *const Ask);
            let inst = 0;
            let add = |class: &[u8], t: &[u16], style: u32, r: Rect, id: usize| {
                let t: Vec<u16> = t.iter().copied().chain([0]).collect();
                let c = CreateWindowExW(4, crate::wide(class).as_ptr(), t.as_ptr(), WS_CHILD | WS_VISIBLE | style, r.l, r.t, r.w(), r.h(), h, id, inst, 0);
                send(c, 0x30, dc::GetStockObject(17), 0);
                c
            };
            let d = dc::CreateCompatibleDC(0);
            dc::SelectObject(d, dc::GetStockObject(17));
            let icon = if a.icon != 0 { 48 } else { 0 };
            // Largo quanto il testo, ma le righe lunghe vanno a capo.
            let one = measure(d, &a.text, 0, 0x840);
            let z = measure(d, &a.text, one.w().clamp(1, 400), 0x850);
            let each = a.keys.iter().map(|t| measure(d, &t.1, 0, 0x20).w() + 32).max().unwrap_or(0).max(84);
            let side = a.more.iter().map(|t| measure(d, &t.1, 0, 0x20).w() + 24).max().unwrap_or(0);
            dc::DeleteDC(d);
            // Pulsanti troppo lunghi per stare in fila: uno sotto l'altro.
            let n = a.keys.len() as i32;
            let tower = n * (each + 8) > 640;
            let row = if tower { each } else { n * (each + 8) - 8 };
            let wide = (z.w().max(side) + icon).max(row).max(200) + 48;
            let tall = z.h().max(if icon > 0 { 32 } else { 0 });
            if icon > 0 { let i = add(b"static", &[], 0x43, Rect::size(32, 32).at(24, 24), 0); send(i, 0x170, a.icon, 0); }
            add(b"static", &a.text, 0x80, Rect::size(wide - icon - 48, z.h()).at(24 + icon, 24 + (tall - z.h()) / 2), 0xFFFF);
            let mut y = 24 + tall + 24;
            for (id, t, style, on) in &a.more {
                let c = add(b"button", t, TABSTOP | style, Rect::size(wide - icon - 48, 22).at(24 + icon, y - 12), *id);
                send(c, 0xF1, *on as usize, 0);
                y += 26;
            }
            let mut x = if tower { 24 } else { wide - 24 - row };
            for (i, (id, t)) in a.keys.iter().enumerate() {
                let c = add(b"button", t, TABSTOP | (i == a.main) as u32, Rect::size(if tower { wide - 48 } else { each }, 30).at(x, y), *id);
                if i == a.main { dlg(h, |d| d.main = *id); SetFocus(c); }
                if tower { y += 38; } else { x += each + 8; }
            }
            SetWindowPos(h, 0, 0, 0, wide, y + if tower { 12 } else { 50 }, 0x16);
            SetWindowLongPtrW(h, USER, a.esc);
            0
        }
        0x111 => {
            let id = match w & 0xFFFF { 2 => GetWindowLongPtrW(h, USER), i => i as isize };
            if id != 0 && w >> 16 == 0 { EndDialog(h, id); }
            1
        }
        _ => 0,
    }
}

/// Un dialogo da un modello senza controlli: li mette `f` quando riceve `WM_INITDIALOG`.
pub unsafe fn bare(owner: Hwnd, title: &[u16], f: usize, param: isize) -> isize {
    run(0, empty(title).as_ptr() as *const u8, owner, f, param, true)
}
pub fn empty(title: &[u16]) -> Vec<u16> {
    let mut t: Vec<u16> = Vec::from([0, 0x90C8, 0, 0, 0, 0, 0, 100, 40, 0, 0]);
    t.extend(title.iter().copied().take_while(|&c| c != 0));
    t.extend([0, 0]);
    t
}
pub type Proc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;
pub unsafe fn open(owner: Hwnd, title: &str, f: Proc, param: isize) -> isize {
    bare(owner, &title.encode_utf16().collect::<Vec<_>>(), f as *const () as usize, param)
}
/// Un controllo in un dialogo, in punti, col carattere di sistema.
pub unsafe fn add(h: Hwnd, class: &str, t: &str, style: u32, r: Rect, id: usize) -> Hwnd {
    let c = CreateWindowExW(4, wide(class.as_bytes()).as_ptr(), wide(t.as_bytes()).as_ptr(), WS_CHILD | WS_VISIBLE | style, r.l, r.t, r.w(), r.h(), h, id, 0, 0);
    send(c, 0x30, dc::GetStockObject(17), 0);
    c
}
unsafe fn message(owner: Hwnd, text: Vec<u16>, title: Vec<u16>, kind: u32, icon: usize) -> i32 {
    let icon = match kind >> 4 & 15 { 0 => 0, 8 => icon, k => res::LoadIconW(0, 32512 + (k as usize).min(4)) };
    let title = if title.is_empty() { (if italian() { "Errore" } else { "Error" }).encode_utf16().collect() } else { title };
    let ids: &[usize] = match kind & 15 { 1 => &[1, 2], 2 => &[3, 4, 5], 3 => &[6, 7, 2], 4 => &[6, 7], 5 => &[4, 2], 6 => &[2, 10, 11], _ => &[1] };
    // Esc vale come l'unico pulsante; con Sì e No non vale niente.
    let esc = match kind & 15 { 0 | 7.. => 1, 2 | 4 => 0, _ => 2 };
    let a = Ask { text, icon, keys: ids.iter().map(|&i| (i, named(i))).collect(), main: (kind as usize >> 8 & 3).min(ids.len() - 1), esc, more: Vec::new() };
    bare(owner, &title, ask as *const () as usize, &a as *const Ask as isize).max(0) as i32
}

w! {
    fn CreateDialogIndirectParamW(inst: usize, t: *const u8, owner: Hwnd, f: usize, param: isize) -> Hwnd { make(inst, t, owner, f, param, true, As::Free) }
    fn CreateDialogIndirectParamA(inst: usize, t: *const u8, owner: Hwnd, f: usize, param: isize) -> Hwnd { make(inst, t, owner, f, param, false, As::Free) }
    fn CreateDialogParamW(inst: usize, n: usize, owner: Hwnd, f: usize, param: isize) -> Hwnd { res::find(inst, n, 5).map_or(0, |t| make(inst, t.as_ptr(), owner, f, param, true, As::Free)) }
    fn CreateDialogParamA(inst: usize, n: *const u8, owner: Hwnd, f: usize, param: isize) -> Hwnd { let k = res::wname(n); res::find(inst, k.0, 5).map_or(0, |t| make(inst, t.as_ptr(), owner, f, param, false, As::Free)) }
    fn DialogBoxIndirectParamW(inst: usize, t: *const u8, owner: Hwnd, f: usize, param: isize) -> isize { run(inst, t, owner, f, param, true) }
    fn DialogBoxIndirectParamA(inst: usize, t: *const u8, owner: Hwnd, f: usize, param: isize) -> isize { run(inst, t, owner, f, param, false) }
    fn DialogBoxParamW(inst: usize, n: usize, owner: Hwnd, f: usize, param: isize) -> isize { res::find(inst, n, 5).map_or(-1, |t| run(inst, t.as_ptr(), owner, f, param, true)) }
    fn DialogBoxParamA(inst: usize, n: *const u8, owner: Hwnd, f: usize, param: isize) -> isize { let k = res::wname(n); res::find(inst, k.0, 5).map_or(-1, |t| run(inst, t.as_ptr(), owner, f, param, false)) }
    fn EndDialog(h: Hwnd, r: isize) -> i32 { dlg(h, |d| d.end = Some(r)); msg::PostMessageW(h, 0, 0, 0); 1 }

    fn DefDlgProcA(h: Hwnd, m: u32, w: usize, l: isize) -> isize { ansi::to_wide(DefDlgProcW, h, m, w, l) }
    fn DefDlgProcW(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
        let f = GetWindowLongPtrW(h, PROC) as usize;
        if f != 0 {
            SetWindowLongPtrW(h, RESULT, 0);
            let r = call(f, dlg(h, |d| d.wide), h, m, w, l, true);
            if r != 0 || IsWindow(h) == 0 {
                return if matches!(m, 0x132..=0x138 | 0x2E | 0x2F | 0x37 | 0x39 | 0x110) || IsWindow(h) == 0 { r } else { GetWindowLongPtrW(h, RESULT) };
            }
        }
        match m {
            0x14 => {
                let b = match send(h, 0x136, w, h as isize) as usize { 0 => dc::GetSysColorBrush(dc::FACE as i32), b => b };
                let mut r = Rect::default();
                dc::GetClipBox(w, &mut r);
                dc::FillRect(w, &r, b);
                1
            }
            // Chiudere è annullare.
            0x10 => { let c = GetDlgItem(h, 2); if c == 0 || IsWindowEnabled(c) != 0 { msg::PostMessageW(h, 0x111, 2, c as isize); } 0 }
            6 if w & 0xFFFF == 0 => { let f = GetFocus(); if IsChild(h, f) != 0 { dlg(h, |d| d.focus = f); } 0 }
            6 | 7 => {
                let f = dlg(h, |d| core::mem::take(&mut d.focus));
                let f = if f != 0 && IsWindow(f) != 0 { f } else if m == 7 || IsChild(h, GetFocus()) == 0 { GetNextDlgTabItem(h, 0, 0) } else { 0 };
                if f != 0 { SetFocus(f); }
                0
            }
            // `WM_NEXTDLGCTL`
            0x28 => { let n = if l & 0xFFFF != 0 { w } else { GetNextDlgTabItem(h, GetFocus(), w as i32) }; if n != 0 { enter(n); } 0 }
            // `WM_NOTIFYFORMAT`: come è nato il dialogo.
            0x55 => 1 + dlg(h, |d| d.wide) as isize,
            0x30 => { dlg(h, |d| d.font = w); 0 }
            0x31 => dlg(h, |d| d.font) as isize,
            // `DM_GETDEFID`, `DM_SETDEFID`
            0x400 => match dlg(h, |d| d.main) { 0 => 0, i => 0x534B_0000 | i as isize & 0xFFFF },
            0x401 => {
                let old = dlg(h, |d| core::mem::replace(&mut d.main, w));
                for (id, k) in [(old, 0), (w, 1)] {
                    let c = GetDlgItem(h, id as i32);
                    if c != 0 && push(c) && ctl::style(c) & 15 < 2 { send(c, 0xF4, k, 1); }
                }
                1
            }
            0x82 => { let (own, font) = dlg(h, |d| (d.own, d.font)); if own { dc::DeleteObject(font); } 0 }
            _ => DefWindowProcW(h, m, w, l),
        }
    }

    fn IsDialogMessageA(h: Hwnd, m: *const Msg) -> i32 { IsDialogMessageW(h, m) }
    fn IsDialogMessageW(h: Hwnd, p: *const Msg) -> i32 {
        let m = *p;
        // Una pagina (`DS_CONTROL`) è un pezzo della finestra che la contiene: Invio e Tab valgono per tutta.
        let mut h = h;
        while h != 0 && ctl::style(h) & (WS_CHILD | 0x400) == WS_CHILD | 0x400 && with(GetParent(h), |_, _: &mut Dlg| ()).is_some() { h = GetParent(h); }
        if h == 0 || m.hwnd != h && IsChild(h, m.hwnd) == 0 {
            return 0;
        }
        let code = || send(m.hwnd, 0x87, m.w, p as isize) as u32;
        let (shift, ctrl) = (msg::GetKeyState(0x10) < 0, msg::GetKeyState(0x11) < 0);
        match m.msg {
            0x100 if matches!(m.w, 9 | 13 | 27 | 0x25..=0x28) => {
                let code = code();
                match m.w {
                    _ if code & 4 != 0 => {}
                    9 if code & 2 == 0 && !ctrl => { let n = GetNextDlgTabItem(h, m.hwnd, shift as i32); if n != 0 && n != m.hwnd { enter(n); } return 1 }
                    0x25..=0x28 if code & 1 == 0 => {
                        let n = GetNextDlgGroupItem(h, m.hwnd, (m.w < 0x27) as i32);
                        if n != 0 && n != m.hwnd {
                            SetFocus(n);
                            // Fra le scelte di un gruppo spostarsi è scegliere.
                            if is(n, "button") && ctl::style(n) & 15 == 9 { send(n, 0xF5, 0, 0); }
                        }
                        return 1;
                    }
                    13 => {
                        let f = GetFocus();
                        let id = if push(f) { f } else { 0 };
                        if id != 0 { send(id, 0xF5, 0, 0); } else { command(h, match send(h, 0x400, 0, 0) as usize { 0 => 1, i => i & 0xFFFF }); }
                        return 1;
                    }
                    27 => { command(h, 2); return 1 }
                    _ => {}
                }
            }
            0x102 | 0x106 if (m.msg == 0x106 || code() & 0x84 == 0) && letter(h, m.w as u32) => return 1,
            _ => {}
        }
        msg::TranslateMessage(p);
        msg::DispatchMessageW(p);
        1
    }
    fn GetNextDlgTabItem(h: Hwnd, c: Hwnd, back: i32) -> Hwnd {
        let mut v = Vec::new();
        st(|s| items(s, h, &mut v));
        // La cornice di un gruppo non prende mai la tastiera, anche se nei programmi spesso lo chiede.
        // Chi ha la tastiera può essere dentro a un controllo: la casella di un menu a tendina.
        let mut c = c;
        while c != 0 && c != h && !v.contains(&c) { c = GetAncestor(c, 1); }
        after(&v, c, back != 0, |k| ctl::style(k) & TABSTOP != 0 && !(is(k, "button") && ctl::style(k) & 15 == 7))
    }
    fn GetNextDlgGroupItem(_h: Hwnd, c: Hwnd, back: i32) -> Hwnd { after(&group(c), c, back != 0, |k| ctl::style(k) & (WS_VISIBLE | WS_DISABLED) == WS_VISIBLE) }
    fn MapDialogRect(h: Hwnd, r: *mut Rect) -> i32 { let u = dlg(h, |d| d.unit); let q = *r; *r = Rect::new(q.l * u.0 / 4, q.t * u.1 / 8, q.r * u.0 / 4, q.b * u.1 / 8); 1 }
    fn GetDialogBaseUnits() -> i32 { let u = unit(0); u.1 << 16 | u.0 }

    // ---- Controlli per numero ----
    fn SetDlgItemTextW(h: Hwnd, id: i32, t: *const u16) -> i32 { SetWindowTextW(GetDlgItem(h, id), t) }
    fn SetDlgItemTextA(h: Hwnd, id: i32, t: *const u8) -> i32 { SetWindowTextA(GetDlgItem(h, id), t) }
    fn GetDlgItemTextW(h: Hwnd, id: i32, to: *mut u16, n: i32) -> u32 { GetWindowTextW(GetDlgItem(h, id), to, n) as u32 }
    fn GetDlgItemTextA(h: Hwnd, id: i32, to: *mut u8, n: i32) -> u32 { GetWindowTextA(GetDlgItem(h, id), to, n) as u32 }
    fn SetDlgItemInt(h: Hwnd, id: i32, v: u32, signed: i32) -> i32 { let t = if signed != 0 { alloc::format!("{}\0", v as i32) } else { alloc::format!("{v}\0") }; SetDlgItemTextA(h, id, t.as_ptr()) }
    fn GetDlgItemInt(h: Hwnd, id: i32, ok: *mut i32, signed: i32) -> u32 {
        let mut b = [0u8; 32];
        GetDlgItemTextA(h, id, b.as_mut_ptr(), 32);
        let v = core::str::from_utf8(bytes(b.as_ptr())).ok().map(str::trim).and_then(|t| if signed != 0 { t.parse::<i32>().ok().map(|v| v as u32) } else { t.parse().ok() });
        if !ok.is_null() { *ok = v.is_some() as i32; }
        v.unwrap_or(0)
    }
    fn SendDlgItemMessageW(h: Hwnd, id: i32, m: u32, w: usize, l: isize) -> isize { msg::SendMessageW(GetDlgItem(h, id), m, w, l) }
    fn SendDlgItemMessageA(h: Hwnd, id: i32, m: u32, w: usize, l: isize) -> isize { msg::SendMessageA(GetDlgItem(h, id), m, w, l) }
    fn CheckDlgButton(h: Hwnd, id: i32, on: u32) -> i32 { send(GetDlgItem(h, id), 0xF1, on as usize, 0); 1 }
    fn IsDlgButtonChecked(h: Hwnd, id: i32) -> u32 { send(GetDlgItem(h, id), 0xF0, 0, 0) as u32 }
    fn CheckRadioButton(h: Hwnd, a: i32, b: i32, on: i32) -> i32 {
        let v = st(|s| s.wnds.get(h).map_or(Vec::new(), |w| w.kids.iter().filter_map(|&k| s.wnds.get(k).map(|w| (k, w.id as i32))).filter(|k| (a..=b).contains(&k.1)).collect::<Vec<_>>()));
        v.into_iter().for_each(|(k, id)| { send(k, 0xF1, (id == on) as usize, 0); });
        1
    }

    // ---- Avvisi ----
    fn MessageBoxW(h: Hwnd, t: *const u16, n: *const u16, kind: u32) -> i32 { message(h, units(t).to_vec(), units(n).to_vec(), kind, 0) }
    fn MessageBoxA(h: Hwnd, t: *const u8, n: *const u8, kind: u32) -> i32 { let (t, n) = (wide_ptr(t), wide_ptr(n)); MessageBoxW(h, t.as_ptr(), n.as_ptr(), kind) }
    fn MessageBoxExW(h: Hwnd, t: *const u16, n: *const u16, kind: u32, _l: u16) -> i32 { MessageBoxW(h, t, n, kind) }
    fn MessageBoxExA(h: Hwnd, t: *const u8, n: *const u8, kind: u32, _l: u16) -> i32 { MessageBoxA(h, t, n, kind) }
    // `MSGBOXPARAMS`: misura, chi lo apre, dove sono le risorse, testo, titolo, che genere, icona.
    fn MessageBoxIndirectW(p: *const [usize; 10]) -> i32 {
        let p = &*p;
        let get = |v: usize| if is_num(v) { let mut b = [0u16; 512]; let n = res::LoadStringW(p[2], v as u32, b.as_mut_ptr(), 512); b[..n.max(0) as usize].to_vec() } else { units(v as *const u16).to_vec() };
        message(p[1], get(p[3]), get(p[4]), p[5] as u32, if p[5] as u32 & 0xF0 == 0x80 { res::LoadIconW(p[2], p[6]) } else { 0 })
    }
    fn MessageBoxIndirectA(p: *const [usize; 10]) -> i32 { let p = &*p; let (t, n) = (if is_num(p[3]) { Vec::new() } else { wide_ptr(p[3] as *const u8) }, if is_num(p[4]) { Vec::new() } else { wide_ptr(p[4] as *const u8) }); let mut q = *p; if !t.is_empty() { q[3] = t.as_ptr() as usize; } if !n.is_empty() { q[4] = n.as_ptr() as usize; } MessageBoxIndirectW(&q) }
}
