//! La scrivania: barra dei menu globale (q027), dock fluttuante con ingrandimento (q032, q034),
//! finestre con semafori a sinistra (q005, q006), tiling ai bordi (q025), scrivanie virtuali e
//! Mission Control, Spotlight (Cmd+Spazio, q043), Cmd+Tab (q026), Centro di controllo (q042),
//! centro notifiche da destra (q039), Launchpad (q037), schermata di blocco (q101).
use crate::app::*;
use crate::apps;
use crate::celle::{Celle, CH, CW};
use crate::config::{Bar, Clock, Config, DockHide, DockPos, Forma, Ingressi, Launch, Switcher, TitleAlign, ButtonStyle, Wallpaper};
use crate::fs::{Fs, Id, Kind, MONTHS_LONG};
use crate::geom::*;
use crate::icons::{draw_app, draw_logo, draw_sym, draw_tonda, AppIcon, Icons, Sym};
use crate::input::{Event, Key, Mods};
use crate::paint::{Bitmap, Painter};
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

mod aiuto;
mod menu_tasti;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AnimKind {
    Open,
    Close,
    Minimize,
    Restore,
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
    /// Fascicolo del foglio (0 = da solo): si vede solo quello davanti, gli altri sono posati.
    pub stack: u32,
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
    Launchpad,
    Spotlight,
    Control,
    Notifications,
    Mission,
    Switcher,
    Menu(usize),
    Context,
    Lock,
    /// Menu delle applicazioni a categorie (KDE Kickoff).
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
    /// Scelta col puntatore nel campo di testo premuto in (x, y); `id` 0 = un campo del sistema.
    Campo { id: u32, x: i32, y: i32 },
    /// Cursore delle Regolazioni; `true` se preso sul pomello (un clic lì spegne il suono).
    Slider(u8, bool),
    Mission { id: u32, x: i32, y: i32 },
    Icon { id: Id, x: i32, y: i32 },
    /// Elemento del Launchpad trascinato: (cartella aperta, indice).
    Lp { folder: Option<usize>, i: usize, x: i32, y: i32, moving: bool },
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
        self.app.campi().into_iter().find(|c| c.sotto(x, y))
    }
}

/// Un passo del diario della scrivania, con quel che serve per tornare indietro.
#[derive(Clone, Copy, Debug)]
enum Passo {
    Cestino(Id),
    Nuovo(Id),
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
pub const BARRA_VERBO: u16 = 3000;
pub const BARRA_SOTTO: u16 = 3010;
/// Fissa o libera la scheda del foglio (menu del titolo, solo nei fascicoli).
pub const FISSA: u16 = 3020;
const FISSA_BIT: i32 = 1 << 29;
pub const COPIA_PERCORSO: u16 = 914;
pub const PROPRIETA: u16 = 917;
pub const SFONDO: u16 = 907;
pub const COMPRIMI: u16 = 909;
pub const ESTRAI: u16 = 915;

/// Lato della tessera dell'app in una riga alta `h` della lista accanto (0 a celle: niente tessera).
fn tessera_accanto(h: i32) -> i32 {
    if h >= 20 { (h - 8).min(28) } else { 0 }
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
    [all.inset_xy(-2, 0), st[0].inset_xy(-6, 0), st[1..].iter().fold(st[1], |u, r| u.union(r)).inset_xy(-2, 0)]
}

/// Quel che c'è sotto i quattro angoli del foglio `f` (pixel del dispositivo, dentro il ritaglio).
/// Quel che sta sotto `r` è chiaro? Luce media (un pixel ogni 4): sopra 124 su 255 il segno scuro
/// contrasta più di quello chiaro.
fn chiaro_sotto(p: &Painter, r: Rect) -> bool {
    let d = p.dev(r).intersect(&p.clip_dev());
    let (mut s, mut n) = (0u32, 0u32);
    for y in (d.y..d.b()).step_by(4) {
        for x in (d.x..d.r()).step_by(4) {
            let c = p.buf[y as usize * p.stride + x as usize];
            s += ((c >> 16 & 255) * 54 + (c >> 8 & 255) * 183 + (c & 255) * 19) >> 8;
            n += 1;
        }
    }
    n > 0 && s / n > 124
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

fn sotto_angoli(p: &Painter, f: Rect, rad: i32) -> Vec<(Rect, Vec<u32>)> {
    let d = p.dev(f);
    let k = p.d(rad).min(d.w / 2).min(d.h / 2).max(0);
    [(d.x, d.y), (d.r() - k, d.y), (d.x, d.b() - k), (d.r() - k, d.b() - k)].into_iter().map(|(x, y)| grab(p, Rect::new(x, y, k, k))).collect()
}

/// Fuori dal raggio torna quel che c'era sotto (`sotto_angoli`): esatto anche sopra altri fogli,
/// con l'alone del foglio intorno all'angolo.
fn angoli(p: &mut Painter, f: Rect, rad: i32, sotto: &[(Rect, Vec<u32>)]) {
    let d = p.dev(f);
    let k = p.d(rad).min(d.w / 2).min(d.h / 2).max(0);
    for (q, px) in sotto {
        for (j, (x, y)) in (q.y..q.b()).flat_map(|y| (q.x..q.r()).map(move |x| (x, y))).enumerate() {
            let a = 255 - Painter::rr_cov(x, y, &d, k);
            if a > 0 {
                let o = y as usize * p.stride + x as usize;
                p.buf[o] = mix(p.buf[o], px[j], a);
            }
        }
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
fn vicino(rs: &[Rect], from: usize, k: Key) -> Option<usize> {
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
    matches!(k, AppKind::Pkg(_) | AppKind::Settings | AppKind::Calculator | AppKind::About | AppKind::Photos | AppKind::Music | AppKind::Disks)
        // Anteprima: isolata solo per le immagini (i documenti restano all'Anteprima interna).
        || apps::iso::ready() && apps::iso::PROGS.iter().any(|p| p.kind == k && k != AppKind::Preview)
}

/// Copia dei pixel del dispositivo in `r` (ritagliato allo schermo disegnabile).
fn grab(p: &Painter, r: Rect) -> (Rect, Vec<u32>) {
    let r = r.intersect(&p.clip_dev());
    let mut v = Vec::with_capacity((r.w.max(0) * r.h.max(0)) as usize);
    for y in r.y..r.b() {
        let o = y as usize * p.stride;
        v.extend_from_slice(&p.buf[o + r.x as usize..o + r.r() as usize]);
    }
    (r, v)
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

pub struct Desk {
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
    pub thumbs: Thumbs,
    pub media: Media,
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
    /// Griglia delle app con cartelle (Launchpad).
    /// Avviato dalla chiavetta live: nel lanciatore compare «Installa HaikuOS».
    pub live: bool,
    pub lp: Vec<LpItem>,
    pub lp_open: Option<usize>,
    lp_rename: Option<ui::TextField>,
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
    pub ql: Option<Id>,
    pub notifs: Vec<Notif>,
    toasts: Vec<(Notif, u32)>,
    /// Ultimo foglio chiuso, da riaprire per 8 s («Foglio chiuso · Annulla»).
    closed: Option<(Win, u32)>,
    menu_items: Vec<MenuItem>,
    menu_at: (i32, i32),
    /// Lista più alta dello schermo (PSP, terminale): quanto è scorsa, in punti.
    menu_top: i32,
    menu_owner: Option<u32>,
    /// Schermata di sistema (Ctrl+Alt+Canc): il menu sopra un velo di carta.
    menu_veil: bool,
    /// Isola dell'app allungata con le sezioni dei menu (Ivan 20/12/2026, «A · si allunga»).
    isola: bool,
    /// Isola dell'app com'era all'ultimo disegno e da quando: le sezioni escono in 200 ms.
    isola_vista: bool,
    isola_t0: u32,
    /// Isola dello stato allungata coi segni accesi dietro la freccia (Ivan 21/12/2026).
    stato_lungo: bool,
    /// Regolazioni: il cerchio scelto coi tasti (0 = nessuno) e il volume prima del muto.
    cfoc: u8,
    muto: i32,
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
    right: bool,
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
    admin_sel: usize,
    /// Conferma appena data: vale per l'app in attesa.
    admin_pass: bool,
    lock_msg: &'static str,
    // Centro di controllo
    pub wifi: bool,
    pub bt: bool,
    pub focus_mode: bool,
    pub airplane: bool,
    pub brightness: i32,
    snap_preview: Option<Rect>,
    desk_sel: Option<Id>,
    wall: Option<(i32, i32, i32, Bitmap)>,
    wall_gen: Option<WallGen>,
    walls_made: u32,
    scene: Vec<u32>,
    scene_ok: bool,
    /// Zona da ridisegnare (pixel del dispositivo) con la scena ancora valida altrove.
    dirty: Rect,
    cursor_drawn: Rect,
    /// Freccia nascosta dall'ultimo tasto finché il mouse non si muove (solo davanti a un'app spoglia).
    ptr_hide: bool,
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
    /// Avvisi a tempo delle app (`Req::Alarms`): app, secondi di qui dal 2000, testo; righe
    /// `avviso` dei tavoli.
    pub alarms: Vec<(AppKind, u32, String)>,
    /// App predefinite della persona (estensione, app), righe `apri` dei tavoli.
    pub predefinite: Vec<(String, AppKind)>,
    /// Verbi (app, id) tolti dalla barra del titolo dalla persona, righe `barra` dei tavoli.
    pub nascosti: Vec<(AppKind, u16)>,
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
            silence: $s.focus_mode,
            notifs: $s.notifs.len(),
            clip: &mut $s.clip,
            file_clip: &mut $s.file_clip,
            memo: &mut $s.memo,
            mouse: ($s.mx, $s.my),
            now_ms: $s.now,
            now_min: crate::fs::mins_of($s.time.day, $s.time.month - 1, $s.time.year, $s.time.hour, $s.time.min),
            screen: ($s.w, $s.h),
            has_password: $s.acc.user($s.uid).is_some_and(|u| u.has_password()),
            user: $s.acc.user($s.uid).map_or(("utente", false), |u| (u.name.as_str(), u.admin)),
            salt: $s.salt,
            time: $s.time,
        }
    };
}

// Dopo `ctx!`, che usa.
mod fogli;

/// Curva di movimento: uscita morbida, con leggero rimbalzo se la molla è attiva (q090). 0..=1024.
fn ease(t: i32, spring: bool) -> i32 {
    let t = t.clamp(0, 1024);
    let u = 1024 - t;
    let out = 1024 - u * u / 1024 * u / 1024;
    if spring {
        out + sin1024(t / 2) * (1024 - t) / 1024 * 70 / 1024
    } else {
        out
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
            thumbs: Thumbs::default(),
            media: Media { volume: 650, ..Media::default() },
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
            tm_dentro: false,
            corner_armed: false,
            expose: None,
            last_click: (0, 0, 0, 0),
            drag: Drag::None,
            pinned: vec![AppKind::Files, AppKind::Browser, AppKind::Documents, AppKind::Music],
            bounce: Vec::new(),
            mru: Vec::new(),
            switch_sel: 0,
            launcher_cat: 0,
            external: None,
            live: false,
            lp: ALL_APPS.iter().copied().chain(core::iter::once(AppKind::About)).chain(core::iter::once(AppKind::Fonts)).map(LpItem::App).collect(),
            lp_open: None,
            lp_rename: None,
            cap_mode: CapMode::Area,
            cap_bar: false,
            cap_sel: None,
            cap_drag: None,
            pending_cap: None,
            rec: None,
            cap_thumb: None,
            full_hint: None,
            cap_flash: None,
            ql: None,
            notifs: Vec::new(),
            toasts: Vec::new(),
            closed: None,
            menu_items: Vec::new(),
            menu_at: (0, 0),
            menu_top: 0,
            menu_owner: None,
            menu_veil: false,
            isola: false,
            isola_vista: false,
            isola_t0: 0,
            stato_lungo: false,
            cfoc: 0,
            muto: 0,
            ksel: 0,
            dock_foc: 0,
            bar_out: false,
            basso_out: false,
            anteprima: None,
            nomi_w: Vec::new(),
            menu_row: false,
            aiuto: Default::default(),
            fogli: Default::default(),
            right: false,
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
            battery: None,
            reset_pw: None,
            recovery: String::new(),
            admin_until: None,
            admin_for: None,
            unlock_for: None,
            admin_sel: 0,
            admin_pass: false,
            lock_msg: "",
            wifi: true,
            bt: true,
            focus_mode: false,
            airplane: false,
            brightness: 1000,
            snap_preview: None,
            desk_sel: None,
            wall: None,
            wall_gen: None,
            walls_made: 0,
            scene: Vec::new(),
            scene_ok: false,
            dirty: Rect::new(0, 0, 0, 0),
            cursor_drawn: Rect::default(),
            ptr_hide: false,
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
            alarms: Vec::new(),
            predefinite: Vec::new(),
            nascosti: Vec::new(),
            sotto_app: Vec::new(),
            sfondo: None,
            del_menu: None,
            file_clip: (Vec::new(), false),
            accanto: None,
            cart: Vec::new(),
            frame_ms: 0,
            forma: Forma::scegli(w, Ingressi::default()),
            ingressi: Ingressi::default(),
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
        if min_changed {
            self.scene_ok = false;
        } else if matches!(self.cfg.clock, Clock::Seconds) {
            // Solo i secondi: si ridisegna la barra, non lo schermo intero.
            self.damage(Rect::new(0, 0, self.w, self.th.bar_h));
        }
    }

    pub fn restyle(&mut self) {
        let dock = self.cfg.dock_size;
        self.th = Theme::new(&self.cfg, self.time.hour as u8, self.h);
        self.icons.set_dark(self.th.dark);
        if self.ingressi.tocco {
            self.th.tocco();
        }
        if self.ingressi.celle {
            self.th.celle();
        } else if self.ingressi.tasti {
            self.th.tasti();
        }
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

    pub fn invalidate(&mut self) {
        self.scene_ok = false;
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
        if self.overlay == Overlay::Lock || self.bare_top() || self.lineetta() {
            return false;
        }
        match self.cfg.dock_hide {
            DockHide::Never => true,
            DockHide::Fullscreen => !self.fullscreen_active() || self.near_dock_edge(),
            DockHide::Auto => self.near_dock_edge() || matches!(self.overlay, Overlay::Launchpad),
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
            AppKind::Preview if apps::iso::preview_for(fs, file) => Box::new(apps::iso::Iso::with_file(12, file)),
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
            AppKind::Studio | AppKind::Setup | AppKind::About => Box::new(apps::about::About::new()),
            AppKind::Proprieta => Box::new(apps::proprieta::Proprieta::new(file.unwrap_or(fs.home))),
            AppKind::Fonts => Box::new(apps::fonts_view::FontsView::new()),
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
            AppKind::Camera => Box::new(apps::camera::Camera::new()),
            AppKind::Passwords => Box::new(apps::passwords::Passwords::new(file)),
            AppKind::Notes => Box::new(apps::appunti::Appunti::new(fs, file)),
            AppKind::Base => Box::new(apps::gestionale::Gestionale::new(fs, file)),
            AppKind::Officina => Box::new(apps::gestionale::Gestionale::officina(fs, file)),
            AppKind::Server => Box::new(apps::server::Server::new()),
            AppKind::Installer => Box::new(apps::installer::Installer::new(fs, file)),
            AppKind::Pkg(n) => Box::new(apps::iso::Iso::pacchetto(n, fs)),
        }
    }

    /// Apre una finestra di `k` (con un file, se dato). Ritorna l'id.
    /// App a schermo intero chiesta dall'utente (dock, Attività, ricerca): la esegue il kernel,
    /// poi la scrivania riprende e si ridisegna.
    pub fn take_external(&mut self) -> Option<AppKind> {
        let k = self.external.take();
        if k.is_some() {
            self.scene_ok = false;
        }
        k
    }

    pub fn open(&mut self, k: AppKind, file: Option<Id>) -> u32 {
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
        if matches!(k, AppKind::Studio | AppKind::Setup) || (k == AppKind::Disks && !cfg!(feature = "disks")) {
            self.external = Some(k);
            return 0;
        }
        // Le Proprietà guardano il file, non lo aprono: niente recenti, e non sono il suo foglio.
        let prop = k == AppKind::Proprieta;
        if let Some(f) = file.filter(|_| !prop) {
            self.fs.touch_recent(f);
        }
        // Anteprima isolata (immagini): una finestra sola, il file nuovo le arriva con `give`.
        if k == AppKind::Preview && apps::iso::preview_for(&self.fs, file) {
            if let Some(i) = self.wins.iter().position(|w| w.app.kind() == k && w.app.is_iso()) {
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
        let mut app = Self::make_app(k, file, &self.fs);
        if k == AppKind::Server {
            app.restore(&format!("[utenti]\n{}{}", self.acc.encode(), self.server_saved));
        }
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
        self.wins.push(Win { id, app, frame, space: self.space, min: false, fissa: false, full: false, saved, home_space: None, file: file.filter(|_| !prop), doc: None, stack: 0, head: Vec::new(), zone: Rect::default(), lead: Rect::default(), unica: None, cerca: false, sopra: false, stato: (crate::app::Stato::Nessuno, 0), anim });
        self.mru.push(id);
        self.autosave(id);
        if self.cfg.launch == Launch::Bounce && !self.running_before(k, id) {
            self.bounce.push((k, self.now));
        }
        self.scene_ok = false;
        id
    }

    fn running_before(&self, k: AppKind, id: u32) -> bool {
        self.wins.iter().any(|w| w.app.kind() == k && w.id != id)
    }

    /// Apre un file con l'app giusta.
    pub fn open_file(&mut self, f: Id) {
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
        let f = if crate::archivi::zip(&self.fs, f) { self.estrai(f) } else { Some(f) };
        if let Some(f) = f.filter(|&f| self.fs.exists(f)) {
            let k = self.app_per(f);
            self.open(k, Some(f));
        }
    }

    /// Estrae l'archivio `f` accanto a sé (Ctrl+Z lo toglie); se non si legge lo dice.
    fn estrai(&mut self, f: Id) -> Option<Id> {
        let now = self.now_min();
        let n = crate::archivi::estrai(&mut self.fs, f, now);
        match n {
            Some(n) => self.segna(Passo::Nuovo(n), "Estrai qui"),
            None => self.notify(AppKind::Files, "Archivio illeggibile", &self.fs.node(f).name.clone()),
        }
        n
    }

    /// Le app che sanno aprire `f`, la predefinita per prima: quella scelta dalla persona per la sua
    /// estensione (se la sa aprire), se no quella del sistema.
    pub fn apps_per(&self, f: Id) -> Vec<AppKind> {
        if let Some(n) = crate::pacchetti::di(&self.fs, f) {
            return vec![AppKind::Pkg(n)];
        }
        let n = self.fs.node(f);
        let mut v = apps_for_file(&n.kind, &n.name);
        let e = estensione(&n.name);
        if let Some(i) = self.predefinite.iter().find(|p| p.0 == e).and_then(|p| v.iter().position(|&a| a == p.1)) {
            let a = v.remove(i);
            v.insert(0, a);
        }
        v
    }

    pub fn app_per(&self, f: Id) -> AppKind {
        let n = self.fs.node(f);
        crate::pacchetti::di(&self.fs, f).map_or_else(|| app_predefinita(&n.kind, &n.name, &self.predefinite), AppKind::Pkg)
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
        v.push(if crate::archivi::zip(&self.fs, f) { MenuItem::new("Estrai qui", "", ESTRAI) } else { MenuItem::new("Comprimi", "", COMPRIMI) }.sym(Sym::Archivio));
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
            COMPRIMI => {
                if let Some(n) = crate::archivi::comprimi(&mut self.fs, &[f], now) {
                    self.segna(Passo::Nuovo(n), "Comprimi");
                    self.desk_sel = Some(n);
                }
            }
            ESTRAI => self.desk_sel = self.estrai(f).or(self.desk_sel),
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
            let (ax, ay) = a.dal;
            let ex = if r.x >= ax { r.x } else { r.r() };
            let lato = |(px, py): (i32, i32), (qx, qy): (i32, i32)| ((qx - px) as i64 * (y - py) as i64 - (qy - py) as i64 * (x - px) as i64).signum();
            let s = [lato((ax, ay), (ex, r.y)), lato((ex, r.y), (ex, r.b())), lato((ex, r.b()), (ax, ay))];
            if !(s.iter().all(|&v| v >= 0) || s.iter().all(|&v| v <= 0)) || (x, y) == (ax, ay) {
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

    pub fn close(&mut self, id: u32) {
        self.seal_on_close(id);
        self.unstack(id);
        if let Some(i) = self.index(id) {
            if self.cfg.anim_ms > 0 {
                self.wins[i].anim = Some(WinAnim { kind: AnimKind::Close, t0: self.now, icon: Rect::default() });
            } else {
                self.closed = Some((self.wins.remove(i), self.now));
            }
            self.mru.retain(|&x| x != id);
            self.scene_ok = false;
        }
    }

    /// Termina: chiude subito il foglio, senza animazione e senza «Annulla».
    pub fn terminate(&mut self, id: u32) {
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
        let mut v = vec![MenuItem::new("Sistema", "Ctrl Alt Canc", 0).enabled(false), MenuItem::new("Blocca schermo", "Super L", 3).sym(Sym::Lock), MenuItem::new("Cambia persona", "", 6).sym(Sym::User), MenuItem::sep()];
        for (k, w) in self.wins.iter().enumerate().take(10) {
            v.push(MenuItem::new(&format!("{} «{}»", crate::lang::tr("Termina"), w.app.title(&self.fs)), "", 970 + k as u16).sym(Sym::Close));
        }
        v.push(MenuItem::sep());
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
    pub fn carica_app(&mut self, id: &str, b: &[u8], cestino: bool) -> bool {
        let ok = crate::pacchetti::carica(&mut self.fs, id, b, cestino);
        if let (true, Some(a)) = (ok && !cestino, self.fs.installate.last()) {
            self.lp.push(LpItem::App(AppKind::Pkg(a.n)));
        }
        ok
    }

    /// Applicazioni o Cestino cambiati: lanciatore, Orizzonte e finestre seguono (`pacchetti`).
    fn segui_app(&mut self) {
        use crate::pacchetti::Cambio;
        self.fs.sola_lettura = !self.acc.user(self.uid).is_some_and(|u| u.admin);
        if self.fs.gen == self.app_gen {
            return;
        }
        for c in crate::pacchetti::sync(&mut self.fs) {
            match c {
                Cambio::Messa(n) => {
                    let k = AppKind::Pkg(n);
                    self.icons.scorda();
                    if !self.lp.iter().any(|i| matches!(i, LpItem::App(a) if *a == k) || matches!(i, LpItem::Folder { apps, .. } if apps.contains(&k))) {
                        self.lp.push(LpItem::App(k));
                    }
                }
                Cambio::Tolta(n) => {
                    let k = AppKind::Pkg(n);
                    if crate::pacchetti::file_di(&self.fs, n).is_none() {
                        // Chiusa subito, anche se era fra i fogli che si possono riaprire.
                        for id in self.wins.iter().filter(|w| w.app.kind() == k).map(|w| w.id).collect::<Vec<_>>() {
                            self.terminate(id);
                        }
                        self.closed.take_if(|c| c.0.app.kind() == k);
                        self.pinned.retain(|a| *a != k);
                        self.lp.retain_mut(|i| match i {
                            LpItem::App(a) => *a != k,
                            LpItem::Folder { apps, .. } => {
                                apps.retain(|a| *a != k);
                                !apps.is_empty()
                            }
                        });
                    }
                }
                Cambio::NonSalvata(n) => self.notify(AppKind::Installer, crate::pacchetti::nome(n), "Resta solo finché il computer è acceso: il disco non l'ha salvata."),
            }
            self.scene_ok = false;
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
        if let Some(i) = self.index(id) {
            let full_space = self.cfg.full_space;
            // Con le isole sempre visibili il foglio comincia sotto la barra (i comandi sono lì).
            let top = if self.menu_alto() && self.cfg.barra_full && self.cfg.bar != Bar::TopAuto && !self.wins[i].app.bare() { self.th.bar_h } else { 0 };
            let full = Rect::new(0, top, self.w, self.h - top);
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
            self.full_hint = (self.wins[i].full && !self.bare(i) && !self.forma.fissa()).then_some(self.now);
            if self.forma.fissa() {
                self.fit_forma();
            }
            self.scene_ok = false;
        }
    }

    /// Zoom: riempie l'area utile o torna alla cornice salvata.
    pub fn zoom(&mut self, id: u32) {
        if self.forma.fissa() {
            return self.fit_forma();
        }
        let wk = self.work().inset(4);
        if let Some(i) = self.index(id) {
            let w = &mut self.wins[i];
            if let Some(s) = w.saved.take() {
                w.frame = s;
                w.full = false;
            } else {
                w.saved = Some(w.frame);
                w.frame = wk;
            }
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
            if w.saved.is_none() {
                w.saved = Some(w.frame);
            }
            w.frame = r;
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
            let path = match w.file.filter(|&f| self.fs.exists(f)) {
                Some(f) => self.fs.path(f),
                None => w.app.keep().map_or("-".into(), |k| format!("@{k}")),
            };
            // Posato e fascicolo nello stesso numero (chi legge solo «posato» vede fogli posati).
            t += &format!("foglio {} {} {} {} {} {} {} {}\n", w.home_space.unwrap_or(w.space), k, f.x, f.y, f.w, f.h, w.min as u32 | w.stack << 1 | if w.fissa { FISSA_BIT as u32 } else { 0 }, path);
        }
        let memo: String = self.memo.lines().map(|l| format!("memo {l}\n")).collect();
        let alarms: String = self.alarms.iter().filter_map(|a| Some(format!("avviso {} {} {}\n", ALL_APPS.iter().position(|&k| k == a.0)?, a.1, a.2))).collect();
        let apri: String = self.predefinite.iter().filter_map(|(e, a)| Some(format!("apri {e} {}\n", ALL_APPS.iter().position(|k| k == a)?))).collect();
        let sfondo = self.sfondo.filter(|&f| self.fs.exists(f)).map_or(String::new(), |f| format!("sfondo {}\n", self.fs.path(f)));
        let barra: String = self.nascosti.iter().filter_map(|(a, id)| Some(format!("barra {} {id}\n", ALL_APPS.iter().position(|k| k == a)?))).collect();
        let barra = barra + &self.sotto_app.iter().filter_map(|(a, n)| Some(format!("sotto {} {n}\n", ALL_APPS.iter().position(|k| k == a)?))).collect::<String>();
        t + &barra + &self.used_text() + &memo + &alarms + &apri + &sfondo + &self.cfg.text(&self.cfg_def)
    }

    /// Tavoli e scelte dell'utente che entra: prendono il posto della sessione di prima (vuoto = da capo).
    /// I fogli con un file sparito si saltano.
    pub fn load_tables(&mut self, text: &str) {
        let was = core::mem::replace(&mut self.cfg, self.cfg_def);
        self.cfg.read(text);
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
        self.sotto_app.clear();
        let sfondo = self.sfondo.take();
        self.spaces = self.cfg.spaces.max(1);
        self.space = 0;
        self.load_used(None);
        let mut back = 0;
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
            } else if let Some(r) = l.strip_prefix("usato ") {
                self.load_used(Some(r));
            } else if let Some(r) = l.strip_prefix("memo ") {
                self.memo += r;
                self.memo.push('\n');
            } else if let Some(r) = l.strip_prefix("sfondo ") {
                self.sfondo = self.fs.resolve(crate::fs::ROOT, r);
            } else if let Some((e, k)) = l.strip_prefix("apri ").and_then(|r| r.rsplit_once(' ')) {
                if let Some(&a) = k.parse::<usize>().ok().and_then(|k| ALL_APPS.get(k)) {
                    self.predefinita(e.into(), Some(a));
                }
            } else if let Some((k, n)) = l.strip_prefix("sotto ").and_then(|r| r.split_once(' ')) {
                if let (Some(&a), Ok(n)) = (k.parse::<usize>().ok().and_then(|k| ALL_APPS.get(k)), n.trim().parse::<u8>()) {
                    self.sotto_app.push((a, n.min(2)));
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
            } else if let Some(r) = l.strip_prefix("foglio ") {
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
                    self.fogli.stacks = self.fogli.stacks.max(self.wins[i].stack);
                    self.wins[i].anim = None;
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
        if !self.alarms.iter().any(|a| a.1 <= now) {
            return;
        }
        let (due, rest): (Vec<_>, Vec<_>) = core::mem::take(&mut self.alarms).into_iter().partition(|a| a.1 <= now);
        self.alarms = rest;
        for (app, _, s) in due.into_iter().filter(|a| now - a.1 < 600) {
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

    /// Dove pendono `n` cartellini: dalla barra, a destra sotto lo stato (sotto «Fotocamera accesa»).
    pub fn cartellini_rects(&self, n: usize) -> Vec<Rect> {
        let th = &self.th;
        let (w, h) = (th.fs * 11, th.fs_small * 3 / 2 + 6);
        let y = if self.bar_visible() { th.bar_h } else { 0 } + 4 + if crate::apps::camera::accesa() { h + 4 } else { 0 };
        (0..n as i32).map(|i| Rect::new(self.w - w - 6, y + i * (h + 4), w, h)).collect()
    }

    /// Il tempo che manca è cambiato: si ridisegnano solo i cartellini.
    fn rinfresca_cartellini(&mut self) {
        let c = self.cartellini();
        if c != self.cart {
            for r in self.cartellini_rects(c.len().max(self.cart.len())) {
                self.damage(r.inset(-2));
            }
            self.cart = c;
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
                let Some(i) = self.menu_rows().into_iter().find(|(r, _)| r.contains(mx, my)).map(|t| t.1) else { return tr("Menu").into() };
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
            Overlay::Launcher | Overlay::Spotlight => {
                let v = if self.overlay == Overlay::Launcher { self.indice_items() } else { self.search_results() };
                v.get(self.search_sel).map_or_else(|| tr("Indice").into(), |h| format!("{}. {}", h.1, h.2))
            }
            Overlay::Switcher => self.switch_apps().get(self.switch_sel).map_or(String::new(), |a| a.name().into()),
            Overlay::Lock => tr("Schermata di blocco. Invio per entrare").into(),
            Overlay::Admin => self.admin_testi().map(|t| tr(&t).to_string()).join(". "),
            Overlay::Control => {
                let on = |b: bool| tr(if b { "acceso" } else { "spento" });
                let t = match self.cfoc {
                    1 => format!("Wi-Fi, {}", on(self.wifi)),
                    2 => format!("Bluetooth, {}", on(self.bt)),
                    3 => format!("{}, {}", tr("Uso in aereo"), on(self.airplane)),
                    4 => format!("{}, {}", tr("Silenzio"), on(self.focus_mode)),
                    5 => format!("{}, {}", tr("Luce di sera"), on(self.th.dark)),
                    6 => format!("{}, {}", tr("Contrasto alto"), on(self.cfg.contrasto)),
                    7 => format!("{}, {}", tr("Lente"), on(self.lente > 4)),
                    8 => tr("Registra lo schermo").into(),
                    10 => format!("{} {}%", tr("Luminosità"), self.brightness / 10),
                    11 => format!("{} {}%", tr("Volume"), self.media.volume.clamp(0, 1000) / 10),
                    13 => tr("Brano precedente").into(),
                    14 => tr(if self.media.playing { "Pausa" } else { "Riproduci" }).into(),
                    15 => tr("Brano successivo").into(),
                    20 => tr("Impostazioni di sistema…").trim_end_matches('…').into(),
                    21 => tr("Blocca schermo").into(),
                    _ => String::new(),
                };
                if t.is_empty() { tr("Pannello rapido").into() } else { t }
            }
            Overlay::Notifications => match self.notif_rows().get(self.ksel.wrapping_sub(1)) {
                Some(&(a, _)) => self.notifs.iter().find(|n| n.app == a).map_or(String::new(), |n| format!("{}. {}. {}", a.name(), n.title, n.body)),
                None => format!("{}. {}", tr("Avvisi e calendario"), self.ritagli().join(". ")),
            },
            Overlay::Mission => match self.mission_layout().get(self.ksel.wrapping_sub(1)).and_then(|e| self.index(e.0)) {
                Some(i) => format!("{}, {}", self.wins[i].app.title(&self.fs), self.wins[i].app.kind().name()),
                None => format!("{}. {}", tr("Tavoli"), self.space_name(self.space)),
            },
            _ if self.dock_foc > 0 => match self.dock_layout().0.get(self.dock_foc - 1) {
                Some(&(it, _)) => format!("{}. {}", tr("Orizzonte"), self.dock_nome(it)),
                None => tr("Orizzonte").into(),
            },
            _ => match self.top_index() {
                Some(i) if self.wins[i].cerca => format!("{}: {}", tr("Cerca"), self.wins[i].app.cerca().map(|c| c.0.text).unwrap_or_default()),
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
            v.push(format!("{:02}:{:02} {}", m / 60, m % 60, what));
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
    }

    /// Ctrl+Z sulla scrivania: torna indietro di un passo del diario e lo dice con un biglietto.
    pub fn annulla_diario(&mut self) {
        let Some((p, l)) = self.diario.pop() else { return };
        match p {
            Passo::Cestino(f) if self.fs.exists(f) => self.fs.restore(f),
            Passo::Nuovo(f) if self.fs.exists(f) => {
                let _ = self.fs.trash_it(f);
            }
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

    pub fn notify(&mut self, app: AppKind, title: &str, body: &str) {
        // Lo stesso avviso di fila (un disco che non risponde a ogni salvataggio) si mostra una volta.
        if self.notifs.first().is_some_and(|o| o.app == app && o.title == title && o.body == body) {
            return;
        }
        let n = Notif { app, title: title.into(), body: body.into(), at: self.now };
        // Carta quieta (docs/carta-e-luce.md §4): le persone e le risposte ai gesti (File,
        // Impostazioni) subito con un biglietto; il resto aspetta l'appuntamento. Una raffica (3 in un
        // minuto) fa tacere la fonte per 2 minuti. Silenzio trattiene e non cancella mai.
        let subito = matches!(app, AppKind::Messages | AppKind::Mail | AppKind::Phone | AppKind::Calendar | AppKind::Files | AppKind::Settings);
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
        self.show_overlay(if self.cfg.launcher_menu { Overlay::Launcher } else { Overlay::Launchpad });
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
            self.held = 0; // visti: l'appuntamento non ha più niente da dire
        }
        if matches!(self.overlay, Overlay::Spotlight | Overlay::Launchpad | Overlay::Launcher | Overlay::Mission) {
            self.query.set("");
            self.search_sel = 0;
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
        self.scene_ok = false;
    }

    pub fn lock(&mut self) {
        self.save_all();
        self.overlay = Overlay::Lock;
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
        self.unlock_for.is_some_and(|k| k != AppKind::Installer || self.acc.user(self.uid).is_some_and(|u| u.admin))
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
        let (mine, inst) = (self.unlock_mia(), self.unlock_for == Some(AppKind::Installer));
        let uid = if mine { Some(self.uid) } else { admins.get(self.admin_sel).copied() };
        let name = uid.and_then(|u| self.acc.user(u)).map_or(String::new(), |u| u.name.clone());
        let what = if inst { "Un'app nuova entra in Applicazioni, per tutti." } else if mine { "Le foto nascoste si aprono con la tua password." } else if self.admin_for == Some(AppKind::Disks) { "Dischi può cancellare dati e partizioni." } else { "Server cambia utenti, condivisioni e servizi." };
        let altro = if admins.len() > 1 && !mine { " (Tab: altro amministratore)" } else { "" };
        [(if inst { "Installare l'app?" } else if mine { "Nascoste è chiusa" } else { "Serve un amministratore" }).into(), what.into(), format!("Password di {name}{altro}")]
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
        for (t, dy, fs, c, w) in [(titolo.as_str(), 50, th.fs, th.text, Weight::Bold), (what.as_str(), 78, th.fs_small, th.text2, Weight::Regular), (who.as_str(), 108, th.fs_small, th.text, Weight::Medium), (foot, 190, th.fs_small, if self.lock_msg.is_empty() { th.text3 } else { th.seal }, Weight::Regular)] {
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
        if !self.clip.is_empty() && self.tray.first() != Some(&self.clip) {
            let c = self.clip.clone();
            self.tray.retain(|t| *t != c);
            self.tray.insert(0, c);
            self.tray.truncate(8);
        }
        while !self.reqs.is_empty() {
            let r = self.reqs.remove(0);
            match r {
                Req::Open(f) => self.open_file(f),
                Req::OpenWith(k, f) => {
                    self.open(k, Some(f));
                }
                Req::Launch(k) => {
                    self.open(k, None);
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
                Req::Tab(k, keep) => {
                    let from = self.top_index().map(|i| self.wins[i].id);
                    let id = self.open(k, None);
                    if let Some(i) = self.index(id).filter(|_| !keep.is_empty()) {
                        self.wins[i].app.restore(&keep);
                    }
                    if let Some(t) = from {
                        self.stack_join(id, t);
                    }
                }
                Req::QuickLook(f) => self.quick_look(Some(f)),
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
                Req::Restyle => self.restyle(),
                Req::Silence(on) => {
                    self.focus_mode = on;
                    self.scene_ok = false;
                }
                Req::Alarms(app, v) => {
                    self.alarms.retain(|a| a.0 != app);
                    self.alarms.extend(v.into_iter().take(32).map(|(t, s)| (app, t, s)));
                    self.rinfresca_cartellini();
                }
                Req::MenuDi(f) => self.del_menu = Some(f).filter(|&f| self.fs.exists(f)),
                Req::Proprieta(f) => self.proprieta(f, false),
                Req::Cerca(su) => {
                    if let Some(i) = self.top_index().filter(|&i| !su || self.wins[i].app.cerca().is_some()) {
                        self.cerca_su(i, su);
                    }
                }
                Req::Predefinita(e, a) => self.predefinita(e, a),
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
            }
        }
    }

    // ---------------------------------------------------------------- tempo

    /// Avanza il tempo. Ritorna true se serve ridisegnare.
    pub fn tick(&mut self, now_ms: u32) -> bool {
        let dt = now_ms.wrapping_sub(self.now);
        self.now = now_ms;
        self.segui_app();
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
                self.closed = Some((self.wins.remove(i), now));
            }
        }
        // Il foglio chiuso si riapre per 8 s; il sigillo tenuto 0,4 s apre il menu della finestra.
        if self.closed.as_ref().is_some_and(|c| now.wrapping_sub(c.1) >= 8000) {
            self.closed = None;
            self.scene_ok = false;
            busy = true;
        }
        if self.aiuto.echo.as_ref().is_some_and(|e| now.wrapping_sub(e.2) >= 3000) {
            self.aiuto.echo = None;
            self.scene_ok = false;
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
        if matches!(self.overlay, Overlay::Launcher | Overlay::Launchpad | Overlay::Mission | Overlay::Control | Overlay::Notifications | Overlay::QuickLook) && now.wrapping_sub(self.overlay_t0) < 400 {
            busy = true;
        }
        // Le sezioni dell'isola dell'app che escono o rientrano: si ridisegna solo la barra.
        if now.wrapping_sub(self.isola_t0) < 240 {
            self.damage(Rect::new(0, 0, self.w, self.th.bar_h + 2));
        }
        // App: una finestra visibile che cambia da sola ridisegna solo la sua zona.
        let (mut any, mut hit, space) = (false, Vec::new(), self.space);
        {
            let mut cx = ctx!(self);
            for w in self.wins.iter_mut() {
                w.app.background(w.min);
                if w.app.tick(&mut cx) {
                    if w.min || w.space != space { any = true } else { hit.push(w.frame) }
                }
            }
        }
        any |= !hit.is_empty() && self.overlay != Overlay::None;
        self.ring_alarms();
        if self.media.cmd != 0 && !self.running(AppKind::Music) {
            self.media.cmd = 0;
        }
        self.process_reqs();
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
        if self.overlay == Overlay::QuickLook && self.ql.map_or(false, |f| matches!(self.fs.get(f).map(|n| &n.kind), Some(Kind::Video { .. }))) {
            busy = true;
        }
        // I tre cerchi si muovono per 150 ms al passaggio: solo il foglio (o la barra) che li ha.
        for (id, k, t0) in self.ctl {
            if k > 0 && now.wrapping_sub(t0) <= 170 {
                match self.index(id) {
                    Some(i) if self.full_isola() == Some(i) => hit.push(Rect::new(0, 0, self.w, self.bar_cover())),
                    Some(i) => hit.push(self.wins[i].frame),
                    None => {}
                }
            }
        }
        // Barra unica: la riga che sale o scende ridisegna solo il suo foglio.
        for w in self.wins.iter().filter(|w| !w.min && w.space == self.space) {
            if w.unica.is_some_and(|u| now.wrapping_sub(u.1) <= 220) {
                hit.push(w.frame);
            }
        }
        if busy || any {
            self.scene_ok = false;
        }
        for f in hit {
            self.damage(f);
        }
        !self.scene_ok || !self.dirty.is_empty() || self.rec.is_some()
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
        let mut ids: Vec<u32> = self.wins.iter().filter(|w| w.space == self.space && !matches!(w.anim, Some(WinAnim { kind: AnimKind::Close, .. }))).map(|w| w.id).collect();
        ids.sort_unstable();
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
        let mut ids: Vec<(u32, AppKind)> = self.wins.iter().filter(|w| w.space == self.space && !matches!(w.anim, Some(WinAnim { kind: AnimKind::Close, .. }))).map(|w| (w.id, w.app.kind())).collect();
        ids.sort_unstable_by_key(|e| e.0);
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
            DockItem::Gruppo(k) => self.wins.iter().filter(|w| w.space == self.space && w.app.kind() == k).map(|w| w.id).collect(),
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
        } else if let Some((c, _)) = self.anteprime() {
            // Sulla carta aperta cambia solo il passaggio sulle voci.
            self.damage(c);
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

    pub fn event(&mut self, ev: Event) {
        match ev {
            Event::Key(k, m) => {
                self.mods = m;
                self.lone = 0;
                self.key(k, m)
            }
            Event::ModsDown(m) => {
                let only = |a: bool, b: bool| a && !b && [m.sup, m.alt, m.ctrl, m.shift].iter().filter(|&&x| x).count() == 1;
                self.lone = if only(m.sup, self.mods.sup) { 1 } else if only(m.alt, self.mods.alt) { 2 } else { 0 };
                self.mods = m;
            }
            Event::ModsUp(m) => {
                let lone = core::mem::take(&mut self.lone);
                self.mods = m;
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
            Event::Motion(dx, dy) => {
                let s = self.scale.max(1);
                let x = (self.mx + dx * 256 / s).clamp(0, self.w - 1);
                let y = (self.my + dy * 256 / s).clamp(0, self.h - 1);
                self.pointer(x, y);
            }
            Event::Button { left, right, .. } => {
                let (left, right) = if self.cfg.left_hand { (right, left) } else { (left, right) };
                self.lone = 0;
                if right && !self.right {
                    self.right_click(self.mx, self.my);
                }
                self.right = right;
                if left && !self.left {
                    self.press(self.mx, self.my);
                } else if !left && self.left {
                    self.release(self.mx, self.my);
                }
            }
            Event::Wheel(d) => self.wheel(d * 3),
        }
    }

    /// Il puntatore si sposta in (x, y) logici.
    pub fn pointer(&mut self, x: i32, y: i32) {
        let (ox, oy, testa) = (self.mx, self.my, self.testa_sotto());
        self.mx = x;
        self.my = y;
        if self.testa_sotto() != testa {
            let v: Vec<Rect> = [testa, self.testa_sotto()].into_iter().flatten().filter_map(|id| self.horizon_tab(id)).collect();
            for r in v {
                self.damage(r.inset(-8));
            }
        }
        self.ptr_hide &= (x, y) == (ox, oy);
        // Barra nascosta (come Mac e GNOME): esce col puntatore sul bordo, rientra quando lo lascia.
        if y <= 2 {
            self.bar_out = true;
        } else if y > self.bar_cover() + 4 {
            self.bar_out = false;
        }
        // Isole in basso: a tutto schermo salgono dal bordo e restano finché il puntatore ci sta sopra.
        if self.menu_alto() && self.cfg.dock == DockPos::Horizon {
            let fuori = self.basso_out;
            if y >= self.h - 2 {
                self.basso_out = true;
            } else if y < self.h - self.horizon_h() - 4 && !self.anteprime().is_some_and(|(c, _)| c.contains(x, y)) {
                self.basso_out = false;
            }
            self.scene_ok &= fuori == self.basso_out;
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
                    self.scene_ok = false;
                }
            } else if x > 10 || y > 10 {
                self.corner_armed = false;
            }
        }
        if self.left {
            self.drag_to(x, y);
            return;
        }
        // Ridisegno completo solo dove il passaggio cambia qualcosa.
        let near_dock = self.near_dock_edge() || {
            let (_, d) = self.dock_layout();
            d.inset(-40).contains(ox, oy)
        };
        let in_bar = y < self.th.bar_h + 4 || oy < self.th.bar_h + 4;
        let hh = self.head_h();
        let over_lights = self.wins.iter().any(|w| w.space == self.space && !w.min && Rect::new(w.frame.x, w.frame.y, w.frame.w, hh).inset(-4).contains(x, y) || Rect::new(w.frame.x, w.frame.y, w.frame.w, hh).inset(-4).contains(ox, oy));
        // Solo la zona toccata si ridisegna (dock, barra, titolo): il resto della scena resta.
        // Schermata di blocco: il puntatore non cambia nulla, si ridisegna solo il cursore.
        if self.overlay != Overlay::None && self.overlay != Overlay::Lock {
            self.scene_ok = false;
        } else if self.overlay == Overlay::None {
            if near_dock {
                self.damage(self.dock_layout().1.inset(-40));
            }
            if in_bar {
                self.damage(Rect::new(0, 0, self.w, self.th.bar_h + 4));
            }
            // Cartellini dei tasti dell'app: il foglio si ridisegna quando cambia il tasto sotto.
            if self.cartellino_at(ox, oy).map(|c| c.0) != self.cartellino_at(x, y).map(|c| c.0) {
                if let Some(i) = self.win_at(x, y).or(self.win_at(ox, oy)) {
                    self.damage(self.wins[i].frame);
                }
            }
            if over_lights {
                let space = self.space;
                let hit: Vec<Rect> = self.wins.iter().filter(|w| w.space == space && !w.min).map(|w| w.frame).collect();
                for f in hit {
                    let title = Rect::new(f.x, f.y, f.w, hh).inset(-4);
                    if title.contains(x, y) || title.contains(ox, oy) {
                        self.damage(f);
                    }
                }
            }
        }
        if self.overlay == Overlay::Context {
            self.segui_accanto();
        }
        if let Overlay::Menu(_) = self.overlay {
            // Passaggio sulla barra: sfoglia gli altri menu (q031).
            if y < self.th.bar_h {
                if let Some(k) = self.bar_hit(x) {
                    if Overlay::Menu(k) != self.overlay && k > 1 && k < FRECCIA {
                        self.open_bar_menu(k);
                    }
                }
            }
        }
        // Comando della finestra sotto il puntatore: il suo cerchio si muove (e quello lasciato torna).
        let on = self.ctl_at(x, y);
        if on != (self.ctl[0].0, self.ctl[0].1) {
            self.ctl = [(on.0, on.1, self.now), (self.ctl[0].0, self.ctl[0].1, self.now)];
        }
        self.cursor = self.cursor_at(x, y);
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

    fn cursor_at(&mut self, x: i32, y: i32) -> Cursor {
        if self.overlay != Overlay::None {
            return Cursor::Arrow;
        }
        if let Some(i) = self.win_at(x, y) {
            let f = self.wins[i].frame;
            let e = self.edge_at(&f, x, y);
            if e != 0 && !self.wins[i].full {
                return match e {
                    1 | 2 => Cursor::ResizeH,
                    4 | 8 => Cursor::ResizeV,
                    5 | 10 => Cursor::ResizeD1,
                    _ => Cursor::ResizeD2,
                };
            }
            if let Some(c) = self.wins[i].campo_in(x, y) {
                return if c.vista.borrow().canc.contains(x, y) { Cursor::Arrow } else { Cursor::Text };
            }
            if matches!(self.head_at(i, x, y), Some(fogli::Head::Cerca(false))) {
                return Cursor::Text;
            }
            if y > f.y + self.top_h(i) && y < f.b() - self.foot_h(i) {
                return self.wins[i].app.hover(x, y);
            }
        }
        Cursor::Arrow
    }

    /// Il campo di testo del sistema aperto adesso (Indice, Applicazioni, nome di un tavolo).
    fn campo_di_sistema(&mut self) -> Option<&mut ui::TextField> {
        match self.overlay {
            Overlay::Launchpad if self.lp_open.is_some() => self.lp_rename.as_mut(),
            Overlay::Launchpad => Some(&mut self.query),
            Overlay::Launcher if self.forma != Forma::Tastierino => Some(&mut self.query),
            Overlay::Mission => self.space_edit.as_mut().map(|e| &mut e.1),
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
        let Some(c) = self.wins[i].app.campi().into_iter().find(|c| c.sotto(x, y)) else { return false };
        let (canc, fuoco) = { let v = c.vista.borrow(); (v.canc.contains(x, y), v.fuoco) };
        if !canc {
            c.premi(x, shift, clicks);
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

    /// Copia, Taglia e Incolla nel campo che ha il cursore (casella del titolo o `App::campi`).
    /// Incollare e tagliare sono tasti per l'app, che così si aggiorna come se si scrivesse.
    fn campo_appunti(&mut self, i: usize, c: char) -> bool {
        let titolo = self.wins[i].cerca;
        let app = &mut self.wins[i].app;
        let f = if titolo { app.cerca_mut() } else { app.campi().into_iter().find(|c| c.vista.borrow().fuoco) };
        let Some((testo, segreto)) = f.map(|f| (f.scelto(), f.vista.borrow().segreto)) else { return false };
        let tasti: Vec<Key> = match c {
            'v' => self.clip.lines().next().unwrap_or("").trim().chars().take(500).map(Key::Char).collect(),
            _ => {
                let Some(t) = testo.filter(|_| !segreto) else { return true };
                self.clip = t;
                if c == 'x' { vec![Key::Backspace] } else { Vec::new() }
            }
        };
        let mut cx = ctx!(self);
        for k in tasti {
            if titolo {
                self.wins[i].app.cerca_key(&mut cx, k, Mods::NONE);
            } else {
                self.wins[i].app.key(&mut cx, k, Mods::NONE);
            }
        }
        self.process_reqs();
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
        let d = self.riga_alta(i).filter(|(r, _)| r.contains(x, y) && !self.wins[i].app.has_toolbar()).map_or((0, 0), |(_, d)| d);
        self.wins[i].app.cartellino(x + d.0, y + d.1).map(|(r, s)| (Rect::new(r.x - d.0, r.y - d.1, r.w, r.h), s))
    }

    fn win_at(&self, x: i32, y: i32) -> Option<usize> {
        let g = self.th.u;
        self.wins.iter().rposition(|w| w.space == self.space && !w.min && w.anim.map_or(true, |a| a.kind != AnimKind::Close) && w.frame.inset(-g).contains(x, y))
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
        self.top_index().filter(|&i| self.menu_alto() && self.wins[i].full && !self.bare(i))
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
        self.head_h() + if self.wins[i].app.has_toolbar() && !self.wins[i].app.head_tool() { self.th.title_h * (1024 - self.su_e(i).0) / 1024 } else { 0 }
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
        let (f, hh) = (self.wins[i].frame, self.head_h());
        self.wins[i].unica.filter(|u| u.0 && self.su_e(i).0 == 1024 && !self.wins[i].sopra).map(|(_, _, b, v)| {
            let r = Rect::new(f.x + b.x, f.y + b.y, b.w, b.h);
            (r, (f.x + v[0] - r.x, f.y + hh - v[4] + v[1] - r.y))
        })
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
            Overlay::Launcher | Overlay::Spotlight | Overlay::Lock | Overlay::Admin => true,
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
        if self.wins[i].doc.is_some() {
            v.push(MenuItem::new("Sigilla una versione", "Ctrl S", 44).sym(Sym::Check));
        }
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
        if w.stack != 0 {
            v.insert(5, MenuItem::new(if w.fissa { "Libera la scheda" } else { "Fissa la scheda" }, "", FISSA));
            v.insert(5, MenuItem::new("Separa dal fascicolo", "", 29).sym(Sym::Split));
        }
        if self.under(i).is_some() {
            v.insert(5, MenuItem::new("Unisci al foglio dietro", "", 31).sym(Sym::Columns));
        }
        for s in 0..self.spaces {
            v.push(MenuItem::new(&self.space_name(s), "", 960 + s as u16).sym(Sym::Spaces).on(w.space == s));
        }
        // Personalizza la barra: quali verbi nel titolo, quante righe sotto (Ivan 21/12/2026).
        v.push(MenuItem::sep());
        let kind = w.app.kind();
        let verbi: Vec<MenuItem> = w.app.head().into_iter().filter(|m| !m.is_sep() && m.id != 0).take(8).collect();
        for (k, m) in verbi.iter().enumerate() {
            v.push(MenuItem::new(&alloc::format!("{} «{}»", crate::lang::tr("Barra"), m.label), "", BARRA_VERBO + k as u16).on(!self.nascosti.contains(&(kind, m.id))));
        }
        for (n, l) in ["Barra sotto: nessuna", "Barra sotto: una riga", "Barra sotto: due righe"].into_iter().enumerate() {
            v.push(MenuItem::new(l, "", BARRA_SOTTO + n as u16).on(self.sotto_di(kind) == n as u32));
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
            c.premi(x, shift, clicks);
            self.drag = Drag::Campo { id: 0, x, y };
            return;
        }
        match self.overlay {
            Overlay::Lock | Overlay::Admin => {
                return;
            }
            _ if self.aiuto.asking || self.aiuto.card.is_some() => return self.ask_press(x, y),
            Overlay::Menu(_) | Overlay::Context => {
                if let Some((_, v)) = self.measure(|d, p| d.accanto_layout(p)).filter(|l| l.0.contains(x, y)) {
                    if let Some(k) = v.iter().position(|q| q.contains(x, y)) {
                        self.accanto_scelta(k);
                    }
                    return;
                }
                if let Some(it) = self.menu_hit(x, y) {
                    if it.id == APRI_CON && self.overlay == Overlay::Context {
                        return self.entra_accanto(false);
                    }
                    self.overlay = Overlay::None;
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
                self.overlay = Overlay::None;
                if !self.menu_rect().contains(x, y) {
                    // il clic prosegue sotto
                } else {
                    return;
                }
            }
            Overlay::Spotlight => {
                if let Some(i) = self.search_hit(x, y) {
                    self.search_sel = i;
                    self.search_open();
                } else if !self.search_rect().contains(x, y) {
                    self.overlay = Overlay::None;
                }
                return;
            }
            Overlay::Launchpad => {
                self.launchpad_press(x, y);
                return;
            }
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
            Overlay::Notifications => {
                if self.notif_rect().contains(x, y) {
                    self.notif_click(x, y);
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
            if e != 0 && !self.wins[i].full && !self.forma.fissa() {
                self.drag = Drag::Resize { id, edge: e, start: f, mx: x, my: y };
                return;
            }
            if self.campo_premi(i, x, y, clicks) {
                return self.touched(id);
            }
            // Con il sigillo la barra dei comandi dell'app sta sotto l'intestazione.
            let head = y < f.y + self.head_h();
            if self.slim(i) && y < f.y + SLIM {
                let mut cx = ctx!(self);
                self.wins[i].app.toolbar_down(&mut cx, x, y);
                self.process_reqs();
                return self.touched(id);
            }
            if y < f.y + self.top_h(i) {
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
                if let Some(h) = self.head_at(i, x, y).filter(|_| head && self.seal()) {
                    return self.head_click(id, h);
                }
                let tool = self.wins[i].app.has_toolbar() && if self.seal() { !head || self.wins[i].zone.contains(x, y) || self.wins[i].lead.contains(x, y) } else { matches!(self.cfg.title, TitleAlign::Toolbar | TitleAlign::Center) };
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
                    self.drag = Drag::Icon { id: f, x, y };
                }
            }
        }
    }

    fn drag_to(&mut self, x: i32, y: i32) {
        // Spostare una finestra ridisegna solo la zona vecchia e nuova (con l'ombra), non lo schermo.
        let moving = match self.drag {
            Drag::Move { id, .. } => self.index(id).filter(|&i| self.wins[i].saved.is_none()).map(|i| (i, self.wins[i].frame, self.snap_preview)),
            _ => None,
        };
        if moving.is_none() {
            self.scene_ok = false;
        }
        match self.drag {
            Drag::Gesto { ref mut fermo, .. } => *fermo = self.now,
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
            Drag::Campo { id, x: px, y: py } => {
                let c = match self.index(id) {
                    Some(i) => self.wins[i].campo_in(px, py),
                    None => self.campo_di_sistema(),
                };
                if let Some(c) = c {
                    c.trascina(x);
                }
            }
            Drag::Slider(k, _) => self.control_slider(k, x),
            Drag::None if self.overlay == Overlay::Capture => {
                if let Some((sx, sy)) = self.cap_drag {
                    self.cap_sel = Some(Rect::new(sx.min(x), sy.min(y), (x - sx).abs(), (y - sy).abs()));
                }
            }
            Drag::Dock { k, x: sx, y: sy, moving } => {
                if !moving && ((x - sx).abs() > 6 || (y - sy).abs() > 6) {
                    self.drag = Drag::Dock { k, x: sx, y: sy, moving: true };
                }
            }
            Drag::Lp { folder, i, x: sx, y: sy, moving } => {
                if !moving && ((x - sx).abs() > 6 || (y - sy).abs() > 6) {
                    self.drag = Drag::Lp { folder, i, x: sx, y: sy, moving: true };
                }
            }
            _ => {}
        }
        if let Some((i, old, snap)) = moving {
            if self.snap_preview != snap {
                self.scene_ok = false;
            } else if let Some(w) = self.wins.get(i) {
                let f = w.frame;
                self.damage(old.union(&f).inset(-48));
            }
        }
    }

    fn release(&mut self, x: i32, y: i32) {
        self.left = false;
        self.scene_ok = false;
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
            // Un clic sul pomello del suono, senza trascinare: spento, o di nuovo com'era.
            Drag::Slider(11, true) if (x, y) == (self.last_click.1, self.last_click.2) => {
                (self.muto, self.media.volume) = if self.media.volume > 0 { (self.media.volume, 0) } else { (0, self.muto.max(300)) };
            }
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
                        w.saved = Some(Rect::new(old.x, old.y, old.w, old.h));
                    }
                }
            }
            Drag::App { id } => {
                self.lascia(x, y);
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
            Drag::Lp { folder, i, moving, .. } => {
                self.drag = Drag::None;
                self.launchpad_release(folder, i, moving, x, y);
            }
            Drag::Dock { k, moving, .. } => {
                if !moving {
                    self.dock_click(DockItem::App(k));
                } else {
                    let (items, dock) = self.dock_layout_raw(false);
                    if !dock.inset(-50).contains(x, y) {
                        // Trascinata fuori: tolta dal dock (resta se l'app è aperta).
                        self.pinned.retain(|&p| p != k);
                    } else {
                        let vertical = matches!(self.cfg.dock, DockPos::Left | DockPos::Right);
                        let along = if vertical { y } else { x };
                        let mut order: Vec<AppKind> = self.pinned.iter().copied().filter(|&p| p != k).collect();
                        let pos = items
                            .iter()
                            .filter_map(|(d, r)| if let DockItem::App(a) = d { if *a != k && order.contains(a) { Some((*a, if vertical { r.cy() } else { r.cx() })) } else { None } } else { None })
                            .filter(|(_, c)| *c < along)
                            .count();
                        order.insert(pos.min(order.len()), k);
                        self.pinned = order;
                    }
                }
            }
            Drag::Icon { .. } => self.lascia(x, y),
            _ => {}
        }
        self.drag = Drag::None;
    }

    /// I file portati fuori dal loro posto col puntatore in (`x`, `y`): un'icona della scrivania
    /// spostata di qualche punto, o i file che File trascina fuori dal suo foglio.
    fn portati(&self, x: i32, y: i32) -> Vec<Id> {
        let v = match self.drag {
            Drag::Icon { id, x: sx, y: sy } if (x - sx).abs() + (y - sy).abs() > 8 => vec![id],
            Drag::App { id } => self.index(id).filter(|&i| !self.wins[i].frame.contains(x, y)).map_or(Vec::new(), |i| self.wins[i].app.carried()),
            _ => Vec::new(),
        };
        v.into_iter().filter(|&f| self.fs.exists(f)).collect()
    }

    /// Dove cadono: Cestino (`None`), tessera o linguetta dell'Orizzonte, o un foglio; mai File, che
    /// i file li sposta e non li apre (docs/analisi-ui-ux.md F11).
    fn bersaglio(&self, x: i32, y: i32) -> Option<(Rect, Option<AppKind>)> {
        let (items, _) = self.dock_layout();
        let b = match items.iter().find(|(_, r)| r.inset(-6).contains(x, y)) {
            Some(&(DockItem::Trash, r)) => return Some((r, None)),
            Some(&(DockItem::App(k) | DockItem::Gruppo(k), r)) => Some((r, k)),
            Some(&(DockItem::Sheet(w), r)) => self.index(w).map(|i| (r, self.wins[i].app.kind())),
            Some(_) => None,
            None => self.win_at(x, y).map(|i| (self.wins[i].frame, self.wins[i].app.kind())),
        };
        b.filter(|b| b.1 != AppKind::Files).map(|(r, k)| (r, Some(k)))
    }

    /// Nel Cestino (un'app così si disinstalla), o l'avviso del perché no.
    fn butta(&mut self, f: Id) {
        match self.fs.trash_it(f) {
            Ok(()) => self.segna(Passo::Cestino(f), "Sposta nel Cestino"),
            Err(e) => self.notify(AppKind::Files, &self.fs.display_name(f), e),
        }
    }

    /// Rilascio dei file portati: l'app su cui cadono li apre, il Cestino li butta.
    fn lascia(&mut self, x: i32, y: i32) {
        let v = self.portati(x, y);
        match self.bersaglio(x, y).filter(|_| !v.is_empty()) {
            Some((_, None)) => {
                for f in v {
                    self.butta(f);
                }
                self.desk_sel = None;
            }
            Some((_, Some(k))) => {
                let v: Vec<Id> = v.into_iter().filter(|&f| !self.fs.node(f).is_dir()).collect();
                for f in v {
                    self.open(k, Some(f));
                }
            }
            None => {}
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
        if let Some(mut i) = self.win_at(x, y) {
            // Alzata va in fondo all'elenco; quella davanti può avere dopo di sé fogli posati.
            if Some(i) != self.top_index() {
                self.raise(i);
                i = self.wins.len() - 1;
            }
            let id = self.wins[i].id;
            if y < self.wins[i].frame.y + self.top_h(i) {
                return Some((self.window_menu(i), x, y, Some(id), false));
            }
            if y >= self.wins[i].frame.b() - self.foot_h(i) {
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
        if !matches!(self.overlay, Overlay::None | Overlay::Context) {
            return;
        }
        self.del_menu = None;
        if let Some((v, ax, ay, owner, up)) = self.context_at(x, y) {
            self.open_context(v, ax, ay, owner);
            self.menu_row = true;
            self.show_list(ax, ay, up);
        }
    }

    /// Mostra la lista del menu in (x, y), dentro lo schermo; l'ordine non si capovolge mai.
    fn show_list(&mut self, x: i32, y: i32, up: bool) {
        self.menu_at = (x + 2, y + 2);
        self.menu_top = 0;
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

    /// Tasto Menu (e Maiusc+F10): la lista dell'oggetto scelto nel foglio davanti; senza oggetto,
    /// o con Alt+Spazio, quella del foglio.
    fn key_context(&mut self, window: bool) {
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
        if self.overlay == Overlay::Launcher {
            let n = self.indice_items().len() as i32;
            self.search_sel = (self.search_sel as i32 - d).clamp(0, (n - 1).max(0)) as usize;
        }
        if self.overlay != Overlay::None {
            return;
        }
        if let Some(i) = self.win_at(self.mx, self.my) {
            let (x, y) = (self.mx, self.my);
            let mut cx = ctx!(self);
            self.wins[i].app.wheel(&mut cx, x, y, d);
        }
    }

    pub fn key(&mut self, k: Key, m: Mods) {
        self.scene_ok = false;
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
            if self.overlay == Overlay::None {
                self.key_context(alt_space);
            } else if self.overlay == Overlay::Context {
                self.overlay = Overlay::None;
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
            if let Some(i) = self.top_index().filter(|&i| self.wins[i].full && !self.bare(i)) {
                return self.toggle_full(self.wins[i].id);
            }
        }
        if let (Some(i), Key::Char(c), Overlay::None) = (self.top_index(), k, self.overlay) {
            let c = c.to_ascii_lowercase();
            if m.cmd() && !m.shift && !m.alt && matches!(c, 'c' | 'x' | 'v') && self.campo_appunti(i, c) {
                return self.touched(self.wins[i].id);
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
            Overlay::Spotlight => return self.search_key(k, m),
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
            Overlay::Launchpad => {
                if let Some(tf) = self.lp_rename.as_mut() {
                    match k {
                        Key::Enter => self.lp_commit_rename(),
                        Key::Esc => self.lp_rename = None,
                        _ => {
                            tf.key(k, m);
                        }
                    }
                    return;
                }
                if k == Key::Esc && self.lp_open.is_some() {
                    self.lp_close_folder();
                } else if k == Key::Esc {
                    self.overlay = Overlay::None;
                } else if k == Key::Enter {
                    if let Some(&a) = self.launchpad_apps().first() {
                        self.overlay = Overlay::None;
                        self.open(a, None);
                    }
                } else {
                    self.query.key(k, m);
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
            Overlay::Mission if self.cfg.activities => {
                match k {
                    Key::Esc => {
                        if self.query.text.is_empty() {
                            self.overlay = Overlay::None;
                        } else {
                            self.query.set("");
                        }
                    }
                    Key::Enter if !self.query.text.is_empty() => self.search_open(),
                    Key::Down if !self.query.text.is_empty() => self.search_sel += 1,
                    Key::Up if !self.query.text.is_empty() => self.search_sel = self.search_sel.saturating_sub(1),
                    // Senza ricerca le frecce scelgono un foglio, Invio lo porta davanti.
                    Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter => return self.frecce_key(k),
                    // Le lettere battute in Attività passano all'Indice: la ricerca è una sola.
                    Key::Char(_) if !m.cmd() => {
                        self.show_overlay(Overlay::Launcher);
                        self.query.key(k, m);
                        self.search_sel = 0;
                        return;
                    }
                    _ => {
                        if self.query.key(k, m) {
                            self.search_sel = 0;
                        }
                    }
                }
                let n = self.search_results().len();
                if n > 0 {
                    self.search_sel = self.search_sel.min(n - 1);
                }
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
                    self.overlay = Overlay::None;
                    return;
                }
                if matches!(self.overlay, Overlay::Menu(_) | Overlay::Context) {
                    return self.menu_key(k);
                }
                if self.overlay == Overlay::Control && matches!(k, Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter | Key::Char(' ')) {
                    return self.control_key(k);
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
            // Fascicolo: Ctrl+PagSu e Ctrl+PagGiù portano davanti il foglio prima o dopo, come le
            // schede di Konsole e dei browser.
            if m.ctrl && !m.alt && !sup && matches!(k, Key::PgUp | Key::PgDn) {
                let v = self.members(i);
                if let Some(p) = v.iter().position(|&w| w == i) {
                    let j = v[(p + if k == Key::PgDn { 1 } else { v.len() - 1 }) % v.len()];
                    return self.focus_id(self.wins[j].id);
                }
            }
            // Ctrl+S: il lavoro è già salvato; il sistema sigilla una versione del documento.
            if cmd && !m.shift && !m.alt && k == Key::Char('s') && self.seal_win(id) {
                return;
            }
            // Casella di Cerca del titolo accesa: i tasti vanno lì; Esc (o Tab) la spegne.
            if self.wins[i].cerca && self.wins[i].app.cerca().is_some() {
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
                self.butta(f);
            }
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
            ],
        ));
        v.push(("Aiuto", vec![MenuItem::new("Che cos'è?", "Maiusc F1", 42), MenuItem::new("Scorciatoie da tastiera", "", 40), MenuItem::new("Leggimi", "", 41)]));
        for m in &mut v {
            m.0 = crate::lang::tr(m.0);
        }
        v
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
    fn pillola(&self, p: &mut Painter, r: Rect, aperta: bool, th: &Theme, fg: u32) -> u32 {
        let q = r.inset_xy(1, 3);
        if aperta {
            p.rrect(q, q.h / 2, th.text);
            return th.window;
        }
        if r.contains(self.mx, self.my) && self.my < th.bar_h {
            p.rrect(q, q.h / 2, th.hover);
        }
        fg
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
        let cw = p.text_w_ex(fs, &clock, crate::text::Face::Ui, Weight::Medium) + 24;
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
        let aw = p.text_w_ex(fs, &name, crate::text::Face::Ui, Weight::Medium) + 26 + self.spaces as i32 * 9;
        (Rect::new(6, 3, aw, bh - 6), Rect::new((self.w - cw) / 2, 3, cw, bh - 6), st)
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
            _ if k < 1000 => self.open_bar_menu(k),
            _ => {}
        }
    }

    fn open_bar_menu(&mut self, k: usize) {
        // Il nome dell'app e la freccia allungano o richiudono l'isola; i comandi tutti insieme
        // restano su Alt (☰).
        if k == 1 || k == FRECCIA {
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
        // L'ora è scritta in Medium; il pallino degli avvisi ha il suo posto dopo l'ora.
        let dot = !self.notifs.is_empty() && self.cfg.clock_center;
        let cw = p.text_w_ex(self.th.fs, &clock, crate::text::Face::Ui, Weight::Medium) + 16 + if dot { 8 } else { 0 };
        if self.cfg.clock_center || self.cfg.status_pill {
            // Mix Mac + GNOME: orologio al centro, a destra Spotlight e un'unica pillola di stato.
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
            if self.menu_alto() && fin + 20 > clock_r.x {
                let e = if chiusa + 20 > clock_r.x { 1024 } else { self.isola_e() };
                clock_r.x += ((search.x.min(chev.x) - aw - cw - 16).max(fin + 20) - clock_r.x) * e / 1024;
            }
            let ctl = if self.cfg.status_pill { pill } else { Rect::new(search.x - bh - 2, 2, bh, bh - 4) };
            let left = search.x.min(ctl.x);
            let amber = Rect::new(left - aw - (aw > 0) as i32 * 2, 2, aw, bh - 4);
            return vec![clock_r, ctl, search, power, amber, chev];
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
        v
    }

    /// Chi guarda o registra ora (fotocamera, schermo): i segni della capsula ambra dell'isola dello
    /// stato, mai nascosti (Ivan 21/12/2026: l'icona, non la scritta).
    fn acceso(&self) -> Vec<Sym> {
        let on = [(crate::apps::camera::accesa(), Sym::Camera), (self.rec.is_some(), Sym::Rec)];
        on.iter().filter(|o| o.0 && self.menu_alto()).map(|o| o.1).collect()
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
        let fs = self.th.fs;
        let (row, gap) = self.menu_passo();
        // Menu di un oggetto: almeno due verbi comuni vanno nella fila di segni, in ordine fisso.
        let mut top: Vec<usize> = (0..self.menu_items.len()).filter(|&i| self.menu_row && self.menu_items[i].enabled && (1..=6).contains(&self.menu_items[i].dir)).collect();
        if top.len() < 2 {
            top.clear();
        }
        top.sort_by_key(|&i| self.menu_items[i].dir);
        let b = row + 8;
        let mut w = 180.max(top.len() as i32 * (b + 4) + 8);
        for it in &self.menu_items {
            w = w.max(p.text_w_ex(fs, &it.label, crate::text::Face::Ui, Weight::Bold) + p.text_w(fs - 1, it.key) + 76);
        }
        let w = w.min(self.w - 8);
        let (x0, y0) = self.menu_at;
        let mut y = y0 + 6;
        let btns: Vec<(Rect, usize)> = top.iter().enumerate().map(|(k, &i)| (Rect::new(x0 + 6 + k as i32 * (b + 4), y, b, b), i)).collect();
        if !btns.is_empty() {
            y += b + gap;
        }
        let mut v = Vec::new();
        let mut sep = true;
        for (i, it) in self.menu_items.iter().enumerate() {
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
        for (r, _) in v.iter_mut() {
            r.y -= self.menu_top;
        }
        (Rect::new(x0, y0, w, (y + 6 - y0).min(self.h - 2 - y0)), v, n)
    }

    fn menu_rect(&mut self) -> Rect {
        self.measure(|d, p| d.menu_layout(p).0)
    }

    fn menu_rows(&mut self) -> Vec<(Rect, usize)> {
        self.measure(|d, p| d.menu_layout(p).1)
    }

    fn menu_hit(&mut self, x: i32, y: i32) -> Option<MenuItem> {
        let (m, rows, _) = self.measure(|d, p| d.menu_layout(p));
        rows.into_iter().find(|(r, _)| r.contains(x, y) && m.contains(x, y)).map(|(_, i)| self.menu_items[i].clone()).filter(|it| it.enabled && !it.is_sep())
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
        let rows = self.menu_rows();
        let cur = rows.iter().position(|(r, _)| r.contains(self.mx, self.my));
        let n = rows.len();
        let ok = |c: usize| self.menu_items[rows[c].1].enabled && !self.menu_items[rows[c].1].is_sep();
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
            Key::Down => pick(cur.unwrap_or(n - 1), 1),
            Key::Up => pick(cur.unwrap_or(0), -1),
            Key::Enter => {
                if let Some(it) = cur.filter(|&c| ok(c)).map(|c| self.menu_items[rows[c].1].clone()) {
                    if it.id == APRI_CON && self.overlay == Overlay::Context {
                        return self.entra_accanto(true);
                    }
                    self.overlay = Overlay::None;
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
            let (m, r) = (self.menu_rect(), rows[i].0);
            let mut d = (r.y - m.y - 6).min(0) + (r.b() - m.b() + 6).max(0);
            if self.ingressi.celle {
                // A righe intere: la selezione resta sulla cella della sua voce.
                d = (d + d.signum() * (CH - 1)) / CH * CH;
            }
            self.menu_top += d;
            self.mx = r.x + 20;
            self.my = r.cy() - d;
            if self.overlay == Overlay::Context {
                self.segui_accanto();
            }
        }
    }

    pub fn menu_action(&mut self, id: u16) {
        self.scene_ok = false;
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
            4 | 5 => {
                self.save_all();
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
                self.open(k, None);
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
            fogli::UNSEAL..=52 => {
                if let Some(t) = tgt {
                    self.unseal_win(t, (id - fogli::UNSEAL) as usize);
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
                    self.open(k, None);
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
            911 => {
                let n = self.fs.empty_trash();
                self.notify(AppKind::Files, "Cestino svuotato", &format!("{} elementi eliminati", n));
            }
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
            BARRA_VERBO..=3007 => {
                let w = tgt.and_then(|t| self.index(t));
                if let Some(i) = w {
                    let kind = self.wins[i].app.kind();
                    let verbi: Vec<MenuItem> = self.wins[i].app.head().into_iter().filter(|m| !m.is_sep() && m.id != 0).take(8).collect();
                    if let Some(m) = verbi.get((id - BARRA_VERBO) as usize) {
                        match self.nascosti.iter().position(|&x| x == (kind, m.id)) {
                            Some(p) => drop(self.nascosti.remove(p)),
                            None => self.nascosti.push((kind, m.id)),
                        }
                    }
                }
            }
            BARRA_SOTTO..=3012 => {
                if let Some(k) = tgt.and_then(|t| self.index(t)).map(|i| self.wins[i].app.kind()) {
                    self.sotto_app.retain(|s| s.0 != k);
                    self.sotto_app.push((k, (id - BARRA_SOTTO) as u8));
                }
            }
            980..=999 => {
                let apps = self.switch_apps();
                if let Some(&a) = apps.get((id - 980) as usize) {
                    self.quit(a);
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
                    self.butta(f);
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
                        self.open(k, None);
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- Spotlight

    fn search_rect(&self) -> Rect {
        if self.overlay == Overlay::Mission && self.cfg.activities {
            let w = (self.w * 4 / 10).clamp(240, 440);
            return Rect::new((self.w - w) / 2, self.th.bar_h + 14, w, 34);
        }
        let w = (self.w * 6 / 10).clamp(280, 640);
        if !self.menu_alto() {
            // Cerca in alto al centro (q044, KRunner/GNOME).
            return Rect::new((self.w - w) / 2, self.th.bar_h + 40.min(self.h / 10), w, 52);
        }
        Rect::new((self.w - w) / 2, self.h / 3 - 30, w, 52)
    }

    /// Risultati: (icona, titolo, sottotitolo, azione).
    fn search_results(&self) -> Vec<(AppIcon, String, String, SearchHit)> {
        let q = crate::fs::lower(self.query.text.trim());
        let mut v = Vec::new();
        if q.is_empty() {
            return v;
        }
        if let Some(val) = haiku_calcolatrice::calcola(&q) {
            v.push((AppIcon::Calculator, format!("= {val}"), "Calcolatrice".into(), SearchHit::Calc));
        }
        for a in ALL_APPS.iter().copied().chain([AppKind::About, AppKind::Fonts]).chain(self.installate()) {
            if crate::fs::lower(a.name()).contains(&q) || a.keywords().contains(q.as_str()) {
                v.push((a.icon(), a.name().into(), "Applicazione".into(), SearchHit::App(a)));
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
        // Dentro i documenti: righe di testo e metadati (Spotlight).
        for (f, snip) in self.fs.search_content(&q, 8) {
            let n = self.fs.node(f);
            v.push((icona_di(&self.fs, f), n.name.clone(), format!("«{}»", snip), SearchHit::File(f)));
        }
        // Chi si chiama proprio così viene per primo, prima di chi c'entra per un sinonimo.
        v.sort_by_key(|r| crate::fs::lower(&r.1) != q && crate::fs::lower(crate::lang::tr(&r.1)) != q);
        v.truncate(10);
        v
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

    fn search_rows(&self) -> Vec<Rect> {
        let mut r = self.search_rect();
        if self.overlay == Overlay::Mission && self.cfg.activities {
            let w = (self.w * 6 / 10).clamp(280, 600);
            r = Rect::new((self.w - w) / 2, r.y + 20, w, r.h);
        }
        let n = self.search_results().len() as i32;
        let row = 36;
        let w = if self.cfg.search_preview && self.overlay == Overlay::Spotlight { (r.w - 16) * 55 / 100 } else { r.w - 16 };
        (0..n).map(|i| Rect::new(r.x + 8, r.b() + 8 + i * row, w, row)).collect()
    }

    fn search_hit(&self, x: i32, y: i32) -> Option<usize> {
        self.search_rows().iter().position(|r| r.contains(x, y))
    }

    fn search_key(&mut self, k: Key, m: Mods) {
        match k {
            Key::Esc => self.overlay = Overlay::None,
            Key::Down => self.search_sel += 1,
            Key::Up => self.search_sel = self.search_sel.saturating_sub(1),
            Key::Enter => self.search_open(),
            _ => {
                if self.query.key(k, m) {
                    self.search_sel = 0;
                }
            }
        }
        let n = self.search_results().len();
        if n > 0 {
            self.search_sel = self.search_sel.min(n - 1);
        }
    }

    fn search_open(&mut self) {
        if let Some(&(_, _, _, hit)) = self.search_results().get(self.search_sel) {
            self.hit_open(hit);
        }
    }

    /// Apre una voce di Cerca o dell'Indice.
    fn hit_open(&mut self, hit: SearchHit) {
        self.overlay = Overlay::None;
        match hit {
            SearchHit::App(a) => {
                self.open(a, None);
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

    // ---------------------------------------------------------------- Launchpad

    /// Avviato dalla chiavetta live: aggiunge «Installa HaikuOS» al lanciatore.
    pub fn set_live(&mut self) {
        self.live = true;
        self.lp.push(LpItem::App(AppKind::Setup));
    }

    fn launchpad_apps(&self) -> Vec<AppKind> {
        let q = crate::fs::lower(&self.query.text);
        ALL_APPS.iter().copied().chain(core::iter::once(AppKind::About)).chain(core::iter::once(AppKind::Fonts)).chain(self.live.then_some(AppKind::Setup)).chain(self.installate()).filter(|a| q.is_empty() || crate::fs::lower(a.name()).contains(&q) || a.keywords().contains(q.as_str())).collect()
    }

    fn lp_grid(&self, n: usize, area: Rect, cols: i32) -> Vec<Rect> {
        let cell_w = (area.w / cols).min(150);
        let cell_h = cell_w * 9 / 10;
        let gx = area.x + (area.w - cell_w * cols) / 2;
        (0..n as i32).map(|i| Rect::new(gx + (i % cols) * cell_w, area.y + (i / cols) * cell_h, cell_w, cell_h)).collect()
    }

    /// Celle della griglia: senza ricerca gli elementi (app e cartelle), con ricerca le app trovate.
    fn launchpad_cells(&self) -> Vec<(usize, Rect)> {
        let cols = if self.w < 600 { 4 } else { 6 };
        let area = Rect::new(self.w / 10, self.th.bar_h + 90.min(self.h / 5), self.w * 8 / 10, self.h);
        let n = if self.query.text.is_empty() { self.lp.len() } else { self.launchpad_apps().len() };
        self.lp_grid(n, area, cols).into_iter().enumerate().collect()
    }

    fn lp_new_folder_btn(&self) -> Rect {
        let sr = Rect::new(self.w / 2 - 120, self.th.bar_h + 30.min(self.h / 12), 240, 28);
        Rect::new(sr.r() + 10, sr.y, 28, 28)
    }

    fn lp_folder_rect(&self) -> Rect {
        let w = (self.w * 6 / 10).clamp(260, 640);
        let h = (self.h / 2).clamp(180, 420);
        Rect::new((self.w - w) / 2, (self.h - h) / 2, w, h)
    }

    fn lp_folder_cells(&self, fi: usize) -> Vec<(usize, Rect)> {
        let n = match self.lp.get(fi) {
            Some(LpItem::Folder { apps, .. }) => apps.len(),
            _ => 0,
        };
        let r = self.lp_folder_rect();
        let area = Rect::new(r.x + 10, r.y + 56, r.w - 20, r.h - 66);
        self.lp_grid(n, area, if self.w < 600 { 3 } else { 4 }).into_iter().enumerate().collect()
    }

    fn lp_title_rect(&self) -> Rect {
        let r = self.lp_folder_rect();
        Rect::new(r.x + r.w / 4, r.y + 12, r.w / 2, 32)
    }

    /// Nome proposto per una nuova cartella, dalla categoria delle due app.
    fn lp_folder_name(a: AppKind, b: AppKind) -> String {
        let cat = |k: AppKind| match k {
            AppKind::Photos | AppKind::Music | AppKind::Preview => "Multimedia",
            AppKind::Editor | AppKind::Notes | AppKind::Base | AppKind::Officina | AppKind::Documents | AppKind::Griglia | AppKind::Scena | AppKind::Calculator => "Produttività",
            _ => "Utility",
        };
        if cat(a) == cat(b) { cat(a).into() } else { "Cartella".into() }
    }

    fn lp_commit_rename(&mut self) {
        if let (Some(tf), Some(fi)) = (self.lp_rename.take(), self.lp_open) {
            if let Some(LpItem::Folder { name, .. }) = self.lp.get_mut(fi) {
                let t = tf.text.trim();
                if !t.is_empty() {
                    *name = t.into();
                }
            }
        }
    }

    /// Chiude la cartella aperta; una cartella vuota sparisce, con una sola app si scioglie.
    fn lp_close_folder(&mut self) {
        self.lp_commit_rename();
        if let Some(fi) = self.lp_open.take() {
            if let Some(LpItem::Folder { apps, .. }) = self.lp.get(fi) {
                match apps.len() {
                    0 => {
                        self.lp.remove(fi);
                    }
                    1 => {
                        let a = apps[0];
                        self.lp[fi] = LpItem::App(a);
                    }
                    _ => {}
                }
            }
        }
    }

    fn launchpad_press(&mut self, x: i32, y: i32) {
        if let Some(fi) = self.lp_open {
            if self.lp_title_rect().contains(x, y) {
                if let Some(LpItem::Folder { name, .. }) = self.lp.get(fi) {
                    self.lp_rename = Some(ui::TextField::new(name));
                }
                return;
            }
            self.lp_commit_rename();
            if let Some((i, _)) = self.lp_folder_cells(fi).into_iter().find(|(_, r)| r.contains(x, y)) {
                self.drag = Drag::Lp { folder: Some(fi), i, x, y, moving: false };
            } else if !self.lp_folder_rect().contains(x, y) {
                self.lp_close_folder();
            }
            return;
        }
        if self.lp_new_folder_btn().contains(x, y) {
            self.lp.push(LpItem::Folder { name: "Nuova cartella".into(), apps: Vec::new() });
            self.lp_open = Some(self.lp.len() - 1);
            self.lp_rename = Some(ui::TextField::new("Nuova cartella"));
            return;
        }
        if let Some((i, _)) = self.launchpad_cells().into_iter().find(|(_, r)| r.contains(x, y)) {
            if self.query.text.is_empty() {
                self.drag = Drag::Lp { folder: None, i, x, y, moving: false };
            } else if let Some(&a) = self.launchpad_apps().get(i) {
                self.overlay = Overlay::None;
                self.open(a, None);
            }
        } else if y > 60 {
            self.overlay = Overlay::None;
        }
    }

    fn launchpad_release(&mut self, folder: Option<usize>, i: usize, moving: bool, x: i32, y: i32) {
        match folder {
            Some(fi) => {
                let fr = self.lp_folder_rect();
                let to = self.lp_folder_cells(fi).into_iter().find(|(_, r)| r.contains(x, y)).map(|c| c.0);
                let Some(LpItem::Folder { apps, .. }) = self.lp.get_mut(fi) else { return };
                if i >= apps.len() {
                    return;
                }
                if !moving {
                    let a = apps[i];
                    self.lp_close_folder();
                    self.overlay = Overlay::None;
                    self.open(a, None);
                } else if !fr.contains(x, y) {
                    // Trascinata fuori dalla cartella: torna nella griglia.
                    let a = apps.remove(i);
                    self.lp.push(LpItem::App(a));
                    self.lp_close_folder();
                } else {
                    // Riordino dentro la cartella.
                    if let Some(to) = to {
                        let a = apps.remove(i);
                        apps.insert(to.min(apps.len()), a);
                    }
                }
            }
            None => {
                if i >= self.lp.len() {
                    return;
                }
                if !moving {
                    match self.lp[i].clone() {
                        LpItem::App(a) => {
                            self.overlay = Overlay::None;
                            self.open(a, None);
                        }
                        LpItem::Folder { .. } => self.lp_open = Some(i),
                    }
                    return;
                }
                let target = self.launchpad_cells().into_iter().find(|(_, r)| r.inset(r.w / 6).contains(x, y)).map(|c| c.0);
                match (target, self.lp[i].clone()) {
                    (Some(t), LpItem::App(src)) if t != i => {
                        // App su app: nuova cartella; app su cartella: dentro.
                        match self.lp[t].clone() {
                            LpItem::App(dst) => {
                                self.lp[t] = LpItem::Folder { name: Self::lp_folder_name(dst, src), apps: vec![dst, src] };
                            }
                            LpItem::Folder { name, mut apps } => {
                                apps.push(src);
                                self.lp[t] = LpItem::Folder { name, apps };
                            }
                        }
                        self.lp.remove(i);
                    }
                    (t, it) => {
                        // Riordino: prima della cella sotto il puntatore, o in fondo.
                        let near = self.launchpad_cells().into_iter().find(|(_, r)| r.contains(x, y)).map(|c| c.0);
                        let to = near.or(t).unwrap_or(self.lp.len() - 1);
                        if to != i {
                            self.lp.remove(i);
                            self.lp.insert(to.min(self.lp.len()), it);
                        }
                    }
                }
            }
        }
    }

    fn paint_lp_icon(&mut self, p: &mut Painter, item: &LpItem, ir: Rect) {
        match item {
            LpItem::App(a) => draw_app(p, &mut self.icons, a.icon(), ir),
            LpItem::Folder { apps, .. } => {
                let pr = ir.inset(ir.w * 8 / 100);
                p.rrect(pr, pr.w * 23 / 100, rgba(0xFFFFFF, 70));
                p.stroke(pr, pr.w * 23 / 100, 1, rgba(0xFFFFFF, 90));
                let m = pr.w / 9;
                let k = (pr.w - 4 * m) / 3;
                for (j, a) in apps.iter().take(9).enumerate() {
                    let (cx, cy) = (j as i32 % 3, j as i32 / 3);
                    draw_app(p, &mut self.icons, a.icon(), Rect::new(pr.x + m + cx * (k + m), pr.y + m + cy * (k + m), k, k));
                }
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
        let top = if self.cfg.activities { self.th.bar_h + 62 } else { self.th.bar_h / 2 + 10 };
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
        if self.cfg.activities && !self.query.text.is_empty() {
            if let Some(i) = self.search_hit(x, y) {
                self.search_sel = i;
                self.search_open();
            } else if !self.search_rect().contains(x, y) {
                self.query.set("");
            }
            return;
        }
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
    /// bersagli: 1-5 e 6-8, 20, 21 cerchi, 10-11 cursori, 12 brano, 13-15 indietro, play, avanti.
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
        v.push((Rect::new(x, y0 + 62, iw, 30), 10));
        v.push((Rect::new(x, y0 + 106, iw, 30), 11));
        let mut y = y0 + 198;
        if self.media.track.is_some() || self.battery.is_some() {
            y += 33;
        }
        if self.media.track.is_some() {
            let r = x + iw;
            v.push((Rect::new(x, y, iw - 130, 48), 12));
            v.push((Rect::new(r - 126, y + 7, 34, 34), 13));
            v.push((Rect::new(r - 85, y + 2, 44, 44), 14));
            v.push((Rect::new(r - 34, y + 7, 34, 34), 15));
            y += 72 + if self.battery.is_some() { 14 } else { 0 };
        }
        y += if self.battery.is_some() { 26 } else { 12 };
        (Rect::new(x - 12, y0 - 12, w, y - y0 + 12), v)
    }

    fn control_rect(&self) -> Rect {
        self.control_layout().0
    }

    fn control_click(&mut self, x: i32, y: i32) {
        let Some((r, k)) = self.control_layout().1.into_iter().find(|t| t.0.contains(x, y)) else { return };
        self.cfoc = 0;
        match k {
            1 => self.wifi = !self.wifi,
            2 => self.bt = !self.bt,
            3 => {
                self.airplane = !self.airplane;
                if self.airplane {
                    self.wifi = false;
                    self.bt = false;
                }
            }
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
            10 | 11 => {
                // Preso sul pomello il valore non salta; altrove va dove si è premuto.
                let v = if k == 10 { self.brightness } else { self.media.volume };
                let on = (x - (r.x + 15 + (r.w - 30) * v / 1000)).abs() <= 17;
                self.drag = Drag::Slider(k, on);
                if !on {
                    self.control_slider(k, x);
                }
            }
            12 => {
                self.overlay = Overlay::None;
                self.open(AppKind::Music, None);
            }
            13..=15 => {
                self.media.cmd = [3, 1, 2][(k - 13) as usize];
                if !self.running(AppKind::Music) {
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
        let v = ui::slider_value(r.inset_xy(15, 0), x);
        if k == 10 {
            self.brightness = v.max(150);
        } else {
            self.media.volume = v;
        }
        self.scene_ok = false;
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
            Key::Enter | Key::Char(' ') if c != 10 && c != 11 => return self.control_click(r.cx(), r.cy()),
            _ => return,
        };
        if dx != 0 && (c == 10 || c == 11) {
            let v = if c == 10 { &mut self.brightness } else { &mut self.media.volume };
            *v = (*v + dx * 143).clamp(if c == 10 { 150 } else { 0 }, 1000);
            return;
        }
        let rs: Vec<Rect> = t.iter().map(|e| e.0).collect();
        if let Some(j) = t.iter().position(|e| e.1 == c).and_then(|i| vicino(&rs, i, k)) {
            self.cfoc = t[j].1;
        }
    }

    // ---------------------------------------------------------------- centro notifiche

    fn notif_rect(&self) -> Rect {
        if self.cfg.notif_top {
            let w = 760.min(self.w - 16);
            let h = 420.min(self.h - self.th.bar_h - 16);
            return Rect::new((self.w - w) / 2, self.th.bar_h + 6, w, h);
        }
        let w = 340.min(self.w - 16);
        Rect::new(self.w - w - 8, self.th.bar_h + 6, w, self.h - self.th.bar_h - 14)
    }

    fn notif_click(&mut self, x: i32, y: i32) {
        let r = self.notif_rect();
        // «Cancella»: in basso nell'elenco in alto, sopra le carte in quello a destra.
        let clear = if self.cfg.notif_top { Rect::new(r.x + 12, r.b() - 40, 110, 28) } else { Rect::new(r.r() - 90, r.y + 12 + 214, 80, 22) };
        if clear.contains(x, y) {
            return self.notifs.clear();
        }
        // Una carta apre la sua app, come Invio con le frecce.
        if let Some(i) = self.notif_rows().iter().position(|e| e.1.contains(x, y)) {
            self.notif_open(i, false);
        }
    }

    /// Le carte di Avvisi come le disegna `paint_notifications`: una per app a destra, una per
    /// avviso nell'elenco in alto.
    fn notif_rows(&self) -> Vec<(AppKind, Rect)> {
        let r = self.notif_rect();
        let mut v: Vec<(AppKind, Rect)> = Vec::new();
        if self.cfg.notif_top {
            let calw = (r.w * 42 / 100).max(240).min(r.w - 40);
            let list = Rect::new(r.x + 12, r.y + 12, r.w - calw - 36, r.h - 24);
            for (k, n) in self.notifs.iter().enumerate() {
                let y = list.y + k as i32 * 66;
                if y + 58 > list.b() - 44 {
                    break;
                }
                v.push((n.app, Rect::new(list.x, y, list.w, 58)));
            }
            return v;
        }
        let mut y = r.y + 226 + self.th.fs;
        for n in &self.notifs {
            if v.iter().any(|e| e.0 == n.app) {
                continue;
            }
            if y + 62 > r.b() {
                break;
            }
            v.push((n.app, Rect::new(r.x, y, r.w, 62)));
            y += 74;
        }
        v
    }

    /// Avviso `i` (riga di `notif_rows`): toglie quelli della sua app e, se non `togli`, la apre.
    fn notif_open(&mut self, i: usize, togli: bool) {
        let Some(&(a, _)) = self.notif_rows().get(i) else { return };
        self.notifs.retain(|n| n.app != a);
        self.ksel = self.ksel.min(self.notif_rows().len());
        if !togli {
            self.overlay = Overlay::None;
            self.open(a, None);
        }
    }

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
            // Un file portato: il posto dove cadrebbe.
            _ if !self.portati(self.mx, self.my).is_empty() => self.bersaglio(self.mx, self.my).map(|b| b.0),
            _ if !self.left => self.testa_sotto().and_then(|id| self.horizon_tab(id)),
            _ => None,
        };
        if let Some(r) = r {
            // Tessere e pillole hanno l'anello tondo, righe e fogli gli angoli della carta.
            p.stroke(r.inset(-4), if r.h <= 48 { r.h / 2 + 4 } else { 12 }, 2, self.th.accent);
        }
        // Cosa si porta: il segno del primo file accanto al puntatore, col numero se sono di più.
        let v = self.portati(self.mx, self.my);
        if let Some(&f) = v.first() {
            let (th, ic) = (self.th, icona_di(&self.fs, f));
            // Sotto e a destra del puntatore; in fondo allo schermo (sull'Orizzonte) sopra.
            let y = if self.my + 52 > self.h { self.my - 48 } else { self.my + 12 };
            let r = Rect::new((self.mx + 12).min(self.w - 40), y, 36, 36);
            draw_app(p, &mut self.icons, ic, r);
            if v.len() > 1 {
                let t = format!("{}", v.len());
                let w = p.text_w(th.fs_small, &t) + 10;
                let b = Rect::new(r.r() - w / 2, r.y - 6, w.max(18), 18);
                p.rrect(b, 9, th.accent);
                p.text_center(b, th.fs_small, &t, th.on(th.accent), Weight::Bold);
            }
        }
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
        self.closed.as_ref()?;
        let wk = self.work();
        let (w, h) = (self.th.fs * 20, self.th.row_h + 6);
        Some(Rect::new(wk.x + (wk.w - w) / 2, wk.b() - h - 10, w, h))
    }

    /// Riapre l'ultimo foglio chiuso com'era: contenuto e posto, sul tavolo di adesso.
    pub fn reopen_closed(&mut self) {
        if let Some((mut w, _)) = self.closed.take() {
            // App a finestra unica già riaperta nel frattempo: basta portarla davanti.
            if let Some(id) = self.wins.iter().find(|x| single(x.app.kind()) && x.app.kind() == w.app.kind()).map(|x| x.id) {
                return self.focus_id(id);
            }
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
        p.text_center(r, th.fs, crate::lang::tr("Esc o F11 per uscire dallo schermo intero"), th.window, Weight::Medium);
    }

    /// «Foglio chiuso · Annulla» in basso al centro, per 8 s.
    fn paint_closed(&mut self, p: &mut Painter) {
        let Some(r) = self.closed_rect() else { return };
        // Etichetta d'inchiostro con le parole della carta: si legge su tutto, senza alone.
        let th = self.th;
        p.rrect(r, r.h / 2, th.text);
        let y = r.y + (r.h - th.fs * 5 / 4) / 2;
        p.text(r.x + r.h / 2, y, th.fs, "Foglio chiuso", fade(th.window, 200));
        let a = crate::lang::tr("Annulla");
        let aw = p.text_w_ex(th.fs, a, crate::text::Face::Ui, Weight::Bold);
        p.text_b(r.r() - r.h / 2 - aw, y, th.fs, a, th.window);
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
            let b = Bitmap { w: e.w as i32, h: e.h as i32, px: e.px };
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
                    Kind::Image { cap, .. } if cap > 0 => self.fs.captures.get(cap as usize - 1).map_or_else(|| Bitmap::new(self.dw, self.dh, 0xFF5D7FA6), |b| b.cover(self.dw, self.dh)),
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
        self.draw_scene_in(buf, stride, Rect::new(0, 0, self.dw, self.dh));
    }

    /// Ridisegna la scena solo dentro `clip` (pixel del dispositivo).
    fn draw_scene_in(&mut self, buf: &mut [u32], stride: usize, clip: Rect) {
        // Sfondo: copia diretta riga per riga.
        {
            let dw = self.dw as usize;
            let (x0, x1) = (clip.x as usize, clip.r() as usize);
            let wall = self.wallpaper();
            for y in clip.y as usize..clip.b() as usize {
                buf[y * stride + x0..y * stride + x1].copy_from_slice(&wall.px[y * dw + x0..y * dw + x1]);
            }
        }
        let scale = self.scale;
        let (dw, dh) = (self.dw, self.dh);
        // I caratteri vanno al pittore; chi misura il testo mentre si disegna usa il suo.
        let mut fonts = core::mem::replace(&mut self.fonts, Fonts::empty());
        if let Some(g) = fonts.celle.as_mut() {
            g.clear(clip);
        }
        {
            let mut p = Painter::new(buf, dw, dh, stride, scale, Some(&mut fonts));
            p.set_clip_dev(clip);
            // Senza puntatore (tocco, console, terminale) niente evidenziazione al passaggio; nei
            // menu e nei trascinamenti la posizione resta: è la scelta, o il dito.
            let at = (self.mx, self.my);
            if !self.ingressi.puntatore && matches!(self.drag, Drag::None) && !matches!(self.overlay, Overlay::Context | Overlay::Menu(_)) {
                (self.mx, self.my) = (-99, -99);
            }
            self.paint(&mut p);
            (self.mx, self.my) = at;
        }
        if let Some(g) = fonts.celle.as_mut() {
            g.settle(clip, buf, stride);
        }
        self.fonts = fonts;
        self.fonts.trim();
        self.icons.trim();
    }

    fn paint(&mut self, p: &mut Painter) {
        if self.overlay == Overlay::Lock {
            self.paint_lock(p);
            return;
        }
        if self.cfg.desktop_icons {
            self.paint_desk_icons(p);
        }
        // Finestre, con l'eventuale scorrimento tra scrivanie.
        let ox = p.ox;
        if let Some((from, t0)) = self.space_anim {
            let t = ease((self.now.wrapping_sub(t0) * 1024 / self.cfg.anim_ms.max(1)) as i32, false);
            let dir = if self.space > from { 1 } else { -1 };
            let shift = p.d(self.w) * (1024 - t) / 1024 * dir;
            p.ox = ox - p.d(self.w) * dir + shift;
            self.paint_windows(p, from);
            p.ox = ox + shift;
            self.paint_windows(p, self.space);
            p.ox = ox;
        } else if self.overlay != Overlay::Mission {
            self.paint_windows(p, self.space);
        }
        if let Some(s) = self.snap_preview {
            p.frost(s, self.win_rad(), rgba(0xFFFFFF, 60));
            p.stroke(s, self.win_rad(), 1, rgba(0xFFFFFF, 160));
        }
        self.paint_join(p);
        if self.overlay == Overlay::Mission {
            self.paint_mission(p);
        }
        if self.overlay == Overlay::Launchpad {
            self.paint_launchpad(p);
        } else if self.dock_visible() {
            self.paint_dock(p);
        } else if self.lineetta() && self.overlay != Overlay::Lock {
            // La lineetta: sul foglio davanti la striscia è del suo colore, sull'Inizio resta lo sfondo.
            let (w, h, th) = (self.w, self.h, self.th);
            if self.top_index().is_some() && self.overlay == Overlay::None {
                p.fill(Rect::new(0, h - LINEETTA, w, LINEETTA), th.window);
            }
            p.rrect(Rect::new(w / 2 - 56, h - LINEETTA / 2 - 2, 112, 4), 2, th.text);
        }
        if self.bar_visible() {
            self.paint_bar(p);
        }
        self.paint_closed(p);
        self.paint_cartellini(p);
        self.paint_full_hint(p);
        self.paint_toasts(p);
        self.paint_lettore(p);
        match self.overlay {
            Overlay::Menu(_) | Overlay::Context => self.paint_menu(p),
            Overlay::Spotlight => self.paint_spotlight(p),
            Overlay::Control => self.paint_control(p),
            Overlay::Notifications => self.paint_notifications(p),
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
        // Fotocamera accesa: la disegna il sistema, sopra tutto, e nessuna app la copre.
        if crate::apps::camera::accesa() && self.acceso().is_empty() {
            let (th, t) = (self.th, crate::lang::tr("Fotocamera accesa"));
            let fs = th.fs_small;
            let r = Rect::new(0, if self.bar_visible() { th.bar_h } else { 0 } + 4, p.text_w(fs, t) + fs * 2 + 12, fs * 3 / 2 + 6);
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
                p.text_fit(tx + 1, lr.y + 2, th.fs_small, &n.name, rgba(0, 150), lr.w, Weight::Medium);
            }
            p.text_fit(tx, lr.y + 1, th.fs_small, &n.name, rgb(0xFFFFFF), lr.w, Weight::Medium);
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
            match anim {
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
                        AnimKind::Minimize => {
                            let e = ease(t, false);
                            (f.lerp(&icon_box(a.icon, f), e), 255 - (t * 200 / 1024))
                        }
                    };
                    let old = (p.s, p.ox, p.oy, p.opacity);
                    xform(p, f, target);
                    p.opacity = alpha.clamp(0, 255) as u32;
                    self.paint_window(p, i, focus);
                    p.s = old.0;
                    p.ox = old.1;
                    p.oy = old.2;
                    p.opacity = old.3;
                }
            }
        }
    }

    fn paint_window(&mut self, p: &mut Painter, i: usize, focus: bool) {
        let th = self.th;
        let f = self.wins[i].frame;
        // Sul telefono a tocco la pagina va da bordo a bordo: niente angoli, alone né bordo.
        let full = self.wins[i].full || self.pollice();
        if self.bare(i) {
            let old = p.clip_to(f);
            let mut cx = ctx!(self);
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
        let sotto = sotto_angoli(p, f, rad);
        p.rrect(f, rad, th.window);
        // L'intestazione per prima: decide se la riga degli strumenti sale (barra unica).
        let old = p.clip_to(f);
        // I campi di testo ricordano dove sono: chi non si ridisegna non prende più clic.
        self.wins[i].app.cerca_mut().into_iter().for_each(|c| drop(c.vista.take()));
        self.wins[i].app.campi().into_iter().for_each(|c| drop(c.vista.take()));
        let tip = if seal { self.paint_head(p, i, focus) } else { None };
        let (e, t) = self.su_e(i);
        // Contenuto sotto la barra del titolo, o sotto intestazione e barra dei comandi.
        let tbh = self.top_h(i);
        // Contenuto: ritaglio arrotondato approssimato dal rettangolo.
        let content = Rect::new(f.x, f.y + tbh, f.w, f.h - tbh - self.foot_h(i));
        let lights_w = self.chrome_w(&f);
        let cfg = self.cfg;
        let has_tool = self.wins[i].app.has_toolbar();
        {
            let mut cx = ctx!(self);
            // Barra del titolo (q001-q004).
            if seal {
                // Intestazione (Carta e luce): la disegna il sistema (`paint_head`), la barra dei
                // comandi dell'app sta sotto.
                let hh = th.head_h;
                if has_tool && self.wins[i].app.head_tool() {
                    let (z, l) = (self.wins[i].zone, self.wins[i].lead);
                    self.wins[i].app.toolbar(&mut cx, p, z);
                    if l.w > 0 {
                        self.wins[i].app.toolbar_lead(&mut cx, p, l);
                    }
                } else if has_tool && e < 1024 {
                    // Barra unica: salendo scivola sotto l'intestazione, col contenuto.
                    let row = Rect::new(f.x, f.y + tbh - th.title_h, f.w, th.title_h);
                    let oc = p.clip_to(Rect::new(f.x, f.y + hh, f.w, tbh - hh));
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
            // Barra unica: l'app a comandi disegna più in alto e la sua riga scivola sotto
            // l'intestazione; lassù le voci compaiono nell'ultimo terzo, quando i verbi sono passati.
            // Scendendo (non ci stanno più) spariscono subito, per non coprire titolo e verbi.
            let area = match self.wins[i].unica.filter(|_| e > 0 && !has_tool) {
                Some((.., v)) => Rect::new(content.x, content.y - v[4] * e / 1024, content.w, content.h + v[4] * e / 1024),
                None => content,
            };
            let (oc, fa) = (p.clip_to(content), focus && !self.wins[i].cerca);
            p.dietro = !focus;
            self.wins[i].app.draw(&mut cx, p, area, fa);
            p.dietro = false;
            p.restore(oc);
            // Le voci con le misure vere (al primo disegno l'app non le aveva ancora), per il clic.
            let w = &mut self.wins[i];
            if let (Some(u), Some(v)) = (w.unica.as_mut(), w.app.riga(p, &th)) {
                u.3 = v;
            }
            if let Some((_, _, b, _)) = self.wins[i].unica.filter(|u| u.0 && t > 640 && !self.wins[i].sopra) {
                let (o, r) = (p.opacity, Rect::new(f.x + b.x, f.y + b.y, b.w, b.h));
                p.opacity = ((t - 640) * 255 / 384) as u32;
                if has_tool {
                    self.wins[i].app.toolbar(&mut cx, p, r);
                } else {
                    self.wins[i].app.draw_riga(&mut cx, p, r);
                }
                p.opacity = o;
            }
            self.paint_foot(p, i);
            // Cartellino dei tasti a sola icona dell'app, come quello dei verbi.
            let tip = tip.or_else(|| self.cartellino_at(self.mx, self.my).filter(|_| p.s >= 200 && self.overlay == Overlay::None && self.win_at(self.mx, self.my) == Some(i)));
            if let Some(t) = tip {
                self.paint_tip(p, t);
            }
            p.restore(old);
        }
        angoli(p, f, rad, &sotto);
        if !full {
            p.stroke(f, rad, 1, if th.dark { rgba(0xFFFFFF, 30) } else { rgba(0x000000, 30) });
        }
        // Pulsanti della finestra (q005-q007, q019, q020); sul telefono tutto nella riga del titolo.
        if seal {
            if !self.pollice() && !self.slim(i) {
                self.paint_seal(p, i, focus);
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
        if !self.wins[i].full {
            // Presa: sei puntini tondi a triangolo, il primo a 6 dalla curva dell'angolo.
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
        let fg = th.text;
        let st = self.status_rects(p);
        // Tre aspetti a scelta (Impostazioni › Aspetto): isole, una barra unica, isole trasparenti.
        let stile = if full.is_some() { 1 } else { self.cfg.isole };
        if stile == 1 && full.is_none() {
            p.fill(Rect::new(0, 0, self.w, bh), fade(th.window, 240));
            p.fill(Rect::new(0, bh - 1, self.w, 1), th.sep);
        }
        // Trasparente (Ivan 21/12/2026): niente isole né barra, tutte le voci sullo sfondo.
        let isola = |p: &mut Painter, r: Rect| match stile {
            1 | 2 => {}
            _ => {
                p.rrect(r, r.h / 2, th.window);
                p.stroke(r, r.h / 2, 1, th.sep);
            }
        };
        let e = self.isola_e();
        let items = self.bar_items_ex(p, e > 0);
        let fr = self.freccia_ora(p);
        let fx = fr.map_or(0, |f| f.x);
        let open = e > 0;
        let [ia, io, is] = isole_da(&items, fr, &st);
        isola(p, ia);
        let menus = self.app_menus();
        let clip = if fr.is_some() { p.clip_to(Rect::new(0, 0, fx, bh)) } else { p.clip_dev() };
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
            let col = self.pillola(p, r, self.overlay == Overlay::Menu(k), &th, fg);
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
            p.text_b(g.r() + 8, ty, th.fs, name, fg);
            if open && stile != 2 {
                p.fill(Rect::new(r.r() + 2, r.y + r.h / 4, 1, r.h / 2), th.sep);
            }
        }
        p.restore(clip);
        if let Some(f) = fr {
            self.pillola(p, f, false, &th, fg);
            // La freccia si gira come una pagina: la punta passa da destra a sinistra.
            let (cx, cy, s) = (f.cx() * 16, f.cy() * 16, 40 - 80 * e / 1024);
            p.seg(cx - s, cy - 64, cx + s, cy, 26, th.text2);
            p.seg(cx + s, cy, cx - s, cy + 64, 26, th.text2);
        }
        isola(p, io);
        isola(p, is);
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
            self.pillola(p, f, false, &th, fg);
            let c = bh / 2 - 2;
            draw_sym(p, &mut self.icons, if self.stato_lungo { Sym::Chevron } else { Sym::Back }, f.centered(c, c), th.text2);
        }
        if st[3].w > 0 {
            let ic = (bh * 55 / 100).max(8);
            self.pillola(p, st[3], false, &th, fg);
            draw_sym(p, &mut self.icons, Sym::Power, st[3].centered(ic, ic), fg);
        }
        let clock = self.clock_text();
        let y = (bh - th.fs * 5 / 4) / 2;
        if self.cfg.clock_center || self.cfg.status_pill {
            let ic = (bh * 55 / 100).max(8);
            let c = st[0];
            let fc = self.pillola(p, c.inset_xy(-4, 0), self.overlay == Overlay::Notifications, &th, fg);
            p.text_m(c.x + 8, y, th.fs, &clock, fc);
            // Pallino corallo: ci sono avvisi.
            if !self.notifs.is_empty() && self.cfg.clock_center {
                p.circle(c.r() - 6, bh / 2, 3, th.red);
            }
            let fs = self.pillola(p, st[2], self.overlay == Overlay::Spotlight, &th, fg);
            draw_sym(p, &mut self.icons, Sym::Search, st[2].centered(ic, ic), fs);
            let pr = st[1];
            if self.cfg.status_pill {
                // Con le Regolazioni aperte la pillola è d'inchiostro, come la sezione aperta dell'isola dell'app.
                let fg = self.pillola(p, pr, self.overlay == Overlay::Control, &th, fg);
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
                for sy in [if self.wifi { Sym::Wifi } else { Sym::Airplane }, Sym::Volume] {
                    draw_sym(p, &mut self.icons, sy, Rect::new(x, (bh - ic) / 2, ic, ic), fg);
                    x += ic + 6;
                }
                let pct = self.battery.filter(|_| self.cfg.batt_pct).map(|b| format!("{b}%")).unwrap_or_default();
                let tw = p.text(x, (bh - th.fs_small * 5 / 4) / 2, th.fs_small, &pct, fg);
                draw_sym(p, &mut self.icons, Sym::Battery, Rect::new(x + tw + 3, (bh - ic) / 2, ic, ic), fg);
            } else {
                draw_sym(p, &mut self.icons, Sym::Control, pr.centered(ic, ic), fg);
            }
            // I tavoli non si vedono nella barra (come il Mac): Super+Tab o Super+Ctrl+frecce.
            return;
        }
        p.text_m(st[0].x + 8, y, th.fs, &clock, fg);
        let ic = (bh * 55 / 100).max(8);
        draw_sym(p, &mut self.icons, Sym::Control, st[1].centered(ic, ic), fg);
        draw_sym(p, &mut self.icons, Sym::Search, st[2].centered(ic, ic), fg);
        draw_sym(p, &mut self.icons, if self.wifi { Sym::Wifi } else { Sym::Airplane }, st[3].centered(ic, ic), if self.wifi { fg } else { fade(fg, 120) });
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
                if let Some((_, t0)) = self.bounce.iter().find(|b| b.0 == *k) {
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
            let tw = p.text_w(th.fs, &label);
            let lr = match self.cfg.dock {
                DockPos::Left => Rect::new(r.r() + 12, r.cy() - 12, tw + 20, 24),
                DockPos::Top => Rect::new(r.cx() - tw / 2 - 10, r.b() + 10, tw + 20, 24),
                _ => Rect::new(r.cx() - tw / 2 - 10, r.y - 34, tw + 20, 24),
            };
            p.shadow(lr, 6, 8, 2, rgba(0, 60));
            p.rrect(lr, 6, if th.dark { rgba(0x22355A, 245) } else { rgba(0xF6F6F8, 245) });
            p.text(lr.x + 10, lr.y + (24 - th.fs * 5 / 4) / 2, th.fs, &label, th.text);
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
        if tel && matches!(self.overlay, Overlay::None | Overlay::Context) && self.top_index().is_some() {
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
            let tw = p.text_m(a.x + 12, ty, th.fs, &name, fg);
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
        p.text_m(c.x + 12, ty, th.fs, &clock, fg);
        if !self.notifs.is_empty() {
            p.circle(c.r() - 6, bh / 2, 3, fg);
        }
        let on_s = self.overlay == Overlay::Control || hot(&st, self);
        p.rrect(st, st.h / 2, if on_s { th.hover } else { 0 });
        let ic = (bh * 55 / 100).max(8);
        let mut x = st.x + 12;
        let mut syms = vec![if self.wifi { Sym::Wifi } else { Sym::Airplane }, Sym::Volume, Sym::Battery];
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
                        p.rrect(Rect::new(r.cx() - lw / 2, bar.b() - 4, lw, 2), 1, c);
                        if n > 1 {
                            p.circle(r.r() - 3, r.y + 4, 3, th.accent);
                        }
                    }
                    if let Some((_, t0)) = self.bounce.iter().find(|b| b.0 == *k) {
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
            let tw = p.text_w(th.fs_small, &label);
            let lr = Rect::new((r.cx() - tw / 2 - 8).clamp(4, self.w - tw - 20), bar.y - 30, tw + 16, 22);
            self.panel(p, lr, 6);
            p.text(lr.x + 8, lr.y + (22 - th.fs_small * 5 / 4) / 2, th.fs_small, &label, th.text);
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
                    p.text_fit(r.x + 12 + ik, ty, th.fs_small, &title, fg, r.w - ik - 18, if on { Weight::Medium } else { Weight::Regular });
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
            let tw = p.text_w(th.fs_small, &label);
            let lr = Rect::new((r.cx() - tw / 2 - 8).clamp(4, self.w - tw - 20), bar.y - 28, tw + 16, 22);
            self.panel(p, lr, 6);
            p.text(lr.x + 8, lr.y + (22 - th.fs_small * 5 / 4) / 2, th.fs_small, &label, th.text);
        }
    }

    /// Le tre isole in basso: di carta come quelle in alto, su una barra unica o senza niente
    /// (trasparente: voci chiare o scure secondo quel che c'è sotto). A tutto schermo salgono sopra il
    /// foglio, sempre di carta e con l'ombra. Al centro pillole col nome (d'inchiostro quella davanti)
    /// o tessere con la linea (un foglio) o i pallini (di più); sopra, i pallini dei tavoli.
    fn paint_isole_basso(&mut self, p: &mut Painter) {
        let th = self.th;
        self.nomi_w = self.wins.iter().map(|w| (w.id, p.text_w_ex(th.fs, &w.app.title(&self.fs), crate::text::Face::Ui, Weight::Medium))).collect();
        let (items, isole) = self.horizon_isole();
        let sopra = self.fullscreen_active();
        let stile = if sopra { 0 } else { self.cfg.isole };
        if stile == 1 {
            p.fill(Rect::new(0, self.h - 56, self.w, 56), fade(th.window, 240));
            p.fill(Rect::new(0, self.h - 56, self.w, 1), th.sep);
        }
        // Colore dei segni e quello sotto la pillola davanti, isola per isola.
        let tinte = isole.map(|q| match stile {
            2 if chiaro_sotto(p, q) => (rgb(0x0D1B2E), rgb(0xFFFCF7)),
            2 => (rgb(0xFFFCF7), rgb(0x0D1B2E)),
            _ => (th.text, th.window),
        });
        for q in isole.into_iter().filter(|q| stile == 0 && q.w > 0) {
            if sopra {
                p.shadow(q.inset(4), 22, 20, 6, rgba(th.shadow, if th.dark { 150 } else { 90 }));
            }
            p.rrect(q, 22, th.window);
            p.stroke(q, 22, 1, th.sep);
        }
        let top = self.top_index().map(|i| self.wins[i].id);
        let top_k = self.top_index().map(|i| self.wins[i].app.kind());
        let mut tip: Option<(Rect, &str)> = None;
        for &(it, r) in &items {
            let (fg, inv) = tinte[isole.iter().position(|q| q.contains(r.cx(), r.cy())).unwrap_or(1)];
            let muto = if stile == 2 { fade(fg, 150) } else { th.text3 };
            let hot = self.overlay == Overlay::None && r.contains(self.mx, self.my);
            let davanti = matches!(it, DockItem::Sheet(id) if top == Some(id) && r.w > 36) || it == DockItem::Launchpad && self.overlay == Overlay::Launcher;
            if davanti {
                p.rrect(r, 18, fg);
            } else if hot || self.anteprima.is_some_and(|a| a.0 == it && a.2) {
                p.rrect(r, 18, if stile == 2 { fade(fg, 40) } else { th.hover });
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
                        let c = if davanti { inv } else if min { muto } else { fg };
                        let title = self.wins[i].app.title(&self.fs);
                        p.text_fit(g.r() + 8, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &title, c, r.r() - g.r() - 22, if davanti { Weight::Medium } else { Weight::Regular });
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
        // Tavoli: niente isola, chiari o scuri secondo lo sfondo.
        let pt = self.pallini_tavoli();
        if let (Some(a), Some(b)) = (pt.first(), pt.last()) {
            let c = if chiaro_sotto(p, a.1.union(&b.1)) { rgb(0x0D1B2E) } else { rgb(0xFFFCF7) };
            for (s, q) in pt {
                p.rrect(q, 3, if s == self.space { c } else { fade(c, 140) });
            }
        }
        if let Some((r, label)) = tip {
            let tw = p.text_w(th.fs_small, label);
            let lr = Rect::new((r.cx() - tw / 2 - 9).clamp(6, self.w - tw - 24), r.y - 10 - 28, tw + 18, 22);
            self.paper(p, lr, 11);
            p.text(lr.x + 9, lr.y + (22 - th.fs_small * 5 / 4) / 2, th.fs_small, label, th.text);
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
            let (old, oc) = ((p.s, p.ox, p.oy), p.clip_to(b));
            let focus = self.top_index() == Some(i);
            xform(p, f, t);
            self.paint_window(p, i, focus);
            (p.s, p.ox, p.oy) = old;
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
        let th = &self.th;
        p.shadow(r, rad, 12, 2, rgba(th.shadow, if th.dark { 150 } else { 110 }));
        p.rrect(r, rad, th.window);
        p.stroke(r, rad, 1, th.sep);
    }

    fn paint_menu(&mut self, p: &mut Painter) {
        let th = self.th;
        let (r, rows, nb) = self.menu_layout(p);
        if self.menu_veil {
            p.fill(Rect::new(0, 0, self.w, self.h), fade(th.window, 230));
        }
        self.paper(p, r, th.radius);
        let old = p.clip_to(r.inset(2));
        // Il primo verbo di un oggetto («Apri») è quello del doppio clic: in grassetto, come sempre.
        let lb = rows.len() - nb;
        let first = rows.first().map(|&(_, i)| i).filter(|&i| self.overlay == Overlay::Context && self.menu_items[i].dir == 0);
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
            let (aperta, qui) = (self.accanto.is_some() && self.overlay == Overlay::Context, rr.contains(self.mx, self.my));
            let hot = it.enabled && qui && (!aperta || it.id == APRI_CON);
            let fg = if !it.enabled { th.text3 } else if hot { rgb(0xFFFFFF) } else { th.text };
            let y = rr.y + (rr.h - th.fs * 5 / 4) / 2;
            if hot {
                p.rrect(rr, rr.h / 2, th.accent);
            } else if aperta && it.id == APRI_CON {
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
            if it.checked {
                draw_sym(p, &mut self.icons, Sym::Check, Rect::new(rr.x + 5, rr.cy() - 6, 12, 12), fg);
            }
            p.text_ex(rr.x + 22, y, th.fs, &it.label, fg, crate::text::Face::Ui, if first == Some(i) { Weight::Bold } else { Weight::Regular });
            if !it.key.is_empty() {
                let kw = p.text_w(th.fs - 1, it.key);
                p.text(rr.r() - kw - 12, y + 1, th.fs - 1, it.key, if hot { fg } else { th.text3 });
            }
            if it.id == APRI_CON && self.overlay == Overlay::Context {
                draw_sym(p, &mut self.icons, Sym::Chevron, Rect::new(rr.r() - 20, rr.cy() - 4, 8, 8), if hot { fg } else { th.text3 });
            }
        }
        p.restore(old);
        self.paint_accanto(p);
        if let Some((cx, t)) = tip {
            let (fs, w) = (th.fs_small, p.text_w(th.fs_small, &t) + 20);
            let ty = if r.y >= fs + 16 { r.y - fs - 14 } else { r.b() + 4 };
            let tr = Rect::new((cx - w / 2).clamp(2, self.w - w - 2), ty, w, fs + 10);
            p.rrect(tr, tr.h / 2, th.text);
            p.text_center(tr, fs, &t, th.window, Weight::Medium);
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

    fn paint_spotlight(&mut self, p: &mut Painter) {
        let th = self.th;
        let r = self.search_rect();
        let res = self.search_results();
        let total = if res.is_empty() { r } else { Rect::new(r.x, r.y, r.w, r.h + 16 + (res.len() as i32 * 36).max(if self.cfg.search_preview { 220 } else { 0 })) };
        self.panel(p, total, 14);
        let k = 22;
        draw_sym(p, &mut self.icons, Sym::Search, Rect::new(r.x + 18, r.y + (r.h - k) / 2, k, k), th.text2);
        let fs = th.fs * 3 / 2;
        let ty = r.y + (r.h - fs * 5 / 4) / 2;
        if self.query.text.is_empty() {
            p.text(r.x + 52, ty, fs, "Cerca app, file e comandi", th.text3);
            p.fill(Rect::new(r.x + 51, r.y + 14, 2, r.h - 28), th.accent);
        } else {
            let w = p.text(r.x + 52, ty, fs, &self.query.text, th.text);
            p.fill(Rect::new(r.x + 53 + w, r.y + 14, 2, r.h - 28), th.accent);
        }
        if !res.is_empty() {
            p.fill(Rect::new(r.x, r.b(), r.w, 1), th.sep);
        }
        let rows = self.search_rows();
        for (i, (ic, t, sub, _)) in res.iter().enumerate() {
            let rr = rows[i];
            let sel = i == self.search_sel;
            if sel {
                p.rrect(rr, 7, th.accent);
            }
            draw_app(p, &mut self.icons, *ic, Rect::new(rr.x + 6, rr.y + 4, 28, 28));
            let fg = if sel { rgb(0xFFFFFF) } else { th.text };
            let tw = p.text_fit(rr.x + 42, rr.y + (36 - th.fs * 5 / 4) / 2, th.fs, t, fg, rr.w / 2, Weight::Medium);
            p.text_fit(rr.x + 54 + tw, rr.y + (36 - th.fs_small * 5 / 4) / 2 + 1, th.fs_small, sub, if sel { rgba(0xFFFFFF, 200) } else { th.text3 }, rr.w - tw - 70, Weight::Regular);
        }
        // Anteprima laterale del risultato scelto (q045).
        if self.cfg.search_preview && !res.is_empty() && !rows.is_empty() {
            let pv = Rect::new(rows[0].r() + 8, rows[0].y, total.r() - rows[0].r() - 16, total.b() - rows[0].y - 8);
            p.fill(Rect::new(pv.x - 5, pv.y, 1, pv.h), th.sep);
            if let Some((ic, t, sub, hit)) = res.get(self.search_sel.min(res.len() - 1)).cloned() {
                self.paint_preview(p, pv, ic, &t, &sub, hit);
            }
        }
    }

    /// Anteprima di un risultato: foto, copertina, testo con la riga trovata, icona.
    fn paint_preview(&mut self, p: &mut Painter, r: Rect, ic: AppIcon, title: &str, sub: &str, hit: SearchHit) {
        let th = self.th;
        let big = Rect::new(r.x + 10, r.y + 8, r.w - 20, (r.h * 55 / 100).max(40));
        match hit {
            SearchHit::File(f) if self.fs.exists(f) => {
                let n = self.fs.node(f).clone();
                match &n.kind {
                    Kind::Image { .. } | Kind::Video { .. } | Kind::Audio { .. } => {
                        let (aw, ah) = if matches!(n.kind, Kind::Audio { .. }) { (1, 1) } else { aspect(&self.fs, f) };
                        let k = (big.w * 1024 / aw.max(1)).min(big.h * 1024 / ah.max(1));
                        let ir = big.centered(aw * k / 1024, ah * k / 1024);
                        let d = p.dev(ir);
                        let b = self.thumbs.get(&self.fs, f, d.w.max(1), d.h.max(1)).clone();
                        p.image(&b, ir, 6);
                    }
                    Kind::Text(t) | Kind::Code(t) => {
                        p.rrect(big, 6, th.field);
                        let q = crate::fs::lower(self.query.text.trim());
                        let oc = p.clip_to(big.inset(8));
                        let mono = matches!(n.kind, Kind::Code(_));
                        for (i, l) in t.lines().take(14).enumerate() {
                            let y = big.y + 8 + i as i32 * (th.fs_small + 4);
                            let found = !q.is_empty() && crate::fs::lower(l).contains(&q);
                            if found {
                                p.fill(Rect::new(big.x + 4, y - 1, big.w - 8, th.fs_small + 4), fade(th.accent, 60));
                            }
                            let face = if mono { crate::text::Face::Mono } else { crate::text::Face::Ui };
                            p.text_ex(big.x + 10, y, th.fs_small, l, th.text, face, Weight::Regular);
                        }
                        p.restore(oc);
                    }
                    _ => draw_app(p, &mut self.icons, ic, big.centered(big.h.min(96), big.h.min(96))),
                }
                let y = big.b() + 10;
                p.text_fit(r.x + 10, y, th.fs, title, th.text, r.w - 20, Weight::Bold);
                let info = format!("{} — {}", n.type_name(), crate::fs::human_size(n.size));
                p.text_fit(r.x + 10, y + th.fs + 6, th.fs_small, &info, th.text2, r.w - 20, Weight::Regular);
                let path = self.fs.path(n.parent);
                p.text_fit(r.x + 10, y + th.fs * 2 + 10, th.fs_small, &path, th.text3, r.w - 20, Weight::Regular);
            }
            SearchHit::Calc => {
                p.text_center(Rect::new(r.x, r.y + r.h / 3, r.w, th.fs * 3), th.fs * 2, title, th.text, Weight::Bold);
            }
            // Comando: cosa fa (elenco dei verbi), tasto e menu.
            SearchHit::Cmd(_, verb) => {
                let k = (r.h / 4).clamp(24, 64);
                draw_app(p, &mut self.icons, ic, Rect::new(r.x + 10, r.y + 10, k, k));
                let mut y = r.y + 20 + k;
                p.text_fit(r.x + 10, y, th.fs, title, th.text, r.w - 20, Weight::Bold);
                y += th.fs + 10;
                let mut line = String::new();
                for w in crate::verbs::of(verb).0.split(' ') {
                    let next = if line.is_empty() { w.to_string() } else { format!("{} {}", line, w) };
                    if !line.is_empty() && p.text_w(th.fs_small, &next) > r.w - 20 {
                        p.text(r.x + 10, y, th.fs_small, &line, th.text2);
                        y += th.fs_small + 6;
                        line = w.to_string();
                    } else {
                        line = next;
                    }
                }
                p.text(r.x + 10, y, th.fs_small, &line, th.text2);
                p.text_fit(r.x + 10, y + th.fs_small + 12, th.fs_small, sub, th.text3, r.w - 20, Weight::Regular);
            }
            _ => {
                let k = big.h.min(96);
                draw_app(p, &mut self.icons, ic, big.centered(k, k));
                p.text_center(Rect::new(r.x, big.b() + 6, r.w, th.fs + 8), th.fs, title, th.text, Weight::Bold);
                p.text_center(Rect::new(r.x, big.b() + 8 + th.fs + 6, r.w, th.fs + 8), th.fs_small, sub, th.text2, Weight::Regular);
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
        let (bh, fs) = (self.th.fs_small * 5 / 4, th.fs_small - 1);
        for (q, k) in tiles {
            let hot = q.contains(self.mx, self.my) && matches!(self.drag, Drag::None);
            let foc = self.cfoc == k;
            let (on, sy) = match k {
                1 => (self.wifi, Sym::Wifi),
                2 => (self.bt, Sym::Bluetooth),
                3 => (self.airplane, Sym::Airplane),
                4 => (self.focus_mode, Sym::BellOff),
                5 => (th.dark, Sym::Moon),
                6 => (self.cfg.contrasto, Sym::Eye),
                7 => (self.lente > 4, Sym::Zoom),
                8 => (self.rec.is_some(), Sym::Capture),
                13 => (false, Sym::Prev),
                14 => (true, if self.media.playing { Sym::Pause } else { Sym::Play }),
                15 => (false, Sym::Next),
                20 => (false, Sym::Gear),
                21 => (false, Sym::Lock),
                10 | 11 => {
                    self.cursore(p, q, k, hot, foc);
                    continue;
                }
                _ => {
                    // Il brano: copertina, titolo e autore; sotto la riga del tempo.
                    let art = Rect::new(q.x, q.y, 48, 48);
                    match self.media.track.filter(|&t| self.fs.exists(t)) {
                        Some(tr) => {
                            let d = p.dev(art);
                            let b = self.thumbs.get(&self.fs, tr, d.w, d.h);
                            p.image(b, art, 12);
                        }
                        None => draw_app(p, &mut self.icons, AppIcon::Music, art),
                    }
                    let tx = art.r() + 11;
                    p.text_fit(tx, q.y + 6, th.fs, &self.media.title.clone(), th.text, q.r() - tx, Weight::Bold);
                    p.text_fit(tx, q.y + 10 + th.fs, th.fs_small, &self.media.artist.clone(), th.text2, q.r() - tx, Weight::Regular);
                    let y = q.b() + 10;
                    let m = |ms: u32| format!("{}:{:02}", ms / 60000, ms / 1000 % 60);
                    let (a, b) = (m(self.media.pos), m(self.media.dur));
                    let aw = p.text(r.x + 14, y, fs, &a, th.text2);
                    let bw = p.text_w(fs, &b);
                    p.text(r.r() - 14 - bw, y, fs, &b, th.text2);
                    let l = Rect::new(r.x + 23 + aw, y + bh / 2 - 2, r.w - 46 - aw - bw, 4);
                    p.rrect(l, 2, off);
                    p.rrect(Rect::new(l.x, l.y, (l.w as u32 * self.media.pos / self.media.dur.max(1)).min(l.w as u32) as i32, 4), 2, th.text);
                    continue;
                }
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
        // Un filo sotto gli strumenti, poi la batteria in fondo.
        if let Some(t) = self.control_layout().1.iter().find(|e| e.1 == 6).filter(|_| self.media.track.is_some() || self.battery.is_some()) {
            p.fill(Rect::new(r.x + 18, t.0.b() + 16, r.w - 36, 1), th.sep);
        }
        if let Some(b) = self.battery {
            let y = r.b() - 26;
            draw_sym(p, &mut self.icons, Sym::Battery, Rect::new(r.x + 16, y, 16, 16), th.text2);
            p.text(r.x + 40, y + (16 - th.fs_small * 5 / 4) / 2, th.fs_small, &format!("{b}%"), th.text2);
        }
        p.oy = oy;
        p.opacity = old;
    }

    /// Cursore delle Regolazioni: una riga sottile e il pomello, un cerchio pieno col suo segno;
    /// trascinando il segno lascia il posto al numero, a zero il cerchio è grigio (suono spento).
    fn cursore(&mut self, p: &mut Painter, r: Rect, k: u8, hot: bool, foc: bool) {
        let th = self.th;
        let v = if k == 10 { self.brightness } else { self.media.volume }.clamp(0, 1000);
        let giu = matches!(self.drag, Drag::Slider(j, _) if j == k);
        let off = mix(th.window, th.text, if th.dark { 34 } else { 26 });
        let (d, tk) = (if hot || giu || foc { 34 } else { 30 }, if hot || giu { 8 } else { 6 });
        let (cx, cy) = (r.x + 15 + (r.w - 30) * v / 1000, r.cy());
        p.rrect(Rect::new(r.x, cy - tk / 2, r.w, tk), tk / 2, off);
        p.rrect(Rect::new(r.x, cy - tk / 2, cx - r.x, tk), tk / 2, th.accent);
        if foc {
            p.circle(cx, cy, d / 2 + 5, th.accent);
        }
        p.circle(cx, cy, d / 2 + 3, th.window);
        let (bg, fg) = if v == 0 { (off, th.text) } else { (th.accent, th.on(th.accent)) };
        p.circle(cx, cy, d / 2, bg);
        if giu {
            let n = format!("{}", (v + 5) / 10);
            let tw = p.text_w_ex(th.fs_small, &n, crate::text::Face::Ui, Weight::Bold);
            p.text_b(cx - tw / 2, cy - th.fs_small * 5 / 8, th.fs_small, &n, fg);
        } else {
            let sy = match (k, v) {
                (10, _) => Sym::Sun,
                (_, 0) => Sym::Mute,
                (_, 1..=499) => Sym::VolumeLow,
                _ => Sym::Volume,
            };
            draw_sym(p, &mut self.icons, sy, Rect::new(cx - d / 4, cy - d / 4, d / 2, d / 2), fg);
        }
    }

    fn paint_notifications(&mut self, p: &mut Painter) {
        if self.cfg.notif_top {
            return self.paint_gnotif(p);
        }
        let th = self.th;
        let t = ease((self.now.wrapping_sub(self.overlay_t0) * 1024 / 260).min(1024) as i32, self.cfg.spring);
        let r0 = self.notif_rect();
        let r = r0.offset((1024 - t) * (r0.w + 20) / 1024, 0);
        let card = if th.dark { rgba(0x22355A, 215) } else { rgba(0xFFFFFF, 200) };
        // Calendario (q066: mese con il giorno in accento).
        let cal = Rect::new(r.x, r.y, r.w, 200);
        self.panel(p, cal, 16);
        let tm = self.time;
        let title = format!("{} {}", MONTHS_LONG[(tm.month - 1) as usize], tm.year);
        p.text_b(cal.x + 16, cal.y + 12, th.fs, &title, th.text);
        let wd = WEEKDAYS_LONG[weekday(tm.year, tm.month, tm.day)];
        let ww = p.text_w(th.fs, wd);
        p.text(cal.r() - ww - 16, cal.y + 12, th.fs, wd, th.accent);
        let cw = (cal.w - 32) / 7;
        for (i, d) in ["L", "M", "M", "G", "V", "S", "D"].iter().enumerate() {
            p.text(cal.x + 16 + i as i32 * cw + cw / 2 - 4, cal.y + 38, th.fs_small, d, th.text3);
        }
        let first = (weekday(tm.year, tm.month, 1) + 6) % 7;
        for d in 1..=days_in(tm.year, tm.month) {
            let k = first as i32 + d as i32 - 1;
            let cx = cal.x + 16 + (k % 7) * cw + cw / 2;
            let cy = cal.y + 64 + (k / 7) * 22;
            let s = format!("{}", d);
            let sw = p.text_w(th.fs_small, &s);
            if d == tm.day {
                p.circle(cx, cy + 6, 10, th.accent);
            }
            p.text(cx - sw / 2, cy - 1, th.fs_small, &s, if d == tm.day { rgb(0xFFFFFF) } else { th.text });
        }
        // Notifiche raggruppate per app (q040).
        let mut y = cal.b() + 14;
        p.text_b(r.x + 6, y, th.fs, "Notifiche", rgb(0xFFFFFF));
        if !self.notifs.is_empty() {
            p.text(r.r() - 80, y, th.fs_small, "Cancella", rgba(0xFFFFFF, 200));
        }
        y += th.fs + 12;
        if self.notifs.is_empty() {
            let er = Rect::new(r.x, y, r.w, 50);
            self.panel(p, er, 14);
            p.text_center(er, th.fs, "Nessuna notifica", th.text2, Weight::Regular);
            return;
        }
        let mut groups: Vec<AppKind> = Vec::new();
        for n in &self.notifs {
            if !groups.contains(&n.app) {
                groups.push(n.app);
            }
        }
        for g in groups {
            let ns: Vec<Notif> = self.notifs.iter().filter(|n| n.app == g).cloned().collect();
            let h = 62;
            if y + h > r.b() {
                break;
            }
            // Pila: carte dietro per i gruppi con più notifiche.
            if ns.len() > 1 {
                p.rrect(Rect::new(r.x + 10, y + h - 4, r.w - 20, 10), 8, fade(card, 160));
            }
            let cr = Rect::new(r.x, y, r.w, h);
            p.shadow(cr, 14, 10, 2, rgba(0, 40));
            p.rrect(cr, 14, card);
            let n = &ns[0];
            draw_app(p, &mut self.icons, g.icon(), Rect::new(cr.x + 10, cr.y + 12, 36, 36));
            p.text_fit(cr.x + 56, cr.y + 12, th.fs_small, &n.title, th.text, cr.w - 120, Weight::Bold);
            p.text_fit(cr.x + 56, cr.y + 14 + th.fs_small + 2, th.fs_small, &n.body, th.text2, cr.w - 70, Weight::Regular);
            let ago = (self.now.wrapping_sub(n.at) / 60000).min(999);
            let s = if ago == 0 { "ora".to_string() } else { format!("{} min", ago) };
            let sw = p.text_w(th.fs_small - 1, &s);
            p.text(cr.r() - sw - 12, cr.y + 12, th.fs_small - 1, &s, th.text3);
            if ns.len() > 1 {
                let more = format!("+{}", ns.len() - 1);
                p.text(cr.r() - 30, cr.y + 36, th.fs_small - 1, &more, th.text3);
            }
            y += h + 12;
        }
    }

    /// Notifiche e calendario dall'orologio centrale (GNOME): elenco a sinistra, mese a destra.
    fn paint_gnotif(&mut self, p: &mut Painter) {
        let th = self.th;
        let t = ease((self.now.wrapping_sub(self.overlay_t0) * 1024 / 240).min(1024) as i32, self.cfg.spring);
        let r = self.notif_rect().offset(0, (t - 1024) * 16 / 1024);
        let old = p.opacity;
        p.opacity = (t * 255 / 1024).clamp(0, 255) as u32;
        self.panel(p, r, 16);
        let calw = (r.w * 42 / 100).max(240).min(r.w - 40);
        let list = Rect::new(r.x + 12, r.y + 12, r.w - calw - 36, r.h - 24);
        let cal = Rect::new(list.r() + 12, r.y + 12, calw, r.h - 24);
        p.fill(Rect::new(list.r() + 5, r.y + 16, 1, r.h - 32), th.sep);
        // Elenco cronologico (q040).
        let mut y = list.y;
        if self.notifs.is_empty() {
            draw_sym(p, &mut self.icons, Sym::Bell, Rect::new(list.cx() - 24, list.cy() - 40, 48, 48), th.text3);
            p.text_center(Rect::new(list.x, list.cy() + 14, list.w, th.fs + 8), th.fs, "Nessuna notifica", th.text2, Weight::Medium);
        }
        let card = if th.dark { rgba(0xFFFFFF, 18) } else { rgba(0xFFFFFF, 200) };
        for n in self.notifs.clone().iter() {
            let h = 58;
            if y + h > list.b() - 44 {
                break;
            }
            let cr = Rect::new(list.x, y, list.w, h);
            p.rrect(cr, 12, card);
            draw_app(p, &mut self.icons, n.app.icon(), Rect::new(cr.x + 10, cr.y + 11, 36, 36));
            p.text_fit(cr.x + 56, cr.y + 11, th.fs_small, &n.title, th.text, cr.w - 120, Weight::Bold);
            p.text_fit(cr.x + 56, cr.y + 13 + th.fs_small + 2, th.fs_small, &n.body, th.text2, cr.w - 66, Weight::Regular);
            let ago = (self.now.wrapping_sub(n.at) / 60000).min(999);
            let s2 = if ago == 0 { "ora".to_string() } else { format!("{} min", ago) };
            let sw = p.text_w(th.fs_small - 1, &s2);
            p.text(cr.r() - sw - 12, cr.y + 11, th.fs_small - 1, &s2, th.text3);
            y += h + 8;
        }
        let clear = Rect::new(list.x, r.b() - 40, 110, 28);
        ui::button(p, clear, "Cancella", false, &th);
        if list.w >= 300 {
            let bell = Rect::new(list.r() - 140, r.b() - 40, 140, 28);
            p.text(bell.x, bell.y + (28 - th.fs_small * 5 / 4) / 2, th.fs_small, "Silenzio", th.text);
            ui::toggle(p, Rect::new(bell.r() - 36, bell.y, 36, 28), self.focus_mode, &th);
        }
        // Calendario (q066).
        let tm = self.time;
        let wd = WEEKDAYS_LONG[weekday(tm.year, tm.month, tm.day)];
        p.text(cal.x + 8, cal.y + 2, th.fs_small, wd, th.text2);
        let title = format!("{} {} {}", tm.day, MONTHS_LONG[(tm.month - 1) as usize], tm.year);
        p.text_ex(cal.x + 8, cal.y + th.fs_small + 6, th.fs_title, &title, th.text, crate::text::Face::Ui, Weight::Bold);
        let gy = cal.y + th.fs_small + th.fs_title + 22;
        let cw = (cal.w - 16) / 7;
        for (i, d) in ["L", "M", "M", "G", "V", "S", "D"].iter().enumerate() {
            p.text(cal.x + 8 + i as i32 * cw + cw / 2 - 4, gy, th.fs_small, d, th.text3);
        }
        let first = (weekday(tm.year, tm.month, 1) + 6) % 7;
        let rowh = ((cal.b() - gy - 90) / 6).clamp(16, 30);
        for d in 1..=days_in(tm.year, tm.month) {
            let k = first as i32 + d as i32 - 1;
            let cx = cal.x + 8 + (k % 7) * cw + cw / 2;
            let cy = gy + 22 + (k / 7) * rowh;
            let s2 = format!("{}", d);
            let sw = p.text_w(th.fs_small, &s2);
            if d == tm.day {
                p.circle(cx, cy + th.fs_small / 2 + 1, rowh / 2 - 1, th.accent);
            }
            p.text(cx - sw / 2, cy, th.fs_small, &s2, if d == tm.day { th.on(th.accent) } else { th.text });
        }
        // Foglio del giorno: ritagli di dati veri (prossima sveglia, in riproduzione, avvisi in
        // attesa), niente dati di esempio.
        let ev = Rect::new(cal.x, cal.b() - 60, cal.w, 56);
        p.rrect(ev, 12, card);
        p.text_m(ev.x + 12, ev.y + 9, th.fs_small, crate::lang::tr("Foglio del giorno"), th.text);
        let rit = self.ritagli().join(" · ");
        p.text_fit(ev.x + 12, ev.y + 11 + th.fs_small + 2, th.fs_small, &rit, th.text2, ev.w - 24, Weight::Regular);
        p.opacity = old;
    }

    /// Il lettore ha ancora voce da far uscire (il kernel accende la scheda audio solo allora), più
    /// 0,2 s di silenzio: una scheda che si ferma subito perde l'ultimo pezzo della frase.
    pub fn voce_attiva(&self) -> bool {
        !self.parla.is_empty() && self.parla_pos / 3 < self.parla.len() + 3200 || !self.media.sound.is_empty()
    }

    /// La frase è nuova e non ha ancora dato campioni: quella di prima, se suona ancora, si butta.
    pub fn voce_da_capo(&self) -> bool {
        !self.parla.is_empty() && self.parla_pos == 0
    }

    /// Riempie coppie L,R a 48 kHz con la voce del lettore (16 kHz, tra un campione e l'altro una
    /// retta: niente fruscio metallico) più il suono delle app, al volume del sistema.
    pub fn voce_pcm(&mut self, out: &mut [i16]) {
        let vol = self.media.volume.clamp(0, 1000);
        let at = |i: usize| self.parla.get(i).map_or(0, |&x| x as i32);
        for lr in out.chunks_mut(2) {
            let (i, k) = (self.parla_pos / 3, (self.parla_pos % 3) as i32);
            let v = (at(i) * (3 - k) + at(i + 1) * k) / 3;
            for x in lr {
                let app = self.media.sound.pop_front().unwrap_or(0) as i32;
                *x = ((v + app).clamp(-32768, 32767) * vol / 1000) as i16;
            }
            self.parla_pos += 1;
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
        p.text_fit(r.x + 16, r.y + (h - th.fs * 5 / 4) / 2, th.fs, &self.detto, th.window, w - 32, Weight::Medium);
    }

    fn paint_toasts(&mut self, p: &mut Painter) {
        let th = self.th;
        let Some(r) = self.toast_rect() else { return };
        let (n, t0) = self.toasts.last().cloned().unwrap();
        let age = self.now.wrapping_sub(t0) as i32;
        let slide = if age < 300 { ease(age * 1024 / 300, self.cfg.spring) } else if age > 8600 { 1024 - (age - 8600) * 1024 / 400 } else { 1024 };
        let r = r.offset((1024 - slide.clamp(0, 1024)) * (r.w + 20) / 1024, 0);
        self.panel(p, r, 14);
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
                p.text_center(Rect::new(r.x, c.b() + 2, r.w, th.fs + 8), th.fs, a.name(), th.text, Weight::Medium);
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
            let old = (p.s, p.ox, p.oy);
            let oc = p.clip_dev();
            xform(p, f, tr);
            self.paint_window(p, i, false);
            p.s = old.0;
            p.ox = old.1;
            p.oy = old.2;
            p.set_clip_dev(oc);
            let kind = self.wins[i].app.kind();
            let title = self.wins[i].app.title(&self.fs);
            let ik = th.fs + 4;
            draw_app(p, &mut self.icons, kind.icon(), Rect::new(inner.x, inner.b() - ik, ik, ik));
            p.text_fit(inner.x + ik + 6, inner.b() - ik + 1, th.fs_small, &title, th.text, inner.w - ik - 8, Weight::Medium);
        }
    }

    fn paint_launchpad(&mut self, p: &mut Painter) {
        let th = self.th;
        let t = ease((self.now.wrapping_sub(self.overlay_t0) * 1024 / 300).min(1024) as i32, false);
        let full = Rect::new(0, 0, self.w, self.h);
        p.frost(full, 0, rgba(if th.dark { 0x101014 } else { 0x2A2F3A }, 90));
        let sr = Rect::new(self.w / 2 - 120, th.bar_h + 30.min(self.h / 12), 240, 28);
        ui::search_field(p, &mut self.icons, sr, &self.query, self.lp_open.is_none(), "Cerca", "", (self.mx, self.my), &th);
        let nb = self.lp_new_folder_btn();
        p.circle(nb.cx(), nb.cy(), nb.w / 2, rgba(0xFFFFFF, if nb.contains(self.mx, self.my) { 90 } else { 50 }));
        draw_sym(p, &mut self.icons, Sym::Folder, nb.inset(7), rgb(0xFFFFFF));
        let old = p.opacity;
        p.opacity = (t * 255 / 1024).clamp(0, 255) as u32;
        let dragging = match self.drag {
            Drag::Lp { folder: None, i, moving: true, .. } => Some(i),
            _ => None,
        };
        let searching = !self.query.text.is_empty();
        let apps = self.launchpad_apps();
        for (i, r) in self.launchpad_cells() {
            let item = if searching { LpItem::App(apps[i]) } else { self.lp[i].clone() };
            if dragging == Some(i) {
                continue;
            }
            let k = r.w * 58 / 100 * (900 + t * 100 / 1024) / 1000;
            let ir = Rect::new(r.x + (r.w - k) / 2, r.y + 6, k, k);
            // Destinazione del trascinamento: si illumina.
            if dragging.is_some() && r.inset(r.w / 6).contains(self.mx, self.my) {
                p.rrect(ir.inset(-6), k / 4, rgba(0xFFFFFF, 60));
            }
            self.paint_lp_icon(p, &item, ir);
            let label = match &item {
                LpItem::App(a) => a.name().to_string(),
                LpItem::Folder { name, .. } => name.clone(),
            };
            p.text_center(Rect::new(r.x, ir.b() + 4, r.w, th.fs + 8), th.fs, &label, rgb(0xFFFFFF), Weight::Medium);
        }
        if let Some(i) = dragging {
            if let Some(item) = self.lp.get(i).cloned() {
                let k = 64;
                self.paint_lp_icon(p, &item, Rect::new(self.mx - k / 2, self.my - k / 2, k, k));
            }
        }
        p.opacity = old;
        // Cartella aperta.
        if let Some(fi) = self.lp_open {
            if let Some(LpItem::Folder { name, apps }) = self.lp.get(fi).cloned() {
                let r = self.lp_folder_rect();
                p.fill(full, rgba(0, 60));
                p.frost(r, 24, rgba(0xFFFFFF, 50));
                let tr = self.lp_title_rect();
                match &self.lp_rename {
                    Some(tf) => tf.draw(p, tr, true, &th),
                    None => p.text_center(tr, th.fs_title * 3 / 2, &name, rgb(0xFFFFFF), Weight::Bold),
                }
                let moving = match self.drag {
                    Drag::Lp { folder: Some(_), i, moving: true, .. } => Some(i),
                    _ => None,
                };
                for (i, cr) in self.lp_folder_cells(fi) {
                    if moving == Some(i) {
                        continue;
                    }
                    let k = cr.w * 58 / 100;
                    let ir = Rect::new(cr.x + (cr.w - k) / 2, cr.y + 6, k, k);
                    draw_app(p, &mut self.icons, apps[i].icon(), ir);
                    p.text_center(Rect::new(cr.x, ir.b() + 4, cr.w, th.fs + 8), th.fs, apps[i].name(), rgb(0xFFFFFF), Weight::Medium);
                }
                if apps.is_empty() {
                    p.text_center(r, th.fs, "Trascina qui le app", rgba(0xFFFFFF, 200), Weight::Medium);
                }
                if let Some(i) = moving {
                    draw_app(p, &mut self.icons, apps[i].icon(), Rect::new(self.mx - 32, self.my - 32, 64, 64));
                }
            }
        }
    }

    fn paint_mission(&mut self, p: &mut Painter) {
        let th = self.th;
        let full = Rect::new(0, 0, self.w, self.h);
        p.frost(full, 0, rgba(0x1A1D26, 120));
        if self.cfg.activities {
            let sr = self.search_rect();
            let q = self.query.text.clone();
            p.rrect(sr, sr.h / 2, rgba(0xFFFFFF, 40));
            let k = sr.h / 2;
            draw_sym(p, &mut self.icons, Sym::Search, Rect::new(sr.x + 14, sr.y + (sr.h - k) / 2, k, k), rgba(0xFFFFFF, 200));
            let ty = sr.y + (sr.h - th.fs * 5 / 4) / 2;
            if q.is_empty() {
                p.text(sr.x + 22 + k, ty, th.fs, "Scrivi per cercare", rgba(0xFFFFFF, 160));
            } else {
                let w = p.text(sr.x + 22 + k, ty, th.fs, &q, rgb(0xFFFFFF));
                p.fill(Rect::new(sr.x + 23 + k + w, sr.y + 8, 2, sr.h - 16), rgb(0xFFFFFF));
                // Risultati raggruppati (q045), al posto delle finestre.
                let res = self.search_results();
                let rows = self.search_rows();
                if !res.is_empty() {
                    let total = Rect::new(rows[0].x - 8, rows[0].y - 8, rows[0].w + 16, rows.len() as i32 * 36 + 16);
                    self.panel(p, total, 14);
                }
                for (i, (ic, t, sub, _)) in res.iter().enumerate() {
                    let rr = rows[i];
                    let sel = i == self.search_sel;
                    if sel {
                        p.rrect(rr, 7, th.accent);
                    }
                    draw_app(p, &mut self.icons, *ic, Rect::new(rr.x + 6, rr.y + 4, 28, 28));
                    let fg = if sel { rgb(0xFFFFFF) } else { th.text };
                    let tw = p.text_fit(rr.x + 42, rr.y + (36 - th.fs * 5 / 4) / 2, th.fs, t, fg, rr.w / 2, Weight::Medium);
                    p.text_fit(rr.x + 54 + tw, rr.y + (36 - th.fs_small * 5 / 4) / 2 + 1, th.fs_small, sub, if sel { rgba(0xFFFFFF, 200) } else { th.text3 }, rr.w - tw - 70, Weight::Regular);
                }
                if res.is_empty() {
                    p.text_center(Rect::new(0, sr.b() + 40, self.w, th.fs + 10), th.fs_title, "Nessun risultato", rgba(0xFFFFFF, 200), Weight::Medium);
                }
                return;
            }
        }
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
                    p.text_center(Rect::new(r.x, r.b() + 4, r.w, th.fs + 6), th.fs_small, &label, rgb(0xFFFFFF), Weight::Medium);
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
            let f = self.wins[i].frame;
            let old = (p.s, p.ox, p.oy);
            let oc = p.clip_dev();
            xform(p, f, tr);
            self.paint_window(p, i, false);
            p.s = old.0;
            p.ox = old.1;
            p.oy = old.2;
            p.set_clip_dev(oc);
            if tr.contains(self.mx, self.my) {
                p.stroke(tr.inset(-3), th.radius, 3, th.accent);
            }
            let title = self.wins[i].app.title(&self.fs);
            p.text_center(Rect::new(tr.x, tr.b() + 6, tr.w, th.fs + 6), th.fs_small, &title, rgb(0xFFFFFF), Weight::Medium);
        }
    }

    fn paint_lock(&mut self, p: &mut Painter) {
        let th = self.th;
        let full = Rect::new(0, 0, self.w, self.h);
        p.frost(full, 0, rgba(0x000000, 40));
        let t = self.time;
        let big = (self.h / 6).clamp(36, 120);
        let s = format!("{:02}:{:02}", t.hour, t.min);
        p.text_center(Rect::new(0, self.h / 8, self.w, big * 5 / 4), big, &s, rgba(0xFFFFFF, 235), Weight::Bold);
        let d = format!("{} {} {}", WEEKDAYS_LONG[weekday(t.year, t.month, t.day)], t.day, MONTHS_LONG[(t.month - 1) as usize]);
        p.text_center(Rect::new(0, self.h / 8 - th.fs * 2, self.w, th.fs * 2), th.fs * 3 / 2, &d, rgba(0xFFFFFF, 220), Weight::Medium);
        // Notifiche recenti (q101).
        let mut y = self.h / 8 + big * 5 / 4 + 20;
        for n in self.notifs.iter().take(2) {
            let r = Rect::new(self.w / 2 - 160, y, 320, 54);
            p.frost(r, 14, rgba(0xFFFFFF, 60));
            p.text_fit(r.x + 14, r.y + 9, th.fs_small, &n.title, rgb(0xFFFFFF), r.w - 28, Weight::Bold);
            p.text_fit(r.x + 14, r.y + 11 + th.fs_small + 2, th.fs_small, &n.body, rgba(0xFFFFFF, 210), r.w - 28, Weight::Regular);
            y += 62;
        }
        // Accesso (q102: campo password centrato).
        let cy = self.h * 3 / 4;
        if !self.recovery.is_empty() {
            let r = Rect::new(self.w / 2 - 280, cy - 110, 560, 200);
            p.frost(r, 18, rgba(0x000000, 110));
            let lines: [(&str, i32, i32, u32, Weight); 5] = [
                ("Chiave di recupero della tua casa", 16, th.fs, 0xFFFFFF, Weight::Bold),
                (&self.recovery, 50, th.fs * 3 / 2, 0xFFFFFF, Weight::Medium),
                ("Scrivila su carta: apre la tua casa se dimentichi la password.", 104, th.fs_small, 0xE0E0E0, Weight::Regular),
                ("Nessun altro la conosce, nemmeno l'amministratore.", 126, th.fs_small, 0xE0E0E0, Weight::Regular),
                ("Premi Invio quando l'hai scritta", 162, th.fs_small, 0xFFFFFF, Weight::Medium),
            ];
            for (t, dy, fs, col, w) in lines {
                p.text_center(Rect::new(r.x, r.y + dy, r.w, fs + 8), fs, t, rgb(col), w);
            }
            return;
        }
        p.circle(self.w / 2, cy - 40, 28, rgba(0xFFFFFF, 70));
        draw_sym(p, &mut self.icons, Sym::User, Rect::new(self.w / 2 - 18, cy - 58, 36, 36), rgb(0xFFFFFF));
        p.text_center(Rect::new(0, cy - 6, self.w, th.fs + 8), th.fs, &self.login_names().get(self.login_sel).cloned().unwrap_or_else(|| String::from("utente")), rgb(0xFFFFFF), Weight::Medium);
        let dots: String = self.query.text.chars().map(|_| '•').collect();
        let names = self.login_names();
        let wait = names.get(self.login_sel).map_or(0, |n| self.acc.wait(n, self.now));
        let hint = if wait > 0 {
            format!("Riprova tra {} s", (wait + 999) / 1000)
        } else if !self.lock_msg.is_empty() {
            self.lock_msg.into()
        } else if self.reset_pw.is_some() {
            "Password di prima o chiave".into()
        } else if self.acc.needs_login() {
            if names.len() > 1 { "Password (Tab: cambia utente)".into() } else { "Password".into() }
        } else {
            "Premi Invio per entrare".into()
        };
        // Il campo si allarga per l'avviso (nel terminale le lettere sono più larghe).
        let fw = (p.text_w(th.fs_small, &hint) + 24).max(180);
        let fr = Rect::new(self.w / 2 - fw / 2, cy + 18, fw, 28);
        p.frost(fr, 14, rgba(0xFFFFFF, 70));
        if dots.is_empty() {
            p.text_center(fr, th.fs_small, &hint, rgba(0xFFFFFF, 190), Weight::Regular);
        } else {
            p.text_center(fr, th.fs, &dots, rgb(0xFFFFFF), Weight::Regular);
        }
        if self.reset_pw.is_some() {
            let t = "La password è cambiata: la casa si apre con quella di prima o con la chiave di recupero";
            p.text_center(Rect::new(0, cy + 54, self.w, th.fs_small + 6), th.fs_small, t, rgba(0xFFFFFF, 220), Weight::Regular);
        }
    }

    // ---------------------------------------------------------------- puntatore

    /// Disegna il puntatore in pixel del dispositivo. Ritorna il rettangolo toccato.
    pub fn draw_pointer(&mut self, buf: &mut [u32], stride: usize) -> Rect {
        // Solo tocco o pad: nessuna freccia; in presentazione sparisce coi tasti, torna col mouse.
        if !self.ingressi.puntatore || self.ptr_hide {
            return Rect::default();
        }
        let s = self.scale;
        let (x, y) = ((self.mx * s) >> 8, (self.my * s) >> 8);
        let k = (s as f32 / 256.0) * if self.h < 400 { 0.85 } else { 1.0 };
        let mut p = Painter::new(buf, self.dw, self.dh, stride, 256, None);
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
            if let Some(m) = crate::raster::path_mask(&outer, 1.0, 1.0, 0.0, 0.0) {
                p.mask_dev(&m, 0, 0, edge);
            }
            if let Some(m) = crate::raster::path_mask(&segs, 1.0, 1.0, 0.0, 0.0) {
                p.mask_dev(&m, 0, 0, fill);
            }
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
            Cursor::Hand => {
                // Collegamento (scelta di Ivan): la freccia col tondo di luce e la catena bianca.
                let pts = [(0.0, 0.0), (0.0, 17.0), (4.2, 13.0), (7.0, 19.5), (9.6, 18.4), (6.9, 12.2), (12.5, 12.2)];
                let sh: Vec<(f32, f32)> = pts.iter().map(|(a, b)| (a + 1.0, b + 1.5)).collect();
                draw(&mut p, &sh, rgba(0, 50), rgba(0, 0));
                draw(&mut p, &pts, PUNTATORE, rgb(0xFFFFFF));
                let (cx, cy) = pt(15.0, 19.0);
                p.circle(cx as i32, cy as i32, (7.2 * k) as i32, rgb(0xFFFFFF));
                p.circle(cx as i32, cy as i32, (5.8 * k) as i32, self.th.accent);
                // La catena: due maglie inclinate, bianche.
                let m = |a: f32, b: f32| (15.0 + a, 19.0 + b);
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
        let r = (24.0 * k) as i32 + 4;
        Rect::new(x - r, y - r, 2 * r + 4, 2 * r + 4).intersect(&Rect::new(0, 0, self.dw, self.dh))
    }

    /// Segna da ridisegnare la zona `r` (punti logici). Le parti con vetro smerigliato (barra, dock)
    /// si ridisegnano intere: il loro sfocato legge i pixel intorno.
    /// Zone in basso che si ridisegnano intere: le isole una per una (trasparenti guardano cosa c'è
    /// sotto, quindi tutta l'isola o niente) e i pallini dei tavoli; altrimenti il dock con l'ombra.
    fn zone_basso(&self) -> Vec<Rect> {
        if !self.menu_alto() || self.cfg.dock != DockPos::Horizon || self.cfg.isole == 1 {
            return vec![self.dock_layout().1.inset(-24)];
        }
        let tavoli = self.pallini_tavoli().iter().fold(Rect::default(), |a, p| a.union(&p.1));
        self.horizon_isole().1.into_iter().chain([tavoli]).filter(|r| !r.is_empty()).map(|r| r.inset(-2)).collect()
    }

    fn damage(&mut self, r: Rect) {
        if !self.scene_ok {
            return;
        }
        // Anche le finestre toccate (alcune hanno barre laterali smerigliate) si ridisegnano intere.
        let mut r = r;
        let bar = Rect::new(0, 0, self.w, self.th.bar_h);
        let basso = self.zone_basso();
        for _ in 0..3 {
            let wins = self.wins.iter().filter(|w| w.space == self.space && !w.min).map(|w| w.frame.inset(-48));
            for z in [bar].into_iter().chain(basso.iter().copied()).chain(wins) {
                if !r.intersect(&z).is_empty() {
                    r = r.union(&z);
                }
            }
        }
        let s = self.scale;
        let d = Rect::new((r.x * s) >> 8, (r.y * s) >> 8, ((r.r() * s) >> 8) - ((r.x * s) >> 8) + 1, ((r.b() * s) >> 8) - ((r.y * s) >> 8) + 1);
        self.dirty = self.dirty.union(&d.intersect(&Rect::new(0, 0, self.dw, self.dh)));
    }

    /// Fotogramma completo in `out`: ridisegna la scena solo se è cambiata, poi il puntatore.
    /// Ritorna la zona modificata (pixel del dispositivo) da copiare sullo schermo.
    pub fn frame(&mut self, out: &mut [u32], stride: usize) -> Rect {
        let n = (self.dw * self.dh) as usize;
        if self.scene.len() != n {
            self.scene = vec![0; n];
            self.scene_ok = false;
        }
        let dw = self.dw as usize;
        let damage;
        if self.scene_ok && !self.dirty.is_empty() {
            let d = core::mem::replace(&mut self.dirty, Rect::new(0, 0, 0, 0));
            let mut scene = core::mem::take(&mut self.scene);
            self.draw_scene_in(&mut scene, dw, d);
            self.scene = scene;
            for y in d.y as usize..d.b() as usize {
                let (a, o) = (y * dw + d.x as usize, y * stride + d.x as usize);
                out[o..o + d.w as usize].copy_from_slice(&self.scene[a..a + d.w as usize]);
            }
            // Il puntatore vecchio fuori dalla zona torna com'era.
            let r = self.cursor_drawn;
            for y in r.y..r.b() {
                let (a, b) = (y as usize * dw + r.x as usize, y as usize * dw + r.r() as usize);
                let o = y as usize * stride + r.x as usize;
                out[o..o + (b - a)].copy_from_slice(&self.scene[a..b]);
            }
            damage = d.union(&r);
        } else if !self.scene_ok {
            self.dirty = Rect::new(0, 0, 0, 0);
            let mut scene = core::mem::take(&mut self.scene);
            self.draw_scene(&mut scene, dw);
            self.scene = scene;
            self.scene_ok = true;
            for y in 0..self.dh as usize {
                out[y * stride..y * stride + dw].copy_from_slice(&self.scene[y * dw..y * dw + dw]);
            }
            damage = Rect::new(0, 0, self.dw, self.dh);
        } else {
            // Solo il puntatore: ripristina la zona vecchia.
            let r = self.cursor_drawn;
            for y in r.y..r.b() {
                let (a, b) = (y as usize * dw + r.x as usize, y as usize * dw + r.r() as usize);
                let o = y as usize * stride + r.x as usize;
                out[o..o + (b - a)].copy_from_slice(&self.scene[a..b]);
            }
            damage = r;
        }
        self.capture_from_scene();
        let damage = if self.lente > 4 { self.magnify(out, stride) } else { damage };
        let pr = self.draw_pointer(out, stride);
        self.cursor_drawn = pr;
        damage.union(&pr)
    }

    /// Lente: la scena ingrandita di `lente`/4 attorno al puntatore, che resta sotto il dito (GNOME,
    /// modo proporzionale). Costa una copia dello schermo per fotogramma, solo quando è accesa.
    fn magnify(&mut self, out: &mut [u32], stride: usize) -> Rect {
        let (w, h, z) = (self.dw as i64, self.dh as i64, self.lente as i64);
        let (mx, my) = ((self.mx as i64 * w / self.w.max(1) as i64).clamp(0, w - 1), (self.my as i64 * h / self.h.max(1) as i64).clamp(0, h - 1));
        let (ox, oy) = (mx - mx * 4 / z, my - my * 4 / z);
        for y in 0..h {
            let row = ((oy + y * 4 / z) * w) as usize;
            let o = y as usize * stride;
            for x in 0..w as usize {
                out[o + x] = self.scene[row + (ox + x as i64 * 4 / z) as usize];
            }
        }
        Rect::new(0, 0, self.dw, self.dh)
    }

    pub fn scene_valid(&self) -> bool {
        self.scene_ok
    }
}

/// Generatore dello sfondo: (larghezza, altezza, ora in sedicesimi, pixel).
pub type WallGen = fn(i32, i32, i32, &mut [u32]);

/// Categorie del menu delle applicazioni.
/// Categorie dell'Indice (Carta e luce, fase 3): in fila come l'XMB, le voci in colonna.
/// Segni della fila in cima al menu di un oggetto, per posto (`verbs::dir` 1-6).
const ROW: [Sym; 6] = [Sym::Cut, Sym::Copy, Sym::Paste, Sym::Rename, Sym::Share, Sym::Trash];

const INDICE: [(&str, Sym); 6] = [("Recenti", Sym::Clock), ("Nuovo", Sym::Plus), ("App", Sym::Grid), ("Luoghi", Sym::Folder), ("Comandi", Sym::Keyboard), ("Impostazioni", Sym::Sliders)];

/// «Nuovo foglio» parte dal tipo di documento, non dall'app.
const NEW_SHEETS: [(AppKind, &str); 4] = [(AppKind::Documents, "Documento"), (AppKind::Griglia, "Foglio di calcolo"), (AppKind::Scena, "Presentazione"), (AppKind::Editor, "Testo semplice")];

fn app_desc(k: AppKind) -> &'static str {
    match k {
        AppKind::Files => "Gestore di file",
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
        AppKind::Camera => "Foto, video e Pro",
        AppKind::Passwords => "Siti, codici e Wi-Fi",
        AppKind::Notes => "Note, collegamenti e Diario",
        AppKind::Base => "Tabelle, schede e viste",
        AppKind::Officina => "Disegni il programma, il dietro si fa da sé",
        AppKind::Installer => "Installa le app dai pacchetti .hpk",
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
            2 => {
                let mut v: Vec<AppKind> = ALL_APPS.iter().copied().chain([AppKind::About]).chain(self.installate()).collect();
                v.sort_by_key(|a| a.name());
                v.into_iter().map(|a| (a.icon(), a.name().into(), app_desc(a).into(), SearchHit::App(a))).collect()
            }
            3 => [fs.home, fs.desktop, fs.docs, fs.downloads, fs.pictures, fs.music, fs.movies, fs.trash].into_iter().map(|d| (if d == fs.trash { AppIcon::Trash } else { AppIcon::Folder }, fs.display_name(d), fs.path(d), SearchHit::Place(d))).collect(),
            4 => self.search_commands(""),
            _ => apps::settings::pane_names().enumerate().map(|(i, n)| (AppIcon::Settings, n.into(), "Impostazioni".into(), SearchHit::Pane(i as u16))).collect(),
        }
    }

    fn indice_tabs(&self) -> Vec<Rect> {
        let r = self.launcher_rect();
        let tw = (r.w - 16) / INDICE.len() as i32;
        (0..INDICE.len() as i32).map(|i| Rect::new(r.x + 8 + i * tw, r.y + 48, tw - 2, 40)).collect()
    }

    /// Voci in vista con il loro rettangolo: la scelta resta sempre visibile.
    fn indice_rows(&self) -> Vec<(usize, Rect)> {
        let r = self.launcher_rect();
        // Nel terminale due celle: titolo e descrizione.
        let row = if self.ingressi.celle { 2 * CH } else { (self.th.row_h + 14).min(46) };
        let top = r.y + if self.query.text.trim().is_empty() { 96 } else { 48 };
        let vis = ((r.b() - if self.h < 400 { 6 } else { 46 } - top) / row).max(1) as usize;
        let n = self.indice_items().len();
        let first = (self.search_sel + 1).saturating_sub(vis).min(n.saturating_sub(vis));
        (first..n.min(first + vis)).map(|i| (i, Rect::new(r.x + 8, top + (i - first) as i32 * row, r.w - 16, row - 2))).collect()
    }

    fn launcher_click(&mut self, x: i32, y: i32) {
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
        self.panel(p, r, 14);
        let sr = Rect::new(r.x + 12, r.y + 10, r.w - 24, 30);
        let x = ui::search_field(p, &mut self.icons, sr, &self.query, true, "Cerca app, file e comandi", "", (self.mx, self.my), &th);
        let searching = !self.query.text.trim().is_empty();
        if !searching {
            for (i, tr) in self.indice_tabs().into_iter().enumerate() {
                let tr = tr.offset(0, dy);
                let (label, sym) = INDICE[i];
                let on = i == self.launcher_cat;
                // I segmenti del sistema: la scelta è una capsula di luce con segno e parola bianchi.
                let ink = th.on(th.accent);
                if on {
                    p.rrect(tr, 14, th.accent);
                } else if tr.contains(self.mx, self.my) {
                    p.rrect(tr, 14, th.hover);
                }
                draw_sym(p, &mut self.icons, sym, Rect::new(tr.cx() - 8, tr.y + 5, 16, 16), if on { ink } else { th.text2 });
                let wt = if on { Weight::Medium } else { Weight::Regular };
                let lw = p.text_w_ex(th.fs_small, label, crate::text::Face::Ui, wt).min(tr.w - 4);
                p.text_fit(tr.cx() - lw / 2, tr.y + 23, th.fs_small, label, if on { ink } else { th.text2 }, tr.w - 4, wt);
            }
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
            p.text_fit(ir.r() + 10, rr.y + rr.h / 2 - th.fs - 1, th.fs, title, c1, rr.r() - ir.r() - 16, Weight::Medium);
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
            p.text_m(foot.x + 48, foot.y + (44 - th.fs * 5 / 4) / 2, th.fs, "utente", th.text);
            for (k, s) in [(1, Sym::Sliders), (0, Sym::Lock)] {
                let br = Rect::new(foot.r() - 46 - k * 46, foot.y + 7, 30, 30);
                if br.contains(self.mx, self.my) {
                    p.rrect(br, 6, th.hover);
                }
                draw_sym(p, &mut self.icons, s, br.inset(7), th.text);
            }
        }
        if let Some(x) = x.filter(|x| x.contains(self.mx, self.my)) {
            self.paint_tip(p, (x, fogli::cancella()));
        }
        p.opacity = old;
    }
}

/// Elemento del Launchpad: un'app o una cartella di app.
#[derive(Clone, Debug, PartialEq)]
pub enum LpItem {
    App(AppKind),
    Folder { name: String, apps: Vec<AppKind> },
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

/// Rettangolo con le proporzioni di `f` centrato sull'icona `icon` (partenza dello zoom).
fn icon_box(icon: Rect, f: Rect) -> Rect {
    let k = icon.w * 1024 / f.w.max(1);
    let (w, h) = (icon.w, f.h * k / 1024);
    Rect::new(icon.cx() - w / 2, icon.cy() - h / 2, w.max(1), h.max(1))
}

/// Trasforma il pittore perché `from` (logico) si disegni dentro `to` (logico corrente).
fn xform(p: &mut Painter, from: Rect, to: Rect) {
    let k = to.w * 1024 / from.w.max(1);
    let ns = (p.s * k / 1024).max(8);
    let dx = p.dx(to.x);
    let dy = p.dy(to.y);
    p.s = ns;
    p.ox = dx - ((from.x * ns) >> 8);
    p.oy = dy - ((from.y * ns) >> 8);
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

    /// Per i test: centro della cella del Launchpad `i` e rettangolo della cartella aperta.
    pub fn lp_cell(&self, i: usize) -> Rect {
        self.launchpad_cells()[i].1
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

    /// Per i test e le anteprime: righe della lista aperta (riquadro, etichetta; «-» se spenta).
    pub fn menu_view(&mut self) -> Vec<(Rect, String)> {
        self.menu_rows().into_iter().map(|(r, i)| (r, if self.menu_items[i].enabled || self.menu_items[i].is_sep() { self.menu_items[i].label.clone() } else { "-".into() })).collect()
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
        self.scene_ok = false;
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

    /// Anteprima rapida (Spazio): pannello sopra le finestre; None la chiude.
    pub fn quick_look(&mut self, f: Option<Id>) {
        match f.filter(|&f| self.fs.exists(f)) {
            Some(f) if !(self.overlay == Overlay::QuickLook && self.ql == Some(f)) => {
                self.ql = Some(f);
                self.overlay = Overlay::QuickLook;
                self.overlay_t0 = self.now;
            }
            _ => {
                self.ql = None;
                if self.overlay == Overlay::QuickLook {
                    self.overlay = Overlay::None;
                }
            }
        }
        self.scene_ok = false;
    }

    fn ql_rect(&self) -> Rect {
        let w = (self.w * 62 / 100).max(260);
        let h = (self.h * 70 / 100).max(180);
        Rect::new((self.w - w) / 2, (self.h - h) / 2 + self.th.bar_h / 2, w, h)
    }

    fn ql_key(&mut self, k: Key, m: Mods) {
        match k {
            Key::Char(' ') | Key::Esc => self.quick_look(None),
            Key::Enter => {
                if let Some(f) = self.ql {
                    self.quick_look(None);
                    self.open(AppKind::Preview, Some(f));
                }
            }
            Key::Char('y') if m.cmd() => self.quick_look(None),
            _ => {
                // Le frecce scorrono la selezione dell'app sotto (File) e l'anteprima la segue.
                if let Some(i) = self.top_index() {
                    let used = {
                        let mut cx = ctx!(self);
                        self.wins[i].app.key(&mut cx, k, m)
                    };
                    self.reqs.retain(|r| !matches!(r, Req::QuickLook(_)));
                    if used {
                        if let Some(f) = self.wins[i].app.selected() {
                            self.ql = Some(f);
                        }
                    }
                }
            }
        }
        self.scene_ok = false;
    }

    /// Clic nell'anteprima rapida. False se il clic è fuori (prosegue sotto e la chiude).
    fn ql_press(&mut self, x: i32, y: i32) -> bool {
        let r = self.ql_rect();
        if !r.contains(x, y) {
            self.quick_look(None);
            return false;
        }
        if Rect::new(r.x + 10, r.y + 8, 16, 16).inset(-4).contains(x, y) {
            self.quick_look(None);
        } else if Rect::new(r.r() - 170, r.y + 6, 160, 24).contains(x, y) {
            if let Some(f) = self.ql {
                self.quick_look(None);
                self.open(AppKind::Preview, Some(f));
            }
        }
        true
    }

    fn paint_quicklook(&mut self, p: &mut Painter) {
        let th = self.th;
        let Some(f) = self.ql.filter(|&f| self.fs.exists(f)) else { return };
        let t = ease((self.now.wrapping_sub(self.overlay_t0) * 1024 / 200).min(1024) as i32, self.cfg.spring);
        let r0 = self.ql_rect();
        let k = 900 + t * 100 / 1024;
        let r = Rect::new(r0.cx() - r0.w * k / 2000, r0.cy() - r0.h * k / 2000, r0.w * k / 1000, r0.h * k / 1000);
        let old = p.opacity;
        p.opacity = (t * 255 / 1024).clamp(0, 255) as u32;
        p.shadow(r, 12, 40, 14, rgba(0, 140));
        p.frost(r, 12, if th.dark { rgba(0x222225, 225) } else { rgba(0xF4F4F6, 225) });
        p.stroke(r, 12, 1, th.glass_border);
        let n = self.fs.node(f).clone();
        // Barra: chiudi, nome, «Apri con Anteprima».
        p.circle(r.x + 18, r.y + 16, 6, th.red);
        draw_sym(p, &mut self.icons, Sym::Close, Rect::new(r.x + 14, r.y + 12, 8, 8), rgba(0, 150));
        p.text_center(Rect::new(r.x + 40, r.y + 4, r.w - 220, 24), th.fs, &n.name, th.text, Weight::Bold);
        let br = Rect::new(r.r() - 170, r.y + 6, 160, 22);
        p.rrect(br, 6, th.sel_soft);
        p.text_center(br, th.fs_small, "Apri con Anteprima", th.text, Weight::Medium);
        let body = Rect::new(r.x + 14, r.y + 36, r.w - 28, r.h - 50);
        match &n.kind {
            Kind::Image { .. } | Kind::Video { .. } => {
                let (aw, ah) = aspect(&self.fs, f);
                let s = (body.w * 1024 / aw.max(1)).min(body.h * 1024 / ah.max(1));
                let ir = body.centered(aw * s / 1024, ah * s / 1024);
                let d = p.dev(ir);
                // I video si muovono nell'anteprima.
                let frame = if matches!(n.kind, Kind::Video { .. }) { (self.now / 200) as i32 * 16 } else { 0 };
                let b = self.thumbs.frame(&self.fs, f, d.w.clamp(1, 1600), d.h.clamp(1, 1000), frame).clone();
                p.image(&b, ir, 4);
            }
            Kind::Text(t) | Kind::Code(t) => {
                let page = Rect::new(body.cx() - body.w.min(640) / 2, body.y, body.w.min(640), body.h);
                p.fill(page, rgb(0xFFFFFF));
                let oc = p.clip_to(page.inset(20));
                let face = if matches!(n.kind, Kind::Code(_)) { crate::text::Face::Mono } else { crate::text::Face::Ui };
                for (i, l) in t.lines().enumerate() {
                    p.text_ex(page.x + 24, page.y + 22 + i as i32 * (th.fs + 6), th.fs, l, rgb(0x102139), face, Weight::Regular);
                }
                p.restore(oc);
            }
            Kind::Audio { title, artist, album, secs, .. } => {
                let s = body.h.min(body.w / 2) * 7 / 10;
                let ar = Rect::new(body.x + body.w / 6, body.cy() - s / 2, s, s);
                let d = p.dev(ar);
                let b = self.thumbs.get(&self.fs, f, d.w, d.h).clone();
                p.shadow(ar, 8, 16, 6, rgba(0, 90));
                p.image(&b, ar, 8);
                let tx = ar.r() + 30;
                p.text_b(tx, ar.y + 10, th.fs_title * 3 / 2, title, th.text);
                p.text(tx, ar.y + 20 + th.fs_title * 2, th.fs, artist, th.text2);
                p.text(tx, ar.y + 30 + th.fs_title * 2 + th.fs, th.fs, album, th.text2);
                p.text(tx, ar.y + 40 + th.fs_title * 2 + th.fs * 2, th.fs_small, &format!("{}:{:02}", secs / 60, secs % 60), th.text3);
            }
            _ => {
                let s = body.h.min(160);
                draw_app(p, &mut self.icons, icona_di(&self.fs, f), Rect::new(body.cx() - s / 2, body.cy() - s * 3 / 4, s, s));
                let info = if n.is_dir() { format!("Cartella — {} elementi", self.fs.count(f)) } else { format!("{} — {}", n.type_name(), crate::fs::human_size(n.size)) };
                p.text_center(Rect::new(body.x, body.cy() + s / 3, body.w, th.fs + 8), th.fs, &info, th.text2, Weight::Regular);
            }
        }
        p.opacity = old;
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

    fn now_min(&self) -> u32 {
        crate::fs::mins_of(self.time.day, self.time.month - 1, self.time.year, self.time.hour, self.time.min)
    }

    fn stamp(&self) -> String {
        let t = self.time;
        format!("{}-{:02}-{:02} alle {:02}.{:02}.{:02}", t.year, t.month, t.day, t.hour, t.min, t.sec)
    }

    /// Dopo il disegno della scena: salva l'istantanea in attesa e i fotogrammi della registrazione.
    fn capture_from_scene(&mut self) {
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
                let b = self.crop(d, 0);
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
            let maxw = 640;
            let b = self.crop(area, maxw);
            let r = self.rec.as_mut().unwrap();
            r.frames.push(b);
            r.last = self.now;
        }
    }

    /// Ritaglio della scena (pixel del dispositivo); `maxw` > 0 riduce la larghezza.
    fn crop(&self, d: Rect, maxw: i32) -> Bitmap {
        let mut b = Bitmap::new(d.w, d.h, 0);
        let dw = self.dw as usize;
        for y in 0..d.h {
            let src = (d.y + y) as usize * dw + d.x as usize;
            b.px[(y * d.w) as usize..((y + 1) * d.w) as usize].copy_from_slice(&self.scene[src..src + d.w as usize]);
        }
        if maxw > 0 && d.w > maxw {
            b.downscale(maxw, d.h * maxw / d.w)
        } else {
            b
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
        let name = format!("Registrazione schermo {}.mov", self.stamp());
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
                        p.text(r.r() + 6, r.b() + 4, th.fs_small, &s, rgb(0xFFFFFF));
                    }
                    None => p.fill(full, rgba(0, 30)),
                }
                if !self.cap_bar {
                    // Mirino con le coordinate (Mac).
                    p.fill(Rect::new(self.mx - 10, self.my, 21, 1), rgb(0xFFFFFF));
                    p.fill(Rect::new(self.mx, self.my - 10, 1, 21), rgb(0xFFFFFF));
                    let s = format!("{}  {}", self.mx * self.scale / 256, self.my * self.scale / 256);
                    p.text(self.mx + 8, self.my + 8, th.fs_small, &s, rgb(0xFFFFFF));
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
