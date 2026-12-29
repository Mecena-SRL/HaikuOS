//! Quello che chiamavano i programmi dell'epoca di Windows XP, e i nuovi quasi mai: varianti strette, nomi di Windows 3.1, regioni,
//! disegni in fila. Dove Windows cambia qualcosa per tutti (tasti, colori, tastiera) la risposta è sì e non succede niente.
use crate::dc::*;
use crate::draw::swap;
use crate::msg::*;
use crate::paint::{GetDC, ReleaseDC};
use crate::path::PolyBezierTo;
use crate::wnd::*;
use crate::*;

#[link(name = "kernel32")]
extern "system" {
    fn FormatMessageW(f: u32, src: *const u16, id: u32, lang: u32, o: *mut u16, n: u32, args: *const usize) -> u32;
}

#[cfg(target_arch = "x86_64")]
macro_rules! ask {
    ($($n:ident $to:path;)*) => { $(#[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n() {
        core::arch::naked_asm!("sub rsp, 56", "mov eax, [rsp+96]", "mov [rsp+32], eax", "lea rax, [rsp+104]", "mov [rsp+40], rax", "call {}", "add rsp, 56", "ret", sym $to)
    })* };
}
#[cfg(target_arch = "x86")]
macro_rules! ask {
    ($($n:ident $to:path;)*) => { $(#[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n() {
        core::arch::naked_asm!("lea eax, [esp+24]", "push eax", ".rept 5", "push [esp+24]", ".endr", "call {}", "ret", sym $to)
    })* };
}
ask! { ShellMessageBoxW box_w; ShellMessageBoxA box_a; }

/// Testo e titolo possono essere numeri fra le risorse; nel testo `%1` è il primo degli argomenti in più.
unsafe fn ask(inst: usize, h: Hwnd, t: [usize; 2], kind: u32, args: *const usize, big: bool) -> i32 {
    let [text, name] = t.map(|p| {
        let mut b = [0u16; 512];
        if is_num(p) { res::LoadStringW(inst, p as u32, b.as_mut_ptr(), 512); units(b.as_ptr()).to_vec() } else { common::given(p, big).unwrap_or_default() }
    });
    let (mut b, text) = (alloc::vec![0u16; 2048], [&text[..], &[0]].concat());
    FormatMessageW(0x2400, text.as_ptr(), 0, 0, b.as_mut_ptr(), 2048, args);
    dlg::MessageBoxW(h, b.as_ptr(), [&name[..], &[0]].concat().as_ptr(), kind)
}
unsafe extern "system" fn box_w(inst: usize, h: Hwnd, t: usize, n: usize, kind: u32, args: *const usize) -> i32 { ask(inst, h, [t, n], kind, args, true) }
unsafe extern "system" fn box_a(inst: usize, h: Hwnd, t: usize, n: usize, kind: u32, args: *const usize) -> i32 { ask(inst, h, [t, n], kind, args, false) }

/// Le proprietà di una finestra, una alla volta. Il nome può essere un numero.
unsafe fn props(h: Hwnd, big: bool, mut f: impl FnMut(usize, usize) -> i32) -> i32 {
    let all = st(|s| s.wnds.get(h).map(|w| w.props.clone()).unwrap_or_default());
    let mut r = -1;
    for (n, v) in all {
        let (w, a) = ([&n[..], &[0]].concat(), [narrow(&n), alloc::vec![0]].concat());
        r = f(if big { w.as_ptr() as usize } else { a.as_ptr() as usize }, v);
        if r == 0 { break; }
    }
    r
}

/// `DrawState`: un testo, un'icona, un'immagine o quello che disegna il programma, magari in grigio.
unsafe fn state(d: usize, f: usize, l: isize, w: usize, at: [i32; 4], how: u32, big: bool) -> i32 {
    let ([x, y, mut cx, mut cy], off) = (at, how & 0x20 != 0);
    let old = off.then(|| SetTextColor(d, GetSysColor(17)));
    let mode = SetBkMode(d, 1);
    match how & 15 {
        1 | 2 => {
            let t = common::given(l as usize, big).unwrap_or_default();
            let mut r = Rect::new(x, y, if cx > 0 { x + cx } else { x + 4096 }, if cy > 0 { y + cy } else { y + 4096 });
            text::DrawTextW(d, t.as_ptr(), t.len() as i32, &mut r, if how & 15 == 1 { 0x920 } else { 0x120 });
        }
        3 => { res::DrawIconEx(d, x, y, l as usize, cx, cy, 0, 0, 3); }
        4 => {
            let mut b = [0usize; 13];
            GetObjectW(l as usize, 32, b.as_mut_ptr() as _);
            let b = b.as_ptr() as *const i32;
            if cx == 0 { cx = *b.add(1); }
            if cy == 0 { cy = *b.add(2); }
            let m = CreateCompatibleDC(d);
            let had = SelectObject(m, l as usize);
            BitBlt(d, x, y, cx, cy, m, 0, 0, 0xCC_0020);
            SelectObject(m, had);
            DeleteDC(m);
        }
        _ if f != 0 => {
            let mut o = (0, 0);
            OffsetWindowOrgEx(d, -x, -y, &mut o);
            core::mem::transmute::<usize, unsafe extern "system" fn(usize, isize, usize, i32, i32) -> i32>(f)(d, l, w, cx, cy);
            SetWindowOrgEx(d, o.0, o.1, core::ptr::null_mut());
        }
        _ => {}
    }
    SetBkMode(d, mode);
    if let Some(c) = old { SetTextColor(d, c); }
    1
}

/// I punti dentro dei poligoni, riga per riga: pari o dispari (`ALTERNATE`), o quante volte ci si gira intorno (`WINDING`).
pub unsafe fn inside(p: *const (i32, i32), n: &[u32], wind: bool) -> usize {
    let (mut edges, mut at) = (Vec::new(), 0);
    for &k in n {
        let v = core::slice::from_raw_parts(p.add(at), k as usize);
        edges.extend((0..v.len()).map(|i| (v[i], v[(i + 1) % v.len()])).filter(|(a, b)| a.1 != b.1));
        at += k as usize;
    }
    let (top, end) = edges.iter().fold((i32::MAX, i32::MIN), |m, (a, b)| (m.0.min(a.1).min(b.1), m.1.max(a.1).max(b.1)));
    let mut out: Vec<Rect> = Vec::new();
    for y in top..end.max(top) {
        let mut x: Vec<(i32, i32)> = edges.iter().filter(|(a, b)| (a.1 <= y) != (b.1 <= y))
            .map(|(a, b)| (a.0 + ((2 * (y - a.1) as i64 + 1) * (b.0 - a.0) as i64 / (2 * (b.1 - a.1) as i64)) as i32, if a.1 < b.1 { 1 } else { -1 })).collect();
        x.sort_unstable();
        let mut turns = 0;
        for w in x.windows(2) {
            turns += if wind { w[0].1 } else { 1 };
            if w[0].0 < w[1].0 && if wind { turns != 0 } else { turns % 2 != 0 } { out.push(Rect::new(w[0].0, y, w[1].0, y + 1)); }
        }
    }
    many(out)
}
/// Una regione da tanti pezzi: quelli uno sotto l'altro e larghi uguali diventano uno.
unsafe fn many(v: Vec<Rect>) -> usize {
    let mut out: Vec<Rect> = Vec::new();
    for r in v {
        match out.iter_mut().rev().take(8).find(|o| (o.l, o.r, o.b) == (r.l, r.r, r.t)) { Some(o) => o.b = r.b, None => out.push(r) }
    }
    let all = CreateRectRgn(0, 0, 0, 0);
    st(|s| if let Some(Gdi::Region(g)) = s.gdi.get_mut(all) { g.0 = out; });
    all
}

/// Chi elenca i caratteri coi nomi stretti: `ENUMLOGFONTEX` e `NEWTEXTMETRICEX` passano da larghi a stretti.
type Fonts = extern "system" fn(*const u8, *const u8, u32, isize) -> i32;
extern "system" fn thin(e: *const u8, m: *const u8, k: u32, to: isize) -> i32 {
    let (mut a, mut b) = ([0u8; 188], [0u8; 96]);
    // SAFETY: le strutture sono di `EnumFontFamiliesExW`, e `to` viene da qui sotto.
    unsafe {
        core::ptr::copy_nonoverlapping(e, a.as_mut_ptr(), 28);
        for (from, at, n) in [(28, 28, 32), (92, 60, 64), (220, 124, 32), (284, 156, 32)] { copy(&narrow(units(e.add(from) as *const u16)), a.as_mut_ptr().add(at), n); }
        for (from, at, n) in [(0, 0, 44), (52, 48, 5), (60, 56, 40)] { core::ptr::copy_nonoverlapping(m.add(from), b.as_mut_ptr().add(at), n); }
        b[44..48].copy_from_slice(&[32, 255, 46, 32]);
        let (f, arg) = *(to as *const (Fonts, isize));
        f(a.as_ptr(), b.as_ptr(), k, arg)
    }
}

/// Riempie da un punto finché il colore è quello (`how` 1), o finché non incontra quello (0).
unsafe fn flood(h: usize, x: i32, y: i32, c: u32, how: u32) -> i32 {
    let v = st(|s| {
        let j = s.job(h)?;
        let p = s.dcs.get(h)?.p(x, y);
        let (at, b) = ((p.0 + j.org.0, p.1 + j.org.1), j.clip.bounds());
        let fits = |x: i32, y: i32| j.clip.has(x, y) && (j.s.get(x, y) & 0xFF_FFFF == swap(c) & 0xFF_FFFF) == (how == 1);
        let (w, mut seen, mut todo, mut out) = ((b.r - b.l).max(0) as usize, alloc::vec![0u64; ((b.r - b.l).max(0) as usize * (b.b - b.t).max(0) as usize).div_ceil(64)], alloc::vec![at], Vec::new());
        let mut new = |x: i32, y: i32| fits(x, y) && { let k = (y - b.t) as usize * w + (x - b.l) as usize; let no = seen[k / 64] >> (k % 64) & 1 == 0; seen[k / 64] |= 1 << (k % 64); no };
        while let Some((x, y)) = todo.pop() {
            if !new(x, y) { continue; }
            let (mut l, mut r) = (x, x + 1);
            while new(l - 1, y) { l -= 1; }
            while new(r, y) { r += 1; }
            out.push(Rect::new(l - j.org.0, y - j.org.1, r - j.org.0, y + 1 - j.org.1));
            (l..r).for_each(|x| todo.extend([(x, y - 1), (x, y + 1)]));
        }
        Some(out)
    });
    let Some(v) = v.filter(|v| !v.is_empty()) else { return 0 };
    let b = GetCurrentObject(h, 2);
    let (mode, k) = (SaveDC(h), v.len());
    SetMapMode(h, 1);
    SetWindowOrgEx(h, 0, 0, core::ptr::null_mut());
    SetViewportOrgEx(h, 0, 0, core::ptr::null_mut());
    for r in v { FillRect(h, &r, b); }
    RestoreDC(h, mode);
    (k > 0) as i32
}

w! {
    // ---- Tastiera e mouse ----
    fn GetKeyNameTextA(l: i32, to: *mut u8, n: i32) -> i32 { let mut b = [0u16; 64]; GetKeyNameTextW(l, b.as_mut_ptr(), 64); copy(&narrow(units(b.as_ptr())), to, n.max(0) as usize) as i32 }
    fn MapVirtualKeyExA(k: u32, how: u32, _l: usize) -> u32 { MapVirtualKeyW(k, how) }
    fn VkKeyScanExW(c: u16, _l: usize) -> i16 { VkKeyScanW(c) }
    fn VkKeyScanExA(c: u8, _l: usize) -> i16 { VkKeyScanW(c as u16) }
    fn LoadKeyboardLayoutW(_n: *const u16, _f: u32) -> usize { GetKeyboardLayout(0) }
    fn LoadKeyboardLayoutA(_n: *const u8, _f: u32) -> usize { GetKeyboardLayout(0) }
    fn UnloadKeyboardLayout(_l: usize) -> i32 { 1 }
    fn GetKeyboardLayoutNameA(o: *mut u8) -> i32 { copy(b"00000410", o, 9); 1 }
    fn mouse_event(_f: u32, _x: u32, _y: u32, _d: u32, _e: usize) {}
    fn BlockInput(_on: i32) -> i32 { 1 }
    fn SetDoubleClickTime(_ms: u32) -> i32 { 1 }
    fn SetCaretBlinkTime(_ms: u32) -> i32 { 1 }
    fn SwapMouseButton(_on: i32) -> i32 { 0 }
    fn SetSysColors(_n: i32, _i: usize, _c: usize) -> i32 { 1 }
    /// `GUITHREADINFO`
    fn GetGUIThreadInfo(_t: u32, o: *mut usize) -> i32 {
        let v = st(|s| pack(&[D(off(72, 48) as u32), D(s.caret.is_some() as u32), Q(s.active), Q(s.focus), Q(s.capture), Q(0), Q(0), Q(if s.caret.is_some() { s.focus } else { 0 })]));
        core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len());
        *(o.add(v.len()) as *mut Rect) = Rect::default();
        1
    }

    // ---- Messaggi ----
    fn SetMessageQueue(_n: i32) -> i32 { 1 }
    fn SetWindowsHookW(kind: i32, f: usize) -> usize { hook::SetWindowsHookExW(kind, f, 0, GetCurrentThreadId()) }
    fn SetWindowsHookA(kind: i32, f: usize) -> usize { SetWindowsHookW(kind, f) }
    fn UnhookWindowsHook(kind: i32, f: usize) -> i32 { hook::drop(kind, f) as i32 }
    fn SendMessageCallbackW(h: Hwnd, m: u32, w: usize, l: isize, f: extern "system" fn(Hwnd, u32, usize, isize), data: usize) -> i32 { f(h, m, data, SendMessageW(h, m, w, l)); 1 }
    fn SendMessageCallbackA(h: Hwnd, m: u32, w: usize, l: isize, f: extern "system" fn(Hwnd, u32, usize, isize), data: usize) -> i32 { f(h, m, data, SendMessageA(h, m, w, l)); 1 }
    fn BroadcastSystemMessageW(_f: u32, _to: *mut u32, m: u32, w: usize, l: isize) -> i32 { st(|s| s.tops.clone()).into_iter().for_each(|h| { PostMessageW(h, m, w, l); }); 1 }
    fn BroadcastSystemMessageA(f: u32, to: *mut u32, m: u32, w: usize, l: isize) -> i32 { BroadcastSystemMessageW(f, to, m, w, l) }
    fn SetLastErrorEx(e: u32, _k: u32) { SetLastError(e) }

    // ---- Finestre ----
    fn SetWindowWord(h: Hwnd, i: i32, v: u16) -> u16 { SetWindowLongW(h, i, GetWindowLongW(h, i) & !0xFFFF | v as i32) as u16 }
    fn GetClassWord(h: Hwnd, i: i32) -> u16 { GetClassLongW(h, i) as u16 }
    fn SetClassWord(h: Hwnd, i: i32, v: u16) -> u16 { SetClassLongW(h, i, GetClassLongW(h, i) & !0xFFFF | v as u32) as u16 }
    fn RealGetWindowClassA(h: Hwnd, to: *mut u8, n: u32) -> u32 { GetClassNameA(h, to, n as i32) as u32 }
    fn AnimateWindow(h: Hwnd, _ms: u32, f: u32) -> i32 { ShowWindow(h, if f & 0x1_0000 != 0 { 0 } else if f & 0x2_0000 != 0 { 5 } else { 8 }); 1 }
    fn SwitchToThisWindow(h: Hwnd, _alt: i32) { SetForegroundWindow(h); }
    fn EnumPropsW(h: Hwnd, f: extern "system" fn(Hwnd, usize, usize) -> i32) -> i32 { props(h, true, |n, v| f(h, n, v)) }
    fn EnumPropsA(h: Hwnd, f: extern "system" fn(Hwnd, usize, usize) -> i32) -> i32 { props(h, false, |n, v| f(h, n, v)) }
    fn EnumPropsExW(h: Hwnd, f: extern "system" fn(Hwnd, usize, usize, isize) -> i32, l: isize) -> i32 { props(h, true, |n, v| f(h, n, v, l)) }
    fn EnumPropsExA(h: Hwnd, f: extern "system" fn(Hwnd, usize, usize, isize) -> i32, l: isize) -> i32 { props(h, false, |n, v| f(h, n, v, l)) }
    fn SetWindowContextHelpId(h: Hwnd, n: u32) -> i32 { SetPropW(h, wide(b"SysCH").as_ptr(), n as usize) }
    fn GetWindowContextHelpId(h: Hwnd) -> u32 { GetPropW(h, wide(b"SysCH").as_ptr()) as u32 }
    fn CopyAcceleratorTableA(h: usize, o: *mut [u16; 3], n: i32) -> i32 { res::CopyAcceleratorTableW(h, o, n) }
    fn GetUserObjectInformationA(h: usize, k: i32, o: *mut u8, n: u32, need: *mut u32) -> i32 {
        if k == 1 { return GetUserObjectInformationW(h, k, o, n, need); }
        if !need.is_null() { *need = 8; }
        if o.is_null() || n < 8 { SetLastError(122); return 0; }
        copy(b"Default", o, 8);
        1
    }
    fn RegisterDeviceNotificationA(_h: usize, _p: usize, _f: u32) -> usize { 1 }
    fn DisableProcessWindowsGhosting() {}
    fn ShutdownBlockReasonCreate(_h: Hwnd, _t: usize) -> i32 { 1 }
    fn ShutdownBlockReasonDestroy(_h: Hwnd) -> i32 { 1 }
    fn ShutdownBlockReasonQuery(_h: Hwnd, _t: usize, n: *mut u32) -> i32 { *n = 0; 0 }

    // ---- Disegno ----
    fn TabbedTextOutA(h: usize, x: i32, y: i32, t: *const u8, n: i32, k: i32, p: *const i32, o: i32) -> i32 { let v = text::text_a(t, n); text::TabbedTextOutW(h, x, y, v.as_ptr(), v.len() as i32, k, p, o) }
    fn GetTabbedTextExtentA(h: usize, t: *const u8, n: i32, k: i32, p: *const i32) -> u32 { let v = text::text_a(t, n); text::GetTabbedTextExtentW(h, v.as_ptr(), v.len() as i32, k, p) }
    fn GrayStringA(d: usize, b: usize, f: usize, p: isize, n: i32, x: i32, y: i32, w: i32, t: i32) -> i32 {
        if f != 0 { return text::GrayStringW(d, b, f, p, n, x, y, w, t); }
        let v = [text::text_a(p as *const u8, if n == 0 { -1 } else { n }), alloc::vec![0]].concat();
        text::GrayStringW(d, b, 0, v.as_ptr() as isize, 0, x, y, w, t)
    }
    fn DrawStateW(d: usize, _b: usize, f: usize, l: isize, w: usize, x: i32, y: i32, cx: i32, cy: i32, how: u32) -> i32 { state(d, f, l, w, [x, y, cx, cy], how, true) }
    fn DrawStateA(d: usize, _b: usize, f: usize, l: isize, w: usize, x: i32, y: i32, cx: i32, cy: i32, how: u32) -> i32 { state(d, f, l, w, [x, y, cx, cy], how, false) }
    fn DrawCaption(h: Hwnd, d: usize, r: *const Rect, how: u32) -> i32 {
        let (mut b, on) = ([0u16; 128], how & 1 != 0);
        FillRect(d, r, if on { 3 } else { 4 });
        let n = GetWindowTextW(h, b.as_mut_ptr(), 128);
        let (c, m) = (SetTextColor(d, GetSysColor(if on { 9 } else { 19 })), SetBkMode(d, 1));
        if how & 8 != 0 { let mut r = Rect::new((*r).l + 4, (*r).t, (*r).r, (*r).b); text::DrawTextW(d, b.as_ptr(), n, &mut r, 0x8824); }
        SetTextColor(d, c);
        SetBkMode(d, m);
        1
    }
    fn DrawAnimatedRects(_h: Hwnd, _k: i32, _a: usize, _b: usize) -> i32 { 1 }
    fn ArcTo(h: usize, l: i32, t: i32, r: i32, b: i32, xa: i32, ya: i32, xb: i32, yb: i32) -> i32 { Arc(h, l, t, r, b, xa, ya, xb, yb) }
    fn PolyPolyline(h: usize, p: *const (i32, i32), n: *const i32, k: u32) -> i32 { let mut at = 0; for i in 0..k as usize { Polyline(h, p.add(at), *n.add(i)); at += *n.add(i) as usize; } 1 }
    /// Ogni punto dice che cos'è: 6 si sposta, 2 una linea, 4 (a tre a tre) una curva; 1 in più chiude.
    fn PolyDraw(h: usize, p: *const (i32, i32), k: *const u8, n: i32) -> i32 {
        let (mut i, mut from) = (0, (0, 0));
        while i < n.max(0) as usize {
            let step = match *k.add(i) & 6 { 6 => { from = *p.add(i); MoveToEx(h, from.0, from.1, core::ptr::null_mut()); 1 } 2 => { LineTo(h, (*p.add(i)).0, (*p.add(i)).1); 1 } _ => { PolyBezierTo(h, p.add(i), 3); 3 } };
            i += step;
            if *k.add(i - 1) & 1 != 0 { LineTo(h, from.0, from.1); }
        }
        1
    }
    fn LineDDA(x: i32, y: i32, to_x: i32, to_y: i32, f: extern "system" fn(i32, i32, isize), l: isize) -> i32 {
        let (dx, dy) = ((to_x - x) as i64, (to_y - y) as i64);
        let n = dx.abs().max(dy.abs());
        (0..n).for_each(|i| f(x + (dx * i / n) as i32, y + (dy * i / n) as i32, l));
        1
    }
    fn CreatePolygonRgn(p: *const (i32, i32), n: i32, mode: i32) -> usize { inside(p, &[n.max(0) as u32], mode == 2) }
    fn CreatePolyPolygonRgn(p: *const (i32, i32), n: *const u32, k: i32, mode: i32) -> usize { inside(p, core::slice::from_raw_parts(n, k.max(0) as usize), mode == 2) }
    fn CreateEllipticRgnIndirect(r: *const Rect) -> usize { CreateEllipticRgn((*r).l, (*r).t, (*r).r, (*r).b) }
    /// `RGNDATA`: quattro numeri e un contorno, poi i pezzi.
    fn ExtCreateRegion(_x: usize, _n: u32, d: *const u32) -> usize { many((0..*d.add(2) as usize).map(|i| *(d.add(8) as *const Rect).add(i)).collect()) }
    fn InvertRgn(h: usize, g: usize) -> i32 {
        let v = st(|s| if let Some(Gdi::Region(g)) = s.gdi.get(g) { g.0.clone() } else { Vec::new() });
        v.iter().for_each(|r| { PatBlt(h, r.l, r.t, r.r - r.l, r.b - r.t, 0x55_0009); });
        1
    }
    fn ExtFloodFill(h: usize, x: i32, y: i32, c: u32, how: u32) -> i32 { flood(h, x, y, c, how) }
    fn FloodFill(h: usize, x: i32, y: i32, c: u32) -> i32 { flood(h, x, y, c, 0) }
    fn CreateDIBPatternBrushPt(p: *const u8, how: u32) -> usize {
        let i = p as *const i32;
        let (n, bits) = (*i as usize, *(p.add(14) as *const u16));
        let used = if n < 40 { 0 } else { *i.add(8) as usize };
        let colors = if bits > 8 { if n == 40 && *i.add(4) == 3 { 3 } else { 0 } } else if used == 0 { 1 << bits } else { used };
        let d = GetDC(0);
        let b = CreateDIBitmap(d, p, 4, p.add(n + colors * if how == 1 { 2 } else { 4 }), p, how);
        ReleaseDC(0, d);
        let r = CreatePatternBrush(b);
        DeleteObject(b);
        r
    }
    fn CreateDIBPatternBrush(h: *const u8, how: u32) -> usize { CreateDIBPatternBrushPt(h, how) }

    // ---- Caratteri ----
    fn AddFontResourceW(p: *const u16) -> i32 { text::AddFontResourceExW(p, 0, 0) }
    fn AddFontResourceA(p: *const u8) -> i32 { AddFontResourceW(wide_ptr(p).as_ptr()) }
    fn AddFontResourceExA(p: *const u8, _f: u32, _r: usize) -> i32 { AddFontResourceA(p) }
    fn RemoveFontResourceW(_p: usize) -> i32 { 1 }
    fn RemoveFontResourceA(_p: usize) -> i32 { 1 }
    fn RemoveFontResourceExA(_p: usize, _f: u32, _r: usize) -> i32 { 1 }
    fn EnumFontFamiliesExA(h: usize, l: *const u8, f: Fonts, arg: isize, _x: u32) -> i32 { text::EnumFontFamiliesW(h, wide_ptr(l.add(28)).as_ptr(), thin, &(f, arg) as *const _ as isize) }
    fn EnumFontFamiliesA(h: usize, face: *const u8, f: Fonts, arg: isize) -> i32 { text::EnumFontFamiliesW(h, wide_ptr(face).as_ptr(), thin, &(f, arg) as *const _ as isize) }
    fn GetTextFaceA(h: usize, n: i32, o: *mut u8) -> i32 { let mut b = [0u16; 32]; text::GetTextFaceW(h, 32, b.as_mut_ptr()); let v = narrow(units(b.as_ptr())); if o.is_null() { v.len() as i32 + 1 } else { copy(&v, o, n.max(0) as usize) as i32 + 1 } }
    fn EnumFontsA(h: usize, face: *const u8, f: Fonts, arg: isize) -> i32 { EnumFontFamiliesA(h, face, f, arg) }
    fn EnumFontsW(h: usize, face: *const u16, f: Fonts, arg: isize) -> i32 { text::EnumFontFamiliesW(h, face, f, arg) }
    fn GetKerningPairsA(_h: usize, _n: u32, _p: usize) -> u32 { 0 }
    fn GetFontLanguageInfo(_h: usize) -> u32 { 0 }

    // ---- Modi ----
    fn SetTextJustification(_h: usize, _n: i32, _k: i32) -> i32 { 1 }
    fn SetMapperFlags(_h: usize, _f: u32) -> u32 { 0 }
    fn GetGraphicsMode(_h: usize) -> i32 { 1 }
    fn GetArcDirection(_h: usize) -> i32 { 1 }
    fn GetMiterLimit(_h: usize, o: *mut f32) -> i32 { *o = 10.0; 1 }
    fn GetBrushOrgEx(h: usize, o: *mut (i32, i32)) -> i32 { SetBrushOrgEx(h, 0, 0, o); SetBrushOrgEx(h, (*o).0, (*o).1, core::ptr::null_mut()); 1 }
    fn GdiSetBatchLimit(_n: u32) -> u32 { 1 }
    fn GdiGetBatchLimit() -> u32 { 1 }
    fn SetICMMode(_h: usize, _m: i32) -> i32 { 1 }
    fn SetColorAdjustment(_h: usize, _p: usize) -> i32 { 1 }
    fn GetBitmapDimensionEx(_b: usize, o: *mut (i32, i32)) -> i32 { *o = (0, 0); 1 }
    fn SetBitmapDimensionEx(_b: usize, _w: i32, _h: i32, o: *mut (i32, i32)) -> i32 { if !o.is_null() { *o = (0, 0); } 1 }

    // ---- shell32 e comdlg32 ----
    fn GetFileTitleW(p: *const u16, o: *mut u16, n: u16) -> i16 { let v = units(p); let t = &v[v.iter().rposition(|c| matches!(c, 92 | 47 | 58)).map_or(0, |i| i + 1)..]; if t.len() >= n as usize { return t.len() as i16 + 1; } copy(t, o, n as usize); 0 }
    fn GetFileTitleA(p: *const u8, o: *mut u8, n: u16) -> i16 { let v = bytes(p); let t = &v[v.iter().rposition(|c| matches!(c, 92 | 47 | 58)).map_or(0, |i| i + 1)..]; if t.len() >= n as usize { return t.len() as i16 + 1; } copy(t, o, n as usize); 0 }
    fn ShellAboutA(h: Hwnd, app: *const u8, more: *const u8, i: usize) -> i32 { shell::ShellAboutW(h, wide_ptr(app).as_ptr(), if more.is_null() { core::ptr::null() } else { wide_ptr(more).as_ptr() }, i) }
    fn ILAppendID(p: *mut u16, one: *const u16, last: i32) -> *mut u16 { let r = if last != 0 { folder::ILCombine(p, one) } else { folder::ILCombine(one, p) }; shell::ILFree(p as _); r }
    fn SHFreeNameMappings(_h: usize) {}
    fn SHQueryRecycleBinW(_p: usize, o: *mut u8) -> i32 { o.add(off(8, 4)).write_bytes(0, 16); 0 }
    fn SHQueryRecycleBinA(p: usize, o: *mut u8) -> i32 { SHQueryRecycleBinW(p, o) }
    fn SHEmptyRecycleBinW(_h: Hwnd, _p: usize, _f: u32) -> i32 { 0 }
    fn SHEmptyRecycleBinA(_h: Hwnd, _p: usize, _f: u32) -> i32 { 0 }
}
