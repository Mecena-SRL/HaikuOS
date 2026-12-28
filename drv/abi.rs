// Il patto fra il kernel e un driver isolato (docs/driver-processo.md). Incluso da entrambi con
// `#[path]`: niente dipendenze.

/// Chiamate (`int 0x80`: rax = numero, rdi, rsi).
pub const RITORNA: u64 = 0x200; // (esito): la chiamata del kernel è finita
pub const CFG_LEGGI: u64 = 0x201; // (registro) -> parola PCI di questa scheda
pub const CFG_SCRIVI: u64 = 0x202; // (registro, valore) -> 1, o 0 se vietato
pub const ORA_US: u64 = 0x101;
pub const SCRIVI: u64 = 0x105; // (indirizzo, byte): riga nel registro
/// (byte di codice, byte di costanti), multipli di 2 MB, dall'inizio di `alto`: il codice non si scrive più
/// e si esegue, le costanti non si scrivono. Una volta sola. -> 1, o 0 se vietato.
pub const SIGILLA: u64 = 0x203;
/// Dove sta `alto`: negli ultimi 2 GB, per il codice compilato per il nucleo (`R_X86_64_32S`).
pub const ALTO: u64 = 0xFFFF_FFFF_8000_0000;

/// Una finestra: dove la vede il driver, dove la vede la scheda (indirizzo fisico), byte. `len` 0 = non c'è.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Zona {
    pub va: u64,
    pub pa: u64,
    pub len: u64,
}

/// Ciò che il driver riceve in `rdi` a ogni chiamata. Le variabili statiche restano da una chiamata
/// all'altra, lo stack no.
#[repr(C)]
pub struct Concessione {
    /// Che cosa chiede il kernel, e con quale argomento.
    pub op: u64,
    pub arg: u64,
    /// I registri della scheda (le sue BAR di memoria, al loro numero), senza cache.
    pub bar: [Zona; 6],
    /// Memoria contigua per il DMA.
    pub dma: Zona,
    /// Vero se l'IOMMU chiude la scheda dentro `dma`.
    pub confinato: u64,
    /// Dati dati dal kernel al driver, in sola lettura (il file di un driver chiuso).
    pub dati: Zona,
    /// Memoria dove caricare quel codice: scrivibile e non eseguibile fino a `SIGILLA`. Solo con `dati`.
    pub alto: Zona,
}
