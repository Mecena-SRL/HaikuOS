//! Stato del browser senza interfaccia grafica: schede, cronologia avanti/indietro, segnalibri,
//! cronologia globale, barra degli indirizzi, scorrimento, indicatore di sicurezza.
//!
//! Il caricamento passa da un [`Connector`] (TCP/TLS forniti dal sistema). Le pagine interne
//! (`about:home`, `about:history`, errori, avvisi) sono HTML impaginato dallo stesso motore.
//! Politica di sicurezza: gli indirizzi senza schema si aprono in https; http resta possibile ma
//! la barra mostra "non sicuro"; un errore di certificato blocca la pagina senza scorciatoie.

use crate::css::selector::MatchState;
use crate::http::{Client, Connector, HttpError, Response};
use crate::image::{ImageCache, Pic};
use crate::font::{Font, FontSet};
use crate::layout::{Item, Page, Paint, TextMeasure, View};
use crate::url::Url;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const MAX_HISTORY: usize = 500;
/// Immagini scaricate al massimo per pagina.
pub const MAX_IMAGES: usize = 64;
/// File di disegni (`<use href="icone.svg#nome">`) per pagina.
const MAX_SPRITES: usize = 8;
/// Caratteri web per pagina e dimensione massima di ciascuno.
pub const MAX_FONTS: usize = 24;
pub const MAX_FONT_BYTES: usize = 2 << 20;
/// Video per pagina e byte per video (scaricato intero).
pub const MAX_VIDEOS: usize = 4;
pub const MAX_VIDEO_BYTES: usize = 24 << 20;
/// Riga di scorrimento (freccia o rotella), in px CSS.
pub const SCROLL_LINE: f32 = 40.0;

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
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub url: String,
    pub title: String,
    /// Sorgente HTML già scaricato: avanti/indietro e ridimensionamento senza rete.
    pub source: String,
    pub css: Vec<String>,
    pub security: Security,
    /// Colore chiesto dal sito per la cornice (`<meta name="theme-color">`).
    pub theme: Option<u32>,
    pub scroll: f32,
    /// Immagini decodificate della pagina.
    pub images: ImageCache,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}

pub struct Tab {
    pub entries: Vec<Entry>,
    pub index: usize,
    pub page: Option<Page>,
    /// Testo nella barra degli indirizzi (modificabile).
    pub address: String,
    pub editing: bool,
    /// Scheda privata: niente cronologia, cookie e cache a parte, cancellati alla chiusura.
    pub private: bool,
    /// Percorso di rete della scheda (0 = diretto, altri = una VPN; vedi `Connector::connect_via`).
    pub route: u32,
    /// Modo Lettura attivo (la pagina mostrata è il testo principale).
    pub reader: bool,
    /// Pagina viva: l'interprete con il suo documento (script, moduli, pulsanti); `None` per le
    /// pagine ferme o tornando indietro.
    pub js: Option<crate::js::Interp>,
    /// Campo di testo con il fuoco (nodo del documento vivo).
    pub focus: Option<usize>,
    /// Riquadri della pagina che scorrono da soli: nodo e scorrimento.
    pub inner: Vec<(usize, f32, f32)>,
    /// File scelti per i campi `<input type=file>` della pagina viva: nodo, nome, contenuto.
    pub uploads: Vec<(usize, String, Vec<u8>)>,
    /// `sessionStorage` della scheda, per origine.
    pub session: Vec<(String, crate::storage::Shared)>,
}

impl Tab {
    fn new() -> Self {
        Self { entries: Vec::new(), index: 0, page: None, address: String::new(), editing: false, private: false, route: 0, reader: false, js: None, focus: None, inner: Vec::new(), uploads: Vec::new(), session: Vec::new() }
    }

    pub fn current(&self) -> Option<&Entry> {
        self.entries.get(self.index)
    }

    pub fn title(&self) -> &str {
        self.current().map(|e| if e.title.is_empty() { e.url.as_str() } else { e.title.as_str() }).unwrap_or("Nuova scheda")
    }

    pub fn can_back(&self) -> bool {
        self.index > 0
    }

    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.entries.len()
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
    if t.is_empty() {
        return Input::Search(String::new());
    }
    let has_scheme = t.find(':').map_or(false, |i| {
        let scheme = &t[..i];
        !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            && scheme.chars().next().unwrap().is_ascii_alphabetic()
            && (matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "about" | "file" | "data")
                || t[i + 1..].starts_with("//"))
    });
    if has_scheme {
        if let Ok(u) = Url::parse(t) {
            return Input::Url(u);
        }
    }
    let looks_like_host = !t.contains(char::is_whitespace)
        && (t.contains('.') || t.starts_with("localhost") || t.starts_with('['))
        && !t.starts_with('.');
    if looks_like_host {
        // HTTPS per primo: mai declassare in silenzio.
        if let Ok(u) = Url::parse(&alloc::format!("https://{t}")) {
            return Input::Url(u);
        }
    }
    Input::Search(t.to_string())
}

/// Decodifica del corpo secondo il charset dichiarato (UTF-8, ISO-8859-1, windows-1252).
pub fn decode_text(body: &[u8], charset: Option<&str>) -> String {
    let cs = charset.unwrap_or("utf-8");
    match cs {
        "iso-8859-1" | "latin1" | "windows-1252" | "cp1252" | "us-ascii" | "ascii" => {
            const W: [u16; 32] = [
                0x20ac, 0x81, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039, 0x0152,
                0x8d, 0x017d, 0x8f, 0x90, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc, 0x2122,
                0x0161, 0x203a, 0x0153, 0x9d, 0x017e, 0x0178,
            ];
            // Per lo standard Encoding, iso-8859-1 e ascii sono alias di windows-1252.
            body.iter()
                .map(|&b| if (0x80..0xa0).contains(&b) { char::from_u32(W[(b - 0x80) as usize] as u32).unwrap_or('\u{fffd}') } else { b as char })
                .collect()
        }
        _ => {
            let b = body.strip_prefix(&[0xef, 0xbb, 0xbf][..]).unwrap_or(body);
            String::from_utf8_lossy(b).into_owned()
        }
    }
}

/// Cerca `<meta charset>` nei primi 1024 byte (prescan semplificato dello standard HTML).
pub fn sniff_meta_charset(body: &[u8]) -> Option<String> {
    let head = &body[..body.len().min(1024)];
    let text: String = head.iter().map(|&b| (b as char).to_ascii_lowercase()).collect();
    let i = text.find("charset=")?;
    let rest = &text[i + 8..];
    let rest = rest.trim_start_matches(|c| c == '"' || c == '\'');
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
    let cs = &rest[..end];
    (!cs.is_empty()).then(|| cs.to_string())
}

fn escape_html(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

const INTERNAL_CSS: &str = "body{font-family:sans-serif;margin:16px;color:#102139;background:#f7efe7}\
h1{font-size:1.4em;color:#de7b63} a{color:#102139} li{margin:4px 0} .warn{border:2px solid #de7b63;padding:8px}";

/// Tetti per pagina (il kernel ha un heap limitato): script e fogli di stile oltre questi si saltano.
const MAX_SCRIPT_BYTES: usize = 512 * 1024;
const MAX_SCRIPTS_TOTAL: usize = 1024 * 1024;
const MAX_CSS_BYTES: usize = 1536 * 1024;
const MAX_CSS_TOTAL: usize = 3 * 1024 * 1024;

const READER_CSS: &str = "body{max-width:640px;margin:16px auto;font-size:18px;line-height:1.6;font-family:serif;color:#102139;background:#f7efe7} h1{font-size:1.6em} img{max-width:100%} a{color:#102139} blockquote{margin:12px 24px}";

pub struct Browser {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub bookmarks: Vec<Bookmark>,
    /// Cronologia globale (più recente in fondo).
    pub history: Vec<(String, String)>,
    pub viewport: (f32, f32),
    /// Modello di URL di ricerca con `%s` (nessuno di default).
    pub search_template: Option<String>,
    pub state: MatchState,
    /// Video delle pagine aperte: URL della pagina e lettore.
    pub videos: Vec<(String, crate::video::Player)>,
    /// Video chiusi lasciando la pagina: pagina, URL del video e punto a cui erano (i più vecchi prima).
    left: Vec<(String, String, u32)>,
    /// Ms dall'ultimo layout, come li ha disegnati la finestra: da qui partono le transizioni.
    pub clock: f32,
    /// Blocco di pubblicità e traccianti, applicato prima di ogni richiesta (None = spento).
    pub blocker: Option<crate::adblock::Blocker>,
    /// Esegue gli script delle pagine (JavaScript in Rust, con tetti di passi e profondità).
    pub scripts: bool,
    /// Cookie e cache delle schede private (una sola sessione privata, cancellata con l'ultima scheda privata).
    pub private_cookies: Option<crate::net::CookieJar>,
    /// Uscita di `console` e errori degli script dell'ultima pagina caricata.
    pub console: Vec<String>,
    /// Interprete dell'ultima pagina scaricata, che `push_entry` dà alla scheda.
    pending_js: Option<crate::js::Interp>,
    /// File arrivati invece di una pagina (`Content-Disposition: attachment` o tipo non testuale):
    /// la scheda resta dov'era, chi usa il Browser li salva e li toglie.
    pub downloads: Vec<Download>,
    /// Memoria dei siti per origine (localStorage, Cache API, service worker): la salva chi usa il Browser.
    pub storage: crate::storage::Storage,
    /// Come `storage` ma per le schede private: si butta con l'ultima scheda privata, non si esporta.
    pub private_storage: crate::storage::Storage,
    /// Rete disponibile (`navigator.onLine`); la rete vera resta quella del connettore.
    pub online: bool,
}

#[derive(Debug, Clone)]
pub struct Download {
    pub url: String,
    pub name: String,
    pub ctype: String,
    pub body: Vec<u8>,
}

/// Nome del file: `filename=` di `Content-Disposition`, poi l'ultimo pezzo del percorso.
fn download_name(resp: &Response) -> String {
    let cd = resp.headers.get("content-disposition").unwrap_or("");
    let from_cd = cd.split(';').find_map(|p| {
        let (k, v) = p.split_once('=')?;
        k.trim().eq_ignore_ascii_case("filename").then(|| v.trim().trim_matches('"').to_string())
    });
    let path = resp.url.path();
    let last = path.rsplit('/').next().unwrap_or("");
    let name = from_cd.unwrap_or_else(|| last.to_string());
    // Niente percorsi né caratteri di controllo nel nome.
    let name: String = name.rsplit(['/', '\\']).next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
    if name.is_empty() || name.starts_with('.') { String::from("scaricato") } else { name }
}

fn is_download(resp: &Response) -> bool {
    let ct = resp.content_type().unwrap_or("text/html").to_ascii_lowercase();
    let attach = resp.headers.get("content-disposition").is_some_and(|d| d.trim_start().to_ascii_lowercase().starts_with("attachment"));
    (200..300).contains(&resp.status) && (attach || !(ct.starts_with("text/") || ct.starts_with("application/xhtml")))
}

/// Cookie e cache normali, messi da parte mentre la rete lavora per una scheda privata.
type Shared = (Option<crate::net::CookieJar>, Option<crate::net::HttpCache>);

/// L'URL della pagina senza frammento: andare a un'ancora non cambia pagina.
fn page_of(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

impl Browser {
    pub fn new(viewport: (f32, f32)) -> Self {
        Self {
            tabs: alloc::vec![Tab::new()],
            active: 0,
            bookmarks: Vec::new(),
            history: Vec::new(),
            viewport,
            search_template: None,
            state: MatchState::default(),
            videos: Vec::new(),
            left: Vec::new(),
            clock: 0.0,
            blocker: Some(crate::adblock::Blocker::with_defaults()),
            scripts: true,
            private_cookies: None,
            console: Vec::new(),
            pending_js: None,
            downloads: Vec::new(),
            storage: Default::default(),
            private_storage: Default::default(),
            online: true,
        }
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    // --- Memoria dei siti ------------------------------------------------------------------------

    /// Blocco di memoria dell'origine per la scheda attiva (privata o no); `None` se l'origine è opaca.
    fn store_of(&mut self, origin: &str) -> Option<crate::storage::Shared> {
        let s = if self.tab().private { &mut self.private_storage } else { &mut self.storage };
        let s = s.get(origin)?;
        s.borrow_mut().online = self.online;
        Some(s)
    }

    /// Come `store_of`, ma solo se l'origine ha dei service worker.
    fn sw_of(&mut self, origin: &str) -> Option<crate::storage::Shared> {
        self.store_of(origin).filter(|s| !s.borrow().workers.is_empty())
    }

    fn session_of(&mut self, origin: &str) -> crate::storage::Shared {
        let t = self.tab_mut();
        if let Some(s) = t.session.iter().find(|s| s.0 == origin) {
            return s.1.clone();
        }
        let s = crate::storage::new_shared(origin);
        t.session.push((origin.into(), s.clone()));
        s
    }

    /// Accende o spegne la rete (per `navigator.onLine`, anche delle pagine già aperte).
    pub fn set_online(&mut self, on: bool) {
        self.online = on;
        for t in &mut self.tabs {
            if let Some(it) = t.js.as_mut() {
                it.online = on;
            }
        }
    }

    /// Dati dei siti da salvare (le schede private non ci sono).
    pub fn export_storage(&self) -> String {
        self.storage.export()
    }

    pub fn import_storage(&mut self, text: &str) {
        self.storage.import(text);
    }

    /// Manifest dell'app della pagina attiva (`<link rel=manifest>`), per offrire «Installa come app».
    pub fn manifest<C: Connector>(&mut self, client: &mut Client<C>) -> Option<crate::storage::Manifest> {
        let e = self.tab().current()?;
        let base = Url::parse(&e.url).ok()?;
        let doc = crate::html::parse(&e.source);
        let href = doc.find_all("link").into_iter().find_map(|n| {
            let el = doc.element(n)?;
            el.attr("rel")?.split_whitespace().any(|r| r.eq_ignore_ascii_case("manifest")).then(|| el.attr("href").map(String::from))?
        })?;
        let link = Url::parse_with_base(&href, Some(&base)).ok().filter(|l| l.origin() == base.origin())?;
        let sw = self.sw_of(&link.origin());
        // senza credenziali, come richiede lo standard per i manifest
        let jar = client.cookies.take();
        let r = get_sw(client, sw.as_ref(), &link);
        client.cookies = jar;
        let r = r.ok().filter(|r| (200..300).contains(&r.status))?;
        let mut m = crate::js::storage::parse_manifest(&decode_text(&r.body, r.charset().as_deref()), &link)?;
        if m.start_url.is_empty() {
            m.start_url = base.as_string();
        }
        Some(m)
    }

    // --- Schede -------------------------------------------------------------------------------

    pub fn new_tab(&mut self) -> usize {
        self.tabs.push(Tab::new());
        self.active = self.tabs.len() - 1;
        self.leave_videos(None);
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
        self.tabs.remove(i);
        if !self.tabs.iter().any(|t| t.private) {
            self.private_cookies = None;
            self.private_storage = Default::default();
        }
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new());
        }
        if self.active >= self.tabs.len() || self.active > i {
            self.active = self.active.saturating_sub(1).min(self.tabs.len() - 1);
        }
        self.leave_videos(None);
        let tabs = &self.tabs;
        self.left.retain(|l| tabs.iter().any(|t| t.entries.iter().any(|e| page_of(&e.url) == l.0)));
    }

    /// Addormenta le schede: via pagina disposta, interprete e immagini (restano indirizzo, titolo
    /// e sorgente). `true` se qualcosa è stato liberato; al risveglio si ricarica (`asleep`).
    pub fn nap(&mut self) -> bool {
        let mut any = false;
        for t in self.tabs.iter_mut().filter(|t| t.page.is_some()) {
            (t.page, t.js, t.focus, any) = (None, None, None, true);
            t.entries.iter_mut().for_each(|e| e.images = ImageCache::default());
        }
        if any {
            self.videos.clear();
        }
        any
    }

    /// La scheda attiva dorme: ha una pagina da mostrare ma nessuna disposizione.
    pub fn asleep(&self) -> bool {
        let t = self.tab();
        t.page.is_none() && t.current().is_some_and(|e| !e.url.starts_with("about:"))
    }

    pub fn select_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
            self.leave_videos(None);
        }
    }

    // --- Segnalibri ----------------------------------------------------------------------------

    /// Aggiunge o toglie la pagina corrente dai segnalibri. `true` se ora è tra i segnalibri.
    pub fn toggle_bookmark(&mut self) -> bool {
        let Some(e) = self.tab().current() else { return false };
        let (url, title) = (e.url.clone(), e.title.clone());
        if let Some(i) = self.bookmarks.iter().position(|b| b.url == url) {
            self.bookmarks.remove(i);
            false
        } else {
            self.bookmarks.push(Bookmark { url, title });
            true
        }
    }

    pub fn is_bookmarked(&self) -> bool {
        self.tab().current().map_or(false, |e| self.bookmarks.iter().any(|b| b.url == e.url))
    }

    // --- Navigazione ---------------------------------------------------------------------------

    /// Testo digitato nella barra e Invio.
    pub fn submit_address<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure) {
        let text = self.tab().address.clone();
        self.tab_mut().editing = false;
        match interpret_input(&text) {
            Input::Url(u) => self.navigate(client, measure, u),
            Input::Search(q) => match self.search_template.clone() {
                Some(t) if !q.is_empty() => {
                    let mut enc = String::new();
                    crate::url::form_urlencode(&mut enc, &q);
                    if let Ok(u) = Url::parse(&t.replace("%s", &enc)) {
                        self.navigate(client, measure, u);
                    }
                }
                _ => {
                    let html = alloc::format!(
                        "<title>Indirizzo non valido</title><h1>Indirizzo non valido</h1><p>«{}» non è un indirizzo e non è configurato un motore di ricerca.</p>",
                        escape_html(&q)
                    );
                    self.show_internal("about:invalid", &html, measure);
                }
            },
        }
    }

    /// Apre un URL nella scheda attiva (nuova voce di cronologia).
    pub fn navigate<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure, url: Url) {
        self.load(client, measure, crate::http::Request::get(url))
    }

    /// Percorso e riservatezza della scheda: cookie e cache privati si scambiano per la durata della richiesta.
    fn enter_private<C: Connector>(&mut self, client: &mut Client<C>) -> Option<Shared> {
        client.route = self.tab().route;
        self.tab().private.then(|| {
            let jar = self.private_cookies.take().unwrap_or_else(crate::net::CookieJar::new);
            (client.cookies.replace(jar), client.cache.take())
        })
    }

    fn exit_private<C: Connector>(&mut self, client: &mut Client<C>, saved: Option<Shared>) {
        if let Some((cookies, cache)) = saved {
            self.private_cookies = core::mem::replace(&mut client.cookies, cookies);
            client.cache = cache;
        }
    }

    /// Carica una richiesta (GET o l'invio di un modulo) nella scheda attiva.
    pub fn load<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure, req: crate::http::Request) {
        let url = req.url.clone();
        if url.scheme() == "about" {
            let html = self.about_page(&url.path());
            return self.show_internal(&url.to_string(), &html, measure);
        }
        // Stesso documento, solo frammento diverso: niente rete.
        if let Some(cur) = self.tab().current() {
            let mut a = url.clone();
            a.set_fragment(None);
            if let Ok(mut b) = Url::parse(&cur.url) {
                b.set_fragment(None);
                if a == b && url.fragment().is_some() {
                    let mut e = cur.clone();
                    e.url = url.to_string();
                    e.scroll = 0.0;
                    self.push_entry(e, measure);
                    self.scroll_to_fragment();
                    return;
                }
            }
        }
        let saved = self.enter_private(client);
        let sw = self.sw_of(&url.origin());
        let sent = match sw.as_ref().and_then(|s| crate::sw::respond(client, s, &req.url, &req.method)) {
            Some(r) => Ok(r),
            None => client.send(req),
        };
        let entry = match sent {
            Ok(resp) if is_download(&resp) => {
                let ctype = String::from(resp.content_type().unwrap_or(""));
                self.downloads.push(Download { url: resp.url.to_string(), name: download_name(&resp), ctype, body: resp.body });
                self.exit_private(client, saved);
                return;
            }
            Ok(resp) => self.entry_from_response(client, resp, measure),
            Err(HttpError::Certificate(why)) => Entry {
                url: url.to_string(),
                title: String::from("Connessione non sicura"),
                theme: None,
                source: alloc::format!(
                    "<title>Connessione non sicura</title><h1>Connessione non sicura</h1><div class=warn><p>Il certificato di <b>{}</b> non è valido ({}).</p><p>La pagina non è stata caricata per proteggere i tuoi dati.</p></div>",
                    escape_html(&url.host_str()),
                    escape_html(&why)
                ),
                css: alloc::vec![INTERNAL_CSS.to_string()],
                security: Security::CertificateError,
                scroll: 0.0,
                images: ImageCache::default(),
            },
            Err(e) => {
                let mut extra = String::new();
                if url.scheme() == "https" {
                    // Nessun ripiego automatico su http: lo si offre come scelta esplicita.
                    let mut plain = url.to_string();
                    plain.replace_range(..5, "http");
                    extra = alloc::format!("<p>Puoi provare la versione <a href=\"{}\">non cifrata (http)</a>: chiunque sulla rete potrà leggerla e modificarla.</p>", escape_html(&plain));
                }
                Entry {
                    url: url.to_string(),
                    title: String::from("Errore di caricamento"),
                    theme: None,
                    source: alloc::format!(
                        "<title>Errore di caricamento</title><h1>Impossibile caricare la pagina</h1><p><code>{}</code></p><p>{}</p>{}",
                        escape_html(&url.to_string()),
                        escape_html(&alloc::format!("{e:?}")),
                        extra
                    ),
                    css: alloc::vec![INTERNAL_CSS.to_string()],
                    security: Security::Internal,
                    scroll: 0.0,
                    images: ImageCache::default(),
                }
            }
        };
        let web = entry.security != Security::Internal && entry.security != Security::CertificateError;
        self.push_entry(entry, measure);
        if web {
            self.fetch_needed(client, measure);
        }
        self.exit_private(client, saved);
        self.scroll_to_fragment();
    }

    /// Scorre all'ancora indicata dal frammento dell'URL corrente, se esiste nella pagina.
    pub fn scroll_to_fragment(&mut self) {
        let Some(e) = self.tab().current() else { return };
        let Some(frag) = Url::parse(&e.url).ok().and_then(|u| u.fragment().map(String::from)) else { return };
        let Some(y) = self.tab().page.as_ref().and_then(|p| p.anchor_y(&frag)) else { return };
        let cur = self.scroll();
        self.scroll_by(y - cur);
    }

    fn entry_from_response<C: Connector>(&mut self, client: &mut Client<C>, resp: Response, measure: &dyn TextMeasure) -> Entry {
        let security = if resp.downgraded {
            Security::Downgraded
        } else if resp.secure {
            Security::Secure
        } else {
            Security::Insecure
        };
        let charset = resp.charset().or_else(|| sniff_meta_charset(&resp.body));
        let ctype = resp.content_type().unwrap_or("text/html").to_ascii_lowercase();
        let text = decode_text(&resp.body, charset.as_deref());
        let source = if ctype.starts_with("text/html") || ctype.starts_with("application/xhtml") {
            text
        } else if ctype.starts_with("text/") {
            alloc::format!("<pre>{}</pre>", escape_html(&text))
        } else {
            alloc::format!("<p>Contenuto di tipo <code>{}</code> ({} byte): non visualizzabile.</p>", escape_html(&ctype), resp.body.len())
        };
        // Fogli esterni: stessa sessione, con lo stesso vincolo di sicurezza (niente http in pagine https).
        let mut source = source;
        let mut doc = crate::html::parse(&source);
        let origin = resp.url.origin();
        let sw = self.sw_of(&origin);
        let page_host = resp.url.host_str();
        self.console.clear();
        if self.scripts && ctype.starts_with("text/html") && doc.find("script").is_some() {
            let base = resp.url.clone();
            let blocker = &mut self.blocker;
            let mut spent = 0usize;
            let mut fetch = |u: &str| -> Option<String> {
                let link = Url::parse_with_base(u, Some(&base)).ok()?;
                if !matches!(link.scheme(), "http" | "https") || (security == Security::Secure && link.scheme() != "https") {
                    return None;
                }
                if blocker.as_mut().is_some_and(|b| matches!(b.check(&link, &page_host, crate::adblock::Kind::Script), crate::adblock::Verdict::Block(_))) {
                    return None;
                }
                let r = get_sw(client, sw.as_ref(), &link).ok()?;
                // I pacchetti da megabyte (YouTube, ...) non girerebbero comunque: si saltano.
                if r.body.len() > MAX_SCRIPT_BYTES || spent + r.body.len() > MAX_SCRIPTS_TOTAL {
                    return None;
                }
                spent += r.body.len();
                (200..300).contains(&r.status).then(|| decode_text(&r.body, r.charset().as_deref()))
            };
            // Script esterni scaricati prima: durante l'esecuzione la rete serve ai `fetch`.
            // Solo quelli che girano davvero: niente `nomodule` né tipi diversi da JavaScript classico.
            let runs = |e: &crate::dom::Element| e.attr("nomodule").is_none() && matches!(e.attr("type").map(|t| t.trim().to_ascii_lowercase()).as_deref(), None | Some("" | "text/javascript" | "application/javascript"));
            let pre: Vec<(String, String)> = doc.find_all("script").into_iter().filter_map(|n| doc.element(n).filter(|e| runs(e))?.attr("src").map(String::from)).filter_map(|u| Some((u.clone(), fetch(&u)?))).collect();
            let mut it = crate::js::dom::live(doc, &origin);
            it.url = resp.url.to_string();
            it.viewport = self.viewport;
            if client.now > 0 {
                it.now_ms = client.now as f64 * 1000.0;
            }
            if let Some(store) = self.store_of(&origin) {
                let session = self.session_of(&origin);
                crate::js::storage::attach(&mut it, store, session);
            }
            let secure = security == Security::Secure;
            let mut look = |u: &str| pre.iter().find(|p| p.0 == u).map(|p| p.1.clone());
            let (blocker, base) = (&mut self.blocker, &resp.url);
            crate::js::with_net(&mut it, &mut |it: &mut crate::js::Interp| pump_once(client, blocker, it, base, secure, sw.as_ref()), |it| crate::js::dom::run_in(it, &mut look));
            pump(client, &mut self.blocker, &mut it, &resp.url, secure, sw.as_ref());
            if let Some(s) = self.store_of(&origin) {
                crate::sw::install_pending(client, &s);
            }
            self.console = core::mem::take(&mut it.log);
            source = live_source(&mut it, None);
            doc = crate::html::parse(&source);
            self.pending_js = Some(it);
        } else if ctype.starts_with("text/html") && ["form", "input", "button", "textarea", "select"].iter().any(|t| doc.find(t).is_some()) {
            // Moduli senza script: la pagina è viva lo stesso (campi da riempire, invio).
            let mut it = crate::js::dom::live(doc, &resp.url.origin());
            source = live_source(&mut it, None);
            doc = crate::html::parse(&source);
            self.pending_js = Some(it);
        }
        let mut css = Vec::new();
        let mut css_total = 0usize;
        if let Some(b) = &self.blocker {
            let c = b.cosmetic_css(&page_host);
            if !c.is_empty() {
                css.push(c);
            }
        }
        for (link, media) in crate::stylesheet_links(&doc, &resp.url) {
            // `media="print"` e simili: non si scarica nemmeno, gli altri si avvolgono in @media.
            if media.as_deref().is_some_and(|m| m.split(',').all(|q| q.trim().to_ascii_lowercase().starts_with("print") || q.trim().eq_ignore_ascii_case("speech"))) {
                continue;
            }
            if security == Security::Secure && link.scheme() != "https" {
                continue; // contenuto misto bloccato
            }
            if self.blocker.as_mut().is_some_and(|b| matches!(b.check(&link, &page_host, crate::adblock::Kind::Stylesheet), crate::adblock::Verdict::Block(_))) {
                continue;
            }
            if let Ok(r) = get_sw(client, sw.as_ref(), &link) {
                if (200..300).contains(&r.status) && r.body.len() <= MAX_CSS_BYTES && css_total + r.body.len() <= MAX_CSS_TOTAL {
                    css_total += r.body.len();
                    let text = rebase_urls(&decode_text(&r.body, r.charset().as_deref()), &r.url);
                    css.push(match &media {
                        Some(m) => alloc::format!("@media {m} {{\n{text}\n}}"),
                        None => text,
                    });
                }
            }
        }
        // Immagini: stesso vincolo sul contenuto misto, numero limitato per pagina.
        let mut images = ImageCache::default();
        let inline: Vec<String> = doc.find_all("style").into_iter().map(|n| doc.text_content(n)).collect();
        images.fonts = FontSet::new(css.iter().chain(inline.iter()).flat_map(|c| crate::font::rules(c)).collect());
        for link in crate::sprite_links(&doc, &resp.url).into_iter().take(MAX_SPRITES) {
            let r = self.resource(client, sw.as_ref(), security, &page_host, &link, crate::adblock::Kind::Image);
            if let Some(s) = r.and_then(|r| crate::svg::Sprite::load(&r.body)) {
                images.sprites.push((link.to_string(), Rc::new(s)));
            }
        }
        self.fetch_images(client, sw.as_ref(), security, &page_host, crate::image_links(&doc, &resp.url), &mut images, measure);
        // Prima di scaricarne altri si liberano i filmati della pagina che si lascia.
        self.leave_videos(Some(&resp.url.to_string()));
        self.fetch_videos(client, sw.as_ref(), security, &page_host, &doc, &resp.url, &mut images);
        Entry { url: resp.url.to_string(), title: doc.title().unwrap_or_default(), theme: doc.theme_color(), source, css, security, scroll: 0.0, images }
    }

    /// Scarica una risorsa della pagina: niente http in pagine https, niente che il blocco rifiuta.
    fn resource<C: Connector>(&mut self, client: &mut Client<C>, sw: Option<&crate::storage::Shared>, security: Security, page_host: &str, link: &Url, kind: crate::adblock::Kind) -> Option<Response> {
        if (security == Security::Secure && link.scheme() != "https") || !matches!(link.scheme(), "http" | "https") {
            return None;
        }
        if self.blocker.as_mut().is_some_and(|b| matches!(b.check(link, page_host, kind), crate::adblock::Verdict::Block(_))) {
            return None;
        }
        get_sw(client, sw, link).ok().filter(|r| (200..300).contains(&r.status))
    }

    /// Decodifica `links` in `images`: quelle scritte nell'indirizzo (`data:`) subito, le altre
    /// scaricate; niente http in pagine https, blocco come immagine, al massimo `MAX_IMAGES`.
    fn fetch_images<C: Connector>(&mut self, client: &mut Client<C>, sw: Option<&crate::storage::Shared>, security: Security, page_host: &str, links: Vec<String>, images: &mut ImageCache, measure: &dyn TextMeasure) {
        let mut left = MAX_IMAGES;
        for key in links {
            if key.starts_with("data:") {
                if let Some(p) = crate::url::data(&key).and_then(|d| Pic::load(&d.1, measure)) {
                    images.insert(key, p);
                }
                continue;
            }
            let Some(link) = Url::parse(&key).ok().filter(|_| left > 0) else { continue };
            left -= 1;
            if let Some(p) = self.resource(client, sw, security, page_host, &link, crate::adblock::Kind::Image).and_then(|r| Pic::load(&r.body, measure)) {
                images.insert(key, p);
            }
        }
    }

    /// Video della pagina: la locandina (`poster`) o il primo fotogramma diventano l'immagine
    /// con chiave l'URL del video; i lettori restano in `videos` per la riproduzione.
    #[allow(clippy::too_many_arguments)]
    fn fetch_videos<C: Connector>(&mut self, client: &mut Client<C>, sw: Option<&crate::storage::Shared>, security: Security, page_host: &str, doc: &crate::dom::Document, base: &Url, images: &mut ImageCache) {
        let here = String::from(page_of(&base.to_string()));
        self.videos.retain(|v| v.0 != here);
        self.left.retain(|l| l.0 != here);
        for n in doc.find_all("video").into_iter().take(MAX_VIDEOS) {
            let Some(e) = doc.element(n) else { continue };
            let Some(link) = crate::video_src(doc, n).and_then(|s| base.join(s.trim()).ok()) else { continue };
            let ok = |l: &Url| (security != Security::Secure || l.scheme() == "https") && matches!(l.scheme(), "http" | "https");
            if !ok(&link) || self.blocker.as_mut().is_some_and(|b| matches!(b.check(&link, page_host, crate::adblock::Kind::Media), crate::adblock::Verdict::Block(_))) {
                continue;
            }
            let poster = e.attr("poster").and_then(|p| base.join(p.trim()).ok()).filter(ok);
            let poster = poster.and_then(|p| get_sw(client, sw, &p).ok()).filter(|r| (200..300).contains(&r.status)).and_then(|r| crate::image::decode(&r.body));
            // Senza memoria per un altro video resta la locandina: meglio che fermare il sistema.
            let r = if crate::video::roomy() { get_sw(client, sw, &link).ok() } else { None };
            let Some(r) = r else {
                if let Some(p) = poster {
                    images.insert(link.to_string(), p);
                }
                continue;
            };
            if !(200..300).contains(&r.status) || r.body.len() > MAX_VIDEO_BYTES {
                if let Some(p) = poster {
                    images.insert(link.to_string(), p);
                }
                continue;
            }
            match crate::video::Player::open(link.to_string(), &r.body) {
                Some(mut p) => {
                    // L'avvio automatico è sempre muto, come nei browser: il suono parte col clic.
                    p.playing = e.attr("autoplay").is_some();
                    p.sound = false;
                    if e.attr("muted").is_some() {
                        p.audio = None;
                    }
                    p.looped = e.attr("loop").is_some();
                    match (poster.filter(|_| !p.playing), &p.movie.shot) {
                        (Some(i), _) => images.insert(link.to_string(), i),
                        (_, Some(f)) => images.insert(link.to_string(), f.clone()),
                        _ => {}
                    }
                    self.videos.push((here.clone(), p));
                }
                None => {
                    if let Some(p) = poster {
                        images.insert(link.to_string(), p);
                    }
                }
            }
        }
    }

    /// Chiude i video delle pagine che non si vedono (`going`: la pagina che arriva, se non è ancora nella scheda): un
    /// lettore tiene il file e i fotogrammi del decoder, e a tenerli per ogni pagina visitata la memoria finisce.
    fn leave_videos(&mut self, going: Option<&str>) {
        /// Pagine lasciate di cui resta anche l'ultimo fotogramma, finché non si riaprono.
        const SHOTS: usize = 6;
        const LEFT: usize = 100;
        let here = String::from(page_of(going.or(self.tab().current().map(|e| e.url.as_str())).unwrap_or("")));
        let gone: Vec<_> = self.videos.extract_if(.., |v| v.0 != here).map(|(page, p)| (page, p.src, p.pos)).collect();
        if gone.is_empty() {
            return;
        }
        self.left.retain(|l| gone.iter().all(|g| g.0 != l.0));
        self.left.extend(gone);
        self.left.drain(..self.left.len().saturating_sub(LEFT));
        let shots = if crate::video::crowded() { 0 } else { SHOTS };
        for (page, src, _) in self.left.iter().rev().skip(shots) {
            self.tabs.iter_mut().flat_map(|t| &mut t.entries).filter(|e| page_of(&e.url) == page).for_each(|e| e.images.remove(src));
        }
    }

    /// La pagina davanti aveva dei video, chiusi quando la si è lasciata: li riapre `wake_videos`.
    pub fn videos_left(&self) -> bool {
        self.tab().current().is_some_and(|e| self.left.iter().any(|l| l.0 == page_of(&e.url)))
    }

    /// Riapre, scaricandoli di nuovo, i video della pagina davanti, al punto in cui erano.
    pub fn wake_videos<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure) {
        let Some(e) = self.tab().current() else { return };
        let here = String::from(page_of(&e.url));
        let (base, security, mut images, doc) = (Url::parse(&e.url), e.security, e.images.clone(), crate::html::parse(&e.source));
        let mut at: Vec<_> = self.left.extract_if(.., |l| l.0 == here).collect();
        let Ok(base) = base else { return };
        let saved = self.enter_private(client);
        let sw = self.sw_of(&base.origin());
        self.fetch_videos(client, sw.as_ref(), security, &base.host_str(), &doc, &base, &mut images);
        self.exit_private(client, saved);
        for (_, p) in self.videos.iter_mut().filter(|v| v.0 == here) {
            // Nell'ordine della pagina: lo stesso file può esserci due volte.
            p.pos = at.iter().position(|l| l.1 == p.src).map_or(0, |i| at.remove(i).2);
        }
        let t = self.tab_mut();
        t.entries[t.index].images = images;
        self.relayout(measure);
    }

    /// La finestra non si vede: i decoder si spengono e, se i file aperti sono troppi, si lasciano anche quelli.
    pub fn rest_videos(&mut self) {
        if crate::video::crowded() {
            self.leave_videos(Some(""));
        }
        self.videos.iter_mut().for_each(|v| v.1.rest());
    }

    /// Fa avanzare di `dt` ms i video della pagina davanti; `true` se c'è un fotogramma nuovo.
    pub fn play(&mut self, dt: u32) -> bool {
        let Some(url) = self.tab().current().map(|e| String::from(page_of(&e.url))) else { return false };
        // Se uno che deve andare aspetta la memoria, la cedono quelli in pausa.
        if self.videos.iter().any(|(_, p)| p.playing && p.resting()) {
            self.videos.iter_mut().filter(|v| !v.1.playing).for_each(|v| v.1.rest());
        }
        let mut changed = false;
        let tab = &mut self.tabs[self.active];
        let e = &mut tab.entries[tab.index];
        for (_, p) in self.videos.iter_mut().filter(|v| v.0 == url) {
            if let (true, Some(f)) = (p.advance(dt), &p.movie.shot) {
                e.images.replace(&p.src, f.clone());
                changed = true;
            }
        }
        changed
    }

    /// Avvia o ferma il video `src` della pagina davanti.
    pub fn toggle_video(&mut self, src: &str) -> bool {
        let url = self.tab().current().map(|e| String::from(page_of(&e.url))).unwrap_or_default();
        let Some(p) = self.videos.iter_mut().find(|v| v.0 == url && v.1.src == src) else { return false };
        p.1.playing = !p.1.playing;
        p.1.sound |= p.1.playing;
        true
    }

    /// Il video che si sente nella pagina davanti: il primo col suono, gli altri restano muti.
    pub fn suona(&mut self) -> Option<&mut crate::video::Player> {
        let url = self.tab().current().map(|e| String::from(page_of(&e.url)))?;
        self.videos.iter_mut().find(|v| v.0 == url && v.1.playing && !v.1.resting() && v.1.sound && v.1.audio.is_some()).map(|v| &mut v.1)
    }

    /// Caratteri e immagini di sfondo, che si conoscono solo dopo il layout: scaricati, si rifà.
    /// Ogni giro può scoprirne altri.
    fn fetch_needed<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure) {
        let mut asked: Vec<String> = Vec::new();
        for _ in 0..3 {
            let tab = self.tab();
            let (Some(page), Some(e)) = (tab.page.as_ref(), tab.current()) else { return };
            let Ok(base) = Url::parse(&e.url) else { return };
            let mut links: Vec<String> = Vec::new();
            let mut want = |p: &Paint| {
                if let Paint::Image { src, .. } = p {
                    if e.images.find(src).is_none() && !links.contains(src) && !asked.contains(src) {
                        links.push(src.clone());
                    }
                }
            };
            for it in &page.items {
                match it {
                    Item::Fill { paint, .. } => want(paint),
                    Item::Layer { spec: Some(l) } => l.mask.iter().for_each(|m| want(&m.1)),
                    _ => {}
                }
            }
            let fonts = e.images.fonts.wanted();
            if links.is_empty() && fonts.is_empty() {
                return;
            }
            asked.extend(links.iter().cloned());
            let (security, mut images, host) = (e.security, e.images.clone(), base.host_str());
            let sw = self.sw_of(&base.origin());
            for (i, src) in fonts {
                // La prima sorgente che risponde e si apre.
                let font = src.iter().filter(|_| images.fonts.loaded() < MAX_FONTS).find_map(|u| {
                    let data = match crate::url::data(u) {
                        Some(d) => d.1,
                        None => self.resource(client, sw.as_ref(), security, &host, &base.join(u).ok()?, crate::adblock::Kind::Font)?.body,
                    };
                    Font::open(crate::font::sfnt(&data, MAX_FONT_BYTES)?)
                });
                images.fonts.settle(i, font);
            }
            self.fetch_images(client, sw.as_ref(), security, &host, links, &mut images, measure);
            let t = self.tab_mut();
            t.entries[t.index].images = images;
            self.relayout(measure);
        }
    }

    fn show_internal(&mut self, url: &str, html: &str, measure: &dyn TextMeasure) {
        let doc = crate::html::parse(html);
        let e = Entry {
            url: url.to_string(),
            title: doc.title().unwrap_or_default(),
            theme: doc.theme_color(),
            source: html.to_string(),
            css: alloc::vec![INTERNAL_CSS.to_string()],
            security: Security::Internal,
            scroll: 0.0,
            images: ImageCache::default(),
        };
        self.push_entry(e, measure);
    }

    fn push_entry(&mut self, e: Entry, measure: &dyn TextMeasure) {
        if !e.url.starts_with("about:") && !self.tab().private {
            self.history.push((e.url.clone(), e.title.clone()));
            if self.history.len() > MAX_HISTORY {
                self.history.remove(0);
            }
        }
        let tab = self.tab_mut();
        if !tab.entries.is_empty() {
            tab.entries.truncate(tab.index + 1);
        }
        tab.entries.push(e);
        tab.index = tab.entries.len() - 1;
        tab.focus = None;
        self.tabs[self.active].js = self.pending_js.take();
        self.relayout(measure);
    }

    /// Ricalcola il layout della scheda attiva (dopo navigazione o ridimensionamento).
    pub fn relayout(&mut self, measure: &dyn TextMeasure) {
        self.leave_videos(None);
        let vp = self.viewport;
        let state = self.state.clone();
        let tab = &mut self.tabs[self.active];
        let Some(e) = tab.entries.get(tab.index) else {
            tab.page = None;
            return;
        };
        let base = Url::parse(&e.url).ok();
        let reader = if tab.reader { crate::reader::reader_html(&crate::html::parse(&e.source)) } else { None };
        tab.reader = reader.is_some();
        let (src, css): (&str, Vec<&str>) = match &reader {
            Some(r) => (r.as_str(), alloc::vec![READER_CSS]),
            None => (e.source.as_str(), e.css.iter().map(String::as_str).chain(tab.js.is_some().then_some(LIVE_CSS)).chain(self.scripts.then_some(NOSCRIPT_CSS)).collect()),
        };
        let (_, mut page) = crate::render_html_with_images(src, base.as_ref(), &css, &e.images, vp, measure, &state);
        if let Some(old) = tab.page.as_ref().filter(|_| tab.address == e.url) {
            page.carry_transitions(old, self.clock);
        }
        tab.address = e.url.clone();
        tab.page = Some(page);
        let max = Self::max_scroll_of(tab, vp.1);
        let e = &mut tab.entries[tab.index];
        e.scroll = e.scroll.clamp(0.0, max);
    }

    /// Attiva o disattiva il modo Lettura della scheda attiva; `true` se ora è attivo
    /// (resta spento se la pagina non ha un testo principale da leggere).
    pub fn toggle_reader(&mut self, measure: &dyn TextMeasure) -> bool {
        let t = self.tab_mut();
        t.reader = !t.reader;
        self.relayout(measure);
        self.tab().reader
    }

    pub fn resize(&mut self, viewport: (f32, f32), measure: &dyn TextMeasure) {
        self.viewport = viewport;
        self.relayout(measure);
    }

    pub fn back(&mut self, measure: &dyn TextMeasure) -> bool {
        if !self.tab().can_back() {
            return false;
        }
        self.tab_mut().index -= 1;
        (self.tab_mut().js, self.tab_mut().focus) = (None, None);
        self.relayout(measure);
        true
    }

    pub fn forward(&mut self, measure: &dyn TextMeasure) -> bool {
        if !self.tab().can_forward() {
            return false;
        }
        self.tab_mut().index += 1;
        self.relayout(measure);
        true
    }

    /// Ricarica dalla rete la voce corrente (sostituendola).
    pub fn reload<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure) {
        let Some(e) = self.tab().current() else { return };
        let Ok(url) = Url::parse(&e.url) else { return };
        let scroll = e.scroll;
        if url.scheme() == "about" {
            return self.relayout(measure);
        }
        // Si toglie la voce e la si ricarica nella stessa posizione.
        let tab = self.tab_mut();
        tab.entries.truncate(tab.index);
        tab.index = tab.index.saturating_sub(1);
        self.navigate(client, measure, url);
        if let Some(e) = self.tab_mut().entries.last_mut() {
            e.scroll = scroll;
        }
        self.relayout(measure);
    }

    // --- Scorrimento e clic ----------------------------------------------------------------------

    fn max_scroll_of(tab: &Tab, vh: f32) -> f32 {
        tab.page.as_ref().map_or(0.0, |p| (p.height - vh).max(0.0))
    }

    pub fn scroll(&self) -> f32 {
        self.tab().current().map_or(0.0, |e| e.scroll)
    }

    /// Da dove si guarda la pagina della scheda attiva.
    pub fn view(&self) -> View<'_> {
        View { scroll: self.scroll(), inner: &self.tab().inner, height: self.viewport.1 }
    }

    pub fn scroll_by(&mut self, dy: f32) {
        let max = Self::max_scroll_of(self.tab(), self.viewport.1);
        let tab = self.tab_mut();
        if let Some(e) = tab.entries.get_mut(tab.index) {
            e.scroll = (e.scroll + dy).clamp(0.0, max);
        }
    }

    /// Rotella sul punto `(x, y)` della finestra: muove il riquadro interno che può ancora scorrere
    /// (vero) o la pagina.
    pub fn wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        let v = self.view();
        let Some(s) = self.tab().page.as_ref().and_then(|p| p.scroller_at(x, y + v.scroll, &v, dx, dy)) else {
            self.scroll_by(dy);
            return false;
        };
        let (at, max, n) = (v.of(s), s.max(), s.node);
        let to = (if s.axes.0 { (at.0 + dx).clamp(0.0, max.0) } else { at.0 }, if s.axes.1 { (at.1 + dy).clamp(0.0, max.1) } else { at.1 });
        let inner = &mut self.tab_mut().inner;
        inner.retain(|i| i.0 != n);
        inner.push((n, to.0, to.1));
        true
    }

    pub fn page_down(&mut self) {
        self.scroll_by(self.viewport.1 * 0.9);
    }

    pub fn page_up(&mut self) {
        self.scroll_by(-self.viewport.1 * 0.9);
    }

    /// Clic nel contenuto (coordinate della finestra): segue un collegamento se c'è.
    pub fn click<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure, x: f32, y: f32) -> bool {
        let v = self.view();
        let href = self.tab().page.as_ref().and_then(|p| p.link_in(x, y + v.scroll, &v)).map(String::from);
        if let Some(id) = href.as_deref().and_then(|h| h.strip_prefix("hk:")).and_then(|k| k.parse().ok()) {
            return self.activate(client, measure, id);
        }
        if let Some(v) = href.as_deref().and_then(|h| h.strip_prefix("video:")) {
            return self.toggle_video(&String::from(v));
        }
        self.tab_mut().focus = None;
        match href.and_then(|h| Url::parse(&h).ok()) {
            Some(u) if matches!(u.scheme(), "http" | "https" | "about") => {
                self.navigate(client, measure, u);
                true
            }
            _ => false,
        }
    }

    /// Clic su un elemento vivo `id`: fuoco ai campi, spunta alle caselle, evento `click` agli
    /// script, poi (se nessuno l'ha impedito) invio del modulo o il collegamento.
    /// Opzioni di un `<select>` della pagina viva e quella scelta; `None` se `id` non è un select.
    pub fn options(&self, id: usize) -> Option<(Vec<String>, usize)> {
        let it = self.tab().js.as_ref()?;
        (it.doc.element(id)?.name == "select").then_some(())?;
        let opts = it.doc.find_all_in(id, "option");
        let sel = opts.iter().position(|&o| it.doc.element(o).is_some_and(|x| x.attr("selected").is_some())).unwrap_or(0);
        Some((opts.iter().map(|&o| String::from(it.doc.text_content(o).trim())).collect(), sel))
    }

    /// `id` è un campo per mandare un file (`<input type=file>`).
    pub fn is_file_input(&self, id: usize) -> bool {
        self.tab().js.as_ref().and_then(|it| it.doc.element(id)).is_some_and(|e| e.name == "input" && e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("file")))
    }

    /// Mette il file `name` nel campo `id`: il nome si vede nel campo e il contenuto parte col modulo.
    pub fn attach(&mut self, measure: &dyn TextMeasure, id: usize, name: &str, data: Vec<u8>) {
        let Some(mut it) = self.tab_mut().js.take() else { return };
        set_attr(&mut it.doc, id, "value", Some(name));
        for ev in ["input", "change"] {
            crate::js::dom::dispatch(&mut it, id, ev, None);
        }
        let tab = self.tab_mut();
        tab.uploads.retain(|u| u.0 != id);
        tab.uploads.push((id, String::from(name), data));
        tab.js = Some(it);
        self.refresh_live(measure);
    }

    /// Sceglie l'opzione `k` del `<select>` `id` e manda `input` e `change` agli script.
    pub fn choose(&mut self, measure: &dyn TextMeasure, id: usize, k: usize) {
        let Some(mut it) = self.tab_mut().js.take() else { return };
        for (i, o) in it.doc.find_all_in(id, "option").into_iter().enumerate() {
            set_attr(&mut it.doc, o, "selected", (i == k).then_some(""));
        }
        for ev in ["input", "change"] {
            crate::js::dom::dispatch(&mut it, id, ev, None);
        }
        let _ = it.run_micro();
        self.tab_mut().js = Some(it);
        self.refresh_live(measure);
    }

    pub fn activate<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure, id: usize) -> bool {
        let Some(mut it) = self.tab_mut().js.take() else { return false };
        let Some(e) = it.doc.element(id) else {
            self.tab_mut().js = Some(it);
            return false;
        };
        let (name, ty) = (e.name.clone(), e.attr("type").unwrap_or("").to_ascii_lowercase());
        let field = name == "textarea" || (name == "input" && !matches!(ty.as_str(), "submit" | "button" | "reset" | "checkbox" | "radio" | "image" | "hidden" | "file"));
        self.tab_mut().focus = field.then_some(id);
        if name == "input" && (ty == "checkbox" || ty == "radio") {
            let on = ty == "radio" || e.attr("checked").is_none();
            if ty == "radio" {
                let group = e.attr("name").map(String::from);
                for n in it.doc.find_all("input") {
                    if it.doc.element(n).is_some_and(|o| o.attr("type") == Some("radio") && o.attr("name").map(String::from) == group) {
                        set_attr(&mut it.doc, n, "checked", None);
                    }
                }
            }
            set_attr(&mut it.doc, id, "checked", on.then_some(""));
        }
        let (base, secure) = self.tab().current().map_or((None, false), |e| (Url::parse(&e.url).ok(), e.security == Security::Secure));
        let sw = base.as_ref().and_then(|b| self.sw_of(&b.origin()));
        let ok = match &base {
            Some(b) => {
                let blocker = &mut self.blocker;
                crate::js::with_net(&mut it, &mut |it: &mut crate::js::Interp| pump_once(client, blocker, it, b, secure, sw.as_ref()), |it| crate::js::dom::dispatch(it, id, "click", None))
            }
            None => crate::js::dom::dispatch(&mut it, id, "click", None),
        };
        let _ = it.run_micro();
        let _ = it.run_timers(50);
        self.pump_tab(client, &mut it);
        let submit = (name == "button" && !matches!(ty.as_str(), "button" | "reset")) || (name == "input" && matches!(ty.as_str(), "submit" | "image"));
        let mut req = None;
        if ok && submit {
            req = self.form_request(&mut it, id);
        } else if ok && !field {
            let base = self.tab().current().and_then(|e| Url::parse(&e.url).ok());
            req = ancestor(&it.doc, id, "a").and_then(|a| it.doc.element(a)?.attr("href").map(String::from)).and_then(|h| Url::parse_with_base(&h, base.as_ref()).ok()).map(crate::http::Request::get);
        }
        self.tab_mut().js = Some(it);
        match req {
            Some(r) => self.load(client, measure, r),
            None => {
                self.refresh_live(measure);
                self.fetch_needed(client, measure);
            }
        }
        true
    }

    /// Richiesta dell'invio del modulo che contiene `from` (evento `submit` agli script prima):
    /// campi `name=valore` in `application/x-www-form-urlencoded`, GET nell'indirizzo o POST.
    fn form_request(&self, it: &mut crate::js::Interp, from: usize) -> Option<crate::http::Request> {
        let form = ancestor(&it.doc, from, "form")?;
        if !crate::js::dom::dispatch(it, form, "submit", None) {
            return None;
        }
        let mut fields: Vec<(String, String, Option<Vec<u8>>)> = Vec::new();
        for n in it.doc.descendants(form) {
            let Some(e) = it.doc.element(n) else { continue };
            let (Some(k), false) = (e.attr("name"), e.attr("disabled").is_some()) else { continue };
            let ty = e.attr("type").unwrap_or("").to_ascii_lowercase();
            let v = match e.name.as_str() {
                "input" if matches!(ty.as_str(), "checkbox" | "radio") && e.attr("checked").is_none() => continue,
                "input" if matches!(ty.as_str(), "submit" | "image" | "button" | "reset") && n != from => continue,
                "input" if matches!(ty.as_str(), "checkbox" | "radio") => String::from(e.attr("value").unwrap_or("on")),
                "input" | "button" => String::from(e.attr("value").unwrap_or("")),
                "textarea" => it.doc.text_content(n),
                "select" => {
                    let opts = it.doc.find_all_in(n, "option");
                    let o = opts.iter().copied().find(|&o| it.doc.element(o).is_some_and(|x| x.attr("selected").is_some())).or(opts.first().copied());
                    o.map(|o| it.doc.element(o).and_then(|x| x.attr("value").map(String::from)).unwrap_or_else(|| it.doc.text_content(o))).unwrap_or_default()
                }
                _ => continue,
            };
            if e.name == "button" && n != from {
                continue;
            }
            let file = (ty == "file").then(|| self.tab().uploads.iter().find(|u| u.0 == n).map(|u| u.2.clone()).unwrap_or_default());
            fields.push((String::from(k), v, file));
        }
        let body = fields.iter().map(|(k, v, _)| alloc::format!("{}={}", form_enc(k), form_enc(v))).collect::<Vec<_>>().join("&");
        let fe = it.doc.element(form)?;
        let multi = fe.attr("enctype").is_some_and(|t| t.eq_ignore_ascii_case("multipart/form-data"));
        let base = self.tab().current().and_then(|e| Url::parse(&e.url).ok());
        let mut url = Url::parse_with_base(fe.attr("action").unwrap_or(""), base.as_ref()).ok()?;
        if fe.attr("method").is_some_and(|m| m.eq_ignore_ascii_case("post")) {
            let mut r = crate::http::Request::get(url);
            r.method = String::from("POST");
            if multi {
                // multipart/form-data: un pezzo per campo, i file col loro nome e i loro byte.
                const B: &str = "----HaikuOSconfine7d1f";
                for (k, v, file) in &fields {
                    let disp = match file {
                        Some(_) => alloc::format!("form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: application/octet-stream", k.replace('"', "%22"), v.replace('"', "%22")),
                        None => alloc::format!("form-data; name=\"{}\"", k.replace('"', "%22")),
                    };
                    r.body.extend(alloc::format!("--{B}\r\nContent-Disposition: {disp}\r\n\r\n").bytes());
                    r.body.extend_from_slice(file.as_deref().unwrap_or(v.as_bytes()));
                    r.body.extend(b"\r\n");
                }
                r.body.extend(alloc::format!("--{B}--\r\n").bytes());
                r.headers.set("Content-Type", &alloc::format!("multipart/form-data; boundary={B}"));
            } else {
                r.headers.set("Content-Type", "application/x-www-form-urlencoded");
                r.body = body.into_bytes();
            }
            Some(r)
        } else {
            url.set_query(Some(&body));
            Some(crate::http::Request::get(url))
        }
    }

    /// Scrive nel campo col fuoco (`\u{8}` cancella l'ultimo carattere); evento `input` agli script.
    pub fn type_text(&mut self, measure: &dyn TextMeasure, text: &str) -> bool {
        let tab = self.tab_mut();
        let (Some(id), Some(it)) = (tab.focus, tab.js.as_mut()) else { return false };
        let Some(e) = it.doc.element(id) else { return false };
        let area = e.name == "textarea";
        let mut v = if area { it.doc.text_content(id) } else { String::from(e.attr("value").unwrap_or("")) };
        for c in text.chars() {
            if c == '\u{8}' {
                v.pop();
            } else {
                v.push(c);
            }
        }
        if area {
            for c in it.doc.children(id).to_vec() {
                it.doc.detach(c);
            }
            let t = it.doc.create(crate::dom::NodeData::Text(v));
            it.doc.append(id, t);
        } else {
            set_attr(&mut it.doc, id, "value", Some(&v));
        }
        crate::js::dom::dispatch(it, id, "input", None);
        self.refresh_live(measure);
        true
    }

    /// Invio nel campo col fuoco: invia il suo modulo.
    pub fn submit_focus<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure) -> bool {
        let Some(id) = self.tab().focus else { return false };
        let Some(mut it) = self.tab_mut().js.take() else { return false };
        let req = self.form_request(&mut it, id);
        self.tab_mut().js = Some(it);
        match req {
            Some(r) => self.load(client, measure, r),
            None => {
                self.refresh_live(measure);
                self.fetch_needed(client, measure);
            }
        }
        true
    }

    /// Esegue i `fetch` in attesa della scheda attiva (dopo `type_text`, che non ha la rete); `true`
    /// se ce n'erano.
    pub fn pump<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure) -> bool {
        let Some(mut it) = self.tab_mut().js.take() else { return false };
        let any = !it.requests.is_empty();
        self.pump_tab(client, &mut it);
        self.tab_mut().js = Some(it);
        if any {
            self.refresh_live(measure);
            self.fetch_needed(client, measure);
        }
        any
    }

    fn pump_tab<C: Connector>(&mut self, client: &mut Client<C>, it: &mut crate::js::Interp) {
        let Some(e) = self.tab().current() else { return };
        let (Ok(base), secure) = (Url::parse(&e.url), e.security == Security::Secure) else { return };
        let sw = self.sw_of(&base.origin());
        pump(client, &mut self.blocker, it, &base, secure, sw.as_ref());
        if let Some(s) = self.store_of(&base.origin()) {
            crate::sw::install_pending(client, &s);
        }
    }

    /// Ridisegna la pagina viva dopo un cambio del suo documento (script, campi).
    pub fn refresh_live(&mut self, measure: &dyn TextMeasure) {
        let tab = self.tab_mut();
        let focus = tab.focus;
        let (Some(it), Some(e)) = (tab.js.as_mut(), tab.entries.get_mut(tab.index)) else { return };
        e.source = live_source(it, focus);
        e.title = it.doc.title().unwrap_or_default();
        let log = core::mem::take(&mut it.log);
        self.console.extend(log);
        self.relayout(measure);
    }

    fn about_page(&self, which: &str) -> String {
        match which {
            "history" => {
                let mut s = String::from("<title>Cronologia</title><h1>Cronologia</h1><ol>");
                for (u, t) in self.history.iter().rev().take(100) {
                    let label = if t.is_empty() { u } else { t };
                    s.push_str(&alloc::format!("<li><a href=\"{}\">{}</a></li>", escape_html(u), escape_html(label)));
                }
                s.push_str("</ol>");
                s
            }
            "blank" => String::from("<title></title>"),
            _ => {
                let mut s = String::from("<title>Pagina iniziale</title><h1>HaikuOS Web</h1><h2>Segnalibri</h2><ul>");
                if self.bookmarks.is_empty() {
                    s.push_str("<li>Nessun segnalibro.</li>");
                }
                for b in &self.bookmarks {
                    let label = if b.title.is_empty() { &b.url } else { &b.title };
                    s.push_str(&alloc::format!("<li><a href=\"{}\">{}</a></li>", escape_html(&b.url), escape_html(label)));
                }
                s.push_str("</ul><p><a href=\"about:history\">Cronologia</a></p><p><small>Emoji: Twemoji, © Twitter e collaboratori, CC-BY 4.0.</small></p>");
                s
            }
        }
    }
}

/// `GET` che passa prima dal service worker dell'origine (se c'è), poi dalla rete.
/// Rende assoluti gli `url()` di un foglio esterno: nel documento varrebbero rispetto alla pagina.
fn rebase_urls(css: &str, base: &Url) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("url(") {
        out.push_str(&rest[..i + 4]);
        rest = &rest[i + 4..];
        let Some(end) = rest.find(')') else { break };
        let raw = rest[..end].trim().trim_matches(|c| c == '"' || c == '\'');
        match base.join(raw) {
            Ok(u) if !raw.starts_with("data:") && !raw.starts_with('#') => {
                out.push('"');
                out.push_str(&u.to_string().replace('"', "%22"));
                out.push('"');
            }
            _ => out.push_str(&rest[..end]),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn get_sw<C: Connector>(client: &mut Client<C>, sw: Option<&crate::storage::Shared>, url: &Url) -> Result<Response, HttpError> {
    match sw.and_then(|s| crate::sw::respond(client, s, url, "GET")) {
        Some(r) => Ok(r),
        None => client.get(url),
    }
}

/// Esegue i `fetch` della pagina con la rete del browser: stesse regole del resto (niente http in
/// pagine https, blocco come `Xhr`), al massimo 32 per giro; poi fa girare le promesse e i timer.
fn pump<C: Connector>(client: &mut Client<C>, blocker: &mut Option<crate::adblock::Blocker>, it: &mut crate::js::Interp, base: &Url, secure: bool, sw: Option<&crate::storage::Shared>) {
    for _ in 0..4 {
        if it.requests.is_empty() {
            break;
        }
        pump_once(client, blocker, it, base, secure, sw);
        let _ = it.run_micro();
        let _ = it.run_timers(50);
    }
}

/// Un giro: le richieste in attesa (al massimo 32) e le loro risposte, senza far girare le promesse.
pub(crate) fn pump_once<C: Connector>(client: &mut Client<C>, blocker: &mut Option<crate::adblock::Blocker>, it: &mut crate::js::Interp, base: &Url, secure: bool, sw: Option<&crate::storage::Shared>) {
    let host = base.host_str();
    {
        for f in core::mem::take(&mut it.requests).into_iter().take(32) {
            let link = Url::parse_with_base(&f.url, Some(base)).ok().filter(|l| matches!(l.scheme(), "http" | "https") && (!secure || l.scheme() == "https"));
            // il worker risponde per primo (salvo la richiesta di aggiornamento del worker stesso)
            let bypass = f.headers.iter().any(|h| h.0.eq_ignore_ascii_case("x-hk-bypass"));
            if let (Some(s), Some(l), false) = (sw, link.as_ref(), bypass) {
                if let Some(p) = crate::sw::dispatch(client, s, l, &f.method) {
                    crate::js::fetch::respond(it, &f, Some(p));
                    continue;
                }
            }
            let blocked = link.as_ref().is_some_and(|l| blocker.as_mut().is_some_and(|b| matches!(b.check(l, &host, crate::adblock::Kind::Xhr), crate::adblock::Verdict::Block(_))));
            let res = link.filter(|_| !blocked).and_then(|l| {
                let mut req = crate::http::Request::get(l);
                req.method = f.method.clone();
                for (k, v) in f.headers.iter().filter(|h| !h.0.eq_ignore_ascii_case("x-hk-bypass")) {
                    req.headers.set(k, v);
                }
                req.body = f.body.clone().into_bytes();
                let r = client.send(req).ok()?;
                let body = decode_text(&r.body, r.charset().as_deref());
                Some((r.status, r.url.to_string(), r.headers.0.clone(), body))
            });
            crate::js::fetch::respond(it, &f, res);
        }
    }
}

/// Campo col fuoco nella pagina viva.
/// Con gli script accesi `<noscript>` non si mostra (HTML §4.12.2).
const NOSCRIPT_CSS: &str = "noscript{display:none!important}";
const LIVE_CSS: &str = "[data-hkf]{border:2px solid #2b59e8}";

/// Imposta o toglie (`None`) un attributo dell'elemento `id`.
fn set_attr(doc: &mut crate::dom::Document, id: usize, name: &str, v: Option<&str>) {
    let Some(e) = doc.element_mut(id) else { return };
    e.attrs.retain(|a| a.name != name);
    if let Some(v) = v {
        e.attrs.push(crate::html::tokenizer::Attribute { name: name.into(), value: v.into() });
    }
}

/// Primo antenato (o se stesso) con questo nome.
fn ancestor(doc: &crate::dom::Document, mut n: usize, name: &str) -> Option<usize> {
    loop {
        if doc.element(n).is_some_and(|e| e.name == name) {
            return Some(n);
        }
        n = doc.parent(n)?;
    }
}

/// `application/x-www-form-urlencoded`: spazi in `+`, il resto fuori da `*-._` in %XX.
fn form_enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => o.push(b as char),
            b' ' => o.push('+'),
            _ => o.push_str(&alloc::format!("%{b:02X}")),
        }
    }
    o
}

/// Sorgente della pagina viva: marca con `data-hk` gli elementi che rispondono al clic (campi,
/// pulsanti, ascoltatori), col `data-hkf` il campo col fuoco, e la serializza.
fn live_source(it: &mut crate::js::Interp, focus: Option<usize>) -> String {
    use crate::dom::Document;
    let mut ids: Vec<usize> = it.listeners.iter().map(|l| l.node).filter(|&n| n != crate::js::dom::WINDOW && n != Document::ROOT).collect();
    ids.extend(it.doc.descendants(Document::ROOT).into_iter().filter(|&n| it.doc.element(n).is_some_and(|e| matches!(e.name.as_str(), "button" | "input" | "textarea" | "select") || e.attr("onclick").is_some())));
    for id in ids {
        set_attr(&mut it.doc, id, "data-hk", Some(&id.to_string()));
    }
    if let Some(f) = focus {
        set_attr(&mut it.doc, f, "data-hkf", Some(""));
    }
    let mut out = String::new();
    crate::js::dom::serialize(&it.doc, Document::ROOT, &mut out);
    if let Some(f) = focus {
        set_attr(&mut it.doc, f, "data-hkf", None);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_bar_interpretation() {
        let u = |s: &str| match interpret_input(s) {
            Input::Url(u) => u.to_string(),
            Input::Search(q) => alloc::format!("search:{q}"),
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
    fn charset_decoding() {
        assert_eq!(decode_text(&[0x63, 0x61, 0x66, 0xe8, 0x80], Some("windows-1252")), "cafè€");
        assert_eq!(decode_text("già".as_bytes(), None), "già");
        assert_eq!(decode_text(&[0xef, 0xbb, 0xbf, b'a'], Some("utf-8")), "a");
        assert_eq!(sniff_meta_charset(b"<meta charset=\"ISO-8859-1\">").as_deref(), Some("iso-8859-1"));
        assert_eq!(sniff_meta_charset(b"<meta http-equiv=Content-Type content='text/html; charset=windows-1252'>").as_deref(), Some("windows-1252"));
    }
}
