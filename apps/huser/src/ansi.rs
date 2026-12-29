//! Fra programmi coi testi stretti e procedure coi testi larghi, e il contrario: si traducono i messaggi che portano
//! testi. Il testo stretto è UTF-8.
use crate::wnd::Create;
use crate::*;

/// Messaggi con un testo dentro `l`, finito da zero.
fn text_in(m: u32) -> bool {
    matches!(m, 0xC | 0xC2 | 0x1A | 0x143 | 0x14A | 0x14C | 0x14D | 0x158 | 0x180 | 0x181 | 0x18C | 0x18F | 0x1A2)
}

/// Il testo largo dietro `p`, se è un testo.
unsafe fn w_of(p: usize) -> Vec<u8> {
    let mut v = narrow(units(p as *const u16));
    v.push(0);
    v
}

/// Un programma stretto manda `m` a una procedura larga.
pub unsafe fn to_wide(f: Proc, h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    match m {
        // Le voci che il programma si disegna da solo non sono testi.
        0x143 | 0x148..=0x14A | 0x14C | 0x14D | 0x158 | 0x180..=0x1A2 if !list::strings(ctl::item_style(h)) => f(h, m, w, l),
        _ if text_in(m) && !is_num(l as usize) => f(h, m, w, wide_ptr(l as *const u8).as_ptr() as isize),
        // `WM_NCCREATE`, `WM_CREATE`
        0x81 | 1 if l != 0 => {
            let mut c = *(l as *const Create);
            let name = wide_ptr(c.name as *const u8);
            if !is_num(c.name) {
                c.name = name.as_ptr() as usize;
            }
            f(h, m, w, &c as *const Create as isize)
        }
        // `WM_MDICREATE`: classe e titolo sono i primi due.
        0x220 => {
            let mut c = *(l as *const [usize; off(7, 9)]);
            let t = [0, 1].map(|i| if is_num(c[i]) { Vec::new() } else { wide_ptr(c[i] as *const u8) });
            (0..2).filter(|&i| !is_num(c[i])).collect::<Vec<_>>().into_iter().for_each(|i| c[i] = t[i].as_ptr() as usize);
            f(h, m, w, c.as_ptr() as isize)
        }
        // `WM_GETTEXT`
        0xD => {
            let mut b = alloc::vec![0u16; w.min(1 << 20) + 1];
            f(h, m, w.min(1 << 20), b.as_mut_ptr() as isize);
            copy(&narrow(units(b.as_ptr())), l as *mut u8, w) as isize
        }
        // `WM_GETTEXTLENGTH`, `CB_GETLBTEXTLEN`, `LB_GETTEXTLEN`: in byte. Basta un numero abbastanza grande.
        0xE | 0x149 | 0x18A => match f(h, m, w, l) {
            n if n <= 0 => n,
            n if m == 0xE => { let mut b = alloc::vec![0u16; n as usize + 1]; f(h, 0xD, b.len(), b.as_mut_ptr() as isize); narrow(units(b.as_ptr())).len() as isize }
            n => 3 * n,
        },
        // `EM_GETLINE`: quanto posto c'è lo dice la prima parola.
        0xC4 => {
            let cap = (l as *const u16).read_unaligned() as usize;
            let mut b = alloc::vec![0u16; cap.max(1) + 1];
            b[0] = cap as u16;
            let n = f(h, m, w, b.as_mut_ptr() as isize).clamp(0, cap as isize) as usize;
            let t = narrow(&b[..n]);
            let n = t.len().min(cap);
            core::ptr::copy_nonoverlapping(t.as_ptr(), l as *mut u8, n);
            n as isize
        }
        // `CB_GETLBTEXT`, `LB_GETTEXT`
        0x148 | 0x189 => {
            let n = f(h, m + 1, w, 0);
            if n < 0 {
                return n;
            }
            let mut b = alloc::vec![0u16; n as usize + 1];
            f(h, m, w, b.as_mut_ptr() as isize);
            let t = narrow(units(b.as_ptr()));
            copy(&t, l as *mut u8, t.len() + 1) as isize
        }
        _ => f(h, m, w, l),
    }
}

/// Il sistema, o un programma largo, manda `m` a una procedura stretta.
pub unsafe fn to_narrow(f: Proc, h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    match m {
        0x143 | 0x148..=0x14A | 0x14C | 0x14D | 0x158 | 0x180..=0x1A2 if !list::strings(ctl::item_style(h)) => f(h, m, w, l),
        _ if text_in(m) && !is_num(l as usize) => f(h, m, w, w_of(l as usize).as_ptr() as isize),
        0x81 | 1 if l != 0 => {
            let mut c = *(l as *const Create);
            let (name, class) = (if is_num(c.name) { Vec::new() } else { w_of(c.name) }, if is_num(c.class) { Vec::new() } else { w_of(c.class) });
            if !is_num(c.name) {
                c.name = name.as_ptr() as usize;
            }
            if !is_num(c.class) {
                c.class = class.as_ptr() as usize;
            }
            f(h, m, w, &c as *const Create as isize)
        }
        0xD => {
            let mut b = alloc::vec![0u8; 3 * w.min(1 << 20) + 1];
            f(h, m, b.len(), b.as_mut_ptr() as isize);
            let mut t = wide_ptr(b.as_ptr());
            t.pop();
            copy(&t, l as *mut u16, w) as isize
        }
        // Una lettera fuori dall'ASCII arriva un byte alla volta.
        0x102 | 0x106 | 0x109 if w > 0x7F => {
            let mut r = 0;
            for b in narrow(&[w as u16]) {
                r = f(h, m, b as usize, l);
            }
            r
        }
        _ => f(h, m, w, l),
    }
}
