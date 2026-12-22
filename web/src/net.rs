//! Politiche di rete sopra HTTP (sans-IO): cookie (RFC 6265bis), HSTS (RFC 6797) e cache HTTP
//! (RFC 9111, solo cache privata). L'ora arriva da fuori (secondi Unix): il sistema decide da dove.

use crate::http::{Headers, Response};
use crate::url::Url;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

// --- date HTTP ---------------------------------------------------------------------------------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `Sun, 06 Nov 1994 08:49:37 GMT` (e le varianti con `-` o anno a due cifre) → secondi Unix.
pub fn parse_http_date(s: &str) -> Option<u64> {
    let s = s.trim();
    let s = s.split_once(',').map_or(s, |(_, r)| r).trim();
    let mut it = s.split(|c: char| c == ' ' || c == '-').filter(|p| !p.is_empty());
    let day: i64 = it.next()?.parse().ok()?;
    let mon = it.next()?;
    let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let m = months.iter().position(|x| mon.len() >= 3 && mon[..3].eq_ignore_ascii_case(x))? as i64 + 1;
    let mut y: i64 = it.next()?.parse().ok()?;
    if y < 100 {
        y += if y < 70 { 2000 } else { 1900 };
    }
    let mut t = it.next()?.split(':');
    let (h, mi, se): (i64, i64, i64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next().unwrap_or("0").parse().ok()?);
    if !(1..=31).contains(&day) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let secs = days_from_civil(y, m, day) * 86_400 + h * 3600 + mi * 60 + se;
    u64::try_from(secs).ok()
}

// --- cookie ------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    /// Senza `Domain`: vale solo per l'host esatto.
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    /// Scadenza in secondi Unix; `None` = di sessione.
    pub expires: Option<u64>,
    created: u64,
}

/// Da dove parte la richiesta rispetto al sito della pagina.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// Stesso sito della pagina.
    SameSite,
    /// Altro sito, navigazione di primo livello con metodo sicuro (un clic su un link).
    CrossTopLevel,
    /// Altro sito, sotto-risorsa o richiesta con effetti (immagini, script, POST).
    CrossSite,
}

#[derive(Debug, Clone, Default)]
pub struct CookieJar {
    pub cookies: Vec<Cookie>,
    /// Blocca i cookie di altri siti (anche `SameSite=None`).
    pub block_third_party: bool,
    seq: u64,
}

fn domain_match(host: &str, domain: &str) -> bool {
    host == domain || (host.len() > domain.len() && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

fn default_path(url: &Url) -> String {
    let p = url.path();
    match p.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => p[..i].to_string(),
    }
}

fn path_match(req: &str, cookie: &str) -> bool {
    req == cookie || (req.starts_with(cookie) && (cookie.ends_with('/') || req.as_bytes().get(cookie.len()) == Some(&b'/')))
}

impl CookieJar {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registra i `Set-Cookie` di una risposta ricevuta da `url`. `ctx` è il contesto della richiesta
    /// (con `block_third_party` i cookie di terze parti vengono scartati). Ritorna quanti ne ha accettati.
    pub fn store(&mut self, url: &Url, headers: &Headers, now: u64, ctx: Context) -> usize {
        let mut n = 0;
        for line in headers.get_all("set-cookie") {
            if self.store_one(url, line, now, ctx, false) {
                n += 1;
            }
        }
        n
    }

    /// Un cookie scritto da uno script della pagina: non può essere `HttpOnly`, né toccarne uno che lo è.
    pub fn bake(&mut self, url: &Url, line: &str, now: u64) -> bool {
        self.store_one(url, line, now, Context::SameSite, true)
    }

    fn store_one(&mut self, url: &Url, line: &str, now: u64, ctx: Context, script: bool) -> bool {
        if self.block_third_party && ctx != Context::SameSite {
            return false;
        }
        let host = url.host_str().to_ascii_lowercase();
        let secure_conn = url.scheme() == "https";
        let mut parts = line.split(';');
        let Some((name, value)) = parts.next().and_then(|nv| nv.split_once('=')) else { return false };
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() && value.is_empty() || line.len() > 4096 {
            return false;
        }
        let mut c = Cookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: host.clone(),
            host_only: true,
            path: default_path(url),
            secure: false,
            http_only: false,
            same_site: SameSite::Lax,
            expires: None,
            created: self.seq,
        };
        let (mut max_age, mut expires): (Option<i64>, Option<u64>) = (None, None);
        for attr in parts {
            let (k, v) = attr.split_once('=').map_or((attr.trim(), ""), |(k, v)| (k.trim(), v.trim()));
            match k.to_ascii_lowercase().as_str() {
                "domain" => {
                    let d = v.trim_start_matches('.').to_ascii_lowercase();
                    // Niente cookie per un suffisso troppo largo (un solo livello, p.es. «com») né per altri host.
                    if !d.contains('.') || !domain_match(&host, &d) {
                        return false;
                    }
                    c.domain = d;
                    c.host_only = false;
                }
                "path" if v.starts_with('/') => c.path = v.to_string(),
                "secure" => c.secure = true,
                "httponly" => c.http_only = true,
                "max-age" => max_age = v.parse::<i64>().ok(),
                "expires" => expires = parse_http_date(v),
                "samesite" => {
                    c.same_site = match v.to_ascii_lowercase().as_str() {
                        "strict" => SameSite::Strict,
                        "none" => SameSite::None,
                        _ => SameSite::Lax,
                    }
                }
                _ => {}
            }
        }
        // Un cookie `Secure` si accetta solo da una connessione cifrata; `SameSite=None` richiede `Secure`.
        if (c.secure && !secure_conn) || (c.same_site == SameSite::None && !c.secure) {
            return false;
        }
        if (name.starts_with("__Secure-") && !c.secure) || (name.starts_with("__Host-") && (!c.secure || !c.host_only || c.path != "/")) {
            return false;
        }
        c.expires = match (max_age, expires) {
            (Some(m), _) => Some(if m <= 0 { 0 } else { now.saturating_add(m as u64) }),
            (None, Some(e)) => Some(e),
            _ => None,
        };
        let same = |o: &Cookie| o.name == c.name && o.domain == c.domain && o.path == c.path && o.host_only == c.host_only;
        if script && (c.http_only || self.cookies.iter().any(|o| o.http_only && same(o))) {
            return false;
        }
        self.cookies.retain(|o| !same(o));
        self.seq += 1;
        c.created = self.seq;
        if c.expires.map_or(false, |e| e <= now) {
            return true; // scaduto: cancella quello vecchio e basta
        }
        if self.cookies.len() >= 3000 {
            self.cookies.remove(0);
        }
        self.cookies.push(c);
        true
    }

    /// Valore dell'intestazione `Cookie` per `url` (vuoto se non c'è nulla da inviare).
    pub fn header_for(&self, url: &Url, now: u64, ctx: Context) -> String {
        self.pick(url, now, ctx, false)
    }
    /// `document.cookie`: come l'intestazione, senza quelli `HttpOnly`.
    pub fn visible(&self, url: &Url, now: u64) -> String {
        self.pick(url, now, Context::SameSite, true)
    }

    fn pick(&self, url: &Url, now: u64, ctx: Context, script: bool) -> String {
        let host = url.host_str().to_ascii_lowercase();
        let secure_conn = url.scheme() == "https";
        let path = url.path();
        let mut v: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|c| {
                (if c.host_only { host == c.domain } else { domain_match(&host, &c.domain) })
                    && path_match(&path, &c.path)
                    && (!c.secure || secure_conn)
                    && c.expires.map_or(true, |e| e > now)
                    && !(script && c.http_only)
                    && match ctx {
                        Context::SameSite => true,
                        _ if self.block_third_party => false,
                        Context::CrossTopLevel => c.same_site != SameSite::Strict,
                        Context::CrossSite => c.same_site == SameSite::None,
                    }
            })
            .collect();
        // Percorsi più lunghi prima, poi i più vecchi (RFC 6265 §5.4).
        v.sort_by(|a, b| b.path.len().cmp(&a.path.len()).then(a.created.cmp(&b.created)));
        v.iter().map(|c| alloc::format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; ")
    }

    /// Cancella i cookie di sessione (alla chiusura della scheda/finestra).
    pub fn clear_session(&mut self) {
        self.cookies.retain(|c| c.expires.is_some());
    }

    /// Cancella tutti i cookie di un sito (anche dei sottodomini).
    pub fn clear_site(&mut self, host: &str) {
        let h = host.to_ascii_lowercase();
        self.cookies.retain(|c| !domain_match(&c.domain, &h));
    }
}

// --- HSTS --------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct Hsts {
    /// (host, scadenza, sottodomini)
    entries: Vec<(String, u64, bool)>,
}

impl Hsts {
    /// Legge `Strict-Transport-Security` da una risposta ricevuta via https.
    pub fn store(&mut self, url: &Url, headers: &Headers, now: u64) {
        if url.scheme() != "https" {
            return;
        }
        let Some(h) = headers.get("strict-transport-security") else { return };
        let host = url.host_str().to_ascii_lowercase();
        let (mut max_age, mut sub) = (None, false);
        for d in h.split(';') {
            let d = d.trim();
            let (k, v) = d.split_once('=').map_or((d, ""), |(k, v)| (k.trim(), v.trim().trim_matches('"')));
            match k.to_ascii_lowercase().as_str() {
                "max-age" => max_age = v.parse::<u64>().ok(),
                "includesubdomains" => sub = true,
                _ => {}
            }
        }
        self.entries.retain(|e| e.0 != host);
        if let Some(m) = max_age.filter(|&m| m > 0) {
            self.entries.push((host, now.saturating_add(m), sub));
        }
    }

    pub fn is_known(&self, host: &str, now: u64) -> bool {
        let host = host.to_ascii_lowercase();
        self.entries.iter().any(|(h, exp, sub)| *exp > now && (host == *h || (*sub && domain_match(&host, h))))
    }

    /// http → https per gli host noti (porta 80 → default).
    pub fn upgrade(&self, url: &Url, now: u64) -> Url {
        if url.scheme() == "http" && self.is_known(&url.host_str(), now) {
            let s = url.as_string().replacen("http://", "https://", 1);
            if let Ok(u) = Url::parse(&s.replacen(":80/", "/", 1)) {
                return u;
            }
        }
        url.clone()
    }
}

// --- cache HTTP --------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Cached {
    url: String,
    resp: Response,
    stored: u64,
    fresh_for: u64,
    etag: Option<String>,
    last_modified: Option<String>,
    last_used: u64,
}

/// Esito di una ricerca nella cache.
#[derive(Debug, Clone)]
pub enum Lookup {
    Miss,
    /// Ancora valida: si usa senza rete.
    Fresh(Response),
    /// Scaduta ma rivalidabile: si chiede con `If-None-Match`/`If-Modified-Since`.
    Stale { etag: Option<String>, last_modified: Option<String> },
}

#[derive(Debug, Clone)]
pub struct HttpCache {
    entries: Vec<Cached>,
    pub budget: usize,
    clock: u64,
}

impl Default for HttpCache {
    fn default() -> Self {
        Self { entries: Vec::new(), budget: 8 * 1024 * 1024, clock: 0 }
    }
}

fn cc_directives(h: &Headers) -> Vec<(String, Option<String>)> {
    h.get_all("cache-control")
        .flat_map(|v| v.split(','))
        .map(|d| {
            let d = d.trim();
            match d.split_once('=') {
                Some((k, v)) => (k.trim().to_ascii_lowercase(), Some(v.trim().trim_matches('"').to_string())),
                None => (d.to_ascii_lowercase(), None),
            }
        })
        .collect()
}

impl HttpCache {
    pub fn new(budget: usize) -> Self {
        Self { budget, ..Self::default() }
    }

    fn size(&self) -> usize {
        self.entries.iter().map(|e| e.resp.body.len() + 512).sum()
    }

    /// Cerca `url` (solo GET). Una risposta con `Vary` diverso da vuoto non si riusa.
    pub fn lookup(&mut self, url: &Url, now: u64) -> Lookup {
        self.clock += 1;
        let key = url.as_string();
        let clock = self.clock;
        let Some(e) = self.entries.iter_mut().find(|e| e.url == key) else { return Lookup::Miss };
        e.last_used = clock;
        let age = now.saturating_sub(e.stored);
        if age < e.fresh_for {
            let mut r = e.resp.clone();
            r.headers.set("Age", &age.to_string());
            return Lookup::Fresh(r);
        }
        if e.etag.is_some() || e.last_modified.is_some() {
            return Lookup::Stale { etag: e.etag.clone(), last_modified: e.last_modified.clone() };
        }
        Lookup::Miss
    }

    /// Memorizza `resp` se la politica lo permette.
    pub fn store(&mut self, resp: &Response, now: u64) {
        if !matches!(resp.status, 200 | 203 | 204 | 300 | 301 | 404 | 410) || resp.headers.get("vary").map_or(false, |v| v.trim() != "") {
            return;
        }
        // Un file grande (un video) da solo manderebbe via tutto il resto.
        if resp.body.len() > self.budget / 4 {
            return;
        }
        let cc = cc_directives(&resp.headers);
        let has = |k: &str| cc.iter().any(|(d, _)| d == k);
        let val = |k: &str| cc.iter().find(|(d, _)| d == k).and_then(|(_, v)| v.as_ref());
        if has("no-store") {
            return;
        }
        let date = resp.headers.get("date").and_then(parse_http_date).unwrap_or(now);
        let fresh_for = if has("no-cache") {
            0
        } else if let Some(m) = val("max-age").and_then(|v| v.parse::<u64>().ok()) {
            m
        } else if let Some(exp) = resp.headers.get("expires").and_then(parse_http_date) {
            exp.saturating_sub(date)
        } else if let Some(lm) = resp.headers.get("last-modified").and_then(parse_http_date) {
            // Euristica: il 10% del tempo dall'ultima modifica, al massimo un giorno.
            (date.saturating_sub(lm) / 10).min(86_400)
        } else {
            0
        };
        let etag = resp.headers.get("etag").map(str::to_string);
        let last_modified = resp.headers.get("last-modified").map(str::to_string);
        if fresh_for == 0 && etag.is_none() && last_modified.is_none() {
            return;
        }
        let key = resp.url.as_string();
        self.entries.retain(|e| e.url != key);
        self.clock += 1;
        self.entries.push(Cached { url: key, resp: resp.clone(), stored: now, fresh_for, etag, last_modified, last_used: self.clock });
        while self.size() > self.budget && self.entries.len() > 1 {
            let oldest = (0..self.entries.len()).min_by_key(|&i| self.entries[i].last_used).unwrap();
            self.entries.remove(oldest);
        }
    }

    /// Una risposta 304: rinnova la voce e restituisce il contenuto memorizzato.
    pub fn revalidated(&mut self, url: &Url, headers: &Headers, now: u64) -> Option<Response> {
        let key = url.as_string();
        let e = self.entries.iter_mut().find(|e| e.url == key)?;
        for name in ["cache-control", "expires", "date", "etag", "last-modified"] {
            if let Some(v) = headers.get(name) {
                e.resp.headers.set(name, v);
            }
        }
        let cc = cc_directives(&e.resp.headers);
        e.stored = now;
        e.fresh_for = cc
            .iter()
            .find(|(d, _)| d == "max-age")
            .and_then(|(_, v)| v.as_ref()?.parse::<u64>().ok())
            .or_else(|| e.resp.headers.get("expires").and_then(parse_http_date).map(|x| x.saturating_sub(now)))
            .unwrap_or(0);
        Some(e.resp.clone())
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
