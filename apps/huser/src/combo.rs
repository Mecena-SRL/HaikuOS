//! Il menu a tendina di Windows (`COMBOBOX`): un campo (una casella di testo, o la voce scelta) e un elenco (`list.rs`)
//! che si apre sopra a tutto. Le voci stanno solo nell'elenco.
use crate::ctl::*;
use crate::edit::{face, Edit};
use crate::list::List;
use crate::look::How;
use crate::msg::send;
use crate::wnd::*;
use crate::*;

const DRAWN: u32 = 0x30;
/// Il posto della freccia.
const ARROW: i32 = 22;

#[derive(Default)]
struct Combo {
    edit: Hwnd,
    list: Hwnd,
    /// Altezza del campo, e quella chiesta con l'elenco aperto.
    tall: i32,
    full: i32,
    wide: i32,
    open: bool,
    /// La voce scelta quando si è aperto.
    before: isize,
    bar: u32,
    /// Il posto di una figura prima della casella di testo (`ComboBoxEx32`).
    left: i32,
    /// Il testo del campo lo sta cambiando il controllo, non la persona.
    quiet: bool,
}

fn get<T: Default>(h: Hwnd, f: impl FnOnce(&mut Combo) -> T) -> T {
    with(h, |_, c: &mut Combo| f(c)).unwrap_or_default()
}
/// 1 elenco sempre in vista, 2 testo ed elenco, 3 solo voci dell'elenco.
fn kind(h: Hwnd) -> u32 {
    style(h) & 3
}
unsafe fn current(h: Hwnd) -> isize {
    send(get(h, |c| c.list), 0x188, 0, 0)
}
unsafe fn text_of(list: Hwnd, i: isize) -> Vec<u16> {
    let n = if i >= 0 { send(list, 0x18A, i as usize, 0) } else { -1 };
    if n < 0 || !list::strings(style(list)) {
        return Vec::new();
    }
    let mut v = alloc::vec![0u16; n as usize + 1];
    send(list, 0x189, i as usize, v.as_mut_ptr() as isize);
    v
}

pub unsafe fn inset(h: Hwnd, n: i32) {
    get(h, |c| c.left = n);
    place(h);
}

/// Il campo mostra la voce scelta.
unsafe fn sync(h: Hwnd) {
    let (edit, list) = get(h, |c| (c.edit, c.list));
    if edit != 0 {
        let mut t = text_of(list, current(h));
        if t.is_empty() { t.push(0); }
        get(h, |c| c.quiet = true);
        send(edit, 0xC, 0, t.as_ptr() as isize);
        get(h, |c| c.quiet = false);
        if GetFocus() == edit { send(edit, 0xB1, 0, -1); }
    }
    repaint(h);
}

unsafe fn open(h: Hwnd) {
    if kind(h) < 2 || get(h, |c| c.open) {
        return;
    }
    // Molti programmi riempiono l'elenco solo adesso.
    tell(h, 7);
    let before = current(h);
    let (list, tall, full, wide) = get(h, |c| { (c.open, c.before) = (true, before); (c.list, c.tall, c.full, c.wide) });
    let (n, one) = (send(list, 0x18B, 0, 0) as i32, send(list, 0x1A1, 0, 0).max(1) as i32);
    let room = (full - tall) / one;
    let rows = n.clamp(1, if room < 3 { 12 } else { room });
    let mut r = Rect::default();
    GetWindowRect(h, &mut r);
    let t = rows * one + 2;
    // Sotto il campo, o sopra se lo schermo finisce.
    let y = if r.b + t > msg::screen().1 && r.t > t { r.t - t } else { r.b };
    SetWindowPos(list, 0, r.l, y, r.w().max(wide), t, 0x10);
    send(list, 0x186, before as usize, 0);
    ShowWindow(list, 8);
    with(list, |_, l: &mut List| l.open = true);
    SetCapture(list);
    repaint(h);
}

/// Chiude l'elenco; `take`: la voce illuminata è quella scelta.
pub unsafe fn close(h: Hwnd, take: bool) {
    let (was, list, before) = get(h, |c| (core::mem::take(&mut c.open), c.list, c.before));
    if !was {
        return;
    }
    with(list, |_, l: &mut List| l.open = false);
    if GetCapture() == list { ReleaseCapture(); }
    ShowWindow(list, 0);
    let now = current(h);
    if take && now != before { sync(h); } else if !take { send(list, 0x186, before as usize, 0); }
    tell(h, if take { 9 } else { 10 });
    tell(h, 8);
    if take && now != before { tell(h, 1); }
    repaint(h);
}

/// L'elenco avvisa: la persona ha cambiato voce coi tasti, o ha fatto doppio clic.
pub unsafe fn from_list(h: Hwnd, code: u32) {
    if code == 1 {
        let now = current(h);
        sync(h);
        get(h, |c| c.before = now);
        tell(h, 9);
    }
    if code <= 2 { tell(h, code); }
}

/// Un tasto nel campo; vero se era per l'elenco.
pub unsafe fn key(h: Hwnd, k: usize, l: isize) -> bool {
    let (is_open, list, edit) = get(h, |c| (c.open, c.list, c.edit));
    let alt = l >> 29 & 1 != 0;
    match k {
        0x73 | 0x26 | 0x28 if (k == 0x73 || alt) && kind(h) > 1 => { if is_open { close(h, true) } else { open(h) } }
        13 | 27 if is_open => close(h, k == 13),
        9 if is_open => { close(h, true); return false }
        0x26 | 0x28 | 0x21 | 0x22 if !alt => return list::key(list, k),
        0x23..=0x25 | 0x27 if edit == 0 => return list::key(list, k),
        _ => return false,
    }
    true
}

unsafe fn place(h: Hwnd) {
    let c = area(h);
    let (edit, list, tall, left) = get(h, |c| (c.edit, c.list, c.tall, c.left));
    let line = with(h, |s, _: &mut Combo| { let f = face(s, h); f.asc + f.desc }).unwrap_or(16);
    if edit != 0 { MoveWindow(edit, 3 + left, (tall - line) / 2, c.w() - 5 - left - if kind(h) == 1 { 0 } else { ARROW }, line, 1); }
    if kind(h) < 2 { MoveWindow(list, 0, tall, c.w(), (c.h() - tall).max(0), 1); }
    repaint(h);
}

unsafe fn draw(h: Hwnd, d: usize, all: Rect) {
    let (edit, list, tall, open) = get(h, |c| (c.edit, c.list, c.tall, c.open));
    let st_ = style(h);
    let (off, focus) = (st_ & WS_DISABLED != 0, { let f = GetFocus(); f == h || f == edit && edit != 0 });
    let b = brush(h, 0x138, d);
    dc::FillRect(d, &all, b);
    let c = Rect { b: tall, ..all };
    let how = How { off, focus: focus || open, ..How::default() };
    let ink = if off { look::GREY } else { look::INK };
    look(d, c, |j, o| { look::field(j, o, how); if st_ & 3 > 1 { look::arrow(j, Rect { l: o.r - ARROW, ..o }, 1, ink); } });
    let left = get(h, |c| c.left);
    if edit != 0 && left == 0 {
        return;
    }
    let r = Rect { r: if edit != 0 { left } else { c.r - ARROW }, ..c }.grow(-2, -2);
    let i = current(h);
    if st_ & DRAWN != 0 {
        if i >= 0 || edit != 0 {
            let id = GetDlgCtrlID(h);
            let data = send(list, 0x199, i as usize, 0) as usize;
            dc::SetTextColor(d, dc::GetSysColor(8));
            dc::SetBkColor(d, 0xFF_FFFF);
            let x = DrawItem { kind: 3, id: id as u32, item: i as u32, action: 1, state: 0x1000 | (off as u32) << 2 | (focus as u32) << 4, hwnd: h, dc: d, r, data };
            send(GetParent(h), 0x2B, id as usize, &x as *const DrawItem as isize);
        }
        return;
    }
    let mut t = text_of(list, i);
    t.pop();
    color(d, ink);
    write(d, &t, Rect { l: r.l + 5, ..r }, 0x4_0824);
}

pub unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let (edit, list) = get(h, |c| (c.edit, c.list));
    let st_ = style(h);
    match m {
        // La barra è dell'elenco, non sua.
        0x81 => { born(h, Combo { bar: st_ & WS_VSCROLL, ..Combo::default() }); st(|s| if let Some(w) = s.wnds.get_mut(h) { (w.style, w.ex) = (w.style & !(WS_VSCROLL | WS_BORDER), w.ex & !0x200) }); return base(h, m, w, l) }
        1 => {
            let c = &*(l as *const Create);
            let of = |b: u32, to: u32| if st_ & b != 0 { to } else { 0 };
            let ls = 0x8001 | st_ & DRAWN | get(h, |c| c.bar) | of(0x100, 2) | of(0x200, 0x40) | of(0x800, 0x1000);
            let name = wide(b"combolbox");
            let list = if st_ & 3 < 2 {
                CreateWindowExW(0, name.as_ptr(), core::ptr::null(), WS_CHILD | WS_VISIBLE | WS_BORDER | ls, 0, 0, 0, 0, h, 1000, c.inst, h)
            } else {
                CreateWindowExW(0x80, name.as_ptr(), core::ptr::null(), 0x8000_0000 | WS_BORDER | WS_VSCROLL | ls, 0, 0, 0, 0, h, 0, c.inst, h)
            };
            get(h, |c| c.list = list);
            if st_ & 3 != 3 {
                let edit = CreateWindowExW(0, wide(b"edit").as_ptr(), c.name as *const u16, WS_CHILD | WS_VISIBLE | 0x180 | of(0x2000, 8) | of(0x4000, 0x10) | st_ & WS_DISABLED, 0, 0, 0, 0, h, 1001, c.inst, 0);
                get(h, |c| c.edit = edit);
                with(edit, |_, e: &mut Edit| e.combo = h);
            }
            let one = send(list, 0x1A1, 0, 0) as i32;
            get(h, |c| c.tall = one + 6);
            SetWindowPos(h, 0, 0, 0, c.w, c.h, 0x16);
            place(h);
            return 0;
        }
        // Chiuso è alto quanto il campo: il resto è per l'elenco.
        0x46 if st_ & 3 > 1 => {
            // `WINDOWPOS`: altezza e come.
            let p = (l as *mut i32).add(off(7, 5));
            if *p.add(1) & 1 == 0 {
                let (full, tall) = (*p, get(h, |c| c.tall));
                if full > tall { get(h, |c| c.full = full); }
                *p = tall;
            }
            return 0;
        }
        5 => place(h),
        2 => { if st_ & 3 > 1 { DestroyWindow(list); } }
        0xF | 0x318 => painting(h, w, |d, c| draw(h, d, c)),
        0x30 => {
            base(h, m, w, l);
            send(list, m, w, l);
            if edit != 0 { send(edit, m, w, l); }
            let one = send(list, 0x1A1, 0, 0) as i32;
            let full = get(h, |c| { c.tall = one + 6; c.full });
            let r = area(h);
            SetWindowPos(h, 0, 0, 0, r.w(), if st_ & 3 > 1 { full } else { r.h() }, 0x16);
            place(h);
        }
        0xA => { if edit != 0 { EnableWindow(edit, w as i32); } repaint(h); }
        0x87 => {
            let all = get(h, |c| c.open) && l != 0 && matches!((*(l as *const msg::Msg)).w, 13 | 27);
            return 0x81 | if all { 4 } else { 0 };
        }
        // Testo: quello del campo.
        0xC | 0xD | 0xE | 0x300..=0x304 if edit != 0 => return send(edit, m, w, l),
        0xD | 0xE => { let mut t = text_of(list, current(h)); t.pop(); return if m == 0xD { copy(&t, l as *mut u16, w) } else { t.len() } as isize }
        0xC => return -1,
        // Arrivando qui tutto il testo è scelto: scrivere lo sostituisce.
        7 => if edit != 0 { SetFocus(edit); send(edit, 0xB1, 0, -1); } else { repaint(h); tell(h, 3); },
        8 => if edit == 0 || w != edit { close(h, false); repaint(h); if edit == 0 { tell(h, 4); } },
        0x111 if l as usize == edit && edit != 0 => {
            match w >> 16 {
                0x100 => { repaint(h); tell(h, 3); }
                0x200 => { close(h, false); repaint(h); tell(h, 4); }
                c @ (0x300 | 0x400) if !get(h, |c| c.quiet) => {
                    // Quello scritto a mano non è una voce, finché non si sceglie.
                    if c == 0x400 { with(list, |_, l: &mut List| l.forget()); }
                    tell(h, if c == 0x300 { 5 } else { 6 });
                }
                _ => {}
            }
        }
        // L'elenco chiede i colori e i disegni a chi contiene il menu.
        0x133 | 0x134 | 0x138 if l != h as isize => return send(GetParent(h), m, w, l),
        0x201 | 0x203 if st_ & 3 > 1 => {
            if edit == 0 { SetFocus(h); } else if GetFocus() != edit { SetFocus(h); }
            if get(h, |c| c.open) { close(h, false) } else { open(h) }
        }
        0x100 | 0x104 => if !key(h, w, l) { return DefWindowProcW(h, m, w, l) },
        0x102 if edit == 0 => { send(list, m, w, l); }
        0x20A => if get(h, |c| c.open) { send(list, m, w, l); } else if GetFocus() == h || edit != 0 && GetFocus() == edit { list::key(list, if (w as i32) < 0 { 0x28 } else { 0x26 }); } else { return DefWindowProcW(h, m, w, l) },
        // Le voci: le stesse domande dell'elenco, coi numeri dei menu a tendina.
        0x140 if edit != 0 => return send(edit, 0xB0, w, l),
        0x141 => if edit != 0 { send(edit, 0xC5, w, l); return 1; },
        0x142 if edit != 0 => { send(edit, 0xB1, l as i16 as usize, (l >> 16) as i16 as isize); return 1 }
        0x143 => return send(list, 0x180, w, l),
        0x144 => { let c = current(h); let r = send(list, 0x182, w, l); if c == w as isize { sync(h); } return r }
        0x146 => return send(list, 0x18B, w, l),
        0x147 => return current(h),
        0x148 => return send(list, 0x189, w, l),
        0x149 => return send(list, 0x18A, w, l),
        0x14A => return send(list, 0x181, w, l),
        0x14B => { send(list, 0x184, w, l); sync(h); }
        0x14C => return send(list, 0x18F, w, l),
        0x14D => { let r = send(list, 0x18C, w, l); if r >= 0 { sync(h); } return r }
        0x14E => { let r = send(list, 0x186, w, l); sync(h); return r }
        0x14F => { if w != 0 { open(h) } else { close(h, false) } return 1 }
        0x150 => return send(list, 0x199, w, l),
        0x151 => return send(list, 0x19A, w, l),
        0x152 => {
            let r = &mut *(l as *mut Rect);
            GetWindowRect(h, r);
            let (full, wide) = get(h, |c| (c.full, c.wide));
            (r.r, r.b) = (r.r.max(r.l + wide), r.t + full.max(r.h()));
            return 1;
        }
        // Altezza del campo (-1) o delle voci.
        0x153 => { if w as i32 == -1 { get(h, |c| c.tall = l as i32 + 6); } else { send(list, 0x1A0, w, l); } let (f, r) = (get(h, |c| c.full), area(h)); SetWindowPos(h, 0, 0, 0, r.w(), f, 0x16); }
        0x154 => return if w as i32 == -1 { get(h, |c| c.tall - 6) as isize } else { send(list, 0x1A1, w, l) },
        0x157 => return get(h, |c| c.open) as isize,
        0x158 => return send(list, 0x1A2, w, l),
        0x15B => return send(list, 0x18E, w, l),
        0x15C => return send(list, 0x197, w, l),
        0x15D | 0x15E => return send(list, m + 0x36, w, l),
        0x15F => return get(h, |c| c.wide).max(area(h).w()) as isize,
        0x160 => { get(h, |c| c.wide = w as i32); return w as isize }
        0x161 => return w as isize,
        // `COMBOBOXINFO`
        0x164 => {
            let (c, tall, o) = (area(h), get(h, |c| c.tall), get(h, |c| c.open));
            let p = l as *mut u8;
            (p.add(4) as *mut [Rect; 2]).write_unaligned([Rect::new(3, 3, c.r - ARROW, tall - 3), Rect::new(c.r - ARROW, 0, c.r, tall)]);
            (p.add(36) as *mut u32).write_unaligned(if st_ & 3 < 2 { 0x8000 } else { (o as u32) << 3 });
            (p.add(40) as *mut [Hwnd; 3]).write_unaligned([h, edit, list]);
            return 1;
        }
        0x145 => return -1,
        _ => return base(h, m, w, l),
    }
    0
}

w! {
    fn GetComboBoxInfo(h: Hwnd, p: *mut u8) -> i32 { send(h, 0x164, 0, p as isize) as i32 }
}
