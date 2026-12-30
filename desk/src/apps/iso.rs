//! Finestra di un'app isolata: il suo codice gira fuori dal kernel (ring 3 / EL0) dietro la
//! sandbox; qui arrivano solo i suoi pixel (fino a `W`x`H`, indici di colore) e partono i tasti.
//! Il kernel collega l'app con `set_hooks`; senza ganci la finestra lo dice e basta.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{Icons, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use haiku_testo::draw::K_INCOLLA;

/// Finestra massima di un'app isolata (come `haiku_mk::userland::WIN_W`/`WIN_H`).
pub const W: usize = 160;
pub const H: usize = 240;

/// Programmi isolati noti al kernel: titolo e parte della finestra che usano.
#[derive(Clone, Copy)]
pub struct Prog {
    pub title: &'static str,
    pub w: usize,
    pub h: usize,
    pub kind: AppKind,
    /// Vero: l'app manda comandi di disegno (`Paint`) e `w`x`h` sono punti della finestra.
    pub vec: bool,
    /// Vero: l'app disegna a pixel e consegna una bitmap (`Call::Pixels`, Studio): la finestra la mostra
    /// sul posto e le manda l'area, il puntatore e i tasti.
    pub pix: bool,
}
pub const PROGS: [Prog; 31] = [
    Prog { title: "Punto (app isolata)", w: 64, h: 32, kind: AppKind::Isolata, vec: false, pix: false },
    Prog { title: "Calcolatrice", w: 360, h: 500, kind: AppKind::Calculator, vec: true, pix: false },
    Prog { title: "Orologio", w: 620, h: 560, kind: AppKind::Clock, vec: true, pix: false },
    Prog { title: "Dizionario", w: 760, h: 540, kind: AppKind::Dictionary, vec: true, pix: false },
    Prog { title: "Calendario", w: 920, h: 580, kind: AppKind::Calendar, vec: true, pix: false },
    Prog { title: "Contatti", w: 820, h: 560, kind: AppKind::Contacts, vec: true, pix: false },
    Prog { title: "Posta", w: 900, h: 560, kind: AppKind::Mail, vec: true, pix: false },
    Prog { title: "Telefono", w: 1040, h: 660, kind: AppKind::Phone, vec: true, pix: false },
    Prog { title: "Strumenti", w: 460, h: 480, kind: AppKind::Tools, vec: true, pix: false },
    Prog { title: "Testo", w: 680, h: 480, kind: AppKind::Editor, vec: true, pix: false },
    // Foto isolata: prende il posto della Foto interna quando la eguaglia (scelta di Ivan, 21/12/2026).
    Prog { title: "Foto", w: 880, h: 600, kind: AppKind::Photos, vec: true, pix: false },
    Prog { title: "Musica", w: 880, h: 600, kind: AppKind::Music, vec: true, pix: false },
    Prog { title: "Anteprima", w: 880, h: 600, kind: AppKind::Preview, vec: true, pix: false },
    // Haiku Studio: l'editor di giochi disegna a pixel (solo col heap grande del kernel: `big`).
    Prog { title: "Haiku Studio", w: 1040, h: 700, kind: AppKind::Studio, vec: true, pix: true },
    Prog { title: "Archivi", w: 720, h: 520, kind: AppKind::Archivi, vec: true, pix: false },
    // I giochi (`apps/gioco.rs`), a pixel come Studio.
    Prog { title: "Scacchi", w: 900, h: 640, kind: AppKind::Chess, vec: true, pix: true },
    Prog { title: "Carte", w: 960, h: 660, kind: AppKind::Cards, vec: true, pix: true },
    Prog { title: "Wilkanoid", w: 880, h: 540, kind: AppKind::Wilkanoid, vec: true, pix: true },
    // Ancora Testo: ogni programma gira una volta sola, e un foglio diviso ne vuole due.
    Prog { title: "Testo", w: 680, h: 480, kind: AppKind::Editor, vec: true, pix: false },
    // I PDF di Anteprima (`apps/pagine`): un programma a parte, che vede solo il file dato.
    Prog { title: "Anteprima", w: 880, h: 640, kind: AppKind::Preview, vec: true, pix: false },
    Prog { title: "Ottone", w: 640, h: 600, kind: AppKind::Ottone, vec: true, pix: true },
    Prog { title: "Kart", w: 880, h: 560, kind: AppKind::Kart, vec: true, pix: true },
    Prog { title: "Avventura", w: 800, h: 560, kind: AppKind::Avventura, vec: true, pix: true },
    Prog { title: "Flipper", w: 440, h: 660, kind: AppKind::Flipper, vec: true, pix: true },
    Prog { title: "Taverna", w: 960, h: 570, kind: AppKind::Taverna, vec: true, pix: true },
    Prog { title: "Impero", w: 960, h: 600, kind: AppKind::Impero, vec: true, pix: true },
    // Il DOS (`apps/dos-finestra`): si apre con il file da eseguire.
    Prog { title: "DOS", w: 800, h: 600, kind: AppKind::Dos, vec: true, pix: true },
    Prog { title: "Proiettore", w: 960, h: 540, kind: AppKind::Proiettore, vec: true, pix: true },
    // Lo stesso programma dei PDF, senza finestra: la prima pagina per l'anteprima rapida.
    Prog { title: "Anteprima", w: 880, h: 640, kind: AppKind::Preview, vec: true, pix: false },
    // Le console d'epoca (`apps/console`): si apre con il file del gioco.
    Prog { title: "Console", w: 720, h: 520, kind: AppKind::Console, vec: true, pix: true },
    Prog { title: "Monitor attività", w: 1180, h: 740, kind: AppKind::Monitor, vec: true, pix: false },
];
const DIZIONARIO: u8 = 3;
/// «Cerca nel Dizionario» nel menu del tasto destro.
const CERCA_PAROLA: u16 = 3799;
/// Il DOS in finestra.
pub const DOS: u8 = 26;
pub const CONSOLE: u8 = 29;
pub const RAPIDA: u8 = 28;
pub const MONITOR: u8 = 30;
pub const TESTO: u8 = 9;
/// Il secondo Testo.
pub const TESTO_BIS: u8 = 18;
/// Proiettore: guarda i filmati (`apps/proiettore`).
pub const PROIETTORE: u8 = 27;
/// Archivi: sfoglia un archivio come una cartella e ne fa di nuovi (`apps/archivi`).
pub const ARCHIVI: u8 = 14;
/// I PDF di Anteprima.
pub const PAGINE: u8 = 19;
/// Il programma di Anteprima isolata per `file`: immagini e PDF (gli altri documenti restano interni).
pub fn preview_for(fs: &Fs, file: Option<Id>) -> Option<u8> {
    let n = fs.node(file.filter(|&f| ready() && fs.exists(f))?);
    match n.kind {
        Kind::Image { .. } => Some(12),
        Kind::Office(_) if n.name.to_ascii_lowercase().ends_with(".pdf") => Some(PAGINE),
        _ => None,
    }
}
/// Programma di Musica: riceve i comandi del Centro di controllo.
const MUSICA: u8 = 11;
/// Clic nella finestra dell'app: `KEY_CLICK | x << 12 | y` (come `haiku_mk::sandbox::KEY_CLICK`).
const KEY_CLICK: u32 = 0x2000_0000;
/// Tasti speciali oltre Unicode, come `haiku_mk::sandbox::KEY_UP` e seguenti.
const KEY_UP: u32 = 0x11_0000;
/// Come `haiku_mk::sandbox::KEY_MENU`, `KEY_CTRL`, `KEY_ALT`, `KEY_F1`.
const KEY_MENU: u32 = 0x4000_0000;
const KEY_CTRL: u32 = 1 << 24;
const KEY_ALT: u32 = 1 << 25;
const KEY_F1: u32 = KEY_UP + 16;
/// Come `haiku_mk::sandbox::KEY_OPEN`: file dato all'app.
const KEY_OPEN: u32 = 0x0800_0000;
/// Come `haiku_mk::userland::DECL_AT`: dichiarazione dell'app dopo i comandi di disegno.
const DECL_AT: usize = 2 + 16384;
/// Come `haiku_mk::sandbox::KEY_SHIFT`, `KEY_SYS`, `SYS_FONT`, `SYS_WHEEL`: solo alle app che
/// chiedono le misure (record 6 della dichiarazione).
const KEY_SHIFT: u32 = 1 << 26;
const KEY_SYS: u32 = 0x8000_0000;
const SYS_FONT: u32 = 1 << 24;
const SYS_WHEEL: u32 = 1 << 25;
const SYS_CELLS: u32 = 1 << 26;
/// Col carattere: si tocca col dito, righe da almeno 44 punti.
const SYS_DITO: u32 = 1 << 30;
/// `KEY_SYS | SYS_PTR | sinistro << 29 | x << 12 | y`: puntatore in pixel dell'area (app a bitmap).
const SYS_PTR: u32 = 1 << 27;
const PTR_LEFT: u32 = 1 << 29;
const SYS_AREA: u32 = 1 << 28;
/// Tema per le app a bitmap: `scuro << 24 | accento`.
const SYS_TEMA: u32 = 1 << 30;
/// `KEY_SYS | SYS_CERCA | su`: la casella di Cerca del titolo prende (1) o lascia i tasti (record 10).
pub const SYS_CERCA: u32 = 1 << 28;
/// `KEY_SYS | SYS_VAI | centesimi di secondo`: il punto del brano scelto sul player (record 12).
/// Il bit è anche quello di `KEY_CLICK`: l'app guarda prima `KEY_SYS`.
const SYS_VAI: u32 = 1 << 29;
/// PDF: disegna una fascia di stampa.
const SYS_STAMPA: u32 = 1 << 29;
/// Le larghezze di barra laterale e ispettore scelte tirandone il bordo, a chi li dichiara (record 14).
const SYS_LATI: u32 = SYS_FONT | SYS_WHEEL;
/// Voci dichiarate dalle app: `APP_IDS + id`, fuori dai numeri delle voci del sistema (1-999)
/// e delle app interne.
pub const APP_IDS: u16 = 4000;
/// «Indietro» quando è su il riproduttore intero: è del sistema, non dell'app.
const GIU: u16 = APP_IDS - 1;
/// Voci di «Manda a…»: 13 numeri da qui.
const MANDA: u16 = 3800;
/// Voci del menu «Allega» di Posta.
const ALLEGA: u16 = 3820;

/// Codice di un tasto per le app a comandi (`haiku_mk::sandbox::KEY_*`): Maiusc solo dove conta
/// (tasti non di testo, lettere con Ctrl o Alt); niente con Super.
pub fn code(k: Key, m: Mods) -> Option<u32> {
    if m.sup {
        // Super è del sistema: quello che il sistema non usa non diventa una lettera nell'app.
        return None;
    }
    let c = match k {
        Key::Up => KEY_UP,
        Key::Down => KEY_UP + 1,
        Key::Left => KEY_UP + 2,
        Key::Right => KEY_UP + 3,
        Key::PgUp => KEY_UP + 4,
        Key::PgDn => KEY_UP + 5,
        Key::Char(c) => c as u32,
        Key::Enter => 13,
        // Cancellare è uguale in ogni campo: parola (Ctrl o Alt), tutto (Ctrl+Maiusc, la × di Cerca).
        Key::Backspace if m.ctrl && m.shift => return Some(haiku_testo::K_TUTTO),
        Key::Backspace if m.ctrl || m.alt => return Some(haiku_testo::K_PAROLA),
        Key::Backspace => 8,
        Key::Tab => 9,
        Key::Esc => 27,
        Key::F(n) => KEY_F1 + n as u32 - 1,
        Key::Home => KEY_UP + 6,
        Key::End => KEY_UP + 7,
        Key::Delete => KEY_UP + 8,
        _ => return None,
    };
    let shift = m.shift && (!matches!(k, Key::Char(_)) || m.ctrl || m.alt);
    Some(c | if m.ctrl { KEY_CTRL } else { 0 } | if m.alt { KEY_ALT } else { 0 } | if shift { KEY_SHIFT } else { 0 })
}

/// Misure per le app che le chiedono: area `r` in punti e carattere a spaziatura fissa
/// (avanzamento in 1/64, altezza di riga, corpo; nel terminale una cella, `SYS_CELLS`).
/// L'avanzamento si misura al corpo vero, non a quello del pittore (che durante l'apertura
/// della finestra è rimpicciolito).
fn metrics(p: &mut Painter, th: &crate::theme::Theme, r: Rect) -> [u32; 2] {
    let f = p.fonts.as_mut();
    let cells = if f.as_ref().is_some_and(|f| f.celle.is_some()) { SYS_CELLS } else { 0 };
    let adv = f.map_or(8 * 64, |f| f.width(crate::text::Face::Mono, th.fs, crate::text::Weight::Regular, &"0".repeat(64))) as u32;
    let lh = (th.fs * 3 / 2 + 1).min(th.row_h) as u32;
    let dito = if th.row_h >= 44 { SYS_DITO } else { 0 };
    [KEY_SYS | (r.w as u32 & 0xFFF) << 12 | r.h as u32 & 0xFFF, KEY_SYS | SYS_FONT | cells | dito | (adv & 0xFFF) << 12 | (lh & 63) << 6 | th.fs as u32 & 63]
}

/// Le misure già dette a un'app a comandi: area, corpo e larghezze dei lati; e le sue caselle di testo.
#[derive(Default)]
pub struct Misure(pub Rect, pub i32, [i32; 2], pub super::caselle::Caselle);

impl Misure {
    /// Dice all'app quel che è cambiato dall'ultimo disegno; falso se niente.
    pub fn di(&mut self, p: &mut Painter, th: &crate::theme::Theme, r: Rect, d: &Decl, mut tasto: impl FnMut(u32)) -> bool {
        let lati = if d.lati == [None; 3] { [0; 2] } else { [p.posti[0], p.posti[1]] };
        let (area, tirati) = ((self.0, self.1) != (r, th.fs), self.2 != lati);
        if area {
            metrics(p, th, r).into_iter().for_each(&mut tasto);
        }
        if tirati {
            tasto(KEY_SYS | SYS_LATI | (lati[0] as u32) << 12 | lati[1] as u32);
        }
        (self.0, self.1, self.2) = (r, th.fs, lati);
        area || tirati
    }

    /// Come `paint_icons`, con le caselle di testo dell'app.
    pub fn disegna(&mut self, p: &mut Painter, th: &crate::theme::Theme, r: Rect, c: &[u8], icons: Option<&mut Icons>) {
        paint_media(p, th, r, c, icons, &mut |_, _, _, _, _, _| {}, Some(&mut self.3));
    }
}

/// Programma di un pacchetto `.hpk` da far partire nella sandbox (firma già controllata).
pub struct Pacco<'a> {
    pub elf: &'a [u8],
    /// Nome della sua cartella dei dati.
    pub id: &'a str,
    /// Non HaikuOS: solo se il kernel ha dichiarato il suo strato (`pacchetti::set_strato`).
    pub origin: haiku_pkg::Origin,
    /// Permessi e risorse del manifest: i primi li concede l'utente, le seconde il monolite.
    pub caps: u32,
    pub quota: haiku_pkg::manifest::Quota,
    /// Aperta senza installarla: i suoi dati restano in memoria e spariscono alla chiusura.
    pub prova: bool,
    /// Un gioco di Haiku Studio (`elf` è vuoto): lo esegue Studio, che lo trova nella sua cartella.
    pub gioco: Option<&'a [u8]>,
}

#[derive(Clone, Copy)]
pub struct Hooks {
    /// Prepara un pacchetto: numero del programma per gli altri ganci, o perché non può partire.
    pub load: fn(&Pacco) -> Result<u8, &'static str>,
    /// Un turno all'app, poi copia i suoi pixel. Falso se l'app non c'è (più).
    /// Il secondo argomento sono i permessi concessi dall'utente.
    /// Poi: permessi concessi dall'utente, finestra ridotta (app in background).
    pub frame: fn(u8, u32, bool, &mut [u8]) -> bool,
    /// Permessi chiesti dal programma (manifest nel suo ELF).
    pub wants: fn(u8) -> u32,
    /// Falso se la coda dell'app è piena: il tasto si riprova dopo.
    pub key: fn(u8, u32) -> bool,
    /// Finestra chiusa: l'app si chiude e le sue risorse tornano al sistema.
    pub close: fn(u8),
    /// Richiesta `File` sui file dati dall'utente (op, h, off, byte) e risposta della scrivania.
    pub req: fn(u8) -> Option<(u8, u16, u32, alloc::vec::Vec<u8>)>,
    pub answer: fn(u8, Option<&[u8]>),
    /// Vero se l'app ha tasti che non ha ancora letto.
    pub sorda: fn(u8) -> bool,
    /// Numero dell'ultima bitmap consegnata dal programma (`Call::Pixels`), se ne ha una.
    pub seq: fn(u8) -> Option<u32>,
    /// Ultima bitmap consegnata, letta sul posto: pixel, larghezza, altezza, pixel per riga e numero.
    /// La chiusura non deve chiamare il kernel.
    pub surf: fn(u8, &mut dyn FnMut(&[u32], u16, u16, usize, u32)) -> bool,
    /// Vero se il kernel ha spazio per le app grandi (heap grande): Studio gira in finestra, se no a
    /// schermo intero nel kernel.
    pub big: fn() -> bool,
}

static mut HOOKS: Option<Hooks> = None;

/// Vero se il kernel ha collegato le app isolate (sull'host no: restano le app interne).
pub fn ready() -> bool {
    hooks().is_some()
}

/// Vero se Studio può girare come app isolata in una finestra.
pub fn studio_ok() -> bool {
    hooks().is_some_and(|h| (h.big)())
}

/// Permessi chiesti dal programma `prog`, 0 senza kernel.
pub fn wants(prog: u8) -> u32 {
    hooks().map_or(0, |h| (h.wants)(prog))
}

/// Dal kernel, prima della scrivania (un solo thread).
pub fn set_hooks(h: Hooks) {
    // SAFETY: scritto una volta all'avvio, prima che la scrivania legga.
    unsafe { HOOKS = Some(h) };
}
fn hooks() -> Option<Hooks> {
    // SAFETY: vedi `set_hooks`.
    unsafe { *core::ptr::addr_of!(HOOKS) }
}

/// App di un pacchetto: titolo e finestra dal manifest, permessi sotto la sua chiave.
struct Ospite {
    n: u8,
    info: Prog,
    chiave: String,
    wants: u32,
    /// Perché non parte, se non parte.
    err: &'static str,
    /// È partita: se poi si ferma da sola, la finestra si chiude.
    viva: bool,
}

pub struct Iso {
    prog: u8,
    ospite: Option<Ospite>,
    px: alloc::vec::Vec<u8>,
    alive: bool,
    /// Ultimo disegno: angolo della finestra dell'app e grandezza di un suo pixel.
    at: (i32, i32, i32),
    /// Permessi da chiedere all'utente prima di avviare l'app; pulsanti Non consentire / Consenti.
    ask: u32,
    btn: [Rect; 2],
    bg: bool,
    /// Dichiarazione dell'app: ☰, riga in fondo, verbi della zona libera, misure.
    d: Decl,
    /// Misure mandate (area e corpo), per rimandarle solo quando cambiano.
    sent: Misure,
    /// File dati dall'utente (Apri con): l'app li vede come `h` = posizione + 1, solo questi.
    files: alloc::vec::Vec<Id>,
    /// Al posto del primo, quel che ne ha fatto un altro programma (`with_dati`): solo da leggere.
    dati: Option<alloc::vec::Vec<u8>>,
    /// Quale di loro è il documento, e com'era l'ultima volta che l'app lo ha scritto o riletto.
    doc: usize,
    mio: u64,
    resto: alloc::vec::Vec<u8>,
    /// L'allegato di Posta che arriva a pezzi (op 42).
    allegato: alloc::vec::Vec<u8>,
    allegabili: alloc::vec::Vec<Id>,
    /// Monitor attività: la lettura che sta prendendo a pezzi.
    foto: Option<alloc::sync::Arc<str>>,
    /// File dati ma non ancora annunciati all'app (`KEY_OPEN`), e uno già avuto che le si riapre (0 = nessuno).
    told: usize,
    riapri: usize,
    /// Archivi: i pezzi di un file che sta scrivendo (op 26).
    pezzi: alloc::vec::Vec<u8>,
    /// Anteprima: il testo che l'OCR sta leggendo, e se poi va negli appunti.
    ocr: (String, bool),
    /// «Manda a…»: le conversazioni del menu aperto.
    persone: [u32; 12],
    /// Il posto di ogni file in `files`, e quanti ce ne sono già dentro.
    posti: (alloc::collections::BTreeMap<Id, usize>, usize),
    chiedi: Option<Chiede>,
    /// Archivi: i file dati insieme (il primo lo dice all'app, gli altri li trova con `File` op 21) e se deve ancora saperlo.
    scelti: alloc::vec::Vec<Id>,
    nuovi: bool,
    /// PDF: le pagine dette dall'app, e l'ultima fascia di stampa che ha disegnato.
    fogli: usize,
    fascia: Option<alloc::vec::Vec<u8>>,
    /// Quante volte è partito il programma, da quel che si è già eseguito (`App::esegue`).
    partenze: u8,
    /// Testo: la persona ha appena incollato, e l'app può leggere gli appunti (`File` op 24).
    incolla: bool,
    letto_appunti: bool,
    /// Il fuso già detto all'Orologio.
    citta: u32,
    /// Ultima immagine ritoccata (comando 10): chiave e pixel, per non rifarla a ogni fotogramma.
    edited: Option<([i32; 9], crate::paint::Bitmap)>,
    /// Il player di sistema sotto l'app che lo dichiara (record 12).
    player: crate::player::Striscia,
    vis: crate::player::Visione,
    /// L'ora dell'ultimo giro: fra un avviso e l'altro dell'app il tempo del brano lo porta avanti il sistema.
    ora: u32,
    /// L'ultima volta che l'app aveva letto tutti i suoi tasti, e se da allora sono passati 2 s.
    letto: u32,
    sorda: bool,
    /// Tasti per l'app, in ordine: la coda del monolite ne tiene 16, qui aspettano gli altri (`tick`).
    coda: core::cell::RefCell<alloc::vec::Vec<u32>>,
    /// App a bitmap (`Prog::pix`): ultima consegna vista, area mandata, scala dello schermo.
    pix: Pix,
}

/// Bit del tipo di una consegna (`mk::userland::Front`): il fotogramma di un filmato, i suoi colori, i suoi livelli.
pub const FILM: u32 = 1;
pub const FILM_709: u32 = 2;
pub const FILM_PIENI: u32 = 4;

/// Stato di un'app a bitmap: l'ultima bitmap consegnata che la scrivania ha visto, l'area mandata
/// all'app (pixel veri), la scala dello schermo (1/256) e il puntatore che aspetta il suo turno
/// (un solo messaggio per fotogramma; il clic e il rilascio partono subito).
struct Pix {
    seq: u32,
    /// Copia dell'ultima bitmap consegnata, quella che si disegna.
    foto: crate::paint::Bitmap,
    /// Al suo posto, il fotogramma di un filmato.
    film: Option<hdraw::Film>,
    area: (i32, i32),
    scale: i32,
    /// Ultimo tema mandato (`SYS_TEMA`).
    tema: u32,
    ptr: Option<(i32, i32, bool)>,
    /// Il film a cui la finestra ha già preso le misure.
    di: Option<Id>,
}

impl Pix {
    fn quadro(&self) -> crate::player::Quadro<'_> {
        self.film.as_ref().map_or(crate::player::Quadro::Foto(&self.foto), crate::player::Quadro::Film)
    }
}

impl Iso {
    pub fn new(prog: u8) -> Iso {
        let ask = crate::perms::check(PROGS[prog as usize].title, wants(prog)).1;
        Iso::con(prog, ask, None)
    }
    fn con(prog: u8, ask: u32, ospite: Option<Ospite>) -> Iso {
        Iso { prog, ospite, px: alloc::vec![0; W * H], alive: false, at: (0, 0, 1), ask, btn: [Rect::new(0, 0, 0, 0); 2], bg: false, d: Decl::default(), sent: Misure::default(), files: alloc::vec::Vec::new(), dati: None, doc: 0, mio: 0, resto: Default::default(), allegato: Default::default(), allegabili: Default::default(), foto: None, told: 0, riapri: 0, pezzi: alloc::vec::Vec::new(), ocr: Default::default(), persone: [0; 12], posti: Default::default(), chiedi: None, scelti: alloc::vec::Vec::new(), nuovi: false, fogli: 0, fascia: None, partenze: 0, incolla: false, letto_appunti: false, citta: 0, edited: None, player: Default::default(), vis: Default::default(), ora: 0, coda: Default::default(), letto: 0, sorda: false, pix: Pix { seq: 0, foto: Default::default(), film: None, area: (0, 0), scale: 256, ptr: None, tema: u32::MAX, di: None } }
    }
    /// L'app numero `n` di `pacchetti`. La firma si controlla **ora**, a ogni avvio: un pacchetto
    /// toccato dopo l'installazione non parte.
    pub fn pacchetto(n: u8, fs: &Fs) -> Iso {
        use crate::pacchetti as pk;
        let mut info = Prog { title: pk::nome(n), w: 680, h: 480, kind: AppKind::Pkg(n), vec: true, pix: false };
        let (chiave, prova) = (pk::chiave(n), pk::in_prova(n));
        let byte = pk::file_di(fs, n).and_then(|f| pk::byte(fs, f));
        let r = byte.as_deref().ok_or("L'app non c'è più.").and_then(pk::apri).and_then(|(a, elf)| {
            // Su disco qualcuno ha messo un'altra app al suo posto?
            if pk::app(n).is_none_or(|x| x.id != a.id || x.dev != a.dev) {
                return Err("Il pacchetto è stato modificato dopo la firma.");
            }
            if let Some((w, h)) = a.window {
                (info.w, info.h) = (w as usize, h as usize);
            }
            let quota = haiku_pkg::Package::parse(byte.as_deref().unwrap_or_default()).ok().and_then(|p| haiku_pkg::Manifest::parse(p.manifest).ok()).map(|m| m.quota).unwrap_or_default();
            let h = hooks().ok_or("App isolata non disponibile")?;
            let caps = a.caps | haiku_caps::Caps::FREE.bits(); // schermo e tastiera sono di tutti
            let gioco = a.entry.ends_with(".hgame").then_some(elf);
            if gioco.is_some() {
                (info.w, info.h, info.pix) = (960, 640, true);
            }
            let elf = if gioco.is_some() { &[][..] } else { elf };
            Ok(((h.load)(&Pacco { elf, id: &a.id, origin: a.origin, caps, quota, prova, gioco })?, caps))
        });
        let (prog, wants, err) = match r {
            Ok((p, c)) => (p, c, ""),
            Err(e) => (u8::MAX, 0, e),
        };
        let ask = crate::perms::check(&chiave, wants).1;
        Iso::con(prog, ask, Some(Ospite { n, info, chiave, wants, err, viva: false }))
    }
    /// Permessi concessi e da chiedere dell'app.
    fn permessi(&self) -> (u32, u32) {
        match &self.ospite {
            Some(o) => crate::perms::check(&o.chiave, o.wants),
            None => crate::perms::check(self.info().title, wants(self.prog)),
        }
    }
    /// Come `new`, col file scelto dall'utente (Apri con).
    pub fn with_file(prog: u8, file: Option<Id>) -> Iso {
        let mut i = Iso::new(prog);
        match file {
            Some(f) if prog == ARCHIVI => _ = crate::app::App::give(&mut i, f),
            _ => i.files.extend(file),
        }
        i
    }
    /// `RAPIDA` sul PDF che un programma installato ha fatto dal file `f`.
    pub fn with_dati(f: Id, pdf: alloc::vec::Vec<u8>) -> Iso {
        let mut i = Iso::with_file(RAPIDA, Some(f));
        i.dati = Some(pdf);
        i
    }
    /// Raccolta `which` (1 Immagini con i filmati, 2 Musica) dal file numero `from`, se l'utente
    /// l'ha concessa (`Caps::PICTURES`, `MUSIC`). Ogni file diventa un `h` dell'app; un record:
    /// h u16, tipo u8 (1 immagine, 2 video, 3 audio), w u16, h u16, secondi u16, minuti u32
    /// (data), byte u32, segni u8 (bit 0 preferito), raccolte u8 (bit k = `fotocat::CATS[k]`), poi testi (n u8 + UTF-8): nome, cartella e,
    /// per l'audio, titolo, artista, album. Si ferma prima dei 4096 byte: l'app chiede il resto.
    fn library(&mut self, cx: &mut Ctx, which: u16, from: usize) -> Option<alloc::vec::Vec<u8>> {
        let (bit, dir) = match which {
            1 => (haiku_caps::Caps::PICTURES, cx.fs.pictures),
            2 => (haiku_caps::Caps::MUSIC, cx.fs.music),
            _ => return None,
        };
        let ok = self.permessi().0 & bit.bits() != 0;
        let mut ids = if ok { cx.fs.all_of(dir, |k| matches!(k, Kind::Image { .. } | Kind::Video { .. } | Kind::Audio { .. })) } else { alloc::vec::Vec::new() };
        if which == 2 {
            // Musica comprende i filmati (Movies): si guardano nella stessa app.
            if ok {
                ids.extend(cx.fs.all_of(cx.fs.movies, |k| matches!(k, Kind::Video { .. })));
            }
            // E ciò che la persona le ha aperto, dovunque stia (Download).
            let dati = self.files.iter().filter(|&&f| cx.fs.get(f).is_some_and(|n| matches!(n.kind, Kind::Audio { .. } | Kind::Video { .. })) && !ids.contains(&f)).copied();
            ids.extend(dati.collect::<alloc::vec::Vec<_>>());
        }
        if !ok && ids.is_empty() {
            return None;
        }
        let mut out = alloc::vec::Vec::new();
        for &id in ids.iter().skip(from) {
            // Solo a Foto: le persone nella foto.
            let pers = if which == 1 { crate::volti::di(cx.fs, id) } else { 0 };
            let n = cx.fs.node(id);
            let (t, w, hh, secs, extra): (u8, u32, u32, u32, [&str; 3]) = match &n.kind {
                Kind::Image { w, h, .. } => (1, *w, *h, 0, ["", "", ""]),
                Kind::Video { secs, .. } => {
                    let (w, h) = crate::app::aspect(cx.fs, id);
                    (2, w as u32, h as u32, *secs, ["", "", ""])
                }
                Kind::Audio { title, artist, album, secs, .. } => (3, 0, 0, *secs, [title, artist, album]),
                _ => continue,
            };
            let folder = cx.fs.label(n.parent);
            let mut r = alloc::vec::Vec::new();
            // `files` cresce e basta: la mappa si aggiorna con le voci nuove (con migliaia di foto cercare in fila costa troppo).
            while self.posti.1 < self.files.len() {
                self.posti.0.entry(self.files[self.posti.1]).or_insert(self.posti.1);
                self.posti.1 += 1;
            }
            let h = match self.posti.0.get(&id) {
                Some(&i) => i + 1,
                None => {
                    self.files.push(id);
                    self.files.len()
                }
            };
            // Anche quello che non entra in questa risposta: se no parte un «Apri con» non chiesto.
            self.told = self.told.max(self.files.len());
            r.extend_from_slice(&(h as u16).to_le_bytes());
            r.push(t);
            for v in [w.min(65535) as u16, hh.min(65535) as u16, secs.min(65535) as u16] {
                r.extend_from_slice(&v.to_le_bytes());
            }
            // Foto: il giorno dello scatto (EXIF), in minuti dal 1970, se no quelle di prima del 2026
            // non hanno un posto. Musica: la data del file.
            let data = if which == 1 { da_1970(crate::apps::fotocat::taken(cx.fs, id)) } else { n.mtime };
            r.extend_from_slice(&data.to_le_bytes());
            r.extend_from_slice(&(n.size.min(u32::MAX as u64) as u32).to_le_bytes());
            r.push(n.fav as u8);
            // Raccolte automatiche di Foto (`fotocat::CATS`, bit k = raccolta k): le decide il sistema.
            let cats = crate::apps::fotocat::CATS.iter().enumerate().filter(|c| crate::apps::fotocat::is_in(*c.1, cx.fs, id, cx.now_min)).fold(0u8, |m, c| m | 1 << c.0);
            r.push(if t == 3 { 0 } else { cats });
            if which == 1 {
                r.extend_from_slice(&pers.to_le_bytes());
            }
            let texts = [n.name.as_str(), folder, extra[0], extra[1], extra[2]];
            for s in &texts[..if t == 3 { 5 } else { 2 }] {
                let b = cut(s, 120);
                r.push(b.len() as u8);
                r.extend_from_slice(b);
            }
            if out.len() + r.len() > 4096 {
                break;
            }
            out.extend_from_slice(&r);
        }
        Some(out)
    }

    /// Le richieste di Archivi, sempre su un file `h` avuto dall'utente (o trovato dentro di esso):
    /// 17 tutti i suoi byte; 18 scrive `dati` nel percorso relativo `name` accanto a `h` (`off` minuti,
    /// `name/` crea la cartella; risposta: il nome preso); 19 il nome libero più vicino a `name` accanto a
    /// `h`; 20 scrive `dati` in una copia di passaggio e la apre; 21 l'elenco di `h` con dentro tutto, dal
    /// record `off`: h u16, cartella u8, byte u32, minuti u32, n u8 + percorso.
    fn archivio(&mut self, cx: &mut Ctx, (op, h, off, d): (u8, u16, u32, alloc::vec::Vec<u8>)) -> Option<alloc::vec::Vec<u8>> {
        let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
        let n = 1 + *d.first()? as usize;
        let name = core::str::from_utf8(d.get(1..n)?).ok()?;
        // Accanto a un archivio su un volume in sola lettura non si scrive: si va in Download.
        let dir = if cx.fs.read_only(f) { cx.fs.downloads } else { cx.fs.node(f).parent };
        let pulito = |s: &str| !matches!(s, "" | "." | "..") && !s.contains(['/', '\\']);
        match op {
            17 => Some(crate::archivi::byte_di(cx.fs, f)),
            // A pezzi: `[at u64][cap u32]`. Con `cap` 0 la misura e se il volume è in sola lettura.
            22 => {
                let a = d.get(n..n + 12)?;
                let at = u64::from_le_bytes(a[..8].try_into().ok()?);
                let cap = u32::from_le_bytes(a[8..].try_into().ok()?) as usize;
                let lontano = cx.fs.a_pezzi(f);
                let intero = if cx.fs.a_tratti(f) { None } else { Some(crate::archivi::byte_cow(cx.fs, f)) };
                let lungo = intero.as_ref().map_or(cx.fs.node(f).size, |b| b.len() as u64);
                if cap == 0 {
                    let mut r = lungo.to_le_bytes().to_vec();
                    r.push(lontano as u8);
                    return Some(r);
                }
                let quanti = lungo.checked_sub(at)?.min(cap as u64) as usize;
                match intero {
                    Some(b) => b.get(at as usize..at as usize + quanti).map(|b| b.to_vec()),
                    None => {
                        let mut o = alloc::vec::Vec::new();
                        o.try_reserve_exact(quanti).ok()?;
                        o.resize(quanti, 0);
                        cx.fs.pezzo(f, at, &mut o).ok().map(|()| o)
                    }
                }
            }
            // Un pezzo in più del file che op 18 o 20 chiuderà; con `off` 1 si butta tutto.
            // `off` 2 riscrive l'inizio (la testa di un 7z, che si sa alla fine).
            26 if off == 2 => {
                self.pezzi.get_mut(..d.len() - n)?.copy_from_slice(&d[n..]);
                Some(alloc::vec![1])
            }
            26 => {
                if off != 0 || self.pezzi.try_reserve(d.len() - n).is_err() {
                    self.pezzi = alloc::vec::Vec::new();
                    return None;
                }
                self.pezzi.extend_from_slice(&d[n..]);
                Some(alloc::vec![1])
            }
            18 => {
                let dati = intero(&mut self.pezzi, &d[n..])?;
                let mut parti: alloc::vec::Vec<&str> = name.split('/').collect();
                let ultimo = parti.pop()?;
                if !parti.iter().all(|p| pulito(p)) || !(ultimo.is_empty() || pulito(ultimo)) {
                    return None;
                }
                let dove = cx.fs.mkdirs(dir, &parti.join("/"), cx.now_min);
                if ultimo.is_empty() {
                    return Some(alloc::vec![1]);
                }
                let nome = cx.fs.free_name(dove, ultimo);
                crate::archivi::metti(cx.fs, dove, &nome, dati, None, if off == 0 { cx.now_min } else { off });
                Some(nome.into_bytes())
            }
            19 => pulito(name).then(|| cx.fs.free_name(dir, name).into_bytes()),
            20 => {
                let dati = intero(&mut self.pezzi, &d[n..])?;
                if !pulito(name) {
                    return None;
                }
                let dove = cx.fs.mkdirs(cx.fs.downloads, "Aperti da archivi", cx.now_min);
                let nome = cx.fs.free_name(dove, name);
                let id = crate::archivi::metti(cx.fs, dove, &nome, dati, None, cx.now_min);
                cx.reqs.push(Req::Open(id));
                Some(alloc::vec![1])
            }
            _ => {
                // Del primo dei file dati insieme si elencano tutti.
                let radici = if self.scelti.first() == Some(&f) { self.scelti.clone() } else { alloc::vec![f] };
                let mut coda: alloc::vec::Vec<(Id, alloc::string::String)> = radici.iter().rev().filter(|&&r| cx.fs.exists(r)).map(|&r| (r, cx.fs.node(r).name.clone())).collect();
                let (mut out, mut k) = (alloc::vec::Vec::new(), 0);
                while let Some((id, path)) = coda.pop() {
                    let nodo = cx.fs.node(id);
                    if nodo.is_dir() {
                        coda.extend(cx.fs.children(id).into_iter().rev().map(|c| (c, alloc::format!("{path}/{}", cx.fs.node(c).name))));
                    }
                    k += 1;
                    if k <= off || path.len() > 255 {
                        continue;
                    }
                    if out.len() + 12 + path.len() > 4096 {
                        break;
                    }
                    let h = match self.files.iter().position(|&x| x == id) {
                        Some(i) => i + 1,
                        None => {
                            self.files.push(id);
                            self.told = self.told.max(self.files.len());
                            self.files.len()
                        }
                    };
                    out.extend_from_slice(&(h as u16).to_le_bytes());
                    out.push(nodo.is_dir() as u8);
                    out.extend_from_slice(&(nodo.size.min(u32::MAX as u64) as u32).to_le_bytes());
                    out.extend_from_slice(&nodo.mtime.to_le_bytes());
                    out.push(path.len() as u8);
                    out.extend_from_slice(path.as_bytes());
                }
                Some(out)
            }
        }
    }

    /// Playlist M3U per Musica (col permesso «Musica»). 23: scrive in Documenti `nome.m3u` coi brani
    /// `h` (u16) e i percorsi relativi. 24: legge il file `h` e torna nome (n u8) e gli `h` dei brani
    /// che ci sono in raccolta: un M3U non dà accesso a niente di più.
    fn m3u(&mut self, cx: &mut Ctx, op: u8, h: u16, d: &[u8]) -> Option<alloc::vec::Vec<u8>> {
        if self.permessi().0 & haiku_caps::Caps::MUSIC.bits() == 0 {
            return None;
        }
        if op == 23 {
            let n = *d.first()? as usize;
            let nome = core::str::from_utf8(d.get(1..1 + n)?).ok()?.replace('/', "-");
            let docs = cx.fs.docs;
            let mut out = String::from("#EXTM3U\n");
            for c in d.get(1 + n..)?.chunks_exact(2) {
                let Some(&f) = (u16::from_le_bytes([c[0], c[1]]) as usize).checked_sub(1).and_then(|i| self.files.get(i)) else { continue };
                if let Some(Kind::Audio { title, artist, secs, .. }) = cx.fs.get(f).map(|n| &n.kind) {
                    let (mia, sua) = (cx.fs.chain(docs), cx.fs.chain(f));
                    let comuni = mia.iter().zip(&sua).take_while(|(a, b)| a == b).count();
                    let su = core::iter::repeat_n("..", mia.len() - comuni);
                    let giu = sua[comuni..].iter().map(|&i| cx.fs.node(i).name.as_str());
                    out += &alloc::format!("#EXTINF:{secs},{artist} - {title}\n{}\n", su.chain(giu).collect::<alloc::vec::Vec<_>>().join("/"));
                }
            }
            let file = alloc::format!("{nome}.m3u");
            let f = match cx.fs.lookup(docs, &file) {
                Some(f) => f,
                None => cx.fs.add(docs, &file, Kind::Text(String::new()), 0, cx.now_min),
            };
            if cx.office_store.is_some_and(|w| !w(&file, out.as_bytes(), true)) {
                cx.reqs.push(Req::Notify { app: self.info().kind, title: file.clone(), body: "Salvato solo in questa sessione: il disco non risponde.".into() });
            }
            let node = cx.fs.node_mut(f);
            (node.size, node.mtime, node.kind) = (out.len() as u64, cx.now_min, Kind::Text(out));
            cx.reqs.push(Req::Notify { app: self.info().kind, title: file, body: "In Documenti.".into() });
            return Some(alloc::vec![1]);
        }
        let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
        let (nome, dir) = (cx.fs.node(f).name.clone(), cx.fs.node(f).parent);
        let ext = nome.rsplit_once('.')?;
        if !ext.1.eq_ignore_ascii_case("m3u") && !ext.1.eq_ignore_ascii_case("m3u8") {
            return None;
        }
        let testo = String::from_utf8_lossy(cx.fs.testo(f)).into_owned();
        let mut brani = cx.fs.all_of(cx.fs.music, |k| matches!(k, Kind::Audio { .. }));
        brani.extend(self.files.iter().copied().filter(|&i| matches!(cx.fs.get(i).map(|n| &n.kind), Some(Kind::Audio { .. }))));
        let mut out = alloc::vec::Vec::new();
        let n = cut(ext.0, 48);
        out.push(n.len() as u8);
        out.extend_from_slice(n);
        for riga in testo.lines().map(str::trim).filter(|r| !r.is_empty() && !r.starts_with('#')) {
            let riga = riga.trim_start_matches('\u{feff}').replace('\\', "/");
            // Il percorso, o almeno lo stesso nome di file (playlist di un altro computer).
            let base = riga.rsplit('/').next().unwrap_or(&riga);
            let id = cx.fs.resolve(dir, &riga).filter(|i| brani.contains(i)).or_else(|| brani.iter().copied().find(|&i| cx.fs.node(i).name == base));
            let Some(id) = id else { continue };
            let k = match self.files.iter().position(|&x| x == id) {
                Some(k) => k + 1,
                None => {
                    self.files.push(id);
                    self.files.len()
                }
            };
            self.told = self.told.max(k);
            if out.len() + 2 > 4096 {
                break;
            }
            out.extend_from_slice(&(k as u16).to_le_bytes());
        }
        Some(out)
    }

    /// Solo per il Monitor attività (docs/monitor.md): 50 l'ultima lettura, a pezzi da `off` (vuota = non è ancora
    /// pronta), 51 chiude, ferma o porta davanti (`h`) la finestra `off`, 52 il rapporto nei Documenti, a pezzi (`off` =
    /// quant'è lungo).
    fn misure(&mut self, cx: &mut Ctx, op: u8, h: u16, off: u32, nome: Option<&str>, d: &[u8]) -> Option<alloc::vec::Vec<u8>> {
        use haiku_monitor::Fai;
        if self.info().kind != AppKind::Monitor {
            return None;
        }
        match op {
            50 => {
                crate::misure::ganci()?;
                if off == 0 {
                    self.foto = crate::misure::testo();
                }
                let t = self.foto.as_deref().unwrap_or("").as_bytes();
                let t = &t[t.len().min(off as usize)..];
                return Some(t[..t.len().min(4096)].to_vec());
            }
            51 => super::monitor::esegui(cx, [Fai::Chiudi, Fai::Ferma, Fai::Mostra].get(h as usize)?(off)),
            _ => {
                let nome = nome.filter(|n| !n.is_empty() && !n.contains('/') && !n.starts_with('.') && off < 1 << 20)?;
                self.allegato.extend_from_slice(d.get(1 + nome.len()..)?);
                if self.allegato.len() >= off as usize {
                    let t = String::from_utf8(core::mem::take(&mut self.allegato)).ok()?;
                    super::monitor::esegui(cx, Fai::Salva(nome.into(), t));
                }
            }
        }
        Some(alloc::vec::Vec::new())
    }

    /// Testo dalle immagini per Anteprima (`ia::leggi`, docs/ia-locale.md). Parte con op 29 `off` 0 (l'immagine
    /// `h`, poi negli appunti) o op 26 (i punti di una pagina: larghezza u16 nel nome, `off` 1 = negli appunti);
    /// op 29 `off` 1 fa un passo, `off` 2 e seguenti danno il testo a pezzi. Risposta: stato (0 legge, 1 fatto,
    /// 2 errore) e testo.
    fn ocr(&mut self, cx: &mut Ctx, op: u8, h: u16, off: u32, d: &[u8]) -> Option<alloc::vec::Vec<u8>> {
        let stato = |s: u8, t: &[u8]| {
            let mut v = alloc::vec![s];
            v.extend_from_slice(t);
            v
        };
        let inizio = if op == 26 {
            let larga = u16::from_le_bytes([*d.get(1)?, *d.get(2)?]) as usize;
            let px: alloc::vec::Vec<u32> = d.get(3..)?.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            Some((crate::ia::leggi(&px, larga), off != 0))
        } else if off == 0 {
            let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
            let (b, _) = crate::ritocca::piena(cx.fs, f)?;
            let b = crate::importa::entro(b, 2048);
            Some((crate::ia::leggi(&b.px, b.w as usize), true))
        } else {
            None
        };
        if let Some((esito, copia)) = inizio {
            self.ocr = (String::new(), copia);
            return Some(match esito {
                Ok(()) => stato(0, b""),
                Err(e) => stato(2, e.as_bytes()),
            });
        }
        if off >= 2 {
            let t = self.ocr.0.as_bytes();
            let at = (off as usize - 2).saturating_mul(4000).min(t.len());
            return Some(stato(1, &t[at..t.len().min(at + 4000)]));
        }
        Some(match crate::ia::passo(&mut self.ocr.0) {
            crate::ia::Passo::Finito => {
                if self.ocr.1 && !self.ocr.0.trim().is_empty() {
                    cx.clip.clear();
                    cx.clip.push_str(self.ocr.0.trim_end());
                }
                stato(1, &[self.ocr.0.trim().is_empty() as u8])
            }
            crate::ia::Passo::Errore(e) => stato(2, e.as_bytes()),
            _ => stato(0, b""),
        })
    }

    /// Serve una richiesta `File` sui file dati dall'utente; le altre le serve il kernel.
    fn serve(&mut self, cx: &mut Ctx, (op, h, off, d): (u8, u16, u32, alloc::vec::Vec<u8>)) -> Option<alloc::vec::Vec<u8>> {
        let name = d.get(1..1 + *d.first()? as usize).and_then(|b| core::str::from_utf8(b).ok());
        if op == 5 {
            // Nuovo file in Documenti, col nome libero più vicino a quello chiesto.
            let name = name.filter(|n| !n.is_empty() && !n.contains('/') && !n.starts_with('.'))?;
            let docs = cx.fs.docs;
            let n = cx.fs.free_name(docs, name);
            // Un pacchetto (il gioco esportato da Studio) è fatto di byte, non di testo.
            let vuoto = if n.ends_with(".hpk") { Kind::Office(alloc::vec::Vec::new()) } else { Kind::Text(String::new()) };
            let f = cx.fs.add(docs, &n, vuoto, 0, cx.now_min);
            self.files.push(f);
            self.told = self.files.len();
            return Some(alloc::vec![self.files.len() as u8]);
        }
        if matches!(op, 17..=22 | 26) && self.prog == ARCHIVI || op == 22 && matches!(self.prog, PROIETTORE | CONSOLE | DOS) {
            return self.archivio(cx, (op, h, off, d));
        }
        if op == 6 {
            return self.library(cx, h, off as usize);
        }
        if matches!(op, 50..=52) {
            return self.misure(cx, op, h, off, name, &d);
        }
        if (23..=24).contains(&op) && self.prog == MUSICA {
            return self.m3u(cx, op, h, &d);
        }
        if op == 19 && self.prog == 12 {
            // Anteprima: salva una copia ritoccata dell'immagine `h` (`ritocca.rs`); risposta = il nome.
            let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
            return crate::ritocca::copia(cx.fs, f, d.get(1..)?, cx.now_min).map(String::into_bytes);
        }
        if op == 27 && self.prog == PAGINE {
            // PDF da proteggere: 32 byte casuali, ricavati a senso unico dal seme del kernel e dall'ora.
            use sha2::Digest;
            let seed = sha2::Sha256::new().chain_update(b"pdf").chain_update(crate::password_dati::random()).chain_update(cx.now_ms.to_le_bytes());
            return Some(seed.finalize().to_vec());
        }
        if op == 28 && self.prog == PAGINE {
            // PDF esportato in Word: il testo arriva a pezzi (`off` = quale), `off` = MAX lo chiude.
            if off != u32::MAX {
                if off == 0 {
                    self.pezzi.clear();
                }
                let t = d.get(1..)?;
                if self.pezzi.len() + t.len() > 512 << 10 {
                    return None;
                }
                self.pezzi.extend_from_slice(t);
                return Some(alloc::vec::Vec::new());
            }
            let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
            let text = core::mem::take(&mut self.pezzi);
            let data = crate::apps::documents::docx(&text)?;
            let name = &cx.fs.node(f).name;
            let stem = name.rsplit_once('.').map_or(name.as_str(), |a| a.0);
            let (docs, size) = (cx.fs.docs, data.len() as u64);
            let n = cx.fs.free_name(docs, &alloc::format!("{stem}.docx"));
            if cx.office_store.is_some_and(|write| !write(&n, &data, false)) {
                return None;
            }
            cx.fs.add(docs, &n, Kind::Office(data), size, cx.now_min);
            return Some(alloc::vec::Vec::new());
        }
        if (op == 29 && matches!(self.prog, 12 | PAGINE)) || (op == 26 && self.prog == PAGINE) {
            return self.ocr(cx, op, h, off, &d);
        }
        if (10..=13).contains(&op) {
            // Foto: 10 nel Cestino, 11 rimesso, 12 preferito sì/no (risposta: stato), 13 Proprietà
            // (coppie di testi n u8 + UTF-8: etichetta, valore). Solo file della raccolta avuti.
            let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
            let r = match op {
                10 => cx.fs.trash_it(f).is_ok() as u8,
                11 => {
                    cx.fs.restore(f);
                    1
                }
                12 => {
                    let v = !cx.fs.node(f).fav;
                    cx.fs.node_mut(f).fav = v;
                    v as u8
                }
                _ => {
                    let mut out = alloc::vec::Vec::new();
                    for (l, v) in crate::apps::fotocat::details(cx.fs, f, cx.now_min) {
                        for t in [l, v.as_str()] {
                            let b = cut(t, 100);
                            out.push(b.len() as u8);
                            out.extend_from_slice(b);
                        }
                    }
                    return Some(out);
                }
            };
            return Some(alloc::vec![r]);
        }
        if op == 62 {
            // Foto di una persona (solo Contatti): `h` = il file da cui prenderla, o a pezzi (`off` = byte in
            // tutto, 0 = via); `off` = MAX: il nome nuovo di chi si chiamava come il pezzo.
            if self.info().kind != AppKind::Contacts {
                return None;
            }
            let nome = name?;
            let pezzo = d.get(1 + nome.len()..)?;
            if off == u32::MAX {
                crate::rubrica_dati::rinomina_foto(core::str::from_utf8(pezzo).ok()?, nome);
                return Some(alloc::vec::Vec::new());
            }
            let dati = if h != 0 {
                let f = *self.files.get(h as usize - 1).filter(|&&f| cx.fs.exists(f))?;
                crate::importa::jpeg_of(cx.fs, f)?.1
            } else {
                if off > 4 << 20 {
                    return None;
                }
                self.allegato.extend_from_slice(pezzo);
                if self.allegato.len() < off as usize {
                    return Some(alloc::vec::Vec::new());
                }
                core::mem::take(&mut self.allegato)
            };
            return crate::rubrica_dati::metti_foto(nome, &dati).then(alloc::vec::Vec::new);
        }
        if matches!(op, 60 | 61) {
            // Rubrica di sistema (docs/contatti.md): 60 la legge (`off`), col permesso dato dalla persona;
            // 61 la riscrive a pezzi, e il pezzo vuoto chiude: solo Contatti.
            let mia = self.info().kind == AppKind::Contacts;
            if op == 60 {
                return (mia || self.permessi().0 & haiku_caps::Caps::CONTACTS.bits() != 0).then(|| crate::rubrica_dati::read(off as usize, 4096));
            }
            let pezzo = d.get(1 + *d.first()? as usize..)?;
            return (mia && crate::rubrica_dati::write(off as usize, pezzo)).then(alloc::vec::Vec::new);
        }
        if matches!(op, 40 | 41) {
            // Account di rete (docs/posta.md): solo le app che li usano, col permesso di rete.
            if !matches!(self.info().kind, AppKind::Mail | AppKind::Calendar | AppKind::Contacts | AppKind::Phone) || self.permessi().0 & haiku_caps::Caps::NET.bits() == 0 {
                return None;
            }
            if op == 41 {
                let tutti = crate::password_dati::conti(self.info().kind == AppKind::Phone);
                let resto = tutti.as_bytes().get(off as usize..).unwrap_or(&[]);
                return Some(resto[..resto.len().min(4096)].to_vec());
            }
            let s = core::str::from_utf8(d.get(1 + *d.first()? as usize..)?).ok()?;
            return crate::password_dati::conto_save(s, cx.now_min as u64 * 60_000, self.info().kind == AppKind::Phone).then(alloc::vec::Vec::new);
        }
        if op == 63 {
            // Chiamate cifrate chieste da Messaggi (`voce_dati`): 0 il prossimo ordine, 1 come va.
            if self.info().kind != AppKind::Phone || self.permessi().0 & haiku_caps::Caps::NET.bits() == 0 {
                return None;
            }
            if off == 0 {
                return Some(crate::voce_dati::prendi().into_bytes());
            }
            crate::voce_dati::dice(core::str::from_utf8(d.get(1 + *d.first()? as usize..)?).ok()?);
            return Some(alloc::vec::Vec::new());
        }
        if op == 42 {
            // Allegato salvato da Posta in Download: nome, pezzo; `off` = lunghezza intera.
            if self.info().kind != AppKind::Mail || off > 32 << 20 {
                return None;
            }
            let name = name.filter(|n| !n.is_empty() && !n.contains('/') && !n.starts_with('.'))?;
            self.allegato.extend_from_slice(d.get(1 + name.len()..)?);
            if self.allegato.len() >= off as usize {
                let dati = core::mem::take(&mut self.allegato);
                let (dir, n) = (cx.fs.downloads, dati.len() as u64);
                let libero = cx.fs.free_name(dir, name);
                cx.fs.add(dir, &libero, crate::archivi::tipo(name, dati), n, cx.now_min);
            }
            return Some(alloc::vec::Vec::new());
        }
        if op == 43 {
            // Posta, «Allega»: il file lo sceglie l'utente fra i più recenti; l'app vede solo quello.
            if self.info().kind != AppKind::Mail {
                return None;
            }
            let fs = &*cx.fs;
            let mut v: alloc::vec::Vec<Id> = [fs.docs, fs.downloads, fs.pictures]
                .into_iter()
                .flat_map(|d| fs.sorted(d, crate::fs::Sort::Name, false))
                .filter(|&f| matches!(fs.node(f).kind, Kind::Text(_) | Kind::Code(_) | Kind::Rich(_) | Kind::Office(_) | Kind::Image { .. }))
                .collect();
            v.sort_by_key(|&f| u32::MAX - fs.node(f).mtime);
            v.truncate(12);
            let voci = v.iter().enumerate().map(|(k, &f)| crate::app::MenuItem::vera(fs.node(f).name.clone(), ALLEGA + k as u16)).collect();
            self.allegabili = v;
            self.chiedi = Some(Chiede::Menu(voci, self.at.0 + 160, self.at.1 + 8));
            return Some(alloc::vec::Vec::new());
        }
        if op == 44 {
            // Il file scelto: nome e byte, un pezzo da `off`.
            let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
            if self.info().kind != AppKind::Mail {
                return None;
            }
            if off == 0 {
                let (nome, dati) = match &cx.fs.node(f).kind {
                    Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => (cx.fs.node(f).name.clone(), t.clone().into_bytes()),
                    Kind::Office(v) => (cx.fs.node(f).name.clone(), v.clone()),
                    _ => crate::importa::jpeg_of(cx.fs, f)?,
                };
                let n = cut(&nome, 100);
                self.allegato = [&[n.len() as u8][..], n, &dati].concat();
            }
            let resto = self.allegato.get(off as usize..)?;
            return Some(resto[..resto.len().min(4096)].to_vec());
        }
        if op == 15 {
            // Chiudi la finestra (Esc o Spazio in Anteprima).
            cx.reqs.push(crate::app::Req::CloseMe);
            return Some(alloc::vec::Vec::new());
        }
        if op == 16 {
            // Anteprima: le immagini della cartella del file `h`, per nome (permesso «leggere i
            // file»): h u16, nome (n u8 + UTF-8), dal numero `off`.
            if self.permessi().0 & haiku_caps::Caps::FS_READ.bits() == 0 {
                return None;
            }
            let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
            let dir = cx.fs.node(f).parent;
            let ids = cx.fs.sorted(dir, crate::fs::Sort::Name, false);
            let mut out = alloc::vec::Vec::new();
            for &id in ids.iter().filter(|&&i| matches!(cx.fs.node(i).kind, Kind::Image { .. })).skip(off as usize) {
                let nm = cut(&cx.fs.node(id).name, 100);
                if out.len() + 7 + nm.len() > 4096 {
                    break;
                }
                let k = match self.files.iter().position(|&x| x == id) {
                    Some(k) => k + 1,
                    None => {
                        self.files.push(id);
                        self.files.len()
                    }
                };
                self.told = self.told.max(k);
                let (w, hh) = crate::app::aspect(cx.fs, id);
                for v in [k as u16, w.clamp(1, 65535) as u16, hh.clamp(1, 65535) as u16] {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                out.push(nm.len() as u8);
                out.extend_from_slice(nm);
            }
            return Some(out);
        }
        if op == 14 {
            // Musica: brano in corso per il Centro di controllo (`h` 0 = nessuno, `off` = posizione
            // in ms, primo byte dopo il nome: bit 0 suona, 1 casuale, 2 ripeti; poi u16 = brano dopo, 0 = nessuno).
            // Risposta: nulla.
            let file = |h: usize| h.checked_sub(1).and_then(|i| self.files.get(i)).copied().filter(|&f| cx.fs.exists(f));
            let track = file(h as usize);
            cx.media.poi = d.get(2..4).and_then(|b| file(u16::from_le_bytes([b[0], b[1]]) as usize));
            let stato = d.get(1).copied().unwrap_or(0);
            let playing = track.is_some() && stato & 1 != 0;
            // Uno alla volta: chi parte ferma chi suonava, e chi è fermo non toglie il posto a un altro.
            match cx.media.chi.filter(|&c| c != self.prog) {
                Some(_) if !playing => return Some(alloc::vec::Vec::new()),
                Some(c) if cx.media.playing => cx.media.basta = Some(c),
                _ => {}
            }
            cx.media.chi = track.map(|_| self.prog);
            (cx.media.casuale, cx.media.ripeti) = (stato & 2 != 0, stato & 4 != 0);
            let (title, artist) = track.map(|f| crate::apps::music::meta(cx.fs, f)).map(|m| (m.0, m.1)).unwrap_or_default();
            let changed = cx.media.track != track || cx.media.playing != playing;
            cx.media.track = track;
            (cx.media.title, cx.media.artist, cx.media.playing, cx.media.pos) = (title, artist, playing, off);
            // Quanto dura un film lo sa solo chi lo legge.
            let suo = d.get(2..6).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            cx.media.dur = suo.unwrap_or_else(|| track.map_or(0, |f| crate::apps::music::secs(cx.fs, f) * 1000));
            if changed && playing {
                cx.reqs.push(crate::app::Req::NowPlaying);
            }
            return Some(alloc::vec::Vec::new());
        }
        if op == 8 || op == 9 {
            // 8: «Manda a…» del file `h` della raccolta (Messaggi lo manda, l'app non vede i byte);
            // 9: cerca i volti sul dispositivo (raccolta Persone), risposta = foto esaminate.
            if op == 9 && h == 1 {
                // Accende o spegne le persone: 1 accese, 0 spente, 2 manca il modello.
                let si = !cx.fs.persone.acceso;
                let r = if crate::volti::accendi(cx.fs, si) { si as u8 } else { 2 };
                return Some(alloc::vec![r]);
            }
            if op == 9 {
                return Some((crate::importa::find_faces(cx.fs) as u16).to_le_bytes().to_vec());
            }
            let f = *self.files.get((h as usize).checked_sub(1)?)?;
            let (name, data) = crate::importa::jpeg_of(cx.fs, f)?;
            crate::messaggi_dati::share(name, data);
            // La persona la sceglie qui, da un menu del sistema: l'app non vede la rubrica. Senza conversazioni
            // si apre Messaggi, come prima.
            let persone = crate::messaggi_dati::persone(12);
            if persone.is_empty() {
                cx.reqs.push(crate::app::Req::Launch(AppKind::Messages));
            } else {
                let mut v: alloc::vec::Vec<_> = persone.into_iter().enumerate().map(|(k, (id, nome))| {
                    self.persone[k] = id;
                    crate::app::MenuItem::vera(alloc::format!("Manda a {nome}"), MANDA + k as u16)
                }).collect();
                v.push(crate::app::MenuItem::new("Altra conversazione…", "", MANDA + 12));
                self.chiedi = Some(Chiede::Menu(v, self.at.0 + 160, self.at.1 + 8));
            }
            return Some(alloc::vec::Vec::new());
        }
        if op == 53 {
            // Il file del Dizionario (dati del sistema, in sola lettura: anche il correttore), 4 KB per volta.
            return Some(crate::dizionario::leggi(off));
        }
        if op == 7 {
            // Password della persona (Nascoste di Foto): risposta 1 = aperto subito (nessuna
            // password), 0 = chiesta; se è giusta arriva poi il tasto `KEY_MENU | 0xFFFF`.
            if cx.has_password {
                cx.reqs.push(crate::app::Req::Unlock(self.info().kind));
            }
            return Some(alloc::vec![!cx.has_password as u8]);
        }
        if op == 18 && h == 0 && matches!(self.prog, PAGINE | RAPIDA) {
            // Stampa: senza dati, quante pagine sono (`off`); coi dati, la fascia chiesta.
            match d.get(1..)? {
                [] => self.fogli = off as usize,
                b => self.fascia = Some(b.to_vec()),
            }
            return Some(alloc::vec::Vec::new());
        }
        if op == 24 && core::mem::take(&mut self.incolla) | (off > 0 && self.letto_appunti) {
            // Gli appunti a Testo, solo dopo che la persona ha incollato: 4 KB da `off`.
            let c = cx.clip.as_bytes();
            let pezzo = c.get((off as usize).min(c.len())..)?;
            self.letto_appunti = pezzo.len() >= 4096;
            return Some(pezzo[..pezzo.len().min(4096)].to_vec());
        }
        if op == 23 && matches!(self.prog, PAGINE | TESTO | TESTO_BIS) {
            // Copia: il testo scelto va negli appunti, a pezzi (`off` = quale).
            let t = core::str::from_utf8(d.get(1..)?).ok()?;
            if off == 0 {
                cx.clip.clear();
            }
            cx.clip.push_str(t);
            return Some(alloc::vec::Vec::new());
        }
        let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
        let off = off as usize;
        let node = cx.fs.node(f);
        let bytes: &[u8] = match &node.kind {
            _ if self.dati.is_some() && op != 17 => return None,
            _ if self.dati.is_some() => self.dati.as_ref()?,
            Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => t.as_bytes(),
            Kind::Office(v) => v,
            _ => return None,
        };
        match op {
            // 17: il file intero, dritto nella memoria dell'app (i PDF).
            1 | 17 => Some(bytes.get(off.min(bytes.len())..)?.to_vec()),
            3 => Some(node.name.as_bytes().to_vec()),
            // 18: lo stesso, dalla memoria dell'app in un colpo solo (i PDF).
            2 | 18 if off <= bytes.len() + self.resto.len() => {
                // `resto`: la lettera che il pezzo di prima ha spezzato a metà.
                let resto = core::mem::take(&mut self.resto);
                let mut v = if off <= bytes.len() { bytes[..off].to_vec() } else if off == bytes.len() + resto.len() { [bytes, &resto[..]].concat() } else { return None };
                v.extend_from_slice(&d[1 + d[0] as usize..]);
                let (docs, name) = (node.parent == cx.fs.docs, node.name.clone());
                self.mio = crate::desk::impronta(&v);
                if docs && cx.office_store.is_some_and(|w| !w(&name, &v, true)) {
                    cx.reqs.push(Req::Notify { app: self.info().kind, title: self.title(cx.fs), body: "Salvato solo in questa sessione: il disco non risponde.".into() });
                }
                let node = cx.fs.node_mut(f);
                (node.size, node.mtime) = (v.len() as u64, cx.now_min);
                let resto = &mut self.resto;
                let mut testo = |v: alloc::vec::Vec<u8>| {
                    String::from_utf8(v).or_else(|e| {
                        // Solo una lettera a metà in fondo: il prossimo pezzo la finisce.
                        let (taglio, rotta) = (e.utf8_error().valid_up_to(), e.utf8_error().error_len());
                        let mut v = e.into_bytes();
                        *resto = v.split_off(taglio);
                        rotta.map_or_else(|| String::from_utf8(v).ok(), |_| None).ok_or(())
                    })
                };
                node.kind = match &node.kind {
                    Kind::Office(_) => Kind::Office(v),
                    Kind::Code(_) => Kind::Code(testo(v).ok()?),
                    Kind::Rich(_) => Kind::Rich(testo(v).ok()?),
                    _ => Kind::Text(testo(v).ok()?),
                };
                Some(alloc::vec::Vec::new())
            }
            _ => None,
        }
    }
    /// Risposta dell'utente alla richiesta dei permessi.
    fn answer(&mut self, allow: bool) {
        crate::perms::set(self.ospite.as_ref().map_or(self.info().title, |o| &o.chiave), self.ask, allow);
        self.ask = 0;
    }
    fn info(&self) -> Prog {
        self.ospite.as_ref().map_or_else(|| PROGS[self.prog as usize], |o| o.info)
    }
    fn send(&self, k: u32) {
        let mut q = self.coda.borrow_mut();
        // Subito, se nessuno aspetta prima: l'app lo legge su un altro core e il prossimo fotogramma è già nuovo.
        if !(self.alive && q.is_empty() && hooks().is_some_and(|h| (h.key)(self.prog, k))) {
            q.push(k);
        }
    }
    /// Dice all'app a bitmap quanti pixel veri ha il posto `r`.
    fn area(&mut self, cx: &Ctx, r: Rect) {
        self.at = (r.x, r.y, 1);
        self.pix.scale = cx.scale.max(1);
        let area = ((r.w * self.pix.scale >> 8).clamp(1, 4095), (r.h * self.pix.scale >> 8).clamp(1, 4095));
        if self.d.sys && self.pix.area != area {
            self.pix.area = area;
            self.send(KEY_SYS | SYS_PTR | SYS_AREA | (area.0 as u32) << 12 | area.1 as u32);
        }
    }
    /// Punto (x, y) della scrivania in pixel dell'area dell'app a bitmap.
    fn at_px(&self, x: i32, y: i32) -> (i32, i32) {
        let (ox, oy, _) = self.at;
        ((((x - ox) * self.pix.scale) >> 8).clamp(0, 4095), (((y - oy) * self.pix.scale) >> 8).clamp(0, 4095))
    }
    /// Manda all'app a bitmap il puntatore in (x, y) con o senza il tasto sinistro.
    fn send_ptr(&self, (x, y): (i32, i32), left: bool) {
        self.send(KEY_SYS | SYS_PTR | (left as u32 * PTR_LEFT) | (x as u32) << 12 | y as u32);
    }
    /// Manda l'ultimo puntatore che aspettava (prima di un clic o di un tasto, per l'ordine).
    fn flush_ptr(&mut self) {
        if let Some((x, y, left)) = self.pix.ptr.take() {
            self.send_ptr((x, y), left);
        }
    }
}

impl Drop for Iso {
    fn drop(&mut self) {
        // Aperta senza installarla: le scelte sui permessi valevano solo questa volta.
        if let Some(o) = self.ospite.as_ref().filter(|o| crate::pacchetti::in_prova(o.n)) {
            crate::perms::forget(&o.chiave);
        }
        if let Some(h) = hooks() {
            (h.close)(self.prog);
        }
        if self.info().kind == AppKind::Phone {
            crate::voce_dati::caduta();
        }
    }
}

impl App for Iso {
    fn fogli(&self) -> Option<usize> {
        matches!(self.prog, PAGINE | RAPIDA).then_some(self.fogli)
    }
    fn chiedi_fascia(&mut self, pagina: usize, n: u32, dpi: u32) {
        self.fascia = None;
        self.send(KEY_SYS | SYS_STAMPA | (dpi.min(0x1FF)) << 20 | (pagina.min(0xFFF) as u32) << 8 | n.min(0xFF));
    }
    fn fascia_stampa(&mut self) -> Option<alloc::vec::Vec<u8>> {
        self.fascia.take()
    }
    fn attesa(&self) -> bool {
        self.sorda
    }
    fn guscio(&self) -> crate::app::Guscio {
        crate::app::Guscio::Nativo(self.prog)
    }
    fn kind(&self) -> AppKind {
        self.info().kind
    }
    /// Il nome del file dato (Musica dice brano o album); il Calendario invece lo importa e resta «Calendario».
    fn title(&self, fs: &Fs) -> String {
        if matches!(self.info().kind, AppKind::Preview | AppKind::Music | AppKind::Archivi) {
            if let Some(t) = self.d.pagina.clone().filter(|t| !t.is_empty()) {
                return t;
            }
        }
        if self.ospite.as_ref().is_some_and(|o| crate::pacchetti::in_prova(o.n)) {
            return alloc::format!("{} ({})", self.info().title, crate::lang::tr("non installata"));
        }
        // Calendario e Contatti importano il file dato, Foto e Musica vedono una raccolta: il nome resta quello dell'app.
        match self.files.get(self.doc).filter(|&&f| fs.exists(f) && !matches!(self.info().kind, AppKind::Calendar | AppKind::Contacts | AppKind::Photos | AppKind::Music | AppKind::Mail) && !fs.node(f).name.ends_with(".hpk")) {
            Some(&f) => fs.node(f).name.clone(),
            None => crate::lang::tr(self.info().title).into(),
        }
    }
    fn size(&self) -> (i32, i32) {
        let p = self.info();
        if p.vec {
            return (p.w as i32, p.h as i32);
        }
        let k = (384 / p.w).clamp(1, 6) as i32;
        (p.w as i32 * k, p.h as i32 * k)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        if self.ask != 0 {
            let tr = crate::lang::tr;
            let (x, mut y) = (r.x + 16, r.y + 16);
            p.text(x, y, th.fs, &alloc::format!("{} {}", tr(self.info().title), tr("chiede di:")), th.text);
            for n in crate::perms::names(self.ask) {
                y += th.fs + 8;
                p.text(x + 8, y, th.fs, &alloc::format!("• {n}"), th.text2);
            }
            // In fondo a destra come in ogni domanda: il no, poi il sì.
            let (bw, by) = (140.min((r.w - 44) / 2), r.y + r.h - 48);
            self.btn = [r.r() - 2 * bw - 28, r.r() - bw - 16].map(|x| Rect::new(x, by, bw, 32));
            crate::ui::button(p, self.btn[0], tr("Non consentire"), false, th);
            crate::ui::button(p, self.btn[1], tr("Consenti"), true, th);
            return;
        }
        if !self.alive {
            let t = crate::lang::tr(self.ospite.as_ref().map(|o| o.err).filter(|e| !e.is_empty()).unwrap_or("App isolata non disponibile"));
            p.text_fit(r.x + 12, r.y + 12, th.fs, t, th.text2, r.w - 24, crate::text::Weight::Regular);
            return;
        }
        if self.d.guarda {
            let pix = self.info().pix;
            if pix {
                self.area(cx, r);
            }
            return self.vis.draw(cx, p, r, pix.then(|| self.pix.quadro()));
        }
        if self.prog == PROIETTORE {
            // Un film che non si legge, o ancora nessuno.
            let (t, f) = if self.d.status.is_empty() { ("Nessun filmato", "Apri un filmato da File per guardarlo qui.") } else { (self.d.status.as_str(), "Il formato non è fra quelli che il sistema conosce, o il file è rovinato.") };
            p.fill(r, th.window);
            crate::ui::vuoto(p, cx.icons, r, crate::icons::Sym::Play, t, f, None, th);
            return;
        }
        if self.info().pix {
            // L'app disegna a pixel veri: le si dice la misura dell'area (non quella rimpicciolita
            // dall'animazione di apertura) e la sua bitmap si copia sul posto, ingrandita se è più piccola.
            self.area(cx, r);
            let tema = (th.dark as u32) << 24 | th.accent & 0xFF_FFFF;
            if self.d.sys && self.pix.tema != tema {
                self.pix.tema = tema;
                self.send(KEY_SYS | SYS_PTR | SYS_TEMA | tema);
            }
            p.fill(r, th.window);
            if !self.pix.foto.px.is_empty() {
                p.image(&self.pix.foto, r, 0);
            }
            return;
        }
        if self.info().vec {
            // Il player lo tiene il sistema, in fondo: all'app resta quel che c'è sopra.
            let foglio = r;
            let r = if self.d.player {
                self.player.sale = true;
                let (bar, su) = crate::player::Striscia::dividi(cx, r);
                self.player.draw(cx, p, foglio, bar);
                su
            } else {
                r
            };
            self.at = (r.x, r.y, 1);
            if self.d.sys {
                self.sent.di(p, th, r, &self.d, |k| self.coda.borrow_mut().push(k));
            }
            let old = p.clip_to(r);
            let n = u16::from_le_bytes([self.px[0], self.px[1]]) as usize;
            let (cmds, files, cache) = (self.px.get(2..2 + n).unwrap_or(&[]), &self.files, &mut self.edited);
            let mut icons = core::mem::take(cx.icons);
            let foto = &self.pix.foto;
            let mut img = |p: &mut Painter, h: u16, rc, rad, fit, ed| {
                // 0: la bitmap consegnata dall'app.
                if h == 0 && !foto.px.is_empty() {
                    p.image(foto, rc, rad);
                } else if let Some(&id) = files.get((h as usize).wrapping_sub(1)).filter(|&&id| cx.fs.exists(id)) {
                    draw_file(p, cx, id, rc, rad, fit, ed, cache);
                }
            };
            paint_media(p, th, r, cmds, Some(&mut icons), &mut img, Some(&mut self.sent.3));
            *cx.icons = icons;
            p.restore(old);
            return;
        }
        let pal = [th.window, th.text, th.sep, th.accent];
        let (pw, ph) = (self.info().w as i32, self.info().h as i32);
        let k = (r.w / pw).min(r.h / ph).max(1);
        let (ox, oy) = (r.x + (r.w - k * pw) / 2, r.y + (r.h - k * ph) / 2);
        self.at = (ox, oy, k);
        for y in 0..ph {
            for x in 0..pw {
                let c = self.px[y as usize * W + x as usize];
                p.fill(Rect::new(ox + x * k, oy + y * k, k, k), pal[c as usize & 3]);
            }
        }
    }
    fn chiede(&mut self) -> Option<Chiede> {
        self.chiedi.take()
    }
    fn chiede_permessi(&self) -> bool {
        self.ask != 0
    }
    fn is_iso(&self) -> bool {
        true
    }
    fn buio(&self) -> bool {
        self.d.guarda
    }
    fn bare(&self) -> bool {
        self.d.guarda
    }
    fn sotto_testa(&self) -> Option<i32> {
        (self.prog == PROIETTORE && self.d.guarda).then(|| self.vis.luce())
    }
    fn give(&mut self, f: Id) -> bool {
        if !self.files.contains(&f) {
            self.files.push(f);
        }
        if self.prog == ARCHIVI {
            if !core::mem::replace(&mut self.nuovi, true) {
                self.scelti.clear();
            }
            self.scelti.push(f);
            return true;
        }
        let h = self.files.iter().position(|&x| x == f).unwrap_or(0) + 1;
        if h <= self.told {
            // Solo lui: non anche quelli arrivati dopo, o resterebbe aperto l'ultimo.
            self.riapri = h;
        }
        if self.info().kind == AppKind::Editor {
            self.doc = h - 1;
        }
        true
    }
    fn typing(&self) -> bool {
        self.info().kind == AppKind::Editor || self.info().pix && self.prog != PROIETTORE
    }
    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if self.info().pix && self.d.sys && !self.d.guarda && self.ask == 0 {
            let (px, py) = self.at_px(x, y);
            self.pix.ptr = Some((px, py, false));
        }
        if self.info().kind == AppKind::Editor { Cursor::Text } else { Cursor::Arrow }
    }
    fn menus(&self, _fs: &Fs) -> alloc::vec::Vec<Menu> {
        // Il menu senza nome è quello del tasto destro.
        self.d.menus.iter().filter(|m| !m.0.is_empty()).cloned().collect()
    }
    /// Tasto destro: l'app sceglie la voce lì sotto (clic con Maiusc e `SYS_DESTRO`) e il sistema
    /// apre il suo menu senza nome.
    fn context(&mut self, _cx: &mut Ctx, x: i32, y: i32) -> Option<alloc::vec::Vec<MenuItem>> {
        let mut items = self.d.menus.iter().find(|m| m.0.is_empty()).map(|m| m.1.clone()).unwrap_or_default();
        // Con del testo scelto, il Dizionario è a un clic da ogni app.
        if self.prog != DIZIONARIO && self.d.scelta().is_some() {
            if !items.is_empty() {
                items.push(MenuItem::sep());
            }
            items.push(MenuItem::new("Cerca nel Dizionario", "", CERCA_PAROLA));
        }
        if items.is_empty() {
            return None;
        }
        let (ox, oy, k) = self.at;
        if self.ask == 0 && x >= ox && y >= oy {
            self.send(clic(((x - ox) / k, (y - oy) / k), Mods { shift: true, ..Mods::NONE }) | SYS_DESTRO);
        }
        Some(items)
    }
    fn head(&self) -> alloc::vec::Vec<MenuItem> {
        if self.player.intero() {
            return alloc::vec![MenuItem::new("Indietro", "Esc", GIU).sym(crate::icons::Sym::Back)];
        }
        self.d.head.clone()
    }
    fn pagina(&self) -> Option<String> {
        self.d.pagina.clone()
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        self.d.lati
    }
    fn cerca(&self) -> Option<(crate::ui::TextField, String)> {
        self.sent.3.casella(&self.d)
    }
    fn cerca_mut(&mut self) -> Option<&mut crate::ui::TextField> {
        self.sent.3.titolo(&self.d)
    }
    fn campi(&mut self) -> alloc::vec::Vec<&mut crate::ui::TextField> {
        self.sent.3.campi()
    }
    fn cerca_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) {
        self.key(cx, k, m);
    }
    fn scelti(&self) -> Option<Scelti> {
        self.d.scelti((self.at.0, self.at.1))
    }
    fn fatto(&self) -> Option<Fatto> {
        self.d.fatto.clone()
    }
    fn suggeriti(&self) -> Option<Suggeriti> {
        self.d.suggeriti((self.at.0, self.at.1))
    }
    fn sbaglio(&self) -> Option<Sbaglio> {
        self.d.sbaglio((self.at.0, self.at.1))
    }
    fn righe(&mut self) -> Option<&mut crate::anteprima::Righe> {
        Some(&mut self.sent.3.righe)
    }
    fn di_lato(&mut self, _cx: &mut Ctx, x: i32, y: i32, destra: bool) {
        self.send(di_lato((x - self.at.0, y - self.at.1), destra));
    }
    fn filtri(&self, _fs: &Fs) -> alloc::vec::Vec<Filtro> {
        self.d.filtri.clone()
    }
    fn cerca_ferma(&self) -> bool {
        self.d.ferma
    }
    fn cerca_su(&mut self, su: bool) {
        self.send(KEY_SYS | SYS_CERCA | su as u32);
    }
    /// Il documento di Testo è il file dato dall'utente (o creato in Documenti): l'app lo salva
    /// da sola, il sistema lo sigilla (Ctrl+S, chiusura).
    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        self.files.get(self.doc).copied().filter(|&f| self.info().kind == AppKind::Editor && cx.fs.exists(f))
    }
    fn dorme(&mut self, si: bool) {
        if self.info().kind == AppKind::Editor {
            self.send(KEY_SYS | haiku_testo::SYS_DORME | si as u32);
        }
    }
    fn codice(&mut self, k: u32) {
        if self.info().kind == AppKind::Editor {
            self.send(KEY_SYS | haiku_testo::SYS_CODICE | k);
        }
    }
    fn esegue(&mut self) -> bool {
        self.d.esegue(&mut self.partenze)
    }
    fn soste(&self) -> alloc::vec::Vec<u32> {
        self.d.soste.clone()
    }
    /// Lo rilegge l'app, se non l'ha scritto lei: sa già che è lo stesso.
    fn riprendi(&mut self, fs: &Fs, f: Id) {
        let ora = crate::desk::impronta(fs.testo(f));
        if core::mem::replace(&mut self.mio, ora) != ora {
            self.give(f);
        }
    }
    fn gemella(&self, _fs: &Fs, f: Option<Id>) -> Option<alloc::boxed::Box<dyn App>> {
        let n = match self.prog {
            TESTO => TESTO_BIS,
            TESTO_BIS => TESTO,
            _ => return None,
        };
        Some(alloc::boxed::Box::new(Iso::with_file(n, f)))
    }
    fn restore(&mut self, saved: &str) {
        if let Some(t) = parola(saved).filter(|_| self.prog == DIZIONARIO) {
            t.chars().for_each(|c| self.send(KEY_CTRL | KEY_ALT | c as u32));
            self.send(K_INCOLLA);
        }
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if id == CERCA_PAROLA {
            if let Some(t) = self.d.scelta() {
                cx.reqs.push(Req::Dizionario(t.into()));
            }
            return;
        }
        if let Some(&f) = id.checked_sub(ALLEGA).and_then(|k| self.allegabili.get(k as usize)) {
            if !self.files.contains(&f) {
                self.files.push(f);
            }
            let h = self.files.iter().position(|&x| x == f).unwrap_or(0) + 1;
            self.told = self.told.max(h);
            return self.send(KEY_OPEN | h as u32);
        }
        if let Some(k @ 0..=12) = id.checked_sub(MANDA) {
            if let Some(&chat) = self.persone.get(k as usize) {
                crate::messaggi_dati::share_to(chat);
            }
            return cx.reqs.push(crate::app::Req::Launch(AppKind::Messages));
        }
        use haiku_testo::draw::{COPIA, INCOLLA};
        match id.checked_sub(APP_IDS) {
            // Solo un'app col record 22: per le altre questi numeri sono suoi.
            Some(c @ (COPIA | INCOLLA)) if self.d.copia.is_some() => {
                appunti(&self.d, cx.clip, c == COPIA).into_iter().flatten().for_each(|c| self.send(c));
            }
            Some(id) => {
                self.incolla |= id == 5 && matches!(self.prog, TESTO | TESTO_BIS);
                self.send(KEY_MENU | id as u32)
            }
            None if id == GIU => self.player.chiudi(),
            None => {}
        }
    }
    /// Ctrl+lettera e tasti F all'app, come le app interne; Super, Ctrl+Alt, Ctrl+W, Ctrl+Q e
    /// Ctrl+S (chiudi, esci, sigilla), Ctrl+P (stampa), Ctrl+Maiusc+S (versioni) restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        self.info().vec && (m.ctrl && !m.sup && !m.alt && (!matches!(k, Key::Char('w' | 'q' | 's' | 'S')) || self.info().pix && matches!(k, Key::Char('s' | 'S'))) && !(k == Key::Char('p') && !m.shift) || m.alt && matches!(k, Key::Char('1'..='5')) || matches!(k, Key::F(n) if n != 11))
    }
    fn status(&self) -> Option<&str> {
        (!self.d.status.is_empty() && !self.d.guarda).then_some(self.d.status.as_str())
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.d.guarda && self.vis.tasto(cx, k, m) {
            return true;
        }
        if k == Key::Esc && self.player.intero() {
            self.player.chiudi();
            return true;
        }
        // F11 è del sistema: mette e toglie lo schermo intero (Esc esce se l'app non lo usa).
        if k == Key::F(11) {
            return false;
        }
        if self.ask != 0 {
            match k {
                Key::Enter => self.answer(true),
                Key::Esc => self.answer(false),
                _ => return false,
            }
            return true;
        }
        // Il suono è del sistema: Ctrl ↑↓ volume e M muto in ogni app che suona (bibbia §7).
        if self.d.player && !m.sup && !m.alt && !self.d.cerca.as_ref().is_some_and(|c| c.0) && !self.sent.3.nel_foglio() {
            match k {
                Key::Up | Key::Down if m.ctrl => {
                    cx.media.volume = (cx.media.volume + if k == Key::Up { 50 } else { -50 }).clamp(0, 1000);
                    return true;
                }
                Key::Char('m' | 'M') if !m.ctrl => {
                    cx.media.muta();
                    return true;
                }
                _ => {}
            }
        }
        if let Some(v) = tasto_appunti(k, m).and_then(|c| appunti(&self.d, cx.clip, c)) {
            v.into_iter().for_each(|c| self.send(c));
            return true;
        }
        if matches!(self.prog, TESTO | TESTO_BIS) && tasto_appunti(k, m) == Some(false) {
            self.incolla = true;
        }
        // PDF: incollare è battere il testo degli appunti, solo quando lo chiede la persona (l'app non li legge).
        if self.prog == PAGINE && m.ctrl && !m.sup && matches!(k, Key::Char('v' | 'V')) {
            let riga = cx.clip.lines().next().unwrap_or("").replace('\t', " ");
            riga.chars().filter(|c| !c.is_control()).take(500).for_each(|c| self.send(c as u32));
            return true;
        }
        let Some(v) = self.sent.3.tasto(&self.d, k, m) else { return false };
        self.flush_ptr();
        v.into_iter().for_each(|c| self.send(c & if self.d.sys { !0 } else { !KEY_SHIFT }));
        true
    }
    fn cartellino(&self, x: i32, y: i32) -> Option<(Rect, String)> {
        if self.d.guarda { self.vis.cartellino(x, y) } else { self.player.cartellino(x, y) }
    }
    /// Il tasto tornato su, alle app a bitmap: i giochi vogliono sapere cosa è tenuto.
    fn su(&mut self, _cx: &mut Ctx, k: Option<Key>, m: Mods) {
        if let Some(c) = k.and_then(|k| code(k, m)).filter(|_| self.info().pix && self.d.sys && self.ask == 0) {
            self.send(KEY_SYS | c & 0x00FF_FFFF);
        }
    }
    fn up(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        if self.info().pix && self.d.sys && !self.d.guarda && self.ask == 0 {
            self.pix.ptr = None;
            self.send_ptr(self.at_px(x, y), false);
        }
        self.player.up();
        self.vis.up();
    }
    fn drag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if self.d.guarda || self.player.drag(cx.media, x) {
            self.vis.drag(cx.media, x);
            return;
        }
        let (ox, oy, _) = self.at;
        if self.info().pix {
            if self.d.sys && self.ask == 0 {
                let (px, py) = self.at_px(x, y);
                self.pix.ptr = Some((px, py, true));
            }
            return;
        }
        if self.d.sys && self.ask == 0 {
            self.send(KEY_CLICK | KEY_SHIFT | ((x - ox).clamp(0, 0xFFF) as u32) << 12 | (y - oy).clamp(0, 0xFFF) as u32);
        }
    }
    fn wheel(&mut self, cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        if self.player.intero() {
            // Il dito che tira giù lo abbassa.
            if d > 0 {
                self.player.chiudi();
            }
        } else if self.d.sys {
            // Il bit 8: con Ctrl, o pizzico.
            self.send(rotella(x - self.at.0, d) | (cx.ctrl as u32) << 8);
        }
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        if self.ask != 0 {
            if let Some(i) = self.btn.iter().position(|b| b.contains(x, y)) {
                self.answer(i == 1);
            }
            return;
        }
        if self.info().pix && !self.d.guarda {
            if self.d.sys {
                self.pix.ptr = None;
                self.send_ptr(self.at_px(x, y), true);
            }
            return;
        }
        if self.d.guarda {
            return self.vis.down(cx, x, y, clicks);
        }
        if self.player.down(cx.media, x, y) || self.player.intero() {
            return;
        }
        let (ox, oy, k) = self.at;
        let (px, py) = ((x - ox) / k, (y - oy) / k);
        let p = self.info();
        let lim = if self.d.sys { (0xFFF, 0xFFF) } else { (p.w, p.h) };
        if x >= ox && y >= oy && (px as usize) < lim.0 && (py as usize) < lim.1 {
            self.send(clic((px, py), if self.d.sys { m } else { Mods::NONE }));
            // Testo: il doppio clic sceglie la parola, il triplo la riga.
            if clicks > 1 && p.kind == AppKind::Editor {
                self.send(KEY_MENU | if clicks == 2 { 8 } else { 9 });
            }
        }
    }
    /// Il gioco di Studio chiede lo schermo intero (record 11): la finestra senza intestazione.
    fn background(&mut self, bg: bool) {
        self.bg = bg;
    }
    /// «sblocca»: la persona ha dato la password chiesta con `File` op 7.
    fn go(&mut self, to: &str) {
        if to == "sblocca" {
            self.send(KEY_MENU | 0xFFFF);
        }
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if self.ask != 0 {
            return false;
        }
        let suona = |m: &crate::app::Media| (m.track, m.playing, m.casuale, m.ripeti, m.pos / 1000);
        let prima = suona(cx.media);
        let mio = cx.media.chi.is_none_or(|c| c == self.prog);
        if cx.media.basta == Some(self.prog) {
            // È partito un altro.
            cx.media.basta = None;
            self.send(KEY_MENU | 0xFD00 | 1);
        }
        if (self.prog == MUSICA || self.d.player || self.d.guarda) && mio {
            // Player del sistema: play/pausa, successivo, precedente, casuale, ripeti, punto del brano
            // e brano scelto da fuori.
            if let Some(ms) = cx.media.vai.take() {
                self.send(KEY_SYS | SYS_VAI | (ms / 10).min(0xFF_FFFF));
            }
            let c = core::mem::take(&mut cx.media.cmd);
            if matches!(c, 1..=5 | 9) {
                if c == 9 {
                    if let Some(t) = cx.media.track {
                        self.give(t);
                    }
                } else {
                    self.send(KEY_MENU | 0xFD00 | c as u32);
                }
            }
        }
        if matches!(self.prog, 2 | 4) && cx.cfg.citta != self.citta {
            self.citta = cx.cfg.citta;
            self.send(KEY_SYS | haiku_orologio::SYS_QUI | self.citta);
        }
        // Prima che l'app parta il kernel butterebbe i tasti: restano qui (la parola da cercare).
        if let Some(h) = hooks().filter(|_| self.alive) {
            let q = self.coda.get_mut();
            let n = q.iter().take_while(|&&k| (h.key)(self.prog, k)).count();
            q.drain(..n);
            (self.sent.3.ora, self.sent.3.coda) = (cx.now_ms.max(1), !q.is_empty());
        }
        // Il puntatore di un'app a bitmap aspetta che lei abbia letto tutto: chi disegna piano salta i
        // movimenti di mezzo, non i clic.
        if self.pix.ptr.is_some() && hooks().is_some_and(|h| !(h.sorda)(self.prog)) {
            self.flush_ptr();
        }
        let old = self.px.clone();
        let allow = self.permessi().0;
        if self.ospite.as_ref().is_some_and(|o| !o.err.is_empty()) {
            return false;
        }
        self.alive = hooks().is_some_and(|h| (h.frame)(self.prog, allow, self.bg, &mut self.px));
        if let Some(o) = &mut self.ospite {
            // Un'app installata che finisce chiude la sua finestra: non riparte da capo.
            if o.viva && !self.alive {
                o.err = "L'app si è fermata.";
                cx.reqs.push(Req::CloseMe);
                return true;
            }
            o.viva = self.alive;
        }
        if self.bg || self.letto == 0 || !hooks().is_some_and(|h| (h.sorda)(self.prog)) {
            self.letto = cx.now_ms.max(1);
        }
        self.sorda = cx.now_ms.wrapping_sub(self.letto) >= 2000;
        if let Some(h) = hooks().filter(|_| self.alive) {
            if core::mem::take(&mut self.nuovi) {
                self.told = self.files.len();
                if let Some(h) = self.scelti.first().and_then(|f| self.files.iter().position(|x| x == f)) {
                    self.send(KEY_OPEN | (h + 1) as u32);
                }
            }
            while self.told < self.files.len() {
                self.told += 1;
                self.send(KEY_OPEN | self.told as u32);
            }
            if let h @ 1.. = core::mem::take(&mut self.riapri) {
                self.send(KEY_OPEN | h as u32);
            }
            if let Some(r) = (h.req)(self.prog) {
                let a = self.serve(cx, r);
                (h.answer)(self.prog, a.as_deref());
            }
        }
        if old[DECL_AT..] != self.px[DECL_AT..] && self.info().vec {
            let n = u16::from_le_bytes([self.px[DECL_AT], self.px[DECL_AT + 1]]) as usize;
            let d = decl(self.px.get(DECL_AT + 2..DECL_AT + 2 + n).unwrap_or(&[]));
            if d.alarms != self.d.alarms {
                cx.reqs.push(Req::Alarms(self.info().kind, d.alarms.clone()));
            }
            // Cerca del titolo: alla prima dichiarazione il sistema dice che la disegna lui; quando
            // l'app le dà o le toglie i tasti (Ctrl+F, Invio) la accende o la spegne.
            if d.cerca.is_some() && self.d.cerca.is_none() {
                self.send(KEY_SYS | SYS_CERCA);
            }
            d.segui(self.d.fuoco(), cx.reqs);
            self.d = d;
        }
        let dt = cx.now_ms.wrapping_sub(core::mem::replace(&mut self.ora, cx.now_ms)).min(500);
        if (self.d.player || self.d.guarda) && mio && cx.media.playing {
            cx.media.pos = (cx.media.pos + dt).min(cx.media.dur);
        }
        let muove = self.player.muove(cx.now_ms) || self.d.guarda && (cx.media.playing || self.vis.muove(false, cx.now_ms));
        // App a bitmap: c'è un disegno nuovo se il numero dell'ultima consegna è cambiato.
        let fresh = self.alive && hooks().is_some_and(|h| {
            let nuova = (h.seq)(self.prog).is_some_and(|n| core::mem::replace(&mut self.pix.seq, n) != n);
            // Un'app a comandi usa la bitmap sopra i suoi fondi: dove è trasparente si vede la finestra.
            let opaco = if PROGS.get(self.prog as usize).is_some_and(|p| !p.pix) { 0 } else { 0xFF00_0000 };
            let (foto, film) = (&mut self.pix.foto, &mut self.pix.film);
            nuova && (h.surf)(self.prog, &mut |px, sw, sh, stride, tipo| {
                // Si copia nella memoria del fotogramma di prima.
                let prima = film.take();
                if tipo & FILM != 0 {
                    let mut v = prima.map(|f| f.px.riusa()).unwrap_or_default();
                    v.clear();
                    v.extend_from_slice(px);
                    *film = hdraw::Film::nuovo((sw as i32, sh as i32), stride as i32, tipo & FILM_709 != 0, tipo & FILM_PIENI != 0, v.into());
                    return;
                }
                let (w, sh) = (sw as usize, sh as usize);
                if (foto.w, foto.h) != (w as i32, sh as i32) {
                    *foto = crate::paint::Bitmap::new(w as i32, sh as i32, 0);
                }
                for (d, s) in foto.px.chunks_exact_mut(w.max(1)).zip(px.chunks(stride.max(1))) {
                    d.iter_mut().zip(s).for_each(|(d, &s)| *d = s | opaco);
                }
            })
        });
        // Un film nuovo: la finestra prende le sue proporzioni.
        let forma = self.pix.quadro().misura();
        if fresh && self.prog == PROIETTORE && core::mem::replace(&mut self.pix.di, cx.media.track) != cx.media.track && forma.0 > 0 {
            cx.reqs.push(Req::Forma(forma.0 * 256 / self.pix.scale, forma.1 * 256 / self.pix.scale));
        }
        old != self.px || fresh || muove || self.sent.3.scaduta() || self.d.player && prima != suona(cx.media)
    }
}

/// Disegna i comandi di un'app isolata (`Paint`, little-endian) o del cuore di Testo.
/// I byte vengono dall'app: ogni lettura è controllata, un comando rotto ferma il disegno.
/// - `1` rettangolo: x, y, w, h (u16), raggio u8, colore u8.
/// - `2` testo: x, y, w (u16; w > 0 = centrato in w), grandezza u8 (0 normale, 1 titolo,
///   altrimenti punti), colore u8, stile u8 (bit 0 grassetto, bit 1 a destra in w, bit 2 non
///   tradotto, bit 3 tagliato a w coi puntini, bit 4 con le grazie), n u8, poi n byte UTF-8.
/// - `3` pulsante della scrivania: x, y, w, h (u16), principale u8, n u8, etichetta UTF-8.
///
/// Colori del tema: 0 finestra, 1 testo, 2 testo secondario, 3 separatore, 4 controllo,
/// 5 accento, 6 rosso, 7 verde, 8 campo, 9 bianco, 10 selezione, 11 barra laterale, 12 testo
/// terziario, 13 evidenziatore (occorrenze), 14 testo scelto; fissi di Carta e luce 15
/// inchiostro, 16 sigillo, 17 sabbia, 18 carta.
///
/// - `4` cerchio: centro x, y (u16), raggio u8, colore u8.
/// - `5` testo a capo: x, y, w, h (u16), grandezza u8, colore u8, n u16, testo (non tradotto).
/// - `12` campo di testo del sistema: x, y, w, h (u16), stato u8 (bit 0 col fuoco, 1 tutto scelto,
///   2 a passo fisso), n u8, testo, n u8, segnaposto.
/// - `13` selettore a parole del sistema (le viste): x, y, w, h (u16), scelta u8, quante u8, poi per
///   ognuna n u8 e la parola. Le zone sono parti uguali.
/// - `14` barra laterale del sistema: pezzo u8 (0 isola nella colonna, 1 occhiello, 2 riga,
///   3 fondo di una riga del contenuto, col passaggio), x, y, w, h
///   (u16), segno u8 (`SEGNI`; 252 e 253 casella vuota e piena, 254 pallino, 255 niente), colore u8,
///   stato u8 (bit 0 scelta, 1 nome dell'utente, 2 coda d'allarme), n u8, nome, n u8, coda.
/// - `15` zona che scorre: x, y, w, h (u16), scorrimento u16; fino al prossimo `15` tutto si disegna
///   lì dentro, spostato in su. Con w = 0 finisce, e l'ultimo u16 è l'altezza intera: se non ci sta il
///   sistema mostra dove si è.
/// - `18` riga con anteprima (`anteprima.rs`): x, y, w, h (u16), stato u8 (`haiku_testo::draw::R_…`), quante
///   nuove u8, segno al posto delle iniziali e segno davanti all'assaggio u8 (`SEGNI`, 255 niente), poi chi,
///   quando, che cosa, assaggio (n u8 e testo dell'utente).
/// - `19` che cosa fanno le righe `18` tirate di lato: segno u8 verso destra e verso sinistra, poi le due
///   parole (n u8 e testo; vuota = niente). Arrivano all'app come clic con `KEY_ALT` (sinistra: e `KEY_CTRL`).
/// - `20` ritratto di una persona: x, y (u16), diametro u8, segno u8 (255 = iniziali), n u8, nome.
/// - `25` una parte del codice (`ui::parte`): il margine e la capsula delle righe piegate (x, y, w, h u16 ognuno,
///   largo 0 = niente), quante righe nasconde u16 (0xFFFF: è il margine intero, dove non si scrive).
/// - `16` niente da mostrare (`ui::vuoto`): x, y, w, h (u16), segno u8 (`SEGNI`, 255 niente), stato u8
///   (bit 0 in fondo alla zona, sopra un pulsante dell'app), n u8, m u8, titolo, frase.
/// - `9` immagine del file `h` (dato dall'utente o di una raccolta concessa): x, y, w, h (u16),
///   file u16, raggio u8, modo u8 (bit 0 adatta, se no riempie ritagliando), 0. La disegna il
///   sistema: l'app non riceve pixel.
/// - `6` riga col cursore: x, y (u16), grandezza u8, colore u8, stile u8 (bit 0 spaziatura
///   fissa, bit 1 grassetto che non allarga le lettere), cursore u16 (carattere, 0xFFFF
///   nessuno), n u16, testo (non tradotto).
pub fn paint_cmds(p: &mut Painter, th: &crate::theme::Theme, r: Rect, c: &[u8]) {
    paint_icons(p, th, r, c, None)
}

/// Barra unica: le voci `v` (`Decl::riga`) dei comandi `c` dell'area `a`, ridisegnate in `r`
/// nell'intestazione, senza il fondo della riga.
pub fn paint_riga(p: &mut Painter, th: &crate::theme::Theme, r: Rect, a: Rect, v: [i32; 5], c: &[u8]) {
    let old = p.clip_to(r);
    paint_cmds(p, &crate::theme::Theme { window: 0, ..*th }, Rect::new(r.x - v[0], r.y - v[1], a.w, a.h), c);
    p.restore(old);
}

/// Segni del comando 7, nell'ordine dei codici (docs/app-sandbox.md): prima quelli del Telefono.
const SEGNI: [Sym; 61] = [
    Sym::Call, Sym::Hangup, Sym::MicOff, Sym::Dialpad, Sym::Shield, Sym::Rec, Sym::Voicemail, Sym::Erase, Sym::Block, Sym::Bubble,
    Sym::CallIn, Sym::CallOut, Sym::Volume, Sym::Pause, Sym::Bell, Sym::User, Sym::Star, Sym::Search, Sym::Back, Sym::Info,
    Sym::Clock, Sym::Plus, Sym::Check, Sym::Chevron, Sym::Close, Sym::Lock, Sym::Play, Sym::List, Sym::Trash, Sym::Mail,
    Sym::Gallery, Sym::Music, Sym::Film,
    // Barre laterali: i nomi sono in `haiku_testo::draw` (`S_…`).
    Sym::Folder, Sym::Tag, Sym::Vassoio, Sym::Invia, Sym::Edit, Sym::Globo, Sym::Chiave, Sym::Wifi,
    Sym::Testo, Sym::Tabella, Sym::Legami, Sym::Window, Sym::Comandi, Sym::Rubrica, Sym::Grid,
    Sym::Rispondi, Sym::Archivio, Sym::Allega, Sym::Shuffle, Sym::Up, Sym::Down, Sym::Voce,
    Sym::Cruscotto, Sym::Strati, Sym::Processore, Sym::Memoria, Sym::SchedaGrafica, Sym::Gear,
];

/// Il bit del clic col tasto destro, per chi ha un menu senza nome.
const SYS_DESTRO: u32 = 1 << 25;

/// La rotella per un'app a cuore: di quanto, e su quale colonna (`Posti` fa scorrere la barra laterale).
pub fn rotella(x: i32, d: i32) -> u32 {
    KEY_SYS | SYS_WHEEL | (x.clamp(0, 0xFFF) as u32) << 12 | d.clamp(-127, 127) as i8 as u8 as u32
}

/// Un clic col suo modificatore: Maiusc fino a qui, Ctrl anche questa.
pub fn clic((x, y): (i32, i32), m: Mods) -> u32 {
    KEY_CLICK | (x.clamp(0, 0xFFF) as u32) << 12 | y.clamp(0, 0xFFF) as u32 | if m.shift { KEY_SHIFT } else { 0 } | if m.cmd() { KEY_CTRL } else { 0 }
}

/// La riga nel punto dato, tirata di lato fino in fondo (comando 19).
pub fn di_lato(at: (i32, i32), destra: bool) -> u32 {
    clic(at, Mods { ctrl: !destra, ..Mods::NONE }) | KEY_ALT
}

/// Come `paint_cmds`, coi segni del comando 7 se c'è la cache delle icone.
pub fn paint_icons(p: &mut Painter, th: &crate::theme::Theme, r: Rect, c: &[u8], icons: Option<&mut Icons>) {
    paint_media(p, th, r, c, icons, &mut |_, _, _, _, _, _| {}, None)
}

/// Minuti dal 1/1/1970 di `(anno, mese 0-11, giorno, ore, minuti)`.
fn da_1970((y, m, d, h, mi): (u32, u32, u32, u32, u32)) -> u32 {
    let (y, m) = (y as u64 - (m < 2) as u64, (m as u64 + 10) % 12);
    let giorni = (y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + d as u64).saturating_sub(719_469);
    (giorni * 1440 + h as u64 * 60 + mi as u64).min(u32::MAX as u64) as u32
}

/// Primi `n` byte di `t` senza spezzare una lettera.
fn cut(t: &str, mut n: usize) -> &[u8] {
    n = n.min(t.len());
    while !t.is_char_boundary(n) {
        n -= 1;
    }
    &t.as_bytes()[..n]
}

/// Immagine del file `h` per i comandi 9 e 10, disegnata dal sistema (l'app non vede i pixel):
/// `fit` adatta tutta l'immagine nel rettangolo, se no lo riempie ritagliando i bordi. `ed` =
/// ritocchi di Foto (quarti di giro, esposizione, contrasto, saturazione, calore, filtro), fatti qui.
#[allow(clippy::too_many_arguments)]
pub fn draw_file(p: &mut Painter, cx: &mut Ctx, id: Id, r: Rect, rad: i32, fit: bool, ed: [i32; 6], cache: &mut Option<([i32; 9], crate::paint::Bitmap)>) {
    if ed[0] < 0 {
        // Fotogramma di un video: registrazioni dello schermo 5 al secondo, video generati 8.
        let (rec, pos) = (matches!(cx.fs.node(id).kind, Kind::Video { cap, .. } if cap > 0), ed[1]);
        let frame = if rec { pos / 200 * 16 } else { (pos / 125 % 64) * 16 };
        let v = p.dev(r);
        let b = cx.thumbs.frame(cx.fs, id, v.w.clamp(1, 720), v.h.clamp(1, 405), frame).clone();
        return p.image(&b, r, rad);
    }
    if !fit && ed == [0; 6] {
        return crate::apps::photos::crop(cx, p, id, r, rad);
    }
    let (mut aw, mut ah) = crate::app::aspect(cx.fs, id);
    if ed[0] % 2 == 1 {
        (aw, ah) = (ah, aw);
    }
    let (aw, ah) = (aw.max(1) as i64, ah.max(1) as i64);
    let (w, h) = if aw * r.h as i64 > ah * r.w as i64 { (r.w, (r.w as i64 * ah / aw) as i32) } else { ((r.h as i64 * aw / ah) as i32, r.h) };
    let d = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w.max(1), h.max(1));
    let v = p.dev(d);
    let key = [id as i32, v.w, v.h, ed[0], ed[1], ed[2], ed[3], ed[4], ed[5]];
    if let Some(c) = cache.as_ref().filter(|c| c.0 == key && ed != [0; 6]) {
        return p.image(&c.1.clone(), d, rad);
    }
    let (sw, sh) = if ed[0] % 2 == 1 { (v.h, v.w) } else { (v.w, v.h) };
    let src = cx.thumbs.get(cx.fs, id, sw.max(1), sh.max(1)).clone();
    let mut b = if ed[0] % 4 == 0 { src } else { crate::apps::photos::rotate(&src, ed[0] as u8) };
    if ed[1..] != [0; 5] {
        for px in b.px.iter_mut() {
            *px = crate::apps::photos::adjust_ex(*px, ed[1], ed[2], ed[3], ed[4], ed[5] as u8);
        }
    }
    if ed != [0; 6] {
        *cache = Some((key, b.clone()));
    }
    p.image(&b, d, rad);
}

/// Come `paint_icons`; il comando 9 (immagine del file `h`) lo disegna `img(p, h, rettangolo,
/// raggio, adatta)`.
pub fn paint_media(p: &mut Painter, th: &crate::theme::Theme, r: Rect, c: &[u8], icons: Option<&mut Icons>, img: &mut dyn FnMut(&mut Painter, u16, Rect, i32, bool, [i32; 6]), mut caselle: Option<&mut super::caselle::Caselle>) {
    let fuori = p.clip_dev();
    if let Some(k) = &mut caselle {
        k.inizio();
    }
    comandi(p, th, r, c, icons, img, caselle.as_deref_mut());
    if let Some(k) = caselle {
        k.fine();
    }
    p.restore(fuori);
}

fn comandi(p: &mut Painter, th: &crate::theme::Theme, mut r: Rect, mut c: &[u8], mut icons: Option<&mut Icons>, img: &mut dyn FnMut(&mut Painter, u16, Rect, i32, bool, [i32; 6]), mut caselle: Option<&mut super::caselle::Caselle>) {
    // Zona che scorre aperta: dove, di quanto, il ritaglio di prima.
    let mut zona: Option<(Rect, i32, Rect)> = None;
    // L'ultimo colore dato col comando 24.
    let tinta = core::cell::Cell::new(th.text);
    let col = |i: u8| match i {
        38 => tinta.get(),
        39 => super::commenti::evidenza(th.window, th),
        0 => th.window,
        1 => th.text,
        2 => th.text2,
        3 => th.sep,
        4 => th.control,
        5 => th.accent,
        6 => th.red,
        7 => th.green,
        8 => th.field,
        10 => th.sel_soft,
        11 => th.sidebar,
        12 => th.text3,
        13 => mix(th.window, th.yellow, 110),
        14 => fade(th.accent, 64),
        // Colori fissi di Carta e luce: inchiostro, sigillo, sabbia, carta (iniziali dei Contatti).
        15 => 0xFF10_2139,
        16 => 0xFFDE_7B63,
        17 => 0xFFEF_CE8C,
        18 => 0xFFF7_EFE7,
        // Chiama e Termina del Telefono (`bene` e `distintivo` del manuale, 2ª edizione).
        19 => crate::geom::rgb(if th.dark { 0x3DDC97 } else { 0x0F7768 }),
        20 => crate::geom::rgb(if th.dark { 0xFF6A4D } else { 0xC03A20 }),
        21 => fade(crate::geom::rgb(if th.dark { 0xFF6A4D } else { 0xC03A20 }), 40),
        22 => fade(crate::geom::rgb(if th.dark { 0x3DDC97 } else { 0x0F7768 }), 36),
        // Fotocamera (sempre scura): nero, scuro, casella, grigio, ciano, su ciano, REC, cielo, sabbia, mare, sole.
        23..=33 => crate::geom::rgb([0x000000, 0x0C0F14, 0x141921, 0x7D8796, 0x33C8F5, 0x04121A, 0xC03A20, 0x6FB4E8, 0xF1DFB2, 0x2F7AA8, 0xFFF8D8][i as usize - 23]),
        // Scritta su un fondo di colore d'accento: bianco di giorno, inchiostro sul ciano della sera.
        34 => crate::geom::rgb(if th.dark { 0x04121A } else { 0xFFFFFF }),
        35 => th.yellow,
        36 => crate::ui::velo(th),
        37 => crate::ui::incavo(th),
        _ => crate::geom::rgb(0xFFFFFF),
    };
    let u = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as i32;
    // Posizione di un'immagine: con segno (scorrere fuori dall'area, clip).
    let i = |b: &[u8], i: usize| i16::from_le_bytes([b[i], b[i + 1]]) as i32;
    let mut scelto = None;
    while let Some(&op) = c.first() {
        match (op, c.len()) {
            (1, 11..) => {
                let rc = Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7));
                if c[9] == 0 { p.fill(rc, col(c[10])) } else { p.rrect(rc, c[9] as i32, col(c[10])) }
                c = &c[11..];
            }
            (2, 11..) if c.len() >= 11 + c[10] as usize => {
                use crate::text::{Face, Weight};
                let (x, y, w, st) = (r.x + u(c, 1), r.y + u(c, 3), u(c, 5), c[9]);
                let size = match c[7] {
                    0 => th.fs,
                    1 => th.fs_title,
                    s => s as i32,
                };
                let wt = if st & 1 != 0 { Weight::Bold } else { Weight::Regular };
                let face = if st & 16 != 0 { Face::Title } else { Face::Ui };
                let s = core::str::from_utf8(&c[11..11 + c[10] as usize]).unwrap_or("?");
                // Tradotto una volta sola (mai il testo dell'utente, bit 2), poi disegnato così com'è.
                let s = if st & 4 != 0 { s } else { crate::lang::tr(s) };
                let cl = col(c[8]);
                if st & 2 != 0 {
                    let tw = p.width_raw(size, s, face, wt);
                    p.text_raw(x + w - tw, y, size, s, cl, face, wt);
                } else if st & 8 != 0 {
                    p.fit_raw(x, y, size, s, cl, w, face, wt);
                } else if w > 0 {
                    let tw = p.width_raw(size, s, face, wt).min(w);
                    p.fit_raw(x + (w - tw) / 2, y, size, s, cl, w, face, wt);
                } else {
                    p.text_raw(x, y, size, s, cl, face, wt);
                }
                c = &c[11 + c[10] as usize..];
            }
            (3, 11..) if c.len() >= 11 + c[10] as usize => {
                let rc = Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7));
                let s = core::str::from_utf8(&c[11..11 + c[10] as usize]).unwrap_or("?");
                use crate::ui::Peso;
                let peso = [Peso::Normale, Peso::Principale, Peso::Grave, Peso::Quieto, Peso::Spento, Peso::Cifra, Peso::Incavato][(c[9] as usize).min(6)];
                crate::ui::tasto(p, rc, crate::lang::tr(s), peso, false, th);
                c = &c[11 + c[10] as usize..];
            }
            (15, 11..) => {
                let (rc, n) = (Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7)), u(c, 9));
                if let Some((q, giu, prima)) = zona.take() {
                    p.restore(prima);
                    r.y += giu;
                    if rc.w == 0 {
                        crate::ui::scrollbar(p, Rect::new(q.x, q.y + 4, q.w + 1, q.h - 8), n, q.h, giu, th);
                    }
                }
                if rc.w > 0 {
                    zona = Some((rc, n, p.clip_to(rc)));
                    r.y -= n;
                }
                c = &c[11..];
            }
            (14, 15..) => {
                // Barra laterale del sistema (`lato.rs`): isola, occhiello o riga.
                use crate::lato::{Segno, Voce};
                let rc = Rect::new(r.x + u(c, 2), r.y + u(c, 4), u(c, 6), u(c, 8));
                let n = 14 + c[13] as usize;
                let Some(e) = c.get(n).map(|&m| n + 1 + m as usize).filter(|&e| e <= c.len()) else { break };
                let (t, st) = (text(&c[14..n]), c[12]);
                let t = if st & 2 != 0 { t } else { crate::lang::tr(t) };
                match c[1] {
                    0 => {
                        // Sul fondo dell'isola il puntatore è la freccia, anche in un'app che scrive.
                        let ir = crate::ui::isola(p, rc, th);
                        p.tocco(ir);
                    }
                    5 => crate::ui::bordo(p, c[10] & 1, rc, th),
                    1 if st & !2 != 0 || n + 1 < e => crate::ui::sezione(p, icons.as_deref_mut(), rc, t, text(&c[n + 1..e]), st, th),
                    1 => _ = crate::ui::occhiello(p, rc.x, rc.y, rc.w, t, th),
                    4 => {
                        let ir = crate::ui::isola(p, rc, th);
                        if let Some(ic) = icons.as_deref_mut() {
                            crate::ui::chiudi(p, ic, ir, th);
                        }
                    }
                    3 => {
                        let (sopra, davanti) = (p.tocco(rc) > 0, !p.dietro);
                        crate::ui::scelta(p, rc, th, st & 1 != 0, davanti, sopra);
                    }
                    6 => crate::ui::slider_foc(p, rc, u(c, 10), st & 1 != 0, th),
                    7 => crate::ui::anello(p, rc, u(c, 10), th),
                    _ => {
                        let segno = match c[10] {
                            255 => Segno::No,
                            254 => Segno::Punto(col(c[11])),
                            k @ 252..=253 => Segno::Casella(col(c[11]), k == 253),
                            k => SEGNI.get(k as usize).map_or(Segno::No, |&s| Segno::Sym(s)),
                        };
                        Voce::new((), segno, t, st & 1 != 0).coda(text(&c[n + 1..e]), st & 4 != 0).disegna(p, icons.as_deref_mut(), rc, false, th);
                    }
                }
                c = &c[e..];
            }
            (13, 11..) => {
                // Selettore a parole del sistema: zona, scelta, quante; poi le parole. Parti uguali.
                let (rc, sel, n) = (Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7)), c[9] as usize, c[10] as usize);
                let (mut at, mut parole) = (11, alloc::vec::Vec::new());
                while let Some(t) = c.get(at).and_then(|&l| c.get(at + 1..at + 1 + l as usize)).filter(|_| parole.len() < n) {
                    parole.push(crate::lang::tr(text(t)));
                    at += 1 + t.len();
                }
                if parole.len() < n {
                    break;
                }
                let zone: alloc::vec::Vec<Rect> = (0..n as i32).map(|i| Rect::new(rc.x + rc.w * i / n as i32, rc.y, rc.w * (i + 1) / n as i32 - rc.w * i / n as i32, rc.h)).collect();
                // Una parola che comincia col byte 1 è un segno, poi il suo nome.
                let segni: alloc::vec::Vec<(Sym, &str)> = parole.iter().filter_map(|t| Some((*SEGNI.get(t.strip_prefix('\u{1}')?.bytes().next()? as usize)?, t.get(2..)?))).collect();
                if segni.len() == n {
                    crate::ui::segmenti_segni(p, icons.as_deref_mut(), rc, &segni, sel, th);
                } else {
                    // Se una parola non ci sta comoda, tutte in piccolo.
                let fs = if parole.iter().zip(&zone).all(|(t, z)| p.text_w(th.fs, t) + 12 <= z.w) { th.fs } else { th.fs_small };
                crate::ui::segmenti_in(p, &zone, &parole, sel, fs, (-1, -1), th);
                }
                c = &c[at..];
            }
            (12, 12..) if c.len() > 11 + c[10] as usize && c.len() >= 12 + c[10] as usize + c[11 + c[10] as usize] as usize => {
                // Campo di testo del sistema: st bit 0 col fuoco, bit 1 tutto scelto, bit 2 a passo fisso;
                // poi il segnaposto.
                let n = 11 + c[10] as usize;
                let e = n + 1 + c[n] as usize;
                let rc = Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7));
                let mut sola = Default::default();
                caselle.as_deref_mut().unwrap_or(&mut sola).disegna(p, rc, c[9], text(&c[11..n]), text(&c[n + 1..e]), th);
                c = &c[e..];
            }
            (17, 14..) if c.len() >= 13 + u(c, 10) as usize && c.len() >= 13 + u(c, 10) as usize + c[12 + u(c, 10) as usize] as usize => {
                // Testo a più righe del sistema: st bit 0 col fuoco; testo (n u16), segnaposto.
                let n = 12 + u(c, 10) as usize;
                let e = n + 1 + c[n] as usize;
                let rc = Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7));
                let mut sola = Default::default();
                caselle.as_deref_mut().unwrap_or(&mut sola).riquadro(p, rc, c[9], text(&c[12..n]), text(&c[n + 1..e]), th);
                c = &c[e..];
            }
            (16, 13..) if c.len() >= 13 + c[11] as usize + c[12] as usize => {
                let (n, e) = (13 + c[11] as usize, 13 + c[11] as usize + c[12] as usize);
                let rc = Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7));
                crate::ui::vuoto_in(p, icons.as_deref_mut(), rc, SEGNI.get(c[9] as usize).copied(), text(&c[13..n]), text(&c[n..e]), c[10] & 1 != 0, th);
                c = &c[e..];
            }
            (18, 17..) => {
                let (mut at, mut t) = (13, [""; 4]);
                for t in &mut t {
                    let Some(s) = c.get(at).and_then(|&n| c.get(at + 1..at + 1 + n as usize)) else { return };
                    (*t, at) = (text(s), at + 1 + s.len());
                }
                let rc = Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7));
                let segno = |k: u8| SEGNI.get(k as usize).copied();
                let a = crate::anteprima::Anteprima { chi: t[0], quando: t[1], oggetto: t[2], assaggio: t[3], st: c[9], conto: c[10], volto: segno(c[11]), segno: segno(c[12]) };
                match caselle.as_deref_mut().filter(|_| a.st & haiku_testo::draw::R_LATO != 0) {
                    Some(k) => k.righe.posa(p, icons.as_deref_mut(), rc, th, |p, ic, r| a.disegna(p, ic, r, th)),
                    None => a.disegna(p, icons.as_deref_mut(), rc, th),
                }
                c = &c[at..];
            }
            (19, 5..) if c.len() > 4 + c[3] as usize && c.len() >= 5 + c[3] as usize + c[4 + c[3] as usize] as usize => {
                let n = 4 + c[3] as usize;
                let e = n + 1 + c[n] as usize;
                if let Some(k) = caselle.as_deref_mut() {
                    let una = |s: u8, t: &[u8]| SEGNI.get(s as usize).filter(|_| !t.is_empty()).map(|&s| (s, text(t).into()));
                    k.righe.azioni = [una(c[1], &c[4..n]), una(c[2], &c[n + 1..e])];
                }
                c = &c[e..];
            }
            (20, 8..) if c.len() >= 8 + c[7] as usize => {
                let e = 8 + c[7] as usize;
                let q = Rect::new(r.x + u(c, 1), r.y + u(c, 3), c[5] as i32, c[5] as i32);
                crate::anteprima::ritratto(p, icons.as_deref_mut(), q, text(&c[8..e]), SEGNI.get(c[6] as usize).copied(), th);
                c = &c[e..];
            }
            (22, 10..) if c.len() >= 10 + c[9] as usize => {
                // Un comando tondo a solo segno: dove, segno, stato, nome.
                let (rc, e) = (Rect::new(r.x + i(c, 1), r.y + i(c, 3), u(c, 5), u(c, 5)), 10 + c[9] as usize);
                let caldo = c[8] != haiku_testo::draw::TONDO_SPENTO && p.tocco(rc) > 0;
                crate::ui::tondo(p, icons.as_deref_mut(), rc, SEGNI.get(c[7] as usize).copied().unwrap_or(Sym::Info), c[8], caldo, th);
                p.nome(rc, crate::lang::tr(text(&c[10..e])));
                c = &c[e..];
            }
            (25, 19..) => {
                // Una parte del codice: il margine, la capsula, quante righe nasconde.
                let (rc, q, n) = (Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7)), Rect::new(r.x + u(c, 9), r.y + u(c, 11), u(c, 13), u(c, 15)), u(c, 17));
                crate::ui::parte(p, icons.as_deref_mut(), rc, q, n, th);
                c = &c[19..];
            }
            (26, 2..) => {
                scelto = Some(c[1]);
                c = &c[2..];
            }
            (27, 12..) if c.len() >= 12 + c[11] as usize => {
                let e = 12 + c[11] as usize;
                crate::ui::andamento(p, Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7)), &c[12..e], c[9] & 1 != 0, col(c[10]), th);
                c = &c[e..];
            }
            (28, 10..) if c.len() >= 10 + c[9] as usize => {
                let (rc, e) = (Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7)), 10 + c[9] as usize);
                p.nome(rc, crate::lang::tr(text(&c[10..e])));
                c = &c[e..];
            }
            (24, 4..) => {
                tinta.set(crate::ui::leggibile(u32::from_be_bytes([255, c[1], c[2], c[3]]), th));
                c = &c[4..];
            }
            (23, 7..) => {
                crate::ui::onda(p, r.x + i(c, 1), r.y + i(c, 3), i(c, 5), th.red);
                c = &c[7..];
            }
            (21, 12..) => {
                // Testata di una persona o di una cosa: dove, stato (1 foglio basso, 2 la figura la fa l'app), volto, nome, nota, comandi.
                let mut at = 9;
                let mut parola = || {
                    let n = *c.get(at)? as usize;
                    at += 1 + n;
                    c.get(at - n..at)
                };
                let (Some(nome), Some(nota)) = (parola(), parola()) else { break };
                let Some(&n) = c.get(at) else { break };
                at += 1;
                let mut v = alloc::vec::Vec::new();
                while let Some(b) = c.get(at..at + 3).filter(|_| v.len() < n as usize) {
                    let e = at + 3 + b[2] as usize;
                    let Some(t) = c.get(at + 3..e) else { break };
                    v.push((SEGNI.get(b[0] as usize).copied().unwrap_or(Sym::Info), crate::lang::tr(text(t)), b[1] != 0));
                    at = e;
                }
                if v.len() < n as usize {
                    break;
                }
                let (bassa, figura) = (c[7] & 1 != 0, c[7] & 2 != 0);
                let posa = haiku_testo::draw::posa(th.fs, th.row_h >= 44, bassa, [r.x + i(c, 1), r.y + i(c, 3), u(c, 5)], if figura { 120 } else { 64 }, !nota.is_empty(), v.len());
                let [x, y, w, h] = posa.volto;
                if !figura {
                    crate::anteprima::ritratto(p, icons.as_deref_mut(), Rect::new(x, y, w, h), text(nome), SEGNI.get(c[8] as usize).copied(), th);
                }
                crate::anteprima::testata(p, icons.as_deref_mut(), &posa, bassa, text(nome), text(nota), &v, th);
                c = &c[at..];
            }
            (4, 7..) => {
                p.circle(r.x + u(c, 1), r.y + u(c, 3), c[5] as i32, col(c[6]));
                c = &c[7..];
            }
            (8, 10..) => {
                // Segmento sottile: a passi di un punto sull'asse lungo, solo interi (niente float nel kernel).
                let (x0, y0, x1, y1) = (r.x + u(c, 1), r.y + u(c, 3), r.x + u(c, 5), r.y + u(c, 7));
                let n = (x1 - x0).abs().max((y1 - y0).abs()).clamp(1, 4000);
                let flat = (x1 - x0).abs() >= (y1 - y0).abs();
                for k in 0..=n {
                    let (x, y) = (x0 + (x1 - x0) * k / n, y0 + (y1 - y0) * k / n);
                    p.fill(if flat { Rect::new(x, y, 1, 2) } else { Rect::new(x, y, 2, 1) }, col(c[9]));
                }
                c = &c[10..];
            }
            (9, 13..) => {
                img(p, u(c, 9) as u16, Rect::new(r.x + i(c, 1), r.y + i(c, 3), u(c, 5), u(c, 7)), c[11] as i32, c[12] & 1 != 0, [0; 6]);
                c = &c[13..];
            }
            (11, 15..) => {
                // Fotogramma al tempo `u16` × 16 ms del video `file`: lo fa il sistema.
                let t = (u(c, 13) as i32) << 4;
                img(p, u(c, 9) as u16, Rect::new(r.x + i(c, 1), r.y + i(c, 3), u(c, 5), u(c, 7)), c[11] as i32, c[12] & 1 != 0, [-1, t, 0, 0, 0, 0]);
                c = &c[15..];
            }
            (10, 23..) => {
                let s = |i: usize| i16::from_le_bytes([c[i], c[i + 1]]).clamp(-500, 500) as i32;
                let ed = [c[13] as i32 & 3, s(15), s(17), s(19), s(21), c[14] as i32 & 3];
                img(p, u(c, 9) as u16, Rect::new(r.x + i(c, 1), r.y + i(c, 3), u(c, 5), u(c, 7)), c[11] as i32, c[12] & 1 != 0, ed);
                c = &c[23..];
            }
            (7, 8..) => {
                if let (Some(ic), Some(&s)) = (icons.as_deref_mut(), SEGNI.get(c[6] as usize)) {
                    crate::icons::draw_sym(p, ic, s, Rect::new(r.x + u(c, 1), r.y + u(c, 3), c[5] as i32, c[5] as i32), col(c[7]));
                }
                c = &c[8..];
            }
            (6, 12..) if c.len() >= 12 + u(c, 10) as usize => {
                let n = u(c, 10) as usize;
                let s = core::str::from_utf8(&c[12..12 + n]).unwrap_or("?");
                let (x, y, caret, st) = (r.x + u(c, 1), r.y + u(c, 3), u(c, 8), c[7]);
                use crate::text::{Face, Weight};
                let face = if st & 1 != 0 { Face::Mono } else if st & 32 != 0 { Face::Title } else { Face::Ui };
                let face = scelto.take().map_or(face, Face::File);
                let wt = if st & 4 != 0 { Weight::Bold } else { Weight::Regular };
                let size = if c[5] == 0 { th.fs } else { c[5] as i32 };
                // Testo dell'utente: mai tradotto. Corsivo inclinato, sottolineato sotto la base.
                p.slant = if st & 8 != 0 { 200 } else { 0 };
                let w = p.text_raw(x, y, size, s, col(c[6]), face, wt);
                p.slant = 0;
                if st & 2 != 0 {
                    // Grassetto battuto due volte: le colonne del monospazio restano dritte.
                    p.text_raw(x + 1, y, size, s, col(c[6]), face, Weight::Regular);
                }
                // Sottolineato (bit 4) sotto la base, barrato (bit 6) a metà delle lettere.
                if let Some(f) = p.fonts.as_ref().filter(|f| st & 80 != 0 && f.celle.is_none()) {
                    let base = y + size / 10 + f.ascent(face, size);
                    for dy in [(16, size / 12), (64, -size * 3 / 10)].iter().filter(|x| st & x.0 != 0).map(|x| x.1) {
                        p.fill(Rect::new(x, base + dy, w, (size / 14).max(1)), col(c[6]));
                    }
                }
                if caret != 0xFFFF {
                    let pre: String = s.chars().take(caret as usize).collect();
                    let w = p.text_w_ex(size, &pre, face, crate::text::Weight::Regular);
                    p.fill(Rect::new(x + w, y, 2, size + 5), th.accent);
                }
                c = &c[12 + n..];
            }
            (5, 13..) if c.len() >= 13 + u(c, 11) as usize => {
                let n = u(c, 11) as usize;
                let s = core::str::from_utf8(&c[13..13 + n]).unwrap_or("?");
                let size = if c[9] == 0 { th.fs } else { c[9] as i32 };
                // Col bit 7 la frase è dell'interfaccia, non della persona: si traduce.
                let s = if c[10] & 128 != 0 { crate::lang::tr(s) } else { s };
                paragraph(p, Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7)), size, s, col(c[10] & 127));
                c = &c[13 + n..];
            }
            _ => return,
        }
    }
}

/// Testo dell'app (non tradotto) a capo per parole dentro `r`; `\n` va a capo, le righe che
/// cominciano con `>` (citazioni) sono più tenui. Le righe che escono da `r` non si disegnano.
fn paragraph(p: &mut Painter, r: Rect, size: i32, s: &str, col: crate::geom::Color) {
    let (lh, mut y) = (size * 3 / 2, r.y);
    for par in s.split('\n') {
        // Righe citate di un messaggio («> »): più tenui, come in KMail.
        let col = if par.starts_with('>') { fade(col, 150) } else { col };
        let mut line = String::new();
        for w in par.split(' ') {
            if !line.is_empty() && p.text_w(size, &line) + p.text_w(size, w) > r.w {
                if y + lh > r.b() {
                    return;
                }
                p.text(r.x, y, size, line.trim_end(), col);
                (y, line) = (y + lh, String::new());
            }
            line.push_str(w);
            line.push(' ');
        }
        if y + lh > r.b() {
            return;
        }
        p.text(r.x, y, size, line.trim_end(), col);
        y += lh;
    }
}

/// Parole fisse delle dichiarazioni (titoli e tasti dei menu sono `&'static str`): ogni testo
/// diverso si tiene una volta sola, e non più di qualche migliaio.
pub(crate) fn intern(t: &str) -> &'static str {
    static SEEN: crate::pacchetti::Chiuso<alloc::vec::Vec<&'static str>> = crate::pacchetti::Chiuso::new(alloc::vec::Vec::new());
    SEEN.con(|seen| {
        if let Some(&s) = seen.iter().find(|&&s| s == t) {
            return s;
        }
        if seen.len() >= 4096 {
            return "…";
        }
        let s: &'static str = alloc::boxed::Box::leak(t.into());
        seen.push(s);
        s
    })
}

fn text(b: &[u8]) -> &str {
    core::str::from_utf8(b).unwrap_or("?")
}

/// Dichiarazione letta: ☰, riga in fondo, verbi della zona libera, misure chieste.
#[derive(Default)]
pub struct Decl {
    pub menus: alloc::vec::Vec<Menu>,
    pub status: String,
    pub head: alloc::vec::Vec<MenuItem>,
    pub sys: bool,
    /// Avvisi a tempo (record 7): secondi di qui dal 2000 e testo, per `Req::Alarms`.
    pub alarms: alloc::vec::Vec<(u32, String)>,
    /// Titolo della pagina sul telefono a tocco (record 8, `App::pagina`).
    pub pagina: Option<String>,
    /// Riga degli strumenti in cima (record 9, `App::riga`): x, y, larghezza, altezza delle voci,
    /// altezza della riga.
    pub riga: Option<[i32; 5]>,
    /// Cerca del titolo (record 10, `App::cerca`): l'app le ha dato i tasti, testo, stato.
    pub cerca: Option<(bool, String, String)>,
    /// La casella di Cerca resta aperta anche senza i tasti (`App::cerca_ferma`).
    pub ferma: bool,
    /// Filtri che la ricerca sa usare (record 11, `App::filtri`).
    pub filtri: alloc::vec::Vec<Filtro>,
    /// Barra laterale e ispettore (record 14, `App::lati`): voce che li apre e se ora si vedono.
    pub lati: [Option<(u16, bool)>; 3],
    /// Player del sistema in fondo al foglio (record 12).
    pub player: bool,
    /// Si guarda il video che suona: lo mostra il sistema, al buio (record 13).
    pub guarda: bool,
    /// Più cose scelte (record 15 e 16, `App::scelti`): quante, voce che le lascia, zona; e i comandi.
    scelta: Option<(i32, u16, [i32; 4])>,
    verbi: alloc::vec::Vec<MenuItem>,
    /// Una cosa appena fatta che si annulla (record 17, `App::fatto`).
    pub fatto: Option<crate::app::Fatto>,
    /// Quello che «Copia» prende adesso (record 22): l'app usa gli appunti (`incolla`).
    pub copia: Option<String>,
    /// La parola o le poche parole scelte (record 23), per «Cerca nel Dizionario».
    parola: Option<String>,
    /// Suggerimenti sotto il cursore (record 18 e 19, `App::suggeriti`): prima voce, primo già scelto, dove.
    sugg: Option<(u16, bool, [i32; 4])>,
    suggeriti: alloc::vec::Vec<Suggerito>,
    /// Lo sbaglio sotto il cursore (record 20, `App::sbaglio`).
    sbaglio: Option<([i32; 4], String, Option<String>)>,
    /// Un programma che si esegue (record 21, `App::esegue`): quante volte è partito e le righe dove si ferma.
    partenze: u8,
    pub soste: alloc::vec::Vec<u32>,
}

impl Decl {
    fn scelta(&self) -> Option<&str> {
        self.parola.as_deref().or(self.copia.as_deref()).and_then(parola)
    }
    /// L'app ha dato i tasti alla sua ricerca (Ctrl+F): il sistema accende la casella.
    pub fn fuoco(&self) -> bool {
        self.cerca.as_ref().is_some_and(|c| c.0)
    }
    /// Il programma è partito un'altra volta da quando si è guardato (`viste`).
    pub fn esegue(&self, viste: &mut u8) -> bool {
        core::mem::replace(viste, self.partenze) != self.partenze
    }
    /// La scelta multipla, con l'area dell'app che comincia in `at`.
    pub fn scelti(&self, at: (i32, i32)) -> Option<Scelti> {
        let (n, lascia, [x, y, w, h]) = self.scelta?;
        Some(Scelti { area: Rect::new(at.0 + x, at.1 + y, w, h), conto: alloc::format!("{n} {}", crate::lang::tr(if n == 1 { "scelto" } else { "scelti" })), verbi: self.verbi.clone(), lascia, accanto: None })
    }
    /// Propone qualcosa sotto il cursore: dopo il disegno la dichiarazione si rilegge, ora che sa dove.
    pub fn propone(&self) -> bool {
        self.sugg.is_some()
    }
    pub fn sbaglio(&self, at: (i32, i32)) -> Option<Sbaglio> {
        self.sbaglio.as_ref().map(|(r, frase, giusto)| sbaglio(at, *r, frase, giusto))
    }
    pub fn suggeriti(&self, at: (i32, i32)) -> Option<Suggeriti> {
        let (id, primo, [x, y, w, h]) = self.sugg?;
        Some(Suggeriti { sotto: Rect::new(at.0 + x, at.1 + y, w, h), id, primo, voci: self.suggeriti.clone() })
    }
    /// Gli strumenti accanto alla scelta `r` di un cuore: voci del suo ☰ per numero (0 = un filo), col segno.
    pub fn accanto(&self, at: (i32, i32), area: Rect, r: Option<[i32; 4]>, voci: &[(u16, Option<Sym>)]) -> Option<Scelti> {
        let [x, y, w, h] = r?;
        // Mai sopra la riga degli strumenti, che può essere salita nell'intestazione.
        let area = area.split_top(self.riga.map_or(0, |v| v[4])).1;
        Some(Scelti::accanto(area, Rect::new(at.0 + x, at.1 + y, w, h), voci.iter().map(|v| self.voce(v.0, v.1)).collect()))
    }
    /// La voce `id` del ☰, col segno `sym`; 0 è uno stacco.
    pub fn voce(&self, id: u16, sym: Option<Sym>) -> MenuItem {
        let m = self.menus.iter().flat_map(|m| &m.1).find(|m| m.id == id + APP_IDS && id > 0);
        m.map_or_else(MenuItem::sep, |m| MenuItem { sym, ..m.clone() })
    }
    /// Dopo un tasto o una voce: se l'app ha dato o tolto i tasti alla casella (il fuoco di
    /// `prima` è cambiato), lo dice al sistema.
    pub fn segui(&self, prima: bool, reqs: &mut alloc::vec::Vec<Req>) {
        if self.fuoco() != prima {
            reqs.push(Req::Cerca(!prima));
        }
    }
}

/// Dichiarazione dell'app (`Declare`): i record dopo la lunghezza.
/// - `1` menu: n u8, titolo UTF-8; le voci che seguono sono sue.
/// - `2` voce: id u16, stato u8 (bit 0 spenta, bit 1 spuntata), n u8, tasto, n u8, parola.
/// - `3` separatore.
/// - `4` stato per la riga in fondo: n u8, testo.
/// - `5` verbo della zona libera: id u16, stato u8, segno u8 (0 annulla, 1 ripeti, 2 cerca,
///   3 più, 4 indietro, 5 cestino, 6 stella, 7 avanti, 8 foglio, 9 orologio, 10 spunta,
///   11 matita), n u8, tasto, n u8, parola. Con la parola vuota è un filo tra due gruppi di verbi.
/// - `6` l'app chiede le misure (`KEY_SYS`), Maiusc, trascinamento e rotella.
/// - `7` avviso a tempo: secondi locali dal 2000 (u32), n u8, testo («Titolo: corpo»). Lo tiene
///   il sistema (`Req::Alarms`): avvisa anche ad app chiusa, senza permesso di fondo.
/// - `8` titolo della pagina per la riga del titolo del telefono a tocco: n u8, testo (vuoto =
///   nessun titolo); senza, il nome dell'app in grande.
/// - `9` riga degli strumenti in cima all'area (barra unica): x u16, larghezza u16 con tutte le voci,
///   y u8, altezza u8 delle voci, altezza u8 della riga col filo. Se ci sta intera, il sistema la
///   porta nell'intestazione (e manda `SYS_RIGA` a chi ha menu che ne scendono).
/// - `10` Cerca del titolo, solo dopo `SYS_CERCA`: fuoco u8 (bit 0 se l'app le ha dato i tasti, come
///   Ctrl+F; bit 1 se resta aperta anche senza), n u8, testo cercato, n u8, stato («2 di 7»). La casella la disegna il sistema; i tasti
///   arrivano all'app come gli altri, fra `SYS_CERCA | 1` e `SYS_CERCA`.
/// - `11` un filtro di Cerca (`haiku_testo::filtri`): segno u8 (`SEGNI`), quante cose lascia u16, n u8, parola.
/// - `12` l'app suona: il sistema tiene in fondo la striscia del player, con quel che l'app dice con
///   `File` op 14; i tasti arrivano come `KEY_MENU | 0xFD00 | 1..=5` e il tempo come `SYS_VAI`.
/// - `13` si guarda il video che suona (`File` op 14): il foglio va al buio, il sistema ci mette il
///   video coi tasti sopra e prende i tasti del player (`player::Visione`); l'app non disegna niente.
/// - `15` più cose scelte: quante u16, voce che lascia la scelta u16, x, y, w, h (u16) della zona dove il
///   sistema mette la capsula; `16` un suo comando, come `5`.
/// - `17` una cosa appena fatta: voce che la annulla u16, numero u8 (cambia ogni volta), n u8, frase. Il
///   sistema la dice in un biglietto con «Annulla».
/// - `18` si può finire quel che si scrive: prima voce u16, x, y, w, h (u16) della parola, 1 se il primo è già
///   scelto u8; `19` un suggerimento: segno u8 (255 niente, 254 il ritratto di chi si chiama così, 253 lettere,
///   se no `SEGNI`), n u8, lettere, n u8, testo, n u8, coda. Scelto il `k` arriva la voce `prima + k`.
/// - `20` lo sbaglio sotto il cursore: x, y, w, h (u16), 1 se ha un rimedio u8, n u8, frase, n u8, come si scrive
///   (vuoto = si toglie). Premuto il rimedio arriva la voce `CORREGGI` (899).
/// Byte dell'app: ogni lettura è controllata, un record rotto ferma la lettura.
pub fn decl(mut c: &[u8]) -> Decl {
    use crate::icons::Sym;
    let mut d = Decl::default();
    while let Some(&op) = c.first() {
        // Voce e verbo: id, stato, (segno), tasto, parola.
        let at = 4 + matches!(op, 5 | 16) as usize;
        let item = |c: &[u8]| {
            let kn = *c.get(at)? as usize;
            let ln = *c.get(at + 1 + kn)? as usize;
            let l = c.get(at + 2 + kn..at + 2 + kn + ln)?;
            let id = u16::from_le_bytes([c[1], c[2]]).saturating_add(APP_IDS);
            let mut it = MenuItem::new(text(l), intern(text(&c[at + 1..at + 1 + kn])), id);
            it.enabled = c[3] & 1 == 0;
            it.checked = c[3] & 2 != 0;
            Some((it, at + 2 + kn + ln))
        };
        match op {
            1 if c.len() >= 2 + c[1] as usize => {
                d.menus.push((intern(crate::lang::tr(text(&c[2..2 + c[1] as usize]))), alloc::vec::Vec::new()));
                c = &c[2 + c[1] as usize..];
            }
            2 | 5 | 16 => {
                let Some((mut it, n)) = item(c) else { break };
                if op != 2 {
                    // 0-11 i verbi di sempre, 12 + k il segno k del comando 7 (`SEGNI`).
                    let v = [Sym::Undo, Sym::Redo, Sym::Search, Sym::Plus, Sym::Back, Sym::Trash, Sym::Star, Sym::Forward, Sym::Doc, Sym::Clock, Sym::Check, Sym::Edit];
                    it.sym = v.get(c[4] as usize).or(SEGNI.get((c[4] as usize).wrapping_sub(12))).copied();
                    if op == 5 { d.head.push(it) } else { d.verbi.push(it) }
                } else if let Some(m) = d.menus.last_mut() {
                    m.1.push(it);
                }
                c = &c[n..];
            }
            3 => {
                if let Some(m) = d.menus.last_mut() {
                    m.1.push(MenuItem::sep());
                }
                c = &c[1..];
            }
            4 | 8 if c.len() >= 2 + c[1] as usize => {
                let t = text(&c[2..2 + c[1] as usize]).into();
                match op {
                    4 => d.status = t,
                    _ => d.pagina = Some(t),
                }
                c = &c[2 + c[1] as usize..];
            }
            6 | 12 | 13 => {
                *(match op { 6 => &mut d.sys, 12 => &mut d.player, _ => &mut d.guarda }) = true;
                c = &c[1..];
            }
            9 if c.len() >= 8 => {
                let u = |k: usize| u16::from_le_bytes([c[k], c[k + 1]]) as i32;
                d.riga = Some([u(1), c[5] as i32, u(3), c[6] as i32, c[7] as i32]);
                c = &c[8..];
            }
            10 => {
                let Some(q) = c.get(2).and_then(|&n| c.get(3..3 + n as usize)) else { break };
                let at = 3 + q.len();
                let Some(st) = c.get(at).and_then(|&n| c.get(at + 1..at + 1 + n as usize)) else { break };
                d.ferma = c[1] & 2 != 0;
                d.cerca = Some((c[1] & 1 != 0, text(q).into(), text(st).into()));
                c = &c[at + 1 + st.len()..];
            }
            11 if c.len() >= 5 && c.len() >= 5 + c[4] as usize => {
                let parola = text(&c[5..5 + c[4] as usize]).into();
                d.filtri.push(Filtro { parola, sym: SEGNI.get(c[1] as usize).copied(), conto: u16::from_le_bytes([c[2], c[3]]) as usize });
                c = &c[5 + c[4] as usize..];
            }
            14 if c.len() >= 5 => {
                if let Some(l) = d.lati.get_mut(c[1] as usize) {
                    *l = Some((u16::from_le_bytes([c[2], c[3]]).saturating_add(APP_IDS), c[4] != 0));
                }
                c = &c[5..];
            }
            15 if c.len() >= 13 => {
                let u = |k: usize| u16::from_le_bytes([c[k], c[k + 1]]);
                d.scelta = Some((u(1) as i32, u(3).saturating_add(APP_IDS), [5, 7, 9, 11].map(|k| u(k) as i32)));
                c = &c[13..];
            }
            17 if c.len() >= 5 && c.len() >= 5 + c[4] as usize => {
                d.fatto = Some(crate::app::Fatto { frase: text(&c[5..5 + c[4] as usize]).into(), n: c[3], annulla: u16::from_le_bytes([c[1], c[2]]).saturating_add(APP_IDS) });
                c = &c[5 + c[4] as usize..];
            }
            18 if c.len() >= 12 => {
                let u = |k: usize| u16::from_le_bytes([c[k], c[k + 1]]);
                d.sugg = Some((u(1).saturating_add(APP_IDS), c[11] != 0, [3, 5, 7, 9].map(|k| u(k) as i32)));
                c = &c[12..];
            }
            19 if c.len() >= 2 => {
                let (mut r, mut t) = (&c[2..], [""; 3]);
                for t in &mut t {
                    let Some(q) = r.split_first().and_then(|(&n, r)| r.split_at_checked(n as usize)) else { return d };
                    (*t, r) = (text(q.0), q.1);
                }
                let prima = match c[1] {
                    254 => Prima::Volto,
                    253 => Prima::Lettere(t[0].into()),
                    k => SEGNI.get(k as usize).map_or(Prima::Niente, |&s| Prima::Segno(s)),
                };
                d.suggeriti.push(Suggerito { prima, testo: t[1].into(), coda: t[2].into() });
                c = r;
            }
            20 if c.len() >= 11 => {
                let u = |k: usize| u16::from_le_bytes([c[k], c[k + 1]]) as i32;
                let Some((f, r)) = c[11..].split_at_checked(c[10] as usize) else { break };
                let Some((g, r)) = r.split_first().and_then(|(&n, r)| r.split_at_checked(n as usize)) else { break };
                d.sbaglio = Some(([1, 3, 5, 7].map(u), text(f).into(), (c[9] != 0).then(|| text(g).into())));
                c = r;
            }
            23 if c.len() >= 2 + c.get(1).map_or(0, |&n| n as usize) => {
                d.parola = Some(text(&c[2..2 + c[1] as usize]).into());
                c = &c[2 + c[1] as usize..];
            }
            22 if c.len() >= 2 + c.get(1).map_or(0, |&n| n as usize) => {
                d.copia = Some(text(&c[2..2 + c[1] as usize]).into());
                c = &c[2 + c[1] as usize..];
            }
            21 if c.len() >= 3 && c.len() >= 3 + 2 * c[2] as usize => {
                let n = 3 + 2 * c[2] as usize;
                (d.partenze, d.soste) = (c[1], c[3..n].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32).collect());
                c = &c[n..];
            }
            7 if c.len() >= 6 && c.len() >= 6 + c[5] as usize => {
                d.alarms.push((u32::from_le_bytes([c[1], c[2], c[3], c[4]]), text(&c[6..6 + c[5] as usize]).into()));
                c = &c[6 + c[5] as usize..];
            }
            _ => break,
        }
    }
    d
}

/// Il testo scelto, se è una parola o poche (da cercare nel Dizionario).
fn parola(t: &str) -> Option<&str> {
    let t = t.trim();
    (!t.is_empty() && t.len() <= 60 && !t.contains('\n') && t.split_whitespace().count() <= 3).then_some(t)
}

/// Ctrl+C e Ctrl+V (o le voci del ☰) di un'app che ha dichiarato il record 22: copia qui,
/// o rende i tasti dell'incolla da mandarle. `None` se non è affare suo.
pub fn appunti(d: &Decl, clip: &mut String, copia: bool) -> Option<alloc::vec::Vec<u32>> {
    let t = d.copia.as_ref()?;
    if copia {
        if !t.is_empty() {
            *clip = t.clone();
        }
        return Some(alloc::vec::Vec::new());
    }
    Some(clip.chars().take(320).map(|c| K_INCOLLA | c as u32).chain([K_INCOLLA]).collect())
}

/// Ctrl+C è copia (`Some(true)`), Ctrl+V incolla (`Some(false)`).
pub fn tasto_appunti(k: Key, m: Mods) -> Option<bool> {
    match k {
        Key::Char('c' | 'C') if m.ctrl && !m.alt => Some(true),
        Key::Char('v' | 'V') if m.ctrl && !m.alt => Some(false),
        _ => None,
    }
}

/// Lo sbaglio che un cuore dice, dove sta sullo schermo.
pub fn sbaglio(at: (i32, i32), [x, y, w, h]: [i32; 4], frase: &str, giusto: &Option<String>) -> Sbaglio {
    Sbaglio { dove: Rect::new(at.0 + x, at.1 + y, w, h), frase: crate::lang::tr(frase).into(), giusto: giusto.clone(), id: APP_IDS + haiku_testo::draw::CORREGGI }
}

/// I pezzi arrivati con op 26 più l'ultimo; `None` se in memoria non c'è posto.
fn intero(pezzi: &mut alloc::vec::Vec<u8>, coda: &[u8]) -> Option<alloc::vec::Vec<u8>> {
    let mut v = core::mem::take(pezzi);
    v.try_reserve_exact(coda.len()).ok()?;
    v.extend_from_slice(coda);
    Some(v)
}

#[cfg(test)]
mod tests {
    #[test]
    fn dichiarazione_letta() {
        let d = super::decl(b"\x01\x03Vai\x02\x03\x00\x02\x06Ctrl+T\x04Oggi\x03\x04\x0c3 promemoria\x05\x01\x00\x01\x02\x06Ctrl F\x05Cerca\x06");
        let m = &d.menus;
        assert_eq!((m.len(), m[0].1.len(), m[0].1[0].id, m[0].1[0].checked), (1, 2, super::APP_IDS + 3, true));
        assert_eq!((d.status.as_str(), d.sys, d.head.len()), ("3 promemoria", true, 1));
        assert!(!d.player && !d.guarda && super::decl(b"\x0c").player && super::decl(b"\x06\x0d").guarda);
        assert_eq!(super::decl(b"\x0e\x01\x03\x00\x01").lati, [None, Some((super::APP_IDS + 3, true)), None]);
        assert_eq!((d.head[0].enabled, d.head[0].sym, d.head[0].key), (false, Some(crate::icons::Sym::Search), "Ctrl F"));
    }
}
