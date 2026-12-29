//! `comctl32`: quello che i controlli più ricchi hanno in comune, le procedure messe una sull'altra
//! (`SetWindowSubclass`) e gli elenchi di immagini.
use crate::msg::send;
use crate::wnd::*;
use crate::*;

/// `NM_CLICK`; doppio, destro e doppio destro vengono sotto.
pub const CLICK: i32 = -2;

/// `NMHDR` e quello che segue, in parole da 8 byte: chi manda, il suo numero, che cosa è successo.
pub fn packet(h: Hwnd, code: i32, more: &[usize]) -> Vec<usize> {
    let id = st(|s| s.wnds.get(h).map_or(0, |w| w.id));
    [h, id, code as u32 as usize].into_iter().chain(more.iter().copied()).collect()
}
/// Avvisa chi contiene il controllo (`WM_NOTIFY`).
pub unsafe fn notify(h: Hwnd, code: i32, more: &[usize]) -> isize {
    let mut p = packet(h, code, more);
    let to = st(|s| s.wnds.get(h).map_or(0, |w| w.parent));
    if to == 0 { 0 } else { send(to, 0x4E, p[1], p.as_mut_ptr() as isize) }
}

/// Chi contiene il controllo vuole i testi stretti (`WM_NOTIFYFORMAT`)?
pub unsafe fn thin(h: Hwnd) -> bool {
    let p = GetParent(h);
    match send(p, 0x55, h, 3) {
        1 => true,
        2 => false,
        _ => !st(|s| s.wnds.get(p).is_none_or(|w| w.subs.as_ref().map_or(w.wide, |x| x.wide))),
    }
}
/// Un testo scritto dal programma in una struttura; niente se lo dirà dopo (`LPSTR_TEXTCALLBACK`).
pub unsafe fn given(p: usize, big: bool) -> Option<Vec<u16>> {
    match p {
        usize::MAX => None,
        p if big => Some(units(p as *const u16).to_vec()),
        p => { let mut t = wide_ptr(p as *const u8); t.pop(); Some(t) }
    }
}
/// Il contrario: un testo nel posto che dà il programma. Quante lettere.
pub unsafe fn give(t: &[u16], p: usize, cap: usize, big: bool) -> usize {
    if big { copy(t, p as *mut u16, cap) } else { copy(&narrow(t), p as *mut u8, cap) }
}

/// I numeri da 0 a `n` nell'ordine che dice `less`, che può essere una funzione del programma: anche se si contraddice,
/// ognuno resta una volta sola.
pub fn order(n: usize, mut after: impl FnMut(usize, usize) -> bool) -> Vec<usize> {
    let mut v: Vec<usize> = (0..n).collect();
    let mut step = 1;
    while step < n {
        let old = v;
        v = Vec::with_capacity(n);
        for part in old.chunks(2 * step) {
            let (mut a, mut b) = part.split_at(step.min(part.len()));
            while let (Some(&x), Some(&y)) = (a.first(), b.first()) {
                if after(x, y) { v.push(y); b = &b[1..]; } else { v.push(x); a = &a[1..]; }
            }
            v.extend(a);
            v.extend(b);
        }
        step *= 2;
    }
    v
}

/// Il nome di una voce è stato cambiato (`w` 1) o lasciato (`w` 0): lo dice la casella al suo controllo.
pub const NAMED: u32 = 0x7FF0;
/// Apre sopra una voce la casella per cambiarle il nome.
pub unsafe fn rename(h: Hwnd, r: Rect, t: &[u16]) -> Hwnd {
    let t: Vec<u16> = t.iter().copied().chain([0]).collect();
    let e = CreateWindowExW(0, wide(b"edit").as_ptr(), t.as_ptr(), 0x5080_0080, r.l, r.t, r.w(), r.h(), h, 1, 0, 0);
    send(e, 0x30, send(h, 0x31, 0, 0) as usize, 0);
    SetWindowSubclass(e, naming as *const () as usize, 0, 0);
    SetFocus(e);
    send(e, 0xB1, 0, -1);
    e
}
unsafe extern "system" fn naming(h: Hwnd, m: u32, w: usize, l: isize, _id: usize, _data: usize) -> isize {
    match m {
        0x87 => return 4,
        0x100 | 0x102 if matches!(w, 13 | 27) => { if m == 0x100 { send(GetParent(h), NAMED, (w == 13) as usize, 0); } return 0 }
        8 => { let (r, p) = (DefSubclassProc(h, m, w, l), GetParent(h)); send(p, NAMED, 1, 0); return r }
        _ => {}
    }
    DefSubclassProc(h, m, w, l)
}
/// Chiude la casella; il testo che c'era.
pub unsafe fn named(e: Hwnd) -> Vec<u16> {
    let mut t = alloc::vec![0u16; send(e, 0xE, 0, 0) as usize + 1];
    send(e, 0xD, t.len(), t.as_mut_ptr() as isize);
    t.pop();
    let (p, back) = (GetParent(e), GetFocus() == e);
    DestroyWindow(e);
    if back { SetFocus(p); }
    t
}

/// `NM_CUSTOMDRAW`: il programma può cambiare i colori di una voce, o disegnarla lui.
pub struct Paint { pub reply: isize, pub fg: u32, pub bg: u32 }
pub unsafe fn custom(h: Hwnd, stage: u32, d: usize, r: Rect, item: usize, state: u32, data: isize, c: (u32, u32), sub: i32) -> Paint {
    let [l, t, r, b] = [r.l, r.t, r.r, r.b].map(|x| D(x as u32));
    let mut p = packet(h, -12, &pack(&[D(stage), Q(d), l, t, r, b, Q(item), D(state), Q(data as usize), D(c.0), D(c.1), D(sub as u32)]));
    p.resize(40, 0);
    let reply = send(GetParent(h), 0x4E, p[1], p.as_mut_ptr() as isize);
    let [fg, bg] = *(p.as_ptr().add(off(10, 12)) as *const [u32; 2]);
    Paint { reply, fg, bg }
}

// ---- Procedure una sull'altra ----

/// Le procedure messe sopra a quella di una finestra: funzione, numero, dato. L'ultima è la prima a rispondere.
pub struct Subs {
    proc: usize,
    wide: bool,
    v: Vec<(usize, usize, usize)>,
}
type SubProc = unsafe extern "system" fn(Hwnd, u32, usize, isize, usize, usize) -> isize;

unsafe extern "system" fn relay(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    st(|s| { let n = s.wnds.get(h).and_then(|w| w.subs.as_ref()).map_or(0, |x| x.v.len()); s.deep.push((h, n)) });
    let r = DefSubclassProc(h, m, w, l);
    st(|s| if let Some(i) = s.deep.iter().rposition(|d| d.0 == h) { s.deep.remove(i); });
    r
}

w! {
    fn InitCommonControls() {}
    fn InitCommonControlsEx(_p: *const u8) -> i32 { 1 }

    fn SetWindowSubclass(h: Hwnd, f: usize, id: usize, data: usize) -> i32 {
        st(|s| {
            let Some(w) = s.wnds.get_mut(h) else { return 0 };
            if w.subs.is_none() {
                w.subs = Some(Subs { proc: w.proc, wide: w.wide, v: Vec::new() });
                (w.proc, w.wide) = (relay as *const () as usize, true);
            }
            let v = &mut w.subs.as_mut().unwrap().v;
            match v.iter_mut().find(|x| (x.0, x.1) == (f, id)) {
                Some(x) => x.2 = data,
                None => v.push((f, id, data)),
            }
            1
        })
    }
    fn GetWindowSubclass(h: Hwnd, f: usize, id: usize, data: *mut usize) -> i32 {
        let x = st(|s| s.wnds.get(h).and_then(|w| w.subs.as_ref()?.v.iter().find(|x| (x.0, x.1) == (f, id)).map(|x| x.2)));
        if !data.is_null() { *data = x.unwrap_or(0); }
        x.is_some() as i32
    }
    fn RemoveWindowSubclass(h: Hwnd, f: usize, id: usize) -> i32 {
        st(|s| s.wnds.get_mut(h).and_then(|w| w.subs.as_mut()).is_some_and(|x| { let n = x.v.len(); x.v.retain(|x| (x.0, x.1) != (f, id)); x.v.len() != n })) as i32
    }
    fn DefSubclassProc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
        // A che punto della fila è questo messaggio.
        let next = st(|s| {
            let x = s.wnds.get(h)?.subs.as_ref()?;
            let d = s.deep.iter_mut().rev().find(|d| d.0 == h)?;
            d.1 = d.1.min(x.v.len());
            let was = d.1;
            d.1 = was.saturating_sub(1);
            Some((was, was.checked_sub(1).map(|i| x.v[i]), x.proc, x.wide))
        });
        let Some((was, x, proc, wide)) = next else { return DefWindowProcW(h, m, w, l) };
        let r = match x {
            Some(x) => core::mem::transmute::<usize, SubProc>(x.0)(h, m, w, l, x.1, x.2),
            None => msg::call(proc, wide, h, m, w, l, true),
        };
        st(|s| if let Some(d) = s.deep.iter_mut().rev().find(|d| d.0 == h) { d.1 = was });
        r
    }

    // ---- Elenchi di immagini ----
    fn ImageList_Create(w: i32, h: i32, _f: u32, _n: i32, _grow: i32) -> usize { st(|s| s.lists.add(Images { w: w.clamp(1, 512), h: h.clamp(1, 512), v: Vec::new(), back: NONE })) }
    fn ImageList_Destroy(l: usize) -> i32 { let v = st(|s| s.lists.remove(l)); let ok = v.is_some(); v.into_iter().flat_map(|l| l.v).for_each(|i| _ = res::DestroyIcon(i)); ok as i32 }
    fn ImageList_GetImageCount(l: usize) -> i32 { st(|s| s.lists.get(l).map_or(0, |l| l.v.len() as i32)) }
    fn ImageList_GetIconSize(l: usize, w: *mut i32, h: *mut i32) -> i32 { let Some(x) = st(|s| s.lists.get(l).map(|l| (l.w, l.h))) else { return 0 }; (*w, *h) = x; 1 }
    fn ImageList_SetBkColor(l: usize, c: u32) -> u32 { st(|s| s.lists.get_mut(l).map_or(NONE, |l| core::mem::replace(&mut l.back, c))) }
    fn ImageList_GetBkColor(l: usize) -> u32 { st(|s| s.lists.get(l).map_or(NONE, |l| l.back)) }
    fn ImageList_SetOverlayImage(_l: usize, _i: i32, _n: i32) -> i32 { 1 }
    fn ImageList_Add(l: usize, b: usize, mask: usize) -> i32 { add(l, b, mask, NONE) }
    fn ImageList_AddMasked(l: usize, b: usize, c: u32) -> i32 { add(l, b, 0, c) }
    fn ImageList_AddIcon(l: usize, i: usize) -> i32 { ImageList_ReplaceIcon(l, -1, i) }
    fn ImageList_ReplaceIcon(l: usize, i: i32, icon: usize) -> i32 {
        let c = res::CopyIcon(icon);
        let (at, old) = st(|s| match s.lists.get_mut(l) {
            Some(l) if i < 0 => { l.v.push(c); (l.v.len() as i32 - 1, 0) }
            Some(l) if (i as usize) < l.v.len() => (i, core::mem::replace(&mut l.v[i as usize], c)),
            _ => (-1, c),
        });
        if old != 0 { res::DestroyIcon(old); }
        at
    }
    fn ImageList_Remove(l: usize, i: i32) -> i32 {
        let v = st(|s| s.lists.get_mut(l).map_or(Vec::new(), |l| if i < 0 { core::mem::take(&mut l.v) } else if (i as usize) < l.v.len() { alloc::vec![l.v.remove(i as usize)] } else { Vec::new() }));
        v.into_iter().map(|i| res::DestroyIcon(i)).count().min(1) as i32
    }
    fn ImageList_GetIcon(l: usize, i: i32, _f: u32) -> usize { let i = st(|s| s.lists.get(l).and_then(|l| l.v.get(i as usize).copied())).unwrap_or(0); if i == 0 { 0 } else { res::CopyIcon(i) } }
    fn ImageList_Draw(l: usize, i: i32, d: usize, x: i32, y: i32, f: u32) -> i32 { ImageList_DrawEx(l, i, d, x, y, 0, 0, 0xFF00_0000, NONE, f) }
    fn ImageList_DrawEx(l: usize, i: i32, d: usize, x: i32, y: i32, w: i32, h: i32, back: u32, _fore: u32, f: u32) -> i32 {
        let Some((icon, size, own)) = st(|s| s.lists.get(l).and_then(|l| l.v.get(i as usize).map(|&i| (i, (l.w, l.h), l.back)))) else { return 0 };
        let (w, h) = (if w > 0 { w } else { size.0 }, if h > 0 { h } else { size.1 });
        let back = if back == 0xFF00_0000 { own } else { back };
        if back != NONE && f & 1 == 0 { let b = dc::CreateSolidBrush(back); dc::FillRect(d, &Rect::size(w, h).at(x, y), b); dc::DeleteObject(b); }
        res::DrawIconEx(d, x, y, icon, w, h, 0, 0, 3)
    }
    fn ImageList_LoadImageW(inst: usize, n: usize, w: i32, _grow: i32, c: u32, kind: u32, f: u32) -> usize {
        let b = res::LoadImageW(inst, n, kind, 0, 0, f);
        let Some((bw, h)) = st(|s| s.bitmap(b).map(|b| (b.w, b.h))) else { return 0 };
        let l = ImageList_Create(if w > 0 { w } else { h.min(bw) }, h, 0, 0, 0);
        // `CLR_DEFAULT`: il colore del primo punto.
        let c = if c == 0xFF00_0000 { st(|s| s.bitmap(b).map_or(NONE, |b| draw::swap(b.surf().raw(0, 0) & 0xFF_FFFF))) } else { c };
        add(l, b, 0, c);
        dc::DeleteObject(b);
        l
    }
    fn ImageList_LoadImageA(inst: usize, n: *const u8, w: i32, grow: i32, c: u32, kind: u32, f: u32) -> usize { let k = res::wname(n); ImageList_LoadImageW(inst, k.0, w, grow, c, kind, f) }
    /// Solo la misura: le immagini non stanno in un disegno solo.
    fn ImageList_GetImageInfo(l: usize, i: i32, o: *mut C4<usize, usize, [i32; 2], Rect>) -> i32 {
        let Some((w, h)) = st(|s| s.lists.get(l).filter(|l| (i as usize) < l.v.len()).map(|l| (l.w, l.h))) else { return 0 };
        *o = C4(0, 0, [0; 2], Rect::size(w, h));
        1
    }
    fn ImageList_Copy(l: usize, to: i32, from: usize, i: i32, swap: u32) -> i32 {
        let Some((a, b)) = st(|s| s.lists.get(l).filter(|_| l == from).and_then(|l| Some((*l.v.get(to as usize)?, *l.v.get(i as usize)?)))) else { return 0 };
        let (a, b) = if swap & 1 != 0 { (b, a) } else { let c = res::CopyIcon(b); res::DestroyIcon(a); (c, b) };
        st(|s| if let Some(l) = s.lists.get_mut(l) { (l.v[to as usize], l.v[i as usize]) = (a, b) });
        1
    }
    fn ImageList_DrawIndirect(p: *const u8) -> i32 {
        let (g, q) = (|o: usize| (p.add(o) as *const i32).read_unaligned(), |o: usize| (p.add(o) as *const usize).read_unaligned());
        let at = off(32, 16);
        ImageList_DrawEx(q(P), g(2 * P), q(3 * P), g(at), g(at + 4), g(at + 8), g(at + 12), g(at + 24) as u32, g(at + 28) as u32, g(at + 32) as u32)
    }
    fn ImageList_Duplicate(l: usize) -> usize {
        let Some((w, h, back, v)) = st(|s| s.lists.get(l).map(|l| (l.w, l.h, l.back, l.v.clone()))) else { return 0 };
        let v = v.into_iter().map(|i| res::CopyIcon(i)).collect();
        st(|s| s.lists.add(Images { w, h, v, back }))
    }
    /// Due immagini una sull'altra, in un elenco nuovo.
    fn ImageList_Merge(a: usize, i: i32, b: usize, j: i32, dx: i32, dy: i32) -> usize {
        let Some((w, h)) = st(|s| Some((s.lists.get(a).map(|l| (l.w, l.h))?, s.lists.get(b).map(|l| (l.w, l.h))?))).map(|(p, q)| (p.0.max(dx + q.0), p.1.max(dy + q.1))) else { return 0 };
        let (l, d, m) = (ImageList_Create(w, h, 0, 0, 0), dc::CreateCompatibleDC(0), dc::CreateCompatibleBitmap(0, w, h));
        let old = dc::SelectObject(d, m);
        ImageList_Draw(a, i, d, 0, 0, 1);
        ImageList_Draw(b, j, d, dx, dy, 1);
        dc::SelectObject(d, old);
        add(l, m, 0, NONE);
        dc::DeleteDC(d);
        dc::DeleteObject(m);
        l
    }
    fn ImageList_Replace(l: usize, i: i32, b: usize, mask: usize) -> i32 {
        let n = add(l, b, mask, NONE);
        if n < 0 { return 0; }
        ImageList_Copy(l, i, l, n, 1);
        ImageList_Remove(l, n)
    }
    fn ImageList_SetImageCount(l: usize, n: u32) -> i32 {
        let Some((w, h, k)) = st(|s| s.lists.get(l).map(|l| (l.w, l.h, l.v.len()))) else { return 0 };
        for i in (n as usize..k).rev() { ImageList_Remove(l, i as i32); }
        for _ in k..n as usize { let i = res::made(w, h, &alloc::vec![0; (w * h) as usize]); st(|s| if let Some(l) = s.lists.get_mut(l) { l.v.push(i) }); }
        1
    }
    fn ImageList_SetIconSize(l: usize, w: i32, h: i32) -> i32 { ImageList_Remove(l, -1); st(|s| s.lists.get_mut(l).map(|l| (l.w, l.h) = (w.clamp(1, 512), h.clamp(1, 512))).is_some()) as i32 }
    fn ImageList_DragShowNolock(_on: i32) -> i32 { 0 }
    fn ImageList_GetDragImage(_p: usize, _q: usize) -> usize { 0 }
    fn ImageList_SetDragCursorImage(_l: usize, _i: i32, _x: i32, _y: i32) -> i32 { 0 }
    fn ImageList_Read(_s: usize) -> usize { 0 }
    fn ImageList_Write(_l: usize, _s: usize) -> i32 { 0 }

    // ---- Le barre di scorrimento piatte sono quelle di sempre ----
    fn InitializeFlatSB(_h: Hwnd) -> i32 { 1 }
    fn UninitializeFlatSB(_h: Hwnd) -> i32 { 0 }
    fn FlatSB_EnableScrollBar(h: Hwnd, i: i32, how: u32) -> i32 { scroll::EnableScrollBar(h, i as u32, how) }
    fn FlatSB_ShowScrollBar(h: Hwnd, i: i32, on: i32) -> i32 { scroll::ShowScrollBar(h, i, on) }
    fn FlatSB_GetScrollInfo(h: Hwnd, i: i32, p: *mut scroll::Info) -> i32 { scroll::GetScrollInfo(h, i, p) }
    fn FlatSB_SetScrollInfo(h: Hwnd, i: i32, p: *const scroll::Info, redraw: i32) -> i32 { scroll::SetScrollInfo(h, i, p, redraw) }
    fn FlatSB_GetScrollPos(h: Hwnd, i: i32) -> i32 { scroll::GetScrollPos(h, i) }
    fn FlatSB_SetScrollPos(h: Hwnd, i: i32, pos: i32, redraw: i32) -> i32 { scroll::SetScrollPos(h, i, pos, redraw) }
    fn FlatSB_GetScrollRange(h: Hwnd, i: i32, min: *mut i32, max: *mut i32) -> i32 { scroll::GetScrollRange(h, i, min, max) }
    fn FlatSB_SetScrollRange(h: Hwnd, i: i32, min: i32, max: i32, redraw: i32) -> i32 { scroll::SetScrollRange(h, i, min, max, redraw) }
    fn FlatSB_GetScrollProp(_h: Hwnd, _p: i32, _o: usize) -> i32 { 0 }
    fn FlatSB_SetScrollProp(_h: Hwnd, _p: u32, _v: isize, _redraw: i32) -> i32 { 1 }

    fn DrawShadowText(d: usize, t: *const u16, n: u32, r: *mut Rect, f: u32, ink: u32, shade: u32, dx: i32, dy: i32) -> i32 {
        let old = (dc::SetTextColor(d, shade), dc::SetBkMode(d, 1));
        text::DrawTextW(d, t, n as i32, &mut (*r).at(dx, dy), f);
        dc::SetTextColor(d, ink);
        let h = text::DrawTextW(d, t, n as i32, r, f);
        dc::SetTextColor(d, old.0);
        dc::SetBkMode(d, old.1);
        h
    }
    /// La zona interna senza i controlli elencati (a coppie, il secondo è il numero; finisce con uno zero).
    fn GetEffectiveClientRect(h: Hwnd, r: *mut Rect, p: *const i32) {
        GetClientRect(h, r);
        let mut p = p.add(2);
        while *p != 0 {
            let c = GetDlgItem(h, *p.add(1));
            if c != 0 && ctl::style(c) & WS_VISIBLE != 0 {
                let mut q = Rect::default();
                GetWindowRect(c, &mut q);
                MapWindowPoints(0, h, &mut q as *mut Rect as *mut _, 2);
                if q.t <= (*r).t { (*r).t = (*r).t.max(q.b); } else { (*r).b = (*r).b.min(q.t); }
            }
            p = p.add(2);
        }
    }
    fn MenuHelp(_m: u32, _w: usize, _l: isize, _menu: usize, _inst: usize, _bar: Hwnd, _ids: usize) {}
    fn ShowHideMenuCtl(_h: Hwnd, _id: usize, _v: usize) -> i32 { 0 }
    fn InitMUILanguage(_l: u16) {}
    fn GetMUILanguage() -> u16 { 0 }
    fn ImageList_BeginDrag(_l: usize, _i: i32, _x: i32, _y: i32) -> i32 { 0 }
    fn ImageList_EndDrag() {}
    fn ImageList_DragEnter(_h: Hwnd, _x: i32, _y: i32) -> i32 { 0 }
    fn ImageList_DragLeave(_h: Hwnd) -> i32 { 0 }
    fn ImageList_DragMove(_x: i32, _y: i32) -> i32 { 0 }
}

/// `CLR_NONE`
const NONE: u32 = 0xFFFF_FFFF;

/// Immagini tutte grandi uguali: ognuna è un'icona nostra.
pub struct Images {
    pub w: i32,
    pub h: i32,
    v: Vec<usize>,
    back: u32,
}

/// Taglia `b` in immagini: buchi dalla maschera, dal colore `key`, o dalla trasparenza dei suoi punti.
unsafe fn add(l: usize, b: usize, mask: usize, key: u32) -> i32 {
    let Some((w, h, first)) = st(|s| s.lists.get(l).map(|l| (l.w, l.h, l.v.len() as i32))) else { return -1 };
    let Some(all) = st(|s| s.bitmap(b).map(|f| f.w)) else { return -1 };
    for i in 0..(all / w).max(1) {
        let px = st(|s| {
            let f = s.bitmap(b)?.surf();
            let m = s.bitmap(mask).map(|m| m.surf());
            let at = |f: &draw::Surf, x, y| if x < f.w && y < f.h { f.raw(x, y) } else { 0 };
            let v: Vec<u32> = (0..w * h).map(|k| at(&f, i * w + k % w, k / w)).collect();
            let alpha = f.bpp == 32 && v.iter().any(|c| c >> 24 != 0);
            Some(v.into_iter().enumerate().map(|(k, c)| {
                let k = k as i32;
                let hole = m.as_ref().is_some_and(|m| at(m, i * w + k % w, k / w) & 1 != 0) || key != NONE && c & 0xFF_FFFF == draw::swap(key) & 0xFF_FFFF;
                if hole { 0 } else if alpha { c } else { c | 0xFF00_0000 }
            }).collect::<Vec<_>>())
        });
        let icon = px.map_or(0, |p| res::made(w, h, &p));
        st(|s| if let Some(l) = s.lists.get_mut(l) { l.v.push(icon) });
    }
    first
}
