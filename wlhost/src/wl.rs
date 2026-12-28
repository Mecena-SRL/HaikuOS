//! Le funzioni `wl_*`: ciò che il driver chiede al suo sistema (timer, eventi, ricezione).

use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::{addr_of_mut, null_mut};

type Fn0 = unsafe extern "C" fn(*mut c_void);

/// Funzioni del driver che le `wl_*` richiamano, e il suo stato.
struct Driver {
    wlc: *mut c_void,
    reset: Option<Fn0>,
    init: Option<Fn0>,
    intrson: Option<Fn0>,
    intrsoff: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
    intrsrestore: Option<unsafe extern "C" fn(*mut c_void, u32)>,
}

static mut DRIVER: Driver = Driver { wlc: null_mut(), reset: None, init: None, intrson: None, intrsoff: None, intrsrestore: None };

/// Da chiamare dopo `wlc_attach`, con il suo risultato e i simboli del driver caricato.
///
/// # Safety
/// `symbol` deve dare indirizzi del driver caricato ed eseguibile.
pub unsafe fn bind(wlc: *mut c_void, symbol: impl Fn(&str) -> Option<u64>) {
    unsafe fn f<T: Copy>(a: Option<u64>) -> Option<T> {
        a.map(|a| core::mem::transmute_copy(&(a as usize)))
    }
    *addr_of_mut!(DRIVER) = Driver {
        wlc,
        reset: f(symbol("wlc_reset")),
        init: f(symbol("wlc_init")),
        intrson: f(symbol("wlc_intrson")),
        intrsoff: f(symbol("wlc_intrsoff")),
        intrsrestore: f(symbol("wlc_intrsrestore")),
    };
}

unsafe fn driver() -> &'static Driver {
    &*core::ptr::addr_of!(DRIVER)
}

unsafe fn call(f: Option<Fn0>) {
    let wlc = driver().wlc;
    if let (Some(f), false) = (f, wlc.is_null()) {
        f(wlc);
    }
}

unsafe extern "C" fn wl_reset(_: *mut c_void) -> u32 {
    call(driver().reset);
    0
}
unsafe extern "C" fn wl_init(wl: *mut c_void) {
    wl_reset(wl);
    call(driver().init);
}
unsafe extern "C" fn wl_intrson(_: *mut c_void) {
    call(driver().intrson);
}
unsafe extern "C" fn wl_intrsoff(_: *mut c_void) -> u32 {
    let d = driver();
    match d.intrsoff {
        Some(f) if !d.wlc.is_null() => f(d.wlc),
        _ => 0,
    }
}
unsafe extern "C" fn wl_intrsrestore(_: *mut c_void, mask: u32) {
    let d = driver();
    if let (Some(f), false) = (d.intrsrestore, d.wlc.is_null()) {
        f(d.wlc, mask);
    }
}

// --- timer ---

struct Timer {
    f: unsafe extern "C" fn(*mut c_void),
    arg: *mut c_void,
    /// 0 = fermo.
    at: u64,
    period: u64,
    alive: bool,
}

static mut TIMERS: Vec<Timer> = Vec::new();
static mut NOW_MS: u64 = 0;

unsafe fn timers() -> &'static mut Vec<Timer> {
    &mut *addr_of_mut!(TIMERS)
}

/// I timer sono numeri (da 1), non puntatori: un numero sbagliato non tocca memoria.
unsafe fn timer(t: usize) -> Option<&'static mut Timer> {
    timers().get_mut(t.wrapping_sub(1)).filter(|t| t.alive)
}

unsafe extern "C" fn wl_init_timer(_: *mut c_void, f: unsafe extern "C" fn(*mut c_void), arg: *mut c_void, _: *const u8) -> usize {
    let t = Timer { f, arg, at: 0, period: 0, alive: true };
    let all = timers();
    match all.iter().position(|t| !t.alive) {
        Some(i) => {
            all[i] = t;
            i + 1
        }
        None => {
            all.push(t);
            all.len()
        }
    }
}
unsafe extern "C" fn wl_free_timer(_: *mut c_void, t: usize) {
    if let Some(t) = timer(t) {
        t.alive = false;
    }
}
unsafe extern "C" fn wl_add_timer(_: *mut c_void, t: usize, ms: u32, periodic: i32) {
    let now = NOW_MS;
    if let Some(t) = timer(t) {
        t.at = now + ms.max(1) as u64;
        t.period = if periodic != 0 { ms.max(1) as u64 } else { 0 };
    }
}
unsafe extern "C" fn wl_del_timer(_: *mut c_void, t: usize) -> bool {
    timer(t).is_some_and(|t| core::mem::take(&mut t.at) != 0)
}

/// Fa scattare i timer scaduti; il chiamante la richiama spesso col tempo in millisecondi.
///
/// # Safety
/// Il driver deve essere ancora caricato.
pub unsafe fn run_timers(now_ms: u64) {
    NOW_MS = now_ms;
    for i in 0..timers().len() {
        let t = &mut timers()[i];
        if t.alive && t.at != 0 && t.at <= now_ms {
            t.at = if t.period != 0 { now_ms + t.period } else { 0 };
            let (f, arg) = (t.f, t.arg);
            f(arg);
        }
    }
}

// --- rete ed eventi: per ora senza nessuno che ascolti ---

unsafe extern "C" fn yes() -> u32 {
    1
}
unsafe extern "C" fn nothing() -> u32 {
    0
}
unsafe extern "C" fn wl_ifname(_: *mut c_void, _: *mut c_void) -> *const u8 {
    b"wl0\0".as_ptr()
}
unsafe extern "C" fn wl_pcie_bar1(_: *mut c_void, addr: *mut *mut u8) -> u32 {
    if !addr.is_null() {
        *addr = null_mut();
    }
    0
}

pub(crate) fn func(name: &str) -> Option<u64> {
    macro_rules! table {
        ($($f:ident)*, $($n:literal => $g:ident,)*) => {
            match name {
                $(stringify!($f) => Some($f as *const () as u64),)*
                $($n => Some($g as *const () as u64),)*
                _ => None,
            }
        };
    }
    table!(
        wl_reset wl_init wl_intrson wl_intrsoff wl_intrsrestore wl_init_timer wl_free_timer wl_add_timer
        wl_del_timer wl_ifname wl_pcie_bar1,
        "wl_alloc_dma_resources" => yes,
        "wl_up" => nothing,
        "wl_down" => nothing,
        "wl_dump_ver" => nothing,
        "wl_event" => nothing,
        "wl_event_sync" => nothing,
        "wl_monitor" => nothing,
        "wl_set_monitor" => nothing,
        "wl_sendup" => nothing,
        "wl_txflowcontrol" => nothing,
        "wl_osl_pcie_rc" => nothing,
    )
}
