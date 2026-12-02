//! Tasti del GBA (desktop-concept §5), più i tasti di navigazione della tastiera x86.
//! Il puntatore usa `Shell::press`, `drag`, `release`. I caratteri passano da `Shell::text`.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    Start,
    Select,
    L,
    R,
    /// Solo tastiera x86: inizio e fine riga, pagina su e giù.
    Home,
    End,
    PgUp,
    PgDn,
    /// F10: apre o chiude il menu dell'app attiva.
    Menu,
}

/// Caratteri di controllo passati a `Shell::text` (ASCII; Ctrl+lettera = lettera & 0x1F).
pub mod ch {
    pub const BS: u8 = 0x08;
    pub const TAB: u8 = 0x09;
    pub const CR: u8 = 0x0D;
    pub const ESC: u8 = 0x1B;
    pub const DEL: u8 = 0x7F;
    /// Ctrl+W: chiude la finestra attiva.
    pub const CLOSE: u8 = 0x17;
    /// F5 (esegue lo script nell'editor). Coincide con Ctrl+E.
    pub const F5: u8 = 0x05;

    /// Ctrl+`c` (lettera minuscola).
    pub const fn ctrl(c: u8) -> u8 {
        c & 0x1F
    }
}
