//! Dati di Messaggi (`/Library/Messages`): chiavi di Trama, sessioni, conversazioni. Il kernel li
//! legge all'avvio (`load`), dà un seme casuale se non c'è (`set_random`) e li scrive quando
//! cambiano (`take_change`), come impostazioni e permessi. Contengono segreti: finché la
//! cassaforte non è un processo isolato, la protezione è quella del disco dell'utente.
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::addr_of_mut;

struct Store {
    text: String,
    random: Option<[u8; 32]>,
    dirty: bool,
    /// Buste da portare al relay (cassetta di destinazione, busta) e buste ritirate da aprire.
    out: Vec<([u8; 32], Vec<u8>)>,
    inbox: Vec<Vec<u8>>,
    /// La mia cassetta, da ritirare dal relay.
    mailbox: Option<[u8; 32]>,
    /// File che un'altra app vuole mandare (nome, byte): Messaggi lo prende e lo spedisce nella chat aperta.
    share: Option<(String, Vec<u8>)>,
}

static mut STORE: Store = Store { text: String::new(), random: None, dirty: false, out: Vec::new(), inbox: Vec::new(), mailbox: None, share: None };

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

/// Messaggi mette una busta in uscita; la rete (kernel) la porta al relay con `take_outbox`.
pub fn send(to: [u8; 32], blob: Vec<u8>) {
    store().out.push((to, blob));
}

pub fn take_outbox() -> Vec<([u8; 32], Vec<u8>)> {
    core::mem::take(&mut store().out)
}

/// La rete dà le buste ritirate dalla mia cassetta.
pub fn push_inbox(blob: Vec<u8>) {
    store().inbox.push(blob);
}

pub fn take_inbox() -> Vec<Vec<u8>> {
    core::mem::take(&mut store().inbox)
}

/// Messaggi dichiara la cassetta da ritirare (cambia solo se cambia l'identità).
pub fn set_mailbox(m: [u8; 32]) {
    store().mailbox = Some(m);
}

pub fn mailbox() -> Option<[u8; 32]> {
    store().mailbox
}

/// Cassetta (32 byte) di un indirizzo scritto in esadecimale.
pub fn mailbox_of(addr: &str) -> Option<[u8; 32]> {
    haiku_messaggi::cifra::unhex(addr)?.try_into().ok()
}

/// Un'app chiede di mandare un file con Messaggi (ne tiene uno solo).
pub fn share(name: String, data: Vec<u8>) {
    store().share = Some((name, data));
}

pub fn take_share() -> Option<(String, Vec<u8>)> {
    store().share.take()
}

pub fn has_share() -> bool {
    store().share.is_some()
}
