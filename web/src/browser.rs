//! Il browser senza interfaccia grafica: schede, cronologia, segnalibri, barra degli indirizzi, e le regole della rete
//! (contenuto misto, altri siti, cookie, blocco di pubblicità e traccianti, service worker).
//!
//! Ogni pagina aperta è un [`Interp`] col suo documento vivo. Chi ospita il browser chiama [`Browser::tick`] a ogni giro,
//! gli porta mouse e tastiera con [`Browser::input`] e disegna [`Browser::layout`]. Il trasporto è un [`Connector`]
//! (TCP e TLS del sistema). Gli indirizzi senza schema si aprono in https; http resta possibile ma la barra dice «non
//! sicuro»; un certificato sbagliato ferma la pagina, senza scorciatoie.

use crate::adblock::{site_of, Blocker, Kind as Sort, Verdict};
use crate::charset;
use crate::dom::{Document, NodeData, NodeId};
use crate::host::input::{Act, Mods};
use crate::host::media::can_play;
use crate::host::Seen;
use crate::host::net::{Answer, Fetch};
use crate::host::window::Go;
use crate::http::{Client, Connector, Headers, HttpError, Request, Response, MAX_REDIRECTS};
use crate::js::Interp;
use crate::layout::{Page, TextMeasure, View};
use crate::mem::Free;
use crate::net::{Context, HttpCache, Jar};
use crate::storage::{new_shared, secure_origin, Manifest, Shared, Storage, WAITING};
use crate::sw::{Port, Workers};
use crate::url::Url;
use crate::video::Player;
use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::OnceCell;
use core::mem::{replace, swap, take};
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
    /// Scorrimento da rimettere, e l'ultimo stato del documento che si è guardato.
    scroll: f32,
    seen: Option<u32>,
}

impl Entry {
    fn new(url: String, source: Option<String>, security: Security) -> Self {
        Self { url, title: String::new(), security, theme: None, source, plain: false, live: None, scroll: 0.0, seen: None }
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
    /// Dove si sta andando: si parte al giro dopo, così intanto chi mostra la scheda può dirlo.
    go: Option<Go>,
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
    /// L'indirizzo che si sta aprendo da un collegamento (vuoto = un modulo, o di nuovo questa pagina).
    pub fn going(&self) -> Option<&str> {
        self.go.as_ref().map(|g| if let Go::To(u, _) = g { u.as_str() } else { "" })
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
    private_cache: Option<HttpCache>,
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
}

/// La rete come la vedono i service worker.
struct Wire<'a, C: Connector> {
    b: &'a mut Browser,
    client: &'a mut Client<C>,
    /// La pagina che lavora adesso, fuori dalla sua scheda.
    here: Option<(Shared, Seen)>,
}
impl<C: Connector> Port for Wire<'_, C> {
    fn blank(&mut self) -> Box<Interp> {
        self.b.blank()
    }
    fn send(&mut self, from: &Url, f: Fetch) -> Result<Answer, String> {
        self.b.send(self.client, from, f)
    }
    fn now(&self) -> f64 {
        self.b.now
    }
    fn pages(&self, store: &Shared) -> Vec<Seen> {
        let all = self.b.tabs.iter().filter_map(|t| t.page().and_then(seen));
        all.chain(self.here.clone()).filter(|p| Rc::ptr_eq(&p.0, store)).map(|p| p.1).collect()
    }
}
/// Una pagina, per i worker del suo sito.
fn seen(it: &Interp) -> Option<(Shared, Seen)> {
    let h = &it.host;
    Some((h.store.clone()?, Seen { id: h.page, url: h.url.clone(), ruled: h.ruled, shown: !h.hidden }))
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
    pub fn busy(&self) -> bool {
        self.tab().go.is_some() || self.page().is_some_and(|it| it.host.ready < 3 || it.host.load.busy() > 0)
    }

    // ── Memoria dei siti ──────────────────────────────────────────────────────────────────

    /// Il blocco di memoria di un'origine per la scheda `i` (privata o no); `None` se l'origine è opaca.
    fn store(&mut self, i: usize, origin: &str) -> Option<Shared> {
        let s = if self.tabs[i].private { &self.private_storage } else { &self.storage };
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
        let i = self.active;
        let it = self.tabs[i].current()?.live.as_ref()?;
        let (h, here) = (&it.host, seen(it));
        let base = Url::parse(&h.url).ok()?;
        let href = h.doc.find_all("link").into_iter().filter_map(|n| h.doc.element(n)).find(|e| e.attr("rel").is_some_and(|r| r.split_whitespace().any(|r| r.eq_ignore_ascii_case("manifest"))))?.attr("href")?;
        let url = h.resolve(href).filter(|u| u.origin() == base.origin())?;
        // senza credenziali, come vuole lo standard
        let f = Fetch { cors: true, ..Fetch::get(&url.as_string(), Sort::Other) };
        let jar = client.cookies.take();
        let a = self.fetch(client, i, &base, here, f);
        client.cookies = jar;
        let mut m = crate::host::storage::parse_manifest(&a.ok().filter(|a| a.ok())?.text(), &url)?;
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
    /// Addormenta le schede: via le pagine vive (restano indirizzo, titolo e sorgente). Vero se si è liberato qualcosa;
    /// si riaprono da sole al primo `tick`.
    pub fn nap(&mut self) -> bool {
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

    /// Cookie, cache e percorso della scheda `i` si scambiano con quelli di tutti finché lavora lei: si chiama due volte.
    fn lend<C: Connector>(&mut self, client: &mut Client<C>, i: usize) {
        (client.route, client.free) = (self.tabs[i].route, self.free());
        if self.tabs[i].private {
            self.private_cookies.get_or_insert_default();
            self.private_cache.get_or_insert_with(|| HttpCache::new(PRIVATE_CACHE));
            swap(&mut client.cookies, &mut self.private_cookies);
            swap(&mut client.cache, &mut self.private_cache);
        }
    }
    /// Una richiesta della pagina `from`: se la serve un service worker risponde lui, se no la rete.
    fn fetch<C: Connector>(&mut self, client: &mut Client<C>, i: usize, from: &Url, here: Option<(Shared, Seen)>, mut f: Fetch) -> Result<Answer, String> {
        accept(&mut f);
        let mut moved = false;
        if here.as_ref().is_some_and(|h| h.1.ruled) && !f.headers.iter().any(|h| h.0 == "x-hk-bypass") {
            for _ in 0..MAX_REDIRECTS {
                let Some(r) = self.by_worker(client, i, from, here.clone(), &f) else { break };
                let mut a = r?;
                let Some(to) = a.next() else {
                    a.moved |= moved;
                    return Ok(a);
                };
                // il worker rimanda altrove: la richiesta ricomincia da lì
                f.follow(a.status, &to);
                moved = true;
            }
        }
        let mut a = self.send(client, from, f)?;
        a.moved |= moved;
        Ok(a)
    }
    fn by_worker<C: Connector>(&mut self, client: &mut Client<C>, i: usize, page: &Url, here: Option<(Shared, Seen)>, f: &Fetch) -> Option<Result<Answer, String>> {
        let store = self.store(i, &page.origin())?;
        let mut w = take(&mut self.workers);
        let (used, id) = (self.used(&store), here.as_ref().map_or(self.last + 1, |h| h.1.id));
        let mut wire = Wire { b: self, client, here };
        // chi apre una pagina quando nessun'altra è aperta trova già il worker nuovo
        if f.sort == Sort::Document && !used && store.borrow().workers.iter().any(|w| w.state == WAITING) {
            w.turn(&mut wire, &store, false);
        }
        let r = w.fetch(&mut wire, &store, page, id, f);
        self.console.append(&mut w.log);
        self.workers = w;
        r
    }
    /// Una pagina viva è servita da un worker di quell'origine?
    fn used(&self, store: &Shared) -> bool {
        self.tabs.iter().flat_map(|t| &t.entries).filter_map(|e| e.live.as_ref()).any(|it| it.host.ruled && it.host.store.as_ref().is_some_and(|s| Rc::ptr_eq(s, store)))
    }
    /// Una richiesta in rete, se le regole la permettono.
    fn send<C: Connector>(&mut self, client: &mut Client<C>, from: &Url, mut f: Fetch) -> Result<Answer, String> {
        let no = |why: &str| Err(String::from(why));
        accept(&mut f);
        // segni nostri: salta il service worker, non fidarti della cache
        let fresh = f.headers.iter().any(|h| h.0 == "x-hk-fresh");
        f.headers.retain(|h| !h.0.starts_with("x-hk-"));
        let Ok(mut url) = Url::parse(&f.url) else { return no("Invalid URL") };
        if !web(&url) {
            return no("URL scheme is not supported");
        }
        if from.scheme() == "https" && !secure_origin(&url.origin()) {
            // contenuto misto: immagini e filmati si provano cifrati, il resto non parte
            if !matches!(f.sort, Sort::Image | Sort::Media) {
                return no("Mixed Content");
            }
            url.set_part("protocol", "https");
        }
        if self.blocker.as_mut().is_some_and(|b| matches!(b.check(&url, &from.host_str(), f.sort), Verdict::Block(_))) {
            return no("net::ERR_BLOCKED_BY_CLIENT");
        }
        let here = from.origin();
        let (other, simple) = (url.origin() != here, matches!(f.method.as_str(), "GET" | "HEAD" | "POST") && f.headers.iter().all(plain));
        let mut req = Request { method: f.method, url, headers: Headers(f.headers), body: f.body };
        if fresh {
            req.headers.set("Cache-Control", "no-cache");
        }
        if other && f.cors || !matches!(req.method.as_str(), "GET" | "HEAD") {
            req.headers.set("Origin", &here);
        }
        if let Some(r) = referer(from, &req.url) {
            req.headers.set("Referer", &r);
        }
        if other && f.cors && !simple && !self.ask_pass(client, &req, &here, f.creds) {
            return no("CORS");
        }
        client.context = context(Some(from), &req.url, false);
        let jar = if f.creds || !other { None } else { client.cookies.take() };
        let r = client.send(req);
        client.context = Context::SameSite;
        client.cookies = jar.or(client.cookies.take());
        let mut r = r.map_err(|e| format!("{e:?}"))?;
        let other = r.url.origin() != here;
        if other && f.cors {
            if !allowed(&r.headers, &here, f.creds) {
                return no("CORS");
            }
            let shown = take(&mut r.headers);
            let open = |k: &str| ["cache-control", "content-language", "content-length", "content-type", "expires", "last-modified", "pragma"].contains(&k.to_ascii_lowercase().as_str()) || listed(&shown, "access-control-expose-headers", k, !f.creds);
            r.headers = Headers(shown.0.iter().filter(|h| open(&h.0)).cloned().collect());
        }
        r.headers.0.retain(|h| !h.0.to_ascii_lowercase().starts_with("set-cookie"));
        Ok(Answer { status: r.status, reason: r.reason, url: r.url.as_string(), headers: r.headers.0, body: r.body, moved: r.redirects > 0, kind: String::new() })
    }
    /// Una richiesta fuori dal comune a un altro sito: prima gli si chiede il permesso.
    fn ask_pass<C: Connector>(&mut self, client: &mut Client<C>, req: &Request, here: &str, creds: bool) -> bool {
        let mut names: Vec<String> = req.headers.0.iter().filter(|h| !plain(h) && !matches!(h.0.as_str(), "Cache-Control" | "Origin" | "Referer")).map(|h| h.0.to_ascii_lowercase()).collect();
        names.sort();
        let key = format!("{here} {} {} {creds} {}", req.method, bare(&req.url.as_string()), names.join(","));
        self.passes.retain(|p| p.1 > self.now);
        if self.passes.iter().any(|p| p.0 == key) {
            return true;
        }
        let mut ask = Request { method: "OPTIONS".into(), ..Request::get(req.url.clone()) };
        for (k, v) in [("Accept", "*/*"), ("Origin", here), ("Access-Control-Request-Method", &req.method), ("Access-Control-Request-Headers", &names.join(","))] {
            if !v.is_empty() {
                ask.headers.set(k, v);
            }
        }
        let jar = client.cookies.take();
        let r = client.send(ask);
        client.cookies = jar;
        let Some(h) = r.ok().filter(|r| (200..300).contains(&r.status)).map(|r| r.headers) else { return false };
        let ok = allowed(&h, here, creds)
            && (matches!(req.method.as_str(), "GET" | "HEAD" | "POST") || listed(&h, "access-control-allow-methods", &req.method, !creds))
            && names.iter().all(|n| listed(&h, "access-control-allow-headers", n, !creds && n != "authorization"));
        if ok {
            let secs = h.get("access-control-max-age").and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(5.0);
            self.passes.push((key, self.now + secs.clamp(0.0, 7200.0) * 1000.0));
        }
        ok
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
    /// Apre un indirizzo nella scheda davanti (nuova voce di cronologia).
    pub fn navigate<C: Connector>(&mut self, client: &mut Client<C>, url: Url) {
        self.load(client, self.active, Request::get(url), None, false)
    }
    /// Chiede una pagina e la mostra nella scheda `i`. `from` = la pagina che ci ha mandati lì; con `over` prende il
    /// posto di quella di adesso.
    fn load<C: Connector>(&mut self, client: &mut Client<C>, i: usize, mut req: Request, from: Option<Url>, over: bool) {
        let mut url = req.url.clone();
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
        self.lend(client, i);
        let mut kept = None;
        if req.method == "GET" {
            let mut get = Fetch { headers: req.headers.0.clone(), ..Fetch::get("", Sort::Document) };
            get.headers.push(("Accept".into(), "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8".into()));
            for _ in 0..MAX_REDIRECTS {
                get.url = url.as_string();
                kept = self.by_worker(client, i, &url, None, &get);
                let Some(Some(u)) = kept.as_ref().map(|r| r.as_ref().ok()?.next().filter(web)) else { break };
                (req.url, url) = (u.clone(), u);
            }
        }
        let r = match kept {
            Some(Ok(a)) => {
                // l'indirizzo è quello chiesto, a meno che la rete non abbia rimandato altrove
                let to = Url::parse(&a.url).ok().filter(|_| a.moved);
                Ok(ready(a, to.unwrap_or(url.clone())))
            }
            Some(Err(e)) => Err(HttpError::Transport(e)),
            None => {
                client.context = context(from.as_ref(), &url, req.method == "GET");
                let r = client.send(req);
                client.context = Context::SameSite;
                r
            }
        };
        self.lend(client, i);
        let name = escape_html(&url.as_string());
        let (e, body) = match r {
            Ok(r) if matches!(r.status, 204 | 205) => return,
            Ok(r) => match self.received(r) {
                Some(x) => x,
                None => return,
            },
            Err(HttpError::Certificate(why)) => {
                let html = format!("<title>Connessione non sicura</title><h1>Connessione non sicura</h1><div class=warn><p>Il certificato di <b>{}</b> non è valido ({}).</p><p>La pagina non è stata caricata per proteggere i tuoi dati.</p></div>", escape_html(&url.host_str()), escape_html(&why));
                (Entry::new(url.as_string(), Some(html), Security::CertificateError), None)
            }
            Err(e) => {
                // nessun ripiego da sé su http: lo si offre come scelta
                let plain = name.strip_prefix("https").map_or(String::new(), |rest| format!("<p>Puoi provare la versione <a href=\"http{rest}\">non cifrata (http)</a>: chiunque sulla rete potrà leggerla e modificarla.</p>"));
                let html = format!("<title>Errore di caricamento</title><h1>Impossibile caricare la pagina</h1><p><code>{name}</code></p><p>{}</p>{plain}", escape_html(&format!("{e:?}")));
                (Entry::new(url.as_string(), Some(html), Security::Internal), None)
            }
        };
        self.enter(i, e, body, over);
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
    fn blank(&self) -> Box<Interp> {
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
        self.last += 1;
        (h.page, h.show.fonts, h.viewport, h.hidden, h.before) = (self.last, self.fonts, self.viewport, self.hidden || i != self.active, at);
        h.mute = !self.scripts || e.security.ours();
        let css = &mut h.show.extra;
        if e.security.ours() {
            css.push(INTERNAL_CSS.into());
        } else if let Ok(u) = Url::parse(&e.url) {
            css.extend(self.blocker.as_ref().map(|b| b.cosmetic_css(&u.host_str())).filter(|c| !c.is_empty()).map(|c| c.into()));
            if self.scripts {
                css.push(NOSCRIPT_CSS.into());
            }
            h.store = self.store(i, &u.origin());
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
        (t.reader, t.go) = (None, None);
        if let Some(it) = t.page_mut() {
            let kept = it.pass(false);
            self.console.append(&mut it.log);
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
            self.load(client, i, Request::get(u), None, true);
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
        let t = &mut self.tabs[i];
        t.entries[t.index].scroll = y;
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
        let h = &mut it.host;
        (h.show.fonts, h.viewport, h.mute, h.show.images) = (self.fonts, self.viewport, true, images);
        h.show.extra.push(READER_CSS.into());
        let doc = crate::html::parse_within(&html, false, it.limit().free);
        it.open_page(doc, &url);
        self.tabs[self.active].reader = Some(it);
        true
    }

    // ── Il giro ───────────────────────────────────────────────────────────────────────────

    /// Un giro all'ora `now` (millisecondi dal 1970): una richiesta di rete, e il lavoro pronto delle pagine; quelle
    /// dietro lavorano una volta al secondo. Vero = c'è da ridisegnare.
    pub fn tick<C: Connector>(&mut self, client: &mut Client<C>, now: f64) -> bool {
        self.now = now;
        client.now = (now / 1000.0) as u64;
        let mut new = false;
        for i in 0..self.tabs.len() {
            if i == self.active && !self.hidden || now - self.tabs[i].beat >= 1000.0 {
                self.tabs[i].beat = now;
                new |= self.run(client, i) && i == self.active;
            }
        }
        self.storage.tick(now);
        new
    }
    fn run<C: Connector>(&mut self, client: &mut Client<C>, i: usize) -> bool {
        let front = i == self.active && !self.hidden;
        if let Some(go) = self.tabs[i].go.take() {
            self.follow(client, i, go);
            return true;
        }
        let Some((mut it, reader)) = self.tabs[i].take() else { return front && self.wake(client, i) };
        it.set_hidden(!front);
        it.host.viewport = self.viewport;
        self.lend(client, i);
        if let Ok(u) = Url::parse(&it.host.url) {
            if let Some(jar) = &client.cookies {
                let mut jar = jar.borrow_mut();
                for c in take(&mut it.host.baked) {
                    jar.bake(&u, &c, client.now);
                }
                it.host.cookies = jar.visible(&u, client.now);
            }
            // Un worker risponde tutto d'un fiato: se una pagina del sito ha una transazione a metà, prima la finisce. Per
            // poco, però: chi non la chiude mai non ferma gli altri.
            let tied = it.host.store.as_ref().is_some_and(|s| !s.borrow().workers.is_empty() && s.borrow().common.tied());
            it.host.tied = tied.then(|| it.host.tied.unwrap_or(self.now));
            let still = it.host.tied.is_some_and(|t| self.now < t + 2000.0);
            for _ in 0..if still && it.host.ruled { 0 } else { 32 } {
                let Some(f) = it.next_fetch() else { break };
                let (id, sent) = (f.id, client.sent);
                let r = self.fetch(client, i, &u, seen(&it), f);
                it.arrived(id, r);
                if client.sent != sent {
                    break;
                }
            }
            self.serve(client, &mut it, still);
        }
        let mut new = it.turn(self.now);
        self.lend(client, i);
        if !reader {
            new |= self.look(i, &mut it);
        }
        let go = it.host.go.take();
        self.tabs[i].put(it, reader);
        new |= go.is_some();
        self.tabs[i].go = go;
        new
    }
    /// I service worker del sito fanno un passo (non `still`), e la posta fra loro e le pagine arriva.
    fn serve<C: Connector>(&mut self, client: &mut Client<C>, it: &mut Interp, still: bool) {
        let Some(store) = it.host.store.clone().filter(|s| !s.borrow().workers.is_empty() || !it.host.inbox.is_empty()) else { return };
        let used = it.host.ruled || self.used(&store);
        let mut w = take(&mut self.workers);
        let mut wire = Wire { b: self, client, here: seen(it) };
        for (id, b) in take(&mut it.host.mail) {
            w.letter(&mut wire, &store, id, it.host.page, b);
        }
        if !still {
            w.turn(&mut wire, &store, used);
        }
        self.console.append(&mut w.log);
        for l in w.taken() {
            let all = self.tabs.iter_mut().flat_map(|t| &mut t.entries).filter_map(|e| e.live.as_deref_mut());
            for it in all.chain([&mut *it]).filter(|it| (l.to == 0 || l.to == it.host.page) && it.host.store.as_ref().is_some_and(|o| Rc::ptr_eq(o, &l.store))) {
                it.host.ruled |= l.bytes == b"c" && Url::parse(&it.host.url).is_ok_and(|u| l.store.borrow().worker_for(&u.path()).is_some_and(|w| w.id == l.from));
                it.host.inbox.push((l.from, l.bytes.clone()));
            }
        }
        self.workers = w;
        for (id, m) in take(&mut it.host.inbox) {
            it.letter(id, m);
        }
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
            if let Some((e, body)) = Url::parse(&a.url).ok().and_then(|u| self.received(ready(a, u))) {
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
                let own = self.tabs[i].page().and_then(|it| it.host.local(&u));
                self.lend(client, i);
                let r = own.unwrap_or_else(|| self.send(client, &from, Fetch::get(&u, Sort::Other)));
                self.lend(client, i);
                if let (Ok(a), Ok(url)) = (r, Url::parse(&u)) {
                    if a.ok() {
                        self.downloads.push(Download { name: file_name(&name, &url), url: u, ctype: a.header("content-type").to_string(), body: a.body });
                    }
                }
            }
        }
    }
    /// Fa passare `ms` millisecondi finti, e altro tempo finché la pagina sta arrivando: per le prove e le foto.
    pub fn settle<C: Connector>(&mut self, client: &mut Client<C>, ms: f64) {
        let (end, last) = (self.now + ms, self.now + ms + 60_000.0);
        while self.now < end || self.busy() && self.now < last {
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
            Sort::Image => "image/webp,image/svg+xml,image/*;q=0.8,*/*;q=0.5",
            Sort::Stylesheet => "text/css,*/*;q=0.1",
            _ => "*/*",
        }.into()));
    }
}
/// Una risposta che non viene dalla rete.
fn ready(a: Answer, url: Url) -> Response {
    Response { status: a.status, reason: a.reason, version: (1, 1), headers: Headers(a.headers), body: a.body, secure: url.scheme() != "http", url, downgraded: false, redirects: 0 }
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
