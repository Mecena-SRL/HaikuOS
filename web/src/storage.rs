//! Memoria dei siti per origine (schema+host+porta): `localStorage`, Cache API e service worker.
//! La possiede il `Browser` (la scrivania la salva con `export`/`import`); ogni pagina viva riceve
//! solo il blocco della propria origine, quindi un'altra origine non può leggerlo.
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

/// Tetto di `localStorage`/`sessionStorage` per origine (chiavi + valori), come nei browser.
pub const QUOTA_LOCAL: usize = 5 * 1024 * 1024;
/// Tetto della Cache API per origine (la memoria del kernel è poca).
pub const QUOTA_CACHE: usize = 16 * 1024 * 1024;

/// Risposta salvata nella Cache API.
#[derive(Clone, Default)]
pub struct Cached {
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Cached {
    /// Quanto conta per il tetto.
    pub fn size(&self) -> usize {
        self.url.len() + self.body.len() + self.headers.iter().map(|h| h.0.len() + h.1.len()).sum::<usize>()
    }
}

/// A che punto è un service worker: da installare; risponde alle pagine; pronto, ma aspetta che quello di prima finisca.
pub const NEW: u8 = 0;
pub const ACTIVE: u8 = 1;
pub const WAITING: u8 = 2;

/// Service worker registrato: ambito (prefisso di percorso), indirizzo e testo dello script.
#[derive(Clone, Default)]
pub struct Worker {
    /// Numero, diverso per ogni versione dello script.
    pub id: u32,
    pub scope: String,
    pub url: String,
    pub script: String,
    /// Lo script è un modulo ES.
    pub module: bool,
    pub state: u8,
    /// Gli script che ha importato mentre si installava: indirizzo e testo.
    pub imports: Vec<(String, String)>,
}

#[derive(Default)]
pub struct Origin {
    pub name: String,
    pub local: Vec<(String, String)>,
    pub caches: Vec<(String, Vec<Cached>)>,
    pub workers: Vec<Worker>,
    /// L'ultimo numero dato a un worker.
    last: u32,
    /// Specchio di `Browser::online`, per `navigator.onLine` dentro i worker.
    pub online: bool,
}

pub type Shared = Rc<RefCell<Origin>>;

pub fn new_shared(name: &str) -> Shared {
    Rc::new(RefCell::new(Origin { name: name.into(), online: true, ..Default::default() }))
}

impl Origin {
    pub fn local_size(&self) -> usize {
        self.local.iter().map(|(k, v)| k.len() + v.len()).sum()
    }

    pub fn cache_size(&self) -> usize {
        self.caches.iter().map(|c| c.0.len() + 100 + c.1.iter().map(Cached::size).sum::<usize>()).sum()
    }

    fn is_empty(&self) -> bool {
        self.local.is_empty() && self.caches.is_empty() && self.workers.is_empty()
    }

    /// Registra un worker e gli dà un numero.
    pub fn enrol(&mut self, w: Worker) -> u32 {
        self.last += 1;
        self.workers.push(Worker { id: self.last, ..w });
        self.last
    }

    /// Worker il cui ambito copre `path` (il più specifico).
    pub fn worker_for(&self, path: &str) -> Option<&Worker> {
        self.workers.iter().filter(|w| w.state == ACTIVE && path.starts_with(w.scope.as_str())).max_by_key(|w| w.scope.len())
    }
}

#[derive(Default)]
pub struct Storage {
    pub origins: BTreeMap<String, Shared>,
}

impl Storage {
    /// Blocco dell'origine (creato se manca); `None` per le origini opache (`null`, `about:`).
    pub fn get(&mut self, origin: &str) -> Option<Shared> {
        if !(origin.starts_with("http://") || origin.starts_with("https://")) {
            return None;
        }
        Some(self.origins.entry(origin.into()).or_insert_with(|| new_shared(origin)).clone())
    }

    /// Cancella i dati di un'origine (`"*"` = tutto).
    pub fn clear(&mut self, origin: &str) {
        if origin == "*" {
            self.origins.clear();
        } else {
            self.origins.remove(origin);
        }
    }

    /// Testo semplice, una riga per voce, campi separati da spazio con `% \n \r \t` e i byte che non sono testo in
    /// `%XX`: `O origine`, `L chiave valore`, `W ambito stato sorgente indirizzo [url testo]…` (stato con `m` davanti = un
    /// modulo), `C nome`, `R url stato corpo [k v]…`.
    pub fn export(&self) -> String {
        let mut s = String::from("haiku-storage 1\n");
        for (name, o) in &self.origins {
            let o = o.borrow();
            if o.is_empty() {
                continue;
            }
            s += &alloc::format!("O {}\n", esc(name));
            for (k, v) in &o.local {
                s += &alloc::format!("L {} {}\n", esc(k), esc(v));
            }
            for w in &o.workers {
                s += &alloc::format!("W {} {}{} {} {}", esc(&w.scope), if w.module { "m" } else { "" }, w.state, esc(&w.script), esc(&w.url));
                for (u, t) in &w.imports {
                    s += &alloc::format!(" {} {}", esc(u), esc(t));
                }
                s.push('\n');
            }
            for (cn, es) in &o.caches {
                s += &alloc::format!("C {}\n", esc(cn));
                for e in es {
                    s += &alloc::format!("R {} {} {}", esc(&e.url), e.status, esc(&e.body));
                    for (k, v) in &e.headers {
                        s += &alloc::format!(" {} {}", esc(k), esc(v));
                    }
                    s.push('\n');
                }
            }
        }
        s
    }

    /// Sostituisce tutto con il testo di `export`; righe malformate e dati oltre i tetti si saltano.
    pub fn import(&mut self, all: &str) {
        self.origins.clear();
        let mut cur: Option<Shared> = None;
        let mut cache: Option<usize> = None;
        for line in all.lines() {
            let f: Vec<&str> = line.split(' ').collect();
            match (f[0], f.len()) {
                ("O", 2) => {
                    cache = None;
                    let n = text(f[1]);
                    cur = self.get(&n);
                }
                ("L", 3) => {
                    if let Some(o) = &cur {
                        let (k, v) = (text(f[1]), text(f[2]));
                        let mut o = o.borrow_mut();
                        if o.local_size() + k.len() + v.len() <= QUOTA_LOCAL {
                            o.local.push((k, v));
                        }
                    }
                }
                ("W", n) if n == 4 || n > 4 && n % 2 == 1 => {
                    if let Some(o) = &cur {
                        // lo stesso controllo del `register`: ambito sul percorso e origine sicura
                        let name = o.borrow().name.clone();
                        if secure_origin(&name) {
                            let imports = f.get(5..).unwrap_or(&[]).chunks(2).map(|p| (text(p[0]), text(p[1]))).collect();
                            let state = f[2].trim_start_matches('m').parse().unwrap_or(NEW);
                            o.borrow_mut().enrol(Worker { id: 0, scope: text(f[1]), module: f[2].starts_with('m'), state, script: text(f[3]), url: f.get(4).map_or(String::new(), |u| text(u)), imports });
                        }
                    }
                }
                ("C", 2) => {
                    if let Some(o) = &cur {
                        o.borrow_mut().caches.push((text(f[1]), Vec::new()));
                        cache = Some(o.borrow().caches.len() - 1);
                    }
                }
                ("R", n) if n >= 4 && n % 2 == 0 => {
                    if let (Some(o), Some(c)) = (&cur, cache) {
                        let e = Cached {
                            url: text(f[1]),
                            status: f[2].parse().unwrap_or(200),
                            body: unesc(f[3]),
                            headers: f[4..].chunks(2).map(|p| (text(p[0]), text(p[1]))).collect(),
                        };
                        let mut o = o.borrow_mut();
                        if o.cache_size() + e.size() <= QUOTA_CACHE {
                            o.caches[c].1.push(e);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Contesto sicuro per i service worker: https oppure localhost.
pub fn secure_origin(origin: &str) -> bool {
    origin.starts_with("https://") || origin.strip_prefix("http://").is_some_and(|h| h.split(':').next() == Some("localhost"))
}

fn esc(b: impl AsRef<[u8]>) -> String {
    let mut o = String::new();
    for c in b.as_ref().utf8_chunks() {
        for c in c.valid().chars() {
            match c {
                '%' | ' ' | '\n' | '\r' | '\t' => o += &alloc::format!("%{:02X}", c as u8),
                c => o.push(c),
            }
        }
        c.invalid().iter().for_each(|b| o += &alloc::format!("%{b:02X}"));
    }
    o
}

fn text(s: &str) -> String {
    String::from_utf8_lossy(&unesc(s)).into_owned()
}

fn unesc(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                o.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        o.push(b[i]);
        i += 1;
    }
    o
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Icon {
    pub src: String,
    pub sizes: String,
    pub kind: String,
}

/// Web App Manifest (indirizzi già assoluti; `start_url` vuoto = la pagina stessa).
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Manifest {
    pub name: String,
    pub short_name: String,
    pub start_url: String,
    pub scope: String,
    pub theme_color: Option<String>,
    pub background_color: Option<String>,
    pub display: String,
    pub icons: Vec<Icon>,
}
