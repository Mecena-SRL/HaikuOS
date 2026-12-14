//! Primo avvio delle Impostazioni (Carta e luce, fase 3): i cinque passi si mostrano una volta sola.
//! Il segno sta in `/Library/Setup` (una riga: `fatto`), salvato come i permessi.
use alloc::string::String;
use core::ptr::addr_of_mut;

struct Store {
    done: bool,
    dirty: bool,
}

static mut STORE: Store = Store { done: false, dirty: false };

fn store() -> &'static mut Store {
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

/// Il primo avvio è già stato fatto (o saltato).
pub fn is_done() -> bool {
    store().done
}

/// Segna il primo avvio come fatto (anche con «Salta»).
pub fn finish() {
    let s = store();
    if !s.done {
        s.done = true;
        s.dirty = true;
    }
}

/// Testo di `/Library/Setup`.
pub fn load(text: &str) {
    store().done = text.trim() == "fatto";
}

/// Testo da salvare, se il segno è cambiato dall'ultima chiamata.
pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| String::from("fatto\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn primo_avvio_si_salva_una_volta() {
        super::finish();
        assert!(super::is_done());
        assert_eq!(super::take_change().as_deref(), Some("fatto\n"));
        assert_eq!(super::take_change(), None);
    }
}
