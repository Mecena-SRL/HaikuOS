//! Oggetti di COM: una tabella di funzioni davanti, quanti lo tengono, e quello che è. Per chi li fa e per chi li riceve.
use alloc::boxed::Box;
use core::ops::Deref;
use core::sync::atomic::{AtomicU32, Ordering::*};

/// Non fatto, forma che non ha, argomenti sbagliati.
pub const NOT_DONE: u32 = 0x8000_4001;
pub const NO_FACE: u32 = 0x8000_4002;
pub const BAD: u32 = 0x8007_0057;

/// Una tabella di funzioni.
pub struct Table<const N: usize>(pub [*const (); N]);
// SAFETY: solo indirizzi di funzioni.
unsafe impl<const N: usize> Sync for Table<N> {}

/// Il primo numero e l'ultimo byte di un nome (`IID`): bastano a distinguerli.
pub type Id = (u32, u8);
pub const UNKNOWN: Id = (0, 0x46);
pub unsafe fn id(g: *const u8) -> Id { ((g as *const u32).read_unaligned(), *g.add(15)) }

#[repr(C)]
pub struct Com<T: 'static> {
    pub table: *const (),
    refs: AtomicU32,
    /// I nomi a cui risponde.
    ids: &'static [Id],
    pub it: T,
}
// SAFETY: la tabella non cambia, e quello che c'è dentro dopo la nascita si legge soltanto.
unsafe impl<T> Sync for Com<T> {}

impl<T> Com<T> {
    /// Uno solo per sempre: nessuno lo toglie.
    pub const fn fixed<const N: usize>(table: &'static Table<N>, ids: &'static [Id], it: T) -> Com<T> {
        Com { table: table as *const _ as *const (), refs: AtomicU32::new(1 << 30), ids, it }
    }
}

/// Uno che lo tiene: contato quando nasce, si copia e se ne va.
pub struct Ref<T: 'static>(*mut Com<T>);
impl<T> Ref<T> {
    pub fn new<const N: usize>(table: &'static Table<N>, ids: &'static [Id], it: T) -> Ref<T> {
        Ref(Box::into_raw(Box::new(Com { table: table as *const _ as *const (), refs: AtomicU32::new(1), ids, it })))
    }
    /// Tiene anche questo quello che il programma ha già in mano.
    pub unsafe fn hold(p: *const Com<T>) -> Ref<T> {
        (*p).refs.fetch_add(1, Relaxed);
        Ref(p as *mut _)
    }
    /// Lo dà al programma: ora lo tiene lui.
    pub unsafe fn give(self, out: *mut *mut Com<T>) -> u32 {
        *out = self.0;
        core::mem::forget(self);
        0
    }
    pub fn at(&self) -> *mut Com<T> { self.0 }
}
impl<T> Deref for Ref<T> {
    type Target = T;
    // SAFETY: finché c'è un `Ref` l'oggetto c'è.
    fn deref(&self) -> &T { unsafe { &(*self.0).it } }
}
impl<T> Clone for Ref<T> {
    fn clone(&self) -> Ref<T> { unsafe { Ref::hold(self.0) } }
}
impl<T> Drop for Ref<T> {
    fn drop(&mut self) { unsafe { release(self.0); } }
}

/// Le tre funzioni di tutti.
pub unsafe extern "system" fn ask<T>(p: *mut Com<T>, g: *const u8, out: *mut *mut Com<T>) -> u32 {
    let ok = id(g) == UNKNOWN || (*p).ids.contains(&id(g));
    *out = if ok { p } else { core::ptr::null_mut() };
    if ok { add(p); 0 } else { NO_FACE }
}
pub unsafe extern "system" fn add<T>(p: *mut Com<T>) -> u32 { (*p).refs.fetch_add(1, Relaxed) + 1 }
pub unsafe extern "system" fn release<T>(p: *mut Com<T>) -> u32 {
    let n = (*p).refs.fetch_sub(1, AcqRel) - 1;
    if n == 0 { drop(Box::from_raw(p)); }
    n
}

/// I posti delle tabelle dove non c'è niente da fare: una funzione che risponde solo `R`. A 32 bit è lei a togliere dallo stack i
/// suoi argomenti: sono `n` parole, con l'oggetto.
macro_rules! mute {
    ($($n:literal $f:ident $($a:ident)*;)*) => {
        $(unsafe extern "system" fn $f<const R: u32>($($a: usize),*) -> u32 { R })*
        pub const fn mute<const R: u32>(n: usize) -> *const () { match n { $($n => $f::<R> as *const (),)* _ => panic!() } }
    };
}
mute! {
    1 m1 _a;
    2 m2 _a _b;
    3 m3 _a _b _c;
    4 m4 _a _b _c _d;
    5 m5 _a _b _c _d _e;
    6 m6 _a _b _c _d _e _f;
    7 m7 _a _b _c _d _e _f _g;
    8 m8 _a _b _c _d _e _f _g _h;
    9 m9 _a _b _c _d _e _f _g _h _i;
    10 m10 _a _b _c _d _e _f _g _h _i _j;
}

/// Uno del programma: si chiama per posto nella tabella (`call!`).
#[derive(PartialEq)]
pub struct Alien(pub *mut *const usize);
// SAFETY: contarlo è lecito da ogni thread; il resto lo decide chi lo ha scritto.
unsafe impl Send for Alien {}
unsafe impl Sync for Alien {}
impl Alien {
    pub unsafe fn hold(p: *mut *const usize) -> Alien { call!(p, 1, () -> u32); Alien(p) }
}
impl Clone for Alien {
    fn clone(&self) -> Alien { unsafe { Alien::hold(self.0) } }
}
impl Drop for Alien {
    fn drop(&mut self) { unsafe { call!(self.0, 2, () -> u32); } }
}
