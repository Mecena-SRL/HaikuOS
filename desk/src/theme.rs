//! Colori e misure derivati dalla configurazione. Stile «Carta e luce» (docs/carta-e-luce.md):
//! carta, inchiostro e sigillo fissi, la luce cambia con l'ora. Unità `u` (q087).
use crate::config::{Config, Mode};
use crate::geom::*;

/// Le luci del giorno. La sera la carta si attenua e si scalda; la notte è il tema scuro, a scelta.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Luce {
    Alba,
    Giorno,
    Tramonto,
    Sera,
    Notte,
}

impl Luce {
    /// Alba 6-9, giorno 9-16, tramonto 16-19, sera 19-6.
    pub fn at(hour: u8) -> Luce {
        match hour {
            6..=8 => Luce::Alba,
            9..=15 => Luce::Giorno,
            16..=18 => Luce::Tramonto,
            _ => Luce::Sera,
        }
    }
    /// Luce per il modo scelto: chiaro = giorno, scuro = notte, automatico = l'ora.
    pub fn of(mode: Mode, hour: u8) -> Luce {
        match mode {
            Mode::Light => Luce::Giorno,
            Mode::Dark => Luce::Notte,
            Mode::Auto => Luce::at(hour),
        }
    }
    /// Sera e notte sono scure.
    pub const fn scura(self) -> bool {
        matches!(self, Luce::Sera | Luce::Notte)
    }
    /// (carta, inchiostro, sigillo, alone): la seconda edizione, docs/manuale-design.md.
    pub const fn tinte(self) -> (u32, u32, u32, u32) {
        match self {
            Luce::Alba => (0xFFFAF6, 0x0D1B2E, 0xC03A20, 0x5A3550),
            Luce::Giorno => (0xFFFCF7, 0x0D1B2E, 0xC03A20, 0x2B3F5C),
            Luce::Tramonto => (0xFFF9F2, 0x0D1B2E, 0xC03A20, 0x6E3C1E),
            Luce::Sera => (0x12161D, 0xEEF2F6, 0xFF6A4D, 0x000000),
            Luce::Notte => (0x0B0E13, 0xEEF2F6, 0xFF6A4D, 0x000000),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub luce: Luce,
    pub accent: Color,
    /// Terracotta: solo per ciò che chiede la persona (allarmi, sensori accesi, app bloccate).
    pub seal: Color,
    /// Fondo delle finestre.
    pub window: Color,
    /// Barra laterale e barra degli strumenti (materiale).
    pub sidebar: Color,
    pub toolbar: Color,
    pub text: Color,
    pub text2: Color,
    pub text3: Color,
    /// Solo per ciò che non si può usare: apposta sotto la soglia dei testi (`inchiostro-spento`).
    pub spento: Color,
    pub sep: Color,
    /// Controlli (pulsanti secondari, campi).
    pub control: Color,
    pub control_hi: Color,
    pub field: Color,
    /// Selezione non a fuoco.
    pub sel_soft: Color,
    /// Materiale di barra, dock e popup (carta quasi opaca).
    pub glass: Color,
    pub glass_border: Color,
    pub shadow: Color,
    pub hover: Color,
    pub red: Color,
    pub yellow: Color,
    pub green: Color,
    /// Unità di griglia in punti.
    pub u: i32,
    /// Corpo del testo.
    pub fs: i32,
    pub fs_small: i32,
    pub fs_title: i32,
    pub radius: i32,
    pub title_h: i32,
    /// Intestazione del foglio (Carta e luce): linguetta, sigillo, angolo piegato.
    pub head_h: i32,
    pub bar_h: i32,
    pub row_h: i32,
}

impl Theme {
    /// Tema per la configurazione, l'ora e la dimensione logica dello schermo.
    pub fn new(cfg: &Config, hour: u8, screen_h: i32) -> Theme {
        let luce = Luce::of(cfg.mode, hour);
        let dark = luce.scura();
        let compact = screen_h < 400;
        let u = if compact { 6 } else { 8 };
        let pct = cfg.text_pct.clamp(100, 200);
        let fs = (if compact { 10 } else { 13 }) * pct / 100;
        let (carta, ink, seal, halo) = luce.tinte();
        // `tono(t)`: la carta spinta verso l'inchiostro di t/255.
        let tono = |t: u32| mix(rgb(carta), rgb(ink), t);
        // Il terracotta è il colore dell'attenzione: l'accento di base è l'inchiostro dell'ora
        // (di notte l'inchiostro è chiaro: l'alone schiarito, che regge il testo bianco).
        let accent = if cfg.accent != 0 { rgb(cfg.accent_rgb()) } else if dark { rgb(0x33C8F5) } else { rgb(0x2B59E8) };
        let (red, yellow, green) = if dark { (0xFF6A4D, 0xF5B83D, 0x3DDC97) } else { (0xC03A20, 0xD9A441, 0x0F7768) };
        let mut t = Theme {
            dark,
            luce,
            accent,
            seal: rgb(seal),
            window: rgb(carta),
            sidebar: fade(tono(12), 235),
            toolbar: tono(6),
            text: rgb(ink),
            // Anche il terzo inchiostro resta sopra 4,6:1 (docs/manuale-design.md §2).
            text2: tono(if dark { 165 } else { 185 }),
            text3: tono(if dark { 136 } else { 165 }),
            spento: tono(if dark { 70 } else { 94 }),
            sep: rgba(ink, if dark { 34 } else { 28 }),
            control: if dark { tono(24) } else { rgb(0xFFFFFF) },
            control_hi: tono(if dark { 38 } else { 16 }),
            field: if dark { tono(10) } else { rgb(0xFFFFFF) },
            sel_soft: rgba(ink, if dark { 30 } else { 20 }),
            // Niente vetro: barra, menu e pannelli sono carta quasi opaca.
            glass: fade(tono(8), 245),
            glass_border: rgba(ink, 40),
            // L'alone del colore dell'ora al posto dell'ombra nera.
            shadow: rgba(halo, if dark { 150 } else { 110 }),
            hover: rgba(ink, if dark { 22 } else { 14 }),
            red: rgb(red),
            yellow: rgb(yellow),
            green: rgb(green),
            u,
            fs,
            fs_small: fs * 85 / 100,
            fs_title: fs * 120 / 100,
            radius: cfg.radius_u * u / 2 + 2,
            title_h: if matches!(cfg.title, crate::config::TitleAlign::Toolbar | crate::config::TitleAlign::Center) { (cfg.title_u * u + u / 2) * 3 / 2 } else { cfg.title_u * u + u / 2 },
            head_h: if compact { fs * 2 + 2 } else { fs * 2 + 14 },
            bar_h: if compact { 18 } else { 30 },
            row_h: (u * 5 / 2 + fs / 2).max(fs + 6) + if compact { 0 } else { 4 },
        };
        if cfg.contrasto {
            // Contrasto alto: testo secondario quasi d'inchiostro, bordi e fili netti, niente velature.
            (t.text2, t.text3, t.spento) = (tono(235), tono(200), tono(112));
            (t.sep, t.glass_border, t.hover, t.sel_soft) = (rgba(ink, 140), rgba(ink, 200), rgba(ink, 46), rgba(ink, 52));
            (t.sidebar, t.glass, t.toolbar) = (rgb(carta), rgb(carta), rgb(carta));
        }
        t
    }

    /// Col tocco bersagli di almeno 44 punti (WCAG 2.5.5): righe e intestazione; barra un po' più alta.
    pub fn tocco(&mut self) {
        self.row_h = self.row_h.max(44);
        self.head_h = self.head_h.max(44);
        self.bar_h = self.bar_h.max(28);
    }

    /// Telefono a tasti: corpo piccolo, righe da 22 punti, intestazione e barra sottili, angoli dritti.
    pub fn tasti(&mut self) {
        (self.fs, self.fs_small, self.fs_title, self.radius) = (13, 11, 15, 3);
        (self.row_h, self.head_h, self.bar_h) = (22, 20, 14);
    }

    /// Terminale: tutto sulla griglia di celle 8×16 (`celle.rs`): un solo corpo, righe, intestazione
    /// e barre alte una cella, angoli dritti.
    pub fn celle(&mut self) {
        (self.u, self.fs, self.fs_small, self.fs_title, self.radius) = (8, 13, 13, 13, 0);
        (self.row_h, self.head_h, self.bar_h, self.title_h) = (16, 16, 16, 16);
    }

    /// Testo bianco o scuro sopra il colore `bg`.
    /// Lo stesso tema sopra una cornice del colore `bg` (colore del sito nel Browser): inchiostro
    /// chiaro o scuro secondo la luminanza.
    pub fn over(&self, bg: Color) -> Theme {
        let dark = crate::geom::luma(bg) < 140;
        let ink = if dark { 0xFFF7_F4EE } else { 0xFF0D_1B2E };
        let mut t = *self;
        t.toolbar = bg;
        t.text = ink;
        t.text2 = crate::geom::fade(ink, 215);
        t.text3 = crate::geom::fade(ink, 150);
        t.spento = crate::geom::fade(ink, 90);
        t.hover = crate::geom::fade(ink, 36);
        t.sep = crate::geom::fade(ink, 40);
        t.field = if dark { crate::geom::mix(bg, 0xFFFF_FFFF, 40) } else { crate::geom::mix(bg, 0xFF00_0000, 18) };
        t.sel_soft = t.field;
        t
    }

    pub fn on(&self, bg: Color) -> Color {
        if luma(bg) > 160 {
            rgb(0x0D1B2E)
        } else {
            rgb(0xFFFFFF)
        }
    }
}
