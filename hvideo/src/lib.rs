//! Motore video di HaikuOS (docs/video.md): VP8, VP9, colori e misura di quel che si vede. Rust puro, stessi bit ovunque; i cicli
//! pesanti usano SSE2 (sempre), AVX2 (se c'è) o NEON. Il lavoro si divide fra i processori con [`Team`].
#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};

pub mod bits;
pub mod color;
mod edge;
mod mc;
mod simd;
#[cfg(target_feature = "simd128")]
mod sse;
pub mod vp8;
mod vp8tab;
pub mod vp9;

pub use simd::{V, VETTORI};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated,
    Corrupt,
    Unsupported,
    TooLarge,
}

pub type R<T> = Result<T, Error>;

/// Formati che si sanno decodificare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Vp8,
    Vp9,
}

/// Decodificatore di un flusso: un pacchetto per chiamata, in ordine.
pub enum Decoder {
    Vp8(vp8::Decoder),
    Vp9(vp9::Decoder),
}

impl Decoder {
    /// Rifiuta i fotogrammi con più di `max` pixel.
    pub fn new(codec: Codec, max: usize) -> Decoder {
        match codec {
            Codec::Vp8 => Decoder::Vp8(vp8::Decoder::new(max)),
            Codec::Vp9 => Decoder::Vp9(vp9::Decoder::new(max)),
        }
    }

    /// Da adesso i fotogrammi possono prendere al più `bytes` di memoria nuova: uno che ne vuole di più è `TooLarge`.
    pub fn room(&mut self, bytes: usize) {
        match self {
            Decoder::Vp8(d) => d.pool.room = bytes,
            Decoder::Vp9(d) => d.pool.room = bytes,
        }
    }

    /// `None` se il pacchetto non mostra niente (serve solo ai prossimi). Dopo un errore si può continuare: l'immagine
    /// torna giusta al prossimo fotogramma chiave.
    pub fn decode(&mut self, packet: &[u8], team: &dyn Team) -> R<Option<Arc<Frame>>> {
        match self {
            Decoder::Vp8(d) => d.decode(packet),
            Decoder::Vp9(d) => d.decode(packet, team),
        }
    }
}

/// Un piano di campioni a 8 bit, `s` byte per riga. In fondo ci sono [`SPARE`] byte in più.
#[derive(Debug, PartialEq)]
pub struct Plane {
    pub s: usize,
    pub d: Vec<u8>,
}

/// I cicli leggono a gruppi e possono passare di tanto la fine di una riga.
pub(crate) const SPARE: usize = 64;

/// Fotogramma decodificato, YUV 4:2:0. I piani sono larghi quanto i superblocchi: si vedono solo `w`×`h` pixel.
#[derive(Debug, PartialEq)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub p: [Plane; 3],
    /// Colori BT.709 (alta definizione), se no BT.601.
    pub bt709: bool,
    /// Valori da 0 a 255, se no 16-235.
    pub full: bool,
}

impl Frame {
    /// Piani allineati a `al` pixel di luma.
    pub(crate) fn new(w: usize, h: usize, al: usize) -> Frame {
        let (aw, ah) = (w.next_multiple_of(al), h.next_multiple_of(al));
        let pl = |w: usize, h: usize| Plane { s: w, d: vec![0; w * h + SPARE] };
        Frame { w, h, p: [pl(aw, ah), pl(aw / 2, ah / 2), pl(aw / 2, ah / 2)], bt709: false, full: false }
    }

    /// Righe e colonne visibili del piano `k`.
    pub fn size(&self, k: usize) -> (usize, usize) {
        if k == 0 {
            (self.w, self.h)
        } else {
            (self.w.div_ceil(2), self.h.div_ceil(2))
        }
    }

    /// La riga `y` del piano `k`, solo la parte visibile.
    pub fn row(&self, k: usize, y: usize) -> &[u8] {
        let p = &self.p[k];
        &p.d[y * p.s..][..self.size(k).0]
    }

    /// I tre piani visibili uno dopo l'altro (I420).
    pub fn i420(&self) -> Vec<u8> {
        let mut o = Vec::new();
        for k in 0..3 {
            (0..self.size(k).1).for_each(|y| o.extend_from_slice(self.row(k, y)));
        }
        o
    }
}

/// I piani del fotogramma in costruzione, scritti da più processori: tile e righe del filtro non si sovrappongono.
pub(crate) struct Planes<'a>([(*mut u8, usize, usize); 3], core::marker::PhantomData<&'a mut Frame>);

// SAFETY: chi scrive da più processori lo fa in pezzi che non si toccano.
unsafe impl Sync for Planes<'_> {}

impl<'a> Planes<'a> {
    pub fn new(f: &'a mut Frame) -> Self {
        Planes(f.p.each_mut().map(|p| (p.d.as_mut_ptr(), p.d.len(), p.s)), core::marker::PhantomData)
    }

    #[inline(always)]
    pub fn stride(&self, pl: usize) -> usize {
        self.0[pl].2
    }

    /// Puntatore al pixel (`x`, `y`), controllato che da lì ci siano `w`×`h` pixel.
    #[inline(always)]
    pub fn area(&self, pl: usize, x: usize, y: usize, w: usize, h: usize) -> *mut u8 {
        let (p, n, s) = self.0[pl];
        assert!(x + w <= s && (y + h) * s <= n);
        // SAFETY: appena controllato.
        unsafe { p.add(y * s + x) }
    }
}

/// Fotogrammi già usati, pronti per il prossimo: niente memoria nuova (da azzerare) a ogni fotogramma.
pub(crate) struct Pool {
    all: Vec<Arc<Frame>>,
    /// Byte che si possono ancora prendere.
    pub room: usize,
}

impl Default for Pool {
    fn default() -> Pool {
        Pool { all: Vec::new(), room: usize::MAX }
    }
}

impl Pool {
    /// Conta `n` byte nuovi.
    pub fn ask(&mut self, n: usize) -> R<()> {
        self.room = self.room.checked_sub(n).ok_or(Error::TooLarge)?;
        Ok(())
    }

    /// Un fotogramma che nessun altro tiene; dentro ci sono pixel vecchi.
    pub fn take(&mut self, w: usize, h: usize, al: usize) -> R<Arc<Frame>> {
        self.all.retain(|f| Arc::strong_count(f) > 1 || (f.w, f.h) == (w, h));
        if let Some(i) = self.all.iter().position(|f| Arc::strong_count(f) == 1) {
            return Ok(self.all.swap_remove(i));
        }
        self.ask(w.next_multiple_of(al) * h.next_multiple_of(al) / 2 * 3)?;
        Ok(Arc::new(Frame::new(w, h, al)))
    }

    /// Rimette nel mazzo il fotogramma: torna libero quando chi lo usa lo lascia.
    pub fn put(&mut self, f: &Arc<Frame>) {
        self.all.push(f.clone());
    }
}

/// Chi divide il lavoro fra i processori.
pub trait Team: Sync {
    /// Quanti lavori vanno avanti insieme.
    fn cores(&self) -> usize {
        1
    }
    /// Chiama `f(0)` … `f(n - 1)`, ognuna una volta, prese in ordine: chi aspetta un lavoro col numero più basso lo trova
    /// sempre già cominciato. Torna quando sono finite tutte.
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync));
}

/// Divide `items` fra i processori di [`team`]: `f` riceve ogni elemento una volta sola.
pub fn share<T: Send>(items: &mut [T], f: impl Fn(&mut T) + Sync) {
    struct All<T>(*mut T);
    // SAFETY: ogni elemento va a un lavoro solo (sotto), e `T` può passare di processore.
    unsafe impl<T: Send> Sync for All<T> {}
    impl<T> All<T> {
        fn at(&self, i: usize) -> *mut T {
            self.0.wrapping_add(i)
        }
    }
    let n = items.len();
    if n < 2 || team().cores() < 2 {
        return items.iter_mut().for_each(f);
    }
    let all = All(items.as_mut_ptr());
    let taken: Vec<core::sync::atomic::AtomicBool> = (0..n).map(|_| Default::default()).collect();
    team().each(n, &|i| {
        // Anche se una squadra sbagliata chiamasse due volte lo stesso numero, la seconda non fa niente.
        if i < n && !taken[i].swap(true, Ordering::AcqRel) {
            // SAFETY: dentro `items`, preso una volta sola, e `each` torna quando sono finiti tutti.
            f(unsafe { &mut *all.at(i) });
        }
    });
}

/// Una consegna fra processori: uno la dà, una volta sola, e chi la aspetta poi la legge.
pub struct Hand<T> {
    /// 0 vuota, 1 qualcuno la sta scrivendo, 2 consegnata.
    state: core::sync::atomic::AtomicU8,
    x: core::cell::UnsafeCell<Option<T>>,
}

// SAFETY: scrive solo chi porta lo stato da 0 a 1; si legge solo dopo il 2, quando nessuno scrive più.
unsafe impl<T: Send + Sync> Sync for Hand<T> {}

impl<T> Default for Hand<T> {
    fn default() -> Self {
        Hand { state: Default::default(), x: core::cell::UnsafeCell::new(None) }
    }
}

impl<T> Hand<T> {
    /// Consegna `x`; se c'è già una consegna non fa niente.
    pub fn give(&self, x: T) {
        if self.state.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_ok() {
            // SAFETY: vedi `Sync`.
            unsafe { *self.x.get() = Some(x) };
            self.state.store(2, Ordering::Release);
        }
    }

    pub fn get(&self) -> Option<&T> {
        // SAFETY: vedi `Sync`.
        if self.state.load(Ordering::Acquire) == 2 { unsafe { (*self.x.get()).as_ref() } } else { None }
    }

    /// Aspetta la consegna. Chi la dà deve essere già partito: in una squadra, un lavoro con un numero più basso.
    pub fn wait(&self) -> &T {
        loop {
            if let Some(x) = self.get() {
                return x;
            }
            core::hint::spin_loop();
        }
    }

    pub fn into_inner(self) -> Option<T> {
        self.x.into_inner()
    }
}

/// Un processore solo.
pub struct Solo;

impl Team for Solo {
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        (0..n).for_each(f)
    }
}

static TEAM: AtomicPtr<&'static dyn Team> = AtomicPtr::new(core::ptr::null_mut());

/// Dà a tutto il sistema i processori su cui dividere il lavoro: lo fa il kernel all'avvio.
pub fn set_team(t: &'static &'static dyn Team) {
    TEAM.store(t as *const _ as *mut _, Ordering::Release);
}

/// I processori di [`set_team`], se no quello di chi chiama.
pub fn team() -> &'static dyn Team {
    // SAFETY: nullo, o un riferimento `'static` messo da `set_team`.
    unsafe { TEAM.load(Ordering::Acquire).as_ref() }.map_or(&Solo, |t| *t)
}

/// 0 non ancora chiesto alla CPU, 1 senza AVX2, 2 con AVX2.
#[cfg(target_arch = "x86_64")]
static HAVE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Per le prove: da ora solo SSE2, come su una CPU vecchia.
#[doc(hidden)]
pub fn no_avx2() {
    #[cfg(target_arch = "x86_64")]
    HAVE.store(1, core::sync::atomic::Ordering::Relaxed);
}

/// Ci sono le istruzioni AVX2, accese dal sistema. Si chiede alla CPU una volta sola.
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) fn avx2() -> bool {
    use core::sync::atomic::Ordering::Relaxed;
    #[cold]
    fn ask() -> bool {
        use core::arch::x86_64::*;
        // OSXSAVE e AVX, poi XCR0 con SSE e AVX, poi AVX2 dalla foglia 7.
        #[allow(unused_unsafe)]
        let has = unsafe {
            let c = __cpuid(1).ecx;
            __cpuid(0).eax >= 7 && c >> 27 & 3 == 3 && xcr0() & 6 == 6 && __cpuid_count(7, 0).ebx >> 5 & 1 == 1
        };
        HAVE.store(1 + has as u8, Relaxed);
        has
    }
    /// # Safety
    /// CR4.OSXSAVE deve essere acceso (bit 27 di CPUID 1).
    unsafe fn xcr0() -> u32 {
        let lo: u32;
        core::arch::asm!("xgetbv", in("ecx") 0u32, out("eax") lo, out("edx") _, options(nomem, nostack, preserves_flags));
        lo
    }
    match HAVE.load(Relaxed) {
        0 => ask(),
        v => v == 2,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn una_consegna_sola() {
        let h = super::Hand::default();
        assert!(h.get().is_none());
        std::thread::scope(|s| {
            s.spawn(|| assert!(*h.wait() < 2));
            s.spawn(|| h.give(0));
            s.spawn(|| h.give(1));
        });
        let x = *h.wait();
        h.give(7);
        assert_eq!(h.into_inner(), Some(x));
    }

    #[test]
    fn ognuno_una_volta_sola() {
        let mut v = [0u32; 100];
        super::share(&mut v, |x| *x += 1);
        assert_eq!(v, [1; 100]);
    }
}
