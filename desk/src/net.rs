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

/// Una rete Wi-Fi vista dalla scansione.
pub struct Rete {
    pub nome: String,
    pub canale: u8,
    /// Segnale in dBm.
    pub segnale: i8,
    /// Serve una password (WPA2/WPA3); false = aperta.
    pub protetta: bool,
    /// Il sistema sa collegarsi (aperta, WPA2, WPA3).
    pub ok: bool,
}

pub type CercaFn = fn() -> Vec<Rete>;
pub type CollegaFn = fn(&str, &str) -> Result<(), &'static str>;

static CERCA: AtomicPtr<()> = AtomicPtr::new(null_mut());
static COLLEGA: AtomicPtr<()> = AtomicPtr::new(null_mut());

/// Collega scansione e collegamento Wi-Fi del kernel.
pub fn set_wifi(cerca: CercaFn, collega: CollegaFn) {
    CERCA.store(cerca as *mut (), Ordering::Relaxed);
    COLLEGA.store(collega as *mut (), Ordering::Relaxed);
}

/// Il kernel ha una radio Wi-Fi?
pub fn ha_wifi() -> bool {
    !CERCA.load(Ordering::Relaxed).is_null()
}

/// Scansione (blocca per circa un secondo e mezzo).
pub fn cerca() -> Vec<Rete> {
    let p = CERCA.load(Ordering::Relaxed);
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: `p` arriva solo da `set_wifi`, che vi scrive un `CercaFn`.
    let f: CercaFn = unsafe { core::mem::transmute::<*mut (), CercaFn>(p) };
    f()
}

/// Si collega alla rete `nome` (password vuota se aperta).
pub fn collega(nome: &str, password: &str) -> Result<(), &'static str> {
    let p = COLLEGA.load(Ordering::Relaxed);
    if p.is_null() {
        return Err("nessuna radio Wi-Fi");
    }
    // SAFETY: `p` arriva solo da `set_wifi`, che vi scrive un `CollegaFn`.
    let f: CollegaFn = unsafe { core::mem::transmute::<*mut (), CollegaFn>(p) };
    f(nome, password)
}

/// HaikuNet (Server › Accesso remoto): abbinamento e NAS fidati, dal kernel (`x86/kernel/src/hnet.rs`).
pub struct Hnet {
    /// Il NAS che aspetta di essere abbinato: nome dichiarato e codice a 6 cifre.
    pub pending: fn() -> Option<(String, u32)>,
    /// Il codice coincide sui due schermi: abbina.
    pub approve: fn(u32) -> bool,
    /// Lascia perdere l'abbinamento in attesa.
    pub reject: fn(),
    /// I NAS abbinati.
    pub peers: fn() -> Vec<String>,
    /// Toglie un NAS abbinato.
    pub remove: fn(&str) -> bool,
}

static HNET: AtomicPtr<Hnet> = AtomicPtr::new(null_mut());

pub fn set_hnet(h: &'static Hnet) {
    HNET.store(h as *const Hnet as *mut Hnet, Ordering::Relaxed);
}

pub fn hnet() -> Option<&'static Hnet> {
    // SAFETY: il puntatore arriva solo da `set_hnet`, che vi mette un riferimento `'static`.
    unsafe { HNET.load(Ordering::Relaxed).as_ref() }
}
