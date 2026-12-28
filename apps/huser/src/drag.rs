//! Trascinare: i file che la persona lascia su una finestra (`WM_DROPFILES`, `IDropTarget`), e quello che un programma porta da
//! una parte all'altra delle sue finestre (`DoDragDrop`). Fuori dal programma non esce niente.
use crate::com::Alien;
use crate::msg::{held, run_in, under, Msg};
use crate::wnd::*;
use crate::*;

/// Chi riceve quello che si lascia su `wnd`: si chiama nel thread che l'ha detto.
#[derive(Clone, PartialEq)]
pub struct Target { wnd: Hwnd, tid: u32, it: Alien }

const FILES: u32 = 15;
/// La finestra vuole `WM_DROPFILES`.
const ACCEPTS: u32 = 0x10;
/// Lasciato; la persona ci ha ripensato; il puntatore lo sceglie Windows.
const DROPPED: u32 = 0x0004_0100;
const CANCELLED: u32 = 0x0004_0101;
const USUAL: u32 = 0x0004_0102;

/// Una chiamata a `IDropTarget`: quale (3 entra, 4 si muove, 5 esce, 6 lascia), con che cosa, che tasti, dove, e che cosa si
/// può fare; in `how` torna che cosa si farà.
struct Step<'a> { to: &'a Target, what: usize, d: *mut *const usize, keys: u32, at: (i32, i32), how: u32 }

unsafe fn step(p: usize) {
    let s = &mut *(p as *mut Step);
    let (t, at) = (s.to.it.0, s.at.0 as u32 as u64 | (s.at.1 as u32 as u64) << 32);
    let r = match s.what {
        4 => call!(t, 4, (s.keys => u32, at => u64, &mut s.how => *mut u32) -> i32),
        5 => call!(t, 5, () -> i32),
        n => call!(t, n, (s.d => *mut *const usize, s.keys => u32, at => u64, &mut s.how => *mut u32) -> i32),
    };
    if r < 0 { s.how = 0; }
}
unsafe fn tell(to: &Target, what: usize, d: *mut *const usize, keys: u32, at: (i32, i32), how: u32) -> u32 {
    let mut s = Step { to, what, d, keys, at, how };
    run_in(to.tid, step, &mut s as *mut _ as usize);
    s.how
}

/// Chi riceve quello che si lascia nel punto (x, y) della superficie di `t`: la finestra più interna che lo vuole, o quella
/// che si accontenta di un messaggio.
fn whom(s: &State, t: Hwnd, x: i32, y: i32) -> Option<Result<Target, Hwnd>> {
    let mut h = under(s, t, x, y, &[]);
    loop {
        let w = s.wnds.get(h).filter(|w| w.style & WS_DISABLED == 0)?;
        if let Some(x) = s.targets.iter().find(|x| x.wnd == h) { return Some(Ok(x.clone())); }
        if w.ex & ACCEPTS != 0 { return Some(Err(h)); }
        h = w.parent;
    }
}

/// Dice alla scrivania se sulla finestra che contiene `h` si possono lasciare dei file.
pub unsafe fn known(h: Hwnd) {
    let (t, on) = st(|s| {
        let t = paint::top(s, h);
        (t, s.targets.iter().map(|x| x.wnd).chain(s.wnds.iter().filter(|w| w.1.ex & ACCEPTS != 0).map(|w| w.0)).any(|k| paint::top(s, k) == t))
    });
    HaikuWindow(t as u32, 17, on as usize, 0);
}

/// La persona ha lasciato dei file nel punto (x, y) della superficie di `t`.
pub unsafe fn dropped(t: Hwnd, x: i32, y: i32) -> Option<Msg> {
    let mut v = alloc::vec![0u16; HaikuWindow(t as u32, 18, &raw const t as usize, 0)];
    HaikuWindow(t as u32, 18, v.as_mut_ptr() as usize, v.len());
    v.iter_mut().for_each(|c| if *c == 10 { *c = 0 });
    let (to, at) = st(|s| (whom(s, t, x, y), s.wnds.get(t).map_or((0, 0), |w| (w.r.l + x, w.r.t + y))));
    // `DROPFILES`: dove cominciano i nomi, il punto, e se le lettere sono larghe.
    let o = if let Some(Err(h)) = to { st(|s| paint::on_screen(s, h)) } else { (0, 0) };
    let head = [20, at.0 - o.0, at.1 - o.1, 0, 1].into_iter().flat_map(|n: i32| [n as u16, (n >> 16) as u16]);
    // I nomi finiscono già con uno zero, e la fila con un altro: 7-Zip non ne vuole di più.
    let v: Vec<u16> = head.chain(v).chain([0]).collect();
    match to? {
        Err(h) => Some(Msg { hwnd: h, msg: 0x233, w: clip::block(&v), ..Msg::default() }),
        Ok(to) => {
            let d = board::holding(FILES, v);
            let d = d.at() as *mut *const usize;
            tell(&to, 3, d, 1, at, 5);
            let _old = st(|s| s.landing.replace(Landing { to, d: Alien::hold(d), at, left: 100 }));
            msg::SetTimer(0, 0, 15, land as usize);
            None
        }
    }
}

/// Dei file lasciati nel punto `at`, finché chi li riceve non li vuole: Chrome lo chiede a un altro processo, e per qualche
/// giro dice di no.
pub struct Landing { to: Target, d: Alien, at: (i32, i32), left: u32 }

unsafe extern "system" fn land(_h: Hwnd, _m: u32, id: usize, _t: u32) {
    let Some(mut l) = st(|s| s.landing.take()) else { msg::KillTimer(0, id); return };
    // Copiarli o usarli dove sono: spostarli no.
    let will = tell(&l.to, 4, l.d.0, 1, l.at, 5);
    l.left -= 1;
    if will == 0 && l.left > 0 { return st(|s| s.landing = Some(l)); }
    msg::KillTimer(0, id);
    if will != 0 { tell(&l.to, 6, l.d.0, 0, l.at, 5) } else { tell(&l.to, 5, l.d.0, 0, l.at, 0) };
}

/// Il nome `i` di quelli lasciati, coi suoi pezzi larghi; o quanti sono.
unsafe fn name(d: usize, i: u32) -> Result<Vec<u16>, u32> {
    let (mut p, wide) = (d + *(d as *const u32) as usize, *((d + 16) as *const u32) != 0);
    for n in 0.. {
        let (t, after) = comdlg::text(p, wide);
        if t.is_empty() { return Err(n); }
        if n == i { return Ok(t); }
        p = after;
    }
    Err(0)
}

w! {
    fn DragAcceptFiles(h: Hwnd, on: i32) { st(|s| if let Some(w) = s.wnds.get_mut(h) { w.ex = if on != 0 { w.ex | ACCEPTS } else { w.ex & !ACCEPTS }; }); known(h); }
    fn DragQueryFileW(d: usize, i: u32, o: *mut u16, n: u32) -> u32 {
        match name(d, i) { Ok(t) if o.is_null() => t.len() as u32, Ok(t) => copy(&t, o, n as usize) as u32, Err(n) => if i == !0 { n } else { 0 } }
    }
    fn DragQueryFileA(d: usize, i: u32, o: *mut u8, n: u32) -> u32 {
        match name(d, i) { Ok(t) if o.is_null() => narrow(&t).len() as u32, Ok(t) => copy(&narrow(&t), o, n as usize) as u32, Err(n) => if i == !0 { n } else { 0 } }
    }
    fn DragQueryPoint(d: usize, p: *mut (i32, i32)) -> i32 { *p = *((d + 4) as *const (i32, i32)); 1 }
    fn DragFinish(d: usize) { clip::GlobalFree(d as *mut u8); }
    fn RegisterDragDrop(h: Hwnd, t: *mut *const usize) -> u32 {
        if IsWindow(h) == 0 { return 0x8004_0102; }
        if st(|s| s.targets.iter().any(|x| x.wnd == h)) { return 0x8004_0101; }
        let t = Target { wnd: h, tid: GetCurrentThreadId(), it: Alien::hold(t) };
        st(|s| s.targets.push(t));
        known(h);
        0
    }
    fn RevokeDragDrop(h: Hwnd) -> u32 {
        // Lasciarlo andare chiama il programma: fuori dallo stato.
        let Some(_old) = st(|s| s.targets.iter().position(|x| x.wnd == h).map(|i| s.targets.remove(i))) else { return 0x8004_0100 };
        known(h);
        0
    }
    /// Si muove il mouse col tasto giù, o lo si lascia dov'è?
    fn DragDetect(h: Hwnd, _p: u64) -> i32 {
        let (from, mut out) = (st(|s| s.mouse), 0);
        SetCapture(h);
        msg::modal(h, |m| {
            let at = st(|s| s.mouse);
            out = ((at.0 - from.0).abs().max((at.1 - from.1).abs()) > 4) as i32;
            out == 0 && !m.is_some_and(|m| m.msg == 0x202 || m.msg == 0x100 && m.w == 27)
        });
        ReleaseCapture();
        out
    }
    /// Porta `d` finché `src` non dice che è lasciato o che non se ne fa niente. Il mouse, intanto, non arriva a nessuno.
    fn DoDragDrop(d: *mut *const usize, src: *mut *const usize, may: u32, how: *mut u32) -> u32 {
        *how = 0;
        ReleaseCapture();
        let wake = st(|s| { s.carrying = true; msg::mine(s).wake });
        let (mut on, mut was, mut will, mut esc) = (None::<Target>, ((0, 0), 0), 0, false);
        let end = loop {
            let mut m = Msg::default();
            while msg::PeekMessageW(&mut m, 0, 0, 0, 1) != 0 {
                match m.msg {
                    0x12 => { msg::PostQuitMessage(m.w as i32); esc = true; break }
                    0x100..=0x109 => esc |= m.w == 27,
                    0xA0..=0xAD | 0x200..=0x20E => {}
                    _ => { msg::dispatch(&m, true); }
                }
            }
            let (to, at, keys) = st(|s| {
                let (x, y) = s.mouse;
                let top = s.tops.iter().find_map(|&t| s.wnds.get(t).filter(|w| w.open && w.ex & 0x20 == 0 && w.r.has(x, y)).map(|w| (t, x - w.r.l, y - w.r.t)));
                (top.and_then(|(t, x, y)| whom(s, t, x, y)?.ok()), (x, y), held(s) as u32)
            });
            let go = call!(src, 3, (esc as i32 => i32, keys => u32) -> u32);
            if to != on {
                if let Some(o) = &on { tell(o, 5, d, keys, at, 0); }
                will = to.as_ref().map_or(0, |t| tell(t, 3, d, keys, at, may));
                on = to;
            } else if let Some(o) = on.as_ref().filter(|_| was != (at, keys)) {
                will = tell(o, 4, d, keys, at, may);
            }
            was = (at, keys);
            will &= may;
            if go != 0 {
                match &on {
                    Some(o) if go == DROPPED && will != 0 => *how = tell(o, 6, d, keys, at, may),
                    Some(o) => { tell(o, 5, d, keys, at, 0); }
                    None => {}
                }
                break go;
            }
            if call!(src, 4, (will => u32) -> u32) == USUAL { SetCursor(res::LoadCursorW(0, if will == 0 { 32648 } else { 32512 })); }
            WaitForMultipleObjects(1, &wake, 0, 15);
        };
        st(|s| s.carrying = false);
        if end == DROPPED { DROPPED } else { CANCELLED }
    }
}
/// La finestra `h` non c'è più, e chi riceveva per lei forse nemmeno: non gli si dice niente.
pub fn gone(s: &mut State, h: Hwnd) {
    while let Some(i) = s.targets.iter().position(|x| x.wnd == h) { core::mem::forget(s.targets.remove(i)); }
}
