//! La finestra: come ciò che l'app ha disegnato arriva sullo schermo. Ogni fotogramma si copia, da blocchi a righe, in una memoria che il
//! sistema delle finestre legge: X11 (in comune se si può) o Wayland (`wl_shm`). Lo fa il filo della coda, quando tocca a lui: appena
//! copiata, l'immagine è di nuovo dell'app. Le librerie delle finestre si cercano mentre si gira: chi calcola soltanto non le ha.
use crate::coda::{accendi, aspetta, cambia, Coda};
use crate::immagini::{immagine, Immagine};
use crate::istanza::Dispositivo;
use crate::lavoro::{squadra, Pagine};
use crate::vk::*;
use crate::{butta, di, elenca, elenca_con, fila, nuovo, Ali};
use std::collections::VecDeque;
use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::*};
use std::sync::Mutex;
use std::time::{Duration, Instant};

type P = *mut c_void;

/// Dove scrivere un fotogramma, e farlo vedere.
trait Finestra: Send {
    /// Memoria per un fotogramma, riga dopo riga.
    fn foglio(&mut self) -> Option<*mut u32>;
    /// Aspetta che lo schermo sia pronto per un altro.
    fn ritmo(&mut self) {}
    /// Mostra il foglio appena scritto.
    fn mostra(&mut self) -> VkResult;
}

extern "C" {
    fn dlopen(file: *const c_char, come: i32) -> P;
    fn dlsym(libreria: P, nome: *const c_char) -> P;
    fn free(p: P);
    fn shmget(chiave: i32, byte: usize, come: i32) -> i32;
    fn shmat(id: i32, dove: *const c_void, come: i32) -> P;
    fn shmdt(p: *const c_void) -> i32;
    fn shmctl(id: i32, che: i32, p: P) -> i32;
    fn memfd_create(nome: *const c_char, come: u32) -> i32;
    fn ftruncate(fd: i32, byte: i64) -> i32;
    fn close(fd: i32) -> i32;
    fn poll(fd: *mut [i32; 2], n: u64, ms: i32) -> i32;
}
/// Le funzioni (e i dati, dopo `static`) di una libreria, cercate per nome.
macro_rules! libreria {
    ($nome:ident $file:literal { $(fn $f:ident $a:tt $(-> $r:ty)?;)* $(static $s:ident;)* }) => {
        #[derive(Clone, Copy)]
        struct $nome { $($f: unsafe extern "C" fn $a $(-> $r)?,)* $($s: P,)* }
        unsafe impl Send for $nome {}
        impl $nome {
            fn apri() -> Option<$nome> {
                // SAFETY: ogni nome ha la forma che gli danno le intestazioni pubbliche della libreria.
                unsafe {
                    let l = dlopen($file.as_ptr(), 2);
                    if l.is_null() {
                        return None;
                    }
                    $(let $f = dlsym(l, concat!(stringify!($f), "\0").as_ptr().cast());)*
                    $(let $s = dlsym(l, concat!(stringify!($s), "\0").as_ptr().cast());)*
                    if [$($f,)* $($s,)*].iter().any(|p| p.is_null()) {
                        return None;
                    }
                    Some($nome { $($f: std::mem::transmute::<P, unsafe extern "C" fn $a $(-> $r)?>($f),)* $($s,)* })
                }
            }
        }
    };
}

// ---- X11.

/// Il numero di una domanda: la risposta si chiede dopo.
#[repr(C)]
#[derive(Clone, Copy)]
struct Domanda(u32);
#[repr(C)]
struct Estensione {
    testa: [u32; 2],
    presente: u8,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Geometria {
    tipo: u8,
    fondo: u8,
    numero: u16,
    lunga: u32,
    radice: u32,
    posto: [i16; 2],
    lati: [u16; 2],
}
libreria!(Xcb c"libxcb.so.1" {
    fn xcb_generate_id(P) -> u32;
    fn xcb_flush(P) -> i32;
    fn xcb_request_check(P, Domanda) -> P;
    fn xcb_get_geometry(P, u32) -> Domanda;
    fn xcb_get_geometry_reply(P, Domanda, *mut P) -> *mut Geometria;
    fn xcb_query_extension(P, u16, *const c_char) -> Domanda;
    fn xcb_query_extension_reply(P, Domanda, *mut P) -> *mut Estensione;
    fn xcb_get_maximum_request_length(P) -> u32;
    fn xcb_create_gc(P, u32, u32, u32, *const u32) -> Domanda;
    fn xcb_free_gc(P, u32) -> Domanda;
    fn xcb_put_image(P, u8, u32, u32, u16, u16, i16, i16, u8, u8, u32, *const u32) -> Domanda;
});
libreria!(XcbShm c"libxcb-shm.so.0" {
    fn xcb_shm_attach_checked(P, u32, u32, u8) -> Domanda;
    fn xcb_shm_detach(P, u32) -> Domanda;
    fn xcb_shm_put_image(P, u32, u32, u16, u16, u16, u16, u16, u16, i16, i16, u8, u8, u8, u32, u32) -> Domanda;
});
libreria!(X11Xcb c"libX11-xcb.so.1" {
    fn XGetXCBConnection(P) -> P;
});
impl Xcb {
    /// Com'è la finestra, chiesto prima; niente se non c'è più.
    unsafe fn misure(&self, c: P, domanda: Domanda) -> Option<Geometria> {
        let mut guasto = null_mut();
        let g = (self.xcb_get_geometry_reply)(c, domanda, &mut guasto);
        let r = g.as_ref().copied();
        free(g.cast());
        free(guasto);
        r
    }
}
struct FinestraX {
    x: Xcb,
    c: P,
    finestra: u32,
    gc: u32,
    fondo: u8,
    lati: [u16; 2],
    mem: *mut u32,
    /// La memoria è in comune con chi mostra, col nome che le dà lui; se no è solo nostra, e passa dal filo.
    comune: Option<(XcbShm, u32)>,
    sola: Vec<u32>,
    /// La domanda che va dietro all'ultima immagine: risponde quando chi mostra l'ha letta, e dice quant'è grande la finestra.
    attesa: Option<Domanda>,
    giusta: bool,
    prossimo: Instant,
}
unsafe impl Send for FinestraX {}
impl FinestraX {
    unsafe fn nuova(c: P, finestra: u32, lati: [u16; 2]) -> Option<FinestraX> {
        let x = Xcb::apri()?;
        let fondo = x.misure(c, (x.xcb_get_geometry)(c, finestra))?.fondo;
        if fondo != 24 && fondo != 32 {
            return None;
        }
        let gc = (x.xcb_generate_id)(c);
        // Senza avvisi su ciò che resta scoperto (XCB_GC_GRAPHICS_EXPOSURES).
        (x.xcb_create_gc)(c, gc, finestra, 1 << 16, &0);
        let mut f = FinestraX { x, c, finestra, gc, fondo, lati, mem: null_mut(), comune: None, sola: Vec::new(), attesa: None, giusta: true, prossimo: Instant::now() };
        f.in_comune();
        if f.comune.is_none() {
            f.sola = vec![0; lati[0] as usize * lati[1] as usize];
            f.mem = f.sola.as_mut_ptr();
        }
        Some(f)
    }
    unsafe fn in_comune(&mut self) -> Option<()> {
        let (x, c, mut guasto) = (&self.x, self.c, null_mut());
        let e = (x.xcb_query_extension_reply)(c, (x.xcb_query_extension)(c, 7, c"MIT-SHM".as_ptr()), &mut guasto);
        let presente = e.as_ref().is_some_and(|e| e.presente != 0);
        free(e.cast());
        free(guasto);
        let s = presente.then(XcbShm::apri)??;
        // Una memoria nuova, solo di questo utente: sparisce da sé quando nessuno dei due la guarda più.
        let id = shmget(0, self.lati[0] as usize * self.lati[1] as usize * 4, 0o1600);
        let mem = shmat(id, null(), 0);
        if id < 0 || mem as isize == -1 {
            return None;
        }
        let nome = (x.xcb_generate_id)(c);
        let guasto = (x.xcb_request_check)(c, (s.xcb_shm_attach_checked)(c, nome, id as u32, 1));
        shmctl(id, 0, null_mut());
        // Chi mostra può stare su un altro computer.
        if !guasto.is_null() {
            free(guasto);
            shmdt(mem);
            return None;
        }
        (self.mem, self.comune) = (mem.cast(), Some((s, nome)));
        Some(())
    }
}
impl Finestra for FinestraX {
    fn foglio(&mut self) -> Option<*mut u32> {
        if let Some(d) = self.attesa.take() {
            // SAFETY: la domanda l'ha fatta `mostra`.
            self.giusta = unsafe { self.x.misure(self.c, d) }?.lati == self.lati;
        }
        Some(self.mem)
    }
    /// X non dice quando lo schermo cambia: sessanta fotogrammi al secondo.
    fn ritmo(&mut self) {
        let ora = Instant::now();
        std::thread::sleep(self.prossimo.saturating_duration_since(ora));
        self.prossimo = self.prossimo.max(ora) + Duration::from_nanos(1_000_000_000 / 60);
    }
    fn mostra(&mut self) -> VkResult {
        let (x, c, [larga, alta]) = (&self.x, self.c, self.lati);
        // SAFETY: la memoria ha `alta` righe da `larga` pixel, e nessuno la tocca prima della risposta.
        unsafe {
            if let Some((s, nome)) = &self.comune {
                (s.xcb_shm_put_image)(c, self.finestra, self.gc, larga, alta, 0, 0, larga, alta, 0, 0, self.fondo, 2, 0, *nome, 0);
            } else {
                // Quante righe stanno in una richiesta.
                let righe = (((x.xcb_get_maximum_request_length)(c) - 8) / larga as u32).clamp(1, alta as u32);
                for y in (0..alta as u32).step_by(righe as usize) {
                    let n = righe.min(alta as u32 - y);
                    (x.xcb_put_image)(c, 2, self.finestra, self.gc, larga, n as u16, 0, y as i16, 0, self.fondo, n * larga as u32 * 4, self.mem.add((y * larga as u32) as usize));
                }
            }
            self.attesa = Some((x.xcb_get_geometry)(c, self.finestra));
            (x.xcb_flush)(c);
        }
        if self.giusta { VK_SUCCESS } else { VK_SUBOPTIMAL_KHR }
    }
}
impl Drop for FinestraX {
    fn drop(&mut self) {
        self.foglio();
        // SAFETY: cose fatte da `nuova`.
        unsafe {
            if let Some((s, nome)) = &self.comune {
                (s.xcb_shm_detach)(self.c, *nome);
                shmdt(self.mem.cast());
            }
            (self.x.xcb_free_gc)(self.c, self.gc);
            (self.x.xcb_flush)(self.c);
        }
    }
}

// ---- Wayland.

libreria!(Wl c"libwayland-client.so.0" {
    fn wl_display_create_queue(P) -> P;
    fn wl_event_queue_destroy(P);
    fn wl_display_roundtrip_queue(P, P) -> i32;
    fn wl_display_prepare_read_queue(P, P) -> i32;
    fn wl_display_dispatch_queue_pending(P, P) -> i32;
    fn wl_display_read_events(P) -> i32;
    fn wl_display_cancel_read(P);
    fn wl_display_get_fd(P) -> i32;
    fn wl_display_flush(P) -> i32;
    fn wl_proxy_create_wrapper(P) -> P;
    fn wl_proxy_wrapper_destroy(P);
    fn wl_proxy_set_queue(P, P);
    fn wl_proxy_add_listener(P, *const c_void, P) -> i32;
    fn wl_proxy_destroy(P);
    fn wl_proxy_marshal(P, u32, ...);
    fn wl_proxy_marshal_constructor(P, u32, P, ...) -> P;
    fn wl_proxy_marshal_constructor_versioned(P, u32, P, u32, ...) -> P;
    static wl_registry_interface;
    static wl_shm_interface;
    static wl_shm_pool_interface;
    static wl_buffer_interface;
    static wl_callback_interface;
});
/// Chi risponde: `di` è sempre ciò che si è dato a `wl_proxy_add_listener`.
#[repr(C)]
struct Elenco(unsafe extern "C" fn(&mut u32, P, u32, *const c_char, u32), extern "C" fn(P, P, u32));
static ELENCO: Elenco = Elenco(nome, tolto);
static LIBERO: extern "C" fn(&AtomicBool, P) = libero;
static VISTO: extern "C" fn(&AtomicBool, P, u32) = visto;
unsafe extern "C" fn nome(di: &mut u32, _: P, numero: u32, che: *const c_char, _: u32) {
    if std::ffi::CStr::from_ptr(che) == c"wl_shm" {
        *di = numero;
    }
}
extern "C" fn tolto(_: P, _: P, _: u32) {}
extern "C" fn libero(di: &AtomicBool, _: P) {
    di.store(true, Relaxed);
}
extern "C" fn visto(di: &AtomicBool, _: P, _: u32) {
    di.store(true, Relaxed);
}

struct Foglio {
    buffer: P,
    mem: Pagine,
    libero: Box<AtomicBool>,
}
struct FinestraW {
    w: Wl,
    schermo: P,
    coda: P,
    superficie: P,
    shm: P,
    lati: [i32; 2],
    /// Come chiama i pixel Wayland: 0 con l'alfa, 1 senza.
    formato: u32,
    fogli: Vec<Foglio>,
    scelto: usize,
    /// La risposta che si aspetta: lo schermo ha mostrato ciò che c'era.
    attesa: P,
    visto: Box<AtomicBool>,
}
unsafe impl Send for FinestraW {}
impl FinestraW {
    unsafe fn nuova(schermo: P, superficie: P, lati: [i32; 2], opaca: bool) -> Option<FinestraW> {
        let w = Wl::apri()?;
        let coda = (w.wl_display_create_queue)(schermo);
        // Le nostre risposte arrivano in una coda nostra: quelle dell'app non si toccano.
        let nostro = |p| {
            let p = (w.wl_proxy_create_wrapper)(p);
            (w.wl_proxy_set_queue)(p, coda);
            p
        };
        let s = nostro(schermo);
        let elenco = (w.wl_proxy_marshal_constructor)(s, 1, w.wl_registry_interface, null::<c_void>());
        let mut numero = 0u32;
        (w.wl_proxy_add_listener)(elenco, (&raw const ELENCO).cast(), (&raw mut numero).cast());
        (w.wl_display_roundtrip_queue)(schermo, coda);
        let shm = if numero == 0 { null_mut() } else { (w.wl_proxy_marshal_constructor_versioned)(elenco, 0, w.wl_shm_interface, 1, numero, c"wl_shm".as_ptr(), 1u32, null::<c_void>()) };
        (w.wl_proxy_destroy)(elenco);
        (w.wl_proxy_wrapper_destroy)(s);
        let f = FinestraW { w, schermo, coda, superficie: nostro(superficie), shm, lati, formato: opaca as u32, fogli: Vec::new(), scelto: 0, attesa: null_mut(), visto: Default::default() };
        (!shm.is_null()).then_some(f)
    }
    /// Sente che cosa dicono, e aspetta al massimo `ms` che dicano qualcosa.
    unsafe fn ascolta(&self, ms: i32) -> bool {
        let (w, s, q) = (&self.w, self.schermo, self.coda);
        while (w.wl_display_prepare_read_queue)(s, q) != 0 {
            (w.wl_display_dispatch_queue_pending)(s, q);
        }
        (w.wl_display_flush)(s);
        // POLLIN.
        if poll(&mut [(w.wl_display_get_fd)(s), 1], 1, ms) > 0 {
            (w.wl_display_read_events)(s);
        } else {
            (w.wl_display_cancel_read)(s);
        }
        (w.wl_display_dispatch_queue_pending)(s, q) >= 0
    }
    /// Aspetta che sia vero, ma non più di un secondo: di una finestra nascosta non parla nessuno.
    fn finche(&self, vero: impl Fn(&Self) -> bool) -> bool {
        let fine = Instant::now() + Duration::from_secs(1);
        while !vero(self) {
            let resta = fine.saturating_duration_since(Instant::now()).as_millis() as i32;
            // SAFETY: la coda è nostra, e la usa un filo solo.
            if resta == 0 || !unsafe { self.ascolta(resta) } {
                return vero(self);
            }
        }
        true
    }
    unsafe fn altro(&mut self) -> Option<()> {
        let (w, [larga, alta]) = (&self.w, self.lati);
        let byte = larga as usize * alta as usize * 4;
        let fd = memfd_create(c"hvk".as_ptr(), 1);
        let Some(mem) = (ftruncate(fd, byte as i64) == 0).then(|| Pagine::comuni(fd, byte)).flatten() else {
            close(fd);
            return None;
        };
        let pozzo = (w.wl_proxy_marshal_constructor)(self.shm, 0, w.wl_shm_pool_interface, null::<c_void>(), fd, byte as i32);
        let buffer = (w.wl_proxy_marshal_constructor)(pozzo, 0, w.wl_buffer_interface, null::<c_void>(), 0i32, larga, alta, larga * 4, self.formato);
        (w.wl_proxy_marshal)(pozzo, 1);
        (w.wl_proxy_destroy)(pozzo);
        close(fd);
        let libero = Box::new(AtomicBool::new(true));
        (w.wl_proxy_add_listener)(buffer, (&raw const LIBERO).cast(), (&raw const *libero).cast_mut().cast());
        self.fogli.push(Foglio { buffer, mem, libero });
        Some(())
    }
}
impl Finestra for FinestraW {
    fn foglio(&mut self) -> Option<*mut u32> {
        let libero = |f: &Self| f.fogli.iter().position(|f| f.libero.load(Relaxed));
        // SAFETY: vedi `ascolta`.
        unsafe { self.ascolta(0) };
        // Uno a video, uno che sta per andarci, uno da scrivere.
        if libero(self).is_none() && self.fogli.len() < 3 {
            // SAFETY: la superficie è viva finché l'app mostra qualcosa.
            unsafe { self.altro()? };
        }
        self.finche(|f| libero(f).is_some());
        self.scelto = libero(self)?;
        Some(self.fogli[self.scelto].mem.0.cast())
    }
    fn ritmo(&mut self) {
        self.finche(|f| f.attesa.is_null() || f.visto.load(Relaxed));
    }
    fn mostra(&mut self) -> VkResult {
        let (w, s, f) = (&self.w, self.superficie, &self.fogli[self.scelto]);
        // SAFETY: le richieste di `wl_surface`: 3 frame, 1 attach, 2 damage, 6 commit.
        let bene = unsafe {
            if self.attesa.is_null() || self.visto.swap(false, Relaxed) {
                if !self.attesa.is_null() {
                    (w.wl_proxy_destroy)(self.attesa);
                }
                self.attesa = (w.wl_proxy_marshal_constructor)(s, 3, w.wl_callback_interface, null::<c_void>());
                (w.wl_proxy_add_listener)(self.attesa, (&raw const VISTO).cast(), (&raw const *self.visto).cast_mut().cast());
            }
            f.libero.store(false, Relaxed);
            (w.wl_proxy_marshal)(s, 1, f.buffer, 0i32, 0i32);
            (w.wl_proxy_marshal)(s, 2, 0i32, 0i32, i32::MAX, i32::MAX);
            (w.wl_proxy_marshal)(s, 6);
            (w.wl_display_flush)(self.schermo) >= 0
        };
        if bene { VK_SUCCESS } else { VK_ERROR_SURFACE_LOST_KHR }
    }
}
impl Drop for FinestraW {
    fn drop(&mut self) {
        let w = &self.w;
        // SAFETY: cose nostre; la superficie resta all'app.
        unsafe {
            for f in &self.fogli {
                (w.wl_proxy_marshal)(f.buffer, 0);
                (w.wl_proxy_destroy)(f.buffer);
            }
            [self.attesa, self.shm].into_iter().filter(|p| !p.is_null()).for_each(|p| (w.wl_proxy_destroy)(p));
            (w.wl_proxy_wrapper_destroy)(self.superficie);
            (w.wl_event_queue_destroy)(self.coda);
            (w.wl_display_flush)(self.schermo);
        }
    }
}

/// Nessuna finestra (`VK_EXT_headless_surface`).
struct Niente(Vec<u32>);
impl Finestra for Niente {
    fn foglio(&mut self) -> Option<*mut u32> {
        Some(self.0.as_mut_ptr())
    }
    fn mostra(&mut self) -> VkResult {
        VK_SUCCESS
    }
}

// ---- La superficie, come la fa il caricatore (`vk_icd.h`).

#[repr(C)]
struct Superficie {
    che: i32,
    di: P,
    quale: P,
}
enum Posto {
    X(P, u32),
    Wayland(P, P),
    Niente,
}
unsafe fn posto(s: VkSurfaceKHR) -> Option<Posto> {
    let s = &*(s as *const Superficie);
    Some(match s.che {
        1 => Posto::Wayland(s.di, s.quale),
        3 => Posto::X(s.di, s.quale as usize as u32),
        4 => Posto::X((X11Xcb::apri()?.XGetXCBConnection)(s.di), s.quale as usize as u32),
        9 => Posto::Niente,
        _ => return None,
    })
}
/// Le misure della finestra; quelle di Wayland le decide chi disegna.
unsafe fn misure(s: VkSurfaceKHR) -> Option<VkExtent2D> {
    match posto(s)? {
        Posto::X(c, f) => Xcb::apri().and_then(|x| x.misure(c, (x.xcb_get_geometry)(c, f))).map(|g| VkExtent2D { width: g.lati[0] as u32, height: g.lati[1] as u32 }),
        _ => Some(VkExtent2D { width: !0, height: !0 }),
    }
}
const fn formato(format: VkFormat) -> VkSurfaceFormatKHR {
    VkSurfaceFormatKHR { format, colorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR }
}
const FORMATI: [VkSurfaceFormatKHR; 2] = [formato(VK_FORMAT_B8G8R8A8_SRGB), formato(VK_FORMAT_B8G8R8A8_UNORM)];
const RITMI: [VkPresentModeKHR; 3] = [VK_PRESENT_MODE_FIFO_KHR, VK_PRESENT_MODE_MAILBOX_KHR, VK_PRESENT_MODE_IMMEDIATE_KHR];

pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceSupportKHR(_: VkPhysicalDevice, _: u32, s: VkSurfaceKHR, r: *mut VkBool32) -> VkResult {
    *r = posto(s).is_some() as u32;
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetPhysicalDeviceXcbPresentationSupportKHR(_: VkPhysicalDevice, _: u32, _: P, _: u32) -> VkBool32 {
    VK_TRUE
}
pub unsafe extern "system" fn vkGetPhysicalDeviceXlibPresentationSupportKHR(_: VkPhysicalDevice, _: u32, _: P, _: std::ffi::c_ulong) -> VkBool32 {
    VK_TRUE
}
pub unsafe extern "system" fn vkGetPhysicalDeviceWaylandPresentationSupportKHR(_: VkPhysicalDevice, _: u32, _: P) -> VkBool32 {
    VK_TRUE
}
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceCapabilitiesKHR(_: VkPhysicalDevice, s: VkSurfaceKHR, c: *mut VkSurfaceCapabilitiesKHR) -> VkResult {
    let Some(currentExtent) = misure(s) else { return VK_ERROR_SURFACE_LOST_KHR };
    let lato = crate::istanza::LATO;
    *c = VkSurfaceCapabilitiesKHR {
        minImageCount: 2,
        maxImageCount: 0,
        currentExtent,
        minImageExtent: VkExtent2D { width: 1, height: 1 },
        maxImageExtent: VkExtent2D { width: lato, height: lato },
        maxImageArrayLayers: 1,
        supportedTransforms: VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
        currentTransform: VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR,
        supportedCompositeAlpha: VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR | VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR | VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR,
        supportedUsageFlags: VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_STORAGE_BIT | VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT,
    };
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceCapabilities2KHR(d: VkPhysicalDevice, i: *const VkPhysicalDeviceSurfaceInfo2KHR, c: *mut VkSurfaceCapabilities2KHR) -> VkResult {
    vkGetPhysicalDeviceSurfaceCapabilitiesKHR(d, (*i).surface, &mut (*c).surfaceCapabilities)
}
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceFormatsKHR(_: VkPhysicalDevice, _: VkSurfaceKHR, n: *mut u32, p: *mut VkSurfaceFormatKHR) -> VkResult {
    elenca(&FORMATI, n, p)
}
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceFormats2KHR(_: VkPhysicalDevice, _: *const VkPhysicalDeviceSurfaceInfo2KHR, n: *mut u32, p: *mut VkSurfaceFormat2KHR) -> VkResult {
    elenca_con(FORMATI.len(), n, p, |k, f| f.surfaceFormat = FORMATI[k])
}
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfacePresentModesKHR(_: VkPhysicalDevice, _: VkSurfaceKHR, n: *mut u32, p: *mut VkPresentModeKHR) -> VkResult {
    elenca(&RITMI, n, p)
}
pub unsafe extern "system" fn vkGetPhysicalDevicePresentRectanglesKHR(_: VkPhysicalDevice, s: VkSurfaceKHR, n: *mut u32, p: *mut VkRect2D) -> VkResult {
    let Some(extent) = misure(s) else { return VK_ERROR_SURFACE_LOST_KHR };
    elenca(&[VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent }], n, p)
}
pub unsafe extern "system" fn vkGetDeviceGroupPresentCapabilitiesKHR(_: VkDevice, c: *mut VkDeviceGroupPresentCapabilitiesKHR) -> VkResult {
    (*c).presentMask = [0; VK_MAX_DEVICE_GROUP_SIZE as usize];
    ((*c).presentMask[0], (*c).modes) = (1, VK_DEVICE_GROUP_PRESENT_MODE_LOCAL_BIT_KHR);
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetDeviceGroupSurfacePresentModesKHR(_: VkDevice, _: VkSurfaceKHR, m: *mut VkDeviceGroupPresentModeFlagsKHR) -> VkResult {
    *m = VK_DEVICE_GROUP_PRESENT_MODE_LOCAL_BIT_KHR;
    VK_SUCCESS
}

// ---- Le immagini da mostrare.

pub struct Catena {
    finestra: Mutex<Box<dyn Finestra>>,
    pub immagini: Vec<VkImage>,
    /// Quelle che l'app può prendere, nell'ordine in cui si sono liberate.
    libere: Mutex<VecDeque<u32>>,
    /// Com'è andata l'ultima volta.
    esito: AtomicI32,
    lati: [u32; 2],
    /// I bit che si accendono in ogni pixel: l'alfa, di chi copre tutto.
    pieni: u32,
    ritmo: bool,
}
pub unsafe extern "system" fn vkCreateSwapchainKHR(d: VkDevice, i: *const VkSwapchainCreateInfoKHR, _: Ali, c: *mut VkSwapchainKHR) -> VkResult {
    let (i, d) = (&*i, di::<Dispositivo>(d as u64));
    let VkExtent2D { width, height } = i.imageExtent;
    let opaca = i.compositeAlpha == VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR;
    let finestra: Option<Box<dyn Finestra>> = match posto(i.surface) {
        Some(Posto::X(c, f)) => FinestraX::nuova(c, f, [width as u16, height as u16]).map(|f| Box::new(f) as _),
        Some(Posto::Wayland(s, f)) => FinestraW::nuova(s, f, [width as i32, height as i32], opaca).map(|f| Box::new(f) as _),
        Some(Posto::Niente) => Some(Box::new(Niente(vec![0; (width * height) as usize]))),
        None => None,
    };
    let Some(finestra) = finestra else { return VK_ERROR_INITIALIZATION_FAILED };
    let come = VkImageCreateInfo {
        sType: VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
        pNext: null(),
        flags: 0,
        imageType: VK_IMAGE_TYPE_2D,
        format: i.imageFormat,
        extent: VkExtent3D { width, height, depth: 1 },
        mipLevels: 1,
        arrayLayers: 1,
        samples: VK_SAMPLE_COUNT_1_BIT,
        tiling: VK_IMAGE_TILING_OPTIMAL,
        usage: i.imageUsage,
        sharingMode: i.imageSharingMode,
        queueFamilyIndexCount: 0,
        pQueueFamilyIndices: null(),
        initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
    };
    let mut catena = Catena {
        finestra: Mutex::new(finestra),
        immagini: Vec::new(),
        libere: Mutex::new((0..i.minImageCount).collect()),
        esito: AtomicI32::new(VK_SUCCESS),
        lati: [width, height],
        pieni: if opaca { 0xFF00_0000 } else { 0 },
        ritmo: i.presentMode == VK_PRESENT_MODE_FIFO_KHR,
    };
    for _ in 0..i.minImageCount {
        let mut m = immagine(&come);
        let Some(da) = d.prendi(m.lunga) else {
            catena.butta(d);
            return VK_ERROR_OUT_OF_DEVICE_MEMORY;
        };
        m.da = da;
        catena.immagini.push(nuovo(m));
    }
    *c = nuovo(catena);
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroySwapchainKHR(d: VkDevice, c: VkSwapchainKHR, _: Ali) {
    if c != 0 {
        let d = di::<Dispositivo>(d as u64);
        // Ciò che è già stato mandato si mostra.
        d.coda.finita();
        di::<Catena>(c).butta(d);
        butta::<Catena>(c);
    }
}
pub unsafe extern "system" fn vkGetSwapchainImagesKHR(_: VkDevice, c: VkSwapchainKHR, n: *mut u32, p: *mut VkImage) -> VkResult {
    elenca(&di::<Catena>(c).immagini, n, p)
}
pub unsafe extern "system" fn vkAcquireNextImageKHR(_: VkDevice, c: VkSwapchainKHR, ns: u64, _: VkSemaphore, r: VkFence, k: *mut u32) -> VkResult {
    let c = di::<Catena>(c);
    let esito = c.esito.load(Acquire);
    if esito < 0 {
        return esito;
    }
    // Chi è libera è già stata mostrata: il semaforo non ha niente da aspettare.
    match aspetta(ns, || !c.libere.lock().unwrap().is_empty()) {
        VK_SUCCESS => *k = c.libere.lock().unwrap().pop_front().unwrap(),
        _ => return if ns == 0 { VK_NOT_READY } else { VK_TIMEOUT },
    }
    if r != 0 {
        accendi(r);
    }
    esito
}
pub unsafe extern "system" fn vkAcquireNextImage2KHR(d: VkDevice, i: *const VkAcquireNextImageInfoKHR, k: *mut u32) -> VkResult {
    let i = &*i;
    vkAcquireNextImageKHR(d, i.swapchain, i.timeout, i.semaphore, i.fence, k)
}
pub unsafe extern "system" fn vkQueuePresentKHR(q: VkQueue, i: *const VkPresentInfoKHR) -> VkResult {
    let i = &*i;
    let catene = fila(i.pSwapchains, i.swapchainCount);
    let mostra = catene.iter().zip(fila(i.pImageIndices, i.swapchainCount)).map(|(c, k)| (*c, *k)).collect();
    di::<Coda>(q as u64).mostra(mostra);
    let mut tutti = VK_SUCCESS;
    for (k, c) in catene.iter().enumerate() {
        let esito = di::<Catena>(*c).esito.load(Acquire);
        if !i.pResults.is_null() {
            *i.pResults.add(k) = esito;
        }
        // Un guasto conta più di un avviso.
        tutti = if esito < 0 || tutti == VK_SUCCESS { esito } else { tutti };
    }
    tutti
}
impl Catena {
    /// Ciò che fa il filo della coda quando arriva un'immagine da mostrare.
    pub unsafe fn mostra(&self, d: &Dispositivo, k: u32) {
        let mut f = self.finestra.lock().unwrap();
        let foglio = f.foglio();
        if let Some(a) = foglio {
            let m = di::<Immagine>(self.immagini[k as usize]);
            stendi(d.parole((m.da / 4) as u32, (m.lunga / 4) as u32), a, self.lati, self.pieni);
        }
        cambia(|| self.libere.lock().unwrap().push_back(k));
        if self.ritmo {
            f.ritmo();
        }
        self.esito.store(if foglio.is_some() { f.mostra() } else { VK_ERROR_SURFACE_LOST_KHR }, Release);
    }
    unsafe fn butta(&mut self, d: &Dispositivo) {
        for m in self.immagini.drain(..) {
            d.rendi(di::<Immagine>(m).da, di::<Immagine>(m).lunga);
            butta::<Immagine>(m);
        }
    }
}
/// Da blocchi di 8×8 pixel a righe.
fn stendi(da: &[u32], a: *mut u32, [larga, alta]: [u32; 2], pieni: u32) {
    let (larga, alta, a) = (larga as usize, alta as usize, a as usize);
    let fila = larga.div_ceil(8).max(2) * 64;
    squadra().dividi(alta.div_ceil(8) as u32, &|k| {
        let k = k as usize;
        for y in k * 8..(k * 8 + 8).min(alta) {
            // SAFETY: ogni riga sta nel foglio, ed è di un filo solo.
            let riga = unsafe { std::slice::from_raw_parts_mut((a as *mut u32).add(y * larga), larga) };
            for (x, r) in riga.chunks_mut(8).enumerate() {
                let da = &da[k * fila + x * 64 + y % 8 * 8..][..r.len()];
                r.iter_mut().zip(da).for_each(|(r, p)| *r = p | pieni);
            }
        }
    });
}
