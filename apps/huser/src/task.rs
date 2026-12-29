//! `TaskDialog`: l'avviso di Windows Vista, con i pulsanti che vuole il programma, le caselle e una funzione da chiamare. È il
//! nostro solito avviso (`dlg::ask`) con più cose dentro; la barra che avanza e il testo da aprire non si vedono.
use crate::dlg::*;
use crate::msg::send;
use crate::wnd::*;
use crate::*;

type Back = unsafe extern "system" fn(Hwnd, u32, usize, isize, usize) -> i32;
struct Task {
    a: Ask,
    back: Option<Back>,
    data: usize,
    flags: u32,
    /// L'ultima scelta fatta fra i cerchietti, e se la casella è accesa.
    radio: i32,
    check: bool,
}
const CHECK: usize = 0x7FF1;

/// `TASKDIALOGCONFIG`: i campi in fila, senza spazi.
struct Fields(*const u8);
impl Fields {
    unsafe fn d(&mut self) -> u32 { let v = (self.0 as *const u32).read_unaligned(); self.0 = self.0.add(4); v }
    unsafe fn q(&mut self) -> usize { let v = (self.0 as *const usize).read_unaligned(); self.0 = self.0.add(P); v }
    unsafe fn list(&mut self, inst: usize) -> Vec<(usize, Vec<u16>)> {
        let (n, mut p) = (self.d(), Fields(self.q() as *const u8));
        (0..n).map(|_| (p.d() as usize, text(inst, p.q()))).collect()
    }
}
unsafe fn text(inst: usize, p: usize) -> Vec<u16> {
    let mut b = [0u16; 512];
    if p == 0 { Vec::new() } else if is_num(p) { let n = res::LoadStringW(inst, p as u32, b.as_mut_ptr(), 512); b[..n.max(0) as usize].to_vec() } else { units(p as *const u16).to_vec() }
}
fn common(f: u32) -> impl Iterator<Item = (usize, Vec<u16>)> {
    [(1, 1), (2, 6), (4, 7), (16, 4), (8, 2), (32, 8)].into_iter().filter(move |k| f & k.0 != 0).map(|k| (k.1, named(k.1)))
}
unsafe fn picture(p: usize) -> usize {
    match p { 0 => 0, 0xFFFF => res::LoadIconW(0, 32515), 0xFFFE => res::LoadIconW(0, 32513), 0xFFF9..=0xFFFD => res::LoadIconW(0, 32516), p => res::LoadIconW(0, p) }
}

unsafe extern "system" fn proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let t = if m == 0x110 { SetPropW(h, wide(b"task").as_ptr(), l as usize); l as usize } else { GetPropW(h, wide(b"task").as_ptr()) } as *mut Task;
    if t.is_null() { return 0; }
    let (back, data) = ((*t).back, (*t).data);
    let tell = |n: u32, w: usize| back.map_or(0, |f| f(h, n, w, 0, data));
    match m {
        0x110 => {
            ask(h, m, w, &(*t).a as *const Ask as isize);
            if (*t).flags & 0x800 != 0 { msg::SetTimer(h, 1, 200, 0); }
            tell(7, 0);
            tell(0, 0);
            0
        }
        0x113 => { tell(4, 200); 1 }
        2 => { tell(5, 0); 0 }
        0x111 if w >> 16 == 0 => {
            let id = match w & 0xFFFF { 2 => GetWindowLongPtrW(h, USER) as usize, i => i };
            match (*t).a.more.iter().find(|x| x.0 == id) {
                Some(_) if id == CHECK => { (*t).check = IsDlgButtonChecked(h, id as i32) != 0; tell(8, (*t).check as usize); }
                Some(_) => { (*t).radio = id as i32; tell(6, id); }
                // Se il programma risponde altro da zero, l'avviso resta.
                None => if id != 0 && tell(2, id) == 0 { EndDialog(h, id as isize); },
            }
            1
        }
        // `TDM_CLICK_BUTTON`, `TDM_ENABLE_BUTTON`, `TDM_SET_ELEMENT_TEXT`: il solo testo che si vede è quello in cima.
        0x466 => { send(h, 0x111, w, 0); 1 }
        0x46F => { EnableWindow(GetDlgItem(h, w as i32), l as i32); 1 }
        0x46C | 0x472 => { if w == 0 { SetDlgItemTextW(h, 0xFFFF, l as *const u16); } 1 }
        _ => 0,
    }
}
unsafe fn show(h: Hwnd, title: Vec<u16>, mut t: Task, main: usize) -> (i32, Task) {
    if t.a.keys.is_empty() { t.a.keys.push((1, named(1))); }
    t.a.main = t.a.keys.iter().position(|k| k.0 == main).unwrap_or(0);
    t.a.esc = if t.a.keys.iter().any(|k| k.0 == 2) || t.flags & 8 != 0 { 2 } else if t.a.keys.len() == 1 { t.a.keys[0].0 as isize } else { 0 };
    let r = dlg::bare(h, &title, proc as *const () as usize, &mut t as *mut Task as isize);
    (r.max(0) as i32, t)
}
/// Titolo grande e testo, uno sotto l'altro, senza i segni dei collegamenti (`<a href="…">`).
fn both(a: Vec<u16>, b: Vec<u16>) -> Vec<u16> {
    let mut inside = false;
    let link = b.windows(3).any(|w| w == [60, 97, 32]);
    let b: Vec<u16> = b.into_iter().filter(|&c| { if link && c == 60 { inside = true; } let keep = !inside; if c == 62 { inside = false; } keep }).collect();
    if a.is_empty() || b.is_empty() { [a, b].concat() } else { [&a[..], &[10, 10], &b[..]].concat() }
}

w! {
    fn TaskDialog(h: Hwnd, inst: usize, title: usize, main: usize, more: usize, keys: u32, icon: usize, got: *mut i32) -> i32 {
        let a = Ask { text: both(text(inst, main), text(inst, more)), icon: picture(icon), keys: common(keys).collect(), main: 0, esc: 0, more: Vec::new() };
        let (r, _) = show(h, text(inst, title), Task { a, back: None, data: 0, flags: 0, radio: 0, check: false }, 0);
        if !got.is_null() { *got = r; }
        0
    }
    fn TaskDialogIndirect(p: *const u8, got: *mut i32, radio: *mut i32, check: *mut i32) -> i32 {
        let mut f = Fields(p.add(4));
        let (h, inst, flags, keys, title, icon) = (f.q(), f.q(), f.d(), f.d(), f.q(), f.q());
        let words = both(text(inst, f.q()), text(inst, f.q()));
        let mut own = f.list(inst);
        let (main, rings, first, tick) = (f.d() as usize, f.list(inst), f.d() as i32, text(inst, f.q()));
        for _ in 0..4 { f.q(); }
        let foot = text(inst, f.q());
        let (back, data) = (f.q(), f.q());
        own.extend(common(keys));
        let pick = if flags & 0x4000 != 0 || rings.is_empty() { 0 } else if first == 0 { rings[0].0 as i32 } else { first };
        let mut more: Vec<_> = rings.into_iter().enumerate().map(|(i, (id, t))| (id, t, if i == 0 { 0x2_0009 } else { 9 }, id as i32 == pick)).collect();
        if !tick.is_empty() { more.push((CHECK, tick, 0x2_0003, flags & 0x100 != 0)); }
        let a = Ask { text: both(words, foot), icon: if flags & 2 != 0 { icon } else { picture(icon) }, keys: own, main: 0, esc: 0, more };
        let (r, t) = show(h, text(inst, title), Task { a, back: core::mem::transmute::<usize, Option<Back>>(back), data, flags, radio: pick, check: flags & 0x100 != 0 }, main);
        if !got.is_null() { *got = r; }
        if !radio.is_null() { *radio = t.radio; }
        if !check.is_null() { *check = t.check as i32; }
        0
    }
}
