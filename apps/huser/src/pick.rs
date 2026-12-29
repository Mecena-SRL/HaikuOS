//! Le finestre per scegliere un carattere e un colore (`ChooseFont`, `ChooseColor`): dialoghi fatti coi nostri controlli.
use crate::ctl::*;
use crate::dlg::{add, italian, open, GetDlgItemTextW, SetDlgItemTextW};
use crate::msg::send;
use crate::wnd::*;
use crate::*;

fn say(i: &'static str, e: &'static str) -> &'static str {
    if italian() { i } else { e }
}
unsafe fn read(h: Hwnd, id: i32) -> String {
    let mut b = [0u16; 64];
    let n = GetDlgItemTextW(h, id, b.as_mut_ptr(), 64) as usize;
    String::from_utf16_lossy(&b[..n.min(63)])
}
unsafe fn state<'a, T>(h: Hwnd, m: u32, l: isize) -> Option<&'a mut T> {
    if m == 0x110 { SetWindowLongPtrW(h, dlg::USER, l); }
    (GetWindowLongPtrW(h, dlg::USER) as *mut T).as_mut()
}
unsafe fn buttons(h: Hwnd, w: i32, y: i32) {
    add(h, "button", "OK", 0x1_0001, Rect::size(88, 30).at(w - 204, y), 1);
    add(h, "button", say("Annulla", "Cancel"), 0x1_0000, Rect::size(88, 30).at(w - 108, y), 2);
    send(h, 0x401, 1, 0);
    SetWindowPos(h, 0, 0, 0, w, y + 50, 0x16);
}

// ---- Il carattere ----

struct Font { log: [u8; 92], font: usize, flags: u32, size: i32 }
const STYLES: [(&str, &str); 4] = [("Normale", "Regular"), ("Corsivo", "Italic"), ("Grassetto", "Bold"), ("Grassetto corsivo", "Bold italic")];

unsafe extern "system" fn font(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let Some(f) = state::<Font>(h, m, l) else { return 0 };
    let combo = |id: i32, m: u32, w: usize, l: usize| send(GetDlgItem(h, id), m, w, l as isize);
    match m {
        0x110 => {
            let label = |t, x| _ = add(h, "static", t, 0, Rect::size(120, 18).at(x, 18), 0xFFFF);
            label(say("Carattere", "Font"), 20);
            label(say("Stile", "Style"), 232);
            label(say("Misura", "Size"), 394);
            add(h, "combobox", "", 0x21_0003, Rect::size(200, 220).at(20, 40), 10);
            add(h, "combobox", "", 0x21_0003, Rect::size(150, 220).at(232, 40), 11);
            add(h, "combobox", "", 0x21_0002, Rect::size(76, 220).at(394, 40), 12);
            let old = units(f.log.as_ptr().add(28) as *const u16).to_vec();
            for (i, (n, p)) in text::FAMILIES.iter().enumerate() {
                if f.flags & 0x4000 != 0 && p & 1 == 0 { continue; }
                let n = wide(n.as_bytes());
                let at = combo(10, 0x143, 0, n.as_ptr() as usize);
                if i == 0 || at == 0 || lower(&n[..n.len() - 1]) == lower(&old) { combo(10, 0x14E, at as usize, 0); }
            }
            for s in STYLES { combo(11, 0x143, 0, wide(say(s.0, s.1).as_bytes()).as_ptr() as usize); }
            combo(11, 0x14E, (f.log[20] != 0) as usize | ((i32::from_le_bytes([f.log[16], f.log[17], 0, 0]) >= 600) as usize) << 1, 0);
            for s in [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72] { combo(12, 0x143, 0, wide(alloc::format!("{s}").as_bytes()).as_ptr() as usize); }
            combo(12, 0x141, 3, 0);
            SetDlgItemTextW(h, 12, wide(alloc::format!("{}", f.size).as_bytes()).as_ptr());
            if f.flags & 0x100 != 0 {
                add(h, "button", say("Sottolineato", "Underline"), 0x1_0003, Rect::size(130, 22).at(20, 86), 13);
                add(h, "button", say("Barrato", "Strikeout"), 0x1_0003, Rect::size(130, 22).at(160, 86), 14);
                for i in 0..2 { send(GetDlgItem(h, 13 + i), 0xF1, (f.log[21 + i as usize] != 0) as usize, 0); }
            }
            add(h, "static", "AaBbYyZz 123", 0x80_0201, Rect::size(450, 110).at(20, 122), 15);
            buttons(h, 490, 250);
            font(h, 0x111, 10, 0);
            1
        }
        0x111 if matches!(w & 0xFFFF, 1 | 2) => { dlg::EndDialog(h, (w & 0xFFFF == 1) as isize); 1 }
        0x111 => {
            f.size = read(h, 12).trim().parse().unwrap_or(f.size).clamp(1, 400);
            let (style, name) = (combo(11, 0x147, 0, 0), read(h, 10));
            f.log[..4].copy_from_slice(&(-(f.size * 96 + 36) / 72).to_le_bytes());
            f.log[16..20].copy_from_slice(&(if style & 2 != 0 { 700i32 } else { 400 }).to_le_bytes());
            f.log[20] = (style & 1) as u8;
            for i in 0..2 { f.log[21 + i] = (send(GetDlgItem(h, 13 + i as i32), 0xF0, 0, 0) == 1) as u8; }
            f.log[28..].fill(0);
            for (i, c) in name.encode_utf16().take(31).enumerate() { f.log[28 + 2 * i..30 + 2 * i].copy_from_slice(&c.to_le_bytes()); }
            let new = text::CreateFontIndirectW(&f.log);
            send(GetDlgItem(h, 15), 0x30, new, 1);
            dc::DeleteObject(core::mem::replace(&mut f.font, new));
            1
        }
        _ => 0,
    }
}
/// `CHOOSEFONT`.
unsafe fn choose_font(p: *mut u8, wide: bool) -> i32 {
    let log = *(p.add(3 * P) as *const *mut u8);
    let flags = *(p.add(4 * P + 4) as *const u32);
    let old = if flags & 0x40 == 0 { [0; 92] } else if wide { *(log as *const [u8; 92]) } else { text::log_a(log) };
    let tall = i32::from_le_bytes([old[0], old[1], old[2], old[3]]).abs();
    let mut f = Font { log: old, font: 0, flags, size: if tall == 0 { 10 } else { (tall * 72 + 48) / 96 } };
    let ok = open(*(p.add(P) as *const Hwnd), say("Carattere", "Font"), font, &mut f as *mut Font as isize) == 1;
    dc::DeleteObject(f.font);
    if ok {
        if wide { *(log as *mut [u8; 92]) = f.log } else {
            core::ptr::copy_nonoverlapping(f.log.as_ptr(), log, 28);
            copy(&narrow(units(f.log.as_ptr().add(28) as *const u16)), log.add(28), 32);
        }
        *(p.add(4 * P) as *mut i32) = f.size * 10;
        *(p.add(off(88, 48)) as *mut u16) = if f.log[17] != 1 { 0x100 } else { 0x400 } | if f.log[20] != 0 { 0x200 } else { 0 };
    }
    ok as i32
}

// ---- Il colore ----

struct Color { rgb: u32, mine: *mut u32, busy: bool }
const CELL: i32 = 26;
/// Il riquadro della casella `i`: 48 colori già pronti, poi i 16 del programma.
fn cell(i: i32) -> Rect {
    Rect::size(CELL, CELL).at(20 + i % 8 * (CELL + 6), 20 + i / 8 * (CELL + 6) + if i >= 48 { 14 } else { 0 })
}
/// Otto tinte in cinque luci, e una fila di grigi.
fn ready(i: i32) -> u32 {
    let (x, y) = (i % 8, i / 8);
    if y == 5 { return (x * 255 / 7) as u32 * 0x1_0101; }
    let (h, v) = (x * 6 * 255 / 8, [110, 170, 255, 255, 255][y as usize]);
    let white = [0, 0, 0, 110, 190][y as usize];
    [0, 4 * 255, 2 * 255].into_iter().fold(0, |c, o| {
        // Quanto c'è di rosso, verde e blu in quella tinta: su, pieno, giù.
        let k = ((h + o) % (6 * 255) - 3 * 255).abs() - 255;
        c << 8 | (white + k.clamp(0, 255) * (v - white) / 255) as u32
    })
}
unsafe extern "system" fn color_box(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let Some(c) = state::<Color>(h, m, l) else { return 0 };
    let at = |i: i32| if i < 48 { ready(i) } else if c.mine.is_null() { 0xFF_FFFF } else { draw::swap(*c.mine.add(i as usize - 48)) & 0xFF_FFFF };
    match m {
        0x110 => {
            for (i, (n, _)) in [(say("Rosso", "Red"), 0), (say("Verde", "Green"), 0), (say("Blu", "Blue"), 0)].into_iter().enumerate() {
                let y = 104 + 44 * i as i32;
                add(h, "static", n, 0, Rect::size(50, 18).at(296, y + 6), 0xFFFF);
                let t = add(h, "msctls_trackbar32", "", 0x1_0010, Rect::size(170, 30).at(346, y), 20 + i);
                send(t, 0x406, 1, 255 << 16);
            }
            add(h, "static", say("Codice", "Code"), 0, Rect::size(50, 18).at(296, 242), 0xFFFF);
            add(h, "edit", "", 0x81_0000, Rect::size(90, 26).at(350, 236), 23);
            add(h, "button", say("Tieni", "Keep"), 0x1_0000, Rect::size(66, 26).at(448, 236), 24);
            buttons(h, 536, 296);
            color_box(h, 0x8001, 0, 0);
            1
        }
        // Il colore è cambiato: cursori, codice e campione seguono. `w`: chi l'ha cambiato.
        0x8001 => {
            c.busy = true;
            for i in 0..3 { if w != 20 { send(GetDlgItem(h, 20 + i), 0x405, 1, (c.rgb >> (16 - 8 * i) & 255) as isize); } }
            if w != 23 { SetDlgItemTextW(h, 23, wide(alloc::format!("{:06X}", c.rgb).as_bytes()).as_ptr()); }
            c.busy = false;
            repaint(h);
            1
        }
        0xF => {
            painting(h, 0, |d, r| _ = look(d, r, |j, _| {
                let p = j.pen();
                for i in 0..64 {
                    let r = cell(i).at(j.org.0, j.org.1);
                    look::slab(&p, r, 6.0, at(i), look::LINE, 1.0);
                    if at(i) == c.rgb { look::outline(&p, r.grow(3, 3), look::BLUE); }
                }
                look::slab(&p, Rect::size(218, 68).at(296 + j.org.0, 20 + j.org.1), 8.0, c.rgb, look::LINE, 1.0);
            }));
            1
        }
        0x201 | 0x203 => {
            let p = point(l);
            let Some(i) = (0..64).find(|&i| cell(i).has(p.0, p.1)) else { return 0 };
            c.rgb = at(i);
            if m == 0x203 { dlg::EndDialog(h, 1); }
            color_box(h, 0x8001, 0, 0)
        }
        0x114 => {
            c.rgb = (0..3).fold(0, |v, i| v << 8 | send(GetDlgItem(h, 20 + i), 0x400, 0, 0) as u32 & 255);
            color_box(h, 0x8001, 20, 0)
        }
        0x111 => match w & 0xFFFF {
            i @ (1 | 2) => { dlg::EndDialog(h, (i == 1) as isize); 1 }
            23 if w >> 16 == 0x300 && !c.busy => {
                let Some(v) = Some(read(h, 23)).filter(|s| s.trim_start_matches('#').len() == 6).and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok()) else { return 1 };
                c.rgb = v;
                color_box(h, 0x8001, 23, 0)
            }
            // Fra quelli del programma: al primo posto ancora bianco, o all'ultimo.
            24 if !c.mine.is_null() => {
                let i = (0..16).find(|&i| [c.rgb, 0xFF_FFFF].contains(&at(48 + i))).unwrap_or(15);
                *c.mine.add(i as usize) = draw::swap(c.rgb) & 0xFF_FFFF;
                repaint(h);
                1
            }
            _ => 0,
        },
        _ => 0,
    }
}

w! {
    fn ChooseFontW(p: *mut u8) -> i32 { choose_font(p, true) }
    fn ChooseFontA(p: *mut u8) -> i32 { choose_font(p, false) }
    /// `CHOOSECOLOR`: le due forme sono uguali.
    fn ChooseColorW(p: *mut u8) -> i32 {
        let (rgb, mine) = (p.add(3 * P) as *mut u32, *(p.add(4 * P) as *const *mut u32));
        let mut c = Color { rgb: if *(p.add(5 * P) as *const u32) & 1 != 0 { draw::swap(*rgb) & 0xFF_FFFF } else { 0 }, mine, busy: false };
        let ok = open(*(p.add(P) as *const Hwnd), say("Colore", "Color"), color_box, &mut c as *mut Color as isize) == 1;
        if ok { *rgb = draw::swap(c.rgb) & 0xFF_FFFF; }
        ok as i32
    }
    fn ChooseColorA(p: *mut u8) -> i32 { ChooseColorW(p) }
    fn PageSetupDlgW(_p: *mut u8) -> i32 { 0 }
    fn PageSetupDlgA(_p: *mut u8) -> i32 { 0 }
}
