//! Due controller dei Mac con processore Intel. Parlano sulle porte del processore o, coi modelli
//! più nuovi (chip T2), in memoria: chi chiama dà l'accesso ai registri ([`Regs`]).
//!
//! - [`smc`]: ventole, temperature, luce dei tasti.
//! - [`gmux`]: nei MacBook Pro con due schede grafiche, la luce dello schermo e quale delle due lo pilota.
//!
//! Fatti da Linux: `applesmc.c` e `apple-gmux.c` 7.4 (GPL-2.0), `macsmc-acpi.c` di t2linux
//! (GPL-2.0 o MIT). Codice nostro.
#![no_std]

pub mod gmux;
pub mod smc;

/// Registri di un controller, contati dal suo inizio.
pub trait Regs {
    fn r8(&mut self, at: u32) -> u8;
    fn w8(&mut self, at: u32, v: u8);
    fn r32(&mut self, at: u32) -> u32;
    fn w32(&mut self, at: u32, v: u32);
    fn now_us(&mut self) -> u64;
}

pub(crate) fn wait<R: Regs>(r: &mut R, us: u64, mut ok: impl FnMut(&mut R) -> bool) -> bool {
    let end = r.now_us() + us;
    loop {
        if ok(r) {
            return true;
        }
        if r.now_us() > end {
            return false;
        }
        core::hint::spin_loop();
    }
}
