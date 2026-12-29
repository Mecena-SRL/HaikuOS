//! Che cosa si vede di una finestra e che cosa va ridisegnato: zone visibili, `WM_PAINT`, scorrimenti.
use crate::dc::{self, Dc};
use crate::draw::{blit, Ink, Mix, Surf};
use crate::wnd::*;
use crate::*;

/// I punti di una finestra principale, con tutte quelle dentro.
#[derive(Default)]
pub struct Surface {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Surface {
    pub fn surf(&self) -> Surf {
        Surf { px: self.px.as_ptr() as *mut u8, w: self.w, h: self.h, step: self.w as isize * 4, bpp: 32, pal: core::ptr::null(), key: None }
    }
    /// Alla misura nuova, tenendo quello che c'era.
    pub fn resize(&mut self, w: i32, h: i32) {
        let (w, h) = (w.clamp(1, 1 << 14), h.clamp(1, 1 << 14));
        if (w, h) != (self.w, self.h) {
            let mut px = alloc::vec![0xF3_F1EE; w as usize * h as usize];
            for (a, b) in px.chunks_exact_mut(w as usize).zip(self.px.chunks_exact(self.w.max(1) as usize)) {
                let n = a.len().min(b.len());
                a[..n].copy_from_slice(&b[..n]);
            }
            *self = Surface { w, h, px };
        }
    }
}

/// La finestra principale che contiene `h`.
pub fn top(s: &State, mut h: Hwnd) -> Hwnd {
    while let Some(w) = s.wnds.get(h).filter(|w| w.parent != 0) {
        h = w.parent;
    }
    h
}

/// Vero se si vede: lei e tutte quelle che la contengono.
pub fn visible(s: &State, mut h: Hwnd) -> bool {
    while let Some(w) = s.wnds.get(h).filter(|w| w.style & WS_VISIBLE != 0) {
        if w.parent == 0 {
            return true;
        }
        h = w.parent;
    }
    false
}

/// Dove comincia la zona interna di `h`, nella superficie della principale.
pub fn origin(s: &State, mut h: Hwnd) -> (i32, i32) {
    let (mut x, mut y) = (0, 0);
    while let Some(w) = s.wnds.get(h) {
        let c = w.client();
        (x, y) = (x + c.l, y + c.t);
        if w.parent == 0 {
            break;
        }
        (x, y) = (x + w.r.l, y + w.r.t);
        h = w.parent;
    }
    (x, y)
}

/// La stessa cosa sullo schermo.
pub fn on_screen(s: &State, h: Hwnd) -> (i32, i32) {
    let (x, y) = origin(s, h);
    s.wnds.get(top(s, h)).map_or((x, y), |t| (x + t.r.l, y + t.r.t))
}

/// Il (0, 0) di un contesto su `h` e i punti della superficie che può toccare. `flags` come in `GetDCEx`: 1 con la
/// cornice, 8 senza le finestre dentro, 16 senza quelle accanto che stanno sopra.
fn region(s: &State, h: Hwnd, flags: u32) -> ((i32, i32), Region) {
    let Some(w) = s.wnds.get(h) else { return ((0, 0), Region::default()) };
    let (o, c) = (origin(s, h), w.client());
    let from = (o.0 - c.l, o.1 - c.t);
    let (org, area) = if flags & 1 != 0 { (from, Rect::size(w.r.w(), w.r.h())) } else { (o, Rect::size(c.w(), c.h())) };
    if !visible(s, h) {
        return (org, Region::default());
    }
    let mut v = Region::of(area.at(org.0, org.1));
    if flags & 8 != 0 {
        for k in w.kids.iter().filter_map(|&k| s.wnds.get(k)).filter(|k| k.style & WS_VISIBLE != 0 && k.ex & 0x20 == 0) {
            v.sub(&k.r.at(o.0, o.1));
        }
    }
    // Salendo: dentro la zona interna di chi la contiene, e sotto quelle accanto che le stanno sopra.
    let (mut h, mut w, mut flags) = (h, w, flags);
    while let Some(p) = s.wnds.get(w.parent) {
        let (o, c) = (origin(s, w.parent), p.client());
        v.clip(&Rect::size(c.w(), c.h()).at(o.0, o.1));
        if w.style & WS_CLIPSIBLINGS != 0 || flags & 16 != 0 {
            for k in p.kids.iter().take_while(|&&k| k != h).filter_map(|&k| s.wnds.get(k)).filter(|k| k.style & WS_VISIBLE != 0) {
                v.sub(&k.r.at(o.0, o.1));
            }
        }
        (h, w, flags) = (w.parent, p, 0);
    }
    (org, v)
}

/// Rifà le misure di un contesto se le finestre si sono mosse.
pub fn refresh(s: &mut State, h: usize) {
    let e = s.epoch;
    if let Some((w, f)) = s.dcs.get(h).filter(|d| d.wnd != 0 && d.epoch != e).map(|d| (d.wnd, d.flags)) {
        let (org, vis) = region(s, w, f);
        if let Some(d) = s.dcs.get_mut(h) {
            (d.org, d.vis, d.epoch) = (org, vis, e);
        }
    }
}

/// `r` (zona interna di `h`) va ridisegnato; `None`: tutto. Con lei anche le finestre dentro, se lei non le salta.
pub fn invalidate(s: &mut State, h: Hwnd, r: Option<Rect>, erase: bool, kids: Option<bool>) {
    let Some(w) = s.wnds.get_mut(h).filter(|w| w.style & WS_VISIBLE != 0) else { return };
    let c = w.client();
    let all = Rect::size(c.w(), c.h());
    let r = r.map_or(all, |r| r.and(&all));
    w.upd.add(r);
    w.erase |= erase;
    if r == all {
        w.frame = true;
    }
    if kids.unwrap_or(w.style & WS_CLIPCHILDREN == 0) {
        for k in w.kids.clone() {
            let Some(q) = s.wnds.get(k).map(|w| (w.r, w.client())) else { continue };
            let (kr, kc) = q;
            let hit = kr.and(&r);
            if !hit.empty() {
                invalidate(s, k, Some(hit.at(-kr.l - kc.l, -kr.t - kc.t)), true, Some(true));
                if let Some(w) = s.wnds.get_mut(k) {
                    w.frame = true;
                }
            }
        }
    }
}

/// Prossima finestra di `tid` da ridisegnare, chi contiene prima di chi è contenuto. Fra sorelle si parte dalla più alta: senza
/// `WS_CLIPSIBLINGS` resta quello che disegna l'ultima (le pagine intere di NSIS stanno sotto alla testata, e la coprono così).
pub fn next(s: &State, tid: u32) -> Option<Hwnd> {
    fn go(s: &State, h: Hwnd, tid: u32) -> Option<Hwnd> {
        let w = s.wnds.get(h).filter(|w| w.style & WS_VISIBLE != 0)?;
        if w.tid == tid && !w.upd.empty() {
            return Some(h);
        }
        w.kids.iter().find_map(|&k| go(s, k, tid))
    }
    s.tops.iter().find_map(|&t| go(s, t, tid))
}

unsafe fn open(h: Hwnd, flags: u32, only: Option<Region>) -> usize {
    st(|s| {
        let Some(w) = s.wnds.get(h) else { return 0 };
        let own = s.classes.get(w.class).is_some_and(|c| c.style & 0x20 != 0);
        // Con `CS_OWNDC` il contesto è sempre lo stesso, e si ricorda come il programma l'ha lasciato.
        if let Some(d) = Some(w.own_dc).filter(|&d| own && d != 0 && flags & 1 == 0) {
            if let Some(d) = s.dcs.get_mut(d) {
                (d.only, d.epoch) = (only, u32::MAX);
            }
            return d;
        }
        let mut d = Dc::new(s, h);
        (d.flags, d.only) = (flags, only);
        let d = s.dcs.add(d);
        if let Some(w) = s.wnds.get_mut(h).filter(|_| own && flags & 1 == 0) {
            w.own_dc = d;
        }
        d
    })
}

/// Contesto della zona interna, coi tagli che chiede lo stile della finestra.
unsafe fn flags(h: Hwnd) -> u32 {
    let st = st(|s| s.wnds.get(h).map_or(0, |w| w.style));
    if st & WS_CLIPCHILDREN != 0 { 8 } else { 0 }
}

/// Mostra quello che è cambiato nelle finestre di questo thread. Il cursore di testo si disegna solo qui.
pub unsafe fn present() {
    st(|s| {
        let me = GetCurrentThreadId();
        let caret = s.caret.filter(|c| c.on && c.shown > 0 && visible(s, c.wnd)).map(|c| {
            let (o, a) = (origin(s, c.wnd), s.wnds.get(c.wnd).map_or(Rect::default(), |w| Rect::size(w.client().w(), w.client().h())));
            (top(s, c.wnd), Rect::size(c.size.0.max(1), c.size.1).at(c.pos.0, c.pos.1).and(&a).at(o.0, o.1))
        });
        for t in s.tops.clone() {
            let Some(w) = s.wnds.get_mut(t).filter(|w| w.tid == me && w.open && !w.dirty.empty()) else { continue };
            let Some(f) = &mut w.surf else { continue };
            let r = w.dirty.and(&Rect::size(f.w, f.h));
            w.look |= !w.asked && r.t < 16;
            (w.dirty, w.asked) = (Rect::default(), false);
            let flip = |f: &mut Surface| {
                if let Some((_, c)) = caret.filter(|c| c.0 == t) {
                    let c = c.and(&Rect::size(f.w, f.h));
                    (c.t..c.b).for_each(|y| f.px[(y * f.w + c.l) as usize..(y * f.w + c.r) as usize].iter_mut().for_each(|p| *p ^= 0xFF_FFFF));
                }
            };
            if !r.empty() {
                flip(f);
                HaikuShow(t as u32, f.px.as_ptr(), f.w as u32, &r);
                flip(f);
            }
        }
    });
}

/// Il cursore di testo è cambiato: il suo posto va mostrato di nuovo.
pub fn caret_dirty(s: &mut State) {
    if let Some(c) = s.caret {
        let (o, t) = (origin(s, c.wnd), top(s, c.wnd));
        if let Some(w) = s.wnds.get_mut(t) {
            w.dirty = w.dirty.or(&Rect::size(c.size.0.max(1), c.size.1).at(c.pos.0 + o.0, c.pos.1 + o.1));
        }
    }
}

/// Manda `WM_PAINT` adesso a chi ne ha bisogno, da `h` in giù.
pub unsafe fn update(h: Hwnd, kids: bool) {
    if st(|s| s.wnds.get(h).is_some_and(|w| !w.upd.empty()) && visible(s, h)) {
        msg::send(h, 0xF, 0, 0);
    }
    if kids {
        for k in st(|s| s.wnds.get(h).map_or(Vec::new(), |w| w.kids.clone())) {
            update(k, true);
        }
    }
}

/// Quello che `BeginPaint` lascia al programma (`PAINTSTRUCT`, 72 byte).
#[repr(C)]
pub struct PaintStruct {
    dc: usize,
    erase: i32,
    r: Rect,
    rest: [u8; 40],
}

w! {
    fn GetDC(h: Hwnd) -> usize { if wnd::bare(h) == 0 { return dc::CreateCompatibleDC(0); } open(h, flags(h), None) }
    fn GetWindowDC(h: Hwnd) -> usize { if wnd::bare(h) == 0 { return dc::CreateCompatibleDC(0); } open(h, 1, None) }
    fn GetDCEx(h: Hwnd, rgn: usize, f: u32) -> usize {
        if wnd::bare(h) == 0 {
            return dc::CreateCompatibleDC(0);
        }
        let only = if f & 0xC0 == 0x80 { st(|s| s.region(rgn).cloned()) } else { None };
        open(h, f & 1 | if f & 0x1_0000 != 0 { flags(h) } else { f & 24 }, only)
    }
    fn ReleaseDC(_h: Hwnd, d: usize) -> i32 {
        // Chi disegna senza mai guardare i messaggi si vede lo stesso, ogni tanto.
        static LAST: AtomicU32 = AtomicU32::new(0);
        let now = GetTickCount64() as u32;
        let own = st(|s| {
            let w = s.dcs.get(d).map_or(0, |d| d.wnd);
            let own = s.wnds.get(w).is_some_and(|w| w.own_dc == d);
            if !own {
                s.dcs.remove(d);
            }
            w != 0
        });
        if own && now.wrapping_sub(LAST.load(Ordering::Relaxed)) > 30 {
            LAST.store(now, Ordering::Relaxed);
            present();
        }
        1
    }
    fn WindowFromDC(d: usize) -> Hwnd { st(|s| s.dcs.get(d).map_or(0, |d| d.wnd)) }

    fn BeginPaint(h: Hwnd, p: *mut PaintStruct) -> usize {
        let Some((frame, erase, upd)) = st(|s| s.wnds.get_mut(h).map(|w| (core::mem::take(&mut w.frame), core::mem::take(&mut w.erase), core::mem::take(&mut w.upd)))) else { return 0 };
        if frame {
            msg::send(h, 0x85, 1, 0);
        }
        let r = upd.bounds();
        let d = open(h, flags(h), Some(upd));
        let left = erase && msg::send(h, 0x14, d, 0) == 0;
        *p = PaintStruct { dc: d, erase: left as i32, r, rest: [0; 40] };
        d
    }
    fn EndPaint(_h: Hwnd, p: *const PaintStruct) -> i32 {
        let d = (*p).dc;
        st(|s| {
            let w = s.dcs.get(d).map_or(0, |d| d.wnd);
            if s.wnds.get(w).is_some_and(|w| w.own_dc == d) {
                if let Some(d) = s.dcs.get_mut(d) {
                    d.only = None;
                }
            } else {
                s.dcs.remove(d);
            }
        });
        1
    }
    fn InvalidateRect(h: Hwnd, r: *const Rect, erase: i32) -> i32 {
        let r = r.as_ref().copied();
        st(|s| {
            if h == 0 {
                s.tops.clone().into_iter().for_each(|t| invalidate(s, t, None, true, Some(true)));
            }
            invalidate(s, h, r, erase != 0, None)
        });
        1
    }
    fn InvalidateRgn(h: Hwnd, rgn: usize, erase: i32) -> i32 {
        let r = st(|s| s.region(rgn).map(Region::bounds));
        InvalidateRect(h, r.as_ref().map_or(core::ptr::null(), |r| r), erase)
    }
    fn ValidateRect(h: Hwnd, r: *const Rect) -> i32 {
        let r = r.as_ref().copied();
        st(|s| s.wnds.get_mut(h).map(|w| match r { Some(r) => w.upd.sub(&r), None => (w.upd, w.erase) = (Region::default(), false) }));
        1
    }
    fn ValidateRgn(h: Hwnd, rgn: usize) -> i32 {
        let r = st(|s| s.region(rgn).cloned());
        st(|s| s.wnds.get_mut(h).map(|w| match &r { Some(r) => w.upd.less(r), None => w.upd = Region::default() }));
        1
    }
    fn UpdateWindow(h: Hwnd) -> i32 { update(h, true); present(); 1 }
    fn RedrawWindow(h: Hwnd, r: *const Rect, rgn: usize, f: u32) -> i32 {
        let h = if h == 0 { return InvalidateRect(0, core::ptr::null(), 1) } else { h };
        let r = r.as_ref().copied().or_else(|| st(|s| s.region(rgn).map(Region::bounds)));
        let kids = if f & 0x80 != 0 { Some(true) } else if f & 0x40 != 0 { Some(false) } else { None };
        if f & 1 != 0 {
            st(|s| {
                invalidate(s, h, r, f & 4 != 0, kids);
                if let Some(w) = s.wnds.get_mut(h).filter(|_| f & 0x400 != 0) {
                    w.frame = true;
                }
            });
        } else if f & 8 != 0 {
            ValidateRect(h, r.as_ref().map_or(core::ptr::null(), |r| r));
        }
        if f & 0x300 != 0 {
            update(h, kids != Some(false));
            present();
        }
        1
    }
    fn GetUpdateRect(h: Hwnd, to: *mut Rect, _erase: i32) -> i32 {
        let r = st(|s| s.wnds.get(h).map_or(Rect::default(), |w| w.upd.bounds()));
        if !to.is_null() {
            *to = r;
        }
        !r.empty() as i32
    }
    fn GetUpdateRgn(h: Hwnd, rgn: usize, _erase: i32) -> i32 {
        st(|s| { let u = s.wnds.get(h).map_or(Region::default(), |w| w.upd.clone()); let k = u.kind(); if let Some(dc::Gdi::Region(r)) = s.gdi.get_mut(rgn) { *r = u; } k })
    }
    fn LockWindowUpdate(_h: Hwnd) -> i32 { 1 }
    fn SetWindowRgn(_h: Hwnd, _r: usize, _d: i32) -> i32 { 1 }
    fn GetWindowRgn(_h: Hwnd, _r: usize) -> i32 { 0 }
    fn GetWindowRgnBox(_h: Hwnd, _r: *mut Rect) -> i32 { 0 }

    fn ScrollWindowEx(h: Hwnd, dx: i32, dy: i32, r: *const Rect, c: *const Rect, rgn: usize, out: *mut Rect, f: u32) -> i32 {
        let (r, c) = (r.as_ref().copied(), c.as_ref().copied());
        let left = st(|s| {
            let Some(area) = s.wnds.get(h).map(|w| w.client()).map(|c| Rect::size(c.w(), c.h())) else { return Region::default() };
            let (from, clip) = (r.map_or(area, |r| r.and(&area)), c.map_or(area, |c| c.and(&area)));
            // Le finestre dentro si spostano con il resto (`SW_SCROLLCHILDREN`).
            if f & 1 != 0 {
                for k in s.wnds.get(h).map_or(Vec::new(), |w| w.kids.clone()) {
                    if let Some(w) = s.wnds.get_mut(k).filter(|w| r.is_none() || !w.r.and(&from).empty()) {
                        w.r = w.r.at(dx, dy);
                    }
                }
                s.epoch = s.epoch.wrapping_add(1);
            }
            let left = scroll(s, h, from, clip, dx, dy, if f & 1 != 0 { 0 } else { 8 });
            // Quello che aspettava di essere ridisegnato si è spostato anche lui.
            if let Some(w) = s.wnds.get_mut(h) {
                let mut u = w.upd.clone();
                u.clip(&from);
                w.upd.sub(&from.and(&clip));
                u.shift(dx, dy);
                u.clip(&clip);
                u.0.into_iter().for_each(|r| w.upd.add(r));
            }
            if f & 2 != 0 {
                left.0.iter().for_each(|r| invalidate(s, h, Some(*r), f & 4 != 0, None));
            }
            if let Some(dc::Gdi::Region(g)) = s.gdi.get_mut(rgn) {
                *g = left.clone();
            }
            left
        });
        if !out.is_null() {
            *out = left.bounds();
        }
        left.kind()
    }
    fn ScrollWindow(h: Hwnd, dx: i32, dy: i32, r: *const Rect, c: *const Rect) -> i32 {
        ScrollWindowEx(h, dx, dy, r, c, 0, core::ptr::null_mut(), 6 | r.is_null() as u32);
        1
    }
    fn ScrollDC(d: usize, dx: i32, dy: i32, r: *const Rect, c: *const Rect, rgn: usize, out: *mut Rect) -> i32 {
        let (r, c) = (r.as_ref().copied(), c.as_ref().copied());
        let left = st(|s| {
            let Some(h) = s.dcs.get(d).map(|d| d.wnd) else { return Region::default() };
            let Some(area) = s.wnds.get(h).map(|w| w.client()).map(|c| Rect::size(c.w(), c.h())) else { return Region::default() };
            let left = scroll(s, h, r.map_or(area, |r| r.and(&area)), c.map_or(area, |c| c.and(&area)), dx, dy, 8);
            if let Some(dc::Gdi::Region(g)) = s.gdi.get_mut(rgn) {
                *g = left.clone();
            }
            left
        });
        if !out.is_null() {
            *out = left.bounds();
        }
        1
    }

    // ---- Cursore di testo ----
    /// Con un'immagine tutta nera non si vede: è di chi il cursore se lo disegna da sé.
    fn CreateCaret(h: Hwnd, b: usize, w: i32, t: i32) -> i32 {
        let own = st(|s| s.bitmap(b).map(|b| { let f = b.surf(); if (0..f.w * f.h).all(|i| f.raw(i % f.w, i / f.w) & 0xFF_FFFF == 0) { (0, 0) } else { (f.w, f.h) } }));
        st(|s| { caret_dirty(s); s.caret = Some(Caret { wnd: h, size: own.unwrap_or((w.max(1), if t == 0 { 16 } else { t })), pos: (0, 0), shown: 0, on: true, at: GetTickCount64() }) });
        1
    }
    fn DestroyCaret() -> i32 { st(|s| { caret_dirty(s); s.caret.take().is_some() as i32 }) }
    fn SetCaretPos(x: i32, y: i32) -> i32 {
        st(|s| {
            caret_dirty(s);
            if let Some(c) = &mut s.caret {
                (c.pos, c.on, c.at) = ((x, y), true, GetTickCount64());
            }
            caret_dirty(s);
        });
        1
    }
    fn GetCaretPos(p: *mut (i32, i32)) -> i32 { *p = st(|s| s.caret.map_or((0, 0), |c| c.pos)); 1 }
    fn ShowCaret(_h: Hwnd) -> i32 { st(|s| { if let Some(c) = &mut s.caret { c.shown += 1; } caret_dirty(s) }); 1 }
    fn HideCaret(_h: Hwnd) -> i32 { st(|s| { if let Some(c) = &mut s.caret { c.shown -= 1; } caret_dirty(s) }); 1 }
    fn GetCaretBlinkTime() -> u32 { BLINK as u32 }
}

pub const BLINK: u64 = 530;

#[derive(Clone, Copy)]
pub struct Caret {
    pub wnd: Hwnd,
    pub size: (i32, i32),
    pub pos: (i32, i32),
    shown: i32,
    pub on: bool,
    /// Quando è cambiato.
    pub at: u64,
}

/// Sposta i punti di `r` dentro `clip` (zona interna di `h`); quello che resta scoperto.
fn scroll(s: &mut State, h: Hwnd, r: Rect, clip: Rect, dx: i32, dy: i32, flags: u32) -> Region {
    let (o, vis) = region(s, h, flags);
    let (from, to) = (r.at(o.0, o.1), r.at(o.0 + dx, o.1 + dy));
    let mut v = vis.clone();
    v.clip(&clip.at(o.0, o.1));
    // Si copia solo da punti che si vedevano: gli altri vanno ridisegnati.
    let mut good = vis;
    good.clip(&from);
    good.shift(dx, dy);
    let good = v.and(&good);
    let mut left = v;
    left.clip(&from.or(&to));
    left.less(&good);
    let t = top(s, h);
    if let Some(w) = s.wnds.get_mut(t) {
        if let Some(f) = &w.surf {
            let f = f.surf();
            let p = crate::draw::Pen { s: f, clip: &good, rop: 13, org: (0, 0), keep: false };
            blit(&p, to, f, from, false, Mix::Rop(0xCC, &Ink::None));
        }
        w.dirty = w.dirty.or(&good.bounds());
    }
    left.shift(-o.0, -o.1);
    left
}
