//! Client HTTP/1.1 (RFC 9110, 9112) senza I/O proprio: il trasporto entra dal trait [`Connector`].
//!
//! - Richieste: serializzazione con `Host`, `Accept-Encoding`, `Connection: keep-alive`.
//! - Risposte: parser incrementale (byte per byte va bene), `Content-Length`, `chunked` con
//!   trailer, corpo fino a chiusura, risposte senza corpo (HEAD, 1xx, 204, 304), salto delle 1xx.
//! - Decodifica `gzip`/`deflate` tramite [`crate::inflate`], `br` tramite [`crate::brotli`].
//! - Keep-alive: una connessione riusabile per origine; si riprova una volta se il server l'ha chiusa.
//! - Redirect 301/302/303/307/308 fino a [`MAX_REDIRECTS`], con metodo cambiato in GET dove previsto.
//! - Sicurezza: ogni risposta dice se tutta la catena era cifrata (`secure`) e se c'è stato un
//!   declassamento https→http (`downgraded`). La verifica dei certificati spetta al connettore TLS.
//!
//! HTTP/2 con [`crate::h2`] quando il TLS ha negoziato `h2` (ALPN, [`Stream::alpn`]).
//!
//! Mancano: HTTP/3, pipelining, proxy, autenticazione, `zstd`.

use crate::inflate;
use crate::mem::Free;
use crate::url::Url;
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const MAX_REDIRECTS: usize = 20;
/// Limiti difensivi.
pub const MAX_HEADER_BYTES: usize = 64 * 1024;
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    UnsupportedScheme,
    /// Connessione, lettura o scrittura falliti nel trasporto (testo dal connettore).
    Transport(String),
    /// Il connettore TLS ha rifiutato il certificato.
    Certificate(String),
    BadStatusLine,
    BadHeader,
    HeadersTooLarge,
    BodyTooLarge,
    BadChunk,
    /// `Content-Length` multipli e diversi, o non numerici.
    BadContentLength,
    /// La connessione si è chiusa prima della fine del messaggio.
    UnexpectedEof,
    TooManyRedirects,
    BadRedirect,
    Decode(inflate::InflateError),
    /// Corpo `br` non valido.
    Brotli(&'static str),
    UnsupportedEncoding(String),
}

/// Intestazioni in ordine di arrivo, confronto dei nomi senza maiuscole.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Headers(pub Vec<(String, String)>);

impl Headers {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn get_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.0.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// Valori separati da virgole di tutte le righe con questo nome, in minuscolo.
    pub fn tokens(&self, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        for v in self.get_all(name) {
            for t in v.split(',') {
                let t = t.trim();
                if !t.is_empty() {
                    out.push(t.to_ascii_lowercase());
                }
            }
        }
        out
    }

    pub fn set(&mut self, name: &str, value: &str) {
        self.0.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        self.0.push((name.to_string(), value.to_string()));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub url: Url,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Request {
    pub fn get(url: Url) -> Self {
        Self { method: String::from("GET"), url, headers: Headers::default(), body: Vec::new() }
    }

    /// Intestazioni come partono davvero: quelle della richiesta più i valori di base.
    pub fn full_headers(&self) -> Headers {
        let mut h = self.headers.clone();
        if h.get("host").is_none() {
            h.0.insert(0, (String::from("Host"), self.url.authority()));
        }
        if h.get("user-agent").is_none() {
            h.set("User-Agent", "Mozilla/5.0 (X11; HaikuOS x86_64) HaikuOS-Web/0.2");
        }
        if h.get("accept").is_none() {
            h.set("Accept", "text/html,application/xhtml+xml,*/*;q=0.8");
        }
        if h.get("accept-language").is_none() {
            h.set("Accept-Language", "it-IT,it;q=0.9,en;q=0.8");
        }
        if h.get("accept-encoding").is_none() {
            h.set("Accept-Encoding", "gzip, deflate, br");
        }
        if h.get("connection").is_none() {
            h.set("Connection", "keep-alive");
        }
        if !self.body.is_empty() || matches!(self.method.as_str(), "POST" | "PUT") {
            h.set("Content-Length", &self.body.len().to_string());
        }
        h
    }

    /// Byte da scrivere sul trasporto.
    pub fn serialize(&self) -> Vec<u8> {
        let mut s = String::new();
        s.push_str(&self.method);
        s.push(' ');
        s.push_str(&self.url.request_target());
        s.push_str(" HTTP/1.1\r\n");
        for (n, v) in &self.full_headers().0 {
            s.push_str(n);
            s.push_str(": ");
            s.push_str(v);
            s.push_str("\r\n");
        }
        s.push_str("\r\n");
        let mut out = s.into_bytes();
        out.extend_from_slice(&self.body);
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub reason: String,
    /// `(1, 1)` per HTTP/1.1.
    pub version: (u8, u8),
    pub headers: Headers,
    /// Corpo già decodificato da `Content-Encoding`.
    pub body: Vec<u8>,
    /// URL finale dopo i redirect.
    pub url: Url,
    /// Tutte le richieste della catena erano su https.
    pub secure: bool,
    /// Un redirect ha portato da https a http.
    pub downgraded: bool,
    pub redirects: usize,
}

impl Response {
    pub fn content_type(&self) -> Option<&str> {
        self.headers.get("content-type")
    }

    /// Valore `charset=` di `Content-Type`, in minuscolo.
    pub fn charset(&self) -> Option<String> {
        let ct = self.content_type()?;
        ct.split(';').skip(1).find_map(|p| {
            let (k, v) = p.split_once('=')?;
            k.trim().eq_ignore_ascii_case("charset").then(|| v.trim().trim_matches('"').to_ascii_lowercase())
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Parser incrementale delle risposte.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Framing {
    None,
    Length(usize),
    Chunked,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Head,
    Body,
    ChunkSize,
    ChunkData(usize),
    ChunkDataEnd,
    Trailers,
    Done,
}

/// Parser di una risposta. `push` accetta byte in pezzi qualsiasi e restituisce quanti ne ha
/// consumati: i byte non consumati appartengono alla risposta successiva (keep-alive).
#[derive(Debug)]
pub struct ResponseParser {
    head_request: bool,
    phase: Phase,
    buf: Vec<u8>,
    pub status: u16,
    pub reason: String,
    pub version: (u8, u8),
    pub headers: Headers,
    pub body: Vec<u8>,
    framing: Framing,
    /// Byte che il corpo può avere.
    pub most: usize,
}

impl ResponseParser {
    pub fn new(head_request: bool) -> Self {
        Self {
            head_request,
            phase: Phase::Head,
            buf: Vec::new(),
            status: 0,
            reason: String::new(),
            version: (1, 1),
            headers: Headers::default(),
            body: Vec::new(),
            framing: Framing::None,
            most: MAX_BODY_BYTES,
        }
    }

    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// La connessione si può riusare dopo questa risposta.
    pub fn keep_alive(&self) -> bool {
        if self.framing == Framing::Close {
            return false;
        }
        let conn = self.headers.tokens("connection");
        if conn.iter().any(|t| t == "close") {
            return false;
        }
        self.version >= (1, 1) || conn.iter().any(|t| t == "keep-alive")
    }

    /// Fine dei dati dal trasporto. Chiude il corpo "fino a chiusura" o segnala troncamento.
    pub fn finish(&mut self) -> Result<(), HttpError> {
        match self.phase {
            Phase::Done => Ok(()),
            Phase::Body if self.framing == Framing::Close => {
                self.phase = Phase::Done;
                Ok(())
            }
            _ => Err(HttpError::UnexpectedEof),
        }
    }

    pub fn push(&mut self, data: &[u8]) -> Result<usize, HttpError> {
        let mut used = 0;
        while used < data.len() && self.phase != Phase::Done {
            let rest = &data[used..];
            match self.phase {
                Phase::Head | Phase::ChunkSize | Phase::ChunkDataEnd | Phase::Trailers => {
                    // Lavoro a righe: accumula fino a LF.
                    match rest.iter().position(|&b| b == b'\n') {
                        None => {
                            self.buf.extend_from_slice(rest);
                            used = data.len();
                            if self.buf.len() > MAX_HEADER_BYTES {
                                return Err(HttpError::HeadersTooLarge);
                            }
                        }
                        Some(i) => {
                            self.buf.extend_from_slice(&rest[..i]);
                            used += i + 1;
                            if self.buf.last() == Some(&b'\r') {
                                self.buf.pop();
                            }
                            let line = core::mem::take(&mut self.buf);
                            self.line(&line)?;
                        }
                    }
                }
                Phase::Body => match self.framing {
                    Framing::Length(n) => {
                        let take = rest.len().min(n - self.body.len());
                        self.body.extend_from_slice(&rest[..take]);
                        used += take;
                        if self.body.len() == n {
                            self.phase = Phase::Done;
                        }
                    }
                    _ => {
                        if self.body.len() + rest.len() > self.most {
                            return Err(HttpError::BodyTooLarge);
                        }
                        self.body.extend_from_slice(rest);
                        used = data.len();
                    }
                },
                Phase::ChunkData(left) => {
                    let take = rest.len().min(left);
                    if self.body.len() + take > self.most {
                        return Err(HttpError::BodyTooLarge);
                    }
                    self.body.extend_from_slice(&rest[..take]);
                    used += take;
                    self.phase = if take == left { Phase::ChunkDataEnd } else { Phase::ChunkData(left - take) };
                }
                Phase::Done => {}
            }
        }
        Ok(used)
    }

    fn line(&mut self, line: &[u8]) -> Result<(), HttpError> {
        match self.phase {
            Phase::Head if self.status == 0 => {
                // Righe vuote prima della status line: tollerate (RFC 9112 §2.2).
                if line.is_empty() {
                    return Ok(());
                }
                self.status_line(line)
            }
            Phase::Head if line.is_empty() => self.end_of_head(),
            Phase::Head => {
                if line[0] == b' ' || line[0] == b'\t' {
                    // obs-fold: ammesso unendo con uno spazio (RFC 9112 §5.2).
                    let last = self.headers.0.last_mut().ok_or(HttpError::BadHeader)?;
                    last.1.push(' ');
                    last.1.push_str(String::from_utf8_lossy(line).trim());
                    return Ok(());
                }
                let colon = line.iter().position(|&b| b == b':').ok_or(HttpError::BadHeader)?;
                let name = &line[..colon];
                if name.is_empty() || !name.iter().all(|&b| is_tchar(b)) {
                    return Err(HttpError::BadHeader);
                }
                let value = String::from_utf8_lossy(&line[colon + 1..]);
                self.headers.0.push((
                    String::from_utf8_lossy(name).into_owned(),
                    value.trim_matches(|c| c == ' ' || c == '\t').to_string(),
                ));
                Ok(())
            }
            Phase::ChunkSize => {
                let s = core::str::from_utf8(line).map_err(|_| HttpError::BadChunk)?;
                let hex = s.split(';').next().unwrap_or("").trim();
                if hex.is_empty() || hex.len() > 15 {
                    return Err(HttpError::BadChunk);
                }
                let n = usize::from_str_radix(hex, 16).map_err(|_| HttpError::BadChunk)?;
                self.phase = if n == 0 { Phase::Trailers } else { Phase::ChunkData(n) };
                Ok(())
            }
            Phase::ChunkDataEnd => {
                if !line.is_empty() {
                    return Err(HttpError::BadChunk);
                }
                self.phase = Phase::ChunkSize;
                Ok(())
            }
            Phase::Trailers => {
                if line.is_empty() {
                    self.phase = Phase::Done;
                }
                // I trailer vengono ignorati: non si fondono nelle intestazioni (RFC 9110 §6.5.1).
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn status_line(&mut self, line: &[u8]) -> Result<(), HttpError> {
        let b = line.strip_prefix(b"HTTP/").ok_or(HttpError::BadStatusLine)?;
        let digit = |i: usize| b.get(i).filter(|c| c.is_ascii_digit()).map(|c| c - b'0').ok_or(HttpError::BadStatusLine);
        if b.get(1) != Some(&b'.') || b.get(3) != Some(&b' ') || b.get(7).is_some_and(|c| *c != b' ') {
            return Err(HttpError::BadStatusLine);
        }
        self.version = (digit(0)?, digit(2)?);
        self.status = digit(4)? as u16 * 100 + digit(5)? as u16 * 10 + digit(6)? as u16;
        self.reason = String::from_utf8_lossy(b.get(8..).unwrap_or_default()).into();
        Ok(())
    }

    fn end_of_head(&mut self) -> Result<(), HttpError> {
        if (100..200).contains(&self.status) {
            // Risposta intermedia (100 Continue, 103 Early Hints): si scarta e si aspetta la finale.
            self.status = 0;
            self.headers = Headers::default();
            return Ok(());
        }
        let te = self.headers.tokens("transfer-encoding");
        self.framing = if self.head_request || self.status == 204 || self.status == 304 {
            Framing::None
        } else if !te.is_empty() {
            if te.last().map(String::as_str) == Some("chunked") {
                Framing::Chunked
            } else {
                Framing::Close
            }
        } else if self.headers.get("content-length").is_some() {
            let mut len: Option<usize> = None;
            for v in self.headers.get_all("content-length") {
                for part in v.split(',') {
                    let p = part.trim();
                    if p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit()) || p.len() > 15 {
                        return Err(HttpError::BadContentLength);
                    }
                    let n: usize = p.parse().map_err(|_| HttpError::BadContentLength)?;
                    if len.map_or(false, |l| l != n) {
                        return Err(HttpError::BadContentLength);
                    }
                    len = Some(n);
                }
            }
            let n = len.unwrap_or(0);
            if n > self.most {
                return Err(HttpError::BodyTooLarge);
            }
            Framing::Length(n)
        } else {
            Framing::Close
        };
        self.phase = match self.framing {
            Framing::None | Framing::Length(0) => Phase::Done,
            Framing::Chunked => Phase::ChunkSize,
            _ => Phase::Body,
        };
        Ok(())
    }
}

fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// Applica `Content-Encoding` (ultima codifica prima), fino a `most` byte.
pub fn decode_body(headers: &Headers, body: Vec<u8>, most: usize) -> Result<Vec<u8>, HttpError> {
    let mut data = body;
    for enc in headers.tokens("content-encoding").iter().rev() {
        data = match enc.as_str() {
            "identity" => data,
            "gzip" | "x-gzip" => inflate::gzip_decompress(&data, most).map_err(HttpError::Decode)?,
            // "deflate" dovrebbe essere zlib, ma alcuni server mandano DEFLATE grezzo.
            "deflate" => match inflate::zlib_decompress(&data, most) {
                Ok(d) => d,
                Err(_) => inflate::inflate_raw(&data, most).map_err(HttpError::Decode)?.0,
            },
            "br" => crate::brotli::decompress(&data, most).map_err(HttpError::Brotli)?,
            other => return Err(HttpError::UnsupportedEncoding(other.to_string())),
        };
    }
    Ok(data)
}

// ---------------------------------------------------------------------------------------------
// Trasporto e client.

/// Flusso di byte già connesso (TCP in chiaro o TLS).
pub trait Stream {
    fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError>;
    /// 0 = chiusura ordinata.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError>;
    /// Protocollo negoziato con ALPN (`b"h2"` per HTTP/2). Chi avvolge un flusso lo deve inoltrare.
    fn alpn(&self) -> Option<&[u8]> {
        None
    }
    /// Vero se `read` avrebbe subito qualcosa da dire (byte, chiusura o errore). Chi non lo sa dice di sì.
    fn ready(&mut self) -> bool {
        true
    }
}

static TRACE: core::sync::atomic::AtomicPtr<()> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Riga di diagnostica per ogni risposta finale (`web: h2 br 12345 byte URL`), per il seriale.
pub fn set_trace(f: fn(&str)) {
    TRACE.store(f as *mut (), core::sync::atomic::Ordering::Relaxed);
}

fn trace(r: &Response, enc: &str, raw: usize) {
    let p = TRACE.load(core::sync::atomic::Ordering::Relaxed);
    if !p.is_null() {
        // SAFETY: `p` arriva solo da `set_trace`, che vi scrive un `fn(&str)`.
        let f: fn(&str) = unsafe { core::mem::transmute::<*mut (), fn(&str)>(p) };
        let v = if r.version.0 == 2 { "h2" } else { "http/1.1" };
        let e = if enc.is_empty() { "identity" } else { enc };
        f(&alloc::format!("web: {v} {e} {raw}->{} byte {} {}\n", r.body.len(), r.status, r.url.as_string()));
    }
}

/// Apre connessioni. `tls == true` per https: il connettore deve verificare catena e nome host
/// e restituire [`HttpError::Certificate`] se la verifica fallisce.
pub trait Connector {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError>;
    /// Come `connect`, ma su un percorso scelto dalla scheda (0 = diretto, altri = una VPN del
    /// sistema). I connettori che non hanno percorsi alternativi non devono fare nulla.
    fn connect_via(&mut self, route: u32, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        let _ = route;
        self.connect(host, port, tls)
    }
}

struct Pooled {
    key: String,
    stream: Box<dyn Stream>,
    /// Byte già letti oltre la risposta precedente.
    leftover: Vec<u8>,
    /// Stato HTTP/2 se il TLS ha negoziato `h2`.
    h2: Option<crate::h2::Conn>,
}

/// Client con una connessione keep-alive per origine.
pub struct Client<C: Connector> {
    pub connector: C,
    pool: Vec<Pooled>,
    pub max_redirects: usize,
    /// Connessioni aperte in totale (utile nei test di keep-alive).
    pub connections_opened: usize,
    /// Richieste andate davvero in rete.
    pub sent: usize,
    /// Politiche opzionali (vedi [`crate::net`]): cookie, HSTS, cache. `None` = spente.
    pub cookies: Option<crate::net::Jar>,
    pub hsts: Option<crate::net::Hsts>,
    pub cache: Option<crate::net::HttpCache>,
    /// Ora corrente in secondi Unix (la dà il sistema).
    pub now: u64,
    /// Contesto delle richieste (stesso sito, navigazione da altro sito, sotto-risorsa).
    pub context: crate::net::Context,
    /// Percorso di rete delle richieste (vedi [`Connector::connect_via`]).
    pub route: u32,
    /// Memoria che c'è per le risposte.
    pub free: Free,
}

impl<C: Connector> Client<C> {
    /// Chiude le connessioni tenute aperte: le prossime richieste ne aprono di nuove.
    pub fn close_idle(&mut self) {
        self.pool.clear();
    }

    pub fn new(connector: C) -> Self {
        Self {
            connector,
            pool: Vec::new(),
            max_redirects: MAX_REDIRECTS,
            connections_opened: 0,
            sent: 0,
            cookies: None,
            hsts: None,
            cache: None,
            now: 0,
            context: crate::net::Context::SameSite,
            route: 0,
            free: Free::default(),
        }
    }

    pub fn get(&mut self, url: &Url) -> Result<Response, HttpError> {
        self.send(Request::get(url.clone()))
    }

    /// Accende cookie, HSTS e cache con i valori di base.
    pub fn with_policies(mut self) -> Self {
        self.cookies = Some(Default::default());
        self.hsts = Some(crate::net::Hsts::default());
        self.cache = Some(crate::net::HttpCache::default());
        self
    }

    /// Esegue la richiesta seguendo i redirect.
    pub fn send(&mut self, mut req: Request) -> Result<Response, HttpError> {
        let mut secure = true;
        let mut downgraded = false;
        let mut redirects = 0;
        let now = self.now;
        // Cache: una GET con risposta ancora valida non tocca la rete; una scaduta si rivalida.
        let mut revalidate = false;
        if req.method == "GET" && !req.headers.get("cache-control").is_some_and(|c| c.contains("no-")) {
            if let Some(c) = self.cache.as_mut() {
                match c.lookup(&req.url, now) {
                    crate::net::Lookup::Fresh(r) => return Ok(r),
                    crate::net::Lookup::Stale { etag, last_modified } => {
                        if let Some(e) = etag {
                            req.headers.set("If-None-Match", &e);
                        }
                        if let Some(l) = last_modified {
                            req.headers.set("If-Modified-Since", &l);
                        }
                        revalidate = true;
                    }
                    crate::net::Lookup::Miss => {}
                }
            }
        }
        let first_url = req.url.clone();
        let mut auto_cookie = false;
        loop {
            if let Some(h) = &self.hsts {
                req.url = h.upgrade(&req.url, now);
            }
            if auto_cookie {
                req.headers.0.retain(|(n, _)| !n.eq_ignore_ascii_case("cookie"));
                auto_cookie = false;
            }
            if let Some(j) = &self.cookies {
                if req.headers.get("cookie").is_none() {
                    let v = j.borrow().header_for(&req.url, now, self.context);
                    if !v.is_empty() {
                        req.headers.set("Cookie", &v);
                        auto_cookie = true;
                    }
                }
            }
            let tls = match req.url.scheme() {
                "https" => true,
                "http" => false,
                _ => return Err(HttpError::UnsupportedScheme),
            };
            if !tls {
                if secure && redirects > 0 {
                    downgraded = true;
                }
                secure = false;
            }
            // il corpo cresce raddoppiando, e quello decodificato anche
            let most = self.free.share(4).min(MAX_BODY_BYTES);
            let p = self.exchange(&req, most)?;
            let status = p.status;
            if let Some(j) = &self.cookies {
                j.borrow_mut().store(&req.url, &p.headers, now, self.context);
            }
            if let Some(h) = self.hsts.as_mut() {
                h.store(&req.url, &p.headers, now);
            }
            if status == 304 && revalidate {
                if let Some(mut r) = self.cache.as_mut().and_then(|c| c.revalidated(&first_url, &p.headers, now)) {
                    r.secure = secure;
                    return Ok(r);
                }
            }
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if let Some(loc) = p.headers.get("location") {
                    redirects += 1;
                    if redirects > self.max_redirects {
                        return Err(HttpError::TooManyRedirects);
                    }
                    let mut next = req.url.join(loc).map_err(|_| HttpError::BadRedirect)?;
                    if next.fragment().is_none() {
                        // Il frammento si eredita se il Location non ne ha (RFC 9110 §10.2.2).
                        next.set_fragment(req.url.fragment());
                    }
                    let to_get = status == 303 && req.method != "HEAD"
                        || (matches!(status, 301 | 302) && req.method == "POST");
                    if to_get {
                        req.method = String::from("GET");
                        req.body.clear();
                        req.headers.0.retain(|(n, _)| {
                            !n.eq_ignore_ascii_case("content-type") && !n.eq_ignore_ascii_case("content-length")
                        });
                    }
                    if next.origin() != req.url.origin() {
                        req.headers.0.retain(|(n, _)| {
                            !n.eq_ignore_ascii_case("authorization") && !n.eq_ignore_ascii_case("cookie")
                        });
                    }
                    req.headers.0.retain(|(n, _)| !n.eq_ignore_ascii_case("host"));
                    req.url = next;
                    continue;
                }
            }
            let raw = p.body.len();
            let enc = p.headers.get("content-encoding").unwrap_or("").to_string();
            let body = decode_body(&p.headers, p.body, most)?;
            let resp = Response {
                status,
                reason: p.reason,
                version: p.version,
                headers: p.headers,
                body,
                url: req.url,
                secure,
                downgraded,
                redirects,
            };
            trace(&resp, &enc, raw);
            if req.method == "GET" && !downgraded {
                if let Some(c) = self.cache.as_mut().filter(|_| self.free.room(resp.body.len() * 4)) {
                    c.store(&resp, now);
                }
            }
            return Ok(resp);
        }
    }

    fn exchange(&mut self, req: &Request, most: usize) -> Result<ResponseParser, HttpError> {
        self.sent += 1;
        let tls = req.url.scheme() == "https";
        let host = req.url.host_str();
        let port = req.url.port_or_default().unwrap_or(if tls { 443 } else { 80 });
        let key = alloc::format!("{}:{}://{}:{}", self.route, req.url.scheme(), host, port);
        let bytes = req.serialize();
        let head = req.method == "HEAD";

        // Primo tentativo su una connessione riusata; se il server l'ha chiusa nel frattempo
        // e non abbiamo ricevuto nulla, si riprova una volta con una connessione nuova.
        if let Some(i) = self.pool.iter().position(|p| p.key == key) {
            let conn = self.pool.swap_remove(i);
            match self.run(conn, req, &bytes, head, most) {
                Ok(r) => return Ok(r),
                Err((HttpError::UnexpectedEof | HttpError::Transport(_), false)) => {}
                Err((e, _)) => return Err(e),
            }
        }
        let host_for_connect = match req.url.host() {
            Some(crate::url::Host::Ipv6(_)) => host.trim_matches(|c| c == '[' || c == ']').to_string(),
            _ => host.clone(),
        };
        let stream = self.connector.connect_via(self.route, &host_for_connect, port, tls)?;
        self.connections_opened += 1;
        let mut conn = Pooled { key, stream, leftover: Vec::new(), h2: None };
        if tls && conn.stream.alpn() == Some(b"h2") {
            conn.h2 = Some(crate::h2::Conn::start(&mut *conn.stream)?);
        }
        self.run(conn, req, &bytes, head, most).map_err(|(e, _)| e)
    }

    /// Errore con `true` se si erano già ricevuti byte della risposta (non si può riprovare).
    fn run(&mut self, mut conn: Pooled, req: &Request, bytes: &[u8], head: bool, most: usize) -> Result<ResponseParser, (HttpError, bool)> {
        if let Some(h) = conn.h2.as_mut() {
            let (status, headers, body) = h.request(&mut *conn.stream, req, head, most)?;
            if h.alive {
                self.pool.push(conn);
            }
            let mut p = ResponseParser::new(head);
            (p.status, p.version, p.headers, p.body, p.phase) = (status, (2, 0), headers, body, Phase::Done);
            return Ok(p);
        }
        conn.stream.write_all(bytes).map_err(|e| (e, false))?;
        let mut p = ResponseParser { most, ..ResponseParser::new(head) };
        let mut got_any = false;
        let mut pending = core::mem::take(&mut conn.leftover);
        let mut buf = alloc::vec![0u8; 8192];
        loop {
            if !pending.is_empty() {
                got_any = true;
                let used = p.push(&pending).map_err(|e| (e, true))?;
                pending.drain(..used);
                if p.is_done() {
                    break;
                }
            }
            let n = conn.stream.read(&mut buf).map_err(|e| (e, got_any))?;
            if n == 0 {
                p.finish().map_err(|e| (e, got_any))?;
                return Ok(p);
            }
            pending.extend_from_slice(&buf[..n]);
        }
        if p.keep_alive() {
            conn.leftover = pending;
            self.pool.push(conn);
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use core::cell::RefCell;
    use std::format;

    fn parse_all(data: &[u8], head: bool) -> Result<ResponseParser, HttpError> {
        let mut p = ResponseParser::new(head);
        let used = p.push(data)?;
        assert_eq!(used, data.len().min(used));
        if !p.is_done() {
            p.finish()?;
        }
        Ok(p)
    }

    #[test]
    fn content_length_and_leftover() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloHTTP/1.1";
        let mut p = ResponseParser::new(false);
        let used = p.push(raw).unwrap();
        assert!(p.is_done());
        assert_eq!(p.body, b"hello");
        assert_eq!(&raw[used..], b"HTTP/1.1");
        assert!(p.keep_alive());
        assert_eq!(p.reason, "OK");
    }

    #[test]
    fn chunked_with_extensions_and_trailers_bytewise() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4;ext=1\r\nWiki\r\n5\r\npedia\r\nE\r\n in\r\n\r\nchunks.\r\n0\r\nExpires: x\r\n\r\n";
        let mut p = ResponseParser::new(false);
        for b in raw.iter() {
            p.push(core::slice::from_ref(b)).unwrap();
        }
        assert!(p.is_done());
        assert_eq!(p.body, b"Wikipedia in\r\n\r\nchunks.");
        assert_eq!(p.headers.get("expires"), None);
    }

    #[test]
    fn chunked_overrides_content_length() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n0\r\n\r\n";
        assert_eq!(parse_all(raw, false).unwrap().body, b"a");
    }

    #[test]
    fn bad_chunks_and_lengths() {
        let bad = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n";
        assert_eq!(parse_all(bad, false).unwrap_err(), HttpError::BadChunk);
        let missing_crlf = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nab\r\n";
        assert_eq!(parse_all(missing_crlf, false).unwrap_err(), HttpError::BadChunk);
        let conflict = b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab";
        assert_eq!(parse_all(conflict, false).unwrap_err(), HttpError::BadContentLength);
        let same = b"HTTP/1.1 200 OK\r\nContent-Length: 2, 2\r\n\r\nab";
        assert_eq!(parse_all(same, false).unwrap().body, b"ab");
        let neg = b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n";
        assert_eq!(parse_all(neg, false).unwrap_err(), HttpError::BadContentLength);
        let short = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc";
        assert_eq!(parse_all(short, false).unwrap_err(), HttpError::UnexpectedEof);
    }

    #[test]
    fn status_lines() {
        assert_eq!(parse_all(b"HTTP/1.1 404\r\n\r\n", false).unwrap().status, 404);
        assert_eq!(parse_all(b"HTTP/1.0 200 OK\r\n\r\nbody", false).unwrap().body, b"body");
        assert_eq!(parse_all(b"ICY 200 OK\r\n\r\n", false).unwrap_err(), HttpError::BadStatusLine);
        assert_eq!(parse_all(b"HTTP/1.1 20 OK\r\n\r\n", false).unwrap_err(), HttpError::BadStatusLine);
        assert_eq!(parse_all(b"HTTP/1.1 200 OK\r\nBad Header: x\r\n\r\n", false).unwrap_err(), HttpError::BadHeader);
    }

    #[test]
    fn no_body_cases_and_interim() {
        let p = parse_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n", true).unwrap();
        assert!(p.is_done() && p.body.is_empty());
        let p = parse_all(b"HTTP/1.1 304 Not Modified\r\nContent-Length: 50\r\n\r\n", false).unwrap();
        assert!(p.body.is_empty());
        let p = parse_all(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok", false).unwrap();
        assert_eq!((p.status, p.body.as_slice()), (200, &b"ok"[..]));
    }

    #[test]
    fn keep_alive_rules() {
        let p = parse_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 0\r\n\r\n", false).unwrap();
        assert!(!p.keep_alive());
        let p = parse_all(b"HTTP/1.0 200 OK\r\nContent-Length: 0\r\n\r\n", false).unwrap();
        assert!(!p.keep_alive());
        let p = parse_all(b"HTTP/1.0 200 OK\r\nConnection: Keep-Alive\r\nContent-Length: 0\r\n\r\n", false).unwrap();
        assert!(p.keep_alive());
        let p = parse_all(b"HTTP/1.1 200 OK\r\n\r\nuntil close", false).unwrap();
        assert!(!p.keep_alive());
    }

    #[test]
    fn obs_fold_and_charset() {
        let p = parse_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html;\r\n  charset=\"UTF-8\"\r\nContent-Length: 0\r\n\r\n", false)
            .unwrap();
        let r = Response {
            status: 200,
            reason: String::new(),
            version: (1, 1),
            headers: p.headers,
            body: Vec::new(),
            url: Url::parse("http://a/").unwrap(),
            secure: false,
            downgraded: false,
            redirects: 0,
        };
        assert_eq!(r.charset().as_deref(), Some("utf-8"));
    }

    #[test]
    fn request_serialization() {
        let mut r = Request::get(Url::parse("http://example.com:8080/a b?q=1#frag").unwrap());
        r.headers.set("X-Test", "1");
        let s = String::from_utf8(r.serialize()).unwrap();
        assert!(s.starts_with("GET /a%20b?q=1 HTTP/1.1\r\nHost: example.com:8080\r\n"), "{s}");
        assert!(s.contains("Accept-Encoding: gzip, deflate, br\r\n"));
        assert!(s.contains("X-Test: 1\r\n"));
        assert!(s.ends_with("\r\n\r\n"));
    }

    // --- Client con connettore finto --------------------------------------------------------

    #[derive(Default)]
    struct World {
        /// Risposte per "host:port", consumate in ordine; ogni voce = byte di una connessione.
        scripts: Vec<(String, VecDeque<Vec<u8>>)>,
        requests: Vec<String>,
        connects: Vec<(String, u16, bool)>,
    }

    struct Fake(Rc<RefCell<World>>);

    struct FakeStream {
        world: Rc<RefCell<World>>,
        key: String,
        inbox: Vec<u8>,
        closed: bool,
    }

    impl Stream for FakeStream {
        fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
            self.world.borrow_mut().requests.push(String::from_utf8_lossy(data).into_owned());
            if self.inbox.is_empty() && !self.closed {
                let mut w = self.world.borrow_mut();
                let q = &mut w.scripts.iter_mut().find(|(k, _)| *k == self.key).unwrap().1;
                match q.pop_front() {
                    Some(b) if b.is_empty() => self.closed = true,
                    Some(b) => self.inbox = b,
                    None => self.closed = true,
                }
            }
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
            let n = buf.len().min(self.inbox.len()).min(7);
            buf[..n].copy_from_slice(&self.inbox[..n]);
            self.inbox.drain(..n);
            Ok(n)
        }
    }

    impl Connector for Fake {
        fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
            self.0.borrow_mut().connects.push((host.to_string(), port, tls));
            Ok(Box::new(FakeStream {
                world: self.0.clone(),
                key: format!("{host}:{port}"),
                inbox: Vec::new(),
                closed: false,
            }))
        }
    }

    fn world(scripts: &[(&str, &[&[u8]])]) -> Rc<RefCell<World>> {
        let mut w = World::default();
        for (k, v) in scripts {
            w.scripts.push((k.to_string(), v.iter().map(|b| b.to_vec()).collect()));
        }
        Rc::new(RefCell::new(w))
    }

    #[test]
    fn keep_alive_reuses_connection() {
        let w = world(&[(
            "a.test:80",
            &[b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\none", b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\ntwo"],
        )]);
        let mut c = Client::new(Fake(w.clone()));
        let u = Url::parse("http://a.test/1").unwrap();
        assert_eq!(c.get(&u).unwrap().body, b"one");
        assert_eq!(c.get(&u.join("/2").unwrap()).unwrap().body, b"two");
        assert_eq!(c.connections_opened, 1);
        assert_eq!(w.borrow().requests.len(), 2);
    }

    #[test]
    fn redirects_follow_and_downgrade_flag() {
        let w = world(&[
            ("s.test:443", &[b"HTTP/1.1 301 Moved\r\nLocation: http://p.test/x\r\nContent-Length: 0\r\n\r\n"]),
            ("p.test:80", &[b"HTTP/1.1 302 Found\r\nLocation: /y?z\r\nContent-Length: 0\r\n\r\n", b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"]),
        ]);
        let mut c = Client::new(Fake(w.clone()));
        let r = c.get(&Url::parse("https://s.test/#top").unwrap()).unwrap();
        assert_eq!(r.body, b"ok");
        assert_eq!(r.url.to_string(), "http://p.test/y?z#top");
        assert_eq!(r.redirects, 2);
        assert!(!r.secure && r.downgraded);
        let wb = w.borrow();
        assert_eq!(wb.connects[0], ("s.test".to_string(), 443, true));
        assert!(wb.requests[2].starts_with("GET /y?z HTTP/1.1\r\nHost: p.test\r\n"));
    }

    #[test]
    fn redirect_303_turns_post_into_get_and_307_keeps_it() {
        let w = world(&[(
            "a.test:80",
            &[
                b"HTTP/1.1 307 Temp\r\nLocation: /b\r\nContent-Length: 0\r\n\r\n",
                b"HTTP/1.1 303 See\r\nLocation: /c\r\nContent-Length: 0\r\n\r\n",
                b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n",
            ],
        )]);
        let mut c = Client::new(Fake(w.clone()));
        let mut req = Request::get(Url::parse("http://a.test/a").unwrap());
        req.method = String::from("POST");
        req.body = b"x=1".to_vec();
        req.headers.set("Content-Type", "application/x-www-form-urlencoded");
        c.send(req).unwrap();
        let wb = w.borrow();
        assert!(wb.requests[1].starts_with("POST /b ") && wb.requests[1].ends_with("x=1"));
        assert!(wb.requests[2].starts_with("GET /c ") && !wb.requests[2].contains("Content-Type"));
    }

    #[test]
    fn redirect_loop_is_bounded() {
        let one: &[u8] = b"HTTP/1.1 302 F\r\nLocation: /\r\nContent-Length: 0\r\n\r\n";
        let many: Vec<&[u8]> = (0..30).map(|_| one).collect();
        let w = world(&[("a.test:80", &many)]);
        let mut c = Client::new(Fake(w));
        assert_eq!(c.get(&Url::parse("http://a.test/").unwrap()).unwrap_err(), HttpError::TooManyRedirects);
    }

    #[test]
    fn stale_keep_alive_is_retried_once() {
        // La seconda richiesta trova la connessione chiusa (voce vuota): il client riapre.
        let w = world(&[(
            "a.test:80",
            &[b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n1", b"", b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n2"],
        )]);
        let mut c = Client::new(Fake(w));
        let u = Url::parse("http://a.test/").unwrap();
        c.get(&u).unwrap();
        assert_eq!(c.get(&u).unwrap().body, b"2");
        assert_eq!(c.connections_opened, 2);
    }

    #[test]
    fn gzip_body_is_decoded() {
        let gz: &[u8] = &[
            0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0x4b, 0xce, 0x4c, 0xcc, 0x57, 0x48, 0xc6,
            0x24, 0xb8, 0x00, 0x0e, 0x23, 0x92, 0x57, 0x19, 0x00, 0x00, 0x00,
        ];
        let mut resp = format!("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n", gz.len())
            .into_bytes();
        resp.extend_from_slice(gz);
        resp.extend_from_slice(b"\r\n0\r\n\r\n");
        let w = world(&[("a.test:80", &[&resp])]);
        let mut c = Client::new(Fake(w));
        let r = c.get(&Url::parse("http://a.test/").unwrap()).unwrap();
        assert_eq!(r.body, b"ciao ciao ciao ciao ciao\n");
        assert!(!r.secure);
        let w2 = world(&[("a.test:80", &[b"HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: 1\r\n\r\nx"])]);
        let e = Client::new(Fake(w2)).get(&Url::parse("http://a.test/").unwrap()).unwrap_err();
        assert!(matches!(e, HttpError::Brotli(_)), "{e:?}");
        let br: &[u8] = &[
            0x1b, 0x18, 0x00, 0xf8, 0x8d, 0x94, 0x6e, 0xde, 0xb4, 0x1a, 0x4b, 0x6b, 0x05, 0x90, 0xb0, 0x37, 0xa5,
            0xc8, 0x3a, 0x51, 0xc0, 0x6c, 0x01,
        ];
        let mut resp = format!("HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: {}\r\n\r\n", br.len()).into_bytes();
        resp.extend_from_slice(br);
        let w3 = world(&[("a.test:80", &[&resp])]);
        let r = Client::new(Fake(w3)).get(&Url::parse("http://a.test/").unwrap()).unwrap();
        assert_eq!(r.body, b"ciao ciao ciao ciao ciao\n");
        let w4 = world(&[("a.test:80", &[b"HTTP/1.1 200 OK\r\nContent-Encoding: zstd\r\nContent-Length: 1\r\n\r\nx"])]);
        let e = Client::new(Fake(w4)).get(&Url::parse("http://a.test/").unwrap()).unwrap_err();
        assert_eq!(e, HttpError::UnsupportedEncoding("zstd".into()));
    }

    #[test]
    fn unsupported_scheme() {
        let mut c = Client::new(Fake(world(&[])));
        assert_eq!(c.get(&Url::parse("ftp://a/").unwrap()).unwrap_err(), HttpError::UnsupportedScheme);
    }
}
