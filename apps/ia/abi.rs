// Il patto fra il kernel e il servizio IA (`x86/kernel/src/ia.rs`, `apps/ia`). Incluso da entrambi con
// `#[path]`: niente dipendenze.

/// `int 0x80`: la chiamata del kernel è finita (lo stesso numero dei driver isolati).
pub const RITORNA: u64 = 0x200;

pub const PREPARA: u64 = 1; // apre il modello
pub const CHIEDI: u64 = 2; // `testo` è la domanda
pub const PASSO: u64 = 3; // in `testo` il pezzo di risposta; esito `ALTRO` o `FINE`

/// Un core in più: prende lavori dal passo `giro` e torna quando è finito.
pub const AIUTA: u64 = 4;
/// Core oltre al primo, ognuno col suo stack di `PILA` byte sotto quello principale.
pub const AIUTANTI: usize = 7;
pub const PILA: u64 = 256 << 10;

/// OCR: `OCR` apre le reti e trova le righe dell'immagine, poi ogni `OCR_RIGA` ne legge una in `testo`.
pub const OCR: u64 = 5;
pub const OCR_RIGA: u64 = 6;

/// Ascolto: `ASCOLTA` prende il suono, poi ogni `ASCOLTA_PASSO` mette in `testo` il pezzo trascritto.
pub const ASCOLTA: u64 = 7;
pub const ASCOLTA_PASSO: u64 = 8;

pub const FINE: u64 = 0;
pub const ALTRO: u64 = 1;
pub const ROTTO: u64 = 2; // il modello non è leggibile
pub const LUNGO: u64 = 3; // la domanda non sta nel contesto

/// Dove il kernel mette il modello e la memoria di lavoro, nello spazio del processo.
pub const MODELLO: u64 = 0x80_4000_0000;
pub const MEMORIA: u64 = 0x80_C000_0000;

/// Zona dell'OCR: rete che trova, rete che legge, elenco dei caratteri, immagine (0xAARRGGBB), in fila, ognuna
/// all'inizio di una pagina.
pub const OCR_DATI: u64 = 0x81_0000_0000;

/// Zona dell'ascolto, fatta come quella dell'OCR, col suono (i16, un canale) al posto dell'immagine; e la
/// memoria in più che le sue reti chiedono, aggiunta a quella di lavoro.
pub const ASCOLTO_DATI: u64 = 0x81_4000_0000;
pub const ASCOLTO_MEMORIA: u64 = 0x81_8000_0000;

pub const TESTO: usize = 4096;

/// Sta in cima allo stack a ogni chiamata; il kernel rilegge `len` e `testo` al ritorno.
#[repr(C)]
pub struct Richiesta {
    pub op: u64,
    /// Byte del file del modello e della memoria di lavoro.
    pub modello: u64,
    pub memoria: u64,
    pub len: u64,
    /// Il numero del passo (cresce) e quanti core in più gli sono stati dati.
    pub giro: u64,
    pub aiutanti: u64,
    /// Byte delle tre parti fisse dell'OCR o dell'ascolto, poi larghezza e altezza dell'immagine (o campioni e
    /// campioni al secondo del suono), e la memoria in più.
    pub parti: [u64; 3],
    pub larga: u64,
    pub alta: u64,
    pub extra: u64,
    pub testo: [u8; TESTO],
}
