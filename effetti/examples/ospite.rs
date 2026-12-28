//! Un programma piccolo che apre la finestra di un effetto mentre ci passa del suono, e tira «Quanto» come una
//! mano: serve a vederla dal vero su ogni sistema (`prova.sh`). `ospite compressore 5` la tiene cinque secondi;
//! `ospite compressore 5 66,20` prima preme anche lì.
use clap_sys::{audio_buffer::*, events::*, ext::gui::*, ext::timer_support::*, factory::plugin_factory::*, host::*, id::*, process::*, version::CLAP_VERSION};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use std::cell::RefCell;
use std::time::{Duration, Instant};

thread_local!(static DETTI: RefCell<Vec<(u16, f64)>> = const { RefCell::new(Vec::new()) });

unsafe extern "C" fn segna(_: *const clap_output_events, h: *const clap_event_header) -> bool {
    let v = if (*h).type_ == CLAP_EVENT_PARAM_VALUE { (*(h as *const clap_event_param_value)).value } else { 0.0 };
    DETTI.with_borrow_mut(|d| d.push(((*h).type_, v)));
    true
}
unsafe extern "C" fn sveglia(_: *const clap_host, _: u32, id: *mut clap_id) -> bool {
    *id = 7;
    true
}
unsafe extern "C" fn basta(_: *const clap_host, _: clap_id) -> bool {
    true
}
unsafe extern "C" fn parte(_: *const clap_host, id: *const c_char) -> *const c_void {
    static T: clap_host_timer_support = clap_host_timer_support { register_timer: Some(sveglia), unregister_timer: Some(basta) };
    if CStr::from_ptr(id) == CLAP_EXT_TIMER_SUPPORT { &raw const T as _ } else { null() }
}
unsafe extern "C" fn nulla(_: *const clap_host) {}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let quale = std::ffi::CString::new(format!("os.haiku.{}", a.get(1).map_or("equalizzatore", |s| s))).unwrap();
    let durata = Duration::from_secs_f64(a.get(2).and_then(|s| s.parse().ok()).unwrap_or(5.0));
    let host = clap_host { clap_version: CLAP_VERSION, host_data: null_mut(), name: c"ospite".as_ptr(), vendor: c"".as_ptr(), url: c"".as_ptr(), version: c"1".as_ptr(), get_extension: Some(parte), request_restart: Some(nulla), request_process: Some(nulla), request_callback: Some(nulla) };
    unsafe {
        let f = diapason::clap_entry.get_factory.unwrap()(CLAP_PLUGIN_FACTORY_ID.as_ptr()) as *const clap_plugin_factory;
        let p = (*f).create_plugin.unwrap()(f, &host, quale.as_ptr());
        assert!(!p.is_null(), "che effetto è?");
        assert!((*p).init.unwrap()(p) && (*p).activate.unwrap()(p, 48_000.0, 1, 4096));
        let g = &*((*p).get_extension.unwrap()(p, CLAP_EXT_GUI.as_ptr()) as *const clap_plugin_gui);
        let (mut api, mut libera, mut w, mut h) = (null(), false, 0, 0);
        g.get_preferred_api.unwrap()(p, &mut api, &mut libera);
        assert!(g.create.unwrap()(p, api, false));
        let mut casa = sistema::Casa::nuova();
        #[cfg(not(target_os = "macos"))]
        g.set_scale.unwrap()(p, casa.scala);
        assert!(g.get_size.unwrap()(p, &mut w, &mut h));
        casa.apri(w as i32, h as i32);
        assert!(g.set_parent.unwrap()(p, &clap_window { api, specific: casa.vetro() }) && g.show.unwrap()(p));
        let (via, mut t, mut tirato, mut seme) = (Instant::now(), 0u64, 0, 1u32);
        while via.elapsed() < durata {
            casa.gira();
            if let Some(o) = ((*p).get_extension.unwrap()(p, CLAP_EXT_TIMER_SUPPORT.as_ptr()) as *const clap_plugin_timer_support).as_ref() {
                o.on_timer.unwrap()(p, 7);
            }
            // Una batteria povera: un colpo di rumore ogni mezzo secondo che si spegne.
            while (t as f64) < via.elapsed().as_secs_f64() * 48_000.0 {
                let mut x: Vec<f32> = (0..480).map(|i| {
                    seme = seme.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let q = ((t + i) % 24_000) as f32 / 24_000.0;
                    (seme as f32 / u32::MAX as f32 - 0.5) * 1.4 * (-6.0 * q).exp()
                }).collect();
                let mut c = [x.as_mut_ptr(); 2];
                let b = clap_audio_buffer { data32: c.as_mut_ptr(), data64: null_mut(), channel_count: 2, latency: 0, constant_mask: 0 };
                let mut o = b;
                let fuori = clap_output_events { ctx: null_mut(), try_push: Some(segna) };
                (*p).process.unwrap()(p, &clap_process { steady_time: -1, frames_count: 480, transport: null(), audio_inputs: &b, audio_outputs: &mut o, audio_inputs_count: 1, audio_outputs_count: 1, in_events: null(), out_events: &fuori });
                t += 480;
            }
            // Premere su «Quanto», spostarsi un po', lasciare.
            let prima = a.iter().skip(3).filter_map(|p| p.split_once(',')).filter_map(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
            let passi: Vec<(i32, i32, u8)> = prima.flat_map(|(x, y)| [(x, y, 0), (x, y, 2)]).chain([(288, 460, 0), (300, 455, 1), (296, 460, 1), (296, 460, 2)]).collect();
            if via.elapsed() > durata / 3 && tirato < passi.len() {
                casa.mano(passi[tirato].0, passi[tirato].1, passi[tirato].2);
                tirato += 1;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        g.destroy.unwrap()(p);
        (*p).deactivate.unwrap()(p);
        (*p).destroy.unwrap()(p);
    }
    let d = DETTI.take();
    println!("{d:?}");
    assert!(d.first().is_some_and(|e| e.0 == CLAP_EVENT_PARAM_GESTURE_BEGIN) && d.last().is_some_and(|e| e.0 == CLAP_EVENT_PARAM_GESTURE_END), "la mano non arriva");
    assert!(d.iter().rev().find(|e| e.0 == CLAP_EVENT_PARAM_VALUE).is_some_and(|e| (30.0..80.0).contains(&e.1)), "arriva nel posto sbagliato");
}

#[cfg(target_os = "linux")]
mod sistema {
    use super::*;
    use x11rb::{connection::Connection, protocol::xproto::*, rust_connection::RustConnection};
    pub struct Casa {
        c: RustConnection,
        w: u32,
        pub scala: f64,
    }
    impl Casa {
        pub fn nuova() -> Casa {
            let (c, _) = x11rb::connect(None).unwrap();
            let w = c.generate_id().unwrap();
            Casa { c, w, scala: std::env::var("SCALA").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0) }
        }
        pub fn apri(&mut self, w: i32, h: i32) {
            let s = &self.c.setup().roots[0];
            self.c.create_window(0, self.w, s.root, 0, 0, w as u16, h as u16, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap().check().unwrap();
            self.c.map_window(self.w).unwrap().check().unwrap();
        }
        pub fn vetro(&self) -> clap_window_handle {
            clap_window_handle { x11: self.w as _ }
        }
        pub fn gira(&mut self) {}
        pub fn mano(&mut self, x: i32, y: i32, che: u8) {
            let k = |v: i32| (v as f64 * self.scala) as i16;
            let figlia = self.c.query_tree(self.w).unwrap().reply().unwrap().children[0];
            let tipo = [BUTTON_PRESS_EVENT, MOTION_NOTIFY_EVENT, BUTTON_RELEASE_EVENT][che as usize];
            let e = ButtonPressEvent { response_type: tipo, detail: (che != 1) as u8, sequence: 0, time: 0, root: 0, event: figlia, child: 0, root_x: 0, root_y: 0, event_x: k(x), event_y: k(y), state: KeyButMask::default(), same_screen: true };
            self.c.send_event(false, figlia, EventMask::NO_EVENT, e).unwrap();
            self.c.flush().unwrap();
        }
    }
}

#[cfg(windows)]
mod sistema {
    use super::*;
    use windows_sys::Win32::{Foundation::*, UI::HiDpi::*, UI::WindowsAndMessaging::*};
    pub struct Casa {
        w: HWND,
        pub scala: f64,
    }
    fn parola(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    impl Casa {
        pub fn nuova() -> Casa {
            unsafe {
                SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                Casa { w: null_mut(), scala: GetDpiForSystem() as f64 / 96.0 }
            }
        }
        pub fn apri(&mut self, w: i32, h: i32) {
            unsafe {
                self.w = CreateWindowExW(WS_EX_TOPMOST, parola("STATIC").as_ptr(), parola("Prova").as_ptr(), WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN, 0, 0, w, h, null_mut(), null_mut(), null_mut(), null());
            }
            assert!(!self.w.is_null());
        }
        pub fn vetro(&self) -> clap_window_handle {
            clap_window_handle { win32: self.w as _ }
        }
        pub fn gira(&mut self) {
            unsafe {
                let mut m: MSG = core::mem::zeroed();
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            }
        }
        pub fn mano(&mut self, x: i32, y: i32, che: u8) {
            let k = |v: i32| (v as f64 * self.scala) as i32 as isize;
            unsafe { PostMessageW(GetWindow(self.w, GW_CHILD), [WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_LBUTTONUP][che as usize], 0, k(y) << 16 | k(x)) };
        }
    }
}

#[cfg(target_os = "macos")]
mod sistema {
    use super::*;
    use objc2::encode::{Encode, Encoding};
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Punto(f64, f64);
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Lati(f64, f64);
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Quadro(Punto, Lati);
    unsafe impl Encode for Punto {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl Encode for Lati {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl Encode for Quadro {
        const ENCODING: Encoding = Encoding::Struct("CGRect", &[Punto::ENCODING, Lati::ENCODING]);
    }
    type Id = *mut AnyObject;
    pub struct Casa {
        app: Id,
        w: Id,
        h: i32,
    }
    impl Casa {
        pub fn nuova() -> Casa {
            unsafe {
                let app: Id = msg_send![class!(NSApplication), sharedApplication];
                let _: bool = { let b: Bool = msg_send![app, setActivationPolicy: 0isize]; b.as_bool() };
                let _: () = msg_send![app, finishLaunching];
                let _: () = msg_send![app, activateIgnoringOtherApps: Bool::YES];
                Casa { app, w: null_mut(), h: 0 }
            }
        }
        pub fn apri(&mut self, w: i32, h: i32) {
            unsafe {
                let f: Id = msg_send![class!(NSWindow), alloc];
                self.w = msg_send![f, initWithContentRect: Quadro(Punto(80.0, 160.0), Lati(w as f64, h as f64)), styleMask: 1usize, backing: 2usize, defer: Bool::NO];
                let _: () = msg_send![self.w, makeKeyAndOrderFront: null_mut::<AnyObject>()];
                let _: () = msg_send![self.w, setLevel: 3isize];
            }
            self.h = h;
        }
        pub fn vetro(&self) -> clap_window_handle {
            let v: Id = unsafe { msg_send![self.w, contentView] };
            clap_window_handle { cocoa: v as _ }
        }
        pub fn gira(&mut self) {
            unsafe {
                loop {
                    let ora: Id = msg_send![class!(NSDate), dateWithTimeIntervalSinceNow: 0.005f64];
                    let modo: Id = msg_send![class!(NSString), stringWithUTF8String: c"kCFRunLoopDefaultMode".as_ptr()];
                    let e: Id = msg_send![self.app, nextEventMatchingMask: usize::MAX, untilDate: ora, inMode: modo, dequeue: Bool::YES];
                    if e.is_null() {
                        break;
                    }
                    let _: () = msg_send![self.app, sendEvent: e];
                }
            }
        }
        pub fn mano(&mut self, x: i32, y: i32, che: u8) {
            unsafe {
                let n: isize = msg_send![self.w, windowNumber];
                // Giù, tira, su; sul Mac si conta dal basso.
                let e: Id = msg_send![class!(NSEvent), mouseEventWithType: [1usize, 6, 2][che as usize], location: Punto(x as f64, (self.h - y) as f64), modifierFlags: 0usize, timestamp: 0.0f64, windowNumber: n, context: null_mut::<AnyObject>(), eventNumber: 0isize, clickCount: 1isize, pressure: 1.0f32];
                let _: () = msg_send![self.w, sendEvent: e];
            }
        }
    }
}
