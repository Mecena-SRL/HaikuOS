//! Il browser senza interfaccia grafica: schede, cronologia, segnalibri, barra degli indirizzi, e le regole della rete
//! (contenuto misto, altri siti, cookie, blocco di pubblicità e traccianti, service worker).
//!
//! Ogni pagina aperta è un [`Interp`] col suo documento vivo. Chi ospita il browser chiama [`Browser::tick`] a ogni giro,
//! gli porta mouse e tastiera con [`Browser::input`] e disegna [`Browser::layout`]. Il trasporto è un [`Connector`]
//! (TCP e TLS del sistema). Gli indirizzi senza schema si aprono in https; http resta possibile ma la barra dice «non
//! sicuro»; un certificato sbagliato ferma la pagina, senza scorciatoie.
//!
//! Niente aspetta la rete: una richiesta è un [`Trip`] che passa dal service worker della pagina, se c'è, e poi dal
//! [`Client`]; la risposta torna a chi l'ha fatta ([`Who`]) in uno dei giri dopo. Chi cambia pagina continua a usare quella
//! di prima finché la nuova non arriva.

use crate::adblock::{site_of, Blocker, Kind as Sort, Verdict};
use crate::charset;
use crate::client::With;
use crate::dom::{Document, NodeData, NodeId};
use crate::host::input::{Act, Mods};
use crate::host::media::can_play;
use crate::host::Seen;
use crate::host::net::{rank, Answer, Fetch};
use crate::host::turn::BUDGET;
use crate::host::window::Go;
use crate::http::{Client, Connector, Headers, HttpError, Request, Response, MAX_REDIRECTS};
use crate::js::Interp;
use crate::layout::{Page, TextMeasure, View};
use crate::mem::Free;
use crate::net::{Context, HttpCache, Jar};
use crate::storage::{new_shared, secure_origin, Manifest, Shared, Storage};
use crate::sw::Workers;
use crate::url::Url;
use crate::video::Player;
use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::{OnceCell, RefCell};
use core::mem::{replace, take};
use core::sync::atomic::Ordering::Relaxed;

pub const MAX_HISTORY: usize = 500;
/// Righe di console tenute, e byte liberi sotto i quali restano vive solo le pagine davanti.
const MAX_CONSOLE: usize = 1000;
const LOW: usize = 48 << 20;
/// Cache della sessione privata.
const PRIVATE_CACHE: usize = 4 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// https con certificato verificato lungo tutta la catena di redirect.
    Secure,
    /// http in chiaro: da segnalare nella barra.
    Insecure,
    /// Si è passati da https a http durante i redirect.
    Downgraded,
    /// Pagina interna (`about:`).
    Internal,
    /// Certificato rifiutato: la pagina non è stata caricata.
    CertificateError,
}

impl Security {
    /// Etichetta breve per la barra degli indirizzi.
    pub fn label(self) -> &'static str {
        match self {
            Security::Secure => "Sicuro",
            Security::Insecure => "Non sicuro",
            Security::Downgraded => "Non sicuro (declassato)",
            Security::Internal => "",
            Security::CertificateError => "Certificato non valido",
        }
    }
    pub fn warn(self) -> bool {
        matches!(self, Security::Insecure | Security::Downgraded | Security::CertificateError)
    }
    /// L'abbiamo scritta noi: niente script, niente rete.
    fn ours(self) -> bool {
        matches!(self, Security::Internal | Security::CertificateError)
    }
}

/// Una pagina della cronologia di una scheda.
pub struct Entry {
    pub url: String,
    pub title: String,
    pub security: Security,
    /// Colore chiesto dal sito per la cornice (`<meta name="theme-color">`).
    pub theme: Option<u32>,
    /// La pagina com'è arrivata, per riaprirla senza rete; `None` = un'immagine o un filmato, da richiedere.
    pub source: Option<String>,
    /// La sorgente è un testo, non una pagina.
    plain: bool,
    pub live: Option<Box<Interp>>,
    /// Il numero della pagina, se lo si sa già (0 = uno nuovo).
    page: u32,
    /// Scorrimento da rimettere, e l'ultimo stato del documento che si è guardato.
    scroll: f32,
    seen: Option<u32>,
}

impl Entry {
    fn new(url: String, source: Option<String>, security: Security) -> Self {
        Self { url, title: String::new(), security, theme: None, source, plain: false, live: None, page: 0, scroll: 0.0, seen: None }
    }
    /// La pagina esce dalla memoria: restano indirizzo, titolo e sorgente.
    fn sleep(&mut self) -> bool {
        self.live.take().map(|it| self.scroll = it.host.show.scroll).is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}

/// Per dove passano le richieste di una scheda: con i cookie e la cache di tutti o della sessione privata, e su quale rete.
#[derive(Clone, Copy, PartialEq)]
pub struct Lane {
    pub private: bool,
    pub route: u32,
}

/// Chi aspetta una risposta.
#[derive(Clone, PartialEq)]
pub enum Who {
    /// Una pagina, e il numero della sua richiesta.
    Page(u32, u32),
    /// Un service worker acceso, e il numero della sua richiesta.
    Worker(u32, u32),
    /// La scheda dove si apre la pagina con questo numero.
    Open(u32),
    /// Chi guarda: è un file da salvare, con questo nome.
    Save(String),
}

/// Una richiesta in viaggio.
pub struct Trip {
    pub who: Who,
    pub f: Fetch,
    /// L'indirizzo di chi la fa; per aprire una pagina, il suo.
    pub from: Url,
    pub lane: Lane,
    /// Il sito il cui service worker può rispondere.
    store: Option<Shared>,
    /// Rimandi già seguiti, e l'altro sito ha già dato il permesso.
    hops: usize,
    allowed: bool,
}
impl Trip {
    pub fn new(who: Who, f: Fetch, from: Url, lane: Lane) -> Self {
        Self { who, f, from, lane, store: None, hops: 0, allowed: false }
    }
    /// La richiesta di una pagina.
    fn of(it: &Interp, lane: Lane, f: Fetch) -> Option<Self> {
        let h = &it.host;
        let ruled = h.ruled && !f.headers.iter().any(|h| h.0 == "x-hk-bypass");
        Some(Self { store: h.store.clone().filter(|_| ruled), ..Self::new(Who::Page(h.page, f.id), f, Url::parse(&h.url).ok()?, lane) })
    }
    /// Il numero della pagina di chi chiede.
    pub fn page(&self) -> u32 {
        if let Who::Page(n, _) | Who::Open(n) = self.who { n } else { 0 }
    }
}

/// Che cosa fare della risposta a una richiesta partita in rete.
enum Ask {
    Open(u32),
    /// Darla a chi l'ha chiesta, dall'origine `here`: se `cors`, solo quello che l'altro sito gli lascia leggere.
    Read { who: Who, here: String, cors: bool, creds: bool, moved: bool, keep: bool },
    /// È il permesso di un altro sito: poi parte la richiesta vera.
    Pass { trip: Box<Trip>, key: String, names: Vec<String> },
}

/// Una pagina chiesta e non ancora arrivata.
struct Coming {
    /// Il numero che avrà.
    page: u32,
    url: String,
    /// Chi ci ha mandati lì.
    from: Option<Url>,
    /// Prende il posto di quella di adesso anche nella cronologia.
    over: bool,
    /// Scorrimento da rimettere.
    scroll: f32,
}

#[derive(Default)]
pub struct Tab {
    pub entries: Vec<Entry>,
    pub index: usize,
    /// Testo nella barra degli indirizzi (modificabile).
    pub address: String,
    pub editing: bool,
    /// Scheda privata: niente cronologia, cookie e cache a parte, cancellati alla chiusura.
    pub private: bool,
    /// Percorso di rete della scheda (0 = diretto, altri = una VPN; vedi `Connector::connect_via`).
    pub route: u32,
    /// Modo Lettura: il testo principale al posto della pagina.
    pub reader: Option<Box<Interp>>,
    /// `sessionStorage` della scheda, per origine.
    session: Vec<(String, Shared)>,
    /// Ora dell'ultimo giro.
    beat: f64,
    coming: Option<Coming>,
}

impl Tab {
    pub fn current(&self) -> Option<&Entry> {
        self.entries.get(self.index)
    }
    pub fn title(&self) -> &str {
        self.current().map_or("Nuova scheda", |e| if e.title.is_empty() { &e.url } else { &e.title })
    }
    pub fn can_back(&self) -> bool {
        self.index > 0 || self.inside(-1)
    }
    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.entries.len() || self.inside(1)
    }
    fn inside(&self, d: i32) -> bool {
        self.current().and_then(|e| e.live.as_ref()).is_some_and(|it| it.host.spot(d).is_some())
    }
    /// L'indirizzo che si sta aprendo: intanto resta la pagina di prima.
    pub fn going(&self) -> Option<&str> {
        self.coming.as_ref().map(|c| c.url.as_str())
    }
    pub fn lane(&self) -> Lane {
        Lane { private: self.private, route: self.route }
    }
    /// Non si va più da nessuna parte: la barra torna all'indirizzo della pagina che c'è.
    fn stay(&mut self) {
        self.coming = None;
        if let (false, Some(e)) = (self.editing, self.entries.get(self.index)) {
            self.address = e.url.clone();
        }
    }
    /// La pagina che si vede.
    pub fn page(&self) -> Option<&Interp> {
        self.reader.as_deref().or_else(|| self.current()?.live.as_deref())
    }
    pub fn page_mut(&mut self) -> Option<&mut Interp> {
        match &mut self.reader {
            Some(r) => Some(r),
            None => self.entries.get_mut(self.index)?.live.as_deref_mut(),
        }
    }
    /// Toglie la pagina che si vede per lavorarci (vero = è il modo Lettura); va rimessa con `put`.
    fn take(&mut self) -> Option<(Box<Interp>, bool)> {
        match self.reader.take() {
            Some(r) => Some((r, true)),
            None => self.entries.get_mut(self.index)?.live.take().map(|it| (it, false)),
        }
    }
    fn put(&mut self, it: Box<Interp>, reader: bool) {
        if reader {
            self.reader = Some(it);
        } else if let Some(e) = self.entries.get_mut(self.index) {
            e.live = Some(it);
        }
    }
}

/// Interpretazione del testo digitato nella barra degli indirizzi.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Url(Url),
    /// Testo che non è un indirizzo: ricerca (se c'è un motore configurato).
    Search(String),
}

pub fn interpret_input(text: &str) -> Input {
    let t = text.trim();
    let scheme = t.split_once(':').is_some_and(|(s, rest)| {
        s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && (matches!(s.to_ascii_lowercase().as_str(), "http" | "https" | "about" | "file" | "data") || rest.starts_with("//"))
    });
    if let (true, Ok(u)) = (scheme, Url::parse(t)) {
        return Input::Url(u);
    }
    let host = !t.contains(char::is_whitespace) && (t.contains('.') || t.starts_with("localhost") || t.starts_with('[')) && !t.starts_with('.');
    // https per primo: mai declassare in silenzio
    match Url::parse(&format!("https://{t}")) {
        Ok(u) if host => Input::Url(u),
        _ => Input::Search(t.into()),
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

const INTERNAL_CSS: &str = "body{font-family:sans-serif;margin:16px;color:#102139;background:#f7efe7}\
h1{font-size:1.4em;color:#de7b63} a{color:#102139} li{margin:4px 0} .warn{border:2px solid #de7b63;padding:8px}";
const READER_CSS: &str = "body{max-width:640px;margin:16px auto;font-size:18px;line-height:1.6;font-family:serif;color:#102139;background:#f7efe7} h1{font-size:1.6em} img{max-width:100%} a{color:#102139} blockquote{margin:12px 24px}";
/// Un'immagine o un filmato da soli.
const SOLO_CSS: &str = "html{height:100%;background:#0e0e0e} body{margin:0;height:100%;display:grid;place-items:center} img,video{max-width:100%;max-height:100vh}";
/// Con gli script accesi `<noscript>` non si mostra (HTML §4.12.2).
const NOSCRIPT_CSS: &str = "noscript{display:none!important}";

#[derive(Debug, Clone)]
pub struct Download {
    pub url: String,
    pub name: String,
    pub ctype: String,
    pub body: Vec<u8>,
}

/// Nome di un file da salvare: quello dato, o l'ultimo pezzo del percorso; senza cartelle né caratteri di controllo.
fn file_name(given: &str, url: &Url) -> String {
    let path = url.path();
    let name = if given.trim().is_empty() { path.as_str() } else { given.trim() };
    let name: String = name.rsplit(['/', '\\']).next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
    if name.is_empty() || name.starts_with('.') { "scaricato".into() } else { name }
}

/// `filename=` di `Content-Disposition` (vince `filename*`, che può avere gli accenti); `None` = non è un allegato.
fn attachment(h: &Headers) -> Option<String> {
    let d = h.get("content-disposition")?;
    let get = |k: &str| d.split(';').skip(1).filter_map(|p| p.split_once('=')).find(|p| p.0.trim().eq_ignore_ascii_case(k)).map(|p| p.1.trim().trim_matches('"'));
    let wide = get("filename*").and_then(|v| v.rsplit('\'').next()).map(|v| String::from_utf8_lossy(&crate::url::percent_decode(v)).into_owned());
    d.trim_start().to_ascii_lowercase().starts_with("attachment").then(|| wide.unwrap_or_else(|| get("filename").unwrap_or("").into()))
}

fn web(u: &Url) -> bool {
    matches!(u.scheme(), "http" | "https")
}
/// L'indirizzo senza il frammento.
fn bare(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}
/// `Referer`: tutto l'indirizzo allo stesso sito, solo l'origine agli altri, niente da https a http.
fn referer(from: &Url, to: &Url) -> Option<String> {
    let mut u = from.clone();
    u.set_fragment(None);
    let same = from.origin() == to.origin();
    (web(from) && (same || from.scheme() != "https" || to.scheme() == "https")).then(|| if same { u.as_string() } else { u.origin() + "/" })
}
/// Che cookie partono: tutti verso lo stesso sito, pochi o nessuno verso un altro. `top` = si sta aprendo una pagina.
fn context(from: Option<&Url>, to: &Url, top: bool) -> Context {
    match from {
        Some(f) if web(f) && site_of(&f.host_str()) != site_of(&to.host_str()) => if top { Context::CrossTopLevel } else { Context::CrossSite },
        _ => Context::SameSite,
    }
}

// ── Leggere le risposte di un altro sito (CORS) ───────────────────────────────────────────────

/// Un'intestazione che ogni sito può mandare agli altri senza chiedere prima.
fn plain(h: &(String, String)) -> bool {
    match h.0.to_ascii_lowercase().as_str() {
        "accept" | "accept-language" | "content-language" | "range" => true,
        // un segno nostro, che non parte
        k if k.starts_with("x-hk-") => true,
        "content-type" => ["application/x-www-form-urlencoded", "multipart/form-data", "text/plain"].contains(&h.1.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str()),
        _ => false,
    }
}
fn listed(h: &Headers, name: &str, v: &str, any: bool) -> bool {
    h.get_all(name).flat_map(|l| l.split(',')).any(|x| x.trim().eq_ignore_ascii_case(v) || any && x.trim() == "*")
}
/// Il sito che risponde permette a `origin` di leggere?
fn allowed(h: &Headers, origin: &str, creds: bool) -> bool {
    let who = h.get("access-control-allow-origin").unwrap_or("").trim();
    if creds { who == origin && h.get("access-control-allow-credentials").is_some_and(|v| v.trim() == "true") } else { who == "*" || who == origin }
}

pub struct Browser {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub bookmarks: Vec<Bookmark>,
    /// Cronologia globale (più recente in fondo): indirizzo e titolo.
    pub history: Vec<(String, String)>,
    pub viewport: (f32, f32),
    /// Modello di URL di ricerca con `%s` (nessuno di default).
    pub search_template: Option<String>,
    /// Blocco di pubblicità e traccianti, applicato prima di ogni richiesta (`None` = spento).
    pub blocker: Option<Blocker>,
    /// Esegue gli script delle pagine.
    pub scripts: bool,
    /// Cookie e cache delle schede private (una sola sessione, cancellata con l'ultima scheda privata).
    pub private_cookies: Option<Jar>,
    private_cache: Option<Rc<RefCell<HttpCache>>>,
    /// Uscita di `console` e errori degli script.
    pub console: Vec<String>,
    /// File arrivati invece di una pagina, o che la pagina vuole salvare: chi usa il Browser li prende e li toglie.
    pub downloads: Vec<Download>,
    /// Indirizzi da aprire in un'altra scheda, o con un altro programma (`mailto:`): anche questi si prendono e tolgono.
    pub wanted: Vec<String>,
    /// Memoria dei siti per origine (localStorage, Cache API, service worker): chi usa il Browser dà la sua, sul disco.
    pub storage: Storage,
    /// Come `storage` ma per le schede private: solo in memoria, si butta con l'ultima scheda privata.
    pub private_storage: Storage,
    /// Rete disponibile (`navigator.onLine`); la rete vera resta quella del connettore.
    pub online: bool,
    /// La finestra non si vede: anche la scheda davanti lavora una volta al secondo, e non si sveglia.
    pub hidden: bool,
    pub fonts: &'static dyn TextMeasure,
    /// Prepara ogni interprete nuovo: numeri a caso, fuso orario, memoria e pila del sistema.
    pub setup: Option<fn(&mut Interp)>,
    /// Il contatore della memoria che `setup` dà alle pagine.
    free: OnceCell<Free>,
    /// Ora dell'ultimo giro, in millisecondi.
    pub now: f64,
    workers: Workers,
    /// Il numero dell'ultima pagina aperta.
    last: u32,
    /// Permessi avuti da altri siti: richiesta e scadenza.
    passes: Vec<(String, f64)>,
    /// Richieste partite, per numero del cliente; risposte arrivate, che vanno portate a chi le aspetta; richieste fatte
    /// chiudendo una pagina.
    asks: Vec<(u32, Ask)>,
    news: Vec<(Who, Result<Answer, String>)>,
    out: Vec<Trip>,
}

impl Browser {
    pub fn new(viewport: (f32, f32), fonts: &'static dyn TextMeasure) -> Self {
        Self {
            tabs: alloc::vec![Tab::default()],
            active: 0,
            bookmarks: Vec::new(),
            history: Vec::new(),
            viewport,
            search_template: None,
            blocker: Some(Blocker::with_defaults()),
            scripts: true,
            private_cookies: None,
            private_cache: None,
            console: Vec::new(),
            downloads: Vec::new(),
            wanted: Vec::new(),
            storage: Storage::default(),
            private_storage: Storage::default(),
            online: true,
            hidden: false,
            fonts,
            setup: None,
            free: OnceCell::new(),
            now: 0.0,
            workers: Workers::default(),
            last: 0,
            passes: Vec::new(),
            asks: Vec::new(),
            news: Vec::new(),
            out: Vec::new(),
        }
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub fn page(&self) -> Option<&Interp> {
        self.tab().page()
    }
    pub fn page_mut(&mut self) -> Option<&mut Interp> {
        self.tabs[self.active].page_mut()
    }
    /// La pagina disposta, da disegnare con `view` e con le immagini di `page`.
    pub fn layout(&self) -> Option<&Page> {
        self.page().map(|it| &it.host.show.page)
    }
    pub fn view(&self) -> View<'_> {
        self.page().map_or(View { scroll: 0.0, inner: &[], height: self.viewport.1, off: false }, |it| it.host.view())
    }
    pub fn scroll(&self) -> f32 {
        self.view().scroll
    }
    /// La pagina davanti sta ancora arrivando.
    pub fn loading(&self) -> bool {
        self.tab().coming.is_some() || self.page().is_some_and(|it| it.host.ready < 3)
    }
    /// Come `loading`, o ha chiesto qualcosa che non è ancora arrivato.
    pub fn busy(&self) -> bool {
        self.loading() || self.page().is_some_and(|it| it.host.load.busy() > 0)
    }

    // ── Memoria dei siti ──────────────────────────────────────────────────────────────────

    /// Il blocco di memoria di un'origine, per tutti o per le schede private; `None` se l'origine è opaca.
    fn store(&self, private: bool, origin: &str) -> Option<Shared> {
        let s = if private { &self.private_storage } else { &self.storage };
        let s = s.get(origin)?;
        s.borrow_mut().online = self.online;
        Some(s)
    }
    fn session(&mut self, i: usize, origin: &str) -> Shared {
        let v = &mut self.tabs[i].session;
        if let Some(s) = v.iter().find(|s| s.0 == origin) {
            return s.1.clone();
        }
        let s = new_shared(origin);
        v.push((origin.into(), s.clone()));
        s
    }
    /// Accende o spegne la rete (`navigator.onLine`, anche delle pagine già aperte).
    pub fn set_online(&mut self, on: bool) {
        self.online = on;
        self.tabs.iter_mut().flat_map(|t| &mut t.entries).filter_map(|e| e.live.as_mut()).for_each(|it| it.set_online(on));
    }
    /// Manifest dell'app della pagina davanti (`<link rel=manifest>`), per offrire «Installa come app».
    pub fn manifest<C: Connector>(&mut self, client: &mut Client<C>) -> Option<Manifest> {
        let h = &self.tab().current()?.live.as_ref()?.host;
        let base = Url::parse(&h.url).ok()?;
        let href = h.doc.find_all("link").into_iter().filter_map(|n| h.doc.element(n)).find(|e| e.attr("rel").is_some_and(|r| r.split_whitespace().any(|r| r.eq_ignore_ascii_case("manifest"))))?.attr("href")?;
        let url = h.resolve(href).filter(|u| u.origin() == base.origin())?;
        // senza credenziali, come vuole lo standard
        let jar = client.cookies.take();
        let r = client.get(&url);
        client.cookies = jar;
        let r = r.ok().filter(|r| (200..300).contains(&r.status))?;
        let mut m = crate::host::storage::parse_manifest(&String::from_utf8_lossy(&r.body), &url)?;
        if m.start_url.is_empty() {
            m.start_url = base.as_string();
        }
        Some(m)
    }

    // ── Schede ────────────────────────────────────────────────────────────────────────────

    pub fn new_tab(&mut self) -> usize {
        self.tabs.push(Tab::default());
        self.active = self.tabs.len() - 1;
        self.active
    }
    /// Apre una scheda privata e la seleziona.
    pub fn new_private_tab(&mut self) -> usize {
        let i = self.new_tab();
        self.tabs[i].private = true;
        i
    }
    pub fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.leave(i);
        self.tabs.remove(i);
        if !self.tabs.iter().any(|t| t.private) {
            (self.private_cookies, self.private_cache, self.private_storage) = (None, None, Storage::default());
            self.workers.forget_private();
        }
        if self.tabs.is_empty() {
            self.tabs.push(Tab::default());
        }
        if self.active >= self.tabs.len() || self.active > i {
            self.active = self.active.saturating_sub(1).min(self.tabs.len() - 1);
        }
    }
    pub fn select_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
        }
    }
    /// Una pagina nuova nella scheda davanti che si carica solo quando la si guarda, come una che dormiva.
    pub fn lay(&mut self, url: Url) {
        self.leave(self.active);
        let t = &mut self.tabs[self.active];
        (t.address, t.editing) = (url.as_string(), false);
        t.entries.truncate(t.index + 1);
        t.entries.push(Entry::new(url.as_string(), None, Security::Internal));
        t.index = t.entries.len() - 1;
    }
    /// Niente in viaggio e nessun worker al lavoro: se non c'è una pagina da guardare, `tick` non serve.
    pub fn idle(&self) -> bool {
        self.asks.is_empty() && self.news.is_empty() && self.out.is_empty() && !self.workers.busy() && self.tabs.iter().all(|t| t.coming.is_none())
    }
    /// Addormenta le schede: via le pagine vive (restano indirizzo, titolo e sorgente). Vero se si è liberato qualcosa;
    /// si riaprono da sole al primo `tick`. Se qualcosa sta arrivando si aspetta.
    pub fn nap(&mut self) -> bool {
        if self.workers.busy() || self.tabs.iter().any(|t| t.coming.is_some()) {
            return false;
        }
        self.workers = Workers::default();
        self.tabs.iter_mut().fold(false, |any, t| {
            t.reader = None;
            t.entries.iter_mut().fold(any, |any, e| e.sleep() | any)
        })
    }
    /// La scheda davanti ha una pagina da mostrare, ma dorme.
    pub fn asleep(&self) -> bool {
        self.tab().current().is_some_and(|e| e.live.is_none())
    }

    // ── Segnalibri ────────────────────────────────────────────────────────────────────────

    /// Aggiunge o toglie la pagina corrente dai segnalibri. Vero se ora è tra i segnalibri.
    pub fn toggle_bookmark(&mut self) -> bool {
        let Some((url, title)) = self.tab().current().map(|e| (e.url.clone(), e.title.clone())) else { return false };
        match self.bookmarks.iter().position(|b| b.url == url) {
            Some(i) => {
                self.bookmarks.remove(i);
                false
            }
            None => {
                self.bookmarks.push(Bookmark { url, title });
                true
            }
        }
    }
    pub fn is_bookmarked(&self) -> bool {
        self.tab().current().is_some_and(|e| self.bookmarks.iter().any(|b| b.url == e.url))
    }

    // ── Rete ──────────────────────────────────────────────────────────────────────────────

    fn jar<C: Connector>(&mut self, client: &Client<C>, lane: Lane) -> Option<Jar> {
        if lane.private { Some(self.private_cookies.get_or_insert_default().clone()) } else { client.cookies.clone() }
    }
    /// Quello che accompagna una richiesta.
    fn with<C: Connector>(&mut self, client: &mut Client<C>, lane: Lane, context: Context) -> With {
        client.free = self.free();
        let cache = if lane.private { Some(self.private_cache.get_or_insert_with(|| Rc::new(RefCell::new(HttpCache::new(PRIVATE_CACHE)))).clone()) } else { client.cache.clone() };
        With { cookies: self.jar(client, lane), cache, context, route: lane.route }
    }
    /// Una richiesta: se la serve un service worker risponde lui, se no la rete.
    fn fetch<C: Connector>(&mut self, client: &mut Client<C>, mut t: Trip) {
        accept(&mut t.f);
        let t = match t.store.clone() {
            Some(s) => self.workers.fetch(&s, t, self.now),
            None => Some(t),
        };
        if let Some(t) = t {
            self.send(client, t);
        }
    }
    /// Una richiesta in rete, se le regole la permettono.
    fn send<C: Connector>(&mut self, client: &mut Client<C>, t: Trip) {
        let who = t.who.clone();
        if let Err(why) = self.leave_for(client, t) {
            self.news.push((who, Err(why.into())));
        }
    }
    fn leave_for<C: Connector>(&mut self, client: &mut Client<C>, mut t: Trip) -> Result<(), &'static str> {
        accept(&mut t.f);
        let Ok(mut url) = Url::parse(&t.f.url) else { return Err("Invalid URL") };
        if let Who::Open(n) = t.who {
            let from = self.tabs.iter().filter_map(|t| t.coming.as_ref()).find(|c| c.page == n).and_then(|c| c.from.clone());
            let with = self.with(client, t.lane, context(from.as_ref(), &url, t.f.method == "GET"));
            let req = Request { method: t.f.method, url, headers: Headers(t.f.headers), body: t.f.body };
            self.asks.push((client.start(req, 0, with), Ask::Open(n)));
            return Ok(());
        }
        if !web(&url) {
            return Err("URL scheme is not supported");
        }
        let (from, rank) = (&t.from, rank(t.f.sort) as u8);
        if from.scheme() == "https" && !secure_origin(&url.origin()) {
            // contenuto misto: immagini e filmati si provano cifrati, il resto non parte
            if !matches!(t.f.sort, Sort::Image | Sort::Media) {
                return Err("Mixed Content");
            }
            url.set_part("protocol", "https");
        }
        if self.blocker.as_mut().is_some_and(|b| matches!(b.check(&url, &from.host_str(), t.f.sort), Verdict::Block(_))) {
            return Err("net::ERR_BLOCKED_BY_CLIENT");
        }
        let here = from.origin();
        let other = url.origin() != here;
        let with = self.with(client, t.lane, context(Some(from), &url, false));
        // Una richiesta fuori dal comune a un altro sito: prima gli si chiede il permesso.
        let mut names: Vec<String> = t.f.headers.iter().filter(|h| !plain(h)).map(|h| h.0.to_ascii_lowercase()).collect();
        let simple = matches!(t.f.method.as_str(), "GET" | "HEAD" | "POST") && names.is_empty();
        if other && t.f.cors && !simple && !t.allowed {
            names.sort();
            let key = format!("{here} {} {} {} {}", t.f.method, bare(&url.as_string()), t.f.creds, names.join(","));
            self.passes.retain(|p| p.1 > self.now);
            if !self.passes.iter().any(|p| p.0 == key) {
                let mut ask = Request { method: "OPTIONS".into(), ..Request::get(url) };
                for (k, v) in [("Accept", "*/*"), ("Origin", &here), ("Access-Control-Request-Method", &t.f.method), ("Access-Control-Request-Headers", &names.join(","))] {
                    if !v.is_empty() {
                        ask.headers.set(k, v);
                    }
                }
                self.asks.push((client.start(ask, rank, With { cookies: None, ..with }), Ask::Pass { trip: Box::new(t), key, names }));
                return Ok(());
            }
        }
        // segno nostro: non fidarti della cache
        let fresh = t.f.headers.iter().any(|h| h.0 == "x-hk-fresh");
        t.f.headers.retain(|h| !h.0.starts_with("x-hk-"));
        let mut req = Request { method: t.f.method, url, headers: Headers(t.f.headers), body: t.f.body };
        if fresh {
            req.headers.set("Cache-Control", "no-cache");
        }
        if other && t.f.cors || !matches!(req.method.as_str(), "GET" | "HEAD") {
            req.headers.set("Origin", &here);
        }
        if let Some(r) = referer(from, &req.url) {
            req.headers.set("Referer", &r);
        }
        let (cors, creds) = (t.f.cors, t.f.creds);
        let with = With { cookies: with.cookies.filter(|_| creds || !other), ..with };
        self.asks.push((client.start(req, rank, with), Ask::Read { who: t.who, here, cors, creds, moved: t.hops > 0, keep: t.f.keep }));
        Ok(())
    }
    /// La rete fa un passo, e le risposte vanno a chi le aspetta. Vero = la pagina davanti è cambiata.
    fn hear<C: Connector>(&mut self, client: &mut Client<C>) -> bool {
        let mut new = false;
        for (id, r) in client.poll() {
            let Some(k) = self.asks.iter().position(|a| a.0 == id) else { continue };
            match self.asks.swap_remove(k).1 {
                Ask::Open(n) => new |= self.landed(n, r),
                Ask::Read { who, here, cors, creds, moved, .. } => {
                    let r = r.map_err(|e| format!("{e:?}")).and_then(|r| read(r, &here, cors, creds, moved));
                    self.news.push((who, r));
                }
                Ask::Pass { mut trip, key, names } => {
                    let h = r.ok().filter(|r| (200..300).contains(&r.status)).map(|r| r.headers).unwrap_or_default();
                    let (here, f) = (trip.from.origin(), &trip.f);
                    trip.allowed = allowed(&h, &here, f.creds)
                        && (matches!(f.method.as_str(), "GET" | "HEAD" | "POST") || listed(&h, "access-control-allow-methods", &f.method, !f.creds))
                        && names.iter().all(|n| listed(&h, "access-control-allow-headers", n, !f.creds && n != "authorization"));
                    if trip.allowed {
                        let secs = h.get("access-control-max-age").and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(5.0);
                        self.passes.push((key, self.now + secs.clamp(0.0, 7200.0) * 1000.0));
                        self.send(client, *trip);
                    } else {
                        self.news.push((trip.who, Err("CORS".into())));
                    }
                }
            }
        }
        self.deal() || new
    }
    /// Porta le risposte a chi le aspetta, finché c'è tempo in questo giro. Le pagine sono tutte nelle loro schede.
    fn deal(&mut self) -> bool {
        let (mut left, mut new, mut wait) = (BUDGET, false, Vec::new());
        for (who, r) in take(&mut self.news) {
            match who {
                _ if left <= 0.0 => wait.push((who, r)),
                Who::Page(p, id) => {
                    let i = self.tabs.iter().position(|t| t.page().is_some_and(|it| it.host.page == p));
                    if let Some(it) = i.and_then(|i| self.tabs[i].page_mut()) {
                        let t = it.clock();
                        it.arrived(id, r);
                        left -= it.clock() - t;
                    } else if self.waits(&who) {
                        // la pagina riposa nella cronologia: la trova quando ci si torna
                        wait.push((who, r));
                    }
                }
                Who::Worker(k, id) => self.workers.arrived(k, id, r),
                Who::Open(n) => new |= self.landed(n, r.and_then(|a| ready(a).ok_or("Invalid URL".into())).map_err(HttpError::Transport)),
                Who::Save(name) => if let Some((a, url)) = r.ok().filter(Answer::ok).and_then(|a| Url::parse(&a.url).ok().map(|u| (a, u))) {
                    self.downloads.push(Download { name: file_name(&name, &url), url: a.url.clone(), ctype: a.header("content-type").to_string(), body: a.body });
                }
            }
        }
        self.news = wait;
        new
    }
    /// Le pagine vive, anche quelle che riposano nella cronologia.
    fn live(&self) -> impl Iterator<Item = &Interp> {
        self.tabs.iter().flat_map(|t| t.entries.iter().filter_map(|e| e.live.as_deref()).chain(t.reader.as_deref()))
    }
    fn waits(&self, who: &Who) -> bool {
        match who {
            Who::Page(p, id) => self.live().any(|it| it.host.page == *p && it.host.load.waits(*id)),
            Who::Worker(k, id) => self.workers.waits(*k, *id),
            Who::Open(n) => self.tabs.iter().any(|t| t.coming.as_ref().is_some_and(|c| c.page == *n)),
            Who::Save(_) => true,
        }
    }
    /// Le richieste che nessuno aspetta più si fermano, tranne quelle che devono arrivare lo stesso.
    fn sweep<C: Connector>(&mut self, client: &mut Client<C>) {
        let mut asks = take(&mut self.asks);
        asks.retain(|(id, a)| {
            let ok = match a {
                Ask::Open(n) => self.waits(&Who::Open(*n)),
                Ask::Read { who, keep, .. } => *keep || self.waits(who),
                Ask::Pass { trip, .. } => trip.f.keep || self.waits(&trip.who),
            };
            if !ok {
                client.cancel(*id);
            }
            ok
        });
        self.asks = asks;
    }

    // ── I service worker ──────────────────────────────────────────────────────────────────

    /// I siti aperti che hanno dei worker, e per dove passano.
    pub(crate) fn sites(&self) -> Vec<(Shared, Lane)> {
        let mut v: Vec<(Shared, Lane)> = Vec::new();
        for t in &self.tabs {
            let Some(s) = t.page().and_then(|it| it.host.store.as_ref()) else { continue };
            if !s.borrow().workers.is_empty() && !v.iter().any(|x| Rc::ptr_eq(&x.0, s)) {
                v.push((s.clone(), t.lane()));
            }
        }
        v
    }
    /// Le pagine aperte di un sito.
    pub(crate) fn pages(&self, store: &Shared) -> Vec<Seen> {
        let mine = |it: &&Interp| it.host.store.as_ref().is_some_and(|s| Rc::ptr_eq(s, store));
        self.tabs.iter().filter_map(|t| t.page()).filter(mine).map(|it| &it.host).map(|h| Seen { id: h.page, url: h.url.clone(), ruled: h.ruled, shown: !h.hidden }).collect()
    }
    /// Una pagina viva è servita da un worker di quel sito?
    pub(crate) fn used(&self, store: &Shared) -> bool {
        self.live().any(|it| it.host.ruled && it.host.store.as_ref().is_some_and(|s| Rc::ptr_eq(s, store)))
    }
    /// I worker fanno un passo: quello che chiedono e che rispondono parte, e la posta arriva alle pagine.
    fn serve<C: Connector>(&mut self, client: &mut Client<C>) {
        let mut w = take(&mut self.workers);
        w.turn(self);
        self.console.append(&mut w.log);
        let (out, done, post) = (take(&mut w.out), take(&mut w.done), take(&mut w.post));
        self.workers = w;
        for l in post {
            for it in self.tabs.iter_mut().flat_map(|t| &mut t.entries).filter_map(|e| e.live.as_deref_mut()).filter(|it| (l.to == 0 || l.to == it.host.page) && it.host.store.as_ref().is_some_and(|s| Rc::ptr_eq(s, &l.store))) {
                it.host.ruled |= l.bytes == b"c" && Url::parse(&it.host.url).is_ok_and(|u| l.store.borrow().worker_for(&u.path()).is_some_and(|w| w.id == l.from));
                it.host.inbox.push((l.from, l.bytes.clone()));
            }
        }
        out.into_iter().for_each(|t| self.send(client, t));
        for (mut t, r) in done {
            let page = matches!(t.who, Who::Open(_));
            match r {
                // lascia fare alla rete
                None => self.send(client, t),
                Some(r) => match r.as_ref().ok().and_then(Answer::next).filter(|u| web(u) && t.hops < MAX_REDIRECTS) {
                    // rimanda altrove: la richiesta ricomincia da lì
                    Some(to) => {
                        t.f.follow(r.map_or(0, |a| a.status), &to);
                        t.hops += 1;
                        if page {
                            (t.store, t.from) = (self.store(t.lane.private, &to.origin()), to);
                        }
                        self.fetch(client, t);
                    }
                    None => {
                        // una pagina ha l'indirizzo chiesto, a meno che la rete non abbia rimandato altrove
                        let r = r.map(|a| Answer { url: if page && !a.moved { t.f.url } else { a.url }, moved: a.moved || t.hops > 0, ..a });
                        self.news.push((t.who, r));
                    }
                },
            }
        }
    }

    // ── Aprire una pagina ─────────────────────────────────────────────────────────────────

    /// Testo digitato nella barra e Invio.
    pub fn submit_address<C: Connector>(&mut self, client: &mut Client<C>) {
        let t = &mut self.tabs[self.active];
        t.editing = false;
        let q = match interpret_input(&t.address) {
            Input::Url(u) => return self.navigate(client, u),
            Input::Search(q) => q,
        };
        let mut words = String::new();
        crate::url::form_urlencode(&mut words, &q);
        match self.search_template.as_ref().filter(|_| !q.is_empty()).map(|t| Url::parse(&t.replace("%s", &words))) {
            Some(Ok(u)) => self.navigate(client, u),
            _ => {
                let html = format!("<title>Indirizzo non valido</title><h1>Indirizzo non valido</h1><p>«{}» non è un indirizzo e non è configurato un motore di ricerca.</p>", escape_html(&q));
                self.enter(self.active, Entry::new("about:invalid".into(), Some(html), Security::Internal), None, false);
            }
        }
    }
    /// Apre un indirizzo nella scheda davanti (nuova voce di cronologia): la pagina di adesso resta finché non arriva.
    pub fn navigate<C: Connector>(&mut self, client: &mut Client<C>, url: Url) {
        self.load(client, self.active, Request::get(url), None, false)
    }
    /// Chiede una pagina per la scheda `i`. `from` = la pagina che ci ha mandati lì; con `over` prende il posto di quella di
    /// adesso.
    fn load<C: Connector>(&mut self, client: &mut Client<C>, i: usize, mut req: Request, from: Option<Url>, over: bool) {
        let url = req.url.clone();
        if self.now == 0.0 {
            self.now = client.now as f64 * 1000.0;
        }
        if !web(&url) {
            // le pagine interne le apre solo chi guarda, non un sito
            let ours = from.as_ref().is_none_or(|f| !web(f));
            let (text, plain) = match url.scheme() {
                "about" if ours || url.path() == "blank" => (self.about_page(&url.path()), false),
                "data" if ours => match crate::url::data(&url.as_string()) {
                    Some((kind, b)) => (charset::text(b, None), !kind.starts_with("text/html")),
                    None => return,
                },
                "about" | "data" | "javascript" => return,
                _ => return self.wanted.push(url.as_string()),
            };
            return self.enter(i, Entry { plain, ..Entry::new(url.as_string(), Some(text), Security::Internal) }, None, over);
        }
        // stessa pagina, un altro punto: niente rete
        if let Some(it) = self.tabs[i].page_mut().filter(|it| !over && req.method == "GET" && url.fragment().is_some() && bare(&it.host.url) == bare(&url.as_string())) {
            return it.go_to(&url.as_string());
        }
        if let Some(f) = &from {
            if let Some(r) = referer(f, &url) {
                req.headers.set("Referer", &r);
            }
            if req.method != "GET" && web(f) {
                req.headers.set("Origin", &f.origin());
            }
        }
        self.last += 1;
        let (page, lane, t) = (self.last, self.tabs[i].lane(), &mut self.tabs[i]);
        if from.is_none() && !t.editing {
            t.address = url.as_string();
        }
        t.coming = Some(Coming { page, url: url.as_string(), from, over, scroll: 0.0 });
        let store = if req.method == "GET" { self.store(lane.private, &url.origin()) } else { None };
        // chi apre una pagina quando nessun'altra è aperta trova già il worker nuovo
        if let Some(s) = store.as_ref().filter(|s| !self.used(s)) {
            self.workers.grow(s, lane, false, self.now);
        }
        let f = Fetch { method: req.method, headers: req.headers.0, body: req.body, ..Fetch::get(&url.as_string(), Sort::Document) };
        self.fetch(client, Trip { store, ..Trip::new(Who::Open(page), f, url, lane) });
    }
    /// La pagina chiesta è arrivata, o non arriverà: prende il posto di quella che c'era. Vero = si vede.
    fn landed(&mut self, page: u32, r: Result<Response, HttpError>) -> bool {
        let Some(i) = self.tabs.iter().position(|t| t.coming.as_ref().is_some_and(|c| c.page == page)) else { return false };
        let Some(c) = self.tabs[i].coming.take() else { return false };
        let name = escape_html(&c.url);
        let got = match r {
            Ok(r) if matches!(r.status, 204 | 205) => None,
            Ok(r) => self.received(r),
            Err(HttpError::Certificate(why)) => {
                let host = Url::parse(&c.url).map_or(String::new(), |u| u.host_str());
                let html = format!("<title>Connessione non sicura</title><h1>Connessione non sicura</h1><div class=warn><p>Il certificato di <b>{}</b> non è valido ({}).</p><p>La pagina non è stata caricata per proteggere i tuoi dati.</p></div>", escape_html(&host), escape_html(&why));
                Some((Entry::new(c.url, Some(html), Security::CertificateError), None))
            }
            Err(e) => {
                // nessun ripiego da sé su http: lo si offre come scelta
                let plain = name.strip_prefix("https").map_or(String::new(), |rest| format!("<p>Puoi provare la versione <a href=\"http{rest}\">non cifrata (http)</a>: chiunque sulla rete potrà leggerla e modificarla.</p>"));
                let html = format!("<title>Errore di caricamento</title><h1>Impossibile caricare la pagina</h1><p><code>{name}</code></p><p>Motivo: {}.</p>{plain}", escape_html(&format!("{e}")));
                Some((Entry::new(c.url, Some(html), Security::Internal), None))
            }
        };
        match got {
            Some((e, body)) => self.enter(i, Entry { page, scroll: c.scroll, ..e }, body, c.over),
            // era un file, o niente: la pagina resta
            None => self.tabs[i].stay(),
        }
        i == self.active
    }
    /// Una risposta diventa una pagina (con i byte di un'immagine o di un filmato), o un file da salvare.
    fn received(&mut self, r: Response) -> Option<(Entry, Option<(String, Vec<u8>)>)> {
        let kind = r.content_type().unwrap_or(if r.body.trim_ascii_start().starts_with(b"<") { "text/html" } else { "text/plain" }).split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let file = attachment(&r.headers);
        let html = kind == "text/html" || kind == "application/xhtml+xml";
        let text = html || kind.starts_with("text/") || ["json", "xml", "javascript", "yaml"].iter().any(|t| kind.ends_with(t) && !kind.starts_with("image/"));
        let film = kind.starts_with("image/") || !can_play(&kind).is_empty();
        if file.is_some() || !text && !film {
            if (200..300).contains(&r.status) {
                self.downloads.push(Download { name: file_name(&file.unwrap_or_default(), &r.url), url: r.url.as_string(), ctype: kind, body: r.body });
            }
            return None;
        }
        let security = if r.downgraded { Security::Downgraded } else if r.secure { Security::Secure } else { Security::Insecure };
        let url = r.url.as_string();
        if !text {
            return Some((Entry::new(url, None, security), Some((kind, r.body))));
        }
        let set = r.charset().or_else(|| charset::sniff(&r.body).map(String::from));
        Some((Entry { plain: !html, ..Entry::new(url, Some(charset::text(r.body, set.as_deref())), security) }, None))
    }
    /// Memoria che c'è adesso, secondo chi ospita il Browser.
    fn free(&self) -> Free {
        *self.free.get_or_init(|| self.blank().limit().free)
    }
    pub(crate) fn blank(&self) -> Box<Interp> {
        let mut it = Box::new(Interp::new());
        if let Some(f) = self.setup {
            f(&mut it);
        }
        it.set_clock(self.now);
        it
    }
    /// Apre una voce: documento, fogli nostri, memoria del sito. `at` = il suo posto nella cronologia della scheda.
    fn open(&mut self, i: usize, at: usize, e: &Entry, body: Option<(String, Vec<u8>)>) -> Box<Interp> {
        let mut it = self.blank();
        let h = &mut it.host;
        self.last += (e.page == 0) as u32;
        (h.page, h.show.fonts, h.viewport, h.hidden, h.before) = (if e.page > 0 { e.page } else { self.last }, self.fonts, self.viewport, self.hidden || i != self.active, at);
        h.mute = !self.scripts || e.security.ours();
        let css = &mut h.show.extra;
        if e.security.ours() {
            css.push(INTERNAL_CSS.into());
        } else if let Ok(u) = Url::parse(&e.url) {
            css.extend(self.blocker.as_ref().map(|b| b.cosmetic_css(&u.host_str())).filter(|c| !c.is_empty()).map(|c| c.into()));
            if self.scripts {
                css.push(NOSCRIPT_CSS.into());
            }
            h.store = self.store(self.tabs[i].private, &u.origin());
            h.session = Some(self.session(i, &u.origin()));
            h.ruled = h.store.as_ref().is_some_and(|s| s.borrow().worker_for(&u.path()).is_some());
        }
        let text = match (&e.source, body) {
            (Some(s), _) => Cow::from(s),
            (None, Some((kind, b))) => {
                let tag = if kind.starts_with("image/") { "img" } else { "video controls autoplay" };
                h.show.extra.push(SOLO_CSS.into());
                let title = escape_html(&Url::parse(&e.url).map_or(String::new(), |u| file_name("", &u)));
                Cow::from(format!("<!doctype html><title>{title}</title><{tag} src=\"{}\">", it.keep_blob(&Url::parse(&e.url).map_or("null".into(), |u| u.origin()), &kind, b)))
            }
            _ => Cow::from(""),
        };
        let doc = if e.plain {
            let mut d = crate::html::parse("<pre style=\"white-space:pre-wrap\">");
            let (at, t) = (d.find("pre").unwrap_or(Document::ROOT), d.create(NodeData::Text(text.into())));
            d.append(at, t);
            d
        } else {
            crate::html::parse_within(&text, !it.host.mute, it.limit().free)
        };
        it.open_page(doc, &e.url);
        it.host.online = self.online;
        it
    }
    /// Mostra una pagina nuova nella scheda `i`; con `over` al posto di quella di adesso.
    fn enter(&mut self, i: usize, mut e: Entry, body: Option<(String, Vec<u8>)>, over: bool) {
        self.leave(i);
        if i == self.active {
            self.console.clear();
        }
        let t = &self.tabs[i];
        let over = over && !t.entries.is_empty();
        let at = if over || t.entries.is_empty() { t.index } else { t.index + 1 };
        // una pagina nostra si apre al primo giro: la scheda nuova può averla già disegnata chi ospita il Browser
        let mut it = (!e.security.ours()).then(|| self.open(i, at, &e, body));
        e.title = match (&it, &e.source) {
            (Some(it), _) => it.host.doc.title(),
            (None, Some(s)) if !e.plain => crate::html::parse(s).title(),
            _ => None,
        }
        .unwrap_or_default();
        if !e.security.ours() && !self.tabs[i].private {
            self.remember(&e.url, &e.title);
        }
        let t = &mut self.tabs[i];
        (t.index, t.address, t.editing) = (at, e.url.clone(), false);
        if over {
            t.entries[at] = e;
        } else {
            t.entries.truncate(at);
            t.entries.push(e);
        }
        if let Some(it) = &mut it {
            it.host.after = t.entries.len() - 1 - at;
            self.look(i, it);
        }
        self.tabs[i].entries[at].live = it;
        self.trim(i);
    }
    fn remember(&mut self, url: &str, title: &str) {
        self.history.push((url.into(), title.into()));
        let more = self.history.len().saturating_sub(MAX_HISTORY);
        self.history.drain(..more);
    }
    /// Si lascia la pagina della scheda `i`: gli script possono salvare quello che serve.
    fn leave(&mut self, i: usize) {
        let t = &mut self.tabs[i];
        (t.reader, t.coming) = (None, None);
        let lane = t.lane();
        if let Some(it) = t.page_mut() {
            let kept = it.pass(false);
            self.console.append(&mut it.log);
            let last = it.host.load.last();
            self.out.extend(last.into_iter().filter_map(|f| Trip::of(it, lane, f)));
            if !kept {
                let at = t.index;
                t.entries[at].sleep();
            }
        }
    }
    /// Restano vive le pagine vicine nella cronologia; con poca memoria solo quelle che si vedono.
    fn trim(&mut self, i: usize) {
        let low = self.tabs[i].page().is_some_and(|it| it.free.load(Relaxed) < LOW);
        for (k, t) in self.tabs.iter_mut().enumerate() {
            let at = t.index;
            let far = t.entries.iter_mut().enumerate().filter(|(j, _)| j.abs_diff(at) > if low { 0 } else { 2 } || low && k != i && k != self.active);
            for (_, e) in far {
                e.sleep();
            }
        }
    }
    /// La scheda torna su una voce: se era rimasta viva lo viene a sapere, se no si riapre com'era arrivata.
    fn wake<C: Connector>(&mut self, client: &mut Client<C>, i: usize) -> bool {
        let t = &mut self.tabs[i];
        let (at, all) = (t.index, t.entries.len());
        let Some(e) = t.entries.get_mut(at) else { return false };
        if let Some(it) = &mut e.live {
            it.host.after = all - 1 - at;
            if it.pass(true) {
                return true;
            }
        }
        e.sleep();
        if let Some(source) = e.source.take() {
            let e = Entry { source: Some(source), title: e.title.clone(), theme: e.theme, scroll: e.scroll, plain: e.plain, ..Entry::new(e.url.clone(), None, e.security) };
            let mut it = self.open(i, at, &e, None);
            it.host.after = all - 1 - at;
            self.tabs[i].entries[at] = Entry { live: Some(it), ..e };
        } else if let Ok(u) = Url::parse(&e.url) {
            let y = e.scroll;
            self.load(client, i, Request::get(u), None, true);
            self.back_to(i, y);
        }
        true
    }

    // ── Cronologia della scheda ───────────────────────────────────────────────────────────

    pub fn back<C: Connector>(&mut self, client: &mut Client<C>) -> bool {
        self.step(client, self.active, -1)
    }
    pub fn forward<C: Connector>(&mut self, client: &mut Client<C>) -> bool {
        self.step(client, self.active, 1)
    }
    /// Avanti o indietro di `d` voci: prima quelle dentro la pagina.
    fn step<C: Connector>(&mut self, client: &mut Client<C>, i: usize, d: i32) -> bool {
        let t = &mut self.tabs[i];
        t.reader = None;
        if t.page_mut().is_some_and(|it| it.travel(d)) {
            return true;
        }
        let Some(k) = t.index.checked_add_signed(d as isize).filter(|k| *k < t.entries.len()) else { return false };
        self.leave(i);
        let t = &mut self.tabs[i];
        (t.index, t.address, t.editing) = (k, t.entries[k].url.clone(), false);
        self.wake(client, i);
        self.trim(i);
        true
    }
    /// Richiede la pagina davanti alla rete, e torna allo stesso punto.
    pub fn reload<C: Connector>(&mut self, client: &mut Client<C>) {
        let (i, y) = (self.active, self.scroll());
        let Some(Ok(url)) = self.tabs[i].current().map(|e| Url::parse(&e.url)) else { return };
        let mut req = Request::get(url);
        req.headers.set("Cache-Control", "no-cache");
        self.load(client, i, req, None, true);
        self.back_to(i, y);
    }
    /// La pagina che arriva si apre a quel punto.
    fn back_to(&mut self, i: usize, y: f32) {
        let t = &mut self.tabs[i];
        match &mut t.coming {
            Some(c) => c.scroll = y,
            None => t.entries[t.index].scroll = y,
        }
    }
    /// Il tasto per fermare: la pagina che si stava aprendo non arriva più; se non ce n'era una, quella davanti smette di
    /// aspettare quello che ha chiesto.
    pub fn stop(&mut self) {
        let t = &mut self.tabs[self.active];
        if let Some(c) = &t.coming {
            let name = escape_html(&c.url);
            t.stay();
            // dietro non c'era una pagina: si dice com'è andata, se no quella che dorme si caricherebbe di nuovo
            if let Some(e) = t.entries.get_mut(t.index).filter(|e| e.live.is_none() && e.source.is_none()) {
                e.source = Some(format!("<title>Caricamento interrotto</title><h1>Caricamento interrotto</h1><p><a href=\"{name}\"><code>{name}</code></a></p>"));
            }
            return;
        }
        if let Some(it) = t.page_mut() {
            let p = it.host.page;
            self.news.extend(it.host.load.stop().into_iter().map(|id| (Who::Page(p, id), Err("net::ERR_ABORTED".into()))));
        }
    }
    /// Accende o spegne il modo Lettura; vero se ora è acceso (resta spento se non c'è un testo da leggere).
    pub fn toggle_reader(&mut self) -> bool {
        let t = &mut self.tabs[self.active];
        if t.reader.take().is_some() {
            return false;
        }
        let Some(old) = t.current().and_then(|e| e.live.as_ref()) else { return false };
        let Some(html) = crate::reader::reader_html(&old.host.doc) else { return false };
        let (url, images) = (old.host.url.clone(), old.host.show.images.clone());
        let mut it = self.blank();
        self.last += 1;
        let h = &mut it.host;
        (h.page, h.show.fonts, h.viewport, h.mute, h.show.images) = (self.last, self.fonts, self.viewport, true, images);
        h.show.extra.push(READER_CSS.into());
        let doc = crate::html::parse_within(&html, false, it.limit().free);
        it.open_page(doc, &url);
        self.tabs[self.active].reader = Some(it);
        true
    }

    // ── Il giro ───────────────────────────────────────────────────────────────────────────

    /// Un giro all'ora `now` (millisecondi dal 1970): le risposte arrivate, il lavoro pronto delle pagine e dei worker, le
    /// richieste nuove. Le schede dietro lavorano una volta al secondo, un po' più spesso finché la pagina sta arrivando.
    /// Vero = c'è da ridisegnare.
    pub fn tick<C: Connector>(&mut self, client: &mut Client<C>, now: f64) -> bool {
        self.now = now;
        client.now = (now / 1000.0) as u64;
        let mut new = self.hear(client);
        for i in 0..self.tabs.len() {
            let t = &mut self.tabs[i];
            let pause = if t.page().is_some_and(|it| it.host.ready < 3) { 48.0 } else { 1000.0 };
            if i == self.active && !self.hidden || now - t.beat >= pause {
                t.beat = now;
                new |= self.run(client, i) && i == self.active;
            }
        }
        for t in take(&mut self.out) {
            self.fetch(client, t);
        }
        self.serve(client);
        // quello che si è chiesto adesso parte subito
        new |= self.hear(client);
        self.sweep(client);
        self.storage.tick(now);
        new
    }
    fn run<C: Connector>(&mut self, client: &mut Client<C>, i: usize) -> bool {
        let front = i == self.active && !self.hidden;
        let lane = self.tabs[i].lane();
        let Some((mut it, reader)) = self.tabs[i].take() else { return front && self.tabs[i].coming.is_none() && self.wake(client, i) };
        it.set_hidden(!front);
        it.host.viewport = self.viewport;
        for (id, m) in take(&mut it.host.inbox) {
            it.letter(id, m);
        }
        let own = Url::parse(&it.host.url).ok().zip(self.jar(client, lane));
        // i cookie che gli script hanno scritto, prima che parta una richiesta
        let bake = |it: &mut Interp| if let Some((u, jar)) = &own {
            for c in take(&mut it.host.baked) {
                jar.borrow_mut().bake(u, &c, client.now);
            }
            it.host.cookies = jar.borrow().visible(u, client.now);
        };
        bake(&mut it);
        let mut new = it.turn(self.now);
        bake(&mut it);
        // prima le lettere: chi ne manda una e poi chiede si aspetta quest'ordine
        for (id, b) in take(&mut it.host.mail) {
            if let Some(s) = &it.host.store {
                self.workers.letter(s, lane, id, it.host.page, b, self.now);
            }
        }
        while let Some(t) = it.next_fetch().and_then(|f| Trip::of(&it, lane, f)) {
            self.fetch(client, t);
        }
        if !reader {
            new |= self.look(i, &mut it);
        }
        let go = it.host.go.take();
        self.tabs[i].put(it, reader);
        if let Some(go) = go {
            self.follow(client, i, go);
            new = true;
        }
        new
    }
    /// Quello che la scheda mostra della sua pagina: titolo, indirizzo, colore, scorrimento da rimettere, console.
    fn look(&mut self, i: usize, it: &mut Interp) -> bool {
        self.console.append(&mut it.log);
        let mut size = 0;
        let keep = self.console.iter().rev().take(MAX_CONSOLE).take_while(|l| { size += l.len(); size < 1 << 20 }).count();
        self.console.drain(..self.console.len() - keep);
        let t = &mut self.tabs[i];
        let private = t.private;
        // una voce nuova dentro la pagina toglie quelle che c'erano avanti
        t.entries.truncate(t.index + 1 + it.host.after);
        let e = &mut t.entries[t.index];
        if e.scroll > 0.0 && (it.host.max_scroll() >= e.scroll || it.host.ready == 3) {
            it.scroll_to(None, None, Some(take(&mut e.scroll) as f64));
        }
        let moved = e.url != it.host.url;
        if !moved && replace(&mut e.seen, Some(it.host.rev)) == Some(it.host.rev) {
            return false;
        }
        let (title, theme) = (it.host.doc.title().unwrap_or_default(), it.host.doc.theme_color());
        let new = moved || title != e.title || theme != e.theme;
        (e.title, e.theme) = (title, theme);
        if moved {
            e.url = it.host.url.clone();
            if !t.editing {
                t.address = e.url.clone();
            }
        }
        if let (true, false, false) = (new, private, e.security.ours()) {
            let (url, title) = (e.url.clone(), e.title.clone());
            match self.history.last_mut() {
                Some(h) if h.0 == url => h.1 = title,
                _ if moved => self.remember(&url, &title),
                _ => {}
            }
        }
        new
    }
    /// Va dove la pagina ha chiesto.
    fn follow<C: Connector>(&mut self, client: &mut Client<C>, i: usize, go: Go) {
        let Some(from) = self.tabs[i].page().and_then(|it| Url::parse(&it.host.url).ok()) else { return };
        // un `blob:` lo conosce solo la pagina che l'ha fatto: si apre qui
        let made = match &go {
            Go::To(u, _) | Go::Tab(u) if u.starts_with("blob:") => self.tabs[i].page().and_then(|it| it.host.local(u)),
            _ => None,
        };
        if let Some(Ok(a)) = made {
            if let Some((e, body)) = ready(a).and_then(|r| self.received(r)) {
                self.enter(i, e, body, false);
            }
            return;
        }
        match go {
            Go::To(u, over) => if let Ok(u) = Url::parse(&u) { self.load(client, i, Request::get(u), Some(from), over) },
            Go::Form(form, by) => {
                let Some((req, tab)) = self.tabs[i].page().and_then(|it| form_request(it, form, by)) else { return };
                if tab && req.method == "GET" { self.wanted.push(req.url.as_string()) } else { self.load(client, i, req, Some(from), false) }
            }
            Go::Step(d) => {
                self.step(client, i, d);
            }
            Go::Reload if i == self.active => self.reload(client),
            Go::Reload => {}
            Go::Tab(u) => self.wanted.push(u),
            Go::Save(u, name) => {
                let who = Who::Save(name);
                match self.tabs[i].page().and_then(|it| it.host.local(&u)) {
                    Some(r) => self.news.push((who, r)),
                    None => self.send(client, Trip::new(who, Fetch::get(&u, Sort::Other), from, self.tabs[i].lane())),
                }
            }
        }
    }
    /// Fa passare `ms` millisecondi finti, e altro tempo finché la pagina sta arrivando: per le prove e le foto.
    pub fn settle<C: Connector>(&mut self, client: &mut Client<C>, ms: f64) {
        let (end, last) = (self.now + ms, self.now + ms + 60_000.0);
        while self.now < end || (self.busy() || self.workers.busy()) && self.now < last {
            self.tick(client, self.now + 16.0);
        }
    }

    // ── Chi guarda ────────────────────────────────────────────────────────────────────────

    /// Mouse e tastiera alla pagina davanti; vero = è servito a lei.
    pub fn input(&mut self, a: Act, m: Mods) -> bool {
        self.page_mut().is_some_and(|it| it.input(a, m))
    }
    pub fn scroll_by(&mut self, dy: f32) {
        let y = self.scroll() + dy;
        if let Some(it) = self.page_mut() {
            it.scroll_to(None, None, Some(y as f64));
        }
    }
    /// Le voci di un `<select>` (testo, e se si può scegliere) e il numero di quella scelta.
    pub fn menu(&self, n: NodeId) -> (Vec<(String, bool)>, usize) {
        let Some(d) = self.page().map(|it| &it.host.doc) else { return (Vec::new(), 0) };
        let v = d.options(n);
        let on = v.iter().position(|o| d.selected(*o)).unwrap_or(0);
        (v.into_iter().map(|o| (d.text_content(o).split_ascii_whitespace().collect::<Vec<_>>().join(" "), !d.disabled(o))).collect(), on)
    }
    pub fn pick(&mut self, n: NodeId, k: usize) {
        if let Some(it) = self.page_mut() {
            if let Some(o) = it.host.doc.options(n).get(k).copied() {
                it.choose_option(n, o);
            }
        }
    }
    /// Mette dei file (nome, tipo, byte) in un `<input type=file>`.
    pub fn attach(&mut self, n: NodeId, files: Vec<(String, String, Vec<u8>)>) {
        if let Some(it) = self.page_mut() {
            it.take_files(n, files);
        }
    }
    /// Il filmato che si sente nella pagina davanti: il primo col suono, gli altri restano muti.
    pub fn suona(&mut self) -> Option<&mut Player> {
        let h = &mut self.page_mut()?.host;
        // chi aspetta le immagini aspetta anche col suono
        let late = |p: &Player| !h.hidden && (p.resting() || p.seeking());
        h.media.values_mut().filter_map(|m| m.player.as_mut()).find(|p| p.playing && p.sound && p.audio.is_some() && !late(p))
    }

    fn about_page(&self, which: &str) -> String {
        let link = |u: &str, t: &str| format!("<li><a href=\"{}\">{}</a></li>", escape_html(u), escape_html(if t.is_empty() { u } else { t }));
        match which {
            "history" => format!("<title>Cronologia</title><h1>Cronologia</h1><ol>{}</ol>", self.history.iter().rev().take(100).map(|h| link(&h.0, &h.1)).collect::<String>()),
            "blank" => "<title></title>".into(),
            _ => {
                let all: String = self.bookmarks.iter().map(|b| link(&b.url, &b.title)).collect();
                let all = if all.is_empty() { "<li>Nessun segnalibro.</li>" } else { &all };
                format!("<title>Pagina iniziale</title><h1>HaikuOS Web</h1><h2>Segnalibri</h2><ul>{all}</ul><p><a href=\"about:history\">Cronologia</a></p><p><small>Emoji: Twemoji, © Twitter e collaboratori, CC-BY 4.0.</small></p>")
            }
        }
    }
}

/// Cosa si accetta, se chi chiede non lo dice.
fn accept(f: &mut Fetch) {
    if !f.headers.iter().any(|h| h.0.eq_ignore_ascii_case("accept")) {
        f.headers.push(("accept".into(), match f.sort {
            Sort::Document => "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            Sort::Image => "image/webp,image/svg+xml,image/*;q=0.8,*/*;q=0.5",
            Sort::Stylesheet => "text/css,*/*;q=0.1",
            _ => "*/*",
        }.into()));
    }
}
/// Quello che può leggere chi ha chiesto dall'origine `here`: se la risposta è di un altro sito, quello che lui permette.
fn read(mut r: Response, here: &str, cors: bool, creds: bool, moved: bool) -> Result<Answer, String> {
    if cors && r.url.origin() != here {
        if !allowed(&r.headers, here, creds) {
            return Err("CORS".into());
        }
        let shown = take(&mut r.headers);
        let open = |k: &str| ["cache-control", "content-language", "content-length", "content-type", "expires", "last-modified", "pragma"].contains(&k.to_ascii_lowercase().as_str()) || listed(&shown, "access-control-expose-headers", k, !creds);
        r.headers = Headers(shown.0.iter().filter(|h| open(&h.0)).cloned().collect());
    }
    r.headers.0.retain(|h| !h.0.to_ascii_lowercase().starts_with("set-cookie"));
    Ok(Answer { status: r.status, reason: r.reason, url: r.url.as_string(), headers: r.headers.0, body: r.body, moved: moved || r.redirects > 0, kind: String::new() })
}
/// Una risposta che non viene dalla rete.
fn ready(a: Answer) -> Option<Response> {
    let url = Url::parse(&a.url).ok()?;
    Some(Response { status: a.status, reason: a.reason, version: (1, 1), headers: Headers(a.headers), body: a.body, secure: url.scheme() != "http", url, downgraded: false, redirects: 0 })
}
/// La richiesta che manda un modulo (`by` = il bottone premuto); vero = in un'altra scheda.
fn form_request(it: &Interp, form: NodeId, by: Option<NodeId>) -> Option<(Request, bool)> {
    let (h, d) = (&it.host, &it.host.doc);
    let attr = |k: &str| by.and_then(|b| d.element(b)?.attr(&format!("form{k}"))).or_else(|| d.element(form)?.attr(k)).map_or("", |v| v.trim());
    let mut url = h.resolve(if attr("action").is_empty() { &h.url } else { attr("action") })?;
    let tab = attr("target").eq_ignore_ascii_case("_blank");
    let fields = d.entries(form, by);
    let files: usize = fields.iter().filter_map(|f| h.files.get(&f.2)).flatten().map(|f| f.2.len()).sum();
    if d.dry.get() || !d.fits(files * 2) {
        return None;
    }
    let fields: Vec<(String, String, NodeId)> = fields.into_iter().map(|(k, v, n)| (k, v.replace("\r\n", "\n").replace('\n', "\r\n"), n)).collect();
    let mut text = String::new();
    for (k, v, _) in &fields {
        if !text.is_empty() {
            text.push('&');
        }
        crate::url::form_urlencode(&mut text, k);
        text.push('=');
        crate::url::form_urlencode(&mut text, v);
    }
    if !attr("method").eq_ignore_ascii_case("post") {
        url.set_query(Some(&text));
        return Some((Request::get(url), tab));
    }
    let mut r = Request { method: "POST".into(), ..Request::get(url) };
    if !attr("enctype").eq_ignore_ascii_case("multipart/form-data") {
        r.headers.set("Content-Type", "application/x-www-form-urlencoded");
        r.body = text.into_bytes();
        return Some((r, tab));
    }
    // un pezzo per campo, i file col loro nome e i loro byte
    const B: &str = "----HaikuOSconfine7d1f";
    let safe = |s: &str| s.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
    let mut part = |k: &str, file: Option<(&str, &str)>, b: &[u8]| {
        let more = file.map_or(String::new(), |(name, kind)| format!("; filename=\"{}\"\r\nContent-Type: {}", safe(name), if kind.is_empty() { "application/octet-stream" } else { kind }));
        r.body.extend(format!("--{B}\r\nContent-Disposition: form-data; name=\"{}\"{more}\r\n\r\n", safe(k)).bytes());
        r.body.extend_from_slice(b);
        r.body.extend(b"\r\n");
    };
    for (k, v, n) in &fields {
        match (d.element(*n).is_some_and(|e| e.is_html("input") && crate::field::kind(e) == "file"), h.files.get(n)) {
            (true, Some(all)) if !all.is_empty() => all.iter().for_each(|f| part(k, Some((&f.0, &f.1)), &f.2)),
            (true, _) => part(k, Some(("", "")), b""),
            _ => part(k, None, v.as_bytes()),
        }
    }
    r.body.extend(format!("--{B}--\r\n").bytes());
    r.headers.set("Content-Type", &format!("multipart/form-data; boundary={B}"));
    Some((r, tab))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_bar_interpretation() {
        let u = |s: &str| match interpret_input(s) {
            Input::Url(u) => u.to_string(),
            Input::Search(q) => format!("search:{q}"),
        };
        assert_eq!(u("example.org"), "https://example.org/");
        assert_eq!(u("  Example.org/a b "), "search:Example.org/a b");
        assert_eq!(u("example.org/path?q=1"), "https://example.org/path?q=1");
        assert_eq!(u("http://plain.test"), "http://plain.test/");
        assert_eq!(u("about:history"), "about:history");
        assert_eq!(u("localhost:8080"), "https://localhost:8080/");
        assert_eq!(u("rust borrow checker"), "search:rust borrow checker");
        assert_eq!(u("ciao"), "search:ciao");
    }

    #[test]
    fn nomi_dei_file() {
        let u = Url::parse("https://a.test/doc/manuale.pdf?x=1").unwrap();
        assert_eq!(file_name("", &u), "manuale.pdf");
        assert_eq!(file_name("../../etc/passwd", &u), "passwd");
        assert_eq!(file_name(".nascosto", &u), "scaricato");
        let mut h = Headers::default();
        assert_eq!(attachment(&h), None);
        h.set("Content-Disposition", "attachment; filename=\"a.txt\"; filename*=UTF-8''perch%C3%A9.txt");
        assert_eq!(attachment(&h).unwrap(), "perché.txt");
    }
}
