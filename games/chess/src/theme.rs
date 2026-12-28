//! Colori dello scacchi, tutti ricavati dai quattro token della bibbia grafica (§3):
//! T0 `#102139`, T1 `#F7EFE7`, T2 `#DE7B63`, T3 `#EFCE8C`. Nessuna tinta nuova, solo miscele.

use crate::raster::mix;

pub const T0: u32 = 0x10_21_39;
pub const T1: u32 = 0xF7_EF_E7;
pub const T2: u32 = 0xDE_7B_63;
pub const T3: u32 = 0xEF_CE_8C;

/// Fondo dell'applicazione.
pub const BG: u32 = T0;
/// Cornice della scacchiera.
pub const FRAME: u32 = mix(T0, T3, 40);
/// Case chiare e scure.
pub const SQ_LIGHT: u32 = mix(T1, T3, 110);
pub const SQ_DARK: u32 = mix(T3, T2, 150);
/// Pezzi.
pub const PIECE_LIGHT: u32 = mix(T1, 0xFF_FF_FF, 90);
pub const PIECE_LINE: u32 = T0;
pub const PIECE_DARK: u32 = mix(T0, T1, 18);
pub const PIECE_DARK_LINE: u32 = mix(T0, 0x00_00_00, 120);
pub const PIECE_DARK_DETAIL: u32 = mix(T0, T1, 170);
/// Pannello laterale.
pub const PANEL: u32 = T1;
pub const PANEL_ALT: u32 = mix(T1, T3, 60);
pub const TEXT: u32 = T0;
pub const MUTED: u32 = mix(T0, T1, 120);
pub const ACCENT: u32 = T2;
/// Evidenze sulla scacchiera (colore, opacità).
pub const LAST_MOVE: (u32, u8) = (mix(T3, T2, 60), 200);
pub const SELECTED: (u32, u8) = (T2, 150);
pub const LEGAL: (u32, u8) = (T0, 70);
pub const CHECK: u32 = T2;
pub const HINT: (u32, u8) = (T2, 215);
pub const CURSOR: (u32, u8) = (T0, 200);

/// Fondo, pannello e inchiostro attorno alla scacchiera: in finestra li dà il sistema.
#[derive(Clone, Copy)]
pub struct Tinte {
    pub fondo: u32,
    pub carta: u32,
    pub rialzo: u32,
    pub inchiostro: u32,
    pub accento: u32,
}

impl Default for Tinte {
    fn default() -> Tinte {
        Tinte { fondo: BG, carta: PANEL, rialzo: PANEL_ALT, inchiostro: TEXT, accento: ACCENT }
    }
}

impl Tinte {
    /// «Carta e luce»: carta e inchiostro del giorno o della sera.
    pub fn sistema(scuro: bool, accento: u32) -> Tinte {
        let (carta, inchiostro) = if scuro { (0x12_16_1D, 0xEE_F2_F6) } else { (0xFF_FC_F7, 0x0D_1B_2E) };
        Tinte { fondo: mix(carta, inchiostro, 14), carta, rialzo: mix(carta, inchiostro, 24), inchiostro, accento }
    }
}
