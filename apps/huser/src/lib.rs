//! Finestre e disegno di Windows (`user32`, `gdi32`) per il layer di HaikuOS (docs/compat-layer.md §0.2). È una DLL,
//! come la libreria C (`apps/hcrt`): gira nella sandbox del programma, quindi un suo difetto non tocca il sistema.
//! Ogni finestra principale ha i suoi punti qui dentro (`Wnd::surf`); al sistema si chiedono solo tre cose, le
//! funzioni `Haiku…`: una finestra sulla scrivania, mostrarne un pezzo, e il prossimo evento di tastiera e mouse.
//!
//! Dalla documentazione pubblica di Windows. I controlli hanno l'aspetto di HaikuOS (docs/manuale-design.md).
#![no_std]
#![allow(non_snake_case, non_upper_case_globals, clippy::missing_safety_doc, clippy::too_many_arguments, static_mut_refs)]
extern crate alloc;

/// Funzioni esportate con la convenzione di Windows.
macro_rules! w {
    ($($(#[$m:meta])* fn $n:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $b:block)*) => {
        $($(#[$m])* #[no_mangle] pub unsafe extern "system" fn $n($($a: $t),*) $(-> $r)? $b)*
    };
}

/// La funzione al posto `$n` di un oggetto di COM del programma.
macro_rules! call {
    ($p:expr, $n:expr, ($($v:expr => $t:ty),*) -> $r:ty) => {{
        let p = $p;
        core::mem::transmute::<usize, unsafe extern "system" fn(*mut *const usize $(, $t)*) -> $r>(*(*p).add($n))(p $(, $v)*)
    }};
}

/// Un oggetto di COM fatto da noi (`com.rs`): la sua tabella, e le sue funzioni.
macro_rules! table {
    ($($f:expr)*) => { Table([$($f as *const ()),*]) };
}
macro_rules! com {
    ($($(#[$m:meta])* fn $n:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $b:block)*) => { $($(#[$m])* unsafe extern "system" fn $n($($a: $t),*) $(-> $r)? $b)* };
}

mod ansi;
mod arrays;
mod board;
mod chars;
mod clip;
mod com;
mod combo;
mod comdlg;
mod band;
mod bars;
mod big;
mod common;
mod ctl;
mod d2d;
mod dc;
mod dlg;
mod files;
mod folder;
mod drag;
mod draw;
mod dsound;
mod dwrite;
mod edit;
mod font;
mod glyph;
mod header;
mod hook;
mod link;
mod list;
mod look;
mod mdi;
mod mix;
mod menu;
mod msg;
mod paint;
mod pal;
mod path;
mod region;
mod res;
mod rich;
mod scroll;
mod sfnt;
mod sheet;
mod pick;
mod play;
mod plus;
mod print;
mod shell;
mod tabs;
mod task;
mod theme;
mod text;
mod tips;
mod tools;
mod tree;
mod view;
mod wave;
mod wnd;
mod xp;
#[path = "../../../hdraw/src/geom.rs"]
#[allow(dead_code)]
mod geom;
#[path = "../../../hdraw/src/raster.rs"]
#[allow(dead_code)]
mod raster;
#[path = "../../../gui/src/ttf.rs"]
#[allow(dead_code)]
mod ttf;

use alloc::string::String;
use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicU32, Ordering};
pub use region::{Rect, Region};

pub type Hwnd = usize;
pub type Proc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

#[link(name = "kernel32")]
extern "system" {
    fn MultiByteToWideChar(cp: u32, f: u32, p: *const u8, n: i32, o: *mut u16, room: i32) -> i32;
    fn HeapAlloc(h: usize, flags: u32, n: usize) -> *mut u8;
    fn HeapReAlloc(h: usize, flags: u32, p: *mut u8, n: usize) -> *mut u8;
    fn HeapFree(h: usize, flags: u32, p: *mut u8) -> i32;
    fn GetProcessHeap() -> usize;
    fn ExitProcess(code: u32) -> !;
    pub fn SetLastError(e: u32);
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetCurrentProcessId() -> u32;
    pub fn GetEnvironmentVariableW(n: *const u16, to: *mut u16, len: u32) -> u32;
    pub fn GetModuleHandleW(n: *const u16) -> usize;
    pub fn CreateEventW(sa: usize, manual: i32, on: i32, name: usize) -> usize;
    pub fn SetEvent(h: usize) -> i32;
    pub fn SetCurrentDirectoryW(p: *const u16) -> i32;
    pub fn WaitForMultipleObjects(n: u32, h: *const usize, all: i32, ms: u32) -> u32;
    pub fn GetTickCount64() -> u64;
    pub fn SwitchToThread() -> i32;
    pub fn CreateFileW(p: *const u16, access: u32, share: u32, sa: usize, how: u32, attr: u32, t: usize) -> usize;
    pub fn ReadFile(h: usize, b: *mut u8, n: u32, got: *mut u32, o: usize) -> i32;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn GetFileAttributesW(p: *const u16) -> u32;
}
// La libreria C (la nostra): copie di memoria.
#[link(name = "msvcrt")]
extern "C" {}
// Il sistema: `cushion/src/screen.rs`.
#[link(name = "ntdll", kind = "raw-dylib")]
extern "system" {
    /// Con due coppie di numeri. Un puntatore e una lunghezza: [`HaikuWindow`].
    #[link_name = "HaikuWindow"]
    pub fn HaikuPair(id: u32, what: u32, a: u64, b: u64) -> usize;
    pub fn HaikuShow(id: u32, px: *const u32, step: u32, r: *const Rect);
    pub fn HaikuEvent(out: *mut [i32; 6]) -> i32;
}

pub unsafe fn HaikuWindow(id: u32, what: u32, a: usize, b: usize) -> usize { HaikuPair(id, what, a as u64, b as u64) }
/// Due numeri in uno, il primo in basso.
pub fn two(a: i32, b: i32) -> u64 { a as u32 as u64 | (b as u32 as u64) << 32 }

/// Quanto è lungo un puntatore: il programma può essere a 32 bit.
pub const P: usize = size_of::<usize>();
/// Un posto in una struttura di Windows: a 64 bit, e a 32.
pub const fn off(big: usize, small: usize) -> usize { if P == 4 { small } else { big } }
/// Un pezzo di una struttura di Windows: un numero di 32 bit, o uno lungo come un puntatore, che comincia al suo posto.
pub enum F { D(u32), Q(usize) }
pub use F::{D, Q};
pub fn pack(v: &[F]) -> Vec<usize> {
    let (mut o, mut half) = (Vec::with_capacity(v.len()), false);
    for x in v {
        match (x, o.last_mut()) {
            (D(n), Some(l)) if half => { *l |= (*n as usize).wrapping_shl(32); half = false; }
            (D(n), _) => { o.push(*n as usize); half = P == 8; }
            (Q(n), _) => { o.push(*n); half = false; }
        }
    }
    o
}

struct Heap;
// SAFETY: `HeapAlloc` dà pezzi allineati a 16, e niente qui chiede di più.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        HeapAlloc(GetProcessHeap(), 0, l.size())
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        HeapAlloc(GetProcessHeap(), 8, l.size())
    }
    unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
        HeapFree(GetProcessHeap(), 0, p);
    }
    unsafe fn realloc(&self, p: *mut u8, _: Layout, n: usize) -> *mut u8 {
        HeapReAlloc(GetProcessHeap(), 0, p, n)
    }
}
#[global_allocator]
static HEAP: Heap = Heap;

/// Il gestore delle nostre funzioni: lascia passare le eccezioni del programma. Un panic qui lo chiude.
#[no_mangle]
extern "C" fn rust_eh_personality() -> i32 {
    1
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: non torna.
    unsafe { ExitProcess(3) }
}

macro_rules! row { ($($n:ident $($t:ident)*;)*) => { $(#[repr(C)] #[derive(Clone, Copy)] pub struct $n<$($t),*>($(pub $t),*);)* } }
// Campi di misura diversa nell'ordine di Windows: una tupla di Rust li sposterebbe.
row! { C3 A B C; C4 A B C D; C5 A B C D E; C6 A B C D E F; C7 A B C D E F G; }

/// Cose con un numero: finestre, oggetti di disegno, menu. Il numero di una cosa tolta non vale per quella dopo.
pub struct Table<T> {
    v: Vec<(u16, Option<T>)>,
    tag: usize,
}

impl<T> Table<T> {
    const fn new(tag: usize) -> Table<T> {
        Table { v: Vec::new(), tag }
    }
    pub fn add(&mut self, x: T) -> usize {
        let i = self.v.iter().position(|e| e.1.is_none()).unwrap_or(self.v.len());
        if i >= 0x3FFE {
            return 0;
        }
        if i == self.v.len() {
            self.v.push((0, None));
        }
        let e = &mut self.v[i];
        *e = (e.0 % 0x7FFF + 1, Some(x));
        (e.0 as usize) << 16 | (i + 1) << 2 | self.tag
    }
    /// Il posto di `h`: chi passa solo la metà bassa (programmi vecchi) lo trova lo stesso.
    fn at(&self, h: usize) -> Option<usize> {
        let i = ((h & 0xFFFF) >> 2).wrapping_sub(1);
        let e = self.v.get(i)?;
        (h & 3 == self.tag && e.1.is_some() && (h >> 16 == 0 || h as u32 >> 16 == e.0 as u32)).then_some(i)
    }
    pub fn get(&self, h: usize) -> Option<&T> {
        self.v[self.at(h)?].1.as_ref()
    }
    pub fn get_mut(&mut self, h: usize) -> Option<&mut T> {
        let i = self.at(h)?;
        self.v[i].1.as_mut()
    }
    pub fn remove(&mut self, h: usize) -> Option<T> {
        let i = self.at(h)?;
        self.v[i].1.take()
    }
    pub fn iter(&self) -> impl Iterator<Item = (usize, &T)> {
        self.v.iter().enumerate().filter_map(move |(i, e)| Some(((e.0 as usize) << 16 | (i + 1) << 2 | self.tag, e.1.as_ref()?)))
    }
}

pub struct State {
    pub wnds: Table<wnd::Wnd>,
    /// La finestra che su Windows è la scrivania (`GetDesktopWindow`), da quando qualcuno la chiede: c'è, ma non fa niente.
    pub desk: usize,
    pub classes: Vec<wnd::Class>,
    pub gdi: Table<dc::Gdi>,
    pub icons: Table<res::Icon>,
    pub accels: Table<Vec<[u16; 3]>>,
    pub dcs: Table<dc::Dc>,
    pub queues: Vec<msg::Queue>,
    pub fonts: font::Fonts,
    /// Finestre principali, la più alta per prima.
    pub tops: Vec<Hwnd>,
    pub active: Hwnd,
    pub focus: Hwnd,
    pub capture: Hwnd,
    /// La finestra sotto il puntatore, se ha chiesto di sapere quando esce (`TrackMouseEvent`).
    pub leave: Hwnd,
    pub mouse: (i32, i32),
    pub cursor: usize,
    pub caret: Option<paint::Caret>,
    /// Cambia ogni volta che una finestra si sposta, si apre o si chiude.
    pub epoch: u32,
    /// I tasti (bit 7 giù, bit 0 acceso): come li vede il messaggio che si sta guardando, e come sono adesso.
    pub keys: [u8; 256],
    pub down: [u8; 256],
    pub atoms: Vec<Vec<u16>>,
    pub clip: clip::Clip,
    pub menus: Table<menu::Menu>,
    /// Un menu aperto dal programma: 0 finché non si sceglie (`menu::track`).
    pub pick: Option<usize>,
    /// Un file chiesto alla persona (`comdlg::choose`): quanti e di che tipo, quando ha scelto.
    pub file: Option<Option<(usize, u32)>>,
    /// Il thread che l'ha chiesto.
    pub asker: u32,
    /// Elenchi di immagini, e a che punto sono i messaggi che passano fra più procedure (`common.rs`).
    pub lists: Table<common::Images>,
    pub deep: Vec<(Hwnd, usize)>,
    /// Gli elenchi con le icone dei file, piccole e grandi (`files.rs`).
    pub kinds: [usize; 2],
    /// I cartellini (`tips.rs`).
    pub tips: Vec<Hwnd>,
    /// Chi vuole sapere le cose prima degli altri, il più nuovo in fondo (`hook.rs`).
    pub hooks: Vec<hook::Hook>,
    /// Chi riceve quello che si trascina, e se il programma sta portando qualcosa (`drag.rs`).
    pub targets: Vec<drag::Target>,
    pub carrying: bool,
    pub landing: Option<drag::Landing>,
}

static LOCK: AtomicU32 = AtomicU32::new(0);
static mut STATE: State = State {
    wnds: Table::new(2),
    desk: 0,
    classes: Vec::new(),
    gdi: Table::new(1),
    icons: Table::new(0),
    accels: Table::new(0),
    dcs: Table::new(3),
    queues: Vec::new(),
    fonts: font::Fonts::new(),
    tops: Vec::new(),
    active: 0,
    focus: 0,
    capture: 0,
    leave: 0,
    mouse: (0, 0),
    cursor: 0,
    caret: None,
    epoch: 0,
    keys: [0; 256],
    down: [0; 256],
    atoms: Vec::new(),
    clip: clip::Clip::new(),
    menus: Table::new(1),
    pick: None,
    file: None,
    asker: 0,
    lists: Table::new(1),
    deep: Vec::new(),
    kinds: [0; 2],
    tips: Vec::new(),
    hooks: Vec::new(),
    targets: Vec::new(),
    carrying: false,
    landing: None,
};

/// Lo stato di tutte le finestre, un thread alla volta. Dentro `f` non si chiama mai il programma, né si rientra qui.
pub fn st<T>(f: impl FnOnce(&mut State) -> T) -> T {
    struct Free;
    impl Drop for Free {
        fn drop(&mut self) {
            LOCK.store(0, Ordering::Release);
        }
    }
    // SAFETY: `LOCK` dà lo stato a uno solo; chi rientra si fermerebbe qui sopra, non lo prenderebbe due volte.
    unsafe {
        while LOCK.compare_exchange_weak(0, 1, Ordering::Acquire, Ordering::Relaxed).is_err() {
            SwitchToThread();
        }
        let _free = Free;
        f(&mut *core::ptr::addr_of_mut!(STATE))
    }
}

// ---- Testi ----

/// Testo di Windows fino allo zero; vuoto se non c'è.
pub unsafe fn units<'a>(p: *const u16) -> &'a [u16] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    core::slice::from_raw_parts(p, n)
}
pub unsafe fn bytes<'a>(p: *const u8) -> &'a [u8] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    core::slice::from_raw_parts(p, n)
}
/// Testo stretto (UTF-8, come dice `GetACP`) in largo, con lo zero in fondo.
pub fn wide(b: &[u8]) -> Vec<u16> {
    let mut v = testo(b);
    v.push(0);
    v
}
/// Se non è UTF-8, `MultiByteToWideChar` (`apps/hcrt/src/k32.rs`) sa che è di un programma vecchio.
pub fn testo(b: &[u8]) -> Vec<u16> {
    if let Ok(s) = core::str::from_utf8(b) { return s.encode_utf16().collect(); }
    let mut v = alloc::vec![0; b.len()];
    // SAFETY: al più un'unità per byte.
    let n = unsafe { MultiByteToWideChar(0, 0, b.as_ptr(), b.len() as i32, v.as_mut_ptr(), b.len() as i32) };
    v.truncate(n.max(0) as usize);
    v
}
pub fn narrow(w: &[u16]) -> Vec<u8> {
    String::from_utf16_lossy(w).into_bytes()
}
/// Copia `s` e uno zero in un posto di `cap` pezzi; quanti ne ha messi, senza lo zero.
pub unsafe fn copy<T: Copy + Default>(s: &[T], to: *mut T, cap: usize) -> usize {
    if to.is_null() || cap == 0 {
        return 0;
    }
    let n = s.len().min(cap - 1);
    core::ptr::copy_nonoverlapping(s.as_ptr(), to, n);
    *to.add(n) = T::default();
    n
}
/// Un testo del programma, stretto o largo.
pub unsafe fn wide_ptr(p: *const u8) -> Vec<u16> {
    wide(bytes(p))
}
/// Un nome che può essere un numero (`MAKEINTRESOURCE`).
pub fn is_num(p: usize) -> bool {
    p < 0x10000
}
pub fn lower(s: &[u16]) -> Vec<u16> {
    String::from_utf16_lossy(s).to_lowercase().encode_utf16().collect()
}
