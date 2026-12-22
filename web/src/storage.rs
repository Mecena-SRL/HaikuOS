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

/// Risposta salvata nella Cache API (corpo di testo già decodificato).
#[derive(Clone, Default)]
pub struct Cached {
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// Service worker registrato: ambito (prefisso di percorso), sorgente, e se ha già fatto `install`.
#[derive(Clone)]
pub struct Worker {
    pub scope: String,
    pub script: String,
    pub ready: bool,
}

#[derive(Default)]
pub struct Origin {
    pub name: String,
    pub local: Vec<(String, String)>,
    pub caches: Vec<(String, Vec<Cached>)>,
    pub workers: Vec<Worker>,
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
        self.caches.iter().flat_map(|c| &c.1).map(|e| e.url.len() + e.body.len() + e.headers.iter().map(|h| h.0.len() + h.1.len()).sum::<usize>()).sum()
    }

    fn is_empty(&self) -> bool {
        self.local.is_empty() && self.caches.is_empty() && self.workers.is_empty()
    }

    /// Worker il cui ambito copre `path` (il più specifico).
    pub fn worker_for(&self, path: &str) -> Option<&Worker> {
        self.workers.iter().filter(|w| w.ready && path.starts_with(w.scope.as_str())).max_by_key(|w| w.scope.len())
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

    /// Testo semplice, una riga per voce, campi separati da spazio con `% \n \r \t` in `%XX`:
    /// `O origine`, `L chiave valore`, `W ambito pronto sorgente`, `C nome`, `R url stato corpo [k v]…`.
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
                s += &alloc::format!("W {} {} {}\n", esc(&w.scope), w.ready as u8, esc(&w.script));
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
    pub fn import(&mut self, text: &str) {
        self.origins.clear();
        let mut cur: Option<Shared> = None;
        let mut cache: Option<usize> = None;
        for line in text.lines() {
            let f: Vec<&str> = line.split(' ').collect();
            match (f[0], f.len()) {
                ("O", 2) => {
                    cache = None;
                    let n = unesc(f[1]);
                    cur = self.get(&n);
                }
                ("L", 3) => {
                    if let Some(o) = &cur {
                        let (k, v) = (unesc(f[1]), unesc(f[2]));
                        let mut o = o.borrow_mut();
                        if o.local_size() + k.len() + v.len() <= QUOTA_LOCAL {
                            o.local.push((k, v));
                        }
                    }
                }
                ("W", 4) => {
                    if let Some(o) = &cur {
                        // lo stesso controllo del `register`: ambito sul percorso e origine sicura
                        let name = o.borrow().name.clone();
                        if secure_origin(&name) {
                            o.borrow_mut().workers.push(Worker { scope: unesc(f[1]), ready: f[2] == "1", script: unesc(f[3]) });
                        }
                    }
                }
                ("C", 2) => {
                    if let Some(o) = &cur {
                        o.borrow_mut().caches.push((unesc(f[1]), Vec::new()));
                        cache = Some(o.borrow().caches.len() - 1);
                    }
                }
                ("R", n) if n >= 4 && n % 2 == 0 => {
                    if let (Some(o), Some(c)) = (&cur, cache) {
                        let e = Cached {
                            url: unesc(f[1]),
                            status: f[2].parse().unwrap_or(200),
                            body: unesc(f[3]),
                            headers: f[4..].chunks(2).map(|p| (unesc(p[0]), unesc(p[1]))).collect(),
                        };
                        let mut o = o.borrow_mut();
                        if o.cache_size() + e.body.len() + e.url.len() <= QUOTA_CACHE {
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

fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '%' => o.push_str("%25"),
            ' ' => o.push_str("%20"),
            '\n' => o.push_str("%0A"),
            '\r' => o.push_str("%0D"),
            '\t' => o.push_str("%09"),
            c => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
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
    String::from_utf8_lossy(&o).into_owned()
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
