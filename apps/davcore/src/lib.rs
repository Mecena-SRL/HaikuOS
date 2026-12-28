//! CalDAV (RFC 4791) e CardDAV (RFC 6352) per Calendario e Contatti. Il cliente non ha rete propria:
//! parla col `Filo` dell'app (come `postacore::Rete`), una richiesta per volta, senza mai aspettare:
//! `avvia`, poi `giro` finché dà la risposta. La password va solo in TLS (Basic).
#![no_std]
extern crate alloc;

pub mod http;
pub mod xml;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
pub use http::Risposta;
use xml::{esc, Pezzo};

/// Come `postacore::Rete`: `leggi` dà 0 se non c'è ancora nulla, `None` se è chiuso.
pub trait Filo {
    fn apri(&mut self, k: usize, host: &str, porta: u16, cifrato: bool) -> bool;
    fn scrivi(&mut self, k: usize, d: &[u8]) -> bool;
    fn leggi(&mut self, k: usize, b: &mut [u8]) -> Option<usize>;
    fn chiudi(&mut self, k: usize);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tipo {
    Calendario,
    Rubrica,
}

impl Tipo {
    fn ns(self) -> &'static str {
        match self {
            Tipo::Calendario => "urn:ietf:params:xml:ns:caldav",
            Tipo::Rubrica => "urn:ietf:params:xml:ns:carddav",
        }
    }
    fn scelte(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Tipo::Calendario => ("/.well-known/caldav", "calendar-home-set", "calendar-multiget", "calendar-data"),
            Tipo::Rubrica => ("/.well-known/carddav", "addressbook-home-set", "addressbook-multiget", "address-data"),
        }
    }
    pub fn mime(self) -> &'static str {
        match self {
            Tipo::Calendario => "text/calendar; charset=utf-8",
            Tipo::Rubrica => "text/vcard; charset=utf-8",
        }
    }
}

/// Indirizzo: `https://host:porta/percorso`; senza schema è https. `http` solo per le prove in casa.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Url {
    pub cifrato: bool,
    pub host: String,
    pub porta: u16,
    pub percorso: String,
}

impl Url {
    pub fn leggi(s: &str) -> Option<Url> {
        let s = s.trim();
        let (cifrato, r) = match s.split_once("://") {
            Some(("http", r)) => (false, r),
            Some(("https", r)) => (true, r),
            Some(_) => return None,
            None => (true, s),
        };
        let (h, p) = r.find('/').map_or((r, "/"), |i| r.split_at(i));
        let (host, porta) = match h.rsplit_once(':') {
            Some((a, b)) => (a, b.parse().ok()?),
            None => (h, if cifrato { 443 } else { 80 }),
        };
        (!host.is_empty()).then(|| Url { cifrato, host: host.into(), porta, percorso: p.into() })
    }

    /// Un href del server: intero, assoluto o relativo. La password non segue verso il chiaro.
    pub fn segui(&self, href: &str) -> Option<Url> {
        if href.contains("://") {
            return Url::leggi(href).filter(|u| u.cifrato || !self.cifrato);
        }
        let mut u = self.clone();
        u.percorso = if href.starts_with('/') { href.into() } else { format!("{}{href}", &u.percorso[..u.percorso.rfind('/').map_or(0, |i| i + 1)]) };
        Some(u)
    }

    /// Stesso dominio (gli ultimi due pezzi): solo lì va la password dopo un rimando.
    fn fidato(&self, altro: &Url) -> bool {
        let dominio = |h: &str| h.rsplitn(3, '.').take(2).collect::<Vec<_>>().join(".");
        dominio(&self.host) == dominio(&altro.host)
    }
}

#[derive(Debug)]
pub enum Errore {
    Rete,
    /// 401 o 403: password (per le app) sbagliata.
    Password,
    Stato(u16),
    Risposta,
}

struct Giro {
    metodo: &'static str,
    altre: Vec<(&'static str, String)>,
    corpo: String,
    da_scrivere: bool,
    arrivato: Vec<u8>,
    /// Ms dell'ultimo byte.
    fermo: u32,
    rimandi: u8,
}

/// Un server con un account: una richiesta per volta sul flusso `k`.
pub struct Cliente {
    pub base: Url,
    pub utente: String,
    segreto: String,
    k: usize,
    ora: Option<(Url, Giro)>,
}

impl Cliente {
    pub fn nuovo(base: Url, utente: &str, segreto: &str, k: usize) -> Cliente {
        Cliente { base, utente: utente.into(), segreto: segreto.into(), k, ora: None }
    }

    pub fn occupato(&self) -> bool {
        self.ora.is_some()
    }

    /// Mette in viaggio una richiesta (al posto di quella che c'era).
    pub fn avvia(&mut self, metodo: &'static str, dove: Url, altre: &[(&'static str, &str)], corpo: String) {
        let altre = altre.iter().map(|a| (a.0, a.1.into())).collect();
        self.ora = Some((dove, Giro { metodo, altre, corpo, da_scrivere: true, arrivato: Vec::new(), fermo: 0, rimandi: 0 }));
    }

    pub fn propfind(&mut self, dove: Url, profondita: &str, corpo: String) {
        self.avvia("PROPFIND", dove, &[("Depth", profondita), ("Content-Type", "application/xml; charset=utf-8")], corpo);
    }

    pub fn report(&mut self, dove: Url, corpo: String) {
        self.avvia("REPORT", dove, &[("Depth", "1"), ("Content-Type", "application/xml; charset=utf-8")], corpo);
    }

    /// Scrive una scheda o un evento: `etag` vuoto = dev'essere nuovo, se no dev'essere ancora quello.
    pub fn put(&mut self, dove: Url, tipo: Tipo, etag: &str, dati: String) {
        let nuovo = if etag.is_empty() { "*" } else { "" };
        self.avvia("PUT", dove, &[("Content-Type", tipo.mime()), ("If-Match", etag), ("If-None-Match", nuovo)], dati);
    }

    pub fn delete(&mut self, dove: Url, etag: &str) {
        self.avvia("DELETE", dove, &[("If-Match", etag)], String::new());
    }

    /// Manda avanti; `ms` = orologio. La risposta una volta sola. 412 = cambiato sul server.
    pub fn giro(&mut self, filo: &mut dyn Filo, ms: u32) -> Option<Result<Risposta, Errore>> {
        let (dove, g) = self.ora.as_mut()?;
        let r = if g.da_scrivere {
            let altre: Vec<(&str, &str)> = g.altre.iter().map(|a| (a.0, a.1.as_str())).collect();
            let host = if dove.porta == if dove.cifrato { 443 } else { 80 } { dove.host.clone() } else { format!("{}:{}", dove.host, dove.porta) };
            let testo = http::richiesta(g.metodo, &host, &dove.percorso, &self.utente, &self.segreto, &altre, &g.corpo);
            (g.da_scrivere, g.fermo) = (false, ms);
            if filo.apri(self.k, &dove.host, dove.porta, dove.cifrato) && filo.scrivi(self.k, &testo) {
                return None;
            }
            Err(Errore::Rete)
        } else {
            let mut b = [0u8; 4096];
            let mut chiusa = false;
            while g.arrivato.len() <= http::MASSIMO {
                match filo.leggi(self.k, &mut b) {
                    Some(0) => break,
                    Some(n) => {
                        g.arrivato.extend_from_slice(&b[..n.min(4096)]);
                        g.fermo = ms;
                    }
                    None => {
                        chiusa = true;
                        break;
                    }
                }
            }
            match http::leggi(&g.arrivato, chiusa) {
                Some(r) => Ok(r),
                None if chiusa || g.arrivato.len() > http::MASSIMO || ms.wrapping_sub(g.fermo) > 30_000 => Err(Errore::Rete),
                None => return None,
            }
        };
        filo.chiudi(self.k);
        let (dove, mut g) = self.ora.take()?;
        Some(match r {
            Ok(r) if matches!(r.stato, 301 | 302 | 307 | 308) && g.rimandi < 4 => match dove.segui(&r.dove).filter(|u| dove.fidato(u)) {
                Some(u) => {
                    (g.da_scrivere, g.rimandi) = (true, g.rimandi + 1);
                    g.arrivato.clear();
                    self.ora = Some((u, g));
                    return None;
                }
                None => Err(Errore::Stato(r.stato)),
            },
            Ok(r) if matches!(r.stato, 401 | 403) => Err(Errore::Password),
            Ok(r) if r.stato >= 300 => Err(Errore::Stato(r.stato)),
            r => r,
        })
    }
}

/// Una «response» del multistatus: le proprietà che servono a calendari e rubriche.
#[derive(Default, Debug, Clone)]
pub struct Voce {
    pub href: String,
    pub etag: String,
    pub ctag: String,
    pub nome: String,
    pub colore: String,
    /// Componenti ammesse dal calendario (VEVENT, VTODO).
    pub componenti: Vec<String>,
    /// Il file (`calendar-data` o `address-data`).
    pub dati: String,
    pub principal: String,
    pub casa: String,
    /// È una raccolta di questo tipo?
    pub calendario: bool,
    pub rubrica: bool,
    /// Sparita (404 nella risposta).
    pub via: bool,
}

pub fn multistatus(s: &str) -> Vec<Voce> {
    let (mut v, mut x, mut dentro) = (Vec::new(), None::<Voce>, Vec::<&str>::new());
    for p in xml::pezzi(s) {
        match p {
            Pezzo::Apre(n, t) => {
                dentro.push(n);
                if n == "response" {
                    x = Some(Voce::default());
                }
                let Some(x) = x.as_mut() else { continue };
                match n {
                    "calendar" => x.calendario = true,
                    "addressbook" => x.rubrica = true,
                    "comp" => x.componenti.extend(t.split("name=").nth(1).and_then(|r| r.split(['"', '\'']).nth(1)).map(String::from)),
                    _ => {}
                }
            }
            Pezzo::Testo(t) => {
                let (Some(x), Some(&n)) = (x.as_mut(), dentro.last()) else { continue };
                let padre = dentro.len().checked_sub(2).map_or("", |i| dentro[i]);
                match (n, padre) {
                    ("href", "current-user-principal") => x.principal = t.trim().into(),
                    ("href", "calendar-home-set" | "addressbook-home-set") => x.casa = t.trim().into(),
                    ("href", "response") => x.href = t.trim().into(),
                    ("getetag", _) => x.etag = t.trim().into(),
                    ("getctag", _) => x.ctag = t.trim().into(),
                    ("displayname", _) => x.nome = t.trim().into(),
                    ("calendar-color", _) => x.colore = t.trim().into(),
                    ("calendar-data" | "address-data", _) => x.dati = t,
                    ("status", "response") => x.via = t.contains(" 404 "),
                    _ => {}
                }
            }
            Pezzo::Chiude(n) => {
                dentro.pop();
                if n == "response" {
                    v.extend(x.take());
                }
            }
        }
    }
    v
}

fn prop(dentro: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propfind xmlns:d=\"DAV:\" xmlns:cs=\"http://calendarserver.org/ns/\" xmlns:i=\"http://apple.com/ns/ical/\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\" xmlns:a=\"urn:ietf:params:xml:ns:carddav\"><d:prop>{dentro}</d:prop></d:propfind>")
}

/// Nomi ed etag di quel che c'è in una raccolta (PROPFIND, profondità 1).
pub fn corpo_etag() -> String {
    prop("<d:getetag/>")
}

/// I file chiesti, tutti insieme (REPORT).
pub fn corpo_multiget(tipo: Tipo, hrefs: &[&str]) -> String {
    let (_, _, rapporto, dati) = tipo.scelte();
    let mut o = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><c:{rapporto} xmlns:d=\"DAV:\" xmlns:c=\"{}\"><d:prop><d:getetag/><c:{dati}/></d:prop>", tipo.ns());
    for h in hrefs {
        o.push_str(&format!("<d:href>{}</d:href>", esc(h)));
    }
    o.push_str(&format!("</c:{rapporto}>"));
    o
}

/// Confronto fra quel che si ha (href, etag) e il server: (da scaricare, spariti).
pub fn confronta<'a>(miei: &'a [(String, String)], server: &'a [Voce]) -> (Vec<&'a str>, Vec<&'a str>) {
    let file = |v: &&Voce| !v.etag.is_empty() && !v.href.ends_with('/');
    let nuovi = server.iter().filter(file).filter(|v| !miei.iter().any(|m| m.0 == v.href && m.1 == v.etag)).map(|v| v.href.as_str()).collect();
    let via = miei.iter().filter(|m| !server.iter().any(|v| v.href == m.0)).map(|m| m.0.as_str()).collect();
    (nuovi, via)
}

/// Dall'indirizzo del server alle raccolte dell'account: `.well-known`, principal, casa, elenco.
pub struct Scoperta {
    tipo: Tipo,
    passo: u8,
    dove: Url,
}

impl Scoperta {
    pub fn avvia(c: &mut Cliente, tipo: Tipo) -> Scoperta {
        let mut dove = c.base.clone();
        // Un percorso scritto dall'utente vale com'è.
        if dove.percorso == "/" {
            dove.percorso = tipo.scelte().0.into();
        }
        c.propfind(dove.clone(), "0", prop("<d:current-user-principal/>"));
        Scoperta { tipo, passo: 0, dove }
    }

    /// Da chiamare finché dà le raccolte (indirizzo intero in `href`).
    pub fn giro(&mut self, c: &mut Cliente, filo: &mut dyn Filo, ms: u32) -> Option<Result<Vec<(Url, Voce)>, Errore>> {
        let r = match c.giro(filo, ms)? {
            Ok(r) => r,
            // Senza `.well-known` si parte dalla radice.
            Err(Errore::Stato(404 | 405)) if self.passo == 0 && self.dove.percorso.starts_with("/.well-known/") => {
                self.dove.percorso = "/".into();
                c.propfind(self.dove.clone(), "0", prop("<d:current-user-principal/>"));
                return None;
            }
            Err(e) => return Some(Err(e)),
        };
        let v = multistatus(&String::from_utf8_lossy(&r.corpo));
        let casa = tipo_casa(self.tipo);
        if self.passo == 2 {
            return Some(Ok(v
                .into_iter()
                .filter(|x| if self.tipo == Tipo::Rubrica { x.rubrica } else { x.calendario })
                .filter_map(|x| Some((self.dove.segui(&x.href)?, x)))
                .collect()));
        }
        let href = v.iter().map(|x| if self.passo == 0 { &x.principal } else { &x.casa }).find(|h| !h.is_empty());
        let Some(u) = href.and_then(|h| self.dove.segui(h)).filter(|u| self.dove.fidato(u)) else { return Some(Err(Errore::Risposta)) };
        self.dove = u;
        self.passo += 1;
        if self.passo == 1 {
            c.propfind(self.dove.clone(), "0", prop(casa));
        } else {
            c.propfind(self.dove.clone(), "1", prop("<d:resourcetype/><d:displayname/><cs:getctag/><i:calendar-color/><c:supported-calendar-component-set/>"));
        }
        None
    }
}

fn tipo_casa(t: Tipo) -> &'static str {
    match t {
        Tipo::Calendario => "<c:calendar-home-set/>",
        Tipo::Rubrica => "<a:addressbook-home-set/>",
    }
}
