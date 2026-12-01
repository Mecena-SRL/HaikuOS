//! Colori e misure derivati dalla configurazione: palette "bianco e grigio chiaro senza tinta"
//! (q082) in chiaro, grafite in scuro, accento scelto tra otto (q084). Unità `u` (q087).
use crate::config::Config;
use crate::geom::*;

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub accent: Color,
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
    /// Tinta del materiale sfocato (barra, dock, popup).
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
    pub bar_h: i32,
    pub row_h: i32,
}

impl Theme {
    /// Tema per la configurazione, l'ora e la dimensione logica dello schermo.
    pub fn new(cfg: &Config, hour: u8, screen_h: i32) -> Theme {
        let dark = cfg.dark_at(hour);
        let compact = screen_h < 400;
        let u = if compact { 6 } else { 8 };
        let pct = cfg.text_pct.clamp(100, 200);
        let fs = (if compact { 10 } else { 13 }) * pct / 100;
        let accent = rgb(cfg.accent_rgb());
        let (window, sidebar, toolbar, text, text2, text3, sep, control, control_hi, field, glass, glass_border, shadow, hover) = if dark {
            (
                rgb(0x1E1E20),
                rgba(0x2A2A2D, 235),
                rgb(0x2B2B2E),
                rgb(0xF2F2F5),
                rgb(0xA1A1A8),
                rgb(0x6C6C72),
                rgba(0xFFFFFF, 28),
                rgb(0x3A3A3D),
                rgb(0x48484C),
                rgb(0x252527),
                rgba(0x1C1C1E, 150),
                rgba(0xFFFFFF, 40),
                rgba(0x000000, 150),
                rgba(0xFFFFFF, 22),
            )
        } else {
            (
                rgb(0xFFFFFF),
                rgba(0xEDEDF0, 235),
                rgb(0xF6F6F7),
                rgb(0x1D1D1F),
                rgb(0x6E6E73),
                rgb(0xA0A0A6),
                rgba(0x000000, 26),
                rgb(0xFFFFFF),
                rgb(0xF0F0F2),
                rgb(0xFFFFFF),
                rgba(0xF6F6F8, 165),
                rgba(0xFFFFFF, 110),
                rgba(0x000000, 90),
                rgba(0x000000, 14),
            )
        };
        Theme {
            dark,
            accent,
            window,
            sidebar,
            toolbar,
            text,
            text2,
            text3,
            sep,
            control,
            control_hi,
            field,
            sel_soft: if dark { rgba(0xFFFFFF, 30) } else { rgba(0x000000, 20) },
            glass,
            glass_border,
            shadow,
            hover,
            red: rgb(0xFF5F57),
            yellow: rgb(0xFEBC2E),
            green: rgb(0x28C840),
            u,
            fs,
            fs_small: fs * 85 / 100,
            fs_title: fs * 120 / 100,
            radius: cfg.radius_u * u / 2 + 2,
            title_h: if matches!(cfg.title, crate::config::TitleAlign::Toolbar | crate::config::TitleAlign::Center) { (cfg.title_u * u + u / 2) * 3 / 2 } else { cfg.title_u * u + u / 2 },
            bar_h: if compact { 18 } else { 26 },
            row_h: (u * 5 / 2 + fs / 2).max(fs + 6),
        }
    }

    /// Testo bianco o scuro sopra il colore `bg`.
    pub fn on(&self, bg: Color) -> Color {
        if luma(bg) > 160 {
            rgb(0x1D1D1F)
        } else {
            rgb(0xFFFFFF)
        }
    }
}
