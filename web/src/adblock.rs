//! Blocco di pubblicità e traccianti prima della richiesta. Legge le liste nel formato usato da
//! EasyList e uBlock Origin (filtri di rete e filtri estetici) e decide su ogni richiesta; i filtri
//! estetici diventano un foglio di stile `display: none`. Sans-IO, `no_std`.

use crate::url::Url;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Tipo di risorsa richiesta (le opzioni `$script`, `$image`... dei filtri).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Document,
    Subdocument,
    Script,
    Image,
    Stylesheet,
    Font,
    Media,
    Xhr,
    Other,
}

impl Kind {
    fn bit(self) -> u16 {
        1 << self as u16
    }
}
const ALL_KINDS: u16 = 0x1FF & !1; // tutto tranne il documento principale

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// Bloccata dal filtro numero `n` (indice in `rules`).
    Block(usize),
}

#[derive(Debug, Clone)]
struct Rule {
    /// Modello senza prefisso/suffisso d'àncora: testo con `*` e `^`.
    pat: String,
    /// `||`: inizia a un confine di dominio.
    domain_anchor: bool,
    /// `|` iniziale / finale.
    start: bool,
    end: bool,
    exception: bool,
    kinds: u16,
    /// `Some(true)` = solo terze parti, `Some(false)` = solo prima parte.
    third: Option<bool>,
    /// `domain=a.com|~b.com`
    on: Vec<String>,
    not_on: Vec<String>,
    important: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Blocker {
    rules: Vec<Rule>,
    /// Filtri `||host^...`: indice per host.
    by_host: BTreeMap<String, Vec<usize>>,
    /// Altri filtri: indice per un termine (≥ 3 caratteri alfanumerici); `generic` quelli senza.
    by_token: BTreeMap<String, Vec<usize>>,
    generic: Vec<usize>,
    /// (domini, selettore, eccezione): filtri estetici.
    cosmetic: Vec<(Vec<String>, String, bool)>,
    pub blocked: usize,
}

fn host_matches(host: &str, d: &str) -> bool {
    host == d || (host.len() > d.len() && host.ends_with(d) && host.as_bytes()[host.len() - d.len() - 1] == b'.')
}

/// Dominio registrabile approssimato: ultimi due livelli (tre per i secondi livelli comuni).
pub fn site_of(host: &str) -> String {
    let parts: Vec<&str> = host.split('.').collect();
    let n = parts.len();
    if n <= 2 {
        return host.to_string();
    }
    let sld = matches!(parts[n - 2], "co" | "com" | "org" | "net" | "gov" | "edu" | "ac") && parts[n - 1].len() == 2;
    let k = if sld { 3 } else { 2 };
    parts[n - k..].join(".")
}

fn tokens(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| t.len() >= 3)
}

impl Blocker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lista di base: i traccianti e le reti pubblicitarie più diffusi.
    pub fn with_defaults() -> Self {
        let mut b = Self::new();
        b.extend(include_str!("adblock_default.txt"));
        b
    }

    pub fn len(&self) -> usize {
        self.rules.len() + self.cosmetic.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Aggiunge una lista (una regola per riga; `!` e `[` iniziano un commento/intestazione).
    pub fn extend(&mut self, list: &str) {
        for line in list.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('!') || line.starts_with('[') {
                continue;
            }
            if let Some((i, exc)) = line.find("#@#").map(|i| (i, true)).or_else(|| line.find("##").map(|i| (i, false))) {
                let sel = &line[i + 2 + exc as usize..];
                // `#?#`, `#$#`, `##+js(` e simili: non supportati.
                if sel.is_empty() || sel.starts_with("+js(") || line[..i].contains("#$") {
                    continue;
                }
                let doms = line[..i].split(',').filter(|d| !d.is_empty()).map(|d| d.to_ascii_lowercase()).collect();
                self.cosmetic.push((doms, sel.to_string(), exc));
                continue;
            }
            self.add_network(line);
        }
    }

    fn add_network(&mut self, line: &str) {
        let (exception, line) = match line.strip_prefix("@@") {
            Some(r) => (true, r),
            None => (false, line),
        };
        let (pat, opts) = match line.rfind('$') {
            Some(i) if !line[i..].contains('/') || line[i..].contains('=') || line[i + 1..].chars().all(|c| c.is_ascii_alphabetic() || c == ',' || c == '~' || c == '-' || c == '_') => (&line[..i], &line[i + 1..]),
            _ => (line, ""),
        };
        let mut r = Rule { pat: String::new(), domain_anchor: false, start: false, end: false, exception, kinds: ALL_KINDS, third: None, on: Vec::new(), not_on: Vec::new(), important: false };
        let mut pos_kinds = 0u16;
        let mut neg_kinds = 0u16;
        for o in opts.split(',').filter(|o| !o.is_empty()) {
            let (neg, name) = match o.strip_prefix('~') {
                Some(n) => (true, n),
                None => (false, o),
            };
            let kind = match name {
                "script" => Some(Kind::Script),
                "image" => Some(Kind::Image),
                "stylesheet" | "css" => Some(Kind::Stylesheet),
                "font" => Some(Kind::Font),
                "media" => Some(Kind::Media),
                "xmlhttprequest" | "xhr" => Some(Kind::Xhr),
                "subdocument" | "frame" => Some(Kind::Subdocument),
                "document" | "doc" => Some(Kind::Document),
                "other" | "ping" | "websocket" | "object" => Some(Kind::Other),
                _ => None,
            };
            if let Some(k) = kind {
                if neg { neg_kinds |= k.bit() } else { pos_kinds |= k.bit() }
                continue;
            }
            match name {
                "third-party" | "3p" => r.third = Some(!neg),
                "first-party" | "1p" => r.third = Some(neg),
                "important" => r.important = true,
                _ if name.starts_with("domain=") => {
                    for d in name[7..].split('|').filter(|d| !d.is_empty()) {
                        match d.strip_prefix('~') {
                            Some(x) => r.not_on.push(x.to_ascii_lowercase()),
                            None => r.on.push(d.to_ascii_lowercase()),
                        }
                    }
                }
                // Opzioni che non sappiamo valutare: la regola si scarta (meglio non bloccare per errore).
                _ if name.starts_with("redirect") || name.starts_with("csp") || name.starts_with("removeparam") || name.starts_with("replace") || name == "popup" || name == "badfilter" => return,
                _ => {}
            }
        }
        if pos_kinds != 0 {
            r.kinds = pos_kinds;
        }
        r.kinds &= !neg_kinds;
        let mut p = pat;
        if let Some(x) = p.strip_prefix("||") {
            r.domain_anchor = true;
            p = x;
        } else if let Some(x) = p.strip_prefix('|') {
            r.start = true;
            p = x;
        }
        if let Some(x) = p.strip_suffix('|') {
            r.end = true;
            p = x;
        }
        // Espressioni regolari (`/.../`): non supportate.
        if p.len() > 1 && p.starts_with('/') && p.ends_with('/') {
            return;
        }
        r.pat = p.to_ascii_lowercase();
        if r.pat.is_empty() && r.on.is_empty() {
            return;
        }
        let idx = self.rules.len();
        if r.domain_anchor {
            let host: String = r.pat.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
            if !host.is_empty() && host.contains('.') {
                self.by_host.entry(host).or_default().push(idx);
                self.rules.push(r);
                return;
            }
        }
        match tokens(&r.pat).max_by_key(|t| t.len()) {
            Some(t) => self.by_token.entry(t.to_string()).or_default().push(idx),
            None => self.generic.push(idx),
        }
        self.rules.push(r);
    }

    /// Decide su una richiesta di `url` fatta dalla pagina `page_host`.
    pub fn check(&mut self, url: &Url, page_host: &str, kind: Kind) -> Verdict {
        let v = self.decide(url, page_host, kind);
        if matches!(v, Verdict::Block(_)) {
            self.blocked += 1;
        }
        v
    }

    fn decide(&self, url: &Url, page_host: &str, kind: Kind) -> Verdict {
        if !matches!(url.scheme(), "http" | "https" | "ws" | "wss") {
            return Verdict::Allow;
        }
        let full = url.as_string().to_ascii_lowercase();
        let host = url.host_str().to_ascii_lowercase();
        let page = page_host.to_ascii_lowercase();
        let third = !page.is_empty() && site_of(&host) != site_of(&page);
        let mut cands: Vec<usize> = Vec::new();
        // Host e suoi genitori (`a.b.c` → `a.b.c`, `b.c`).
        let mut h = host.as_str();
        loop {
            if let Some(v) = self.by_host.get(h) {
                cands.extend(v);
            }
            match h.split_once('.') {
                Some((_, rest)) if rest.contains('.') => h = rest,
                _ => break,
            }
        }
        for t in tokens(&full) {
            if let Some(v) = self.by_token.get(t) {
                cands.extend(v);
            }
        }
        cands.extend(&self.generic);
        cands.sort_unstable();
        cands.dedup();
        let (mut hit, mut exc, mut important) = (None, false, false);
        for i in cands {
            let r = &self.rules[i];
            if r.kinds & kind.bit() == 0 || r.third.map_or(false, |t| t != third) {
                continue;
            }
            if (!r.on.is_empty() && !r.on.iter().any(|d| host_matches(&page, d))) || r.not_on.iter().any(|d| host_matches(&page, d)) {
                continue;
            }
            if !pattern_matches(r, &full, &host) {
                continue;
            }
            if r.exception {
                exc = true;
            } else if hit.is_none() || r.important {
                hit = Some(i);
                important |= r.important;
            }
        }
        match hit {
            Some(i) if !exc || important => Verdict::Block(i),
            _ => Verdict::Allow,
        }
    }

    /// Foglio CSS dei filtri estetici per `host` (un selettore per regola: uno non valido non rovina gli altri).
    pub fn cosmetic_css(&self, host: &str) -> String {
        let host = host.to_ascii_lowercase();
        let applies = |doms: &[String]| doms.is_empty() || doms.iter().any(|d| host_matches(&host, d));
        let mut out = String::new();
        for (doms, sel, exc) in &self.cosmetic {
            if *exc || !applies(doms) {
                continue;
            }
            // Eccezione per lo stesso selettore su questo sito.
            if self.cosmetic.iter().any(|(d2, s2, e2)| *e2 && s2 == sel && applies(d2) && !d2.is_empty()) {
                continue;
            }
            out.push_str(sel);
            out.push_str("{display:none!important}\n");
        }
        out
    }
}

fn is_sep(c: u8) -> bool {
    !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'%'))
}

/// Il modello (con `*` e `^`) compare in `url` rispettando le àncore.
fn pattern_matches(r: &Rule, url: &str, host: &str) -> bool {
    let u = url.as_bytes();
    // Dove può cominciare la corrispondenza.
    let starts: Vec<usize> = if r.domain_anchor {
        let after = url.find("://").map_or(0, |i| i + 3);
        let hend = after + url[after..].find(|c| matches!(c, '/' | '?' | '#' | ':')).unwrap_or(url.len() - after);
        // Inizio dell'host e di ogni suo sottodominio.
        let mut v = alloc::vec![after];
        for (i, c) in url[after..hend].bytes().enumerate() {
            if c == b'.' {
                v.push(after + i + 1);
            }
        }
        let _ = host;
        v
    } else if r.start {
        alloc::vec![0]
    } else {
        (0..=u.len()).collect()
    };
    let p = r.pat.as_bytes();
    starts.into_iter().any(|s| match_here(p, u, s, r.end))
}

/// Corrispondenza a partire da `s`: `*` = qualsiasi sequenza, `^` = separatore o fine.
fn match_here(p: &[u8], u: &[u8], s: usize, end: bool) -> bool {
    fn go(p: &[u8], u: &[u8], i: usize, end: bool) -> bool {
        let Some(&c) = p.first() else { return !end || i == u.len() };
        match c {
            b'*' => (i..=u.len()).any(|k| go(&p[1..], u, k, end)),
            b'^' => {
                if i == u.len() {
                    return p.len() == 1 || go(&p[1..], u, i, end);
                }
                is_sep(u[i]) && go(&p[1..], u, i + 1, end)
            }
            _ => u.get(i) == Some(&c) && go(&p[1..], u, i + 1, end),
        }
    }
    go(p, u, s, end)
}
