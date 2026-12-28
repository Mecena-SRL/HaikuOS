//! Il servizio dei file a pezzi (docs/servizio-file.md) visto dalla scrivania: lo mette il kernel in
//! `Fs::servizio`. Serve per i file che non stanno in memoria.

/// Come si apre un file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Modo {
    Leggi,
    Nuovo,
    Sostituisci,
    Modifica,
}

/// Percorsi `casa:/Documents/a.txt` o `<volume>:/…` (chiavette). Un pezzo è al più 1 MB; `scrivi` in `Nuovo` e `Sostituisci` va
/// solo in coda, e il file compare solo con `chiudi(h, true)`.
#[derive(Clone, Copy)]
pub struct Servizio {
    pub apri: fn(&str, Modo) -> Option<u64>,
    /// Byte letti da `da`: meno di quanti chiesti solo a fine file (o oltre 1 MB).
    pub leggi: fn(u64, u64, &mut [u8]) -> Option<usize>,
    pub scrivi: fn(u64, u64, &[u8]) -> bool,
    pub misura: fn(u64) -> Option<u64>,
    pub chiudi: fn(u64, bool) -> bool,
    /// (liberi, totali) di un volume: `casa:` o `<volume>:`.
    pub spazio: fn(&str) -> Option<(u64, u64)>,
    // Solo sulle chiavette (`<volume>:/…`); l'errore è la frase da mostrare.
    pub cartella: fn(&str) -> Result<(), &'static str>,
    /// Dentro lo stesso volume.
    pub rinomina: fn(&str, &str) -> Result<(), &'static str>,
    /// File o cartella, con quello che contiene: per sempre.
    pub togli: fn(&str) -> Result<(), &'static str>,
    /// Il numero da dare a `Fs::fetch` per un file appena scritto.
    pub voce: fn(&str) -> Option<u64>,
    /// Dopo, il disco si può staccare.
    pub espelli: fn(&str) -> bool,
    /// Perché l'ultima chiamata su una chiavetta è fallita.
    pub errore: fn() -> &'static str,
}
