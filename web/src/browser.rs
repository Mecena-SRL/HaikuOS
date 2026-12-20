//! Stato del browser senza interfaccia grafica: schede, cronologia avanti/indietro, segnalibri,
//! cronologia globale, barra degli indirizzi, scorrimento, indicatore di sicurezza.
//!
//! Il caricamento passa da un [`Connector`] (TCP/TLS forniti dal sistema). Le pagine interne
//! (`about:home`, `about:history`, errori, avvisi) sono HTML impaginato dallo stesso motore.
//! Politica di sicurezza: gli indirizzi senza schema si aprono in https; http resta possibile ma
//! la barra mostra "non sicuro"; un errore di certificato blocca la pagina senza scorciatoie.

use crate::css::selector::MatchState;
use crate::http::{Client, Connector, HttpError, Response};
use crate::image::ImageCache;
use crate::layout::{Page, TextMeasure};
use crate::url::Url;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const MAX_HISTORY: usize = 500;
/// Immagini scaricate al massimo per pagina.
pub const MAX_IMAGES: usize = 64;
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
}

impl Tab {
    fn new() -> Self {
        Self { entries: Vec::new(), index: 0, page: None, address: String::new(), editing: false, private: false, route: 0, reader: false }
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
    /// Blocco di pubblicità e traccianti, applicato prima di ogni richiesta (None = spento).
    pub blocker: Option<crate::adblock::Blocker>,
    /// Esegue gli script delle pagine (JavaScript in Rust, con tetti di passi e profondità).
    pub scripts: bool,
    /// Cookie e cache delle schede private (una sola sessione privata, cancellata con l'ultima scheda privata).
    pub private_cookies: Option<crate::net::CookieJar>,
    /// Uscita di `console` e errori degli script dell'ultima pagina caricata.
    pub console: Vec<String>,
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
            blocker: Some(crate::adblock::Blocker::with_defaults()),
            scripts: true,
            private_cookies: None,
            console: Vec::new(),
        }
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    // --- Schede -------------------------------------------------------------------------------

    pub fn new_tab(&mut self) -> usize {
        self.tabs.push(Tab::new());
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
        self.tabs.remove(i);
        if !self.tabs.iter().any(|t| t.private) {
            self.private_cookies = None;
        }
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new());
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
        // Percorso e riservatezza della scheda: cookie e cache privati si scambiano per la durata della richiesta.
        client.route = self.tab().route;
        let private = self.tab().private;
        let saved = if private {
            let jar = self.private_cookies.take().unwrap_or_else(crate::net::CookieJar::new);
            Some((core::mem::replace(&mut client.cookies, Some(jar)), client.cache.take()))
        } else {
            None
        };
        let entry = match client.get(&url) {
            Ok(resp) => self.entry_from_response(client, resp),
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
        if let Some((cookies, cache)) = saved {
            self.private_cookies = core::mem::replace(&mut client.cookies, cookies);
            client.cache = cache;
        }
        self.push_entry(entry, measure);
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

    fn entry_from_response<C: Connector>(&mut self, client: &mut Client<C>, resp: Response) -> Entry {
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
        let page_host = resp.url.host_str();
        self.console.clear();
        if self.scripts && ctype.starts_with("text/html") && doc.find("script").is_some() {
            let base = resp.url.clone();
            let blocker = &mut self.blocker;
            let mut fetch = |u: &str| -> Option<String> {
                let link = Url::parse_with_base(u, Some(&base)).ok()?;
                if !matches!(link.scheme(), "http" | "https") || (security == Security::Secure && link.scheme() != "https") {
                    return None;
                }
                if blocker.as_mut().is_some_and(|b| matches!(b.check(&link, &page_host, crate::adblock::Kind::Script), crate::adblock::Verdict::Block(_))) {
                    return None;
                }
                let r = client.get(&link).ok()?;
                (200..300).contains(&r.status).then(|| decode_text(&r.body, r.charset().as_deref()))
            };
            let mut it = crate::js::dom::run_scripts_at(doc, &resp.url.origin(), &mut fetch);
            doc = core::mem::take(&mut it.doc);
            self.console = core::mem::take(&mut it.log);
            let mut out = String::new();
            crate::js::dom::serialize(&doc, crate::dom::Document::ROOT, &mut out);
            source = out;
        }
        let mut css = Vec::new();
        if let Some(b) = &self.blocker {
            let c = b.cosmetic_css(&page_host);
            if !c.is_empty() {
                css.push(c);
            }
        }
        for link in crate::stylesheet_links(&doc, &resp.url) {
            if security == Security::Secure && link.scheme() != "https" {
                continue; // contenuto misto bloccato
            }
            if self.blocker.as_mut().is_some_and(|b| matches!(b.check(&link, &page_host, crate::adblock::Kind::Stylesheet), crate::adblock::Verdict::Block(_))) {
                continue;
            }
            if let Ok(r) = client.get(&link) {
                if (200..300).contains(&r.status) {
                    css.push(decode_text(&r.body, r.charset().as_deref()));
                }
            }
        }
        // Immagini: stesso vincolo sul contenuto misto, numero limitato per pagina.
        let mut images = ImageCache::default();
        for link in crate::image_links(&doc, &resp.url).into_iter().take(MAX_IMAGES) {
            if (security == Security::Secure && link.scheme() != "https") || !matches!(link.scheme(), "http" | "https") {
                continue;
            }
            if self.blocker.as_mut().is_some_and(|b| matches!(b.check(&link, &page_host, crate::adblock::Kind::Image), crate::adblock::Verdict::Block(_))) {
                continue;
            }
            if let Ok(r) = client.get(&link) {
                if (200..300).contains(&r.status) {
                    if let Some(img) = crate::image::decode(&r.body) {
                        images.insert(link.to_string(), img);
                    }
                }
            }
        }
        Entry { url: resp.url.to_string(), title: doc.title().unwrap_or_default(), theme: doc.theme_color(), source, css, security, scroll: 0.0, images }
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
        self.relayout(measure);
    }

    /// Ricalcola il layout della scheda attiva (dopo navigazione o ridimensionamento).
    pub fn relayout(&mut self, measure: &dyn TextMeasure) {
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
            None => (e.source.as_str(), e.css.iter().map(String::as_str).collect()),
        };
        let (_, page) = crate::render_html_with_images(src, base.as_ref(), &css, Some(&e.images), vp, measure, &state);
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

    pub fn scroll_by(&mut self, dy: f32) {
        let max = Self::max_scroll_of(self.tab(), self.viewport.1);
        let tab = self.tab_mut();
        if let Some(e) = tab.entries.get_mut(tab.index) {
            e.scroll = (e.scroll + dy).clamp(0.0, max);
        }
    }

    pub fn page_down(&mut self) {
        self.scroll_by(self.viewport.1 * 0.9);
    }

    pub fn page_up(&mut self) {
        self.scroll_by(-self.viewport.1 * 0.9);
    }

    /// Clic nel contenuto (coordinate della finestra): segue un collegamento se c'è.
    pub fn click<C: Connector>(&mut self, client: &mut Client<C>, measure: &dyn TextMeasure, x: f32, y: f32) -> bool {
        let scroll = self.scroll();
        let href = self.tab().page.as_ref().and_then(|p| p.link_at(x, y + scroll)).map(|s| s.to_string());
        match href.and_then(|h| Url::parse(&h).ok()) {
            Some(u) if matches!(u.scheme(), "http" | "https" | "about") => {
                self.navigate(client, measure, u);
                true
            }
            _ => false,
        }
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
                s.push_str("</ul><p><a href=\"about:history\">Cronologia</a></p><p><small>JavaScript non è supportato.</small></p>");
                s
            }
        }
    }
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
