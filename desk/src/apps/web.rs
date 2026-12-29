//! Browser come GNOME Web e Falkon (docs/carta-e-luce.md §6): sotto l'intestazione la barra degli
//! indirizzi (il sito in evidenza, lucchetto, stella dei segnalibri, suggerimenti da segnalibri e
//! cronologia), la Panoramica dei siti nella nuova scheda, Trova nella pagina, zoom, Cronologia e
//! Segnalibri con filtro e «Annulla». Le schede sono fogli dello stesso fascicolo (`Req::Tab`);
//! segnalibri e visite stanno nel promemoria della persona (`Ctx::memo`, righe `web*` e `web~`),
//! comuni a tutte le finestre; la pagina di ogni foglio torna dopo il riavvio (`App::keep`).
//! Il motore è `web` (lo disegna `haiku-browser`): la pagina è viva, a ogni `tick` fa un passo e il
//! mouse e i tasti vanno a lei; rete, ora e misure arrivano dal kernel (`set_net`, `set_motore`). Mentre
//! una pagina arriva resta viva quella di prima; Esc o la × al posto di ↻ la fermano.
use crate::app::{App, AppKind, Chiede, Ctx, Cursor, Menu, MenuItem, Prima, Req, Suggeriti, Suggerito};
use crate::fs::{date_str, Fs, Id, Kind};
use crate::geom::{fade, Color, Rect};
use crate::gruppo::{self, Fine, Riga};
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::lato::Segno;
use crate::paint::{Bitmap, Painter};
use crate::suono::{voce_di, Nastro, Stato};
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui::{self, TextField};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use haiku_browser::{chrome::display_url, faces::SYSTEM, rnd, surface::RgbSurface, view::Painter as Pages};
use haiku_gui::layout::Rect as GRect;
use web::browser::{interpret_input, Browser, Input, Security};
use web::dom::NodeId;
use web::host::input::{Act, Ask, Mods as Insieme};
use web::host::window::Go;
use web::mem::Free;
use web::http::{Client, Connector, HttpError, Stream};
use web::js::Interp;
use web::layout::Item;

/// Apre una connessione (chi la chiede, host, porta, tls). Fornita dal kernel, che per `chi`
/// segue la preferenza di rete (`crate::vie`).
pub type NetFn = fn(&str, &str, u16, bool) -> Result<Box<dyn Stream>, HttpError>;

static NET: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Collega la rete del sistema a tutti i browser aperti dopo questa chiamata.
pub fn set_net(f: NetFn) {
    NET.store(f as *mut (), Ordering::Relaxed);
}

/// La rete per un'app: il nome con cui `crate::vie` tiene la sua preferenza.
pub struct Net(pub &'static str);

impl Connector for Net {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        let p = NET.load(Ordering::Relaxed);
        if p.is_null() {
            return Err(HttpError::Transport("rete non disponibile".into()));
        }
        // SAFETY: `p` arriva solo da `set_net`, che vi scrive un `NetFn`.
        let f: NetFn = unsafe { core::mem::transmute::<*mut (), NetFn>(p) };
        f(self.0, host, port, tls)
    }
}

/// Quello che il sistema presta al motore.
pub struct Motore {
    /// Adesso, in millisecondi dal 1970 (UTC).
    pub ora: fn() -> f64,
    /// Prepara l'interprete di ogni pagina: fuso orario, numeri a caso, memoria libera, pila.
    pub prepara: fn(&mut Interp),
    /// Contatore dei byte liberi.
    pub libera: fn() -> &'static AtomicUsize,
}

static MOTORE: AtomicPtr<Motore> = AtomicPtr::new(core::ptr::null_mut());

pub fn set_motore(m: &'static Motore) {
    MOTORE.store(m as *const Motore as *mut Motore, Ordering::Relaxed);
}

fn motore() -> Option<&'static Motore> {
    // SAFETY: arriva solo da `set_motore`, con un riferimento `'static`.
    unsafe { MOTORE.load(Ordering::Relaxed).as_ref() }
}

/// La memoria che resta a chi legge pagine e disegni.
pub fn libera() -> Free {
    motore().map_or(Free::default(), |m| Free((m.libera)()))
}

/// Una pagina di testo dalla rete (Password, controllo delle trapelate): `None` se non arriva.
pub fn fetch_text(url: &str) -> Option<String> {
    let u = web::url::Url::parse(url).ok()?;
    let r = Client::new(Net(crate::vie::PASSWORD)).get(&u).ok()?;
    (r.status == 200).then(|| String::from_utf8_lossy(&r.body).into_owned())
}

const HOME: &str = "about:home";
const HIST: &str = "about:history";
const MARKS: &str = "about:bookmarks";
/// Px CSS per uno scatto della rotella.
const SCATTO: f64 = 40.0;
/// Motore di ricerca: DuckDuckGo senza JavaScript, come in GNOME Web.
const SEARCH: &str = "https://html.duckduckgo.com/html/?q=%s";
/// Gradini dello zoom in percento, come in GNOME Web; `NORMAL` è 100.
const ZOOMS: [u16; 9] = [50, 67, 80, 90, 100, 110, 125, 150, 200];
const NORMAL: usize = 4;
const MAX_VISITS: usize = 60;
const MAX_MARKS: usize = 40;
/// Iniziali dei siti nei colori fissi di Carta e luce (inchiostro, sigillo, sabbia; poi l'accento).
const INK: u32 = 0xFF10_2139;
const PAPER: u32 = 0xFFF7_EFE7;
const TINTS: [u32; 3] = [INK, 0xFFDE_7B63, 0xFFEF_CE8C];

/// Tessera di un sito: iniziale del nome (senza sottodominio), fondo e inchiostro fissi per sito.
fn site_tile(site: &str) -> (String, u32, u32) {
    let hash = site.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32)) % 4;
    let bg = TINTS.get(hash as usize).copied().unwrap_or(0xFF2B_59E8);
    let name = site.rsplit('.').nth(1).unwrap_or(site);
    let ch = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    (ch, bg, if hash == 2 { INK } else { PAPER })
}
/// La stessa, tonda, negli elenchi.
fn sigla(site: &str) -> Segno {
    let (ch, bg, _) = site_tile(site);
    Segno::Sigla(ch.chars().next().unwrap_or('·'), bg)
}
// Voci dei menu: fuori dai numeri del sistema (1-52, 900-999).
const BACK: u16 = 1400;
const FWD: u16 = 1401;
const RELOAD: u16 = 1402;
const GO_HOME: u16 = 1403;
const TAB: u16 = 1404;
const FIND: u16 = 1405;
const COPY: u16 = 1406;
const ZIN: u16 = 1407;
const ZOUT: u16 = 1408;
const Z100: u16 = 1409;
const MARK: u16 = 1410;
const SHOW_MARKS: u16 = 1411;
const SHOW_HIST: u16 = 1412;
const SIDE: u16 = 1426;
const GOT: u16 = 1427;
const INSTALLA_SITO: u16 = 1436;
const NEL_BROWSER: u16 = 1437;
const CLEAR: u16 = 1413;
const LINK: u16 = 1414;
const LINK_TAB: u16 = 1415;
const LINK_COPY: u16 = 1416;
const NEXT: u16 = 1417;
const PREV: u16 = 1418;
const ADDR: u16 = 1419;
const DROP: u16 = 1420;
const READER: u16 = 1421;
const PRIVATE: u16 = 1422;
const BLOCK: u16 = 1423;
const SCRIPTS: u16 = 1424;
const COOKIES: u16 = 1425;
/// Sul campo della pagina, su un'immagine e su un collegamento.
const TAGLIA: u16 = 1428;
const COPIA: u16 = 1429;
const INCOLLA: u16 = 1430;
const TUTTO: u16 = 1431;
const SALVA: u16 = 1432;
const FIGURA: u16 = 1433;
const STOP: u16 = 1434;
/// Prefisso dell'indirizzo che apre una scheda privata (`Req::Tab`).
const PRIV: &str = "privata:";
/// Segnalibri (1440+k) e pagine recenti (1460+k) nel ☰.
const MARK0: u16 = 1440;
/// Le voci di un campo della pagina: tante quante ne ha.
const PICK: u16 = 4096;
/// Suggerimenti della barra degli indirizzi.
const SUGG: u16 = 4080;
const RECENT0: u16 = 1460;

/// Riga del promemoria: `web* minuto visite indirizzo titolo` (segnalibro) o `web~ …` (visita).
#[derive(Clone, Debug)]
struct Row {
    min: u32,
    n: u32,
    url: String,
    title: String,
}

impl Row {
    /// Il titolo, o il sito.
    fn name(&self) -> &str {
        if self.title.is_empty() {
            host(&self.url)
        } else {
            &self.title
        }
    }
}

fn rows(memo: &str, tag: char) -> Vec<Row> {
    memo.lines()
        .filter_map(|l| {
            let mut it = l.strip_prefix("web")?.strip_prefix(tag)?.strip_prefix(' ')?.splitn(4, ' ');
            let (min, n) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?);
            Some(Row { min, n, url: it.next()?.into(), title: it.next().unwrap_or("").into() })
        })
        .collect()
}

/// Riscrive le righe `tag` del promemoria e lascia quelle delle altre app.
fn put(memo: &mut String, tag: char, v: &[Row]) {
    let head = format!("web{tag} ");
    let mut s: String = memo.lines().filter(|l| !l.starts_with(&head)).flat_map(|l| [l, "\n"]).collect();
    for r in v {
        s += &format!("{head}{} {} {} {}\n", r.min, r.n, r.url, r.title);
    }
    *memo = s;
}

/// Indirizzo che si può ricordare: una parola sola, non interno, non enorme.
fn fit(url: &str) -> bool {
    !url.starts_with("about:") && url.len() <= 512 && !url.contains(char::is_whitespace)
}

/// Una pagina vista adesso: in fondo alla cronologia, con una visita in più (se non è arrivato solo il suo titolo).
fn record(memo: &mut String, url: &str, title: &str, now: u32, visita: bool) {
    if !fit(url) {
        return;
    }
    let mut v = rows(memo, '~');
    let n = v.iter().position(|r| r.url == url).map_or(0, |i| v.remove(i).n);
    v.push(Row { min: now, n: n + visita as u32, url: url.into(), title: clean(title) });
    if v.len() > MAX_VISITS {
        v.remove(0);
    }
    put(memo, '~', &v);
}

/// Testo su una riga sola e al massimo 80 lettere (titoli nel promemoria e nell'intestazione).
fn clean(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
}

/// Il sito dell'indirizzo, senza `www.`.
fn host(u: &str) -> &str {
    let s = u.split_once("://").map_or(u, |p| p.1);
    let s = s.split(['/', '?', '#']).next().unwrap_or(s);
    s.strip_prefix("www.").unwrap_or(s)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum View {
    /// Panoramica della nuova scheda.
    Home,
    /// Cronologia (`~`) o Segnalibri (`*`).
    List(char),
    Page,
}

/// Barra degli indirizzi: testo, in scrittura, suggerimenti (indirizzo, nome,
/// segnalibro) e misure dell'ultimo disegno.
#[derive(Default)]
struct Bar {
    text: TextField,
    on: bool,
    sugg: Vec<(String, String, bool)>,
    r: Rect,
    star: Rect,
    /// Zona dell'intestazione avuta dal sistema in questo fotogramma, ‹ › ↻ e ultimo fuoco.
    head: Rect,
    nav: [Rect; 3],
    focus: bool,
}

/// Trova nella pagina: testo, occorrenze in px CSS (x, y, larghezza, altezza), quella scelta e i
/// rettangoli di campo, ↑, ↓ e ×.
#[derive(Default)]
struct Find {
    text: TextField,
    hits: Vec<[f32; 4]>,
    hit: usize,
    r: [Rect; 4],
}

/// Foglio Protezione sotto il lucchetto: aperto o no, rettangolo del foglio e delle tre righe.
#[derive(Default)]
struct Shield {
    open: bool,
    r: Rect,
    rows: [Rect; 3],
    lock: Rect,
}

/// Dopo quanto una scheda posata o ridotta si addormenta.
const NAP_MS: u32 = 10 * 60 * 1000;

pub struct Web {
    pub b: Browser,
    shield: Shield,
    /// Pannello laterale accanto alla pagina: '*' segnalibri, '~' cronologia; rettangoli del
    /// pannello e delle due linguette.
    side: Option<char>,
    /// Intestazione ritirata a striscia (pagina scorsa in giù, come Safari).
    slim: bool,
    /// Telefono a tasti: barra senza ‹ › né stella, numeri 1-9 su ciò che si può premere (`nums`, px della pagina).
    tasti: bool,
    nums: Vec<(f64, f64)>,
    side_r: [Rect; 4],
    client: Client<Net>,
    /// Preferenza di rete con cui sono aperte le connessioni in attesa di `client`.
    via: crate::vie::Via,
    bar: Bar,
    find: Option<Find>,
    /// Pagina disegnata una volta in pixel del dispositivo, con la firma (generazione,
    /// scorrimento, misure): si ridisegna solo se cambia, o solo dove un filmato ha un fotogramma nuovo.
    shot: Bitmap,
    sig: (u32, u32, i32, i32),
    film: bool,
    /// Chi disegna le pagine: tiene pronti lettere, ombre e immagini ridimensionate.
    pages: Pages,
    gen: u32,
    /// Senza `Motore`: l'ora in cui la scrivania segnava zero.
    zero: Option<f64>,
    /// Ultimo `tick` (ms).
    giro: u32,
    /// Il mouse è premuto, o fermo, sulla pagina.
    premuto: bool,
    sopra: bool,
    /// Il suono del video che si sente: di quale, e la sua voce.
    nastro: (String, Nastro),
    zoom: usize,
    /// Grandezza del testo del sistema: le pagine la seguono (13 = 100%), come in GNOME.
    fs: i32,
    page_r: Rect,
    /// Panoramica ed elenchi: filtro, fuoco della tastiera, scorrimento, caselle (rettangolo, indirizzo).
    filter: TextField,
    kb: Option<usize>,
    top: i32,
    total: i32,
    view_r: Rect,
    cells: Vec<(Rect, String)>,
    /// Il foglio si è visto: solo allora si carica la pagina ritrovata all'accesso.
    visto: bool,
    /// Quanto è arrivato della pagina, in centesimi (0 = non si aspetta niente).
    arrivo: i32,
    /// Ridotta o posata nel fascicolo (`background`) e da quando: dopo `NAP_MS` la scheda dorme.
    bg: (bool, Option<u32>),
    /// Indirizzo e titolo già scritti nella cronologia.
    vista: (String, String),
    hover: Option<String>,
    /// Collegamento e immagine del menu del tasto destro.
    target: String,
    figura: String,
    /// «Annulla» dopo aver tolto righe: avviso, etichetta, righe di prima, istante.
    toast: Option<(&'static str, char, Vec<Row>, u32)>,
    toast_r: Rect,
    /// Promemoria letto (per accorgersi dei cambi fatti da altre finestre) e le sue righe.
    seen: String,
    marks: Vec<Row>,
    visits: Vec<Row>,
    /// Scaricati (righe 'v' del promemoria: `n` = byte, titolo = nome nella cartella Download).
    got: Vec<Row>,
    /// Il campo della pagina che ha aperto un menu.
    pick: Option<NodeId>,
    voci: Option<Chiede>,
    /// Con un campo per file: i file offerti (Download e Documenti, i più recenti prima).
    pick_files: Vec<Id>,
    stat: String,
    keys: Keys,
    /// Ha già preso cookie e dati dei siti della persona (`Desk::siti`), gli stessi di ogni altra finestra.
    siti: bool,
    /// La finestra di un sito installato (`crate::sito`): senza barra dell'indirizzo, con cookie e dati suoi.
    sito: Option<Sito>,
}

/// Il sito di una finestra: numero dell'app e indirizzo di partenza.
struct Sito {
    n: u8,
    avvio: String,
}

/// Password (docs/password.md §7): sulla pagina di accesso di un sito salvato una riga offre di scrivere
/// utente e password nei campi, o di copiare password e codice; su un sito che ne imita uno salvato
/// avvisa e non offre nulla. Gli appunti si svuotano dopo 90 s.
#[derive(Default)]
struct Keys {
    /// Pagina e casseforti guardate, e quando.
    at: (u32, u32),
    seen: u32,
    hint: Option<crate::password_dati::Hint>,
    r: [Rect; 3],
    clip: Option<(String, u32)>,
    /// Ultima copia (quale, quando): la riga lo dice per 4 secondi.
    done: Option<(usize, u32)>,
}

impl Default for Web {
    fn default() -> Self {
        Self::new()
    }
}

impl Web {
    pub fn new() -> Web {
        web::host::webauthn::set_provider(crate::password_dati::webauthn);
        let mut b = Browser::new((720.0, 520.0), &SYSTEM);
        b.search_template = Some(SEARCH.into());
        b.setup = motore().map(|m| m.prepara);
        let mut w = Web {
            b,
            client: Client::new(Net(crate::vie::BROWSER)).with_policies(),
            via: crate::vie::get(crate::vie::BROWSER),
            shield: Shield::default(),
            side: None,
            slim: false,
            tasti: false,
            nums: Vec::new(),
            side_r: [Rect::default(); 4],
            bar: Bar::default(),
            find: None,
            shot: Bitmap::default(),
            sig: (0, 0, 0, 0),
            film: false,
            pages: Pages::paced(2),
            gen: 0,
            zero: None,
            giro: 0,
            premuto: false,
            sopra: false,
            nastro: Default::default(),
            zoom: NORMAL,
            fs: 13,
            page_r: Rect::default(),
            filter: TextField::default(),
            kb: None,
            top: 0,
            total: 0,
            view_r: Rect::default(),
            cells: Vec::new(),
            visto: true,
            arrivo: 0,
            bg: (false, None),
            vista: Default::default(),
            hover: None,
            target: String::new(),
            figura: String::new(),
            toast: None,
            toast_r: Rect::default(),
            seen: String::new(),
            marks: Vec::new(),
            visits: Vec::new(),
            got: Vec::new(),
            pick: None,
            voci: None,
            pick_files: Vec::new(),
            stat: String::new(),
            keys: Keys::default(),
            siti: false,
            sito: None,
        };
        w.go(HOME);
        // Nuova scheda: si scrive subito l'indirizzo, come in GNOME Web.
        w.bar.on = true;
        w
    }

    /// Il sito installato come app numero `n`, che parte da `avvio`.
    pub fn sito(n: u8, avvio: &str) -> Web {
        let mut w = Web::new();
        let i = w.b.active;
        w.b.tabs[i] = Default::default();
        w.sito = Some(Sito { n, avvio: avvio.into() });
        w.restore(avvio);
        w
    }

    /// Riga di stato interna (conteggio di Trova, zoom, collegamento sotto il puntatore): non è più
    /// disegnata in fondo, ma i test la leggono.
    pub fn stato(&self) -> &str {
        &self.stat
    }

    /// Indirizzo della pagina del foglio.
    pub fn url(&self) -> &str {
        self.b.tab().current().map_or(HOME, |e| e.url.as_str())
    }

    fn view(&self) -> View {
        match self.url() {
            HOME => View::Home,
            HIST => View::List('~'),
            MARKS => View::List('*'),
            _ => View::Page,
        }
    }

    /// Apre un indirizzo o delle parole da cercare: le pagine interne subito, le altre quando arrivano.
    pub fn go(&mut self, text: &str) {
        (self.slim, self.bar.on) = (false, false);
        self.bar.sugg.clear();
        let i = self.b.active;
        self.b.tabs[i].address = text.into();
        self.b.submit_address(&mut self.client);
        if self.b.tab().going().is_none() {
            self.moved();
        }
    }

    /// Dopo ogni cambio di pagina.
    fn moved(&mut self) {
        self.gen += 1;
        self.arrivo = 0;
        if self.view() != View::Page {
            self.shot = Bitmap::default();
        }
        (self.slim, self.kb, self.top, self.hover, self.pick) = (false, None, 0, None, None);
        self.filter.set("");
        self.found();
    }

    fn zoom_f(&self) -> f32 {
        (ZOOMS[self.zoom] as i32 * self.fs) as f32 / 1300.0
    }

    /// Punto dello schermo nella finestra della pagina (px CSS).
    fn at_page(&self, x: i32, y: i32) -> (f64, f64) {
        let (r, z) = (self.page_r, self.zoom_f() as f64);
        ((x - r.x) as f64 / z, (y - r.y) as f64 / z)
    }

    /// Il punto è della pagina: niente di nostro ci sta sopra.
    fn on_page(&self, x: i32, y: i32) -> bool {
        self.view() == View::Page && self.page_r.contains(x, y) && !(self.shield.open && self.shield.r.contains(x, y)) && !(self.toast.is_some() && self.toast_r.contains(x, y))
    }

    /// Un gesto alla pagina, e subito quello che lei ne chiede. Vero se è servito a lei.
    fn dai(&mut self, cx: &mut Ctx, a: Act, m: Mods) -> bool {
        let used = self.b.input(a, insieme(m));
        self.servi(cx);
        used
    }

    /// Quello che la pagina chiede al sistema: un'altra scheda, gli appunti, due parole, un menu, dei file.
    fn servi(&mut self, cx: &mut Ctx) {
        for u in core::mem::take(&mut self.b.wanted) {
            // Da un sito installato: il suo resta qui, il resto va nel Browser.
            if let Some(s) = self.sito.as_ref().filter(|_| u.starts_with("http")) {
                if crate::sito::host(&u) == crate::sito::host(&s.avvio) {
                    self.go(&u);
                } else {
                    cx.reqs.push(Req::To(AppKind::Browser, u));
                }
                continue;
            }
            cx.reqs.push(match u.split_once(':').map_or(("", ""), |p| (p.0, p.1)) {
                ("mailto", a) => {
                    let a = a.split('?').next().unwrap_or(a);
                    Req::To(AppKind::Mail, String::from_utf8_lossy(&web::url::percent_decode(a)).into_owned())
                }
                ("http" | "https" | "about" | "data" | "blob", _) => Req::Tab(AppKind::Browser, if self.b.tab().private { format!("{PRIV}{u}") } else { u }),
                _ => Req::Eco(format!("{} {}", say("Nessuna app apre", "No app opens"), clean(&u))),
            });
        }
        let Some(h) = self.b.page_mut().map(|it| &mut it.host) else { return };
        if let Some(t) = h.clip.take() {
            *cx.clip = t;
        }
        if let Some((_, t)) = h.notice.take() {
            cx.reqs.push(Req::Eco(clean(&t)));
        }
        if let Some(a) = h.ask.take() {
            self.open_pick(cx, a);
        }
    }

    /// Un tasto alla pagina, che scorre da sé con frecce, Pag e spazio. Gli appunti del sistema sono anche i suoi.
    fn page_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.sup {
            return false;
        }
        if let (Key::Char('v' | 'V'), true, Some(it)) = (k, m.ctrl, self.b.page_mut()) {
            it.host.hand.board.clone_from(cx.clip);
        }
        self.dai(cx, Act::Key(&nome(k)), m)
    }

    /// Cerca il testo di Trova (senza maiuscole) negli elementi di testo impaginati.
    fn found(&mut self) {
        let Some(f) = self.find.as_mut() else { return };
        f.hits.clear();
        let q = f.text.text.to_lowercase();
        let Some(page) = self.b.layout().filter(|_| !q.is_empty()) else { return };
        for it in &page.items {
            let Item::Text { x, y, text, size, face, gap, .. } = it else { continue };
            let width = |t: &str| face.width(t, *size, *gap);
            let low = text.to_lowercase();
            // Le misure si prendono sul testo vero quando ha le stesse lettere.
            let src = if low.len() == text.len() { text.as_str() } else { low.as_str() };
            let mut from = 0;
            while let Some(i) = low[from..].find(&q) {
                let a = from + i;
                from = a + q.len();
                if let (Some(pre), Some(mid)) = (src.get(..a), src.get(a..from)) {
                    f.hits.push([x + width(pre), *y, width(mid), *size * 1.25]);
                }
            }
        }
        f.hit = f.hit.min(f.hits.len().saturating_sub(1));
    }

    /// Porta in vista l'occorrenza scelta.
    fn reveal(&mut self) {
        let Some(h) = self.find.as_ref().and_then(|f| f.hits.get(f.hit)).copied() else { return };
        let (s, vh) = (self.b.scroll(), self.b.viewport.1);
        if h[1] < s || h[1] + h[3] > s + vh {
            self.b.scroll_by(h[1] - vh / 3.0 - s);
        }
    }

    fn step(&mut self, fwd: bool) {
        if let Some(f) = self.find.as_mut().filter(|f| !f.hits.is_empty()) {
            let n = f.hits.len();
            f.hit = if fwd { (f.hit + 1) % n } else { (f.hit + n - 1) % n };
        }
        self.reveal();
    }

    /// Si scrive nella barra con l'indirizzo tutto scelto, come Ctrl+L.
    fn edit(&mut self) {
        if self.sito.is_some() {
            return;
        }
        let u = if self.view() == View::Page { String::from(self.url()) } else { String::new() };
        self.bar.text.set(&u);
        self.bar.text.tutto();
        self.bar.on = true;
        self.bar.sugg.clear();
    }

    /// Siti da offrire: i segnalibri (i più nuovi prima), poi le pagine più visitate.
    fn sites(&self) -> Vec<(String, String, bool)> {
        let mut v: Vec<(String, String, bool)> = self.marks.iter().rev().map(|r| (r.url.clone(), r.name().into(), true)).collect();
        let mut by: Vec<&Row> = self.visits.iter().collect();
        by.sort_by(|a, b| b.n.cmp(&a.n).then(b.min.cmp(&a.min)));
        for r in by {
            if !v.iter().any(|s| s.0 == r.url) {
                v.push((r.url.clone(), r.name().into(), false));
            }
        }
        v
    }

    fn suggest(&mut self) {
        let q = self.bar.text.text.trim().to_lowercase();
        self.bar.sugg = match q.is_empty() {
            true => Vec::new(),
            false => self.sites().into_iter().filter(|s| s.0.to_lowercase().contains(&q) || s.1.to_lowercase().contains(&q)).take(6).collect(),
        };
    }

    /// Legge i cambi del promemoria (anche di altre finestre) e scrive la pagina appena aperta.
    fn sync(&mut self, cx: &mut Ctx) -> bool {
        // Quello che si guarda in un sito installato non entra nella cronologia del Browser.
        if let Some(e) = self.b.tab().current().filter(|e| self.sito.is_none() && !self.b.tab().private && !self.b.asleep() && (e.url != self.vista.0 || e.title != self.vista.1)) {
            record(cx.memo, &e.url, &e.title, cx.now_min, e.url != self.vista.0);
            self.vista = (e.url.clone(), e.title.clone());
        }
        if *cx.memo == self.seen {
            return false;
        }
        self.seen.clone_from(cx.memo);
        (self.marks, self.visits, self.got) = (rows(cx.memo, '*'), rows(cx.memo, '~'), rows(cx.memo, 'v'));
        true
    }

    /// File arrivati dal motore: nella cartella Download, nella lista Scaricati e in una notifica;
    /// il pannello laterale si apre su Scaricati.
    fn save_downloads(&mut self, cx: &mut Ctx) -> bool {
        let got = core::mem::take(&mut self.b.downloads);
        for d in &got {
            let dir = cx.fs.downloads;
            let name = cx.fs.free_name(dir, &d.name);
            let text = d.ctype.starts_with("text/").then(|| String::from_utf8(d.body.clone()).ok()).flatten();
            let kind = text.map_or_else(|| Kind::Office(d.body.clone()), Kind::Text);
            cx.fs.add(dir, &name, kind, d.body.len() as u64, cx.now_min);
            let mut v = rows(cx.memo, 'v');
            v.push(Row { min: cx.now_min, n: d.body.len().min(u32::MAX as usize) as u32, url: d.url.replace(' ', "%20"), title: clean(&name) });
            if v.len() > 50 {
                v.remove(0);
            }
            put(cx.memo, 'v', &v);
            cx.reqs.push(Req::Notify { app: AppKind::Browser, title: say("Scaricato", "Downloaded").into(), body: name });
            (self.side, self.top) = (Some('v'), 0);
        }
        !got.is_empty()
    }

    fn marked(&self) -> bool {
        self.marks.iter().any(|r| r.url == self.url())
    }

    fn toggle_mark(&mut self, cx: &mut Ctx) {
        let Some(e) = self.b.tab().current().filter(|e| fit(&e.url)) else { return };
        let (url, title) = (e.url.clone(), clean(&e.title));
        let mut v = rows(cx.memo, '*');
        match v.iter().position(|r| r.url == url) {
            Some(i) => drop(v.remove(i)),
            None => v.push(Row { min: cx.now_min, n: 0, url, title }),
        }
        if v.len() > MAX_MARKS {
            v.remove(0);
        }
        put(cx.memo, '*', &v);
        self.sync(cx);
    }

    /// Toglie una riga (o tutta la cronologia) con «Annulla».
    fn drop_rows(&mut self, cx: &mut Ctx, tag: char, url: Option<&str>) {
        let old = rows(cx.memo, tag);
        let v: Vec<Row> = old.iter().filter(|r| url.is_some_and(|u| r.url != u)).cloned().collect();
        put(cx.memo, tag, &v);
        let msg = match (tag, url) {
            ('~', None) => say("Cronologia cancellata", "History cleared"),
            ('~', _) => say("Tolta dalla cronologia", "Removed from history"),
            _ => say("Tolto dai segnalibri", "Removed from bookmarks"),
        };
        self.toast = Some((msg, tag, old, cx.now_ms));
        self.kb = None;
        self.sync(cx);
    }

    fn undo(&mut self, cx: &mut Ctx) {
        if let Some((_, tag, old, _)) = self.toast.take() {
            put(cx.memo, tag, &old);
            self.sync(cx);
        }
    }

    /// L'indirizzo che si aspetta: quello che si sta aprendo, o la pagina che non ha finito di arrivare.
    fn wait(&self) -> Option<&str> {
        self.b.tab().going().or((self.view() == View::Page && self.b.loading()).then(|| self.url()))
    }

    /// L'indirizzo della barra: quello chiesto da chi guarda già mentre arriva, mai uno che ha scelto la pagina.
    fn chiesto(&self) -> &str {
        if self.b.tab().going().is_some() { &self.b.tab().address } else { self.url() }
    }

    /// Quanto è arrivato: un decimo finché il sito non risponde, poi le cose che la pagina ha chiesto.
    fn arrivato(&self) -> i32 {
        match (self.wait(), self.b.page()) {
            (None, _) => 0,
            (_, Some(it)) if self.b.tab().going().is_none() => {
                let (got, all) = it.host.load.progress();
                self.arrivo.max(30 + (65 * got / all.max(1)) as i32)
            }
            _ => 10,
        }
    }

    /// Riga in fondo: il collegamento sotto il puntatore, l'attesa, le occorrenze, la sicurezza.
    fn restat(&mut self) {
        self.stat = if let Some(u) = &self.hover {
            display_url(u).into()
        } else if let Some(t) = self.wait() {
            format!("{} {}…", say("Caricamento di", "Loading"), host(t))
        } else if let Some(f) = &self.find {
            match f.hits.len() {
                0 if f.text.text.is_empty() => String::new(),
                0 => tr("Nessun risultato").into(),
                n => format!("{} {} {n}", f.hit + 1, say("di", "of")),
            }
        } else if self.view() == View::Page {
            let mut s = String::from(self.b.tab().current().map_or("", |e| tr(e.security.label())));
            if self.b.tab().private {
                s = format!("{s} · {}", say("Privata", "Private"));
            }
            let n = self.b.blocker.as_ref().map_or(0, |b| b.blocked);
            if n > 0 {
                s = format!("{s} · {n} {}", say("bloccati", "blocked"));
            }
            match self.zoom {
                NORMAL => s,
                z => format!("{s} · {}%", ZOOMS[z]),
            }
        } else {
            String::new()
        };
    }

    /// La pagina chiede una password che abbiamo, o ne imita una? Si guarda ogni mezzo secondo se è cambiata.
    fn keys_look(&mut self, now: u32) -> bool {
        use crate::password_dati::{for_page, generation, Hint};
        let at = (self.gen, generation());
        if self.keys.at == at || now.wrapping_sub(self.keys.seen) < 500 {
            return false;
        }
        (self.keys.at, self.keys.seen) = (at, now);
        let hint = for_page(host(self.url())).filter(|h| self.view() == View::Page && (matches!(h, Hint::Fake { .. }) || self.b.page().is_some_and(|it| it.login().is_some())));
        // A casa aperta riempie da sé (docs/password.md §6): una volta, campi vuoti e in vista, solo su una pagina sicura.
        if let (Some(Hint::Login { user, secret, .. }), Some(it)) = (&hint, self.b.page()) {
            let (u, p) = it.login().unwrap_or_default();
            let libero = |n: Option<_>, s: &str| n.is_none_or(|n| [s, ""].contains(&&*it.host.doc.value(n)));
            let sicura = self.b.tab().current().is_some_and(|e| e.security == Security::Secure);
            if sicura && it.host.hand.filled != p.or(u) && libero(u, user) && libero(p, "") && self.b.input(Act::Login(user, secret), Insieme::default()) {
                self.keys.done = Some((1, now));
            }
        }
        let new = hint.is_some() != self.keys.hint.is_some();
        self.keys.hint = hint;
        new
    }

    /// La riga di Password sopra la pagina; torna quel che resta alla pagina.
    fn draw_keys(&mut self, p: &mut Painter, body: Rect, th: &Theme, now: u32) -> Rect {
        use crate::password_dati::Hint;
        let Some(h) = &self.keys.hint else { return body };
        let fs = th.fs_small;
        let row = Rect::new(body.x, body.y, body.w, fs * 3);
        let (bg, ink, msg) = match h {
            Hint::Login { site, .. } => (th.toolbar, th.text, match self.keys.done.filter(|d| now.wrapping_sub(d.1) < 4000) {
                Some((0, _)) => "Password copiata: incollala, si cancella fra 90 secondi".into(),
                Some((1, _)) => "Utente e password scritti nella pagina".into(),
                Some(_) => "Codice copiato: incollalo nel campo".into(),
                None => alloc::format!("Password salvata per {site}"),
            }),
            Hint::Fake { saved } => (th.seal, th.window, alloc::format!("Attenzione: questo sito non è {saved}. Non scrivere la tua password qui.")),
        };
        p.fill(row, bg);
        p.fill(Rect::new(row.x, row.b() - 1, row.w, 1), th.sep);
        let mut x = row.r() - 8;
        self.keys.r = [Rect::default(); 3];
        if let Hint::Login { totp, .. } = h {
            let n = if totp.is_some() { 3 } else { 2 };
            for i in (0..n).rev() {
                let l = ["Copia password", "Compila", "Copia codice"][i];
                let w = p.text_w(fs, l) + 20;
                x -= w + 6;
                self.keys.r[i] = Rect::new(x, row.y + 4, w, row.h - 8);
                ui::button(p, self.keys.r[i], l, i == 1, th);
            }
        }
        p.text_fit(row.x + 12, row.y + (row.h - fs * 5 / 4) / 2, fs, &msg, ink, x - row.x - 18, Weight::Regular);
        Rect::new(body.x, row.b(), body.w, body.b() - row.b())
    }

    /// Dalla riga di Password: 0 copia la password, 1 la scrive nella pagina col nome, 2 copia il codice dell'ora.
    fn copy_key(&mut self, cx: &mut Ctx, i: usize) {
        use crate::password_dati::Hint;
        let Some(Hint::Login { user, secret, totp, .. }) = &self.keys.hint else { return };
        let s = match i {
            0 => secret.clone(),
            1 => {
                let done = self.b.input(Act::Login(user, secret), Insieme::default());
                self.keys.done = done.then_some((1, cx.now_ms));
                return;
            }
            _ => totp.as_deref().and_then(haiku_password::totp::Totp::parse).map(|t| t.code(super::passwords::unix(cx.time)).0).unwrap_or_default(),
        };
        *cx.clip = s.clone();
        self.keys.clip = Some((s, cx.now_ms));
        self.keys.done = Some((i, cx.now_ms));
    }

    /// Scelta la voce `k` del menu del campo.
    fn pick_done(&mut self, cx: &mut Ctx, k: usize) {
        let files = core::mem::take(&mut self.pick_files);
        let Some(id) = self.pick.take() else { return };
        match files.get(k).filter(|&&f| cx.fs.exists(f)) {
            Some(&f) => {
                let n = cx.fs.node(f);
                let data = match &n.kind {
                    Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => t.clone().into_bytes(),
                    Kind::Office(_) | Kind::Audio { .. } => crate::pacchetti::byte(cx.fs, f).unwrap_or_default().into_owned(),
                    _ => Vec::new(),
                };
                let kind = tipo(&n.name);
                self.b.attach(id, vec![(n.name.clone(), kind.into(), data)]);
            }
            None if files.is_empty() => self.b.pick(id, k),
            None => {}
        }
    }

    /// Apre il menu del sistema su un campo della pagina: le voci di un elenco, o i file da mandare.
    fn open_pick(&mut self, cx: &Ctx, ask: Ask) {
        let (id, mut voci) = match ask {
            Ask::Menu(n) => {
                self.pick_files.clear();
                let (v, sel) = self.b.menu(n);
                (n, v.into_iter().enumerate().map(|(k, (s, ok))| MenuItem::vera(s, PICK + k as u16).on(k == sel).enabled(ok)).collect::<Vec<_>>())
            }
            Ask::File(n) => {
                let mut files: Vec<Id> = [cx.fs.downloads, cx.fs.docs].iter().flat_map(|&d| cx.fs.children(d)).filter(|&f| cx.fs.node(f).kind != Kind::Folder).collect();
                files.sort_by_key(|&f| core::cmp::Reverse(cx.fs.node(f).mtime));
                files.truncate(12);
                self.pick_files = files;
                (n, self.pick_files.iter().enumerate().map(|(k, &f)| MenuItem::vera(cx.fs.node(f).name.clone(), PICK + k as u16)).collect())
            }
        };
        voci.truncate((u16::MAX - PICK) as usize);
        let (r, z) = (self.page_r, self.zoom_f());
        let [x, y, _, h] = self.b.page_mut().map_or([0.0; 4], |it| it.rect(id)).map(|v| rnd(v as f32 * z));
        self.pick = Some(id);
        self.voci = (!voci.is_empty()).then_some(Chiede::Menu(voci, r.x + x, r.y + y + h + 2));
    }

    fn draw_shield(&mut self, cx: &mut Ctx, p: &mut Painter, th: &Theme) {
        if !self.shield.open || self.view() != View::Page {
            self.shield.open = false;
            return;
        }
        // Sotto la pillola, largo quanto serve; sul telefono quasi tutta la larghezza della pagina.
        let (b, pr) = (self.bar.r, self.page_r);
        let w = 372.min(pr.w - 16);
        let (rh, top) = (gruppo::alta(th), 80);
        let r = Rect::new(b.x.min(pr.r() - 8 - w).max(pr.x + 8), b.b() + 8, w, top + 3 * rh + 14);
        ui::foglietto(p, r, 14, th);
        let (sec, hst) = self.b.tab().current().map_or((Security::Internal, String::new()), |e| (e.security, String::from(host(&e.url))));
        let good = sec == Security::Secure;
        let seal = if good { th.green } else { th.red };
        p.circle(r.x + 42, r.y + 42, 24, seal);
        draw_sym(p, cx.icons, if good { Sym::Lock } else { Sym::Info }, Rect::new(r.x + 30, r.y + 30, 24, 24), 0xFFFF_FFFF);
        let title = if good { say("Connessione protetta", "Connection secure") } else { say("Connessione non protetta", "Connection not secure") };
        p.text_fit(r.x + 78, r.y + 20, th.fs + 5, title, th.text, w - 94, Weight::Bold);
        p.text_fit(r.x + 78, r.y + 24 + (th.fs + 5) * 5 / 4, th.fs_small, &format!("{hst} · {}", tr(sec.label())), th.text3, w - 94, Weight::Regular);
        let n = self.b.blocker.as_ref().map_or(0, |b| b.blocked);
        let private = self.b.tab().private;
        let (blocca, script) = (self.b.blocker.is_some(), self.b.scripts);
        let riga = |s: Sym, c: Color, nome, nota: String, posto: bool| Riga::new(nome, nota).segno(Segno::Tessera(s, c)).fine(if posto { Fine::Posto(38) } else { Fine::No }).scelta(false);
        let v = [
            riga(Sym::Close, th.red, say("Pubblicità e traccianti", "Ads and trackers"), format!("{n} {}", say("fermati prima di partire", "stopped before loading")), true),
            riga(Sym::Display, th.accent, say("Script delle pagine", "Page scripts"), if script { say("Accesi: la pagina può animarsi", "On: the page can animate") } else { say("Spenti: solo il testo", "Off: text only") }.into(), true),
            riga(Sym::Trash, th.text3, say("Cancella i dati dei siti", "Clear site data"), if private { say("Scheda privata: si cancellano da soli", "Private tab: cleared automatically") } else { say("Cookie e memoria locale", "Cookies and local storage") }.into(), false),
        ];
        let (zone, _) = gruppo::righe(p, cx.icons, (r.x + 14, r.y + top, r.w - 28), &v, th);
        ui::toggle(p, zone[0].1, blocca, th);
        ui::toggle(p, zone[1].1, script, th);
        for (k, z) in zone.iter().enumerate() {
            self.shield.rows[k] = z.0;
        }
        self.shield.r = r;
    }

    /// Una riga sola: ‹ › ↻ e l'indirizzo nella zona `z` (intestazione o riga propria).
    /// Tema della barra: sopra il colore del sito quando sta nell'intestazione.
    fn hth(&self, cx: &Ctx) -> Theme {
        match self.head_color() {
            Some(c) if self.bar.head.w > 0 => cx.th.over(c),
            _ => *cx.th,
        }
    }

    fn draw_row(&mut self, cx: &mut Ctx, p: &mut Painter, z: Rect, focus: bool) {
        // Riga propria (telefono, titolo classico): ‹ › a sinistra, poi la pillola.
        let lw = self.lead_w();
        self.toolbar_lead(cx, p, Rect::new(z.x, z.y, lw, z.h));
        self.draw_pill(cx, p, Rect::new(z.x + lw + 4, z.y, z.w - lw - 4, z.h), focus);
    }

    /// ‹ › nella zona `r`.
    fn draw_nav(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = &self.hth(cx);
        let b = r.w / 2;
        for (k, v) in self.nav().into_iter().take(2).enumerate() {
            let c = Rect::new(r.x + k as i32 * b, r.y + (r.h - b) / 2, b, b);
            self.bar.nav[k] = if v.enabled { c } else { Rect::default() };
            draw_sym(p, cx.icons, v.sym.unwrap_or(Sym::Back), c.centered(b / 2, b / 2), if v.enabled { th.text2 } else { th.spento });
        }
    }

    /// La scheda davanti è la barra: una pillola con l'indirizzo e ↻ in fondo.
    fn draw_pill(&mut self, cx: &mut Ctx, p: &mut Painter, z: Rect, focus: bool) {
        let th = &self.hth(cx);
        let b = if z.h <= 40 { z.h } else { (z.h - 12).clamp(26, 36) };
        let y = z.y + (z.h - b) / 2;
        let pill = Rect::new(z.x, y, z.w, b);
        let on = self.bar.on;
        p.rrect(pill, b / 2, if on { th.field } else { th.sel_soft });
        if on && focus {
            p.stroke(pill.inset(-1), b / 2 + 1, 2, fade(th.accent, 160));
        }
        let rl = Rect::new(pill.r() - b - 2, y, b, b);
        let aspetta = self.wait().is_some();
        let ok = (aspetta || self.view() == View::Page) && !on && !self.tasti;
        self.bar.nav[2] = if ok { rl } else { Rect::default() };
        if ok {
            draw_sym(p, cx.icons, if aspetta { Sym::Close } else { Sym::Rotate }, rl.centered(b / 2, b / 2), th.text2);
        }
        self.bar.r = Rect::new(pill.x, y, if ok { rl.x - pill.x } else { pill.w }, b);
        self.draw_bar(cx, p, focus);
    }

    fn draw_bar(&mut self, cx: &mut Ctx, p: &mut Painter, focus: bool) {
        let (th, f, on) = (&self.hth(cx), self.bar.r, self.bar.on);
        // con l'indirizzo di una pagina che non c'è ancora niente lucchetto né stella
        let page = self.view() == View::Page && self.chiesto() == self.url();
        let sec = self.b.tab().current().map_or(Security::Internal, |e| e.security);
        let (sym, col) = match sec {
            _ if on || !page => (Sym::Search, th.text3),
            Security::Secure => (Sym::Lock, th.text2),
            s if s.warn() => (Sym::Info, th.red),
            _ => (Sym::Search, th.text3),
        };
        let k = f.h / 2;
        if page && !on && sec == Security::Secure {
            // Sito sicuro: la sua tessera (un clic apre Protezione, che dice della cifratura).
            let (ch, bg, fg) = site_tile(host(self.url()));
            let g = Rect::new(f.x + 8, f.y + (f.h - k - 4) / 2, k + 4, k + 4);
            p.rrect(g, g.w / 4, bg);
            p.text_center(g, g.h * 3 / 5, &ch, fg, Weight::Bold);
        } else {
            draw_sym(p, cx.icons, sym, Rect::new(f.x + 10, f.y + (f.h - k) / 2, k, k), col);
        }
        self.shield.lock = if page && !on { Rect::new(f.x, f.y, k + 20, f.h) } else { Rect::default() };
        self.bar.star = if page && !on && !self.tasti { Rect::new(f.r() - f.h, f.y, f.h, f.h) } else { Rect::default() };
        let (tx, ty) = (f.x + 18 + k, f.y + (f.h - th.fs * 5 / 4) / 2);
        let tw = if self.bar.star.w > 0 { self.bar.star.x } else { f.r() - 8 } - tx;
        let old = p.clip_to(Rect::new(tx, f.y, tw, f.h));
        if on {
            self.bar.text.scrivi(p, f, (tx, tw - 4), "Cerca o scrivi un indirizzo", false, focus, th);
        } else {
            let u = self.chiesto();
            if u.starts_with("about:") {
                p.text(tx, ty, th.fs, "Cerca o scrivi un indirizzo", th.text3);
            } else {
                // Il sito in evidenza, il resto più chiaro (il lucchetto dice già https).
                let d = display_url(u.strip_prefix("http://").unwrap_or(u));
                let cut = d.find('/').unwrap_or(d.len());
                let w = p.text_raw(tx, ty, th.fs, &d[..cut], th.text, Face::Ui, Weight::Regular);
                p.text_raw(tx + w, ty, th.fs, &d[cut..], th.text3, Face::Ui, Weight::Regular);
            }
        }
        p.restore(old);
        if self.bar.star.w > 0 {
            draw_sym(p, cx.icons, Sym::Star, self.bar.star.centered(k, k), if self.marked() { th.accent } else { th.text3 });
        }
        p.fill(Rect::new(f.x + 6, f.b() - 3, (f.w - 12) * self.arrivo / 100, 2), th.accent);
    }

    /// Telefono a tasti: un numero d'inchiostro sui primi 9 collegamenti, bottoni e campi che si vedono (come
    /// le pagine WAP numerate); il tasto con quel numero li preme.
    fn draw_nums(&mut self, p: &mut Painter, r: Rect, th: &Theme) {
        self.nums.clear();
        let z = self.zoom_f();
        let Some(it) = self.b.page().filter(|_| self.tasti) else { return };
        for t in it.targets().into_iter().take(9) {
            self.nums.push(((t.x + t.w / 2.0) as f64, (t.y + t.h / 2.0) as f64));
            let k = th.fs_small + 4;
            let c = Rect::new((r.x + rnd(t.x * z) - k / 2).max(r.x + 1), r.y + rnd(t.y * z) - k / 3, k, k);
            p.rrect(c, k / 2, th.accent);
            p.text_center(c, th.fs_small - 1, &format!("{}", self.nums.len()), 0xFFFF_FFFF, Weight::Bold);
        }
    }

    fn draw_page(&mut self, p: &mut Painter, r: Rect, th: &Theme) {
        let z = self.zoom_f();
        let d = p.dev(r);
        let scroll = self.b.scroll();
        // Finché la pagina nuova non ha niente da mostrare resta quella di prima, come in ogni browser.
        let Some(it) = self.b.page().filter(|it| it.host.show.drawn.is_some()) else {
            return if self.shot.w > 0 { p.image(&self.shot, r, 0) } else { p.fill(r, th.window) };
        };
        let page = &it.host.show.page;
        let sig = (self.gen, scroll.to_bits(), d.w, d.h);
        let film = core::mem::take(&mut self.film);
        if sig != self.sig || film {
            // Solo un fotogramma nuovo: il resto della pagina è già lì.
            let draw = if sig == self.sig { Pages::films } else { Pages::page };
            self.sig = sig;
            if (self.shot.w, self.shot.h) != (d.w, d.h) {
                self.shot = Bitmap::new(d.w, d.h, 0);
            }
            let zd = z * d.w as f32 / r.w.max(1) as f32;
            draw(&mut self.pages, &mut RgbSurface::new(&mut self.shot.px, d.w, d.h), page, Some(&it.host.show.images), GRect::new(0, 0, d.w, d.h), &self.b.view(), zd);
        }
        p.image(&self.shot, r, 0);
        ui::scrollbar(p, r, rnd(page.height * z), r.h, rnd(scroll * z), th);
        // Trova: le occorrenze in sabbia, quella scelta in terracotta.
        let Some(f) = &self.find else { return };
        for (i, h) in f.hits.iter().enumerate() {
            let hr = Rect::new(r.x + rnd(h[0] * z), r.y + rnd((h[1] - scroll) * z), rnd(h[2] * z).max(2), rnd(h[3] * z));
            p.fill(hr.intersect(&r), if i == f.hit { 0x99DE_7B63 } else { 0x80EF_CE8C });
        }
    }

    fn draw_home(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, tight: bool) {
        let th = cx.th;
        p.fill(r, th.window);
        let sites = self.sites();
        if sites.is_empty() {
            let y = r.y + r.h / 2 - th.fs * 3;
            p.center_ex(Rect::new(r.x, y, r.w, th.fs_title * 3 / 2), th.fs_title, "Nuova scheda", th.text, Face::Title, Weight::Regular);
            let l = th.fs * 3 / 2;
            p.text_center(Rect::new(r.x, y + th.fs_title * 2, r.w, l), th.fs, "Scrivi un indirizzo o delle parole da cercare.", th.text2, Weight::Regular);
            p.text_center(Rect::new(r.x, y + th.fs_title * 2 + l, r.w, l), th.fs, "I siti più visitati e i segnalibri compaiono qui.", th.text3, Weight::Regular);
            return;
        }
        let w = (r.w - 32).min(760);
        let x0 = r.cx() - w / 2;
        let cols = if w < 520 { 2 } else { 3 };
        let (gap, h) = (12, if tight { 72 } else { 104 });
        let tw = (w - gap * (cols - 1)) / cols;
        let y0 = r.y + if tight { 12 } else { 32 };
        let n = sites.len().min(12) as i32;
        (self.view_r, self.total) = (Rect::new(r.x, y0, r.w, r.b() - y0), (n + cols - 1) / cols * (h + gap));
        let old = p.clip_to(r);
        for (i, (u, t, _)) in sites.into_iter().take(12).enumerate() {
            let c = Rect::new(x0 + i as i32 % cols * (tw + gap), y0 + i as i32 / cols * (h + gap) - self.top, tw, h);
            let focused = self.kb == Some(i);
            // Tessera piena di colore, fisso per sito: grande iniziale, nome in basso.
            let site = host(&u);
            let (ch, bg, fg) = site_tile(site);
            p.rrect(c, 14, bg);
            if focused {
                p.stroke(c.inset(-2), 16, 2, th.accent);
            }
            let mw = c.w - 28;
            let ty = c.b() - 12 - th.fs * 5 / 4 - th.fs_small * 5 / 4;
            // Iniziale grande sopra il nome, mai addosso: si stringe sulle tessere basse.
            let sz = (h * 2 / 5).min(ty - c.y - 10);
            p.text_raw(c.x + 14, c.y + 6, sz, &ch, fg, Face::Ui, Weight::Bold);
            p.fit_raw(c.x + 14, ty, th.fs, &t, fg, mw, Face::Ui, Weight::Bold);
            p.fit_raw(c.x + 14, ty + th.fs * 5 / 4, th.fs_small, site, fade(fg, 190), mw, Face::Ui, Weight::Regular);
            self.cells.push((c, u));
        }
        p.restore(old);
    }

    /// Pannello laterale: due linguette (Segnalibri, Cronologia), poi le righe con la tessera del
    /// sito; un clic apre la riga nella pagina accanto.
    fn draw_side(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, tag: char) {
        let th = cx.th;
        self.side_r[0] = r;
        p.fill(r, th.window);
        let r = ui::isola(p, r, th);
        let seg = Rect::new(r.x + 10, r.y + 10, r.w - 20, 28);
        let ora = ['*', '~', 'v'].iter().position(|&t| t == tag).unwrap_or(0);
        self.side_r[1..].copy_from_slice(&ui::segmenti_segni(p, Some(cx.icons), seg, &[(Sym::Star, "Segnalibri"), (Sym::Clock, "Cronologia"), (Sym::Download, "Scaricati")], ora, th));
        let all = match tag { '~' => &self.visits, 'v' => &self.got, _ => &self.marks };
        let rows: Vec<Row> = all.iter().rev().cloned().collect();
        if rows.is_empty() {
            let none = match tag { '~' => "Nessuna pagina visitata", 'v' => "Nessun file scaricato", _ => "Nessun segnalibro" };
            p.text_center(Rect::new(r.x, seg.b() + 10, r.w, 52), th.fs_small, tr(none), th.text3, Weight::Regular);
        }
        let (top, rh) = (seg.b() + 8, gruppo::alta(th));
        (self.view_r, self.total) = (Rect::new(r.x, top, r.w, r.b() - top - 6), rows.len() as i32 * rh);
        let old = p.clip_to(self.view_r);
        for (i, row) in rows.into_iter().enumerate() {
            let rr = Rect::new(r.x + 5, top + i as i32 * rh - self.top, r.w - 10, rh);
            let sito = host(&row.url);
            // Un file, non un sito: la tessera col segno di Download.
            let v = if tag == 'v' {
                Riga::new(row.name(), format!("{} · {sito}", crate::fs::human_size(row.n as u64))).segno(Segno::Tessera(Sym::Download, th.accent))
            } else {
                Riga::new(row.name(), sito).segno(sigla(sito))
            };
            gruppo::riga(p, cx.icons, rr, &v.vera().scelta(row.url == self.url()), th);
            // Un file scaricato si apre dalla cartella Download, non dalla rete.
            self.cells.push((rr, if tag == 'v' { format!("file:{}", row.title) } else { row.url }));
        }
        p.restore(old);
    }

    fn draw_list(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, tag: char, tight: bool, focus: bool) {
        let th = cx.th;
        p.fill(r, th.window);
        let w = (r.w - 32).min(760);
        let x0 = r.cx() - w / 2;
        let (y, fh) = (r.y + if tight { 8 } else { 20 }, if tight { 28 } else { 32 });
        let fw = (w / 2).min(260);
        let title = if tag == '~' { "Cronologia" } else { "Segnalibri" };
        p.title_fit(x0, y + (fh - th.fs_title * 5 / 4) / 2, th.fs_title, title, th.text, w - fw - 12);
        ui::search_field(p, cx.icons, Rect::new(x0 + w - fw, y, fw, fh), &self.filter, focus && !self.bar.on, "Cerca", "", cx.mouse, th);
        let q = self.filter.text.to_lowercase();
        let all = if tag == '~' { &self.visits } else { &self.marks };
        let list: Vec<Row> = all.iter().rev().filter(|r| r.url.to_lowercase().contains(&q) || r.title.to_lowercase().contains(&q)).cloned().collect();
        let rh = gruppo::alta(th);
        let top = y + fh + if tight { 8 } else { 16 };
        (self.view_r, self.total) = (Rect::new(r.x, top, r.w, r.b() - top), list.len() as i32 * rh);
        let old = p.clip_to(self.view_r);
        if list.is_empty() {
            let none = if !q.is_empty() {
                "Nessun risultato"
            } else if tag == '~' {
                "Nessuna pagina visitata"
            } else {
                "Nessun segnalibro"
            };
            p.text_center(Rect::new(r.x, top, r.w, rh), th.fs, none, th.text3, Weight::Regular);
        }
        gruppo::riquadro(p, x0, top - self.top, w, list.len() as i32, rh, th);
        for (i, row) in list.into_iter().enumerate() {
            let rr = Rect::new(x0, top + i as i32 * rh - self.top, w, rh);
            if rr.b() > top && rr.y < r.b() {
                let v = Riga::new(row.name(), display_url(&row.url)).segno(sigla(host(&row.url))).vera().scelta(self.kb == Some(i));
                gruppo::riga(p, cx.icons, rr, &if tag == '~' { v.fine(Fine::Dato(date_str(row.min, cx.now_min).into())) } else { v }, th);
            }
            self.cells.push((rr, row.url));
        }
        p.restore(old);
        ui::scrollbar(p, self.view_r, self.total, self.view_r.h, self.top, th);
    }

    fn bar_key(&mut self, k: Key, m: Mods) -> bool {
        let b = &mut self.bar;
        match k {
            Key::Enter => {
                let t = String::from(b.text.text.trim());
                if !t.is_empty() {
                    self.go(&t);
                }
            }
            Key::Esc => {
                b.on = false;
                b.sugg.clear();
            }
            _ => {
                let prima = b.text.text.len();
                if !b.text.key(k, m) {
                    return false;
                }
                if prima != b.text.text.len() || matches!(k, Key::Char(_)) && !m.ctrl {
                    self.suggest();
                }
            }
        }
        true
    }

    /// Indietro, Avanti e Ricarica: i verbi dell'intestazione, anche nei menu.
    fn nav(&self) -> Vec<MenuItem> {
        let t = self.b.tab();
        vec![
            MenuItem::new("Indietro", "Alt ←", BACK).sym(Sym::Back).enabled(t.can_back()),
            MenuItem::new("Avanti", "Alt →", FWD).sym(Sym::Forward).enabled(t.can_forward()),
            match self.wait() {
                Some(_) => MenuItem::new("Interrompi", "Esc", STOP).sym(Sym::Close),
                None => MenuItem::new("Ricarica", "Ctrl R", RELOAD).sym(Sym::Rotate).enabled(self.view() == View::Page),
            },
        ]
    }

    fn mark_item(&self) -> MenuItem {
        let label = if self.marked() { "Togli dai segnalibri" } else { "Aggiungi ai segnalibri" };
        MenuItem::new(label, "Ctrl D", MARK).sym(Sym::Star).enabled(self.view() == View::Page)
    }

    fn zoom_items(&self) -> Vec<MenuItem> {
        vec![
            MenuItem::new("Zoom avanti", "Ctrl +", ZIN).sym(Sym::Plus).enabled(self.zoom + 1 < ZOOMS.len()),
            MenuItem::new("Zoom indietro", "Ctrl -", ZOUT).sym(Sym::Minus).enabled(self.zoom > 0),
            MenuItem::new("Grandezza normale", "Ctrl 0", Z100).enabled(self.zoom != NORMAL),
        ]
    }

    fn installa_item(&self) -> MenuItem {
        MenuItem::new("Installa come app", "", INSTALLA_SITO).sym(Sym::Download).enabled(self.view() == View::Page && crate::sito::indirizzo(self.url()))
    }

    /// «Installa come app»: il pacchetto del sito va in Scaricati e si apre la sua scheda di installazione.
    fn installa_sito(&mut self, cx: &mut Ctx) {
        match crate::sito::pacco(self.url()) {
            Ok(b) => {
                let sito = crate::sito::host(self.url()).trim_start_matches("www.");
                let dir = cx.fs.downloads;
                let nome = cx.fs.free_name(dir, &format!("{sito}.hpk"));
                let len = b.len() as u64;
                let f = cx.fs.add(dir, &nome, Kind::Office(b), len, cx.now_min);
                cx.reqs.push(Req::Open(f));
            }
            Err(e) => cx.reqs.push(Req::Eco(tr(e).into())),
        }
    }

    fn find_copy(&self) -> [MenuItem; 2] {
        let page = self.view() == View::Page;
        [
            MenuItem::new("Trova nella pagina…", "Ctrl F", FIND).sym(Sym::Search).enabled(page),
            MenuItem::new("Copia l'indirizzo della pagina", "", COPY).sym(Sym::Copy).enabled(page),
        ]
    }

    /// Tasti: la pagina li sente per prima (tranne quelli delle schede nuove), poi quelli di GNOME Web, la barra,
    /// Trova o le caselle.
    fn key_in(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        // In un sito installato niente schede, segnalibri o pannelli.
        let cmd = shortcut(k, m).filter(|&c| self.sito.is_none() || !matches!(c, TAB | PRIVATE | MARK | SHOW_MARKS | SHOW_HIST | SIDE));
        if k == Key::Esc && core::mem::take(&mut self.shield.open) {
            return true;
        }
        // Esc ferma quello che arriva; se la pagina c'è già lo sente anche lei
        if k == Key::Esc && !self.bar.on && self.find.is_none() && self.wait().is_some() {
            let going = self.b.tab().going().is_some();
            self.b.stop();
            if going {
                return true;
            }
        }
        if self.view() == View::Page && !self.bar.on && self.find.is_none() && !matches!(cmd, Some(TAB | PRIVATE)) {
            // Telefono a tasti: 1-9 premono quello che ha quel numero.
            if let (true, Key::Char(c @ '1'..='9')) = (self.tasti && !self.b.page().is_some_and(|it| it.writing()), k) {
                if let Some(&(x, y)) = self.nums.get(c as usize - '1' as usize) {
                    self.dai(cx, Act::Down(x, y, 0), Mods::NONE);
                    self.dai(cx, Act::Up(x, y, 0), Mods::NONE);
                }
                return true;
            }
            if self.page_key(cx, k, m) {
                return true;
            }
            // Oltre l'ultimo elemento Tab esce dalla pagina e arriva alla barra.
            if k == Key::Tab && !m.ctrl && !m.alt {
                self.edit();
                return true;
            }
        }
        if let Some(id) = cmd {
            self.menu(cx, id);
            return true;
        }
        if self.toast.is_some() && m.ctrl && matches!(k, Key::Char('z' | 'Z')) {
            self.undo(cx);
            return true;
        }
        if self.bar.on {
            return self.bar_key(k, m);
        }
        if let Some(f) = self.find.as_mut() {
            match k {
                Key::Esc => self.find = None,
                Key::Enter => self.step(!m.shift),
                Key::Char(_) | Key::Backspace | Key::Delete | Key::Left | Key::Right if !m.ctrl || !matches!(k, Key::Char(_)) || k == Key::Char('a') => {
                    let prima = f.text.text.clone();
                    if f.text.key(k, m) && prima != f.text.text {
                        f.hit = 0;
                        self.found();
                        self.reveal();
                    }
                }
                _ => return self.page_key(cx, k, m),
            }
            return true;
        }
        match self.view() {
            View::Page => false,
            v => self.cell_key(cx, k, m, v),
        }
    }

    /// Panoramica ed elenchi: frecce e Invio sulle caselle, Canc toglie la riga; le lettere
    /// filtrano l'elenco o vanno nella barra (Panoramica, come in GNOME Web).
    fn cell_key(&mut self, cx: &mut Ctx, k: Key, m: Mods, v: View) -> bool {
        if matches!(k, Key::Up | Key::Down | Key::Left | Key::Right | Key::Enter) && !m.alt && !m.ctrl {
            let cells: Vec<(usize, Rect)> = self.cells.iter().enumerate().map(|(i, c)| (i, c.0)).collect();
            let Some(hit) = ui::focus(&mut self.kb, &cells, k, &mut self.top, self.view_r, self.total) else { return false };
            if let Some(u) = hit.map(|i| self.cells[i].1.clone()) {
                self.go(&u);
            }
            return true;
        }
        if let View::List(t) = v {
            if k == Key::Delete && self.kb.is_some() {
                if let Some(u) = self.kb.and_then(|i| self.cells.get(i)).map(|c| c.1.clone()) {
                    self.drop_rows(cx, t, Some(&u));
                }
                return true;
            }
            if k == Key::Esc && !self.filter.text.is_empty() {
                self.filter.set("");
                return true;
            }
            let used = self.filter.key(k, m);
            if used {
                (self.kb, self.top) = (None, 0);
            }
            return used;
        }
        if matches!(k, Key::Char(_)) && !m.ctrl && !m.alt {
            self.edit();
            return self.bar_key(k, m);
        }
        false
    }
}

/// I modificatori come li vuole il motore.
fn insieme(m: Mods) -> Insieme {
    Insieme { shift: m.shift, ctrl: m.ctrl, alt: m.alt, meta: m.sup }
}

/// Il nome di un tasto in `KeyboardEvent.key`.
fn nome(k: Key) -> String {
    match k {
        Key::Char(c) => return c.into(),
        Key::F(n) => return format!("F{n}"),
        Key::Enter => "Enter",
        Key::Esc => "Escape",
        Key::Tab => "Tab",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        Key::Up => "ArrowUp",
        Key::Down => "ArrowDown",
        Key::Left => "ArrowLeft",
        Key::Right => "ArrowRight",
        Key::Home => "Home",
        Key::End => "End",
        Key::PgUp => "PageUp",
        Key::PgDn => "PageDown",
        Key::Print => "PrintScreen",
        Key::Menu => "ContextMenu",
        Key::Suono(_) => "MediaPlayPause",
    }
    .into()
}

/// Il tipo di un file da mandare, dal nome.
fn tipo(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "txt" | "md" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Tasti di GNOME Web (developer.gnome.org/hig/reference/keyboard.html) e la voce che fanno.
fn shortcut(k: Key, m: Mods) -> Option<u16> {
    if m.sup {
        return None;
    }
    let c = |ch: char| matches!(k, Key::Char(x) if x.to_ascii_lowercase() == ch);
    Some(match k {
        Key::Left if m.alt => BACK,
        Key::Right if m.alt => FWD,
        Key::Home if m.alt => GO_HOME,
        Key::F(5) => RELOAD,
        Key::F(6) => ADDR,
        Key::F(3) if m.shift => PREV,
        Key::F(3) => NEXT,
        _ if m.ctrl && m.alt && c('d') => SHOW_MARKS,
        _ if m.ctrl && m.alt && c('r') => READER,
        _ if m.ctrl && m.shift && c('n') => PRIVATE,
        _ if m.alt && !m.ctrl && c('d') => ADDR,
        _ if !m.ctrl || m.alt => return None,
        Key::Char('+' | '=') => ZIN,
        Key::Char('-') => ZOUT,
        Key::Char('0') => Z100,
        _ if c('r') => RELOAD,
        _ if c('l') => ADDR,
        _ if c('t') => TAB,
        _ if c('f') => FIND,
        _ if c('g') && m.shift => PREV,
        _ if c('g') => NEXT,
        _ if c('d') => MARK,
        _ if c('h') => SHOW_HIST,
        _ if c('b') => SIDE,
        _ => return None,
    })
}

impl App for Web {
    fn kind(&self) -> AppKind {
        self.sito.as_ref().map_or(AppKind::Browser, |s| AppKind::Pkg(s.n))
    }

    fn restore(&mut self, saved: &str) {
        let mut u = saved.trim();
        if let Some(rest) = u.strip_prefix(PRIV) {
            let i = self.b.active;
            self.b.tabs[i].private = true;
            u = rest.trim();
        }
        if u.is_empty() {
            return;
        }
        self.bar.on = false;
        match interpret_input(u) {
            // La pagina si carica quando il foglio si vede.
            Input::Url(u) if !u.as_string().starts_with("about:") => {
                self.b.lay(u);
                self.visto = false;
                self.moved();
            }
            _ => self.go(u),
        }
    }

    fn go(&mut self, to: &str) {
        self.restore(to);
    }

    fn keep(&self) -> Option<String> {
        // Un sito installato riparte sempre dal suo inizio.
        let u = self.chiesto();
        (self.sito.is_none() && u != HOME && !u.contains(char::is_control) && !self.b.tab().private).then(|| u.into())
    }

    fn title(&self, _fs: &Fs) -> String {
        if let Some(s) = &self.sito {
            return crate::pacchetti::nome(s.n).into();
        }
        if self.chiesto() != self.url() {
            return host(self.chiesto()).into();
        }
        match self.view() {
            View::Home => "Nuova scheda".into(),
            View::List('~') => "Cronologia".into(),
            View::List(_) => "Segnalibri".into(),
            View::Page => match self.b.tab().current().map_or("", |e| e.title.trim()) {
                "" => host(self.url()).into(),
                t => clean(t),
            },
        }
    }

    fn size(&self) -> (i32, i32) {
        (960, 660)
    }

    fn min_size(&self) -> (i32, i32) {
        (480, 300)
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        self.sync(cx);
        self.tasti = cx.forma == crate::config::Forma::Tastierino;
        let th = cx.th;
        let tight = r.h < 360 || r.w < 560;
        self.bar.focus = focus;
        let inhead = core::mem::take(&mut self.bar.head).w > 0;
        let riga = !inhead && self.sito.is_none();
        let bh = if !riga && self.find.is_none() { 0 } else if tight { 38 } else { 48 };
        let mut body = Rect::new(r.x, r.y + bh, r.w, r.h - bh);
        if let Some(f) = self.find.as_mut() {
            let fh = bh - 14;
            let row = Rect::new(r.x, body.y, r.w, fh + 10);
            p.fill(row, th.toolbar);
            p.fill(Rect::new(r.x, row.b() - 1, r.w, 1), th.sep);
            let b = self.bar.r;
            let sr = Rect::new(b.x, row.y + 5, (b.w - 3 * (fh + 6)).min(360), fh);
            ui::search_field(p, cx.icons, sr, &f.text, focus && !self.bar.on, "Trova nella pagina", "", cx.mouse, th);
            f.r[0] = sr;
            for (i, s) in [Sym::Up, Sym::Down, Sym::Close].into_iter().enumerate() {
                f.r[i + 1] = Rect::new(sr.r() + 6 + i as i32 * (fh + 6), sr.y, fh, fh);
                ui::icon_button(p, cx.icons, f.r[i + 1], s, false, th);
            }
            body = Rect::new(r.x, row.b(), r.w, r.b() - row.b());
        }
        body = self.draw_keys(p, body, th, cx.now_ms);
        self.cells.clear();
        self.side_r = [Rect::default(); 4];
        if let Some(t) = self.side.filter(|_| self.view() == View::Page && body.w >= 640) {
            let pw = (body.w / 3).clamp(260, 340);
            self.draw_side(cx, p, Rect::new(body.x, body.y, pw, body.h), t);
            body = Rect::new(body.x + pw, body.y, body.w - pw, body.h);
        }
        // La pagina sa quanto è grande la finestra anche prima di arrivare.
        (self.page_r, self.fs) = (body, th.fs);
        let z = self.zoom_f();
        self.b.viewport = (body.w as f32 / z, body.h as f32 / z);
        match self.view() {
            View::Page => {
                self.draw_page(p, body, th);
                self.draw_nums(p, body, th);
            }
            View::Home => self.draw_home(cx, p, body, tight),
            View::List(t) => self.draw_list(cx, p, body, t, tight, focus),
        }
        if riga {
            let row = Rect::new(r.x, r.y, r.w, bh);
            p.fill(row, th.toolbar);
            p.fill(Rect::new(r.x, row.b() - 1, r.w, 1), th.sep);
            self.draw_row(cx, p, row.inset_xy(8, 0), focus);
        }
        // Niente riga in fondo: il collegamento sotto il puntatore, il caricamento o il conto di
        // Trova in un cartellino sull'angolo della pagina, solo quando servono.
        if !self.stat.is_empty() && (self.hover.is_some() || self.find.is_some() || self.wait().is_some()) {
            let fs = th.fs_small;
            let w = (p.text_w(fs, &self.stat) + 20).min(body.w / 2);
            let c = Rect::new(body.x + 8, body.b() - fs * 2 - 8, w, fs * 2);
            p.rrect(c, c.h / 2, th.text);
            p.text_fit(c.x + 10, c.y + (c.h - fs * 5 / 4) / 2, fs, &self.stat, th.window, w - 20, Weight::Regular);
        }
        if let Some(t) = &self.toast {
            self.toast_r = ui::biglietto(p, body, t.0, true, th);
        }
        self.draw_shield(cx, p, th);
        self.visto = true;
        self.restat();
    }

    fn campi(&mut self) -> Vec<&mut TextField> {
        if self.shield.open {
            return Vec::new();
        }
        [&mut self.bar.text, &mut self.filter].into_iter().chain(self.find.as_mut().map(|f| &mut f.text)).collect()
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, m: Mods) {
        if self.shield.open {
            let hit = self.shield.rows.iter().position(|r| r.contains(x, y));
            if let (true, Some(i)) = (self.shield.r.contains(x, y), hit) {
                self.menu(cx, [BLOCK, SCRIPTS, COOKIES][i]);
                return;
            }
            let inside = self.shield.r.contains(x, y);
            self.shield.open = inside;
            if inside || !self.shield.lock.contains(x, y) {
                return;
            }
            return;
        }
        if self.shield.lock.contains(x, y) {
            self.shield.open = true;
            return;
        }
        if let Some(k) = self.side_r[1..].iter().position(|c| c.contains(x, y)) {
            (self.side, self.top) = (Some(['*', '~', 'v'][k]), 0);
            return;
        }
        if self.toast.is_some() && self.toast_r.contains(x, y) {
            return self.undo(cx);
        }
        if let Some(i) = self.keys.r.iter().position(|r| r.contains(x, y)) {
            return self.copy_key(cx, i);
        }
        if let Some(k) = self.bar.nav.iter().position(|n| n.contains(x, y)) {
            return self.menu(cx, [BACK, FWD, if self.wait().is_some() { STOP } else { RELOAD }][k]);
        }
        if self.bar.star.contains(x, y) {
            return self.toggle_mark(cx);
        }
        if self.bar.r.contains(x, y) {
            if !self.bar.on {
                self.edit();
            }
            return;
        }
        let open = |w: &mut Web, cx: &mut Ctx, u: String| if m.ctrl { cx.reqs.push(Req::Tab(AppKind::Browser, u)) } else { w.go(&u) };
        if let Some(i) = self.find.as_ref().and_then(|f| f.r.iter().position(|r| r.contains(x, y))) {
            self.bar.on = false;
            match i {
                1 => self.step(false),
                2 => self.step(true),
                3 => self.find = None,
                _ => {}
            }
            return;
        }
        self.bar.on = false;
        if let Some(u) = self.cells.iter().find(|c| c.0.contains(x, y) && self.view_r.contains(x, y)).map(|c| c.1.clone()) {
            if let Some(name) = u.strip_prefix("file:") {
                if let Some(f) = cx.fs.lookup(cx.fs.downloads, name) {
                    cx.reqs.push(Req::Open(f));
                }
                return;
            }
            return open(self, cx, u);
        }
        if self.on_page(x, y) {
            let (px, py) = self.at_page(x, y);
            self.premuto = true;
            self.dai(cx, Act::Down(px, py, 0), m);
        }
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if self.premuto {
            let (px, py) = self.at_page(x, y);
            self.dai(cx, Act::Move(px, py), Mods::NONE);
        }
    }

    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if core::mem::take(&mut self.premuto) {
            let ((px, py), m) = (self.at_page(x, y), self.b.page().map(|it| it.host.hand.mods).unwrap_or_default());
            self.b.input(Act::Up(px, py, 0), m);
            self.servi(cx);
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        let on = self.on_page(x, y);
        if on {
            let (px, py) = self.at_page(x, y);
            self.b.input(Act::Move(px, py), Insieme::default());
        } else if self.sopra {
            self.b.input(Act::Leave, Insieme::default());
        }
        self.sopra = on;
        let it = self.b.page().filter(|_| on);
        let (l, shape) = it.map_or((None, 0), |it| (it.link_at(None), it.shape()));
        if l != self.hover {
            self.hover = l;
            self.restat();
        }
        match shape {
            1 => Cursor::Hand,
            2 => Cursor::Text,
            _ if self.bar.r.contains(x, y) && !self.bar.star.contains(x, y) => Cursor::Text,
            _ => Cursor::Arrow,
        }
    }

    fn wheel(&mut self, cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.on_page(x, y) {
            let ((px, py), prima) = (self.at_page(x, y), self.b.scroll());
            self.dai(cx, Act::Wheel(px, py, 0.0, -d as f64 * SCATTO), Mods::NONE);
            if self.b.scroll() != prima {
                self.slim = d < 0;
            }
        } else {
            self.top = (self.top - d * 40).clamp(0, (self.total - self.view_r.h).max(0));
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let used = self.key_in(cx, k, m);
        self.restat();
        used
    }

    fn background(&mut self, bg: bool) {
        self.bg.0 = bg;
        self.b.hidden = bg;
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if !core::mem::replace(&mut self.siti, true) {
            let siti = match &self.sito {
                Some(s) => cx.siti.dentro(&format!("app.{}", crate::pacchetti::app(s.n).map_or_else(String::new, |a| a.id))),
                None => cx.siti.clone(),
            };
            (self.client.cookies, self.b.storage) = (Some(siti.jar()), siti);
        }
        // Cambiata la preferenza di rete: le connessioni tenute aperte sono su schede scelte prima.
        let via = crate::vie::get(crate::vie::BROWSER);
        if self.via != via {
            self.via = via;
            self.client.close_idle();
        }
        let mut redraw = self.save_downloads(cx) | self.sync(cx);
        let ora = match motore() {
            Some(m) => (m.ora)(),
            None => cx.now_ms as f64 + *self.zero.get_or_insert(super::passwords::unix(cx.time) as f64 * 1000.0 - cx.now_ms as f64),
        };
        // La pagina fa un passo: rete, script, animazioni, filmati. Se dorme aspetta che la si guardi.
        if !self.b.idle() || self.view() == View::Page && !(self.b.asleep() && (self.bg.0 || !self.visto)) {
            let quale = |w: &Web| w.b.page().map(|it| it.host.page);
            let prima = (quale(self), String::from(self.url()));
            if self.b.tick(&mut self.client, ora) {
                // Se è nuovo solo un fotogramma di un filmato, il resto è già disegnato.
                self.film = true;
                if !self.b.page().is_some_and(|it| it.host.show.films) {
                    self.gen += 1;
                    self.found();
                }
                redraw = true;
            }
            if self.pages.more() && !self.bg.0 {
                (self.film, redraw) = (true, true);
            }
            if quale(self) != prima.0 {
                self.moved();
            } else if self.url() != prima.1 {
                (self.slim, self.hover, self.pick) = (false, None, None);
            }
            let a = self.arrivato();
            redraw |= core::mem::replace(&mut self.arrivo, a) != a;
            self.servi(cx);
            self.restat();
        }
        redraw |= self.keys_look(cx.now_ms);
        let dt = cx.now_ms.wrapping_sub(self.giro).min(200);
        self.giro = cx.now_ms;
        // Il suono lo fa il sistema, anche a finestra ridotta, e le immagini vanno al tempo della scheda.
        let suona = match self.b.suona() {
            Some(v) => {
                if self.nastro.0 != v.src {
                    self.nastro = (v.src.clone(), Nastro::default());
                }
                if let Stato::Qui(ms) = self.nastro.1.passo(v.audio.as_mut(), v.pos, true, dt, |s| s.and_then(voce_di)) {
                    v.segui(ms);
                    self.nastro.1.a(v.pos);
                }
                true
            }
            None => {
                self.nastro = Default::default();
                false
            }
        };
        // Schede che dormono: posate da 10 minuti liberano la pagina (se non si sente); tornando davanti si riaprono.
        if self.bg.0 && !suona {
            let t = *self.bg.1.get_or_insert(cx.now_ms);
            if cx.now_ms.wrapping_sub(t) > NAP_MS && self.b.nap() {
                self.shot = Default::default();
            }
        } else {
            self.bg.1 = None;
        }
        if let Some((s, t)) = &self.keys.clip {
            if cx.now_ms.wrapping_sub(*t) > 90_000 {
                if cx.clip == s {
                    cx.clip.clear();
                }
                self.keys.clip = None;
            }
        }
        if self.toast.as_ref().is_some_and(|t| cx.now_ms.wrapping_sub(t.3) >= 8000) {
            self.toast = None;
            redraw = true;
        }
        redraw
    }

    fn chiede(&mut self) -> Option<Chiede> {
        self.voci.take()
    }

    fn typing(&self) -> bool {
        self.bar.on || self.find.is_some() || self.view() != View::Page || self.b.page().is_some_and(|it| it.writing())
    }

    fn claims(&self, k: Key, m: Mods) -> bool {
        !m.sup
            && (m.ctrl && !matches!(k, Key::Char('n' | 'w' | 'q' | 's' | 'N' | 'W' | 'Q' | 'S') | Key::Tab | Key::PgUp | Key::PgDn)
                || m.alt && matches!(k, Key::Left | Key::Right | Key::Home | Key::Char('d' | 'D'))
                || matches!(k, Key::F(3 | 5 | 6)))
    }


    fn head(&self) -> Vec<MenuItem> {
        self.nav()
    }

    fn has_toolbar(&self) -> bool {
        self.sito.is_none()
    }

    fn tile(&self) -> Option<(String, u32, u32)> {
        let u = self.url();
        (self.view() == View::Page && !u.starts_with("about:")).then(|| site_tile(host(u)))
    }

    fn head_tool(&self) -> bool {
        self.sito.is_none()
    }

    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        self.bar.head = r;
        if self.head_slim() {
            // Striscia: tessera e sito al centro, piccoli; un clic riapre la barra.
            let th = self.hth(cx);
            let site = String::from(host(self.url()));
            let (ch, bg, fg) = site_tile(&site);
            let fs = th.fs_small;
            let w = p.text_w(fs, &site);
            let k = fs + 2;
            let x = r.cx() - (w + k + 6) / 2;
            let g = Rect::new(x, r.y + (r.h - k) / 2, k, k);
            p.rrect(g, 4, bg);
            p.text_center(g, k * 3 / 5, &ch, fg, Weight::Bold);
            p.text(g.r() + 6, r.y + (r.h - fs * 5 / 4) / 2, fs, &site, th.text2);
            (self.bar.r, self.bar.nav, self.shield.lock, self.bar.star) = (Rect::default(), [Rect::default(); 3], Rect::default(), Rect::default());
            return;
        }
        self.draw_pill(cx, p, r, self.bar.focus);
    }

    fn head_slim(&self) -> bool {
        self.slim && self.view() == View::Page && !self.bar.on && self.find.is_none() && !self.shield.open
    }

    fn head_color(&self) -> Option<u32> {
        self.b.tab().current().and_then(|e| e.theme).filter(|_| self.view() == View::Page)
    }

    fn lead_w(&self) -> i32 {
        if self.tasti || self.sito.is_some() { 0 } else { 64 }
    }

    fn toolbar_lead(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        self.draw_nav(cx, p, r);
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        if self.head_slim() {
            self.slim = false;
            return true;
        }
        let hit = self.bar.r.contains(x, y) || self.bar.nav.iter().any(|n| n.contains(x, y));
        if hit {
            self.down(cx, x, y, 1, Mods::default());
        }
        hit
    }

    fn anchor(&self) -> Option<(i32, i32)> {
        let r = self.kb.and_then(|i| self.cells.get(i)).map_or(self.page_r, |c| c.0);
        Some((r.x + 16, r.y + r.h.min(40) - 4))
    }

    fn context(&mut self, cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        (self.bar.on, self.shield.open) = (false, false);
        let mut on = self.cells.iter().find(|c| c.0.contains(x, y)).map(|c| c.1.clone());
        self.figura.clear();
        if self.on_page(x, y) {
            // Anche il tasto destro è prima della pagina: se ha un menu suo, il nostro non si apre.
            let (px, py) = self.at_page(x, y);
            let suo = self.dai(cx, Act::Down(px, py, 2), Mods::NONE);
            self.dai(cx, Act::Up(px, py, 2), Mods::NONE);
            let it = self.b.page_mut().filter(|_| !suo)?;
            if it.writing() {
                return Some(vec![
                    MenuItem::new("Taglia", "Ctrl X", TAGLIA).sym(Sym::Cut),
                    MenuItem::new("Copia", "Ctrl C", COPIA).sym(Sym::Copy),
                    MenuItem::new("Incolla", "Ctrl V", INCOLLA).sym(Sym::Paste).enabled(!cx.clip.is_empty()),
                    MenuItem::sep(),
                    MenuItem::new("Seleziona tutto", "Ctrl A", TUTTO),
                ]);
            }
            on = it.link_at(None);
            let h = &it.host;
            let img = h.hand.over().into_iter().find(|n| h.is_html(*n, "img")).and_then(|n| h.picture(n));
            self.figura = img.unwrap_or_default();
        }
        let figura = (!self.figura.is_empty()).then(|| MenuItem::new("Scarica l'immagine", "", FIGURA).sym(Sym::Download));
        if let Some(u) = on {
            let rete = u.starts_with("http");
            self.target = u;
            let mut v = vec![
                MenuItem::new("Apri il collegamento", "", LINK),
                MenuItem::new("Apri in una nuova scheda", "Ctrl clic", LINK_TAB).sym(Sym::Tabs),
                MenuItem::new("Copia l'indirizzo del collegamento", "", LINK_COPY).sym(Sym::Copy),
            ];
            if self.view() == View::Page {
                v.push(MenuItem::new("Scarica il file del collegamento", "", SALVA).sym(Sym::Download).enabled(rete));
                v.extend(figura);
                return Some(v);
            }
            if let View::List(t) = self.view() {
                v.push(MenuItem::sep());
                v.push(MenuItem::new(if t == '~' { "Togli dalla cronologia" } else { "Togli dai segnalibri" }, "Canc", DROP).sym(Sym::Trash));
            }
            return Some(v);
        }
        let mut v = self.nav();
        v.extend([MenuItem::sep(), self.mark_item()]);
        v.extend(self.find_copy());
        v.extend(figura);
        if self.sito.is_none() {
            v.extend([MenuItem::sep(), self.installa_item()]);
        }
        Some(v)
    }

    /// Sotto la barra: segnalibri con la stella, visite con l'orologio.
    fn suggeriti(&self) -> Option<Suggeriti> {
        let voci = self.bar.sugg.iter().map(|(u, t, stella)| Suggerito { prima: Prima::Segno(if *stella { Sym::Star } else { Sym::Clock }), testo: t.clone(), coda: display_url(u).into() }).collect();
        self.bar.on.then_some(Suggeriti { sotto: self.bar.r, id: SUGG, primo: false, voci })
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        if self.sito.is_some() {
            let mut page = self.nav();
            page.push(MenuItem::new("Pagina iniziale", "Alt Home", GO_HOME).sym(Sym::Home));
            page.extend(self.find_copy());
            page.push(MenuItem::new("Apri nel Browser", "", NEL_BROWSER).sym(Sym::Tabs));
            return vec![("Pagina", page), ("Vista", self.zoom_items())];
        }
        let mut marks = vec![self.mark_item(), MenuItem::new("Mostra i segnalibri", "Ctrl Alt D", SHOW_MARKS)];
        let mut hist: Vec<MenuItem> = self.nav().into_iter().take(2).collect();
        hist.push(MenuItem::new("Mostra la cronologia", "Ctrl H", SHOW_HIST).sym(Sym::Clock));
        let mut side = MenuItem::new("Pannello laterale", "Ctrl B", SIDE).sym(Sym::Columns);
        side.checked = self.side.is_some();
        hist.push(side);
        hist.push(MenuItem::new("Scaricati", "", GOT).sym(Sym::Download));
        hist.push(MenuItem::new("Cancella la cronologia", "", CLEAR).sym(Sym::Trash).enabled(!self.visits.is_empty()));
        // In fondo i segnalibri e le pagine recenti, come in Falkon.
        for (v, rows, id) in [(&mut marks, &self.marks, MARK0), (&mut hist, &self.visits, RECENT0)] {
            if !rows.is_empty() {
                v.push(MenuItem::sep());
            }
            v.extend(rows.iter().rev().take(8).enumerate().map(|(k, r)| MenuItem::new(r.name(), "", id + k as u16)));
        }
        let mut page = vec![
            MenuItem::new("Nuova scheda", "Ctrl T", TAB).sym(Sym::Tabs),
            MenuItem::new("Nuova scheda privata", "Ctrl Maiusc N", PRIVATE).sym(Sym::Lock),
            MenuItem::new("Pagina iniziale", "Alt Home", GO_HOME).sym(Sym::Home),
        ];
        page.extend(self.find_copy());
        page.push(self.installa_item());
        let mut vista = self.zoom_items();
        vista.push(MenuItem::sep());
        vista.push(MenuItem::new("Modo Lettura", "Ctrl Alt R", READER).on(self.b.tab().reader.is_some()).enabled(self.view() == View::Page));
        vec![
            ("Pagina", page),
            ("Vista", vista),
            (
                "Protezione",
                vec![
                    MenuItem::new("Blocca pubblicità e traccianti", "", BLOCK).sym(Sym::Lock).on(self.b.blocker.is_some()),
                    MenuItem::new("Esegui gli script delle pagine", "", SCRIPTS).on(self.b.scripts),
                    MenuItem::new("Cancella i cookie", "", COOKIES).sym(Sym::Trash).enabled(self.client.cookies.is_some()),
                    MenuItem::sep(),
                    MenuItem::new(&format!("{} {}", self.b.blocker.as_ref().map_or(0, |b| b.blocked), say("richieste bloccate", "requests blocked")), "", 0).enabled(false),
                ],
            ),
            ("Segnalibri", marks),
            ("Cronologia", hist),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        let page = self.view() == View::Page;
        let pick = |rows: &[Row], base: u16| rows.iter().rev().nth(id.wrapping_sub(base) as usize).map(|r| r.url.clone());
        match id {
            INSTALLA_SITO => self.installa_sito(cx),
            NEL_BROWSER => cx.reqs.push(Req::To(AppKind::Browser, self.url().into())),
            GO_HOME if self.sito.is_some() => {
                let u = self.sito.as_ref().map_or_else(String::new, |s| s.avvio.clone());
                self.go(&u);
            }
            BACK | FWD => {
                if if id == BACK { self.b.back(&mut self.client) } else { self.b.forward(&mut self.client) } {
                    // non è un'altra visita
                    self.vista = self.b.tab().current().map(|e| (e.url.clone(), e.title.clone())).unwrap_or_default();
                    self.bar.on = false;
                    self.moved();
                }
            }
            TAGLIA | COPIA | INCOLLA | TUTTO => {
                let t = cx.clip.clone();
                let a = match id {
                    TAGLIA => Act::Cut,
                    COPIA => Act::Copy,
                    INCOLLA => Act::Paste(&t),
                    _ => Act::Key("a"),
                };
                self.dai(cx, a, Mods { ctrl: id == TUTTO, ..Mods::NONE });
            }
            SALVA | FIGURA => {
                let u = core::mem::take(if id == SALVA { &mut self.target } else { &mut self.figura });
                if let Some(it) = self.b.page_mut() {
                    it.host.go = Some(Go::Save(u, String::new()));
                }
            }
            PICK.. => self.pick_done(cx, (id - PICK) as usize),
            SUGG.. => {
                if let Some(s) = self.bar.sugg.get((id - SUGG) as usize).map(|s| s.0.clone()) {
                    self.go(&s);
                }
            }
            RELOAD if page => self.b.reload(&mut self.client),
            STOP => self.b.stop(),
            GO_HOME => self.go(HOME),
            TAB => cx.reqs.push(Req::Tab(AppKind::Browser, String::new())),
            PRIVATE => cx.reqs.push(Req::Tab(AppKind::Browser, format!("{PRIV} "))),
            READER if page => {
                self.b.toggle_reader();
                self.gen += 1;
            }
            SCRIPTS => self.b.scripts = !self.b.scripts,
            // anche memoria locale, cache e service worker dei siti
            COOKIES => self.b.storage.clear("*"),
            BLOCK => {
                self.b.blocker = if self.b.blocker.is_some() { None } else { Some(web::adblock::Blocker::with_defaults()) };
            }
            ADDR => self.edit(),
            FIND if page => {
                self.bar.on = false;
                self.find.get_or_insert_with(Find::default);
            }
            NEXT | PREV => self.step(id == NEXT),
            COPY if page => *cx.clip = self.url().into(),
            ZIN => self.zoom = (self.zoom + 1).min(ZOOMS.len() - 1),
            ZOUT => self.zoom = self.zoom.saturating_sub(1),
            Z100 => self.zoom = NORMAL,
            MARK => self.toggle_mark(cx),
            SHOW_MARKS => self.go(MARKS),
            SHOW_HIST => self.go(HIST),
            SIDE => self.side = if self.side.is_some() { None } else { Some('*') },
            GOT => (self.side, self.top) = (Some('v'), 0),
            CLEAR => self.drop_rows(cx, '~', None),
            LINK => {
                let u = core::mem::take(&mut self.target);
                self.go(&u);
            }
            LINK_TAB => cx.reqs.push(Req::Tab(AppKind::Browser, core::mem::take(&mut self.target))),
            LINK_COPY => *cx.clip = core::mem::take(&mut self.target),
            DROP => {
                if let View::List(t) = self.view() {
                    let u = core::mem::take(&mut self.target);
                    self.drop_rows(cx, t, Some(&u));
                }
            }
            MARK0..=1459 => {
                if let Some(u) = pick(&self.marks, MARK0) {
                    self.go(&u);
                }
            }
            RECENT0..=1479 => {
                if let Some(u) = pick(&self.visits, RECENT0) {
                    self.go(&u);
                }
            }
            _ => {}
        }
        self.restat();
    }
}
