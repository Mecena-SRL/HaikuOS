//! macOS: una vista con un'immagine sola, e un orologio che batte anche mentre si tira col mouse.
use super::{passo, rotella, tocco, Tocco, PASSO_MS};
use clap_sys::{ext::gui::*, plugin::clap_plugin};
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};
use objc2::encode::{Encode, Encoding};
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::{class, msg_send, sel};
use std::sync::OnceLock;

pub const API: &CStr = CLAP_WINDOW_API_COCOA;
pub const PUNTI: bool = true;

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

type Cosa = *const c_void;
#[repr(C)]
struct Contesto(isize, *mut c_void, Cosa, Cosa, Cosa);

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopCommonModes: Cosa;
    fn CFRelease(c: Cosa);
    fn CFDataCreate(a: Cosa, b: *const u8, n: isize) -> Cosa;
    fn CFAbsoluteTimeGetCurrent() -> f64;
    fn CFRunLoopGetMain() -> Cosa;
    fn CFRunLoopAddTimer(l: Cosa, t: Cosa, m: Cosa);
    fn CFRunLoopTimerInvalidate(t: Cosa);
    fn CFRunLoopTimerCreate(a: Cosa, quando: f64, ogni: f64, f: usize, o: isize, che: unsafe extern "C" fn(Cosa, *mut c_void), c: *const Contesto) -> Cosa;
}
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    static kCGColorSpaceSRGB: Cosa;
    fn CGColorSpaceCreateWithName(n: Cosa) -> Cosa;
    fn CGDataProviderCreateWithCFData(d: Cosa) -> Cosa;
    fn CGImageCreate(w: usize, h: usize, bit: usize, pixel: usize, riga: usize, colori: Cosa, come: u32, d: Cosa, decode: Cosa, liscia: bool, scopo: i32) -> Cosa;
}
#[link(name = "AppKit", kind = "framework")]
#[link(name = "QuartzCore", kind = "framework")]
extern "C" {}

pub struct Vetro {
    v: *mut AnyObject,
    strato: *mut AnyObject,
    colori: Cosa,
    orologio: Cosa,
}

const CHI: &CStr = c"chi";

fn chi(v: &AnyObject) -> *const clap_plugin {
    let i = v.class().instance_variable(CHI);
    i.map_or(null(), |i| unsafe { *i.load::<*mut c_void>(v) as _ })
}
fn metti_chi(v: *mut AnyObject, p: *const clap_plugin) {
    unsafe {
        if let Some(i) = (*v).class().instance_variable(CHI) {
            *i.load_mut::<*mut c_void>(&mut *v) = p as _;
        }
    }
}

unsafe fn scala(v: *const AnyObject) -> f64 {
    let f: *mut AnyObject = msg_send![v, window];
    if f.is_null() { 2.0 } else { msg_send![f, backingScaleFactor] }
}

/// Dove è la mano, in pixel dall'alto.
unsafe fn dove(v: &AnyObject, e: *mut AnyObject) -> (i32, i32) {
    let q: Punto = msg_send![e, locationInWindow];
    let q: Punto = msg_send![v, convertPoint: q, fromView: null_mut::<AnyObject>()];
    let b: Quadro = msg_send![v, bounds];
    let k = scala(v);
    ((q.0 * k) as i32, ((b.1 .1 - q.1) * k) as i32)
}

unsafe fn fai(v: &AnyObject, t: Tocco) {
    let p = chi(v);
    if !p.is_null() {
        tocco(p, t);
    }
}
extern "C" fn passa(v: &AnyObject, _: Sel, e: *mut AnyObject) {
    unsafe {
        let (x, y) = dove(v, e);
        fai(v, Tocco::Passa(x, y));
    }
}
extern "C" fn giu(v: &AnyObject, _: Sel, e: *mut AnyObject) {
    unsafe {
        let (x, y) = dove(v, e);
        fai(v, Tocco::Giu(x, y));
    }
}
extern "C" fn su(v: &AnyObject, _: Sel, _: *mut AnyObject) {
    unsafe { fai(v, Tocco::Su) };
}
extern "C" fn via(v: &AnyObject, _: Sel, _: *mut AnyObject) {
    unsafe { fai(v, Tocco::Via) };
}
extern "C" fn gira(v: &AnyObject, _: Sel, e: *mut AnyObject) {
    unsafe {
        let d: f64 = msg_send![e, scrollingDeltaY];
        let fine: Bool = msg_send![e, hasPreciseScrollingDeltas];
        let p = chi(v);
        if !p.is_null() {
            rotella(p, if fine.as_bool() { -d / 12.0 } else { -d.signum() * (d != 0.0) as u8 as f64 });
        }
    }
}
extern "C" fn subito(_: &AnyObject, _: Sel, _: *mut AnyObject) -> Bool {
    Bool::YES
}
extern "C" fn non_sposta(_: &AnyObject, _: Sel) -> Bool {
    Bool::NO
}

fn classe() -> &'static AnyClass {
    static C: OnceLock<&'static AnyClass> = OnceLock::new();
    C.get_or_init(|| {
        // Nello stesso programma possono vivere più copie di questo file: ognuna ha la sua classe.
        let nome = std::ffi::CString::new(format!("HaikuVetro{:p}", &C)).unwrap_or_default();
        let Some(mut b) = ClassBuilder::new(&nome, class!(NSView)) else { return class!(NSView) };
        b.add_ivar::<*mut c_void>(CHI);
        unsafe {
            b.add_method(sel!(mouseMoved:), passa as extern "C" fn(_, _, _));
            b.add_method(sel!(mouseDragged:), passa as extern "C" fn(_, _, _));
            b.add_method(sel!(mouseDown:), giu as extern "C" fn(_, _, _));
            b.add_method(sel!(mouseUp:), su as extern "C" fn(_, _, _));
            b.add_method(sel!(mouseExited:), via as extern "C" fn(_, _, _));
            b.add_method(sel!(scrollWheel:), gira as extern "C" fn(_, _, _));
            b.add_method(sel!(acceptsFirstMouse:), subito as extern "C" fn(_, _, _) -> _);
            b.add_method(sel!(mouseDownCanMoveWindow), non_sposta as extern "C" fn(_, _) -> _);
        }
        b.register()
    })
}

unsafe extern "C" fn batte(_: Cosa, p: *mut c_void) {
    passo(p as _);
}

impl Vetro {
    pub unsafe fn nuovo(sotto: &clap_window_handle, p: *const clap_plugin, (w, h): (i32, i32), _: f64) -> Option<Vetro> {
        let v: *mut AnyObject = msg_send![classe(), alloc];
        let v: *mut AnyObject = msg_send![v, initWithFrame: Quadro(Punto(0.0, 0.0), Lati(w as f64, h as f64))];
        if v.is_null() {
            return None;
        }
        metti_chi(v, p);
        let strato: *mut AnyObject = msg_send![class!(CALayer), layer];
        let _: () = msg_send![v, setLayer: strato];
        let _: () = msg_send![v, setWantsLayer: Bool::YES];
        // Dentro e fuori, in moto, sempre, tutta la vista.
        let zona: *mut AnyObject = msg_send![class!(NSTrackingArea), alloc];
        let zona: *mut AnyObject = msg_send![zona, initWithRect: Quadro(Punto(0.0, 0.0), Lati(0.0, 0.0)), options: 0x283usize, owner: v, userInfo: null_mut::<AnyObject>()];
        let _: () = msg_send![v, addTrackingArea: zona];
        CFRelease(zona as _);
        let _: () = msg_send![sotto.cocoa as *mut AnyObject, addSubview: v];
        let ogni = PASSO_MS as f64 / 1000.0;
        let orologio = CFRunLoopTimerCreate(null(), CFAbsoluteTimeGetCurrent() + ogni, ogni, 0, 0, batte, &Contesto(0, p as _, null(), null(), null()));
        CFRunLoopAddTimer(CFRunLoopGetMain(), orologio, kCFRunLoopCommonModes);
        Some(Vetro { v, strato, colori: CGColorSpaceCreateWithName(kCGColorSpaceSRGB), orologio })
    }
    pub fn misura(&self) -> ((i32, i32), f64) {
        unsafe {
            let (b, k): (Quadro, f64) = (msg_send![self.v, bounds], scala(self.v));
            (((b.1 .0 * k).round() as i32, (b.1 .1 * k).round() as i32), k)
        }
    }
    pub fn grande(&mut self, w: i32, h: i32) {
        unsafe { msg_send![self.v, setFrameSize: Lati(w as f64, h as f64)] }
    }
    pub fn vedi(&self, si: bool) {
        unsafe { msg_send![self.v, setHidden: Bool::new(!si)] }
    }
    pub fn scoperto(&mut self) -> bool {
        false
    }
    pub fn tocchi(&mut self) -> [Tocco; 0] {
        []
    }
    pub fn mostra(&mut self, px: &[u32], (w, h): (i32, i32)) {
        unsafe {
            let d = CFDataCreate(null(), px.as_ptr() as _, px.len() as isize * 4);
            let da = CGDataProviderCreateWithCFData(d);
            // 0xRRGGBB in memoria al contrario, l'alfa non conta.
            let i = CGImageCreate(w as usize, h as usize, 8, 32, w as usize * 4, self.colori, 2 << 12 | 6, da, null(), false, 0);
            // Senza, ogni fotogramma sfumerebbe in quello dopo.
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: Bool::YES];
            let _: () = msg_send![self.strato, setContents: i as *mut AnyObject];
            let _: () = msg_send![class!(CATransaction), commit];
            [i, da, d].iter().filter(|c| !c.is_null()).for_each(|c| CFRelease(*c));
        }
    }
}

impl Drop for Vetro {
    fn drop(&mut self) {
        unsafe {
            CFRunLoopTimerInvalidate(self.orologio);
            metti_chi(self.v, null());
            let _: () = msg_send![self.v, removeFromSuperview];
            [self.orologio, self.colori, self.v as Cosa].iter().for_each(|c| CFRelease(*c));
        }
    }
}
