//! Quattro token (bibbia §3). Ogni elemento usa solo il token del suo ruolo.
//! x86 aggiunge `A(k)`: colori di app e di pulsante a 32 bit (bibbia §3.1). GBA: `A(_)` = T2.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tok {
    T0,
    T1,
    T2,
    T3,
    /// Accento per indice (`ACCENTS`): titolo di app 1..8, pulsanti 9 (riduci), 10 (massimizza), 11 (chiudi),
    /// 12 panno e 13 legno (giochi di carte).
    A(u8),
}

/// Accenti x86 a 32 bit (0xRRGGBB). Indice = id app per i titoli, 9..11 per i pulsanti.
pub const ACCENTS: [u32; 14] = [
    0x00_00_00, // 0: non usato
    0xF2_C1_4E, // 1 FILE: giallo cartella
    0x4E_CD_C4, // 2 TERM: verde acqua
    0xFF_8C_42, // 3 CALC: arancio
    0x6E_A8_FE, // 4 WEB: blu
    0xB3_92_F0, // 5 EDIT: lilla
    0xA0_AE_C0, // 6 SET: grigio azzurro
    0xFF_6B_9D, // 7 ORA: rosa
    0x8B_D1_7C, // 8 READ: verde
    0xFF_D6_0A, // 9 riduci
    0x3D_DC_84, // 10 massimizza
    0xFF_5F_57, // 11 chiudi
    0x1E_5C_3A, // 12 panno del tavolo da gioco (carte napoletane)
    0x8A_5A_2B, // 13 legno (seme di bastoni)
];

/// Temi di colore: stessi quattro token (T0..T3) con valori diversi. Tema 0 è il riferimento (bibbia §3).
/// Da verificare la leggibilità dei temi 1 e 2.
pub const THEMES: [[u32; 4]; 3] = [
    [0x08_10_31, 0xFF_FF_FF, 0xFF_84_00, 0x00_A5_FF],
    [0x0B_2E_1C, 0xF2_F7_F2, 0x7F_D1_7F, 0x2E_8B_57],
    [0x1E_1E_1E, 0xEE_EE_EE, 0xFF_B0_00, 0x5A_5A_5A],
];

impl Tok {
    /// Colore sugli schermi x86: T0..T3 dal tema, `A(k)` accento fisso.
    pub const fn tema(self, pal: &[u32; 4]) -> u32 {
        match self {
            Tok::T0 => pal[0],
            Tok::T1 => pal[1],
            Tok::T2 => pal[2],
            Tok::T3 => pal[3],
            Tok::A(k) => ACCENTS[k as usize % ACCENTS.len()],
        }
    }

    /// Formato GBA 15 bit: r | g<<5 | b<<10. `A(_)` non esiste su GBA: vale T2.
    pub const fn gba(self) -> u16 {
        match self {
            Tok::T0 => 2 | (4 << 5) | (7 << 10),
            Tok::T1 => 30 | (29 << 5) | (28 << 10),
            Tok::T2 | Tok::A(_) => 27 | (15 << 5) | (12 << 10),
            Tok::T3 => 29 | (25 << 5) | (17 << 10),
        }
    }

    /// sRGB 0xRRGGBB per schermi grandi (x86 framebuffer, Mac).
    pub const fn rgb(self) -> u32 {
        match self {
            Tok::T0 => 0x10_21_39,
            Tok::T1 => 0xF7_EF_E7,
            Tok::T2 => 0xDE_7B_63,
            Tok::T3 => 0xEF_CE_8C,
            Tok::A(k) => ACCENTS[k as usize % ACCENTS.len()],
        }
    }
}
