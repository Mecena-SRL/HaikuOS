//! Configurazione dell'ambiente grafico. Le scelte arrivano dal configuratore
//! (`design/configurator/defaults.json`, incorporato da `build.rs`) e diventano campi tipizzati.
//! Le Impostazioni possono cambiarle a caldo: il disegno legge sempre da qui.

include!(concat!(env!("OUT_DIR"), "/answers.rs"));

/// Scelta del configuratore per la domanda `q` (es. "q032"), se presente.
pub fn answer(q: &str) -> Option<&'static str> {
    ANSWERS.iter().find(|(k, _)| *k == q).map(|(_, v)| *v)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TitleAlign {
    Center,
    Left,
    Hidden,
    /// Titolo fuso nella barra degli strumenti (q001).
    Toolbar,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonStyle {
    /// Cerchi colorati (rosso, giallo, verde).
    Lights,
    Flat,
    Boxed,
    Large,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockPos {
    Bottom,
    Left,
    /// Staccato dai bordi, in basso (q032).
    Floating,
    Top,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockHide {
    Never,
    Auto,
    /// Nascosto solo con finestra a schermo intero (q033).
    Fullscreen,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Launch {
    Bounce,
    Progress,
    Dot,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Switcher {
    AltTab,
    /// Icone delle app (q026).
    CmdTab,
    Thumbnails,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bar {
    TopFixed,
    TopAuto,
    BottomPanel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Clock {
    TimeDate,
    Time,
    DayDateTime,
    Seconds,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wallpaper {
    Dynamic,
    Single,
    Solid,
    Carousel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shadow {
    Diffuse,
    Thin,
    Strong,
    Dynamic,
}

/// Otto accenti preimpostati (q084): blu, viola, rosa, rosso, arancio, giallo, verde, grafite.
pub const ACCENTS: [(u32, &str); 8] = [
    (0x0A84FF, "Blu"),
    (0xA550D8, "Viola"),
    (0xF74F9E, "Rosa"),
    (0xFF453A, "Rosso"),
    (0xFF9F0A, "Arancio"),
    (0xFFD60A, "Giallo"),
    (0x32D74B, "Verde"),
    (0x8E8E93, "Grafite"),
];

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub title: TitleAlign,
    /// Altezza della barra del titolo in unità `u`.
    pub title_u: i32,
    pub buttons_left: bool,
    pub buttons: ButtonStyle,
    /// Simboli sui pulsanti al passaggio sul gruppo.
    pub hover_symbols: bool,
    /// Raggio degli angoli in unità `u`.
    pub radius_u: i32,
    pub shadow: Shadow,
    /// Popup e menu con materiale sfocato.
    pub blur: bool,
    /// Tiling automatico trascinando ai bordi.
    pub tiling: bool,
    pub switcher: Switcher,
    pub bar: Bar,
    pub clock: Clock,
    pub dock: DockPos,
    pub dock_hide: DockHide,
    /// Ingrandimento graduale sotto il cursore (percento, 100 = spento).
    pub magnify: i32,
    pub launch: Launch,
    pub desktop_icons: bool,
    pub wallpaper: Wallpaper,
    pub mode: Mode,
    pub accent: usize,
    /// Durata di apertura e chiusura delle finestre in ms (0 = nessuna animazione).
    pub anim_ms: u32,
    /// Molla smorzata con leggero rimbalzo (q090).
    pub spring: bool,
    /// Numero di scrivanie virtuali.
    pub spaces: usize,
    /// Scala del testo in percento (q097: 100..200).
    pub text_pct: i32,
    /// Dimensione base delle icone del dock (punti).
    pub dock_size: i32,
}

impl Config {
    /// Configurazione dal configuratore. Le domande assenti tengono il valore di riferimento.
    pub fn from_configurator() -> Config {
        let mut c = Config::reference();
        let has = |q: &str, s: &str| answer(q).map_or(false, |a| a.contains(s));
        c.title = if has("q001", "centrato") {
            TitleAlign::Center
        } else if has("q001", "sinistra") {
            TitleAlign::Left
        } else if has("q001", "assente") {
            TitleAlign::Hidden
        } else {
            TitleAlign::Toolbar
        };
        c.title_u = if has("q002", "2u") {
            2
        } else if has("q002", "4u") {
            4
        } else if has("q002", "5u") {
            5
        } else {
            3
        };
        c.buttons_left = !has("q005", "destra");
        c.buttons = if has("q006", "piatte") {
            ButtonStyle::Flat
        } else if has("q006", "riquadro") {
            ButtonStyle::Boxed
        } else if has("q006", "grandi") {
            ButtonStyle::Large
        } else {
            ButtonStyle::Lights
        };
        c.hover_symbols = has("q007", "simboli");
        c.radius_u = match answer("q012") {
            Some(a) if a.ends_with("1u") => 1,
            Some(a) if a.ends_with("2u") => 2,
            Some(a) if a.ends_with("4u") => 4,
            _ => 3,
        };
        c.shadow = if has("q014", "sottile") {
            Shadow::Thin
        } else if has("q014", "marcata") {
            Shadow::Strong
        } else if has("q014", "dinamica") {
            Shadow::Dynamic
        } else {
            Shadow::Diffuse
        };
        c.blur = has("q015", "sfocatura");
        c.tiling = has("q025", "tiling");
        c.switcher = if has("q026", "alt-tab") {
            Switcher::AltTab
        } else if has("q026", "miniature") || has("q026", "anteprima") {
            Switcher::Thumbnails
        } else {
            Switcher::CmdTab
        };
        c.bar = if has("q027", "auto") {
            Bar::TopAuto
        } else if has("q027", "basso") {
            Bar::BottomPanel
        } else {
            Bar::TopFixed
        };
        c.clock = if has("q028", "solo-ora") {
            Clock::Time
        } else if has("q028", "giorno") {
            Clock::DayDateTime
        } else if has("q028", "secondi") {
            Clock::Seconds
        } else {
            Clock::TimeDate
        };
        c.dock = if has("q032", "laterale") {
            DockPos::Left
        } else if has("q032", "fluttuante") {
            DockPos::Floating
        } else if has("q032", "alto") {
            DockPos::Top
        } else {
            DockPos::Bottom
        };
        c.dock_hide = if has("q033", "schermo-intero") {
            DockHide::Fullscreen
        } else if has("q033", "auto") || has("q033", "ritardata") {
            DockHide::Auto
        } else {
            DockHide::Never
        };
        c.magnify = if has("q034", "1-5") || has("q034", "graduale") {
            150
        } else if has("q034", "vicine") {
            130
        } else {
            100
        };
        c.launch = if has("q035", "barra") {
            Launch::Progress
        } else if has("q035", "puntino") {
            Launch::Dot
        } else {
            Launch::Bounce
        };
        c.desktop_icons = !has("q046", "nascoste");
        c.wallpaper = if has("q048", "colore") {
            Wallpaper::Solid
        } else if has("q048", "carosello") {
            Wallpaper::Carousel
        } else if has("q048", "unica") {
            Wallpaper::Single
        } else {
            Wallpaper::Dynamic
        };
        c.mode = if has("q083", "manuale") {
            Mode::Light
        } else {
            Mode::Auto
        };
        c.anim_ms = if has("q089", "disattivata") {
            0
        } else if has("q024", "ridotta") {
            150
        } else {
            260
        };
        c.spring = has("q090", "molla");
        c
    }

    /// Valori di riferimento senza configuratore.
    pub const fn reference() -> Config {
        Config {
            title: TitleAlign::Toolbar,
            title_u: 3,
            buttons_left: true,
            buttons: ButtonStyle::Lights,
            hover_symbols: true,
            radius_u: 3,
            shadow: Shadow::Dynamic,
            blur: true,
            tiling: true,
            switcher: Switcher::CmdTab,
            bar: Bar::TopFixed,
            clock: Clock::TimeDate,
            dock: DockPos::Floating,
            dock_hide: DockHide::Fullscreen,
            magnify: 150,
            launch: Launch::Bounce,
            desktop_icons: true,
            wallpaper: Wallpaper::Dynamic,
            mode: Mode::Auto,
            accent: 0,
            anim_ms: 260,
            spring: true,
            spaces: 3,
            text_pct: 100,
            dock_size: 48,
        }
    }

    /// Modo scuro effettivo all'ora `hour` (automatico: scuro dalle 19 alle 7).
    pub fn dark_at(&self, hour: u8) -> bool {
        match self.mode {
            Mode::Dark => true,
            Mode::Light => false,
            Mode::Auto => !(7..19).contains(&hour),
        }
    }

    pub fn accent_rgb(&self) -> u32 {
        ACCENTS[self.accent % ACCENTS.len()].0
    }
}
