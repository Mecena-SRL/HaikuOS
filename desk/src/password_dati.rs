//! Cassaforte di Password (`/Library/Passwords`, formato `HPW1` di `haiku_password::vault`). Il
//! kernel dà la chiave (`set_key`, nata a caso al primo avvio e tenuta in `/Library/PasswordsKey`),
//! un seme (`set_random`) e il file (`load`); scrive quando cambia (`take_change`). Finché la
//! cassaforte non è un processo isolato con la chiave nella casa cifrata dell'utente, la protezione
//! vera è quella del disco (docs/password.md §7).
use alloc::vec::Vec;
use core::ptr::addr_of_mut;
use haiku_password::vault::{self, Item};

struct Store {
    file: Vec<u8>,
    key: Option<[u8; 32]>,
    random: [u8; 32],
    dirty: bool,
}

static mut STORE: Store = Store { file: Vec::new(), key: None, random: [0; 32], dirty: false };

fn store() -> &'static mut Store {
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

pub fn load(file: &[u8]) {
    store().file = file.into();
}

pub fn set_key(k: [u8; 32]) {
    store().key = Some(k);
}

pub fn set_random(seed: [u8; 32]) {
    store().random = seed;
}

pub fn random() -> [u8; 32] {
    store().random
}

/// Senza chiave (anteprime, prove) le voci vivono solo con la finestra.
pub fn saved() -> bool {
    store().key.is_some()
}

/// Le voci salvate; `None` se il file non si apre con questa chiave.
pub fn items() -> Option<Vec<Item>> {
    let s = store();
    match (&s.key, s.file.is_empty()) {
        (_, true) | (None, _) => Some(Vec::new()),
        (Some(k), false) => vault::open(k, &s.file).ok(),
    }
}

/// Le voci cambiate: si sigillano e il kernel le scrive.
pub fn save(items: &[Item], rng: &mut dyn FnMut(&mut [u8])) {
    let s = store();
    if let Some(k) = s.key {
        s.file = vault::seal(&k, items, rng);
        s.dirty = true;
    }
}

pub fn take_change() -> Option<Vec<u8>> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| s.file.clone())
}
