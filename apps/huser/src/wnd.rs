//! Finestre: classi, creazione, posto, stile, fuoco, e la procedura che risponde quando il programma non lo fa.
use crate::msg::{call, mine, post, send, Msg};
use crate::paint::{self, invalidate, on_screen, visible, Surface};
use crate::*;

pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_DISABLED: u32 = 0x0800_0000;
pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_VSCROLL: u32 = 0x0020_0000;
pub const WS_HSCROLL: u32 = 0x0010_0000;
/// Finestre che nascono con questo genitore ricevono solo messaggi.
const ONLY_MESSAGES: Hwnd = -3isize as usize;
/// Larghezza di una barra di scorrimento.
pub const BAR: i32 = 14;

#[derive(Default)]
pub struct Class {
    pub name: Vec<u16>,
    pub proc: usize,
    pub wide: bool,
    pub style: u32,
    pub extra: usize,
    pub inst: usize,
    pub icon: usize,
    pub small: usize,
    pub cursor: usize,
    pub brush: usize,
    pub menu: usize,
    pub data: Vec<u8>,
}

#[derive(Default)]
pub struct Wnd {
    pub class: usize,
    pub proc: usize,
    pub wide: bool,
    /// Chi la contiene; 0 per le principali, che possono avere un padrone (`owner`).
    pub parent: Hwnd,
    pub owner: Hwnd,
    /// Le finestre dentro, la più alta per prima.
    pub kids: Vec<Hwnd>,
    /// Posto nella zona interna di chi la contiene, o sullo schermo.
    pub r: Rect,
    pub style: u32,
    pub ex: u32,
    pub id: usize,
    pub inst: usize,
    pub user: isize,
    pub extra: Vec<u8>,
    pub text: Vec<u16>,
    pub tid: u32,
    /// Da ridisegnare: la zona interna, il suo fondo, la cornice.
    pub upd: Region,
    pub erase: bool,
    pub frame: bool,
    pub own_dc: usize,
    /// Solo le principali: i punti, il pezzo da mostrare, e se la scrivania la conosce.
    pub surf: Option<Surface>,
    pub dirty: Rect,
    pub open: bool,
    /// Il titolo che il programma si disegna da sé, se lo fa (`msg::heads`); se di quello che deve ancora mostrare gli è già
    /// stato chiesto, e se ha mostrato qualcosa senza che gli si chiedesse.
    pub row: Vec<u16>,
    pub asked: bool,
    pub look: bool,
    /// La scrivania sa che vuole tutto lo schermo.
    pub full: bool,
    /// Il carattere che un controllo ha ricevuto (`WM_SETFONT`), le sue barre, e quello che ricorda (`ctl.rs`).
    pub font: usize,
    pub bars: [scroll::Bar; 3],
    pub data: Option<alloc::boxed::Box<dyn core::any::Any>>,
    /// Il menu di sistema, se il programma l'ha chiesto, e le voci che la scrivania conosce (`menu.rs`).
    pub system: usize,
    pub spots: Vec<menu::Spot>,
    /// La zona interna detta con l'ultimo `WM_SIZE`.
    told: (i32, i32),
    /// `WM_SIZE` e `WM_MOVE` partono la prima volta che si mostra.
    fresh: bool,
    pub props: Vec<(Vec<u16>, usize)>,
    icons: [usize; 2],
    /// Le procedure che il programma le ha messo sopra (`SetWindowSubclass`).
    pub subs: Option<common::Subs>,
}

impl Wnd {
    /// Zona interna, dentro la finestra: tolti il bordo e le barre di scorrimento. Titolo e menu li mette la scrivania.
    pub fn client(&self) -> Rect {
        let b = match () {
            _ if self.ex & mdi::CHILD != 0 || self.parent == 0 && self.style & 0xC0_0000 == 0xC0_0000 => 0,
            _ if self.ex & 0x200 != 0 => 2,
            _ if self.style & WS_BORDER != 0 || self.ex & 0x2_0000 != 0 => 1,
            _ => 0,
        };
        let r = Rect::size(self.r.w(), self.r.h()).grow(-b, -b);
        let (v, h) = (self.style & WS_VSCROLL != 0, self.style & WS_HSCROLL != 0);
        Rect::new(r.l, r.t, (r.r - if v { BAR } else { 0 }).max(r.l), (r.b - if h { BAR } else { 0 }).max(r.t))
    }
}

/// `CREATESTRUCT`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Create {
    pub param: usize,
    pub inst: usize,
    pub menu: usize,
    pub parent: Hwnd,
    pub h: i32,
    pub w: i32,
    pub y: i32,
    pub x: i32,
    pub style: u32,
    pub name: usize,
    pub class: usize,
    pub ex: u32,
}

/// `WINDOWPOS`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pos {
    pub hwnd: Hwnd,
    pub after: Hwnd,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub flags: u32,
}

/// Il numero di un nome registrato: sempre lo stesso.
pub fn atom(n: &[u16]) -> usize {
    let n = lower(n);
    st(|s| s.atoms.iter().position(|a| *a == n).unwrap_or_else(|| { s.atoms.push(n); s.atoms.len() - 1 }))
}

/// Il nome dietro un puntatore, che può essere anche un numero.
unsafe fn name_of(p: usize) -> Vec<u16> {
    if is_num(p) {
        st(|s| s.atoms.get(p.wrapping_sub(0xC000)).cloned()).unwrap_or_default()
    } else {
        lower(units(p as *const u16))
    }
}

fn class(s: &State, n: &[u16], inst: usize) -> Option<usize> {
    let all = || s.classes.iter().enumerate().filter(|c| c.1.name == n && !n.is_empty());
    all().find(|c| c.1.inst == inst).or_else(|| all().next()).map(|c| c.0)
}

/// `WNDCLASSEXW`, senza la misura davanti.
#[repr(C)]
pub struct ClassArgs {
    style: u32,
    proc: usize,
    cls: i32,
    extra: i32,
    inst: usize,
    icon: usize,
    cursor: usize,
    brush: usize,
    menu: usize,
    name: usize,
}

unsafe fn register(c: &ClassArgs, name: &[u16], small: usize, wide: bool) -> u16 {
    let n = lower(name);
    if n.is_empty() || st(|s| s.classes.iter().any(|x| x.name == n && x.inst == c.inst)) {
        SetLastError(1410);
        return 0;
    }
    // Il nome del menu resta com'è adesso.
    let menu = if is_num(c.menu) { c.menu } else { let t = if wide { let mut t = units(c.menu as *const u16).to_vec(); t.push(0); t } else { wide_ptr(c.menu as *const u8) }; t.leak().as_ptr() as usize };
    let k = Class { name: n, proc: c.proc, wide, style: c.style, extra: c.extra.clamp(0, 4096) as usize, inst: c.inst, icon: c.icon, small, cursor: c.cursor, brush: c.brush, menu, data: alloc::vec![0; c.cls.clamp(0, 4096) as usize] };
    st(|s| s.classes.push(k));
    0xC000 + atom(name) as u16
}

/// Il posto di `h` è cambiato: i contesti aperti lo devono sapere, e la scrivania anche.
fn moved(s: &mut State, h: Hwnd) {
    s.epoch = s.epoch.wrapping_add(1);
    if let Some(w) = s.wnds.get_mut(h).filter(|w| w.parent == 0) {
        let r = w.r;
        w.surf.get_or_insert_with(Surface::default).resize(r.w(), r.h());
        w.dirty = Rect::size(r.w(), r.h());
        if w.open {
            // SAFETY: solo numeri.
            unsafe { HaikuPair(h as u32, 3, two(r.l, r.t), two(r.w(), r.h())) };
            // Senza titolo e grande come lo schermo: lo vuole tutto.
            let (sw, sh) = msg::screen();
            let full = w.style & 0xC0_0000 != 0xC0_0000 && w.owner == 0 && r.l <= 0 && r.t <= 0 && r.r >= sw && r.b >= sh;
            if full != w.full {
                w.full = full;
                // SAFETY: solo numeri.
                unsafe { HaikuWindow(h as u32, 16, full as usize, 0) };
            }
        }
    }
}

/// Apre o chiude la finestra sulla scrivania, secondo se si vede.
unsafe fn screen(h: Hwnd) {
    let Some((on, open, owner, flags, text, wake)) = st(|s| {
        let wake = mine(s).wake;
        let w = s.wnds.get(h).filter(|w| w.parent == 0)?;
        // 1 si può ridimensionare, 2 è un menu o simile: senza titolo. Qt non dice di chi è un menu, solo che sta sopra
        // a tutto: è della finestra attiva.
        let (sw, sh) = msg::screen();
        let bare = w.style & 0xC0_0000 != 0xC0_0000;
        // Lo stesso se il padrone è una finestra che non si vede.
        let ghost = bare && s.wnds.get(w.owner).is_some_and(|o| o.parent == 0 && !o.open);
        let owner = if (ghost || w.owner == 0 && w.ex & 8 != 0 && (w.r.w() < sw || w.r.h() < sh)) && s.active != h { s.active } else { w.owner };
        let popup = bare && owner != 0;
        // Senza punti non c'è niente da mostrare: i programmi in Delphi ne tengono sempre una così.
        Some((w.style & WS_VISIBLE != 0 && w.r.w() > 0 && w.r.h() > 0, w.open, owner, (w.style >> 18 & 1) | (popup as u32) << 1, w.text.clone(), wake))
    }) else { return };
    if on == open {
        return;
    }
    if on {
        let owner = st(|s| paint::top(s, owner));
        HaikuPair(h as u32, 0, wake as u64, two(owner as i32, flags as i32));
        HaikuWindow(h as u32, 2, text.as_ptr() as usize, text.len());
        st(|s| { if let Some(w) = s.wnds.get_mut(h) { w.open = true; } moved(s, h) });
        menu::bar(h);
        drag::known(h);
    } else {
        HaikuWindow(h as u32, 1, 0, 0);
        st(|s| if let Some(w) = s.wnds.get_mut(h) { w.open = false; });
    }
}

/// La finestra attiva cambia: 1 dalla scrivania, 2 con un clic.
pub unsafe fn activate(h: Hwnd, how: usize) {
    let h = st(|s| paint::top(s, h));
    // `CBTACTIVATESTRUCT`
    if h != 0 && GetActiveWindow() != h && hook::run(hook::CBT, 5, h, &C3((how == 2) as i32, GetActiveWindow(), 0usize) as *const _ as isize) != 0 {
        return;
    }
    let old = st(|s| core::mem::replace(&mut s.active, h));
    if old == h {
        return;
    }
    if st(|s| s.wnds.get(old).is_some()) {
        send(old, 0x86, 0, 0);
        send(old, 6, 0, h as isize);
        if h == 0 {
            send(old, 0x1C, 0, 0);
        }
    }
    if st(|s| s.wnds.get(h).is_none()) {
        focus(0);
        return;
    }
    st(|s| { s.tops.retain(|&t| t != h); s.tops.insert(0, h) });
    if old == 0 {
        send(h, 0x1C, 1, 0);
        clip::back();
    }
    send(h, 0x86, 1, 0);
    send(h, 6, how.max(1), old as isize);
    // Se il programma non ha dato il fuoco a nessuno dentro, lo prende lei.
    if st(|s| s.focus == 0 || paint::top(s, s.focus) != h) {
        focus(h);
    }
}

unsafe fn focus(h: Hwnd) -> Hwnd {
    let old = st(|s| core::mem::replace(&mut s.focus, h));
    if old != h {
        if st(|s| s.wnds.get(old).is_some()) {
            send(old, 8, h, 0);
        }
        if h != 0 && st(|s| s.focus == h) {
            send(h, 7, old, 0);
        }
    }
    old
}

/// La scrivania vale come «nessuna finestra».
pub unsafe fn bare(h: Hwnd) -> Hwnd { if h == st(|s| s.desk) { 0 } else { h } }
unsafe fn create(ex: u32, class_name: Vec<u16>, c: Create, wide: bool) -> Hwnd {
    ctl::init();
    let Some((k, proc, cw, extra)) = st(|s| class(s, &class_name, c.inst).map(|i| (i, s.classes[i].proc, s.classes[i].wide, s.classes[i].extra))) else {
        SetLastError(1407);
        return 0;
    };
    let child = c.style & WS_CHILD != 0;
    if child && c.parent != ONLY_MESSAGES && st(|s| s.wnds.get(c.parent).is_none()) {
        SetLastError(1400);
        return 0;
    }
    let mut c = c;
    if !child { c.parent = bare(c.parent); }
    const DEFAULT: i32 = i32::MIN;
    if c.x == DEFAULT || c.w == DEFAULT {
        let (sw, sh) = msg::screen();
        let n = st(|s| s.tops.len()) as i32 % 8;
        if c.x == DEFAULT {
            (c.x, c.y) = if child { (0, 0) } else { (40 + 24 * n, 40 + 24 * n) };
        }
        if c.w == DEFAULT {
            (c.w, c.h) = if child { (0, 0) } else { (sw * 3 / 4, sh * 3 / 4) };
        }
    }
    if !child && c.menu == 0 {
        let (inst, menu) = st(|s| (s.classes[k].inst, s.classes[k].menu));
        c.menu = if menu != 0 { menu::LoadMenuW(inst, menu) } else { 0 };
    }
    let r = Rect::size(c.w.clamp(0, 1 << 14), c.h.clamp(0, 1 << 14)).at(c.x, c.y);
    let h = st(|s| {
        let (parent, owner) = if child || c.parent == ONLY_MESSAGES { (c.parent, 0) } else { (0, paint::top(s, c.parent)) };
        let w = Wnd { class: k, proc, wide: cw, parent, owner, r, style: c.style & !WS_VISIBLE | if child { 0 } else { WS_CLIPSIBLINGS }, ex, id: c.menu, inst: c.inst, extra: alloc::vec![0; extra], tid: GetCurrentThreadId(), fresh: true, ..Wnd::default() };
        let h = s.wnds.add(w);
        // Chi la tocca mentre nasce senza cambiarne la misura non le fa arrivare `WM_SIZE` prima del tempo.
        if let Some(w) = s.wnds.get_mut(h) { let c = w.client(); w.told = (c.w(), c.h()); }
        if h != 0 && parent == 0 {
            s.tops.insert(0, h);
            moved(s, h);
        } else if let Some(p) = s.wnds.get_mut(parent) {
            p.kids.push(h);
        }
        h
    });
    if h == 0 {
        return 0;
    }
    (c.w, c.h) = (r.w(), r.h());
    let (menu, p) = (c.menu, &c as *const Create as isize);
    // Chi aspetta le finestre che nascono può mettere la sua procedura prima del primo messaggio (`CBT_CREATEWND`).
    let no = hook::run(hook::CBT, 3, h, &[p as usize, 0] as *const _ as isize) != 0;
    let (proc, cw) = st(|s| s.wnds.get(h).map_or((proc, cw), |w| (w.proc, w.wide)));
    let ok = !no && call(proc, cw, h, 0x81, 0, p, wide) != 0 && call(st(|s| s.wnds.get(h).map_or(0, |w| w.proc)), cw, h, 1, 0, p, wide) != -1;
    if !ok || st(|s| s.wnds.get(h).is_none()) {
        kill(h);
        return 0;
    }
    if child {
        sized(h);
        if ex & 4 == 0 {
            send(c.parent, 0x210, 1 | (menu & 0xFFFF) << 16, h as isize);
        }
        if ex & mdi::CHILD != 0 {
            mdi::born_in(c.parent, h);
        }
    }
    if c.style & WS_VISIBLE != 0 {
        ShowWindow(h, if child { 5 } else { 1 });
    }
    h
}

/// `WM_SIZE` e `WM_MOVE` con le misure di adesso.
unsafe fn sized(h: Hwnd) {
    let Some((c, at)) = st(|s| {
        let w = s.wnds.get_mut(h)?;
        w.fresh = false;
        let c = w.client();
        w.told = (c.w(), c.h());
        Some((c, (w.r.l + c.l, w.r.t + c.t)))
    }) else { return };
    send(h, 5, 0, (c.h() as isize & 0xFFFF) << 16 | c.w() as isize & 0xFFFF);
    send(h, 3, 0, ((at.1 as u16 as u32) << 16 | at.0 as u16 as u32) as isize);
}

/// Toglie una finestra e tutte quelle dentro.
unsafe fn kill(h: Hwnd) {
    for k in st(|s| s.wnds.get(h).map_or(Vec::new(), |w| w.kids.clone())) {
        kill(k);
    }
    send(h, 0x82, 0, 0);
    st(|s| {
        let Some(w) = s.wnds.remove(h) else { return };
        if w.open {
            HaikuWindow(h as u32, 1, 0, 0);
        }
        s.dcs.remove(w.own_dc);
        if w.parent == 0 {
            menu::gone(s, &w);
        }
        s.tops.retain(|&t| t != h);
        if let Some(p) = s.wnds.get_mut(w.parent) {
            p.kids.retain(|&k| k != h);
            if w.style & WS_VISIBLE != 0 {
                invalidate(s, w.parent, Some(w.r), true, None);
            }
        }
        for x in [&mut s.capture, &mut s.focus, &mut s.active, &mut s.leave] {
            if *x == h {
                *x = 0;
            }
        }
        s.caret = s.caret.filter(|c| c.wnd != h);
        s.epoch = s.epoch.wrapping_add(1);
        msg::forget(s, h);
        drag::gone(s, h);
    });
}

unsafe fn dying(h: Hwnd) {
    send(h, 2, 0, 0);
    for k in st(|s| s.wnds.get(h).map_or(Vec::new(), |w| w.kids.clone())) {
        dying(k);
    }
}

/// Un valore a 4 o 8 byte fra quelli in più di una finestra o di una classe.
unsafe fn in_extra(v: &mut [u8], at: i32, n: usize, set: Option<isize>) -> isize {
    let n = n.min(P);
    let Some(b) = v.get_mut(at as usize..(at as usize).wrapping_add(n)) else {
        SetLastError(1413);
        return 0;
    };
    let mut old = [0u8; P];
    old[..n].copy_from_slice(b);
    if let Some(x) = set {
        b.copy_from_slice(&x.to_le_bytes()[..n]);
    }
    let old = isize::from_le_bytes(old);
    if n == 4 { old as i32 as isize } else { old }
}

unsafe fn long(h: Hwnd, i: i32, n: usize, set: Option<isize>, wide: bool) -> isize {
    // Uno stile che cambia si annuncia prima e dopo (`STYLESTRUCT`).
    let style = matches!((i, set), (-16 | -20, Some(_)));
    let mut two = [st(|s| s.wnds.get(h).map_or(0, |w| if i == -16 { w.style } else { w.ex })), set.unwrap_or(0) as u32];
    if style {
        send(h, 0x7C, i as isize as usize, two.as_mut_ptr() as isize);
    }
    let old = st(|s| {
        let Some(w) = s.wnds.get_mut(h) else { return 0 };
        macro_rules! field {
            ($f:expr, $t:ty) => {{
                let old = $f as isize;
                if let Some(x) = set {
                    $f = x as $t;
                }
                old
            }};
        }
        match i {
            -4 => {
                if set.is_some() {
                    w.wide = wide;
                }
                field!(w.proc, usize)
            }
            -6 => field!(w.inst, usize),
            -8 => if w.parent != 0 { w.parent as isize } else { field!(w.owner, usize) },
            -12 => field!(w.id, usize),
            -16 => {
                // Il sistema tiene per sé se si vede: lo cambia `ShowWindow`.
                let old = w.style;
                if style {
                    w.style = two[1] & !WS_VISIBLE | old & WS_VISIBLE;
                    s.epoch = s.epoch.wrapping_add(1);
                }
                old as isize
            }
            -20 => field!(w.ex, u32),
            -21 => field!(w.user, isize),
            _ if i >= 0 => in_extra(&mut w.extra, i, n, set),
            _ => 0,
        }
    });
    if style {
        send(h, 0x7D, i as isize as usize, two.as_mut_ptr() as isize);
    }
    old
}

unsafe fn class_long(h: Hwnd, i: i32, n: usize, set: Option<isize>) -> isize {
    st(|s| {
        let Some(k) = s.wnds.get(h).map(|w| w.class) else { return 0 };
        let c = &mut s.classes[k];
        let f = match i {
            -8 => &mut c.menu,
            -10 => &mut c.brush,
            -12 => &mut c.cursor,
            -14 => &mut c.icon,
            -34 => &mut c.small,
            -16 => &mut c.inst,
            -24 => &mut c.proc,
            -26 => { let old = c.style; if let Some(x) = set { c.style = x as u32; } return old as isize }
            -18 => return c.extra as isize,
            -20 => return c.data.len() as isize,
            -32 => { let n = c.name.clone(); return s.atoms.iter().position(|a| *a == n).map_or(0, |i| 0xC000 + i as isize) }
            _ if i >= 0 => return in_extra(&mut c.data, i, n, set),
            _ => return 0,
        };
        let old = *f as isize;
        if let Some(x) = set {
            *f = x as usize;
        }
        old
    })
}

/// Fondo di una finestra: il pennello della sua classe.
unsafe fn background(h: Hwnd, d: usize) -> isize {
    let b = st(|s| s.wnds.get(h).and_then(|w| s.classes.get(w.class)).map_or(0, |c| c.brush));
    if b == 0 {
        return 0;
    }
    let mut r = Rect::default();
    dc::GetClipBox(d, &mut r);
    dc::FillRect(d, &r, b);
    1
}

/// Bordo e barre: quello che sta fuori dalla zona interna.
unsafe fn frame(h: Hwnd) {
    let Some((r, c, style, ctl, focus)) = st(|s| s.wnds.get(h).map(|w| (Rect::size(w.r.w(), w.r.h()), w.client(), w.style, w.data.is_some(), s.focus == h))) else { return };
    if r == c {
        return;
    }
    let d = paint::GetWindowDC(h);
    let b = c.l;
    if b > 0 && ctl {
        // I controlli hanno il bordo tondo delle nostre caselle; fuori dagli angoli c'è il fondo di chi li contiene.
        dc::ExcludeClipRect(d, c.l, c.t, r.r - b, r.b - b);
        let back = st(|s| s.wnds.get(h).and_then(|w| s.wnds.get(w.parent)).map_or(0, |p| s.classes[p.class].brush));
        let back = if back == 0 { dc::GetSysColorBrush(dc::FACE as i32) } else { back };
        dc::FillRect(d, &r, back);
        ctl::look(d, r, |j, o| look::field(j, o, look::How { off: style & WS_DISABLED != 0, focus, ..look::How::default() }));
        dc::SelectClipRgn(d, 0);
    } else if b > 0 {
        let line = dc::CreateSolidBrush(0xCF_CBC9);
        dc::FrameRect(d, &r, line);
        dc::DeleteObject(line);
        if b > 1 {
            dc::FrameRect(d, &r.grow(-1, -1), dc::GetSysColorBrush(5));
        }
    }
    if style & (WS_VSCROLL | WS_HSCROLL) == WS_VSCROLL | WS_HSCROLL {
        dc::FillRect(d, &Rect::new(c.r, c.b, r.r - b, r.b - b), dc::GetSysColorBrush(dc::FACE as i32));
    }
    paint::ReleaseDC(h, d);
    scroll::draw(h, 0, 0);
    scroll::draw(h, 1, 0);
}

w! {
    // ---- Classi ----
    /// Le scorciatoie da ogni programma: qui no, si dice che il posto è preso.
    fn RegisterHotKey(_h: Hwnd, _i: i32, _m: u32, _k: u32) -> i32 { SetLastError(1409); 0 }
    fn UnregisterHotKey(_h: Hwnd, _i: i32) -> i32 { 1 }
    fn RegisterClassExW(p: *const u32) -> u16 { let c = &*(p.add(1) as *const ClassArgsAt4); register(&c.get(), units(c.get().name as *const u16), *(p.add(off(18, 11)) as *const usize), true) }
    fn RegisterClassExA(p: *const u32) -> u16 { let c = &*(p.add(1) as *const ClassArgsAt4); let mut n = wide_ptr(c.get().name as *const u8); n.pop(); register(&c.get(), &n, *(p.add(off(18, 11)) as *const usize), false) }
    fn RegisterClassW(c: *const ClassArgs) -> u16 { register(&*c, units((*c).name as *const u16), 0, true) }
    fn RegisterClassA(c: *const ClassArgs) -> u16 { let mut n = wide_ptr((*c).name as *const u8); n.pop(); register(&*c, &n, 0, false) }
    fn UnregisterClassW(n: *const u16, inst: usize) -> i32 {
        let n = name_of(n as usize);
        // Il posto resta: le finestre ricordano il numero della classe.
        st(|s| class(s, &n, inst).filter(|&i| !s.wnds.iter().any(|w| w.1.class == i)).map_or(0, |i| { s.classes[i].name.clear(); 1 }))
    }
    fn UnregisterClassA(n: *const u8, inst: usize) -> i32 { if is_num(n as usize) { UnregisterClassW(n as *const u16, inst) } else { UnregisterClassW(wide_ptr(n).as_ptr(), inst) } }
    fn GetClassInfoExW(inst: usize, n: *const u16, p: *mut u32) -> i32 {
        ctl::init();
        let name = name_of(n as usize);
        st(|s| class(s, &name, inst).map_or(0, |i| {
            let c = &s.classes[i];
            let v = pack(&[D(*p), D(c.style), Q(c.proc), D(c.data.len() as u32), D(c.extra as u32), Q(c.inst), Q(c.icon), Q(c.cursor), Q(c.brush), Q(c.menu), Q(n as usize), Q(c.small)]);
            core::ptr::copy_nonoverlapping(v.as_ptr() as *const u8, p as *mut u8, P * v.len());
            1
        }))
    }
    fn GetClassInfoW(inst: usize, n: *const u16, p: *mut u32) -> i32 {
        let mut b = [0u32; 20];
        let r = GetClassInfoExW(inst, n, b.as_mut_ptr());
        *p = b[1];
        // La stessa senza misura né icona piccola: a 32 bit comincia subito dopo.
        core::ptr::copy_nonoverlapping(b.as_ptr().add(2), p.add(off(2, 1)), off(16, 9));
        r
    }
    fn GetClassInfoExA(inst: usize, n: *const u8, p: *mut u32) -> i32 { if is_num(n as usize) { GetClassInfoExW(inst, n as *const u16, p) } else { GetClassInfoExW(inst, wide_ptr(n).as_ptr(), p) } }
    fn GetClassInfoA(inst: usize, n: *const u8, p: *mut u32) -> i32 { if is_num(n as usize) { GetClassInfoW(inst, n as *const u16, p) } else { GetClassInfoW(inst, wide_ptr(n).as_ptr(), p) } }
    fn GetClassNameW(h: Hwnd, to: *mut u16, n: i32) -> i32 { let t = st(|s| s.wnds.get(h).map_or(Vec::new(), |w| s.classes[w.class].name.clone())); copy(&t, to, n.max(0) as usize) as i32 }
    fn GetClassNameA(h: Hwnd, to: *mut u8, n: i32) -> i32 { let t = st(|s| s.wnds.get(h).map_or(Vec::new(), |w| s.classes[w.class].name.clone())); copy(&narrow(&t), to, n.max(0) as usize) as i32 }
    fn RealGetWindowClassW(h: Hwnd, to: *mut u16, n: u32) -> u32 { GetClassNameW(h, to, n as i32) as u32 }

    // ---- Nascita e fine ----
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: usize, inst: usize, param: usize) -> Hwnd {
        create(ex, name_of(class as usize), Create { param, inst, menu, parent, h, w, y, x, style, name: name as usize, class: class as usize, ex }, true)
    }
    fn CreateWindowExA(ex: u32, class: *const u8, name: *const u8, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: usize, inst: usize, param: usize) -> Hwnd {
        let k = if is_num(class as usize) { name_of(class as usize) } else { let mut n = wide_ptr(class); n.pop(); lower(&n) };
        create(ex, k, Create { param, inst, menu, parent, h, w, y, x, style, name: name as usize, class: class as usize, ex }, false)
    }
    fn DestroyWindow(h: Hwnd) -> i32 {
        let Some((active, owner, tops)) = st(|s| { let w = s.wnds.get(h)?; Some((s.active == h, w.owner, s.tops.clone())) }) else { return 0 };
        if hook::run(hook::CBT, 4, h, 0) != 0 { return 0; }
        ShowWindow(h, 0);
        for t in tops {
            if t != h && st(|s| s.wnds.get(t).is_some_and(|w| w.owner == h)) {
                DestroyWindow(t);
            }
        }
        dying(h);
        kill(h);
        if active && owner != 0 {
            activate(owner, 1);
        }
        1
    }
    fn IsWindow(h: Hwnd) -> i32 { st(|s| s.wnds.get(h).is_some() as i32) }

    // ---- Posto e aspetto ----
    fn ShowWindow(h: Hwnd, how: i32) -> i32 {
        let Some((was, child, fresh)) = st(|s| s.wnds.get(h).map(|w| (w.style & WS_VISIBLE != 0, w.style & WS_CHILD != 0, w.fresh))) else { return 0 };
        let on = how != 0;
        if on != was {
            send(h, 0x18, on as usize, 0);
        }
        if on && fresh {
            sized(h);
        }
        st(|s| {
            let Some(w) = s.wnds.get_mut(h) else { return };
            w.style = if on { w.style | WS_VISIBLE } else { w.style & !WS_VISIBLE };
            let (p, r) = (w.parent, w.r);
            if on && !was {
                (w.frame, w.erase) = (true, true);
                invalidate(s, h, None, true, Some(true));
            } else if !on && was {
                w.upd = Region::default();
                invalidate(s, p, Some(r), true, None);
            }
            s.epoch = s.epoch.wrapping_add(1);
        });
        if !child {
            screen(h);
            // Un menu o un avviso (`SW_SHOWNOACTIVATE`, `SW_SHOWNA`) non prende il fuoco.
            if on && !matches!(how, 4 | 7 | 8) {
                activate(h, 1);
            } else if !on && st(|s| s.active == h) {
                let to = st(|s| s.wnds.get(h).map(|w| w.owner).filter(|&o| o != 0).or_else(|| s.tops.iter().copied().find(|&t| t != h && visible(s, t))).unwrap_or(0));
                activate(to, 1);
            }
        } else if on && !matches!(how, 4 | 7 | 8) {
            nested(h);
        } else if !on && { let f = st(|s| s.focus); f != 0 && (f == h || IsChild(h, f) != 0) } {
            // Nascosto chi ha la tastiera, la prende la finestra che lo contiene.
            focus(bare(GetAncestor(h, 1)));
        }
        was as i32
    }
    fn ShowWindowAsync(h: Hwnd, how: i32) -> i32 { ShowWindow(h, how) }
    fn SetWindowPos(h: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, t: i32, flags: u32) -> i32 {
        let Some(old) = st(|s| s.wnds.get(h).map(|w| w.r)) else { return 0 };
        let mut p = Pos { hwnd: h, after, x, y, w, h: t, flags };
        if flags & 2 != 0 {
            (p.x, p.y) = (old.l, old.t);
        }
        if flags & 1 != 0 {
            (p.w, p.h) = (old.w(), old.h());
        }
        if flags & 0x400 == 0 {
            send(h, 0x46, 0, &mut p as *mut Pos as isize);
        }
        let r = Rect::size(p.w.clamp(0, 1 << 14), p.h.clamp(0, 1 << 14)).at(p.x, p.y);
        let r = Rect::size(if p.flags & 1 != 0 { old.w() } else { r.w() }, if p.flags & 1 != 0 { old.h() } else { r.h() }).at(if p.flags & 2 != 0 { old.l } else { r.l }, if p.flags & 2 != 0 { old.t } else { r.t });
        // La zona interna cambia anche da sola, se va o viene una barra.
        let mut size = false;
        st(|s| {
            if p.flags & 4 == 0 {
                order(s, h, p.after);
            }
            let Some(w) = s.wnds.get_mut(h) else { return };
            let (was, parent, on, before) = (w.r, w.parent, w.style & WS_VISIBLE != 0, w.client());
            w.r = r;
            let now = w.client();
            size = core::mem::replace(&mut w.told, (now.w(), now.h())) != (now.w(), now.h());
            let all = s.classes.get(w.class).is_some_and(|c| c.style & 3 != 0);
            if was != r {
                moved(s, h);
            }
            if on && p.flags & 8 == 0 && (was != r || p.flags & 0x24 != 4) {
                if parent != 0 {
                    if was != r { invalidate(s, parent, Some(was), true, None); }
                    invalidate(s, h, None, true, Some(true));
                } else if all || p.flags & 0x100 != 0 {
                    invalidate(s, h, None, true, None);
                } else {
                    // Allargata: solo il pezzo nuovo.
                    invalidate(s, h, Some(Rect::new(before.w(), 0, now.w(), now.h())), true, None);
                    invalidate(s, h, Some(Rect::new(0, before.h(), now.w(), now.h())), true, None);
                }
            }
        });
        if r != old { screen(h); }
        if p.flags & 0x40 != 0 {
            ShowWindow(h, if p.flags & 0x10 != 0 { 8 } else { 5 });
        } else if p.flags & 0x80 != 0 {
            ShowWindow(h, 0);
        } else if p.flags & 0x14 == 0 && st(|s| s.wnds.get(h).is_some_and(|w| w.parent == 0 && w.style & WS_VISIBLE != 0)) {
            activate(h, 1);
        } else if p.flags & 0x14 == 0 {
            nested(h);
        }
        (p.x, p.y, p.w, p.h) = (r.l, r.t, r.w(), r.h());
        if (r.l, r.t) == (old.l, old.t) {
            p.flags |= 2;
        }
        if (r.w(), r.h()) == (old.w(), old.h()) && !size {
            p.flags |= 1;
        } else if size {
            p.flags &= !1;
        }
        if p.flags & 3 != 3 || p.flags & 0x20 != 0 {
            send(h, 0x47, 0, &mut p as *mut Pos as isize);
        }
        1
    }
    fn MoveWindow(h: Hwnd, x: i32, y: i32, w: i32, t: i32, paint: i32) -> i32 { SetWindowPos(h, 0, x, y, w, t, if paint != 0 { 0x14 } else { 0x1C }) }
    // Tutte insieme o una alla volta non cambia: si disegna dopo.
    fn BeginDeferWindowPos(_n: i32) -> usize { 1 }
    fn DeferWindowPos(d: usize, h: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, t: i32, f: u32) -> usize { SetWindowPos(h, after, x, y, w, t, f); d }
    fn EndDeferWindowPos(_d: usize) -> i32 { 1 }
    fn BringWindowToTop(h: Hwnd) -> i32 { SetWindowPos(h, 0, 0, 0, 0, 0, 3) }
    fn GetWindowRect(h: Hwnd, to: *mut Rect) -> i32 {
        st(|s| { let Some(w) = s.wnds.get(h) else { return 0 }; let (o, c) = (on_screen(s, h), w.client()); *to = Rect::size(w.r.w(), w.r.h()).at(o.0 - c.l, o.1 - c.t); 1 })
    }
    /// `WINDOWINFO`: misura, finestra e interno sullo schermo, stile, stile esteso, attiva, bordi, classe, versione.
    fn GetWindowInfo(h: Hwnd, o: *mut u32) -> i32 {
        let r = o.add(1) as *mut Rect;
        if GetWindowRect(h, r) == 0 { return 0; }
        let mut c = Rect::size(0, 0);
        GetClientRect(h, &mut c);
        *r.add(1) = { let p = st(|s| on_screen(s, h)); c.at(p.0, p.1) };
        let b = (*r.add(1)).l - (*r).l;
        let v = [GetWindowLongW(h, -16) as u32, GetWindowLongW(h, -20) as u32, (GetForegroundWindow() == h) as u32, b as u32, b as u32, 0x0A00_C000];
        core::ptr::copy_nonoverlapping(v.as_ptr(), o.add(9), 6);
        1
    }
    fn SetProcessDefaultLayout(_l: u32) -> i32 { 1 }
    fn GetClientRect(h: Hwnd, to: *mut Rect) -> i32 { st(|s| { let Some(w) = s.wnds.get(h) else { return 0 }; let c = w.client(); *to = Rect::size(c.w(), c.h()); 1 }) }
    fn ClientToScreen(h: Hwnd, p: *mut (i32, i32)) -> i32 { let o = st(|s| on_screen(s, h)); *p = ((*p).0 + o.0, (*p).1 + o.1); 1 }
    fn ScreenToClient(h: Hwnd, p: *mut (i32, i32)) -> i32 { let o = st(|s| on_screen(s, h)); *p = ((*p).0 - o.0, (*p).1 - o.1); 1 }
    fn MapWindowPoints(a: Hwnd, b: Hwnd, p: *mut (i32, i32), n: u32) -> i32 {
        let (a, b) = st(|s| (on_screen(s, a), on_screen(s, b)));
        let d = (a.0 - b.0, a.1 - b.1);
        (0..n as usize).for_each(|i| *p.add(i) = ((*p.add(i)).0 + d.0, (*p.add(i)).1 + d.1));
        ((d.1 as u16 as u32) << 16 | d.0 as u16 as u32) as i32
    }
    // Titolo, menu e bordi li mette la scrivania, fuori: finestra e zona interna sono grandi uguali.
    fn AdjustWindowRectEx(r: *mut Rect, style: u32, _menu: i32, ex: u32) -> i32 {
        let w = Wnd { style: style & !(WS_VSCROLL | WS_HSCROLL), ex, parent: (style & WS_CHILD != 0) as usize, r: Rect::size(100, 100), ..Wnd::default() };
        *r = (*r).grow(w.client().l, w.client().l);
        1
    }
    fn AdjustWindowRect(r: *mut Rect, style: u32, menu: i32) -> i32 { AdjustWindowRectEx(r, style, menu, 0) }
    fn AdjustWindowRectExForDpi(r: *mut Rect, style: u32, menu: i32, ex: u32, _d: u32) -> i32 { AdjustWindowRectEx(r, style, menu, ex) }
    fn GetWindowPlacement(h: Hwnd, p: *mut [i32; 11]) -> i32 {
        let mut r = Rect::default();
        let ok = GetWindowRect(h, &mut r);
        *p = [44, 0, if IsWindowVisible(h) == 0 { 0 } else { 1 + 2 * IsZoomed(h) }, -1, -1, -1, -1, r.l, r.t, r.r, r.b];
        ok
    }
    fn SetWindowPlacement(h: Hwnd, p: *const [i32; 11]) -> i32 {
        let p = *p;
        MoveWindow(h, p[7], p[8], p[9] - p[7], p[10] - p[8], 1);
        ShowWindow(h, p[2]);
        1
    }
    fn IsIconic(_h: Hwnd) -> i32 { 0 }
    fn IsZoomed(h: Hwnd) -> i32 { st(|s| s.wnds.get(h).is_some_and(|w| w.ex & mdi::CHILD != 0) as i32) }
    fn CloseWindow(_h: Hwnd) -> i32 { 1 }
    fn OpenIcon(h: Hwnd) -> i32 { ShowWindow(h, 1); 1 }
    fn FlashWindow(_h: Hwnd, _b: i32) -> i32 { 0 }
    fn FlashWindowEx(_p: *const u8) -> i32 { 0 }

    // ---- Chi è dentro chi ----
    fn IsWindowVisible(h: Hwnd) -> i32 { st(|s| visible(s, h) as i32) }
    fn IsWindowUnicode(h: Hwnd) -> i32 { st(|s| s.wnds.get(h).is_some_and(|w| w.wide) as i32) }
    fn IsWindowEnabled(h: Hwnd) -> i32 { st(|s| s.wnds.get(h).is_some_and(|w| w.style & WS_DISABLED == 0) as i32) }
    fn EnableWindow(h: Hwnd, on: i32) -> i32 {
        let Some(was) = st(|s| s.wnds.get_mut(h).map(|w| { let o = w.style & WS_DISABLED != 0; w.style = if on != 0 { w.style & !WS_DISABLED } else { w.style | WS_DISABLED }; o })) else { return 0 };
        if was != (on == 0) {
            if on == 0 && st(|s| s.focus == h) {
                focus(0);
            }
            send(h, 0xA, on as usize, 0);
            paint::InvalidateRect(h, core::ptr::null(), 1);
        }
        was as i32
    }
    fn GetParent(h: Hwnd) -> Hwnd { st(|s| s.wnds.get(h).map_or(0, |w| if w.parent != 0 { w.parent } else { w.owner })) }
    fn GetAncestor(h: Hwnd, how: u32) -> Hwnd { st(|s| match how { 1 => s.wnds.get(h).map_or(0, |w| if w.parent == 0 && h != s.desk { s.desk } else { w.parent }), 2 => paint::top(s, h), _ => { let mut t = paint::top(s, h); while let Some(o) = s.wnds.get(t).map(|w| w.owner).filter(|&o| o != 0) { t = paint::top(s, o); } t } }) }
    fn SetParent(h: Hwnd, to: Hwnd) -> Hwnd {
        let to = bare(to);
        let was = st(|s| s.wnds.get(h).is_some_and(|w| w.style & WS_VISIBLE != 0));
        ShowWindow(h, 0);
        let old = st(|s| {
            let Some(w) = s.wnds.get_mut(h) else { return 0 };
            let old = core::mem::replace(&mut w.parent, to);
            if to != 0 { w.surf = None; }
            match s.wnds.get_mut(old) { Some(p) => p.kids.retain(|&k| k != h), None => s.tops.retain(|&t| t != h) }
            match s.wnds.get_mut(to) { Some(p) => p.kids.insert(0, h), None => { s.tops.insert(0, h); moved(s, h) } }
            s.epoch = s.epoch.wrapping_add(1);
            old
        });
        if was {
            ShowWindow(h, 5);
        }
        old
    }
    fn IsChild(p: Hwnd, h: Hwnd) -> i32 { let mut k = h; while let Some(q) = st(|s| s.wnds.get(k).map(|w| w.parent)).filter(|&q| q != 0) { if q == p { return 1; } k = q; } 0 }
    fn GetWindow(h: Hwnd, how: u32) -> Hwnd {
        st(|s| {
            if h == s.desk { return if how == 5 { s.tops.first().copied().unwrap_or(0) } else { 0 }; }
            let Some(w) = s.wnds.get(h) else { return 0 };
            let near = s.wnds.get(w.parent).map_or(&s.tops, |p| &p.kids);
            let i = near.iter().position(|&k| k == h).unwrap_or(0);
            match how { 0 => near.first(), 1 => near.last(), 2 => near.get(i + 1), 3 => i.checked_sub(1).and_then(|i| near.get(i)), 4 => Some(&w.owner), 5 => w.kids.first(), _ => None }.copied().unwrap_or(0)
        })
    }
    fn GetTopWindow(h: Hwnd) -> Hwnd { if h == 0 { st(|s| s.tops.first().copied().unwrap_or(0)) } else { GetWindow(h, 5) } }
    fn GetNextWindow(h: Hwnd, how: u32) -> Hwnd { GetWindow(h, how) }
    fn ShowOwnedPopups(h: Hwnd, on: i32) -> i32 { st(|s| s.tops.iter().copied().filter(|&t| s.wnds.get(t).is_some_and(|w| w.owner == h)).collect::<Vec<_>>()).into_iter().for_each(|t| { ShowWindow(t, 8 * (on != 0) as i32); }); 1 }
    fn GetThreadDesktop(_t: u32) -> usize { 1 }
    fn GetProcessWindowStation() -> usize { 1 }
    fn SetUserObjectInformationW(_h: usize, _k: i32, _p: usize, _n: u32) -> i32 { 1 }
    fn WaitForInputIdle(_p: usize, _ms: u32) -> u32 { 0 }
    /// Un programma non spegne il computer, e non preme i tasti al posto della persona.
    /// Un programma di installazione che vuole riavviare il computer: qui ha già finito.
    fn ExitWindowsEx(_how: u32, _why: u32) -> i32 { (GetEnvironmentVariableW(wide(b"__COMPAT_LAYER\0").as_ptr(), core::ptr::null_mut(), 0) != 0) as i32 }
    fn keybd_event(_k: u8, _s: u8, _f: u32, _x: usize) {}
    /// `UOI_FLAGS`: si vede; `UOI_NAME`.
    fn GetUserObjectInformationW(_h: usize, k: i32, o: *mut u8, n: u32, need: *mut u32) -> i32 {
        let v: Vec<u8> = if k == 1 { [0u32, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect() } else { wide(b"Default").iter().flat_map(|c| c.to_le_bytes()).collect() };
        if !need.is_null() { *need = v.len() as u32; }
        if o.is_null() || (n as usize) < v.len() { SetLastError(122); return 0; }
        core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len());
        1
    }
    fn GetDesktopWindow() -> Hwnd {
        ctl::init();
        let (x, y) = msg::screen();
        st(|s| {
            if s.desk == 0 {
                let class = class(s, &crate::wide(b"#32769")[..6], 0).unwrap_or(0);
                s.desk = s.wnds.add(Wnd { class, proc: DefWindowProcW as *const () as usize, wide: true, style: 0x9600_0000, tid: GetCurrentThreadId(), ..Default::default() });
            }
            if let Some(w) = s.wnds.get_mut(s.desk) { w.r = Rect::size(x, y); }
            s.desk
        })
    }
    fn GetShellWindow() -> Hwnd { 0 }
    fn GetLastActivePopup(h: Hwnd) -> Hwnd { h }
    fn EnumChildWindows(h: Hwnd, f: extern "system" fn(Hwnd, isize) -> i32, arg: isize) -> i32 {
        let h = bare(h);
        for k in st(|s| s.wnds.get(h).map_or(if h == 0 { s.tops.clone() } else { Vec::new() }, |w| w.kids.clone())) {
            if f(k, arg) == 0 || h != 0 && EnumChildWindows(k, f, arg) == 0 {
                return 0;
            }
        }
        1
    }
    fn EnumWindows(f: extern "system" fn(Hwnd, isize) -> i32, arg: isize) -> i32 { EnumChildWindows(0, f, arg) }
    fn EnumThreadWindows(tid: u32, f: extern "system" fn(Hwnd, isize) -> i32, arg: isize) -> i32 {
        for k in st(|s| s.tops.iter().copied().filter(|&t| s.wnds.get(t).is_some_and(|w| w.tid == tid)).collect::<Vec<_>>()) {
            if f(k, arg) == 0 { return 0; }
        }
        1
    }
    fn FindWindowExW(p: Hwnd, after: Hwnd, class: *const u16, name: *const u16) -> Hwnd {
        let (c, n, p) = (name_of(class as usize), units(name).to_vec(), bare(p));
        st(|s| {
            let near = s.wnds.get(p).map_or(&s.tops, |w| &w.kids);
            let from = near.iter().position(|&k| k == after).map_or(0, |i| i + 1);
            near[from..].iter().copied().find(|&k| s.wnds.get(k).is_some_and(|w| (class.is_null() || s.classes[w.class].name == c) && (name.is_null() || w.text == n))).unwrap_or(0)
        })
    }
    fn FindWindowW(class: *const u16, name: *const u16) -> Hwnd { FindWindowExW(0, 0, class, name) }
    fn FindWindowExA(p: Hwnd, after: Hwnd, class: *const u8, name: *const u8) -> Hwnd {
        let (c, n) = (wide_ptr(class), wide_ptr(name));
        FindWindowExW(p, after, if class.is_null() { core::ptr::null() } else { c.as_ptr() }, if name.is_null() { core::ptr::null() } else { n.as_ptr() })
    }
    fn FindWindowA(class: *const u8, name: *const u8) -> Hwnd { FindWindowExA(0, 0, class, name) }
    fn WindowFromPoint(p: u64) -> Hwnd { let (x, y) = (p as i32, (p >> 32) as i32); st(|s| s.tops.iter().copied().find(|&t| visible(s, t) && s.wnds.get(t).is_some_and(|w| w.r.has(x, y))).map_or(0, |t| child_at(s, t, x, y))) }
    fn ChildWindowFromPoint(h: Hwnd, p: u64) -> Hwnd { ChildWindowFromPointEx(h, p, 0) }
    fn ChildWindowFromPointEx(h: Hwnd, p: u64, f: u32) -> Hwnd {
        let (x, y) = (p as i32, (p >> 32) as i32);
        st(|s| s.wnds.get(h).map_or(0, |w| w.kids.iter().copied().find(|&k| s.wnds.get(k).is_some_and(|w| w.r.has(x, y) && (f & 1 == 0 || w.style & WS_VISIBLE != 0) && (f & 2 == 0 || w.style & WS_DISABLED == 0))).unwrap_or(h)))
    }
    fn RealChildWindowFromPoint(h: Hwnd, p: u64) -> Hwnd { ChildWindowFromPointEx(h, p, 1) }
    fn GetWindowThreadProcessId(h: Hwnd, p: *mut u32) -> u32 { if !p.is_null() { *p = GetCurrentProcessId(); } st(|s| s.wnds.get(h).map_or(0, |w| w.tid)) }
    fn GetDlgCtrlID(h: Hwnd) -> i32 { st(|s| s.wnds.get(h).map_or(0, |w| w.id as i32)) }
    fn GetDlgItem(h: Hwnd, id: i32) -> Hwnd { st(|s| s.wnds.get(h).and_then(|w| w.kids.iter().copied().find(|&k| s.wnds.get(k).is_some_and(|w| w.id as i32 == id))).unwrap_or(0)) }

    // ---- Testo e dati ----
    fn SetWindowTextW(h: Hwnd, t: *const u16) -> i32 { send(h, 0xC, 0, t as isize) as i32 }
    fn SetWindowTextA(h: Hwnd, t: *const u8) -> i32 { msg::send_as(h, 0xC, 0, t as isize, false) as i32 }
    fn GetWindowTextW(h: Hwnd, to: *mut u16, n: i32) -> i32 { if n <= 0 { return 0; } *to = 0; send(h, 0xD, n as usize, to as isize) as i32 }
    fn GetWindowTextA(h: Hwnd, to: *mut u8, n: i32) -> i32 { if n <= 0 { return 0; } *to = 0; msg::send_as(h, 0xD, n as usize, to as isize, false) as i32 }
    fn GetWindowTextLengthW(h: Hwnd) -> i32 { send(h, 0xE, 0, 0) as i32 }
    fn GetWindowTextLengthA(h: Hwnd) -> i32 { msg::send_as(h, 0xE, 0, 0, false) as i32 }
    fn InternalGetWindowText(h: Hwnd, to: *mut u16, n: i32) -> i32 { let t = st(|s| s.wnds.get(h).map_or(Vec::new(), |w| w.text.clone())); copy(&t, to, n.max(0) as usize) as i32 }
    fn GetWindowLongPtrW(h: Hwnd, i: i32) -> isize { long(h, i, 8, None, true) }
    fn GetWindowLongPtrA(h: Hwnd, i: i32) -> isize { long(h, i, 8, None, false) }
    fn SetWindowLongPtrW(h: Hwnd, i: i32, v: isize) -> isize { long(h, i, 8, Some(v), true) }
    fn SetWindowLongPtrA(h: Hwnd, i: i32, v: isize) -> isize { long(h, i, 8, Some(v), false) }
    fn GetWindowLongW(h: Hwnd, i: i32) -> i32 { long(h, i, 4, None, true) as i32 }
    fn GetWindowLongA(h: Hwnd, i: i32) -> i32 { long(h, i, 4, None, false) as i32 }
    fn SetWindowLongW(h: Hwnd, i: i32, v: i32) -> i32 { long(h, i, 4, Some(v as isize), true) as i32 }
    fn SetWindowLongA(h: Hwnd, i: i32, v: i32) -> i32 { long(h, i, 4, Some(v as isize), false) as i32 }
    fn GetWindowWord(h: Hwnd, i: i32) -> u16 { long(h, i, 4, None, true) as u16 }
    fn GetClassLongPtrW(h: Hwnd, i: i32) -> isize { class_long(h, i, 8, None) }
    fn GetClassLongPtrA(h: Hwnd, i: i32) -> isize { class_long(h, i, 8, None) }
    fn SetClassLongPtrW(h: Hwnd, i: i32, v: isize) -> isize { class_long(h, i, 8, Some(v)) }
    fn SetClassLongPtrA(h: Hwnd, i: i32, v: isize) -> isize { class_long(h, i, 8, Some(v)) }
    fn GetClassLongW(h: Hwnd, i: i32) -> u32 { class_long(h, i, 4, None) as u32 }
    fn GetClassLongA(h: Hwnd, i: i32) -> u32 { class_long(h, i, 4, None) as u32 }
    fn SetClassLongW(h: Hwnd, i: i32, v: u32) -> u32 { class_long(h, i, 4, Some(v as isize)) as u32 }
    fn SetClassLongA(h: Hwnd, i: i32, v: u32) -> u32 { class_long(h, i, 4, Some(v as isize)) as u32 }
    fn SetPropW(h: Hwnd, n: *const u16, v: usize) -> i32 { let k = prop(n as usize); st(|s| s.wnds.get_mut(h).map_or(0, |w| { w.props.retain(|p| p.0 != k); w.props.push((k, v)); 1 })) }
    fn GetPropW(h: Hwnd, n: *const u16) -> usize { let k = prop(n as usize); st(|s| s.wnds.get(h).and_then(|w| w.props.iter().find(|p| p.0 == k)).map_or(0, |p| p.1)) }
    fn RemovePropW(h: Hwnd, n: *const u16) -> usize { let k = prop(n as usize); st(|s| s.wnds.get_mut(h).and_then(|w| w.props.iter().position(|p| p.0 == k).map(|i| w.props.remove(i).1)).unwrap_or(0)) }
    fn SetPropA(h: Hwnd, n: *const u8, v: usize) -> i32 { if is_num(n as usize) { SetPropW(h, n as *const u16, v) } else { SetPropW(h, wide_ptr(n).as_ptr(), v) } }
    fn GetPropA(h: Hwnd, n: *const u8) -> usize { if is_num(n as usize) { GetPropW(h, n as *const u16) } else { GetPropW(h, wide_ptr(n).as_ptr()) } }
    fn RemovePropA(h: Hwnd, n: *const u8) -> usize { if is_num(n as usize) { RemovePropW(h, n as *const u16) } else { RemovePropW(h, wide_ptr(n).as_ptr()) } }
    fn GlobalAddAtomW(n: *const u16) -> u16 { 0xC000 + atom(units(n)) as u16 }
    fn GlobalAddAtomA(n: *const u8) -> u16 { GlobalAddAtomW(wide_ptr(n).as_ptr()) }
    fn GlobalDeleteAtom(_a: u16) -> u16 { 0 }

    // ---- Fuoco e mouse ----
    fn SetFocus(h: Hwnd) -> Hwnd {
        if h != 0 && st(|s| s.wnds.get(h).is_none_or(|w| w.style & WS_DISABLED != 0)) {
            return 0;
        }
        let old = GetFocus();
        let t = st(|s| paint::top(s, h));
        if h != 0 && st(|s| s.active != t && s.wnds.get(t).is_some()) {
            activate(t, 1);
        }
        focus(h);
        old
    }
    fn GetFocus() -> Hwnd { st(|s| s.focus) }
    fn SetActiveWindow(h: Hwnd) -> Hwnd { let o = GetActiveWindow(); activate(h, 1); o }
    fn GetActiveWindow() -> Hwnd { st(|s| s.active) }
    fn SetForegroundWindow(h: Hwnd) -> i32 {
        activate(h, 1);
        let t = st(|s| paint::top(s, h));
        if t != 0 { HaikuWindow(t as u32, 4, 0, 0); }
        1
    }
    fn GetForegroundWindow() -> Hwnd { st(|s| s.active) }
    fn AllowSetForegroundWindow(_p: u32) -> i32 { 1 }
    fn SetCapture(h: Hwnd) -> Hwnd { let o = st(|s| core::mem::replace(&mut s.capture, h)); if o != 0 && o != h { send(o, 0x215, 0, h as isize); } o }
    fn ReleaseCapture() -> i32 { let o = st(|s| core::mem::take(&mut s.capture)); if o != 0 { send(o, 0x215, 0, 0); } 1 }
    fn GetCapture() -> Hwnd { st(|s| s.capture) }
    fn GetCursorPos(p: *mut (i32, i32)) -> i32 { *p = st(|s| s.mouse); 1 }
    fn SetCursorPos(_x: i32, _y: i32) -> i32 { 1 }
    fn SetCursor(c: usize) -> usize {
        let (old, t) = st(|s| (core::mem::replace(&mut s.cursor, c), s.active));
        if old != c {
            HaikuWindow(t as u32, 5, res::arrow(c), 0);
        }
        old
    }
    fn GetCursor() -> usize { st(|s| s.cursor) }
    fn ShowCursor(on: i32) -> i32 { if on != 0 { 1 } else { -1 } }
    fn ClipCursor(_r: *const Rect) -> i32 { 1 }
    fn TrackMouseEvent(p: *const C4<u32, u32, usize, u32>) -> i32 { st(|s| if (*p).1 & 2 != 0 { s.leave = if (*p).1 & 0x8000_0000 != 0 { 0 } else { (*p).2 } }); 1 }
    fn _TrackMouseEvent(p: *const C4<u32, u32, usize, u32>) -> i32 { TrackMouseEvent(p) }

    // ---- Schermo ----
    fn GetSystemMetrics(i: i32) -> i32 {
        let (w, h) = msg::screen();
        match i {
            0 | 16 | 59 | 61 | 78 => w,
            1 | 17 | 60 | 62 | 79 => h,
            2 | 3 | 9 | 10 | 20 | 21 => BAR,
            4 | 51 => 0,
            5 | 6 => 1,
            11 | 12 | 13 | 14 => 32,
            49 | 50 => 16,
            15 => 0,
            19 | 43 | 75 => if i == 43 { 3 } else { 1 },
            28 | 34 => 120,
            29 | 35 => 40,
            36 | 37 | 68 | 69 => 4,
            45 | 46 => 2,
            71 | 72 => 16,
            80 => 1,
            _ => 0,
        }
    }
    fn GetSystemMetricsForDpi(i: i32, _d: u32) -> i32 { GetSystemMetrics(i) }
    fn SystemParametersInfoW(what: u32, n: u32, p: *mut u8, _f: u32) -> i32 {
        let put = |v: i32| { if !p.is_null() { (p as *mut i32).write_unaligned(v); } 1 };
        match what {
            // La zona dello schermo per le finestre.
            0x30 => { let (w, h) = msg::screen(); (p as *mut Rect).write_unaligned(Rect::size(w, h)); 1 }
            0x68 => put(3),
            0x6C => put(3),
            0x2000 | 0x200A | 0x4A => put(1),
            0x42 => 0,
            // Il carattere delle icone e degli elenchi.
            0x1F => (dc::GetObjectW(dc::GetStockObject(17), 92, p) != 0) as i32,
            // `NONCLIENTMETRICS`: misure e cinque volte lo stesso carattere.
            0x29 => {
                let mut l = [0u8; 92];
                dc::GetObjectW(dc::GetStockObject(17), 92, l.as_mut_ptr());
                let g = |o: usize, v: i32| (p.add(o) as *mut i32).write_unaligned(v);
                [(4, 1), (8, BAR), (12, BAR), (16, 24), (20, 24)].into_iter().for_each(|(o, v)| g(o, v));
                for (o, extra) in [(24, 8), (124, 8), (224, 0), (316, 0), (408, 0)] {
                    core::ptr::copy_nonoverlapping(l.as_ptr(), p.add(o), 92);
                    (0..extra / 4).for_each(|k| g(o + 92 + 4 * k, 20));
                }
                if n >= 504 { g(500, 0); }
                1
            }
            _ => put(0),
        }
    }
    fn SystemParametersInfoA(what: u32, n: u32, p: *mut u8, f: u32) -> i32 { if what == 0x29 { 0 } else { SystemParametersInfoW(what, n, p, f) } }
    fn MonitorFromWindow(_h: Hwnd, _f: u32) -> usize { 1 }
    fn MonitorFromPoint(_p: u64, _f: u32) -> usize { 1 }
    fn MonitorFromRect(_r: *const Rect, _f: u32) -> usize { 1 }
    fn GetMonitorInfoW(_m: usize, p: *mut C4<u32, Rect, Rect, u32>) -> i32 { let (w, h) = msg::screen(); ((*p).1, (*p).2, (*p).3) = (Rect::size(w, h), Rect::size(w, h), 1); 1 }
    fn GetMonitorInfoA(m: usize, p: *mut C4<u32, Rect, Rect, u32>) -> i32 { GetMonitorInfoW(m, p) }
    fn EnumDisplayMonitors(_d: usize, _r: *const Rect, f: extern "system" fn(usize, usize, *const Rect, isize) -> i32, arg: isize) -> i32 { let (w, h) = msg::screen(); f(1, 0, &Rect::size(w, h), arg); 1 }
    fn SetProcessDPIAware() -> i32 { 1 }
    fn SetProcessDpiAwarenessContext(_c: usize) -> i32 { 1 }
    fn SetThreadDpiAwarenessContext(c: usize) -> usize { c }
    /// Il contesto è sempre quello del sistema (-2): un punto è un punto.
    fn GetThreadDpiAwarenessContext() -> usize { !1 }
    fn GetWindowDpiAwarenessContext(_h: Hwnd) -> usize { !1 }
    fn GetDpiAwarenessContextForProcess(_p: usize) -> usize { !1 }
    fn AreDpiAwarenessContextsEqual(a: usize, b: usize) -> i32 { (a == b) as i32 }
    fn IsValidDpiAwarenessContext(_c: usize) -> i32 { 1 }
    fn GetAwarenessFromDpiAwarenessContext(_c: usize) -> i32 { 1 }
    fn GetDpiFromDpiAwarenessContext(_c: usize) -> u32 { 96 }
    fn GetSystemDpiForProcess(_p: usize) -> u32 { 96 }
    fn EnableNonClientDpiScaling(_h: Hwnd) -> i32 { 1 }
    fn PhysicalToLogicalPoint(_h: Hwnd, _p: usize) -> i32 { 1 }
    fn LogicalToPhysicalPoint(_h: Hwnd, _p: usize) -> i32 { 1 }
    fn GetGestureInfo(_h: usize, _o: usize) -> i32 { SetLastError(6); 0 }
    fn GetGestureExtraArgs(_h: usize, _n: u32, _o: usize) -> i32 { SetLastError(6); 0 }
    fn CloseGestureInfoHandle(_h: usize) -> i32 { 1 }
    fn AnyPopup() -> i32 { st(|s| s.tops.iter().any(|&t| s.wnds.get(t).is_some_and(|w| w.owner != 0 && w.open))) as i32 }
    fn LockWorkStation() -> i32 { 0 }
    fn LockSetForegroundWindow(_k: u32) -> i32 { 1 }
    fn EndTask(h: Hwnd, _a: i32, _f: i32) -> i32 { msg::PostMessageW(h, 0x10, 0, 0) }
    fn GetProcessDefaultLayout(o: *mut u32) -> i32 { *o = 0; 1 }
    fn SetSystemCursor(_c: usize, _k: u32) -> i32 { 1 }
    fn PaintDesktop(_h: usize) -> i32 { 1 }
    fn SoundSentry() -> i32 { 1 }
    fn GetDpiForWindow(_h: Hwnd) -> u32 { 96 }
    fn GetDpiForSystem() -> u32 { 96 }
    fn IsProcessDPIAware() -> i32 { 1 }
    fn MessageBeep(_k: u32) -> i32 { 1 }

    // ---- Rettangoli ----
    fn SetRect(r: *mut Rect, a: i32, b: i32, c: i32, d: i32) -> i32 { *r = Rect::new(a, b, c, d); 1 }
    fn SetRectEmpty(r: *mut Rect) -> i32 { *r = Rect::default(); 1 }
    fn CopyRect(r: *mut Rect, a: *const Rect) -> i32 { *r = *a; 1 }
    fn InflateRect(r: *mut Rect, x: i32, y: i32) -> i32 { *r = (*r).grow(x, y); 1 }
    fn OffsetRect(r: *mut Rect, x: i32, y: i32) -> i32 { *r = (*r).at(x, y); 1 }
    fn IntersectRect(r: *mut Rect, a: *const Rect, b: *const Rect) -> i32 { *r = (*a).and(&*b); !(*r).empty() as i32 }
    fn UnionRect(r: *mut Rect, a: *const Rect, b: *const Rect) -> i32 { *r = (*a).or(&*b); !(*r).empty() as i32 }
    fn SubtractRect(r: *mut Rect, a: *const Rect, b: *const Rect) -> i32 {
        let mut g = Region::of(*a);
        g.sub(&*b);
        *r = if g.0.len() == 1 { g.0[0] } else { g.bounds() };
        !(*r).empty() as i32
    }
    fn IsRectEmpty(r: *const Rect) -> i32 { (*r).empty() as i32 }
    fn EqualRect(a: *const Rect, b: *const Rect) -> i32 { (*a == *b) as i32 }
    fn PtInRect(r: *const Rect, p: u64) -> i32 { (*r).has(p as i32, (p >> 32) as i32) as i32 }

    // ---- Procedure ----
    fn CallWindowProcW(f: usize, h: Hwnd, m: u32, w: usize, l: isize) -> isize { if f == 0 { 0 } else { core::mem::transmute::<usize, Proc>(f)(h, m, w, l) } }
    fn CallWindowProcA(f: usize, h: Hwnd, m: u32, w: usize, l: isize) -> isize { CallWindowProcW(f, h, m, w, l) }
    fn DefWindowProcA(h: Hwnd, m: u32, w: usize, l: isize) -> isize { ansi::to_wide(DefWindowProcW, h, m, w, l) }
    fn DefWindowProcW(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
        match m {
            // Chi li manda a mano, senza la struttura che portano (Delphi): niente da fare.
            0x47 | 0x81 if l == 0 => 0,
            // Nascita: il nome diventa il testo.
            0x81 => {
                let c = &*(l as *const Create);
                let t = if is_num(c.name) { Vec::new() } else { units(c.name as *const u16).to_vec() };
                st(|s| if let Some(w) = s.wnds.get_mut(h) { w.text = t });
                1
            }
            0xC => {
                let t = if l == 0 { Vec::new() } else { units(l as *const u16).to_vec() };
                let open = st(|s| s.wnds.get_mut(h).is_some_and(|w| { w.text = t.clone(); w.open }));
                if open {
                    HaikuWindow(h as u32, 2, t.as_ptr() as usize, t.len());
                }
                1
            }
            0xD => { let t = st(|s| s.wnds.get(h).map_or(Vec::new(), |w| w.text.clone())); copy(&t, l as *mut u16, w) as isize }
            0xE => st(|s| s.wnds.get(h).map_or(0, |w| w.text.len() as isize)),
            0xF => { let mut p = core::mem::zeroed(); paint::BeginPaint(h, &mut p); paint::EndPaint(h, &p); 0 }
            0x14 | 0x26 => background(h, w),
            0x85 => { frame(h); 0 }
            0x86 => 1,
            // `WM_SETREDRAW`: finché è spento non si ridisegna.
            0xB => { st(|s| if let Some(x) = s.wnds.get_mut(h) { x.style = if w != 0 { x.style | WS_VISIBLE } else { x.style & !WS_VISIBLE } }); 0 }
            0x10 => { DestroyWindow(h); 0 }
            0x11 | 0x13 => 1,
            // `WM_WINDOWPOSCHANGED`: chi non lo gestisce riceve i due di sempre.
            0x47 => {
                let p = &*(l as *const Pos);
                let Some(c) = st(|s| s.wnds.get(h).map(|w| (w.client(), w.r))) else { return 0 };
                if p.flags & 2 == 0 {
                    send(h, 3, 0, (((c.1.t + c.0.t) as u16 as u32) << 16 | (c.1.l + c.0.l) as u16 as u32) as isize);
                }
                if p.flags & 1 == 0 {
                    send(h, 5, 0, (c.0.h() as isize & 0xFFFF) << 16 | c.0.w() as isize & 0xFFFF);
                }
                0
            }
            // `WM_NCHITTEST`: dentro, o sulle barre di scorrimento.
            0x84 => {
                let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
                st(|s| {
                    let Some(k) = s.wnds.get(h) else { return 0 };
                    let (o, c) = (on_screen(s, h), k.client());
                    let (x, y) = (x - o.0, y - o.1);
                    match () {
                        _ if Rect::size(c.w(), c.h()).has(x, y) => 1,
                        _ if x >= c.w() && y < c.h() && y >= 0 && k.style & WS_VSCROLL != 0 => 7,
                        _ if y >= c.h() && x < c.w() && x >= 0 && k.style & WS_HSCROLL != 0 => 6,
                        _ => 18,
                    }
                })
            }
            // Il mouse giù su una barra.
            0xA1 if matches!(w, 6 | 7) => { scroll::track(h, w - 6, ctl::point(l)); 0 }
            // `WM_SETCURSOR`: prima chi la contiene, poi il cursore della classe.
            0x20 => {
                let (p, c) = st(|s| s.wnds.get(h).map_or((0, 0), |w| (if w.style & WS_CHILD != 0 { w.parent } else { 0 }, s.classes[w.class].cursor)));
                if p != 0 && send(p, 0x20, w, l) != 0 {
                    return 1;
                }
                if l as i16 != 1 { SetCursor(res::LoadCursorW(0, 32512)); } else if c != 0 { SetCursor(c); }
                0
            }
            0x21 => { let p = st(|s| s.wnds.get(h).filter(|w| w.style & WS_CHILD != 0).map_or(0, |w| w.parent)); match if p != 0 { send(p, 0x21, w, l) } else { 0 } { 0 => 1, r => r } }
            6 => { if w & 0xFFFF != 0 && st(|s| s.focus == 0 || paint::top(s, s.focus) != h) { focus(h); } 0 }
            // Rotella e tasto destro salgono a chi la contiene.
            0x20A | 0x20E | 0x7B => { let p = st(|s| s.wnds.get(h).map_or(0, |w| w.parent)); if p != 0 { send(p, m, w, l) } else { 0 } }
            0x205 => { let mut p = (l as i16 as i32, (l >> 16) as i16 as i32); ClientToScreen(h, &mut p); send(h, 0x7B, h, ((p.1 as u16 as u32) << 16 | p.0 as u16 as u32) as isize) }
            0x112 => {
                match w & 0xFFF0 {
                    0xF060 => { send(h, 0x10, 0, 0); }
                    // Riduci, Ingrandisci e Ripristina di chi si disegna i suoi tasti.
                    c @ (0xF020 | 0xF030 | 0xF120) => { HaikuWindow(h as u32, 14, (c != 0xF020) as usize, 0); }
                    _ => {}
                }
                0
            }
            // Alt+F4.
            0x104 if w == 0x73 && l >> 29 & 1 != 0 => { let t = st(|s| paint::top(s, h)); st(|s| { let tid = s.wnds.get(t).map(|w| w.tid); if let Some(tid) = tid { post(s, tid, Msg { hwnd: t, msg: 0x112, w: 0xF060, ..Msg::default() }) } }); 0 }
            // Colori dei controlli (`WM_CTLCOLOR…`).
            0x132..=0x138 => {
                let i = if matches!(m, 0x133 | 0x134) { 5 } else { dc::FACE as i32 };
                dc::SetTextColor(w, dc::GetSysColor(8));
                dc::SetBkColor(w, dc::GetSysColor(i));
                dc::GetSysColorBrush(i) as isize
            }
            // Icone: 0 piccola, 1 grande.
            0x80 => st(|s| s.wnds.get_mut(h).map_or(0, |k| core::mem::replace(&mut k.icons[w & 1], l as usize) as isize)),
            0x7F => st(|s| s.wnds.get(h).map_or(0, |k| k.icons[w & 1] as isize)),
            _ => 0,
        }
    }
}

/// `WNDCLASSEXW` ha la misura davanti: il resto è come `WNDCLASSW`, ma comincia a 4 byte.
#[repr(C, packed(4))]
struct ClassArgsAt4 {
    style: u32,
    proc: usize,
    rest: [i32; 2],
    more: [usize; 6],
}
impl ClassArgsAt4 {
    fn get(&self) -> ClassArgs {
        let m = self.more;
        ClassArgs { style: self.style, proc: self.proc, cls: self.rest[0], extra: self.rest[1], inst: m[0], icon: m[1], cursor: m[2], brush: m[3], menu: m[4], name: m[5] }
    }
}

unsafe fn prop(n: usize) -> Vec<u16> {
    if is_num(n) { name_of(n) } else { lower(units(n as *const u16)) }
}

/// Una finestra dentro la finestra va davanti alle altre (`WM_CHILDACTIVATE`).
unsafe fn nested(h: Hwnd) {
    if st(|s| s.wnds.get(h).is_some_and(|w| w.ex & mdi::CHILD != 0)) {
        send(h, 0x22, 0, 0);
    }
}

fn child_at(s: &State, h: Hwnd, x: i32, y: i32) -> Hwnd {
    let o = on_screen(s, h);
    let hit = s.wnds.get(h).and_then(|w| w.kids.iter().copied().find(|&k| s.wnds.get(k).is_some_and(|w| w.style & WS_VISIBLE != 0 && w.r.has(x - o.0, y - o.1))));
    hit.map_or(h, |k| child_at(s, k, x, y))
}

/// Posto nella fila: 0 sopra a tutte, 1 sotto a tutte, o dopo un'altra.
fn order(s: &mut State, h: Hwnd, after: Hwnd) {
    // `HWND_TOPMOST`, `HWND_NOTOPMOST`: lo dice anche lo stile.
    if let Some(w) = s.wnds.get_mut(h).filter(|_| after as u32 >= u32::MAX - 1) {
        w.ex = w.ex & !8 | (after as u32 & 1) << 3;
    }
    let p = s.wnds.get(h).map_or(0, |w| w.parent);
    let v = match s.wnds.get_mut(p) {
        Some(p) => &mut p.kids,
        None => &mut s.tops,
    };
    let before = v.clone();
    v.retain(|&k| k != h);
    let at = match after {
        1 => v.len(),
        0 => 0,
        a => v.iter().position(|&k| k == a).map_or(0, |i| i + 1),
    };
    v.insert(at, h);
    if *v != before {
        s.epoch = s.epoch.wrapping_add(1);
    }
}
