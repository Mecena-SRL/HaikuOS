//! Chi vuole sapere le cose prima degli altri (`SetWindowsHookEx`): finestre che nascono, vanno davanti o spariscono,
//! messaggi presi dalla coda, tasti e mouse. Vale per i thread di questo programma, mai per gli altri.
use crate::msg::{mine, Msg};
use crate::*;

pub const FILTER: i32 = -1;
const KEYS: i32 = 2;
const GET: i32 = 3;
pub const CBT: i32 = 5;
const MOUSE: i32 = 7;

pub struct Hook {
    n: usize,
    kind: i32,
    proc: usize,
    tid: u32,
}

/// Chiama il più nuovo di quel genere fra quelli nati prima di `n`, e dà la sua risposta; 0 se non ce n'è.
unsafe fn from(n: usize, kind: i32, code: i32, w: usize, l: isize) -> isize {
    let me = GetCurrentThreadId();
    let Some((f, old)) = st(|s| {
        let (n, f) = s.hooks.iter().rev().find(|x| x.n < n && x.kind == kind && x.tid == me).map(|x| (x.n, x.proc))?;
        Some((f, core::mem::replace(&mut mine(s).hook, (n, kind))))
    }) else { return 0 };
    let r = core::mem::transmute::<usize, unsafe extern "system" fn(i32, usize, isize) -> isize>(f)(code, w, l);
    st(|s| mine(s).hook = old);
    r
}
pub unsafe fn run(kind: i32, code: i32, w: usize, l: isize) -> isize {
    from(usize::MAX, kind, code, w, l)
}

/// Toglie quello con questa procedura (`UnhookWindowsHook`).
pub fn drop(kind: i32, f: usize) -> bool {
    st(|s| { let n = s.hooks.len(); s.hooks.retain(|x| (x.kind, x.proc) != (kind, f)); s.hooks.len() < n })
}

/// Un messaggio preso dalla coda. Falso se qualcuno se l'è tenuto.
pub unsafe fn taken(m: &mut Msg) -> bool {
    if st(|s| s.hooks.is_empty()) {
        return true;
    }
    run(GET, 0, 1, m as *mut Msg as isize);
    match m.msg {
        0x100 | 0x101 | 0x104 | 0x105 => run(KEYS, 0, m.w, m.l) == 0,
        0xA0..=0xAD | 0x200..=0x20E => {
            // `MOUSEHOOKSTRUCT`
            let x = C4(m.pt, m.hwnd, 1usize, 0usize);
            run(MOUSE, 0, m.msg as usize, &x as *const _ as isize) == 0
        }
        _ => true,
    }
}

w! {
    fn SetWindowsHookExW(kind: i32, f: usize, _inst: usize, tid: u32) -> usize {
        if !matches!(kind, FILTER | KEYS | GET | CBT | MOUSE) { SetLastError(1426); return 0; }
        st(|s| {
            let n = s.hooks.last().map_or(1, |x| x.n + 1);
            s.hooks.push(Hook { n, kind, proc: f, tid: if tid == 0 { GetCurrentThreadId() } else { tid } });
            n
        })
    }
    fn SetWindowsHookExA(kind: i32, f: usize, inst: usize, tid: u32) -> usize { SetWindowsHookExW(kind, f, inst, tid) }
    fn UnhookWindowsHookEx(n: usize) -> i32 { st(|s| { let i = s.hooks.iter().position(|x| x.n == n); i.map(|i| s.hooks.remove(i)).is_some() as i32 }) }
    fn CallNextHookEx(_n: usize, code: i32, w: usize, l: isize) -> isize { let (n, kind) = st(|s| mine(s).hook); from(n, kind, code, w, l) }
    fn CallMsgFilterW(m: *mut Msg, code: i32) -> i32 { (run(FILTER, code, 0, m as isize) != 0) as i32 }
    fn CallMsgFilterA(m: *mut Msg, code: i32) -> i32 { CallMsgFilterW(m, code) }
}
