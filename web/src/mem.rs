//! Quanta memoria e quanta pila restano. Chi ospita il motore dà un contatore dei byte liberi (`Interp::free`), mai più di mezza
//! `RESERVE` oltre il blocco più lungo che può dare; chi ne vuole tanti, o cresce insieme alla pagina, chiede prima se ci stanno.

use crate::math::sqrt;
use alloc::vec::Vec;
use core::cell::Cell;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Questa resta sempre, per finire il lavoro a metà e per il resto del sistema.
pub const RESERVE: usize = 16 << 20;
/// La memoria di chi non dice quanta ne ha.
pub static PLENTY: AtomicUsize = AtomicUsize::new(usize::MAX);

#[derive(Clone, Copy, Debug)]
pub struct Free(pub &'static AtomicUsize);

impl Default for Free {
    fn default() -> Self {
        Free(&PLENTY)
    }
}

impl Free {
    /// C'è posto per altri `n` byte?
    pub fn room(self, n: usize) -> bool {
        self.0.load(Relaxed) >= RESERVE.saturating_add(n)
    }
    /// Una parte su `n` della memoria che c'è adesso.
    pub fn share(self, n: usize) -> usize {
        self.0.load(Relaxed).saturating_sub(RESERVE) / n
    }
}

/// Byte che un elemento o un testo chiede in media agli stili, all'impaginazione e al disegno: chi ne crea li lascia liberi.
pub const EACH: usize = 800;

/// Dov'è arrivata la pila.
#[inline(always)]
pub fn here() -> usize {
    // una variabile vera: `&0` sarebbe una costante, lontana dalla pila
    let x = 0u8;
    core::ptr::from_ref(core::hint::black_box(&x)).addr()
}

/// Quello che può ancora usare chi lavora su una pagina: fin dove scende la pila, e la memoria che deve lasciare.
#[derive(Clone, Copy)]
pub struct Limit {
    pub floor: usize,
    pub free: Free,
    keep: usize,
}

impl Default for Limit {
    fn default() -> Self {
        Limit::new(0, Free::default())
    }
}

impl Limit {
    pub fn new(floor: usize, free: Free) -> Limit {
        Limit { floor, free, keep: RESERVE }
    }
    /// Solo una parte, una su `n`, della memoria che c'è adesso: il resto è di chi lavora dopo. Chi mostra la pagina può
    /// toccare mezza riserva: una pagina che si è presa tutto il resto si vede ancora.
    pub fn part(self, n: usize) -> Limit {
        let now = self.free.0.load(Relaxed);
        Limit { keep: now - now.saturating_sub(RESERVE / 2) / n, ..self }
    }
    /// C'è ancora pila?
    #[inline]
    pub fn deep(self) -> bool {
        here() < self.floor
    }
    /// Quanti byte restano.
    #[inline]
    pub fn left(self) -> usize {
        self.free.0.load(Relaxed).saturating_sub(self.keep)
    }
    /// C'è posto per altri `n` byte?
    #[inline]
    pub fn room(self, n: usize) -> bool {
        self.free.0.load(Relaxed) >= self.keep.saturating_add(n)
    }
    /// Altri `n` in fondo a un elenco ci stanno, anche se deve raddoppiare?
    #[inline]
    pub fn fits<T>(self, v: &Vec<T>, n: usize) -> bool {
        v.len() + n <= v.capacity() || self.room((v.capacity() * 3 + n) * size_of::<T>())
    }
    /// Aggiunge in fondo a un elenco, se ci sta.
    pub fn push<T>(self, v: &mut Vec<T>, x: T) -> bool {
        let ok = self.fits(v, 1);
        if ok {
            v.push(x);
        }
        ok
    }
}

/// Quanto può ancora costare un disegno: memoria, e pixel da toccare. Chi li finisce lascia il resto com'è.
pub struct Meter {
    pub limit: Limit,
    left: Cell<i64>,
}

impl Meter {
    /// Per un disegno grande `area` pixel: ognuno si può toccare un centinaio di volte (le pagine vere non passano la
    /// trentina, disegni e sfocature compresi). I pezzi uno dentro l'altro possono scendere nella pila di mezzo mega.
    pub fn new(free: Free, area: usize) -> Meter {
        Meter { limit: Limit::new(here().saturating_sub(1 << 19), free).part(2), left: Cell::new((64 << 20) + 64 * area as i64) }
    }
    /// I pixel che si possono ancora toccare.
    pub fn left(&self) -> i64 {
        self.left.get()
    }
    /// Se ne toccano altri `n`: falso se sono troppi.
    pub fn spend(&self, n: usize) -> bool {
        self.left.set(self.left.get().saturating_sub_unsigned(n as u64));
        self.left.get() > 0
    }
    /// Un foglio trasparente, se ci sta.
    pub fn sheet(&self, w: i32, h: i32) -> Option<Vec<u32>> {
        let n = usize::try_from(w.max(0) as u64 * h.max(0) as u64).ok()?;
        (self.limit.room(n.saturating_mul(4)) && self.spend(n)).then(|| alloc::vec![0; n])
    }
    /// Un foglio `w`×`h` rimpicciolito quanto basta perché stia in `most` pixel e in metà memoria.
    pub fn fit(&self, w: f32, h: f32, most: usize) -> (i32, i32) {
        let k = sqrt(most.min(self.limit.left() / 8) as f32 / (w * h).max(1.0)).min(1.0);
        ((w * k + 0.5).max(1.0) as i32, (h * k + 0.5).max(1.0) as i32)
    }
}
