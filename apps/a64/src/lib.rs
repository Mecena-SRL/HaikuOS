//! Il processore Arm a 64 bit dentro un processore Intel (docs/compat-layer.md §0.4): `step` esegue un'istruzione alla
//! volta e fa da riferimento; `jit` traduce le più usate in istruzioni Intel, e per le altre chiama `step`.
//! Gli indirizzi del programma sono quelli veri. Ci sono le istruzioni di un Apple M1.
#![no_std]
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments, clippy::type_complexity)]
extern crate alloc;

mod crypto;
mod fp;
mod int;
pub mod jit;
mod mem;
mod simd;
mod vec;
pub mod x86;

/// Lo stato di un thread del programma. L'ordine dei campi lo conosce `jit`.
#[repr(C, align(64))]
#[derive(Clone)]
pub struct Cpu {
    /// Il 31 è la pila (dove l'istruzione intende «zero» ci pensa `r`).
    pub x: [u64; 32],
    pub v: [u128; 32],
    pub pc: u64,
    /// N, Z, C come li mette `lahf` in AH (bit 15, 14, 8) e V nel bit 0: così `jit` li salva e li rimette in fretta.
    pub flags: u64,
    pub fpcr: u64,
    /// Le variabili del thread (`TPIDR_EL0`, `TPIDRRO_EL0`).
    pub tls: [u64; 2],
    /// L'ultima lettura esclusiva: dove, e che cosa c'era.
    pub hold: (u64, u128),
    /// L'ora in nanosecondi (`CNTVCT_EL0`).
    pub clock: fn() -> u64,
    /// Chi fa quello che sta fuori dal testo dei programmi (`pc` è lì): le nostre funzioni. Dà il posto di un ponte già
    /// fatto (`jit::thunk`), o niente se ha già risposto lui e `pc` è dove si va avanti.
    pub call: unsafe fn(*mut Cpu) -> *const usize,
    /// Chi risponde a `svc`, `brk` e alle istruzioni che non esistono.
    pub trouble: unsafe fn(*mut Cpu, Stop),
    /// La nostra pila all'ultimo ingresso (`jit::enter`), e dov'è adesso: chi cambia questi due salta fuori da più chiamate.
    pub base: u64,
    pub top: u64,
    /// L'istruzione che `step` sta facendo, o 0: serve a chi arriva con un segnale.
    pub busy: u64,
    /// Gli indirizzi già trovati fuori dall'area di chi salta: indirizzo, e posto da cui leggere la traduzione.
    pub near: [[u64; 2]; NEAR],
}
pub(crate) const NEAR: usize = 512;
fn nobody(_: *mut Cpu) -> *const usize { panic!("a64: nessuno risponde") }
unsafe fn lost(c: *mut Cpu, s: Stop) { panic!("a64: {s:?} a {:x}", (*c).pc) }

/// Perché `step` non è andato avanti: `pc` resta sull'istruzione.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stop { Svc(u16), Brk(u16), Undefined }
pub type Step = Result<(), Stop>;

pub const N: u64 = 1 << 15;
pub const Z: u64 = 1 << 14;
pub const C: u64 = 1 << 8;
pub const V: u64 = 1;

impl Cpu {
    pub const fn new(clock: fn() -> u64) -> Cpu {
        Cpu { x: [0; 32], v: [0; 32], pc: 0, flags: 0, fpcr: 0, tls: [0; 2], hold: (0, 0), clock, call: nobody, trouble: lost, base: 0, top: 0, busy: 0, near: [[0; 2]; NEAR] }
    }
    pub(crate) fn r(&self, n: u32) -> u64 { if n == 31 { 0 } else { self.x[n as usize] } }
    pub(crate) fn set(&mut self, n: u32, wide: bool, v: u64) { if n != 31 { self.x[n as usize] = if wide { v } else { v as u32 as u64 }; } }
    /// N, Z, C, V in quattro bit, come li scrive Arm.
    pub fn nzcv(&self) -> u32 {
        let b = |m: u64, k: u32| ((self.flags & m != 0) as u32) << k;
        b(N, 3) | b(Z, 2) | b(C, 1) | b(V, 0)
    }
    pub fn set_nzcv(&mut self, f: u32) {
        let b = |k: u32, m: u64| if f >> k & 1 != 0 { m } else { 0 };
        self.flags = b(3, N) | b(2, Z) | b(1, C) | b(0, V);
    }
    pub(crate) fn cond(&self, c: u32) -> bool {
        let f = |m: u64| self.flags & m != 0;
        let v = match c >> 1 {
            0 => f(Z),
            1 => f(C),
            2 => f(N),
            3 => f(V),
            4 => f(C) && !f(Z),
            5 => f(N) == f(V),
            6 => !f(Z) && f(N) == f(V),
            _ => return true,
        };
        v != (c & 1 != 0)
    }
}

pub(crate) const fn bits(i: u32, at: u32, n: u32) -> u32 { i >> at & ((1 << n) - 1) }
pub(crate) const fn sext(v: u64, n: u32) -> u64 { ((v << (64 - n)) as i64 >> (64 - n)) as u64 }

/// Esegue l'istruzione `i`, che sta in `c.pc`, e porta `pc` alla prossima.
pub unsafe fn step(c: &mut Cpu, i: u32) -> Step {
    let at = c.pc;
    c.pc = at.wrapping_add(4);
    let r = match i >> 25 & 15 {
        8 | 9 => int::immediate(c, i),
        10 | 11 => int::branch(c, i),
        4 | 6 | 12 | 14 => mem::access(c, i),
        5 | 13 => int::register(c, i),
        7 | 15 => simd::simd(c, i),
        _ => Err(Stop::Undefined),
    };
    if r.is_err() { c.pc = at; }
    r
}
