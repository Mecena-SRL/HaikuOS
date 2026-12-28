//! Che macchina è, per «Informazioni»: processore, memoria e grafica. Il kernel dà una funzione
//! (come `net::set_stato`); senza kernel resta vuoto e l'app mostra solo ciò che sa la scrivania.
use alloc::{string::String, vec::Vec};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

#[derive(Clone, Default)]
pub struct Hw {
    /// Nome del processore e, sotto, i dettagli (livello, istruzioni vettoriali, cache).
    pub cpu: String,
    pub cpu_detail: String,
    pub cores: u16,
    pub ram_mb: u32,
    /// Una voce per scheda grafica, coi miliardi di operazioni al secondo: 0 se non calcola.
    pub gpus: Vec<(String, u64)>,
    /// Una voce per scheda audio che suona.
    pub audio: Vec<String>,
    /// «x86-64», «ARM64»; vuoto se il kernel non lo dice.
    pub arch: &'static str,
}

pub type HwFn = fn() -> Hw;

static HW: AtomicPtr<()> = AtomicPtr::new(null_mut());

/// Collega la descrizione della macchina del kernel.
pub fn set(f: HwFn) {
    HW.store(f as *mut (), Ordering::Relaxed);
}

/// La macchina, o `None` se il kernel non la dà.
pub fn get() -> Option<Hw> {
    let p = HW.load(Ordering::Relaxed);
    if p.is_null() {
        return None;
    }
    // SAFETY: `p` arriva solo da `set`, che vi scrive un `HwFn`.
    let f: HwFn = unsafe { core::mem::transmute::<*mut (), HwFn>(p) };
    Some(f())
}

/// «Intel(R) Core(TM) i7-1165G7 CPU @ 2.80GHz» → «Intel Core i7-1165G7»: senza marchi, frequenza e
/// «CPU» o «Processor» in fondo (il nome che il processore dichiara è pieno di rumore).
pub fn tidy(s: &str) -> String {
    let s = s.split(" @ ").next().unwrap_or(s);
    let s = s.replace("(R)", "").replace("(TM)", "").replace("(r)", "").replace("(tm)", "");
    let mut w: Vec<&str> = s.split_whitespace().collect();
    // Solo in fondo: «Xeon CPU E5-2680» e «QEMU Virtual CPU» restano com'è.
    while w.last().is_some_and(|l| matches!(*l, "CPU" | "Processor")) {
        w.pop();
    }
    w.join(" ")
}

/// Il disco di casa: (byte ancora scrivibili, spazio occupato in centesimi).
pub type DiscoFn = fn() -> Option<(u64, u8)>;

static DISCO: AtomicPtr<()> = AtomicPtr::new(null_mut());

pub fn set_disco(f: DiscoFn) {
    DISCO.store(f as *mut (), Ordering::Relaxed);
}

/// `None` se il kernel non lo sa: allora non si mostra niente.
pub fn disco() -> Option<(u64, u8)> {
    let p = DISCO.load(Ordering::Relaxed);
    if p.is_null() {
        return None;
    }
    // SAFETY: `p` arriva solo da `set_disco`, che vi scrive un `DiscoFn`.
    let f: DiscoFn = unsafe { core::mem::transmute::<*mut (), DiscoFn>(p) };
    f()
}
