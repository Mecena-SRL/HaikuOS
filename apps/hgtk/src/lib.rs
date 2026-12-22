//! Quello che certe app Linux danno per scontato e qui non c'è. Si carica prima delle loro librerie (`LD_PRELOAD`, lo mette
//! `apps/officina`) e gira nella sandbox dell'app. I giochi SDL 2 stanno in `sdl.rs`.
//!
//! Molte app GTK 3 aprono e salvano con una finestra loro (`GtkFileChooserDialog`), che nella sandbox è vuota. Al suo
//! posto si chiede il file al sistema (`GtkFileChooserNative`, che passa da `cushion/src/dbus.rs`) e si risponde all'app
//! come se l'avesse scelto lì.
#![no_std]
#![allow(clippy::missing_safety_doc)]
use core::ffi::{c_char, c_int, c_void, CStr};
use core::mem::transmute;
use core::ptr::{null, null_mut};

type P = *mut c_void;
type S = *const c_char;
type G = unsafe extern "C" fn(P) -> P;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

extern "C" {
    fn dlopen(name: S, flags: c_int) -> P;
    fn dlsym(lib: P, name: S) -> P;
}

const GTK: &[&CStr] = &[c"libgtk-3.so.0", c"libgtk-4.so.1"];

/// La funzione vera, dalla prima di queste librerie che l'app ha caricato (le altre app passano di qui e basta).
unsafe fn vera(lib: &[&CStr], n: S) -> P {
    // RTLD_LAZY | RTLD_NOLOAD
    let g = lib.iter().map(|l| dlopen(l.as_ptr(), 5)).find(|g| !g.is_null());
    dlsym(g.unwrap_or(-1isize as P), n)
}

macro_rules! vere {
    ($m:ident $lib:expr; $(fn $n:ident($($a:ident: $t:ty),*) $(-> $r:ty)?;)*) => {
        /// Le funzioni vere.
        #[allow(non_snake_case, clippy::too_many_arguments)]
        mod $m {
            use super::*;
            $(pub unsafe fn $n($($a: $t),*) $(-> $r)? {
                let f: unsafe extern "C" fn($($t),*) $(-> $r)? = core::mem::transmute($crate::vera($lib, concat!(stringify!($n), "\0").as_ptr() as S));
                f($($a),*)
            })*
        }
    };
}

mod sdl;

vere! { gtk GTK;
    fn g_type_check_instance_is_a(o: P, t: usize) -> c_int;
    fn g_object_ref(o: P) -> P;
    fn g_object_unref(o: P);
    fn g_object_get_data(o: P, k: S) -> P;
    fn g_object_set_data_full(o: P, k: S, v: P, free: Option<unsafe extern "C" fn(P)>);
    fn g_signal_connect_data(o: P, s: S, f: P, d: P, free: P, flags: c_int) -> usize;
    fn g_signal_lookup(s: S, t: usize) -> u32;
    fn g_signal_handler_find(o: P, che: c_int, s: u32, det: u32, c: P, f: P, d: P) -> usize;
    fn g_signal_handler_disconnect(o: P, h: usize);
    fn g_idle_add(f: unsafe extern "C" fn(P) -> c_int, d: P) -> u32;
    fn g_free(p: P);
    fn g_slist_append(l: P, v: P) -> P;
    fn g_slist_free_full(l: P, f: unsafe extern "C" fn(P));
    fn g_file_get_path(f: P) -> P;
    fn gtk_file_chooser_dialog_get_type() -> usize;
    fn gtk_file_chooser_get_action(c: P) -> c_int;
    fn gtk_file_chooser_get_select_multiple(c: P) -> c_int;
    fn gtk_file_chooser_set_select_multiple(c: P, on: c_int);
    fn gtk_file_chooser_get_current_name(c: P) -> P;
    fn gtk_file_chooser_set_current_name(c: P, n: P);
    fn gtk_file_chooser_get_current_folder(c: P) -> P;
    fn gtk_file_chooser_set_current_folder(c: P, n: P) -> c_int;
    fn gtk_file_chooser_list_filters(c: P) -> *mut Lista;
    fn gtk_file_chooser_add_filter(c: P, f: P);
    fn gtk_file_chooser_get_filter(c: P) -> P;
    fn gtk_file_chooser_set_filter(c: P, f: P);
    fn gtk_file_chooser_get_file(c: P) -> P;
    fn gtk_file_chooser_get_files(c: P) -> P;
    fn gtk_file_chooser_get_filename(c: P) -> P;
    fn gtk_file_chooser_get_filenames(c: P) -> P;
    fn gtk_file_chooser_get_uri(c: P) -> P;
    fn gtk_file_chooser_get_uris(c: P) -> P;
    fn gtk_file_chooser_native_new(title: S, up: P, action: c_int, yes: S, no: S) -> P;
    fn gtk_native_dialog_run(n: P) -> c_int;
    fn gtk_native_dialog_show(n: P);
    fn gtk_window_get_title(w: P) -> S;
    fn gtk_window_get_transient_for(w: P) -> P;
    fn gtk_window_present(w: P);
    fn gtk_window_present_with_time(w: P, t: u32);
    fn gtk_widget_show(w: P);
    fn gtk_widget_show_all(w: P);
    fn gtk_dialog_get_widget_for_response(d: P, r: c_int) -> P;
    fn gtk_dialog_response(d: P, r: c_int);
    fn gtk_dialog_run(d: P) -> c_int;
}

#[repr(C)]
struct Lista {
    v: P,
    poi: *mut Lista,
}

/// Quello che ci segniamo su una finestra: i file scelti, e la nostra che sta chiedendo (1: sta per farlo).
const FILE: S = c"haiku-file".as_ptr();
const CHIEDE: S = c"haiku-chiede".as_ptr();
const NOSTRA: S = c"haiku-nostra".as_ptr();
const ACCEPT: c_int = -3;
const CANCEL: c_int = -6;

/// La risposta che l'app si aspetta per un sì, se `d` è una finestra che sceglie file.
unsafe fn si(d: P) -> Option<c_int> {
    if d.is_null() || dlopen(c"libgtk-3.so.0".as_ptr(), 5).is_null() || gtk::g_type_check_instance_is_a(d, gtk::gtk_file_chooser_dialog_get_type()) == 0 || gtk::gtk_file_chooser_get_action(d) > 2 {
        return None;
    }
    // ACCEPT, OK, YES, APPLY, o un numero dell'app.
    [ACCEPT, -5, -8, -10, 1, 0, 2].into_iter().find(|&r| !gtk::gtk_dialog_get_widget_for_response(d, r).is_null())
}

/// La finestra del sistema che chiede le stesse cose di `d`.
unsafe fn nostra(d: P) -> P {
    // Il primo ascoltatore di «response» è di GTK, e ferma un sì se nella finestra sua non è scelto niente.
    if gtk::g_object_get_data(d, NOSTRA).is_null() {
        let s = gtk::g_signal_lookup(c"response".as_ptr(), gtk::gtk_file_chooser_dialog_get_type());
        gtk::g_signal_handler_disconnect(d, gtk::g_signal_handler_find(d, 1, s, 0, null_mut(), null_mut(), null_mut()));
        gtk::g_object_set_data_full(d, NOSTRA, 1 as P, None);
    }
    let salva = gtk::gtk_file_chooser_get_action(d);
    let n = gtk::gtk_file_chooser_native_new(gtk::gtk_window_get_title(d), gtk::gtk_window_get_transient_for(d), salva, null(), null());
    gtk::gtk_file_chooser_set_select_multiple(n, gtk::gtk_file_chooser_get_select_multiple(d));
    let dir = gtk::gtk_file_chooser_get_current_folder(d);
    if !dir.is_null() {
        gtk::gtk_file_chooser_set_current_folder(n, dir);
        gtk::g_free(dir);
    }
    if salva == 1 {
        let nome = gtk::gtk_file_chooser_get_current_name(d);
        if !nome.is_null() {
            gtk::gtk_file_chooser_set_current_name(n, nome);
            gtk::g_free(nome);
        }
    }
    let mut l = gtk::gtk_file_chooser_list_filters(d);
    while let Some(x) = l.as_ref() {
        gtk::gtk_file_chooser_add_filter(n, x.v);
        l = x.poi;
    }
    let f = gtk::gtk_file_chooser_get_filter(d);
    if !f.is_null() {
        gtk::gtk_file_chooser_set_filter(n, f);
    }
    n
}

unsafe extern "C" fn libera(l: P) {
    gtk::g_slist_free_full(l, transmute::<P, unsafe extern "C" fn(P)>(vera(GTK, c"g_object_unref".as_ptr())));
}

/// La persona ha risposto `r` a `n`: i file scelti passano a `d`, e l'app sente la sua risposta.
unsafe extern "C" fn risposta(n: P, r: c_int, d: P) {
    let files = if r == ACCEPT { gtk::gtk_file_chooser_get_files(n) } else { null_mut() };
    gtk::g_object_set_data_full(d, FILE, files, Some(libera));
    let f = gtk::gtk_file_chooser_get_filter(n);
    if !files.is_null() && !f.is_null() {
        gtk::gtk_file_chooser_set_filter(d, f);
    }
    gtk::g_object_ref(d);
    let r = si(d).filter(|_| !files.is_null()).unwrap_or(CANCEL);
    gtk::g_object_set_data_full(d, CHIEDE, null_mut(), None);
    gtk::gtk_dialog_response(d, r);
    gtk::g_object_unref(d);
}

unsafe extern "C" fn avvia(d: P) -> c_int {
    // Nel frattempo l'app può aver chiamato `gtk_dialog_run`.
    if gtk::g_object_get_data(d, CHIEDE) as usize == 1 {
        let n = nostra(d);
        gtk::g_object_set_data_full(d, CHIEDE, n, Some(slega));
        gtk::g_signal_connect_data(n, c"response".as_ptr(), risposta as P, d, null_mut(), 0);
        gtk::gtk_native_dialog_show(n);
    }
    gtk::g_object_unref(d);
    0
}

unsafe extern "C" fn slega(o: P) {
    gtk::g_object_unref(o);
}

/// `d` sta per comparire: se sceglie file, compare la nostra.
unsafe fn al_posto(d: P) -> bool {
    let nostra = si(d).is_some();
    if nostra && gtk::g_object_get_data(d, CHIEDE).is_null() {
        gtk::g_object_set_data_full(d, CHIEDE, 1 as P, None);
        gtk::g_idle_add(avvia, gtk::g_object_ref(d));
    }
    nostra
}

#[no_mangle]
pub unsafe extern "C" fn gtk_dialog_run(d: P) -> c_int {
    let Some(si) = si(d) else { return gtk::gtk_dialog_run(d) };
    gtk::g_object_ref(d);
    let n = nostra(d);
    gtk::g_object_set_data_full(d, CHIEDE, n, Some(slega));
    let r = if gtk::gtk_native_dialog_run(gtk::g_object_ref(n)) == ACCEPT { ACCEPT } else { CANCEL };
    risposta(n, r, d);
    gtk::g_object_unref(n);
    let r = if gtk::g_object_get_data(d, FILE).is_null() { CANCEL } else { si };
    gtk::g_object_unref(d);
    r
}
#[no_mangle]
pub unsafe extern "C" fn gtk_widget_show(w: P) {
    if !al_posto(w) {
        gtk::gtk_widget_show(w);
    }
}
#[no_mangle]
pub unsafe extern "C" fn gtk_widget_show_all(w: P) {
    if !al_posto(w) {
        gtk::gtk_widget_show_all(w);
    }
}
#[no_mangle]
pub unsafe extern "C" fn gtk_window_present(w: P) {
    if !al_posto(w) {
        gtk::gtk_window_present(w);
    }
}
#[no_mangle]
pub unsafe extern "C" fn gtk_window_present_with_time(w: P, t: u32) {
    if !al_posto(w) {
        gtk::gtk_window_present_with_time(w, t);
    }
}

unsafe fn scelti(c: P) -> *mut Lista {
    gtk::g_object_get_data(c, FILE) as *mut Lista
}

/// `f` del primo file scelto; `None` se l'app non ha chiesto a noi.
unsafe fn uno(c: P, f: &CStr) -> Option<P> {
    let v = scelti(c).as_ref()?.v;
    Some(transmute::<P, G>(vera(GTK, f.as_ptr()))(v))
}
unsafe fn tutti(c: P, f: &CStr) -> Option<P> {
    let (mut l, mut o) = (scelti(c).as_ref()? as *const Lista, null_mut());
    while let Some(x) = l.as_ref() {
        o = gtk::g_slist_append(o, transmute::<P, G>(vera(GTK, f.as_ptr()))(x.v));
        l = x.poi;
    }
    Some(o)
}

macro_rules! scelta {
    ($($n:ident $quanti:ident $f:literal;)*) => {
        $(#[no_mangle] pub unsafe extern "C" fn $n(c: P) -> P {
            match $quanti(c, $f) {
                Some(v) => v,
                None => gtk::$n(c),
            }
        })*
    };
}

scelta! {
    gtk_file_chooser_get_file uno c"g_object_ref";
    gtk_file_chooser_get_files tutti c"g_object_ref";
    gtk_file_chooser_get_filename uno c"g_file_get_path";
    gtk_file_chooser_get_filenames tutti c"g_file_get_path";
    gtk_file_chooser_get_uri uno c"g_file_get_uri";
    gtk_file_chooser_get_uris tutti c"g_file_get_uri";
}

#[no_mangle]
pub unsafe extern "C" fn gtk_file_chooser_get_current_folder(c: P) -> P {
    let Some(d) = uno(c, c"g_file_get_parent").filter(|d| !d.is_null()) else { return gtk::gtk_file_chooser_get_current_folder(c) };
    let p = gtk::g_file_get_path(d);
    gtk::g_object_unref(d);
    p
}
