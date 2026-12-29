//! La scrivania: barra dei menu globale (q027), dock fluttuante con ingrandimento (q032, q034),
//! finestre con semafori a sinistra (q005, q006), tiling ai bordi (q025), scrivanie virtuali e
//! Mission Control, Cmd+Tab (q026), Centro di controllo (q042),
//! centro notifiche da destra (q039), Indice (q037, `desk/indice.rs`), schermata di blocco (q101).
use crate::app::*;
use crate::apps;
use crate::celle::{Celle, CH, CW};
use crate::config::{Bar, Clock, Config, DockHide, DockPos, Forma, Ingressi, Launch, Switcher, TitleAlign, ButtonStyle, Wallpaper};
use crate::fs::{Fs, Id, Kind, MONTHS_LONG};
use crate::geom::*;
use crate::icons::{draw_app, draw_logo, draw_sym, draw_tonda, AppIcon, Icons, Sym};
use crate::input::{Event, Key, Mods, Tono};
use crate::misure::luogo;
use crate::player::{self, Tasto};
use crate::paint::{Bitmap, Mano, Painter};
use crate::raster::Seg;
use crate::text::{Fonts, Weight};
use crate::theme::Theme;
use crate::ui;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use haiku_accounts::{Accounts, Uid};
use hdraw::{Dove, Lista, Pittore};

mod aiuto;
mod apertura;
mod barra;
mod blocco;
mod giorno;
mod indice;
mod mac;
mod misura;
pub(crate) use indice::quando;
mod isole;
mod lavori;
use isole::Tinta;
pub use indice::{Scaffale, Voce};
mod menu_tasti;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AnimKind {
    Open,
    Close,
    Minimize,
    Restore,
    /// Il foglio cambia misura (ingrandito, affiancato, tornato com'era): `icon` è da dove parte.
    Posa,
}

#[derive(Clone, Copy, Debug)]
struct WinAnim {
    kind: AnimKind,
    t0: u32,
    /// Rettangolo di partenza (icona nel dock) per apertura e riduzione.
    icon: Rect,
}

pub struct Win {
    pub id: u32,
    pub app: Box<dyn App>,
    /// Il suo conto del tempo (`misure`).
    posto: crate::misure::Posto,
    pub frame: Rect,
    pub space: usize,
    pub min: bool,
    /// Scheda fissata: prima delle altre, Ctrl+W non la chiude, resta tra un avvio e l'altro.
    pub fissa: bool,
    pub full: bool,
    /// Cornice prima di tiling, zoom o schermo intero.
    pub saved: Option<Rect>,
    /// Scrivania d'origine quando la finestra è a schermo intero su una scrivania propria.
    pub home_space: Option<usize>,
    /// File o cartella con cui si è aperta (per ritrovare i tavoli dopo lo spegnimento).
    pub file: Option<Id>,
    /// Documento che il foglio salva da solo e sigilla (`App::autosave`).
    pub doc: Option<Id>,
    /// L'altra metà, se il foglio è diviso in due.
    divisa: Option<Box<divisa::Divisa>>,
    /// La console e i valori del programma, sotto al foglio.
    prova: Option<Box<prova::Prova>>,
    /// La fascia sotto il titolo, se la persona l'ha tolta con la ×, e dove sono il pulsante e la ×.
    fascia: Option<crate::app::Fascia>,
    fascia_via: bool,
    fascia_r: [Rect; 2],
    /// I comandi della scelta multipla come sono disegnati (`ui::scelti`).
    scelti_r: Vec<(Rect, u16)>,
    /// La cosa appena fatta (`App::fatto`), da quando, e dov'è il suo biglietto «Annulla».
    fatto: Option<(crate::app::Fatto, u32)>,
    fatto_r: Rect,
    /// Fascicolo del foglio (0 = da solo): si vede solo quello davanti, gli altri sono posati.
    pub stack: u32,
    /// Il suo posto fra le schede, e le righe delle schede sotto l'intestazione.
    ord: u32,
    righe: schede::Righe,
    /// Parti dell'intestazione disegnate per ultime (glifo, linguette, verbi), per il clic.
    head: Vec<(Rect, fogli::Head)>,
    /// Zona libera dell'intestazione data all'app (`App::head_tool`).
    zone: Rect,
    lead: Rect,
    /// Barra unica: la riga degli strumenti va su (o giù), da quando (ms), il suo posto
    /// nell'intestazione rispetto alla cornice, le voci (`App::riga`).
    unica: Option<(bool, u32, Rect, [i32; 5])>,
    /// Casella di Cerca del titolo: ha il fuoco; è aperta sopra la zona (era una lente).
    cerca: bool,
    sopra: bool,
    /// Ultimo stato del documento e quando è diventato salvato (il verde dura un attimo).
    stato: (crate::app::Stato, u32),
    anim: Option<WinAnim>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Overlay {
    None,
    /// L'Indice aperto a tutto schermo (`desk/indice.rs`).
    Indice,
    Control,
    Notifications,
    /// Il foglietto delle attività lunghe (`desk/lavori.rs`).
    Lavori,
    /// Il cassetto «Personalizza la barra» (`desk/barra.rs`).
    Barra,
    /// La scelta di un colore (`desk/colore.rs`).
    Colore,
    Mission,
    Switcher,
    Menu(usize),
    Context,
    Lock,
    /// L'Indice piccolo: categorie e voci in un pannello.
    Launcher,
    /// Istantanea o registrazione: selezione, finestra o barra (Cmd+Maiusc+4/5).
    Capture,
    /// Anteprima rapida (Spazio), pannello sopra le finestre.
    QuickLook,
    /// Conferma con la password di un amministratore prima di Server e Dischi (docs/users.md).
    Admin,
}

/// Modo della barra Istantanea (Cmd+Maiusc+5).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CapMode {
    Full,
    Window,
    Area,
    RecFull,
    RecArea,
}

/// Registrazione dello schermo in corso: fotogrammi ridotti a 5 al secondo.
pub struct Recording {
    pub area: Rect,
    pub frames: Vec<Bitmap>,
    pub last: u32,
    pub t0: u32,
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    None,
    /// Sigillo premuto: rilasciato subito chiude, tenuto 0,4 s apre il menu della finestra.
    Seal { id: u32, t0: u32 },
    Move { id: u32, dx: i32, dy: i32 },
    Resize { id: u32, edge: u8, start: Rect, mx: i32, my: i32 },
    App { id: u32 },
    /// Il filo fra le due metà di un foglio diviso.
    Meta { id: u32 },
    /// Scheda di un fascicolo: clic, oppure si riordina, si fissa o si stacca.
    Scheda(schede::Presa),
    /// Uno strumento portato fra il titolo e il cassetto «Personalizza la barra».
    Voce(barra::Portata),
    /// Bordo della barra laterale (`k` 0), dell'ispettore (1) o del posto sotto (2): `da` è il lato fermo.
    Bordo { id: u32, k: u8, da: i32 },
    /// Scelta col puntatore nel campo di testo premuto in (x, y); `id` 0 = un campo del sistema.
    Campo { id: u32, x: i32, y: i32 },
    /// Il dito su una riga che scorre di lato.
    Riga(scorri::Dito),
    /// Cursore delle Regolazioni (10 luce, 11 volume).
    Slider(u8),
    /// Il campo (1) o la tinta (3) nella scelta del colore.
    Colore(u8),
    /// Pezzo del player di sistema che si trascina, con la sua zona.
    Player(Tasto, Rect),
    Mission { id: u32, x: i32, y: i32 },
    Icon { id: Id },
    /// App, cartella o scaffale dell'Indice aperto: clic, oppure trascinamento.
    Indice { che: indice::Preso, x: i32, y: i32, moving: bool },
    /// La pagina di app che si volta trascinando: da che x, a che punto era e da quando.
    Pagina { x: i32, da: i32, t0: u32, moving: bool },
    /// Icona del dock: clic, oppure trascinamento per riordinare o togliere.
    Dock { k: AppKind, x: i32, y: i32, moving: bool },
    /// Gesto del telefono a tocco dalla lineetta (`su`) o dal bordo sinistro; `fermo` = ultimo movimento.
    Gesto { x: i32, y: i32, su: bool, fermo: u32 },
}

/// Altezza della striscia in fondo con la lineetta (docs/telefono.md §2).
const LINEETTA: i32 = 20;

impl Win {
    /// Il campo di testo sotto (x, y): quello di Cerca nel titolo o uno dell'app.
    fn campo_in(&mut self, x: i32, y: i32) -> Option<&mut ui::TextField> {
        if self.app.cerca_mut().is_some_and(|c| c.sotto(x, y)) {
            return self.app.cerca_mut();
        }
        if self.prova.as_ref().is_some_and(|p| p.campo.sotto(x, y)) {
            return self.prova.as_mut().map(|p| &mut p.campo);
        }
        self.app.campi().into_iter().find(|c| c.sotto(x, y))
    }
}

/// Un passo del diario della scrivania, con quel che serve per tornare indietro.
#[derive(Clone, Debug)]
enum Passo {
    Cestino(Vec<Id>),
    Nuovo(Id),
    Nuovi(Vec<Id>),
    /// (file, cartella da rimettere).
    Spostati(Vec<(Id, Id)>),
    Scelte(Config, bool),
}

#[derive(Clone, Debug)]
pub struct Notif {
    pub app: AppKind,
    pub title: String,
    pub body: String,
    pub at: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DockItem {
    Launchpad,
    App(AppKind),
    Minimized(u32),
    Trash,
    /// Cercapersone del pannello: una miniatura per scrivania (KDE).
    Pager(usize),
    /// Mostra la scrivania (riduce o ripristina tutte le finestre).
    ShowDesk,
    /// Linguetta dell'Orizzonte: un foglio (finestra) del tavolo.
    Sheet(u32),
    /// Isola al centro senza nomi: una tessera per app, coi pallini dei suoi fogli.
    Gruppo(AppKind),
    /// La cartella Scaricati nell'isola di destra.
    Scaricati,
}

/// Orario corrente (ora locale).
#[derive(Clone, Copy, Debug)]
pub struct Time {
    pub year: u32,
    pub month: u32, // 1..12
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
}

pub const WEEKDAYS: [&str; 7] = ["dom", "lun", "mar", "mer", "gio", "ven", "sab"];
pub const WEEKDAYS_LONG: [&str; 7] = ["Domenica", "Lunedì", "Martedì", "Mercoledì", "Giovedì", "Venerdì", "Sabato"];

pub fn weekday(y: u32, m: u32, d: u32) -> usize {
    const T: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d) % 7) as usize
}

/// App a finestra unica: riaprirle riporta davanti quella che c'è. Anche le app isolate: un
/// programma fuori dal kernel ha una sola finestra.
/// Altezza della striscia dell'intestazione ritirata.
const SLIM: i32 = 26;
/// Comandi della finestra nell'isola dell'app (chiudi, riduci, esci da tutto schermo): voci della barra.
const CTL: usize = 990;
/// La freccia dell'isola dell'app: › la allunga con le sezioni, in fondo ‹ la richiude.
const FRECCIA: usize = 989;
/// Lato della presa per ridimensionare, nell'angolo in basso a destra del foglio.
const GRIP: i32 = 16;
/// Voci del sistema nel menu di un file (scrivania e File, il file è `del_menu`): «Apri con ›»
/// apre accanto la lista delle app; le altre copiano il percorso, sigillano una versione, aprono
/// il foglio Proprietà.
/// Corpo del puntatore: l'inchiostro del giorno, uguale a ogni ora (token `puntatore`).
const PUNTATORE: u32 = 0xFF0D_1B2E;
pub const APRI_CON: u16 = 928;
/// Voci di «Personalizza la barra» nel menu del titolo: verbi (8) e righe sotto (3).
/// I pezzi del player nelle Regolazioni, da 12 in su.
const TASTI_PLAYER: [Tasto; 7] = [Tasto::Brano, Tasto::Prec, Tasto::Suona, Tasto::Succ, Tasto::Tempo, Tasto::Casuale, Tasto::Ripeti];
/// La luce più bassa dello schermo: sotto non si leggerebbe più niente.
const LUCE_MIN: i32 = 150;
/// Volume, volume di prima del muto, luminosità e Silenzio di una sessione nuova.
const LIVELLI: (i32, i32, i32, i32) = (650, 0, 1000, 0);

/// La copertina di chi suona (o la tessera di Musica), per il player di sistema.
pub(crate) fn copertina(p: &mut Painter, ic: &mut Icons, fs: &Fs, thumbs: &mut Thumbs, t: Option<Id>, r: Rect) {
    match t.filter(|&t| fs.exists(t)) {
        Some(t) => {
            let d = p.dev(r);
            p.image(thumbs.get(fs, t, d.w, d.h), r, 8);
        }
        None => draw_app(p, ic, AppIcon::Music, r),
    }
}

/// Le app fisse dell'Orizzonte, finché la persona non le cambia.
const FISSE: [AppKind; 4] = [AppKind::Files, AppKind::Browser, AppKind::Documents, AppKind::Music];
/// Fissa o libera la scheda del foglio (menu del titolo, solo nei fascicoli).
pub const FISSA: u16 = 3020;
/// «Riga delle schede» sempre, nel menu del titolo: sta in `nascosti` come i verbi tolti.
pub const RIGA_SCHEDE: u16 = 3021;
/// «Sempre chiara» e «Sempre scura» nel menu del titolo.
pub const LUCE: u16 = 3022;
/// Le app che nascono al buio, dove si guardano immagini (Ivan 22/12/2026; Moviola e Lumen quando ci saranno).
const AL_BUIO: [(AppKind, bool); 1] = [(AppKind::Camera, true)];
const FISSA_BIT: i32 = 1 << 29;
pub const COPIA_PERCORSO: u16 = 914;
/// 45 è già «Versioni…» (`fogli::VERSIONI`).
pub const SOSPENDI: u16 = 937;
/// 940-947 sono le voci del vassoio.
pub const MONITOR: u16 = 916;
pub const PROPRIETA: u16 = 917;
pub const SFONDO: u16 = 907;
pub const COMPRIMI: u16 = 909;
pub const ESTRAI: u16 = 915;

/// Il puntatore, che era in `a`, in `(x, y)` sta andando verso la lista `r`: è nel triangolo fra dov'era e il suo bordo, come sul Mac.
fn verso(a: (i32, i32), (x, y): (i32, i32), r: Rect) -> bool {
    let ex = if r.x >= a.0 { r.x } else { r.r() };
    let lato = |(px, py): (i32, i32), (qx, qy): (i32, i32)| ((qx - px) as i64 * (y - py) as i64 - (qy - py) as i64 * (x - px) as i64).signum();
    let s = [lato(a, (ex, r.y)), lato((ex, r.y), (ex, r.b())), lato((ex, r.b()), a)];
    (s.iter().all(|&v| v >= 0) || s.iter().all(|&v| v <= 0)) && (x, y) != a
}

/// Lato della tessera dell'app in una riga alta `h` della lista accanto (0 a celle: niente tessera).
fn tessera_accanto(h: i32) -> i32 {
    if h >= 20 { (h - 8).min(28) } else { 0 }
}

/// Il cerchio rosso che chiude, lo stesso del titolo, per le finestre che un'app apre al suo interno.
/// Sta sempre in alto a sinistra.
pub(crate) fn cerchio_chiudi(p: &mut Painter, cx: i32, cy: i32, sopra: bool) {
    p.circle(cx, cy, 10, rgb(CTL_COL[0][sopra as usize]));
    ctl_sign(p, 0, cx, cy, 20, 0, false, rgb(CTL_COL[0][3]));
}

/// La lista accanto a «Apri con ›»: le app per il file (la prima è quella che lo apre ora),
/// «Usa sempre» acceso e l'ultimo punto del puntatore (per il triangolo che la tiene aperta).
struct Accanto {
    apps: Vec<AppKind>,
    sempre: bool,
    dal: (i32, i32),
}
/// I tre cerchi della finestra: colore, al passaggio, premuto, segno. Sempre gli stessi, di giorno
/// e di sera (Ivan 21/12/2026); niente verde (semaforo del Mac, daltonici).
const CTL_COL: [[u32; 4]; 3] = [[0xE8482B, 0xCF3A20, 0xB32F18, 0xFFFFFF], [0xFFC61A, 0xF7B400, 0xDE9A00, 0x0D1B2E], [0x2E6CF6, 0x1F58DE, 0x1947BB, 0xFFFFFF]];

/// Le tre isole della barra (app, ora, stato) dalle loro parti: tutte sulla stessa riga, come le parti.
fn isole_da(items: &[(Rect, usize)], fr: Option<Rect>, st: &[Rect]) -> [Rect; 3] {
    let all = items.iter().filter(|i| i.1 != FRECCIA).fold(items[0].0, |u, (r, _)| u.union(r));
    let all = fr.map_or(all, |f| Rect::new(all.x, all.y, f.r() - all.x, all.h));
    [all.inset_xy(-2, 0), st[0].inset_xy(-6, 0), st[1..6].iter().fold(st[1], |u, r| u.union(r)).inset_xy(-2, 0)]
}

/// Sotto la tessera di un'app: una linea se ha un foglio, due o tre pallini se ne ha di più (Ivan
/// 21/12/2026); quella davanti più lunga. Alti 3, a 2 dalla tessera e a 3 dal bordo dell'isola.
fn pallini(p: &mut Painter, r: Rect, n: usize, c: Color, davanti: bool) {
    let (cx, y) = (r.cx() * 16 + if r.w % 2 == 1 { 8 } else { 0 }, r.b() * 16 - 8);
    if n == 1 {
        let l = if davanti { 88 } else { 56 };
        return p.seg(cx - l, y, cx + l, y, 48, c);
    }
    let k = n.min(3) as i32;
    for j in 0..k {
        let x = cx + (j * 2 - (k - 1)) * 48;
        p.seg(x, y, x, y, 48, c);
    }
}

/// Colore del cerchio `k` e del suo segno: pieno se `vivo` (foglio davanti o puntatore sopra), più
/// profondo col passaggio `t` 0..=255, scuro se premuto (`giu`); grigio sui fogli dietro.
fn ctl_col(th: &Theme, k: usize, vivo: bool, t: i32, giu: bool) -> (Color, Color) {
    let [a, h, g, s] = CTL_COL[k];
    match (vivo, giu) {
        (false, _) => (mix(th.toolbar, th.text, if th.dark { 62 } else { 46 }), if th.dark { mix(th.toolbar, th.text, 150) } else { th.toolbar }),
        (_, true) => (rgb(g), rgb(s)),
        _ => (mix(rgb(a), rgb(h), t as u32), rgb(s)),
    }
}

/// Segno del cerchio `k` (largo `d`, al centro `cx`, `cy`): × che si apre, riga che scende verso la
/// riga delle app, due angoli che si allargano (`dentro`: si stringono, per uscire da tutto
/// schermo). Misure in 1/100 del cerchio diviso in 16, dal centro; `t` 0..=255 è il passaggio.
fn ctl_sign(p: &mut Painter, k: usize, cx: i32, cy: i32, d: i32, t: i32, dentro: bool, c: Color) {
    let m = |v: i32| v * d / 100;
    let mut l = |x0: i32, y0: i32, x1: i32, y1: i32| p.seg(cx * 16 + m(x0), cy * 16 + m(y0), cx * 16 + m(x1), cy * 16 + m(y1), d * 13 / 10, c);
    match k {
        0 => {
            let a = 260 + 42 * t / 255;
            l(-a, -a, a, a);
            l(a, -a, -a, a);
        }
        1 => {
            let (y, w) = (330 * t / 255, 280 + 30 * t / 255);
            l(-w, y, w, y);
        }
        _ => {
            let (v, g) = if dentro { (-170 + 50 * t / 255, -230) } else { (-320 - 110 * t / 255, 270) };
            for s in [1, -1] {
                let (a, b) = (s * v, s * (v + g));
                l(a, b, a, a);
                l(a, a, b, a);
            }
        }
    }
}

/// Il rettangolo accanto a `rs[from]` nella direzione della freccia: ←→ sulla stessa riga, ↑↓ più in
/// basso o più in alto; a pari, il più vicino (Pannello rapido, scrivania, Tavoli, Avvisi).
pub(crate) fn vicino(rs: &[Rect], from: usize, k: Key) -> Option<usize> {
    let (dx, dy) = match k {
        Key::Left => (-1, 0),
        Key::Right => (1, 0),
        Key::Up => (0, -1),
        Key::Down => (0, 1),
        _ => return None,
    };
    let r = rs.get(from)?;
    let near = rs.iter().enumerate().filter(|(_, q)| {
        let (ex, ey) = (q.cx() - r.cx(), q.cy() - r.cy());
        if dy == 0 { ey.abs() < 12 && ex * dx > 0 } else { ey * dy > 12 }
    });
    near.min_by_key(|(_, q)| (q.cy() - r.cy()).abs() * 4 + (q.cx() - r.cx()).abs()).map(|e| e.0)
}

fn single(k: AppKind) -> bool {
    matches!(k, AppKind::Pkg(_) | AppKind::Settings | AppKind::Calculator | AppKind::About | AppKind::Photos | AppKind::Music | AppKind::Disks | AppKind::Messages | AppKind::Monitor)
        // Anteprima: isolata solo per le immagini (i documenti restano all'Anteprima interna).
        || apps::iso::ready() && apps::iso::PROGS.iter().any(|p| p.kind == k && k != AppKind::Preview)
}

pub fn days_in(y: u32, m: u32) -> u32 {
    match m {
        2 => {
            if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Le app che avvisano subito col biglietto; nelle Impostazioni si spengono una per una.
pub const SUBITO: [AppKind; 8] = [AppKind::Messages, AppKind::Mail, AppKind::Phone, AppKind::Calendar, AppKind::Files, AppKind::Settings, AppKind::Installer, AppKind::Disks];

pub struct Desk {
    /// Messaggi a finestra chiusa: continua a ricevere e ad avvisare.
    messaggi_bg: Option<Box<apps::messages::Messages>>,
    pub cfg: Config,
    pub th: Theme,
    /// Schermo logico e scala (1/256).
    pub w: i32,
    pub h: i32,
    pub scale: i32,
    pub dw: i32,
    pub dh: i32,
    pub fonts: Fonts,
    pub icons: Icons,
    pub fs: Fs,
    pub office_store: Option<crate::app::OfficeStore>,
    /// Dove restano le versioni dei documenti dopo lo spegnimento (`sigilli.rs`).
    pub seals_store: Option<crate::sigilli::Scrive>,
    /// Le versioni di un documento (nome sotto Documenti) nelle copie automatiche del disco: minuti e contenuto.
    pub copie_disco: Option<fn(&str) -> Vec<(u32, Vec<u8>)>>,
    pub thumbs: Thumbs,
    pub media: Media,
    suono: crate::suono::Suono,
    pub wins: Vec<Win>,
    next_id: u32,
    pub space: usize,
    pub spaces: usize,
    /// Nomi dei tavoli ("" = «Tavolo N»).
    pub space_names: Vec<String>,
    /// Tavolo che si sta rinominando nella panoramica.
    space_edit: Option<(usize, ui::TextField)>,
    /// Ultimo testo dei tavoli consegnato da salvare.
    tables_saved: String,
    /// Scelte di partenza: nei tavoli della persona vanno solo quelle diverse.
    cfg_def: Config,
    space_anim: Option<(usize, u32)>,
    pub overlay: Overlay,
    overlay_t0: u32,
    pub now: u32,
    /// Comando della finestra sotto il puntatore e quello appena lasciato: (foglio, 1..=3, inizio),
    /// per il movimento dei tre cerchi (150 ms).
    ctl: [(u32, usize, u32); 2],
    pub time: Time,
    pub mx: i32,
    pub my: i32,
    left: bool,
    pub mods: Mods,
    /// Modificatore premuto da solo: 1 Super (Indice), 2 Alt (☰ del foglio davanti).
    lone: u8,
    /// Un tasto è già tornato su: la tastiera lo dice.
    tiene: bool,
    /// Menu del telefono a tasti: dentro la cartella «Altre app».
    tm_dentro: bool,
    corner_armed: bool,
    /// Ctrl+↓: Mission Control solo con le finestre di un'app (Mac).
    expose: Option<AppKind>,
    last_click: (u32, i32, i32, u8),
    drag: Drag,
    pub pinned: Vec<AppKind>,
    bounce: Vec<(AppKind, u32)>,
    mru: Vec<u32>,
    switch_sel: usize,
    launcher_cat: usize,
    /// Avviato dalla chiavetta live: nell'Indice compare «Installa HaikuOS».
    pub live: bool,
    /// Le app dell'Indice, scaffale per scaffale, nell'ordine della persona.
    pub scaffali: Vec<Scaffale>,
    ia: indice::Aperto,
    sugg: suggeriti::Mostra,
    colore: Option<colore::Scelta>,
    /// Dove finisce la parola «Indice» nella barra (dopo c'è il segno che lo rimpicciolisce).
    nomi_indice: i32,
    pub cap_mode: CapMode,
    pub cap_bar: bool,
    pub cap_sel: Option<Rect>,
    cap_drag: Option<(i32, i32)>,
    pending_cap: Option<(Rect, bool)>,
    pub rec: Option<Recording>,
    cap_thumb: Option<(Id, u32)>,
    /// Quando un foglio è passato a schermo intero: per 2,5 s la scritta per uscire.
    full_hint: Option<u32>,
    cap_flash: Option<u32>,
    /// File mostrato dall'anteprima rapida.
    ql: rapida::Rapida,
    pub notifs: Vec<Notif>,
    toasts: Vec<(Notif, u32)>,
    /// Ultimo foglio chiuso, da riaprire per 8 s («Foglio chiuso · Annulla»).
    closed: Option<(Win, u32)>,
    /// La riga lasciata che torna a posto o se ne va, e le righe degli avvisi.
    riga_va: Option<scorri::Lasciata>,
    avvisi_righe: crate::anteprima::Righe,
    /// Il biglietto «Annulla» com'è stato disegnato (vuoto: non c'è).
    annulla_r: Rect,
    pub menu_items: Vec<MenuItem>,
    menu_at: (i32, i32),
    /// Lista più alta dello schermo (PSP, terminale): quanto è scorsa, in punti.
    menu_top: i32,
    /// I menu dentro il menu, aperti uno di fianco all'altro: il nome e quanto è scorso; e l'ultimo punto del puntatore.
    rami: Vec<(String, i32)>,
    dal: (i32, i32),
    menu_owner: Option<u32>,
    /// Schermata di sistema (Ctrl+Alt+Canc): il menu sopra un velo di carta.
    menu_veil: bool,
    /// Isola dell'app allungata con le sezioni dei menu (Ivan 20/12/2026, «A · si allunga»).
    isola: bool,
    /// Isola dell'app com'era all'ultimo disegno e da quando: le sezioni escono in 200 ms.
    isola_vista: bool,
    isola_t0: u32,
    /// Il velo dietro il foglio davanti e le tinte delle isole trasparenti (`isole.rs`).
    velo: isole::Velo,
    nude: isole::Nude,
    /// Isola dello stato allungata coi segni accesi dietro la freccia (Ivan 21/12/2026).
    stato_lungo: bool,
    /// Le attività lunghe viste, quando si è guardato e il bordo destro della loro isola.
    /// La fascia di stampa aperta e le stampe in coda (`desk/stampa.rs`).
    proposta: Option<stampa::Proposta>,
    /// Il gesto in corso sullo schermo a tocco (`desk/dita.rs`).
    dita: dita::Dita,
    stampe: Vec<crate::stampa::Lavoro>,
    lavori: Vec<lavori::Visto>,
    lavori_t: u32,
    lavori_x: i32,
    /// Regolazioni: il cerchio scelto coi tasti (0 = nessuno) e la luce prima del minimo.
    cfoc: u8,
    luce_prima: i32,
    /// Scelta con le frecce nei Tavoli e in Avvisi, da 1 (0 = nessuna finché non si usa una freccia).
    ksel: usize,
    /// Orizzonte da tastiera (Super+T): la tessera scelta, da 1; 0 = il fuoco non è lì.
    dock_foc: usize,
    /// Barra nascosta richiamata col puntatore sul bordo in alto; resta finché il puntatore ci sta sopra.
    bar_out: bool,
    /// A tutto schermo le isole in basso salgono col puntatore sul bordo e restano finché ci sta sopra.
    basso_out: bool,
    /// Anteprime dei fogli sopra l'isola al centro: la voce, da quando, già in vista.
    anteprima: Option<(DockItem, u32, bool)>,
    /// Larghezza dei nomi dei fogli nell'isola al centro, misurata all'ultimo disegno (i clic usano
    /// le stesse misure di quel che si vede).
    nomi_w: Vec<(u32, i32)>,
    /// Menu di un oggetto (tasto destro): i verbi comuni stanno in una fila di segni in cima.
    menu_row: bool,
    /// Riga in fondo, frequenti del ☰ e «Che cos'è?» (`aiuto.rs`).
    aiuto: aiuto::Aiuto,
    fogli: fogli::Fogli,
    /// App di metà appena chiuse, che finiscono di salvarsi.
    congedate: Vec<(Box<dyn App>, u32)>,
    right: bool,
    /// Dove il tasto destro ha premuto su un file: il menu aspetta che lo si lasci, perché si può portare.
    destro: Option<(i32, i32)>,
    /// Dove e quando è stato premuto, finché resta giù: portandolo su una voce del menu e lasciandolo la si sceglie.
    tenuto: Option<(i32, i32, u32)>,
    /// Si porta col destro: lasciando si sceglie se spostare o copiare.
    scegli: bool,
    ctx_target: Option<AppKind>,
    /// `Fs::gen` dell'ultimo sguardo ad Applicazioni (`segui_app`).
    app_gen: u32,
    pub query: ui::TextField,
    search_sel: usize,
    /// Utenti del sistema (`/Library/Accounts`): schermata di blocco, Impostazioni, Server.
    pub acc: Accounts,
    /// Utenti cambiati: il kernel li salva (`take_accounts_change`).
    acc_dirty: bool,
    /// Utenti letti da `/Library/Accounts`: i file di prima non si migrano più.
    acc_loaded: bool,
    /// Utente della sessione aperta.
    pub uid: Uid,
    /// Sale per la prossima password: lo fornisce il kernel (RDRAND) con `set_entropy`.
    salt: [u8; 16],
    /// Condivisioni e servizi del Server salvati e da salvare (gli utenti stanno in `acc`).
    server_saved: String,
    server_dirty: bool,
    /// Utente scelto nella schermata di blocco.
    login_sel: usize,
    /// Casa cifrata dell'utente (dal kernel). `None`: nessun disco, si entra senza.
    pub home: Option<HomeFn>,
    /// Spegnimento (`false`) e riavvio (`true`) dal kernel, coi tavoli da scrivere prima.
    /// `None`: voci del menu spente.
    pub power: Option<fn(bool, &str)>,
    /// Il computer sa dormire e risvegliarsi (lo dice il kernel): senza, «Sospendi» è spento.
    pub can_sleep: bool,
    /// Il computer è un Mac: tastiera come in macOS (`desk/mac.rs`).
    pub mac: bool,
    /// C'è un trackpad che conta le dita (lo dice il kernel).
    pub trackpad: bool,
    sleep: bool,
    /// Carica della batteria in % dal kernel (ACPI). `None`: nessuna batteria, niente numero.
    pub battery: Option<u8>,
    /// Password appena accettata ma la casa è chiusa con un'altra: si chiede quella di prima o
    /// la chiave di recupero.
    reset_pw: Option<String>,
    /// Chiave di recupero nuova, mostrata una volta sola sulla schermata di blocco.
    recovery: String,
    /// Conferma dell'amministratore della sessione valida fino a questo istante (ms).
    admin_until: Option<u32>,
    /// App in attesa della conferma e amministratore scelto per darla.
    admin_for: Option<AppKind>,
    /// Chi ha chiesto la password della persona (`Req::Unlock`): usa lo stesso foglio dell'amministratore.
    unlock_for: Option<AppKind>,
    /// Il segreto negli appunti e quando ci è entrato (ms).
    segreto: Option<(String, u32)>,
    admin_sel: usize,
    /// Conferma appena data: vale per l'app in attesa.
    admin_pass: bool,
    lock_msg: &'static str,
    // Centro di controllo
    pub focus_mode: bool,
    pub brightness: i32,
    snap_preview: Option<Rect>,
    /// Quello che si sta portando, e quello che torna al suo posto (da dove e da quando).
    porta: Option<porta::Porta>,
    torna: Option<(porta::Porta, (i32, i32), u32)>,
    /// Portata col destro e lasciata: il menu chiede se spostarla o copiarla, e dove.
    lasciata: Option<(porta::Porta, Option<(Rect, porta::Posa)>)>,
    /// «3 file spostati · Annulla», per 8 s: vale per l'ultimo passo del diario.
    avviso: Option<(String, u32)>,
    /// Il biglietto «Svuotare il Cestino?» è aperto da questo istante.
    /// Con l'istante, i file da eliminare per sempre; nessuno = tutto il Cestino.
    svuota: Option<(u32, Vec<Id>)>,
    desk_sel: Option<Id>,
    wall: Option<(i32, i32, i32, Bitmap)>,
    /// Lo sfondo sfocato dell'Indice aperto: larghezza, altezza, chiave dello sfondo, carta.
    vetro: Option<((i32, i32, i32, Color), Bitmap)>,
    moto: apertura::Moto,
    wall_gen: Option<WallGen>,
    walls_made: u32,
    /// La scena con la lente accesa, che ne mostra un pezzo ingrandito. Senza lente è vuota: si dipinge dove si mostra.
    scene: Vec<u32>,
    scene_ok: bool,
    pittore: Option<Pittore>,
    /// All'ultimo scatto di tempo qualcosa si muoveva.
    vivo: bool,
    /// Quando è cambiato qualcosa: fermo da un po', si guarda ancora una volta.
    cambiato: Option<u32>,
    /// Che cosa c'è sullo schermo (`ridisegna`).
    lista: Lista,
    /// Dov'è disegnato il puntatore, e i pixel che ha sotto.
    cursor_drawn: Rect,
    sotto: Vec<u32>,
    /// Il puntatore già disegnato: forma, misura, luce.
    freccia: Option<((Cursor, i32, Color), Bitmap)>,
    /// Freccia nascosta dall'ultimo tasto finché il mouse non si muove (solo davanti a un'app spoglia).
    ptr_hide: bool,
    /// Qualcuno ascolta il microfono (`suono::registra`).
    ascolta: bool,
    /// Da quale finestra comincia il prossimo `avanza`.
    giro: usize,
    ptr_mosso: u32,
    /// L'ultimo tasto, clic o movimento (per il blocco automatico) e il resto del puntatore rallentato.
    toccato: u32,
    rientro: bool,
    resto: (i32, i32),
    /// Controlli disegnati nei fogli, in pixel: il passaggio del puntatore li ridisegna (`Painter::tocco`).
    caldi: Vec<(u32, Rect, bool)>,
    /// Il nome dei tasti a solo segno dentro i fogli (`Painter::nome`), per il cartellino.
    nomi: Vec<(u32, Rect, String)>,
    /// Il comando sotto il puntatore, per il cartellino grande.
    spiega: Option<spiega::Spiega>,
    /// I comandi proposti sotto la casella di Cerca del titolo.
    comandi: comandi::Comandi,
    /// Le tessere in basso che fanno posto a quella che si trascina.
    posto: posto::Posto,
    /// I bordi dei posti che si trascinano (`ui::bordo`), e le misure scelte app per app.
    bordi: Vec<(u32, u8, Rect, i32)>,
    posti: Vec<(AppKind, [i32; 3])>,
    pub cursor: Cursor,
    reqs: Vec<Req>,
    /// Appunti di testo del sistema (`Ctx::clip`).
    pub clip: String,
    /// Vassoio (Super+V): le ultime 8 cose copiate, la più recente prima.
    tray: Vec<String>,
    /// Carta quieta: avvisi «del resto» trattenuti fino al prossimo appuntamento (9, 16, 19), l'ora
    /// dell'ultimo appuntamento consegnato, e le raffiche per app (app, inizio, quanti).
    held: u32,
    /// Lettore di schermo: l'ultima frase detta (anche come sottotitolo in fondo).
    pub detto: String,
    /// Sveglia o timer che suona, e se il suo bordo ora si vede.
    pub(crate) squillo: Option<crate::squillo::Squillo>,
    lampo: bool,
    /// Voce del lettore (`haiku_voce`, 16 kHz mono) e quanti campioni a 48 kHz sono già usciti.
    parla: Vec<i16>,
    parla_pos: usize,
    /// Diario della scrivania (Ctrl+Z senza fogli davanti): passi annullabili, l'ultimo in fondo.
    diario: Vec<(Passo, &'static str)>,
    appt: u32,
    burst: Vec<(AppKind, u32, u8)>,
    /// Lente (Super+più/meno): ingrandimento dello schermo in quarti (4 = spenta), segue il puntatore.
    pub lente: i32,
    /// Promemoria delle app (`Ctx::memo`), per persona: righe `memo` dei tavoli.
    pub memo: String,
    /// Cookie e dati dei siti della persona: li dà il sistema quando la sua casa si apre; se no finiscono con la sessione.
    pub siti: web::storage::Storage,
    /// Suonava quando lo schermo si è bloccato: il player resta anche in pausa.
    suonava: bool,
    /// Foglio del giorno: mesi avanti o indietro da questo, giorno scelto (dal 2000).
    foglio_mese: i32,
    foglio_giorno: Option<i32>,
    /// Avvisi a tempo delle app (`Req::Alarms`): app, secondi di qui dal 2000, testo; righe
    /// `avviso` dei tavoli.
    pub alarms: Vec<(AppKind, u32, String)>,
    /// App predefinite della persona (estensione, app), righe `apri` dei tavoli.
    pub predefinite: Vec<(String, AppKind)>,
    /// Verbi (app, id) tolti dalla barra del titolo dalla persona, righe `barra` dei tavoli.
    pub nascosti: Vec<(AppKind, u16)>,
    /// Le ricerche salvate dalla persona (app, testo coi filtri), righe `ricerca` dei tavoli.
    pub ricerche: Vec<(AppKind, String)>,
    /// Le app che non seguono l'ora: sempre scure (vero) o sempre chiare; righe `luce` dei tavoli.
    pub luci: Vec<(AppKind, bool)>,
    /// I verbi del titolo scelti dalla persona, app per app, nel suo ordine (0 = filo).
    pub titoli: Vec<(AppKind, Vec<u16>)>,
    cassetto: barra::Cassetto,
    /// Righe sotto il foglio scelte per app (0, 1, 2), righe `sotto` dei tavoli; senza scelta `Config::sotto`.
    pub sotto_app: Vec<(AppKind, u8)>,
    /// La foto dello sfondo con `Wallpaper::Photo` («Imposta come sfondo»), riga `sfondo` dei tavoli.
    pub sfondo: Option<Id>,
    /// Il file (o la cartella) del menu aperto: icona della scrivania o `Req::MenuDi` di File.
    del_menu: Option<Id>,
    /// File tagliati o copiati, comuni alla scrivania e a File (`Ctx::file_clip`).
    file_clip: (Vec<Id>, bool),
    /// Il foglio «Proprietà» aperto e le sue zone cliccabili (si riempiono al disegno).
    /// La lista accanto a «Apri con ›», se è aperta.
    accanto: Option<Accanto>,
    /// Cartellini disegnati l'ultima volta (nome, tempo che manca): cambiano, si ridisegnano.
    cart: Vec<(String, String)>,
    /// Ultimo frame durato (ms), per diagnostica.
    pub frame_ms: u32,
    /// App a schermo intero gestita fuori dalla scrivania (Haiku Studio, l'installer), da prendere con `take_external`.
    external: Option<AppKind>,
    /// Forma in uso (docs/forme.md), dagli ingressi o dalle Impostazioni; mai `Auto`.
    pub forma: Forma,
    pub ingressi: Ingressi,
    /// L'altro schermo, se c'è: la misura e che cosa ci si vede già (`desk/altro.rs`).
    altro: Option<((i32, i32), Option<(u32, u32)>)>,
}

macro_rules! ctx {
    ($s:ident) => {
        Ctx {
            fs: &mut $s.fs,
            office_store: $s.office_store,
            media: &mut $s.media,
            th: &$s.th,
            forma: $s.forma,
            cfg: &mut $s.cfg,
            def: &$s.cfg_def,
            icons: &mut $s.icons,
            thumbs: &mut $s.thumbs,
            reqs: &mut $s.reqs,
            predefinite: &$s.predefinite,
            luci: &$s.luci,
            silence: $s.focus_mode,
            brightness: &mut $s.brightness,
            notifs: $s.notifs.len(),
            clip: &mut $s.clip,
            menu: $s.overlay == Overlay::Context,
            ctrl: $s.mods.ctrl,
            trackpad: $s.trackpad,
            file_clip: &mut $s.file_clip,
            memo: &mut $s.memo,
            siti: &$s.siti,
            mouse: ($s.mx, $s.my),
            now_ms: $s.now,
            now_min: crate::fs::mins_of($s.time.day, $s.time.month - 1, $s.time.year, $s.time.hour, $s.time.min),
            tiene: $s.tiene,
            screen: ($s.w, $s.h),
            altro: $s.altro.is_some(),
            scale: $s.scale,
            has_password: $s.acc.user($s.uid).is_some_and(|u| u.has_password()),
            user: $s.acc.user($s.uid).map_or(("utente", false), |u| (u.name.as_str(), u.admin)),
            salt: $s.salt,
            time: $s.time,
        }
    };
}

// Dopo `ctx!`, che usa.
mod altro;
mod fogli;
mod divisa;
mod porta;
mod prova;
mod rapida;
mod spiega;
mod stampa;
mod dita;
mod comandi;
mod posto;
mod schede;
mod scorri;
mod suggeriti;
mod colore;
pub use porta::spostati;
pub(crate) use divisa::impronta;

/// Curva di movimento: uscita morbida, con leggero rimbalzo se la molla è attiva (q090). 0..=1024.
pub(crate) fn ease(t: i32, spring: bool) -> i32 {
    let t = t.clamp(0, 1024);
    let u = 1024 - t;
    let out = 1024 - u * u / 1024 * u / 1024;
    if spring {
        out + sin1024(t / 2) * (1024 - t) / 1024 * 70 / 1024
    } else {
        out
    }
}

/// Il segno della radio nella barra.
fn segno_radio() -> Sym {
    match (crate::wifi::aereo(), crate::wifi::acceso()) {
        (true, _) => Sym::Airplane,
        (_, true) => Sym::Wifi,
        _ => Sym::WifiSpento,
    }
}

impl Desk {
    /// Scrivania su uno schermo di `dw`×`dh` pixel con scala `scale` (256 = 1×).
    pub fn new(dw: i32, dh: i32, scale: i32) -> Desk {
        let cfg = Config::from_configurator();
        let w = dw * 256 / scale;
        let h = dh * 256 / scale;
        let time = Time { year: 2026, month: 12, day: 1, hour: 10, min: 30, sec: 0 };
        let th = Theme::new(&cfg, time.hour as u8, h);
        let mut cfg = cfg;
        if h < 400 {
            cfg.dock_size = 26;
        }
        let spaces = cfg.spaces;
        Desk {
            messaggi_bg: None,
            cfg,
            cfg_def: cfg,
            th,
            w,
            h,
            scale,
            dw,
            dh,
            fonts: Fonts::new(),
            icons: Icons::new(),
            fs: Fs::new(),
            office_store: None,
            seals_store: None,
            copie_disco: None,
            thumbs: Thumbs::default(),
            media: Media { volume: 650, ..Media::default() },
            suono: Default::default(),
            wins: Vec::new(),
            next_id: 1,
            space: 0,
            spaces,
            space_names: Vec::new(),
            space_edit: None,
            tables_saved: String::new(),
            space_anim: None,
            overlay: Overlay::None,
            overlay_t0: 0,
            now: 0,
            ctl: [(0, 0, 0); 2],
            time,
            mx: w / 2,
            my: h / 2,
            left: false,
            mods: Mods::NONE,
            lone: 0,
            tiene: false,
            tm_dentro: false,
            corner_armed: false,
            expose: None,
            last_click: (0, 0, 0, 0),
            drag: Drag::None,
            pinned: FISSE.into(),
            bounce: Vec::new(),
            mru: Vec::new(),
            switch_sel: 0,
            launcher_cat: 0,
            external: None,
            live: false,
            scaffali: indice::famiglie(),
            ia: indice::Aperto::default(),
            sugg: suggeriti::Mostra::default(),
            colore: None,
            nomi_indice: 40,
            cap_mode: CapMode::Area,
            cap_bar: false,
            cap_sel: None,
            cap_drag: None,
            pending_cap: None,
            rec: None,
            cap_thumb: None,
            full_hint: None,
            cap_flash: None,
            ql: rapida::Rapida::default(),
            notifs: Vec::new(),
            toasts: Vec::new(),
            closed: None,
            riga_va: None,
            avvisi_righe: Default::default(),
            annulla_r: Rect::default(),
            menu_items: Vec::new(),
            menu_at: (0, 0),
            menu_top: 0,
            rami: Vec::new(),
            dal: (0, 0),
            menu_owner: None,
            menu_veil: false,
            isola: false,
            isola_vista: false,
            isola_t0: 0,
            velo: Default::default(),
            nude: Default::default(),
            stato_lungo: false,
            proposta: None,
            dita: Default::default(),
            stampe: Vec::new(),
            lavori: Vec::new(),
            lavori_t: 0,
            lavori_x: 0,
            cfoc: 0,
            luce_prima: 0,
            ksel: 0,
            dock_foc: 0,
            bar_out: false,
            basso_out: false,
            anteprima: None,
            nomi_w: Vec::new(),
            menu_row: false,
            aiuto: Default::default(),
            fogli: Default::default(),
            congedate: Vec::new(),
            right: false,
            destro: None,
            tenuto: None,
            scegli: false,
            ctx_target: None,
            app_gen: u32::MAX,
            query: ui::TextField::default(),
            search_sel: 0,
            // Primo avvio: l'amministratore senza password va scritto in /Library/Accounts.
            acc: Accounts::first_boot(),
            acc_dirty: true,
            acc_loaded: false,
            uid: haiku_accounts::users::FIRST_UID,
            salt: [0; 16],
            server_saved: String::new(),
            server_dirty: false,
            login_sel: 0,
            home: None,
            power: None,
            can_sleep: false,
            mac: false,
            trackpad: false,
            sleep: false,
            battery: None,
            reset_pw: None,
            recovery: String::new(),
            admin_until: None,
            admin_for: None,
            unlock_for: None,
            segreto: None,
            admin_sel: 0,
            admin_pass: false,
            lock_msg: "",
            focus_mode: false,
            brightness: 1000,
            snap_preview: None,
            porta: None,
            lasciata: None,
            torna: None,
            avviso: None,
            svuota: None,
            desk_sel: None,
            wall: None,
            vetro: None,
            moto: Default::default(),
            wall_gen: None,
            walls_made: 0,
            scene: Vec::new(),
            scene_ok: false,
            pittore: None,
            vivo: false,
            cambiato: None,
            lista: Lista::default(),
            cursor_drawn: Rect::default(),
            sotto: Vec::new(),
            freccia: None,
            ptr_hide: false,
            ascolta: false,
            giro: 0,
            ptr_mosso: 0,
            toccato: 0,
            rientro: false,
            resto: (0, 0),
            caldi: Vec::new(),
            nomi: Vec::new(),
            spiega: None,
            comandi: Default::default(),
            posto: Default::default(),
            bordi: Vec::new(),
            posti: Vec::new(),
            cursor: Cursor::Arrow,
            reqs: Vec::new(),
            clip: String::new(),
            tray: Vec::new(),
            held: 0,
            detto: String::new(),
            parla: Vec::new(),
            parla_pos: 0,
            diario: Vec::new(),
            appt: 0,
            burst: Vec::new(),
            lente: 4,
            memo: String::new(),
            siti: Default::default(),
            suonava: false,
            foglio_mese: 0,
            foglio_giorno: None,
            alarms: Vec::new(),
            squillo: None,
            lampo: false,
            predefinite: Vec::new(),
            nascosti: Vec::new(),
            ricerche: Vec::new(),
            luci: AL_BUIO.into(),
            titoli: Vec::new(),
            cassetto: Default::default(),
            sotto_app: Vec::new(),
            sfondo: None,
            del_menu: None,
            file_clip: (Vec::new(), false),
            accanto: None,
            cart: Vec::new(),
            frame_ms: 0,
            forma: Forma::scegli(w, Ingressi::default()),
            ingressi: Ingressi::default(),
            altro: None,
        }
    }

    pub fn set_time(&mut self, t: Time) {
        let hour_changed = t.hour != self.time.hour;
        let min_changed = t.min != self.time.min;
        self.time = t;
        if hour_changed {
            self.restyle();
        }
        self.rinfresca_cartellini();
        self.scene_ok &= !min_changed && !matches!(self.cfg.clock, Clock::Seconds);
    }

    /// Il tema con la luce `mode` all'ora `ora`, con le misure di chi lo usa (dita, celle, tasti).
    fn tema(&self, mode: crate::config::Mode, ora: u8) -> Theme {
        let mut th = Theme::new(&Config { mode, ..self.cfg }, ora, self.h);
        if self.ingressi.tocco {
            th.tocco();
        }
        if self.ingressi.celle {
            th.celle();
        } else if self.ingressi.tasti {
            th.tasti();
        }
        th
    }

    pub fn restyle(&mut self) {
        let dock = self.cfg.dock_size;
        self.th = self.tema(self.cfg.mode, self.time.hour as u8);
        self.icons.set_dark(self.th.dark);
        self.cfg.dock_size = dock;
        let f = if self.cfg.forma == Forma::Auto || self.ingressi.celle || self.ingressi.tasti { Forma::scegli(self.w, self.ingressi) } else { self.cfg.forma };
        if f != self.forma {
            self.forma = f;
            self.fit_forma();
        }
        self.spaces = self.spaces.max(self.cfg.spaces).max(1);
        self.wall = None;
        self.scene_ok = false;
    }

    /// Sullo schermo ha disegnato qualcun altro: il prossimo fotogramma lo rifà tutto.
    pub fn invalidate(&mut self) {
        self.lista.dimentica();
        self.sotto.clear();
        self.scene_ok = false;
    }

    /// La scheda video che dipinge al posto del processore, se ce n'è una più svelta.
    pub fn set_pittore(&mut self, p: Option<Pittore>) {
        self.pittore = p;
    }

    /// Quanti fotogrammi ha dipinto la scheda.
    pub fn dalla_scheda(&self) -> u32 {
        self.pittore.as_ref().map_or(0, Pittore::fatti)
    }

    /// Ingressi collegati (li dice il kernel): possono cambiare forma e misure.
    pub fn set_inputs(&mut self, i: Ingressi) {
        self.ingressi = i;
        // Terminale: il testo va in una griglia di celle grande quanto lo schermo.
        self.fonts.celle = i.celle.then(|| Celle::new(self.dw / CW, self.dh / CH));
        self.restyle();
    }

    /// La scrivania in caratteri, dopo `draw_scene` (solo col terminale, `Ingressi::celle`).
    pub fn celle(&self) -> Option<&Celle> {
        self.fonts.celle.as_ref()
    }

    /// Forma fissa: ogni foglio riempie l'area utile e la cornice libera resta in `saved`;
    /// sulla scrivania le cornici libere tornano.
    fn fit_forma(&mut self) {
        let (wk, fissa) = (self.work(), self.forma.fissa());
        for w in self.wins.iter_mut().filter(|w| !w.full) {
            if fissa {
                w.saved = w.saved.or(Some(w.frame));
                w.frame = wk;
            } else if let Some(s) = w.saved.take() {
                w.frame = s;
            }
        }
        self.scene_ok = false;
    }

    /// Schermata di blocco attiva: niente app di sistema prima dell'accesso.
    pub fn locked(&self) -> bool {
        self.overlay == Overlay::Lock
    }

    /// L'app davanti vuole il tasto prima delle scorciatoie del sistema (`App::claims`), anche di
    /// quelle del kernel (F7 Dischi, F12 giro delle app).
    pub fn claims(&self, k: Key, m: Mods) -> bool {
        self.overlay == Overlay::None && self.top_index().is_some_and(|i| self.wins[i].app.claims(k, m))
    }

    // ---------------------------------------------------------------- finestre

    fn fullscreen_active(&self) -> bool {
        self.top_index().map_or(false, |i| self.wins[i].full)
    }

    /// Davanti c'è un'app spoglia (presentazione): niente barra né dock, neanche col mouse sul bordo.
    fn bare_top(&self) -> bool {
        self.top_index().is_some_and(|i| self.bare(i))
    }

    pub fn bar_visible(&self) -> bool {
        if self.ia_vista() {
            return true;
        }
        // Password e permessi si chiedono dalla barra: anche sopra lo schermo intero prima ricompare lei.
        if self.overlay == Overlay::Admin {
            return true;
        }
        if self.menu_alto() && !self.bare_top() && self.overlay != Overlay::Lock {
            // Scelte di Ivan (20/12/2026): sempre, nascosta, o nascosta solo a tutto schermo.
            let hide = self.cfg.bar == Bar::TopAuto || (self.fullscreen_active() && !self.cfg.barra_full);
            return !hide || self.bar_out || self.isola || matches!(self.overlay, Overlay::Menu(_));
        }
        !(self.fullscreen_active() && (self.my > self.th.bar_h + 4 || self.bare_top())) || self.overlay == Overlay::Lock
    }

    /// Altezza coperta dalla barra: sopra un'app a tutto schermo copre anche la sua intestazione.
    fn bar_cover(&self) -> i32 {
        if self.full_isola().is_some() { self.th.head_h.max(self.th.bar_h) } else { self.th.bar_h }
    }

    /// Telefono a tocco senza la barra dei fogli: in fondo la lineetta dei gesti.
    pub fn lineetta(&self) -> bool {
        self.forma == Forma::Telefono && self.ingressi.tocco && !self.cfg.barra
    }

    fn dock_visible(&self) -> bool {
        if self.ia_vista() {
            return true;
        }
        if self.overlay == Overlay::Lock || self.bare_top() || self.lineetta() {
            return false;
        }
        match self.cfg.dock_hide {
            DockHide::Never => true,
            DockHide::Fullscreen => !self.fullscreen_active() || self.near_dock_edge(),
            DockHide::Auto => self.near_dock_edge(),
            // KDE: si nasconde se una finestra della scrivania lo tocca.
            DockHide::Dodge => {
                if self.near_dock_edge() {
                    return true;
                }
                let (_, d) = self.dock_layout_raw(false);
                !self.wins.iter().any(|w| w.space == self.space && !w.min && !w.frame.intersect(&d).is_empty())
            }
        }
    }

    fn near_dock_edge(&self) -> bool {
        match self.cfg.dock {
            DockPos::Left => self.mx < 6 || (self.mx < self.cfg.dock_size + 30 && self.my > self.th.bar_h),
            DockPos::Right => self.mx > self.w - 7 || (self.mx > self.w - self.cfg.dock_size - 30 && self.my > self.th.bar_h),
            DockPos::Panel => self.my > self.h - self.panel_h() - 12,
            DockPos::Horizon if self.menu_alto() => self.basso_out,
            DockPos::Horizon => self.my > self.h - self.horizon_h() - 4,
            DockPos::Top => self.my < self.th.bar_h + 6,
            _ => self.my > self.h - 6 || (self.my > self.h - self.cfg.dock_size - 30),
        }
    }

    /// Area utile per finestre: tra la barra e il dock.
    pub fn work(&self) -> Rect {
        let top = self.th.bar_h;
        let ds = self.cfg.dock_size + 16;
        // Telefono a tasti: nessun Orizzonte, il foglio riempie lo schermo; i fogli si cambiano dall'Indice.
        if self.forma == Forma::Tastierino {
            return Rect::new(0, top, self.w, self.h - top);
        }
        if self.lineetta() {
            return Rect::new(0, top, self.w, self.h - top - LINEETTA);
        }
        match self.cfg.dock {
            DockPos::Left => Rect::new(if self.cfg.dock_hide == DockHide::Never || self.cfg.dock_hide == DockHide::Fullscreen { ds } else { 0 }, top, self.w - if self.cfg.dock_hide == DockHide::Never || self.cfg.dock_hide == DockHide::Fullscreen { ds } else { 0 }, self.h - top),
            DockPos::Right => Rect::new(0, top, self.w - if self.cfg.dock_hide == DockHide::Never || self.cfg.dock_hide == DockHide::Fullscreen { ds } else { 0 }, self.h - top),
            DockPos::Top => Rect::new(0, top + ds, self.w, self.h - top - ds),
            DockPos::Panel => Rect::new(0, top, self.w, self.h - top - self.panel_h() - 12),
            DockPos::Horizon => Rect::new(0, top, self.w, self.h - top - if matches!(self.cfg.dock_hide, DockHide::Auto | DockHide::Dodge) { 0 } else { self.horizon_h() }),
            _ => Rect::new(0, top, self.w, self.h - top - if matches!(self.cfg.dock_hide, DockHide::Auto | DockHide::Dodge) { 0 } else { ds }),
        }
    }

    fn index(&self, id: u32) -> Option<usize> {
        self.wins.iter().position(|w| w.id == id)
    }

    /// Finestra in cima nello spazio corrente (non ridotta).
    pub fn top_index(&self) -> Option<usize> {
        self.wins.iter().rposition(|w| w.space == self.space && !w.min && !matches!(w.anim, Some(WinAnim { kind: AnimKind::Close, .. })))
    }

    pub fn active_app(&self) -> Option<AppKind> {
        self.top_index().map(|i| self.wins[i].app.kind())
    }

    fn running(&self, k: AppKind) -> bool {
        self.wins.iter().any(|w| w.app.kind() == k)
    }

    fn raise(&mut self, i: usize) {
        let w = self.wins.remove(i);
        let id = w.id;
        self.wins.push(w);
        self.mru.retain(|&x| x != id);
        self.mru.push(id);
        self.scene_ok = false;
    }

    fn focus_id(&mut self, id: u32) {
        self.to_front(id);
        if let Some(i) = self.index(id) {
            let sp = self.wins[i].space;
            if self.wins[i].min {
                self.wins[i].min = false;
                let icon = self.dock_rect_of_window(id);
                self.wins[i].anim = Some(WinAnim { kind: AnimKind::Restore, t0: self.now, icon });
            }
            if sp != self.space {
                self.go_space(sp);
            }
            let i = self.index(id).unwrap();
            self.raise(i);
        }
    }

    pub fn make_app(k: AppKind, file: Option<Id>, fs: &Fs) -> Box<dyn App> {
        if matches!(k, AppKind::Editor | AppKind::Documents | AppKind::Notes) {
            crate::dizionario::parole();
        }
        match k {
            AppKind::Files => Box::new(apps::files::Files::new(file.filter(|&f| fs.exists(f)).unwrap_or(fs.home), fs)),
            // Foto fuori dal kernel quando il kernel collega le app isolate (Ivan, 21/12/2026: a parità).
            AppKind::Photos if apps::iso::ready() => Box::new(apps::iso::Iso::with_file(10, file)),
            AppKind::Photos => {
                let mut a: Box<dyn App> = Box::new(apps::photos::Photos::new(fs));
                if let Some(f) = file {
                    a.give(f);
                }
                a
            }
            AppKind::Music if apps::iso::ready() => Box::new(apps::iso::Iso::with_file(11, file)),
            AppKind::Music => Box::new(apps::music::Music::new(fs, file)),
            AppKind::Preview if apps::iso::preview_for(fs, file).is_some() => Box::new(apps::iso::Iso::with_file(apps::iso::preview_for(fs, file).unwrap_or(12), file)),
            AppKind::Preview => Box::new(apps::preview::Preview::new(fs, file)),
            AppKind::Terminal => Box::new(apps::terminal::Terminal::new(fs)),
            AppKind::Settings => Box::new(apps::settings::Settings::new()),
            AppKind::Editor if apps::iso::ready() => Box::new(apps::iso::Iso::with_file(9, file)),
            AppKind::Editor => Box::new(apps::editor::Editor::new(fs, file)),
            AppKind::Documents => Box::new(apps::documents::Documents::new(fs, file)),
            AppKind::Griglia => Box::new(apps::griglia::Griglia::new(fs, file)),
            AppKind::Scena => Box::new(apps::scena::Scena::new(fs, file)),
            AppKind::Isolata => Box::new(apps::iso::Iso::new(0)),
            // Fuori dal kernel quando il kernel collega le app isolate (sull'host resta quella interna).
            AppKind::Calculator if apps::iso::ready() => Box::new(apps::iso::Iso::new(1)),
            AppKind::Calculator => Box::new(apps::calc::Calc::new()),
            AppKind::Dictionary if apps::iso::ready() => Box::new(apps::iso::Iso::new(3)),
            AppKind::Dictionary => Box::new(apps::dict::Dict::new()),
            #[cfg(feature = "disks")]
            AppKind::Disks => Box::new(apps::dischi::Dischi::new()),
            // Lo studio e l'installer non hanno finestra: `open` li passa al kernel (Dischi, senza la funzione, resta qui).
            #[cfg(not(feature = "disks"))]
            AppKind::Disks => Box::new(apps::about::About::new()),
            // Studio: in una finestra, app isolata, se il kernel ha il heap grande; se no il kernel lo apre a schermo intero.
            AppKind::Studio if apps::iso::studio_ok() => Box::new(apps::iso::Iso::with_file(13, file)),
            AppKind::Dos => Box::new(apps::iso::Iso::with_file(apps::iso::DOS, file)),
            AppKind::Console => Box::new(apps::iso::Iso::with_file(apps::iso::CONSOLE, file)),
            AppKind::Macchina => Box::new(apps::macchina::Macchina::new(file)),
            AppKind::Chess => Box::new(apps::iso::Iso::with_file(15, None)),
            AppKind::Cards => Box::new(apps::iso::Iso::with_file(16, None)),
            AppKind::Wilkanoid => Box::new(apps::iso::Iso::with_file(17, None)),
            AppKind::Ottone => Box::new(apps::iso::Iso::with_file(20, None)),
            AppKind::Kart => Box::new(apps::iso::Iso::with_file(21, None)),
            AppKind::Flipper => Box::new(apps::iso::Iso::with_file(23, None)),
            AppKind::Taverna => Box::new(apps::iso::Iso::with_file(24, None)),
            AppKind::Impero => Box::new(apps::iso::Iso::with_file(25, None)),
            AppKind::Avventura => Box::new(apps::iso::Iso::with_file(22, None)),
            AppKind::Studio | AppKind::Setup | AppKind::About => Box::new(apps::about::About::new()),
            AppKind::Proprieta => Box::new(apps::proprieta::Proprieta::new(file.unwrap_or(fs.home))),
            AppKind::Fonts => Box::new(apps::fonts_view::FontsView::con(fs, file)),
            AppKind::Browser => Box::new(apps::web::Web::new()),
            AppKind::Calendar if apps::iso::ready() => Box::new(apps::iso::Iso::with_file(4, file)),
            AppKind::Contacts if apps::iso::ready() => Box::new(apps::iso::Iso::with_file(5, file)),
            AppKind::Mail if apps::iso::ready() => Box::new(apps::iso::Iso::new(6)),
            AppKind::Phone if apps::iso::ready() => Box::new(apps::iso::Iso::new(7)),
            AppKind::Tools if apps::iso::ready() => Box::new(apps::iso::Iso::new(8)),
            AppKind::Calendar => Box::new(apps::calendar::Calendar::new(file)),
            AppKind::Clock if apps::iso::ready() => Box::new(apps::iso::Iso::new(2)),
            AppKind::Clock => Box::new(apps::clock::Clock::new()),
            AppKind::Contacts => Box::new(apps::contacts::Contacts::new(file)),
            AppKind::Mail => Box::new(apps::mail::Mail::new()),
            AppKind::Tools => Box::new(apps::tools::Tools::new()),
            AppKind::Phone => Box::new(apps::phone::PhoneApp::new()),
            AppKind::Messages => Box::new(apps::messages::Messages::new()),
            AppKind::Assistente => Box::new(apps::assistente::Assistente::new()),
            AppKind::Monitor if apps::iso::ready() && crate::misure::ganci().is_some() => Box::new(apps::iso::Iso::new(apps::iso::MONITOR)),
            AppKind::Monitor => Box::new(apps::monitor::Monitor::new()),
            AppKind::Camera => Box::new(apps::camera::Camera::new()),
            AppKind::Passwords => Box::new(apps::passwords::Passwords::new(file)),
            AppKind::Notes => Box::new(apps::appunti::Appunti::new(fs, file)),
            AppKind::Base => Box::new(apps::gestionale::Gestionale::new(fs, file)),
            AppKind::Officina => Box::new(apps::gestionale::Gestionale::officina(fs, file)),
            AppKind::Diapason => Box::new(apps::diapason::Diapason::new(fs, file)),
            // Solo fuori dal kernel: senza, gli archivi li estrae la scrivania.
            AppKind::Archivi => Box::new(apps::iso::Iso::with_file(apps::iso::ARCHIVI, file)),
            AppKind::Proiettore => Box::new(apps::iso::Iso::with_file(apps::iso::PROIETTORE, file)),
            AppKind::Server => Box::new(apps::server::Server::new()),
            AppKind::Installer => Box::new(apps::installer::Installer::new(fs, file)),
            AppKind::Pkg(n) if crate::pacchetti::app(n).is_some_and(|a| a.a_pezzi && a.window.is_some()) => Box::new(apps::finestre::Finestra::app(n, file.into_iter().collect())),
            AppKind::Pkg(n) if crate::pacchetti::app(n).is_some_and(|a| a.a_pezzi) => Box::new(apps::terminal::Terminal::app(fs, n, file.into_iter().collect())),
            AppKind::Pkg(n) => match crate::pacchetti::app(n).and_then(|a| a.site) {
                Some(url) => Box::new(apps::web::Web::sito(n, &url)),
                None => Box::new(apps::iso::Iso::pacchetto(n, fs)),
            },
        }
    }

    /// Apre una finestra di `k` (con un file, se dato). Ritorna l'id.
    /// App a schermo intero chiesta dall'utente (dock, Attività, ricerca): la esegue il kernel,
    /// poi la scrivania riprende e si ridisegna.
    pub fn take_external(&mut self) -> Option<AppKind> {
        let k = self.external.take();
        if k.is_some() {
            // Studio e installazione girano fuori di qui: al rientro il tempo passato non conta come fermo.
            self.rientro = true;
            self.invalidate();
        }
        k
    }

    pub fn open(&mut self, k: AppKind, file: Option<Id>) -> u32 {
        let file = match file {
            Some(f) if !matches!(k, AppKind::Files | AppKind::Proprieta | AppKind::Archivi | AppKind::Proiettore) && !self.da_dove_sta(k, f) => match self.locale(f) {
                None => return 0,
                c => c,
            },
            f => f,
        };
        // Server e Dischi cambiano il sistema: serve un amministratore confermato da poco.
        if matches!(k, AppKind::Server | AppKind::Disks) && !core::mem::take(&mut self.admin_pass) && !self.admin_ok() {
            self.admin_sel = self.admins().iter().position(|&u| u == self.uid).unwrap_or(0);
            self.admin_for = Some(k);
            self.query.set("");
            self.lock_msg = "";
            self.overlay = Overlay::Admin;
            self.scene_ok = false;
            return 0;
        }
        // Senza la funzione `disks` (ARM64) Dischi, come lo Studio e l'installer, lo prende il kernel.
        if (k == AppKind::Studio && !apps::iso::studio_ok()) || k == AppKind::Setup || (k == AppKind::Disks && !cfg!(feature = "disks")) {
            self.external = Some(k);
            return 0;
        }
        // Le Proprietà guardano il file, non lo aprono: niente recenti, e non sono il suo foglio.
        let prop = k == AppKind::Proprieta;
        if let Some(f) = file.filter(|_| !prop) {
            let ora = self.now_min();
            self.fs.touch_recent(f, ora);
        }
        if let Some(id) = file.filter(|_| !prop).and_then(|f| self.apri_meta(f)) {
            return id;
        }
        // Anteprima isolata (immagini): una finestra sola, il file nuovo le arriva con `give`.
        if k == AppKind::Preview && apps::iso::preview_for(&self.fs, file).is_some() {
            // Immagini e PDF sono due programmi: ognuno ha la sua finestra.
            let prog = apps::iso::preview_for(&self.fs, file);
            if let Some(i) = self.wins.iter().position(|w| w.app.kind() == k && w.app.is_iso() && apps::iso::preview_for(&self.fs, w.file) == prog) {
                let id = self.wins[i].id;
                self.wins[i].app.give(file.unwrap_or(0));
                self.focus_id(id);
                return id;
            }
        }
        // App a finestra unica: riporta in primo piano.
        if single(k) {
            if let Some(i) = self.wins.iter().position(|w| w.app.kind() == k) {
                let id = self.wins[i].id;
                if k == AppKind::Music {
                    if let Some(f) = file {
                        self.media.track = Some(f);
                        self.media.cmd = 9; // apri il brano
                    }
                }
                if let Some(f) = file {
                    self.wins[i].app.give(f);
                }
                self.focus_id(id);
                return id;
            }
        }
        // Un documento già aperto torna davanti, come in LibreOffice e Kate: due fogli sullo stesso
        // file si salverebbero l'uno sull'altro. Le cartelle no (più finestre di File vanno bene).
        if let Some(i) = file.filter(|&f| !prop && k != AppKind::Files && !self.fs.node(f).is_dir()).and_then(|f| self.wins.iter().position(|w| (w.file == Some(f) || w.doc == Some(f)) && !matches!(w.anim, Some(WinAnim { kind: AnimKind::Close, .. })))) {
            let id = self.wins[i].id;
            self.focus_id(id);
            return id;
        }
        // Un'app Linux già aperta riceve lei il file, o apre un'altra finestra: due copie si pesterebbero i piedi nella stessa cartella.
        if matches!(k, AppKind::Pkg(_)) {
            if let Some(i) = self.wins.iter().rposition(|w| w.app.kind() == k && !matches!(w.anim, Some(WinAnim { kind: AnimKind::Close, .. }))) {
                let id = self.wins[i].id;
                if self.wins[i].app.give(file.unwrap_or(0)) {
                    self.focus_id(id);
                    return id;
                }
            }
        }
        // Un'app fuori dal kernel è una sola: quella del foglio appena chiuso se ne va prima, non dopo.
        self.closed.take_if(|c| c.0.app.is_iso() && c.0.app.kind() == k);
        self.congedate.clear();
        let mut app = Self::make_app(k, file, &self.fs);
        if k == AppKind::Server {
            app.restore(&format!("[utenti]\n{}{}", self.acc.encode(), self.server_saved));
        }
        self.foglio(app, file.filter(|_| !prop))
    }

    /// L'app avviata da una persona, senza un documento: chi ha dei modelli parte da lì.
    pub fn avvia(&mut self, k: AppKind) -> u32 {
        match apps::inizio::Inizio::di(k, &self.fs, self.now_min()) {
            Some(a) => self.foglio(Box::new(a), None),
            None => self.open(k, None),
        }
    }

    /// Un foglio nuovo con dentro `app`, davanti a tutti. Ritorna l'id.
    fn foglio(&mut self, app: Box<dyn App>, file: Option<Id>) -> u32 {
        let k = app.kind();
        let wk = self.work();
        let (mw, mh) = app.size();
        let (w, h) = (mw.min(wk.w - 16), mh.min(wk.h - 12));
        let n = self.wins.iter().filter(|w| w.space == self.space).count() as i32;
        let off = (n % 6) * 24;
        let frame = Rect::new(wk.x + (wk.w - w) / 2 + off - 48, wk.y + (wk.h - h) / 3 + off, w, h);
        let frame = Rect::new(frame.x.clamp(wk.x, (wk.r() - w).max(wk.x)), frame.y.clamp(wk.y, (wk.b() - h).max(wk.y)), w, h);
        let id = self.next_id;
        self.next_id += 1;
        let icon = self.dock_rect_of_app(k);
        let anim = if self.cfg.anim_ms > 0 { Some(WinAnim { kind: AnimKind::Open, t0: self.now, icon }) } else { None };
        let (frame, saved) = if self.forma.fissa() { (wk, Some(frame)) } else { (frame, None) };
        self.wins.push(Win { id, app, posto: crate::misure::Posto::nuovo(), frame, space: self.space, min: false, fissa: false, full: false, saved, home_space: None, file, doc: None, divisa: None, prova: None, fascia: None, fascia_via: false, fascia_r: Default::default(), scelti_r: Vec::new(), fatto: None, fatto_r: Rect::default(), stack: 0, ord: id, righe: Default::default(), head: Vec::new(), zone: Rect::default(), lead: Rect::default(), unica: None, cerca: false, sopra: false, stato: (crate::app::Stato::Nessuno, 0), anim });
        self.mru.push(id);
        self.autosave(id);
        if self.cfg.launch != Launch::Dot && !self.running_before(k, id) {
            self.bounce.push((k, self.now));
        }
        self.scene_ok = false;
        id
    }

    fn running_before(&self, k: AppKind, id: u32) -> bool {
        self.wins.iter().any(|w| w.app.kind() == k && w.id != id)
    }

    /// Un file di un volume rimovibile si apre come copia in Download: il volume è in sola lettura,
    /// e le app scrivono nel file che hanno aperto. `None` se non si legge (e lo dice). Un brano di casa no: è già suo.
    fn locale(&mut self, f: Id) -> Option<Id> {
        // Una copia ancora in viaggio si legge subito, se la si apre.
        let _ = self.fs.arriva(f);
        if let Err(e) = crate::custodia::porta(&mut self.fs, f) {
            self.notify(AppKind::Files, "File non aperto", &format!("{}: {}", self.fs.node(f).name, e));
            return None;
        }
        if !self.fs.is_remote(f) || !self.fs.read_only(f) {
            return Some(f);
        }
        let now = self.now_min();
        match self.fs.local(f, now) {
            Ok(c) => {
                self.notify(AppKind::Files, "Copia in Download", &format!("{}: la chiavetta è in sola lettura", self.fs.node(c).name));
                Some(c)
            }
            Err(e) => {
                self.notify(AppKind::Files, "File non aperto", &format!("{}: {}", self.fs.node(f).name, e));
                None
            }
        }
    }

    /// Un programma installato legge dal disco a pezzi: `f` non deve prima entrare in memoria, né essere copiato in Download
    /// (da una chiavetta solo se è grande: quello piccolo si copia, così lo si può cambiare).
    fn da_dove_sta(&mut self, k: AppKind, f: Id) -> bool {
        if !matches!(k, AppKind::Pkg(_)) || !self.fs.exists(f) || self.fs.arriva(f).is_err() {
            return false;
        }
        self.fs.a_tratti(f) && (!self.fs.read_only(f) || self.fs.node(f).size > crate::linux::FILE_MAX as u64)
    }

    /// Apre un file con l'app giusta.
    pub fn open_file(&mut self, f: Id) {
        // Un archivio su un volume si sfoglia dov'è, senza copiarlo.
        if crate::apps::iso::ready() && self.fs.a_pezzi(f) && crate::archivi::archivio(&self.fs.node(f).name) {
            self.open(AppKind::Archivi, Some(f));
            return;
        }
        // Un film si guarda da dov'è: lo si legge a pezzi.
        if self.fs.a_tratti(f) && self.app_per(f) == AppKind::Proiettore {
            self.open(AppKind::Proiettore, Some(f));
            return;
        }
        let k = self.app_per(f);
        if self.da_dove_sta(k, f) {
            self.open(k, Some(f));
            return;
        }
        let Some(f) = self.locale(f) else { return };
        // Un'app installata parte; dal Cestino no: prima si rimette a posto.
        if let Some(n) = crate::pacchetti::di(&self.fs, f) {
            if self.fs.node(f).parent == self.fs.trash {
                self.notify(AppKind::Files, &self.fs.display_name(f), "È nel Cestino: rimettila a posto per aprirla.");
            } else {
                self.open(AppKind::Pkg(n), None);
            }
            return;
        }
        // Aprire un archivio lo estrae accanto a sé e apre quel che n'esce (come GNOME File e il Mac).
        // Con Archivi (app isolata) invece si sfoglia senza estrarre.
        let f = if !apps::iso::ready() && crate::archivi::zip(&self.fs, f) { self.estrai(f, false) } else { Some(f) };
        if let Some(f) = f.filter(|&f| self.fs.exists(f)) {
            let k = self.app_per(f);
            self.open(k, Some(f));
        }
    }

    /// Estrae l'archivio `f` accanto a sé (Ctrl+Z lo toglie); se non si legge lo dice.
    fn estrai(&mut self, f: Id, a_pezzi: bool) -> Option<Id> {
        let now = self.now_min();
        let fai = if a_pezzi { crate::archivi::estrai_a_pezzi } else { crate::archivi::estrai };
        let n = fai(&mut self.fs, f, now);
        match n {
            Some(n) => self.segna(Passo::Nuovo(n), "Estrai qui"),
            None => self.notify(AppKind::Files, "Archivio illeggibile", &self.fs.node(f).name.clone()),
        }
        n
    }

    /// Le app che sanno aprire `f`, la predefinita per prima: quella scelta dalla persona per la sua
    /// estensione (se la sa aprire), se no quella del sistema.
    pub fn apps_per(&self, f: Id) -> Vec<AppKind> {
        apps_di(&self.fs, f, &self.predefinite)
    }

    pub fn app_per(&self, f: Id) -> AppKind {
        self.apps_per(f)[0]
    }

    /// Menu di un file della scrivania, con le voci di File (docs/carta-e-luce.md §4): «Apri» in
    /// cima, Taglia, Copia, Rinomina, Invia a e Cestino nella fila di segni, «Proprietà» in fondo;
    /// al massimo 12 voci. Duplica resta a Ctrl+D, «Sigilla ora» nelle Proprietà.
    fn menu_file(&self, f: Id) -> Vec<MenuItem> {
        let n = self.fs.node(f);
        let dir = n.is_dir();
        let mut v = vec![MenuItem::new("Apri", "Invio", 927).sym(Sym::Folder)];
        if !dir {
            v.push(MenuItem::new("Apri con", "", APRI_CON).sym(Sym::Grid));
        }
        v.extend([
            MenuItem::new("Anteprima rapida", "Spazio", 912).sym(Sym::Eye),
            MenuItem::sep(),
            MenuItem::new("Taglia", "Ctrl X", 919).sym(Sym::Cut),
            MenuItem::new("Copia", "Ctrl C", 926).sym(Sym::Copy),
            MenuItem::new("Rinomina…", "F2", 918).sym(Sym::Rename),
            MenuItem::new("Invia a…", "", 908).sym(Sym::Share),
            MenuItem::new("Sposta nel Cestino", "Canc", 929).sym(Sym::Trash),
        ]);
        if matches!(n.kind, Kind::Image { .. }) {
            v.push(MenuItem::new("Imposta come sfondo", "", SFONDO).sym(Sym::Desktop));
        }
        if crate::archivi::zip(&self.fs, f) {
            v.push(MenuItem::new("Estrai qui", "", ESTRAI).sym(Sym::Archivio));
        } else if !apps::iso::ready() {
            v.push(MenuItem::new("Comprimi", "", COMPRIMI).sym(Sym::Archivio));
        } else if !crate::archivi::archivio(&n.name) {
            v.push(MenuItem::new("Comprimi…", "", COMPRIMI).sym(Sym::Archivio));
        }
        v.extend([MenuItem::new("Copia percorso", "", COPIA_PERCORSO).sym(Sym::Copy), MenuItem::sep(), MenuItem::new("Proprietà", "Alt Invio", PROPRIETA).sym(Sym::Info)]);
        v
    }

    /// Il tasto di una voce del menu del file della scrivania: F2, Ctrl+X/C/V/D, Alt+Invio.
    fn tasto_file(&self, k: Key, m: Mods) -> Option<u16> {
        if self.overlay != Overlay::None || m.sup {
            return None;
        }
        let id = match k {
            Key::Char('v' | 'V') if m.ctrl && !m.alt => return Some(901),
            Key::F(2) if !m.ctrl && !m.alt => 918,
            Key::Char('x' | 'X') if m.ctrl && !m.alt => 919,
            Key::Char('c' | 'C') if m.ctrl && !m.alt => 926,
            Key::Char('d' | 'D') if m.ctrl && !m.alt => 913,
            Key::Enter if m.alt => PROPRIETA,
            _ => return None,
        };
        self.desk_sel.filter(|&f| self.fs.exists(f)).map(|_| id)
    }

    /// Voci del menu del file su `del_menu` (scrivania; Imposta come sfondo, Copia percorso e
    /// Proprietà anche da File). False se `id` non è una di loro.
    fn voce_file(&mut self, id: u16) -> bool {
        if !matches!(id, 901 | 907..=909 | 912..=915 | 917..=919 | 926 | 953..=957) {
            return false;
        }
        let now = self.now_min();
        if id == 901 {
            // Incolla sulla scrivania: i file copiati (o tagliati, che lasciano gli appunti).
            let (v, cut) = core::mem::take(&mut self.file_clip);
            for &g in &v {
                if !self.fs.exists(g) {
                    continue;
                }
                if cut {
                    let _ = self.fs.move_to(g, self.fs.desktop);
                } else if let Ok(n) = self.fs.copy_to(g, self.fs.desktop, now) {
                    self.segna(Passo::Nuovo(n), "Incolla");
                }
            }
            if !cut {
                self.file_clip = (v, false);
            }
            return true;
        }
        let Some(f) = self.del_menu.filter(|&f| self.fs.exists(f)) else { return true };
        let dove = [self.fs.docs, self.fs.downloads, self.fs.pictures, self.fs.music, self.fs.movies];
        match id {
            // «Invia a…»: le cartelle di casa (una copia, come in File).
            908 => {
                let t = crate::lang::say("Invia «%» a:", "Send «%» to:").replace('%', &self.fs.node(f).name);
                let mut v = vec![MenuItem::new(&t, "", 0).enabled(false)];
                v.extend(dove.iter().enumerate().map(|(k, &d)| MenuItem::new(&self.fs.display_name(d), "", 953 + k as u16).sym(Sym::Folder)));
                let (x, y) = self.menu_at;
                self.open_context(v, x - 2, y - 2, None);
            }
            953..=957 => {
                if let Ok(n) = self.fs.copy_to(f, dove[(id - 953) as usize], now) {
                    self.segna(Passo::Nuovo(n), "Invia a…");
                }
            }
            912 => self.quick_look(Some(f)),
            913 => {
                if let Ok(n) = self.fs.copy_to(f, self.fs.node(f).parent, now) {
                    self.segna(Passo::Nuovo(n), "Duplica");
                    self.desk_sel = Some(n);
                }
            }
            COPIA_PERCORSO => self.clip = self.fs.path(f),
            SFONDO => {
                self.segna(Passo::Scelte(self.cfg, self.focus_mode), "Imposta come sfondo");
                (self.sfondo, self.cfg.wallpaper, self.wall) = (Some(f), Wallpaper::Photo, None);
                self.scene_ok = false;
            }
            COMPRIMI if apps::iso::ready() => {
                self.open(AppKind::Archivi, Some(f));
            }
            COMPRIMI => {
                if let Some(n) = crate::archivi::comprimi(&mut self.fs, &[f], now) {
                    self.segna(Passo::Nuovo(n), "Comprimi");
                    self.desk_sel = Some(n);
                }
            }
            ESTRAI => self.desk_sel = self.estrai(f, true).or(self.desk_sel),
            PROPRIETA | 918 => self.proprieta(f, id == 918),
            _ => self.file_clip = (alloc::vec![f], id == 919),
        }
        true
    }

    /// Apre la lista accanto a «Apri con ›» (se il menu riguarda un file); `tasti`: la scelta ci entra.
    fn entra_accanto(&mut self, tasti: bool) {
        let Some(f) = self.del_menu.filter(|&f| self.fs.exists(f)) else { return };
        if self.accanto.is_none() {
            self.accanto = Some(Accanto { apps: self.apps_per(f), sempre: false, dal: (self.mx, self.my) });
        }
        if let Some((_, v)) = self.measure(|d, p| d.accanto_layout(p)).filter(|_| tasti) {
            (self.mx, self.my) = (v[0].x + 20, v[0].cy());
        }
        self.scene_ok = false;
    }

    /// Il puntatore nel menu: sulla voce «Apri con ›» apre la lista accanto; su un'altra voce la
    /// chiude, se non sta andando verso la lista (il triangolo fra dov'era e il suo bordo, come sul Mac).
    fn segui_accanto(&mut self) {
        let (x, y) = (self.mx, self.my);
        let lista = self.measure(|d, p| d.accanto_layout(p)).map(|l| l.0);
        if lista.is_some_and(|r| r.contains(x, y)) {
            return;
        }
        let Some(i) = self.menu_rows().into_iter().find(|(r, _)| r.contains(x, y)).map(|t| t.1) else { return };
        if self.menu_items[i].id == APRI_CON {
            self.entra_accanto(false);
        } else if let (Some(r), Some(a)) = (lista, self.accanto.as_ref()) {
            if !verso(a.dal, (x, y), r) {
                self.accanto = None;
                self.scene_ok = false;
                return;
            }
        }
        if let Some(a) = self.accanto.as_mut() {
            a.dal = (x, y);
        }
    }

    /// La lista accanto: a destra del menu, all'altezza di «Apri con ›» (a sinistra se non c'è posto,
    /// sopra il menu sugli schermi stretti); righe delle app e, dopo un filo, «Usa sempre».
    fn accanto_layout(&self, p: &mut Painter) -> Option<(Rect, Vec<Rect>)> {
        let a = self.accanto.as_ref().filter(|_| self.overlay == Overlay::Context)?;
        let (m, rows, _) = self.menu_layout(p);
        let pr = rows.iter().find(|r| self.menu_items[r.1].id == APRI_CON)?.0;
        // Righe un po' più alte di quelle del menu: la tessera dell'app si riconosce.
        let (fs, (row, gap)) = (self.th.fs, self.menu_passo());
        let row = if self.ingressi.celle { row } else { row + 6 };
        let icona = tessera_accanto(row) + 10;
        let tag = p.text_w(fs - 1, crate::lang::tr("predefinita")) + 24;
        let mut w = p.text_w(fs, &self.sempre_testo()) + 40;
        for k in &a.apps {
            w = w.max(icona + p.text_w_ex(fs, crate::lang::tr(k.name()), crate::text::Face::Ui, Weight::Regular) + tag + 24);
        }
        let n = a.apps.len() as i32;
        let (w, h) = (w.min(self.w - 8), 12 + (n + 1) * row + gap);
        let x = if m.r() - 4 + w <= self.w - 4 { m.r() - 4 } else if m.x + 4 - w >= 4 { m.x + 4 - w } else { (self.w - w - 4).max(4) };
        let y = (pr.cy() - row / 2 - 6).min(self.h - h - 4).max(self.th.bar_h);
        let mut v: Vec<Rect> = (0..n).map(|k| Rect::new(x + 6, y + 6 + k * row, w - 12, row)).collect();
        v.push(Rect::new(x + 6, y + 6 + n * row + gap, w - 12, row));
        Some((Rect::new(x, y, w, h), v))
    }

    /// «Usa sempre per i file .jpg»: la riga che fa dell'app scelta la predefinita per l'estensione.
    fn sempre_testo(&self) -> String {
        let e = self.del_menu.filter(|&f| self.fs.exists(f)).map_or(String::new(), |f| estensione(&self.fs.node(f).name));
        if e.is_empty() { crate::lang::say("Usa sempre per i file senza estensione", "Always use for files without an extension").into() } else { crate::lang::say("Usa sempre per i file .%", "Always use for .% files").replace('%', &e) }
    }

    /// Scelta nella lista accanto: un'app apre il file (e con «Usa sempre» diventa la predefinita
    /// dell'estensione; quella del sistema toglie la scelta); «Usa sempre» si accende e si spegne.
    fn accanto_scelta(&mut self, k: usize) {
        self.scene_ok = false;
        let (Some(f), Some(a)) = (self.del_menu.filter(|&f| self.fs.exists(f)), self.accanto.as_mut()) else { return };
        let Some(&app) = a.apps.get(k) else {
            a.sempre = !a.sempre;
            return;
        };
        if a.sempre {
            let n = self.fs.node(f);
            let (sys, e) = (app_for_file(&n.kind, &n.name), estensione(&n.name));
            self.predefinita(e, Some(app).filter(|&x| x != sys));
        }
        self.overlay = Overlay::None;
        self.accanto = None;
        self.open(app, Some(f));
    }

    /// Cosa dice il lettore di schermo sulla riga della lista accanto indicata.
    fn accanto_voce(&mut self) -> Option<String> {
        let tr = crate::lang::tr;
        let (_, v) = self.measure(|d, p| d.accanto_layout(p))?;
        let k = v.iter().position(|q| q.contains(self.mx, self.my))?;
        let a = self.accanto.as_ref()?;
        Some(match a.apps.get(k) {
            Some(x) if k == 0 => format!("{}. {}", tr(x.name()), tr("predefinita")),
            Some(x) => tr(x.name()).into(),
            None => format!("{}. {}", self.sempre_testo(), tr(if a.sempre { "acceso" } else { "spento" })),
        })
    }

    /// App predefinita per l'estensione `e` (`None` = di nuovo quella del sistema).
    fn predefinita(&mut self, e: String, a: Option<AppKind>) {
        self.predefinite.retain(|p| p.0 != e);
        if let Some(a) = a {
            self.predefinite.push((e, a));
        }
    }

    /// Il foglio `i` non c'è più: per un po' si può riaprire, se dentro c'è ancora qualcosa.
    fn togli(&mut self, i: usize) {
        let mut w = self.wins.remove(i);
        self.closed = (!matches!(w.app.chiede(), Some(Chiede::Chiudi))).then_some((w, self.now));
    }

    /// Quello che un'app chiede per il suo foglio.
    fn ascolta(&mut self, id: u32) {
        while let Some(c) = self.index(id).filter(|&i| self.wins[i].anim.is_none_or(|a| a.kind != AnimKind::Close)).and_then(|i| self.wins[i].app.chiede()) {
            match c {
                Chiede::Misura(w, h, centra) => self.dai_misura(id, w, h, centra),
                Chiede::Davanti => self.focus_id(id),
                Chiede::Zoom(true) => self.zoom(id),
                Chiede::Zoom(false) => self.minimize(id),
                Chiede::Intero(si) => if self.index(id).is_some_and(|i| self.wins[i].full != si) { self.toggle_full(id) },
                Chiede::Menu(v, x, y) if self.overlay == Overlay::None && self.top_index() == self.index(id) => self.open_context(v, x, y, Some(id)),
                Chiede::Colore(c) if self.overlay == Overlay::None && self.top_index() == self.index(id) => self.colore_apri(id, c),
                Chiede::Menu(..) | Chiede::Colore(_) => {}
                Chiede::Diventa(a, f) => {
                    let gia = f.and_then(|f| self.wins.iter().find(|w| w.id != id && (w.file == Some(f) || w.doc == Some(f)))).map(|w| w.id);
                    if let Some(altro) = gia {
                        self.leva(id);
                        return self.focus_id(altro);
                    }
                    if let Some(f) = f {
                        let ora = self.now_min();
                        self.fs.touch_recent(f, ora);
                    }
                    if let Some(i) = self.index(id) {
                        (self.wins[i].app, self.wins[i].file) = (a, f);
                        self.autosave(id);
                        self.scene_ok = false;
                    }
                }
                Chiede::Chiudi => self.leva(id),
                Chiede::Apri(a) => {
                    let id = self.foglio(a, None);
                    self.ascolta(id);
                }
            }
        }
    }

    /// Dà al contenuto del foglio la misura detta, fin dove ci sta. Se la misura la decide la forma, resta quella.
    fn dai_misura(&mut self, id: u32, w: i32, h: i32, centra: bool) {
        let Some(i) = self.index(id).filter(|&i| !self.forma.fissa() && !self.wins[i].full) else { return };
        let (wk, f) = (self.work(), self.wins[i].frame);
        let (w, h) = (w.min(wk.w), (h + self.testa_h(i) + self.foot_h(i)).min(wk.h));
        let (x, y) = if centra { (f.cx() - w / 2, f.cy() - h / 2) } else { (f.x, f.y) };
        self.wins[i].frame = Rect::new(x.min(wk.r() - w).max(wk.x), y.min(wk.b() - h).max(wk.y), w, h);
        (self.wins[i].saved, self.scene_ok) = (None, false);
    }

    pub fn close(&mut self, id: u32) {
        if self.index(id).is_some_and(|i| !self.wins[i].app.chiudi()) {
            return;
        }
        self.seal_on_close(id);
        // Una scheda se ne va senza rimpicciolirsi: al suo posto c'è già l'altra.
        let scheda = self.index(id).is_some_and(|i| self.wins[i].stack != 0);
        if scheda {
            self.ricorda_scheda(id);
        }
        self.unstack(id);
        if let Some(i) = self.index(id) {
            if self.cfg.anim_ms > 0 && !scheda {
                self.wins[i].anim = Some(WinAnim { kind: AnimKind::Close, t0: self.now, icon: Rect::default() });
            } else {
                self.togli(i);
            }
            self.mru.retain(|&x| x != id);
            self.scene_ok = false;
        }
    }

    /// Termina: chiude subito il foglio, senza animazione e senza «Annulla». Di un programma ospitato, tutti i suoi.
    pub fn terminate(&mut self, id: u32) {
        let k = self.index(id).map(|i| self.wins[i].app.kind());
        for w in self.wins.iter().filter(|w| w.id == id || matches!(k, Some(AppKind::Pkg(_))) && Some(w.app.kind()) == k).map(|w| w.id).collect::<Vec<_>>() {
            self.leva(w);
        }
    }

    fn leva(&mut self, id: u32) {
        self.unstack(id);
        if let Some(i) = self.index(id) {
            self.wins.remove(i);
            self.mru.retain(|&x| x != id);
            self.scene_ok = false;
        }
    }

    /// Riga `i` del menu aperto, per le prove.
    pub fn menu_rect_of(&mut self, i: usize) -> Rect {
        self.menu_rows().into_iter().find(|t| t.1 == i).map_or(Rect::default(), |t| t.0)
    }

    /// Isola dell'app: le parti (rettangolo, nome) come sono disegnate ora, per le prove.
    pub fn isola_view(&mut self) -> Vec<(Rect, String)> {
        let menus = self.app_menus();
        self.measure(|d, p| d.bar_items(p)).into_iter().filter(|e| e.1 < FRECCIA).map(|(r, k)| (r, if k == 1 { String::new() } else { crate::lang::tr(menus[k].0).to_string() })).collect()
    }

    /// La freccia dell'isola dell'app (› o ‹), per le prove.
    pub fn freccia_isola(&mut self) -> Rect {
        self.measure(|d, p| d.bar_items(p)).into_iter().find(|e| e.1 == FRECCIA).map_or(Rect::default(), |e| e.0)
    }

    /// Le tre isole in basso, i pallini dei tavoli e la carta delle anteprime con le voci, per le prove.
    pub fn isole_basso(&self) -> ([Rect; 3], Vec<Rect>, Option<(Rect, Vec<(u32, Rect)>)>) {
        (self.horizon_isole().1, self.pallini_tavoli().into_iter().map(|p| p.1).collect(), self.anteprime())
    }

    /// Le tre isole (app, ora, stato) come sono disegnate ora, per le prove.
    pub fn isole(&mut self) -> [Rect; 3] {
        self.measure(|d, p| {
            let items = d.bar_items_ex(p, d.isola_e() > 0);
            isole_da(&items, d.freccia_ora(p), &d.status_rects(p))
        })
    }

    /// Isola dello stato: la pillola dei segni e la freccia (vuota se non serve), per le prove.
    pub fn isola_stato(&mut self) -> (Rect, Rect) {
        let st = self.measure(|d, p| d.status_rects(p));
        (st[1], st[5])
    }

    /// Titoli dei biglietti visibili, per le prove.
    pub fn toast_titles(&self) -> Vec<String> {
        self.toasts.iter().map(|t| t.0.title.clone()).collect()
    }

    /// Le ultime cose copiate, la più recente prima.
    pub fn tray(&self) -> &[String] {
        &self.tray
    }

    /// Vassoio degli appunti (Super+V): le ultime cose copiate; una scelta si incolla.
    fn tray_menu(&mut self) {
        let mut v = vec![MenuItem::new("Vassoio degli appunti", "Super V", 0).enabled(false)];
        for (k, t) in self.tray.iter().enumerate() {
            let one: String = t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(48).collect();
            v.push(MenuItem::new(&one, if k == 0 { "Ctrl V" } else { "" }, 940 + k as u16));
        }
        if self.tray.is_empty() {
            v.push(MenuItem::new("Ancora niente: Ctrl C copia", "", 0).enabled(false));
        }
        self.open_context(v, self.w / 2 - 160, self.h / 4, None);
    }

    /// Foglio dei tasti (Super+/): i tasti del sistema; una voce si può anche scegliere.
    fn keys_sheet(&mut self) {
        let v = vec![
            MenuItem::new("Tasti del sistema", "Super /", 0).enabled(false),
            MenuItem::new("Indice", "Super", 7).sym(Sym::Grid),
            MenuItem::new("Tavoli", "Super Tab", 922).sym(Sym::Spaces),
            MenuItem::new("Pannello rapido", "Super A", 930).sym(Sym::Sliders),
            MenuItem::new("Avvisi e calendario", "Super N", 931).sym(Sym::Bell),
            MenuItem::new("Vassoio degli appunti", "Super V", 932).sym(Sym::Paste),
            MenuItem::new("File", "Super E", 933).sym(Sym::Folder),
            MenuItem::new("Orizzonte con le frecce", "Super T", 952).sym(Sym::Keyboard),
            MenuItem::new("Chiudi", "Alt F4", 950).sym(Sym::Close),
            MenuItem::new("Cattura…", "Stamp", 8).sym(Sym::Photo),
            MenuItem::new("Che cos'è?", "Maiusc F1", 939).sym(Sym::Info),
            MenuItem::new("Blocca schermo", "Super L", 3).sym(Sym::Lock),
            MenuItem::new("Sistema", "Ctrl Alt Canc", 936).sym(Sym::Power),
        ];
        self.open_context(v, self.w / 2 - 160, self.h / 4, None);
    }

    /// Ctrl+Alt+Canc: schermata del sistema, che nessuna app riceve o imita (blocca, cambia
    /// persona, termina un foglio, spegni).
    pub fn system_screen(&mut self) {
        let mut v = vec![MenuItem::new("Sistema", "Ctrl Alt Canc", 0).enabled(false), MenuItem::new("Blocca schermo", "Super L", 3).sym(Sym::Lock), MenuItem::new("Cambia persona", "", 6).sym(Sym::User), MenuItem::new("Monitor attività", "Ctrl Maiusc Esc", MONITOR).sym(Sym::Cruscotto), MenuItem::sep()];
        for (k, w) in self.wins.iter().enumerate().take(10) {
            v.push(MenuItem::new(&format!("{} «{}»", crate::lang::tr("Termina"), w.app.title(&self.fs)), "", 970 + k as u16).sym(Sym::Close));
        }
        v.push(MenuItem::sep());
        v.push(MenuItem::new("Sospendi", "", SOSPENDI).sym(Sym::Moon).enabled(self.can_sleep));
        v.push(MenuItem::new("Riavvia", "", 4).sym(Sym::Rotate).enabled(self.power.is_some()));
        v.push(MenuItem::new("Spegni", "", 5).sym(Sym::Power).enabled(self.power.is_some()));
        self.open_context(v, self.w / 2 - 140, self.h / 4, None);
        self.menu_veil = true;
    }

    /// Apre le Impostazioni su un pannello ("dock", "aspetto", "finestre", "scrivanie", "tasti").
    pub fn open_settings(&mut self, pane: &str) {
        let id = self.open(AppKind::Settings, None);
        if let Some(i) = self.index(id) {
            self.wins[i].app.goto(pane);
        }
    }

    /// Le app installate, da aprire.
    fn installate(&self) -> impl Iterator<Item = AppKind> {
        crate::pacchetti::elenco(&self.fs).into_iter().map(AppKind::Pkg)
    }

    /// All'avvio, dal kernel: un'app trovata su disco (nome del file, byte, nel Cestino).
    pub fn carica_app(&mut self, id: &str, len: u64, cestino: bool) -> bool {
        let ok = crate::pacchetti::carica(&mut self.fs, id, len, cestino);
        if ok && !cestino {
            self.ia_completa();
        }
        ok
    }

    /// Applicazioni o Cestino cambiati: Indice, Orizzonte e finestre seguono (`pacchetti`).
    fn segui_app(&mut self) {
        use crate::pacchetti::Cambio;
        self.fs.sola_lettura = !self.acc.user(self.uid).is_some_and(|u| u.admin);
        if self.fs.gen == self.app_gen {
            return;
        }
        let cambi = crate::pacchetti::sync(&mut self.fs);
        if !cambi.is_empty() {
            self.ia_completa();
            self.scene_ok = false;
        }
        for c in cambi {
            match c {
                Cambio::Messa(_) => self.icons.scorda(),
                Cambio::Tolta(n) => {
                    let k = AppKind::Pkg(n);
                    if crate::pacchetti::file_di(&self.fs, n).is_none() {
                        // Chiusa subito, anche se era fra i fogli che si possono riaprire.
                        for id in self.wins.iter().filter(|w| w.app.kind() == k).map(|w| w.id).collect::<Vec<_>>() {
                            self.terminate(id);
                        }
                        self.closed.take_if(|c| c.0.app.kind() == k);
                        self.pinned.retain(|a| *a != k);
                    }
                }
                Cambio::NonSalvata(n) => self.notify(AppKind::Installer, crate::pacchetti::nome(n), "Resta solo finché il computer è acceso: il disco non l'ha salvata."),
            }
        }
        self.app_gen = self.fs.gen;
    }

    pub fn quit(&mut self, k: AppKind) {
        let ids: Vec<u32> = self.wins.iter().filter(|w| w.app.kind() == k).map(|w| w.id).collect();
        for id in ids {
            self.close(id);
        }
    }

    pub fn minimize(&mut self, id: u32) {
        if let Some(i) = self.index(id) {
            self.wins[i].min = true;
            let icon = self.dock_rect_of_window(id);
            self.wins[i].anim = Some(WinAnim { kind: AnimKind::Minimize, t0: self.now, icon });
            self.scene_ok = false;
        }
    }

    pub fn toggle_full(&mut self, id: u32) {
        if let Some(i) = self.index(id).filter(|&i| self.wins[i].full || !self.wins[i].app.rigida()) {
            let full_space = self.cfg.full_space;
            // Con le isole sempre visibili il foglio comincia sotto la barra (i comandi sono lì).
            let top = if self.menu_alto() && self.cfg.barra_full && self.cfg.bar != Bar::TopAuto && !self.wins[i].app.bare() { self.th.bar_h } else { 0 };
            let full = Rect::new(0, top, self.w, self.h - top);
            let da = self.wins[i].frame;
            let w = &mut self.wins[i];
            if w.full {
                w.full = false;
                if let Some(s) = w.saved.take() {
                    w.frame = s;
                }
                // Torna sulla scrivania d'origine (Mac).
                if let Some(h) = w.home_space.take() {
                    let to = h.min(self.spaces - 1);
                    w.space = to;
                    self.go_space(to);
                }
            } else if full_space {
                if w.saved.is_none() {
                    w.saved = Some(w.frame);
                }
                w.full = true;
                w.frame = full;
                let home = w.space;
                w.home_space = Some(home);
                // Nuova scrivania subito dopo quella d'origine.
                let ns = home + 1;
                for o in self.wins.iter_mut() {
                    if o.space >= ns {
                        o.space += 1;
                    }
                }
                self.spaces += 1;
                self.wins[i].space = ns;
                self.go_space(ns);
            } else {
                if w.saved.is_none() {
                    w.saved = Some(w.frame);
                }
                w.full = true;
                w.frame = full;
            }
            // Una volta, entrando: come uscire (un'app a schermo intero può imitare tutto il resto).
            self.full_hint = (self.wins[i].full && (!self.bare(i) || matches!(self.wins[i].app.kind(), AppKind::Pkg(_))) && !self.forma.fissa()).then_some(self.now);
            if self.forma.fissa() {
                self.fit_forma();
            }
            self.scivola(i, da);
            self.scene_ok = false;
        }
    }

    /// La cornice è cambiata da `da`: il foglio ci arriva scivolando. Sullo scorrimento tra Tavoli no,
    /// si muove già lui.
    fn scivola(&mut self, i: usize, da: Rect) {
        if self.cfg.anim_ms > 0 && !self.forma.fissa() && self.space_anim.is_none() && self.wins[i].frame != da {
            self.wins[i].anim = Some(WinAnim { kind: AnimKind::Posa, t0: self.now, icon: da });
        }
    }

    /// Zoom: riempie l'area utile o torna alla cornice salvata.
    pub fn zoom(&mut self, id: u32) {
        if self.forma.fissa() {
            return self.fit_forma();
        }
        if self.index(id).is_some_and(|i| self.wins[i].app.rigida()) {
            return;
        }
        let wk = self.work().inset(4);
        if let Some(i) = self.index(id) {
            let w = &mut self.wins[i];
            let da = w.frame;
            if let Some(s) = w.saved.take() {
                w.frame = s;
                w.full = false;
            } else {
                w.saved = Some(w.frame);
                w.frame = wk;
            }
            self.scivola(i, da);
            self.scene_ok = false;
        }
    }

    /// Affianca: 0 = metà sinistra, 1 = metà destra, 2 = tutto.
    pub fn tile(&mut self, id: u32, side: u8) {
        if !matches!(self.forma, Forma::Scrivania | Forma::Tablet) {
            return;
        }
        let wk = self.work().inset(4);
        let r = match side {
            0 => Rect::new(wk.x, wk.y, wk.w / 2 - 2, wk.h),
            1 => Rect::new(wk.x + wk.w / 2 + 2, wk.y, wk.w / 2 - 2, wk.h),
            _ => wk,
        };
        if let Some(i) = self.index(id) {
            let w = &mut self.wins[i];
            let da = w.frame;
            if w.saved.is_none() {
                w.saved = Some(da);
            }
            w.frame = r;
            self.scivola(i, da);
            self.scene_ok = false;
        }
    }

    pub fn go_space(&mut self, s: usize) {
        // Scrivanie dinamiche: a destra dell'ultima occupata se ne apre una nuova.
        if self.cfg.dynamic_spaces && s == self.spaces && self.wins.iter().any(|w| w.space == self.space) {
            self.spaces += 1;
        }
        if s >= self.spaces || s == self.space {
            return;
        }
        if self.cfg.anim_ms > 0 {
            self.space_anim = Some((self.space, self.now));
        }
        self.space = s;
        self.scene_ok = false;
    }

    /// Scrivanie dinamiche (GNOME): chiude quelle vuote e ne tiene una vuota in fondo.
    /// Una scrivania a schermo intero vuota (finestra chiusa) sparisce anche senza dinamiche.
    pub fn normalize_spaces(&mut self) {
        let n = self.spaces;
        // La prima scrivania e quelle d'origine delle finestre a schermo intero restano.
        let used: Vec<bool> = (0..n).map(|s| s == 0 || self.wins.iter().any(|w| w.space == s || w.home_space == Some(s))).collect();
        let keep: Vec<bool> = (0..n)
            .map(|s| {
                if used[s] || s == self.space && !self.cfg.dynamic_spaces {
                    return true;
                }
                if !self.cfg.dynamic_spaces {
                    return s < self.cfg.spaces;
                }
                s == self.space && s + 1 == n
            })
            .collect();
        let mut map = vec![0usize; n];
        let mut k = 0;
        for s in 0..n {
            map[s] = k;
            if keep[s] {
                k += 1;
            }
        }
        let mut count = k.max(1);
        if self.cfg.dynamic_spaces {
            // Sempre una vuota in fondo.
            let last_used = (0..count).any(|s| self.wins.iter().any(|w| map[w.space] == s && s + 1 == count && keep[w.space]));
            if last_used || count == 0 {
                count += 1;
            }
        }
        if count == n && keep.iter().all(|&x| x) {
            return;
        }
        for w in self.wins.iter_mut() {
            w.space = map[w.space].min(count - 1);
        }
        let names = core::mem::take(&mut self.space_names);
        self.space_names = names.into_iter().enumerate().filter(|&(s, _)| s < n && keep[s]).map(|(_, x)| x).collect();
        self.space = map[self.space.min(n - 1)].min(count - 1);
        self.spaces = count;
        self.scene_ok = false;
    }

    /// Nome di un tavolo («Tavolo N» se non ne ha uno).
    pub fn space_name(&self, i: usize) -> String {
        match self.space_names.get(i) {
            Some(n) if !n.is_empty() => n.clone(),
            _ => format!("{} {}", crate::lang::tr("Tavolo"), i + 1),
        }
    }

    pub fn rename_space(&mut self, i: usize, name: &str) {
        if self.space_names.len() <= i {
            self.space_names.resize(i + 1, String::new());
        }
        self.space_names[i] = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
        self.scene_ok = false;
    }

    /// Tavoli da salvare (`~/Library/Tables`): quanti, nomi, fogli aperti (app, file, posto, tavolo)
    /// e le scelte delle Impostazioni diverse da quelle di partenza.
    pub fn tables_text(&self) -> String {
        let mut t = format!("tavoli {} {}\n", self.spaces, self.space);
        for (i, n) in self.space_names.iter().enumerate().filter(|(i, n)| !n.is_empty() && *i < self.spaces) {
            t += &format!("nome {} {}\n", i, n);
        }
        for w in self.wins.iter().filter(|w| !matches!(w.anim, Some(WinAnim { kind: AnimKind::Close, .. }))) {
            let Some(k) = ALL_APPS.iter().position(|&a| a == w.app.kind() && !matches!(a, AppKind::Server | AppKind::Disks | AppKind::Studio)) else { continue };
            let f = w.saved.filter(|_| w.full || self.forma.fissa()).unwrap_or(w.frame);
            // Senza documento: lo stato dell'app dopo «@» (la pagina del Browser), o «-».
            let path = match w.app.qui().or(w.file).filter(|&f| self.fs.exists(f)) {
                Some(f) => self.fs.path(f),
                None => w.app.keep().map_or("-".into(), |k| format!("@{k}")),
            };
            // Posato e fascicolo nello stesso numero (chi legge solo «posato» vede fogli posati).
            // Il posto fra le schede sta nei bit 21-28.
            let ord = if w.stack == 0 { 0 } else { self.wins.iter().filter(|x| x.stack == w.stack && x.ord < w.ord).count().min(255) as u32 };
            t += &format!("foglio {} {} {} {} {} {} {} {}\n", w.home_space.unwrap_or(w.space), k, f.x, f.y, f.w, f.h, w.min as u32 | (w.stack & 0xF_FFFF) << 1 | ord << 21 | if w.fissa { FISSA_BIT as u32 } else { 0 }, path);
            t += &self.divisa_testo(w);
        }
        let memo: String = self.memo.lines().map(|l| format!("memo {l}\n")).collect();
        let alarms: String = self.alarms.iter().filter_map(|a| Some(format!("avviso {} {} {}\n", ALL_APPS.iter().position(|&k| k == a.0)?, a.1, a.2))).collect();
        let apri: String = self.predefinite.iter().filter_map(|(e, a)| Some(match a {
            AppKind::Pkg(n) => format!("apri {e} {}\n", crate::pacchetti::chiave(*n)),
            a => format!("apri {e} {}\n", ALL_APPS.iter().position(|k| k == a)?),
        })).collect();
        let sfondo = self.sfondo.filter(|&f| self.fs.exists(f)).map_or(String::new(), |f| format!("sfondo {}\n", self.fs.path(f)));
        let barra: String = self.nascosti.iter().filter_map(|(a, id)| Some(format!("barra {} {id}\n", ALL_APPS.iter().position(|k| k == a)?))).collect();
        let barra = barra + &self.ricerche.iter().filter_map(|(a, t)| Some(format!("ricerca {} {t}\n", ALL_APPS.iter().position(|k| k == a)?))).collect::<String>();
        let barra = barra + &self.sotto_app.iter().filter_map(|(a, n)| Some(format!("sotto {} {n}\n", ALL_APPS.iter().position(|k| k == a)?))).collect::<String>();
        let barra = barra + &self.titoli.iter().filter_map(|(a, v)| Some(format!("titolo {}{}\n", ALL_APPS.iter().position(|k| k == a)?, v.iter().map(|i| format!(" {i}")).collect::<String>()))).collect::<String>();
        let fisse = if self.pinned == FISSE { String::new() } else { format!("fisse{}\n", self.pinned.iter().map(|&a| format!(" {}", indice::segno(a))).collect::<String>()) };
        let posti: String = self.posti.iter().map(|(a, v)| format!("posti {} {} {} {}\n", indice::segno(*a), v[0], v[1], v[2])).collect();
        let luci = if self.luci == AL_BUIO { String::new() } else { format!("luce{}\n", self.luci.iter().map(|&(a, s)| format!(" {}{}", if s { '-' } else { '+' }, indice::segno(a))).collect::<String>()) };
        let ora = (self.media.volume, self.media.muto, self.brightness, self.focus_mode as i32);
        let livelli = if ora == LIVELLI { String::new() } else { format!("livelli {} {} {} {}\n", ora.0, ora.1, ora.2, ora.3) };
        t + &livelli + &luci + &barra + &posti + &fisse + &self.ia_testo() + &self.used_text() + &memo + &alarms + &apri + &sfondo + &self.cfg.text(&self.cfg_def)
    }

    /// Tavoli e scelte dell'utente che entra: prendono il posto della sessione di prima (vuoto = da capo).
    /// I fogli con un file sparito si saltano.
    pub fn load_tables(&mut self, text: &str) {
        let was = core::mem::replace(&mut self.cfg, self.cfg_def);
        self.cfg.read(text);
        let v: Vec<i32> = text.lines().find_map(|l| l.strip_prefix("livelli ")).map_or_else(Vec::new, |r| r.split(' ').filter_map(|n| n.parse().ok()).collect());
        let (volume, muto, luce, zitto) = match v[..] {
            [a, b, c, d] => (a.clamp(0, 1000), b.clamp(0, 1000), c.clamp(LUCE_MIN, 1000), d),
            _ => LIVELLI,
        };
        (self.media.volume, self.media.muto, self.brightness, self.focus_mode) = (volume, muto, luce, zitto != 0);
        if self.cfg != was {
            self.restyle(); // tema nuovo e sfondo da rifare: solo se le scelte cambiano
        }
        self.wins.clear();
        self.closed = None;
        self.mru.clear();
        self.space_names.clear();
        self.memo.clear();
        self.alarms.clear();
        self.predefinite.clear();
        self.nascosti.clear();
        self.ricerche.clear();
        self.luci = AL_BUIO.into();
        self.titoli.clear();
        self.sotto_app.clear();
        self.posti.clear();
        self.ia_leggi(text);
        self.pinned = FISSE.into();
        let sfondo = self.sfondo.take();
        self.spaces = self.cfg.spaces.max(1);
        self.space = 0;
        self.load_used(None);
        let mut back = 0;
        let mut ultimo = None;
        let wk = self.work();
        for l in text.lines() {
            if let Some(r) = l.strip_prefix("tavoli ") {
                let v: Vec<usize> = r.split(' ').filter_map(|x| x.parse().ok()).collect();
                if let [n, cur, ..] = v[..] {
                    self.spaces = n.clamp(1, 9);
                    back = cur;
                }
            } else if let Some((i, n)) = l.strip_prefix("nome ").and_then(|r| r.split_once(' ')) {
                if let Some(i) = i.parse::<usize>().ok().filter(|&i| i < self.spaces) {
                    self.rename_space(i, n);
                }
            } else if let Some(r) = l.strip_prefix("fisse") {
                let v = self.ia_app();
                self.pinned = r.split(' ').filter_map(|n| v.iter().copied().find(|&a| indice::segno(a) == n)).collect();
            } else if let Some(r) = l.strip_prefix("luce") {
                let v = self.ia_app();
                self.luci = r.split(' ').filter_map(|n| v.iter().copied().find(|&a| n.get(1..) == Some(&*indice::segno(a))).map(|a| (a, n.starts_with('-')))).collect();
            } else if let Some(r) = l.strip_prefix("usato ") {
                self.load_used(Some(r));
            } else if let Some(r) = l.strip_prefix("memo ") {
                self.memo += r;
                self.memo.push('\n');
            } else if let Some(r) = l.strip_prefix("sfondo ") {
                self.sfondo = self.fs.resolve(crate::fs::ROOT, r);
            } else if let Some((e, k)) = l.strip_prefix("apri ").and_then(|r| r.rsplit_once(' ')) {
                let a = k.parse::<usize>().map_or_else(|_| crate::pacchetti::con_chiave(&self.fs, k).map(AppKind::Pkg), |k| ALL_APPS.get(k).copied());
                if a.is_some() {
                    self.predefinita(e.into(), a);
                }
            } else if let Some((a, v)) = l.strip_prefix("posti ").and_then(|r| r.split_once(' ')) {
                let mut v = v.split(' ').map(|n| n.parse().unwrap_or(0));
                if let Some(&a) = self.ia_app().iter().find(|&&k| indice::segno(k) == a) {
                    self.posti.push((a, [0; 3].map(|_| v.next().unwrap_or(0))));
                }
            } else if let Some((k, n)) = l.strip_prefix("sotto ").and_then(|r| r.split_once(' ')) {
                if let (Some(&a), Ok(n)) = (k.parse::<usize>().ok().and_then(|k| ALL_APPS.get(k)), n.trim().parse::<u8>()) {
                    self.sotto_app.push((a, n.min(2)));
                }
            } else if let Some((k, t)) = l.strip_prefix("ricerca ").and_then(|r| r.split_once(' ')) {
                if let Some(&a) = k.parse::<usize>().ok().and_then(|k| ALL_APPS.get(k)) {
                    self.ricerche.push((a, format!("{} ", t.trim_end())));
                }
            } else if let Some(r) = l.strip_prefix("titolo ") {
                let mut v = r.split(' ').filter_map(|n| n.parse::<u16>().ok());
                if let Some(&a) = v.next().and_then(|k| ALL_APPS.get(k as usize)) {
                    self.titoli.push((a, v.collect()));
                }
            } else if let Some((k, id)) = l.strip_prefix("barra ").and_then(|r| r.split_once(' ')) {
                if let (Some(&a), Ok(id)) = (k.parse::<usize>().ok().and_then(|k| ALL_APPS.get(k)), id.trim().parse::<u16>()) {
                    self.nascosti.push((a, id));
                }
            } else if let Some(r) = l.strip_prefix("avviso ") {
                let mut it = r.splitn(3, ' ');
                if let (Some(&k), Some(t), Some(s)) = (it.next().and_then(|k| ALL_APPS.get(k.parse::<usize>().ok()?)), it.next().and_then(|t| t.parse().ok()), it.next()) {
                    self.alarms.push((k, t, s.into()));
                }
            } else if let Some(r) = l.strip_prefix("diviso ") {
                ultimo.take().into_iter().for_each(|id| self.divisa_leggi(id, r));
            } else if let Some(r) = l.strip_prefix("foglio ") {
                ultimo = None;
                let mut it = r.splitn(8, ' ');
                let v: Vec<i32> = it.by_ref().take(7).filter_map(|x| x.parse().ok()).collect();
                let (Some(path), &[sp, k, x, y, w, h, min]) = (it.next(), &v[..]) else { continue };
                let Some(&kind) = ALL_APPS.get(k as usize).filter(|a| !matches!(a, AppKind::Server | AppKind::Disks | AppKind::Studio)) else { continue };
                let keep = path.strip_prefix('@');
                let file = if path == "-" || keep.is_some() { None } else { self.fs.resolve(crate::fs::ROOT, path) };
                if path != "-" && keep.is_none() && file.is_none() {
                    continue;
                }
                self.space = (sp as usize).min(self.spaces - 1);
                let id = self.open(kind, file);
                if let Some(i) = self.index(id) {
                    if let Some(k) = keep {
                        self.wins[i].app.restore(k);
                    }
                    let (w, h) = (w.clamp(200, wk.w), h.clamp(120, wk.h));
                    let r = Rect::new(x.clamp(wk.x, wk.r() - w), y.clamp(wk.y, wk.b() - h), w, h);
                    if self.forma.fissa() { self.wins[i].saved = Some(r) } else { self.wins[i].frame = r }
                    self.wins[i].min = min & 1 != 0;
                    self.wins[i].stack = ((min >> 1) & 0xF_FFFF) as u32;
                    self.wins[i].fissa = min & FISSA_BIT != 0;
                    if self.wins[i].stack != 0 {
                        self.wins[i].ord = ((min >> 21) & 0xFF) as u32;
                    }
                    self.fogli.stacks = self.fogli.stacks.max(self.wins[i].stack);
                    self.wins[i].anim = None;
                    ultimo = Some(id);
                }
            }
        }
        self.space = back.min(self.spaces - 1);
        if self.sfondo != sfondo {
            self.wall = None;
        }
        self.bounce.clear();
        self.tables_saved = self.tables_text();
        self.scene_ok = false;
    }

    /// Tavoli cambiati dall'ultima chiamata: testo da salvare.
    pub fn take_tables_change(&mut self) -> Option<String> {
        let t = self.tables_text();
        if t == self.tables_saved {
            return None;
        }
        self.tables_saved = t.clone();
        Some(t)
    }

    pub fn add_space(&mut self) {
        if self.spaces < 9 {
            self.spaces += 1;
            self.scene_ok = false;
        }
    }

    /// Avvisi a tempo arrivati (sveglie e timer): si vedono anche ad app chiusa, con «Non
    /// disturbare» e se uguali a quello di prima (sveglia rimandata). Quelli di più di dieci minuti
    /// fa (a sistema spento) si lasciano.
    fn ring_alarms(&mut self) {
        let now = self.adesso();
        // Alle 0:00 del Calendario: dura tutto il giorno, non suona e resta nel foglio fino a sera.
        let intero = |a: &(AppKind, u32, String)| a.0 == AppKind::Calendar && a.1 % 86_400 <= 1;
        let passato = |a: &(AppKind, u32, String)| a.1 + if intero(a) { 86_400 } else { 0 } <= now;
        // Calendario: l'ultima cifra dei secondi dice se suona (1 = solo nel Foglio del giorno).
        let muto = |a: &(AppKind, u32, String)| intero(a) || a.0 == AppKind::Calendar && a.1 % 60 == 1;
        if !self.alarms.iter().any(passato) {
            return;
        }
        let (due, rest): (Vec<_>, Vec<_>) = core::mem::take(&mut self.alarms).into_iter().partition(passato);
        self.alarms = rest;
        for (app, _, s) in due.into_iter().filter(|a| !muto(a) && now - a.1 < 600) {
            // Sveglie e timer: suonano finché non si tocca qualcosa, e Orologio viene davanti.
            if app == AppKind::Clock {
                if self.media.playing {
                    self.tono(Tono::Suona); // la musica si mette in pausa
                }
                self.squillo = Some(crate::squillo::Squillo::new(self.now, crate::squillo::TUTTO));
                self.open(app, None);
            }
            let (title, body) = s.split_once(": ").unwrap_or((&s, ""));
            let n = Notif { app, title: title.into(), body: body.into(), at: self.now };
            self.toasts.push((n.clone(), self.now));
            self.notifs.insert(0, n);
            self.notifs.truncate(30);
            self.scene_ok = false;
        }
    }

    /// Secondi di qui dal 2000, come Orologio e gli avvisi a tempo.
    pub fn adesso(&self) -> u32 {
        let t = self.time;
        haiku_orologio::days(t.year as i32, t.month, t.day).max(0) as u32 * 86_400 + t.hour * 3600 + t.min * 60 + t.sec
    }

    /// Cartellini (docs/carta-e-luce.md §4): solo ciò che la persona ha avviato e che finisce entro
    /// 8 ore, per ora i timer di Orologio. Nome e tempo che manca («5 min»; nell'ultimo minuto
    /// «0:42», l'unico che cambia ogni secondo); in cima quello che finisce prima, al massimo 3.
    pub fn cartellini(&self) -> Vec<(String, String)> {
        let now = self.adesso();
        let mut v: Vec<(u32, &str)> = self.alarms.iter().filter(|a| a.0 == AppKind::Clock && a.1 > now && a.1 - now <= 8 * 3600).filter_map(|a| Some((a.1, a.2.strip_prefix("Timer finito: ")?))).collect();
        v.sort();
        v.into_iter()
            .take(3)
            .map(|(t, n)| {
                let (s, m) = (t - now, (t - now).div_ceil(60));
                let left = if s < 60 { format!("0:{s:02}") } else if m < 60 { format!("{m} min") } else { format!("{} h {} min", m / 60, m % 60) };
                (n.into(), left)
            })
            .collect()
    }

    /// Dove pendono `n` cartellini: dalla barra, a destra sotto lo stato (sotto le `spie`).
    pub fn cartellini_rects(&self, n: usize) -> Vec<Rect> {
        let th = &self.th;
        let (w, h) = (th.fs * 11, th.fs_small * 3 / 2 + 6);
        let y = if self.bar_visible() { th.bar_h } else { 0 } + 4 + self.spie().len() as i32 * (h + 4);
        (0..n as i32).map(|i| Rect::new(self.w - w - 6, y + i * (h + 4), w, h)).collect()
    }

    /// Il tempo che manca è cambiato: si ridisegnano solo i cartellini.
    fn rinfresca_cartellini(&mut self) {
        let c = self.cartellini();
        if c != self.cart {
            (self.cart, self.scene_ok) = (c, false);
        }
    }

    fn paint_cartellini(&mut self, p: &mut Painter) {
        let (v, th) = (self.cartellini(), self.th);
        let fs = th.fs_small;
        for (r, (n, left)) in self.cartellini_rects(v.len()).into_iter().zip(&v) {
            p.rrect(r, r.h / 2, th.window);
            p.stroke(r, r.h / 2, 1, th.sep);
            draw_sym(p, &mut self.icons, Sym::Clock, Rect::new(r.x + 8, r.y + (r.h - fs) / 2, fs, fs), th.accent);
            let ty = r.y + (r.h - fs * 5 / 4) / 2;
            let lw = p.text_w_ex(fs, left, crate::text::Face::Ui, Weight::Bold);
            p.text_b(r.r() - 10 - lw, ty, fs, left, th.text);
            p.text_fit(r.x + 14 + fs, ty, fs, n, th.text2, r.w - lw - fs - 30, Weight::Regular);
        }
    }

    /// Appuntamento della carta quieta: alle 9, alle 16 e alle 19 (fuori da Silenzio e dalle ore
    /// quiete) un biglietto solo dice quanti avvisi aspettano; restano tutti in Avvisi (Super+N).
    fn deliver_held(&mut self) {
        let h = self.time.hour as u32;
        let at = self.time.day as u32 * 24 + h;
        if self.held == 0 || !matches!(h, 9 | 16 | 19) || self.appt == at || self.focus_mode || self.cfg.quiet_at(h) {
            return;
        }
        self.appt = at;
        let t = alloc::format!("{} {}", self.held, if self.held == 1 { crate::lang::tr("avviso in attesa") } else { crate::lang::tr("avvisi in attesa") });
        self.held = 0;
        self.toasts.push((Notif { app: AppKind::Settings, title: t, body: crate::lang::tr("Avvisi e calendario · Super N").into(), at: self.now }, self.now));
        self.scene_ok = false;
    }

    /// Cosa direbbe il lettore di schermo ora: la voce di menu indicata (nome, spiegazione, tasto),
    /// la scelta dell'Indice o di Cerca, l'app di Alt+Tab, oppure il foglio davanti.
    pub fn focus_text(&mut self) -> String {
        let tr = crate::lang::tr;
        match self.overlay {
            Overlay::Context | Overlay::Menu(_) => {
                if let Some(t) = self.accanto_voce() {
                    return t;
                }
                let (mx, my) = (self.mx, self.my);
                let Some((d, Some(i))) = self.menu_sotto(mx, my) else { return tr("Menu").into() };
                if let (t, true) = self.ramo(i, d) {
                    return format!("{t}. {}", tr("Menu"));
                }
                let it = &self.menu_items[i];
                let mut t = it.label.trim_end_matches('…').to_string();
                for x in [it.hint(), tr(it.key)] {
                    if !x.is_empty() {
                        t = format!("{t}. {x}");
                    }
                }
                if !it.enabled {
                    t = format!("{t}. {}", tr("Non disponibile"));
                }
                t
            }
            Overlay::Indice => self.ia_parla(),
            Overlay::Launcher => {
                self.indice_items().get(self.search_sel).map_or_else(|| tr("Indice").into(), |h| format!("{}. {}", h.1, h.2))
            }
            Overlay::Switcher => self.switch_apps().get(self.switch_sel).map_or(String::new(), |a| a.name().into()),
            Overlay::Lock => tr("Schermata di blocco. Invio per entrare").into(),
            Overlay::Admin => self.admin_testi().map(|t| tr(&t).to_string()).join(". "),
            Overlay::Control => {
                let t = self.control_nome(self.cfoc);
                if t.is_empty() { tr("Pannello rapido").into() } else { t }
            }
            Overlay::Notifications => match self.notif_rows().get(self.ksel.wrapping_sub(1)) {
                Some(&(a, _)) => self.notifs.iter().find(|n| n.app == a).map_or(String::new(), |n| format!("{}. {}. {}", a.name(), n.title, n.body)),
                None => format!("{}. {}", tr("Avvisi e calendario"), self.ritagli().join(". ")),
            },
            Overlay::Lavori => self.lavori_parla(),
            Overlay::Barra => self.cassetto_parla(),
            Overlay::Colore => self.colore_parla(),
            Overlay::Mission => match self.mission_layout().get(self.ksel.wrapping_sub(1)).and_then(|e| self.index(e.0)) {
                Some(i) => format!("{}, {}", self.wins[i].app.title(&self.fs), self.wins[i].app.kind().name()),
                None => format!("{}. {}", tr("Tavoli"), self.space_name(self.space)),
            },
            _ if self.dock_foc > 0 => match self.dock_layout().0.get(self.dock_foc - 1) {
                Some(&(it, _)) => format!("{}. {}", tr("Orizzonte"), self.dock_nome(it)),
                None => tr("Orizzonte").into(),
            },
            _ => match self.top_index() {
                Some(i) if self.wins[i].cerca => match self.comando_detto() {
                    Some(c) => c,
                    None => format!("{}: {}", tr("Cerca"), self.wins[i].app.cerca().map(|c| c.0.text).unwrap_or_default()),
                },
                Some(i) => match self.wins[i].app.stato().parole() {
                    "" => format!("{}, {}", self.wins[i].app.title(&self.fs), self.wins[i].app.kind().name()),
                    s => format!("{}, {}, {}", self.wins[i].app.title(&self.fs), self.wins[i].app.kind().name(), tr(s)),
                },
                None => match self.desk_sel.filter(|&f| self.fs.exists(f)) {
                    Some(f) => format!("{}, {}", self.fs.display_name(f), self.fs.node(f).type_name()),
                    None => format!("{}. {}", tr("Scrivania"), self.space_name(self.space)),
                },
            },
        }
    }

    /// Ritagli del Foglio del giorno: prossima sveglia o timer, cosa suona, avvisi in attesa.
    pub fn ritagli(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Some((_, t, txt)) = self.alarms.iter().min_by_key(|a| a.1) {
            let m = t % 86_400 / 60;
            let what = txt.split(": ").next().unwrap_or(txt);
            v.push(if m == 0 { what.into() } else { format!("{:02}:{:02} {}", m / 60, m % 60, what) });
        }
        if self.media.playing && !self.media.title.is_empty() {
            v.push(format!("{}: {}", crate::lang::tr("Suona"), self.media.title));
        }
        if self.held > 0 {
            v.push(format!("{} {}", self.held, crate::lang::tr(if self.held == 1 { "avviso in attesa" } else { "avvisi in attesa" })));
        }
        if v.is_empty() {
            v.push(crate::lang::tr("Niente in programma").into());
        }
        v
    }

    /// Scrive un passo nel diario della scrivania (al massimo 30).
    fn segna(&mut self, p: Passo, label: &'static str) {
        if self.diario.len() >= 30 {
            self.diario.remove(0);
        }
        self.diario.push((p, label));
        self.avviso = None;
    }

    /// La prima volta chiede; il tasto del biglietto, o lo stesso comando ripetuto, lo fa.
    /// `v` vuoto = svuotare il Cestino.
    fn chiedi_svuota(&mut self, v: Vec<Id>) {
        if v.is_empty() && self.fs.trash_items().is_empty() {
            return;
        }
        if self.svuota.as_ref().is_some_and(|s| s.1 == v) {
            self.svuota = None;
            let n = if v.is_empty() { self.fs.empty_trash() } else { v.into_iter().filter(|&f| self.elimina(f)).count() };
            let t = if n == 1 { "1 elemento eliminato".into() } else { format!("{} elementi eliminati", n) };
            self.notify(AppKind::Files, "Eliminati per sempre", &t);
        } else {
            self.svuota = Some((self.now, v));
        }
        self.scene_ok = false;
    }

    /// Passa dal Cestino, così valgono gli stessi divieti (file di sistema, app).
    fn elimina(&mut self, f: Id) -> bool {
        if self.fs.exists(f) && self.fs.si_scrive(f) {
            return self.fs.togli(f).map_err(|e| self.notify(AppKind::Files, "Non eliminato", e)).is_ok();
        }
        let via = self.fs.exists(f) && (self.fs.nel_cestino(f) || self.fs.trash_it(f).is_ok()) && self.fs.bloccato(f).is_none();
        if via {
            self.fs.remove(f);
        }
        via
    }

    /// Ctrl+Z sulla scrivania: torna indietro di un passo del diario e lo dice con un biglietto.
    pub fn annulla_diario(&mut self) {
        let Some((p, l)) = self.diario.pop() else { return };
        self.avviso = None;
        match p {
            Passo::Cestino(v) => v.into_iter().filter(|&f| self.fs.exists(f)).collect::<Vec<_>>().into_iter().for_each(|f| self.fs.restore(f)),
            Passo::Spostati(v) => v.into_iter().for_each(|(f, da)| {
                if self.fs.exists(f) && self.fs.exists(da) {
                    let _ = self.fs.move_to(f, da);
                }
            }),
            Passo::Nuovo(f) if self.fs.exists(f) => {
                let _ = self.fs.trash_it(f);
            }
            Passo::Nuovi(v) => v.into_iter().for_each(|f| {
                if self.fs.exists(f) {
                    let _ = self.fs.trash_it(f);
                }
            }),
            Passo::Scelte(c, q) => {
                (self.cfg, self.focus_mode) = (c, q);
                self.restyle();
            }
            _ => {}
        }
        let t = format!("{} «{}»", crate::lang::tr("Annullato"), crate::lang::tr(l));
        self.toasts.push((Notif { app: AppKind::Settings, title: t, body: String::new(), at: self.now }, self.now));
        self.scene_ok = false;
    }

    /// Quanti biglietti ci sono sullo schermo.
    pub fn biglietti(&self) -> usize {
        self.toasts.len()
    }

    pub fn notify(&mut self, app: AppKind, title: &str, body: &str) {
        // Lo stesso avviso di fila (un disco che non risponde a ogni salvataggio) si mostra una volta.
        if self.notifs.first().is_some_and(|o| o.app == app && o.title == title && o.body == body) {
            return;
        }
        let n = Notif { app, title: title.into(), body: body.into(), at: self.now };
        // Carta quieta (docs/carta-e-luce.md §4): le persone e le risposte ai gesti (File,
        // Impostazioni) e un disco che si rompe subito con un biglietto; il resto aspetta l'appuntamento. Una raffica (3 in un
        // minuto) fa tacere la fonte per 2 minuti. Silenzio trattiene e non cancella mai.
        let subito = SUBITO.iter().position(|&a| a == app).is_some_and(|i| self.cfg.muti & 1 << i == 0);
        let now = self.now;
        self.burst.retain(|b| now.wrapping_sub(b.1) < if b.2 >= 3 { 180_000 } else { 60_000 });
        let raffica = match self.burst.iter_mut().find(|b| b.0 == app) {
            Some(b) => {
                b.2 = b.2.saturating_add(1);
                b.2 > 3
            }
            None => {
                self.burst.push((app, now, 1));
                false
            }
        };
        if self.focus_mode || self.cfg.quiet_at(self.time.hour as u32) || !subito {
            self.held += 1;
        } else if !raffica {
            self.toasts.push((n.clone(), self.now));
        }
        self.notifs.insert(0, n);
        self.notifs.truncate(30);
        self.scene_ok = false;
    }

    /// Indice (tasto Super da solo, voce del menu di sistema): apre o chiude l'elenco delle app.
    fn indice(&mut self) {
        self.show_overlay(if self.cfg.launcher_menu || !self.indice_ci_sta() { Overlay::Launcher } else { Overlay::Indice });
    }

    fn show_overlay(&mut self, o: Overlay) {
        self.space_edit = None;
        if o != Overlay::Mission || self.overlay == Overlay::Mission {
            self.expose = None;
        }
        self.overlay = if self.overlay == o { Overlay::None } else { o };
        self.overlay_t0 = self.now;
        (self.cfoc, self.ksel, self.dock_foc) = (0, 0, 0);
        if self.overlay == Overlay::Notifications {
            (self.foglio_mese, self.foglio_giorno) = (0, None);
            self.held = 0; // visti: l'appuntamento non ha più niente da dire
        }
        if matches!(self.overlay, Overlay::Indice | Overlay::Launcher | Overlay::Mission) {
            self.query.set("");
            self.search_sel = 0;
            self.ia_apri();
        }
        if self.overlay == Overlay::Launcher && self.forma == Forma::Tastierino {
            (self.tm_dentro, self.search_sel) = (false, 0);
        } else if self.overlay == Overlay::Launcher {
            // Prima il documento: l'Indice si apre sui Recenti, o sulle App se non ce ne sono.
            self.launcher_cat = if self.fs.recents.is_empty() { 2 } else { 0 };
        }
        if self.overlay == Overlay::Switcher {
            self.switch_sel = 1;
        }
        self.ia_gira();
        self.scene_ok = false;
    }

    /// «Sospendi» e coperchio chiuso: si salva e si blocca subito, poi il kernel prende la richiesta
    /// quando tutto è su disco. Se lo schermo non tornasse, non si perde niente.
    pub fn ask_sleep(&mut self) {
        if self.can_sleep {
            self.lock();
            self.sleep = true;
        }
    }

    /// La richiesta di sospensione, una volta sola.
    pub fn take_sleep(&mut self) -> bool {
        core::mem::take(&mut self.sleep)
    }

    /// I file di casa cambiati vanno su disco (`custodia`).
    pub fn custodisci(&mut self) {
        if let Err(n) = crate::custodia::custodisci(&mut self.fs) {
            self.notify(AppKind::Files, "File non salvato su disco", &n);
        }
    }

    /// Toglie dagli appunti la password copiata, se è ancora lì.
    fn scorda_segreto(&mut self) {
        if self.segreto.take().is_some_and(|s| s.0 == self.clip) {
            self.clip.clear();
        }
    }

    pub fn lock(&mut self) {
        self.scorda_segreto();
        for w in self.wins.iter_mut().filter(|w| w.app.kind() == AppKind::Passwords) {
            w.app.go("chiudi");
        }
        self.save_all();
        self.custodisci();
        self.overlay = Overlay::Lock;
        self.suonava = self.media.playing;
        self.reset_pw = None;
        // Bloccare lo schermo chiude anche la conferma dell'amministratore.
        self.admin_until = None;
        self.query.set("");
        self.lock_msg = "";
        self.scene_ok = false;
    }

    /// Casualità per il sale della prossima password (dal kernel: RDRAND).
    pub fn set_entropy(&mut self, salt: [u8; 16]) {
        self.salt = salt;
    }

    /// Utenti letti da `/Library/Accounts`. Falso se il testo è rovinato (restano quelli di prima).
    pub fn load_accounts(&mut self, text: &str) -> bool {
        let Ok(a) = Accounts::decode(text) else { return false };
        self.acc = a;
        self.acc_loaded = true;
        self.acc_dirty = false;
        self.uid = self.acc.first_admin();
        self.login_sel = 0;
        true
    }

    /// Utenti cambiati dall'ultima chiamata: testo da salvare in `/Library/Accounts`.
    pub fn take_accounts_change(&mut self) -> Option<String> {
        core::mem::take(&mut self.acc_dirty).then(|| self.acc.encode())
    }

    /// Vecchia password della schermata di blocco (`/sistema/password`): se gli utenti non sono
    /// ancora in `/Library/Accounts`, passa al primo amministratore senza password.
    pub fn load_password(&mut self, enc: &str) -> bool {
        let Some(h) = haiku_setup::password::Hash::decode(enc) else { return false };
        if let Some(uid) = self.acc.users().iter().find(|u| u.admin && !u.has_password()).map(|u| u.uid).filter(|_| !self.acc_loaded) {
            let _ = self.acc.set_hash(uid, Some(h));
            self.acc_dirty = true;
        }
        true
    }

    /// L'utente della sessione ha una password.
    pub fn has_password(&self) -> bool {
        self.acc.user(self.uid).is_some_and(|u| u.has_password())
    }

    /// Imposta o toglie la password dell'utente della sessione, anche sulla sua casa cifrata.
    /// Falso se la casa resta chiusa con la password di prima. Per i test: `cost` basso.
    pub fn set_password_with(&mut self, pw: Option<&str>, cost: u32) -> bool {
        let pw = pw.unwrap_or("");
        let _ = self.acc.set_password_with(self.uid, pw, &self.salt, cost);
        // Un sale non si riusa: il prossimo deriva da questo (il kernel ne darà uno nuovo).
        for (i, b) in self.salt.iter_mut().enumerate() {
            *b = b.wrapping_mul(31).wrapping_add(i as u8 + 1);
        }
        self.acc_dirty = true;
        let name = self.user_name();
        match self.home_op(&name, HomeOp::Password(pw)) {
            Home::Refused => return false,
            Home::Recovery(k) => {
                self.recovery = k;
                self.overlay = Overlay::Lock;
            }
            Home::Opened => {}
        }
        true
    }

    /// Nome dell'utente della sessione.
    pub fn user_name(&self) -> String {
        self.acc.user(self.uid).map(|u| u.name.clone()).unwrap_or_default()
    }

    /// Amministratori attivi (uid).
    fn admins(&self) -> Vec<Uid> {
        self.acc.users().iter().filter(|u| u.admin && !u.disabled).map(|u| u.uid).collect()
    }

    /// L'utente della sessione è un amministratore confermato da meno di 5 minuti, o senza
    /// password (non c'è niente da confermare).
    pub fn admin_ok(&self) -> bool {
        let fresh = self.admin_until.is_some_and(|t| t.wrapping_sub(self.now) as i32 > 0);
        self.acc.user(self.uid).is_some_and(|u| u.admin && (fresh || !u.has_password()))
    }

    /// `Req::Unlock` vuole la password di chi è entrato; per installare un'app, se non è un
    /// amministratore, quella di un amministratore.
    fn unlock_mia(&self) -> bool {
        self.unlock_for.is_some_and(|k| !matches!(k, AppKind::Installer | AppKind::Terminal) || self.acc.user(self.uid).is_some_and(|u| u.admin))
    }

    /// Password giusta: chi l'aveva chiesta va avanti.
    fn sblocca(&mut self) {
        self.overlay = Overlay::None;
        self.lock_msg = "";
        let k = self.unlock_for.take();
        if let Some(i) = self.wins.iter().rposition(|w| Some(w.app.kind()) == k) {
            self.wins[i].app.go("sblocca");
        }
    }

    fn admin_key(&mut self, k: Key, m: Mods) {
        let admins = self.admins();
        match k {
            Key::Esc => {
                self.overlay = Overlay::None;
                self.admin_for = None;
                self.unlock_for = None;
                self.query.set("");
            }
            Key::Tab if admins.len() > 1 && !self.unlock_mia() => {
                self.admin_sel = (self.admin_sel + 1) % admins.len();
                self.query.set("");
                self.lock_msg = "";
            }
            Key::Enter if self.unlock_mia() => {
                let pw = self.query.text.clone();
                self.query.set("");
                let name = self.acc.user(self.uid).map(|u| u.name.clone()).unwrap_or_default();
                match self.acc.login(&name, &pw, self.now) {
                    Ok(_) => self.sblocca(),
                    Err(haiku_accounts::Error::Wait(_)) => self.lock_msg = "Troppi tentativi: attendi",
                    Err(_) => self.lock_msg = "Password errata",
                }
            }
            Key::Enter => {
                let uid = admins.get(self.admin_sel).copied().unwrap_or(0);
                let pw = self.query.text.clone();
                self.query.set("");
                match self.acc.confirm_admin(uid, &pw, self.now) {
                    // Vale solo per questa installazione.
                    Ok(_) if self.unlock_for.is_some() => self.sblocca(),
                    Ok(until) => {
                        // Per 5 minuti solo se conferma l'utente della sessione; un altro
                        // amministratore autorizza solo questa volta.
                        if uid == self.uid {
                            self.admin_until = Some(until);
                        }
                        self.overlay = Overlay::None;
                        self.lock_msg = "";
                        if let Some(app) = self.admin_for.take() {
                            self.admin_pass = true;
                            self.open(app, None);
                        }
                    }
                    Err(haiku_accounts::Error::Wait(_)) => self.lock_msg = "Troppi tentativi: attendi",
                    Err(_) => self.lock_msg = "Password errata",
                }
            }
            _ => {
                self.query.key(k, m);
            }
        }
    }

    /// Titolo, perché e di chi è la password: per il riquadro e per il lettore di schermo.
    fn admin_testi(&self) -> [String; 3] {
        let admins = self.admins();
        let (mine, inst) = (self.unlock_mia(), matches!(self.unlock_for, Some(AppKind::Installer | AppKind::Terminal)));
        let uid = if mine { Some(self.uid) } else { admins.get(self.admin_sel).copied() };
        let name = uid.and_then(|u| self.acc.user(u)).map_or(String::new(), |u| u.name.clone());
        let keys = self.unlock_for == Some(AppKind::Passwords);
        let what = if inst { "Un'app nuova entra in Applicazioni, per tutti." } else if keys { "Le password si aprono con la tua password." } else if mine { "Le foto nascoste si aprono con la tua password." } else if self.admin_for == Some(AppKind::Disks) { "Dischi può cancellare dati e partizioni." } else { "Server cambia utenti, condivisioni e servizi." };
        let altro = if admins.len() > 1 && !mine { " (Tab: altro amministratore)" } else { "" };
        [(if inst { "Installare l'app?" } else if keys { "Password è chiusa" } else if mine { "Nascoste è chiusa" } else { "Serve un amministratore" }).into(), what.into(), format!("Password di {name}{altro}")]
    }

    /// La password pende dalla barra di sistema, l'unica zona che nessuna app copre né disegna
    /// (docs/carta-e-luce.md §5, fase 8): la barra resta chiara e tutto il resto si vela.
    fn paint_admin(&mut self, p: &mut Painter) {
        let (th, top) = (self.th, self.bar_cover());
        p.fill(Rect::new(0, top, self.w, self.h - top), rgba(0x000000, 90));
        let r = Rect::new(self.w / 2 - 220, top, 440, 226);
        // Attaccata alla barra: in alto dritta, col filo di luce; sotto arrotondata.
        p.rrect(r, 18, th.sep);
        p.rrect(Rect::new(r.x + 1, r.y, r.w - 2, r.h - 1), 17, th.window);
        p.fill(Rect::new(r.x, r.y, r.w, 18), th.sep);
        p.fill(Rect::new(r.x + 1, r.y, r.w - 2, 18), th.window);
        p.fill(Rect::new(r.x, r.y, r.w, 2), th.accent);
        draw_sym(p, &mut self.icons, Sym::Lock, Rect::new(r.cx() - 14, r.y + 16, 28, 28), th.accent);
        let [titolo, what, who] = self.admin_testi();
        let foot = if self.lock_msg.is_empty() { "Invio: conferma · Esc: annulla" } else { self.lock_msg };
        for (t, dy, fs, c, w) in [(titolo.as_str(), 50, th.fs, th.text, Weight::Bold), (what.as_str(), 78, th.fs_small, th.text2, Weight::Regular), (who.as_str(), 108, th.fs_small, th.text, Weight::Regular), (foot, 190, th.fs_small, if self.lock_msg.is_empty() { th.text3 } else { th.seal }, Weight::Regular)] {
            p.text_center(Rect::new(r.x, r.y + dy, r.w, fs + 8), fs, crate::lang::tr(t), c, w);
        }
        let fr = Rect::new(r.x + 60, r.y + 140, r.w - 120, 34);
        p.rrect(fr, 10, th.field);
        p.stroke(fr, 10, 2, th.accent);
        let dots: String = self.query.text.chars().map(|_| '•').collect();
        p.text_center(fr, th.fs, &dots, th.text, Weight::Regular);
    }

    fn home_op(&self, name: &str, op: HomeOp) -> Home {
        let h = self.home.map_or(Home::Opened, |f| f(name, op));
        if !matches!(h, Home::Refused) && self.home.is_some() {
            crate::password_dati::open_home(name);
        }
        h
    }

    /// Casa aperta: si entra (la cartella casa prende il nome dell'utente). Con una chiave di
    /// recupero nuova, prima la si mostra.
    fn enter(&mut self, h: Home) {
        self.lock_msg = "";
        let (home, name) = (self.fs.home, self.user_name());
        if home != 0 && !name.is_empty() {
            self.fs.node_mut(home).name = name;
        }
        match h {
            Home::Recovery(k) => self.recovery = k,
            _ => self.overlay = Overlay::None,
        }
    }

    /// Stato del Server letto dal disco. Gli utenti che vi stavano prima passano in `acc`.
    pub fn load_server(&mut self, text: &str) {
        let (users, rest) = split_users(text);
        if let Some(Ok(a)) = users.filter(|_| !self.acc_loaded).map(Accounts::decode) {
            self.acc = a;
            self.uid = self.acc.first_admin();
            self.acc_dirty = true;
        }
        self.server_dirty |= users.is_some();
        self.server_saved = rest;
        self.login_sel = 0;
    }

    /// Nomi degli utenti che possono entrare dalla schermata di blocco.
    fn login_names(&self) -> Vec<String> {
        self.acc.users().iter().filter(|u| !u.disabled).map(|u| u.name.clone()).collect()
    }

    /// Stato del Server cambiato dall'ultima chiamata: testo da salvare.
    pub fn take_server_change(&mut self) -> Option<String> {
        core::mem::take(&mut self.server_dirty).then(|| self.server_saved.clone())
    }

    fn process_reqs(&mut self) {
        if !self.clip.is_empty() && self.tray.first() != Some(&self.clip) && self.segreto.as_ref().is_none_or(|s| s.0 != self.clip) {
            let c = self.clip.clone();
            self.tray.retain(|t| *t != c);
            self.tray.insert(0, c);
            self.tray.truncate(8);
        }
        while !self.reqs.is_empty() {
            let r = self.reqs.remove(0);
            match r {
                Req::Open(f) => self.open_file(f),
                Req::Comprimi(v) => {
                    if let Some((&primo, altri)) = v.split_first() {
                        let id = self.open(AppKind::Archivi, Some(primo));
                        if let Some(w) = self.wins.iter_mut().find(|w| w.id == id) {
                            altri.iter().for_each(|&f| _ = w.app.give(f));
                        }
                    }
                }
                Req::OpenWith(k, f) => {
                    self.open(k, Some(f));
                }
                Req::Stampa(f) => {
                    let id = self.open(self.app_per(f), Some(f));
                    self.stampa_apri(id);
                }
                Req::Launch(k) => {
                    self.avvia(k);
                }
                Req::CopiaSegreta(s) => {
                    self.clip.clone_from(&s);
                    self.segreto = Some((s, self.now));
                }
                Req::Unlock(k) => {
                    self.unlock_for = Some(k);
                    self.query.set("");
                    self.lock_msg = "";
                    self.overlay = Overlay::Admin;
                    self.scene_ok = false;
                }
                Req::To(k, to) => {
                    let id = self.open(k, None);
                    if let Some(i) = self.index(id) {
                        self.wins[i].app.go(&to);
                    }
                }
                Req::Dizionario(w) => {
                    let id = self.open(AppKind::Dictionary, None);
                    if let Some(i) = self.index(id) {
                        self.wins[i].app.restore(&w);
                    }
                }
                Req::Tab(k, keep) => {
                    let from = self.top_index().map(|i| self.wins[i].id);
                    let id = self.open(k, None);
                    self.scheda_di(id, from.unwrap_or(id), &keep);
                }
                Req::Riapri => self.riapri_scheda(),
                Req::Svuota => self.chiedi_svuota(Vec::new()),
                Req::Elimina(v) => self.chiedi_svuota(v),
                Req::QuickLook(f) => self.quick_look(Some(f)),
                // Finita un'installazione, chi ha Installa davanti lo vede già.
                Req::Notify { app: AppKind::Installer, .. } if self.top_index().is_some_and(|i| self.wins[i].app.kind() == AppKind::Installer) => {}
                Req::Notify { app, title, body } => self.notify(app, &title, &body),
                Req::CloseMe => {
                    if let Some(i) = self.top_index() {
                        let id = self.wins[i].id;
                        self.close(id);
                    }
                }
                Req::Full(on) => {
                    if let Some(i) = self.top_index().filter(|&i| self.wins[i].full != on) {
                        let id = self.wins[i].id;
                        self.toggle_full(id);
                    }
                }
                Req::Forma(w, h) => {
                    let (wk, di) = (self.work(), self.wins.iter().find(|x| x.app.sotto_testa().is_some()).map(|x| x.id));
                    if let Some(id) = di {
                        // La sua misura, o quella che ci sta: mai così stretta che i tasti non ci stiano.
                        let (w, h) = (w.max(1) as i64, h.max(1) as i64);
                        let k = (wk.w as i64 * 3072 / 4 / w).min(wk.h as i64 * 3072 / 4 / h).min(1024).max(480 * 1024 / w);
                        self.dai_misura(id, (w * k / 1024) as i32, (h * k / 1024) as i32, true);
                    }
                }
                Req::Restyle => self.restyle(),
                Req::Silence(on) => {
                    self.focus_mode = on;
                    self.scene_ok = false;
                }
                Req::Alarms(app, v) => {
                    // Quelli arrivati restano: li suona `ring_alarms`, anche se l'app l'ha visto prima del sistema
                    // (quelli di un giorno intero del Calendario tornano con la nuova dichiarazione).
                    let now = self.adesso();
                    self.alarms.retain(|a| a.0 != app || a.1 <= now && !(app == AppKind::Calendar && a.1 % 86_400 <= 1));
                    self.alarms.extend(v.into_iter().take(48).map(|(t, s)| (app, t, s.replace(char::is_control, " "))));
                    self.rinfresca_cartellini();
                }
                Req::MenuDi(f) => self.del_menu = Some(f).filter(|&f| self.fs.exists(f)),
                Req::Proprieta(f) => self.proprieta(f, false),
                Req::Eco(s) => {
                    if let Some(id) = self.top_index().map(|i| self.wins[i].id) {
                        self.eco(id, s);
                    }
                }
                Req::Confronta(a, b) => self.confronta(a, b),
                Req::Cerca(su) => {
                    if let Some(i) = self.top_index().filter(|&i| !su || self.wins[i].app.cerca().is_some()) {
                        self.cerca_su(i, su);
                    }
                }
                Req::Predefinita(e, a) => self.predefinita(e, a),
                Req::Finestra(id, 0) => self.close(id),
                Req::Finestra(id, 1) => self.terminate(id),
                Req::Finestra(id, _) => self.focus_id(id),
                Req::Luce(a, s) => {
                    self.luci.retain(|l| l.0 != a);
                    self.luci.extend(s.map(|s| (a, s)));
                    self.scene_ok = false;
                }
                Req::ServerSave(t) => {
                    let (users, rest) = split_users(&t);
                    if let Some(Ok(a)) = users.map(Accounts::decode) {
                        self.acc = a;
                        self.acc_dirty = true;
                    }
                    self.server_saved = rest;
                    self.server_dirty = true;
                    self.login_sel = 0;
                }
                Req::SetPassword(pw) => {
                    if !self.set_password_with(pw.as_deref(), haiku_setup::password::COST) {
                        self.notify(AppKind::Settings, "Casa non aggiornata", "La cartella resta chiusa con la password di prima.");
                    }
                    let on = self.has_password();
                    let body = if on { "Serve per sbloccare lo schermo." } else { "Lo schermo si sblocca con Invio." };
                    self.notify(AppKind::Settings, if on { "Password impostata" } else { "Password rimossa" }, body);
                }
                // Un solo avviso per volta (bibbia §7): il brano che suona sta nel Foglio del giorno, non in un biglietto.
                Req::NowPlaying => {}
                Req::ProvaSveglia => self.squillo = Some(crate::squillo::Squillo::new(self.now, 1_400)),
            }
        }
    }

    // ---------------------------------------------------------------- tempo

    /// Il tempo che avanza prima del prossimo fotogramma: un turno di `ns` al primo che ha ancora da fare, ogni volta da un'altra
    /// finestra. Falso se non serve a nessuno.
    pub fn avanza(&mut self, ns: u64) -> bool {
        let n = self.wins.len();
        self.giro = self.giro.wrapping_add(1);
        self.ql_avanza(ns) || (0..n).any(|i| {
            let w = &mut self.wins[(self.giro + i) % n];
            let _t = w.conto();
            w.app.avanza(&mut self.fs, ns)
        })
    }

    /// Avanza il tempo. Ritorna true se serve ridisegnare.
    pub fn tick(&mut self, now_ms: u32) -> bool {
        let _t = crate::misure::conto(0, luogo::SCRIVANIA);
        let dt = now_ms.wrapping_sub(self.now);
        self.now = now_ms;
        self.segui_app();
        // Ogni due secondi: ciò che è cambiato in casa va su disco.
        if now_ms / 2000 != now_ms.wrapping_sub(dt) / 2000 {
            self.custodisci();
        }
        let dur = self.cfg.anim_ms.max(1);
        // Conto alla rovescia sulla schermata di blocco dopo troppi errori.
        let mut busy = self.overlay == Overlay::Lock && self.acc.users().iter().filter(|u| !u.disabled).nth(self.login_sel).is_some_and(|u| self.acc.wait(&u.name, now_ms) > 0);
        let now = self.now;
        // Animazioni delle finestre.
        let mut gone = Vec::new();
        for w in self.wins.iter_mut() {
            if let Some(a) = w.anim {
                let d = if a.kind == AnimKind::Minimize || a.kind == AnimKind::Restore { dur * 3 / 2 } else { dur };
                if now.wrapping_sub(a.t0) >= d {
                    if a.kind == AnimKind::Close {
                        gone.push(w.id);
                    }
                    w.anim = None;
                }
                busy = true;
            }
        }
        for id in gone {
            if let Some(i) = self.index(id) {
                self.togli(i);
            }
        }
        // Il foglio chiuso si riapre per 8 s; il sigillo tenuto 0,4 s apre il menu della finestra.
        if self.closed.as_ref().is_some_and(|c| now.wrapping_sub(c.1) >= 8000) {
            self.closed = None;
            self.scene_ok = false;
            busy = true;
        }
        if self.svuota.as_ref().is_some_and(|s| now.wrapping_sub(s.0) >= 8000) {
            (self.svuota, self.scene_ok, busy) = (None, false, true);
        }
        if self.avviso.as_ref().is_some_and(|a| now.wrapping_sub(a.1) >= 8000) {
            self.avviso = None;
            self.scene_ok = false;
            busy = true;
        }
        if self.segreto.as_ref().is_some_and(|s| now.wrapping_sub(s.1) > 90_000) {
            self.scorda_segreto();
        }
        busy |= self.porta_tick();
        if let Some(e) = self.fs.arrivi_passo() {
            self.notify(AppKind::Files, "Copia non riuscita", e);
        }
        if !self.locked() {
            self.sigilli_tick(false);
        }
        // Blocco automatico: solo con una password, e non sopra un video o una presentazione.
        if core::mem::take(&mut self.rientro) {
            self.toccato = now;
        }
        let fermo = now.wrapping_sub(self.toccato);
        if self.cfg.blocco > 0 && !self.locked() && fermo >= self.cfg.blocco * 60_000 && self.has_password() && !(self.ql_pieno() || self.bare_top()) {
            self.lock();
            busy = true;
        }
        // Un video o una presentazione a schermo intero: il puntatore fermo se ne va, come i tasti.
        if !self.ptr_hide && now.wrapping_sub(self.ptr_mosso) >= 2200 && (self.ql_pieno() || self.overlay == Overlay::None && self.bare_top()) {
            (self.ptr_hide, busy) = (true, true);
        }
        // La sveglia si vede anche senza scheda audio: un bordo color sigillo che lampeggia.
        let lampo = self.suona_ora() && now / 500 % 2 == 0;
        if self.lampo != lampo {
            (self.lampo, self.scene_ok, busy) = (lampo, false, true);
        }
        if self.ascolta != crate::suono::registra() {
            (self.ascolta, self.scene_ok, busy) = (!self.ascolta, false, true);
        }
        if self.aiuto.echo.as_ref().is_some_and(|e| now.wrapping_sub(e.2) >= 3000) {
            self.aiuto.echo = None;
            self.scene_ok = false;
            busy = true;
        }
        busy |= self.ia_passo();
        busy |= self.pagina() && self.ia_tick();
        busy |= self.spiega_tick();
        busy |= self.posto_tick();
        busy |= self.dito_tick();
        // Fermo su un file col destro giù: non lo si sta portando, il menu si apre.
        if let Some((x, y)) = self.destro.take_if(|_| self.tenuto.is_none_or(|t| now.wrapping_sub(t.2) >= 300)) {
            self.right_click(x, y);
            busy = true;
        }
        busy |= self.destro.is_some();
        // Il foglio sotto il puntatore non risponde: l'anello gira finché l'app non torna.
        if self.sorda_qui(self.mx, self.my) || matches!(self.cursor, Cursor::Attesa(_)) {
            self.cursor = self.cursor_at(self.mx, self.my);
            busy = true;
        }
        if let Some((d, t0, false)) = self.anteprima {
            if now.wrapping_sub(t0) >= 400 {
                self.anteprima = Some((d, t0, true));
                self.scene_ok = false;
            }
            busy = true;
        }
        if let Drag::Seal { id, t0 } = self.drag {
            if now.wrapping_sub(t0) >= 400 {
                self.drag = Drag::None;
                if let Some(i) = self.index(id) {
                    let s = self.lights(&self.wins[i].frame)[0];
                    let v = self.window_menu(i);
                    self.open_context(v, s.x, s.b(), Some(id));
                }
            }
            busy = true;
        }
        if self.overlay != Overlay::Mission {
            self.expose = None;
        }
        if self.space_anim.is_none() && !matches!(self.drag, Drag::Mission { .. }) {
            self.normalize_spaces();
        }
        if let Some((_, t0)) = self.space_anim {
            if now.wrapping_sub(t0) > dur + 80 {
                self.space_anim = None;
            }
            busy = true;
        }
        self.bounce.retain(|b| now.wrapping_sub(b.1) < 1500);
        busy |= !self.bounce.is_empty();
        let before = self.toasts.len();
        self.deliver_held();
        if self.cfg.lettore {
            let t = self.focus_text();
            if t != self.detto {
                // Voce nostra (Ivan, 20/12/2026): la frase nuova interrompe quella di prima.
                self.parla = haiku_voce::di(&t);
                self.parla_pos = 0;
                self.detto = t;
                self.scene_ok = false;
            }
        }
        self.toasts.retain(|t| now.wrapping_sub(t.1) < 9000);
        // Fino a un secondo: anche con fotogrammi lenti uno intero cade a scivolata finita.
        busy |= before != self.toasts.len() || self.toasts.iter().any(|t| now.wrapping_sub(t.1) < 1000 || now.wrapping_sub(t.1) > 8600);
        if matches!(self.overlay, Overlay::Launcher | Overlay::Mission | Overlay::Control | Overlay::Notifications | Overlay::Lavori | Overlay::Barra | Overlay::QuickLook) && now.wrapping_sub(self.overlay_t0) < 400 {
            busy = true;
        }
        // Le sezioni dell'isola dell'app che escono o rientrano, e il velo che scorre.
        busy |= now.wrapping_sub(self.isola_t0) < 240 || self.velo_scorre();
        let mut any = false;
        crate::wifi::tick();
        crate::bluetooth::tick();
        while let Some(t) = crate::bluetooth::tasto() {
            self.cuffie(t);
        }
        {
            let mut cx = ctx!(self);
            for w in self.wins.iter_mut() {
                let _t = w.conto();
                w.app.background(w.min);
                any |= w.app.tick(&mut cx);
                if let Some(d) = &mut w.divisa {
                    d.altra.background(w.min);
                    any |= d.altra.tick(&mut cx);
                }
            }
            // Senza finestra di Messaggi i messaggi arrivano lo stesso (se Messaggi è già stato usato).
            if self.wins.iter().any(|w| w.app.kind() == AppKind::Messages) || crate::messaggi_dati::text().is_empty() {
                self.messaggi_bg = None;
            } else {
                any |= self.messaggi_bg.get_or_insert_with(Default::default).tick(&mut cx);
            }
            // Un foglio appena chiuso finisce di salvarsi.
            let chiuso = self.closed.iter_mut().filter(|c| now.wrapping_sub(c.1) < 1000).map(|c| &mut c.0.app);
            for a in chiuso.chain(self.congedate.iter_mut().map(|c| &mut c.0)) {
                a.tick(&mut cx);
            }
        }
        self.divisa_tick();
        self.prova_tick();
        self.fasce_tick(); // prima: la misura che un'app chiede è del contenuto, sotto la fascia
        for id in self.wins.iter().map(|w| w.id).collect::<Vec<_>>() {
            self.ascolta(id);
        }
        // Il programma ospitato rimette a posto le voci mentre il menu si vede.
        if let (Overlay::Menu(k), true) = (self.overlay, any) {
            if let Some((_, v)) = self.app_menus().into_iter().nth(k) {
                self.menu_items = v;
            }
        }
        any &= !self.pagina_piena(); // sotto la pagina i fogli non si vedono
        self.ring_alarms();
        if self.media.cmd != 0 && !self.running(AppKind::Music) {
            self.media.cmd = 0;
        }
        self.process_reqs();
        self.stampa_tick();
        self.dita_tick();
        self.lavori_tick();
        self.save_due();
        let _ = dt;
        if let Some(t0) = self.cap_flash {
            if now.wrapping_sub(t0) > 400 {
                self.cap_flash = None;
            }
            busy = true;
        }
        if self.full_hint.is_some_and(|t0| now.wrapping_sub(t0) > 2500) {
            (self.full_hint, busy) = (None, true);
        }
        if let Some((_, t0)) = self.cap_thumb {
            if now.wrapping_sub(t0) > 5000 {
                self.cap_thumb = None;
                busy = true;
            }
        }
        busy |= self.ql_tick(dt);
        if let Some(mut p) = self.ql_prendi_pdf() {
            let mut cx = ctx!(self);
            p.app.tick(&mut cx);
            self.ql_pdf(p);
            busy = true;
        }
        let ql = self.overlay == Overlay::QuickLook && self.ql_media().track.is_some();
        let chi = if ql { 0 } else { self.suona_per() };
        let m = if ql { self.ql.suona() } else { &mut self.media };
        {
            let _t = crate::misure::conto(chi, luogo::SUONO);
            self.suono.passo(&self.fs, m, dt, self.cfg.volume_pari);
        }
        crate::misure::passo(now as u64, |g, o| self.conti(g, o));
        // I tre cerchi si muovono per 150 ms al passaggio, la barra unica sale o scende in 220.
        any |= self.ctl.iter().any(|c| c.1 > 0 && now.wrapping_sub(c.2) <= 170 && self.index(c.0).is_some());
        any |= self.wins.iter().any(|w| !w.min && w.space == self.space && w.unica.is_some_and(|u| now.wrapping_sub(u.1) <= 220));
        any |= (0..self.wins.len()).any(|i| !self.wins[i].min && self.righe_vive(i));
        // Il segno del salvataggio è verde per un secondo.
        any |= self.wins.iter().any(|w| w.stato.1 != 0 && now.wrapping_sub(w.stato.1) < 1000);
        // Ancora un fotogramma dopo l'ultimo movimento, quello in cui tutto è arrivato; e uno a cose
        // ferme, per le animazioni partite disegnando e già finite (computer lento).
        if core::mem::replace(&mut self.vivo, busy || any) || self.vivo || self.cambiato.is_some_and(|t| now.wrapping_sub(t) >= 50) {
            (self.scene_ok, self.cambiato) = (false, None);
        }
        !self.scene_ok || self.rec.is_some()
    }

    // ---------------------------------------------------------------- dock

    fn dock_items(&self) -> Vec<DockItem> {
        let mut v = vec![DockItem::Launchpad];
        for &k in &self.pinned {
            v.push(DockItem::App(k));
        }
        for w in &self.wins {
            let k = w.app.kind();
            if !self.pinned.contains(&k) && !v.iter().any(|d| matches!(d, DockItem::App(x) if *x == k)) {
                v.push(DockItem::App(k));
            }
        }
        if self.cfg.dock_minimized {
            for w in &self.wins {
                if w.min && !matches!(w.anim, Some(WinAnim { kind: AnimKind::Close, .. })) {
                    v.push(DockItem::Minimized(w.id));
                }
            }
        }
        if self.cfg.dock_trash {
            v.push(DockItem::Trash);
        }
        v
    }

    /// Rettangoli delle icone del dock (con ingrandimento) e rettangolo del dock.
    fn dock_layout(&self) -> (Vec<(DockItem, Rect)>, Rect) {
        self.dock_layout_raw(true)
    }

    fn dock_layout_raw(&self, magnify: bool) -> (Vec<(DockItem, Rect)>, Rect) {
        if self.cfg.dock == DockPos::Panel {
            return self.panel_layout();
        }
        if self.cfg.dock == DockPos::Horizon {
            return self.horizon_layout();
        }
        let items = self.dock_items();
        let base = self.cfg.dock_size;
        let gap = (base / 8).max(3);
        let pad = (base / 6).max(4);
        let vertical = matches!(self.cfg.dock, DockPos::Left | DockPos::Right);
        let n = items.len() as i32;
        let seps = 1 + items.iter().filter(|d| matches!(d, DockItem::Minimized(_))).count().min(1) as i32;
        let len = n * base + (n - 1) * gap + seps * gap * 2;
        let along = if vertical { self.my } else { self.mx };
        let hover = magnify && self.near_dock_edge() && self.overlay == Overlay::None && !matches!(self.drag, Drag::Dock { moving: true, .. });
        let total = (len + 2 * pad).min(if vertical { self.h - 40 } else { self.w - 16 });
        let start = match (vertical, self.cfg.dock_start) {
            (true, false) => (self.h - total) / 2,
            (true, true) => self.th.bar_h + 10,
            (false, false) => (self.w - total) / 2,
            (false, true) => 8,
        };
        let edge = match self.cfg.dock {
            DockPos::Left => 6,
            DockPos::Right => self.w - base - 2 * pad - 6,
            DockPos::Top => self.th.bar_h + 6,
            DockPos::Bottom => self.h - base - 2 * pad,
            DockPos::Floating | DockPos::Panel | DockPos::Horizon => self.h - base - 2 * pad - 8,
        };
        // Posizioni base e ingrandimento graduale (q034) attorno al puntatore.
        let mut pos = start + pad;
        let mut out = Vec::new();
        let mut prev_app = true;
        for it in items.iter() {
            let is_app = matches!(it, DockItem::App(_) | DockItem::Launchpad);
            if is_app != prev_app || matches!(it, DockItem::Trash) && prev_app {
                pos += gap * 2;
            }
            prev_app = is_app;
            let c = pos + base / 2;
            let mut size = base;
            if hover && self.cfg.magnify > 100 {
                let d = (along - c).abs();
                let reach = base * 3;
                if d < reach {
                    let k = 1024 - d * 1024 / reach;
                    let k = k * k / 1024;
                    size = base + (base * (self.cfg.magnify - 100) / 100) * k / 1024;
                }
            }
            let r = if self.cfg.dock == DockPos::Right {
                Rect::new(edge + pad + base - size, c - size / 2, size, size)
            } else if vertical {
                Rect::new(edge + pad, c - size / 2, size, size)
            } else if self.cfg.dock == DockPos::Top {
                Rect::new(c - size / 2, edge + pad, size, size)
            } else {
                Rect::new(c - size / 2, edge + pad + base - size, size, size)
            };
            out.push((*it, r));
            pos += base + gap;
        }
        let dock = if vertical {
            Rect::new(edge, start, base + 2 * pad, total)
        } else {
            Rect::new(start, edge, total, base + 2 * pad)
        };
        (out, dock)
    }

    /// Pannello in basso a tutta larghezza (KDE Plasma 6, fluttuante): lanciatore, attività
    /// raggruppate per app, poi a destra cercapersone, mostra scrivania e cestino.
    fn panel_layout(&self) -> (Vec<(DockItem, Rect)>, Rect) {
        let ph = self.panel_h();
        let m = if self.h < 400 { 4 } else { 6 };
        let bar = Rect::new(m, self.h - ph - m, self.w - 2 * m, ph);
        let k = ph - 8;
        let mut v = Vec::new();
        let mut x = bar.x + 6;
        v.push((DockItem::Launchpad, Rect::new(x, bar.y + 4, k, k)));
        x += k + 10;
        let mut apps: Vec<AppKind> = self.pinned.clone();
        for w in &self.wins {
            let a = w.app.kind();
            if !apps.contains(&a) {
                apps.push(a);
            }
        }
        // Lato destro: cestino, mostra scrivania, cercapersone.
        let mut rx = bar.r() - 6;
        rx -= k;
        v.push((DockItem::Trash, Rect::new(rx, bar.y + 4, k, k)));
        rx -= k / 2 + 6;
        v.push((DockItem::ShowDesk, Rect::new(rx, bar.y + 4, k / 2, k)));
        let pw = k * 16 / 10;
        for s in (0..self.spaces).rev() {
            rx -= pw + 4;
            v.push((DockItem::Pager(s), Rect::new(rx, bar.y + 5, pw, k - 2)));
        }
        for a in apps {
            if x + k > rx - 10 {
                break;
            }
            v.push((DockItem::App(a), Rect::new(x, bar.y + 4, k, k)));
            x += k + 4;
        }
        (v, bar)
    }

    /// Orizzonte (Carta e luce, fase 3): striscia di carta lungo il bordo basso. A sinistra Indice e
    /// preferiti, a destra il Cestino, in mezzo una linguetta per ogni foglio del tavolo, in ordine
    /// di apertura (ridotti compresi).
    fn horizon_layout(&self) -> (Vec<(DockItem, Rect)>, Rect) {
        if self.menu_alto() {
            let (v, isole) = self.horizon_isole();
            return (v, isole.iter().fold(Rect::default(), |a, r| a.union(r)));
        }
        let hh = self.horizon_h();
        let bar = Rect::new(0, self.h - hh, self.w, hh);
        let k = hh - 8;
        let y = bar.y + 4;
        let mut v = vec![(DockItem::Launchpad, Rect::new(6, y, k, k))];
        let mut x = k + 14;
        let ids: Vec<u32> = self.in_basso().into_iter().map(|e| e.0).collect();
        // Sul telefono i fogli aperti valgono più dei preferiti, che restano nell'Indice.
        let fav: &[AppKind] = if self.forma == Forma::Telefono && !ids.is_empty() { &[] } else { &self.pinned };
        for &a in fav {
            v.push((DockItem::App(a), Rect::new(x, y, k, k)));
            x += k + 10;
        }
        let mut rx = bar.r() - 6;
        if self.cfg.dock_trash {
            rx -= k;
            v.push((DockItem::Trash, Rect::new(rx, y, k, k)));
            rx -= 8;
        }
        x += 8;
        let n = ids.len().max(1) as i32;
        let tw = ((rx - x) / n - 4).min(if self.w < 800 { 140 } else { 220 }).max(k + 8);
        for id in ids {
            if x + tw > rx {
                break;
            }
            v.push((DockItem::Sheet(id), Rect::new(x, bar.y + 3, tw, hh - 3)));
            x += tw + 4;
        }
        (v, bar)
    }

    /// Le tre isole in basso (Ivan 21/12/2026), come quelle in alto: a sinistra l'Indice e le app fisse,
    /// al centro, sotto l'ora, i fogli del tavolo, a destra Scaricati e Cestino. Isole alte 44 a 6 dai
    /// bordi, pillole 36 a 4 dentro, tessere tonde 28: angoli concentrici 22, 18, 14. Al centro un
    /// foglio per pillola col nome (largo al più 176) o, coi nomi spenti, una tessera per app.
    fn horizon_isole(&self) -> (Vec<(DockItem, Rect)>, [Rect; 3]) {
        const K: i32 = 36;
        let y = self.h - 46;
        let mut v: Vec<(DockItem, Rect)> = Vec::new();
        for it in core::iter::once(DockItem::Launchpad).chain(self.pinned.iter().map(|&a| DockItem::App(a))) {
            v.push((it, Rect::new(10 + v.len() as i32 * K, y, K, K)));
        }
        let sx = 14 + v.len() as i32 * K;
        let destra = [Some(DockItem::Scaricati), self.cfg.dock_trash.then_some(DockItem::Trash)];
        let dx = self.w - 10 - destra.iter().flatten().count() as i32 * K;
        for (k, &it) in destra.iter().flatten().enumerate() {
            v.push((it, Rect::new(dx + k as i32 * K, y, K, K)));
        }
        // Al centro: largo quanto lascia l'isola più lunga dei lati; se non ci sta, prima si accorciano
        // i nomi, poi restano le tessere, poi vanno via i fogli più vecchi.
        let room = 2 * (self.w / 2 - sx).min(dx - 4 - self.w / 2) - 24;
        let ids = self.in_basso();
        let max = (room / ids.len().max(1) as i32).min(176);
        let mut c: Vec<(DockItem, i32)> = if !self.cfg.nomi {
            let mut apps: Vec<AppKind> = Vec::new();
            for &(_, a) in &ids {
                if !apps.contains(&a) {
                    apps.push(a);
                }
            }
            apps.into_iter().map(|a| (DockItem::Gruppo(a), K)).collect()
        } else if max >= 94 {
            ids.iter().map(|&(id, _)| (DockItem::Sheet(id), (self.nomi_w.iter().find(|e| e.0 == id).map_or(80, |e| e.1) + 54).clamp(K, max))).collect()
        } else {
            ids.iter().map(|&(id, _)| (DockItem::Sheet(id), K)).collect()
        };
        while c.len() > 1 && c.iter().map(|e| e.1).sum::<i32>() > room {
            c.remove(0);
        }
        let mut x = self.w / 2 - c.iter().map(|e| e.1).sum::<i32>() / 2;
        let cx = x;
        for (it, w) in c {
            v.push((it, Rect::new(x, y, w, K)));
            x += w;
        }
        let isola = |a: i32, b: i32| if b > a { Rect::new(a - 4, y - 4, b - a + 8, K + 8) } else { Rect::default() };
        (v, [isola(10, sx - 4), isola(cx, x), isola(dx, self.w - 10)])
    }

    /// Il punto sta su un'isola in basso (o sulla barra unica): fuori, il clic va alla scrivania.
    fn sulle_isole(&self, x: i32, y: i32) -> bool {
        !self.menu_alto() || self.cfg.isole == 1 && y >= self.h - 56 || self.horizon_isole().1.iter().any(|r| r.contains(x, y))
    }

    /// Un pallino per tavolo sopra l'isola al centro, la stanghetta è quello davanti (Ivan 21/12/2026,
    /// come le pagine del telefono); solo con due tavoli o più.
    fn pallini_tavoli(&self) -> Vec<(usize, Rect)> {
        if !self.menu_alto() || self.spaces < 2 {
            return Vec::new();
        }
        let mut x = self.w / 2 - (self.spaces as i32 * 12 + 6) / 2;
        (0..self.spaces)
            .map(|s| {
                let k = if s == self.space { 18 } else { 6 };
                x += k + 6;
                (s, Rect::new(x - k - 6, self.h - 62, k, 6))
            })
            .collect()
    }

    /// Anteprime dei fogli (come Windows) sopra la voce dell'isola al centro, dopo 400 ms di passaggio:
    /// carta 22 come le isole, una voce 216×165 (angoli 14) per foglio, la miniatura 200×125.
    fn anteprime(&self) -> Option<(Rect, Vec<(u32, Rect)>)> {
        let Some((it, _, true)) = self.anteprima else { return None };
        let r = self.horizon_isole().0.into_iter().find(|e| e.0 == it)?.1;
        let mut ids: Vec<u32> = match it {
            DockItem::Sheet(id) => vec![id],
            DockItem::Gruppo(k) => self.in_basso().into_iter().filter(|e| e.1 == k).map(|e| e.0).collect(),
            _ => return None,
        };
        ids.sort_unstable();
        let n = (ids.len() as i32).min((self.w - 28) / 220).max(1);
        let w = 16 + n * 220 - 4;
        let c = Rect::new((r.cx() - w / 2).clamp(6, (self.w - 6 - w).max(6)), r.y - 10 - 181, w, 181);
        Some((c, ids.into_iter().take(n as usize).enumerate().map(|(k, id)| (id, Rect::new(c.x + 8 + k as i32 * 220, c.y + 8, 216, 165))).collect()))
    }

    /// Il puntatore su una voce dell'isola al centro (o sulla carta delle anteprime che ha aperto).
    fn segui_anteprima(&mut self, x: i32, y: i32) {
        let su = if self.overlay != Overlay::None || !self.dock_visible() {
            None
        } else {
            let carta = self.anteprime().is_some_and(|(c, _)| Rect::new(c.x, c.y, c.w, c.h + 14).contains(x, y));
            self.horizon_isole().0.into_iter().find(|e| matches!(e.0, DockItem::Sheet(_) | DockItem::Gruppo(_)) && e.1.contains(x, y)).map(|e| e.0).or(self.anteprima.map(|a| a.0).filter(|_| carta))
        };
        if su != self.anteprima.map(|a| a.0) {
            let vista = self.anteprima.is_some_and(|a| a.2);
            self.anteprima = su.map(|d| (d, self.now, vista));
            self.scene_ok = false;
        } else if self.anteprime().is_some() {
            self.scene_ok = false; // il passaggio sulle voci della carta
        }
    }

    /// I gesti del telefono a tocco (docs/telefono.md §2), tradotti in quel che ha già un tasto: la
    /// lineetta in su porta all'Inizio (dall'Inizio, all'Indice), in su e ferma ai fogli aperti, di
    /// lato al foglio vicino; dal bordo sinistro verso destra è Indietro (Esc).
    fn gesto(&mut self, dx: i32, dy: i32, su: bool, fermo: bool) {
        if !su {
            if dx > 40 && dx > dy.abs() {
                self.key(Key::Esc, Mods::NONE);
            }
            return;
        }
        let mut ids: Vec<u32> = self.wins.iter().filter(|w| w.space == self.space).map(|w| w.id).collect();
        ids.sort_unstable();
        let top = self.top_index().map(|i| self.wins[i].id);
        if dy < -30 && -dy > dx.abs() {
            let aperto = core::mem::replace(&mut self.overlay, Overlay::None) != Overlay::None;
            if fermo && !ids.is_empty() {
                self.show_overlay(Overlay::Switcher);
            } else if top.is_some() {
                self.dock_click(DockItem::ShowDesk);
            } else if !aperto {
                self.indice();
            }
        } else if dx.abs() > 40 && self.overlay == Overlay::None {
            // Di lato: il foglio aperto prima (verso destra) o dopo, come le linguette dell'Orizzonte.
            let p = top.and_then(|t| ids.iter().position(|&i| i == t));
            let j = match p {
                Some(p) if dx > 0 => p.checked_sub(1),
                Some(p) => Some(p + 1).filter(|&j| j < ids.len()),
                None => ids.len().checked_sub(1),
            };
            if let Some(j) = j {
                self.focus_id(ids[j]);
            }
        }
        self.scene_ok = false;
    }

    /// Altezza tolta ai fogli dall'Orizzonte. Con le isole: 6 di bordo, 44 d'isola, 6 d'aria, e coi
    /// pallini dei tavoli altri 12.
    fn horizon_h(&self) -> i32 {
        if self.menu_alto() {
            return if self.spaces > 1 { 68 } else { 56 };
        }
        if self.ingressi.tocco { 48 } else if self.h < 400 { 26 } else { 46 }
    }

    fn panel_h(&self) -> i32 {
        if self.h < 400 { (self.cfg.dock_size + 4).max(26) } else { (self.cfg.dock_size - 4).max(30) }
    }

    fn dock_rect_of_app(&self, k: AppKind) -> Rect {
        let (items, dock) = self.dock_layout();
        items.iter().find(|(d, _)| matches!(d, DockItem::App(x) if *x == k)).map(|(_, r)| *r).unwrap_or(Rect::new(dock.cx() - 20, dock.y, 40, 40))
    }

    fn dock_rect_of_window(&self, id: u32) -> Rect {
        let (items, dock) = self.dock_layout();
        let k = self.index(id).map(|i| self.wins[i].app.kind());
        items.iter().find(|(d, _)| matches!(d, DockItem::Minimized(x) | DockItem::Sheet(x) if *x == id) || matches!(d, DockItem::Gruppo(a) if Some(*a) == k)).map(|(_, r)| *r).unwrap_or(Rect::new(dock.r() - 80, dock.y, 40, 40))
    }

    // ---------------------------------------------------------------- input

    /// Un tasto multimediale della tastiera: come quello delle cuffie, da qualunque app (anche a schermo bloccato).
    fn tono(&mut self, t: Tono) {
        use crate::bluetooth::Tasto;
        let su = |m: &Media, d: i32| Tasto::Volume((if m.muto > 0 && m.volume == 0 { m.muto } else { m.volume } + d).clamp(0, 1000));
        self.cuffie(match t {
            Tono::Suona => Tasto::Suona,
            Tono::Ferma => Tasto::Ferma,
            Tono::Succ => Tasto::Avanti,
            Tono::Prec => Tasto::Indietro,
            Tono::Muto => Tasto::Muto,
            Tono::Su => su(&self.media, 50),
            Tono::Giu => su(&self.media, -50),
        });
    }

    pub fn event(&mut self, ev: Event) {
        let di = if let Event::Key(..) = ev { self.top_index() } else { self.win_at(self.mx, self.my) };
        let _t = di.map_or_else(|| crate::misure::conto(0, luogo::SCRIVANIA), |i| self.wins[i].conto());
        self.toccato = self.now;
        // Un tasto o un clic zittisce la sveglia (non nel primo secondo: si può star scrivendo).
        if matches!(ev, Event::Key(..) | Event::Button { left: true, .. }) && self.squillo.as_ref().is_some_and(|s| s.zittibile(self.now)) {
            self.squillo = None;
        }
        if !matches!(ev, Event::Motion(..)) {
            self.cambiato = Some(self.now); // può far partire un'animazione
        }
        match ev {
            Event::Key(Key::Suono(t), _) => self.tono(t),
            Event::Key(k, m) if self.mac => {
                self.lone = 0;
                let terminale = self.overlay == Overlay::None && self.top_index().is_some_and(|i| self.wins[i].app.kind() == AppKind::Terminal);
                match mac::tasto(k, m, terminale) {
                    mac::Mac::Tasto(k, m) => {
                        self.mods = m;
                        self.key(k, m)
                    }
                    mac::Mac::Azione(id) => {
                        if !matches!(self.overlay, Overlay::Lock | Overlay::Admin) {
                            self.menu_action(id)
                        }
                    }
                    mac::Mac::Cerca => {
                        if !matches!(self.overlay, Overlay::Lock | Overlay::Admin) {
                            self.indice()
                        }
                    }
                }
            }
            Event::Key(k, m) => {
                self.mods = m;
                self.lone = 0;
                self.key(k, m)
            }
            Event::KeyUp(k) => {
                self.tiene = true;
                self.tasto_su(Some(k))
            }
            Event::ModsDown(m) => {
                let m = if self.mac { mac::mods(m) } else { m };
                let only = |a: bool, b: bool| a && !b && [m.sup, m.alt, m.ctrl, m.shift].iter().filter(|&&x| x).count() == 1;
                self.lone = if only(m.sup, self.mods.sup) { 1 } else if only(m.alt, self.mods.alt) { 2 } else { 0 };
                self.mods = m;
                self.tasto_su(None);
                if self.porta.is_some() {
                    self.porta_passo();
                }
            }
            Event::ModsUp(m) => {
                let m = if self.mac { mac::mods(m) } else { m };
                let lone = core::mem::take(&mut self.lone);
                self.mods = m;
                self.tasto_su(None);
                if self.porta.is_some() {
                    self.porta_passo();
                }
                if !matches!(self.overlay, Overlay::Lock | Overlay::Admin) {
                    if lone == 1 && !m.sup {
                        // Telefono a tasti: il tasto rosso va prima all'app (in chiamata è Termina).
                        if let Some(i) = self.top_index().filter(|_| self.forma == Forma::Tastierino && self.overlay == Overlay::None) {
                            let used = {
                                let mut cx = ctx!(self);
                                self.wins[i].app.rosso(&mut cx)
                            };
                            if used {
                                self.process_reqs();
                                return self.touched(self.wins[i].id);
                            }
                        }
                        return self.indice();
                    }
                    // Alt da solo: il ☰ del foglio davanti, come la barra dei menu di Windows e KDE.
                    if lone == 2 && !m.alt && self.overlay == Overlay::Launcher && self.forma == Forma::Tastierino {
                        return self.menu_tasti_vista();
                    }
                    if lone == 2 && !m.alt && self.overlay == Overlay::None {
                        if let Some(i) = self.top_index() {
                            return self.hamburger(self.wins[i].id);
                        }
                        // Telefono a tasti, schermata di inizio: il tasto sinistro è «Menu» (Indice).
                        if self.forma == Forma::Tastierino {
                            return self.indice();
                        }
                    }
                }
                if self.overlay == Overlay::Switcher && !m.sup && !m.alt && !m.ctrl {
                    self.commit_switch();
                }
            }
            // Un gioco che ha fermato il puntatore: il movimento è suo.
            Event::Motion(dx, dy) if self.overlay == Overlay::None && self.top_index().is_some_and(|i| self.wins[i].app.spinge(dx, dy)) => {}
            Event::Motion(dx, dy) => {
                // Velocità scelta: il resto della divisione si tiene, così i passi piccoli non si perdono.
                let s = self.scale.max(1) * 100;
                let (ax, ay) = (dx * 256 * self.cfg.mouse_pct + self.resto.0, dy * 256 * self.cfg.mouse_pct + self.resto.1);
                self.resto = (ax % s, ay % s);
                let x = (self.mx + ax / s).clamp(0, self.w - 1);
                let y = (self.my + ay / s).clamp(0, self.h - 1);
                self.pointer(x, y);
            }
            Event::Button { left, right, .. } => {
                let (left, right) = if self.cfg.left_hand { (right, left) } else { (left, right) };
                self.lone = 0;
                if right && !self.right {
                    self.tenuto = Some((self.mx, self.my, self.now));
                    self.destro = Some((self.mx, self.my)).filter(|&(x, y)| !self.left && self.si_porta(x, y));
                    if self.destro.is_none() {
                        self.right_click(self.mx, self.my);
                    }
                } else if !right {
                    let tenuto = self.tenuto.take();
                    if let Some((x, y)) = self.destro.take() {
                        self.right_click(x, y);
                    } else if let Some(t) = tenuto {
                        self.destro_lascia(t);
                    }
                }
                self.right = right;
                if left && !self.left {
                    self.press(self.mx, self.my);
                } else if !left && self.left && !(right && self.scegli) {
                    self.release(self.mx, self.my);
                }
            }
            // Con Ctrl la rotella ingrandisce: il verso non si gira.
            Event::Wheel(d) => self.wheel(if self.cfg.naturale && !self.mods.ctrl { -d * 3 } else { d * 3 }),
        }
    }

    /// Il puntatore si sposta in (x, y) logici.
    pub fn pointer(&mut self, x: i32, y: i32) {
        let (ox, oy) = (self.mx, self.my);
        self.mx = x;
        self.my = y;
        if (x, y) != (ox, oy) {
            (self.ptr_hide, self.ptr_mosso) = (false, self.now);
        }
        // Che cosa si accende al passaggio lo trova `ridisegna`; sulla schermata di blocco niente.
        self.scene_ok &= (x, y) == (ox, oy) || self.overlay == Overlay::Lock;
        // Barra nascosta (come Mac e GNOME): esce col puntatore sul bordo, rientra quando lo lascia.
        if y <= 2 {
            self.bar_out = true;
        } else if y > self.bar_cover() + 4 {
            self.bar_out = false;
        }
        // Isole in basso: a tutto schermo salgono dal bordo e restano finché il puntatore ci sta sopra.
        if self.menu_alto() && self.cfg.dock == DockPos::Horizon {
            if y >= self.h - 2 {
                self.basso_out = true;
            } else if y < self.h - self.horizon_h() - 4 && !self.anteprime().is_some_and(|(c, _)| c.contains(x, y)) {
                self.basso_out = false;
            }
            self.segui_anteprima(x, y);
        }
        // Angolo attivo in alto a sinistra (GNOME): apre o chiude Mission Control.
        if self.cfg.hot_corner && !self.left {
            if x <= 1 && y <= 1 && !self.corner_armed {
                self.corner_armed = true;
                if matches!(self.overlay, Overlay::None | Overlay::Mission) {
                    let o = if self.overlay == Overlay::Mission { Overlay::None } else { Overlay::Mission };
                    self.overlay = Overlay::None;
                    if o == Overlay::Mission {
                        self.show_overlay(o);
                    }
                }
            } else if x > 10 || y > 10 {
                self.corner_armed = false;
            }
        }
        // Un file preso col tasto destro: da qui è come portarlo col sinistro.
        if let Some((sx, sy)) = self.destro.take_if(|d| crate::stile::mosso(x - d.0, y - d.1)) {
            self.press(sx, sy);
            self.scegli = true;
        }
        if self.left {
            self.drag_to(x, y);
            return;
        }
        if self.overlay == Overlay::Indice {
            self.ia_passa((ox, oy), x, y);
        }
        if self.overlay == Overlay::Context {
            self.segui_accanto();
        }
        if let Overlay::Menu(_) | Overlay::Context = self.overlay {
            self.segui_rami();
        }
        if let Overlay::Menu(_) = self.overlay {
            // Passaggio sulla barra: sfoglia gli altri menu (q031).
            if y < self.th.bar_h {
                if let Some(k) = self.bar_hit(x) {
                    if Overlay::Menu(k) != self.overlay && (k > 1 || k == 1 && self.menu_nome().is_some()) && k < FRECCIA {
                        self.open_bar_menu(k);
                    }
                }
            }
        }
        self.comandi_passa(x, y);
        // Comando della finestra sotto il puntatore: il suo cerchio si muove (e quello lasciato torna).
        let on = self.ctl_at(x, y);
        if on != (self.ctl[0].0, self.ctl[0].1) {
            self.ctl = [(on.0, on.1, self.now), (self.ctl[0].0, self.ctl[0].1, self.now)];
        }
        self.cursor = self.cursor_at(x, y);
    }

    /// Il controllo di un foglio in (x, y).
    fn caldo(&self, x: i32, y: i32) -> Option<(u32, Rect, bool)> {
        let id = self.wins[self.win_at(x, y).filter(|_| self.overlay == Overlay::None && !self.comandi_in(x, y))?].id;
        let (x, y) = (x * self.scale >> 8, y * self.scale >> 8);
        self.caldi.iter().rev().find(|c| c.0 == id && c.1.contains(x, y)).copied()
    }

    /// Foglio con l'intestazione vera sotto il puntatore: la sua linguetta nell'Orizzonte si accende,
    /// una finta disegnata dentro un'app non accende niente (docs/carta-e-luce.md §5, fase 8).
    pub fn testa_sotto(&self) -> Option<u32> {
        let i = self.win_at(self.mx, self.my).filter(|_| self.overlay == Overlay::None && self.dock_visible())?;
        let f = self.wins[i].frame;
        (!self.wins[i].full && self.my >= f.y && self.my < f.y + self.head_h()).then(|| self.wins[i].id)
    }

    /// Comando della finestra in (x, y): (foglio, 1..=3), anche nell'isola a tutto schermo.
    fn ctl_at(&mut self, x: i32, y: i32) -> (u32, usize) {
        if !self.seal() || self.overlay != Overlay::None {
            return (0, 0);
        }
        if let Some(i) = self.full_isola().filter(|_| self.bar_visible() && y < self.bar_cover()) {
            let id = self.wins[i].id;
            return self.bar_hit(x).filter(|k| (CTL..CTL + 3).contains(k)).map_or((0, 0), |k| (id, k - CTL + 1));
        }
        self.win_at(x, y).and_then(|i| {
            let l = self.lights(&self.wins[i].frame);
            (0..3).find(|&k| l[k].contains(x, y)).map(|k| (self.wins[i].id, k + 1))
        }).unwrap_or((0, 0))
    }

    /// Il bordo di un posto in (x, y): quale (3 = la testa di quello sotto, dove non c'è un controllo),
    /// e quanto è largo o alto adesso.
    fn bordo_at(&self, x: i32, y: i32) -> Option<(u8, i32)> {
        let id = self.wins[self.win_at(x, y).filter(|_| self.overlay == Overlay::None)?].id;
        let calda = self.caldo(x, y);
        let (x, y) = (x * self.scale >> 8, y * self.scale >> 8);
        self.bordi.iter().rev().find(|b| b.0 == id && b.2.contains(x, y)).map(|b| (b.1, b.3)).filter(|b| b.0 < 3 || calda.is_none())
    }

    /// Misure di barra laterale, ispettore e posto sotto scelte per l'app `a`, 0 = di partenza.
    fn posti_di(&self, a: AppKind) -> [i32; 3] {
        self.posti.iter().find(|p| p.0 == a).map_or([0; 3], |p| p.1)
    }

    /// Il posto `k` del foglio `id` diventa largo o alto `w` (0 = di partenza), in tutti i fogli di quell'app.
    fn allarga(&mut self, id: u32, k: u8, w: i32) {
        let Some(i) = self.index(id) else { return };
        let (a, f) = (self.wins[i].app.kind(), self.wins[i].frame);
        let altro = self.bordi.iter().find(|b| b.0 == id && b.1 == k ^ 1).map_or(0, |b| b.3);
        let mut v = self.posti_di(a);
        v[k as usize] = match haiku_testo::posti::TIRA.get(k as usize) {
            _ if w == 0 || w == ui::INTERO => w,
            Some(&(min, max)) => w.min(max).min(f.w - altro - crate::stile::CONTENUTO_MIN).max(min),
            None => w.clamp(ui::SOTTO_MIN, f.h),
        };
        self.posti.retain(|p| p.0 != a);
        if v != [0; 3] {
            self.posti.push((a, v));
        }
        self.scene_ok = false;
    }

    /// Il foglio sotto (x, y) è di un'app che non risponde.
    fn sorda_qui(&self, x: i32, y: i32) -> bool {
        self.overlay == Overlay::None && matches!(self.drag, Drag::None) && self.win_at(x, y).is_some_and(|i| self.wins[i].app.attesa())
    }

    fn cursor_at(&mut self, x: i32, y: i32) -> Cursor {
        if self.sorda_qui(x, y) {
            return Cursor::Attesa((self.now / 80 % 12) as u8);
        }
        if self.goccia() || self.overlay == Overlay::Capture && matches!(self.cap_mode, CapMode::Area | CapMode::RecArea) && !(self.cap_bar && self.capture_bar_rect().contains(x, y)) {
            return Cursor::Cross;
        }
        if self.overlay != Overlay::None {
            let scrive = self.campo_di_sistema().is_some_and(|c| { let v = c.vista.borrow(); v.r.contains(x, y) && !v.canc.contains(x, y) });
            return if scrive { Cursor::Text } else { Cursor::Arrow };
        }
        if self.comandi_in(x, y) {
            return Cursor::Arrow;
        }
        if let Some(i) = self.sopra_at(x, y) {
            return self.wins[i].app.hover(x, y);
        }
        if let Some(i) = self.win_at(x, y) {
            let f = self.wins[i].frame;
            let e = self.edge_at(&f, x, y);
            if e != 0 && !self.wins[i].full && !self.wins[i].app.rigida() {
                return match e {
                    1 | 2 => Cursor::ResizeH,
                    4 | 8 => Cursor::ResizeV,
                    5 | 10 => Cursor::ResizeD1,
                    _ => Cursor::ResizeD2,
                };
            }
            if let Some((k @ 0..=2, _)) = self.bordo_at(x, y) {
                return if k == 2 { Cursor::ResizeV } else { Cursor::ResizeH };
            }
            if let Some(in_piedi) = self.filo_at(i, x, y) {
                return if in_piedi { Cursor::ResizeH } else { Cursor::ResizeV };
            }
            // Sopra un controllo è sempre la freccia, anche dentro una pagina che si scrive; sopra un campo la I.
            if let Some((.., scrive)) = self.caldo(x, y) {
                return if scrive { Cursor::Text } else { Cursor::Arrow };
            }
            if let Some(c) = self.wins[i].campo_in(x, y) {
                return if c.vista.borrow().canc.contains(x, y) { Cursor::Arrow } else { Cursor::Text };
            }
            if matches!(self.head_at(i, x, y), Some(fogli::Head::Cerca(false))) {
                return Cursor::Text;
            }
            if y > f.y + self.top_h(i) && y < f.b() - self.foot_h(i) {
                if self.sul_titolo(i, x, y) || self.sulla_prova(i, x, y) {
                    return Cursor::Arrow;
                }
                let m = self.meta(i);
                return self.wins[i].app_in(m, x, y).hover(x, y);
            }
        }
        Cursor::Arrow
    }

    /// Il campo di testo del sistema aperto adesso (Indice, Applicazioni, nome di un tavolo).
    fn campo_di_sistema(&mut self) -> Option<&mut ui::TextField> {
        match self.overlay {
            Overlay::Indice if self.ia.nome.is_some() => self.ia.nome.as_mut().map(|n| &mut n.1),
            Overlay::Indice => Some(&mut self.query),
            Overlay::Launcher if self.forma != Forma::Tastierino => Some(&mut self.query),
            Overlay::Mission => self.space_edit.as_mut().map(|e| &mut e.1),
            Overlay::Colore => self.colore_numero(),
            _ => None,
        }
    }

    /// Clic in un campo dichiarato dall'app (`App::campi`): lo fa il sistema. Falso se il clic è altrove,
    /// o se il campo non aveva il fuoco: allora arriva anche all'app, che glielo dà.
    fn campo_premi(&mut self, i: usize, x: i32, y: i32, clicks: u8) -> bool {
        // Solo le app con la barra propria hanno campi dentro l'intestazione.
        if y < self.wins[i].frame.y + self.top_h(i) && !self.wins[i].app.has_toolbar() {
            return false;
        }
        let shift = self.mods.shift;
        if let Some(p) = self.wins[i].prova.as_mut().filter(|p| p.campo.sotto(x, y)) {
            p.campo.premi(x, y, shift, clicks);
            self.drag = Drag::Campo { id: self.wins[i].id, x, y };
            self.cerca_su(i, false);
            self.prova_scrivi(i, true);
            return true;
        }
        let Some(c) = self.wins[i].app.campi().into_iter().find(|c| c.sotto(x, y)) else { return false };
        let (canc, fuoco) = { let v = c.vista.borrow(); (v.canc.contains(x, y), v.fuoco) };
        if !canc {
            c.premi(x, y, shift, clicks);
            self.drag = Drag::Campo { id: self.wins[i].id, x, y };
            if fuoco {
                self.cerca_su(i, false);
            }
            return fuoco;
        }
        self.cerca_su(i, false);
        let mut cx = ctx!(self);
        if !fuoco {
            self.wins[i].app.down(&mut cx, x, y, 1, Mods::NONE);
        }
        self.wins[i].app.key(&mut cx, Key::Backspace, ui::TUTTO);
        self.process_reqs();
        true
    }

    /// Il campo che ha il cursore nel foglio `i`: la casella del titolo o uno di `App::campi`.
    fn campo_acceso(&mut self, i: usize) -> Option<&mut ui::TextField> {
        let w = &mut self.wins[i];
        if w.cerca { w.app.cerca_mut() } else if w.prova.as_ref().is_some_and(|p| p.scrive) { w.campo_prova() } else { w.app.campi().into_iter().find(|c| c.vista.borrow().fuoco) }
    }

    /// Tasti al campo acceso passando dall'app, che così si aggiorna come se si scrivesse.
    fn campo_tasti(&mut self, i: usize, tasti: impl IntoIterator<Item = (Key, Mods)>) {
        let titolo = self.wins[i].cerca;
        let mut cx = ctx!(self);
        for (k, m) in tasti {
            if titolo {
                self.wins[i].app.cerca_key(&mut cx, k, m);
            } else if let Some(c) = self.wins[i].campo_prova() {
                c.key(k, m);
            } else {
                self.wins[i].app.key(&mut cx, k, m);
            }
        }
        self.process_reqs();
    }

    /// Ctrl+Z e Ctrl+Maiusc+Z (o Ctrl+Y) nel campo acceso: il passo prima si riscrive. Se il campo non
    /// ha passi il tasto va all'app, che annulla l'ultima cosa fatta.
    fn campo_annulla(&mut self, i: usize, ripeti: bool) -> bool {
        let Some(f) = self.campo_acceso(i) else { return false };
        let Some((t, cur)) = f.passo(ripeti) else { return false };
        if f.righe {
            (f.text, f.cur, f.anc) = (t, cur, None);
            self.campo_tasti(i, [(ui::SCRITTO, Mods::NONE)]);
            return true;
        }
        self.campo_batti(i, &t, None);
        if let Some(f) = self.campo_acceso(i) {
            f.cur = cur.min(f.text.chars().count());
        }
        true
    }

    /// Il campo acceso si svuota e si riscrive passando dall'app; con `prima` è un passo di Annulla.
    fn campo_batti(&mut self, i: usize, t: &str, prima: Option<(String, usize)>) {
        self.campo_acceso(i).into_iter().for_each(|f| f.ferma(true));
        self.campo_tasti(i, [(Key::Backspace, ui::TUTTO)].into_iter().chain(t.chars().map(|c| (Key::Char(c), Mods::NONE))));
        if let Some(f) = self.campo_acceso(i) {
            f.ferma(false);
            prima.into_iter().for_each(|p| f.segna(p));
        }
    }

    /// Un testo nuovo nel campo acceso: un filtro aggiunto o tolto.
    pub(crate) fn campo_scrivi(&mut self, i: usize, t: &str) {
        let prima = self.campo_acceso(i).map(|f| (f.text.clone(), f.cur));
        self.campo_batti(i, t, prima);
    }

    /// Un clic su un gettone del campo acceso lo toglie: vero se ce n'era uno.
    pub(crate) fn gettone_premi(&mut self, i: usize, x: i32, y: i32) -> bool {
        let t = self.campo_acceso(i).and_then(|f| {
            let v = f.vista.borrow();
            let g = v.gettoni.iter().find(|g| g.0.contains(x, y))?;
            Some(f.text.chars().enumerate().filter(|c| c.0 < g.1 || c.0 >= g.2).map(|c| c.1).collect::<String>())
        });
        t.is_some_and(|t| { self.campo_scrivi(i, &t); true })
    }

    /// Copia, Taglia e Incolla nel campo che ha il cursore.
    fn campo_appunti(&mut self, i: usize, c: char) -> bool {
        let Some((testo, segreto, prima)) = self.campo_acceso(i).map(|f| (f.scelto(), f.vista.borrow().segreto, (f.text.clone(), f.cur))) else { return false };
        // In Cerca, senza niente di scelto, Copia è per la cosa trovata.
        if c == 'c' && testo.is_none() && self.wins[i].cerca {
            return false;
        }
        // A più righe il pezzo entra intero, e l'app lo prende in un colpo.
        if self.campo_acceso(i).is_some_and(|f| f.righe) {
            let clip = if c == 'v' { self.clip.replace("\r\n", "\n").replace('\t', "    ") } else { String::new() };
            if let Some(t) = testo.filter(|_| c != 'v') {
                self.clip = t;
            } else if c != 'v' {
                return true;
            }
            if c != 'c' {
                let t: String = clip.chars().filter(|&c| c == '\n' || !c.is_control()).take(16_000).collect();
                self.campo_acceso(i).unwrap().incolla(&t);
                self.campo_tasti(i, [(ui::SCRITTO, Mods::NONE)]);
            }
            return true;
        }
        let tasti: Vec<Key> = match c {
            'v' => self.clip.lines().next().unwrap_or("").trim().chars().take(500).map(Key::Char).collect(),
            _ => {
                let Some(t) = testo.filter(|_| !segreto) else { return true };
                self.clip = t;
                if c == 'x' { vec![Key::Backspace] } else { Vec::new() }
            }
        };
        // Incollare o tagliare è un passo solo di Annulla.
        if let Some(f) = self.campo_acceso(i) {
            f.ferma(true);
        }
        self.campo_tasti(i, tasti.into_iter().map(|k| (k, Mods::NONE)));
        if let Some(f) = self.campo_acceso(i) {
            f.ferma(false);
            f.segna(prima);
        }
        true
    }

    /// Bordo sotto il puntatore: bit 1 sinistra, 2 destra, 4 alto, 8 basso (presa larga 2u, q016).
    fn edge_at(&self, f: &Rect, x: i32, y: i32) -> u8 {
        let g = self.th.u;
        // Presa in basso a destra (Ivan 20/12/2026): si ridimensiona anche da dentro l'angolo.
        if self.seal() && !self.pollice() && f.contains(x, y) && x >= f.r() - GRIP && y >= f.b() - GRIP {
            return 2 | 8;
        }
        if !f.inset(-g).contains(x, y) || f.inset(g / 2).contains(x, y) {
            return 0;
        }
        let mut e = 0;
        if x < f.x + g / 2 {
            e |= 1;
        }
        if x >= f.r() - g / 2 {
            e |= 2;
        }
        if y < f.y + 3 {
            e |= 4;
        }
        if y >= f.b() - g / 2 {
            e |= 8;
        }
        e
    }

    /// Cartellino dell'app sotto il puntatore (`App::cartellino`); sulla riga salita il punto va al
    /// posto vero della riga e il tasto torna lassù.
    fn cartellino_at(&self, x: i32, y: i32) -> Option<(Rect, String)> {
        let i = self.win_at(x, y)?;
        if let Some(t) = self.scelti_nome(i, x, y) {
            return Some(t);
        }
        let d = self.riga_alta(i).filter(|(r, _)| r.contains(x, y) && !self.wins[i].app.has_toolbar()).map_or((0, 0), |(_, d)| d);
        let suo = self.wins[i].app.cartellino(x + d.0, y + d.1).map(|(r, s)| (Rect::new(r.x - d.0, r.y - d.1, r.w, r.h), s));
        let (id, s) = (self.wins[i].id, self.scale);
        suo.or_else(|| {
            let n = self.nomi.iter().rev().find(|n| n.0 == id && n.1.contains(x * s >> 8, y * s >> 8))?;
            let l = |v: i32| v * 256 / s;
            Some((Rect::new(l(n.1.x), l(n.1.y), l(n.1.w), l(n.1.h)), n.2.clone()))
        })
    }

    /// Che cosa direbbe il cartellino sotto il puntatore (per le prove).
    pub fn nome_sotto(&self) -> Option<String> {
        self.cartellino_at(self.mx, self.my).map(|n| n.1)
    }

    /// Il foglio davanti, se in (x, y) ha un menu suo che gli sta sopra (`App::sopra`).
    fn sopra_at(&self, x: i32, y: i32) -> Option<usize> {
        self.top_index().filter(|&i| self.overlay == Overlay::None && self.wins[i].app.sopra().iter().any(|r| r.contains(x, y)))
    }

    fn win_at(&self, x: i32, y: i32) -> Option<usize> {
        let g = self.th.u;
        self.sopra_at(x, y).or_else(|| self.wins.iter().rposition(|w| w.space == self.space && !w.min && w.anim.map_or(true, |a| a.kind != AnimKind::Close) && w.frame.inset(-g).contains(x, y)))
    }

    /// Menu dell'app nella barra in alto (come il Mac, Ivan 20/12/2026): solo sulla scrivania; tablet,
    /// telefono, console e terminale tengono il ☰ nel foglio.
    fn menu_alto(&self) -> bool {
        self.cfg.global_menu && self.forma == Forma::Scrivania
    }

    /// Carta e luce: l'intestazione la disegna il sistema (linguetta, sigillo, angolo piegato; sul
    /// telefono a tocco la riga del titolo, `paint_riga`).
    /// Foglio davanti a tutto schermo con la barra delle isole: i suoi comandi stanno nell'isola
    /// dell'app (come iPadOS), non nell'intestazione.
    fn full_isola(&self) -> Option<usize> {
        self.top_index().filter(|&i| self.menu_alto() && self.wins[i].full && !self.bare(i) && !self.ia_vista())
    }

    /// Dove comincia l'intestazione dopo i comandi della finestra (a sinistra col sigillo).
    pub(crate) fn head_x0(&self, f: &Rect) -> i32 {
        if self.seal() && !self.pollice() { (self.lights(f)[2].r() + 4).max(f.x) } else { f.x }
    }

    /// Passaggio del puntatore sul comando `k` del foglio `id`: 0..=255 in 150 ms, e indietro.
    fn ctl_t(&self, id: u32, k: usize) -> i32 {
        let e = |t: u32| (self.now.wrapping_sub(t).min(150) * 255 / 150) as i32;
        match self.ctl {
            [(a, ka, t0), _] if (a, ka) == (id, k + 1) => e(t0),
            [_, (b, kb, t1)] if (b, kb) == (id, k + 1) => 255 - e(t1),
            _ => 0,
        }
    }

    /// Dal bordo al primo puntino della presa: sulla diagonale, a 6 dentro la curva dell'angolo.
    pub(crate) fn presa_o(&self) -> i32 {
        let r = self.win_rad();
        r - (r - 6) * 181 / 256
    }

    /// Raggio degli angoli del foglio: coi tre cerchi è concentrico al primo (20 di base).
    pub(crate) fn win_rad(&self) -> i32 {
        if self.seal() && !self.pollice() { (self.th.radius + 6).min(self.th.head_h / 2) } else { self.th.radius }
    }

    fn seal(&self) -> bool {
        self.cfg.buttons == ButtonStyle::Seal || self.pollice()
    }

    /// Altezza della fascia con i pulsanti della finestra.
    fn head_h(&self) -> i32 {
        if self.pollice() {
            self.th.head_h + 12
        } else if self.seal() {
            self.th.head_h
        } else {
            self.th.title_h
        }
    }

    /// Intestazione ritirata a striscia (`App::head_slim`): solo scrivania e tablet, col sigillo.
    pub(super) fn slim(&self, i: usize) -> bool {
        self.seal() && !self.pollice() && self.wins[i].app.head_tool() && self.wins[i].app.head_slim()
    }

    /// Dal bordo alto al contenuto: con il sigillo, intestazione più barra dei comandi dell'app.
    fn top_h(&self, i: usize) -> i32 {
        if self.bare(i) {
            return 0;
        }
        if !self.seal() {
            return self.th.title_h;
        }
        if self.slim(i) {
            return SLIM;
        }
        self.fascia_h(i) + self.head_h() + self.righe_h(i) + if self.wins[i].app.has_toolbar() && !self.wins[i].app.head_tool() { self.th.title_h * (1024 - self.su_e(i).0) / 1024 } else { 0 }
    }

    /// L'intestazione sta sopra al contenuto e va e viene (`App::sotto_testa`): quanto si vede. Il puntatore fuori la toglie,
    /// se il video va.
    pub(super) fn velata(&self, i: usize) -> Option<i32> {
        if self.wins[i].full || !self.seal() || self.pollice() || self.wins[i].stack != 0 {
            return None;
        }
        self.wins[i].app.sotto_testa()
    }

    /// Quanto spazio toglie l'intestazione al contenuto.
    pub(super) fn testa_h(&self, i: usize) -> i32 {
        if self.velata(i).is_some() { 0 } else { self.top_h(i) }
    }

    /// Barra unica: quanto la riga degli strumenti è salita nell'intestazione (0..=1024, 200 ms come
    /// la data nella barra di sistema) e il tempo verso su, senza l'ease. Scendere è la salita
    /// all'indietro.
    fn su_e(&self, i: usize) -> (i32, i32) {
        self.unica(i).map_or((0, 0), |(su, t0, ..)| {
            let t = self.now.wrapping_sub(t0).min(200) as i32 * 1024 / 200;
            let t = if su { t } else { 1024 - t };
            (ease(t, false), t)
        })
    }

    /// La barra unica del foglio `i`, dove vale.
    fn unica(&self, i: usize) -> Option<(bool, u32, Rect, [i32; 5])> {
        self.wins[i].unica.filter(|_| self.unica_qui() && self.seal() && !self.slim(i))
    }

    /// La barra unica è delle finestre col puntatore: scrivania e tablet (il telefono ha la sua riga
    /// del titolo, terminale e tasti la loro griglia).
    fn unica_qui(&self) -> bool {
        matches!(self.forma, Forma::Scrivania | Forma::Tablet)
    }

    /// La riga salita del foglio `i` (solo tutta su) e lo scarto verso il suo posto nell'area
    /// dell'app, per darle il clic.
    /// La casella di Cerca del foglio `i` prende o lascia i tasti; l'app lo sa (`App::cerca_su`).
    fn cerca_su(&mut self, i: usize, su: bool) {
        if self.wins[i].cerca != su {
            self.wins[i].cerca = su;
            self.wins[i].app.cerca_su(su);
        }
    }

    fn riga_alta(&self, i: usize) -> Option<(Rect, (i32, i32))> {
        let (f, e, q) = (self.wins[i].frame, self.su_e(i).0, self.area_app(i));
        let (su, _, b, v) = self.unica(i)?;
        let r = match (su, e) {
            (true, 1024) if !self.wins[i].sopra => Rect::new(f.x + b.x, f.y + b.y, b.w, b.h),
            // Nel foglio diviso, se non è salita, sta sopra a tutte e due le metà.
            (false, 0) if self.divide(i) => self.riga_divisa(i, v),
            _ => return None,
        };
        Some((r, (q.x + v[0] - r.x, q.y - v[4] + v[1] - r.y)))
    }

    /// Foglio a schermo intero senza intestazione né riga in fondo (`App::bare`).
    pub(super) fn bare(&self, i: usize) -> bool {
        self.wins[i].full && self.wins[i].app.bare()
    }

    /// Pulsanti della finestra in ordine [chiudi, riduci, massimizza].
    fn lights(&self, f: &Rect) -> [Rect; 3] {
        if self.pollice() {
            // Telefono a tocco: niente sigillo né angolo; si chiude dal ☰ o dai fogli aperti.
            return [Rect::new(-9999, -9999, 0, 0); 3];
        }
        if self.seal() && self.menu_alto() && self.wins.iter().any(|w| w.full && w.frame == *f) {
            return [Rect::new(-9999, -9999, 0, 0); 3];
        }
        if self.seal() {
            // A sinistra tre cerchi pieni (Ivan 21/12/2026, «Corallo, ambra, luce»): larghi metà
            // dell'intestazione, il primo concentrico all'angolo del foglio; prese alte quanto
            // l'intestazione. Si ingrandisce anche col doppio clic sul titolo.
            let h = self.th.head_h;
            let w = h * 5 / 8;
            let x = f.x + h / 2 - w / 2;
            return [Rect::new(x, f.y, w, h), Rect::new(x + w, f.y, w, h), Rect::new(x + 2 * w, f.y, w, h)];
        }
        let cy = f.y + self.th.title_h / 2;
        if self.cfg.buttons == ButtonStyle::Flat || self.cfg.buttons == ButtonStyle::Boxed {
            // GNOME/KDE: cerchi simbolici a destra, ordine visivo riduci, massimizza, chiudi.
            let d = (self.th.title_h * 55 / 100).clamp(16, 24);
            let gap = 6;
            if self.cfg.buttons_left {
                let x0 = f.x + 10;
                return [Rect::new(x0, cy - d / 2, d, d), Rect::new(x0 + d + gap, cy - d / 2, d, d), Rect::new(x0 + 2 * (d + gap), cy - d / 2, d, d)];
            }
            let x2 = f.r() - 10 - d;
            return [Rect::new(x2, cy - d / 2, d, d), Rect::new(x2 - 2 * (d + gap), cy - d / 2, d, d), Rect::new(x2 - d - gap, cy - d / 2, d, d)];
        }
        let d = if self.cfg.buttons == ButtonStyle::Large { 16 } else { 12 };
        let gap = 8;
        let x0 = if self.cfg.buttons_left { f.x + 13 } else { f.r() - 13 - 3 * d - 2 * gap };
        let mut r = [Rect::default(); 3];
        for (i, rr) in r.iter_mut().enumerate() {
            *rr = Rect::new(x0 + i as i32 * (d + gap), cy - d / 2, d, d);
        }
        if !self.cfg.buttons_left {
            r = [Rect::new(x0 + 2 * (d + gap), cy - d / 2, d, d), Rect::new(x0, cy - d / 2, d, d), Rect::new(x0 + d + gap, cy - d / 2, d, d)];
        }
        r
    }

    /// Pulsante ☰ con i menu dell'app (q027: menu dentro la finestra), accanto ai pulsanti.
    fn menu_button(&self, f: &Rect) -> Option<Rect> {
        if self.pollice() {
            return Some(Rect::new(f.r() - 48, f.y + (self.head_h() - 44) / 2, 44, 44));
        }
        if self.menu_alto() {
            return None;
        }
        if self.seal() {
            let d = self.th.head_h * 6 / 10;
            return Some(Rect::new(f.r() - d - 10, f.y + (self.th.head_h - d) / 2, d, d));
        }
        let l = self.lights(f);
        let d = l[0].w;
        let edge = l.iter().map(|r| r.x).min().unwrap();
        Some(if self.cfg.buttons_left { Rect::new(l.iter().map(|r| r.r()).max().unwrap() + 8, l[0].y, d, d) } else { Rect::new(edge - d - 12, l[0].y, d, d) })
    }

    /// Larghezza occupata dai pulsanti (e dal ☰) sul lato della barra del titolo.
    fn chrome_w(&self, f: &Rect) -> i32 {
        if self.seal() {
            return f.r() - self.menu_button(f).map_or(self.lights(f)[1].x, |m| m.x) + 8;
        }
        let l = self.lights(f);
        let mut r = Rect::default();
        for x in l.iter() {
            r = r.union(x);
        }
        if let Some(m) = self.menu_button(f) {
            r = r.union(&m);
        }
        r.w + 20
    }

    /// Dove scrive la persona: serve al telefono a tasti per far funzionare le cifre come lettere.
    pub fn scrive(&self) -> bool {
        match self.overlay {
            Overlay::Indice | Overlay::Launcher | Overlay::Lock | Overlay::Admin => true,
            Overlay::None => self.top_index().is_some_and(|i| self.wins[i].cerca || self.wins[i].app.typing()),
            _ => false,
        }
    }

    /// ☰ del foglio `id`: dal clic, da Alt da solo o da Start sul pad (docs/forme.md).
    fn hamburger(&mut self, id: u32) {
        self.autosave(id);
        let Some(i) = self.index(id) else { return };
        let items = self.hamburger_items(i);
        let Some(mb) = self.menu_button(&self.wins[i].frame) else {
            // Menu in alto: lo stesso elenco si apre sotto il nome dell'app nella barra.
            let x = self.measure(|d, p| d.bar_items(p)).into_iter().find(|(_, k)| *k == 1).map_or(0, |(r, _)| r.x);
            return self.open_context(items, x, self.th.bar_h + 2, Some(id));
        };
        let ax = if self.cfg.buttons_left { mb.x } else { mb.r() - 220 };
        self.open_context(items, ax, mb.b() + 4, Some(id));
    }

    /// I comandi che il sistema aggiunge a ogni documento: nel ☰ e nella casella Cerca.
    fn del_foglio(&self, i: usize) -> Vec<MenuItem> {
        let mut v = self.voci_divisa(i);
        if let Some(f) = self.wins[i].doc {
            v.insert(0, MenuItem::new("Sigilla una versione", "Ctrl S", 44).sym(Sym::Check));
            v.insert(1, self.voce_versioni(f));
        }
        v.extend(self.voce_stampa(i));
        v
    }

    /// Menu dell'app, appiattito per il pulsante ☰ (titoli di sezione non selezionabili).
    /// In cima al massimo 4 frequenti, fermi per la sessione, e «Cerca un comando»; poi tutti i comandi.
    fn hamburger_items(&self, i: usize) -> Vec<MenuItem> {
        let k = self.wins[i].app.kind();
        let menus = self.wins[i].app.menus(&self.fs);
        let all: Vec<MenuItem> = menus.iter().flat_map(|m| m.1.iter().cloned()).collect();
        let mut v = self.frequent(k, &all);
        if !v.is_empty() {
            v.insert(0, MenuItem::new("Frequenti", "", 0).enabled(false));
            v.push(MenuItem::sep());
        }
        v.push(MenuItem::new("Cerca un comando…", "", 43).sym(Sym::Search));
        v.extend(self.del_foglio(i));
        for (title, items) in menus {
            v.push(MenuItem::sep());
            v.push(MenuItem::new(title, "", 0).enabled(false));
            v.extend(items);
        }
        v.push(MenuItem::sep());
        v.push(MenuItem::new("Che cos'è?", "Maiusc F1", 42).sym(Sym::Eye));
        v.push(MenuItem::new("Scorciatoie da tastiera", "", 40).sym(Sym::Keyboard));
        v.push(MenuItem::new(&format!("{} {}", crate::lang::tr("Informazioni su"), k.name()), "", 10).sym(Sym::Info));
        v.push(MenuItem::new("Chiudi", "Ctrl W", 950).sym(Sym::Close));
        v
    }

    /// Menu della finestra (clic destro sull'intestazione o sulla linguetta, sigillo tenuto): forma,
    /// tavoli, poi Informazioni e Chiudi in fondo come in ogni menu di un oggetto, Termina per ultimo.
    /// Righe sotto il foglio per l'app `k`: la sua scelta, o quella di base.
    pub(crate) fn sotto_di(&self, k: AppKind) -> u32 {
        self.sotto_app.iter().find(|s| s.0 == k).map_or(self.cfg.sotto, |s| s.1 as u32)
    }

    fn window_menu(&self, i: usize) -> Vec<MenuItem> {
        let w = &self.wins[i];
        let mut v = vec![
            MenuItem::new("Riduci", "Super ↓", 20).sym(Sym::Minus),
            MenuItem::new(if w.saved.is_some() { "Ripristina" } else { "Massimizza" }, "Super ↑", 21).sym(Sym::Fullscreen),
            MenuItem::new("Schermo intero", "F11", 22).sym(Sym::Display),
            MenuItem::new("Affianca a sinistra", "Super ←", 23).sym(Sym::Split),
            MenuItem::new("Affianca a destra", "Super →", 24).sym(Sym::Split),
            MenuItem::sep(),
            MenuItem::new("Tavolo successivo", "", 25).sym(Sym::Spaces),
        ];
        v.splice(5..5, self.voci_divisa(i));
        if w.stack != 0 {
            v.insert(5, MenuItem::new("Riga delle schede", "", RIGA_SCHEDE).on(self.nascosti.contains(&(w.app.kind(), RIGA_SCHEDE))));
            v.insert(5, MenuItem::new(if w.fissa { "Libera la scheda" } else { "Fissa la scheda" }, "", FISSA));
            v.insert(5, MenuItem::new("Separa dal fascicolo", "", 29).sym(Sym::Split));
        }
        if self.under(i).is_some() {
            v.insert(5, MenuItem::new("Unisci al foglio dietro", "", 31).sym(Sym::Columns));
        }
        for s in 0..self.spaces {
            v.push(MenuItem::new(&self.space_name(s), "", 960 + s as u16).sym(Sym::Spaces).on(w.space == s));
        }
        v.push(MenuItem::sep());
        let kind = w.app.kind();
        for (n, l) in ["Sempre chiara", "Sempre scura"].into_iter().enumerate() {
            v.push(MenuItem::new(l, "", LUCE + n as u16).sym([Sym::Sun, Sym::Moon][n]).on(self.luci.contains(&(kind, n == 1))));
        }
        // Quali strumenti nel titolo, quante righe in fondo (Ivan 21/12/2026).
        if !self.pollice() {
            v.push(MenuItem::sep());
            v.push(MenuItem::new("Personalizza la barra…", "", barra::PERSONALIZZA).sym(Sym::Sliders));
        }
        v.push(MenuItem::sep());
        v.push(MenuItem::new("Informazioni", "", 26).sym(Sym::Info));
        v.push(MenuItem::new("Chiudi", "Ctrl W", 950).sym(Sym::Close));
        v.push(MenuItem::sep());
        v.push(MenuItem::new("Termina", "", 951).sym(Sym::Close));
        v
    }

    fn press(&mut self, x: i32, y: i32) {
        self.left = true;
        let clicks = if self.now.wrapping_sub(self.last_click.0) < 450 && (x - self.last_click.1).abs() < 5 && (y - self.last_click.2).abs() < 5 { self.last_click.3 + 1 } else { 1 };
        self.last_click = (self.now, x, y, clicks);
        (self.scene_ok, self.dock_foc) = (false, 0);
        self.spiega_via();
        let mods = self.mods;
        if self.isola && self.overlay == Overlay::None && !(y < self.th.bar_h && x < self.w / 3) {
            self.isola = false;
        }
        if self.stato_lungo && !(y < self.th.bar_h && x > self.w * 2 / 3) {
            self.stato_lungo = false;
        }
        // Telefono a tocco: la striscia in fondo e il bordo sinistro sono dei gesti (`gesto`).
        if self.lineetta() && !matches!(self.overlay, Overlay::Lock | Overlay::Admin) && (y >= self.h - LINEETTA || x < 8 && y > self.th.bar_h) {
            self.drag = Drag::Gesto { x, y, su: y >= self.h - LINEETTA, fermo: self.now };
            return;
        }
        if self.campo_di_sistema().is_some_and(|c| c.sotto(x, y)) && !self.aiuto.asking {
            let shift = mods.shift;
            let c = self.campo_di_sistema().unwrap();
            if c.vista.borrow().canc.contains(x, y) {
                return self.key(Key::Backspace, ui::TUTTO);
            }
            c.premi(x, y, shift, clicks);
            self.drag = Drag::Campo { id: 0, x, y };
            return;
        }
        if self.comandi_premi(x, y) {
            return;
        }
        match self.overlay {
            Overlay::Lock => return self.blocco_premi(x, y),
            Overlay::Admin => return,
            _ if self.aiuto.asking || self.aiuto.card.is_some() => return self.ask_press(x, y),
            Overlay::Menu(_) | Overlay::Context => {
                if let Some((_, v)) = self.measure(|d, p| d.accanto_layout(p)).filter(|l| l.0.contains(x, y)) {
                    if let Some(k) = v.iter().position(|q| q.contains(x, y)) {
                        self.accanto_scelta(k);
                    }
                    return;
                }
                let dentro = self.menu_sotto(x, y);
                if let Some((d, Some(i))) = dentro.filter(|&(d, i)| i.is_some_and(|i| self.ramo(i, d).1)) {
                    return self.entra_ramo(d, i, false);
                }
                if let Some(it) = self.menu_hit(x, y) {
                    if it.id == APRI_CON && self.overlay == Overlay::Context {
                        return self.entra_accanto(false);
                    }
                    self.chiudi_menu();
                    self.isola = false;
                    self.run(it);
                    return;
                }
                if y < self.th.bar_h {
                    if let Some(k) = self.bar_hit(x) {
                        if Overlay::Menu(k) == self.overlay {
                            self.overlay = Overlay::None;
                            return;
                        }
                        self.bar_click(k);
                        return;
                    }
                }
                self.chiudi_menu();
                // Fuori dal menu il clic prosegue sotto, ma non sulla pagina dell'Indice.
                if dentro.is_some() || self.overlay == Overlay::Indice {
                    return;
                }
            }
            Overlay::Indice => return self.ia_press(x, y),
            Overlay::Capture => {
                self.capture_press(x, y);
                return;
            }
            Overlay::QuickLook => {
                if self.ql_press(x, y) {
                    return;
                }
            }
            Overlay::Launcher => {
                if self.launcher_rect().contains(x, y) {
                    self.launcher_click(x, y);
                    return;
                }
                self.overlay = Overlay::None;
                let (items, _) = self.dock_layout();
                if items.iter().any(|(d, r)| matches!(d, DockItem::Launchpad) && r.contains(x, y)) {
                    return;
                }
            }
            Overlay::Mission => {
                self.mission_press(x, y);
                return;
            }
            Overlay::Switcher => {
                if let Some(i) = self.switcher_hit(x, y) {
                    self.switch_sel = i;
                    self.commit_switch();
                } else {
                    self.overlay = Overlay::None;
                }
                return;
            }
            Overlay::Control => {
                if self.control_rect().contains(x, y) {
                    self.control_click(x, y);
                    return;
                }
                self.overlay = Overlay::None;
                if y < self.th.bar_h {
                    return;
                }
            }
            Overlay::Lavori => {
                if self.lavori_press(x, y) {
                    return;
                }
                self.overlay = Overlay::None;
                if y < self.th.bar_h {
                    return;
                }
            }
            Overlay::Colore => {
                if self.colore_press(x, y, clicks) {
                    return;
                }
                self.overlay = Overlay::None;
                return;
            }
            Overlay::Barra => {
                if self.cassetto_press(x, y) {
                    return;
                }
                self.overlay = Overlay::None;
            }
            Overlay::Notifications => {
                if self.giorno_layout().r.contains(x, y) {
                    if !self.dito_premi(0, x, y) {
                        self.notif_click(x, y);
                    }
                    return;
                }
                self.overlay = Overlay::None;
                if y < self.th.bar_h {
                    return;
                }
            }
            Overlay::None => {}
        }
        // Un cartellino apre la sua app dove serve: Orologio sui timer.
        if self.cartellini_rects(self.cartellini().len()).iter().any(|r| r.contains(x, y)) {
            let id = self.open(AppKind::Clock, None);
            if let Some(i) = self.index(id) {
                self.wins[i].app.go("timer");
            }
            return;
        }
        if self.svuota.is_some() && !self.pagina() && self.annulla_rect().contains(x, y) {
            let v = self.svuota.as_ref().map_or_else(Vec::new, |s| s.1.clone());
            return self.chiedi_svuota(v);
        }
        if self.avviso.is_some() && !self.pagina() && self.annulla_rect().contains(x, y) {
            return self.annulla_diario();
        }
        // «Foglio chiuso · Annulla»: un clic lo riapre com'era.
        if self.closed_rect().is_some_and(|r| r.contains(x, y)) {
            self.reopen_closed();
            return;
        }
        // Toast: un clic apre il centro notifiche.
        if self.toast_rect().map_or(false, |r| r.contains(x, y)) {
            self.toasts.clear();
            self.show_overlay(Overlay::Notifications);
            return;
        }
        if self.rec.is_some() && self.acceso().is_empty() && self.rec_button().contains(x, y) {
            self.stop_recording();
            return;
        }
        // Anteprime dei fogli: un clic apre quel foglio, il cerchio rosso lo chiude.
        if let Some((_, v)) = self.anteprime().filter(|c| c.0.contains(x, y)) {
            if let Some(&(id, r)) = v.iter().find(|e| e.1.contains(x, y)) {
                self.anteprima = None;
                if (x - r.r() + 18).pow(2) + (y - r.y - 16).pow(2) <= 144 {
                    self.close(id);
                } else {
                    self.focus_id(id);
                }
            }
            return;
        }
        self.anteprima = None;
        if let Some((f, _)) = self.cap_thumb {
            if self.cap_thumb_rect().contains(x, y) {
                self.cap_thumb = None;
                self.open_file(f);
                return;
            }
        }
        // Un menu aperto da un programma ospitato: il clic è suo, e altrove lo chiude.
        if let Some(i) = self.top_index().filter(|&i| !self.wins[i].app.sopra().is_empty()) {
            let (suo, id) = (self.sopra_at(x, y).is_some(), self.wins[i].id);
            let mut cx = ctx!(self);
            self.wins[i].app.down(&mut cx, x, y, clicks, mods);
            if suo {
                self.drag = Drag::App { id };
                return self.process_reqs();
            }
            self.wins[i].app.up(&mut cx, x, y);
            if self.wins[i].frame.contains(x, y) && y >= self.wins[i].frame.y + self.top_h(i) {
                return;
            }
        }
        // Barra dei menu.
        if self.bar_visible() && y < self.bar_cover() {
            if let Some(k) = self.bar_hit(x) {
                self.bar_click(k);
            }
            return;
        }
        // Dock.
        if self.dock_visible() {
            if let Some(&(s, _)) = self.pallini_tavoli().iter().find(|e| e.1.inset_xy(-3, -6).contains(x, y)) {
                self.go_space(s);
                return;
            }
            let (items, dock) = self.dock_layout();
            if dock.inset(-2).contains(x, y) && self.sulle_isole(x, y) {
                if let Some((it, _)) = items.iter().find(|(_, r)| r.inset(-3).contains(x, y)) {
                    match *it {
                        DockItem::App(k) if self.cfg.dock != DockPos::Panel || true => self.drag = Drag::Dock { k, x, y, moving: false },
                        other => self.dock_click(other),
                    }
                }
                return;
            }
        }
        // Finestre.
        if let Some(i) = self.win_at(x, y) {
            let topi = self.top_index();
            if Some(i) != topi {
                self.raise(i);
            }
            let i = self.wins.len() - 1;
            let id = self.wins[i].id;
            let f = self.wins[i].frame;
            let e = self.edge_at(&f, x, y);
            if e != 0 && !self.wins[i].full && !self.forma.fissa() && !self.wins[i].app.rigida() {
                self.drag = Drag::Resize { id, edge: e, start: f, mx: x, my: y };
                return;
            }
            if let Some((k, w)) = self.bordo_at(x, y) {
                let alto = self.posti_di(self.wins[i].app.kind())[2] == ui::INTERO;
                match k {
                    _ if clicks != 2 => self.drag = Drag::Bordo { id, k: k.min(2), da: match k { 0 => x - w, 1 => x + w, _ => y + w } },
                    3 if !alto => self.allarga(id, 2, ui::INTERO),
                    _ => self.allarga(id, k.min(2), 0),
                }
                return self.touched(id);
            }
            if self.suggeriti_premi(i, x, y) || self.campo_premi(i, x, y, clicks) || self.scelti_premi(i, x, y) || self.fatto_premi(i, x, y) || self.dito_premi(id, x, y) {
                return self.touched(id);
            }
            // Con il sigillo la barra dei comandi dell'app sta sotto l'intestazione.
            let head = y < f.y + self.head_h();
            let testa = y < f.y + self.head_h() + self.righe_h(i);
            if self.slim(i) && y < f.y + SLIM {
                let mut cx = ctx!(self);
                self.wins[i].app.toolbar_down(&mut cx, x, y);
                self.process_reqs();
                return self.touched(id);
            }
            let sotto = f.y + self.top_h(i);
            if y >= sotto - self.fascia_h(i) && y < sotto {
                return self.fascia_press(i, x, y);
            }
            if y < sotto {
                let l = self.lights(&f);
                if head && l[0].inset(-2).contains(x, y) {
                    if self.seal() {
                        self.drag = Drag::Seal { id, t0: self.now };
                    } else {
                        self.close(id);
                    }
                    return;
                }
                if head && l[1].inset(-2).contains(x, y) {
                    self.minimize(id);
                    return;
                }
                if head && l[2].inset(-2).contains(x, y) {
                    if self.cfg.max_simple {
                        self.zoom(id);
                    } else {
                        self.toggle_full(id);
                    }
                    return;
                }
                if self.menu_button(&f).is_some_and(|m| head && m.inset(-2).contains(x, y)) {
                    return self.hamburger(id);
                }
                // Barra unica: la riga salita riceve il clic come al suo posto (File passa da `zone`).
                if let Some((_, d)) = self.riga_alta(i).filter(|(r, _)| head && r.contains(x, y) && !self.wins[i].app.has_toolbar()) {
                    {
                        let mut cx = ctx!(self);
                        self.wins[i].app.down(&mut cx, x + d.0, y + d.1, clicks, mods);
                    }
                    self.process_reqs();
                    return self.touched(id);
                }
                // Glifo (il foglietto del documento), linguette del fascicolo, verbi della zona libera.
                if let Some(h) = self.head_at(i, x, y).filter(|_| testa && self.seal()) {
                    return self.head_click(id, h);
                }
                let tool = self.wins[i].app.has_toolbar() && if self.seal() { !testa || self.wins[i].zone.contains(x, y) || self.wins[i].lead.contains(x, y) } else { matches!(self.cfg.title, TitleAlign::Toolbar | TitleAlign::Center) };
                if tool {
                    let consumed = {
                        let mut cx = ctx!(self);
                        self.wins[i].app.toolbar_down(&mut cx, x, y)
                    };
                    if consumed {
                        self.process_reqs();
                        return self.touched(id);
                    }
                }
                if clicks >= 2 {
                    self.zoom(id);
                    return;
                }
                if !self.wins[i].full && !self.forma.fissa() {
                    self.drag = Drag::Move { id, dx: x - f.x, dy: y - f.y };
                }
                return;
            }
            if y >= f.b() - self.foot_h(i) {
                return;
            }
            self.cerca_su(i, false);
            if self.prova_premi(i, x, y) || self.divisa_premi(i, x, y, clicks) {
                return self.touched(id);
            }
            {
                let mut cx = ctx!(self);
                self.wins[i].app.down(&mut cx, x, y, clicks, mods);
            }
            self.drag = Drag::App { id };
            self.process_reqs();
            return self.touched(id);
        }
        // Scrivania: icone.
        self.desk_sel = None;
        if self.cfg.desktop_icons {
            if let Some((f, _)) = self.desk_icons().into_iter().find(|(_, r)| r.contains(x, y)) {
                self.desk_sel = Some(f);
                if clicks >= 2 {
                    self.open_file(f);
                } else {
                    self.drag = Drag::Icon { id: f };
                }
            }
        }
    }

    fn drag_to(&mut self, x: i32, y: i32) {
        self.scene_ok = false;
        match self.drag {
            Drag::Gesto { ref mut fermo, .. } => *fermo = self.now,
            Drag::Scheda(q) => self.porta_scheda(q, x, y),
            Drag::Voce(q) => self.porta_voce(q, x, y),
            Drag::Riga(q) => self.dito_tira(q, x, y),
            Drag::Move { id, dx, dy } => {
                if let Some(i) = self.index(id) {
                    let wk = self.work();
                    let w = &mut self.wins[i];
                    if let Some(s) = w.saved.take() {
                        // Uscire dal tiling riporta la dimensione salvata sotto il puntatore.
                        let k = dx * 1024 / w.frame.w.max(1);
                        w.frame = Rect::new(x - s.w * k / 1024, y - dy, s.w, s.h);
                        let ndx = x - w.frame.x;
                        self.drag = Drag::Move { id, dx: ndx, dy };
                        return;
                    }
                    w.frame.x = x - dx;
                    w.frame.y = (y - dy).max(self.th.bar_h);
                    let half_w = wk.w / 2 - 6;
                    let half_h = wk.h / 2 - 6;
                    let corner = |left: bool, top: bool| Rect::new(if left { wk.x + 4 } else { wk.x + wk.w / 2 + 2 }, if top { wk.y + 4 } else { wk.y + wk.h / 2 + 2 }, half_w, half_h);
                    let near_top = y <= self.th.bar_h + 1;
                    let near_bot = y >= self.h - 3;
                    self.snap_preview = if self.cfg.tiling {
                        if x <= 2 && (near_top || y <= wk.y + 40) {
                            Some(corner(true, true))
                        } else if x <= 2 && near_bot {
                            Some(corner(true, false))
                        } else if x >= self.w - 3 && (near_top || y <= wk.y + 40) {
                            Some(corner(false, true))
                        } else if x >= self.w - 3 && near_bot {
                            Some(corner(false, false))
                        } else if x <= 2 {
                            Some(Rect::new(wk.x + 4, wk.y + 4, wk.w / 2 - 6, wk.h - 8))
                        } else if x >= self.w - 3 {
                            Some(Rect::new(wk.x + wk.w / 2 + 2, wk.y + 4, wk.w / 2 - 6, wk.h - 8))
                        } else if y <= self.th.bar_h + 1 {
                            Some(wk.inset(4))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    // Sull'intestazione di un altro foglio: al rilascio si fa un fascicolo.
                    let join = self.join_target(id, x, y);
                    if join != self.fogli.join {
                        self.fogli.join = join;
                        self.scene_ok = false;
                    }
                    if join.is_some() {
                        self.snap_preview = None;
                    }
                }
            }
            Drag::Resize { id, edge, start, mx, my } => {
                if let Some(i) = self.index(id) {
                    let (minw, minh) = self.wins[i].app.min_size();
                    // Di un programma ospitato si sa quanto vuole per il contenuto.
                    let minh = minh + if let AppKind::Pkg(_) = self.wins[i].app.kind() { self.top_h(i) + self.foot_h(i) } else { 0 };
                    let (minw, minh) = (minw.min(self.w - 20), minh.min(self.h - 60));
                    let (ddx, ddy) = (x - mx, y - my);
                    let mut f = start;
                    if edge & 1 != 0 {
                        let nw = (start.w - ddx).max(minw);
                        f.x = start.r() - nw;
                        f.w = nw;
                    }
                    if edge & 2 != 0 {
                        f.w = (start.w + ddx).max(minw);
                    }
                    if edge & 4 != 0 {
                        let nh = (start.h - ddy).max(minh);
                        f.y = (start.b() - nh).max(self.th.bar_h);
                        f.h = start.b() - f.y;
                    }
                    if edge & 8 != 0 {
                        f.h = (start.h + ddy).max(minh);
                    }
                    self.wins[i].frame = f;
                    self.wins[i].saved = None;
                }
            }
            Drag::App { id } => {
                if let Some(i) = self.index(id) {
                    let mut cx = ctx!(self);
                    self.wins[i].app.drag(&mut cx, x, y);
                }
            }
            Drag::Meta { id } => self.tira_filo(id, x, y),
            Drag::Bordo { id, k, da } => {
                let w = match k { 0 => x - da, 1 => da - x, _ => da - y };
                // Premuto e fermo non è una scelta: resta la misura di partenza.
                if self.bordi.iter().any(|b| b.0 == id && b.1 == k && b.3 != w) {
                    self.allarga(id, k, w.max(1));
                }
            }
            Drag::Campo { id, x: px, y: py } => {
                let c = match self.index(id) {
                    Some(i) => self.wins[i].campo_in(px, py),
                    None => self.campo_di_sistema(),
                };
                if let Some(c) = c {
                    c.trascina(x, y);
                }
            }
            Drag::Slider(k) => self.control_slider(k, x),
            Drag::Colore(k) => self.colore_muovi(k, x, y),
            Drag::Player(t, q) => {
                player::premi(&mut self.media, t, q, x);
                self.scene_ok = false;
            }
            Drag::None if self.overlay == Overlay::QuickLook => self.ql_drag(x),
            Drag::None if self.overlay == Overlay::Capture => {
                if let Some((sx, sy)) = self.cap_drag {
                    self.cap_sel = Some(Rect::new(sx.min(x), sy.min(y), (x - sx).abs(), (y - sy).abs()));
                }
            }
            Drag::Dock { k, x: sx, y: sy, moving } => {
                if moving || crate::stile::mosso(x - sx, y - sy) {
                    self.drag = Drag::Dock { k, x: sx, y: sy, moving: true };
                    self.posto_segui(k);
                }
            }
            Drag::Indice { che, x: sx, y: sy, moving: false } if crate::stile::mosso(x - sx, y - sy) => {
                self.drag = Drag::Indice { che, x: sx, y: sy, moving: true };
            }
            Drag::Pagina { x: sx, da, t0, moving } if moving || (x - sx).abs() > 8 => {
                self.drag = Drag::Pagina { x: sx, da, t0, moving: true };
                self.ia_tira(sx, da, x);
            }
            _ => {}
        }
        self.porta_passo();
    }

    fn release(&mut self, x: i32, y: i32) {
        self.left = false;
        self.scene_ok = false;
        self.ql_up();
        if self.overlay == Overlay::Capture && self.cap_drag.take().is_some() {
            // Senza barra (Cmd+Maiusc+4): al rilascio si cattura subito la selezione.
            if !self.cap_bar {
                if let Some(r) = self.cap_sel.filter(|r| r.w > 4 && r.h > 4) {
                    self.capture_now(r, false);
                }
            }
            return;
        }
        if let Drag::Gesto { x: x0, y: y0, su, fermo } = self.drag {
            self.drag = Drag::None;
            return self.gesto(x - x0, y - y0, su, self.now.wrapping_sub(fermo) >= 300);
        }
        match self.drag {
            Drag::Seal { id, .. } => {
                if let Some(i) = self.index(id) {
                    if self.lights(&self.wins[i].frame)[0].inset(-2).contains(x, y) {
                        self.close(id);
                    }
                }
            }
            Drag::Move { id, .. } => {
                if let Some(to) = self.fogli.join.take() {
                    self.stack_join(id, to);
                } else if let Some(p) = self.snap_preview.take() {
                    if let Some(i) = self.index(id) {
                        let w = &mut self.wins[i];
                        let old = w.frame;
                        w.frame = p;
                        w.saved = Some(old);
                        self.scivola(i, old);
                    }
                }
            }
            Drag::App { id } => {
                self.porta_lascia();
                if let Some(i) = self.index(id) {
                    let mut cx = ctx!(self);
                    self.wins[i].app.up(&mut cx, x, y);
                }
                self.process_reqs();
            }
            Drag::Mission { id, .. } => {
                // Rilascio su una scrivania in alto: sposta la finestra.
                if let Some(s) = self.mission_space_hit(x, y) {
                    if let Some(i) = self.index(id) {
                        self.wins[i].space = s;
                    }
                }
            }
            Drag::Pagina { da, t0, moving, .. } => {
                self.drag = Drag::None;
                if moving {
                    self.ia_lascia(da, t0);
                }
            }
            Drag::Voce(q) => self.posa_voce(q, x, y),
            Drag::Colore(_) => self.colore_lascia(),
            Drag::Riga(q) => self.dito_lascia(q, x),
            Drag::Indice { che, moving, .. } => {
                self.drag = Drag::None;
                self.ia_release(che, moving, x, y);
            }
            Drag::Dock { k, moving, .. } => {
                if moving {
                    self.posto_lascia(k);
                } else {
                    self.dock_click(DockItem::App(k));
                }
            }
            Drag::Icon { .. } => self.porta_lascia(),
            _ => {}
        }
        self.drag = Drag::None;
    }

    /// Nel Cestino (un'app così si disinstalla), o l'avviso del perché no.
    fn butta(&mut self, v: Vec<Id>) {
        let v: Vec<Id> = v.into_iter().filter(|&f| self.fs.exists(f) && self.fs.trash_it(f).map_err(|e| self.notify(AppKind::Files, &self.fs.display_name(f), e)).is_ok()).collect();
        if let Some(&f) = v.first() {
            let t = if v.len() == 1 { format!("«{}» {}", self.fs.display_name(f), crate::lang::say("nel Cestino", "in the Trash")) } else { format!("{} {}", v.len(), crate::lang::say("elementi nel Cestino", "items in the Trash")) };
            self.segna(Passo::Cestino(v), "Sposta nel Cestino");
            self.avviso = Some((t, self.now));
        }
    }

    fn context_at(&mut self, x: i32, y: i32) -> Option<(Vec<MenuItem>, i32, i32, Option<u32>, bool)> {
        if self.dock_visible() {
            let (items, dock) = self.dock_layout();
            if dock.contains(x, y) && self.sulle_isole(x, y) {
                let (it, r) = items.iter().find(|(_, r)| r.contains(x, y)).copied()?;
                let v = match it {
                    DockItem::App(k) | DockItem::Gruppo(k) => {
                        let mut v = vec![MenuItem::new("Nuova finestra", "", 900)];
                        if self.running(k) {
                            v.push(MenuItem::new("Mostra tutte le finestre", "", 903));
                        }
                        v.push(MenuItem::sep());
                        v.push(if self.pinned.contains(&k) { MenuItem::new("Togli dall'Orizzonte", "", 905) } else { MenuItem::new("Fissa sull'Orizzonte", "", 904) });
                        v.push(MenuItem::new("Informazioni", "", 26).sym(Sym::Info));
                        v.push(MenuItem::new("Impostazioni dell'Orizzonte…", "", 906));
                        if self.running(k) {
                            v.push(MenuItem::sep());
                            v.push(MenuItem::new("Esci", "Ctrl Q", 902));
                        }
                        self.ctx_target = Some(k);
                        v
                    }
                    // Linguetta: il menu della finestra (riduci, massimizza, affianca, tavolo, chiudi).
                    DockItem::Sheet(id) => return Some((self.window_menu(self.index(id)?), r.x, r.y - 8, Some(id), true)),
                    DockItem::Trash => vec![MenuItem::new("Apri", "", 910), MenuItem::new("Svuota il Cestino", "", 911).enabled(!self.fs.trash_items().is_empty())],
                    _ => return None,
                };
                return Some((v, r.x, r.y - 8, None, true));
            }
        }
        if self.overlay == Overlay::Indice {
            return Some((self.ia_voci(x, y), x, y, None, false));
        }
        if let Some(mut i) = self.win_at(x, y) {
            // Alzata va in fondo all'elenco; quella davanti può avere dopo di sé fogli posati.
            if Some(i) != self.top_index() {
                self.raise(i);
                i = self.wins.len() - 1;
            }
            let id = self.wins[i].id;
            if y < self.wins[i].frame.y + self.top_h(i) {
                if let Some(fogli::Head::Sua(k)) = self.head_at(i, x, y) {
                    let mut cx = ctx!(self);
                    self.wins[i].app.scheda(&mut cx, k, true);
                    self.process_reqs();
                    return None;
                }
                if let Some(fogli::Head::Tab(t)) = self.head_at(i, x, y) {
                    return Some((self.menu_scheda(t), x, y, Some(t), false));
                }
                let v = if self.pollice() { None } else { self.menu_verbo(i, x, y) };
                return Some((v.unwrap_or_else(|| self.window_menu(i)), x, y, Some(id), false));
            }
            if y >= self.wins[i].frame.b() - self.foot_h(i) {
                let v = vec![MenuItem::new("Personalizza la barra…", "", barra::PERSONALIZZA).sym(Sym::Sliders)];
                return (!self.pollice()).then_some((v, x, y, Some(id), false));
            }
            if self.sulla_prova(i, x, y) {
                return Some((vec![MenuItem::new("Copia", "", prova::COPIA).sym(Sym::Copy)], x, y, Some(id), false));
            }
            if self.divide(i) && self.divisa_premi(i, x, y, 1) {
                self.drag = Drag::None;
                return None;
            }
            let v = {
                let mut cx = ctx!(self);
                self.wins[i].app.context(&mut cx, x, y)
            };
            self.process_reqs();
            return v.map(|v| (v, x, y, Some(id), false));
        }
        // Icona della scrivania: si sceglie e ha i suoi verbi, come in File.
        if let Some(f) = self.desk_icons().into_iter().find(|e| e.1.contains(x, y)).map(|e| e.0) {
            (self.desk_sel, self.del_menu) = (Some(f), Some(f));
            return Some((self.menu_file(f), x, y, None, false));
        }
        // Scrivania (q050: ancorato al puntatore con offset).
        let mut v = vec![
            MenuItem::new("Nuova cartella", "", 920).sym(Sym::Folder),
            MenuItem::new("Incolla", "Ctrl V", 901).sym(Sym::Paste).enabled(!self.file_clip.0.is_empty()),
            MenuItem::sep(),
            MenuItem::new("Cambia sfondo…", "", 921).sym(Sym::Photo),
            MenuItem::new("Tavoli", "Super Tab", 922).sym(Sym::Spaces),
            MenuItem::new("Ordina per nome", "", 923).sym(Sym::List),
            MenuItem::sep(),
            MenuItem::new("Informazioni su HaikuOS", "", 924).sym(Sym::Info),
        ];
        if let Some(&(_, l)) = self.diario.last() {
            v.insert(0, MenuItem::new(&format!("{} «{}»", crate::lang::tr("Annulla"), crate::lang::tr(l)), "Ctrl Z", 925).sym(Sym::Undo));
        }
        Some((v, x, y, None, false))
    }

    /// Clic destro: la lista dell'oggetto in (x, y), che si sceglie come con un clic (alza la
    /// finestra, seleziona il file); `up` la mette sopra il punto (Orizzonte).
    fn right_click(&mut self, x: i32, y: i32) {
        self.scene_ok = false;
        if self.overlay == Overlay::Context {
            self.chiudi_menu();
        }
        if !matches!(self.overlay, Overlay::None | Overlay::Indice) {
            return;
        }
        let pagina = self.overlay == Overlay::Indice;
        self.del_menu = None;
        if let Some((v, ax, ay, owner, up)) = self.context_at(x, y) {
            if v.is_empty() {
                return;
            }
            self.open_context(v, ax, ay, owner);
            self.menu_row = true;
            self.show_list(ax, ay, up);
            self.ia.menu = pagina;
        }
    }

    /// Mostra la lista del menu in (x, y), dentro lo schermo; l'ordine non si capovolge mai.
    fn show_list(&mut self, x: i32, y: i32, up: bool) {
        self.menu_at = (x + 2, y + 2);
        self.menu_top = 0;
        self.rami.clear();
        self.overlay = Overlay::Context;
        let r = self.menu_rect();
        let nx = if r.r() > self.w - 4 { x - r.w - 2 } else { x + 2 };
        let ny = if up || r.b() > self.h - 4 { y - r.h } else { y + 2 };
        self.menu_at = (nx.max(4), ny.min(self.h - r.h - 2).max(self.th.bar_h));
        self.scene_ok = false;
        // Senza puntatore (console, terminale) la scelta parte dalla prima voce.
        if !self.ingressi.puntatore {
            if let Some((r, _)) = self.menu_rows().into_iter().find(|&(_, i)| self.menu_items[i].enabled && !self.menu_items[i].is_sep()) {
                (self.mx, self.my) = (r.x + 20, r.cy());
            }
        }
    }

    fn open_context(&mut self, items: Vec<MenuItem>, x: i32, y: i32, owner: Option<u32>) {
        self.accanto = None;
        self.menu_items = items;
        self.menu_owner = owner;
        self.menu_veil = false;
        self.menu_row = false;
        self.show_list(x, y, false);
    }

    /// Tasto destro tenuto e portato su una voce del menu: lasciandolo la si sceglie, in un gesto solo. Un
    /// clic normale, o la mano che trema, lascia il menu aperto.
    fn destro_lascia(&mut self, (sx, sy, t0): (i32, i32, u32)) {
        let (x, y) = (self.mx, self.my);
        let scelto = self.overlay == Overlay::Context && self.now.wrapping_sub(t0) >= 250 && (x - sx).abs().max((y - sy).abs()) >= 12;
        if scelto && (self.menu_hit(x, y).is_some() || self.measure(|d, p| d.accanto_layout(p)).is_some_and(|l| l.0.contains(x, y))) {
            self.press(x, y);
            self.release(x, y);
        }
    }

    /// Tasto Menu (e Maiusc+F10): la lista dell'oggetto scelto nel foglio davanti; senza oggetto,
    /// o con Alt+Spazio, quella del foglio.
    fn key_context(&mut self, window: bool) {
        if self.overlay == Overlay::Indice {
            let (x, y) = self.ia_ancora();
            return self.right_click(x, y);
        }
        // Senza fogli: il menu dell'icona scelta con le frecce, se c'è, se no quello della scrivania.
        let Some(i) = self.top_index() else {
            let (x, y) = self.desk_sel.and_then(|f| self.desk_icon_rect(f)).map_or((self.w / 2, self.h / 2), |r| (r.cx(), r.cy()));
            return self.right_click(x, y);
        };
        match self.wins[i].app.anchor().filter(|_| !window) {
            Some((x, y)) => self.right_click(x, y),
            None => {
                let (f, id) = (self.wins[i].frame, self.wins[i].id);
                let v = self.window_menu(i);
                self.open_context(v, f.x + 8, f.y + self.top_h(i), Some(id));
            }
        }
    }

    fn wheel(&mut self, d: i32) {
        self.scene_ok = false;
        if self.overlay == Overlay::Indice {
            return self.ia_wheel(d);
        }
        if self.overlay == Overlay::Launcher {
            let n = self.indice_items().len() as i32;
            self.search_sel = (self.search_sel as i32 - d).clamp(0, (n - 1).max(0)) as usize;
        }
        if let (Overlay::Menu(_) | Overlay::Context, Some((l, _))) = (self.overlay, self.menu_sotto(self.mx, self.my)) {
            self.menu_scorri(l, -d * self.menu_passo().0);
        }
        if self.overlay != Overlay::None {
            return;
        }
        if let Some(i) = self.win_at(self.mx, self.my) {
            if self.mods.shift {
                let (x, y) = (self.mx, self.my);
                let m = self.meta(i);
                let mut cx = ctx!(self);
                return self.wins[i].app_in(m, x, y).wheel_x(&mut cx, x, y, d);
            }
            if self.rotella_schede(i, d) {
                return;
            }
            let (x, y) = (self.mx, self.my);
            if self.wins[i].app.campi().into_iter().any(|c| c.sotto(x, y) && c.rotola(d)) {
                return;
            }
            if self.prova_rotella(i, x, y, d) {
                return;
            }
            let m = self.meta(i);
            let mut cx = ctx!(self);
            self.wins[i].app_in(m, x, y).wheel(&mut cx, x, y, d);
        }
    }

    /// Lo sa il foglio davanti (`App::su`).
    fn tasto_su(&mut self, k: Option<Key>) {
        if let Some(i) = self.top_index() {
            self.wins[i].app.su(&mut ctx!(self), k, self.mods);
        }
    }

    pub fn key(&mut self, k: Key, m: Mods) {
        self.scene_ok = false;
        self.spiega_via();
        // La freccia sparisce mentre si scrive e torna al primo movimento (presentazione: con ogni tasto).
        self.ptr_hide = self.bare_top() || matches!(k, Key::Char(_)) && !self.mods.cmd() && !self.mods.alt && !m.cmd() && !m.alt;
        // Telefono a tasti, schermata di inizio: il tasto destro è «Rubrica».
        if self.forma == Forma::Tastierino && k == Key::Esc && self.overlay == Overlay::None && self.top_index().is_none() {
            self.open(AppKind::Contacts, None);
            return;
        }
        if self.overlay == Overlay::Admin {
            return self.admin_key(k, m);
        }
        // Schermata di blocco: Invio prova la password (senza password entra).
        if self.overlay == Overlay::Lock {
            let names = self.login_names();
            if !self.recovery.is_empty() {
                // Chiave di recupero mostrata: Invio (o Esc) quando è stata scritta.
                if matches!(k, Key::Enter | Key::Esc) {
                    self.recovery.clear();
                    self.overlay = Overlay::None;
                }
            } else if k == Key::Tab && names.len() > 1 {
                self.login_sel = (self.login_sel + 1) % names.len();
                self.query.set("");
                self.lock_msg = "";
                self.reset_pw = None;
            } else if k == Key::Enter {
                let typed = self.query.text.clone();
                self.query.set("");
                let name = names.get(self.login_sel).cloned().unwrap_or_default();
                if let Some(new) = self.reset_pw.take() {
                    // Seconda domanda: password di prima o chiave di recupero.
                    match self.home_op(&name, HomeOp::Reset { key: &typed, new: &new }) {
                        Home::Refused => {
                            self.reset_pw = Some(new);
                            self.lock_msg = "Password di prima o chiave sbagliata";
                        }
                        h => self.enter(h),
                    }
                    return;
                }
                let old = self.acc.encode();
                // Nessuno ha una password: Invio entra come primo amministratore (come prima).
                let (res, pw) = if self.acc.needs_login() { (self.acc.login(&name, &typed, self.now), typed) } else { (Ok(self.acc.first_admin()), String::new()) };
                match res {
                    Ok(uid) => {
                        self.uid = uid;
                        // Hash vecchio rifatto in Argon2id all'accesso: si salva.
                        self.acc_dirty |= self.acc.encode() != old;
                        let name = self.user_name();
                        match self.home_op(&name, HomeOp::Open(&pw)) {
                            Home::Refused => {
                                self.reset_pw = Some(pw);
                                self.lock_msg = "";
                            }
                            h => self.enter(h),
                        }
                    }
                    Err(haiku_accounts::Error::Wait(_)) => self.lock_msg = "Troppi tentativi: attendi",
                    Err(_) => self.lock_msg = "Nome o password errati",
                }
            } else {
                self.query.key(k, m);
            }
            return;
        }
        if k == Key::Esc && (self.porta_rinuncia() || self.posto_rinuncia()) {
            return;
        }
        let cmd = m.cmd();
        // Super è del sistema; Ctrl e i tasti F sono dell'app (docs/carta-e-luce.md §4).
        let sup = m.sup && !m.ctrl && !m.alt;
        // Stamp: barra Cattura (schermo, finestra, zona, registrazione); Maiusc+Stamp: subito tutto lo schermo.
        if k == Key::Print {
            return if m.shift { self.capture_now(Rect::new(0, 0, self.w, self.h), false) } else { self.start_capture(CapMode::Area, true) };
        }
        // Ctrl+Alt+Canc: la schermata del sistema, prima di ogni app (nessuna la riceve).
        if k == Key::Delete && m.ctrl && m.alt {
            return self.system_screen();
        }
        // Ctrl+Maiusc+Esc: chi lavora e quanto pesa, anche quando l'app davanti non risponde.
        if k == Key::Esc && m.ctrl && m.shift && !m.alt {
            return self.menu_action(MONITOR);
        }
        // Alt+F4 chiude il foglio davanti, come ovunque (prima dell'app: F4 in File è il terminale).
        if k == Key::F(4) && m.alt && !m.ctrl && !m.sup && self.overlay == Overlay::None {
            return self.menu_action(950);
        }
        // «Che cos'è?»: Maiusc+F1 lo accende o lo spegne, Esc lo annulla; un tasto chiude la spiegazione.
        if (k == Key::F(1) && m.shift && !m.ctrl && !m.alt) || (k == Key::Esc && self.aiuto.asking) {
            return self.ask();
        }
        if self.aiuto.card.take().is_some() && k == Key::Esc {
            return;
        }
        // Tasto Menu e Maiusc+F10: la lista dell'oggetto scelto; Alt+Spazio: quella del foglio.
        let alt_space = k == Key::Char(' ') && m.alt && !m.ctrl && !m.sup;
        if k == Key::Menu || (k == Key::F(10) && m.shift && !m.ctrl && !m.alt) || alt_space {
            if matches!(self.overlay, Overlay::None | Overlay::Indice) {
                self.key_context(alt_space);
            } else if self.overlay == Overlay::Context {
                self.chiudi_menu();
            }
            return;
        }
        if self.overlay == Overlay::Capture {
            return self.capture_key(k);
        }
        if self.overlay == Overlay::QuickLook {
            return self.ql_key(k, m);
        }
        // A schermo intero F11 è del sistema prima che dell'app: da lì si esce sempre, qualunque cosa
        // l'app disegni (docs/carta-e-luce.md §5, fase 8). Esc esce se l'app non lo usa.
        if k == Key::F(11) && !m.ctrl && !m.alt && !m.sup && self.overlay == Overlay::None && !self.forma.fissa() {
            if let Some(i) = self.top_index().filter(|&i| self.wins[i].full && (!self.bare(i) || matches!(self.wins[i].app.kind(), AppKind::Pkg(_)))) {
                return self.toggle_full(self.wins[i].id);
            }
        }
        if let (Some(i), Key::Char(c), Overlay::None) = (self.top_index(), k, self.overlay) {
            let c = c.to_ascii_lowercase();
            let nel_campo = match c {
                'c' | 'x' | 'v' if m.cmd() && !m.shift && !m.alt => self.campo_appunti(i, c),
                'z' | 'y' if m.ctrl && !m.sup && !m.alt => self.campo_annulla(i, m.shift || c == 'y'),
                _ => false,
            };
            if nel_campo {
                return self.touched(self.wins[i].id);
            }
        }
        if self.suggeriti_tasto(k, m) {
            return self.wins.last().map(|w| w.id).into_iter().for_each(|id| self.touched(id));
        }
        if self.divisa_tasto(k, m) {
            return;
        }
        if self.prova_tasto(k, m) {
            return self.wins.last().map(|w| w.id).into_iter().for_each(|id| self.touched(id));
        }
        // Barra laterale e ispettore: gli stessi tasti in ogni app che li ha.
        let posto = match k {
            Key::F(9) if m == Mods::NONE => Some(0),
            Key::Char('i') if m == (Mods { ctrl: true, alt: true, ..Mods::NONE }) => Some(1),
            _ => None,
        };
        if let (Some(q), Some(i), Overlay::None) = (posto, self.top_index(), self.overlay) {
            if let Some((voce, _)) = self.wins[i].app.lati()[q] {
                let id = self.wins[i].id;
                let mut cx = ctx!(self);
                self.wins[i].app.menu(&mut cx, voce);
                self.process_reqs();
                return self.touched(id);
            }
        }
        // Tasti chiesti dall'app attiva (KDE, GNOME): prima l'app, poi il sistema.
        if let Some(i) = self.top_index().filter(|_| self.claims(k, m)) {
            let id = self.wins[i].id;
            let used = {
                let mut cx = ctx!(self);
                self.wins[i].app.key(&mut cx, k, m)
            };
            self.process_reqs();
            if used {
                return self.touched(id);
            }
        }
        if k == Key::Esc && (self.isola || self.stato_lungo) && self.overlay == Overlay::None {
            self.isola = false;
            self.stato_lungo = false;
            self.scene_ok = false;
            return;
        }
        if k == Key::Esc && m.ctrl && m.sup && self.rec.is_some() {
            return self.stop_recording();
        }
        if cmd && m.alt {
            match k {
                Key::Char('d') => {
                    self.cfg.dock_hide = if self.cfg.dock_hide == DockHide::Auto { DockHide::Fullscreen } else { DockHide::Auto };
                    return;
                }
                Key::Char('h') => return self.hide_others(),
                Key::Esc => return self.force_quit_menu(),
                Key::Char(' ') => {
                    let id = self.open(AppKind::Files, None);
                    let _ = id;
                    return;
                }
                _ => {}
            }
        }
        if sup && !m.shift && matches!(k, Key::Char('<') | Key::Char('\\') | Key::Char('ò') | Key::Char('`')) {
            return self.cycle_app_windows();
        }
        if sup && k == Key::Char('h') {
            if let Some(a) = self.active_app() {
                return self.hide_app(a);
            }
        }
        // Spazio sulla scrivania: anteprima rapida dell'icona scelta.
        if k == Key::Char(' ') && !cmd && self.overlay == Overlay::None && self.top_index().is_none() {
            if let Some(f) = self.desk_sel {
                return self.quick_look(Some(f));
            }
        }
        // Scorciatoie globali.
        match k {
            // Una ricerca sola (bibbia §7): Super+Spazio apre l'Indice, che cerca scrivendo.
            Key::Char(' ') if sup && !m.shift => return self.show_overlay(Overlay::Launcher),
            // Super+Tab: Tavoli; Alt+Tab: cambia finestra.
            Key::Tab if sup => return self.show_overlay(Overlay::Mission),
            Key::Tab if m.alt => {
                if self.overlay != Overlay::Switcher {
                    self.show_overlay(Overlay::Switcher);
                } else {
                    let n = self.switch_len().max(1);
                    self.switch_sel = if m.shift { (self.switch_sel + n - 1) % n } else { (self.switch_sel + 1) % n };
                }
                return;
            }
            // Super+Ctrl+←/→: tavolo precedente o successivo (come Windows).
            Key::Left | Key::Right if m.sup && m.ctrl && !m.alt && self.overlay == Overlay::None => {
                if k == Key::Right {
                    self.go_space(self.space + 1);
                } else if self.space > 0 {
                    self.go_space(self.space - 1);
                }
                return;
            }
            Key::Char('d') if sup => return self.dock_click(DockItem::ShowDesk),
            // Come Windows, KDE e GNOME (docs/analisi-ui-ux.md §3).
            Key::Char('a') if sup => return self.show_overlay(Overlay::Control),
            Key::Char('n') if sup => return self.show_overlay(Overlay::Notifications),
            Key::Char('v') if sup => return self.menu_action(932),
            Key::Char('/') | Key::Char('?') if sup => return self.menu_action(938),
            Key::Char('e') if sup => return self.menu_action(933),
            Key::Char('t') if sup => return self.menu_action(952),
            Key::Char('+') | Key::Char('=') if m.sup && !m.ctrl => return self.menu_action(948),
            Key::Char('-') if m.sup && !m.ctrl => return self.menu_action(949),
            Key::Char('c') if m.sup && m.alt && !m.ctrl => return self.menu_action(934),
            Key::Enter if m.sup && m.ctrl => return self.menu_action(935),
            Key::Char(c @ '1'..='9') if sup => {
                if let Some(&a) = self.pinned.get(c as usize - '1' as usize) {
                    self.dock_click(DockItem::App(a));
                }
                return;
            }
            Key::Char('l') if sup => return self.lock(),
            Key::Char('i') if sup => {
                self.open(AppKind::Settings, None);
                return;
            }
            _ => {}
        }
        // Orizzonte da tastiera (Super+T, come Windows): ←→ tra le tessere, Invio apre, Esc torna.
        if self.dock_foc > 0 && self.overlay == Overlay::None {
            let v = self.dock_layout().0;
            let (n, i) = (v.len().max(1), self.dock_foc - 1);
            self.scene_ok = false;
            match k {
                Key::Left | Key::Up => return self.dock_foc = (i + n - 1) % n + 1,
                Key::Right | Key::Down => return self.dock_foc = (i + 1) % n + 1,
                Key::Enter | Key::Char(' ') | Key::Esc => {
                    self.dock_foc = 0;
                    if let Some(&(it, _)) = v.get(i).filter(|_| k != Key::Esc) {
                        self.dock_click(it);
                    }
                    return;
                }
                _ => self.dock_foc = 0,
            }
        }
        match self.overlay {
            Overlay::Indice => return self.ia_key(k, m),
            Overlay::Launcher if self.forma == Forma::Tastierino => {
                self.menu_tasti_key(k);
                return;
            }
            Overlay::Launcher => {
                // Indice: ←/→ categoria, ↑/↓ voce, Invio apre, Esc toglie le lettere e poi chiude;
                // scrivere cerca.
                let n = self.indice_items().len();
                match k {
                    Key::Esc if !self.query.text.is_empty() => {
                        self.query.set("");
                        self.search_sel = 0;
                    }
                    Key::Esc => self.overlay = Overlay::None,
                    Key::Enter => {
                        if let Some(&(_, _, _, hit)) = self.indice_items().get(self.search_sel) {
                            self.hit_open(hit);
                        }
                    }
                    Key::Up => self.search_sel = self.search_sel.saturating_sub(1),
                    Key::Down => self.search_sel = (self.search_sel + 1).min(n.saturating_sub(1)),
                    Key::Left | Key::Right if self.query.text.is_empty() => {
                        let c = INDICE.len();
                        self.launcher_cat = (self.launcher_cat + if k == Key::Left { c - 1 } else { 1 }) % c;
                        self.search_sel = 0;
                    }
                    _ => {
                        if self.query.key(k, m) {
                            self.search_sel = 0;
                        }
                    }
                }
                return;
            }
            Overlay::Mission if self.space_edit.is_some() => {
                match k {
                    Key::Enter => {
                        if let Some((i, tf)) = self.space_edit.take() {
                            self.rename_space(i, &tf.text);
                        }
                    }
                    Key::Esc => self.space_edit = None,
                    _ => {
                        if let Some((_, tf)) = self.space_edit.as_mut() {
                            tf.key(k, m);
                        }
                    }
                }
                return;
            }
            Overlay::Mission if k == Key::F(2) => {
                // Senza nome si parte vuoto: si scrive subito quello nuovo.
                self.space_edit = Some((self.space, ui::TextField::new(self.space_names.get(self.space).map_or("", |n| n))));
                return;
            }
            Overlay::Mission if self.cfg.activities && matches!(k, Key::Char(_)) && !m.cmd() => {
                // Le lettere battute in Attività passano all'Indice: la ricerca è una sola.
                self.show_overlay(Overlay::Launcher);
                self.query.key(k, m);
                return;
            }
            Overlay::Switcher => {
                match k {
                    Key::Enter => self.commit_switch(),
                    Key::Esc => self.overlay = Overlay::None,
                    Key::Right | Key::Tab => self.switch_sel += 1,
                    Key::Left => self.switch_sel = self.switch_sel.saturating_sub(1),
                    _ => {}
                }
                let n = self.switch_len().max(1);
                self.switch_sel %= n;
                return;
            }
            Overlay::None => {}
            _ => {
                if k == Key::Esc {
                    self.chiudi_menu();
                    return;
                }
                if matches!(self.overlay, Overlay::Menu(_) | Overlay::Context) {
                    return self.menu_key(k);
                }
                if self.overlay == Overlay::Control && matches!(k, Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter | Key::Char(' ')) {
                    return self.control_key(k);
                }
                if self.overlay == Overlay::Lavori {
                    return self.lavori_key(k);
                }
                if self.overlay == Overlay::Barra {
                    return self.cassetto_key(k, m);
                }
                if self.overlay == Overlay::Colore {
                    return self.colore_key(k, m);
                }
                // Il Foglio del giorno sfoglia i mesi.
                if self.overlay == Overlay::Notifications && matches!(k, Key::PgUp | Key::PgDn) {
                    return self.giorno_premi(giorno::Pezzo::Mese(if k == Key::PgUp { -1 } else { 1 }));
                }
                if matches!(self.overlay, Overlay::Mission | Overlay::Notifications) && matches!(k, Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter | Key::Delete) {
                    return self.frecce_key(k);
                }
                if k == Key::Esc || matches!(self.overlay, Overlay::Mission | Overlay::Control | Overlay::Notifications) {
                    self.overlay = Overlay::None;
                }
            }
        }
        // Finestra attiva.
        if let Some(i) = self.top_index() {
            let id = self.wins[i].id;
            let typing = self.wins[i].app.typing();
            if sup {
                match k {
                    Key::Left | Key::Right => return self.tile(id, (k == Key::Right) as u8),
                    Key::Up => return self.zoom(id),
                    Key::Down => return self.minimize(id),
                    _ => {}
                }
            }
            if cmd && !typing || cmd && matches!(k, Key::Char('w') | Key::Char('q') | Key::Char('n')) {
                match k {
                    Key::Char('w') => return if self.index(id).is_some_and(|i| self.wins[i].fissa) { self.scene_ok = false } else { self.close(id) },
                    Key::Char('q') => return self.quit(self.wins[i].app.kind()),
                    Key::Char('n') if self.wins[i].app.kind() != AppKind::Files || m.shift == false => {
                        let k2 = self.wins[i].app.kind();
                        if !matches!(k2, AppKind::Files | AppKind::Editor | AppKind::Terminal | AppKind::Browser) {
                        } else {
                            self.open(k2, None);
                            return;
                        }
                    }
                    _ => {}
                }
            }
            // Fascicolo: Ctrl+PagSu e Ctrl+PagGiù (o Ctrl+Tab, se non è già un comando dell'app) portano
            // davanti la scheda prima o dopo, come in Konsole e nei browser.
            if m.ctrl && !m.alt && !sup && matches!(k, Key::PgUp | Key::PgDn | Key::Tab) {
                let suo = k == Key::Tab && self.wins[i].app.menus(&self.fs).iter().any(|v| v.1.iter().any(|v| v.enabled && v.key == "Ctrl Tab"));
                if !suo && self.gira_scheda(i, k == Key::PgUp || m.shift) {
                    return;
                }
            }
            // Ctrl+S: il lavoro è già salvato; il sistema sigilla una versione del documento.
            if cmd && !m.shift && !m.alt && k == Key::Char('s') && self.seal_win(id) {
                return;
            }
            // Ctrl+P: il sistema stampa il documento o la foto.
            if self.stampa_key(id, k, m) || (cmd && !m.shift && !m.alt && k == Key::Char('p') && self.stampa_apri(id)) {
                return;
            }
            // Ctrl+Maiusc+S: le sue versioni sul filo del tempo.
            if cmd && m.shift && !m.alt && matches!(k, Key::Char('s' | 'S')) && self.versioni(id, None) {
                return;
            }
            // Casella di Cerca del titolo accesa: i tasti vanno lì; Esc (o Tab) la spegne.
            if self.wins[i].cerca && self.wins[i].app.cerca().is_some() {
                if self.comandi_key(k, m) {
                    return;
                }
                if k != Key::Tab {
                    let mut cx = ctx!(self);
                    self.wins[i].app.cerca_key(&mut cx, k, m);
                }
                if matches!(k, Key::Esc | Key::Tab) {
                    self.cerca_su(i, false);
                }
                self.process_reqs();
                return self.touched(id);
            }
            let used = {
                let mut cx = ctx!(self);
                self.wins[i].app.key(&mut cx, k, m)
            };
            self.process_reqs();
            if used {
                return self.touched(id);
            }
            if k == Key::F(11) || k == Key::Esc && !self.forma.fissa() && self.index(id).is_some_and(|i| self.wins[i].full && !self.bare(i)) {
                return self.toggle_full(id);
            }
        } else if matches!(k, Key::Left | Key::Right | Key::Up | Key::Down) && self.overlay == Overlay::None && !cmd {
            // Icone della scrivania con le frecce, come in File.
            let v = self.desk_icons();
            let rs: Vec<Rect> = v.iter().map(|e| e.1).collect();
            let j = match self.desk_sel.and_then(|s| v.iter().position(|e| e.0 == s)) {
                Some(i) => vicino(&rs, i, k),
                None => (!v.is_empty()).then_some(0),
            };
            if let Some(j) = j {
                (self.desk_sel, self.scene_ok) = (Some(v[j].0), false);
            }
        } else if let Some(id) = self.tasto_file(k, m) {
            // I tasti del menu del file sull'icona scelta (Incolla anche senza).
            self.del_menu = self.desk_sel;
            self.menu_action(id);
        } else if k == Key::Enter {
            if let Some(f) = self.desk_sel {
                self.open_file(f);
            }
        } else if k == Key::Char('z') && m.ctrl && !m.alt && !m.sup {
            return self.annulla_diario();
        } else if k == Key::Delete && self.overlay == Overlay::None {
            if let Some(f) = self.desk_sel.take() {
                self.butta(vec![f]);
            }
        } else if matches!(k, Key::Char(c) if c > ' ') && !m.cmd() && !m.alt && self.overlay == Overlay::None && self.forma != Forma::Tastierino {
            // Senza finestre davanti le lettere cercano, come in Attività (bibbia §7).
            self.show_overlay(Overlay::Launcher);
            self.query.key(k, m);
        }
        if k == Key::Esc {
            self.overlay = Overlay::None;
        }
    }

    // ---------------------------------------------------------------- barra dei menu

    fn app_menus(&self) -> Vec<Menu> {
        let name = self.active_app().map(|k| k.name()).unwrap_or("File");
        let mut v: Vec<Menu> = Vec::new();
        v.push((
            "",
            vec![
                MenuItem::new("Informazioni su HaikuOS", "", 1).sym(Sym::Info),
                MenuItem::sep(),
                MenuItem::new("Impostazioni di sistema…", "Super I", 2).sym(Sym::Sliders),
                MenuItem::new("Indice", "Super", 7).sym(Sym::Grid),
                MenuItem::new("Cattura…", "Stamp", 8).sym(Sym::Photo),
                MenuItem::new("Pannello rapido", "Super A", 930).sym(Sym::Sliders),
                MenuItem::new("Avvisi e calendario", "Super N", 931).sym(Sym::Bell),
                MenuItem::new("Vassoio degli appunti", "Super V", 932).sym(Sym::Paste),
                MenuItem::new("Foglio dei tasti", "Super /", 938).sym(Sym::Info),
                MenuItem::new("Orizzonte con le frecce", "Super T", 952).sym(Sym::Keyboard),
                MenuItem::new("Contrasto alto", "Super Alt C", 934).sym(Sym::Sun),
                MenuItem::new("Lettore di schermo", "Super Ctrl Invio", 935).sym(Sym::Volume),
                MenuItem::new("Lente: avvicina", "Super +", 948).sym(Sym::Plus),
                MenuItem::new("Lente: allontana", "Super -", 949).sym(Sym::Minus),
                MenuItem::sep(),
                MenuItem::new("Blocca schermo", "Super L", 3).sym(Sym::Lock),
                MenuItem::new("Sospendi", "", SOSPENDI).sym(Sym::Moon).enabled(self.can_sleep),
                MenuItem::new("Riavvia", "", 4).sym(Sym::Rotate).enabled(self.power.is_some()),
                MenuItem::new("Spegni", "", 5).sym(Sym::Power).enabled(self.power.is_some()),
            ],
        ));
        let _ = name;
        v.push((
            "",
            vec![
                MenuItem::new("Informazioni", "", 10),
                MenuItem::sep(),
                MenuItem::new("Nuova finestra", "Ctrl N", 11),
                MenuItem::new("Nascondi", "Super H", 12),
                MenuItem::sep(),
                MenuItem::new("Esci", "Ctrl Q", 13),
            ],
        ));
        if let Some(i) = self.top_index() {
            v.extend(self.wins[i].app.menus(&self.fs));
            // Un'app del Mac ha tutti i menu suoi, anche «Finestra» e «Aiuto».
            if let Some(m) = self.menu_nome() {
                v[1].1 = m;
                return v;
            }
        } else {
            v.push(("Archivio", vec![MenuItem::new("Nuova finestra File", "Ctrl N", 30), MenuItem::new("Nuova cartella", "", 920)]));
        }
        v.push((
            "Finestra",
            vec![
                MenuItem::new("Riduci", "Super ↓", 20),
                MenuItem::new("Ingrandisci", "Super ↑", 21),
                MenuItem::new("Schermo intero", "F11", 22),
                MenuItem::sep(),
                MenuItem::new("Affianca a sinistra", "Super ←", 23),
                MenuItem::new("Affianca a destra", "Super →", 24),
                MenuItem::sep(),
                MenuItem::new("Sposta sulla scrivania successiva", "", 25),
                MenuItem::new("Tavoli", "Super Tab", 922),
                MenuItem::sep(),
                MenuItem::new("Personalizza la barra…", "", barra::PERSONALIZZA).enabled(!self.pollice()),
            ],
        ));
        v.push(("Aiuto", vec![MenuItem::new("Che cos'è?", "Maiusc F1", 42), MenuItem::new("Scorciatoie da tastiera", "", 40), MenuItem::new("Leggimi", "", 41)]));
        for m in &mut v {
            m.0 = crate::lang::tr(m.0);
        }
        v
    }

    fn menu_nome(&self) -> Option<Vec<MenuItem>> {
        self.wins[self.top_index()?].app.menu_nome()
    }

    /// Voci della barra: (rettangolo, indice del menu). 0 = logo.
    fn bar_items(&self, p: &mut Painter) -> Vec<(Rect, usize)> {
        self.bar_items_ex(p, self.isola || matches!(self.overlay, Overlay::Menu(_)) || self.trasparente())
    }

    /// L'isola dell'app tra chiusa (0) e aperta (1024), coi 200 ms del passaggio.
    fn isola_e(&self) -> i32 {
        let aperta = self.isola || matches!(self.overlay, Overlay::Menu(_)) || self.trasparente();
        let t = if aperta == self.isola_vista { (self.now.wrapping_sub(self.isola_t0) * 1024 / 200).min(1024) as i32 } else { 0 };
        let e = ease(t, false);
        if aperta { e } else { 1024 - e }
    }

    /// Passaggio e aperto, uguali in ogni isola (Ivan 21/12/2026, «coerenza»): una pillola 3 punti
    /// dentro l'isola, velo al passaggio, inchiostro se apre qualcosa. Torna il colore del segno.
    fn pillola(&self, p: &mut Painter, r: Rect, aperta: bool, t: Tinta) -> u32 {
        let q = r.inset_xy(1, 3);
        if aperta {
            p.rrect(q, q.h / 2, t.fg);
            return t.inv;
        }
        if r.contains(self.mx, self.my) && self.my < self.th.bar_h {
            p.rrect(q, q.h / 2, t.passa);
        }
        t.fg
    }

    /// Dove sta adesso la freccia dell'isola dell'app: a metà strada durante il passaggio.
    fn freccia_ora(&self, p: &mut Painter) -> Option<Rect> {
        let it = self.bar_items_ex(p, true);
        let n = it.iter().find(|i| i.1 == 1)?.0.r();
        let f = it.iter().find(|i| i.1 == FRECCIA)?.0;
        Some(Rect::new(n + (f.x - n) * self.isola_e() / 1024, f.y, f.w, f.h))
    }

    /// Barra trasparente: niente isole, tutte le sezioni sempre in vista (non a tutto schermo).
    fn trasparente(&self) -> bool {
        self.cfg.isole == 2 && self.full_isola().is_none()
    }

    fn bar_items_ex(&self, p: &mut Painter, open: bool) -> Vec<(Rect, usize)> {
        // Isole (Ivan 20/12/2026): a sinistra l'isola dell'app; un clic la allunga con le sezioni
        // dei menu (Archivio, Modifica, Vista…), ognuna scende dalla stessa forma.
        let (bh, fs) = (self.th.bar_h, self.th.fs);
        let name = self.active_app().map_or(crate::lang::tr("Scrivania"), |k| k.name());
        // A tutto schermo i comandi della finestra entrano nell'isola, prima del nome (come iPadOS).
        let mut v = Vec::new();
        let mut x = 8;
        if self.full_isola().is_some() {
            // Gli stessi tre cerchi della finestra, con lo stesso passo.
            let w = (self.th.head_h / 2).min(bh - 6) * 5 / 4;
            for k in 0..3 {
                v.push((Rect::new(x, 2, w, bh - 4), CTL + k));
                x += w;
            }
            x += 4;
        }
        let w = if self.cfg.icone_titolo { bh - 8 } else { 2 } + p.text_w_ex(fs, name, crate::text::Face::Ui, Weight::Bold) + 18;
        v.push((Rect::new(x, 2, w, bh - 4), 1));
        x += w;
        if open {
            x += 6;
            for (k, (t, _)) in self.app_menus().iter().enumerate().skip(2) {
                let tw = p.text_w(fs, crate::lang::tr(t)) + 20;
                v.push((Rect::new(x, 2, tw, bh - 4), k));
                x += tw;
            }
        }
        // La freccia sta sempre in fondo all'isola (Ivan 21/12/2026); trasparente non serve.
        if !self.trasparente() {
            v.push((Rect::new(x, 2, bh - 6, bh - 4), FRECCIA));
        }
        v
    }

    /// Barra in stile GNOME: (Attività, orologio, pillola di stato).
    fn gbar(&self, p: &mut Painter) -> (Rect, Rect, Rect) {
        let bh = self.th.bar_h;
        let clock = self.clock_text();
        let fs = self.th.fs;
        let cw = p.text_w_ex(fs, &clock, crate::text::Face::Ui, Weight::Regular) + 24;
        let ic = bh * 55 / 100;
        let tel = self.pollice();
        let sw = ic * 3 + 40 + if self.focus_mode { ic + 6 } else { 0 } + if tel && self.battery.is_some() { 24 } else { 0 };
        let st = Rect::new(self.w - sw - 6, 3, sw, bh - 6);
        // Telefono a tocco e schermi stretti (sotto 480 punti): l'ora a sinistra e i segni a destra,
        // come sui telefoni; niente tavoli, che si sovrapponevano all'ora.
        if tel || self.w < 480 {
            return (Rect::default(), Rect::new(6, 3, cw, bh - 6), st);
        }
        let name = self.space_name(self.space);
        let aw = p.text_w_ex(fs, &name, crate::text::Face::Ui, Weight::Regular) + 26 + self.spaces as i32 * 9;
        (Rect::new(6, 3, aw, bh - 6), Rect::new((self.w - cw) / 2, 3, cw, bh - 6), st)
    }

    /// Le attività lunghe nella barra unica: a sinistra della pillola di stato.
    fn gbar_lavori(&self, p: &mut Painter) -> Rect {
        let (st, w) = (self.gbar(p).2, self.lavori_w(p));
        Rect::new(st.x - w - 4, st.y - 1, w, st.h + 2)
    }

    /// Misure col testo fuori dal disegno: un pittore finto coi caratteri della scrivania.
    fn measure<T>(&mut self, f: impl FnOnce(&Self, &mut Painter) -> T) -> T {
        let mut fonts = core::mem::replace(&mut self.fonts, Fonts::empty());
        let mut dummy = [0u32; 1];
        let r = f(self, &mut Painter::new(&mut dummy, 1, 1, 1, 256, Some(&mut fonts)));
        self.fonts = fonts;
        r
    }

    fn bar_hit(&mut self, x: i32) -> Option<usize> {
        if !self.menu_alto() {
            let (a, c, st) = self.measure(|d, p| d.gbar(p));
            if a.contains(x, a.y + 1) {
                return Some(1005);
            }
            if c.contains(x, c.y + 1) {
                return Some(1000);
            }
            if st.contains(x, st.y + 1) {
                return Some(1001);
            }
            if self.measure(|d, p| d.gbar_lavori(p)).contains(x, st.y + 1) {
                return Some(1006);
            }
            return None;
        }
        if let Some((_, i)) = self.measure(|d, p| d.bar_items(p)).into_iter().find(|(r, _)| x >= r.x && x < r.r()) {
            return Some(i);
        }
        // Stato a destra.
        let st = self.measure(|d, p| d.status_rects(p));
        for (k, r) in st.iter().enumerate() {
            if r.contains(x, 2) {
                return Some(1000 + k);
            }
        }
        None
    }

    fn bar_click(&mut self, k: usize) {
        match k {
            CTL..=999 => {
                if let Some(id) = self.full_isola().map(|i| self.wins[i].id) {
                    match k - CTL {
                        0 => self.close(id),
                        1 => self.minimize(id),
                        _ => self.toggle_full(id),
                    }
                }
            }
            1000 => self.show_overlay(Overlay::Notifications), // orologio
            1001 => self.show_overlay(Overlay::Control),
            1002 => self.show_overlay(Overlay::Launcher),
            1003 if self.menu_alto() => self.system_screen(), // spegni
            1003 => self.show_overlay(Overlay::Control), // wifi
            // Capsula ambra mentre si registra lo schermo: un clic la ferma.
            1004 if self.menu_alto() && self.rec.is_some() => self.stop_recording(),
            1004 => self.show_overlay(Overlay::Control), // batteria
            1005 if self.menu_alto() => self.stato_lungo = !self.stato_lungo, // freccia dello stato
            1005 => self.show_overlay(Overlay::Mission), // Attività
            1006 => self.show_overlay(Overlay::Lavori),
            _ if k < 1000 => self.open_bar_menu(k),
            _ => {}
        }
    }

    fn open_bar_menu(&mut self, k: usize) {
        if let Some(i) = self.top_index() {
            self.wins[i].app.menu_apre();
        }
        // Il nome dell'app e la freccia allungano o richiudono l'isola; i comandi tutti insieme
        // restano su Alt (☰). Se l'app ha un menu col suo nome, il nome apre quello.
        if k == 1 && self.menu_nome().is_none() || k == FRECCIA {
            self.isola = !(self.isola || matches!(self.overlay, Overlay::Menu(_)));
            self.overlay = Overlay::None;
            self.scene_ok = false;
            return;
        }
        let menus = self.app_menus();
        if let Some((_, items)) = menus.get(k) {
            let x = self.measure(|d, p| d.bar_items(p)).into_iter().find(|(_, i)| *i == k).map(|(r, _)| r.x).unwrap_or(0);
            self.menu_items = items.clone();
            self.menu_at = (x - 4, self.th.bar_h + 4);
            self.menu_top = 0;
            self.rami.clear();
            self.isola = true;
            self.menu_owner = self.top_index().map(|i| self.wins[i].id);
            self.overlay = Overlay::Menu(k);
            self.scene_ok = false;
        }
    }

    /// Icone di stato a destra: orologio, centro di controllo, ricerca, wifi, batteria (da destra).
    fn status_rects(&self, p: &mut Painter) -> Vec<Rect> {
        let bh = self.th.bar_h;
        let clock = self.clock_text();
        // Il pallino degli avvisi ha il suo posto dopo l'ora.
        let dot = !self.notifs.is_empty() && self.cfg.clock_center;
        let cw = p.text_w_ex(self.th.fs, &clock, crate::text::Face::Ui, Weight::Regular) + 16 + if dot { 8 } else { 0 };
        if self.cfg.clock_center || self.cfg.status_pill {
            // Mix Mac + GNOME: orologio al centro, a destra la lente e un'unica pillola di stato.
            let ic = (bh * 55 / 100).max(8);
            let bw = if self.battery.is_some() && self.cfg.batt_pct { p.text_w(self.th.fs_small, "100%") } else { 0 };
            let (ex, freccia) = self.segni_accesi();
            let n = ex.len() as i32;
            let pw = if self.cfg.status_pill { ic * 3 + bw + 36 + n * (ic + 6) + if freccia && n > 0 { 9 } else { 0 } } else { 0 };
            // Spegni in fondo all'isola dello stato (Ivan 20/12/2026, idee delle isole).
            let power = if self.cfg.status_pill && self.menu_alto() { Rect::new(self.w - 8 - bh, 2, bh, bh - 4) } else { Rect::new(self.w - 8, 2, 0, 0) };
            let pill = Rect::new(power.x - pw, 2, pw, bh - 4);
            // La freccia dei segni accesi in più, a sinistra della pillola.
            let fw = if freccia && self.cfg.status_pill { bh - 6 } else { 0 };
            let chev = Rect::new(pill.x - fw, 2, fw, bh - 4);
            // I tavoli non stanno nella barra (Ivan 21/12/2026, come il Mac): Super+Tab o Attività.
            let mut clock_r = if self.cfg.clock_center { Rect::new((self.w - cw) / 2, 2, cw, bh - 4) } else { Rect::new(chev.x - cw - 4, 2, cw, bh - 4) };
            let right = if self.cfg.clock_center { chev.x } else { clock_r.x };
            // Tutte le parti dell'isola sulla stessa riga delle altre isole (Ivan 21/12/2026: «non
            // perfettamente allineate in alto»: Cerca era alta quanto la barra e alzava l'isola).
            let search = Rect::new(right - bh - 2, 2, bh, bh - 4);
            // L'isola dell'app aperta spinge l'ora accanto allo stato: l'ora scivola insieme all'isola.
            let it = self.bar_items_ex(p, true);
            let fin = it.iter().map(|(r, _)| r.r()).max().unwrap_or(0);
            let chiusa = it.iter().find(|i| i.1 == 1).map_or(fin, |n| n.0.r() + bh - 6);
            // Capsula ambra solo mentre qualcosa guarda o registra: un segno per chi (fotocamera, schermo).
            let aw = match self.acceso().len() as i32 {
                0 => 0,
                k => k * (bh / 2 + 3) + 10,
            };
            let lw = self.lavori_w(p);
            if self.menu_alto() && fin + 20 > clock_r.x {
                let e = if chiusa + 20 > clock_r.x { 1024 } else { self.isola_e() };
                clock_r.x += ((search.x.min(chev.x) - aw - cw - 16 - if lw > 0 { lw + 8 } else { 0 }).max(fin + 20) - clock_r.x) * e / 1024;
            }
            let ctl = if self.cfg.status_pill { pill } else { Rect::new(search.x - bh - 2, 2, bh, bh - 4) };
            let left = search.x.min(ctl.x);
            let amber = Rect::new(left - aw - (aw > 0) as i32 * 2, 2, aw, bh - 4);
            // Le attività lunghe: un'isola loro, a sinistra di quella dello stato.
            let lavori = Rect::new(amber.x.min(left).min(if chev.w > 0 { chev.x } else { left }) - 10 - lw, 2, lw, bh - 4);
            return vec![clock_r, ctl, search, power, amber, chev, lavori];
        }
        let mut x = self.w - 8 - cw;
        let mut v = vec![Rect::new(x, 0, cw, bh)];
        let ic = bh;
        x -= ic + 2;
        v.push(Rect::new(x, 0, ic, bh));
        x -= ic + 2;
        v.push(Rect::new(x, 0, ic, bh));
        x -= ic + 2;
        v.push(Rect::new(x, 0, ic, bh));
        let bw = p.text_w(self.th.fs_small, "100%") + ic + 6;
        x -= bw + 2;
        v.push(Rect::new(x, 0, bw, bh));
        // Nessuna freccia qui: il posto resta vuoto, così le isole (come macOS) trovano sempre sei voci.
        v.push(Rect::default());
        let lw = self.lavori_w(p);
        v.push(Rect::new(x - lw - 10, 2, lw, bh - 4));
        v
    }

    /// Chi guarda o ascolta ora (fotocamera, microfono, schermo): i segni della capsula ambra dell'isola dello
    /// stato, mai nascosti (Ivan 21/12/2026: l'icona, non la scritta).
    fn acceso(&self) -> Vec<Sym> {
        let on = [(crate::apps::camera::accesa(), Sym::Camera), (self.ascolta, Sym::Voce), (self.rec.is_some(), Sym::Rec)];
        on.iter().filter(|o| o.0 && self.menu_alto()).map(|o| o.1).collect()
    }

    /// Dove non c'è la capsula: le scritte sotto la barra.
    fn spie(&self) -> Vec<&'static str> {
        let on = [(crate::apps::camera::accesa(), "Fotocamera accesa"), (self.ascolta, "Microfono acceso")];
        on.iter().filter(|o| o.0 && !self.menu_alto()).map(|o| crate::lang::tr(o.1)).collect()
    }

    /// Segni in più nell'isola dello stato, solo se accesi; oltre due stanno dietro la freccia finché
    /// l'isola non si allunga (Ivan 21/12/2026). Torna i segni da mostrare e se c'è la freccia.
    fn segni_accesi(&self) -> (Vec<Sym>, bool) {
        let on = [(self.focus_mode, Sym::BellOff), (self.cfg.contrasto, Sym::Eye), (self.lente > 4, Sym::Zoom), (self.cfg.lettore, Sym::Bubble)];
        let v: Vec<Sym> = on.iter().filter(|o| o.0).map(|o| o.1).collect();
        let f = v.len() > 2;
        (if f && !self.stato_lungo { Vec::new() } else { v }, f)
    }

    pub fn clock_text(&self) -> String {
        let t = &self.time;
        if self.pollice() || self.w < 480 {
            return format!("{:02}:{:02}", t.hour, t.min);
        }
        let wd = WEEKDAYS[weekday(t.year, t.month, t.day)];
        let mo = &MONTHS_LONG[(t.month as usize - 1) % 12][..3];
        match self.cfg.clock {
            Clock::Time => format!("{:02}:{:02}", t.hour, t.min),
            Clock::Seconds => format!("{} {}:{:02}:{:02}", wd, t.hour, t.min, t.sec),
            Clock::DayDateTime => format!("{} {} {} {}  {:02}:{:02}", wd, t.day, mo.to_lowercase(), t.year, t.hour, t.min),
            Clock::TimeDate => format!("{} {} {}  {:02}:{:02}", wd, t.day, mo.to_lowercase(), t.hour, t.min),
        }
    }

    /// Lista del menu: solo parole (Carta e luce, regola 5), senza separatori in cima, in fondo o
    /// doppi; il tasto a destra.
    /// Righe del menu (prima la lista, poi i segni della fila) e quanti segni ci sono in fondo.
    /// Altezza delle righe dei menu e dei fili: sugli schermi bassi (PSP) strette, così tutta la
    /// lista sta nello schermo; al tocco alte un dito.
    fn menu_passo(&self) -> (i32, i32) {
        let fs = self.th.fs;
        if self.ingressi.tocco { (44, 11) } else if self.ingressi.celle { (CH, CH) } else if self.h < 400 { (fs + 6, 7) } else { (crate::stile::riga(&self.th), 11) }
    }

    fn menu_layout(&self, p: &mut Painter) -> (Rect, Vec<(Rect, usize)>, usize) {
        self.menu_lista(p, 0)
    }

    /// La voce `i` nel menu a profondità `d`: come si chiama lì, e se apre un altro menu. Le voci di un menu dentro il menu
    /// si chiamano «Esporta › PNG»; dove non c'è posto per aprirlo di fianco restano così, in fila.
    fn ramo(&self, i: usize, d: usize) -> (&str, bool) {
        let t = &self.menu_items[i].label;
        if self.w < 640 || self.ingressi.celle {
            return (t, false);
        }
        let mut v = t.splitn(d + 2, " › ").skip(d);
        (v.next().unwrap_or(""), v.next().is_some())
    }

    /// Le voci del menu a profondità `d`, dentro i rami aperti: di un altro ramo c'è solo la prima, al suo posto.
    fn menu_voci(&self, d: usize) -> Vec<usize> {
        let (n, mut v) = (self.menu_items.len(), Vec::new());
        let dentro = |i: usize| (0..d).all(|k| self.ramo(i, k) == (&self.rami[k].0, true));
        for i in 0..n {
            // Un filo sta nel menu delle due voci fra cui passa.
            let ok = if self.menu_items[i].is_sep() { i > 0 && i + 1 < n && dentro(i - 1) && dentro(i + 1) && !(self.ramo(i - 1, d).1 && self.ramo(i - 1, d) == self.ramo(i + 1, d)) || d == 0 && (i == 0 || i + 1 == n) } else { dentro(i) };
            let gia = |&u: &usize| self.ramo(i, d).1 && self.ramo(u, d) == self.ramo(i, d);
            if ok && !v.last().is_some_and(gia) {
                v.push(i);
            }
        }
        v
    }

    fn menu_lista(&self, p: &mut Painter, d: usize) -> (Rect, Vec<(Rect, usize)>, usize) {
        let fs = self.th.fs;
        let voci = self.menu_voci(d);
        let (row, gap) = self.menu_passo();
        // Menu di un oggetto: almeno due verbi comuni vanno nella fila di segni, in ordine fisso.
        let mut top: Vec<usize> = (0..self.menu_items.len()).filter(|&i| d == 0 && self.menu_row && self.menu_items[i].enabled && (1..=6).contains(&self.menu_items[i].dir)).collect();
        if top.len() < 2 {
            top.clear();
        }
        top.sort_by_key(|&i| self.menu_items[i].dir);
        let b = row + 8;
        let mut w = 180.max(top.len() as i32 * (b + 4) + 8);
        for &i in &voci {
            let (t, dentro) = self.ramo(i, d);
            w = w.max(p.text_w_ex(fs, t, crate::text::Face::Ui, Weight::Bold) + if dentro { 0 } else { p.text_w(fs, self.menu_items[i].key) } + 76);
        }
        let w = w.min(self.w - 8);
        let (mut x0, mut y0) = self.menu_at;
        if d > 0 {
            // Di fianco alla voce che lo apre: a destra, o a sinistra se non c'è posto.
            let (m, righe, _) = self.menu_lista(p, d - 1);
            let Some(q) = righe.into_iter().find(|t| self.ramo(t.1, d - 1) == (&self.rami[d - 1].0, true)) else { return Default::default() };
            let h = 12 + voci.iter().map(|&i| if self.menu_items[i].is_sep() { gap } else { row }).sum::<i32>();
            x0 = if m.r() - 4 + w <= self.w - 4 { m.r() - 4 } else { (m.x + 4 - w).max(4) };
            y0 = (q.0.y - 6).min(self.h - h - 4).max(self.th.bar_h);
        }
        let mut y = y0 + 6;
        let btns: Vec<(Rect, usize)> = top.iter().enumerate().map(|(k, &i)| (Rect::new(x0 + 6 + k as i32 * (b + 4), y, b, b), i)).collect();
        if !btns.is_empty() {
            y += b + gap;
        }
        let mut v = Vec::new();
        let mut sep = true;
        for (i, it) in voci.into_iter().map(|i| (i, &self.menu_items[i])) {
            if (it.is_sep() && sep) || top.contains(&i) {
                continue;
            }
            sep = it.is_sep();
            let h = if sep { gap } else { row };
            v.push((Rect::new(x0 + 6, y, w - 12, h), i));
            y += h;
        }
        if sep && v.last().is_some_and(|&(_, i)| self.menu_items[i].is_sep()) {
            v.pop();
            y -= gap;
        }
        let n = btns.len();
        v.extend(btns);
        // Più lunga dello schermo, la lista scorre: si vede da `menu_top` in giù.
        let giu = if d == 0 { self.menu_top } else { self.rami[d - 1].1 };
        for (r, _) in v.iter_mut() {
            r.y -= giu;
        }
        (Rect::new(x0, y0, w, (y + 6 - y0).min(self.h - 2 - y0)), v, n)
    }

    fn menu_rect(&mut self) -> Rect {
        self.measure(|d, p| d.menu_layout(p).0)
    }

    fn menu_rows(&mut self) -> Vec<(Rect, usize)> {
        self.measure(|d, p| d.menu_layout(p).1)
    }

    /// Il menu in (x, y), quello più dentro se sono uno sull'altro, e la sua voce lì.
    fn menu_sotto(&mut self, x: i32, y: i32) -> Option<(usize, Option<usize>)> {
        self.measure(|t, p| (0..=t.rami.len()).rev().find_map(|d| {
            let (m, rows, _) = t.menu_lista(p, d);
            m.contains(x, y).then(|| (d, rows.into_iter().find(|(r, i)| r.contains(x, y) && !t.menu_items[*i].is_sep()).map(|t| t.1)))
        }))
    }

    fn menu_hit(&mut self, x: i32, y: i32) -> Option<MenuItem> {
        let (d, i) = self.menu_sotto(x, y)?;
        i.filter(|&i| !self.ramo(i, d).1).map(|i| self.menu_items[i].clone()).filter(|it| it.enabled)
    }

    /// Apre il menu della voce `i` di quello a profondità `d`; `tasti`: la scelta ci entra.
    fn entra_ramo(&mut self, d: usize, i: usize, tasti: bool) {
        let nome = self.ramo(i, d).0.to_string();
        if self.rami.get(d).is_none_or(|r| r.0 != nome) {
            self.rami.truncate(d);
            self.rami.push((nome, 0));
        }
        self.dal = (self.mx, self.my);
        if let Some((r, _)) = self.measure(|t, p| t.menu_lista(p, d + 1).1).first().filter(|_| tasti) {
            (self.mx, self.my) = (r.x + 20, r.cy());
        }
        self.scene_ok = false;
    }

    /// Il puntatore nei menu: su una voce che ne apre un altro lo apre, su una qualsiasi chiude quelli più dentro, se non sta
    /// andando lì.
    fn segui_rami(&mut self) {
        let q = (self.mx, self.my);
        let Some((d, Some(i))) = self.menu_sotto(q.0, q.1) else { return };
        let aperto = self.rami.get(d).is_some_and(|r| self.ramo(i, d) == (&r.0, true));
        if self.rami.len() > d + aperto as usize && (aperto || !verso(self.dal, q, self.measure(|t, p| t.menu_lista(p, d + 1).0))) {
            self.rami.truncate(d + aperto as usize);
            self.scene_ok = false;
        }
        if self.rami.len() == d && self.ramo(i, d).1 {
            self.entra_ramo(d, i, false);
        }
        self.dal = q;
    }

    /// Scorre di `q` punti il menu a profondità `d`, fin dove ha voci.
    fn menu_scorri(&mut self, d: usize, q: i32) {
        let (m, v, _) = self.measure(|t, p| t.menu_lista(p, d));
        let su = v.iter().map(|t| t.0.y).min().map_or(0, |y| y - m.y - 6);
        let giu = v.iter().map(|t| t.0.b()).max().map_or(0, |b| b - m.b() + 6);
        *if d == 0 { &mut self.menu_top } else { &mut self.rami[d - 1].1 } += q.clamp(su.min(0), giu.max(0));
        self.rami.truncate(d);
        self.scene_ok = false;
    }

    fn menu_key(&mut self, k: Key) {
        // Lista accanto a «Apri con ›»: su e giù fra le sue righe, ← (o → se è a sinistra) torna al menu.
        if let Some((r, v)) = self.measure(|d, p| d.accanto_layout(p)).filter(|l| l.0.contains(self.mx, self.my)) {
            let (n, cur) = (v.len(), v.iter().position(|q| q.contains(self.mx, self.my)));
            match k {
                Key::Up | Key::Down => {
                    let c = cur.map_or(0, |c| (c + if k == Key::Down { 1 } else { n - 1 }) % n);
                    (self.mx, self.my) = (v[c].x + 20, v[c].cy());
                }
                Key::Enter | Key::Char(' ') => {
                    if let Some(c) = cur {
                        self.accanto_scelta(c);
                    }
                }
                // Verso il menu: ← se la lista è a destra, → se è a sinistra.
                Key::Left | Key::Right if (k == Key::Left) == (r.x > self.menu_rect().x) => {
                    self.accanto = None;
                    let pr = self.menu_rows().into_iter().find(|t| self.menu_items[t.1].id == APRI_CON).map(|t| t.0).unwrap_or_default();
                    (self.mx, self.my) = (pr.x + 20, pr.cy());
                }
                _ => {}
            }
            self.scene_ok = false;
            return;
        }
        // Navigazione con frecce: usa la posizione del puntatore come selezione.
        let l = self.menu_sotto(self.mx, self.my).map_or(0, |t| t.0);
        let (m, rows, _) = self.measure(|t, p| t.menu_lista(p, l));
        let cur = rows.iter().position(|(r, _)| r.contains(self.mx, self.my));
        let n = rows.len();
        let ok = |c: usize| self.ramo(rows[c].1, l).1 || self.menu_items[rows[c].1].enabled && !self.menu_items[rows[c].1].is_sep();
        let pick = |from: usize, step: isize| -> Option<usize> {
            let mut i = from as isize;
            for _ in 0..n {
                i = (i + step).rem_euclid(n as isize);
                if ok(i as usize) {
                    return Some(i as usize);
                }
            }
            None
        };
        let next = match k {
            Key::Enter | Key::Right if cur.is_some_and(|c| self.ramo(rows[c].1, l).1) => return self.entra_ramo(l, rows[cur.unwrap_or(0)].1, true),
            // Indietro alla voce da cui si è entrati.
            Key::Left if l > 0 => {
                let (su, v) = (l - 1, self.measure(|t, p| t.menu_lista(p, l - 1).1));
                if let Some(q) = v.into_iter().find(|t| self.ramo(t.1, su).0 == self.rami[su].0) {
                    (self.mx, self.my) = (q.0.x + 20, q.0.cy());
                }
                self.rami.truncate(su);
                self.scene_ok = false;
                return;
            }
            Key::Down => pick(cur.unwrap_or(n - 1), 1),
            Key::Up => pick(cur.unwrap_or(0), -1),
            Key::Enter => {
                if let Some(it) = cur.filter(|&c| ok(c)).map(|c| self.menu_items[rows[c].1].clone()) {
                    if it.id == APRI_CON && self.overlay == Overlay::Context {
                        return self.entra_accanto(true);
                    }
                    self.chiudi_menu();
                    self.run(it);
                }
                return;
            }
            Key::Right if self.overlay == Overlay::Context => {
                if cur.is_some_and(|c| self.menu_items[rows[c].1].id == APRI_CON) {
                    self.entra_accanto(true);
                }
                return;
            }
            Key::Right | Key::Left => {
                if let Overlay::Menu(m) = self.overlay {
                    let total = self.app_menus().len();
                    let nm = if k == Key::Right { (m + 1) % total } else { (m + total - 1) % total };
                    self.open_bar_menu(nm);
                }
                return;
            }
            _ => None,
        };
        if let Some(i) = next {
            // Fuori dalla parte che si vede: la lista scorre fin lì.
            let r = rows[i].0;
            let mut d = (r.y - m.y - 6).min(0) + (r.b() - m.b() + 6).max(0);
            if self.ingressi.celle {
                // A righe intere: la selezione resta sulla cella della sua voce.
                d = (d + d.signum() * (CH - 1)) / CH * CH;
            }
            *if l == 0 { &mut self.menu_top } else { &mut self.rami[l - 1].1 } += d;
            self.rami.truncate(l);
            self.mx = r.x + 20;
            self.my = r.cy() - d;
            if self.overlay == Overlay::Context {
                self.segui_accanto();
            }
        }
    }

    pub fn menu_action(&mut self, id: u16) {
        self.scene_ok = false;
        if self.overlay == Overlay::Indice {
            if self.ia_comando(id) {
                return;
            }
            // «Fissa» e «Togli» dell'Orizzonte non chiudono la pagina.
            if !matches!(id, 904 | 905) {
                self.overlay = Overlay::None;
            }
        }
        let top = self.top_index().map(|i| self.wins[i].id);
        // Voci della finestra: quella del menu (linguetta, titolo) o quella davanti.
        let tgt = self.menu_owner.or(top);
        if self.voce_file(id) {
            return;
        }
        match id {
            1 | 924 => {
                self.open(AppKind::About, None);
            }
            2 | 921 => {
                self.open(AppKind::Settings, None);
            }
            3 | 6 => self.lock(),
            SOSPENDI => self.ask_sleep(),
            MONITOR => {
                self.open(AppKind::Monitor, None);
            }
            4 | 5 => {
                self.save_all();
                self.custodisci();
                if let Some(p) = self.power {
                    p(id == 4, &self.tables_text());
                }
            }
            7 => self.indice(),
            8 => self.start_capture(CapMode::Area, true),
            10 => {
                self.open(AppKind::About, None);
            }
            11 | 30 => {
                let k = self.active_app().unwrap_or(AppKind::Files);
                self.avvia(k);
            }
            12 => {
                if let Some(t) = top {
                    self.minimize(t);
                }
            }
            20 => {
                if let Some(t) = tgt {
                    self.minimize(t);
                }
            }
            13 => {
                if let Some(k) = self.active_app() {
                    self.quit(k);
                }
            }
            21 => {
                if let Some(t) = tgt {
                    self.zoom(t);
                }
            }
            22 => {
                if let Some(t) = tgt {
                    self.toggle_full(t);
                }
            }
            23 | 24 => {
                if let Some(t) = tgt {
                    self.tile(t, (id - 23) as u8);
                }
            }
            25 => {
                if let Some(i) = tgt.and_then(|t| self.index(t)) {
                    if self.space + 1 >= self.spaces {
                        self.add_space();
                    }
                    self.wins[i].space = self.space + 1;
                }
            }
            // Informazioni sul foglio: il foglietto col documento, i sigilli e i permessi.
            26 => {
                if let Some(t) = tgt {
                    self.sheet_card(t);
                }
            }
            27 => {
                if let Some(d) = tgt.and_then(|t| self.index(t)).and_then(|i| self.wins[i].doc).and_then(|f| self.fs.get(f)).map(|n| n.parent) {
                    self.open(AppKind::Files, Some(d));
                }
            }
            28 => self.open_settings("permessi"),
            44 => {
                if let Some(t) = tgt {
                    self.seal_win(t);
                }
            }
            divisa::DIVIDI..=divisa::CHIUDI | divisa::DOCUMENTO..=divisa::DOCUMENTO_FINE => {
                if let Some(t) = tgt {
                    self.divisa_menu(t, id);
                }
            }
            prova::COPIA => {
                if let Some(p) = tgt.and_then(|t| self.index(t)).and_then(|i| self.wins[i].prova.as_ref()) {
                    self.clip = p.testo();
                }
            }
            stampa::STAMPA => {
                if let Some(t) = tgt {
                    self.stampa_apri(t);
                }
            }
            fogli::VERSIONI => {
                if let Some(t) = tgt {
                    self.versioni(t, None);
                }
            }
            29 => {
                if let Some(t) = tgt {
                    self.separate(t);
                }
            }
            31 => {
                if let Some((a, b)) = tgt.and_then(|t| self.index(t)).and_then(|i| Some((self.wins[i].id, self.wins[self.under(i)?].id))) {
                    self.stack_join(a, b);
                }
            }
            fogli::STACK..=68 => {
                if let Some(m) = tgt.and_then(|t| self.index(t)).and_then(|i| self.members(i).get((id - fogli::STACK) as usize).copied()) {
                    let m = self.wins[m].id;
                    self.focus_id(m);
                }
            }
            42 => self.ask(),
            43 => {
                self.show_overlay(Overlay::Launcher);
                self.launcher_cat = 4;
            }
            40 | 41 => {
                if let Some(f) = self.fs.lookup(self.fs.docs, "Leggimi.txt") {
                    self.open(AppKind::Editor, Some(f));
                }
            }
            900 => {
                if let Some(k) = self.ctx_target {
                    self.avvia(k);
                }
            }
            902 => {
                if let Some(k) = self.ctx_target {
                    self.quit(k);
                }
            }
            903 => self.show_overlay(Overlay::Mission),
            904 => {
                if let Some(k) = self.ctx_target {
                    if !self.pinned.contains(&k) {
                        self.pinned.push(k);
                    }
                }
            }
            905 => {
                let t = self.ctx_target;
                self.pinned.retain(|a| Some(*a) != t);
            }
            906 => self.open_settings("dock"),
            910 => {
                let t = self.fs.trash;
                self.open(AppKind::Files, Some(t));
            }
            911 => self.chiedi_svuota(Vec::new()),
            920 => {
                let d = self.fs.desktop;
                let now = crate::fs::mins_of(self.time.day, self.time.month - 1, self.time.year, self.time.hour, self.time.min);
                let f = self.fs.mkdir(d, "Cartella senza titolo", now);
                self.segna(Passo::Nuovo(f), "Nuova cartella");
                self.desk_sel = Some(f);
            }
            922 => self.show_overlay(Overlay::Mission),
            923 => {}
            925 => self.annulla_diario(),
            930 => self.show_overlay(Overlay::Control),
            931 => self.show_overlay(Overlay::Notifications),
            932 => self.tray_menu(),
            933 => {
                self.open(AppKind::Files, None);
            }
            938 => self.keys_sheet(),
            935 => {
                self.cfg.lettore = !self.cfg.lettore;
                self.detto.clear();
                self.scene_ok = false;
            }
            934 => {
                self.segna(Passo::Scelte(self.cfg, self.focus_mode), "Contrasto alto");
                self.cfg.contrasto = !self.cfg.contrasto;
                self.restyle();
            }
            948 | 949 => {
                self.lente = if id == 948 { (self.lente + 2).min(16) } else { (self.lente - 2).max(4) };
                self.scene_ok = false;
            }
            936 => self.system_screen(),
            939 => self.ask(),
            940..=947 => {
                // Dal vassoio: torna in cima e si incolla nel foglio davanti (come Windows).
                if let Some(t) = self.tray.get((id - 940) as usize).cloned() {
                    self.clip = t;
                    self.overlay = Overlay::None;
                    self.key(Key::Char('v'), Mods { ctrl: true, ..Mods::NONE });
                }
            }
            barra::PERSONALIZZA => {
                if let Some(t) = tgt.or(top) {
                    self.apri_cassetto(t);
                }
            }
            barra::TOGLI => {
                if let Some(i) = tgt.and_then(|t| self.index(t)) {
                    self.togli_verbo(i);
                }
            }
            980..=999 => {
                let apps = self.switch_apps();
                if let Some(&a) = apps.get((id - 980) as usize) {
                    self.quit(a);
                }
            }
            RIGA_SCHEDE => {
                if let Some(i) = tgt.and_then(|t| self.index(t)) {
                    self.gira((self.wins[i].app.kind(), RIGA_SCHEDE));
                }
            }
            porta::SPOSTA_QUI | porta::COPIA_QUI => self.porta_scelta(id == porta::COPIA_QUI),
            LUCE | 3023 => {
                if let Some(k) = tgt.and_then(|t| self.index(t)).map(|i| self.wins[i].app.kind()) {
                    let v = (k, id != LUCE);
                    let on = self.luci.contains(&v);
                    self.luci.retain(|l| l.0 != k);
                    if !on {
                        self.luci.push(v);
                    }
                }
            }
            FISSA => {
                if let Some(i) = tgt.and_then(|t| self.index(t)) {
                    self.wins[i].fissa ^= true;
                }
            }
            950 => {
                if let Some(o) = self.menu_owner.or(top).filter(|&o| !self.index(o).is_some_and(|i| self.wins[i].fissa)) {
                    self.close(o);
                }
            }
            951 => {
                if let Some(o) = self.menu_owner.or(top) {
                    self.terminate(o);
                }
            }
            952 => {
                (self.overlay, self.dock_foc, self.scene_ok) = (Overlay::None, 1, false);
            }
            // Icona della scrivania: Apri, Apri con › (la lista accanto, `entra_accanto`), Sposta nel Cestino.
            927 => {
                if let Some(f) = self.desk_sel {
                    self.open_file(f);
                }
            }
            929 => {
                if let Some(f) = self.desk_sel.take() {
                    self.butta(vec![f]);
                }
            }
            970..=979 => {
                if let Some(w) = self.wins.get((id - 970) as usize) {
                    self.terminate(w.id);
                }
            }
            960..=968 => {
                if let Some(i) = self.menu_owner.or(top).and_then(|o| self.index(o)) {
                    self.wins[i].space = (id - 960) as usize;
                }
            }
            _ => {
                // Voce dell'app.
                let owner = self.menu_owner.or(top);
                if let Some(i) = owner.and_then(|o| self.index(o)) {
                    let wid = self.wins[i].id;
                    let mut cx = ctx!(self);
                    self.wins[i].app.menu(&mut cx, id);
                    self.touched(wid);
                }
                self.process_reqs();
            }
        }
    }

    fn dock_click(&mut self, it: DockItem) {
        match it {
            DockItem::Launchpad => self.indice(),
            DockItem::Trash => {
                let t = self.fs.trash;
                self.open(AppKind::Files, Some(t));
            }
            DockItem::Minimized(id) => self.focus_id(id),
            // Linguetta: il foglio davanti si posa sull'Orizzonte, gli altri tornano davanti.
            DockItem::Sheet(id) => {
                if self.top_index().map(|i| self.wins[i].id) == Some(id) {
                    self.minimize(id);
                } else {
                    self.focus_id(id);
                }
            }
            DockItem::Pager(sp) => self.go_space(sp),
            // Tessera di un'app al centro: se è davanti, il suo foglio dopo (o si posa, se è uno solo);
            // se no il suo foglio usato per ultimo.
            DockItem::Gruppo(k) => {
                let ids: Vec<u32> = self.wins.iter().filter(|w| w.space == self.space && w.app.kind() == k).map(|w| w.id).collect();
                match self.top_index().and_then(|i| ids.iter().position(|&id| id == self.wins[i].id)) {
                    Some(_) if ids.len() == 1 => self.minimize(ids[0]),
                    Some(p) => self.focus_id(ids[(p + 1) % ids.len()]),
                    None => self.dock_click(DockItem::App(k)),
                }
            }
            DockItem::Scaricati => {
                let d = self.fs.downloads;
                self.open(AppKind::Files, Some(d));
            }
            DockItem::ShowDesk => {
                let ids: Vec<u32> = self.wins.iter().filter(|w| w.space == self.space && !w.min).map(|w| w.id).collect();
                if ids.is_empty() {
                    for w in self.wins.iter_mut().filter(|w| w.space == self.space) {
                        w.min = false;
                    }
                } else {
                    for id in ids {
                        self.minimize(id);
                    }
                }
            }
            DockItem::App(k) => {
                // Ultima finestra usata dell'app, se c'è; altrimenti avvia.
                let last = self.mru.iter().rev().copied().find(|id| self.index(*id).map_or(false, |i| self.wins[i].app.kind() == k));
                match last {
                    Some(id) => self.focus_id(id),
                    None => {
                        self.avvia(k);
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- Cerca

    /// Risultati a gruppi (`SearchHit::gruppo`): icona, titolo, nota, azione.
    fn search_results(&self) -> Vec<(AppIcon, String, String, SearchHit)> {
        let q = crate::fs::lower(self.query.text.trim());
        let mut v = Vec::new();
        if q.is_empty() {
            return v;
        }
        if let Some(val) = haiku_calcolatrice::calcola(&q) {
            v.push((AppIcon::Calculator, format!("= {val}"), "Calcolatrice".into(), SearchHit::Calc));
        }
        for a in ALL_APPS.iter().copied().chain([AppKind::About, AppKind::Fonts, AppKind::Installer]).chain(self.installate()) {
            if crate::fs::lower(a.name()).contains(&q) || a.keywords().contains(q.as_str()) {
                v.push((a.icon(), a.name().into(), app_desc(a).into(), SearchHit::App(a)));
            }
        }
        if q.len() > 2 {
            for (i, n) in apps::settings::pane_names().enumerate() {
                if crate::fs::lower(crate::lang::tr(n)).contains(&q) || apps::settings::PANE_WORDS[i].contains(q.as_str()) {
                    v.push((AppIcon::Settings, n.into(), "Impostazioni".into(), SearchHit::Pane(i as u16)));
                }
            }
        }
        v.extend(self.search_commands(&q).into_iter().take(5));
        for f in self.fs.search(crate::fs::ROOT, &q, 12) {
            let n = self.fs.node(f);
            if matches!(n.kind, Kind::App(_)) || crate::pacchetti::di(&self.fs, f).is_some() {
                continue;
            }
            let parent = self.fs.display_name(n.parent);
            v.push((icona_di(&self.fs, f), self.fs.display_name(f), format!("{} — {}", n.type_name(), parent), SearchHit::File(f)));
        }
        // Dentro i documenti: righe di testo e metadati.
        for (f, snip) in self.fs.search_content(&q, 8) {
            let n = self.fs.node(f);
            v.push((icona_di(&self.fs, f), n.name.clone(), format!("«{}»", snip), SearchHit::File(f)));
        }
        // Chi si chiama proprio così viene per primo, prima di chi c'entra per un sinonimo.
        v.sort_by_key(|r| crate::fs::lower(&r.1) != q && crate::fs::lower(crate::lang::tr(&r.1)) != q);
        // I file prima dei comandi solo se uno comincia proprio così; al più quattro cose per gruppo.
        let file = v.iter().any(|h| matches!(h.3, SearchHit::File(_)) && crate::fs::lower(&h.1).starts_with(&q));
        let ordine = if file { ["App", "File", "Comandi e impostazioni"] } else { ["App", "Comandi e impostazioni", "File"] };
        ordine.into_iter().flat_map(|g| v.iter().filter(move |h| h.3.gruppo() == g).take(4)).cloned().collect()
    }

    /// Comandi dell'app attiva e del sistema per nome o sinonimo (elenco dei verbi): sottotitolo «tasto · menu».
    fn search_commands(&self, q: &str) -> Vec<(AppIcon, String, String, SearchHit)> {
        let mut v: Vec<(AppIcon, String, String, SearchHit)> = Vec::new();
        if q.chars().count() == 1 {
            return v; // vuota: tutti (categoria Comandi dell'Indice)
        }
        let app = self.active_app();
        // Prima i comandi dell'app, poi quelli del sistema (menu 0).
        let menus = self.app_menus();
        for (mi, (title, items)) in menus.iter().enumerate().skip(1).chain(menus.iter().enumerate().take(1)) {
            let place = match mi {
                0 => "HaikuOS",
                1 => app.map_or("File", |a| a.name()),
                _ => title,
            };
            for it in items.iter().filter(|it| it.enabled && it.id != 0 && !it.is_sep()) {
                let hit = crate::fs::lower(&it.label).contains(q) || it.also().split(' ').any(|w| w.starts_with(q));
                if !hit || v.iter().any(|c| c.1 == it.label || matches!(c.3, SearchHit::Cmd(id, _) if id == it.id)) {
                    continue;
                }
                let sub = if it.key.is_empty() { place.into() } else { format!("{} · {}", crate::lang::tr(it.key), place) };
                let icon = if mi == 0 || app.is_none() { AppIcon::Settings } else { app.map_or(AppIcon::Settings, |a| a.icon()) };
                v.push((icon, it.label.clone(), sub, SearchHit::Cmd(it.id, it.verb)));
            }
        }
        v
    }

    /// Apre una voce di Cerca o dell'Indice.
    fn hit_open(&mut self, hit: SearchHit) {
        self.overlay = Overlay::None;
        match hit {
            SearchHit::App(a) => {
                self.avvia(a);
            }
            SearchHit::File(f) => self.open_file(f),
            SearchHit::Place(d) => {
                self.open(AppKind::Files, Some(d));
            }
            SearchHit::Calc => {
                self.open(AppKind::Calculator, None);
            }
            SearchHit::Cmd(id, _) => {
                self.menu_owner = None;
                match self.app_menus().into_iter().flat_map(|m| m.1).find(|it| it.id == id) {
                    Some(it) => self.run(it),
                    None => self.menu_action(id),
                }
            }
            SearchHit::Pane(i) => {
                self.menu_owner = Some(self.open(AppKind::Settings, None));
                self.menu_action(1000 + i);
                self.menu_owner = None;
            }
        }
    }

    // ---------------------------------------------------------------- Cmd+Tab

    fn switch_apps(&self) -> Vec<AppKind> {
        let mut v: Vec<AppKind> = Vec::new();
        for id in self.mru.iter().rev() {
            if let Some(i) = self.index(*id) {
                let k = self.wins[i].app.kind();
                if !v.contains(&k) {
                    v.push(k);
                }
            }
        }
        for w in &self.wins {
            let k = w.app.kind();
            if !v.contains(&k) {
                v.push(k);
            }
        }
        v
    }

    /// Finestre per Alt+Tab con miniature (KDE/GNOME), più recenti prima.
    fn switch_wins(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.mru.iter().rev().copied().filter(|id| self.index(*id).is_some()).collect();
        for w in &self.wins {
            if !v.contains(&w.id) {
                v.push(w.id);
            }
        }
        v
    }

    fn switch_len(&self) -> usize {
        if self.cfg.switcher == Switcher::Thumbnails {
            self.switch_wins().len()
        } else {
            self.switch_apps().len()
        }
    }

    fn switcher_cells(&self) -> Vec<Rect> {
        if self.cfg.switcher == Switcher::Thumbnails {
            let n = self.switch_wins().len() as i32;
            let cw = ((self.w - 80) / n.max(1)).min(if self.h < 400 { 120 } else { 240 });
            let ch = cw * 3 / 4;
            let x0 = (self.w - n * cw) / 2;
            return (0..n).map(|i| Rect::new(x0 + i * cw, self.h / 2 - ch / 2, cw, ch)).collect();
        }
        let n = self.switch_apps().len() as i32;
        let cell = if self.h < 400 { 56 } else { 96 };
        let w = n * cell + 24;
        let x0 = (self.w - w) / 2 + 12;
        let y = self.h / 2 - cell / 2;
        (0..n).map(|i| Rect::new(x0 + i * cell, y, cell, cell)).collect()
    }

    fn switcher_hit(&self, x: i32, y: i32) -> Option<usize> {
        self.switcher_cells().iter().position(|r| r.contains(x, y))
    }

    fn commit_switch(&mut self) {
        if self.cfg.switcher == Switcher::Thumbnails {
            self.overlay = Overlay::None;
            if let Some(&id) = self.switch_wins().get(self.switch_sel) {
                self.focus_id(id);
            }
            self.scene_ok = false;
            return;
        }
        let apps = self.switch_apps();
        self.overlay = Overlay::None;
        if let Some(&k) = apps.get(self.switch_sel) {
            let last = self.mru.iter().rev().copied().find(|id| self.index(*id).map_or(false, |i| self.wins[i].app.kind() == k));
            if let Some(id) = last {
                self.focus_id(id);
            }
        }
        self.scene_ok = false;
    }

    // ---------------------------------------------------------------- Mission Control

    fn mission_spaces(&self) -> Vec<Rect> {
        let n = self.spaces as i32 + 1;
        let tw = (self.w / 8).clamp(60, 200);
        let th = tw * self.h / self.w;
        let total = n * tw + (n - 1) * 16;
        let x0 = (self.w - total) / 2;
        let top = if self.cfg.activities { self.th.bar_h + 18 } else { self.th.bar_h / 2 + 10 };
        let (tw2, th2) = if self.cfg.activities { (tw * 3 / 4, th * 3 / 4) } else { (tw, th) };
        let total2 = n * tw2 + (n - 1) * 16;
        let x2 = (self.w - total2) / 2;
        let _ = x0;
        (0..n).map(|i| Rect::new(x2 + i * (tw2 + 16), top, tw2, th2)).collect()
    }

    fn mission_space_hit(&self, x: i32, y: i32) -> Option<usize> {
        let v = self.mission_spaces();
        v.iter().position(|r| r.inset(-6).contains(x, y)).filter(|&i| i < self.spaces)
    }

    /// Disposizione delle finestre dello spazio corrente in griglia, mantenendo le proporzioni.
    fn mission_layout(&self) -> Vec<(u32, Rect)> {
        let ws: Vec<&Win> = match self.expose {
            Some(k) => self.wins.iter().filter(|w| w.app.kind() == k).collect(),
            None => self.wins.iter().filter(|w| w.space == self.space && !w.min).collect(),
        };
        let n = ws.len() as i32;
        if n == 0 {
            return Vec::new();
        }
        let sp = self.mission_spaces();
        let top = sp[0].b() + 30;
        let area = Rect::new(40, top, self.w - 80, self.h - top - 40);
        let cols = match n {
            1 => 1,
            2..=4 => 2,
            5..=9 => 3,
            _ => 4,
        };
        let rows = (n + cols - 1) / cols;
        let cw = area.w / cols;
        let ch = area.h / rows;
        ws.iter()
            .enumerate()
            .map(|(i, w)| {
                let cell = Rect::new(area.x + (i as i32 % cols) * cw, area.y + (i as i32 / cols) * ch, cw, ch).inset(14);
                let k = (cell.w * 1024 / w.frame.w.max(1)).min((cell.h - 22) * 1024 / w.frame.h.max(1)).min(1024);
                let (tw, tth) = (w.frame.w * k / 1024, w.frame.h * k / 1024);
                (w.id, Rect::new(cell.x + (cell.w - tw) / 2, cell.y + (cell.h - 22 - tth) / 2, tw, tth))
            })
            .collect()
    }

    fn mission_press(&mut self, x: i32, y: i32) {
        if self.cfg.activities && self.dock_layout().1.contains(x, y) && matches!(self.cfg.dock, DockPos::Panel | DockPos::Horizon) {
            // Il pannello resta usabile nelle Attività.
            self.overlay = Overlay::None;
            let (items, _) = self.dock_layout();
            if let Some((it, _)) = items.iter().find(|(_, r)| r.inset(-3).contains(x, y)) {
                self.dock_click(*it);
            }
            return;
        }
        if let Some((i, tf)) = self.space_edit.take() {
            self.rename_space(i, &tf.text);
        }
        let sp = self.mission_spaces();
        for (i, r) in sp.iter().enumerate() {
            // Doppio clic sul nome: si rinomina il tavolo (anche F2 nella panoramica).
            if i < self.spaces && self.last_click.3 >= 2 && Rect::new(r.x, r.b(), r.w, self.th.fs + 12).contains(x, y) {
                self.space_edit = Some((i, ui::TextField::new(self.space_names.get(i).map_or("", |n| n))));
                return;
            }
            if i < self.spaces && self.spaces > 1 && !self.cfg.dynamic_spaces && Rect::new(r.x - 8, r.y - 8, 18, 18).contains(x, y) {
                // Chiude la scrivania: le finestre vanno su quella precedente.
                let to = i.saturating_sub(1);
                for w in self.wins.iter_mut() {
                    if w.space == i {
                        w.space = to;
                    } else if w.space > i {
                        w.space -= 1;
                    }
                }
                self.spaces -= 1;
                if i < self.space_names.len() {
                    self.space_names.remove(i);
                }
                self.cfg.spaces = self.cfg.spaces.min(self.spaces).max(1);
                self.space = self.space.min(self.spaces - 1);
                return;
            }
            if r.contains(x, y) {
                if i == self.spaces {
                    self.add_space();
                } else {
                    self.go_space(i);
                }
                return;
            }
        }
        if let Some((id, _)) = self.mission_layout().into_iter().find(|(_, r)| r.contains(x, y)) {
            self.drag = Drag::Mission { id, x, y };
            return;
        }
        self.overlay = Overlay::None;
    }

    fn mission_release_click(&mut self) {
        if let Drag::Mission { id, x, y } = self.drag {
            if (self.mx - x).abs() < 5 && (self.my - y).abs() < 5 {
                self.overlay = Overlay::None;
                self.focus_id(id);
            }
        }
    }

    // ---------------------------------------------------------------- Regolazioni

    /// Regolazioni «Cinque, sette, cinque» (Ivan 21/12/2026): cinque cerchi per collegarsi, due
    /// cursori (schermo, suono), cinque cerchi di strumenti; sotto la musica, se c'è, e la batteria.
    /// Un foglio solo con l'angolo concentrico (12 di margine + 22 dei cerchi). Torna il foglio e i
    /// bersagli: 1-5 e 6-8, 20, 21 cerchi, 10-11 cursori, 12-18 il player (`TASTI_PLAYER`).
    fn control_layout(&self) -> (Rect, Vec<(Rect, u8)>) {
        // Appeso 6 punti sotto l'isola dello stato, col bordo destro sul suo (come i menu dell'isola dell'app).
        let w = 330.min(self.w - 12);
        let (x, y0) = (self.w - w - 6 + 12, self.th.bar_h + 4 + 12);
        let iw = w - 24;
        let mut v = Vec::new();
        for (row, ks) in [(0, [1u8, 2, 3, 4, 5]), (154, [6, 7, 8, 21, 20])] {
            for (i, k) in ks.into_iter().enumerate() {
                v.push((Rect::new(x + i as i32 * (iw - 44) / 4, y0 + row, 44, 44), k));
            }
        }
        v.push((Rect::new(x + 8, y0 + 60, iw - 14, 32), 10));
        v.push((Rect::new(x + 8, y0 + 102, iw - 14, 32), 11));
        let mut y = y0 + 198;
        if self.media.track.is_some() || self.battery.is_some() {
            y += 33;
        }
        if self.media.track.is_some() {
            for (q, t) in player::zone(player::Misura::Riga, Rect::new(x + 4, y, iw - 8, player::ALTA_RIGA), &self.media, &self.th) {
                v.push((q, 12 + TASTI_PLAYER.iter().position(|&e| e == t).unwrap_or(0) as u8));
            }
            y += player::ALTA_RIGA + if self.battery.is_some() { 14 } else { 0 };
        }
        y += if self.battery.is_some() { 26 } else { 12 };
        (Rect::new(x - 12, y0 - 12, w, y - y0 + 12), v)
    }

    fn control_rect(&self) -> Rect {
        self.control_layout().0
    }

    /// Il nome di un pezzo delle Regolazioni, per il lettore di schermo e il cartellino.
    fn control_nome(&self, k: u8) -> String {
        let tr = crate::lang::tr;
        let on = |b: bool| tr(if b { "acceso" } else { "spento" });
        match k {
            1 => format!("Wi-Fi, {}", on(crate::wifi::acceso())),
            2 => format!("Bluetooth, {}", on(crate::bluetooth::acceso())),
            3 => format!("{}, {}", tr("Uso in aereo"), on(crate::wifi::aereo())),
            4 => format!("{}, {}", tr("Silenzio"), on(self.focus_mode)),
            5 => format!("{}, {}", tr("Luce di sera"), on(self.th.dark)),
            6 => format!("{}, {}", tr("Contrasto alto"), on(self.cfg.contrasto)),
            7 => format!("{}, {}", tr("Lente"), on(self.lente > 4)),
            8 => tr("Registra lo schermo").into(),
            10 => format!("{} {}%", tr("Luminosità"), self.brightness / 10),
            11 => format!("{} {}%", tr("Volume"), self.media.volume.clamp(0, 1000) / 10),
            12..=18 => TASTI_PLAYER[k as usize - 12].nome(&self.media),
            20 => tr("Impostazioni di sistema…").trim_end_matches('…').into(),
            21 => tr("Blocca schermo").into(),
            _ => String::new(),
        }
    }

    fn control_click(&mut self, x: i32, y: i32) {
        let Some((r, k)) = self.control_layout().1.into_iter().find(|t| t.0.contains(x, y)) else { return };
        self.cfoc = 0;
        match k {
            1 => crate::wifi::accendi(!crate::wifi::acceso()),
            2 => crate::bluetooth::accendi(!crate::bluetooth::acceso()),
            3 => crate::wifi::in_aereo(!crate::wifi::aereo()),
            4 => {
                self.segna(Passo::Scelte(self.cfg, self.focus_mode), "Silenzio");
                self.focus_mode = !self.focus_mode;
            }
            5 => {
                self.segna(Passo::Scelte(self.cfg, self.focus_mode), "Luce di sera");
                self.cfg.mode = if self.th.dark { crate::config::Mode::Light } else { crate::config::Mode::Dark };
                self.restyle();
            }
            6 => self.menu_action(934),
            7 => self.lente = if self.lente > 4 { 4 } else { 8 },
            8 if self.rec.is_some() => self.stop_recording(),
            8 => {
                self.overlay = Overlay::None;
                self.start_capture(CapMode::Area, true);
            }
            // Il segno: muto, o la luce al minimo; la traccia si trascina.
            10 | 11 if ui::slider_zone(r, 28).0.contains(x, y) => self.al_minimo(k),
            10 | 11 => {
                self.drag = Drag::Slider(k);
                self.control_slider(k, x);
            }
            12 => {
                self.overlay = Overlay::None;
                self.open(AppKind::Music, None);
            }
            13..=18 => {
                let t = TASTI_PLAYER[k as usize - 12];
                if player::premi(&mut self.media, t, r, x) {
                    self.drag = Drag::Player(t, r);
                } else if !self.running(AppKind::Music) {
                    self.open(AppKind::Music, None);
                }
            }
            20 => {
                self.overlay = Overlay::None;
                self.open(AppKind::Settings, None);
            }
            21 => self.lock(),
            _ => {}
        }
        self.scene_ok = false;
    }

    fn control_slider(&mut self, k: u8, x: i32) {
        let r = self.control_layout().1.into_iter().find(|t| t.1 == k).map_or(Rect::default(), |t| t.0);
        let v = ui::slider_value(ui::slider_zone(r, 28).1, x);
        if k == 10 {
            self.brightness = v.max(LUCE_MIN);
        } else {
            (self.media.volume, self.media.muto) = (v, 0);
        }
        self.scene_ok = false;
    }

    /// Un tasto del suono, da tastiere e telecomandi (usage HID «consumer»). Il volume va anche a schermo bloccato; un
    /// passo è il 5%.
    pub fn tasto_media(&mut self, usage: u16) {
        use crate::bluetooth::Tasto::*;
        let suona = self.media.playing;
        self.cuffie(match usage {
            0xE9 | 0xEA => Volume((self.media.volume + if usage == 0xE9 { 50 } else { -50 }).clamp(0, 1000)),
            0xE2 => Muto,
            0xCD => Suona,
            0xB0 if !suona => Suona,
            0xB1 | 0xB7 => Ferma,
            0xB5 => Avanti,
            0xB6 => Indietro,
            _ => return,
        });
    }

    /// Un tasto delle cuffie: va a ciò che si sente, l'anteprima rapida o il brano; il volume è quello del computer.
    fn cuffie(&mut self, t: crate::bluetooth::Tasto) {
        use crate::bluetooth::Tasto::*;
        let m = if self.overlay == Overlay::QuickLook && self.ql_media().track.is_some() { self.ql.suona() } else { &mut self.media };
        match t {
            Suona => m.cmd = 1,
            Ferma if m.playing => m.cmd = 1,
            Ferma => {}
            Avanti => m.cmd = 2,
            Indietro => m.cmd = 3,
            Volume(v) => (self.media.volume, self.media.muto) = (v, 0),
            Muto => self.media.muta(),
        }
        self.scene_ok = false;
    }

    /// Il segno di un cursore: il suono tace, la luce va al minimo; di nuovo, com'era.
    fn al_minimo(&mut self, k: u8) {
        if k == 11 {
            return self.media.muta();
        }
        (self.luce_prima, self.brightness) = if self.brightness > LUCE_MIN { (self.brightness, LUCE_MIN) } else { (0, self.luce_prima.max(500)) };
    }

    /// Frecce, Invio ed Esc nelle Regolazioni (una grammatica sola dal GBA al PC): le frecce vanno
    /// al cerchio più vicino in quella direzione; sui cursori destra e sinistra muovono di un settimo.
    fn control_key(&mut self, k: Key) {
        let t = self.control_layout().1;
        self.scene_ok = false;
        let Some(&(r, c)) = t.iter().find(|e| e.1 == self.cfoc) else {
            self.cfoc = t[0].1;
            return;
        };
        let dx = match k {
            Key::Left => -1,
            Key::Right => 1,
            Key::Up | Key::Down => 0,
            Key::Enter | Key::Char(' ') if c == 10 || c == 11 => return self.al_minimo(c),
            Key::Enter | Key::Char(' ') if c != 16 => {
                self.control_click(r.cx(), r.cy());
                self.cfoc = c;
                return;
            }
            _ => return,
        };
        if dx != 0 && (c == 10 || c == 11) {
            let v = if c == 10 { &mut self.brightness } else { &mut self.media.volume };
            *v = (*v + dx * 143).clamp(if c == 10 { LUCE_MIN } else { 0 }, 1000);
            return;
        }
        if dx != 0 && c == 16 {
            let m = &mut self.media;
            m.pos = (m.pos as i32 + dx * 5000).clamp(0, m.dur as i32) as u32;
            m.vai = Some(m.pos);
            return;
        }
        let rs: Vec<Rect> = t.iter().map(|e| e.0).collect();
        if let Some(j) = t.iter().position(|e| e.1 == c).and_then(|i| vicino(&rs, i, k)) {
            self.cfoc = t[j].1;
        }
    }

    // ---------------------------------------------------------------- centro notifiche

    /// Tavoli e Avvisi con le frecce: la prima freccia sceglie la prima carta, Invio apre il
    /// foglio o l'app dell'avviso, Canc toglie l'avviso (docs/carta-e-luce.md §5, fase 8).
    fn frecce_key(&mut self, k: Key) {
        self.scene_ok = false;
        let avvisi = self.overlay == Overlay::Notifications;
        let rs: Vec<Rect> = if avvisi { self.notif_rows().into_iter().map(|e| e.1).collect() } else { self.mission_layout().into_iter().map(|e| e.1).collect() };
        let i = self.ksel.wrapping_sub(1);
        match k {
            _ if i >= rs.len() => self.ksel = (!rs.is_empty()) as usize,
            Key::Enter | Key::Delete if avvisi => self.notif_open(i, k == Key::Delete),
            Key::Enter => {
                self.overlay = Overlay::None;
                self.focus_id(self.mission_layout()[i].0);
            }
            _ => self.ksel = vicino(&rs, i, k).map_or(self.ksel, |j| j + 1),
        }
    }

    /// Il fuoco delle frecce fuori dai menu: tessera dell'Orizzonte, foglio nei Tavoli, carta di
    /// Avvisi. Un filo di luce staccato di 3 punti, come nel Pannello rapido.
    fn paint_frecce(&mut self, p: &mut Painter) {
        let r = match self.overlay {
            Overlay::None if self.dock_foc > 0 => self.dock_layout().0.get(self.dock_foc - 1).map(|e| e.1),
            Overlay::Mission if self.ksel > 0 => self.mission_layout().get(self.ksel - 1).map(|e| e.1),
            Overlay::Notifications if self.ksel > 0 => self.notif_rows().get(self.ksel - 1).map(|e| e.1),
            _ if !self.left => self.testa_sotto().and_then(|id| self.horizon_tab(id)),
            _ => None,
        };
        if let Some(r) = r {
            // Tessere e pillole hanno l'anello tondo, righe e fogli gli angoli della carta.
            p.stroke(r.inset(-4), if r.h <= 48 { r.h / 2 + 4 } else if self.overlay == Overlay::Notifications { 18 } else { 12 }, 2, self.th.accent);
        }
        self.paint_porta(p);
    }

    /// Il nome di una tessera dell'Orizzonte, per il lettore di schermo.
    fn dock_nome(&self, it: DockItem) -> String {
        let tr = crate::lang::tr;
        match it {
            DockItem::Launchpad => tr("Indice").into(),
            DockItem::App(a) | DockItem::Gruppo(a) => a.name().into(),
            DockItem::Minimized(id) | DockItem::Sheet(id) => self.index(id).map_or(String::new(), |i| self.wins[i].app.title(&self.fs)),
            DockItem::Trash => tr("Cestino").into(),
            DockItem::Pager(i) => self.space_name(i),
            DockItem::ShowDesk => tr("Mostra la scrivania").into(),
            DockItem::Scaricati => tr("Scaricati").into(),
        }
    }

    /// «Foglio chiuso · Annulla», finché l'ultimo foglio chiuso si può riaprire.
    pub fn closed_rect(&self) -> Option<Rect> {
        self.closed.as_ref().filter(|_| !self.pagina()).map(|_| self.annulla_rect())
    }

    /// Riapre l'ultimo foglio chiuso com'era: contenuto e posto, sul tavolo di adesso.
    pub fn reopen_closed(&mut self) {
        if let Some((mut w, _)) = self.closed.take() {
            // App a finestra unica già riaperta nel frattempo: basta portarla davanti.
            if let Some(id) = self.wins.iter().find(|x| single(x.app.kind()) && x.app.kind() == w.app.kind()).map(|x| x.id) {
                return self.focus_id(id);
            }
            w.app.dorme(false);
            w.anim = None;
            w.min = false;
            w.space = self.space;
            self.mru.push(w.id);
            self.wins.push(w);
            self.scene_ok = false;
        }
    }

    /// «Esc o F11 per uscire» in alto al centro, sotto i comandi dell'app, per 2,5 s dopo l'ingresso a
    /// schermo intero.
    pub fn full_hint_rect(&self) -> Option<Rect> {
        self.full_hint?;
        let (w, h) = (self.th.fs * 22, self.th.row_h + 6);
        Some(Rect::new((self.w - w) / 2, self.h / 10, w, h))
    }

    fn paint_full_hint(&mut self, p: &mut Painter) {
        let Some(r) = self.full_hint_rect() else { return };
        // Etichetta d'inchiostro come «Foglio chiuso»: si legge su tutto.
        let th = self.th;
        p.rrect(r, r.h / 2, th.text);
        // In un programma ospitato Esc è suo.
        let t = if self.bare_top() { "F11 per uscire dallo schermo intero" } else { "Esc o F11 per uscire dallo schermo intero" };
        p.text_center(r, th.fs, crate::lang::tr(t), th.window, Weight::Regular);
    }

    /// «Foglio chiuso · Annulla» in basso al centro, per 8 s.
    fn paint_closed(&mut self, p: &mut Painter) {
        if self.pagina() {
            return;
        }
        if let Some((_, v)) = &self.svuota {
            let (t, verbo) = if v.is_empty() { ("Svuotare il Cestino? Non si torna indietro", "Svuota") } else { ("Eliminare per sempre? Non si torna indietro", "Elimina") };
            self.annulla_r = ui::biglietto_verbo(p, self.work(), crate::lang::tr(t), Some(crate::lang::tr(verbo)), &self.th);
            return;
        }
        match (&self.avviso, &self.closed) {
            (Some((t, _)), _) => {
                let t = t.clone();
                self.paint_annulla(p, &t)
            }
            (_, Some(_)) => self.paint_annulla(p, "Foglio chiuso"),
            _ => self.annulla_r = Rect::default(),
        }
    }

    fn toast_rect(&self) -> Option<Rect> {
        if self.toasts.is_empty() {
            return None;
        }
        let w = 380.min(self.w - 16);
        if self.cfg.notif_top {
            return Some(Rect::new((self.w - w) / 2, self.th.bar_h + 8, w, 64));
        }
        Some(Rect::new(self.w - w - 10, self.th.bar_h + 8, w, 64))
    }

    // ---------------------------------------------------------------- icone sulla scrivania

    /// Dove sta l'icona di `f` sulla scrivania (per il tasto Menu, le prove e le anteprime).
    pub fn desk_icon_rect(&self, f: Id) -> Option<Rect> {
        self.desk_icons().into_iter().find(|e| e.0 == f).map(|e| e.1)
    }

    fn desk_icons(&self) -> Vec<(Id, Rect)> {
        // Telefono a tasti: la schermata di inizio è l'ora, senza file sul fondo.
        if self.forma == Forma::Tastierino {
            return Vec::new();
        }
        let items = self.fs.sorted(self.fs.desktop, crate::fs::Sort::Name, false);
        let cell = if self.h < 400 { (64, 60) } else { (92, 86) };
        let top = self.th.bar_h + 12;
        let rows = ((self.h - top - self.cfg.dock_size - 30) / cell.1).max(1);
        items
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id, Rect::new(12 + (i as i32 / rows) * cell.0, top + (i as i32 % rows) * cell.1, cell.0, cell.1)))
            .collect()
    }

    // ================================================================ disegno

    /// Generatore esterno dello sfondo dinamico (per esempio la GPU): riceve `w`, `h`, l'ora in
    /// sedicesimi e i pixel da riempire. Deve dare gli stessi pixel di `art::wallpaper`.
    pub fn set_wall_gen(&mut self, gen: Option<WallGen>) {
        self.wall_gen = gen;
        self.wall = None;
        self.scene_ok = false;
    }

    /// Cache dei disegni su disco (`rcache`): sfondo e miniature generate, compressi.
    pub fn cache_save(&self) -> Vec<u8> {
        let mut e: Vec<([u32; 6], &Bitmap)> = Vec::new();
        if let Some((w, h, k, b)) = &self.wall {
            if *k >= 0 {
                e.push(([0, *w as u32, *h as u32, *k as u32, 0, 0], b));
            }
        }
        e.extend(self.thumbs.export(&self.fs));
        let list: Vec<(&[u32; 6], u32, u32, &[u32])> = e.iter().map(|(k, b)| (k, b.w as u32, b.h as u32, &b.px[..])).collect();
        crate::rcache::save(&list)
    }

    /// Ricarica la cache dei disegni; restituisce quanti disegni sono stati rimessi.
    pub fn cache_load(&mut self, data: &[u8]) -> usize {
        let mut n = 0;
        for e in crate::rcache::load(data) {
            let b = Bitmap { w: e.w as i32, h: e.h as i32, px: e.px.into() };
            if e.key[0] == 0 {
                self.wall = Some((e.key[1] as i32, e.key[2] as i32, e.key[3] as i32, b));
                self.scene_ok = false;
                n += 1;
            } else if self.thumbs.import(&self.fs, &e.key, b) {
                n += 1;
            }
        }
        n
    }

    /// Una foto di casa nuova per volta: la miniatura e la voce da salvare (`foto_casa::miniatura`).
    pub fn miniatura_passo(&mut self) -> Option<(usize, u64, Vec<u8>, Vec<u8>)> {
        if self.fs.da_ridurre.is_empty() {
            return None;
        }
        let id = self.fs.da_ridurre.last().copied()?;
        let r = crate::foto_casa::miniatura(&mut self.fs);
        self.thumbs.dimentica(id);
        self.invalidate();
        r.or(Some((0, 0, Vec::new(), Vec::new())))
    }

    /// Una foto per volta per le persone (`volti::passo`): il numero del file di casa (se lo è) e le impronte.
    pub fn volti_passo(&mut self) -> Option<(u64, Vec<u8>)> {
        if self.fs.persone.da_fare.is_empty() {
            return None;
        }
        let r = crate::volti::passo(&mut self.fs);
        Some(r.map_or((0, Vec::new()), |(id, d)| (self.fs.numero(id).unwrap_or(0), d)))
    }

    /// Cambia ogni volta che si genera un disegno nuovo (sfondo o miniatura): allora conviene
    /// salvare di nuovo la cache.
    pub fn cache_gen(&self) -> u32 {
        self.thumbs.made.wrapping_add(self.walls_made)
    }

    fn wallpaper(&mut self) -> &Bitmap {
        let hour16 = match self.cfg.wallpaper {
            // Nel terminale tinta unita: poche sequenze sulla linea.
            _ if self.ingressi.celle => -1,
            // Senza più la sua foto, lo sfondo Foto torna dinamico.
            Wallpaper::Dynamic | Wallpaper::Photo => (self.time.hour * 16 + self.time.min * 16 / 60) as i32,
            Wallpaper::Single | Wallpaper::Carousel => 17 * 16 + 8,
            Wallpaper::Solid => -1,
        };
        let foto = self.sfondo.filter(|&f| self.cfg.wallpaper == Wallpaper::Photo && hour16 >= 0 && matches!(self.fs.get(f).map(|n| &n.kind), Some(Kind::Image { .. })));
        // Si rigenera ogni mezz'ora; la foto (chiave negativa: non va nella cache) quando cambia.
        let key = foto.map_or(hour16 / 8, |f| -2 - f as i32);
        let stale = !matches!(&self.wall, Some((w, h, k, _)) if *w == self.dw && *h == self.dh && *k == key);
        if stale {
            self.walls_made = self.walls_made.wrapping_add(1);
            let b = if let Some(f) = foto {
                match self.fs.node(f).kind {
                    Kind::Image { cap, .. } if cap > 0 => crate::foto_casa::pixel(&self.fs, f, cap, self.dw).map_or_else(|| Bitmap::new(self.dw, self.dh, 0xFF5D7FA6), |b| b.cover(self.dw, self.dh)),
                    // Una foto generata si disegna con le sue proporzioni, grande quanto basta a coprire.
                    Kind::Image { scene, seed, w, h, .. } => {
                        let (w, h, dw, dh) = (w.max(1) as i64, h.max(1) as i64, self.dw as i64, self.dh as i64);
                        let (pw, ph) = if w * dh > h * dw { (dh * w / h, dh) } else { (dw, dw * h / w) };
                        crate::art::photo(scene, seed, pw as i32, ph as i32, 0).cover(self.dw, self.dh)
                    }
                    _ => Bitmap::default(),
                }
            } else if hour16 < 0 {
                Bitmap::new(self.dw, self.dh, if self.th.dark { 0xFF1C2433 } else { 0xFF5D7FA6 })
            } else if let Some(gen) = self.wall_gen {
                let mut b = Bitmap::new(self.dw, self.dh, 0);
                gen(self.dw, self.dh, hour16, &mut b.px);
                b
            } else {
                crate::art::wallpaper(self.dw, self.dh, hour16)
            };
            self.wall = Some((self.dw, self.dh, key, b));
        }
        &self.wall.as_ref().unwrap().3
    }

    /// Disegna la scena (senza puntatore) in `buf` (dispositivo `dw`×`dh`, passo `stride`).
    pub fn draw_scene(&mut self, buf: &mut [u32], stride: usize) {
        self.scena_in(buf, stride, Rect::new(0, 0, self.dw, self.dh));
    }

    /// Porta `buf` dalla scena di prima a quella di adesso: ritorna le zone ridipinte.
    fn ridisegna(&mut self, buf: &mut [u32], stride: usize) -> Vec<Rect> {
        let mut lista = core::mem::take(&mut self.lista);
        lista.comincia(self.dw, self.dh);
        self.scena(Dove::Elenco(&mut lista), Rect::new(0, 0, self.dw, self.dh));
        let zone = if self.ingressi.celle {
            // Le lettere del terminale non sono pixel: dove è cambiato qualcosa si ridisegna da capo.
            let zone = lista.zone();
            for r in &zone {
                // Quel che le app chiedono disegnandosi l'hanno già chiesto scrivendo l'elenco.
                let n = self.reqs.len();
                self.scena_in(buf, stride, *r);
                self.reqs.truncate(n);
            }
            zone
        } else {
            self.pittore.as_mut().and_then(|p| p.dipingi(&mut lista, buf, stride)).unwrap_or_else(|| lista.dipingi(buf, stride, hvideo::team()))
        };
        self.lista = lista;
        zone
    }

    /// La scena subito nei pixel di `buf`, dentro `clip`.
    fn scena_in(&mut self, buf: &mut [u32], stride: usize, clip: Rect) {
        self.fonts.celle.iter_mut().for_each(|g| g.clear(clip));
        self.scena(Dove::pixel(buf, self.dw, self.dh, stride), clip);
        self.fonts.celle.iter_mut().for_each(|g| g.settle(clip, buf, stride));
    }

    fn scena(&mut self, su: Dove, clip: Rect) {
        self.thumbs.giro = self.thumbs.giro.wrapping_add(1);
        self.wallpaper();
        self.vetro_pronto();
        let piena = self.pagina_piena();
        let (w, h) = (self.w, self.h);
        self.fonts.carica(&self.fs);
        // I caratteri vanno al pittore; chi misura il testo mentre si disegna usa il suo.
        let mut fonts = core::mem::replace(&mut self.fonts, Fonts::empty());
        let mut p = Painter::su(su, self.dw, self.dh, self.scale, Some(&mut fonts));
        p.set_clip_dev(clip);
        if let Some(b) = self.vetro.as_ref().filter(|_| piena).map(|v| &v.1).or(self.wall.as_ref().map(|w| &w.3)) {
            p.finestra(b, (0, 0), Rect::new(0, 0, w + 1, h + 1), 0);
        }
        // Senza puntatore (tocco, console, terminale) niente evidenziazione al passaggio; nei
        // menu e nei trascinamenti la posizione resta: è la scelta, o il dito.
        let at = (self.mx, self.my);
        if !self.ingressi.puntatore && matches!(self.drag, Drag::None) && !matches!(self.overlay, Overlay::Context | Overlay::Menu(_)) {
            (self.mx, self.my) = (-99, -99);
        }
        self.paint(&mut p);
        (self.mx, self.my) = at;
        // Chi si accende sotto il puntatore: li dice tutti chi disegna tutto.
        if clip == Rect::new(0, 0, self.dw, self.dh) {
            (self.caldi, self.nomi, self.bordi) = (core::mem::take(&mut p.caldi), core::mem::take(&mut p.nomi), core::mem::take(&mut p.bordi));
        }
        drop(p);
        self.fonts = fonts;
        self.fonts.trim();
        self.icons.trim();
    }

    /// Il bordo della sveglia che suona, sopra tutto.
    fn paint_lampo(&self, p: &mut Painter) {
        if self.lampo {
            p.stroke(Rect::new(0, 0, self.w, self.h), 0, 8, self.th.seal);
        }
    }

    fn paint(&mut self, p: &mut Painter) {
        self.paint_tutto(p);
        self.paint_lampo(p);
    }

    fn paint_tutto(&mut self, p: &mut Painter) {
        if self.overlay == Overlay::Lock {
            self.paint_lock(p);
            return;
        }
        let (piena, vista) = (self.pagina_piena(), self.ia_vista());
        if self.cfg.desktop_icons && !piena {
            self.paint_desk_icons(p);
        }
        // Finestre, con l'eventuale scorrimento tra scrivanie.
        let ox = p.ox;
        if piena {
        } else if let Some((from, t0)) = self.space_anim.filter(|_| !vista) {
            let t = ease((self.now.wrapping_sub(t0) * 1024 / self.cfg.anim_ms.max(1)) as i32, false);
            let dir = if self.space > from { 1 } else { -1 };
            let shift = p.d(self.w) * (1024 - t) / 1024 * dir;
            p.ox = ox - p.d(self.w) * dir + shift;
            self.paint_windows(p, from);
            p.ox = ox + shift;
            self.paint_windows(p, self.space);
            p.ox = ox;
        } else if self.overlay != Overlay::Mission && !vista {
            self.paint_windows(p, self.space);
        }
        self.paint_join(p);
        if self.overlay == Overlay::Mission {
            self.paint_mission(p);
        }
        if vista {
            self.paint_indice(p);
            if !piena {
                self.paint_windows(p, self.space);
            }
        }
        if self.dock_visible() {
            self.paint_dock(p);
        } else if self.lineetta() && self.overlay != Overlay::Lock {
            // La lineetta: sul foglio davanti la striscia è del suo colore, sull'Inizio resta lo sfondo.
            let sopra = self.top_index().filter(|_| self.overlay == Overlay::None);
            let (w, h, th) = (self.w, self.h, sopra.map_or(self.th, |i| self.tema_di(i)));
            if sopra.is_some() {
                p.fill(Rect::new(0, h - LINEETTA, w, LINEETTA), th.window);
            }
            p.rrect(Rect::new(w / 2 - 56, h - LINEETTA / 2 - 2, 112, 4), 2, th.text);
        }
        if self.bar_visible() {
            self.paint_bar(p);
        }
        self.paint_spiega(p);
        self.paint_comandi(p);
        self.paint_sopra(p);
        self.paint_preso(p);
        self.paint_closed(p);
        self.paint_cartellini(p);
        self.paint_full_hint(p);
        self.paint_toasts(p);
        self.paint_lettore(p);
        match self.overlay {
            Overlay::Menu(_) | Overlay::Context => self.paint_menu(p),
            Overlay::Control => self.paint_control(p),
            Overlay::Notifications => self.paint_notifications(p),
            Overlay::Lavori => self.paint_lavori(p),
            Overlay::Barra => self.paint_cassetto(p),
            Overlay::Colore => self.paint_colore(p),
            Overlay::Switcher => self.paint_switcher(p),
            Overlay::Launcher => self.paint_launcher(p),
            Overlay::Capture => self.paint_capture(p),
            Overlay::QuickLook => self.paint_quicklook(p),
            Overlay::Admin => self.paint_admin(p),
            _ => {}
        }
        self.paint_frecce(p);
        self.paint_help(p);
        self.paint_capture_feedback(p);
        if self.brightness < 1000 {
            let a = ((1000 - self.brightness) * 200 / 1000) as u8;
            let full = Rect::new(0, 0, self.w, self.h);
            p.fill(full, rgba(0, a));
        }
        // Fotocamera e microfono accesi: lo disegna il sistema, sopra tutto, e nessuna app lo copre.
        for (k, t) in self.spie().into_iter().enumerate() {
            let th = self.th;
            let fs = th.fs_small;
            let r = Rect::new(0, if self.bar_visible() { th.bar_h } else { 0 } + 4 + k as i32 * (fs * 3 / 2 + 10), p.text_w(fs, t) + fs * 2 + 12, fs * 3 / 2 + 6);
            let r = Rect::new(self.w - r.w - 6, r.y, r.w, r.h);
            p.rrect(r, r.h / 2, rgba(0x000000, 200));
            p.circle(r.x + 6 + fs / 2, r.cy(), fs / 3, th.seal);
            p.text(r.x + 10 + fs, r.y + (r.h - fs * 5 / 4) / 2, fs, t, rgb(0xFFFFFF));
        }
    }

    fn paint_desk_icons(&mut self, p: &mut Painter) {
        let th = self.th;
        for (id, r) in self.desk_icons() {
            let n = self.fs.node(id).clone();
            let isz = r.w * 52 / 100;
            let ir = Rect::new(r.x + (r.w - isz) / 2, r.y + 4, isz, isz);
            let sel = self.desk_sel == Some(id);
            if sel {
                p.rrect(ir.inset(-4), 6, rgba(0x000000, 70));
            }
            if let Kind::Image { .. } = n.kind {
                let (aw, ah) = aspect(&self.fs, id);
                let (tw, tth) = if aw > ah { (isz, isz * ah / aw) } else { (isz * aw / ah, isz) };
                let tr = Rect::new(ir.x + (isz - tw) / 2, ir.y + (isz - tth) / 2, tw, tth);
                let d = p.dev(tr);
                let b = self.thumbs.get(&self.fs, id, d.w, d.h);
                p.shadow(tr, 2, 4, 1, rgba(0, 80));
                p.rrect(tr.inset(-2), 2, rgb(0xFFFFFF));
                p.image(b, tr, 0);
            } else {
                draw_app(p, &mut self.icons, icona_di(&self.fs, id), ir);
            }
            let lr = Rect::new(r.x + 2, ir.b() + 4, r.w - 4, th.fs_small + 6);
            let tw = p.text_w(th.fs_small, &n.name).min(lr.w);
            let pill = Rect::new(lr.x + (lr.w - tw) / 2 - 4, lr.y, tw + 8, lr.h);
            p.rrect(pill, 4, if sel { th.accent } else { rgba(0, 0) });
            // ombra del testo per leggibilità sullo sfondo
            let tx = lr.x + (lr.w - tw) / 2;
            if !sel {
                p.text_fit(tx + 1, lr.y + 2, th.fs_small, &n.name, rgba(0, 150), lr.w, Weight::Regular);
            }
            p.text_fit(tx, lr.y + 1, th.fs_small, &n.name, rgb(0xFFFFFF), lr.w, Weight::Regular);
        }
    }

    fn paint_windows(&mut self, p: &mut Painter, space: usize) {
        let top = self.top_index();
        let n = self.wins.len();
        for i in 0..n {
            let (sp, min, anim) = (self.wins[i].space, self.wins[i].min, self.wins[i].anim);
            if sp != space || (min && anim.is_none()) {
                continue;
            }
            let focus = Some(i) == top && space == self.space;
            // Il posto che prenderà il foglio portato sul bordo, sotto di lui.
            if let (Some(s), Drag::Move { id, .. }) = (self.snap_preview, self.drag) {
                if id == self.wins[i].id {
                    p.rrect(s, self.win_rad(), fade(self.th.accent, 50));
                    p.stroke(s, self.win_rad(), 2, self.th.accent);
                }
            }
            match anim {
                None if self.ia_vista() => {
                    let prima = self.wins[i + 1..].iter().filter(|w| w.space == space && !w.min).count();
                    self.paint_rientro(p, i, focus, prima as i32);
                }
                None => self.paint_window(p, i, focus),
                Some(a) => {
                    let f = self.wins[i].frame;
                    let dur = if matches!(a.kind, AnimKind::Minimize | AnimKind::Restore) { self.cfg.anim_ms * 3 / 2 } else { self.cfg.anim_ms }.max(1);
                    let t = (self.now.wrapping_sub(a.t0) * 1024 / dur).min(1024) as i32;
                    let (target, alpha) = match a.kind {
                        // Zoom dall'icona del dock (q022).
                        AnimKind::Open | AnimKind::Restore => {
                            let e = ease(t, self.cfg.spring);
                            let start = icon_box(a.icon, f);
                            (start.lerp(&f, e), (t * 255 / 400).min(255))
                        }
                        // Scala verso il basso (q023).
                        AnimKind::Close => {
                            let e = ease(t, false);
                            let k = 1024 - e * 15 / 100;
                            let (w2, h2) = (f.w * k / 1024, f.h * k / 1024);
                            (Rect::new(f.cx() - w2 / 2, f.cy() - h2 / 2 + e * 20 / 1024, w2, h2), 255 - t * 255 / 1024)
                        }
                        AnimKind::Posa => {
                            // Il foglio prende davvero le misure di mezzo, come tirandone un bordo: niente tagli.
                            self.wins[i].frame = a.icon.lerp(&f, ease(t, false));
                            self.paint_window(p, i, focus);
                            self.wins[i].frame = f;
                            continue;
                        }
                        AnimKind::Minimize => {
                            let e = ease(t, false);
                            (f.lerp(&icon_box(a.icon, f), e), 255 - (t * 200 / 1024))
                        }
                    };
                    let old = core::mem::replace(&mut p.opacity, alpha.clamp(0, 255) as u32);
                    self.paint_in(p, i, focus, target);
                    p.opacity = old;
                }
            }
        }
    }

    /// Il foglio `i` in piccolo, dentro `r`.
    fn paint_in(&mut self, p: &mut Painter, i: usize, focus: bool, r: Rect) {
        let (old, oc) = ((p.s, p.ox, p.oy), p.clip_dev());
        self.thumbs.scala = xform(p, self.wins[i].frame, r);
        self.paint_window(p, i, focus);
        self.thumbs.scala = 1024;
        (p.s, p.ox, p.oy) = old;
        p.set_clip_dev(oc);
    }

    /// Il foglio `i`, col puntatore solo se gli sta sopra: i controlli del sistema si accendono da soli.
    fn paint_window(&mut self, p: &mut Painter, i: usize, focus: bool) {
        let _t = crate::misure::conto(self.wins[i].posto.0, luogo::GRAFICA);
        let (x, y) = (self.mx, self.my);
        let mano = (self.overlay == Overlay::None && self.win_at(x, y) == Some(i)).then(|| {
            let (_, gx, gy, _) = self.last_click;
            ((p.dx(x), p.dy(y)), self.left.then(|| (p.dx(gx), p.dy(gy))))
        });
        p.strato = self.wins[i].id;
        p.posti = self.posti_di(self.wins[i].app.kind());
        p.tira = match self.drag {
            Drag::Bordo { id, k, .. } if id == p.strato => Some(k),
            _ => None,
        };
        let suo = self.tema_di(i);
        let th = core::mem::replace(&mut self.th, suo);
        self.paint_foglio(p, i, focus, mano);
        self.th = th;
        (p.strato, p.mano, p.dietro, p.posti, p.tira) = (0, None, false, [0; 3], None);
    }

    fn paint_foglio(&mut self, p: &mut Painter, i: usize, focus: bool, mano: Mano) {
        let th = self.th;
        let f = self.wins[i].frame;
        // Sul telefono a tocco la pagina va da bordo a bordo: niente angoli, alone né bordo.
        let full = self.wins[i].full || self.pollice();
        if self.bare(i) {
            let old = p.clip_to(f);
            let mut cx = ctx!(self);
            p.mano = mano;
            self.wins[i].app.draw(&mut cx, p, f, focus);
            return p.restore(old);
        }
        // q013: angoli arrotondati solo se fluttuante.
        let rad = if full { 0 } else { self.win_rad() };
        if !full {
            let (blur, dy, a) = match self.cfg.shadow {
                crate::config::Shadow::Thin => (8, 1, 60),
                crate::config::Shadow::Strong => (34, 14, 150),
                _ => {
                    if focus {
                        (30, 12, if th.dark { 190 } else { 105 })
                    } else {
                        (16, 6, if th.dark { 140 } else { 60 })
                    }
                }
            };
            // Alone del colore dell'ora (Carta e luce), quasi centrato.
            p.shadow(f, rad, blur, dy / 3, rgba(th.shadow, a));
        }
        let seal = self.seal();
        // Quel che c'è sotto gli angoli (altri fogli, l'alone): il contenuto è rettangolare, poi torna.
        p.prendi(f, rad);
        p.rrect(f, rad, th.window);
        // L'intestazione per prima: decide se la riga degli strumenti sale (barra unica).
        let old = p.clip_to(f);
        // I campi di testo ricordano dove sono: chi non si ridisegna non prende più clic.
        self.wins[i].app.cerca_mut().into_iter().for_each(|c| c.togli());
        self.wins[i].app.campi().into_iter().for_each(|c| c.togli());
        self.wins[i].prova.iter().for_each(|p| p.campo.togli());
        let velata = self.velata(i);
        let mut tip = if seal && velata.is_none() { self.paint_head(p, i, focus) } else { None };
        let (e, t) = self.su_e(i);
        // Contenuto sotto la barra del titolo, o sotto intestazione e barra dei comandi.
        let (tbh, hh, fh) = (self.top_h(i), th.head_h + self.righe_h(i), if seal { self.fascia_h(i) } else { 0 });
        // Contenuto: ritaglio arrotondato approssimato dal rettangolo.
        let (content, sotto) = (self.contenuto(i), self.prova_r(i, self.intero(i)));
        let (diviso, tira) = (self.foglio_diviso(i), matches!(self.drag, Drag::Meta { id } if id == self.wins[i].id));
        let lights_w = self.chrome_w(&f);
        let cfg = self.cfg;
        let has_tool = self.wins[i].app.has_toolbar();
        // Ciò che scorre sotto l'intestazione non sente il puntatore che sta sull'intestazione.
        let dentro = content.contains(self.mx, self.my);
        p.mano = mano.filter(|_| !dentro);
        // Foglio dietro: strumenti grigi come il nome (bibbia, «Il foglio»).
        let grigio = Theme { text: th.text3, text2: th.text3, ..th };
        p.dietro = !focus;
        {
            let mut cx = ctx!(self);
            let vero = cx.th;
            if !focus {
                cx.th = &grigio;
            }
            // Barra del titolo (q001-q004).
            if seal {
                // Intestazione (Carta e luce): la disegna il sistema (`paint_head`), la barra dei
                // comandi dell'app sta sotto.
                if has_tool && self.wins[i].app.head_tool() {
                    let (z, l) = (self.wins[i].zone, self.wins[i].lead);
                    self.wins[i].app.toolbar(&mut cx, p, z);
                    if l.w > 0 {
                        self.wins[i].app.toolbar_lead(&mut cx, p, l);
                    }
                } else if has_tool && e < 1024 {
                    // Barra unica: salendo scivola sotto l'intestazione, col contenuto.
                    let row = Rect::new(f.x, f.y + tbh - fh - th.title_h, f.w, th.title_h);
                    let oc = p.clip_to(Rect::new(f.x, f.y + hh, f.w, tbh - fh - hh));
                    self.wins[i].app.toolbar(&mut cx, p, row);
                    p.restore(oc);
                    p.fill(Rect::new(f.x, row.b() - 1, f.w, 1), th.sep);
                }
            } else {
                let band = Rect::new(f.x, f.y, f.w, tbh);
                match cfg.title {
                    TitleAlign::Toolbar | TitleAlign::Center if has_tool => {
                        let tr = if cfg.buttons_left { Rect::new(f.x + lights_w, f.y, f.w - lights_w, tbh) } else { Rect::new(band.x, band.y, band.w - lights_w, tbh) };
                        self.wins[i].app.toolbar(&mut cx, p, tr);
                    }
                    TitleAlign::Center | TitleAlign::Left | TitleAlign::Toolbar => {
                        let t = self.wins[i].app.title(cx.fs);
                        // Carta e luce: il titolo è scritto con le grazie, come il titolo di una pagina.
                        let ts = th.fs * 110 / 100;
                        let tw = p.text_w_ex(ts, &t, crate::text::Face::Ui, Weight::Bold);
                        // Centrato nello spazio libero dai pulsanti.
                        let (l0, l1) = if cfg.buttons_left { (f.x + lights_w, f.r() - 12) } else { (f.x + 12, f.r() - lights_w) };
                        let x = if cfg.title == TitleAlign::Center { (f.x + (f.w - tw) / 2).clamp(l0, (l1 - tw).max(l0)) } else if cfg.buttons_left { f.x + lights_w + 4 } else { f.x + 14 };
                        p.text_ex(x, f.y + (tbh - ts * 5 / 4) / 2, ts, &t, if focus { th.text } else { th.text3 }, crate::text::Face::Ui, Weight::Bold);
                    }
                    TitleAlign::Hidden => {}
                }
                if !(matches!(cfg.title, TitleAlign::Toolbar | TitleAlign::Center) && has_tool) || cfg.title == TitleAlign::Center {
                    p.fill(Rect::new(f.x, f.y + tbh - 1, f.w, 1), th.sep);
                }
            }
            if let Some(s) = self.wins[i].fascia.clone().filter(|_| fh > 0) {
                let r = Rect::new(f.x, f.y + tbh - fh, f.w, fh);
                p.fill(r, th.window);
                self.wins[i].fascia_r = ui::fascia(p, cx.icons, r, &s, &th);
            }
            // Barra unica: l'app a comandi disegna più in alto e la sua riga scivola sotto
            // l'intestazione; lassù le voci compaiono nell'ultimo terzo, quando i verbi sono passati.
            // Scendendo (non ci stanno più) spariscono subito, per non coprire titolo e verbi.
            let area = match self.wins[i].unica.filter(|_| e > 0 && !has_tool && diviso.is_none()) {
                Some((.., v)) => Rect::new(content.x, content.y - v[4] * e / 1024, content.w, content.h + v[4] * e / 1024),
                None => content,
            };
            let (oc, fa) = (p.clip_to(content), focus && !self.wins[i].cerca);
            p.mano = mano.filter(|_| dentro);
            cx.th = vero;
            match diviso {
                Some(r) => {
                    if let Some((.., v)) = self.wins[i].unica.filter(|_| r.y > content.y) {
                        p.fill(Rect::new(content.x, content.y, content.w, r.y - content.y), th.toolbar);
                        self.wins[i].app.draw_riga(&mut cx, p, divisa::riga(content, r, v));
                        p.fill(Rect::new(content.x, r.y - 1, content.w, 1), th.sep);
                    }
                    self.wins[i].draw_divisa(&mut cx, p, r, fa, tira);
                }
                None => self.wins[i].app.draw(&mut cx, p, area, fa),
            }
            self.wins[i].scelti_r = self.wins[i].app.scelti().filter(|s| s.accanto.is_none() || fa && !matches!(self.drag, Drag::App { .. })).map_or(Vec::new(), |s| ui::scelti(p, cx.icons, &s, &th));
            self.wins[i].paint_fatto(p, content, self.now, &th);
            p.mano = mano.filter(|_| !dentro);
            p.restore(oc);
            if let Some(r) = sotto {
                p.fill(r, th.window);
                self.wins[i].draw_prova(&mut cx, p, r, fa);
            }
            // Le voci con le misure vere (al primo disegno l'app non le aveva ancora), per il clic.
            let w = &mut self.wins[i];
            if let (Some(u), Some(v)) = (w.unica.as_mut(), w.app.riga(p, &th)) {
                u.3 = v;
            }
            if let Some((_, _, b, _)) = self.wins[i].unica.filter(|u| u.0 && t > 640 && !self.wins[i].sopra) {
                let (o, r) = (p.opacity, Rect::new(f.x + b.x, f.y + b.y, b.w, b.h));
                p.opacity = ((t - 640) * 255 / 384) as u32;
                if !focus {
                    cx.th = &grigio;
                }
                if has_tool {
                    self.wins[i].app.toolbar(&mut cx, p, r);
                } else {
                    self.wins[i].app.draw_riga(&mut cx, p, r);
                }
                p.opacity = o;
            }
            if fa {
                self.paint_suggeriti(p, i, content, &th);
            }
            if let Some(l) = velata.filter(|&l| l > 0) {
                let o = core::mem::replace(&mut p.opacity, l as u32 * 215 / 255);
                p.mano = mano;
                tip = self.paint_head(p, i, focus);
                p.opacity = o;
            }
            self.paint_foot(p, i);
            // Cartellino dei tasti a sola icona dell'app, come quello dei verbi.
            let tip = tip.or_else(|| self.cartellino_at(self.mx, self.my).filter(|_| p.s >= 200 && self.overlay == Overlay::None && self.win_at(self.mx, self.my) == Some(i)));
            let nome = self.sosta(i, tip.as_ref());
            if let Some(t) = tip.filter(|_| nome) {
                self.paint_tip(p, t);
            }
            p.restore(old);
        }
        p.rendi();
        if !full {
            p.stroke(f, rad, 1, th.sep);
        }
        // Pulsanti della finestra (q005-q007, q019, q020); sul telefono tutto nella riga del titolo.
        if seal {
            if !self.pollice() && !self.slim(i) {
                let o = p.opacity;
                p.opacity = o * velata.unwrap_or(255) as u32 / 255;
                self.paint_seal(p, i, focus);
                p.opacity = o;
            }
            return;
        }
        let l = self.lights(&f);
        if matches!(self.cfg.buttons, ButtonStyle::Flat | ButtonStyle::Boxed) {
            let syms = [Sym::Close, Sym::Minus, Sym::Fullscreen];
            for k in 0..3 {
                let r = l[k];
                let hot = r.inset(-2).contains(self.mx, self.my) && p.s >= 200;
                let red = hot && k == 0 && self.cfg.close_red;
                let bg = if red { th.red } else if hot { if th.dark { rgba(0xFFFFFF, 60) } else { rgba(0, 40) } } else if focus { th.sel_soft } else { rgba(0, 0) };
                if self.cfg.buttons == ButtonStyle::Boxed {
                    p.rrect(r, 4, bg);
                } else {
                    p.circle(r.cx(), r.cy(), r.w / 2, bg);
                }
                let sc = if red { rgb(0xFFFFFF) } else if focus { th.text } else { th.text3 };
                draw_sym(p, &mut self.icons, syms[k], r.inset(r.w * 3 / 10), sc);
            }
            if let Some(m) = self.menu_button(&f) {
                let hot = m.inset(-2).contains(self.mx, self.my);
                p.rrect(m.inset_xy(-4, 0), 6, if hot { th.hover } else { rgba(0, 0) });
                draw_sym(p, &mut self.icons, Sym::List, m.inset(m.w / 4), if focus { th.text } else { th.text3 });
            }
            return;
        }
        let group = Rect::new(l[0].x.min(l[1].x).min(l[2].x) - 4, l[0].y - 4, 3 * 12 + 2 * 8 + 8, 20);
        let hover = group.contains(self.mx, self.my) && self.cfg.hover_symbols && p.s >= 200;
        let cols = [th.red, th.yellow, th.green];
        for k in 0..3 {
            let r = l[k];
            let c = if focus || hover { cols[k] } else if th.dark { rgb(0x4A4A4E) } else { rgb(0xD5D5D8) };
            p.circle(r.cx(), r.cy(), r.w / 2, c);
            p.ring(r.cx(), r.cy(), r.w / 2, 1, rgba(0, 30));
            if hover {
                let s = [Sym::Close, Sym::Minus, Sym::Fullscreen][k];
                draw_sym(p, &mut self.icons, s, r.inset(3), rgba(0x000000, 150));
            }
        }
        if let Some(m) = self.menu_button(&f) {
            draw_sym(p, &mut self.icons, Sym::List, m.inset(m.w / 4), if focus { th.text } else { th.text3 });
        }
    }

    /// Sigillo, ☰ e angolo piegato dell'intestazione (Carta e luce). Il sigillo è pieno d'inchiostro
    /// sul foglio attivo e solo un contorno sugli altri; la × compare al passaggio.
    fn paint_seal(&mut self, p: &mut Painter, i: usize, focus: bool) {
        let (th, f, id) = (self.head_theme(i), self.wins[i].frame, self.wins[i].id);
        let l = self.lights(&f);
        let hover = |r: Rect, s: &Desk| r.contains(s.mx, s.my);
        let live = p.s >= 200;
        for k in 0..3 {
            let t = if live { self.ctl_t(id, k) } else { 0 };
            let (c, s) = ctl_col(&th, k, focus || t > 0 || live && hover(l[k], self), t, k == 0 && matches!(self.drag, Drag::Seal { id: w, .. } if w == id));
            let (cx, cy, d) = (l[k].cx(), f.y + th.head_h / 2, th.head_h / 2);
            p.circle(cx, cy, d / 2, c);
            ctl_sign(p, k, cx, cy, d, t, false, s);
        }
        if !self.wins[i].full && !self.wins[i].app.buio() && !self.wins[i].app.rigida() {
            // Presa (sopra un video no: lì ci sono i tasti): sei puntini tondi a triangolo, il primo a 6 dalla curva dell'angolo.
            let (o, c) = (self.presa_o(), mix(th.window, th.text, 40));
            for a in 0..3 {
                for b in 0..3 - a {
                    let (x, y) = ((f.r() - o - a * 4) * 16, (f.b() - o - b * 4) * 16);
                    p.seg(x, y, x, y, 36, c);
                }
            }
        }
        if let Some(m) = self.menu_button(&f) {
            if live && hover(m.inset(-2), self) {
                p.rrect(m.inset(-2), 6, th.hover);
            }
            draw_sym(p, &mut self.icons, Sym::List, m.inset(m.w / 4), if focus { th.text } else { th.text3 });
        }
    }

    /// Telefono a tasti: una riga sola con le tacche del segnale, l'ora e la batteria (come il Nokia).
    fn paint_tbar(&mut self, p: &mut Painter) {
        let th = self.th;
        let bh = th.bar_h;
        let fg = if th.dark { rgb(0xF2F2F5) } else { rgb(0x102139) };
        p.fill(Rect::new(0, 0, self.w, bh), th.glass | 0xFF00_0000);
        for k in 0..4 {
            p.fill(Rect::new(4 + k * 4, bh - 3 - (k + 1) * 2, 3, (k + 1) * 2), fg);
        }
        let t = format!("{:02}:{:02}", self.time.hour, self.time.min);
        let w = p.text_w(th.fs_small, &t);
        p.text(self.w / 2 - w / 2, (bh - th.fs_small * 5 / 4) / 2, th.fs_small, &t, fg);
        let pct = self.battery.map(|b| format!("{b}%")).unwrap_or_default();
        let w = p.text_w(th.fs_small, &pct);
        p.text(self.w - w - 4, (bh - th.fs_small * 5 / 4) / 2, th.fs_small, &pct, fg);
    }

    /// Telefono a tasti, senza fogli: ora grande, data e i due tasti funzione (Menu, Rubrica).
    fn paint_tinizio(&mut self, p: &mut Painter) {
        let th = self.th;
        let fg = rgb(0x102139);
        let t = format!("{:02}:{:02}", self.time.hour, self.time.min);
        let big = th.fs * 4;
        let w = p.text_w(big, &t);
        p.text(self.w / 2 - w / 2, self.h / 3, big, &t, fg);
        let t = &self.time;
        let d = format!("{} {} {}", WEEKDAYS[weekday(t.year, t.month, t.day)], t.day, MONTHS_LONG[(t.month as usize - 1) % 12]);
        let w = p.text_w(th.fs, &d);
        p.text(self.w / 2 - w / 2, self.h / 3 + big * 5 / 4 + 4, th.fs, &d, th.text2);
        let r = Rect::new(0, self.h - th.row_h, self.w, th.row_h);
        p.fill(r, th.toolbar);
        p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        let (l, rt) = (crate::lang::tr("Menu"), crate::lang::tr("Rubrica"));
        let ty = r.y + (r.h - th.fs * 5 / 4) / 2;
        p.text(6, ty, th.fs + 1, l, th.text);
        let w = p.text_w(th.fs + 1, rt);
        p.text(self.w - 6 - w, ty, th.fs + 1, rt, th.text);
    }

    fn paint_bar(&mut self, p: &mut Painter) {
        if self.forma == Forma::Tastierino {
            return self.paint_tbar(p);
        }
        if !self.menu_alto() {
            return self.paint_gbar(p);
        }
        // App a tutto schermo (Ivan 20/12/2026, «come su Mac o GNOME»): la barra ricompare in alto
        // solo col puntatore, intera, del colore dell'intestazione dell'app, e la copre tutta.
        if let Some(i) = self.full_isola() {
            let (th, ch) = (self.head_theme(i), self.bar_cover());
            p.fill(Rect::new(0, 0, self.w, ch), th.toolbar | 0xFF00_0000);
            p.fill(Rect::new(0, ch - 1, self.w, 1), th.sep);
            let o = p.oy;
            p.oy += (ch - th.bar_h) / 2 * p.s / 256;
            self.paint_isole(p);
            p.oy = o;
            return;
        }
        self.paint_isole(p);
    }

    /// Le tre isole della barra in alto (o la barra unica, o trasparenti).
    fn paint_isole(&mut self, p: &mut Painter) {
        // Un clic sulla freccia: le sezioni escono da sotto il nome in 200 ms mentre la freccia corre
        // in fondo girandosi (› diventa ‹); un clic su ‹ le riporta dentro (Ivan 21/12/2026).
        let aperta = self.isola || matches!(self.overlay, Overlay::Menu(_)) || self.trasparente();
        if aperta != self.isola_vista {
            (self.isola_vista, self.isola_t0) = (aperta, self.now);
        }
        let full = self.full_isola();
        let th = full.map_or(self.th, |i| self.head_theme(i));
        let bh = th.bar_h;
        // Isole (Ivan 20/12/2026): niente barra, tre ovali di carta che galleggiano sullo sfondo.
        let st = self.status_rects(p);
        // Tre aspetti a scelta (Impostazioni › Aspetto): isole, una barra unica, isole trasparenti.
        // Dove la carta dell'Indice aperto è arrivata, le isole se ne vanno e le voci restano nude.
        let alte = if self.ia_vista() { self.ia_apre().alte() } else { [0; 3] };
        let pagina = alte[0] > 127;
        let stile = if full.is_some() { 1 } else { self.cfg.isole };
        if stile == 1 && full.is_none() {
            p.opacity = 255 - alte[1] as u32;
            p.fill(Rect::new(0, 0, self.w, bh), fade(th.window, 240));
            p.fill(Rect::new(0, bh - 1, self.w, 1), th.sep);
            p.opacity = 255;
        }
        // Trasparente (Ivan 21/12/2026): niente isole né barra, tutte le voci sullo sfondo.
        let isola = |p: &mut Painter, r: Rect, k: usize| match stile {
            1 | 2 => {}
            _ => {
                p.opacity = 255 - alte[k] as u32;
                p.rrect(r, r.h / 2, th.window);
                p.stroke(r, r.h / 2, 1, th.sep);
                p.opacity = 255;
            }
        };
        let e = self.isola_e();
        let items = self.bar_items_ex(p, e > 0);
        let fr = self.freccia_ora(p).filter(|_| !pagina);
        let fx = fr.map_or(0, |f| f.x);
        let open = e > 0;
        let [ia, io, is] = isole_da(&items, fr, &st);
        // Trasparenti: voci chiare o scure secondo lo sfondo sotto ogni isola, come in basso.
        let [ta, to, ts] = if stile == 2 { self.tinte(p, [ia, io, is], alte, false) } else { [Tinta::carta(&th); 3] };
        let grigio = |t: Tinta| if stile == 2 { fade(t.fg, 190) } else { th.text2 };
        isola(p, ia, 0);
        let menus = self.app_menus();
        // Con la pagina dell'Indice al posto dell'app c'è «Indice».
        let clip = if fr.is_some() || pagina { p.clip_to(Rect::new(0, 0, fx, bh)) } else { p.clip_dev() };
        p.opacity = (255 - alte[0] * 2).max(0) as u32;
        for &(r, k) in &items {
            if k == FRECCIA {
                continue;
            }
            if let Some(i) = full.filter(|_| k >= CTL) {
                // Comandi del foglio a tutto schermo: i tre cerchi, il primo concentrico all'isola;
                // l'ultimo con gli angoli verso dentro, esce da tutto schermo (Ivan 21/12/2026).
                let (k, d) = (k - CTL, (th.head_h / 2).min(bh - 6));
                let t = self.ctl_t(self.wins[i].id, k);
                let (c, s) = ctl_col(&th, k, true, t, false);
                p.circle(r.x + r.h / 2 - 2, r.cy(), d / 2, c);
                ctl_sign(p, k, r.x + r.h / 2 - 2, r.cy(), d, t, k == 2, s);
                continue;
            }
            let col = self.pillola(p, r, self.overlay == Overlay::Menu(k), ta);
            let ty = (bh - th.fs * 5 / 4) / 2;
            if k > 1 {
                p.text(r.x + 10, ty, th.fs, crate::lang::tr(menus[k].0), col);
                continue;
            }
            // La tessera dell'app solo se chiesta (Impostazioni › Finestre); di base solo il nome.
            let g = if self.cfg.icone_titolo { Rect::new(r.x + 4, r.y + 3, r.h - 6, r.h - 6) } else { Rect::new(r.x + 4, r.y, 0, 0) };
            if let Some(kind) = self.active_app().filter(|_| g.w > 0) {
                draw_app(p, &mut self.icons, kind.icon(), g);
            }
            let name = self.active_app().map_or(crate::lang::tr("Scrivania"), |k| k.name());
            p.text_b(g.r() + 8, ty, th.fs, name, col);
            if open && stile != 2 {
                p.fill(Rect::new(r.r() + 2, r.y + r.h / 4, 1, r.h / 2), th.sep);
            }
        }
        p.restore(clip);
        if let Some(f) = fr {
            self.pillola(p, f, false, ta);
            // La freccia si gira come una pagina: la punta passa da destra a sinistra.
            let (cx, cy, s) = (f.cx() * 16, f.cy() * 16, 40 - 80 * e / 1024);
            p.seg(cx - s, cy - 64, cx + s, cy, 26, grigio(ta));
            p.seg(cx + s, cy, cx - s, cy + 64, 26, grigio(ta));
        }
        p.opacity = 255;
        if pagina {
            self.paint_testa_indice(p, alte[0] * 2 - 255);
        }
        isola(p, io, 1);
        isola(p, is, 2);
        if st[6].w > 0 {
            isola(p, st[6], 2);
            self.lavori_x = st[6].r();
            self.paint_isola_lavori(p, st[6], ts);
        }
        // Capsula ambra piena, giorno e sera: il segno di chi guarda o registra, come il cerchio ambra
        // dei comandi del foglio.
        let ai = bh / 2 - 1;
        for (k, sy) in self.acceso().into_iter().enumerate() {
            if k == 0 {
                let q = st[4].inset_xy(1, 3);
                p.rrect(q, q.h / 2, rgb(CTL_COL[1][0]));
            }
            draw_sym(p, &mut self.icons, sy, Rect::new(st[4].x + 7 + k as i32 * (ai + 4), st[4].cy() - ai / 2, ai, ai), rgb(CTL_COL[1][3]));
        }
        // La freccia: ‹ raccoglie i segni accesi in più, › li riporta dietro.
        let f = st[5];
        if f.w > 0 {
            self.pillola(p, f, false, ts);
            let c = bh / 2 - 2;
            draw_sym(p, &mut self.icons, if self.stato_lungo { Sym::Chevron } else { Sym::Back }, f.centered(c, c), grigio(ts));
        }
        if st[3].w > 0 {
            let ic = (bh * 55 / 100).max(8);
            self.pillola(p, st[3], false, ts);
            draw_sym(p, &mut self.icons, Sym::Power, st[3].centered(ic, ic), ts.fg);
        }
        let clock = self.clock_text();
        let y = (bh - th.fs * 5 / 4) / 2;
        if self.cfg.clock_center || self.cfg.status_pill {
            let ic = (bh * 55 / 100).max(8);
            let c = st[0];
            let fc = self.pillola(p, c.inset_xy(-4, 0), self.overlay == Overlay::Notifications, to);
            p.text(c.x + 8, y, th.fs, &clock, fc);
            // Pallino corallo: ci sono avvisi.
            if !self.notifs.is_empty() && self.cfg.clock_center {
                p.circle(c.r() - 6, bh / 2, 3, th.red);
            }
            let fs = self.pillola(p, st[2], false, ts);
            draw_sym(p, &mut self.icons, Sym::Search, st[2].centered(ic, ic), fs);
            let pr = st[1];
            if self.cfg.status_pill {
                // Con le Regolazioni aperte la pillola è d'inchiostro, come la sezione aperta dell'isola dell'app.
                let fg = self.pillola(p, pr, self.overlay == Overlay::Control, ts);
                let mut x = pr.x + 10;
                let (ex, freccia) = self.segni_accesi();
                let sep = freccia && !ex.is_empty();
                for sy in ex {
                    draw_sym(p, &mut self.icons, sy, Rect::new(x, (bh - ic) / 2, ic, ic), fg);
                    x += ic + 6;
                }
                if sep {
                    p.fill(Rect::new(x + 1, bh / 2 - ic / 3, 1, ic * 2 / 3), fade(fg, 70));
                    x += 9;
                }
                for sy in [segno_radio(), Sym::Volume] {
                    draw_sym(p, &mut self.icons, sy, Rect::new(x, (bh - ic) / 2, ic, ic), fg);
                    x += ic + 6;
                }
                let pct = self.battery.filter(|_| self.cfg.batt_pct).map(|b| format!("{b}%")).unwrap_or_default();
                let tw = p.text(x, (bh - th.fs_small * 5 / 4) / 2, th.fs_small, &pct, fg);
                draw_sym(p, &mut self.icons, Sym::Battery, Rect::new(x + tw + 3, (bh - ic) / 2, ic, ic), fg);
            } else {
                draw_sym(p, &mut self.icons, Sym::Control, pr.centered(ic, ic), ts.fg);
            }
            // I tavoli non si vedono nella barra (come il Mac): Super+Tab o Super+Ctrl+frecce.
            return;
        }
        p.text(st[0].x + 8, y, th.fs, &clock, to.fg);
        let fg = ts.fg;
        let ic = (bh * 55 / 100).max(8);
        draw_sym(p, &mut self.icons, Sym::Control, st[1].centered(ic, ic), fg);
        draw_sym(p, &mut self.icons, Sym::Search, st[2].centered(ic, ic), fg);
        draw_sym(p, &mut self.icons, segno_radio(), st[3].centered(ic, ic), if crate::wifi::acceso() { fg } else { fade(fg, 120) });
        let b = st[4];
        let pct = self.battery.map(|b| format!("{b}%")).unwrap_or_default();
        p.text(b.x + 2, (bh - th.fs_small * 5 / 4) / 2, th.fs_small, &pct, fg);
        draw_sym(p, &mut self.icons, Sym::Battery, Rect::new(b.r() - ic - 4, (bh - ic) / 2, ic, ic), fg);
        if self.focus_mode {
            draw_sym(p, &mut self.icons, Sym::Moon, Rect::new(b.x - ic - 8, (bh - ic) / 2, ic, ic), fg);
        }
        // Indicatore delle scrivanie.
        if self.spaces > 1 {
            let n = self.spaces as i32;
            let x0 = b.x - 24 - n * 10;
            for s in 0..n {
                let on = s as usize == self.space;
                p.circle(x0 + s * 10, bh / 2, if on { 3 } else { 2 }, if on { fg } else { fade(fg, 110) });
            }
        }
    }

    fn paint_dock(&mut self, p: &mut Painter) {
        if self.forma == Forma::Tastierino {
            if self.top_index().is_none() && self.overlay == Overlay::None {
                self.paint_tinizio(p);
            }
            return;
        }
        if self.cfg.dock == DockPos::Panel {
            return self.paint_panel(p);
        }
        if self.cfg.dock == DockPos::Horizon {
            return self.paint_horizon(p);
        }
        let th = self.th;
        let (items, dock) = self.dock_layout();
        let base = self.cfg.dock_size;
        let rad = base * 3 / 8;
        p.shadow(dock, rad, 18, 2, rgba(th.shadow, if th.dark { 120 } else { 90 }));
        if self.cfg.blur {
            p.frost(dock, rad, th.glass);
        } else {
            p.rrect(dock, rad, th.glass | 0xFF00_0000);
        }
        p.stroke(dock, rad, 1, th.glass_border);
        let items = self.con_posto(p, items);
        let mut hover_label: Option<(Rect, String)> = None;
        let mut sep_drawn = false;
        let mut prev_app = true;
        for (it, r) in items.iter() {
            let is_app = matches!(it, DockItem::App(_) | DockItem::Launchpad);
            if (is_app != prev_app || matches!(it, DockItem::Trash)) && !sep_drawn {
                let sx = r.x - (base / 8).max(3) - 1;
                if self.cfg.dock != DockPos::Left {
                    p.fill(Rect::new(sx, dock.y + 10, 1, dock.h - 20), if th.dark { rgba(0xFFFFFF, 50) } else { rgba(0, 40) });
                }
                sep_drawn = true;
            }
            prev_app = is_app;
            let mut r = *r;
            // Rimbalzo all'avvio (q035).
            if let DockItem::App(k) = it {
                if let Some((_, t0)) = self.bounce.iter().find(|b| b.0 == *k && self.cfg.launch == Launch::Bounce) {
                    let t = self.now.wrapping_sub(*t0) as i32;
                    let ph = (t % 500) * 1024 / 500;
                    let hgt = sin1024(ph / 2).abs() * base / 2 / 1024 * (1500 - t).max(0) / 1500;
                    r = r.offset(0, -hgt);
                }
            }
            match it {
                DockItem::Launchpad => draw_app(p, &mut self.icons, AppIcon::Launchpad, r),
                DockItem::App(k) => draw_app(p, &mut self.icons, k.icon(), r),
                DockItem::Trash => draw_app(p, &mut self.icons, if self.fs.trash_items().is_empty() { AppIcon::Trash } else { AppIcon::TrashFull }, r),
                DockItem::Pager(_) | DockItem::ShowDesk | DockItem::Sheet(_) | DockItem::Gruppo(_) | DockItem::Scaricati => {}
                DockItem::Minimized(id) => {
                    if let Some(i) = self.index(*id) {
                        p.rrect(r.inset(r.w / 10), 4, th.window);
                        p.stroke(r.inset(r.w / 10), 4, 1, th.sep);
                        let k = self.wins[i].app.kind();
                        draw_app(p, &mut self.icons, k.icon(), Rect::new(r.r() - r.w / 2, r.b() - r.h / 2, r.w / 2, r.h / 2));
                    }
                }
            }
            // Puntino per le app aperte (q036).
            if let DockItem::App(k) = it {
                if self.running(*k) {
                    let (dx, dy) = match self.cfg.dock {
                        DockPos::Left => (dock.x + 3, r.cy()),
                        DockPos::Top => (r.cx(), dock.y + 3),
                        _ => (r.cx(), dock.b() - 4),
                    };
                    p.circle(dx, dy, 2, if th.dark { rgb(0xFFFFFF) } else { rgb(0x102139) });
                }
            }
            if r.inset(-3).contains(self.mx, self.my) && self.overlay == Overlay::None {
                let label = match it {
                    DockItem::Launchpad => "Applicazioni".to_string(),
                    DockItem::App(k) => k.name().to_string(),
                    DockItem::Trash => "Cestino".to_string(),
                    DockItem::Minimized(id) => self.index(*id).map(|i| self.wins[i].app.title(&self.fs)).unwrap_or_default(),
                    _ => String::new(),
                };
                hover_label = Some((r, label));
            }
        }
        if let Some((r, label)) = hover_label {
            self.paint_tip(p, (r, crate::lang::tr(&label).into()));
        }
    }

    /// Barra superiore (GNOME, Carta e luce): di carta, Tavoli con le scrivanie a sinistra,
    /// orologio al centro, un'unica pillola di stato a destra.
    fn paint_gbar(&mut self, p: &mut Painter) {
        let th = self.th;
        let bh = th.bar_h;
        let bar = Rect::new(0, 0, self.w, bh);
        let tel = self.pollice();
        // Carta e luce: la barra del sistema è di carta, come le finestre; sul telefono a tocco è
        // della pagina che ha sotto, senza riga.
        if tel && matches!(self.overlay, Overlay::None | Overlay::Context | Overlay::Colore) && self.top_index().is_some() {
            p.fill(bar, th.window);
        } else {
            if self.cfg.blur {
                p.frost(bar, 0, fade(th.glass, 165));
            } else {
                p.fill(bar, th.glass | 0xFF00_0000);
            }
            p.fill(Rect::new(0, bh - 1, self.w, 1), th.sep);
        }
        let fg = th.text;
        let (a, c, st) = self.gbar(p);
        let ty = (bh - th.fs * 5 / 4) / 2;
        let hot = |r: &Rect, me: &Desk| r.contains(me.mx, me.my) && me.my < bh;
        if !tel && self.w >= 480 {
            let on_a = self.overlay == Overlay::Mission || hot(&a, self);
            p.rrect(a, a.h / 2, if on_a { th.hover } else { 0 });
            let name = self.space_name(self.space);
            let tw = p.text(a.x + 12, ty, th.fs, &name, fg);
            // Scrivanie come puntini, quella attiva allungata (GNOME 45).
            let mut x = a.x + 18 + tw;
            for s2 in 0..self.spaces {
                let on = s2 == self.space;
                let w = if on { 14 } else { 5 };
                p.rrect(Rect::new(x, bh / 2 - 2, w, 5), 3, if on { fg } else { fade(fg, 110) });
                x += w + 4;
            }
        }
        let on_c = matches!(self.overlay, Overlay::Notifications) || hot(&c, self);
        p.rrect(c, c.h / 2, if on_c { th.hover } else { 0 });
        let clock = self.clock_text();
        p.text(c.x + 12, ty, th.fs, &clock, fg);
        if !self.notifs.is_empty() {
            p.circle(c.r() - 6, bh / 2, 3, fg);
        }
        let on_s = self.overlay == Overlay::Control || hot(&st, self);
        p.rrect(st, st.h / 2, if on_s { th.hover } else { 0 });
        let lv = self.gbar_lavori(p);
        self.lavori_x = lv.r();
        self.paint_isola_lavori(p, lv, Tinta::carta(&th));
        let ic = (bh * 55 / 100).max(8);
        let mut x = st.x + 12;
        let mut syms = vec![segno_radio(), Sym::Volume, Sym::Battery];
        if self.focus_mode {
            syms.insert(0, Sym::Moon);
        }
        for sy in syms {
            draw_sym(p, &mut self.icons, sy, Rect::new(x, (bh - ic) / 2, ic, ic), fg);
            x += ic + 6;
        }
        match (tel, self.battery) {
            // Sul telefono la carica in cifre, al posto della freccia.
            (true, Some(b)) => _ = p.text(x - 2, (bh - th.fs_small * 5 / 4) / 2, th.fs_small, &format!("{b}%"), fg),
            (true, None) => {}
            _ => draw_sym(p, &mut self.icons, Sym::ChevronDown, Rect::new(st.r() - 16, bh / 2 - 4, 8, 8), fade(fg, 200)),
        }
    }

    fn paint_panel(&mut self, p: &mut Painter) {
        let th = self.th;
        let (items, bar) = self.panel_layout();
        let rad = 12.min(bar.h / 2);
        p.shadow(bar, rad, 16, 1, rgba(th.shadow, if th.dark { 130 } else { 100 }));
        if self.cfg.blur {
            p.frost(bar, rad, if th.dark { rgba(0x1E2128, 190) } else { rgba(0xF2F3F5, 185) });
        } else {
            p.rrect(bar, rad, if th.dark { rgb(0x1E2128) } else { rgb(0xF2F3F5) });
        }
        p.stroke(bar, rad, 1, th.glass_border);
        let items = self.con_posto(p, items);
        let active = self.active_app();
        let mut tip: Option<(Rect, String)> = None;
        for (it, r) in items.iter() {
            let hot = r.inset(-2).contains(self.mx, self.my) && self.overlay == Overlay::None;
            match it {
                DockItem::Launchpad => {
                    if hot || self.overlay == Overlay::Launcher {
                        p.rrect(r.inset(-2), 8, th.hover);
                    }
                    draw_logo(p, r.inset(r.w / 10), true);
                    if hot {
                        tip = Some((*r, "Applicazioni".into()));
                    }
                }
                DockItem::App(k) => {
                    let running = self.running(*k);
                    let is_active = active == Some(*k);
                    if is_active || hot {
                        p.rrect(r.inset(-2), 8, if is_active { th.sel_soft } else { th.hover });
                    }
                    draw_app(p, &mut self.icons, k.icon(), r.inset(r.w / 10));
                    // Indicatore a linea (KDE) e avvio con barra di avanzamento (q035).
                    if running {
                        let n = self.wins.iter().filter(|w| w.app.kind() == *k).count() as i32;
                        let lw = if is_active { r.w * 6 / 10 } else { r.w * 3 / 10 };
                        let c = if is_active { th.accent } else { th.text3 };
                        if self.cfg.task_line {
                            p.rrect(Rect::new(r.cx() - lw / 2, bar.b() - 4, lw, 2), 1, c);
                        } else {
                            p.circle(r.cx(), bar.b() - 3, 2, c);
                        }
                        if n > 1 {
                            p.circle(r.r() - 3, r.y + 4, 3, th.accent);
                        }
                    }
                    if let Some((_, t0)) = self.bounce.iter().find(|b| b.0 == *k && self.cfg.launch == Launch::Progress) {
                        let t = (self.now.wrapping_sub(*t0) as i32).min(1500);
                        p.rrect(Rect::new(r.x + 2, bar.b() - 4, (r.w - 4) * t / 1500, 2), 1, th.accent);
                    }
                    if hot {
                        tip = Some((*r, k.name().into()));
                    }
                }
                DockItem::Pager(sp) => {
                    let on = *sp == self.space;
                    p.rrect(*r, 4, if on { fade(th.accent, 90) } else { th.sel_soft });
                    p.stroke(*r, 4, 1, if on { th.accent } else { th.sep });
                    let ids: Vec<usize> = (0..self.wins.len()).filter(|&k| self.wins[k].space == *sp && !self.wins[k].min).collect();
                    for k in ids {
                        let f = self.wins[k].frame;
                        let mr = Rect::new(r.x + f.x * r.w / self.w, r.y + f.y * r.h / self.h, (f.w * r.w / self.w).max(2), (f.h * r.h / self.h).max(2));
                        p.rrect(mr, 1, if th.dark { rgba(0xFFFFFF, 90) } else { rgba(0x000000, 60) });
                    }
                    if hot {
                        tip = Some((*r, self.space_name(*sp)));
                    }
                }
                DockItem::ShowDesk => {
                    if hot {
                        p.rrect(*r, 4, th.hover);
                        tip = Some((*r, "Mostra la scrivania".into()));
                    }
                    p.fill(Rect::new(r.x + r.w / 2, r.y + 4, 1, r.h - 8), th.sep);
                }
                DockItem::Trash => {
                    if hot {
                        p.rrect(r.inset(-2), 8, th.hover);
                        tip = Some((*r, "Cestino".into()));
                    }
                    draw_app(p, &mut self.icons, if self.fs.trash_items().is_empty() { AppIcon::Trash } else { AppIcon::TrashFull }, r.inset(r.w / 10));
                }
                DockItem::Minimized(_) | DockItem::Sheet(_) | DockItem::Gruppo(_) | DockItem::Scaricati => {}
            }
        }
        if let Some((r, label)) = tip {
            self.paint_tip(p, (r, crate::lang::tr(&label).into()));
        }
    }

    /// Orizzonte: carta lungo il bordo basso, linguette dei fogli (il foglio davanti è carta chiara con
    /// il filo del sigillo, i ridotti hanno il nome attenuato). Niente ingrandimento, rimbalzi o puntini.
    fn paint_horizon(&mut self, p: &mut Painter) {
        if self.menu_alto() {
            return self.paint_isole_basso(p);
        }
        let th = self.th;
        let (items, bar) = self.horizon_layout();
        p.fill(bar, th.glass | 0xFF00_0000);
        p.fill(Rect::new(bar.x, bar.y, bar.w, 1), th.sep);
        let items = self.con_posto(p, items);
        let top = self.top_index().map(|i| self.wins[i].id);
        let mut tip: Option<(Rect, String)> = None;
        for (it, r) in items.iter() {
            let r = *r;
            let hot = r.contains(self.mx, self.my) && self.overlay == Overlay::None;
            let label = match it {
                DockItem::Sheet(id) => {
                    let Some(i) = self.index(*id) else { continue };
                    let on = top == Some(*id);
                    let oc = p.clip_to(r);
                    if on || hot {
                        p.rrect(Rect::new(r.x, r.y, r.w, r.h + 8), 6, if on { th.window } else { th.hover });
                    }
                    if on {
                        p.fill(Rect::new(r.x + 6, r.y, r.w - 12, 2), th.accent);
                    }
                    p.restore(oc);
                    // Filo tra le linguette: i titoli non galleggiano nel vuoto.
                    p.fill(Rect::new(r.r() + 1, r.y + r.h / 4, 1, r.h / 2), th.sep);
                    let ik = r.h * 55 / 100;
                    draw_app(p, &mut self.icons, self.wins[i].app.kind().icon(), Rect::new(r.x + 7, r.y + (r.h - ik) / 2, ik, ik));
                    let title = self.wins[i].app.title(&self.fs);
                    let fg = if self.wins[i].min { th.text3 } else { th.text };
                    let ty = r.y + (r.h - th.fs_small * 5 / 4) / 2;
                    p.text_fit(r.x + 12 + ik, ty, th.fs_small, &title, fg, r.w - ik - 18, if on { Weight::Bold } else { Weight::Regular });
                    continue;
                }
                DockItem::Launchpad => {
                    if hot || matches!(self.overlay, Overlay::Launcher) {
                        p.rrect(r.inset(-2), 6, th.hover);
                    }
                    draw_logo(p, r.inset(r.w / 10), true);
                    "Indice".to_string()
                }
                DockItem::App(k) => {
                    if hot {
                        p.rrect(r.inset(-2), 6, th.hover);
                    }
                    draw_app(p, &mut self.icons, k.icon(), r.inset(r.w / 10));
                    k.name().to_string()
                }
                DockItem::Trash => {
                    if hot {
                        p.rrect(r.inset(-2), 6, th.hover);
                    }
                    draw_app(p, &mut self.icons, if self.fs.trash_items().is_empty() { AppIcon::Trash } else { AppIcon::TrashFull }, r.inset(r.w / 10));
                    "Cestino".to_string()
                }
                _ => continue,
            };
            if hot {
                tip = Some((r, label));
            }
        }
        if let Some((r, label)) = tip {
            self.paint_tip(p, (r, crate::lang::tr(&label).into()));
        }
    }

    /// Le tre isole in basso: di carta come quelle in alto, su una barra unica o senza niente
    /// (trasparente: voci chiare o scure secondo quel che c'è sotto). A tutto schermo salgono sopra il
    /// foglio, sempre di carta e con l'ombra. Al centro pillole col nome (d'inchiostro quella davanti)
    /// o tessere con la linea (un foglio) o i pallini (di più); sopra, i pallini dei tavoli.
    fn paint_isole_basso(&mut self, p: &mut Painter) {
        let th = self.th;
        self.nomi_w = self.wins.iter().map(|w| (w.id, p.text_w_ex(th.fs, &w.app.title(&self.fs), crate::text::Face::Ui, Weight::Bold))).collect();
        let (items, mut isole) = self.horizon_isole();
        isole[0].w = self.isola_fisse(isole[0].w);
        // Sulla pagina dell'Indice niente isole: la carta sotto è già quella. Le voci prendono i suoi colori.
        let pagina = self.ia_vista();
        let apre = pagina.then(|| self.ia_apre());
        let (posate, spenta) = apre.map_or((0, 0), |a| a.basse());
        let sopra = self.fullscreen_active() && !pagina;
        let stile = if sopra { 0 } else if pagina { 3 } else { self.cfg.isole };
        if stile == 1 {
            p.fill(Rect::new(0, self.h - 56, self.w, 56), fade(th.window, 240));
            p.fill(Rect::new(0, self.h - 56, self.w, 1), th.sep);
        }
        let tinte = if sopra { [Tinta::carta(&th); 3] } else { self.tinte(p, isole, [posate; 3], true) };
        for q in isole.into_iter().filter(|q| stile == 0 && q.w > 0) {
            if sopra {
                p.shadow(q.inset(4), 22, 20, 6, rgba(th.shadow, if th.dark { 150 } else { 90 }));
            }
            p.rrect(q, 22, th.window);
            p.stroke(q, 22, 1, th.sep);
        }
        let items = self.con_posto(p, items);
        let top = self.top_index().map(|i| self.wins[i].id);
        let top_k = self.top_index().map(|i| self.wins[i].app.kind());
        // Il velo del foglio davanti; aprendo l'Indice si spegne e si accende il tondo dell'Indice.
        let davanti = items.iter().find_map(|&(it, r)| top.filter(|&id| it == DockItem::Sheet(id) && r.w > 36).map(|id| (id, r)));
        if let Some(r) = self.velo_ora(davanti) {
            self.paint_velo(p, r, tinte[1].velo, 255 - spenta);
        }
        let mut tip: Option<(Rect, &str)> = None;
        for &(it, r) in &items {
            let t = tinte[isole.iter().position(|q| q.contains(r.cx(), r.cy())).unwrap_or(1)];
            let (fg, muto) = (t.fg, if self.cfg.isole == 2 && !sopra { fade(t.fg, 150) } else { th.text3 });
            let hot = matches!(self.overlay, Overlay::None | Overlay::Indice) && matches!(self.drag, Drag::None) && r.contains(self.mx, self.my);
            let acceso = if it != DockItem::Launchpad { 0 } else if self.overlay == Overlay::Launcher { 255 } else { posate };
            if acceso > 0 {
                self.paint_velo(p, r, t.velo, acceso);
            } else if davanti.map(|d| d.1) != Some(r) && (hot || self.anteprima.is_some_and(|a| a.0 == it && a.2)) {
                p.rrect(r, 18, t.passa);
            }
            let g = Rect::new(r.x + 4, r.y + 4, 28, 28);
            let segno = |p: &mut Painter, icons: &mut Icons, ic: AppIcon, min: bool| {
                let o = p.opacity;
                p.opacity = if min { 115 } else { o };
                draw_tonda(p, icons, ic, g);
                p.opacity = o;
            };
            match it {
                DockItem::Launchpad => {
                    segno(p, &mut self.icons, AppIcon::Logo, false);
                    tip = tip.or(hot.then_some((r, "Indice")));
                }
                DockItem::App(k) => {
                    segno(p, &mut self.icons, k.icon(), false);
                    tip = tip.or(hot.then_some((r, k.name())));
                }
                DockItem::Trash => {
                    segno(p, &mut self.icons, if self.fs.trash_items().is_empty() { AppIcon::Trash } else { AppIcon::TrashFull }, false);
                    tip = tip.or(hot.then_some((r, "Cestino")));
                }
                DockItem::Scaricati => {
                    // La cartella d'ambra col suo segno scuro, come le cartelle del manuale.
                    p.circle(g.cx(), g.cy(), 14, rgb(if th.dark { 0xF5B83D } else { 0xF0A73A }));
                    draw_sym(p, &mut self.icons, Sym::Download, g.centered(17, 17), rgba(0, 153));
                    tip = tip.or(hot.then_some((r, "Scaricati")));
                }
                DockItem::Sheet(id) => {
                    let Some(i) = self.index(id) else { continue };
                    let min = self.wins[i].min;
                    segno(p, &mut self.icons, self.wins[i].app.kind().icon(), min);
                    if r.w > 36 {
                        let c = if min { muto } else { fg };
                        let title = self.wins[i].app.title(&self.fs);
                        p.text_fit(g.r() + 8, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &title, c, r.r() - g.r() - 22, if top == Some(id) { Weight::Bold } else { Weight::Regular });
                    } else {
                        pallini(p, r, 1, if top == Some(id) { fg } else { muto }, top == Some(id));
                    }
                }
                DockItem::Gruppo(k) => {
                    let ws: Vec<bool> = self.wins.iter().filter(|w| w.space == self.space && w.app.kind() == k).map(|w| w.min).collect();
                    segno(p, &mut self.icons, k.icon(), ws.iter().all(|&m| m));
                    pallini(p, r, ws.len(), if top_k == Some(k) { fg } else { muto }, top_k == Some(k));
                }
                _ => {}
            }
        }
        // Tavoli: niente isola, chiari o scuri secondo lo sfondo. Con l'Indice aperto, al loro posto, le
        // pagine di app.
        let d = apre.map_or(0, |a| a.pallini());
        if d > 0 {
            for q in self.ia_pallini() {
                p.rrect(q, 3, fade(th.text, ((140 + (q.w - 6) as u32 * 115 / 12) * d as u32) / 255));
            }
        }
        let pt = if d < 255 { self.pallini_tavoli() } else { Vec::new() };
        if let (Some(a), Some(b)) = (pt.first(), pt.last()) {
            let c = if p.luce(a.1.union(&b.1)).is_some_and(|l| l > 124) { rgb(0x0D1B2E) } else { rgb(0xFFFCF7) };
            p.opacity = 255 - d as u32;
            for (s, q) in pt {
                p.rrect(q, 3, if s == self.space { c } else { fade(c, 140) });
            }
            p.opacity = 255;
        }
        if let Some((r, label)) = tip {
            self.paint_tip(p, (r, crate::lang::tr(label).into()));
        }
        if let Some((c, v)) = self.anteprime() {
            self.paint_anteprime(p, c, &v);
        }
    }

    /// La carta delle anteprime: per ogni foglio la tessera e il nome, il cerchio rosso che lo chiude al
    /// passaggio, e il foglio in piccolo nelle sue proporzioni.
    fn paint_anteprime(&mut self, p: &mut Painter, c: Rect, v: &[(u32, Rect)]) {
        let th = self.th;
        self.paper(p, c, 22);
        for &(id, r) in v {
            let Some(i) = self.index(id) else { continue };
            let hot = r.contains(self.mx, self.my);
            if hot {
                p.rrect(r, 14, th.hover);
                p.circle(r.r() - 18, r.y + 16, 10, rgb(CTL_COL[0][0]));
                ctl_sign(p, 0, r.r() - 18, r.y + 16, 20, 255, false, rgb(CTL_COL[0][3]));
            }
            draw_tonda(p, &mut self.icons, self.wins[i].app.kind().icon(), Rect::new(r.x + 8, r.y + 8, 16, 16));
            let title = self.wins[i].app.title(&self.fs);
            p.text_fit(r.x + 32, r.y + (32 - th.fs_small * 5 / 4) / 2, th.fs_small, &title, th.text, r.w - 40 - if hot { 22 } else { 0 }, Weight::Regular);
            let (b, f) = (Rect::new(r.x + 8, r.y + 32, 200, 125), self.wins[i].frame);
            let k = (b.w * 1024 / f.w.max(1)).min(b.h * 1024 / f.h.max(1));
            let t = Rect::new(b.cx() - f.w * k / 2048, b.cy() - f.h * k / 2048, f.w * k / 1024, f.h * k / 1024);
            let oc = p.clip_to(b);
            self.paint_in(p, i, self.top_index() == Some(i), t);
            p.set_clip_dev(oc);
        }
    }

    fn panel(&self, p: &mut Painter, r: Rect, rad: i32) {
        let th = &self.th;
        p.shadow(r, rad, 24, 3, rgba(th.shadow, if th.dark { 150 } else { 100 }));
        if self.cfg.blur {
            p.frost(r, rad, if th.dark { rgba(0x2A2A2D, 200) } else { rgba(0xF4F4F6, 200) });
        } else {
            p.rrect(r, rad, if th.dark { rgb(0x2A2A2D) } else { rgb(0xF4F4F6) });
        }
        p.stroke(r, rad, 1, th.glass_border);
    }

    /// Carta dei menu (lista, ventaglio): il foglio con l'alone, come le finestre.
    fn paper(&self, p: &mut Painter, r: Rect, rad: i32) {
        ui::foglietto(p, r, rad, &self.th);
    }

    /// I menu e gli elenchi del programma ospitato che è davanti (`App::sopra`).
    fn paint_sopra(&mut self, p: &mut Painter) {
        let fermo = self.space_anim.is_none() && self.overlay != Overlay::Mission && !self.ia_vista();
        let Some(i) = self.top_index().filter(|&i| fermo && self.wins[i].anim.is_none()) else { return };
        for (n, r) in self.wins[i].app.sopra().into_iter().enumerate() {
            self.paper(p, r, 8);
            self.wins[i].app.draw_sopra(p, n, 8);
        }
    }

    fn paint_menu(&mut self, p: &mut Painter) {
        if self.menu_veil {
            p.fill(Rect::new(0, 0, self.w, self.h), fade(self.th.window, 230));
        }
        let sopra = (0..=self.rami.len()).rev().find(|&d| self.menu_lista(p, d).0.contains(self.mx, self.my));
        for d in 0..=self.rami.len() {
            self.paint_lista(p, d, sopra == Some(d));
        }
        self.paint_accanto(p);
    }

    /// Il menu a profondità `d`; `qua`: il puntatore è lì.
    fn paint_lista(&mut self, p: &mut Painter, d: usize, qua: bool) {
        let th = self.th;
        let (r, rows, nb) = self.menu_lista(p, d);
        self.paper(p, r, th.radius);
        let old = p.clip_to(r.inset(2));
        // Il primo verbo di un oggetto («Apri») è quello del doppio clic: in grassetto, come sempre.
        let lb = rows.len() - nb;
        let first = rows.first().map(|&(_, i)| i).filter(|&i| d == 0 && self.overlay == Overlay::Context && self.menu_items[i].dir == 0);
        if nb > 0 {
            let ly = (rows[lb].0.b() + rows.first().map_or(r.b(), |f| f.0.y)) / 2;
            p.fill(Rect::new(r.x + 16, ly, r.w - 32, 1), th.sep);
        }
        let mut tip = None;
        for (k, (rr, i)) in rows.into_iter().enumerate() {
            let it = self.menu_items[i].clone();
            if it.is_sep() {
                p.fill(Rect::new(rr.x + 10, rr.cy(), rr.w - 20, 1), th.sep);
                continue;
            }
            // Con la lista accanto aperta le altre voci non si accendono e la sua, «Apri con ›», resta
            // tenue (piena solo col puntatore sopra).
            let (aperta, qui) = (self.accanto.is_some() && self.overlay == Overlay::Context, qua && rr.contains(self.mx, self.my));
            let (nome, dentro) = self.ramo(i, d);
            let (nome, viva) = (nome.to_string(), it.enabled || dentro);
            let hot = viva && qui && (!aperta || it.id == APRI_CON);
            let fg = if !viva { th.spento } else if hot { rgb(0xFFFFFF) } else { th.text };
            let y = rr.y + (rr.h - th.fs * 5 / 4) / 2;
            if hot {
                p.rrect(rr, rr.h / 2, th.accent);
            } else if aperta && it.id == APRI_CON || dentro && self.rami.get(d).is_some_and(|r| r.0 == nome) {
                p.rrect(rr, rr.h / 2, th.sel_soft);
            }
            // Fila di segni (come Windows 11): il nome e il tasto compaiono sopra il menu.
            if k >= lb {
                draw_sym(p, &mut self.icons, ROW[it.dir as usize - 1], rr.inset(rr.w / 4), fg);
                if hot {
                    let key = crate::lang::tr(it.key);
                    tip = Some((rr.cx(), if key.is_empty() { it.label } else { format!("{} · {}", it.label, key) }));
                }
                continue;
            }
            if it.checked && !dentro {
                draw_sym(p, &mut self.icons, Sym::Check, Rect::new(rr.x + 5, rr.cy() - 6, 12, 12), fg);
            }
            p.text_ex(rr.x + 22, y, th.fs, &nome, fg, crate::text::Face::Ui, if first == Some(i) { Weight::Bold } else { Weight::Regular });
            if !it.key.is_empty() && !dentro {
                let kw = p.text_w(th.fs, it.key);
                p.text(rr.r() - kw - 12, y, th.fs, it.key, if hot { fg } else if it.enabled { th.text3 } else { th.spento });
            }
            if it.id == APRI_CON && self.overlay == Overlay::Context || dentro {
                draw_sym(p, &mut self.icons, Sym::Chevron, Rect::new(rr.r() - 20, rr.cy() - 4, 8, 8), if hot { fg } else { th.text3 });
            }
        }
        p.restore(old);
        if let Some((cx, t)) = tip {
            let (fs, w) = (th.fs_small, p.text_w(th.fs_small, &t) + 20);
            let ty = if r.y >= fs + 16 { r.y - fs - 14 } else { r.b() + 4 };
            let tr = Rect::new((cx - w / 2).clamp(2, self.w - w - 2), ty, w, fs + 10);
            p.rrect(tr, tr.h / 2, th.text);
            p.text_center(tr, fs, &t, th.window, Weight::Regular);
        }
    }

    /// La lista accanto a «Apri con ›»: le app con la loro tessera, «predefinita» sulla prima,
    /// un filo e la casella «Usa sempre per i file .jpg».
    fn paint_accanto(&mut self, p: &mut Painter) {
        let Some((r, v)) = self.accanto_layout(p) else { return };
        let (th, sempre) = (self.th, self.accanto.as_ref().is_some_and(|a| a.sempre));
        let apps = self.accanto.as_ref().map_or(Vec::new(), |a| a.apps.clone());
        self.paper(p, r, th.radius);
        let n = apps.len();
        p.fill(Rect::new(r.x + 16, (v[n - 1].b() + v[n].y) / 2, r.w - 32, 1), th.sep);
        let bianco = rgb(0xFFFFFF);
        for (k, rr) in v.into_iter().enumerate() {
            let hot = rr.contains(self.mx, self.my);
            let fg = if hot { bianco } else { th.text };
            let y = rr.y + (rr.h - th.fs * 5 / 4) / 2;
            if hot {
                p.rrect(rr, rr.h / 2, th.accent);
            }
            let s = tessera_accanto(rr.h);
            let tx = rr.x + if s > 0 { s + 16 } else { 22 };
            match apps.get(k) {
                Some(a) => {
                    if s > 0 {
                        draw_app(p, &mut self.icons, a.icon(), Rect::new(rr.x + 6, rr.cy() - s / 2, s, s));
                    }
                    p.text(tx, y, th.fs, a.name(), fg);
                    if k == 0 {
                        let t = crate::lang::tr("predefinita");
                        let tw = p.text_w(th.fs - 1, t);
                        p.text(rr.r() - tw - 12, y + 1, th.fs - 1, t, if hot { fg } else { th.text3 });
                    }
                }
                None => {
                    let b = Rect::new(rr.x + 6 + (s.max(14) - 14) / 2, rr.cy() - 7, 14, 14);
                    if sempre {
                        p.rrect(b, 4, if hot { bianco } else { th.accent });
                        draw_sym(p, &mut self.icons, Sym::Check, b.inset(2), if hot { th.accent } else { bianco });
                    } else {
                        p.stroke(b, 4, 1, if hot { bianco } else { th.text3 });
                    }
                    let t = self.sempre_testo();
                    p.text(tx, y, th.fs, &t, fg);
                }
            }
        }
    }

    fn paint_control(&mut self, p: &mut Painter) {
        let th = self.th;
        let t = ease((self.now.wrapping_sub(self.overlay_t0) * 1024 / 200).min(1024) as i32, self.cfg.spring);
        let (r, tiles) = self.control_layout();
        let old = p.opacity;
        p.opacity = (t * 255 / 1024).clamp(0, 255) as u32;
        // Il foglio scende dall'isola dello stato.
        let oy = p.oy;
        p.oy -= (1024 - t) * 10 / 1024 * p.s / 256;
        self.paper(p, r, 34);
        let off = mix(th.window, th.text, if th.dark { 34 } else { 26 });
        for (q, k) in tiles {
            let hot = q.contains(self.mx, self.my) && matches!(self.drag, Drag::None);
            let foc = self.cfoc == k;
            let (on, sy) = match k {
                1 => (crate::wifi::acceso(), Sym::Wifi),
                2 => (crate::bluetooth::acceso(), Sym::Bluetooth),
                3 => (crate::wifi::aereo(), Sym::Airplane),
                4 => (self.focus_mode, Sym::BellOff),
                5 => (th.dark, Sym::Moon),
                6 => (self.cfg.contrasto, Sym::Eye),
                7 => (self.lente > 4, Sym::Zoom),
                8 => (self.rec.is_some(), Sym::Capture),
                20 => (false, Sym::Gear),
                21 => (false, Sym::Lock),
                10 | 11 => {
                    let v = if k == 10 { self.brightness } else { self.media.volume };
                    let sy = if k == 10 { Sym::Sun } else { ui::segno_volume(v) };
                    let caldo = ui::slider_zone(q, 28).0.contains(self.mx, self.my);
                    ui::slider_num(p, &mut self.icons, q, v, Some((sy, caldo)), &format!("{}%", v.clamp(0, 1000) / 10), foc, &th);
                    continue;
                }
                _ => continue,
            };
            // Cerchi pieni: di luce se accesi, grigi se no; sotto il puntatore un grigio più scuro.
            let d = q.w / 2;
            if foc {
                p.circle(q.cx(), q.cy(), d + 5, th.accent);
                p.circle(q.cx(), q.cy(), d + 3, th.window);
            }
            p.circle(q.cx(), q.cy(), d, if on { th.accent } else if hot { mix(th.window, th.text, if th.dark { 56 } else { 44 }) } else { off });
            let g = q.w * 9 / 20;
            draw_sym(p, &mut self.icons, sy, q.centered(g, g), if on { th.on(th.accent) } else { th.text });
        }
        // Il player di sistema, se qualcosa suona.
        if self.media.track.is_some() {
            let q = Rect::new(r.x + 16, r.y + 243, r.w - 32, player::ALTA_RIGA);
            let foc = (12..=18).contains(&self.cfoc).then(|| TASTI_PLAYER[self.cfoc as usize - 12]);
            let (fs, thumbs, m) = (&self.fs, &mut self.thumbs, (self.mx, self.my));
            player::draw(p, &mut self.icons, player::Misura::Riga, q, &self.media, &mut |p, ic, a| copertina(p, ic, fs, thumbs, self.media.track, a), m, foc, &th);
        }
        // Un filo sotto gli strumenti, poi la batteria in fondo.
        if let Some(t) = self.control_layout().1.iter().find(|e| e.1 == 6).filter(|_| self.media.track.is_some() || self.battery.is_some()) {
            p.fill(Rect::new(r.x + 18, t.0.b() + 16, r.w - 36, 1), th.sep);
        }
        if let Some(b) = self.battery {
            let y = r.b() - 26;
            draw_sym(p, &mut self.icons, Sym::Battery, Rect::new(r.x + 16, y, 16, 16), th.text2);
            p.text(r.x + 40, y + (16 - th.fs_small * 5 / 4) / 2, th.fs_small, &format!("{b}%"), th.text2);
        }
        // I cerchi e i tasti hanno solo il segno: passandoci, il nome.
        if t >= 1024 && matches!(self.drag, Drag::None) {
            if let Some((q, k)) = self.control_layout().1.into_iter().find(|&(q, k)| q.contains(self.mx, self.my) && !matches!(k, 10..=12 | 16)) {
                self.paint_tip(p, (q, self.control_nome(k)));
            }
        }
        p.oy = oy;
        p.opacity = old;
    }

    /// Il lettore ha ancora voce da far uscire (il kernel accende la scheda audio solo allora), più
    /// 0,2 s di silenzio: una scheda che si ferma subito perde l'ultimo pezzo della frase.
    pub fn voce_attiva(&self) -> bool {
        self.suona_ora() || !self.parla.is_empty() && self.parla_pos / 3 < self.parla.len() + 3200
    }

    fn suona_ora(&self) -> bool {
        self.squillo.as_ref().is_some_and(|s| s.suona(self.now))
    }

    /// Il volume da dare alla scheda: mentre suona la sveglia il suo, se no quello del computer.
    pub fn volume_uscita(&self) -> i32 {
        if self.suona_ora() { self.cfg.sveglia_vol * 10 } else { self.media.volume }
    }

    /// La frase è nuova e non ha ancora dato campioni: quella di prima, se suona ancora, si butta.
    pub fn voce_da_capo(&self) -> bool {
        !self.parla.is_empty() && self.parla_pos == 0
    }

    /// Riempie coppie L,R a 48 kHz con la voce del lettore (16 kHz, tra un campione e l'altro una
    /// retta: niente fruscio metallico). Il volume del sistema lo mette il motore.
    pub fn voce_pcm(&mut self, out: &mut [i16]) {
        let at = |i: usize| self.parla.get(i).map_or(0, |&x| x as i32);
        for lr in out.chunks_mut(2) {
            let (i, k) = (self.parla_pos / 3, (self.parla_pos % 3) as i32);
            let v = (at(i) * (3 - k) + at(i + 1) * k) / 3;
            lr.fill(v as i16);
            self.parla_pos += 1;
            if let Some(s) = &mut self.squillo {
                lr.fill(s.campione(self.cfg.sveglia_suono));
            }
        }
    }

    /// Sottotitolo del lettore di schermo: la frase detta, in fondo sopra l'Orizzonte.
    fn paint_lettore(&mut self, p: &mut Painter) {
        if !self.cfg.lettore || self.detto.is_empty() {
            return;
        }
        let th = self.th;
        let h = th.fs * 2 + 8;
        let w = (p.text_w(th.fs, &self.detto) * 11 / 10 + 40).min(self.w - 32);
        let r = Rect::new((self.w - w) / 2, self.h - self.horizon_h() - h - 12, w, h);
        p.rrect(r, 10, th.text);
        p.text_fit(r.x + 16, r.y + (h - th.fs * 5 / 4) / 2, th.fs, &self.detto, th.window, w - 32, Weight::Regular);
    }

    fn paint_toasts(&mut self, p: &mut Painter) {
        let th = self.th;
        let Some(r) = self.toast_rect() else { return };
        let (n, t0) = self.toasts.last().cloned().unwrap();
        let age = self.now.wrapping_sub(t0) as i32;
        let slide = if age < 300 { ease(age * 1024 / 300, self.cfg.spring) } else if age > 8600 { 1024 - (age - 8600) * 1024 / 400 } else { 1024 };
        let r = r.offset((1024 - slide.clamp(0, 1024)) * (r.w + 20) / 1024, 0);
        self.paper(p, r, 20);
        draw_app(p, &mut self.icons, n.app.icon(), Rect::new(r.x + 10, r.y + 12, 40, 40));
        p.text_fit(r.x + 60, r.y + 13, th.fs, &n.title, th.text, r.w - 70, Weight::Bold);
        p.text_fit(r.x + 60, r.y + 16 + th.fs + 2, th.fs_small, &n.body, th.text2, r.w - 70, Weight::Regular);
    }

    fn paint_switcher(&mut self, p: &mut Painter) {
        if self.cfg.switcher == Switcher::Thumbnails {
            return self.paint_switcher_thumbs(p);
        }
        let th = self.th;
        let apps = self.switch_apps();
        if apps.is_empty() {
            return;
        }
        let cells = self.switcher_cells();
        let r = Rect::new(cells[0].x - 12, cells[0].y - 12, cells.last().unwrap().r() - cells[0].x + 24, cells[0].h + 24 + th.fs + 8);
        self.panel(p, r, 18);
        for (i, (a, c)) in apps.iter().zip(cells.iter()).enumerate() {
            if i == self.switch_sel {
                p.rrect(c.inset(2), 12, if th.dark { rgba(0xFFFFFF, 40) } else { rgba(0, 30) });
                p.text_center(Rect::new(r.x, c.b() + 2, r.w, th.fs + 8), th.fs, a.name(), th.text, Weight::Regular);
            }
            draw_app(p, &mut self.icons, a.icon(), c.inset(c.w / 8));
        }
    }

    fn paint_switcher_thumbs(&mut self, p: &mut Painter) {
        let th = self.th;
        let ids = self.switch_wins();
        if ids.is_empty() {
            return;
        }
        let cells = self.switcher_cells();
        let r = Rect::new(cells[0].x - 14, cells[0].y - 14, cells.last().unwrap().r() - cells[0].x + 28, cells[0].h + 28);
        self.panel(p, r, 18);
        for (k, (id, c)) in ids.iter().zip(cells.iter()).enumerate() {
            let Some(i) = self.index(*id) else { continue };
            if k == self.switch_sel {
                p.rrect(c.inset(2), 12, fade(th.accent, 70));
                p.stroke(c.inset(2), 12, 2, th.accent);
            }
            let inner = c.inset(12);
            let tr_h = inner.h - th.fs - 10;
            let f = self.wins[i].frame;
            let k2 = (inner.w * 1024 / f.w.max(1)).min(tr_h * 1024 / f.h.max(1));
            let (tw, tth) = (f.w * k2 / 1024, f.h * k2 / 1024);
            let tr = Rect::new(inner.x + (inner.w - tw) / 2, inner.y + (tr_h - tth) / 2, tw.max(2), tth.max(2));
            self.paint_in(p, i, false, tr);
            let kind = self.wins[i].app.kind();
            let title = self.wins[i].app.title(&self.fs);
            let ik = th.fs + 4;
            draw_app(p, &mut self.icons, kind.icon(), Rect::new(inner.x, inner.b() - ik, ik, ik));
            p.text_fit(inner.x + ik + 6, inner.b() - ik + 1, th.fs_small, &title, th.text, inner.w - ik - 8, Weight::Regular);
        }
    }

    fn paint_mission(&mut self, p: &mut Painter) {
        let th = self.th;
        let full = Rect::new(0, 0, self.w, self.h);
        p.frost(full, 0, rgba(0x1A1D26, 120));
        // Scrivanie in alto.
        let sp = self.mission_spaces();
        let wall_ok = self.wall.is_some();
        for (i, r) in sp.iter().enumerate() {
            if i == self.spaces {
                p.rrect(*r, 8, rgba(0xFFFFFF, 40));
                draw_sym(p, &mut self.icons, Sym::Plus, r.centered(r.h / 3, r.h / 3), rgb(0xFFFFFF));
                continue;
            }
            if wall_ok {
                let wall = self.wall.take().unwrap();
                p.image(&wall.3, *r, 6);
                self.wall = Some(wall);
            }
            // Miniature delle finestre di quella scrivania.
            let ids: Vec<usize> = (0..self.wins.len()).filter(|&k| self.wins[k].space == i && !self.wins[k].min).collect();
            for k in ids {
                let f = self.wins[k].frame;
                let tr = Rect::new(r.x + f.x * r.w / self.w, r.y + f.y * r.h / self.h, f.w * r.w / self.w, f.h * r.h / self.h);
                p.rrect(tr, 2, th.window);
                p.stroke(tr, 2, 1, rgba(0, 40));
                let ik = (tr.h / 2).min(tr.w / 2).min(24);
                if ik > 6 {
                    let kind = self.wins[k].app.kind();
                    draw_app(p, &mut self.icons, kind.icon(), tr.centered(ik, ik));
                }
            }
            if i == self.space {
                p.stroke(r.inset(-3), 9, 3, th.accent);
            }
            // Una scrivania a schermo intero prende il nome dell'app (Mac).
            let full = self.wins.iter().find(|w| w.space == i && w.full).map(|w| w.app.title(&self.fs));
            let label = full.unwrap_or_else(|| self.space_name(i));
            if r.contains(self.mx, self.my) && self.spaces > 1 && !self.cfg.dynamic_spaces {
                p.circle(r.x + 2, r.y + 2, 8, rgba(0x2B3E62, 230));
                draw_sym(p, &mut self.icons, Sym::Close, Rect::new(r.x - 3, r.y - 3, 10, 10), rgb(0xFFFFFF));
            }
            match &self.space_edit {
                Some((e, tf)) if *e == i => tf.draw(p, Rect::new(r.x - 10, r.b() + 2, r.w + 20, th.fs + 12), true, &th),
                _ => {
                    p.text_center(Rect::new(r.x, r.b() + 4, r.w, th.fs + 6), th.fs_small, &label, rgb(0xFFFFFF), Weight::Regular);
                }
            }
        }
        // Finestre dello spazio corrente.
        let lay = self.mission_layout();
        for (id, tr) in lay {
            let Some(i) = self.index(id) else { continue };
            let mut tr = tr;
            if let Drag::Mission { id: did, x, y } = self.drag {
                if did == id {
                    tr = tr.offset(self.mx - x, self.my - y);
                }
            }
            self.paint_in(p, i, false, tr);
            if tr.contains(self.mx, self.my) {
                p.stroke(tr.inset(-3), th.radius, 3, th.accent);
            }
            let title = self.wins[i].app.title(&self.fs);
            p.text_center(Rect::new(tr.x, tr.b() + 6, tr.w, th.fs + 6), th.fs_small, &title, rgb(0xFFFFFF), Weight::Regular);
        }
    }

    // ---------------------------------------------------------------- puntatore

    /// Disegna il puntatore in pixel del dispositivo.
    pub fn draw_pointer(&mut self, buf: &mut [u32], stride: usize) {
        let zona = self.zona_puntatore();
        if let Some((_, f)) = self.freccia.as_ref().filter(|_| !zona.is_empty()) {
            Painter::new(buf, self.dw, self.dh, stride, 256, None).image(f, zona, 0);
        }
    }

    /// Dove va il puntatore, vuoto se non si vede. La sua figura è pronta in `freccia`.
    fn zona_puntatore(&mut self) -> Rect {
        // Solo tocco o pad: nessuna freccia; in presentazione sparisce coi tasti, torna col mouse.
        if !self.ingressi.puntatore || self.ptr_hide || self.cursor == Cursor::Niente {
            return Rect::default();
        }
        // Le curve si fanno una volta per forma, poi si posa la figura.
        let k = (self.scale as f32 / 256.0) * if self.h < 400 { 0.85 } else { 1.0 };
        let chiave = (self.cursor, (k * 256.0) as i32, self.th.accent);
        let f = self.freccia.take().filter(|f| f.0 == chiave).unwrap_or_else(|| (chiave, self.puntatore(k)));
        let (r, w, h) = (f.1.w / 2 - 2, f.1.w, f.1.h);
        self.freccia = Some(f);
        Rect::new((self.mx * self.scale >> 8) - r, (self.my * self.scale >> 8) - r, w, h)
    }

    /// La figura del puntatore `k` volte grande: la punta sta a due pixel dal centro, in su e a sinistra.
    fn puntatore(&self, k: f32) -> Bitmap {
        let x = (28.0 * k) as i32 + 4;
        let (y, l) = (x, 2 * x + 4);
        let mut b = Bitmap::new(l, l, 0);
        let mut p = Painter::con_alfa(&mut b.px, l, l);
        let pt = |a: f32, b: f32| (x as f32 + a * k, y as f32 + b * k);
        let draw = |p: &mut Painter, pts: &[(f32, f32)], fill: u32, edge: u32| {
            let mut segs: Vec<Seg> = Vec::new();
            for (i, (a, b)) in pts.iter().enumerate() {
                let (u, v) = pt(*a, *b);
                segs.push(if i == 0 { Seg::M(u, v) } else { Seg::L(u, v) });
            }
            segs.push(Seg::Z);
            // Contorno: stessa forma ingrandita di un pixel.
            let (cx, cy) = pts.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
            let (cx, cy) = (cx / pts.len() as f32, cy / pts.len() as f32);
            let mut outer: Vec<Seg> = Vec::new();
            for (i, (a, b)) in pts.iter().enumerate() {
                let (dx, dy) = (*a - cx, *b - cy);
                let l = sqrtf(dx * dx + dy * dy).max(0.01);
                let (u, v) = pt(*a + dx / l * 1.4, *b + dy / l * 1.4);
                outer.push(if i == 0 { Seg::M(u, v) } else { Seg::L(u, v) });
            }
            outer.push(Seg::Z);
            p.path_dev(&outer, edge);
            p.path_dev(&segs, fill);
        };
        match self.cursor {
            Cursor::Text => {
                let pts = [(-1.0, -9.0), (1.0, -9.0), (1.0, 9.0), (-1.0, 9.0)];
                draw(&mut p, &pts, PUNTATORE, rgb(0xFFFFFF));
                draw(&mut p, &[(-4.0, -10.0), (4.0, -10.0), (4.0, -8.0), (-4.0, -8.0)], PUNTATORE, rgb(0xFFFFFF));
                draw(&mut p, &[(-4.0, 8.0), (4.0, 8.0), (4.0, 10.0), (-4.0, 10.0)], PUNTATORE, rgb(0xFFFFFF));
            }
            Cursor::ResizeH | Cursor::ResizeV | Cursor::ResizeD1 | Cursor::ResizeD2 => {
                let base: [(f32, f32); 10] = [(-10.0, 0.0), (-5.0, -5.0), (-5.0, -1.5), (5.0, -1.5), (5.0, -5.0), (10.0, 0.0), (5.0, 5.0), (5.0, 1.5), (-5.0, 1.5), (-5.0, 5.0)];
                let (c, s2) = match self.cursor {
                    Cursor::ResizeH => (1.0, 0.0),
                    Cursor::ResizeV => (0.0, 1.0),
                    Cursor::ResizeD1 => (0.707, 0.707),
                    _ => (0.707, -0.707),
                };
                let pts: Vec<(f32, f32)> = base.iter().map(|(a, b)| (a * c - b * s2, a * s2 + b * c)).collect();
                draw(&mut p, &pts, PUNTATORE, rgb(0xFFFFFF));
            }
            Cursor::Cross => {
                // Quattro bracci e il centro vuoto: si vede il punto che si prende.
                for (c, s2) in [(1.0f32, 0.0f32), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
                    let pts: Vec<(f32, f32)> = [(3.0f32, -1.0f32), (10.0, -1.0), (10.0, 1.0), (3.0, 1.0)].iter().map(|&(a, b)| (a * c - b * s2, a * s2 + b * c)).collect();
                    draw(&mut p, &pts, PUNTATORE, rgb(0xFFFFFF));
                }
            }
            Cursor::Hand | Cursor::Copy | Cursor::Attesa(_) => {
                // Attesa, collegamento e copia: la freccia col suo tondo. Collegamento (scelta di Ivan): la freccia col tondo di luce e la catena bianca; per la
                // copia, nello stesso tondo, il più.
                let pts = [(0.0, 0.0), (0.0, 17.0), (4.2, 13.0), (7.0, 19.5), (9.6, 18.4), (6.9, 12.2), (12.5, 12.2)];
                let sh: Vec<(f32, f32)> = pts.iter().map(|(a, b)| (a + 1.0, b + 1.5)).collect();
                draw(&mut p, &sh, rgba(0, 50), rgba(0, 0));
                draw(&mut p, &pts, PUNTATORE, rgb(0xFFFFFF));
                let (cx, cy) = pt(15.0, 19.0);
                p.circle(cx as i32, cy as i32, (7.2 * k) as i32, rgb(0xFFFFFF));
                let m = |a: f32, b: f32| (15.0 + a, 19.0 + b);
                if let Cursor::Attesa(n) = self.cursor {
                    // Tre quarti d'anello di luce sulla sua traccia: un giro al secondo.
                    let punto = |r: f32, t: i32| m(r * sin1024(t) as f32 / 1024.0, -r * sin1024(t + 256) as f32 / 1024.0);
                    for (da, a, c) in [(0, 32, mix(rgb(0xFFFFFF), self.th.accent, 60)), (0, 23, self.th.accent)] {
                        let arco = |r: f32| (da..=a).map(move |i| (r, i * 32 + n as i32 * 1024 / 12));
                        let pts: Vec<(f32, f32)> = arco(5.6).chain(arco(3.4).rev()).map(|(r, t)| punto(r, t)).collect();
                        draw(&mut p, &pts, c, rgba(0, 0));
                    }
                    return b;
                }
                p.circle(cx as i32, cy as i32, (5.8 * k) as i32, self.th.accent);
                if self.cursor == Cursor::Copy {
                    for (w, h) in [(3.2f32, 0.7f32), (0.7, 3.2)] {
                        draw(&mut p, &[m(-w, -h), m(w, -h), m(w, h), m(-w, h)], rgb(0xFFFFFF), rgba(0, 0));
                    }
                    return b;
                }
                // La catena: due maglie inclinate, bianche.
                for (c, d) in [(-2.3f32, 2.3f32), (2.3, -2.3)] {
                    let pts: Vec<(f32, f32)> = [(-1.5f32, -0.9f32), (1.5, -0.9), (1.5, 0.9), (-1.5, 0.9)].iter().map(|&(a, b)| m(c + (a - b) * 0.707, d - (a + b) * 0.707)).collect();
                    draw(&mut p, &pts, rgb(0xFFFFFF), rgb(0xFFFFFF));
                }
            }
            _ => {
                let pts = [(0.0, 0.0), (0.0, 17.0), (4.2, 13.0), (7.0, 19.5), (9.6, 18.4), (6.9, 12.2), (12.5, 12.2)];
                let sh: Vec<(f32, f32)> = pts.iter().map(|(a, b)| (a + 1.0, b + 1.5)).collect();
                draw(&mut p, &sh, rgba(0, 50), rgba(0, 0));
                draw(&mut p, &pts, PUNTATORE, rgb(0xFFFFFF));
            }
        }
        b
    }

    /// Fotogramma completo in `out`: ridipinge solo ciò che è cambiato, poi il puntatore. Ritorna le zone da copiare sullo
    /// schermo (pixel del dispositivo). `out` è RAM che non si vede mentre si dipinge, ed è quella dell'altra volta, o nuova (a
    /// zero): per un'altra ancora, prima `invalidate`.
    pub fn frame(&mut self, out: &mut [u32], stride: usize) -> Vec<Rect> {
        let _t = crate::misure::conto(0, luogo::SCRIVANIA);
        // Ogni pixel dipinto è opaco.
        if out[0] >> 24 == 0 {
            self.invalidate();
        }
        let lente = self.lente > 4;
        if lente == self.scene.is_empty() {
            self.scene = vec![0; if lente { (self.dw * self.dh) as usize } else { 0 }];
            self.invalidate();
        }
        let mut scene = core::mem::take(&mut self.scene);
        let (su, passo) = if lente { (&mut scene[..], self.dw as usize) } else { (&mut *out, stride) };
        // Via il puntatore: tornano i pixel che aveva sotto.
        let righe = |r: Rect, passo: usize| (r.y..r.b()).map(move |y| (y as usize * passo + r.x as usize, r.w as usize));
        let vecchio = core::mem::take(&mut self.cursor_drawn);
        if !self.sotto.is_empty() {
            righe(vecchio, passo).zip(self.sotto.chunks(vecchio.w as usize)).for_each(|((a, n), px)| su[a..a + n].copy_from_slice(px));
        }
        let ridisegnata = !self.scene_ok;
        let mut zone = if ridisegnata { self.ridisegna(su, passo) } else { Vec::new() };
        self.scene_ok = true;
        if !zone.is_empty() {
            // Disegnandosi un'app può essere cambiata: si guarda subito un'altra volta.
            (self.cambiato, self.vivo) = (Some(self.now), true);
        }
        self.capture_from_scene(su, passo);
        self.goccia_guarda(su, passo);
        // La scena può essere cambiata sotto il puntatore fermo (pagina arrivata, rotella).
        if ridisegnata && !self.left && self.ingressi.puntatore {
            self.cursor = self.cursor_at(self.mx, self.my);
        }
        let tutto = Rect::new(0, 0, self.dw, self.dh);
        if lente {
            self.magnify(&scene, out, stride);
            self.draw_pointer(out, stride);
            self.scene = scene;
            return vec![tutto];
        }
        self.cursor_drawn = self.zona_puntatore().intersect(&tutto);
        self.sotto.clear();
        righe(self.cursor_drawn, stride).for_each(|(a, n)| self.sotto.extend_from_slice(&out[a..a + n]));
        self.draw_pointer(out, stride);
        [vecchio, self.cursor_drawn].into_iter().for_each(|r| hdraw::unisci(&mut zone, r));
        zone
    }

    /// Lente: la scena ingrandita di `lente`/4 attorno al puntatore, che resta sotto il dito (GNOME,
    /// modo proporzionale). Costa una copia dello schermo per fotogramma, solo quando è accesa.
    fn magnify(&self, scene: &[u32], out: &mut [u32], stride: usize) {
        let (w, h, z) = (self.dw as i64, self.dh as i64, self.lente as i64);
        let (mx, my) = ((self.mx as i64 * w / self.w.max(1) as i64).clamp(0, w - 1), (self.my as i64 * h / self.h.max(1) as i64).clamp(0, h - 1));
        let (ox, oy) = (mx - mx * 4 / z, my - my * 4 / z);
        for y in 0..h {
            let row = ((oy + y * 4 / z) * w) as usize;
            let o = y as usize * stride;
            for x in 0..w as usize {
                out[o + x] = scene[row + (ox + x as i64 * 4 / z) as usize];
            }
        }
    }

}

/// Il pezzo `d` di un'immagine a righe di `passo` pixel; `maxw` > 0 riduce la larghezza.
fn crop(px: &[u32], passo: usize, d: Rect, maxw: i32) -> Bitmap {
    let righe = (d.y..d.b()).flat_map(|y| &px[y as usize * passo + d.x as usize..][..d.w as usize]);
    let b = Bitmap { w: d.w, h: d.h, px: righe.copied().collect::<Vec<u32>>().into() };
    if maxw > 0 && d.w > maxw { b.downscale(maxw, d.h * maxw / d.w) } else { b }
}

/// Generatore dello sfondo: (larghezza, altezza, ora in sedicesimi, pixel).
pub type WallGen = fn(i32, i32, i32, &mut [u32]);

/// Segni della fila in cima al menu di un oggetto, per posto (`verbs::dir` 1-6).
const ROW: [Sym; 6] = [Sym::Cut, Sym::Copy, Sym::Paste, Sym::Rename, Sym::Share, Sym::Trash];

/// Categorie dell'Indice piccolo.
const INDICE: [&str; 6] = ["Recenti", "Nuovo", "App", "Luoghi", "Comandi", "Impostazioni"];

/// «Nuovo foglio» parte dal tipo di documento, non dall'app.
const NEW_SHEETS: [(AppKind, &str); 4] = [(AppKind::Documents, "Documento"), (AppKind::Griglia, "Foglio di calcolo"), (AppKind::Scena, "Presentazione"), (AppKind::Editor, "Testo semplice")];

fn app_desc(k: AppKind) -> &'static str {
    match k {
        AppKind::Files => "Gestore di file",
        AppKind::Dos => "Programmi e giochi del DOS",
        AppKind::Console => "I giochi delle console d'epoca",
        AppKind::Macchina => "Avviare un altro sistema",
        AppKind::Photos => "Galleria fotografica",
        AppKind::Music => "Lettore audio e video",
        AppKind::Preview => "Visualizzatore di immagini",
        AppKind::Terminal => "Riga di comando",
        AppKind::Settings => "Impostazioni di sistema",
        AppKind::Editor => "Editor di testo",
        AppKind::Documents => "Scrittura, stili e interruzioni",
        AppKind::Griglia => "Fogli di calcolo e formule",
        AppKind::Scena => "Modifica e presenta diapositive",
        AppKind::Isolata => "App isolata: frecce e lettere",
        AppKind::Calculator => "Calcoli e conversioni",
        AppKind::Dictionary => "Parole e traduzioni",
        AppKind::Studio => "Crea e gioca videogiochi",
        AppKind::Chess => "Contro la macchina o in due",
        AppKind::Cards => "Scopa, Scopone, Briscola e Asso piglia tutto",
        AppKind::Wilkanoid => "Palla, racchetta e mattoni",
        AppKind::Ottone => "Salti, monete e bandiera",
        AppKind::Kart => "Corsa su tre circuiti",
        AppKind::Avventura => "Mappe e sfide tra creature",
        AppKind::Impero => "Fai crescere la tua città",
        AppKind::Taverna => "Carte da taverna contro il computer",
        AppKind::Flipper => "Il tavolo con la leva e le palette",
        AppKind::About => "Versione e sistema",
        AppKind::Disks => "Partizioni e volumi",
        AppKind::Fonts => "Anteprima dei caratteri",
        AppKind::Browser => "Siti e pagine",
        AppKind::Calendar => "Mese, settimana, agenda",
        AppKind::Clock => "Ora, cronometro, timer",
        AppKind::Contacts => "Rubrica",
        AppKind::Mail => "Cartelle e discussioni",
        AppKind::Tools => "GPS, mappa, radio, bussola, rete",
        AppKind::Phone => "Chiamate, filtro dello spam, registrazione",
        AppKind::Messages => "SMS e conversazioni",
        AppKind::Assistente => "L'IA del computer",
        AppKind::Monitor => "Chi lavora, quanto pesa e com'è fatto il sistema",
        AppKind::Camera => "Foto, video e Pro",
        AppKind::Passwords => "Siti, codici e Wi-Fi",
        AppKind::Notes => "Note, collegamenti e Diario",
        AppKind::Base => "Tabelle, schede e viste",
        AppKind::Officina => "Disegni il programma, il dietro si fa da sé",
        AppKind::Diapason => "Scrivere, registrare e mixare musica",
        AppKind::Archivi => "Aprire e creare archivi compressi",
        AppKind::Proiettore => "Guardare i filmati",
        AppKind::Installer => "Installa e apre le app scaricate",
        AppKind::Setup => "Installa il sistema su un disco",
        AppKind::Proprieta => "Tipo, app, posizione e dettagli di un file",
        AppKind::Pkg(n) => crate::pacchetti::origine_nome(crate::pacchetti::origine(n)).unwrap_or("Applicazione"),
        AppKind::Server => "Servizi, utenti, condivisioni",
    }
}

impl Desk {
    /// Indice: sopra il suo sigillo sull'Orizzonte; sugli schermi piccoli (PSP) tutta l'area di lavoro.
    fn launcher_rect(&self) -> Rect {
        if self.h < 400 {
            return self.work().inset(4);
        }
        let (_, bar) = self.dock_layout();
        let h = 540.min(bar.y - self.th.bar_h - 12);
        Rect::new(bar.x.max(6), bar.y - h - 8, 560.min(self.w - 16), h)
    }

    /// Voci dell'Indice: la categoria scelta o, se si scrive, i risultati di Cerca (una porta sola).
    fn indice_items(&self) -> Vec<(AppIcon, String, String, SearchHit)> {
        if !self.query.text.trim().is_empty() {
            return self.search_results();
        }
        let fs = &self.fs;
        match self.launcher_cat {
            0 => fs.recents.iter().rev().filter_map(|&f| fs.get(f).filter(|n| !n.is_dir()).map(|n| (icona_di(fs, f), fs.display_name(f), format!("{} — {}", n.type_name(), fs.display_name(n.parent)), SearchHit::File(f)))).collect(),
            1 => NEW_SHEETS.iter().map(|&(a, t)| (a.icon(), t.into(), a.name().into(), SearchHit::App(a))).collect(),
            2 => self.ia_app().into_iter().map(|a| (a.icon(), a.name().into(), app_desc(a).into(), SearchHit::App(a))).collect(),
            3 => [fs.home, fs.desktop, fs.docs, fs.downloads, fs.pictures, fs.music, fs.movies, fs.trash].into_iter().map(|d| (if d == fs.trash { AppIcon::Trash } else { AppIcon::Folder }, fs.display_name(d), fs.path(d), SearchHit::Place(d))).collect(),
            4 => self.search_commands(""),
            _ => apps::settings::pane_names().enumerate().map(|(i, n)| (AppIcon::Settings, n.into(), "Impostazioni".into(), SearchHit::Pane(i as u16))).collect(),
        }
    }

    fn indice_tabs(&self) -> Vec<Rect> {
        let r = self.launcher_rect();
        let tw = (r.w - 16) / INDICE.len() as i32;
        (0..INDICE.len() as i32).map(|i| Rect::new(r.x + 8 + i * tw, r.y + 50, tw, 32)).collect()
    }

    /// Voci in vista con il loro rettangolo: la scelta resta sempre visibile.
    fn indice_rows(&self) -> Vec<(usize, Rect)> {
        let r = self.launcher_rect();
        // Nel terminale due celle: titolo e descrizione.
        let row = if self.ingressi.celle { 2 * CH } else { (self.th.row_h + 14).min(46) };
        let top = r.y + if self.query.text.trim().is_empty() { 90 } else { 50 };
        let vis = ((r.b() - if self.h < 400 { 6 } else { 46 } - top) / row).max(1) as usize;
        let n = self.indice_items().len();
        let first = (self.search_sel + 1).saturating_sub(vis).min(n.saturating_sub(vis));
        (first..n.min(first + vis)).map(|i| (i, Rect::new(r.x + 8, top + (i - first) as i32 * row, r.w - 16, row - 2))).collect()
    }

    /// Accanto a Cerca, il segno che apre l'Indice a tutto schermo.
    fn indice_grande(&self) -> Option<Rect> {
        let r = self.launcher_rect();
        self.indice_ci_sta().then(|| Rect::new(r.r() - 40, r.y + 10, 32, 32))
    }

    fn launcher_click(&mut self, x: i32, y: i32) {
        if self.indice_grande().is_some_and(|r| r.contains(x, y)) {
            self.cfg.launcher_menu = false;
            return self.show_overlay(Overlay::Indice);
        }
        if self.query.text.is_empty() {
            if let Some(i) = self.indice_tabs().iter().position(|r| r.contains(x, y)) {
                self.launcher_cat = i;
                self.search_sel = 0;
                return;
            }
        }
        if let Some(&(i, _)) = self.indice_rows().iter().find(|(_, r)| r.contains(x, y)) {
            if let Some(&(_, _, _, hit)) = self.indice_items().get(i) {
                self.hit_open(hit);
            }
            return;
        }
        let r = self.launcher_rect();
        if self.h >= 400 && y > r.b() - 44 {
            self.overlay = Overlay::None;
            if x > r.r() - 50 {
                self.lock();
            } else if x > r.r() - 96 {
                self.open(AppKind::Settings, None);
            }
        }
    }

    fn paint_launcher(&mut self, p: &mut Painter) {
        if self.forma == Forma::Tastierino {
            return self.paint_menu_tasti(p);
        }
        let th = self.th;
        let t = ease((self.now.wrapping_sub(self.overlay_t0) * 1024 / 220).min(1024) as i32, self.cfg.spring);
        let r0 = self.launcher_rect();
        let dy = (1024 - t) * 24 / 1024;
        let r = r0.offset(0, dy);
        let old = p.opacity;
        p.opacity = (t * 255 / 1024).clamp(0, 255) as u32;
        self.paper(p, r, 14);
        let q = crate::fs::lower(self.query.text.trim());
        let grande = self.indice_grande().map(|g| g.offset(0, dy));
        let sr = Rect::new(r.x + 8, r.y + 10, r.w - 16 - if grande.is_some() { 38 } else { 0 }, 32);
        let x = ui::search_field(p, &mut self.icons, sr, &self.query, true, "Cerca app, file e comandi", "", (self.mx, self.my), &th);
        let searching = !self.query.text.trim().is_empty();
        if !searching {
            // Le categorie sono il selettore di sistema: capsula di carta, la scelta è di luce.
            let tabs: Vec<Rect> = self.indice_tabs().into_iter().map(|t| t.offset(0, dy)).collect();
            let fs = if tabs[0].w < 84 { th.fs_small } else { th.fs };
            ui::segmenti_in(p, &tabs, &INDICE, self.launcher_cat, fs, (self.mx, self.my), &th);
        }
        let items = self.indice_items();
        for (i, rr) in self.indice_rows() {
            let rr = rr.offset(0, dy);
            let (icon, title, sub, _) = &items[i];
            // La riga scelta, anche cercando: capsula di luce dei menu con le parole bianche.
            let sel = i == self.search_sel;
            if sel {
                p.rrect(rr, rr.h / 2, th.accent);
            } else if rr.contains(self.mx, self.my) {
                p.rrect(rr, rr.h / 2, th.hover);
            }
            let (c1, c2) = if sel { (th.on(th.accent), th.on(th.accent)) } else { (th.text, th.text2) };
            let k = rr.h - 10;
            let ir = Rect::new(rr.x + 8, rr.y + 5, k, k);
            draw_app(p, &mut self.icons, *icon, ir);
            ui::trovato(p, ir.r() + 10, rr.y + rr.h / 2 - th.fs - 1, th.fs, title, &q, c1, rr.r() - ir.r() - 16);
            p.text_fit(ir.r() + 10, rr.y + rr.h / 2 + 1, th.fs_small, sub, c2, rr.r() - ir.r() - 16, Weight::Regular);
        }
        if items.is_empty() {
            let msg = if searching { "Nessun risultato" } else { "Nessun foglio recente" };
            p.text(r.x + 20, r.y + if searching { 60 } else { 108 }, th.fs, msg, th.text2);
        }
        // Piede (non sulla PSP): utente, Impostazioni, Blocca.
        if self.h >= 400 {
            let foot = Rect::new(r.x, r.b() - 44, r.w, 44);
            p.fill(Rect::new(foot.x + 10, foot.y, foot.w - 20, 1), th.sep);
            p.circle(foot.x + 26, foot.cy(), 13, th.sel_soft);
            draw_sym(p, &mut self.icons, Sym::User, Rect::new(foot.x + 18, foot.cy() - 8, 16, 16), th.text2);
            p.text(foot.x + 48, foot.y + (44 - th.fs * 5 / 4) / 2, th.fs, "utente", th.text);
            for (k, s) in [(1, Sym::Sliders), (0, Sym::Lock)] {
                let br = Rect::new(foot.r() - 46 - k * 46, foot.y + 7, 30, 30);
                if br.contains(self.mx, self.my) {
                    p.rrect(br, 6, th.hover);
                }
                draw_sym(p, &mut self.icons, s, br.inset(7), th.text);
            }
        }
        if let Some(g) = grande {
            let qui = g.contains(self.mx, self.my);
            if qui {
                p.circle(g.cx(), g.cy(), 16, th.hover);
            }
            draw_sym(p, &mut self.icons, Sym::Fullscreen, g.centered(16, 16), th.text2);
            if qui {
                self.paint_tip(p, (g, crate::lang::tr("Indice aperto").into()));
            }
        }
        if let Some(x) = x.filter(|x| x.contains(self.mx, self.my)) {
            self.paint_tip(p, (x, fogli::cancella()));
        }
        p.opacity = old;
    }
}

#[derive(Clone, Copy, Debug)]
enum SearchHit {
    App(AppKind),
    File(Id),
    Calc,
    /// Voce di menu (id) dell'app attiva o del sistema, con il verbo per la spiegazione.
    Cmd(u16, u8),
    /// Cartella da aprire in File.
    Place(Id),
    /// Pannello delle Impostazioni (indice).
    Pane(u16),
}

impl SearchHit {
    fn gruppo(self) -> &'static str {
        match self {
            SearchHit::App(_) | SearchHit::Calc => "App",
            SearchHit::File(_) | SearchHit::Place(_) => "File",
            SearchHit::Cmd(..) | SearchHit::Pane(_) => "Comandi e impostazioni",
        }
    }
}

/// Rettangolo con le proporzioni di `f` centrato sull'icona `icon` (partenza dello zoom).
fn icon_box(icon: Rect, f: Rect) -> Rect {
    let k = icon.w * 1024 / f.w.max(1);
    let (w, h) = (icon.w, f.h * k / 1024);
    Rect::new(icon.cx() - w / 2, icon.cy() - h / 2, w.max(1), h.max(1))
}

/// Trasforma il pittore perché `from` (logico) si disegni dentro `to` (logico corrente).
/// Ritorna quanto è più grande, in 1024esimi.
fn xform(p: &mut Painter, from: Rect, to: Rect) -> i32 {
    let k = to.w * 1024 / from.w.max(1);
    let ns = (p.s * k / 1024).max(8);
    let dx = p.dx(to.x);
    let dy = p.dy(to.y);
    p.s = ns;
    p.ox = dx - ((from.x * ns) >> 8);
    p.oy = dy - ((from.y * ns) >> 8);
    k
}

impl Desk {
    /// Per i test e le anteprime: clic completo in (x, y).
    pub fn click(&mut self, x: i32, y: i32) {
        self.pointer(x, y);
        self.press(x, y);
        self.release(x, y);
        if self.overlay == Overlay::Mission {
            self.mission_release_click();
        }
        self.now += 500; // evita il doppio clic involontario tra clic di prova
    }

    /// Per i test: dove sta un pezzo del player nelle Regolazioni.
    pub fn player_rect(&self, t: Tasto) -> Option<Rect> {
        let k = 12 + TASTI_PLAYER.iter().position(|&e| e == t)? as u8;
        self.control_layout().1.into_iter().find(|e| e.1 == k).map(|e| e.0)
    }

    /// Per i test: trascina il puntatore premuto da (x0, y0) a (x1, y1).
    pub fn drag_mouse(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.pointer(x0, y0);
        self.press(x0, y0);
        for k in 1..=8 {
            self.pointer(x0 + (x1 - x0) * k / 8, y0 + (y1 - y0) * k / 8);
        }
        self.release(x1, y1);
        self.now += 500;
    }

    /// Dov'è il Cestino sull'Orizzonte: per le prove.
    pub fn cestino_rect(&self) -> Option<Rect> {
        self.dock_layout().0.into_iter().find(|d| d.0 == DockItem::Trash).map(|d| d.1)
    }

    /// Per i test: icona di un'app nel dock.
    pub fn dock_icon(&self, k: AppKind) -> Option<Rect> {
        self.dock_layout_raw(false).0.into_iter().find(|(d, _)| matches!(d, DockItem::App(a) if *a == k)).map(|(_, r)| r)
    }

    /// Linguetta dell'Orizzonte di una finestra (prove e anteprime).
    pub fn horizon_tab(&self, id: u32) -> Option<Rect> {
        let k = self.index(id).map(|i| self.wins[i].app.kind());
        self.dock_layout_raw(false).0.into_iter().find(|(d, _)| matches!(d, DockItem::Sheet(x) if *x == id) || matches!(d, DockItem::Gruppo(a) if Some(*a) == k)).map(|(_, r)| r)
    }

    pub fn double_click(&mut self, x: i32, y: i32) {
        self.pointer(x, y);
        self.press(x, y);
        self.release(x, y);
        self.press(x, y);
        self.release(x, y);
        self.now += 500;
    }

    pub fn right(&mut self, x: i32, y: i32) {
        self.pointer(x, y);
        self.right_click(x, y);
    }

    /// Per i test e le anteprime: righe della lista accanto a «Apri con ›» (app, poi «Usa sempre»,
    /// con «✓ » davanti se è acceso); vuota se è chiusa.
    pub fn accanto_view(&mut self) -> Vec<(Rect, String)> {
        let Some((_, v)) = self.measure(|d, p| d.accanto_layout(p)) else { return Vec::new() };
        let Some(a) = self.accanto.as_ref() else { return Vec::new() };
        let mut t: Vec<String> = a.apps.iter().map(|k| crate::lang::tr(k.name()).to_string()).collect();
        t.push(format!("{}{}", if a.sempre { "✓ " } else { "" }, self.sempre_testo()));
        v.into_iter().zip(t).collect()
    }

    /// Per i test e le anteprime: righe della lista aperta e di quelle aperte di fianco (riquadro, etichetta; «-» se spenta).
    pub fn menu_view(&mut self) -> Vec<(Rect, String)> {
        let v: Vec<_> = self.measure(|t, p| (0..=t.rami.len()).flat_map(|d| t.menu_lista(p, d).1.into_iter().map(move |(r, i)| (r, i, d))).collect());
        v.into_iter().map(|(r, i, d)| {
            let ((nome, dentro), it) = (self.ramo(i, d), &self.menu_items[i]);
            (r, if it.enabled || dentro || it.is_sep() { nome.into() } else { "-".into() })
        }).collect()
    }

    /// Per i test: eco della riga in fondo e titolo della spiegazione di «Che cos'è?».
    pub fn aiuto_view(&self) -> (Option<&str>, Option<&str>) {
        (self.aiuto.echo.as_ref().map(|e| e.1.as_str()), self.aiuto.card.as_ref().map(|c| c.0.as_str()))
    }

    /// Porta a termine animazioni e coda di richieste (anteprime statiche).
    pub fn settle(&mut self) {
        for _ in 0..12 {
            let t = self.now + 400;
            self.tick(t);
        }
        self.toasts.clear();
        self.bounce.clear();
        self.invalidate();
    }

    pub fn window_ids(&self) -> Vec<u32> {
        self.wins.iter().map(|w| w.id).collect()
    }

    pub fn frame_of(&self, id: u32) -> Option<Rect> {
        self.index(id).map(|i| self.wins[i].frame)
    }

    /// La riga degli strumenti salita nell'intestazione (barra unica), per le prove.
    pub fn riga_salita(&self, id: u32) -> Option<Rect> {
        self.index(id).and_then(|i| self.riga_alta(i)).map(|r| r.0)
    }

    /// Il primo controllo largo `w` punti nel foglio `id`, per le prove e le anteprime.
    pub fn zona_calda(&self, id: u32, w: i32) -> Option<Rect> {
        let l = |v: i32| v * 256 / self.scale;
        self.caldi.iter().map(|c| (c.0, Rect::new(l(c.1.x), l(c.1.y), l(c.1.w), l(c.1.h)))).find(|c| c.0 == id && c.1.w == w).map(|c| c.1)
    }

    /// Il bordo del posto `k` nel foglio `id` e quanto è larga la sua colonna, per le prove e le anteprime.
    pub fn bordo_di(&self, id: u32, k: u8) -> Option<(Rect, i32)> {
        let l = |v: i32| v * 256 / self.scale;
        self.bordi.iter().find(|b| b.0 == id && b.1 == k).map(|b| (Rect::new(l(b.2.x), l(b.2.y), l(b.2.w), l(b.2.h)), b.3))
    }

    /// Zona dell'intestazione data all'app (`App::head_tool`), per le prove.
    pub fn zone_of(&self, id: u32) -> Option<Rect> {
        self.index(id).map(|i| self.wins[i].zone)
    }

    pub fn set_frame(&mut self, id: u32, r: Rect) {
        if let Some(i) = self.index(id) {
            self.wins[i].frame = r;
            self.scene_ok = false;
        }
    }

    pub fn move_to_space(&mut self, id: u32, s: usize) {
        if let Some(i) = self.index(id) {
            self.wins[i].space = s.min(self.spaces - 1);
        }
    }

    pub fn app_of(&mut self, id: u32) -> Option<&mut Box<dyn App>> {
        let i = self.index(id)?;
        Some(&mut self.wins[i].app)
    }

    pub fn show(&mut self, o: Overlay) {
        self.overlay = Overlay::None;
        self.show_overlay(o);
        self.overlay_t0 = self.now.wrapping_sub(2000);
    }

    pub fn type_text(&mut self, s: &str) {
        for c in s.chars() {
            self.key(Key::Char(c), Mods::NONE);
        }
    }

    /// Dimensione del dock in punti (Impostazioni).
    pub fn set_dock(&mut self, pos: DockPos) {
        self.cfg.dock = pos;
        self.scene_ok = false;
    }
}

/// Schermata di avvio (q100: logo con barra di avanzamento), `pct` 0..=100.
pub fn splash(buf: &mut [u32], w: i32, h: i32, stride: usize, scale: i32, pct: i32) {
    let mut p = Painter::new(buf, w, h, stride, scale, None);
    let (lw, lh) = (w * 256 / scale, h * 256 / scale);
    let full = Rect::new(0, 0, lw, lh);
    p.rrect_grad(full, 0, rgb(0x0E1424), rgb(0x1B2A4A));
    let k = (lh / 5).clamp(48, 160);
    let lr = Rect::new(lw / 2 - k / 2, lh / 2 - k * 3 / 4, k, k);
    p.shadow(lr, k * 23 / 100, k / 6, k / 20, rgba(0, 140));
    draw_logo(&mut p, lr, true);
    let bw = (lw / 5).clamp(120, 260);
    let br = Rect::new(lw / 2 - bw / 2, lr.b() + k / 2, bw, 4);
    p.rrect(br, 2, rgba(0xFFFFFF, 50));
    p.rrect(Rect::new(br.x, br.y, bw * pct.clamp(0, 100) / 100, 4), 2, rgb(0xF4EFE6));
}

// ======================================================================= istantanee e anteprima
impl Desk {
    /// Proprietà di `f` in una finestra a parte, come Windows e il Finder (Ivan, 21/12/2026): una per
    /// file, quella già aperta torna davanti; con `rinomina` il campo del nome è già aperto (F2 e
    /// «Rinomina…» della scrivania).
    pub fn proprieta(&mut self, f: Id, rinomina: bool) {
        if !self.fs.exists(f) {
            return;
        }
        let id = match self.wins.iter().find(|w| w.app.kind() == AppKind::Proprieta && w.app.selected() == Some(f)) {
            Some(w) => w.id,
            None => self.open(AppKind::Proprieta, Some(f)),
        };
        self.focus_id(id);
        if let Some(i) = self.index(id).filter(|_| rinomina) {
            self.wins[i].app.goto("nome");
        }
    }

    /// Per le prove: le righe della scheda (0 Generale, 1 Dettagli) delle Proprietà di `f`.
    pub fn prop_righe(&self, f: Id, scheda: usize) -> Vec<(&'static str, String, u16)> {
        apps::proprieta::righe(&self.fs, &self.predefinite, self.now_min(), f, scheda)
    }

    // ------------------------------------------------------------------ istantanee

    /// Cmd+Maiusc+4 (selezione) o Cmd+Maiusc+5 (barra con cattura e registrazione).
    pub fn start_capture(&mut self, mode: CapMode, bar: bool) {
        self.overlay = Overlay::Capture;
        self.cap_mode = mode;
        self.cap_bar = bar;
        self.cap_sel = if bar { Some(Rect::new(self.w / 4, self.h / 4, self.w / 2, self.h / 2)) } else { None };
        self.cap_drag = None;
        self.scene_ok = false;
    }

    /// Chiede un'istantanea (o l'avvio di una registrazione) della zona `r`, presa dal prossimo fotogramma.
    pub fn capture_now(&mut self, r: Rect, record: bool) {
        self.overlay = Overlay::None;
        self.pending_cap = Some((r.intersect(&Rect::new(0, 0, self.w, self.h)), record));
        self.scene_ok = false;
    }

    fn capture_toolbar(&self) -> Vec<(Rect, u8)> {
        let bw = 34;
        let n = 9;
        let w = n * bw + 120;
        let x0 = (self.w - w) / 2;
        let dock = if matches!(self.cfg.dock, DockPos::Floating | DockPos::Bottom | DockPos::Panel | DockPos::Horizon) { self.cfg.dock_size + 24 } else { 0 };
        let y = self.h - dock - 64.min(self.h / 5);
        let mut v = Vec::new();
        for i in 0..7 {
            let gap = if i >= 3 { 14 } else { 0 } + if i >= 5 { 14 } else { 0 };
            v.push((Rect::new(x0 + 10 + i * bw + gap, y + 8, bw - 4, bw - 4), i as u8));
        }
        v.push((Rect::new(x0 + w - 100, y + 9, 90, bw - 6), 10));
        v
    }

    fn capture_bar_rect(&self) -> Rect {
        let t = self.capture_toolbar();
        let a = t[0].0;
        let b = t.last().unwrap().0;
        Rect::new(a.x - 10, a.y - 8, b.r() - a.x + 20, a.h + 16)
    }

    fn capture_press(&mut self, x: i32, y: i32) {
        if self.cap_bar && self.capture_bar_rect().contains(x, y) {
            if let Some(&(_, id)) = self.capture_toolbar().iter().find(|(r, _)| r.contains(x, y)) {
                match id {
                    0 => self.overlay = Overlay::None,
                    1 => self.cap_mode = CapMode::Full,
                    2 => self.cap_mode = CapMode::Window,
                    3 => self.cap_mode = CapMode::Area,
                    4 => self.cap_mode = CapMode::RecFull,
                    5 => self.cap_mode = CapMode::RecArea,
                    6 => {}
                    _ => self.capture_commit(),
                }
            }
            return;
        }
        match self.cap_mode {
            CapMode::Window => {
                if let Some(i) = self.win_at(x, y) {
                    let f = self.wins[i].frame;
                    self.capture_now(f, false);
                }
            }
            CapMode::Full | CapMode::RecFull => {
                if !self.cap_bar {
                    self.capture_commit();
                }
            }
            _ => {
                self.cap_drag = Some((x, y));
                self.cap_sel = Some(Rect::new(x, y, 0, 0));
            }
        }
    }

    fn capture_commit(&mut self) {
        let full = Rect::new(0, 0, self.w, self.h);
        match self.cap_mode {
            CapMode::Full => self.capture_now(full, false),
            CapMode::RecFull => self.capture_now(full, true),
            CapMode::Area => self.capture_now(self.cap_sel.unwrap_or(full), false),
            CapMode::RecArea => self.capture_now(self.cap_sel.unwrap_or(full), true),
            CapMode::Window => {
                if let Some(i) = self.top_index() {
                    let f = self.wins[i].frame;
                    self.capture_now(f, false);
                }
            }
        }
    }

    fn capture_key(&mut self, k: Key) {
        match k {
            Key::Esc => self.overlay = Overlay::None,
            // Spazio: dalla selezione alla finestra e ritorno (Mac).
            Key::Char(' ') => self.cap_mode = if self.cap_mode == CapMode::Window { CapMode::Area } else { CapMode::Window },
            Key::Enter => self.capture_commit(),
            _ => {}
        }
        self.scene_ok = false;
    }

    pub fn now_min(&self) -> u32 {
        crate::fs::mins_of(self.time.day, self.time.month - 1, self.time.year, self.time.hour, self.time.min)
    }

    fn stamp(&self) -> String {
        let t = self.time;
        format!("{}-{:02}-{:02} alle {:02}.{:02}.{:02}", t.year, t.month, t.day, t.hour, t.min, t.sec)
    }

    /// Dopo il disegno della scena: salva l'istantanea in attesa e i fotogrammi della registrazione.
    fn capture_from_scene(&mut self, px: &[u32], passo: usize) {
        let s = self.scale;
        let dev = |r: Rect| Rect::new(r.x * s / 256, r.y * s / 256, r.w * s / 256, r.h * s / 256);
        if let Some((r, record)) = self.pending_cap.take() {
            let d = dev(r).intersect(&Rect::new(0, 0, self.dw, self.dh));
            if d.is_empty() {
                return;
            }
            if record {
                self.rec = Some(Recording { area: d, frames: Vec::new(), last: 0, t0: self.now });
                self.notify(AppKind::Music, "Registrazione dello schermo", "Fai clic sul pulsante rosso nella barra per fermarla");
            } else {
                let b = crop(px, passo, d, 0);
                self.fs.captures.push(b);
                let cap = self.fs.captures.len() as u32;
                let name = format!("Istantanea {}.png", self.stamp());
                let name = self.fs.free_name(self.fs.desktop, &name);
                let desk = self.fs.desktop;
                let now = self.now_min();
                let f = self.fs.add(desk, &name, Kind::Image { scene: crate::art::Scene::Mountains, seed: 0, w: d.w as u32, h: d.h as u32, cap }, (d.w * d.h * 3) as u64 / 2, now);
                self.cap_thumb = Some((f, self.now));
                self.cap_flash = Some(self.now);
                self.scene_ok = false;
            }
        }
        // Registrazione: un fotogramma ogni 200 ms, largo al massimo 640 px.
        let due = self.rec.as_ref().map_or(false, |r| self.now.wrapping_sub(r.last) >= 200 && r.frames.len() < 600);
        if due {
            let area = self.rec.as_ref().unwrap().area;
            let b = crop(px, passo, area, 640);
            let r = self.rec.as_mut().unwrap();
            r.frames.push(b);
            r.last = self.now;
        }
    }

    pub fn stop_recording(&mut self) {
        let Some(rec) = self.rec.take() else { return };
        if rec.frames.is_empty() {
            return;
        }
        let first = self.fs.captures.len() as u32 + 1;
        let n = rec.frames.len() as u32;
        let (w, h) = (rec.frames[0].w, rec.frames[0].h);
        self.fs.captures.extend(rec.frames);
        let name = format!("Registrazione schermo {}.avi", self.stamp());
        let name = self.fs.free_name(self.fs.desktop, &name);
        let desk = self.fs.desktop;
        let now = self.now_min();
        let secs = (n / 5).max(1);
        let f = self.fs.add(desk, &name, Kind::Video { scene: crate::art::Scene::City, seed: 0, secs, cap: first, frames: n }, (w * h) as u64 * n as u64 / 10, now);
        self.cap_thumb = Some((f, self.now));
        self.scene_ok = false;
    }

    /// Pulsante rosso di stop nella barra durante la registrazione.
    pub fn rec_button(&self) -> Rect {
        let bh = self.th.bar_h;
        let x = if self.cfg.clock_center { (self.w / 2) - 120 } else { self.w / 2 };
        Rect::new(x - bh, 0, bh, bh)
    }

    fn cap_thumb_rect(&self) -> Rect {
        let w = (self.w / 7).clamp(80, 220);
        let h = w * 2 / 3;
        Rect::new(self.w - w - 20, self.h - h - 20 - if matches!(self.cfg.dock, DockPos::Floating | DockPos::Bottom | DockPos::Horizon) { self.cfg.dock_size + 24 } else { 0 }, w, h)
    }

    /// Numeri accanto al mirino dell'istantanea: un cartellino d'inchiostro, si legge su ogni sfondo.
    fn misura(&self, p: &mut Painter, x: i32, y: i32, s: &str) {
        let (fs, w) = (self.th.fs_small, p.text_w(self.th.fs_small, s) + 16);
        let r = Rect::new(x.min(self.w - w - 4), y.min(self.h - fs - 12), w, fs + 8);
        p.rrect(r, r.h / 2, self.th.text);
        p.text_center(r, fs, s, self.th.window, Weight::Regular);
    }

    fn paint_capture(&mut self, p: &mut Painter) {
        let th = self.th;
        let full = Rect::new(0, 0, self.w, self.h);
        match self.cap_mode {
            CapMode::Window => {
                p.fill(full, rgba(0, 40));
                if let Some(i) = self.win_at(self.mx, self.my) {
                    let f = self.wins[i].frame;
                    p.rrect(f, self.win_rad(), rgba(0x4C9AFF, 90));
                }
            }
            CapMode::Area | CapMode::RecArea => {
                match self.cap_sel.filter(|r| r.w > 0) {
                    Some(r) => {
                        // Scurisce fuori dalla selezione.
                        p.fill(Rect::new(0, 0, self.w, r.y), rgba(0, 90));
                        p.fill(Rect::new(0, r.b(), self.w, self.h - r.b()), rgba(0, 90));
                        p.fill(Rect::new(0, r.y, r.x, r.h), rgba(0, 90));
                        p.fill(Rect::new(r.r(), r.y, self.w - r.r(), r.h), rgba(0, 90));
                        p.stroke(r, 0, 1, rgb(0xFFFFFF));
                        let s = format!("{} × {}", r.w * self.scale / 256, r.h * self.scale / 256);
                        self.misura(p, r.r() + 6, r.b() + 6, &s);
                    }
                    None => p.fill(full, rgba(0, 30)),
                }
                if !self.cap_bar {
                    // Le coordinate accanto al mirino (Mac).
                    let s = format!("{}  {}", self.mx * self.scale / 256, self.my * self.scale / 256);
                    self.misura(p, self.mx + 14, self.my + 12, &s);
                }
            }
            _ => p.fill(full, rgba(0, 30)),
        }
        if self.cap_bar {
            let br = self.capture_bar_rect();
            self.panel(p, br, 12);
            let syms = [Sym::Close, Sym::Display, Sym::Window, Sym::Crop, Sym::Film, Sym::Slideshow, Sym::ChevronDown];
            for (r, id) in self.capture_toolbar() {
                if id == 10 {
                    let rec = matches!(self.cap_mode, CapMode::RecFull | CapMode::RecArea);
                    ui::button(p, r, if rec { "Registra" } else { "Cattura" }, true, &th);
                    continue;
                }
                let on = match id {
                    1 => self.cap_mode == CapMode::Full,
                    2 => self.cap_mode == CapMode::Window,
                    3 => self.cap_mode == CapMode::Area,
                    4 => self.cap_mode == CapMode::RecFull,
                    5 => self.cap_mode == CapMode::RecArea,
                    _ => false,
                };
                if on {
                    p.rrect(r, 6, th.sel_soft);
                }
                draw_sym(p, &mut self.icons, syms[id as usize], r.inset(7), th.text);
                if id == 4 || id == 5 {
                    p.circle(r.r() - 6, r.b() - 6, 3, th.seal);
                }
            }
        }
    }

    /// Lampo dopo lo scatto, miniatura in basso a destra e pulsante di stop della registrazione.
    fn paint_capture_feedback(&mut self, p: &mut Painter) {
        let th = self.th;
        if let Some(t0) = self.cap_flash {
            let a = 255 - (self.now.wrapping_sub(t0).min(400) * 255 / 400);
            p.fill(Rect::new(0, 0, self.w, self.h), rgba(0xFFFFFF, (a / 2) as u8));
        }
        if let Some((f, _)) = self.cap_thumb {
            if self.fs.exists(f) {
                let r = self.cap_thumb_rect();
                let d = p.dev(r);
                let b = self.thumbs.get(&self.fs, f, d.w, d.h).clone();
                p.shadow(r, 6, 14, 4, rgba(0, 120));
                p.rrect(r.inset(-3), 8, rgb(0xFFFFFF));
                p.image(&b, r, 5);
            }
        }
        if self.rec.is_some() && self.bar_visible() && self.acceso().is_empty() {
            // Sensore acceso: il terracotta dell'attenzione.
            let r = self.rec_button();
            p.circle(r.cx(), r.cy(), r.h / 2 - 3, th.seal);
            p.rrect(r.centered(r.h / 3, r.h / 3), 2, rgb(0xFFFFFF));
        }
    }

    // ------------------------------------------------------------------ scorciatoie Mac

    fn hide_app(&mut self, a: AppKind) {
        for w in self.wins.iter_mut().filter(|w| w.app.kind() == a) {
            w.min = true;
        }
        self.scene_ok = false;
    }

    fn hide_others(&mut self) {
        let a = self.active_app();
        for w in self.wins.iter_mut().filter(|w| Some(w.app.kind()) != a) {
            w.min = true;
        }
        self.scene_ok = false;
    }

    /// Cmd+<: passa alla prossima finestra della stessa app.
    fn cycle_app_windows(&mut self) {
        let Some(i) = self.top_index() else { return };
        let a = self.wins[i].app.kind();
        if let Some(j) = self.wins.iter().position(|w| w.app.kind() == a && w.space == self.space && !w.min) {
            if j != i {
                self.raise(j);
            }
        }
    }

    /// Cmd+Alt+Esc: elenco delle app con «Uscita forzata».
    fn force_quit_menu(&mut self) {
        let apps = self.switch_apps();
        if apps.is_empty() {
            return;
        }
        let mut v: Vec<MenuItem> = vec![MenuItem::new("Uscita forzata dalle applicazioni", "", 0).enabled(false)];
        for (i, a) in apps.iter().enumerate().take(19) {
            v.push(MenuItem::new(a.name(), "", 980 + i as u16));
        }
        self.open_context(v, self.w / 2 - 120, self.h / 3, None);
    }
}

/// Separa la sezione `[utenti]` dal testo del Server: (utenti, resto).
fn split_users(t: &str) -> (Option<&str>, String) {
    let Some(i) = t.find("[utenti]\n") else { return (None, t.into()) };
    let body = &t[i + 9..];
    let end = if body.starts_with('[') { 0 } else { body.find("\n[").map_or(body.len(), |j| j + 1) };
    (Some(&body[..end]), format!("{}{}", &t[..i], &body[end..]))
}
