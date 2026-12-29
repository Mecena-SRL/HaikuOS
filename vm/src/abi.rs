// Il patto fra il kernel e il gestore della macchina virtuale (docs/macchina-virtuale.md). Incluso da
// entrambi (`#[path]` nel kernel): niente dipendenze. Vale per AMD-V e VT-x.

/// Chiamate (`int 0x80`), oltre a `ORA_US` e `SCRIVI` dei driver.
pub const RITORNA: u64 = 0x200;
pub const ORA_US: u64 = 0x101;
pub const SCRIVI: u64 = 0x105;
/// Lo schermo dell'ospite: pixel 0x00RRGGBB in cima alla sua memoria.
pub const FB_W: usize = 1024;
pub const FB_H: usize = 768;
/// Spazio riservato allo schermo, in fondo alla memoria dell'ospite.
pub const FB_SPAZIO: usize = 4 << 20;
/// In `Concessione::tasto`: il byte va alla seriale invece che alla tastiera.
pub const SERIALE: u64 = 0x100;
/// In `Concessione::tasto`: un passo del mouse, `TOPO | pulsanti | dx << 16 | dy << 24` (con segno, y in giù).
pub const TOPO: u64 = 0x200;
/// (indirizzo di `Stato`): fa girare l'ospite fino alla prossima uscita. -> 1, o 0 se lo stato non va.
pub const GIRA: u64 = 0x300;

/// Rete dell'ospite (`rete::Fuori`), coi permessi di rete del programma «Macchina virtuale».
/// Connessione TCP: (IPv4 | porta << 32) -> numero, o `NIENTE`.
pub const RETE_APRI: u64 = 0x310;
/// (numero) -> 0 in connessione, 1 da leggere, 4 da scrivere, 8 caduta.
pub const RETE_STATO: u64 = 0x311;
/// (numero | byte << 32, indirizzo) -> byte letti (0 = finita), o `NIENTE`.
pub const RETE_LEGGI: u64 = 0x312;
/// (numero | byte << 32, indirizzo) -> byte presi.
pub const RETE_SCRIVI: u64 = 0x313;
/// (numero, 1 = solo la metà in uscita).
pub const RETE_CHIUDI: u64 = 0x314;
/// (nome, byte) -> IPv4, o `NIENTE`.
pub const RETE_NOME: u64 = 0x315;
pub const NIENTE: u64 = u64::MAX;

/// (byte di partenza | quanti << 40, indirizzo): legge dall'immagine, al più `TRATTO` alla volta. -> 1, o 0.
pub const DISCO_LEGGI: u64 = 0x320;
pub const TRATTO: usize = 64 << 10;

/// Cosa torna il gestore con `RITORNA`.
pub const ANCORA: u64 = 0;
pub const FERMO: u64 = 1; // l'ospite aspetta: non c'è fretta
pub const SPENTO: u64 = 2;

/// Perché l'ospite è uscito (`Stato::uscita`).
pub const U_KERNEL: u32 = 0; // interruzione della macchina vera o finestra per le interruzioni: niente da fare
pub const U_IO: u32 = 1; // `info`: porta | byte << 16 | entra << 24
pub const U_CPUID: u32 = 2;
pub const U_MSR: u32 = 3; // `info`: 1 se scrive
pub const U_HLT: u32 = 4;
pub const U_GUASTO: u32 = 5; // memoria fuori posto (`info`) o istruzione vietata
pub const U_SPENTO: u32 = 6; // triplo guasto: l'ospite si è spento o riavviato

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Seg {
    pub sel: u16,
    pub attr: u16,
    pub limite: u32,
    pub base: u64,
}

/// Indici di `Stato::r`, nell'ordine delle istruzioni x86.
pub const RAX: usize = 0;
pub const RCX: usize = 1;
pub const RDX: usize = 2;
pub const RBX: usize = 3;
pub const RSP: usize = 4;
pub const RSI: usize = 6;
/// Indici di `Stato::seg`.
pub const ES: usize = 0;
pub const CS: usize = 1;
pub const SS: usize = 2;
pub const DS: usize = 3;
pub const FS: usize = 4;
pub const GS: usize = 5;
pub const GDTR: usize = 6;
pub const LDTR: usize = 7;
pub const IDTR: usize = 8;
pub const TR: usize = 9;

/// Lo stato del processore virtuale. Il gestore lo scrive, il kernel lo copia: intercettazioni e
/// memoria dell'ospite restano solo del kernel.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Stato {
    pub r: [u64; 16],
    pub rip: u64,
    pub rflags: u64,
    pub cr0: u64,
    pub cr2: u64,
    pub cr3: u64,
    pub cr4: u64,
    pub efer: u64,
    pub pat: u64,
    pub seg: [Seg; 10],
    /// Dal gestore: interruzione da consegnare (`1 << 31 | vettore`), solo se `accetta`.
    pub inietta: u32,
    /// Dal gestore: ce n'è una in attesa, uscire appena l'ospite la può prendere.
    pub vuole: u32,
    /// Dal kernel: l'ospite può prendere un'interruzione adesso.
    pub accetta: u32,
    pub uscita: u32,
    pub info: u64,
    /// Lunghezza dell'istruzione che ha fatto uscire.
    pub lunga: u64,
}

/// Ciò che il gestore riceve in `rdi` a ogni chiamata; (indirizzo, byte) sono nel suo spazio.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Concessione {
    /// 0 carica Linux, 1 fa un giro.
    pub op: u64,
    /// Codice di tastiera (PS/2, insieme 1) o byte per la seriale (`SERIALE`), o `u64::MAX`.
    pub tasto: u64,
    /// La memoria dell'ospite, a zero.
    pub ram: (u64, u64),
    /// Byte dell'immagine ISO (la legge `DISCO_LEGGI`).
    pub disco: u64,
}
