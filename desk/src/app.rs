//! Interfaccia tra la scrivania e le app: contesto condiviso, richieste, menu, cache miniature.
use crate::art;
use crate::config::Config;
use crate::fs::{Fs, Id, Kind};
use crate::geom::Rect;
use crate::icons::{AppIcon, Icons, Sym};
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::theme::Theme;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum AppKind {
    Files,
    Photos,
    Music,
    Preview,
    Terminal,
    Settings,
    Editor,
    Calculator,
    Dictionary,
    /// Haiku Studio: editor di giochi a schermo intero, gestito dal kernel (vedi `Desk::take_external`).
    Studio,
    About,
    /// Dischi: partizioni e volumi a schermo intero, gestito dal kernel come lo studio.
    /// In fondo all'elenco: i numeri delle app salvati nella configurazione non cambiano.
    Disks,
    /// Caratteri: gestore dei font. Fuori da `ALL_APPS` finché non entra nel lanciatore.
    Fonts,
    /// Browser (motore `web`). In fondo: i numeri salvati non cambiano.
    Browser,
    Calendar,
    Clock,
    Contacts,
    Mail,
    /// Posizione, radio e bussola: stessa logica del telefono (`haiku-strumenti`).
    Tools,
    Phone,
    /// Documenti: editor di testo ricco (titoli, allineamento, stili). In fondo: i numeri salvati non cambiano.
    Documents,
    /// Server: servizi, utenti e gruppi. In fondo: i numeri salvati non cambiano.
    Server,
    // Append only: existing persisted app indexes stay unchanged.
    Griglia,
    Scena,
    /// App isolata di prova (`apps/punto`): codice fuori dal kernel, finestra qui.
    Isolata,
    /// Messaggi (SMS), per ora le conversazioni del telefono; in fondo: i numeri salvati non cambiano.
    Messages,
    /// Fotocamera (docs/fotocamera.md): Foto, Video e Pro; in fondo, i numeri salvati non cambiano.
    Camera,
    /// Password (docs/password.md); in fondo: i numeri salvati non cambiano.
    Passwords,
    /// Appunti (docs/appunti.md): note Markdown; in fondo, i numeri salvati non cambiano.
    Notes,
    /// Gestionale (docs/gestionale.md): archivio libero; in fondo, i numeri salvati non cambiano.
    Base,
    /// Officina: si disegna il programma, il dietro si deduce (docs/costruttore.md §15).
    Officina,
    /// Installa: wizard dei pacchetti `.hpk` (docs/package-format.md). Si apre da un file, fuori da `ALL_APPS`.
    Installer,
    /// Installa HaikuOS: solo dalla chiavetta live; lo apre il kernel (`Desk::take_external`), fuori da `ALL_APPS`.
    Setup,
    /// Proprietà di un file in una finestra a parte (`apps::proprieta`), fuori da `ALL_APPS`.
    Proprieta,
    /// Diapason (docs/diapason.md): scrivere, registrare e mixare musica; in fondo, i numeri salvati non cambiano.
    Diapason,
    /// Sfoglia gli archivi come cartelle e ne crea (`apps/archivi`, solo fuori dal kernel).
    Archivi,
    /// I giochi in finestra (app isolate, `apps/gioco.rs`); i numeri salvati non cambiano.
    Chess,
    Cards,
    Wilkanoid,
    Ottone,
    Kart,
    Avventura,
    Impero,
    Taverna,
    Flipper,
    /// Assistente: la chat dell'IA locale; in fondo, i numeri salvati non cambiano.
    Assistente,
    /// Il DOS in finestra (`apps/dos-finestra`): si apre da un file, fuori da `ALL_APPS`.
    Dos,
    /// Le console d'epoca (`apps/console`): si apre dal file del gioco, fuori da `ALL_APPS`.
    Console,
    /// Proiettore (docs/manuali/proiettore.md): i filmati, coi codec di sistema (`apps/proiettore`, solo fuori dal kernel).
    Proiettore,
    /// Monitor attività (docs/monitor.md): chi lavora, quanto, e la mappa del sistema; in fondo, i numeri salvati non cambiano.
    Monitor,
    /// Un altro sistema avviato da un'immagine ISO (`apps::macchina`): si apre dal file, fuori da `ALL_APPS`.
    Macchina,
    /// App installata (`pacchetti`), col suo numero: vale solo per questa accensione, non si salva.
    Pkg(u8),
}

pub const ALL_APPS: [AppKind; 43] =
    [AppKind::Browser, AppKind::Mail, AppKind::Calendar, AppKind::Contacts, AppKind::Clock, AppKind::Files, AppKind::Photos, AppKind::Music, AppKind::Preview, AppKind::Terminal, AppKind::Settings, AppKind::Editor, AppKind::Documents, AppKind::Calculator, AppKind::Dictionary, AppKind::Studio, AppKind::Disks, AppKind::Tools, AppKind::Phone, AppKind::Server, AppKind::Griglia, AppKind::Scena, AppKind::Isolata, AppKind::Messages, AppKind::Camera, AppKind::Passwords, AppKind::Notes, AppKind::Base, AppKind::Officina, AppKind::Diapason, AppKind::Archivi, AppKind::Chess, AppKind::Cards, AppKind::Wilkanoid, AppKind::Ottone, AppKind::Kart, AppKind::Avventura, AppKind::Flipper, AppKind::Taverna, AppKind::Impero, AppKind::Assistente, AppKind::Proiettore, AppKind::Monitor];

impl AppKind {
    pub fn name(self) -> &'static str {
        crate::lang::tr(match self {
            AppKind::Files => "File",
            AppKind::Photos => "Foto",
            AppKind::Music => "Musica",
            AppKind::Preview => "Anteprima",
            AppKind::Terminal => "Terminale",
            AppKind::Settings => "Impostazioni",
            AppKind::Editor => "Testo",
            AppKind::Calculator => "Calcolatrice",
            AppKind::Dictionary => "Dizionario",
            AppKind::Studio => "Haiku Studio",
            AppKind::Chess => "Scacchi",
            AppKind::Cards => "Carte",
            AppKind::Wilkanoid => "Wilkanoid",
            AppKind::Ottone => "Ottone",
            AppKind::Kart => "Kart",
            AppKind::Avventura => "Avventura",
            AppKind::Impero => "Impero",
            AppKind::Taverna => "Taverna",
            AppKind::Flipper => "Flipper",
            AppKind::About => "Informazioni",
            AppKind::Disks => "Dischi",
            AppKind::Fonts => "Caratteri",
            AppKind::Browser => "Browser",
            AppKind::Calendar => "Calendario",
            AppKind::Clock => "Orologio",
            AppKind::Contacts => "Contatti",
            AppKind::Mail => "Posta",
            AppKind::Tools => "Strumenti",
            AppKind::Phone => "Telefono",
            AppKind::Documents => "Carta",
            AppKind::Server => "Server",
            AppKind::Griglia => "Griglia",
            AppKind::Scena => "Scena",
            AppKind::Isolata => "Punto",
            AppKind::Messages => "Messaggi",
            AppKind::Assistente => "Assistente",
            AppKind::Monitor => "Monitor attività",
            AppKind::Camera => "Fotocamera",
            AppKind::Passwords => "Password",
            AppKind::Notes => "Appunti",
            AppKind::Base => "Gestionale",
            AppKind::Officina => "Officina",
            AppKind::Installer => "Installa",
            AppKind::Setup => "Installa HaikuOS",
            AppKind::Proprieta => "Proprietà",
            AppKind::Diapason => "Diapason",
            AppKind::Archivi => "Archivi",
            AppKind::Dos => "DOS",
            AppKind::Console => "Console",
            AppKind::Proiettore => "Proiettore",
            AppKind::Macchina => "Macchina virtuale",
            // Il nome lo dà il pacchetto: non si traduce.
            AppKind::Pkg(n) => return crate::pacchetti::nome(n),
        })
    }
    pub fn icon(self) -> AppIcon {
        match self {
            AppKind::Files => AppIcon::Files,
            AppKind::Photos => AppIcon::Photos,
            AppKind::Music => AppIcon::Music,
            AppKind::Preview => AppIcon::Preview,
            AppKind::Terminal => AppIcon::Terminal,
            AppKind::Settings => AppIcon::Settings,
            AppKind::Editor => AppIcon::Editor,
            AppKind::Calculator => AppIcon::Calculator,
            AppKind::Dictionary => AppIcon::Book,
            AppKind::Studio => AppIcon::Studio,
            AppKind::Chess => AppIcon::Chess,
            AppKind::Cards => AppIcon::Cards,
            AppKind::Wilkanoid => AppIcon::Bricks,
            AppKind::Ottone | AppKind::Kart | AppKind::Avventura | AppKind::Impero | AppKind::Taverna | AppKind::Flipper => AppIcon::Studio,
            AppKind::About => AppIcon::Logo,
            AppKind::Disks => AppIcon::Disks,
            AppKind::Setup => AppIcon::Logo,
            AppKind::Proprieta => AppIcon::Files,
            AppKind::Diapason => AppIcon::Diapason,
            AppKind::Archivi => AppIcon::Archivi,
            AppKind::Dos => AppIcon::Terminal,
            AppKind::Console => AppIcon::Studio,
            AppKind::Proiettore => AppIcon::Proiettore,
            AppKind::Macchina => AppIcon::Terminal,
            AppKind::Fonts => AppIcon::Fonts,
            AppKind::Browser => AppIcon::Browser,
            AppKind::Calendar => AppIcon::Calendar,
            AppKind::Clock => AppIcon::Clock,
            AppKind::Contacts => AppIcon::Contacts,
            AppKind::Mail => AppIcon::Mail,
            AppKind::Tools => AppIcon::Tools,
            AppKind::Phone => AppIcon::Phone,
            AppKind::Documents => AppIcon::Documents,
            AppKind::Server => AppIcon::Server,
            AppKind::Griglia => AppIcon::Sheet,
            AppKind::Scena => AppIcon::Slides,
            AppKind::Isolata => AppIcon::Punto,
            AppKind::Messages | AppKind::Assistente => AppIcon::Messages,
            AppKind::Monitor => AppIcon::Monitor,
            AppKind::Camera => AppIcon::Video,
            AppKind::Passwords => AppIcon::Key,
            AppKind::Notes => AppIcon::Notes,
            AppKind::Base => AppIcon::Base,
            AppKind::Officina => AppIcon::Officina,
            AppKind::Installer => AppIcon::Package,
            AppKind::Pkg(n) => AppIcon::Pkg(n),
        }
    }
    pub fn from_index(i: u8) -> AppKind {
        ALL_APPS[(i as usize).min(ALL_APPS.len() - 1)]
    }
    /// Parole chiave per la ricerca.
    pub fn keywords(self) -> &'static str {
        match self {
            AppKind::Files => "file finder cartelle archivio dolphin",
            AppKind::Dos => "dos giochi programmi com exe",
            AppKind::Console => "console giochi emulatore game boy advance color gba gbc nes nintendo master system game gear mega drive genesis sega super nintendo snes",
            AppKind::Dictionary => "dizionario parole traduzione inglese italiano",
            AppKind::Photos => "foto immagini galleria album",
            AppKind::Music => "musica audio video lettore player brani",
            AppKind::Preview => "anteprima visualizzatore immagini",
            AppKind::Terminal => "terminale shell console comandi",
            AppKind::Settings => "impostazioni preferenze sistema aspetto dock",
            AppKind::Editor => "testo editor note scrivere",
            AppKind::Calculator => "calcolatrice conti numeri",
            AppKind::Studio => "studio giochi editor videogiochi mappe kart creature strategia",
            AppKind::Chess => "scacchi gioco partita chess",
            AppKind::Cards => "carte napoletane scopa briscola scopone gioco",
            AppKind::Wilkanoid => "wilkanoid mattoni palla gioco arcade",
            AppKind::Ottone => "ottone platformer salti monete livelli gioco",
            AppKind::Kart => "kart corsa gara pista macchine gioco",
            AppKind::Avventura => "avventura ruolo rpg creature sfide mappa gioco",
            AppKind::Impero => "impero città citta costruire strategia gioco",
            AppKind::Taverna => "taverna carte gwent mazzo duello gioco",
            AppKind::Flipper => "flipper pinball pallina gioco lamplight",
            AppKind::About => "informazioni haikuos versione",
            AppKind::Fonts => "caratteri font tipi carattere anteprima",
            AppKind::Calendar => "calendario agenda promemoria eventi date mese",
            AppKind::Clock => "orologio ora cronometro timer sveglia",
            AppKind::Contacts => "contatti rubrica numeri telefono persone",
            AppKind::Phone => "telefono chiamate tastierino numeri spam blocca registra segreteria",
            AppKind::Griglia => "griglia foglio calcolo tabella numeri excel numbers xlsx csv",
            AppKind::Scena => "scena slide diapositive presentazioni keynote powerpoint pptx",
            AppKind::Isolata => "punto app isolata sandbox ring 3 prova",
            AppKind::Messages => "messaggi sms conversazioni",
            AppKind::Assistente => "assistente ia intelligenza artificiale chat domanda",
            AppKind::Monitor => "monitor attività gestione task manager processi servizi risorse cpu memoria ram gpu kernel microkernel mappa prestazioni lento",
            AppKind::Camera => "fotocamera camera scatta foto video registra pro webcam",
            AppKind::Base => "gestionale archivio database tabelle clienti ordini magazzino airtable hbase",
            AppKind::Officina => "officina costruttore editor programmi app crea schermate database gestionale filo",
            AppKind::Notes => "appunti note markdown md quaderno diario obsidian notion bear task collegamenti",
            AppKind::Passwords => "password chiavi portachiavi codici otp due fattori wifi passkey carte",
            AppKind::Documents => "carta documenti word pages docs testo titoli office",
            AppKind::Server => "server nas rete servizi utenti gruppi condivisione cartelle vpn backup cloud synology",
            AppKind::Tools => "strumenti posizione gps mappa radio fm bussola sensori",
            AppKind::Mail => "posta email mail messaggi lettere",
            AppKind::Browser => "browser web internet siti pagine safari firefox chrome navigare",
            AppKind::Installer => "installa pacchetto hpk hlw hwin hmac deb apt ubuntu app programmi linux windows mac sito siti link web",
            AppKind::Setup => "installa haikuos sistema disco chiavetta live",
            AppKind::Proprieta => "proprietà informazioni file dettagli",
            AppKind::Diapason => "diapason musica registra comporre mixer brano canzone daw garageband logic pro tools ableton midi",
            AppKind::Proiettore => "proiettore film filmato video guarda player mp4 mkv webm mov avi quicktime vlc cinema",
            AppKind::Macchina => "macchina virtuale iso vm avvia sistema linux",
            AppKind::Archivi => "archivi zip rar 7z origami comprimi estrai decomprimi password winrar",
            AppKind::Pkg(_) => "",
            AppKind::Disks => "dischi partizioni formatta volumi ssd hdd nvme sata usb raid kintsugi gparted utility disco",
        }
    }
}

/// App che apre un file per tipo.
pub fn app_for(k: &Kind) -> AppKind {
    match k {
        Kind::Folder => AppKind::Files,
        Kind::Image { .. } => AppKind::Preview,
        Kind::Audio { .. } | Kind::Video { .. } => AppKind::Music,
        Kind::Text(_) | Kind::Code(_) => AppKind::Editor,
        Kind::Rich(_) | Kind::Office(_) => AppKind::Documents,
        Kind::App(i) => AppKind::from_index(*i),
        Kind::Doc | Kind::Archive => AppKind::Preview,
    }
}

/// Un filmato vero, dal nome: i byte sono in memoria (`Office`) o ancora sul volume (`Doc`).
pub fn filmato(k: &Kind, name: &str) -> bool {
    matches!(k, Kind::Office(_) | Kind::Doc) && matches!(estensione(name).as_str(), "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "ts" | "m2ts" | "mts" | "ogv" | "ivf" | "y4m")
}

/// Keep the old kind-only routing for callers without a filename. Office
/// variants share a byte-backed kind but are routed by their extension.
pub fn app_for_file(k: &Kind, name: &str) -> AppKind {
    let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    if matches!(k, Kind::Office(_) | Kind::Text(_)) && ext.eq_ignore_ascii_case("csv")
        || matches!(k, Kind::Office(_)) && (ext.eq_ignore_ascii_case("xlsx") || ext.eq_ignore_ascii_case("ods")) {
        AppKind::Griglia
    } else if matches!(k, Kind::Office(_)) && (ext.eq_ignore_ascii_case("pptx") || ext.eq_ignore_ascii_case("odp")) {
        AppKind::Scena
    } else if crate::apps::iso::ready() && crate::exe::is_dos(k, name) {
        AppKind::Dos
    } else if crate::apps::iso::ready() && crate::exe::is_console(k, name) {
        AppKind::Console
    } else if matches!(k, Kind::Text(_) | Kind::Code(_)) && crate::officina::script(name) && crate::officina::pronta()
        || matches!(k, Kind::Office(_)) && (crate::pacchetti::est(name).is_some() || crate::officina::pacchetto(name) || crate::exe::is_exe(k, name) || crate::officina::elf(k)) {
        AppKind::Installer
    } else if crate::apps::iso::ready() && matches!(k, Kind::Office(_)) && crate::archivi::archivio(name) {
        AppKind::Archivi
    } else if crate::apps::macchina::pronta() && matches!(k, Kind::Office(_)) && ext.eq_ignore_ascii_case("iso") {
        AppKind::Macchina
    } else if crate::apps::iso::ready() && filmato(k, name) {
        AppKind::Proiettore
    } else if matches!(k, Kind::Office(_)) && ext.eq_ignore_ascii_case("kdbx") {
        AppKind::Passwords
    } else if matches!(k, Kind::Office(_)) && ext.eq_ignore_ascii_case("pdf") {
        AppKind::Preview
    } else if matches!(k, Kind::Office(_)) && crate::riserva::e_carattere(name) {
        AppKind::Fonts
    } else if matches!(k, Kind::Office(_)) && ext.eq_ignore_ascii_case("zip") {
        // Un archivio: aprirlo lo estrae (`archivi`), come GNOME File e il Mac.
        AppKind::Files
    } else if matches!(k, Kind::Text(_)) && (ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("canvas")) {
        AppKind::Notes
    } else if matches!(k, Kind::Text(_)) && (ext.eq_ignore_ascii_case("m3u") || ext.eq_ignore_ascii_case("m3u8")) {
        // Una playlist: Musica la importa.
        AppKind::Music
    } else if matches!(k, Kind::Text(_)) && ext.eq_ignore_ascii_case("hbase") {
        AppKind::Base
    } else if matches!(k, Kind::Text(_)) && ext.eq_ignore_ascii_case("diapason") {
        AppKind::Diapason
    } else if matches!(k, Kind::Text(_)) && ext.eq_ignore_ascii_case("ics") {
        AppKind::Calendar
    } else if matches!(k, Kind::Text(_)) && ext.eq_ignore_ascii_case("vcf") {
        AppKind::Contacts
    } else if matches!(k, Kind::Office(_) | Kind::Text(_)) && ext.eq_ignore_ascii_case("hgame") {
        // Un gioco di Haiku Studio.
        AppKind::Studio
    } else if matches!(k, Kind::Office(_)) && crate::importa::di_testo(name) {
        // Un testo in un'altra codifica.
        AppKind::Editor
    } else {
        app_for(k)
    }
}

/// Le app che sanno aprire il file (Apri con): prima quella del sistema, poi Testo per ogni testo,
/// Anteprima per testi e immagini, Foto per le immagini, Diapason per le note di un brano (`.mid`).
pub fn apps_for_file(k: &Kind, name: &str) -> Vec<AppKind> {
    let mut v = alloc::vec![app_for_file(k, name)];
    // Uno zip o l'immagine di un CD può essere un gioco del DOS.
    if crate::apps::iso::ready() && matches!(k, Kind::Office(_) | Kind::Doc) && matches!(estensione(name).as_str(), "zip" | "iso") {
        v.push(AppKind::Dos);
    }
    let text = matches!(k, Kind::Text(_) | Kind::Code(_)) || matches!(k, Kind::Office(_)) && crate::importa::di_testo(name);
    if (text && crate::officina::pacchetto(name) || matches!(k, Kind::Office(_)) && crate::officina::archivio(name) && crate::officina::pronta()) && v[0] != AppKind::Installer {
        v.push(AppKind::Installer);
    }
    let img = matches!(k, Kind::Image { .. });
    let note = matches!(k, Kind::Audio { dati, .. } if dati.starts_with(b"MThd"));
    for (a, si) in [(AppKind::Diapason, note), (AppKind::Editor, text), (AppKind::Preview, text || img), (AppKind::Photos, img)] {
        if si && !v.contains(&a) {
            v.push(a);
        }
    }
    // Il CSV di un altro gestore di password.
    if estensione(name) == "csv" {
        v.push(AppKind::Passwords);
    }
    // «Apri con → Posta»: un messaggio nuovo col file allegato.
    if crate::apps::iso::ready() && matches!(k, Kind::Text(_) | Kind::Code(_) | Kind::Rich(_) | Kind::Office(_) | Kind::Image { .. }) {
        v.push(AppKind::Mail);
    }
    v
}

/// Le app che sanno aprire `f`, la predefinita per prima: quella scelta dalla persona per l'estensione, se no quella del
/// sistema. Un'app installata che dichiara il tipo passa davanti dove il sistema non ne ha una apposta.
pub fn apps_di(fs: &Fs, f: Id, scelte: &[(String, AppKind)]) -> Vec<AppKind> {
    if let Some(n) = crate::pacchetti::di(fs, f) {
        return alloc::vec![AppKind::Pkg(n)];
    }
    let n = fs.node(f);
    let (mut v, e) = (apps_for_file(&n.kind, &n.name), estensione(&n.name));
    let loro = crate::pacchetti::che_aprono(fs, &e).into_iter().map(AppKind::Pkg);
    const NOSTRE: [&str; 3] = ["docx", "odt", "hdoc"];
    let generica = matches!(n.kind, Kind::Office(_) | Kind::Text(_) | Kind::Archive | Kind::Doc) && v[0] == app_for(&n.kind) && !crate::importa::di_testo(&n.name) && !NOSTRE.contains(&&e[..]);
    let dove = if generica { 0 } else { v.len() };
    v.splice(dove..dove, loro);
    if let Some(i) = scelte.iter().find(|p| p.0 == e).and_then(|p| v.iter().position(|&a| a == p.1)) {
        v[..=i].rotate_right(1);
    }
    v
}

/// Estensione del nome in minuscolo, senza il punto («» se non c'è): la chiave delle app predefinite.
pub fn estensione(name: &str) -> String {
    name.rsplit_once('.').filter(|(a, _)| !a.is_empty()).map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// Icona del file `f`: un'app installata ha la sua.
pub fn icona_di(fs: &Fs, f: Id) -> AppIcon {
    let n = fs.node(f);
    crate::pacchetti::di(fs, f).map_or_else(|| file_icon(&n.kind, &n.name), AppIcon::Pkg)
}

pub fn file_icon(k: &Kind, name: &str) -> AppIcon {
    match k {
        Kind::Folder => AppIcon::Folder,
        Kind::Image { .. } => AppIcon::Image,
        Kind::Audio { .. } => AppIcon::Audio,
        Kind::Video { .. } => AppIcon::Movie,
        Kind::Office(_) if app_for_file(k, name) == AppKind::Fonts => AppIcon::Fonts,
        _ if filmato(k, name) => AppIcon::Movie,
        Kind::Text(_) if app_for_file(k, name) == AppKind::Griglia => AppIcon::Sheet,
        Kind::Text(_) if app_for_file(k, name) == AppKind::Contacts => AppIcon::Contacts,
        Kind::Text(_) if app_for_file(k, name) == AppKind::Diapason => AppIcon::Diapason,
        Kind::Text(_) => AppIcon::Text,
        Kind::Code(_) => AppIcon::Code,
        Kind::Office(_) => match app_for_file(k, name) {
            AppKind::Griglia => AppIcon::Sheet,
            AppKind::Scena => AppIcon::Slides,
            AppKind::Installer => AppIcon::Package,
            AppKind::Files => AppIcon::Archive,
            _ => AppIcon::Doc,
        },
        Kind::Rich(_) => AppIcon::Doc,
        Kind::Archive => {
            if name.ends_with(".bin") || name.ends_with(".iso") {
                AppIcon::Disk
            } else {
                AppIcon::Archive
            }
        }
        Kind::Doc => AppIcon::Doc,
        Kind::App(i) => AppKind::from_index(*i).icon(),
    }
}

/// Richieste delle app alla scrivania.
#[derive(Clone, Debug)]
pub enum Req {
    Open(Id),
    /// Il Dizionario, già sulla parola.
    Dizionario(String),
    /// La finestra di chi chiede prende la forma del video `w`×`h`, al più tre quarti dello schermo.
    Forma(i32, i32),
    /// Archivi, per farne un archivio di questi (della stessa cartella).
    Comprimi(Vec<Id>),
    OpenWith(AppKind, Id),
    /// Apre il file e chiede se stamparlo, come con Ctrl+P.
    Stampa(Id),
    Launch(AppKind),
    /// Apre l'app e le dice dove andare: un numero (Telefono chiama, Messaggi apre la conversazione) o un indirizzo (Posta scrive).
    To(AppKind, String),
    /// Nuovo foglio dell'app unito al fascicolo di chi lo chiede: le schede di Konsole e dei browser.
    /// Il testo, se c'è, va a `App::restore` (l'indirizzo da aprire).
    Tab(AppKind, String),
    /// Riapre l'ultima scheda chiusa, nel fascicolo di chi lo chiede (Ctrl+Maiusc+T).
    Riapri,
    /// Svuotare il Cestino: non torna, quindi il sistema chiede prima.
    Svuota,
    /// Eliminare per sempre questi file: il sistema chiede prima.
    Elimina(Vec<Id>),
    QuickLook(Id),
    Notify { app: AppKind, title: String, body: String },
    CloseMe,
    /// Schermo intero sì o no per il foglio davanti (presentazione di Anteprima).
    Full(bool),
    /// La configurazione è cambiata: ricalcolare tema e sfondo.
    Restyle,
    /// Accende o spegne il Silenzio.
    Silence(bool),
    /// Riproduzione iniziata o fermata (per Centro di controllo).
    NowPlaying,
    /// L'app chiede la password della persona prima di mostrare qualcosa di chiuso (Foto › Nascoste):
    /// se è giusta il sistema le manda `App::go("sblocca")`.
    Unlock(AppKind),
    /// Copia una password o un codice: non entra nel vassoio degli appunti e si toglie dopo 90 secondi,
    /// anche ad app chiusa, o bloccando lo schermo.
    CopiaSegreta(String),
    /// Nuova password della schermata di blocco (`None` = toglierla).
    SetPassword(Option<String>),
    /// Utenti, condivisioni e servizi del Server cambiati: testo da salvare su disco.
    ServerSave(String),
    /// Avvisi a tempo dell'app (sveglie e timer dell'Orologio): secondi di qui dal 2000 e testo.
    /// Prendono il posto di quelli di prima; il sistema li tiene anche ad app chiusa.
    Alarms(AppKind, alloc::vec::Vec<(u32, String)>),
    /// Fa sentire un attimo la sveglia (Impostazioni › Suono).
    ProvaSveglia,
    /// Il menu che l'app apre riguarda questo file (o cartella): le voci del sistema del menu del
    /// file (`desk::APRI_CON`, `SFONDO`, `COPIA_PERCORSO`, `PROPRIETA`) lavorano su di lui.
    MenuDi(Id),
    /// Il foglio «Proprietà» del file o della cartella (Alt+Invio).
    Proprieta(Id),
    /// La casella di Cerca del titolo (`App::cerca`) prende i tasti (`true`) o li lascia.
    Cerca(bool),
    /// Luce di un'app: `None` = segue l'ora, se no sempre scura (vero) o sempre chiara.
    Luce(AppKind, Option<bool>),
    /// Due parole sul foglio di chi lo chiede, come l'eco di un comando.
    Eco(String),
    /// Il confronto fra due documenti: com'era il primo, com'è il secondo.
    Confronta(Id, Id),
    /// App predefinita per un'estensione (`None` = di nuovo quella del sistema).
    Predefinita(String, Option<AppKind>),
    /// Dal Monitor attività e da `kill` nel Terminale: la finestra col suo numero si chiude (0, come con la ×), si ferma senza salvare (1), viene davanti (2).
    Finestra(u32, u8),
}

/// Una miniatura: se è ridotta da un'altra (si rifà in un attimo, e non si salva), e l'ultimo disegno in cui è servita.
struct Mini {
    b: Bitmap,
    ridotta: bool,
    giro: u32,
}

impl Mini {
    fn serve(&self, giro: u32) -> bool {
        giro.wrapping_sub(self.giro) <= 1
    }
}

/// Cache delle miniature (foto, fotogrammi video, copertine) per (file, larghezza, altezza, istante).
pub struct Thumbs {
    map: BTreeMap<(Id, i32, i32, i32), Mini>,
    /// Miniature generate (non lette dalla cache): serve a sapere quando salvare la cache.
    pub made: u32,
    /// Quanto è grande il foglio che si disegna rispetto al vero, in 1024esimi: meno se si sta aprendo o se è nei Tavoli.
    pub(crate) scala: i32,
    /// Conta i disegni della scena.
    pub(crate) giro: u32,
}

impl Default for Thumbs {
    fn default() -> Thumbs {
        Thumbs { map: BTreeMap::new(), made: 0, scala: 1024, giro: 0 }
    }
}

/// Oltre questi pixel (32 MB) le miniature che non servono più se ne vanno, dalla più vecchia.
const MINIATURE: usize = 8 << 20;

/// Impronta dei parametri che generano la miniatura di `id` (foto, video, copertina generati);
/// `None` per le istantanee e gli altri file (non vanno nella cache su disco).
fn gen_tag(fs: &Fs, id: Id) -> Option<u32> {
    let (k, scene, seed) = match fs.get(id).map(|n| &n.kind)? {
        Kind::Image { scene, seed, cap: 0, .. } => (1u32, *scene as u32, *seed),
        Kind::Video { scene, seed, cap: 0, .. } => (2, *scene as u32, *seed),
        Kind::Audio { seed, dati, .. } if dati.is_empty() => (3, 0, *seed),
        _ => return None,
    };
    Some(k | scene << 4 | seed.wrapping_mul(0x9E37_79B1) << 12)
}

impl Thumbs {
    pub(crate) fn dimentica(&mut self, id: Id) {
        self.map.retain(|k, _| k.0 != id);
    }

    pub fn get(&mut self, fs: &Fs, id: Id, w: i32, h: i32) -> &Bitmap {
        self.frame(fs, id, w, h, 0)
    }

    /// Fotogramma `t` (video) o immagine fissa.
    pub fn frame(&mut self, fs: &Fs, id: Id, w: i32, h: i32, t: i32) -> &Bitmap {
        let (w, h) = (w.clamp(1, 2400), h.clamp(1, 1600));
        let k = (id, w, h, t);
        if !self.map.contains_key(&k) {
            self.sfoltisci();
            let b = self.riduci(k).or_else(|| {
                let (w, h) = self.madre(fs, k)?;
                let s = core::mem::replace(&mut self.scala, 1024);
                self.frame(fs, id, w, h, t);
                self.scala = s;
                self.riduci(k)
            });
            let ridotta = b.is_some();
            let b = b.unwrap_or_else(|| {
                self.made = self.made.wrapping_add(1);
                // Il foglio si è fermato: quella letta mentre si muoveva era grande quasi uguale, e non serve più.
                self.map.retain(|k, m| k.0 != id || k.3 != t || (k.1 - w).abs() > w / 16 || m.serve(self.giro));
                genera(fs, id, w, h, t)
            });
            self.map.insert(k, Mini { b, ridotta, giro: 0 });
        }
        let m = self.map.get_mut(&k).unwrap();
        m.giro = self.giro;
        &m.b
    }

    /// La miniatura `k` da una già letta dal file con le stesse proporzioni e grande almeno il doppio. Finché il foglio è in
    /// piccolo basta quasi: quella è una stima del vero, e la molla che apre il foglio passa un filo oltre.
    fn riduci(&self, (id, w, h, t): (Id, i32, i32, i32)) -> Option<Bitmap> {
        let ferma = self.scala == 1024;
        let da = if ferma { 2 * w } else { w * 15 / 16 };
        let uguali = |k: &(Id, i32, i32, i32)| (k.1 * h - k.2 * w).abs() <= if ferma { k.1.max(k.2) } else { k.1 * h / 16 };
        let (_, m) = self.map.range((id, da, 0, 0)..(id + 1, 0, 0, 0)).find(|(k, m)| !m.ridotta && k.3 == t && uguali(k))?;
        Some(if m.b.w >= 2 * w { m.b.downscale(w, h) } else { m.b.resample(w, h) })
    }

    /// La misura da leggere dal file per ridurre poi da lì: 512 pixel per tutte le piccole di una foto vera, e per un foglio in
    /// piccolo quella che ha da grande. Un filmato che va avanti no: ogni fotogramma serve una volta.
    fn madre(&self, fs: &Fs, (id, w, h, t): (Id, i32, i32, i32)) -> Option<(i32, i32)> {
        let vera = match &fs.get(id)?.kind {
            Kind::Image { cap, .. } | Kind::Video { cap, .. } => *cap > 0,
            Kind::Audio { dati, .. } => !dati.is_empty(),
            _ => false,
        };
        let (a, b) = aspect(fs, id);
        let m = a.max(b);
        if t != 0 {
            None
        } else if vera && w.max(h) <= 256 && (m > 512 || m == 1) {
            Some((512 * a / m, 512 * b / m))
        } else {
            (self.scala != 1024).then(|| (w * 1024 / self.scala.max(1), h * 1024 / self.scala.max(1)))
        }
    }

    /// Via le ridotte che non servono più, e se le altre sono tante anche quelle, dalla più vecchia.
    fn sfoltisci(&mut self) {
        let giro = self.giro;
        self.map.retain(|_, m| !m.ridotta || m.serve(giro));
        let mut n: usize = self.map.values().map(|m| m.b.px.len()).sum();
        while n > MINIATURE {
            let Some((&k, _)) = self.map.iter().filter(|(_, m)| !m.serve(giro)).max_by_key(|(_, m)| giro.wrapping_sub(m.giro)) else { return };
            n -= self.map.remove(&k).map_or(0, |m| m.b.px.len());
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Miniature generate da salvare nella cache su disco: (chiave, immagine).
    pub fn export(&self, fs: &Fs) -> Vec<([u32; 6], &Bitmap)> {
        self.map
            .iter()
            .filter(|(_, m)| !m.ridotta)
            .filter_map(|(&(id, w, h, t), m)| Some(([1, id as u32, w as u32, h as u32, t as u32, gen_tag(fs, id)?], &m.b)))
            .collect()
    }

    /// Rimette una miniatura letta dalla cache, se il file `id` la genera ancora allo stesso modo.
    pub fn import(&mut self, fs: &Fs, key: &[u32; 6], b: Bitmap) -> bool {
        let id = key[1] as Id;
        let ok = key[0] == 1 && gen_tag(fs, id) == Some(key[5]) && b.w == key[2] as i32 && b.h == key[3] as i32;
        if ok && self.map.len() < 260 {
            self.map.insert((id, key[2] as i32, key[3] as i32, key[4] as i32), Mini { b, ridotta: false, giro: self.giro });
        }
        ok
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// La miniatura dal file: per le foto vere legge tutti i pixel, per le copertine apre il brano.
pub(crate) fn genera(fs: &Fs, id: Id, w: i32, h: i32, t: i32) -> Bitmap {
    let scatto = |n: usize| fs.captures.get(n).map(|b| b.downscale(w, h)).unwrap_or_default();
    match fs.get(id).map(|n| &n.kind) {
        Some(Kind::Image { cap, .. }) if *cap > 0 => crate::foto_casa::pixel(fs, id, *cap, w.max(h)).map_or_else(|| Bitmap::new(w, h, 0xFF808080), |b| b.downscale(w, h)),
        Some(Kind::Video { cap, frames, .. }) if *cap > 0 => scatto(*cap as usize - 1 + (t / 16).max(0) as usize % (*frames).max(1) as usize),
        Some(Kind::Image { scene, seed, .. }) => art::photo(*scene, *seed, w, h, 0),
        Some(Kind::Video { scene, seed, .. }) => art::photo(*scene, *seed + 100, w, h, t),
        Some(Kind::Audio { seed, dati, .. }) => crate::suono::copertina(dati, w, h).unwrap_or_else(|| art::cover(*seed, w, h)),
        _ => Bitmap::new(w, h, 0xFF808080),
    }
}

/// Proporzioni (larghezza, altezza) di un file immagine o video.
pub fn aspect(fs: &Fs, id: Id) -> (i32, i32) {
    match fs.get(id).map(|n| &n.kind) {
        Some(Kind::Image { w, h, .. }) => (*w as i32, *h as i32),
        Some(Kind::Video { cap, .. }) if *cap > 0 => fs.captures.get(*cap as usize - 1).map_or((16, 9), |b| (b.w, b.h)),
        Some(Kind::Video { .. }) => (16, 9),
        _ => (1, 1),
    }
}

/// Stato della riproduzione condiviso tra Musica, Centro di controllo e notifiche.
#[derive(Clone, Debug, Default)]
pub struct Media {
    pub track: Option<Id>,
    /// Il brano che viene dopo da solo: il suo suono si attacca a quello di `track`, senza pausa.
    pub poi: Option<Id>,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Posizione e durata in ms.
    pub pos: u32,
    pub dur: u32,
    /// Volume 0..=1000 e quello di prima del muto (0 = non muto).
    pub volume: i32,
    pub muto: i32,
    pub casuale: bool,
    pub ripeti: bool,
    /// Comando del player di sistema: 1 play/pausa, 2 successivo, 3 precedente, 4 casuale, 5 ripeti,
    /// 9 apri il brano.
    pub cmd: u8,
    /// Punto del brano scelto sul cursore del tempo (ms).
    pub vai: Option<u32>,
    /// Il programma isolato che suona (`iso::PROGS`): i comandi vanno a lui. Se parte un altro, `basta` gli dice di fermarsi.
    pub chi: Option<u8>,
    pub basta: Option<u8>,
}

/// Save only after the platform has committed the document. For a new file
/// the adapter must refuse collisions even if not yet displayed by the desk.
pub type OfficeStore = fn(name: &str, data: &[u8], replace: bool) -> bool;

/// Operazione sulla casa cifrata dell'utente (`/Users/<nome>`, cassaforte Kintsugi), dal kernel.
pub enum HomeOp<'a> {
    /// Accesso: apre la casa con la password (la crea al primo accesso).
    Open(&'a str),
    /// Password cambiata da un amministratore: apre con la password di prima o con la chiave di
    /// recupero e mette `new` al posto della vecchia.
    Reset { key: &'a str, new: &'a str },
    /// Nuova password della casa aperta (Impostazioni).
    Password(&'a str),
}

/// Esito di [`HomeOp`].
#[derive(Debug, PartialEq, Eq)]
pub enum Home {
    Opened,
    /// Aperta, con una chiave di recupero nuova da mostrare una volta sola.
    Recovery(String),
    /// La chiave non apre la casa.
    Refused,
}

pub type HomeFn = fn(name: &str, op: HomeOp) -> Home;

pub struct Ctx<'a> {
    pub office_store: Option<OfficeStore>,
    pub fs: &'a mut Fs,
    pub media: &'a mut Media,
    pub th: &'a Theme,
    /// Forma della scrivania (docs/forme.md): l'app la usa solo per disporre il proprio contenuto.
    pub forma: crate::config::Forma,
    pub cfg: &'a mut Config,
    /// Scelte di partenza («Predefiniti» delle Impostazioni).
    pub def: &'a Config,
    pub icons: &'a mut Icons,
    pub thumbs: &'a mut Thumbs,
    pub reqs: &'a mut Vec<Req>,
    /// App predefinite scelte dalla persona: estensione e app (Impostazioni › App predefinite).
    pub predefinite: &'a [(String, AppKind)],
    /// App con una luce loro (Impostazioni › Aspetto): sempre scura (vero) o sempre chiara.
    pub luci: &'a [(AppKind, bool)],
    /// Silenzio acceso: gli avvisi si trattengono nell'elenco senza biglietto (Impostazioni › Avvisi).
    pub silence: bool,
    /// Luminosità dello schermo, 150..=1000.
    pub brightness: &'a mut i32,
    /// Avvisi nell'elenco.
    pub notifs: usize,
    /// Appunti di testo del sistema (copia e incolla tra le app).
    pub clip: &'a mut String,
    /// È aperto un menu a lista.
    pub menu: bool,
    /// Ctrl tenuto giù (Ctrl e rotella nel Terminale).
    pub ctrl: bool,
    /// C'è un trackpad che conta le dita: le Impostazioni ne mostrano le scelte.
    pub trackpad: bool,
    /// File tagliati o copiati (Taglia/Copia di File e della scrivania): elementi e «tagliati».
    pub file_clip: &'a mut (Vec<Id>, bool),
    /// Promemoria delle app per la persona, a righe col nome dell'app davanti (segnalibri e
    /// cronologia del Browser): comune a tutte le finestre, salvato coi tavoli.
    pub memo: &'a mut String,
    /// Cookie e dati dei siti della persona, comuni a tutte le finestre del Browser.
    pub siti: &'a web::storage::Storage,
    /// Il puntatore, per ciò che si accende al passaggio (la × di Cerca).
    pub mouse: (i32, i32),
    pub now_ms: u32,
    /// Minuti dal 1/1/2026 (data dei file).
    pub now_min: u32,
    /// La tastiera dice anche quando un tasto torna su (`App::su`).
    pub tiene: bool,
    /// Dimensione logica dello schermo.
    pub screen: (i32, i32),
    /// C'è un altro schermo, per chi guarda (`App::fuori`).
    pub altro: bool,
    /// Scala dello schermo in 1/256 (256 = un punto per pixel): per le app che disegnano a pixel veri.
    pub scale: i32,
    /// L'utente della sessione ha una password.
    pub has_password: bool,
    /// Utente della sessione: nome, amministratore.
    pub user: (&'a str, bool),
    /// Sale casuale fresco (dal kernel) per la prossima password.
    pub salt: [u8; 16],
    /// Data e ora locali.
    pub time: crate::desk::Time,
}

/// Un filtro di Cerca (`App::filtri`): la parola che lo dice («non:letti»), il segno, quante cose lascia.
#[derive(Clone, Debug)]
pub struct Filtro {
    pub parola: String,
    pub sym: Option<Sym>,
    pub conto: usize,
}

impl Filtro {
    pub fn new(parola: &str, sym: Sym, conto: usize) -> Filtro {
        Filtro { parola: parola.replace(' ', "\u{a0}"), sym: Some(sym), conto }
    }
    /// Come si legge: «da:Giulia» è «da: Giulia», «con:allegati» «con allegati», «tipo:video» «video».
    pub fn nome(w: &str) -> String {
        let (k, v) = w.split_once(':').unwrap_or(("", w));
        let v = v.replace('\u{a0}', " ");
        match k {
            "da" | "a" | "dove" => alloc::format!("{}: {v}", crate::lang::tr(k)),
            "tipo" | "mese" | "gruppo" => crate::lang::tr(&v).into(),
            _ => crate::lang::tr(&alloc::format!("{k} {v}")).into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MenuItem {
    pub label: String,
    pub key: &'static str,
    pub id: u16,
    pub enabled: bool,
    pub checked: bool,
    pub sym: Option<Sym>,
    /// Voce dell'elenco dei verbi (`verbs.rs`): spiegazione e sinonimi.
    pub verb: u8,
    /// Verbo del sistema e suo posto fisso nel menu di un oggetto (`verbs::dir`; `verbs::NONE` = dell'app).
    pub dir: u8,
}

impl MenuItem {
    pub fn new(label: &str, key: &'static str, id: u16) -> MenuItem {
        MenuItem { label: crate::lang::tr(label).into(), key, id, enabled: true, checked: false, sym: None, verb: crate::verbs::find(label), dir: crate::verbs::dir(label) }
    }
    /// Una voce scritta da qualcuno (una cartella, un'opzione di una pagina): com'è, senza tradurla.
    pub fn vera(label: String, id: u16) -> MenuItem {
        MenuItem { label, id, enabled: true, ..MenuItem::sep() }
    }
    pub fn sep() -> MenuItem {
        MenuItem { label: String::new(), key: "", id: 0, enabled: false, checked: false, sym: None, verb: crate::verbs::NONE, dir: crate::verbs::NONE }
    }
    /// Una riga che dice cosa fa la voce (vuota se l'elenco dei verbi non la conosce).
    pub fn hint(&self) -> &'static str {
        crate::verbs::of(self.verb).0
    }
    /// Sinonimi per Cerca, separati da spazi.
    pub fn also(&self) -> &'static str {
        crate::verbs::of(self.verb).1
    }
    pub fn sym(mut self, s: Sym) -> MenuItem {
        self.sym = Some(s);
        self
    }
    pub fn on(mut self, c: bool) -> MenuItem {
        self.checked = c;
        self
    }
    pub fn enabled(mut self, e: bool) -> MenuItem {
        self.enabled = e;
        self
    }
    pub fn is_sep(&self) -> bool {
        self.label.is_empty()
    }
}

pub type Menu = (&'static str, Vec<MenuItem>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cursor {
    Arrow,
    Text,
    /// Solo sui collegamenti: la freccia col tondo di luce e la catena.
    Hand,
    /// Mirino: istantanee, contagocce, la maniglia di Griglia.
    Cross,
    /// La freccia col più: portando con Ctrl si copia.
    Copy,
    /// La freccia con l'anello che gira (a che punto è, 0..12): il foglio non risponde da 2 s.
    Attesa(u8),
    ResizeH,
    ResizeV,
    ResizeD1,
    ResizeD2,
    /// Non si vede: il programma ne disegna uno suo, o non lo vuole.
    Niente,
}

/// Stato del documento, per il pallino fra il nome e l'app nel titolo (scelta di Ivan: quieto, si
/// accende solo se serve): salvato = punto in inchiostro 3, verde per un secondo dopo ogni salvataggio;
/// da salvare = anello ambra; superato (file cambiato altrove) = mezzo pieno, in luce; errore = pieno
/// corallo. La forma dice quel che il colore non dice a tutti. Senza documento: niente stato.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stato {
    Nessuno,
    Salvato,
    DaSalvare,
    Errore,
    Superato,
}

impl Stato {
    /// Lo stato a parole, per il lettore di schermo (vuoto = niente da dire).
    pub fn parole(self) -> &'static str {
        match self {
            Stato::Nessuno => "",
            Stato::Salvato => "salvato",
            Stato::DaSalvare => "da salvare",
            Stato::Errore => "errore, non si riesce a salvare",
            Stato::Superato => "cambiato altrove",
        }
    }
    /// Dal documento: modifiche in sospeso, o salvato se c'è un file.
    pub fn da(file: bool, modificato: bool) -> Stato {
        if modificato {
            Stato::DaSalvare
        } else if file {
            Stato::Salvato
        } else {
            Stato::Nessuno
        }
    }
}

/// Un lavoro lungo: «Installo htop», a che punto è e, se serve, dove è arrivato («4 di 31»). Il tempo che
/// resta lo calcola il sistema.
#[derive(Clone, PartialEq, Debug)]
pub struct Lavoro {
    pub nome: String,
    pub testo: String,
    pub percento: u8,
}

/// Una cosa che riguarda tutto il foglio («Il documento è nel Cestino»): segno, frase, un verbo solo e, se
/// si può lasciar perdere, la ×. Non copre niente e non ferma il lavoro.
#[derive(Clone, PartialEq, Debug)]
pub struct Fascia {
    pub sym: Sym,
    pub testo: String,
    /// Fondo ambra invece che di luce: c'è da stare attenti.
    pub avviso: bool,
    pub verbo: Option<(String, u16, crate::ui::Peso)>,
    /// La ×: il comando da dare all'app, o 0 se basta toglierla.
    pub chiudi: Option<u16>,
}

/// Più cose scelte insieme (`App::scelti`): il sistema mostra i comandi che valgono per tutte in una capsula in
/// basso al centro di `area`, dopo il conto; la × lascia la scelta.
pub struct Scelti {
    pub area: Rect,
    /// «3 scelti».
    pub conto: String,
    /// I primi due con la parola, se ci sta; gli altri solo il segno. Ognuno ha il suo segno.
    pub verbi: Vec<MenuItem>,
    pub lascia: u16,
    /// Strumenti accanto alla scelta: i comandi stanno appena sopra questo pezzo di testo (o oggetto), senza conto e
    /// senza ×. Un `MenuItem::sep` è un filo; Grassetto, Corsivo e Sottolineato si scrivono con la loro lettera.
    pub accanto: Option<Rect>,
}

impl Scelti {
    /// Pochi comandi accanto a `r`, dentro `area`.
    pub fn accanto(area: Rect, r: Rect, verbi: Vec<MenuItem>) -> Scelti {
        Scelti { area, conto: String::new(), verbi, lascia: 0, accanto: Some(r) }
    }
}

/// Che cosa si può scrivere adesso (`App::suggeriti`): il sistema lo mostra sotto `sotto` mentre si scrive. Si sceglie
/// con le frecce e Invio o col mouse; la scelta `k` arriva a `App::menu` come voce `id + k`.
pub struct Suggeriti {
    pub sotto: Rect,
    pub id: u16,
    /// Il primo è già scelto: solo quando l'elenco è stato chiesto (la «/» di Appunti), mai mentre si scrive.
    pub primo: bool,
    pub voci: Vec<Suggerito>,
}

#[derive(Clone, PartialEq)]
pub struct Suggerito {
    pub prima: Prima,
    pub testo: String,
    /// In fondo a destra: l'indirizzo, che cosa vuole la funzione.
    pub coda: String,
}

/// Che cosa sta prima del testo di un suggerimento.
#[derive(Clone, PartialEq)]
pub enum Prima {
    Niente,
    Segno(crate::icons::Sym),
    /// Il ritratto di chi si chiama così.
    Volto,
    Lettere(String),
}

/// Lo sbaglio dove sta il cursore (`App::sbaglio`): l'app lo segna con un'onda (`ui::onda`), il sistema lo dice accanto
/// a `dove`, col rimedio da premere (la voce `id`, che è anche Alt+Invio).
pub struct Sbaglio {
    pub dove: Rect,
    pub frase: String,
    /// Come si scrive; vuoto si toglie, `None` se un rimedio non c'è.
    pub giusto: Option<String>,
    pub id: u16,
}

/// Una cosa appena fatta che si può annullare (`App::fatto`): il sistema la dice per 8 secondi in un biglietto.
#[derive(Clone, PartialEq)]
pub struct Fatto {
    pub frase: String,
    /// Cambia a ogni cosa fatta, anche se la frase è la stessa.
    pub n: u8,
    /// Il comando da dare all'app per tornare indietro.
    pub annulla: u16,
}

/// La scelta di un colore (`Chiede::Colore`); i colori sono `0xRRGGBB`.
pub struct Colore {
    /// Quel che si sta colorando: il foglietto sta sotto, o sopra se non c'è posto.
    pub sotto: Rect,
    pub ora: Option<u32>,
    /// Quelli che il documento ha già, dal primo che si incontra.
    pub usati: Vec<u32>,
    /// Come si chiama «senza colore», se si può.
    pub niente: Option<&'static str>,
    /// Torna uguale in `App::colore`.
    pub id: u16,
}

/// Che cosa un'app può volere per il suo foglio (`App::chiede`).
pub enum Chiede {
    /// Il contenuto largo e alto così; vero: il foglio resta centrato dov'è.
    Misura(i32, i32, bool),
    /// Un altro foglio.
    Apri(alloc::boxed::Box<dyn App>),
    /// Davanti agli altri.
    Davanti,
    /// Come il verde del titolo (vero) o il giallo.
    Zoom(bool),
    /// Tutto lo schermo, senza niente di nostro intorno, o di nuovo una finestra.
    Intero(bool),
    /// Un menu nel punto (x, y): la scelta arriva a `App::menu`.
    Menu(Vec<MenuItem>, i32, i32),
    /// Un colore: quello scelto arriva a `App::colore`, anche più d'uno finché il foglietto è aperto.
    Colore(Colore),
    /// Il foglio diventa di quest'altra app, col suo file: stesso posto, stessa finestra.
    Diventa(alloc::boxed::Box<dyn App>, Option<Id>),
    Chiudi,
}

/// Una scheda dell'app scelta dal «+N» del titolo: `App::menu` la riceve come `SUE` più il suo numero (`App::schede`).
pub const SUE: u16 = 60_000;

/// Dove vive un'app, per il Monitor attività (docs/monitor.md).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Guscio {
    /// Ancora nel sistema, insieme alla scrivania.
    Dentro,
    /// Isolata, col suo numero di programma.
    Nativo(u8),
    /// Un programma nato per un altro sistema.
    Di(&'static str),
}

pub trait App {
    fn kind(&self) -> AppKind;
    /// Ripristina lo stato salvato (Server all'apertura; Browser: la pagina del foglio dai tavoli).
    fn restore(&mut self, _saved: &str) {}
    /// Dove andare (`Req::To`): numero o indirizzo.
    fn go(&mut self, _to: &str) {}
    /// Stato da ritrovare dopo il riavvio per un foglio senza documento (la pagina del Browser).
    fn keep(&self) -> Option<String> {
        None
    }
    /// La cartella che si guarda (File): il foglio si ritrova lì dopo il riavvio.
    fn qui(&self) -> Option<Id> {
        None
    }
    fn title(&self, fs: &Fs) -> String;
    /// Da due cose scelte in su: quante sono e che cosa se ne può fare.
    fn scelti(&self) -> Option<Scelti> {
        None
    }
    fn fatto(&self) -> Option<Fatto> {
        None
    }
    fn suggeriti(&self) -> Option<Suggeriti> {
        None
    }
    fn sbaglio(&self) -> Option<Sbaglio> {
        None
    }
    /// Il colore scelto (`Chiede::Colore`); `None` è «senza colore».
    fn colore(&mut self, _cx: &mut Ctx, _id: u16, _c: Option<u32>) {}
    /// L'inizio (`apps/inizio.rs`): i nomi dei modelli da cui partire, il primo è il foglio vuoto, e quanto è grande
    /// la loro pagina in piccolo.
    fn modelli(&self) -> (&'static [&'static str], (i32, i32)) {
        (&[], (0, 0))
    }
    /// Il foglio, ancora vuoto, prende il modello `k`; `ora` è adesso (minuti dal 1/1/2026).
    fn modello(&mut self, _k: usize, _ora: u32) {}
    /// Il foglio in piccolo, nella pagina `r`.
    fn in_piccolo(&self, _p: &mut Painter, _r: Rect, _th: &Theme) {}
    /// Le righe che col dito scorrono di lato, e quel che succede tirandone una fino in fondo.
    fn righe(&mut self) -> Option<&mut crate::anteprima::Righe> {
        None
    }
    fn di_lato(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, _destra: bool) {}
    /// La fascia sotto il titolo: la disegna il sistema, il suo verbo arriva a `menu`.
    fn fascia(&self, _fs: &Fs) -> Option<Fascia> {
        None
    }
    /// I lavori lunghi in corso: il sistema li mostra nella barra in alto, mai in una finestra che blocca.
    fn lavori(&self) -> Vec<Lavoro> {
        Vec::new()
    }
    /// La × del lavoro `n` di `lavori`.
    fn ferma(&mut self, _n: usize) {}
    /// Stato del documento per il pallino del titolo.
    fn stato(&self) -> Stato {
        Stato::Nessuno
    }
    /// Dimensione iniziale preferita e minima (q018: ricavata dal contenuto).
    fn size(&self) -> (i32, i32);
    fn min_size(&self) -> (i32, i32) {
        (320, 220)
    }
    /// L'app disegna la propria barra degli strumenti nella barra del titolo.
    fn has_toolbar(&self) -> bool {
        false
    }
    /// Segno della linguetta al posto dell'icona dell'app: iniziale, fondo e inchiostro (Browser:
    /// la tessera del sito).
    fn tile(&self) -> Option<(String, u32, u32)> {
        None
    }
    /// Segno del foglio fra le schede fissate, al posto dell'icona dell'app (File: la cartella).
    fn segno(&self, _fs: &Fs) -> Option<crate::icons::Sym> {
        None
    }
    /// Con `head_tool`: l'intestazione si ritira a una striscia sottile (pagina scorsa in giù); un
    /// clic sulla striscia arriva a `toolbar_down`.
    fn head_slim(&self) -> bool {
        false
    }
    /// Il foglio sta al buio, coi colori della sera a ogni ora (un video che si guarda).
    fn buio(&self) -> bool {
        false
    }
    /// L'app riempie il foglio anche sotto l'intestazione, che le sta sopra e si vede quanto dice (0..=255): il video di
    /// Proiettore, col titolo che compare insieme ai tasti.
    fn sotto_testa(&self) -> Option<i32> {
        None
    }
    /// Colore della cornice chiesto dall'app (Browser: `theme-color` del sito); `None`: quello del tema.
    fn head_color(&self) -> Option<u32> {
        None
    }
    /// Con il sigillo la barra sta nella zona libera dell'intestazione, accanto alle linguette,
    /// invece che in una riga sotto (Browser: una riga sola per schede e indirizzo).
    fn head_tool(&self) -> bool {
        false
    }
    /// Con `head_tool`: larghezza riservata all'inizio della riga, prima delle schede (‹ › del Browser),
    /// disegnata da `toolbar_lead`.
    fn lead_w(&self) -> i32 {
        0
    }
    fn toolbar_lead(&mut self, _cx: &mut Ctx, _p: &mut Painter, _r: Rect) {}
    /// Barra unica (Ivan 21/12/2026): la riga degli strumenti, `[x, y, w, h, rh]`: le voci in `x, y,
    /// w, h` (larghe `w` con tutte), la riga alta `rh`. Con `has_toolbar` è la barra di `toolbar`;
    /// per le app a comandi la riga in cima al contenuto. Se ci sta intera nell'intestazione col
    /// titolo intero, il sistema la porta lì. `None`: resta sempre sotto.
    fn riga(&self, _p: &mut Painter, _th: &Theme) -> Option<[i32; 5]> {
        None
    }
    /// Le voci della riga ridisegnate in `r` (app a comandi; con `has_toolbar` il sistema chiama
    /// `toolbar`).
    fn draw_riga(&mut self, _cx: &mut Ctx, _p: &mut Painter, _r: Rect) {}
    /// Le schede che l'app avrebbe in un titolo suo (i programmi Windows): i nomi, e quale è davanti. Il sistema le mostra
    /// nel titolo come le sue, a destra.
    fn schede(&self) -> Option<(Vec<String>, usize)> {
        None
    }
    /// La persona ha premuto la scheda `k`, o ci ha fatto un clic `destro`.
    fn scheda(&mut self, _cx: &mut Ctx, _k: usize, _destro: bool) {}
    /// La riga è salita nell'intestazione (`su`) o è al suo posto; salita, le voci stanno `dx` punti
    /// più a destra: i menu che ne scendono le seguono.
    fn riga_su(&mut self, _su: bool, _dx: i32) {}
    /// Disegna la barra degli strumenti fusa nella barra del titolo (q001).
    fn toolbar(&mut self, _cx: &mut Ctx, _p: &mut Painter, _r: Rect) {}
    /// Clic nella barra degli strumenti: true se consumato (altrimenti trascina la finestra).
    fn toolbar_down(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) -> bool {
        false
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool);
    fn down(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, _clicks: u8, _m: Mods) {}
    fn drag(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {}
    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {}
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Arrow
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, _d: i32) {}
    /// Rotella di lato (Maiusc e rotella, o due dita sul trackpad): positivo verso l'inizio.
    fn wheel_x(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, _d: i32) {}
    fn key(&mut self, _cx: &mut Ctx, _k: Key, _m: Mods) -> bool {
        false
    }
    /// Finestra ridotta (vero) o di nuovo visibile: prima di ogni `tick`.
    fn background(&mut self, _bg: bool) {}
    fn guscio(&self) -> Guscio {
        Guscio::Dentro
    }
    /// KB di memoria e fili di un programma di un altro sistema.
    fn peso(&self) -> Option<(u64, u64)> {
        None
    }
    /// Avanza le animazioni. True se serve ridisegnare.
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        false
    }
    /// Menu dell'app nella barra (dopo il menu con il nome dell'app).
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        Vec::new()
    }
    /// Il menu col nome dell'app, se ne ha uno suo (le app del Mac): si apre premendo il nome nell'isola, e con gli altri
    /// menu dell'app prende il posto di quelli del sistema.
    fn menu_nome(&self) -> Option<Vec<MenuItem>> {
        None
    }
    fn menu(&mut self, _cx: &mut Ctx, _id: u16) {}
    /// I menu del foglio si stanno aprendo: chi ospita un programma glieli fa rimettere a posto.
    fn menu_apre(&mut self) {}
    /// Punto dell'oggetto scelto, per il menu da tastiera (tasto Menu, Maiusc+F10).
    fn anchor(&self) -> Option<(i32, i32)> {
        None
    }
    /// Menu contestuale al clic destro in (x, y).
    fn context(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) -> Option<Vec<MenuItem>> {
        None
    }
    /// Porta l'app a una sezione (es. pannello delle Impostazioni).
    fn goto(&mut self, _what: &str) {}
    /// Chi disegna da sé le pagine da stampare (i PDF): quante sono, 0 finché non lo sa.
    fn fogli(&self) -> Option<usize> {
        None
    }
    /// Chiede la fascia `n` della pagina, alla risoluzione `dpi`; arriva da `fascia_stampa`.
    fn chiedi_fascia(&mut self, _pagina: usize, _n: u32, _dpi: u32) {}
    /// La fascia chiesta, se è arrivata: pixel 0x00RRGGBB.
    fn fascia_stampa(&mut self) -> Option<Vec<u8>> {
        None
    }
    /// File selezionato (per l'anteprima rapida con Spazio).
    fn selected(&self) -> Option<Id> {
        None
    }
    /// Quello che l'app vuole per il suo foglio, una cosa alla volta (chi ospita un programma con le finestre sue).
    fn chiede(&mut self) -> Option<Chiede> {
        None
    }
    /// Il foglio si può chiudere; falso se ci pensa l'app (il programma ospitato chiede di salvare).
    fn chiudi(&mut self) -> bool {
        true
    }
    /// I menu e gli elenchi che un programma ospitato tiene aperti: stanno sopra a tutto e possono uscire dal foglio.
    /// Li disegna `draw_sopra`; lì il puntatore è dell'app.
    fn sopra(&self) -> alloc::vec::Vec<Rect> {
        alloc::vec::Vec::new()
    }
    fn draw_sopra(&mut self, _p: &mut Painter, _n: usize, _rad: i32) {}
    /// Il foglio non cambia misura.
    fn rigida(&self) -> bool {
        false
    }
    /// Il fuoco è in un campo di testo (i tasti non vanno alle scorciatoie a lettera singola; sul
    /// telefono a tasti le cifre diventano lettere a tocchi ripetuti, `tastierino.rs`).
    fn typing(&self) -> bool {
        false
    }
    /// I file che l'app sta portando (prima quello preso) e il riquadro da cui viene: figura, posto e
    /// rilascio li fa il sistema (`desk/porta.rs`).
    fn carried(&self) -> Option<(Vec<Id>, Rect)> {
        None
    }
    /// Vero se in (x, y) c'è un file che si può prendere.
    fn si_porta(&self, _x: i32, _y: i32) -> bool {
        false
    }
    /// Disegna in `r` la cosa presa, sollevata dentro il foglio: il sistema mette la carta sotto.
    fn paint_carried(&mut self, _cx: &mut Ctx, _p: &mut Painter, _r: Rect) {}
    /// La cartella in cui cadrebbe un file lasciato in (x, y), il riquadro da accendere, e vero se è
    /// quella già aperta lì (se no, fermandosi, si apre con `give`).
    fn posa(&self, _fs: &Fs, _x: i32, _y: i32) -> Option<(Rect, Id, bool)> {
        None
    }
    /// File lasciati su questo foglio, nella cartella `dir` detta da `posa`: si spostano, o si copiano.
    fn riceve(&mut self, _cx: &mut Ctx, _ids: &[Id], _dir: Id, _copia: bool) {}
    /// Vero se i file lasciati in (x, y) se li prende l'app: li riceve con `molla`. Se no si aprono con lei.
    fn prende(&self, _x: i32, _y: i32) -> bool {
        false
    }
    fn molla(&mut self, _cx: &mut Ctx, _ids: &[Id], _x: i32, _y: i32) {}
    /// Un file o una cartella da aprire nella finestra già aperta (app a finestra unica, File). Falso se non lo prende.
    fn give(&mut self, _f: Id) -> bool {
        false
    }
    /// Vero se l'app non risponde da 2 s: sul suo foglio il puntatore prende l'anello d'attesa.
    fn attesa(&self) -> bool {
        false
    }
    /// Il tempo che avanza prima del prossimo fotogramma (al massimo `ns`), per chi fa girare programmi e ha ancora da fare.
    /// Falso se non gli serve.
    fn avanza(&mut self, _fs: &mut Fs, _ns: u64) -> bool {
        false
    }
    /// L'app aspetta il consenso ai suoi permessi: Invio è di quella domanda.
    fn chiede_permessi(&self) -> bool {
        false
    }
    /// Vero per le app che girano isolate (fuori dal kernel).
    fn is_iso(&self) -> bool {
        false
    }
    /// Tasti che l'app vuole prima delle scorciatoie del sistema, come in KDE e GNOME (tasti F,
    /// Ctrl+lettera): Super resta al sistema.
    fn claims(&self, _k: Key, _m: Mods) -> bool {
        false
    }
    /// Nel titolo non serve il nome dell'app: quello che c'è è già tutto (un programma ospitato che non ce lo mette da sé).
    fn solo_titolo(&self) -> bool {
        false
    }
    /// Il tasto `k` è tornato su, o (`None`) è cambiato solo un modificatore: per i giochi, che guardano quanto resta giù.
    fn su(&mut self, _cx: &mut Ctx, _k: Option<Key>, _m: Mods) {}
    /// Il tasto rosso del telefono a tasti (Super da solo): vero se l'app lo usa (in chiamata il
    /// Telefono termina), se no apre l'Indice.
    fn rosso(&mut self, _cx: &mut Ctx) -> bool {
        false
    }
    /// Il mouse si è mosso di tanto: vero se l'app ha fermato il puntatore e il movimento è suo (un gioco).
    fn spinge(&mut self, _x: i32, _y: i32) -> bool {
        false
    }
    /// A schermo intero l'app prende tutto il foglio, senza intestazione né riga in fondo
    /// (presentazione di Scena).
    fn bare(&self) -> bool {
        false
    }
    /// L'app ha qualcosa per l'altro schermo, quello che guardano gli altri (`desk/altro.rs`): un numero che cambia
    /// quando cambia ciò che si vede.
    fn fuori(&self) -> Option<u32> {
        None
    }
    /// Lo disegna, da bordo a bordo.
    fn disegna_fuori(&self, _p: &mut Painter, _r: Rect) {}
    /// Stato per la riga in fondo che disegna il sistema (conteggi, posizione); `None`: niente riga.
    fn status(&self) -> Option<&str> {
        None
    }
    /// Salva il lavoro, se è cambiato, e dice il documento del foglio. Lo chiama il sistema dopo
    /// una pausa, alla chiusura e con Ctrl+S, che poi lo sigilla. `None`: l'app non ha documenti.
    fn autosave(&mut self, _cx: &mut Ctx) -> Option<Id> {
        None
    }
    /// Nel foglio diviso (`desk/divisa.rs`) si scrive nell'altra metà (`si`), o di nuovo qui: il cursore non si vede.
    fn dorme(&mut self, _si: bool) {}
    /// Una notizia sul suo codice (`haiku_testo::SYS_CODICE`): il documento è stato sigillato, e ciò che è cambiato si
    /// conta da qui; il programma si è fermato, o ha sbagliato, a una riga.
    fn codice(&mut self, _k: u32) {}
    /// La persona ha fatto partire il programma del documento: vero una volta sola. Lo esegue il sistema
    /// (`desk/prova.rs`), e si ferma alle righe `soste` (da 1).
    fn esegue(&mut self) -> bool {
        false
    }
    fn soste(&self) -> Vec<u32> {
        Vec::new()
    }
    /// Il documento `f` è cambiato nell'altra metà: entra come una modifica, senza spostarsi da dove si era.
    fn riprendi(&mut self, _fs: &Fs, _f: Id) {}
    /// Una seconda app uguale, per l'altra metà, se non basta rifarla (quelle fuori dal kernel sono contate).
    fn gemella(&self, _fs: &Fs, _f: Option<Id>) -> Option<alloc::boxed::Box<dyn App>> {
        None
    }
    /// Zona libera dell'intestazione: al massimo 3 verbi dell'app, che il sistema disegna al centro
    /// dell'intestazione con parola e segno; un clic fa come la stessa voce del ☰ (`menu`).
    fn head(&self) -> Vec<MenuItem> {
        Vec::new()
    }
    /// I pezzi della riga degli strumenti (`toolbar`) che la persona può togliere dal titolo («Personalizza
    /// la barra…»): nome e segno. Il loro posto lo sa l'app.
    fn pezzi(&self) -> Vec<MenuItem> {
        Vec::new()
    }
    /// Quelli tolti: la riga si misura e si disegna senza.
    fn senza(&mut self, _tolti: &[u16]) {}
    /// Il pezzo sotto (x, y), per portarlo via.
    fn pezzo_in(&self, _x: i32, _y: i32) -> Option<u16> {
        None
    }
    /// Barra laterale e ispettore, parti di sistema (Ivan 21/12/2026): per ciascuno la voce del ☰ che
    /// lo apre e lo chiude e se ora si vede; `None` se l'app non ce l'ha. Il sistema ne mette i tasti
    /// nell'intestazione, come Mac, Windows e GNOME: la barra laterale dopo i cerchi, l'ispettore
    /// prima del nome, e prima dell'ispettore il posto sotto (il terzo: tempo, risultato). F9 e
    /// Ctrl+Alt+I li fa il sistema.
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        [None; 3]
    }
    /// Ricerca nell'intestazione (Ivan 21/12/2026): `Some((campo, stato))` se l'app cerca; lo stato è
    /// corto («2 di 7») e sta in fondo alla casella. La casella è al centro del titolo; se non c'è posto,
    /// o se salgono gli strumenti, è una lente che col clic si apre sopra di loro. Il fuoco lo dà il
    /// clic o `Req::Cerca` (il tasto e la voce dell'app); i tasti arrivano a `cerca_key`, Esc la spegne.
    fn cerca(&self) -> Option<(crate::ui::TextField, String)> {
        None
    }
    /// I filtri che la ricerca sa usare (bibbia, «Filtri a gettone»): il sistema li propone sotto la casella
    /// (`desk/comandi.rs`) e li mostra come gettoni; nel testo sono le parole in testa (`haiku_testo::filtri`).
    /// Chi li dà mette `TextField::filtri` nel suo campo.
    fn filtri(&self, _fs: &Fs) -> Vec<Filtro> {
        Vec::new()
    }
    /// Il campo vero dietro `cerca` (che ne dà una copia), se l'app ce l'ha: il sistema ci mette il
    /// cursore col clic, sceglie, copia. Per le app a cuore lo tiene `apps/caselle.rs`.
    fn cerca_mut(&mut self) -> Option<&mut crate::ui::TextField> {
        None
    }
    /// I campi di testo aperti nell'area dell'app (non quello del titolo). Il sistema fa il resto,
    /// uguale ovunque: cursore col clic, Maiusc+clic, doppio e triplo clic, trascinamento, la × di
    /// Cancella, Copia, Taglia e Incolla, il puntatore da testo. Le modifiche passano sempre da `key`.
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        Vec::new()
    }
    /// Un tasto nella casella del titolo: lettere, Canc, frecce, Invio (Maiusc+Invio all'indietro), Esc.
    fn cerca_key(&mut self, _cx: &mut Ctx, _k: Key, _m: Mods) {}
    /// La casella prende i tasti (`su`) o li lascia: per le app a cuore, che lo dicono al cuore
    /// (`SYS_CERCA`) e intanto non mostrano il cursore nel documento.
    fn cerca_su(&mut self, _su: bool) {}
    /// La casella resta aperta anche quando i tasti vanno altrove: si sta sostituendo.
    fn cerca_ferma(&self) -> bool {
        false
    }
    /// Cartellino dei tasti a sola icona che l'app disegna da sé (Ivan 21/12/2026: «sempre icone senza
    /// testo»): il tasto sotto (x, y) e la sua parola col tasto («Dividi · F3»). Il sistema lo mostra
    /// come quello dei verbi, anche sulla riga salita nel titolo.
    fn cartellino(&self, _x: i32, _y: i32) -> Option<(Rect, String)> {
        None
    }
    /// Telefono a tocco, riga del titolo: il titolo della pagina se non è la prima (più piccolo,
    /// accanto a ‹; vuoto se la pagina ha già il suo nome in grande). `None`: il titolo dell'app.
    fn pagina(&self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Di una foto vera si leggono i pixel una volta per tutte le misure piccole, e ogni misura è la sua media.
    #[test]
    fn una_foto_si_legge_una_volta() {
        let mut fs = Fs::empty();
        let id = fs.add(0, "mare.jpg", Kind::Image { scene: art::Scene::Sunset, seed: 1, w: 1280, h: 800, cap: 1 }, 1, 0);
        fs.captures.push(art::photo(art::Scene::Sunset, 1, 1280, 800, 0));
        let mut t = Thumbs::default();
        for (w, h) in [(64, 40), (128, 80), (200, 125), (64, 40)] {
            let vera = fs.captures[0].downscale(w, h);
            let b = t.get(&fs, id, w, h);
            assert_eq!((b.w, b.h), (w, h));
            let diff: u32 = b.px.iter().zip(&vera.px[..]).map(|(a, b)| (a >> 8 & 255).abs_diff(b >> 8 & 255)).sum();
            assert!(diff <= 2 * (w * h) as u32, "{w}x{h}: {diff}");
        }
        assert_eq!((t.made, t.len()), (1, 4));
        // Ferma, una grande si rilegge: si vede tutta, e deve essere esatta.
        assert!(t.get(&fs, id, 600, 375).px == fs.captures[0].downscale(600, 375).px);
        // In piccolo si tira quella che c'è, anche se il foglio passa un filo oltre il vero.
        for s in [300, 700, 1000, 1030] {
            t.scala = s;
            t.giro += 1;
            assert_eq!(t.get(&fs, id, 600 * s / 1024, 375 * s / 1024).w, 600 * s / 1024);
        }
        assert_eq!(t.made, 2);
        // Le ridotte che non servono più se ne sono andate.
        assert_eq!(t.len(), 4);
    }

    /// Le miniature viste tempo fa non restano in memoria per sempre, quelle sullo schermo sì.
    #[test]
    fn le_miniature_vecchie_se_ne_vanno() {
        let mut fs = Fs::empty();
        let ids: Vec<Id> = (0..60).map(|i| fs.add(0, &alloc::format!("{i}.jpg"), Kind::Image { scene: art::Scene::Sunset, seed: 1, w: 1000, h: 1000, cap: 1 }, 1, 0)).collect();
        fs.captures.push(Bitmap::new(1000, 1000, 0xFF10_2030));
        let mut t = Thumbs::default();
        for &id in &ids {
            t.giro += 1;
            t.get(&fs, ids[0], 600, 600);
            t.get(&fs, id, 600, 600);
        }
        assert!(t.map.values().map(|m| m.b.px.len()).sum::<usize>() <= MINIATURE + 360_000 && t.len() > 20);
        assert!(t.map.contains_key(&(ids[0], 600, 600, 0)) && !t.map.contains_key(&(ids[1], 600, 600, 0)));
        assert_eq!(t.made, 60);
        // Tutte sullo schermo insieme: restano, se no si rifarebbero a ogni disegno.
        t.giro += 2;
        ids.iter().for_each(|&id| drop(t.get(&fs, id, 600, 600).w));
        let made = t.made;
        t.giro += 1;
        ids.iter().for_each(|&id| drop(t.get(&fs, id, 600, 600).w));
        assert_eq!((t.made, t.len()), (made, 60));
    }
}
