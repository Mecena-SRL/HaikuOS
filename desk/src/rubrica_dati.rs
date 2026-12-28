//! La rubrica di sistema, una per persona: un testo vCard (`Contacts.vcf` in `Library`, nella casa
//! cifrata se c'è un utente). La scrive Contatti, le altre app la leggono col permesso
//! (docs/contatti.md). Il kernel la carica e la salva quando cambia, come la rete Wi-Fi.
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::addr_of_mut;

/// Oltre, non è più una rubrica: quanto una di 2000 persone piene, senza foto.
const MAX: usize = 2 << 20;

#[derive(Default)]
struct Store {
    text: String,
    /// Scrittura a pezzi in corso.
    new: Vec<u8>,
    dirty: bool,
}

#[cfg(not(test))]
fn store() -> &'static mut Store {
    static mut STORE: Store = Store { text: String::new(), new: Vec::new(), dirty: false };
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

/// Le prove girano su più thread: a ognuna la sua.
#[cfg(test)]
fn store() -> &'static mut Store {
    std::thread_local!(static S: *mut Store = Box::into_raw(Box::default()));
    // SAFETY: il puntatore è di questo thread e non si libera mai.
    unsafe { &mut *S.with(|s| *s) }
}

/// Dal disco (o vuota, al cambio di persona).
pub fn load(text: &str) {
    let s = store();
    (s.text, s.new, s.dirty) = (text.into(), Vec::new(), false);
}

pub fn file() -> String {
    store().text.clone()
}

pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| s.text.clone())
}

/// Tutta la rubrica nuova in una volta.
pub fn put(text: String) {
    let s = store();
    if s.text != text {
        (s.text, s.dirty) = (text, true);
    }
}

/// Fino a `n` byte da `off`.
pub fn read(off: usize, n: usize) -> Vec<u8> {
    let t = store().text.as_bytes();
    let off = off.min(t.len());
    t[off..t.len().min(off + n)].to_vec()
}

/// Un pezzo che comincia a `off`; vuoto = finito, la rubrica nuova vale da qui.
pub fn write(off: usize, piece: &[u8]) -> bool {
    let s = store();
    if off > s.new.len() || off + piece.len() > MAX {
        return false;
    }
    if piece.is_empty() {
        s.new.truncate(off);
        let Ok(t) = String::from_utf8(core::mem::take(&mut s.new)) else { return false };
        put(t);
    } else {
        s.new.truncate(off);
        s.new.extend_from_slice(piece);
    }
    true
}

#[cfg(test)]
mod test {
    #[test]
    fn a_pezzi() {
        super::load("vecchia");
        assert!(super::write(0, b"nuo") && super::write(3, b"va"));
        assert_eq!(super::file(), "vecchia"); // finché non si chiude, vale quella di prima
        assert!(super::write(5, b""));
        assert_eq!((super::take_change().as_deref(), super::read(2, 4096)), (Some("nuova"), b"ova".to_vec()));
        assert!(!super::write(9, b"x"));
    }
}
