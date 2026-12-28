//! Il vetro su cui il plugin dipinge, dentro la finestra del programma che lo ospita: una vista di macOS, una
//! finestra di Windows o una di X11. Ognuno sa solo mostrare dei pixel, dire quanto è grande e dove è la mano.
use crate::plugin::io;
use crate::vista::{Tocco, Vista, APERTA, MASSIMA, MINIMA, PASSO_MS};
use clap_sys::{ext::gui::*, plugin::clap_plugin};
use core::ffi::{c_char, c_void, CStr};

#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod sistema;
#[cfg(windows)]
#[path = "windows.rs"]
mod sistema;
#[cfg(not(any(windows, target_os = "macos")))]
#[path = "x11.rs"]
mod sistema;
use sistema::{Vetro, API, PUNTI};

pub struct Aperta {
    vista: Vista,
    vetro: Option<Vetro>,
    /// La rotella girata che non fa ancora uno scatto.
    resto: f64,
    #[cfg(not(any(windows, target_os = "macos")))]
    sveglia: Option<clap_sys::id::clap_id>,
}

unsafe fn aperta<'a>(p: *const clap_plugin) -> Option<&'a mut Aperta> {
    (*io(p).aperta.get()).as_mut()
}

/// Trenta volte al secondo.
unsafe fn passo(p: *const clap_plugin) {
    let Some(a) = aperta(p) else { return };
    let Some(v) = &mut a.vetro else { return };
    let (misura, scala) = v.misura();
    a.vista.grande(misura, scala);
    for t in v.tocchi() {
        a.vista.tocco(io(p), t);
    }
    if a.vista.passo(io(p)) || v.scoperto() {
        v.mostra(&a.vista.px, a.vista.misura);
    }
}

#[allow(dead_code)]
unsafe fn tocco(p: *const clap_plugin, t: Tocco) {
    if let Some(a) = aperta(p) {
        a.vista.tocco(io(p), t);
    }
}

/// La rotella in scatti, anche a pezzetti come quella di un trackpad; positiva verso chi la gira.
#[allow(dead_code)]
unsafe fn rotella(p: *const clap_plugin, d: f64) {
    let Some(a) = aperta(p) else { return };
    a.resto += d;
    let n = a.resto.trunc();
    a.resto -= n;
    for _ in 0..n.abs().min(8.0) as i32 {
        a.vista.tocco(io(p), Tocco::Rotella(n.signum() as i32));
    }
}

pub fn parte(id: &CStr) -> *const c_void {
    static GUI: clap_plugin_gui = clap_plugin_gui {
        is_api_supported: Some(adatta),
        get_preferred_api: Some(preferita),
        create: Some(crea),
        destroy: Some(distruggi),
        set_scale: Some(scala),
        get_size: Some(misura),
        can_resize: Some(si_allarga),
        get_resize_hints: Some(come_si_allarga),
        adjust_size: Some(aggiusta),
        set_size: Some(allarga),
        set_parent: Some(dentro),
        set_transient: Some(sopra),
        suggest_title: Some(titolo),
        show: Some(mostra),
        hide: Some(nascondi),
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    if id == clap_sys::ext::timer_support::CLAP_EXT_TIMER_SUPPORT {
        unsafe extern "C" fn suona(p: *const clap_plugin, _: clap_sys::id::clap_id) {
            passo(p);
        }
        static T: clap_sys::ext::timer_support::clap_plugin_timer_support = clap_sys::ext::timer_support::clap_plugin_timer_support { on_timer: Some(suona) };
        return &raw const T as _;
    }
    if id == CLAP_EXT_GUI { &raw const GUI as _ } else { core::ptr::null() }
}

pub unsafe fn chiudi(p: *const clap_plugin) {
    let Some(a) = (*io(p).aperta.get()).take() else { return };
    #[cfg(not(any(windows, target_os = "macos")))]
    if let (Some(s), Some(h)) = (a.sveglia, io(p).parte::<clap_sys::ext::timer_support::clap_host_timer_support>(clap_sys::ext::timer_support::CLAP_EXT_TIMER_SUPPORT)) {
        h.unregister_timer.map(|f| f(io(p).host, s));
    }
    drop(a);
}

unsafe extern "C" fn adatta(_: *const clap_plugin, api: *const c_char, libera: bool) -> bool {
    !libera && !api.is_null() && CStr::from_ptr(api) == API
}
unsafe extern "C" fn preferita(_: *const clap_plugin, api: *mut *const c_char, libera: *mut bool) -> bool {
    (*api, *libera) = (API.as_ptr(), false);
    true
}
unsafe extern "C" fn crea(p: *const clap_plugin, api: *const c_char, libera: bool) -> bool {
    if !adatta(p, api, libera) {
        return false;
    }
    chiudi(p);
    // Su X11 il tempo lo batte il programma: senza, la finestra resterebbe ferma.
    #[cfg(not(any(windows, target_os = "macos")))]
    let sveglia = {
        let mut id = 0;
        let h = io(p).parte::<clap_sys::ext::timer_support::clap_host_timer_support>(clap_sys::ext::timer_support::CLAP_EXT_TIMER_SUPPORT);
        if !h.and_then(|h| h.register_timer).is_some_and(|f| f(io(p).host, PASSO_MS, &mut id)) {
            return false;
        }
        Some(id)
    };
    *io(p).aperta.get() = Some(Aperta {
        vista: Vista::nuova(io(p), 1.0),
        vetro: None,
        resto: 0.0,
        #[cfg(not(any(windows, target_os = "macos")))]
        sveglia,
    });
    true
}
unsafe extern "C" fn distruggi(p: *const clap_plugin) {
    chiudi(p);
}
unsafe extern "C" fn scala(p: *const clap_plugin, s: f64) -> bool {
    let Some(a) = aperta(p).filter(|_| !PUNTI && (0.5..=8.0).contains(&s)) else { return false };
    let (w, h) = a.vista.misura;
    let k = s / a.vista.scala;
    a.vista.grande(((w as f64 * k).round() as i32, (h as f64 * k).round() as i32), s);
    true
}
/// Quanto è grande, nell'unità del sistema: punti sul Mac, pixel altrove.
unsafe extern "C" fn misura(p: *const clap_plugin, w: *mut u32, h: *mut u32) -> bool {
    let Some(a) = aperta(p) else { return false };
    let k = if PUNTI { a.vista.scala } else { 1.0 };
    (*w, *h) = ((a.vista.misura.0 as f64 / k).round() as u32, (a.vista.misura.1 as f64 / k).round() as u32);
    true
}
unsafe extern "C" fn si_allarga(_: *const clap_plugin) -> bool {
    true
}
unsafe extern "C" fn come_si_allarga(_: *const clap_plugin, h: *mut clap_gui_resize_hints) -> bool {
    *h = clap_gui_resize_hints { can_resize_horizontally: true, can_resize_vertically: true, preserve_aspect_ratio: false, aspect_ratio_width: APERTA.0 as u32, aspect_ratio_height: APERTA.1 as u32 };
    true
}
unsafe extern "C" fn aggiusta(p: *const clap_plugin, w: *mut u32, h: *mut u32) -> bool {
    let k = aperta(p).map_or(1.0, |a| if PUNTI { 1.0 } else { a.vista.scala });
    let fra = |v: u32, a: i32, b: i32| (v as f64).clamp(a as f64 * k, b as f64 * k).round() as u32;
    (*w, *h) = (fra(*w, MINIMA.0, MASSIMA.0), fra(*h, MINIMA.1, MASSIMA.1));
    true
}
unsafe extern "C" fn allarga(p: *const clap_plugin, w: u32, h: u32) -> bool {
    let Some(a) = aperta(p) else { return false };
    let (mut w, mut h) = (w, h);
    aggiusta(p, &mut w, &mut h);
    let k = if PUNTI { a.vista.scala } else { 1.0 };
    a.vista.grande(((w as f64 * k).round() as i32, (h as f64 * k).round() as i32), a.vista.scala);
    if let Some(v) = &mut a.vetro {
        v.grande(w as i32, h as i32);
    }
    true
}
unsafe extern "C" fn dentro(p: *const clap_plugin, w: *const clap_window) -> bool {
    let (mut l, mut a) = (0, 0);
    if w.is_null() || !misura(p, &mut l, &mut a) {
        return false;
    }
    let Some(ap) = aperta(p) else { return false };
    ap.vetro = Vetro::nuovo(&(*w).specific, p, (l as i32, a as i32), ap.vista.scala);
    let si = ap.vetro.is_some();
    passo(p);
    si
}
unsafe extern "C" fn sopra(_: *const clap_plugin, _: *const clap_window) -> bool {
    false
}
unsafe extern "C" fn titolo(_: *const clap_plugin, _: *const c_char) {}
unsafe extern "C" fn mostra(p: *const clap_plugin) -> bool {
    aperta(p).and_then(|a| a.vetro.as_ref()).map(|v| v.vedi(true)).is_some()
}
unsafe extern "C" fn nascondi(p: *const clap_plugin) -> bool {
    aperta(p).and_then(|a| a.vetro.as_ref()).map(|v| v.vedi(false)).is_some()
}
