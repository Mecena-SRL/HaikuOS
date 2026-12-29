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
    /// Carta e luce: sigillo a destra, angolo piegato a sinistra, linguetta col titolo.
    Seal,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockPos {
    Bottom,
    Left,
    /// Staccato dai bordi, in basso (q032).
    Floating,
    Top,
    /// Pannello in basso a tutta larghezza, fluttuante (KDE Plasma 6).
    Panel,
    Right,
    /// Orizzonte (Carta e luce): linguette dei fogli aperti del tavolo, preferiti a sinistra.
    Horizon,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockHide {
    Never,
    Auto,
    /// Nascosto solo con finestra a schermo intero (q033).
    Fullscreen,
    /// Si nasconde quando una finestra lo tocca (KDE «evita le finestre»).
    Dodge,
}

/// Forma della scrivania (docs/forme.md): cambia disposizione e misure, mai app, nomi o verbi.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Forma {
    /// Dallo schermo e dagli ingressi (`Forma::scegli`).
    Auto,
    Scrivania,
    Tablet,
    Telefono,
    /// Pad senza puntatore: TV e palmari.
    Console,
    /// Caratteri su un terminale (`celle.rs`): la scrivania intera, una cella 8×16 per lettera.
    Terminale,
    /// Telefono a tasti (Nokia 3310): schermo piccolo, tastierino, due tasti funzione, croce e OK.
    Tastierino,
}

/// Ingressi presenti, detti dal kernel: decidono forma e misure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ingressi {
    pub tocco: bool,
    pub pad: bool,
    pub puntatore: bool,
    /// Terminale a caratteri: uscita ANSI e tasti del terminale al posto di schermo e tastiera.
    pub celle: bool,
    /// Tastierino del telefono: cifre, croce, OK, due tasti funzione, Chiama e Fine (`tastierino.rs`).
    pub tasti: bool,
}

impl Default for Ingressi {
    fn default() -> Self {
        Ingressi { tocco: false, pad: false, puntatore: true, celle: false, tasti: false }
    }
}

impl Forma {
    /// Classi di finestra di Android: telefono sotto 600 punti, tablet fino a 840, poi scrivania;
    /// il solo pad fa la console, il solo tocco al massimo il tablet, il terminale è sempre terminale.
    pub fn scegli(w: i32, i: Ingressi) -> Forma {
        if i.celle {
            Forma::Terminale
        } else if i.tasti && !i.puntatore && !i.tocco {
            Forma::Tastierino
        } else if i.pad && !i.puntatore && !i.tocco {
            Forma::Console
        } else if w < 600 {
            Forma::Telefono
        } else if w < 840 || i.tocco && !i.puntatore {
            Forma::Tablet
        } else {
            Forma::Scrivania
        }
    }

    /// Fogli fermi che riempiono l'area utile (sul tablet anche affiancati): niente cornici libere.
    pub fn fissa(self) -> bool {
        !matches!(self, Forma::Scrivania | Forma::Auto)
    }

    pub fn nome(self) -> &'static str {
        ["Automatica", "Scrivania", "Tablet", "Telefono", "Console", "Terminale", "Tastierino"][self as usize]
    }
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
    /// Una foto della persona («Imposta come sfondo»): quale, la dice `Desk::sfondo`.
    Photo,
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

/// Otto accenti di Carta e luce (docs/carta-e-luce.md). Il primo, «Inchiostro», segue la luce dell'ora:
/// il terracotta resta il colore dell'attenzione e si può scegliere come accento (l'ultimo).
pub const ACCENTS: [(u32, &str); 8] = [
    (0x2B59E8, "Luce"),
    (0x3F5FA8, "Indaco"),
    (0x5E8C61, "Salvia"),
    (0xC08A2E, "Ocra"),
    (0x8A6BB8, "Lavanda"),
    (0x2F8F8A, "Mare"),
    (0xC25A7C, "Rosa antico"),
    (0xDE7B63, "Sigillo"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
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
    /// Barra dei menu globale (q027). Spenta: menu dell'app nel pulsante ☰ della finestra.
    pub global_menu: bool,
    /// Orologio al centro della barra con calendario a tendina (q028, GNOME).
    pub clock_center: bool,
    /// Un'unica pillola di stato che apre le impostazioni rapide (q029, GNOME).
    pub status_pill: bool,
    /// L'Indice piccolo, a categorie (q037, KDE), invece di quello a tutto schermo.
    pub launcher_menu: bool,
    /// Telefono a tasti: menu delle app a icone (griglia) o a elenco.
    pub menu_icone: bool,
    /// Pulsante "Attività" in alto a sinistra: panoramica con il tasto Super (q043, GNOME).
    pub activities: bool,
    /// Il pulsante chiudi diventa rosso al passaggio (q007).
    pub close_red: bool,
    /// Massimizza e ripristina invece dello schermo intero (q008).
    pub max_simple: bool,
    /// Notifiche e calendario dall'alto al centro (q039, GNOME).
    pub notif_top: bool,
    /// Indicatore a linea sotto le app aperte, app raggruppate (q036, KDE).
    pub task_line: bool,
    /// Icone del dock allineate all'inizio invece che al centro (KDE).
    pub dock_start: bool,
    /// Cestino nel dock.
    pub dock_trash: bool,
    /// Finestre ridotte come miniature nel dock (macOS) invece che nell'icona dell'app.
    pub dock_minimized: bool,
    /// Scrivanie dinamiche: sempre una vuota in fondo, quelle vuote si chiudono (GNOME).
    pub dynamic_spaces: bool,
    /// Angolo in alto a sinistra apre la panoramica (GNOME).
    pub hot_corner: bool,
    /// Schermo intero su una scrivania propria (macOS).
    pub full_space: bool,
    /// Forma scelta nelle Impostazioni (`Auto`: dallo schermo e dagli ingressi).
    pub forma: Forma,
    /// Mano sinistra: i tasti del mouse si scambiano (Comodità, docs/carta-e-luce.md §3).
    pub left_hand: bool,
    /// Telefono a tocco: la barra dei fogli (Orizzonte) al posto della lineetta dei gesti (docs/telefono.md §2).
    pub barra: bool,
    /// Percentuale della batteria accanto al suo segno nella barra di sistema (Ivan 20/12/2026).
    pub batt_pct: bool,
    /// Barra in alto: 0 isole, 1 una barra unica, 2 trasparente, senza isole e con tutte le voci
    /// (Ivan 20 e 21/12/2026).
    pub isole: u32,
    /// La barra resta visibile anche con un foglio a tutto schermo. Spento (come Mac e GNOME): il
    /// foglio prende tutto lo schermo e la barra ricompare col puntatore in alto, del colore dell'app.
    pub barra_full: bool,
    /// La tessera dell'app nell'isola in alto e nel titolo del foglio (Ivan 20/12/2026: di base no).
    pub icone_titolo: bool,
    /// Isola al centro in basso: un foglio per pillola col nome; spento, una tessera per app coi
    /// pallini dei suoi fogli (Ivan 21/12/2026).
    pub nomi: bool,
    /// Righe sotto il foglio (come il Finder): 0 nessuna, 1 lo stato, 2 anche le informazioni.
    pub sotto: u32,
    /// Password: controllo delle trapelate anche in rete (k-anonimità, api.pwnedpasswords.com). Spento:
    /// solo l'elenco sul dispositivo (docs/password.md §6).
    pub pw_online: bool,
    /// Contrasto alto (manuale §10: 7:1): testo secondario e bordi più scuri, barre di carta piena.
    pub contrasto: bool,
    /// Lettore di schermo (Super+Ctrl+Invio, come l'Assistente vocale): dice cosa ha il fuoco.
    pub lettore: bool,
    /// Aggiornamenti (docs/aggiornamenti.md): controllo automatico e canale Anteprima.
    pub upd_auto: bool,
    pub upd_anteprima: bool,
    /// Diapason: Semplice al posto di Avanzata.
    pub dia_facile: bool,
    /// Silenzio a orario: 0 spento, 1 dalle 22 alle 7, 2 dalle 21 alle 8, 3 dalle 23 alle 6.
    pub quiet: u32,
    /// Minuti senza toccare niente prima che lo schermo si blocchi (0 = mai; solo con la password).
    pub blocco: u32,
    /// La sveglia: volume suo in percento (vale anche a computer muto) e suono (indice di `crate::squillo::SUONI`).
    pub sveglia_vol: i32,
    pub sveglia_suono: u32,
    /// I brani tutti alla stessa forza di suono (`crate::pari`).
    pub volume_pari: bool,
    /// Velocità del puntatore in percento.
    pub mouse_pct: i32,
    /// Ripetizione dei tasti: attesa in ms e quante volte al secondo.
    pub tasto_ritardo: u32,
    pub tasto_frequenza: u32,
    /// Il fuso: indice di `haiku_orologio::CITIES`.
    pub citta: u32,
    /// Le app senza biglietto: bit nell'ordine di `desk::SUBITO`.
    pub muti: u32,
    /// La rotella muove il foglio come un dito (scorrimento naturale).
    pub naturale: bool,
    /// Il trackpad (solo dove ce n'è uno che conta le dita): velocità e gesti.
    pub tp_pct: i32,
    pub tp_tocco: bool,
    pub tp_destro: bool,
    pub tp_naturale: bool,
    pub tp_inerzia: bool,
    pub tp_zoom: bool,
    pub tp_tre: bool,
}

impl Config {
    /// L'ora `h` cade nella fascia di silenzio scelta?
    pub fn quiet_at(&self, h: u32) -> bool {
        let (a, b) = match self.quiet { 1 => (22, 7), 2 => (21, 8), 3 => (23, 6), _ => return false };
        h >= a || h < b
    }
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
        // Carta e luce: niente vetro sfocato (docs/carta-e-luce.md).
        c.blur = false;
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
        c.dock = if has("q032", "destro") {
            DockPos::Right
        } else if has("q032", "tutta-larghezza") {
            DockPos::Panel
        } else if has("q032", "laterale") {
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
        c.global_menu = has("q027", "alta") || has("q027", "comparsa");
        c.clock_center = has("q028", "centrale");
        c.status_pill = has("q029", "unico");
        c.launcher_menu = has("q037", "categorie");
        // Super da solo apre Mission Control con la ricerca (GNOME), salvo se Super è già la ricerca.
        c.activities = !has("q043", "tasto-windows");
        c.close_red = has("q007", "rosso");
        c.max_simple = has("q008", "semplice");
        c.notif_top = has("q039", "alto-centro");
        c.task_line = has("q036", "raggruppa") || has("q036", "etichette");
        // Ivan 20/12/2026: in alto a sinistra i menu dell'app davanti (nome, File, Visualizza…, come il
        // Mac), al centro data e ora che aprono gli avvisi (GNOME), a destra i segni; i tavoli non si vedono.
        c.global_menu = true;
        c.buttons = ButtonStyle::Seal;
        c.buttons_left = false;
        // Orizzonte al posto del dock (14/12/2026): niente ingrandimento, rimbalzi o puntini.
        c.dock = DockPos::Horizon;
        c.magnify = 100;
        c.dock_minimized = false;
        // L'Indice si apre a tutto schermo; il piccolo resta dove quello non ci sta, o se lo si sceglie.
        c.launcher_menu = false;
        // Tavoli con nome, uno per compito: non spariscono né si aggiungono da soli.
        c.dynamic_spaces = false;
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
            blur: false,
            tiling: true,
            switcher: Switcher::CmdTab,
            bar: Bar::TopFixed,
            clock: Clock::TimeDate,
            dock: DockPos::Horizon,
            dock_hide: DockHide::Fullscreen,
            magnify: 100,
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
            global_menu: true,
            clock_center: true,
            status_pill: true,
            launcher_menu: false,
            menu_icone: true,
            activities: true,
            close_red: false,
            max_simple: false,
            notif_top: true,
            task_line: false,
            dock_start: false,
            dock_trash: true,
            dock_minimized: false,
            dynamic_spaces: true,
            hot_corner: true,
            full_space: true,
            forma: Forma::Auto,
            left_hand: false,
            barra: false,
            batt_pct: true,
            isole: 0,
            barra_full: false,
            icone_titolo: false,
            nomi: true,
            sotto: 1,
            pw_online: false,
            contrasto: false,
            lettore: false,
            upd_auto: true,
            upd_anteprima: false,
            dia_facile: false,
            quiet: 0,
            blocco: 10,
            sveglia_vol: 70,
            sveglia_suono: 0,
            volume_pari: true,
            mouse_pct: 100,
            tasto_ritardo: 500,
            tasto_frequenza: 30,
            citta: 0,
            muti: 0,
            naturale: false,
            tp_pct: 100,
            tp_tocco: true,
            tp_destro: true,
            tp_naturale: true,
            tp_inerzia: true,
            tp_zoom: true,
            tp_tre: true,
        }
    }

    /// Disposizioni pronte: 0 = HaikuOS (il meglio dei tre), 1 = come macOS, 2 = come GNOME,
    /// 3 = come KDE Plasma. Cambiano solo le scelte di disposizione, non colori e accento.
    pub fn preset(&mut self, k: u8) {
        let (mode, accent, text, spaces, forma) = (self.mode, self.accent, self.text_pct, self.spaces, self.forma);
        *self = Config::reference();
        self.forma = forma;
        self.mode = mode;
        self.accent = accent;
        self.text_pct = text;
        self.spaces = spaces;
        match k {
            1 => {
                self.dock = DockPos::Floating;
                self.magnify = 150;
                self.dock_minimized = true;
                self.clock_center = false;
                self.status_pill = false;
                self.notif_top = false;
                self.dynamic_spaces = false;
                self.hot_corner = false;
                self.activities = false;
            }
            2 => {
                self.title = TitleAlign::Center;
                self.buttons_left = false;
                self.buttons = ButtonStyle::Flat;
                self.global_menu = false;
                self.dock = DockPos::Floating;
                self.magnify = 100;
                self.launch = Launch::Progress;
                self.switcher = Switcher::Thumbnails;
                self.close_red = true;
                self.max_simple = true;
                self.radius_u = 4;
                self.desktop_icons = false;
                self.dock_minimized = false;
            }
            3 => {
                self.title = TitleAlign::Left;
                self.buttons_left = false;
                self.buttons = ButtonStyle::Boxed;
                self.global_menu = false;
                self.clock_center = false;
                self.status_pill = false;
                self.notif_top = false;
                self.dock = DockPos::Panel;
                self.dock_hide = DockHide::Never;
                self.magnify = 100;
                self.launch = Launch::Progress;
                self.switcher = Switcher::Thumbnails;
                self.launcher_menu = true;
                self.close_red = true;
                self.max_simple = true;
                self.task_line = true;
                self.dock_start = true;
                self.dock_minimized = false;
                self.dynamic_spaces = false;
                self.hot_corner = false;
                self.radius_u = 1;
            }
            _ => {}
        }
    }

    /// Modo scuro effettivo all'ora `hour` (automatico: la notte, dalle 19 alle 6).
    pub fn dark_at(&self, hour: u8) -> bool {
        crate::theme::Luce::of(self.mode, hour).scura()
    }

    pub fn accent_rgb(&self) -> u32 {
        ACCENTS[self.accent % ACCENTS.len()].0
    }
}

/// Scelta come numero, per salvarla nei tavoli della persona (`Config::text`).
trait Num: Sized {
    fn num(self) -> i32;
    fn of(n: i32) -> Option<Self>;
}
impl Num for bool {
    fn num(self) -> i32 {
        self as i32
    }
    fn of(n: i32) -> Option<Self> {
        Some(n != 0)
    }
}
macro_rules! num {
    ($($t:ident [$($v:ident)*])*) => {$(impl Num for $t {
        /// Posto nell'elenco: si aggiunge solo in fondo, così i file vecchi restano giusti.
        fn num(self) -> i32 {
            match self { $($t::$v)|* => [$($t::$v),*].iter().position(|&v| v == self).unwrap_or(0) as i32 }
        }
        fn of(n: i32) -> Option<Self> { [$($t::$v),*].get(n as usize).copied() }
    })*};
    ($($t:ty)*) => {$(impl Num for $t {
        fn num(self) -> i32 { self as i32 }
        fn of(n: i32) -> Option<Self> { <$t>::try_from(n).ok() }
    })*};
}
num!(i32 u32 usize);
num! {
    TitleAlign [Center Left Hidden Toolbar]
    ButtonStyle [Lights Flat Boxed Large Seal]
    DockPos [Bottom Left Floating Top Panel Right Horizon]
    DockHide [Never Auto Fullscreen Dodge]
    Forma [Auto Scrivania Tablet Telefono Console Terminale Tastierino]
    Launch [Bounce Progress Dot]
    Switcher [AltTab CmdTab Thumbnails]
    Bar [TopFixed TopAuto BottomPanel]
    Clock [TimeDate Time DayDateTime Seconds]
    Wallpaper [Dynamic Single Solid Carousel Photo]
    Mode [Auto Light Dark]
    Shadow [Diffuse Thin Strong Dynamic]
}

/// Velocità del puntatore: la più lenta e la più veloce, in percento.
pub const MOUSE: (i32, i32) = (40, 250);

macro_rules! campi {
    ($($f:ident)*) => {
        impl Config {
            /// Scelte diverse da `d` (i predefiniti), una riga `scelta campo numero` ciascuna.
            pub fn text(&self, d: &Config) -> alloc::string::String {
                let Config { $($f: _),* } = self; // ogni campo è nell'elenco
                let mut t = alloc::string::String::new();
                $(if self.$f != d.$f {
                    t += &alloc::format!("scelta {} {}\n", stringify!($f), self.$f.num());
                })*
                t
            }
            /// Riprende le righe `scelta` di `text`; righe e valori sconosciuti si saltano.
            pub fn read(&mut self, text: &str) {
                for l in text.lines() {
                    let Some((k, v)) = l.strip_prefix("scelta ").and_then(|r| r.split_once(' ')) else { continue };
                    let Ok(n) = v.trim().parse::<i32>() else { continue };
                    match k {
                        $(stringify!($f) => if let Some(x) = Num::of(n) { self.$f = x },)*
                        _ => {}
                    }
                }
                self.accent = self.accent.min(ACCENTS.len() - 1);
                self.spaces = self.spaces.clamp(1, 9);
                self.text_pct = self.text_pct.clamp(100, 200);
                self.title_u = self.title_u.clamp(1, 6);
                self.radius_u = self.radius_u.clamp(0, 6);
                self.dock_size = self.dock_size.clamp(24, 96);
                self.magnify = self.magnify.clamp(100, 200);
                self.anim_ms = self.anim_ms.min(1000);
                self.sotto = self.sotto.min(2);
                self.sveglia_vol = self.sveglia_vol.clamp(10, 100);
                self.sveglia_suono = self.sveglia_suono.min(crate::squillo::SUONI.len() as u32 - 1);
                self.mouse_pct = self.mouse_pct.clamp(MOUSE.0, MOUSE.1);
                self.tasto_ritardo = self.tasto_ritardo.clamp(250, 1000);
                self.tasto_frequenza = self.tasto_frequenza.clamp(10, 30);
                self.tp_pct = self.tp_pct.clamp(MOUSE.0, MOUSE.1);
                self.citta = self.citta.min(haiku_orologio::CITIES.len() as u32 - 1);
            }
        }
    };
}
campi!(title title_u buttons_left buttons hover_symbols radius_u shadow blur tiling switcher bar clock dock dock_hide
    magnify launch desktop_icons wallpaper mode accent anim_ms spring spaces text_pct dock_size global_menu clock_center
    status_pill launcher_menu menu_icone activities close_red max_simple notif_top task_line dock_start dock_trash dock_minimized
    dynamic_spaces hot_corner full_space forma left_hand barra batt_pct isole barra_full icone_titolo nomi sotto quiet pw_online contrasto lettore upd_auto upd_anteprima dia_facile blocco mouse_pct naturale tp_pct tp_tocco tp_destro tp_naturale tp_inerzia tp_zoom tp_tre tasto_ritardo tasto_frequenza citta muti sveglia_vol sveglia_suono volume_pari);

#[cfg(test)]
mod quiet_tests {
    use super::*;
    #[test]
    fn silenzio_di_notte_attraversa_la_mezzanotte() {
        let mut c = Config::reference();
        assert!(!c.quiet_at(3));
        c.quiet = 1;
        assert!(c.quiet_at(23) && c.quiet_at(3) && !c.quiet_at(7) && !c.quiet_at(12) && c.quiet_at(22));
    }
}
