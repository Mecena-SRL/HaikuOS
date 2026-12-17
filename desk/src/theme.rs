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
    /// (carta, inchiostro, sigillo, alone).
    pub const fn tinte(self) -> (u32, u32, u32, u32) {
        match self {
            Luce::Alba => (0xFFF8F4, 0x1E2547, 0xDE7B63, 0xF6C7A8),
            Luce::Giorno => (0xFFFDF8, 0x102139, 0xDE7B63, 0x9FC3DA),
            Luce::Tramonto => (0xFFF6EC, 0x102139, 0xD9654A, 0xF29E6B),
            Luce::Sera => (0xF0E2CE, 0x102139, 0xD9654A, 0xC8906A),
            Luce::Notte => (0x1A2D4F, 0xF7EFE7, 0xE88A6F, 0x34507F),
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
        let dark = luce == Luce::Notte;
        let compact = screen_h < 400;
        let u = if compact { 6 } else { 8 };
        let pct = cfg.text_pct.clamp(100, 200);
        let fs = (if compact { 10 } else { 13 }) * pct / 100;
        let (carta, ink, seal, halo) = luce.tinte();
        // `tono(t)`: la carta spinta verso l'inchiostro di t/255.
        let tono = |t: u32| mix(rgb(carta), rgb(ink), t);
        // Il terracotta è il colore dell'attenzione: l'accento di base è l'inchiostro dell'ora
        // (di notte l'inchiostro è chiaro: l'alone schiarito, che regge il testo bianco).
        let accent = if cfg.accent != 0 { rgb(cfg.accent_rgb()) } else if dark { mix(rgb(halo), rgb(ink), 64) } else { rgb(ink) };
        let (red, yellow, green) = if dark { (0xE07A63, 0xE6B85C, 0x7DB383) } else { (0xC8553D, 0xD9A441, 0x5E9B62) };
        Theme {
            dark,
            luce,
            accent,
            seal: rgb(seal),
            window: rgb(carta),
            sidebar: fade(tono(12), 235),
            toolbar: tono(6),
            text: rgb(ink),
            text2: tono(165),
            text3: tono(105),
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
            head_h: if compact { fs * 2 + 2 } else { fs * 2 + 6 },
            bar_h: if compact { 18 } else { 26 },
            row_h: (u * 5 / 2 + fs / 2).max(fs + 6),
        }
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
    pub fn on(&self, bg: Color) -> Color {
        if luma(bg) > 160 {
            rgb(0x102139)
        } else {
            rgb(0xFFFFFF)
        }
    }
}
