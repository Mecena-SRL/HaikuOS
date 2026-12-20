//! Dati di Messaggi (`/Library/Messages`): chiavi di Trama, sessioni, conversazioni. Il kernel li
//! legge all'avvio (`load`), dà un seme casuale se non c'è (`set_random`) e li scrive quando
//! cambiano (`take_change`), come impostazioni e permessi. Contengono segreti: finché la
//! cassaforte non è un processo isolato, la protezione è quella del disco dell'utente.
use alloc::string::String;
use core::ptr::addr_of_mut;

struct Store {
    text: String,
    random: Option<[u8; 32]>,
    dirty: bool,
}

static mut STORE: Store = Store { text: String::new(), random: None, dirty: false };

fn store() -> &'static mut Store {
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

/// Testo di `/Library/Messages`.
pub fn load(text: &str) {
    store().text = text.into();
}

/// Seme casuale del kernel, usato solo se non ci sono ancora chiavi salvate.
pub fn set_random(seed: [u8; 32]) {
    store().random = Some(seed);
}

pub fn text() -> &'static str {
    &store().text
}

pub fn random() -> Option<[u8; 32]> {
    store().random
}

/// Un'app ha cambiato i dati: da salvare.
pub fn put(text: String) {
    let s = store();
    if s.text != text {
        s.text = text;
        s.dirty = true;
    }
}

pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| s.text.clone())
}
