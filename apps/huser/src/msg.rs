//! Messaggi: la coda di ogni thread, tastiera e mouse che diventano messaggi, timer, e `SendMessage` fra thread.
use crate::paint::{self, present};
use crate::wnd::*;
use crate::*;
use alloc::collections::VecDeque;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Msg {
    pub hwnd: Hwnd,
    pub msg: u32,
    pub w: usize,
    pub l: isize,
    pub time: u32,
    pub pt: (i32, i32),
    /// Riservato al sistema (`lPrivate`): di un tasto il carattere, i modificatori (24-26), se scende (27), e che viene da qui (31).
    pub own: u32,
}

/// Un tasto cambia: `own` è quello del suo messaggio.
fn strike(keys: &mut [u8; 256], vk: usize, own: u32) {
    let was = keys[vk];
    for (k, left, bit) in [(0x10, 0xA0, 24), (0x11, 0xA2, 25), (0x12, 0xA4, 26)] {
        if k != vk { keys[k] = if own >> bit & 1 != 0 { 0x80 } else { 0 }; }
        // La tastiera non dice quale dei due: quello di sinistra.
        keys[left] = keys[k];
    }
    keys[vk] = if own >> 27 & 1 == 0 { was & 1 } else { 0x80 | if was & 0x80 == 0 { (was ^ 1) & 1 } else { was & 1 } };
    if let Some(i) = [0x10, 0x11, 0x12].iter().position(|k| *k == vk) { keys[[0xA0, 0xA2, 0xA4][i]] = keys[vk]; }
}

/// Il messaggio è di chi l'ha chiesto: la tastiera, per lui, è a quel punto.
fn took(s: &mut State, m: Msg) -> Msg {
    if m.own >> 31 != 0 { strike(&mut s.keys, m.w & 255, m.own); }
    mine(s).last = m;
    m
}

struct Timer {
    wnd: Hwnd,
    id: usize,
    every: u64,
    at: u64,
    f: usize,
}

/// Un `SendMessage` di un altro thread, che aspetta la risposta.
struct Sent {
    m: Msg,
    wide: bool,
    done: AtomicU32,
    out: isize,
    /// L'evento di chi aspetta.
    back: usize,
}

pub struct Queue {
    tid: u32,
    /// L'evento che sveglia il thread: lo accendono gli altri thread e il sistema.
    pub wake: usize,
    posted: VecDeque<Msg>,
    raw: VecDeque<[i32; 6]>,
    sent: VecDeque<*mut Sent>,
    quit: Option<usize>,
    timers: Vec<Timer>,
    last: Msg,
    /// L'ultimo clic, per riconoscere il doppio: finestra, tasto, quando, dove.
    click: (Hwnd, u32, u64, (i32, i32)),
    /// Il programma sta già rispondendo a un `SendMessage` di un altro thread.
    extra: isize,
    /// Il gancio che si sta chiamando (`hook.rs`).
    pub hook: (usize, i32),
}

/// Misura dello schermo, com'è adesso.
pub fn screen() -> (i32, i32) {
    // SAFETY: domanda senza puntatori.
    let v = unsafe { HaikuWindow(0, 9, 0, 0) };
    ((v & 0xFFFF) as i32, (v >> 16 & 0xFFFF) as i32)
}

fn queue(s: &mut State, tid: u32) -> &mut Queue {
    let i = s.queues.iter().position(|q| q.tid == tid).unwrap_or_else(|| {
        // SAFETY: evento senza nome.
        let wake = unsafe { CreateEventW(0, 0, 0, 0) };
        s.queues.push(Queue { tid, wake, posted: VecDeque::new(), raw: VecDeque::new(), sent: VecDeque::new(), quit: None, timers: Vec::new(), last: Msg::default(), click: (0, 0, 0, (0, 0)), extra: 0, hook: (0, 0) });
        s.queues.len() - 1
    });
    &mut s.queues[i]
}

/// La coda di questo thread.
pub fn mine(s: &mut State) -> &mut Queue {
    // SAFETY: solo il numero del thread.
    queue(s, unsafe { GetCurrentThreadId() })
}

fn now() -> u64 {
    // SAFETY: solo l'ora.
    unsafe { GetTickCount64() }
}

// ---- Chiamare il programma ----

/// Chiama la procedura di `h` con testi larghi o stretti, come li vuole lei.
pub unsafe fn call(proc: usize, to_wide: bool, h: Hwnd, m: u32, w: usize, l: isize, wide: bool) -> isize {
    if proc == 0 {
        return 0;
    }
    let f: Proc = core::mem::transmute(proc);
    if to_wide == wide { f(h, m, w, l) } else if to_wide { crate::ansi::to_wide(f, h, m, w, l) } else { crate::ansi::to_narrow(f, h, m, w, l) }
}

pub unsafe fn send_as(h: Hwnd, m: u32, w: usize, l: isize, wide: bool) -> isize {
    let me = GetCurrentThreadId();
    let Some((proc, to_wide, tid)) = st(|s| s.wnds.get(h).map(|x| (x.proc, x.wide, x.tid))) else { return 0 };
    if tid == me {
        return call(proc, to_wide, h, m, w, l, wide);
    }
    hand(tid, Msg { hwnd: h, msg: m, w, l, ..Msg::default() }, wide)
}

/// Un'altra coda: si lascia il messaggio e si aspetta, rispondendo intanto a chi lo manda a noi.
unsafe fn hand(tid: u32, m: Msg, wide: bool) -> isize {
    let back = st(|s| mine(s).wake);
    let mut x = Sent { m, wide, done: AtomicU32::new(0), out: 0, back };
    let wake = st(|s| { let q = queue(s, tid); q.sent.push_back(&mut x); q.wake });
    SetEvent(wake);
    while x.done.load(Ordering::Acquire) == 0 {
        if !answer() {
            WaitForMultipleObjects(1, &back, 0, 100);
        }
    }
    // Gli eventi arrivati mentre si aspettava sono ancora in coda.
    SetEvent(back);
    x.out
}

/// Fa girare `f(x)` nel thread `tid`, e aspetta.
pub unsafe fn run_in(tid: u32, f: unsafe fn(usize), x: usize) {
    if tid == GetCurrentThreadId() { f(x) } else { hand(tid, Msg { msg: RUN, w: f as usize, l: x as isize, ..Msg::default() }, true); }
}
/// Il messaggio di `run_in`, che non è di nessuna finestra.
const RUN: u32 = 0x8000_0000;

pub unsafe fn send(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    send_as(h, m, w, l, true)
}

/// Risponde ai `SendMessage` degli altri thread. Vero se ce n'era uno.
unsafe fn answer() -> bool {
    let Some(x) = st(|s| mine(s).sent.pop_front()) else { return false };
    let (m, wide, back) = ((*x).m, (*x).wide, (*x).back);
    let out = if (m.hwnd, m.msg) == (0, RUN) {
        core::mem::transmute::<usize, unsafe fn(usize)>(m.w)(m.l as usize);
        0
    } else { send_as(m.hwnd, m.msg, m.w, m.l, wide) };
    (*x).out = out;
    // Da qui `x` può non esserci più.
    (*x).done.store(1, Ordering::Release);
    SetEvent(back);
    true
}

pub fn post(s: &mut State, tid: u32, m: Msg) {
    let pt = s.mouse;
    let q = queue(s, tid);
    if q.posted.len() < 10_000 {
        q.posted.push_back(Msg { time: now() as u32, pt, ..m });
    }
    // SAFETY: evento della coda.
    unsafe { SetEvent(q.wake) };
}

// ---- Tastiera e mouse ----

const fn xy(x: i32, y: i32) -> isize {
    ((y as u16 as u32) << 16 | x as u16 as u32) as isize
}

/// Bit dei tasti del mouse e di Maiusc e Ctrl che accompagnano i messaggi del mouse.
pub fn held(s: &State) -> usize {
    [(1, 1), (2, 2), (4, 0x10), (0x10, 4), (0x11, 8)].iter().filter(|(k, _)| s.down[*k] & 0x80 != 0).map(|x| x.1).sum()
}

/// La finestra più interna sotto un punto della superficie di `t`: accese, visibili, non trasparenti al mouse, e non
/// una di `skip`.
pub fn under(s: &State, t: Hwnd, x: i32, y: i32, skip: &[Hwnd]) -> Hwnd {
    let Some(w) = s.wnds.get(t) else { return t };
    let (o, c) = (paint::origin(s, t), w.client());
    let (x, y) = (x - o.0, y - o.1);
    if !Rect::size(c.w(), c.h()).has(x, y) {
        return t;
    }
    let hit = w.kids.iter().find(|&&k| !skip.contains(&k) && s.wnds.get(k).is_some_and(|k| k.style & (WS_VISIBLE | WS_DISABLED) == WS_VISIBLE && k.ex & 0x20 == 0 && k.r.has(x, y)));
    hit.map_or(t, |&k| under(s, k, x + o.0, y + o.1, skip))
}

/// Di chi è il punto (x, y) della superficie di `t` e che parte della finestra è, chiesto al programma: chi risponde
/// `HTTRANSPARENT` (-1) lo dà a quello che c'è sotto.
unsafe fn part(t: Hwnd, x: i32, y: i32) -> (Hwnd, isize) {
    let mut skip = Vec::new();
    loop {
        let (h, at) = st(|s| (under(s, t, x, y, &skip), s.wnds.get(t).map_or((0, 0), |w| (w.r.l + x, w.r.t + y))));
        let p = send(h, 0x84, 0, xy(at.0, at.1));
        if p != -1 || h == t {
            return (h, p);
        }
        skip.push(h);
    }
}

/// Chi si disegna il titolo da sé risponde a `WM_NCHITTEST` coi suoi tasti in alto a destra: la scrivania viene a sapere
/// da dove a dove ha qualcosa da premere, dove cominciano i tasti, quanto è alta la riga, e come si chiamano le sue schede
/// (`screen::Head`); così la barra resta una, la nostra. Si guarda quando la riga cambia; vero se ha chiesto qualcosa al
/// programma.
unsafe fn heads() -> bool {
    let me = GetCurrentThreadId();
    let v: Vec<(Hwnd, i32)> = st(|s| {
        let new = |w: &&mut wnd::Wnd| w.tid == me && w.open && (w.look || !w.asked && !w.dirty.empty() && w.dirty.t < 16) && w.style & 0xC0_0000 == 0xC0_0000;
        s.tops.clone().into_iter().filter_map(|t| s.wnds.get_mut(t).filter(new).map(|w| ((w.asked, w.look) = (true, false), (t, w.r.w())).1)).collect()
    });
    for &(t, w) in &v {
        let own = |x, y| matches!(part(t, x, y).1, 8 | 9 | 20 | 21);
        let high = if w > 100 && own(w - 16, 12) { (13..64).find(|&y| !own(w - 16, y)).unwrap_or(0) } else { 0 };
        let mut row = Vec::new();
        if high > 0 {
            let keys = (1..w - 16).rev().find(|&x| !own(x, 12)).map_or(0, |x| x + 1);
            let live: Vec<(i32, Hwnd)> = (0..keys).step_by(4).map(|x| (x, part(t, x, high / 2))).filter(|p| p.1 .1 == 1).map(|p| (p.0, p.1 .0)).collect();
            let (from, to) = (live.first().map_or(0, |p| p.0), live.last().map_or(0, |p| (p.0 + 4).min(keys)));
            // Tutto quello che si preme è un elenco di schede nostro: la scrivania le disegna coi loro nomi.
            let tabs = live.first().filter(|f| live.iter().all(|p| p.1 == f.1)).and_then(|f| Some((tabs::names(f.1)?, st(|s| paint::origin(s, f.1).0))));
            row.extend(alloc::format!("{from} {to} {keys} {high} {}", tabs.as_ref().map_or(0, |t| t.0 .1)).encode_utf16());
            for (name, x) in tabs.iter().flat_map(|t| t.0 .0.iter().map(|n| (&n.0, n.1 + t.1))) {
                row.extend(alloc::format!("\n{x} ").encode_utf16());
                row.extend(name.iter().map(|&c| if c < 32 { 32 } else { c }));
            }
        }
        if st(|s| s.wnds.get_mut(t).is_some_and(|w| w.row != row && { w.row.clone_from(&row); true })) {
            HaikuWindow(t as u32, 15, row.as_ptr() as usize, row.len());
        }
    }
    !v.is_empty()
}

/// Un evento del sistema diventa un messaggio, se ne esce uno.
unsafe fn event(e: [i32; 6]) -> Option<Msg> {
    let [kind, id, a, b, c, d] = e;
    let t = id as u32 as Hwnd;
    let pos = st(|s| s.wnds.get(t).map(|w| (w.r.l, w.r.t)))?;
    match kind {
        // Mouse: 1 mosso, 2 un tasto (`c`: quale, `d`: giù), 3 rotella (`c`: quanto, `d`: di lato).
        1..=3 => {
            let at = (pos.0 + a, pos.1 + b);
            let (h, cap) = st(|s| {
                s.mouse = at;
                if kind == 2 {
                    let k = [1, 2, 4][(c as usize).min(2)];
                    s.down[k] = if d != 0 { 0x80 | (s.down[k] ^ 1) & 1 } else { s.down[k] & 1 };
                    s.keys[k] = s.down[k];
                }
                (if s.capture != 0 { s.capture } else { under(s, t, a, b, &[]) }, s.capture != 0)
            });
            let held = st(|s| held(s));
            // Il programma sta portando qualcosa: ci pensa `DoDragDrop`.
            if st(|s| s.carrying) { return None; }
            // Il puntatore è uscito.
            if kind == 1 && !cap && (a < 0 || b < 0) {
                left(0);
                tips::moved(0, (0, 0));
                return None;
            }
            if kind == 3 {
                return Some(Msg { hwnd: h, msg: if d != 0 { 0x20E } else { 0x20A }, w: held | ((c as i16 as u16 as usize) << 16), l: xy(at.0, at.1), ..Msg::default() });
            }
            left(h);
            if !cap && ctl::style(t) & WS_DISABLED != 0 {
                return None;
            }
            let (h, part) = if cap { (h, 1) } else { part(t, a, b) };
            let down = kind == 2 && d != 0;
            let m = match (kind, c) { (1, _) => 0x200, (_, 0) => 0x202 - down as u32, (_, 1) => 0x205 - down as u32, _ => 0x208 - down as u32 };
            if down && !cap {
                let (root, act) = st(|s| (paint::top(s, h), s.active));
                if root != act && send(h, 0x21, root, part | (m as isize) << 16) & 0xFFFF < 3 {
                    activate(root, 2);
                }
                let mut p = h;
                while let Some(q) = st(|s| s.wnds.get(p).filter(|w| w.style & WS_CHILD != 0 && w.ex & 4 == 0).map(|w| w.parent)).filter(|&q| q != 0) {
                    let o = st(|s| paint::on_screen(s, q));
                    send(q, 0x210, m as usize, xy(at.0 - o.0, at.1 - o.1));
                    p = q;
                }
            }
            if !cap {
                send(h, 0x20, h, part & 0xFFFF | (m as isize) << 16);
            }
            let o = st(|s| paint::on_screen(s, h));
            tips::moved(if kind == 1 { h } else { 0 }, (at.0 - o.0, at.1 - o.1));
            // Fuori dalla zona interna: gli stessi messaggi, con la parte e le coordinate dello schermo.
            if part != 1 {
                return Some(Msg { hwnd: h, msg: m - 0x160, w: part as usize, l: xy(at.0, at.1), ..Msg::default() });
            }
            let o = st(|s| paint::on_screen(s, h));
            let (x, y) = (at.0 - o.0, at.1 - o.1);
            let double = down && st(|s| {
                let twice = s.wnds.get(h).and_then(|w| s.classes.get(w.class)).is_some_and(|c| c.style & 8 != 0);
                let q = mine(s);
                let hit = q.click.0 == h && q.click.1 == m && now() - q.click.2 < 500 && (q.click.3 .0 - x).abs() < 5 && (q.click.3 .1 - y).abs() < 5;
                q.click = if hit { (0, 0, 0, (0, 0)) } else { (h, m, now(), (x, y)) };
                hit && twice
            });
            Some(Msg { hwnd: h, msg: m + 2 * double as u32, w: held, l: xy(x, y), ..Msg::default() })
        }
        // Tasto: codice di Windows, carattere, giù o su, Maiusc 1 Ctrl 2 Alt 4.
        4 => {
            // Un carattere senza tasto suo arriva come `VK_PACKET`.
            let vk = if a & 255 == 0 && b != 0 { 0xE7 } else { (a & 255) as usize };
            let own = 1 << 31 | ((c != 0) as u32) << 27 | (d as u32 & 7) << 24 | if c != 0 { b as u32 & 0x1F_FFFF } else { 0 };
            let (focus, was) = st(|s| {
                let was = s.down[vk] & 0x80 != 0;
                strike(&mut s.down, vk, own);
                (s.focus, was)
            });
            let alt = d & 4 != 0 && d & 2 == 0;
            let h = if focus != 0 { focus } else { t };
            let sys = alt || vk == 0x79 || focus == 0;
            let m = match (c != 0, sys) { (true, false) => 0x100, (false, false) => 0x101, (true, true) => 0x104, _ => 0x105 };
            let l = 1 | (scan(vk) as isize) << 16 | (alt as isize) << 29 | if c == 0 { 3 << 30 } else { (was as isize) << 30 };
            Some(Msg { hwnd: h, msg: m, w: vk, l, own, ..Msg::default() })
        }
        // Detto prima che la finestra prendesse tutto lo schermo.
        5 | 9 if st(|s| s.wnds.get(t).is_some_and(|w| w.full)) => None,
        5 => {
            SetWindowPos(t, 0, 0, 0, a, b, 0x16);
            None
        }
        6 => Some(Msg { hwnd: t, msg: 0x112, w: 0xF060, ..Msg::default() }),
        7 => {
            // Ferma perché ha un dialogo aperto: va davanti quello. Qt non dice di chi è, ma l'ha già attivato.
            if a != 0 && ctl::style(t) & WS_DISABLED != 0 {
                let up = st(|s| s.tops.iter().copied().find(|&k| s.wnds.get(k).is_some_and(|w| w.owner == t && w.style & (WS_VISIBLE | WS_DISABLED) == WS_VISIBLE)).or(Some(s.active).filter(|&k| k != 0 && k != t)));
                if let Some(up) = up { HaikuWindow(up as u32, 4, 0, 0); }
                return None;
            }
            if a != 0 { activate(t, 1) } else if st(|s| s.active == t) { activate(0, 0) }
            None
        }
        // I menu, che mostra la scrivania.
        8 => menu::event(t, a as usize & 0xFFFF),
        9 => {
            SetWindowPos(t, 0, a, b, 0, 0, 0x15);
            None
        }
        10 => {
            st(|s| if s.file == Some(None) { s.file = Some(Some((a as usize, b as u32))); let who = s.asker; post(s, who, Msg::default()); });
            // Un messaggio vuoto: chi aspetta si sveglia.
            Some(Msg { hwnd: t, ..Msg::default() })
        }
        12 => drag::dropped(t, a, b),
        _ => None,
    }
}

/// Il puntatore ora è su `h`: chi voleva sapere quando usciva lo sa.
unsafe fn left(h: Hwnd) {
    let old = st(|s| if s.leave != 0 && s.leave != h { core::mem::take(&mut s.leave) } else { 0 });
    if old != 0 {
        let tid = st(|s| s.wnds.get(old).map(|w| w.tid));
        if let Some(tid) = tid {
            st(|s| post(s, tid, Msg { hwnd: old, msg: 0x2A3, ..Msg::default() }));
        }
    }
}

/// Codice fisico di un tasto, sulla tastiera di sempre: qualche programma lo guarda.
fn scan(vk: usize) -> u32 {
    const ROWS: [(&[u8], u32); 4] = [(b"1234567890", 2), (b"QWERTYUIOP", 16), (b"ASDFGHJKL", 30), (b"ZXCVBNM", 44)];
    let odd = [(8, 14), (9, 15), (13, 28), (27, 1), (32, 57), (0x10, 42), (0x11, 29), (0x12, 56), (0x25, 0x14B), (0x26, 0x148), (0x27, 0x14D), (0x28, 0x150), (0x2E, 0x153), (0x24, 0x147), (0x23, 0x14F), (0x21, 0x149), (0x22, 0x151), (0x2D, 0x152)];
    if (0x70..0x7A).contains(&vk) {
        return vk as u32 - 0x70 + 59;
    }
    ROWS.iter().find_map(|(r, from)| r.iter().position(|&c| c as usize == vk).map(|i| from + i as u32)).or_else(|| odd.iter().find(|o| o.0 == vk).map(|o| o.1)).unwrap_or(0)
}

// ---- Prendere un messaggio ----

/// Il prossimo evento dallo schermo, se ce n'è.
unsafe fn arrived() -> Option<[i32; 6]> {
    let mut e = [0; 6];
    while HaikuEvent(&mut e) != 0 {
        st(|s| {
            let q = mine(s);
            // Di tanti movimenti in fila conta l'ultimo.
            if e[0] == 1 && q.raw.back().is_some_and(|l| l[0] == 1 && l[1] == e[1]) {
                q.raw.pop_back();
            }
            q.raw.push_back(e)
        });
    }
    st(|s| mine(s).raw.pop_front())
}

/// Un messaggio che nessuno ha ancora chiesto, o di una finestra che un altro thread ha messo dentro a questa: va nella sua coda.
unsafe fn keep(m: Msg) {
    st(|s| {
        let tid = whose(s, &m);
        let q = &mut queue(s, tid).posted;
        if m.msg == 0x200 && q.back().is_some_and(|l| (l.msg, l.hwnd) == (m.msg, m.hwnd)) {
            q.pop_back();
        }
        post(s, tid, m)
    });
}
unsafe fn whose(s: &State, m: &Msg) -> u32 { s.wnds.get(m.hwnd).map_or_else(|| GetCurrentThreadId(), |w| w.tid) }

/// Il prossimo messaggio per questo thread, o `None` e fra quanto scatta il prossimo timer.
unsafe fn next(h: Hwnd, lo: u32, hi: u32, take: bool) -> Result<Msg, u32> {
    let fits = |m: &Msg, s: &State| (h == 0 || m.hwnd == h || h == usize::MAX && m.hwnd == 0 || inside(s, h, m.hwnd)) && ((lo | hi) == 0 || (lo..=hi).contains(&m.msg));
    let stamp = |s: &mut State, m: Msg| {
        let m = Msg { time: now() as u32, pt: s.mouse, ..m };
        if take { took(s, m) } else { m }
    };
    loop {
        while answer() {}
        if let Some(m) = st(|s| {
            let i = { let v: Vec<Msg> = mine(s).posted.iter().copied().collect(); v.iter().position(|m| fits(m, s)) }?;
            let m = mine(s).posted[i];
            if take {
                mine(s).posted.remove(i);
                took(s, m);
            }
            Some(m)
        }) {
            return Ok(m);
        }
        if let Some(e) = arrived() {
            if let Some(m) = event(e) {
                if take && st(|s| fits(&m, s) && whose(s, &m) == GetCurrentThreadId()) {
                    return Ok(st(|s| stamp(s, m)));
                }
                // Solo guardato, o non era per questo giro: resta in coda.
                keep(m);
            }
            continue;
        }
        if let Some(code) = st(|s| if take { mine(s).quit.take() } else { mine(s).quit }) {
            return Ok(st(|s| stamp(s, Msg { msg: 0x12, w: code, ..Msg::default() })));
        }
        if let Some(w) = st(|s| paint::next(s, GetCurrentThreadId())).filter(|&w| st(|s| fits(&Msg { hwnd: w, msg: 0xF, ..Msg::default() }, s))) {
            return Ok(st(|s| stamp(s, Msg { hwnd: w, msg: 0xF, ..Msg::default() })));
        }
        let t = now();
        let due = st(|s| {
            let v: Vec<Msg> = mine(s).timers.iter().map(|x| Msg { hwnd: x.wnd, msg: 0x113, w: x.id, l: if x.at <= t { x.f as isize } else { -1 }, ..Msg::default() }).collect();
            let i = v.iter().position(|m| m.l != -1 && fits(m, s))?;
            let x = &mut mine(s).timers[i];
            if take {
                x.at = t + x.every;
            }
            Some(stamp(s, v[i]))
        });
        if let Some(m) = due {
            return Ok(m);
        }
        if heads() {
            continue;
        }
        // Il cursore di testo lampeggia da solo.
        let wait = st(|s| {
            let mut wait = mine(s).timers.iter().map(|x| x.at - t.min(x.at)).min();
            if let Some(c) = &mut s.caret {
                if t - c.at >= paint::BLINK {
                    (c.on, c.at) = (!c.on, t);
                    paint::caret_dirty(s);
                }
                wait = Some(wait.unwrap_or(u64::MAX).min(paint::BLINK));
            }
            wait.map_or(!0, |w| w.clamp(1, 1 << 30) as u32)
        });
        present();
        return Err(wait);
    }
}

fn inside(s: &State, h: Hwnd, mut k: Hwnd) -> bool {
    while let Some(w) = s.wnds.get(k).filter(|_| h != 0) {
        k = w.parent;
        if k == h {
            return true;
        }
    }
    false
}

/// Un messaggio al programma: a 32 bit il suo posto finisce prima di `own`.
unsafe fn give(to: *mut Msg, m: &Msg) {
    core::ptr::copy_nonoverlapping((m as *const Msg).cast::<u8>(), to.cast(), if P == 4 { 28 } else { 48 });
}
pub unsafe fn get(out: *mut Msg, h: Hwnd, lo: u32, hi: u32) -> i32 {
    loop {
        match next(h, lo, hi, true) {
            Ok(mut m) => {
                if !hook::taken(&mut m) {
                    continue;
                }
                give(out, &m);
                return (m.msg != 0x12) as i32;
            }
            Err(ms) => {
                let e = st(|s| mine(s).wake);
                WaitForMultipleObjects(1, &e, 0, ms);
            }
        }
    }
}

/// Un giro di messaggi dentro a un controllo: una barra trascinata, un menu aperto. `f` riceve mouse e tastiera (gli
/// altri vanno per la loro strada, e `f` riceve `None`) e dice se si continua. Finisce anche se `h` perde il mouse.
pub unsafe fn modal(h: Hwnd, mut f: impl FnMut(Option<&Msg>) -> bool) {
    let mut m = Msg::default();
    while st(|s| s.capture == h) {
        if get(&mut m, 0, 0, 0) == 0 {
            return PostQuitMessage(m.w as i32);
        }
        let input = matches!(m.msg, 0xA0..=0xAD | 0x100..=0x109 | 0x200..=0x20E);
        if !input {
            dispatch(&m, true);
        }
        if !f(input.then_some(&m)) {
            return;
        }
    }
}

pub unsafe fn dispatch(m: *const Msg, wide: bool) -> isize {
    let m = *m;
    if m.msg == 0x113 && m.l != 0 {
        let f: unsafe extern "system" fn(Hwnd, u32, usize, u32) = core::mem::transmute(m.l);
        f(m.hwnd, m.msg, m.w, now() as u32);
        return 0;
    }
    if m.hwnd == 0 { 0 } else { send_as(m.hwnd, m.msg, m.w, m.l, wide) }
}

w! {
    fn GetMessageW(m: *mut Msg, h: Hwnd, lo: u32, hi: u32) -> i32 { get(m, h, lo, hi) }
    fn GetMessageA(m: *mut Msg, h: Hwnd, lo: u32, hi: u32) -> i32 { get(m, h, lo, hi) }
    fn PeekMessageW(m: *mut Msg, h: Hwnd, lo: u32, hi: u32, how: u32) -> i32 {
        while let Ok(mut x) = next(h, lo, hi, how & 1 != 0) {
            if how & 1 == 0 || hook::taken(&mut x) {
                give(m, &x);
                return 1;
            }
        }
        0
    }
    fn PeekMessageA(m: *mut Msg, h: Hwnd, lo: u32, hi: u32, how: u32) -> i32 { PeekMessageW(m, h, lo, hi, how) }
    fn DispatchMessageW(m: *const Msg) -> isize { dispatch(m, true) }
    fn DispatchMessageA(m: *const Msg) -> isize { dispatch(m, true) }
    fn TranslateMessage(m: *const Msg) -> i32 {
        let m = *m;
        if !matches!(m.msg, 0x100 | 0x104) {
            return matches!(m.msg, 0x101 | 0x105) as i32;
        }
        st(|s| {
            // Il carattere si scrive una volta sola, anche se il messaggio passa di qui due volte.
            let last = &mut mine(s).last;
            let c = if (last.msg, last.w) == (m.msg, m.w) { core::mem::replace(&mut last.own, 0) & 0x1F_FFFF } else { 0 };
            let mut u = [0; 2];
            let me = GetCurrentThreadId();
            for (i, c) in char::from_u32(c).filter(|&c| c != '\0').map_or(&mut [][..], |c| c.encode_utf16(&mut u)).iter().enumerate() {
                // Davanti a quello che c'è già: segue il suo tasto.
                let (pt, q) = (s.mouse, mine(s));
                q.posted.insert(i.min(q.posted.len()), Msg { hwnd: m.hwnd, msg: m.msg + 2, w: *c as usize, l: m.l, time: m.time, pt, own: 0 });
                SetEvent(queue(s, me).wake);
            }
        });
        1
    }
    fn PostMessageW(h: Hwnd, m: u32, w: usize, l: isize) -> i32 {
        st(|s| {
            let to: Vec<Hwnd> = if h == 0xFFFF { s.tops.clone() } else { Vec::from([h]) };
            for h in to {
                let tid = if h == 0 { GetCurrentThreadId() } else if let Some(w) = s.wnds.get(h) { w.tid } else { return 0 };
                post(s, tid, Msg { hwnd: h, msg: m, w, l, ..Msg::default() });
            }
            1
        })
    }
    fn PostMessageA(h: Hwnd, m: u32, w: usize, l: isize) -> i32 { PostMessageW(h, m, w, l) }
    fn PostThreadMessageW(tid: u32, m: u32, w: usize, l: isize) -> i32 { st(|s| post(s, tid, Msg { msg: m, w, l, ..Msg::default() })); 1 }
    fn PostThreadMessageA(tid: u32, m: u32, w: usize, l: isize) -> i32 { PostThreadMessageW(tid, m, w, l) }
    fn PostQuitMessage(code: i32) { st(|s| { let q = mine(s); q.quit = Some(code as u32 as usize); SetEvent(q.wake); }) }
    fn SendMessageW(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
        if h == 0xFFFF { st(|s| s.tops.clone()).into_iter().for_each(|t| { send(t, m, w, l); }); return 1; }
        send_as(h, m, w, l, true)
    }
    fn SendMessageA(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
        if h == 0xFFFF { return SendMessageW(h, m, w, l); }
        send_as(h, m, w, l, false)
    }
    fn SendNotifyMessageW(h: Hwnd, m: u32, w: usize, l: isize) -> i32 { SendMessageW(h, m, w, l); 1 }
    fn SendNotifyMessageA(h: Hwnd, m: u32, w: usize, l: isize) -> i32 { SendMessageA(h, m, w, l); 1 }
    fn SendMessageTimeoutW(h: Hwnd, m: u32, w: usize, l: isize, _f: u32, _ms: u32, out: *mut isize) -> isize { let r = SendMessageW(h, m, w, l); if !out.is_null() { *out = r; } 1 }
    fn SendMessageTimeoutA(h: Hwnd, m: u32, w: usize, l: isize, _f: u32, _ms: u32, out: *mut isize) -> isize { let r = SendMessageA(h, m, w, l); if !out.is_null() { *out = r; } 1 }
    fn ReplyMessage(_r: isize) -> i32 { 0 }
    fn InSendMessage() -> i32 { 0 }
    fn InSendMessageEx(_p: usize) -> u32 { 0 }
    fn WaitMessage() -> i32 {
        while let Err(ms) = next(0, 0, 0, false) {
            let e = st(|s| mine(s).wake);
            WaitForMultipleObjects(1, &e, 0, ms);
        }
        1
    }
    fn GetMessagePos() -> u32 { st(|s| { let p = mine(s).last.pt; xy(p.0, p.1) as u32 }) }
    fn GetMessageTime() -> i32 { st(|s| mine(s).last.time as i32) }
    fn GetMessageExtraInfo() -> isize { st(|s| mine(s).extra) }
    fn SetMessageExtraInfo(v: isize) -> isize { st(|s| core::mem::replace(&mut mine(s).extra, v)) }
    /// Che cosa aspetta in coda, un bit per genere: tasti 1, puntatore 2, suoi tasti 4, altri messaggi 8, timer 0x10, disegno 0x20.
    fn GetQueueStatus(f: u32) -> u32 {
        // Nessun messaggio ha questo numero: si raccoglie solo quello che è arrivato.
        let _ = next(0, !0, !0, false);
        let t = now();
        let v = st(|s| {
            let q = mine(s);
            let kinds = q.posted.iter().map(|m| match m.msg { 0x100..=0x109 => 1, 0xA0 | 0x200 => 2, 0xA1..=0xAD | 0x201..=0x20E => 4, _ => 8 });
            let v = kinds.fold(0, |a, b| a | b) | if q.quit.is_some() { 8 } else { 0 } | if q.timers.iter().any(|x| x.at <= t) { 0x10 } else { 0 };
            v | if paint::next(s, GetCurrentThreadId()).is_some() { 0x20 } else { 0 }
        });
        0x1_0001 * (v & f)
    }
    fn GetInputState() -> i32 { next(0, 0x100, 0x20E, false).is_ok() as i32 }
    fn MsgWaitForMultipleObjectsEx(n: u32, h: *const usize, ms: u32, _wake: u32, f: u32) -> u32 {
        let mut v: Vec<usize> = (0..n as usize).map(|i| *h.add(i)).collect();
        v.push(st(|s| mine(s).wake));
        let end = now() + ms as u64;
        loop {
            let left = match next(0, 0, 0, false) {
                Ok(_) => return n,
                Err(t) => t,
            };
            let ms = if ms == !0 { left } else { left.min((end - now().min(end)) as u32) };
            let r = WaitForMultipleObjects(n + 1, v.as_ptr(), (f & 1 != 0 && n > 0) as i32, ms);
            if r < n || r == 0x102 && now() >= end && ms != left || r > 0x102 {
                return r;
            }
        }
    }
    fn MsgWaitForMultipleObjects(n: u32, h: *const usize, all: i32, ms: u32, wake: u32) -> u32 { MsgWaitForMultipleObjectsEx(n, h, ms, wake, all as u32) }
    /// Quella di COM: aspetta le maniglie, e intanto risponde solo a chi manda messaggi e aspetta la risposta.
    fn CoWaitForMultipleHandles(f: u32, ms: u32, n: u32, h: *const usize, out: *mut u32) -> u32 {
        let mut v: Vec<usize> = (0..n as usize).map(|i| *h.add(i)).collect();
        v.push(st(|s| mine(s).wake));
        let end = now() + ms as u64;
        loop {
            while answer() {}
            let r = WaitForMultipleObjects(if f & 1 != 0 { n } else { n + 1 }, v.as_ptr(), (f & 1) as i32, if ms == !0 { ms } else { (end - now().min(end)) as u32 });
            match r {
                _ if r < n => { if !out.is_null() { *out = r; } return 0; }
                0x102 => return 0x8001_0115,
                _ if r > n => return 0x8007_0006,
                _ => {}
            }
        }
    }
    fn RegisterWindowMessageW(n: *const u16) -> u32 { 0xC000 + atom(units(n)) as u32 }
    fn RegisterWindowMessageA(n: *const u8) -> u32 { RegisterWindowMessageW(wide_ptr(n).as_ptr()) }

    // ---- Timer ----
    fn SetTimer(h: Hwnd, id: usize, ms: u32, f: usize) -> usize {
        st(|s| {
            let tid = s.wnds.get(h).map_or(GetCurrentThreadId(), |w| w.tid);
            let q = queue(s, tid);
            let id = if h == 0 && !q.timers.iter().any(|t| t.wnd == 0 && t.id == id) { q.timers.iter().map(|t| t.id).max().unwrap_or(0).max(0x7000) + 1 } else { id };
            let every = (ms as u64).clamp(10, 0x7FFF_FFFF);
            q.timers.retain(|t| (t.wnd, t.id) != (h, id));
            q.timers.push(Timer { wnd: h, id, every, at: now() + every, f });
            SetEvent(q.wake);
            if id == 0 { 1 } else { id }
        })
    }
    fn SetCoalescableTimer(h: Hwnd, id: usize, ms: u32, f: usize, _t: u32) -> usize { SetTimer(h, id, ms, f) }
    fn KillTimer(h: Hwnd, id: usize) -> i32 {
        st(|s| {
            let mut hit = false;
            for q in &mut s.queues {
                let n = q.timers.len();
                q.timers.retain(|t| (t.wnd, t.id) != (h, id));
                hit |= q.timers.len() != n;
            }
            hit as i32
        })
    }

    // ---- Stato ----
    /// Giù: 0xFF80, come Windows; c'è chi guarda il bit 7 e chi il segno.
    fn GetKeyState(k: i32) -> i16 { st(|s| (s.keys[k as usize & 255] & 0x81) as i8 as i16) }
    fn GetAsyncKeyState(k: i32) -> i16 { while let Some(e) = arrived() { if let Some(m) = event(e) { keep(m); } } st(|s| if s.down[k as usize & 255] & 0x80 != 0 { -0x8000 } else { 0 }) }
    fn GetKeyboardState(to: *mut u8) -> i32 { st(|s| core::ptr::copy_nonoverlapping(s.keys.as_ptr(), to, 256)); 1 }
    fn SetKeyboardState(_p: *const u8) -> i32 { 1 }
    fn MapVirtualKeyW(k: u32, how: u32) -> u32 {
        match how {
            0 | 4 => scan(k as usize) & 255,
            1 | 3 => (1..255).find(|&v| scan(v) & 255 == k & 255 && k != 0).unwrap_or(0) as u32,
            _ => if (0x30..=0x5A).contains(&k) || k < 0x21 { k } else { 0 },
        }
    }
    fn MapVirtualKeyA(k: u32, how: u32) -> u32 { MapVirtualKeyW(k, how) }
    fn MapVirtualKeyExW(k: u32, how: u32, _l: usize) -> u32 { MapVirtualKeyW(k, how) }
    fn GetKeyNameTextW(l: i32, to: *mut u16, n: i32) -> i32 {
        let k = MapVirtualKeyW(l as u32 >> 16 & 255, 1) as u8;
        let odd = [(8, "Backspace"), (9, "Tab"), (13, "Enter"), (27, "Esc"), (32, "Space"), (0x10, "Shift"), (0x11, "Ctrl"), (0x12, "Alt"), (0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down"), (0x2E, "Delete")];
        let t = odd.iter().find(|o| o.0 == k).map_or_else(|| if (0x70..0x7C).contains(&k) { alloc::format!("F{}", k - 0x6F) } else { (k as char).into() }, |o| o.1.into());
        copy(&t.encode_utf16().collect::<Vec<u16>>(), to, n.max(0) as usize) as i32
    }
    fn GetKeyboardLayout(_t: u32) -> usize { 0x0410_0410 }
    fn GetKeyboardType(k: i32) -> i32 { [4, 0, 12][(k as usize).min(2)] }
    fn ActivateKeyboardLayout(_l: usize, _f: u32) -> usize { 0x0410_0410 }
    fn VkKeyScanW(c: u16) -> i16 {
        match c {
            0x61..=0x7A => c as i16 - 32,
            0x41..=0x5A => c as i16 | 0x100,
            0x30..=0x39 | 0x20 | 0x0D | 8 | 9 | 27 => c as i16,
            _ => -1,
        }
    }
    /// Il carattere di un tasto: se è l'ultimo premuto lo sa la scrivania, per qualunque tastiera; di un altro, lettere e cifre.
    fn ToUnicodeEx(k: u32, scan: u32, keys: *const u8, to: *mut u16, n: i32, _how: u32, _l: usize) -> i32 {
        if scan & 0x8000 != 0 { return 0; } // un tasto che torna su non scrive
        let on = |i: usize| *keys.add(i) & 0x80 != 0;
        // Il tasto appena premuto scrive quello che ha detto la tastiera; con altri modificatori si prova a indovinare.
        let (now, same) = st(|s| (if mine(s).last.w as u32 == k { mine(s).last.own & 0x1F_FFFF } else { 0 }, (0x10..0x13).all(|i| on(i) == (s.keys[i] & 0x80 != 0))));
        let c = match k {
            _ if now != 0 && same => now,
            0x41..=0x5A if on(0x11) => k - 0x40,
            0x41..=0x5A => k + if on(0x10) != (*keys.add(0x14) & 1 != 0) { 0 } else { 32 },
            0x30..=0x39 | 0x20 | 0x0D | 8 | 9 | 27 if !on(0x11) => k,
            _ if now != 0 && !on(0x11) => now,
            _ => return 0,
        };
        let mut b = [0; 2];
        let v = char::from_u32(c).map_or(&[][..], |c| c.encode_utf16(&mut b));
        if v.len() as i32 > n { return 0; }
        core::ptr::copy_nonoverlapping(v.as_ptr(), to, v.len());
        v.len() as i32
    }
    fn ToUnicode(k: u32, scan: u32, keys: *const u8, to: *mut u16, n: i32, how: u32) -> i32 { ToUnicodeEx(k, scan, keys, to, n, how, 0) }
    /// Due byte al massimo: quello che in UTF-8 è più lungo non ci sta.
    fn ToAsciiEx(k: u32, scan: u32, keys: *const u8, to: *mut [u8; 2], how: u32, l: usize) -> i32 {
        let mut b = [0u16; 2];
        let n = ToUnicodeEx(k, scan, keys, b.as_mut_ptr(), 2, how, l);
        let v = narrow(&b[..n.max(0) as usize]);
        if v.len() > 2 { return 0; }
        v.iter().enumerate().for_each(|(i, c)| (*to)[i] = *c);
        v.len() as i32
    }
    fn ToAscii(k: u32, scan: u32, keys: *const u8, to: *mut [u8; 2], how: u32) -> i32 { ToAsciiEx(k, scan, keys, to, how, 0) }
    // Scrivere una lettera in più tempi (`imm32`) lo fa la scrivania: al programma arriva già intera.
    fn ImmGetContext(_h: Hwnd) -> usize { 0 }
    fn ImmReleaseContext(_h: Hwnd, _c: usize) -> i32 { 1 }
    fn ImmAssociateContext(_h: Hwnd, _c: usize) -> usize { 0 }
    fn ImmAssociateContextEx(_h: Hwnd, _c: usize, _f: u32) -> i32 { 1 }
    fn ImmGetCompositionStringW(_c: usize, _i: u32, _to: usize, _n: u32) -> i32 { 0 }
    fn ImmSetCompositionFontA(_c: usize, _f: usize) -> i32 { 0 }
    fn ImmSetCompositionFontW(_c: usize, _f: usize) -> i32 { 0 }
    fn ImmSetCompositionWindow(_c: usize, _f: usize) -> i32 { 0 }
    fn ImmSetCandidateWindow(_c: usize, _f: usize) -> i32 { 0 }
    fn ImmNotifyIME(_c: usize, _a: u32, _i: u32, _v: u32) -> i32 { 0 }
    fn ImmGetOpenStatus(_c: usize) -> i32 { 0 }
    fn ImmGetConversionStatus(_c: usize, a: *mut u32, b: *mut u32) -> i32 { if !a.is_null() { *a = 0; } if !b.is_null() { *b = 0; } 1 }
    fn ImmSetConversionStatus(_c: usize, _a: u32, _b: u32) -> i32 { 1 }
    fn ImmSetOpenStatus(_c: usize, _on: i32) -> i32 { 0 }
    fn ImmGetVirtualKey(_h: Hwnd) -> u32 { 0xE5 }
    fn ImmIsIME(_l: usize) -> i32 { 0 }
    fn ImmGetDefaultIMEWnd(_h: Hwnd) -> Hwnd { 0 }
    fn VkKeyScanA(c: u8) -> i16 { VkKeyScanW(c as u16) }
    fn GetDoubleClickTime() -> u32 { 500 }
}

/// Coda, timer e tutto quello che aspettava una finestra che non c'è più.
pub fn forget(s: &mut State, h: Hwnd) {
    for q in &mut s.queues {
        q.timers.retain(|t| t.wnd != h);
        q.posted.retain(|m| m.hwnd != h);
    }
}
