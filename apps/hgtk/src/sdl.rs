//! SDL 2 su Wayland mostra un'immagine solo passando dalla scheda video (EGL), anche se il gioco l'ha disegnata col
//! processore. Qui il disegno di ogni finestra sta in memoria condivisa e si dà così com'è al sistema (`wl_shm`): vale
//! per chi usa `SDL_GetWindowSurface` e per chi usa `SDL_Renderer`. Chi vuole OpenGL resta fuori.
use crate::{P, S};
use core::ffi::{c_int, c_void};
use core::mem::zeroed;
use core::ptr::{null, null_mut};

extern "C" {
    fn memfd_create(name: S, flags: u32) -> c_int;
    #[cfg_attr(target_pointer_width = "32", link_name = "ftruncate64")]
    fn ftruncate(fd: c_int, n: i64) -> c_int;
    #[cfg_attr(target_pointer_width = "32", link_name = "mmap64")]
    fn mmap(at: P, n: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> P;
    fn munmap(at: P, n: usize) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn access(path: S, how: c_int) -> c_int;
    fn getenv(n: S) -> S;
}

vere! { sdl &[c"libSDL2-2.0.so.0"];
    fn SDL_CreateWindow(t: S, x: c_int, y: c_int, w: c_int, h: c_int, flags: u32) -> P;
    fn SDL_DestroyWindow(w: P);
    fn SDL_GetWindowSize(w: P, x: *mut c_int, y: *mut c_int);
    fn SDL_GetWindowFromID(id: u32) -> P;
    fn SDL_GetWindowWMInfo(w: P, i: *mut Info) -> c_int;
    fn SDL_GetWindowSurface(w: P) -> *mut Tela;
    fn SDL_UpdateWindowSurface(w: P) -> c_int;
    fn SDL_UpdateWindowSurfaceRects(w: P, r: *const [c_int; 4], n: c_int) -> c_int;
    fn SDL_CreateRGBSurfaceWithFormatFrom(p: P, w: c_int, h: c_int, bit: c_int, riga: c_int, f: u32) -> *mut Tela;
    fn SDL_FreeSurface(s: *mut Tela);
    fn SDL_SetClipRect(s: *mut Tela, r: P) -> c_int;
    fn SDL_CreateRenderer(w: P, i: c_int, flags: u32) -> P;
    fn SDL_CreateSoftwareRenderer(s: *mut Tela) -> P;
    fn SDL_DestroyRenderer(r: P);
    fn SDL_GetRenderer(w: P) -> P;
    fn SDL_RenderGetWindow(r: P) -> P;
    fn SDL_RenderFlush(r: P) -> c_int;
    fn SDL_RenderPresent(r: P);
    fn SDL_RenderSetVSync(r: P, on: c_int) -> c_int;
    fn SDL_RenderSetViewport(r: P, v: P) -> c_int;
    fn SDL_RenderGetViewport(r: P, v: *mut [c_int; 4]);
    fn SDL_RenderGetScale(r: P, x: *mut f32, y: *mut f32);
    fn SDL_RenderGetLogicalSize(r: P, x: *mut c_int, y: *mut c_int);
    fn SDL_RenderSetLogicalSize(r: P, x: c_int, y: c_int) -> c_int;
    fn SDL_AddEventWatch(f: unsafe extern "C" fn(P, *mut Evento) -> c_int, d: P);
    fn SDL_GetTicks() -> u32;
    fn SDL_Delay(ms: u32);
}

const WAYLAND: &[&core::ffi::CStr] = &[c"libwayland-client.so.0"];
vere! { way WAYLAND;
    fn wl_display_create_queue(d: P) -> P;
    fn wl_display_roundtrip_queue(d: P, q: P) -> c_int;
    fn wl_display_dispatch_queue_pending(d: P, q: P) -> c_int;
    fn wl_display_flush(d: P) -> c_int;
    fn wl_proxy_create_wrapper(p: P) -> P;
    fn wl_proxy_wrapper_destroy(p: P);
    fn wl_proxy_set_queue(p: P, q: P);
    fn wl_proxy_add_listener(p: P, f: *const [P; 2], d: P) -> c_int;
}

/// L'inizio di `SDL_Surface`.
#[repr(C)]
struct Tela {
    flags: u32,
    format: P,
    w: c_int,
    h: c_int,
    riga: c_int,
    pixels: P,
}

/// `SDL_SysWMinfo`: la versione, poi (se `tipo` è 6) il collegamento e la finestra di Wayland.
#[repr(C)]
struct Info {
    versione: [u8; 4],
    tipo: c_int,
    display: P,
    surface: P,
    resto: [P; 8],
}

/// `SDL_Event`: per una finestra `v` è [cosa, ..], per il mouse [quale, premuto, x, y].
#[repr(C)]
struct Evento {
    tipo: u32,
    ora: u32,
    finestra: u32,
    v: [c_int; 6],
}

struct Finestra {
    win: P,
    display: P,
    surface: P,
    coda: P,
    shm: P,
    buffer: P,
    tela: *mut Tela,
    render: P,
    /// Il gioco aspetta lo schermo: non più di 60 immagini al secondo.
    calma: bool,
    ultima: u32,
}

/// Le finestre che mostriamo noi. SDL le vuole tutte dallo stesso filo.
static mut MIE: [Option<Finestra>; 8] = [const { None }; 8];

unsafe fn mie() -> impl Iterator<Item = &'static mut Option<Finestra>> {
    let v = &raw mut MIE;
    (*v).iter_mut()
}
unsafe fn cerca(f: impl Fn(&Finestra) -> bool) -> Option<&'static mut Finestra> {
    mie().flatten().find(|x| f(x))
}

/// Un messaggio a Wayland.
macro_rules! manda {
    ($p:expr, $n:expr, $crea:expr, $flags:expr $(, $a:expr)*) => {{
        let f: unsafe extern "C" fn(P, u32, P, u32, u32, ...) -> P = core::mem::transmute(crate::vera(WAYLAND, c"wl_proxy_marshal_flags".as_ptr()));
        let crea: Option<&core::ffi::CStr> = $crea;
        f($p, $n, crea.map_or(null_mut(), |c| crate::vera(WAYLAND, c.as_ptr())), 1, $flags $(, $a)*)
    }};
}

unsafe extern "C" fn globale(shm: P, reg: P, n: u32, nome: S, _: u32) {
    if core::ffi::CStr::from_ptr(nome) == c"wl_shm" {
        *(shm as *mut P) = manda!(reg, 0, Some(c"wl_shm_interface"), 0, n, nome, 1u32, null::<c_void>());
    }
}
unsafe extern "C" fn via(_: P, _: P, _: u32) {}

/// La nostra parte di `win`; `None` se non è di Wayland.
unsafe fn mia(win: P) -> Option<&'static mut Finestra> {
    if win.is_null() {
        return None;
    }
    if let Some(f) = cerca(|f| f.win == win) {
        return Some(f);
    }
    let mut i: Info = zeroed();
    i.versione = [2, 30, 0, 0];
    if sdl::SDL_GetWindowWMInfo(win, &mut i) == 0 || i.tipo != 6 {
        return None;
    }
    let posto = mie().find(|f| f.is_none())?;
    let (coda, d) = (way::wl_display_create_queue(i.display), way::wl_proxy_create_wrapper(i.display));
    way::wl_proxy_set_queue(d, coda);
    let reg = manda!(d, 1, Some(c"wl_registry_interface"), 0, null::<c_void>());
    let mut shm: P = null_mut();
    let ascolta = [globale as P, via as P];
    way::wl_proxy_add_listener(reg, &ascolta, &raw mut shm as P);
    way::wl_display_roundtrip_queue(i.display, coda);
    let f: unsafe extern "C" fn(P) = core::mem::transmute(crate::vera(WAYLAND, c"wl_proxy_destroy".as_ptr()));
    f(reg);
    way::wl_proxy_wrapper_destroy(d);
    if shm.is_null() {
        return None;
    }
    // La seconda volta che si aggiunge lo stesso ascoltatore, ogni evento passerebbe due volte.
    static mut ASCOLTO: bool = false;
    if !ASCOLTO {
        ASCOLTO = true;
        sdl::SDL_AddEventWatch(evento, null_mut());
    }
    let f = posto.insert(Finestra { win, display: i.display, surface: i.surface, coda, shm, buffer: null_mut(), tela: null_mut(), render: null_mut(), calma: false, ultima: 0 });
    f.misura();
    Some(f)
}

impl Finestra {
    /// La tela prende la misura della finestra. Resta la stessa per il gioco, cambia quello che c'è dentro.
    unsafe fn misura(&mut self) {
        let (mut w, mut h) = (0, 0);
        sdl::SDL_GetWindowSize(self.win, &mut w, &mut h);
        let (w, h) = (w.clamp(1, 8192), h.clamp(1, 8192));
        if self.tela.as_ref().is_some_and(|t| (t.w, t.h) == (w, h)) {
            return;
        }
        let n = (w * h * 4) as usize;
        // MFD_CLOEXEC; PROT_READ | PROT_WRITE, MAP_SHARED.
        let fd = memfd_create(c"tela".as_ptr(), 1);
        if ftruncate(fd, n as i64) != 0 {
            close(fd);
            return;
        }
        let p = mmap(null_mut(), n, 3, 1, fd, 0);
        if p as isize == -1 {
            close(fd);
            return;
        }
        self.lascia();
        let pool = manda!(self.shm, 0, Some(c"wl_shm_pool_interface"), 0, null::<c_void>(), fd, n as c_int);
        self.buffer = manda!(pool, 0, Some(c"wl_buffer_interface"), 0, null::<c_void>(), 0, w, h, w * 4, 1u32);
        manda!(pool, 1, None, 1);
        // Il descrittore parte col prossimo invio: prima non si può chiudere, e la libreria ne tiene una copia sua.
        close(fd);
        match self.tela.as_mut() {
            // SDL_PIXELFORMAT_XRGB8888
            None => {
                self.tela = sdl::SDL_CreateRGBSurfaceWithFormatFrom(p, w, h, 32, w * 4, 0x16161804);
                // SDL_DONTFREE: il gioco che la libera (Wesnoth) non la perde.
                self.tela.as_mut().into_iter().for_each(|t| t.flags |= 4);
            }
            Some(t) => {
                (t.w, t.h, t.riga, t.pixels) = (w, h, w * 4, p);
                sdl::SDL_SetClipRect(self.tela, null_mut());
            }
        }
        if !self.render.is_null() {
            let (mut x, mut y) = (0, 0);
            sdl::SDL_RenderGetLogicalSize(self.render, &mut x, &mut y);
            sdl::SDL_RenderSetViewport(self.render, null_mut());
            if x > 0 {
                sdl::SDL_RenderSetLogicalSize(self.render, x, y);
            }
        }
    }

    /// Lascia la memoria della tela.
    unsafe fn lascia(&mut self) {
        if let Some(t) = self.tela.as_ref() {
            manda!(self.buffer, 0, None, 1);
            munmap(t.pixels, (t.riga * t.h) as usize);
        }
    }

    unsafe fn mostra(&mut self, zone: &[[c_int; 4]]) {
        manda!(self.surface, 1, None, 0, self.buffer, 0, 0);
        for z in zone {
            manda!(self.surface, 2, None, 0, z[0], z[1], z[2], z[3]);
        }
        manda!(self.surface, 6, None, 0);
        way::wl_display_flush(self.display);
        way::wl_display_dispatch_queue_pending(self.display, self.coda);
        if self.calma {
            sdl::SDL_Delay(16u32.saturating_sub(sdl::SDL_GetTicks().wrapping_sub(self.ultima)));
            self.ultima = sdl::SDL_GetTicks();
        }
    }
}

const TUTTO: [c_int; 4] = [0, 0, c_int::MAX, c_int::MAX];

/// SDL farebbe questi conti da solo, se il disegnatore sapesse di avere una finestra.
unsafe extern "C" fn evento(_: P, e: *mut Evento) -> c_int {
    let e = &mut *e;
    // Finestra che cambia misura; mouse che si muove, preme e lascia.
    if !(e.tipo == 0x200 && e.v[0] & 255 == 6 || (0x400..=0x402).contains(&e.tipo)) {
        return 1;
    }
    let win = sdl::SDL_GetWindowFromID(e.finestra);
    let Some(f) = cerca(|f| f.win == win) else { return 1 };
    if e.tipo == 0x200 {
        f.misura();
        return 1;
    }
    let (mut w, mut h) = (0, 0);
    if !f.render.is_null() {
        sdl::SDL_RenderGetLogicalSize(f.render, &mut w, &mut h);
    }
    if w > 0 {
        let (mut v, mut s) = ([0; 4], [1f32; 2]);
        let [sx, sy] = &mut s;
        sdl::SDL_RenderGetViewport(f.render, &mut v);
        sdl::SDL_RenderGetScale(f.render, sx, sy);
        for k in 0..2 {
            e.v[2 + k] = (e.v[2 + k] as f32 / s[k]) as c_int - v[k];
            if e.tipo == 0x400 {
                e.v[4 + k] = (e.v[4 + k] as f32 / s[k]) as c_int;
            }
        }
    }
    1
}

/// SDL 3 ha gli stessi nomi, ma con altri dati, e se la cava da solo: a chi lo usa si dà la sua funzione. L'app usa quello
/// che si trova dopo di noi; se nessuno dei due è in vista, quello caricato.
unsafe fn tre(n: S) -> Option<P> {
    let di = |l: &core::ffi::CStr| crate::dlopen(l.as_ptr(), 5);
    let (g, dopo) = (di(c"libSDL3.so.0"), crate::dlsym(-1isize as P, n));
    let f = if g.is_null() { null_mut() } else { crate::dlsym(g, n) };
    (!f.is_null() && (f == dopo || dopo.is_null() && di(c"libSDL2-2.0.so.0").is_null())).then_some(f)
}

type Sei = unsafe extern "C" fn(usize, usize, usize, usize, usize, usize) -> usize;
macro_rules! nostre {
    ($($n:ident)*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $n(a: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
            let g = tre(concat!(stringify!($n), "\0").as_ptr() as S).unwrap_or(due::$n as P);
            core::mem::transmute::<P, Sei>(g)(a, b, c, d, e, f)
        }
    )* };
}
nostre! { SDL_CreateWindow SDL_DestroyWindow SDL_GetWindowSurface SDL_UpdateWindowSurface SDL_UpdateWindowSurfaceRects SDL_CreateRenderer SDL_CreateWindowAndRenderer SDL_RenderPresent SDL_RenderSetVSync SDL_DestroyRenderer SDL_GetRenderer SDL_RenderGetWindow }

/// Per SDL 2.
#[allow(non_snake_case)]
mod due {
    use super::*;

    pub unsafe extern "C" fn SDL_CreateWindow(t: S, x: c_int, y: c_int, w: c_int, h: c_int, flags: u32) -> P {
        // Senza un motore 3D (`officina` lo mette a chi lo chiede) niente SDL_WINDOW_OPENGL: molti lo vogliono, ma poi si
        // accontentano.
        let tre_d = access(c"/usr/share/glvnd/egl_vendor.d".as_ptr(), 0) == 0 || !getenv(c"__EGL_VENDOR_LIBRARY_DIRS".as_ptr()).is_null();
        sdl::SDL_CreateWindow(t, x, y, w, h, if tre_d { flags } else { flags & !2 })
    }
    pub unsafe extern "C" fn SDL_DestroyWindow(w: P) {
        for x in mie() {
            if let Some(f) = x.as_mut().filter(|f| f.win == w) {
                if !f.render.is_null() {
                    sdl::SDL_DestroyRenderer(f.render);
                }
                f.lascia();
                f.tela.as_mut().into_iter().for_each(|t| t.flags &= !4);
                sdl::SDL_FreeSurface(f.tela);
                *x = None;
            }
        }
        sdl::SDL_DestroyWindow(w);
    }

    pub unsafe extern "C" fn SDL_GetWindowSurface(w: P) -> *mut Tela {
        let Some(f) = mia(w) else { return sdl::SDL_GetWindowSurface(w) };
        f.misura();
        f.tela
    }
    pub unsafe extern "C" fn SDL_UpdateWindowSurface(w: P) -> c_int {
        let Some(f) = mia(w) else { return sdl::SDL_UpdateWindowSurface(w) };
        f.mostra(&[TUTTO]);
        0
    }
    pub unsafe extern "C" fn SDL_UpdateWindowSurfaceRects(w: P, r: *const [c_int; 4], n: c_int) -> c_int {
        let Some(f) = mia(w) else { return sdl::SDL_UpdateWindowSurfaceRects(w, r, n) };
        if n > 0 && !r.is_null() {
            f.mostra(core::slice::from_raw_parts(r, n as usize));
        }
        0
    }

    pub unsafe extern "C" fn SDL_CreateRenderer(w: P, i: c_int, flags: u32) -> P {
        let Some(f) = mia(w).filter(|f| f.render.is_null()) else { return sdl::SDL_CreateRenderer(w, i, flags) };
        f.calma = flags & 4 != 0;
        f.render = sdl::SDL_CreateSoftwareRenderer(f.tela);
        f.render
    }
    pub unsafe extern "C" fn SDL_CreateWindowAndRenderer(w: c_int, h: c_int, flags: u32, win: *mut P, r: *mut P) -> c_int {
        // Dove capita (SDL_WINDOWPOS_UNDEFINED).
        *win = SDL_CreateWindow(null(), 0x1fff0000, 0x1fff0000, w, h, flags);
        *r = if (*win).is_null() { null_mut() } else { SDL_CreateRenderer(*win, -1, 0) };
        -((*r).is_null() as c_int)
    }
    pub unsafe extern "C" fn SDL_RenderPresent(r: P) {
        let Some(f) = cerca(|f| f.render == r && !r.is_null()) else { return sdl::SDL_RenderPresent(r) };
        sdl::SDL_RenderFlush(r);
        f.mostra(&[TUTTO]);
    }
    pub unsafe extern "C" fn SDL_RenderSetVSync(r: P, on: c_int) -> c_int {
        let Some(f) = cerca(|f| f.render == r && !r.is_null()) else { return sdl::SDL_RenderSetVSync(r, on) };
        f.calma = on != 0;
        0
    }
    pub unsafe extern "C" fn SDL_DestroyRenderer(r: P) {
        if let Some(f) = cerca(|f| f.render == r) {
            f.render = null_mut();
        }
        sdl::SDL_DestroyRenderer(r);
    }
    pub unsafe extern "C" fn SDL_GetRenderer(w: P) -> P {
        cerca(|f| f.win == w && !f.render.is_null()).map_or_else(|| sdl::SDL_GetRenderer(w), |f| f.render)
    }
    pub unsafe extern "C" fn SDL_RenderGetWindow(r: P) -> P {
        cerca(|f| f.render == r && !r.is_null()).map_or_else(|| sdl::SDL_RenderGetWindow(r), |f| f.win)
    }
}
