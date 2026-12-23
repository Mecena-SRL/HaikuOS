//! I controlli di Windows. Qui quello che hanno in comune, i pulsanti (`BUTTON`) e i testi fissi (`STATIC`).
use crate::look::*;
use crate::msg::send;
use crate::wnd::*;
use crate::*;
use alloc::boxed::Box;
use core::any::Any;

const WS_GROUP: u32 = 0x2_0000;
const WS_TABSTOP: u32 = 0x1_0000;

/// Registra le classi, alla prima finestra.
pub fn init() {
    static DONE: AtomicU32 = AtomicU32::new(0);
    if DONE.swap(1, Ordering::Relaxed) != 0 {
        return;
    }
    // 0xB: si ridisegnano quando cambiano misura e sentono il doppio clic.
    let all: [(&str, Proc, u32, usize); 26] = [
        ("button", button, 0xB, 0), ("static", fixed, 0xB, 0), ("scrollbar", scroll::proc, 0xB, 0), ("edit", edit::proc, 0xB, 0),
        ("listbox", list::proc, 0xB, 0), ("combolbox", list::proc, 0xB, 0), ("combobox", combo::proc, 0xB, 0), ("#32770", dlg::DefDlgProcW, 8, 64), ("#32769", wnd::DefWindowProcW, 0, 0),
        ("msctls_statusbar32", bars::status, 0xB, 0), ("msctls_progress32", bars::progress, 0xB, 0), ("msctls_updown32", bars::updown, 0xB, 0), ("msctls_trackbar32", bars::track, 0xB, 0),
        ("systabcontrol32", tabs::proc, 0xB, 0), ("toolbarwindow32", tools::proc, 0xB, 0), ("tooltips_class32", tips::proc, 0xB, 0),
        ("sysheader32", header::proc, 0xB, 0), ("syslistview32", view::proc, 0xB, 0), ("systreeview32", tree::proc, 0xB, 0), ("rebarwindow32", band::rebar, 0xB, 0), ("comboboxex32", band::comboex, 0xB, 0),
        ("richedit", rich::proc, 0xB, 0), ("richedit20a", rich::proc, 0xB, 0), ("richedit20w", rich::proc, 0xB, 0), ("richedit50w", rich::proc, 0xB, 0),
        ("mdiclient", mdi::proc, 8, 16),
    ];
    for (name, proc, style, extra) in all {
        // SAFETY: solo numeri: la freccia, o la barretta del testo.
        let cursor = unsafe { res::LoadCursorW(0, if name == "edit" || name.starts_with("rich") { 32513 } else { 32512 }) };
        let c = Class { name: name.encode_utf16().collect(), proc: proc as usize, wide: true, style, extra, cursor, brush: if extra > 0 { 16 } else { 0 }, ..Class::default() };
        st(|s| s.classes.push(c));
    }
}

/// Lo stato di un controllo, che sta nella sua finestra (`Wnd::data`). Dentro `f` non si chiama il programma.
pub fn with<C: Any, T>(h: Hwnd, f: impl FnOnce(&mut State, &mut C) -> T) -> Option<T> {
    st(|s| {
        let mut b = s.wnds.get_mut(h)?.data.take()?;
        let r = b.downcast_mut::<C>().map(|c| f(s, c));
        if let Some(w) = s.wnds.get_mut(h) {
            w.data = Some(b);
        }
        r
    })
}
pub fn born<C: Any>(h: Hwnd, c: C) {
    st(|s| if let Some(w) = s.wnds.get_mut(h) { w.data = Some(Box::new(c)) });
}
pub fn style(h: Hwnd) -> u32 {
    st(|s| s.wnds.get(h).map_or(0, |w| w.style))
}
/// Lo stile di un elenco, anche per i menu a tendina, che chiamano le stesse cose con altri numeri.
pub fn item_style(h: Hwnd) -> u32 {
    let s = style(h);
    if is(h, "combobox") { s & 0x30 | (s & 0x200) >> 3 } else if is(h, "listbox") || is(h, "combolbox") { s } else { 0 }
}
pub fn repaint(h: Hwnd) {
    st(|s| paint::invalidate(s, h, None, true, None));
}
/// Il punto di un messaggio del mouse.
pub fn point(l: isize) -> (i32, i32) {
    (l as i16 as i32, (l >> 16) as i16 as i32)
}
pub unsafe fn area(h: Hwnd) -> Rect {
    let mut r = Rect::default();
    GetClientRect(h, &mut r);
    r
}

/// Il posto di una barra con gli stili `CCS_…`: alta `tall` più il suo bordo, larga quanto chi la contiene, in cima o in fondo.
pub unsafe fn stretch(h: Hwnd, tall: i32) {
    let (f, p) = (style(h), area(GetParent(h)));
    let (own, t) = st(|s| s.wnds.get(h).map_or((0, tall), |w| (w.r.w(), tall + 2 * w.client().l)));
    let stay = f & 8 != 0;
    SetWindowPos(h, 0, 0, if f & 3 == 3 { p.b - t } else { 0 }, if stay { own } else { p.r }, t, if stay || f & 3 == 2 { 0x16 } else { 0x14 });
}

/// Avvisa chi contiene il controllo (`WM_COMMAND`).
pub unsafe fn tell(h: Hwnd, code: u32) -> isize {
    let (p, id) = st(|s| s.wnds.get(h).map_or((0, 0), |w| (w.parent, w.id)));
    if p == 0 { 0 } else { send(p, 0x111, id & 0xFFFF | (code as usize) << 16, h as isize) }
}

/// `WM_PAINT`, o `WM_PRINTCLIENT` col contesto in `w`: `f` disegna col carattere del controllo.
pub unsafe fn painting(h: Hwnd, w: usize, f: impl FnOnce(usize, Rect)) {
    let mut p = core::mem::zeroed();
    let d = if w != 0 { w } else { paint::BeginPaint(h, &mut p) };
    let font = st(|s| s.wnds.get(h).map_or(0, |w| w.font));
    let old = if font != 0 { dc::SelectObject(d, font) } else { 0 };
    f(d, area(h));
    if old != 0 {
        dc::SelectObject(d, old);
    }
    if w == 0 {
        paint::EndPaint(h, &p);
    }
}
/// Il fondo che vuole chi contiene il controllo (`WM_CTLCOLOR…`: 0x133 testo, 0x134 elenco, 0x135 pulsante, 0x138 fisso).
pub unsafe fn brush(h: Hwnd, kind: u32, d: usize) -> usize {
    let p = GetParent(h);
    match send(p, kind, d, h as isize) as usize {
        0 => DefWindowProcW(p, kind, d, h as isize) as usize,
        b => b,
    }
}
/// Colore del testo nel contesto.
pub fn color(d: usize, c: u32) {
    st(|s| if let Some(d) = s.dcs.get_mut(d) { d.a.fg = c });
}
/// Un disegno di `look.rs` nel rettangolo `r` del contesto.
pub fn look<T>(d: usize, r: Rect, f: impl FnOnce(&dc::Job, Rect) -> T) -> Option<T> {
    let mut out = None;
    st(|s| s.draw(d, |j, _| { out = Some(f(j, r.at(j.org.0, j.org.1))); r }));
    out
}
/// Scrive `t` in `r` come `DrawText`.
pub unsafe fn write(d: usize, t: &[u16], r: Rect, how: u32) -> i32 {
    // La lettera da premere non si sottolinea: su Windows compare solo con Alt.
    dc::SetBkMode(d, 1);
    text::draw(d, t, &mut { r }, how | 0x10_0000, 8)
}
/// Prende misure col carattere del controllo.
pub unsafe fn sizing<T>(h: Hwnd, f: impl FnOnce(usize) -> T) -> T {
    let d = paint::GetDC(h);
    let font = st(|s| s.wnds.get(h).map_or(0, |w| w.font));
    let old = if font != 0 { dc::SelectObject(d, font) } else { 0 };
    let r = f(d);
    if old != 0 { dc::SelectObject(d, old); }
    paint::ReleaseDC(h, d);
    r
}
pub unsafe fn measure(d: usize, t: &[u16], w: i32, how: u32) -> Rect {
    let mut r = Rect::size(w, 0);
    text::draw(d, t, &mut r, how | 0x400, 8);
    r
}

/// Quello che fanno tutti i controlli.
pub unsafe fn base(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    match m {
        0x14 => return 1,
        0x30 => st(|s| if let Some(x) = s.wnds.get_mut(h) { x.font = w }),
        0x31 => return st(|s| s.wnds.get(h).map_or(0, |x| x.font as isize)),
        0xA => {}
        0xC => { DefWindowProcW(h, m, w, l); }
        _ => return DefWindowProcW(h, m, w, l),
    }
    repaint(h);
    (m == 0xC) as isize
}

/// `DRAWITEMSTRUCT`: chi contiene il controllo se lo disegna.
#[repr(C)]
pub struct DrawItem {
    pub kind: u32,
    pub id: u32,
    pub item: u32,
    pub action: u32,
    pub state: u32,
    pub hwnd: Hwnd,
    pub dc: usize,
    pub r: Rect,
    pub data: usize,
}

/// Disegna un'immagine o un'icona (`IMAGE_BITMAP` 0, `IMAGE_ICON` 1) con l'angolo in (x, y).
unsafe fn picture(d: usize, i: (u32, usize), x: i32, y: i32) {
    if i.0 == 1 {
        res::DrawIconEx(d, x, y, i.1, 0, 0, 0, 0, 3);
    } else {
        let (w, t) = extent(i);
        let m = dc::CreateCompatibleDC(d);
        dc::SelectObject(m, i.1);
        dc::BitBlt(d, x, y, w, t, m, 0, 0, 0xCC_0020);
        dc::DeleteDC(m);
    }
}
unsafe fn extent(i: (u32, usize)) -> (i32, i32) {
    let bmp = |b: usize| st(|s| s.bitmap(b).map(|b| (b.surf().w, b.surf().h)));
    if i.0 == 0 {
        return bmp(i.1).unwrap_or((0, 0));
    }
    let mut v = C5(0, 0, 0, 0, 0);
    if res::GetIconInfo(i.1, &mut v) == 0 {
        return (32, 32);
    }
    let r = bmp(if v.4 != 0 { v.4 } else { v.3 }).unwrap_or((32, 32));
    [v.3, v.4].into_iter().filter(|&b| b != 0).for_each(|b| { dc::DeleteObject(b); });
    r
}

// ---- Pulsanti ----

#[derive(Default)]
struct Btn {
    on: u8,
    down: bool,
    /// Il tasto del mouse, o lo spazio, è ancora giù.
    held: bool,
    image: (u32, usize),
}

/// I controlli dello stesso gruppo, da `WS_GROUP` al prossimo.
pub fn group(h: Hwnd) -> Vec<Hwnd> {
    st(|s| {
        let Some(k) = s.wnds.get(h).and_then(|w| s.wnds.get(w.parent)).map(|p| &p.kids) else { return Vec::new() };
        let first = |k: &Hwnd| s.wnds.get(*k).is_some_and(|w| w.style & WS_GROUP != 0);
        let i = k.iter().position(|&x| x == h).unwrap_or(0);
        let a = (0..=i).rev().find(|&i| first(&k[i])).unwrap_or(0);
        let b = (i + 1..k.len()).find(|&i| first(&k[i])).unwrap_or(k.len());
        k[a..b].to_vec()
    })
}
fn name(s: &State, h: Hwnd) -> &[u16] {
    s.wnds.get(h).map_or(&[], |w| &s.classes[w.class].name)
}
pub fn is(h: Hwnd, class: &str) -> bool {
    st(|s| name(s, h).iter().copied().eq(class.encode_utf16()))
}

/// Un riquadro o una pagina di schede: non copre i controlli che ci stanno sopra, che sono suoi fratelli.
pub unsafe fn around(h: Hwnd, d: usize) {
    for r in st(|s| s.wnds.get(h).and_then(|w| s.wnds.get(w.parent).map(|p| p.kids.iter().filter(|&&k| k != h).filter_map(|&k| s.wnds.get(k)).filter(|k| k.style & WS_VISIBLE != 0).map(|k| k.r.at(-w.r.l, -w.r.t)).collect::<Vec<_>>())).unwrap_or_default()) {
        dc::ExcludeClipRect(d, r.l, r.t, r.r, r.b);
    }
}

unsafe fn click(h: Hwnd) {
    let on = send(h, 0xF0, 0, 0) as usize;
    match style(h) & 15 {
        3 => { send(h, 0xF1, (on == 0) as usize, 0); }
        6 => { send(h, 0xF1, (on + 1) % 3, 0); }
        9 => {
            for k in group(h) {
                if k != h && is(k, "button") && style(k) & 15 == 9 {
                    send(k, 0xF1, 0, 0);
                }
            }
            send(h, 0xF1, 1, 0);
        }
        _ => {}
    }
    tell(h, 0);
}

unsafe fn button_paint(h: Hwnd, d: usize, c: Rect) {
    let Some((st_, t, id, focus)) = st(|s| s.wnds.get(h).map(|w| (w.style, w.text.clone(), w.id, s.focus == h))) else { return };
    let Some((on, down, image)) = with(h, |_, b: &mut Btn| (b.on, b.down, b.image)) else { return };
    let (kind, off) = (st_ & 15, st_ & WS_DISABLED != 0);
    if kind == 11 {
        brush(h, 0x135, d);
        let state = down as u32 | (off as u32) << 2 | (focus as u32) << 4;
        send(GetParent(h), 0x2B, id, &DrawItem { kind: 4, id: id as u32, item: 0, action: 1, state, hwnd: h, dc: d, r: c, data: 0 } as *const DrawItem as isize);
        return;
    }
    let mark = matches!(kind, 2..=6 | 9) && st_ & 0x1000 == 0;
    let b = brush(h, if mark || kind == 7 { 0x138 } else { 0x135 }, d);
    let how = How { off, down: down || on != 0 && !mark, hot: false, focus, on, main: !mark && kind != 7 && dlg::is_main(h) };
    if kind == 7 {
        around(h, d);
        let n = measure(d, &t, 0, 0x20);
        let r = Rect { t: measure(d, &[65], 0, 0x20).h() / 2, ..c };
        let ink = st(|s| s.ink(b));
        dc::FillRect(d, &c, b);
        look(d, r, |j, o| ring(&j.pen(), o, 6.0, &ink, LINE));
        if !t.is_empty() {
            let r = Rect::new(8, 0, (12 + n.w()).min(c.r), n.h());
            dc::FillRect(d, &r, b);
            if off { color(d, GREY); }
            write(d, &t, Rect { l: 10, ..r }, 0x20);
        }
        return;
    }
    dc::FillRect(d, &c, b);
    let mut r = c;
    if mark {
        let q = 16;
        let q = if st_ & 0x20 != 0 { r.r -= q + 6; Rect { l: c.r - q, ..c } } else { r.l += q + 6; Rect { r: c.l + q, ..c } };
        // In una riga più alta il segno segue il testo.
        let q = match st_ & 0xC00 { 0x400 => Rect { b: q.t + 18, ..q }, 0x800 => Rect { t: q.b - 18, ..q }, _ => q };
        look(d, q, |j, o| check(j, o, matches!(kind, 4 | 9), how));
        if off { color(d, GREY); }
    } else {
        let ink = look(d, c, |j, o| look::button(j, o, how)).unwrap_or(INK);
        color(d, ink);
        r = c.grow(-4, -2);
    }
    // Il contenuto: immagine, testo o tutti e due.
    let side = match st_ >> 8 & 3 { 1 => 0, 2 => 2, 3 => 1, _ => !mark as u32 };
    if image.1 != 0 {
        let (w, n) = extent(image);
        let alone = st_ & 0xC0 != 0 || t.is_empty();
        let x = if alone { [r.l, r.l + (r.w() - w) / 2, r.r - w][side as usize] } else { r.l + 4 };
        picture(d, image, x, r.t + (r.h() - n) / 2);
        if alone {
            return;
        }
        r.l = x + w + 4;
    }
    if st_ & 0x2000 != 0 {
        let n = measure(d, &t, r.w(), 0x10).h();
        let y = match st_ & 0xC00 { 0x400 => r.t, 0x800 => r.b - n, _ => r.t + (r.h() - n) / 2 };
        write(d, &t, Rect { t: y, ..r }, 0x10 | side);
    } else {
        write(d, &t, r, 0x20 | side | match st_ & 0xC00 { 0x400 => 0, 0x800 => 8, _ => 4 } | if kind == 15 || mark { 0 } else { 0x4_0000 });
    }
    if mark && focus {
        let n = measure(d, &t, r.w(), 0x20 | side).w().min(r.w());
        if n > 0 { look(d, Rect::new(r.l, c.b - 1, r.l + n, c.b), |j, o| j.pen().fill(o, &draw::Ink::Solid(BLUE))); }
    }
}

unsafe extern "system" fn button(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let kind = style(h) & 15;
    // Cambia com'è premuto; vero se è cambiato.
    let press = |down: bool| { let c = with(h, |_, b: &mut Btn| core::mem::replace(&mut b.down, down) != down) == Some(true); if c { repaint(h) } c };
    let inside = || area(h).has(point(l).0, point(l).1);
    match m {
        0x81 => born(h, Btn::default()),
        0xF | 0x318 => { painting(h, w, |d, c| button_paint(h, d, c)); return 0 }
        // Un riquadro lascia passare il mouse a quello che ha dentro.
        0x84 if kind == 7 => return -1,
        0x87 => return match kind { 0 | 11 | 12 | 14 => 0x2020, 1 | 13 | 15 => 0x2010, 4 | 9 => 0x2040, 7 => 0x100, _ => 0x2000 },
        0x201 | 0x203 if kind != 7 => {
            if m == 0x203 && (style(h) & 0x4000 != 0 || matches!(kind, 4 | 9 | 11)) {
                tell(h, 5);
            }
            SetFocus(h);
            SetCapture(h);
            with(h, |_, b: &mut Btn| b.held = true);
            press(true);
            return 0;
        }
        0x200 => { if with(h, |_, b: &mut Btn| b.held) == Some(true) && GetCapture() == h { press(inside()); } return 0 }
        0x202 | 0x101 if m == 0x202 || w == 0x20 => {
            if with(h, |_, b: &mut Btn| core::mem::take(&mut b.held)) == Some(true) {
                let hit = press(false);
                if GetCapture() == h { ReleaseCapture(); }
                if hit { click(h); }
            }
            return 0;
        }
        0x215 => { with(h, |_, b: &mut Btn| b.held = false); press(false); return 0 }
        0x100 if w == 0x20 => { with(h, |_, b: &mut Btn| b.held = true); press(true); return 0 }
        7 | 8 => {
            repaint(h);
            // Il pulsante che risponde a Invio cambia con la tastiera.
            let near = st(|s| s.wnds.get(h).and_then(|w| s.wnds.get(w.parent)).map_or(Vec::new(), |p| p.kids.clone()));
            near.into_iter().filter(|&k| style(k) & 13 == 1 && is(k, "button")).for_each(repaint);
            if m == 8 { with(h, |_, b: &mut Btn| b.held = false); press(false); }
            if style(h) & 0x4000 != 0 { tell(h, m - 1); }
            return 0;
        }
        0xF0 => return with(h, |_, b: &mut Btn| b.on as isize).unwrap_or(0),
        0xF1 => {
            if matches!(kind, 4 | 9) {
                st(|s| if let Some(x) = s.wnds.get_mut(h) { x.style = if w != 0 { x.style | WS_TABSTOP } else { x.style & !WS_TABSTOP } });
            }
            let on = if matches!(kind, 2..=6 | 9) { w.min(if matches!(kind, 5 | 6) { 2 } else { 1 }) as u8 } else { return 0 };
            if with(h, |_, b: &mut Btn| core::mem::replace(&mut b.on, on)) != Some(on) { repaint(h); }
            return 0;
        }
        0xF2 => { let f = GetFocus() == h; return with(h, |_, b: &mut Btn| b.on as isize | (b.down as isize) << 2 | (f as isize) << 3).unwrap_or(0) }
        0xF3 => { press(w != 0); return 0 }
        0xF4 => { st(|s| if let Some(x) = s.wnds.get_mut(h) { x.style = x.style & !0xFFFF | w as u32 & 0xFFFF }); repaint(h); return 0 }
        0xF5 => { send(h, 0x201, 1, 0); send(h, 0x202, 0, 0); return 0 }
        0xF6 => return with(h, |_, b: &mut Btn| if b.image.0 == w as u32 { b.image.1 as isize } else { 0 }).unwrap_or(0),
        0xF7 => { let old = with(h, |_, b: &mut Btn| core::mem::replace(&mut b.image, (w as u32, l as usize)).1); repaint(h); return old.unwrap_or(0) as isize }
        _ => {}
    }
    base(h, m, w, l)
}

// ---- Testi fissi ----

#[derive(Default)]
struct Fixed(usize);

unsafe extern "system" fn fixed(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    let st_ = style(h);
    let kind = st_ & 31;
    match m {
        0x81 => {
            let c = &*(l as *const Create);
            born(h, Fixed(0));
            let r = base(h, m, w, l);
            // Il nome può essere quello di una risorsa: l'icona o l'immagine da mostrare.
            let i = match c.style & 31 { _ if c.name == 0 => 0, 3 => res::LoadIconW(c.inst, c.name), 14 => res::LoadBitmapW(c.inst, c.name), _ => 0 };
            if i != 0 { send(h, 0x172, (c.style & 31 == 3) as usize, i as isize); }
            return r;
        }
        0x84 if st_ & 0x100 == 0 => return -1,
        0x87 => return 0x100,
        0x201 | 0x203 => { if st_ & 0x100 != 0 { tell(h, (m - 0x201) / 2); } return 0 }
        0x170 | 0x172 => {
            let (what, i) = if m == 0x170 { (1, w) } else { (w as u32, l as usize) };
            let old = with(h, |_, f: &mut Fixed| core::mem::replace(&mut f.0, i)).unwrap_or(0);
            // Prende la misura dell'immagine, se non deve stare al centro della sua.
            if i != 0 && st_ & 0xA40 == 0 {
                let (w, t) = extent((what, i));
                SetWindowPos(h, 0, 0, 0, w, t, 0x16);
            }
            repaint(h);
            return old as isize;
        }
        0x171 | 0x173 => return with(h, |_, f: &mut Fixed| f.0 as isize).unwrap_or(0),
        0xF | 0x318 => painting(h, w, |d, c| {
            let b = brush(h, 0x138, d);
            if kind == 13 {
                let id = st(|s| s.wnds.get(h).map_or(0, |w| w.id));
                send(GetParent(h), 0x2B, id, &DrawItem { kind: 5, id: id as u32, item: 0, action: 1, state: (st_ & WS_DISABLED != 0) as u32 * 4, hwnd: h, dc: d, r: c, data: 0 } as *const DrawItem as isize);
                return;
            }
            dc::FillRect(d, &c, b);
            let line = |r: Rect| { look(d, r, |j, o| j.pen().fill(o, &draw::Ink::Solid(LINE))); };
            match kind {
                3 | 14 | 15 => {
                    let i = ((kind == 3) as u32, with(h, |_, f: &mut Fixed| f.0).unwrap_or(0));
                    if i.1 != 0 {
                        let (w, t) = extent(i);
                        let (x, y) = if st_ & 0x200 != 0 { ((c.w() - w) / 2, (c.h() - t) / 2) } else { (0, 0) };
                        picture(d, i, x, y);
                    }
                }
                4..=6 => { dc::FillRect(d, &c, dc::GetSysColorBrush([21, 16, 20][kind as usize - 4])); }
                7..=9 => { dc::FrameRect(d, &c, dc::GetSysColorBrush([21, 16, 20][kind as usize - 7])); }
                16 => line(Rect { b: 1, ..c }),
                17 => line(Rect { r: 1, ..c }),
                18 => { let ink = st(|s| s.ink(b)); look(d, c, |j, o| ring(&j.pen(), o, 6.0, &ink, LINE)); }
                _ => {
                    if st_ & WS_DISABLED != 0 { color(d, GREY); }
                    let t = st(|s| s.wnds.get(h).map_or(Vec::new(), |w| w.text.clone()));
                    let side = match kind { 1 | 2 => kind, _ => 0 };
                    let how = side | 0x40 | if st_ & 0x80 != 0 { 0x800 } else { 0 } | if st_ & 0x200 != 0 && !t.contains(&10) { 0x24 } else { 0 }
                        | match kind { 0..=2 if st_ & 0xC000 == 0 => 0x10, 11 => 0x20, _ => 0 } | if st_ & 0xC000 != 0 { 0x4_0020 } else { 0 };
                    write(d, &t, c, how);
                }
            }
        }),
        _ => return base(h, m, w, l),
    }
    0
}
