//! Memoria dei siti per origine (schema+host+porta): `localStorage`, Cache API, service worker e cookie, ognuno nel suo
//! archivio (`vault.rs`). Ogni pagina viva riceve solo il blocco della propria origine, quindi un'altra origine non può
//! leggerlo; le finestre che tengono una copia di `Storage` vedono gli stessi dati.
use crate::common::Common;
use crate::net::{CookieJar, Jar};
use crate::vault::{num, take_num, take_text, text, Disk, Full, Spot, Vault};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ops::Bound;

/// Tetto di `localStorage`/`sessionStorage` per origine (chiavi + valori), come nei browser.
pub const QUOTA_LOCAL: usize = 5 * 1024 * 1024;
/// Ogni quanto si mette al sicuro quello che è cambiato, in millisecondi.
const EVERY: f64 = 2000.0;

/// `localStorage` o `sessionStorage`: chiavi in ordine, byte in tutto, e l'ultima chiave chiesta per numero.
#[derive(Default)]
pub struct Local {
    map: BTreeMap<String, String>,
    size: usize,
    last: Option<(usize, String)>,
}

impl Local {
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    pub fn size(&self) -> usize {
        self.size
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.map.get(k).map(|v| &**v)
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(|k| &**k)
    }
    /// La chiave numero `i`. Di solito si chiedono in fila.
    pub fn key(&mut self, i: usize) -> Option<&str> {
        let near = self.last.as_ref().filter(|l| l.0 + 1 == i).map(|l| (Bound::Excluded(&*l.1), Bound::Unbounded));
        let k = match near {
            Some(r) => self.map.range::<str, _>(r).next(),
            None => self.map.iter().nth(i),
        }?;
        self.last = Some((i, k.0.clone()));
        Some(k.0)
    }
    /// Quanto sarebbe grande dopo aver messo `v` in `k`.
    fn after(&self, k: &str, v: &str) -> usize {
        self.size + v.len() + self.map.get(k).map_or(k.len(), |_| 0) - self.map.get(k).map_or(0, |o| o.len())
    }
    fn set(&mut self, k: &str, v: Option<&str>) {
        self.last = None;
        match v {
            Some(v) => {
                self.size = self.after(k, v);
                self.map.insert(k.into(), v.into());
            }
            None => self.size -= self.map.remove(k).map_or(0, |o| k.len() + o.len()),
        }
    }
}

/// Risposta salvata nella Cache API.
#[derive(Clone, Default)]
pub struct Cached {
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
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

impl Worker {
    fn pack(&self) -> Vec<u8> {
        let mut o = alloc::vec![self.state << 1 | self.module as u8];
        let parts = self.imports.iter().flat_map(|i| [&i.0, &i.1]);
        [&self.scope, &self.url, &self.script].into_iter().chain(parts).for_each(|s| text(&mut o, s));
        o
    }
    fn unpack(id: u32, mut b: &[u8]) -> Option<Worker> {
        let b = &mut b;
        let head = *b.split_off_first()?;
        let mut w = Worker { id, state: head >> 1, module: head & 1 == 1, scope: take_text(b)?, url: take_text(b)?, script: take_text(b)?, imports: Vec::new() };
        while let Some(u) = take_text(b) {
            w.imports.push((u, take_text(b)?));
        }
        Some(w)
    }
}

/// Le chiavi nell'archivio di un sito: `l` + chiave = una voce di `localStorage`; `w` + numero = un worker; `C` + numero +
/// nome = una cache; `c` + numero della cache + ordine + indirizzo = una sua risposta; IndexedDB in `common.rs`.
const LOCAL: u8 = b'l';
const WORKER: u8 = b'w';
const CACHE: u8 = b'C';
const REPLY: u8 = b'c';

pub(crate) fn key(area: u8, parts: &[&[u8]]) -> Vec<u8> {
    [&[area][..], &parts.concat()].concat()
}
pub(crate) fn wide(b: &[u8]) -> u32 {
    b.get(..4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

pub struct Origin {
    pub name: String,
    pub vault: Vault,
    /// `localStorage`: dal disco arriva alla prima domanda.
    local: Option<Local>,
    pub workers: Vec<Worker>,
    /// I worker com'erano nell'archivio: numero, stato, quanti script importati.
    kept: Vec<(u32, u8, usize)>,
    /// L'ultimo numero dato a un worker, a una cache, a una risposta o a una base di dati.
    pub last: u32,
    /// Quello che le pagine aperte si dividono.
    pub common: Common,
    /// Specchio di `Browser::online`, per `navigator.onLine` dentro i worker.
    pub online: bool,
}

pub type Shared = Rc<RefCell<Origin>>;

pub fn new_shared(name: &str) -> Shared {
    Rc::new(RefCell::new(Origin::new(name, Vault::ram())))
}

impl Origin {
    fn new(name: &str, vault: Vault) -> Origin {
        let workers: Vec<Worker> = vault.under(&[WORKER]).filter_map(|(k, s)| Worker::unpack(wide(&k[1..]), &vault.read(s)?)).collect();
        let replies = vault.under(&[REPLY]).map(|x| wide(x.0.get(5..).unwrap_or(&[])));
        let last = vault.under(&[CACHE]).map(|x| wide(&x.0[1..])).chain(replies).chain(workers.iter().map(|w| w.id)).max().unwrap_or(0);
        let mut o = Origin { name: name.into(), vault, local: None, workers, kept: Vec::new(), last, common: Common::default(), online: true };
        o.last = o.bases().map(|b| b.0).fold(last, u32::max);
        o.kept = o.now();
        o
    }
    fn now(&self) -> Vec<(u32, u8, usize)> {
        self.workers.iter().map(|w| (w.id, w.state, w.imports.len())).collect()
    }
    /// Mette al sicuro quello che è cambiato.
    fn save(&mut self) {
        let now = self.now();
        if self.vault.lasting() && now != self.kept {
            let mut u = self.vault.begin();
            self.vault.clear(&[WORKER], &mut u);
            if self.workers.iter().all(|w| self.vault.put(&key(WORKER, &[&w.id.to_be_bytes()]), &w.pack(), &mut u).is_ok()) {
                self.vault.commit(u);
                self.kept = now;
            } else {
                self.vault.rollback(u);
            }
        }
        if self.vault.dirty() {
            self.vault.save();
        }
    }
    /// Via tutto, anche sotto gli occhi delle pagine aperte.
    fn clear(&mut self) {
        self.vault.wipe();
        self.local = None;
        self.workers.clear();
        self.kept.clear();
        self.forget_all();
    }

    /// Memoria che serve a `localStorage` se è ancora sul disco.
    pub fn asleep(&self) -> usize {
        if self.local.is_some() { 0 } else { self.vault.under(&[LOCAL]).map(|x| x.0.len() + x.1.len as usize + 128).sum() }
    }
    pub fn local(&mut self) -> &mut Local {
        self.local.get_or_insert_with(|| {
            let mut l = Local::default();
            for (k, s) in self.vault.under(&[LOCAL]) {
                let v = self.vault.read(s).unwrap_or_default();
                l.set(&String::from_utf8_lossy(&k[1..]), Some(&String::from_utf8_lossy(&v)));
            }
            l
        })
    }
    pub fn set_local(&mut self, k: &str, v: Option<&str>) -> Result<(), Full> {
        if v.is_some_and(|v| self.local().after(k, v) > QUOTA_LOCAL) {
            return Err(Full);
        }
        if self.vault.lasting() {
            self.vault.set(&key(LOCAL, &[k.as_bytes()]), v.map(|v| v.as_bytes()))?;
        }
        self.local().set(k, v);
        Ok(())
    }
    pub fn clear_local(&mut self) {
        let mut u = self.vault.begin();
        self.vault.clear(&[LOCAL], &mut u);
        self.vault.commit(u);
        self.local = Some(Local::default());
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

    /// Le cache nell'ordine in cui sono nate: numero e nome.
    pub fn caches(&self) -> impl Iterator<Item = (u32, &str)> {
        self.vault.under(&[CACHE]).map(|x| (wide(&x.0[1..]), str::from_utf8(x.0.get(5..).unwrap_or(&[])).unwrap_or("")))
    }
    fn cache(&self, name: &str) -> Option<u32> {
        self.caches().find(|c| c.1 == name).map(|c| c.0)
    }
    pub fn open_cache(&mut self, name: &str) -> Result<(), Full> {
        if self.cache(name).is_some() {
            return Ok(());
        }
        self.last += 1;
        self.vault.set(&key(CACHE, &[&self.last.to_be_bytes(), name.as_bytes()]), Some(&[]))
    }
    pub fn drop_cache(&mut self, name: &str) -> bool {
        let Some(n) = self.cache(name) else { return false };
        let mut u = self.vault.begin();
        self.vault.clear(&key(CACHE, &[&n.to_be_bytes()]), &mut u);
        self.vault.clear(&key(REPLY, &[&n.to_be_bytes()]), &mut u);
        self.vault.commit(u);
        true
    }
    /// Le risposte di una cache, o di tutte: chiave, indirizzo e dove stanno.
    pub fn replies(&self, name: Option<&str>) -> impl Iterator<Item = (&[u8], &str, Spot)> {
        let one = name.map(|n| self.cache(n));
        let all = self.vault.range(Bound::Included(&[REPLY]), Bound::Excluded(&[REPLY + 1]));
        all.filter(move |x| one.is_none_or(|n| n == Some(wide(&x.0[1..])))).map(|(k, s)| (k, str::from_utf8(k.get(9..).unwrap_or(&[])).unwrap_or(""), s))
    }
    /// Mette una risposta in fondo a una cache; quella di prima allo stesso indirizzo va via.
    pub fn keep(&mut self, name: &str, e: &Cached) -> Result<(), Full> {
        let Some(n) = self.cache(name) else { return Ok(()) };
        let mut v = Vec::with_capacity(e.body.len() + 1024);
        num(&mut v, e.status as u64);
        num(&mut v, e.headers.len() as u64);
        e.headers.iter().flat_map(|h| [&h.0, &h.1]).for_each(|s| text(&mut v, s));
        v.extend_from_slice(&e.body);
        self.last += 1;
        let k = key(REPLY, &[&n.to_be_bytes(), &self.last.to_be_bytes(), e.url.as_bytes()]);
        let old: Vec<Box<[u8]>> = self.replies(Some(name)).filter(|x| x.1 == e.url).map(|x| x.0.into()).collect();
        let mut u = self.vault.begin();
        old.iter().for_each(|k| self.vault.del(k, &mut u));
        let r = self.vault.put(&k, &v, &mut u);
        if r.is_ok() { self.vault.commit(u) } else { self.vault.rollback(u) }
        r
    }
    pub fn reply(&self, url: &str, s: Spot) -> Option<Cached> {
        let mut v = self.vault.read(s)?;
        let mut b = &v[..];
        let status = take_num(&mut b)? as u16;
        let headers = (0..take_num(&mut b)?).map(|_| Some((take_text(&mut b)?, take_text(&mut b)?))).collect::<Option<_>>()?;
        let body = v.len() - b.len();
        v.drain(..body);
        Some(Cached { url: url.into(), status, headers, body: v })
    }
    pub fn forget(&mut self, name: &str, url: &str) -> bool {
        let old: Vec<Box<[u8]>> = self.replies(Some(name)).filter(|x| x.1 == url).map(|x| x.0.into()).collect();
        let mut u = self.vault.begin();
        old.iter().for_each(|k| self.vault.del(k, &mut u));
        self.vault.commit(u);
        !old.is_empty()
    }
}

/// Gli archivi di tutti i siti: chi ne tiene una copia vede gli stessi.
#[derive(Clone, Default)]
pub struct Storage(Rc<RefCell<House>>);

#[derive(Default)]
struct House {
    disk: Option<Rc<dyn Disk>>,
    origins: BTreeMap<String, Shared>,
    /// I cookie, e l'archivio che li tiene.
    jar: Option<(Jar, Vault)>,
    /// Quando si mette al sicuro la prossima volta.
    next: f64,
}

const COOKIES: &str = "cookies";

/// La parte di un disco i cui nomi cominciano tutti allo stesso modo.
struct Dentro(Rc<dyn Disk>, String);

impl Disk for Dentro {
    fn list(&self, head: &str) -> Vec<(String, u64)> {
        let v = self.0.list(&format!("{}{head}", self.1));
        v.into_iter().filter_map(|(n, z)| Some((n.strip_prefix(&self.1)?.into(), z))).collect()
    }
    fn read(&self, name: &str, at: u64, n: usize) -> Option<Vec<u8>> {
        self.0.read(&format!("{}{name}", self.1), at, n)
    }
    fn write(&self, name: &str, at: u64, b: &[u8]) -> bool {
        self.0.write(&format!("{}{name}", self.1), at, b)
    }
    fn remove(&self, name: &str) {
        self.0.remove(&format!("{}{name}", self.1));
    }
    fn sync(&self) -> bool {
        self.0.sync()
    }
    fn room(&self) -> u64 {
        self.0.room()
    }
}

/// Il nome dei file di un sito: `https+++app.test`, `http+++localhost+8080`. Quelli strani restano in memoria.
fn label(origin: &str) -> Option<String> {
    let (scheme, host) = origin.split_once("://")?;
    let plain = host.len() < 200 && host.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b':'));
    plain.then(|| format!("{scheme}+++{}", host.replace(':', "+")))
}

impl House {
    fn vault(&self, name: Option<String>) -> Vault {
        self.disk.clone().zip(name).and_then(|(d, n)| Vault::open(d, &n)).unwrap_or_else(Vault::ram)
    }
    fn save(&mut self) {
        self.origins.values().for_each(|o| if let Ok(mut o) = o.try_borrow_mut() { o.save() });
        if let Some((jar, v)) = &mut self.jar {
            jar.borrow_mut().save(v);
        }
    }
}

impl Drop for House {
    fn drop(&mut self) {
        self.save();
    }
}

impl Storage {
    /// Gli archivi che stanno su un disco.
    pub fn on(disk: Rc<dyn Disk>) -> Storage {
        let s = Storage::default();
        s.0.borrow_mut().disk = Some(disk);
        s
    }
    /// Gli archivi di un'app a parte: stesso disco, nomi col prefisso `capo`, cookie e dati suoi.
    pub fn dentro(&self, capo: &str) -> Storage {
        let disk = self.0.borrow().disk.clone();
        disk.map_or_else(Storage::default, |d| Storage::on(Rc::new(Dentro(d, format!("{capo}.")))))
    }
    /// Blocco dell'origine (creato se manca); `None` per le origini opache (`null`, `about:`).
    pub fn get(&self, origin: &str) -> Option<Shared> {
        if !(origin.starts_with("http://") || origin.starts_with("https://")) {
            return None;
        }
        let mut h = self.0.borrow_mut();
        if let Some(o) = h.origins.get(origin) {
            return Some(o.clone());
        }
        let o = Rc::new(RefCell::new(Origin::new(origin, h.vault(label(origin)))));
        h.origins.insert(origin.into(), o.clone());
        Some(o)
    }
    /// I cookie. Quelli di sessione finiscono quando nessuna finestra li tiene più.
    pub fn jar(&self) -> Jar {
        let mut h = self.0.borrow_mut();
        let new = h.jar.is_none().then(|| h.vault(Some(COOKIES.to_string())));
        let (jar, _) = match new {
            Some(v) => h.jar.insert((Rc::new(RefCell::new(CookieJar::open(&v))), v)),
            None => h.jar.get_or_insert_default(),
        };
        if Rc::strong_count(jar) == 1 {
            jar.borrow_mut().clear_session();
        }
        jar.clone()
    }
    /// Ogni tanto (`now` in millisecondi) mette al sicuro quello che è cambiato, e lascia andare i siti chiusi.
    pub fn tick(&self, now: f64) {
        let mut h = self.0.borrow_mut();
        if (now - h.next).abs() < EVERY {
            return;
        }
        h.next = now;
        h.save();
        h.origins.retain(|_, o| Rc::strong_count(o) > 1 || !o.borrow().vault.lasting());
    }
    /// Mette tutto al sicuro adesso.
    pub fn save(&self) {
        self.0.borrow_mut().save();
    }
    /// Cancella i dati di un'origine; `"*"` = di tutte, e i cookie.
    pub fn clear(&self, origin: &str) {
        let mut h = self.0.borrow_mut();
        let all = origin == "*";
        if let Some((jar, v)) = h.jar.as_mut().filter(|_| all) {
            jar.borrow_mut().clear();
            v.wipe();
        }
        h.origins.retain(|n, o| {
            let it = all || n == origin;
            if it {
                o.borrow_mut().clear();
            }
            !it || Rc::strong_count(o) > 1
        });
        if let Some(d) = &h.disk {
            let one = label(origin);
            d.list("").iter().filter(|f| all || f.0.split(['@', '#']).next() == one.as_deref()).for_each(|f| d.remove(&f.0));
            d.sync();
        }
    }
}

/// Contesto sicuro per i service worker: https oppure localhost.
pub fn secure_origin(origin: &str) -> bool {
    origin.starts_with("https://") || origin.strip_prefix("http://").is_some_and(|h| h.split(':').next() == Some("localhost"))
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
