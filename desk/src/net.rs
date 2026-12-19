//! Stato della rete per le Impostazioni (Carta e luce, fase 4): il kernel dà l'elenco delle schede
//! con un indirizzo, come `apps::web::set_net` dà le connessioni. Senza kernel l'elenco è vuoto.
use alloc::{string::String, vec::Vec};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

/// Una scheda di rete con l'indirizzo ottenuto (DHCP).
pub struct Scheda {
    pub nome: String,
    pub ip: [u8; 4],
    pub router: Option<[u8; 4]>,
    pub dns: Option<[u8; 4]>,
}

pub type StatoFn = fn() -> Vec<Scheda>;

static STATO: AtomicPtr<()> = AtomicPtr::new(null_mut());

/// Collega l'elenco delle schede del kernel.
pub fn set_stato(f: StatoFn) {
    STATO.store(f as *mut (), Ordering::Relaxed);
}

/// Schede con un indirizzo, o nessuna se il kernel non le dà.
pub fn schede() -> Vec<Scheda> {
    let p = STATO.load(Ordering::Relaxed);
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: `p` arriva solo da `set_stato`, che vi scrive uno `StatoFn`.
    let f: StatoFn = unsafe { core::mem::transmute::<*mut (), StatoFn>(p) };
    f()
}

/// «a.b.c.d».
pub fn ip(a: [u8; 4]) -> String {
    alloc::format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3])
}
