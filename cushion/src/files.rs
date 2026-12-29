//! I file visti da un programma Linux: il tratto `Files` e un albero in memoria (`Tree`), che fa da radice
//! dell'app con dentro le sue librerie. Un'app non vede altro che questo.
use crate::mem::{Page, PAGE};
use crate::{EEXIST, EISDIR, ENOENT, ENOSPC, ENOTEMPTY};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    File,
    Dir,
    Link,
}

#[derive(Clone, Copy, Debug)]
pub struct Stat {
    pub what: What,
    pub size: u64,
    /// Nanosecondi dal 1970.
    pub mtime: u64,
    pub exec: bool,
}

/// File e cartelle per numero. Gli errori sono numeri di Linux.
pub trait Files {
    fn root(&self) -> u64;
    fn parent(&self, id: u64) -> u64;
    fn child(&self, dir: u64, name: &str) -> Option<u64>;
    fn name(&self, id: u64) -> String;
    fn stat(&self, id: u64) -> Option<Stat>;
    fn list(&self, dir: u64) -> Vec<(String, u64)>;
    /// Dove porta un collegamento.
    fn link(&self, id: u64) -> Option<String>;
    fn read(&self, id: u64, off: u64, buf: &mut [u8]) -> usize;
    fn write(&mut self, id: u64, off: u64, data: &[u8]) -> Result<(), i64>;
    fn resize(&mut self, id: u64, len: u64) -> Result<(), i64>;
    fn create(&mut self, dir: u64, name: &str, what: What) -> Result<u64, i64>;
    fn remove(&mut self, id: u64) -> Result<(), i64>;
    fn rename(&mut self, id: u64, dir: u64, name: &str) -> Result<(), i64>;
    fn set_exec(&mut self, _id: u64, _on: bool) {}
    fn writable(&self, _id: u64) -> bool {
        true
    }
    /// Ora di modifica, in nanosecondi dal 1970.
    fn touch(&mut self, _id: u64, _ns: u64) {}
    /// La pagina `n` del file, se è già in memoria: chi lo mappa la divide invece di copiarla.
    fn page(&self, _id: u64, _n: u64) -> Option<Rc<Page>> {
        None
    }
    /// File tolto (`remove`) che ora nessuno tiene più aperto: il contenuto si può buttare.
    fn forget(&mut self, _id: u64) {}
    /// Byte liberi e in tutto dove il programma scrive i suoi file, se stanno su un disco.
    fn room(&self) -> Option<(u64, u64)> {
        None
    }
}

/// Un file, una cartella o un collegamento di uno `Store`: percorso, numero, com'è, dove porta.
pub struct Item {
    pub path: String,
    pub n: u64,
    pub stat: Stat,
    pub to: String,
}

/// I file che un'app tiene per sé, sul disco: si leggono quando servono e si scrivono subito. `None` e `false`: non si può,
/// di solito perché il posto è finito.
pub trait Store {
    /// Tutto quello che c'è, le cartelle prima di quello che contengono.
    fn all(&self) -> Vec<Item>;
    fn read(&self, n: u64, off: u64, len: usize) -> Vec<u8>;
    fn write(&self, n: u64, off: u64, b: &[u8]) -> bool;
    fn resize(&self, n: u64, len: u64) -> bool;
    /// Crea, con le cartelle che mancano; `to`: dove porta un collegamento.
    fn make(&self, path: &str, what: What, to: &str) -> Option<u64>;
    /// Anche questo fa le cartelle che mancano.
    fn rename(&self, from: &str, to: &str) -> bool;
    fn remove(&self, path: &str) -> bool;
    fn set_exec(&self, path: &str, on: bool);
    /// Byte liberi e in tutto.
    fn room(&self) -> (u64, u64);
    /// Quello che è stato scritto resta, anche se manca la corrente.
    fn sync(&self);
}

/// Dove aspettano i file tolti ma ancora aperti; se resta qualcosa lo butta chi tiene il disco, all'avvio.
pub const GONE: &str = ".tolti";
/// Quanto è lungo un pezzo tenuto in memoria, e quanti al massimo.
const BIT: u64 = 65536;
const BITS: usize = 64;

/// Le cartelle dell'albero che stanno su uno `Store`, ognuna col suo prefisso, e gli ultimi pezzi letti.
#[derive(Clone)]
struct Disk {
    store: Rc<dyn Store>,
    roots: Vec<(u64, String)>,
    bits: RefCell<Vec<(u64, u64, Vec<u8>)>>,
}

impl Disk {
    fn read(&self, n: u64, off: u64, buf: &mut [u8]) -> usize {
        let mut k = 0;
        let mut bits = self.bits.borrow_mut();
        while k < buf.len() {
            let (at, o) = ((off + k as u64) / BIT, ((off + k as u64) % BIT) as usize);
            // I pezzi interi passano e basta.
            if o == 0 && buf.len() - k >= BIT as usize {
                let len = (buf.len() - k) / BIT as usize * BIT as usize;
                let b = self.store.read(n, off + k as u64, len);
                buf[k..k + b.len()].copy_from_slice(&b);
                k += b.len();
                if b.len() < len {
                    break;
                }
                continue;
            }
            let i = bits.iter().position(|x| (x.0, x.1) == (n, at)).unwrap_or_else(|| {
                bits.truncate(BITS - 1);
                bits.push((n, at, self.store.read(n, at * BIT, BIT as usize)));
                bits.len() - 1
            });
            // L'ultimo usato in testa: se ne va il più vecchio.
            bits[..=i].rotate_right(1);
            let b = bits[0].2.get(o..).unwrap_or(&[]);
            let m = b.len().min(buf.len() - k);
            if m == 0 {
                break;
            }
            buf[k..k + m].copy_from_slice(&b[..m]);
            k += m;
        }
        k
    }
    /// I pezzi di `n` da `off` in poi, fino a `end`, non valgono più.
    fn stale(&self, n: u64, off: u64, end: u64) {
        self.bits.borrow_mut().retain(|x| x.0 != n || (x.1 + 1) * BIT <= off || x.1 * BIT >= end);
    }
}

/// Da dove si leggono i file di un'app: il suo pacchetto, sul disco o in memoria.
pub trait Source {
    fn read(&self, off: u64, buf: &mut [u8]) -> usize;
}

impl<T: AsRef<[u8]>> Source for T {
    fn read(&self, off: u64, buf: &mut [u8]) -> usize {
        let b = self.as_ref();
        let s = (off as usize).min(b.len());
        let n = buf.len().min(b.len() - s);
        buf[..n].copy_from_slice(&b[s..s + n]);
        n
    }
}

/// Un file ceduto da un albero (`Tree::give`): si legge finché serve, poi sparisce dal disco.
pub struct Given(Rc<dyn Store>, u64);

impl Given {
    pub fn read(&self, off: u64, len: usize) -> Vec<u8> {
        self.0.read(self.1, off, len)
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        self.0.remove(&alloc::format!("{GONE}/+{}", self.1));
    }
}

/// Contenuto di un file: suo, o un tratto del pacchetto (inizio, byte), copiato solo se il programma lo cambia.
#[derive(Clone)]
enum Data {
    Own(Vec<u8>),
    /// Suo e lungo: pagine, quanti byte, e quante pagine sono state scritte. Dopo la fine ci sono zeri; quelle mai scritte
    /// sono tutte la stessa (`Tree::zero`) e non pesano: i giochi chiedono 64 MB alla volta e ne toccano pochi.
    Pages(Vec<Rc<Page>>, usize, usize),
    Part(Rc<dyn Source>, u64, u64),
    /// Sul disco (`Tree::disk`): il suo numero e quanti byte.
    Disk(u64, u64),
}

/// Fino a qui un file sta in un pezzo solo.
const SMALL: usize = 1024;
const P: usize = PAGE as usize;

/// La pagina, da scrivere: se la vede anche un altro prima si copia.
fn alone(p: &mut Rc<Page>) -> Option<&mut [u8; P]> {
    if Rc::get_mut(p).is_none() {
        *p = Page::prova(p)?;
    }
    Rc::get_mut(p).map(|p| p.0 .0.get_mut())
}

impl Data {
    fn len(&self) -> usize {
        match self {
            Data::Own(v) => v.len(),
            Data::Pages(_, n, _) => *n,
            Data::Part(_, _, n) | Data::Disk(_, n) => *n as usize,
        }
    }
    /// Memoria che occupa.
    fn weight(&self) -> usize {
        match self {
            Data::Own(v) => v.len(),
            Data::Pages(p, _, n) => n * P + p.len() * 8,
            Data::Part(..) | Data::Disk(..) => 0,
        }
    }
    /// Quanta ne occuperà, lungo `len`.
    fn after(&self, len: usize) -> usize {
        match self {
            Data::Pages(_, _, n) => n * P + len.div_ceil(P) * 8,
            _ if len > SMALL => len.div_ceil(P) * 8 + self.len().min(len).next_multiple_of(P),
            _ => len,
        }
    }
    fn read(&self, off: u64, buf: &mut [u8]) -> usize {
        match self {
            Data::Own(v) => v.read(off, buf),
            Data::Pages(p, len, _) => {
                let (at, n) = (off.min(*len as u64) as usize, buf.len().min((*len as u64).saturating_sub(off) as usize));
                let mut k = 0;
                while k < n {
                    let (i, o) = ((at + k) / P, (at + k) % P);
                    let m = (n - k).min(P - o);
                    p[i].read(o, &mut buf[k..k + m]);
                    k += m;
                }
                n
            }
            Data::Part(p, at, len) => {
                let n = buf.len().min(len.saturating_sub(off) as usize);
                p.read(at + off.min(*len), &mut buf[..n])
            }
            // Lo legge `Tree::read`, che ha il disco.
            Data::Disk(..) => 0,
        }
    }

    /// Suo, e lungo `len`. `None`: la memoria non basta.
    fn own(&mut self, len: usize, zero: &Rc<Page>) -> Option<()> {
        if let Data::Pages(p, l, full) = self {
            let n = len.div_ceil(P);
            if n > p.len() {
                p.try_reserve(n - p.len()).ok()?;
                p.resize(n, zero.clone());
            }
            *full -= p.drain(n..).filter(|p| !Rc::ptr_eq(p, zero)).count();
            if len < *l && len % P != 0 && !Rc::ptr_eq(&p[n - 1], zero) {
                alone(p.last_mut()?)?[len % P..].fill(0);
            }
            *l = len;
            return Some(());
        }
        let n = self.len().min(len);
        if len > SMALL {
            let mut new = Data::Pages(Vec::new(), 0, n.div_ceil(P));
            new.own(len, zero)?;
            let Data::Pages(p, ..) = &mut new else { return None };
            for (i, x) in p[..n.div_ceil(P)].iter_mut().enumerate() {
                self.read((i * P) as u64, &mut alone(x)?[..(n - i * P).min(P)]);
            }
            *self = new;
        } else {
            let mut v = alloc::vec![0; len];
            self.read(0, &mut v[..n]);
            *self = Data::Own(v);
        }
        Some(())
    }

    /// Quante pagine nuove servono per scrivere lì.
    fn fresh(&self, off: usize, n: usize, zero: &Rc<Page>) -> usize {
        let Data::Pages(p, ..) = self else { return 0 };
        p[off / P..(off + n).div_ceil(P).max(off / P)].iter().filter(|p| Rc::ptr_eq(p, zero)).count()
    }

    fn write(&mut self, off: usize, data: &[u8]) -> Option<()> {
        let mut k = 0;
        match self {
            Data::Own(v) => v[off..off + data.len()].copy_from_slice(data),
            Data::Pages(p, ..) => while k < data.len() {
                let o = (off + k) % P;
                let m = (data.len() - k).min(P - o);
                alone(&mut p[(off + k) / P])?[o..o + m].copy_from_slice(&data[k..k + m]);
                k += m;
            },
            Data::Part(..) | Data::Disk(..) => return None,
        }
        Some(())
    }
}

#[derive(Clone)]
struct Node {
    name: String,
    parent: usize,
    what: What,
    /// Contenuto, o dove porta il collegamento.
    data: Data,
    exec: bool,
    mtime: u64,
    kids: BTreeMap<String, u64>,
}

/// Albero in memoria, col 0 come radice.
#[derive(Clone)]
pub struct Tree {
    nodes: Vec<Node>,
    /// Byte scritti (i pezzi di pacchetto non contano) e quanti al massimo in tutto.
    used: usize,
    pub max: usize,
    zero: Rc<Page>,
    disk: Option<Disk>,
    /// La data dei file che non ne hanno una loro.
    pub born: u64,
}

impl Default for Tree {
    fn default() -> Tree {
        Tree { nodes: alloc::vec![Node { name: String::new(), parent: 0, what: What::Dir, data: Data::Own(Vec::new()), exec: true, mtime: 0, kids: BTreeMap::new() }], used: 0, max: 256 << 20, zero: Page::zero(), disk: None, born: 0 }
    }
}

impl Tree {
    /// Cartelle di `path`, create dove mancano. Un file al posto di una cartella è un errore.
    pub fn dirs(&mut self, path: &str) -> Result<u64, i64> {
        let mut at = 0;
        for p in path.split('/').filter(|p| !p.is_empty()) {
            at = match self.child(at, p) {
                // `lib -> usr/lib`: si segue, dentro l'albero.
                Some(i) if self.nodes[i as usize].what == What::Link => {
                    let to = self.link(i).unwrap_or_default();
                    if to.split('/').any(|c| c == "..") || to.is_empty() {
                        return Err(ENOENT);
                    }
                    let to = if to.starts_with('/') { to } else { alloc::format!("{}/{to}", self.path(at)) };
                    if to.trim_matches('/') == alloc::format!("{}/{p}", self.path(at)).trim_matches('/') {
                        return Err(ENOENT);
                    }
                    self.dirs(&to)?
                }
                Some(i) if self.nodes[i as usize].what == What::Dir => i,
                Some(_) => return Err(EEXIST),
                None => self.create(at, p, What::Dir)?,
            };
        }
        Ok(at)
    }

    pub fn path(&self, mut id: u64) -> String {
        let mut s = String::new();
        while id != 0 {
            s = alloc::format!("/{}{s}", self.name(id));
            id = self.parent(id);
        }
        s
    }

    /// File intero a `path`, con le cartelle che servono; sostituisce quello che c'era.
    pub fn put(&mut self, path: &str, what: What, data: Vec<u8>, exec: bool) -> Result<u64, i64> {
        let i = self.place(path, what, exec)?;
        self.write(i, 0, &data)?;
        Ok(i)
    }

    /// Come `put`, ma i `len` byte restano nel pacchetto, da `at`: si leggono quando servono.
    pub fn put_part(&mut self, path: &str, pack: &Rc<dyn Source>, at: u64, len: u64, exec: bool) -> Result<u64, i64> {
        let i = self.place(path, What::File, exec)?;
        if let Data::Disk(..) = self.nodes[i as usize].data {
            self.pour(i, &Data::Part(pack.clone(), at, len))?;
        } else {
            self.nodes[i as usize].data = Data::Part(pack.clone(), at, len);
        }
        Ok(i)
    }

    /// Da adesso le cartelle `roots`, ognuna col suo prefisso (il primo può essere vuoto), stanno su `store`: quello che c'è già
    /// compare al suo posto, e quello che il programma ci scrive va lì.
    pub fn attach(&mut self, store: Rc<dyn Store>, roots: &[(&str, &str)]) {
        for i in store.all() {
            let below = |pre: &str| if pre.is_empty() { Some(&i.path[..]) } else { i.path.strip_prefix(pre).filter(|r| r.is_empty() || r.starts_with('/')) };
            if below(GONE).is_some() {
                continue;
            }
            let Some((dir, r)) = roots.iter().filter_map(|(d, p)| Some((d, below(p)?.trim_start_matches('/')))).min_by_key(|x| x.1.len()).filter(|x| !x.1.is_empty()) else { continue };
            let path = alloc::format!("{dir}/{r}");
            let id = match i.stat.what {
                What::Dir => self.dirs(&path),
                What::Link => self.put(&path, What::Link, i.to.into_bytes(), false),
                What::File => self.place(&path, What::File, i.stat.exec).inspect(|&k| self.nodes[k as usize].data = Data::Disk(i.n, i.stat.size)),
            };
            if let Ok(k) = id {
                self.nodes[k as usize].mtime = i.stat.mtime;
            }
        }
        let roots = roots.iter().filter_map(|(d, p)| Some((self.dirs(d).ok()?, p.to_string()))).collect();
        self.disk = Some(Disk { store, roots, bits: RefCell::default() });
    }

    /// Il percorso di `id` sul disco, se una delle sue cartelle ci sta.
    fn spot(&self, id: u64) -> Option<String> {
        let (roots, mut at, mut parts) = (&self.disk.as_ref()?.roots, id, Vec::new());
        loop {
            if let Some((_, pre)) = roots.iter().find(|r| r.0 == at) {
                parts.extend(Some(&pre[..]).filter(|p| !p.is_empty() && at != id));
                parts.reverse();
                return Some(parts.join("/")).filter(|p| !p.is_empty());
            }
            let n = &self.nodes[at as usize];
            // Tolto, anche se è ancora aperto.
            if self.child(n.parent as u64, &n.name) != Some(at) {
                return None;
            }
            parts.push(&n.name);
            at = n.parent as u64;
        }
    }

    /// Il numero di `id` sul disco. Un file che ci deve stare e non c'è ancora (nuovo, del pacchetto, arrivato da `/tmp`) ci
    /// va adesso; con un nome che il disco non accetta resta in memoria.
    fn land(&mut self, id: u64) -> Result<Option<u64>, i64> {
        let i = id as usize;
        if let Data::Disk(n, _) = self.nodes[i].data {
            return Ok(Some(n));
        }
        let Some(path) = Some(id).filter(|_| self.nodes[i].what == What::File).and_then(|id| self.spot(id)) else { return Ok(None) };
        let Some(d) = &self.disk else { return Ok(None) };
        let Some(n) = d.store.make(&path, What::File, "") else { return if d.store.room().0 == 0 { Err(ENOSPC) } else { Ok(None) } };
        if self.nodes[i].exec {
            d.store.set_exec(&path, true);
        }
        let old = core::mem::replace(&mut self.nodes[i].data, Data::Disk(n, 0));
        if let Err(e) = self.pour(id, &old) {
            self.nodes[i].data = old;
            self.disk.as_ref().map(|d| d.store.remove(&path));
            return Err(e);
        }
        self.used -= old.weight();
        Ok(Some(n))
    }

    /// Il contenuto di `from` in `id`, che sta sul disco ed è vuoto.
    fn pour(&mut self, id: u64, from: &Data) -> Result<(), i64> {
        let mut b = alloc::vec![0; from.len().min(1 << 20)];
        let mut at = 0;
        while at < from.len() as u64 {
            let n = from.read(at, &mut b);
            if n == 0 {
                break;
            }
            self.write(id, at, &b[..n])?;
            at += n as u64;
        }
        Ok(())
    }

    /// `id` è passato da `a` a `b` (percorsi sul disco): lo segue, con quello che contiene.
    fn follow(&mut self, id: u64, a: Option<String>, b: Option<String>) {
        let Some(d) = self.disk.as_ref().map(|d| d.store.clone()) else { return };
        let (mut todo, mut left) = (alloc::vec![(id, a, b)], Vec::new());
        while let Some((id, a, b)) = todo.pop() {
            let n = &self.nodes[id as usize];
            match (n.what, a, b) {
                (_, None, None) => {}
                (What::File, a, b) => match n.data {
                    // Fuori dalle cartelle del disco resta leggibile, e la volta dopo non c'è più: come il resto di `/tmp`.
                    Data::Disk(k, _) => {
                        let gone = || alloc::format!("{GONE}/{k}");
                        let (a, b) = (a.unwrap_or_else(gone), b.unwrap_or_else(gone));
                        d.rename(&a, &b);
                        // Il permesso cambiato mentre era fuori.
                        d.set_exec(&b, n.exec);
                    }
                    _ => _ = self.land(id),
                },
                (_, Some(a), Some(b)) if d.rename(&a, &b) => {
                    // I file del pacchetto che c'erano dentro, al posto nuovo il pacchetto non li rimette.
                    let mut v = alloc::vec![id];
                    while let Some(k) = v.pop() {
                        let _ = self.land(k);
                        v.extend(self.list(k).into_iter().map(|x| x.1));
                    }
                }
                (what, a, b) => {
                    if let Some(b) = &b {
                        d.make(b, what, &self.link(id).unwrap_or_default());
                    }
                    let sub = |p: &Option<String>, n: &str| p.as_ref().map(|p| alloc::format!("{p}/{n}"));
                    todo.extend(self.list(id).into_iter().map(|(n, k)| (k, sub(&a, &n), sub(&b, &n))));
                    left.extend(a);
                }
            }
        }
        left.iter().rev().for_each(|a| _ = d.remove(a));
    }

    fn place(&mut self, path: &str, what: What, exec: bool) -> Result<u64, i64> {
        let (d, n) = path.rsplit_once('/').unwrap_or(("", path));
        let d = self.dirs(d)?;
        if let Some(o) = self.child(d, n) {
            if self.nodes[o as usize].what == What::Dir {
                return Err(EISDIR);
            }
            self.remove(o)?;
            self.forget(o);
        }
        let i = self.create(d, n, what)?;
        self.set_exec(i, exec);
        Ok(i)
    }

    /// Porta il contenuto di `id` a `len` byte, tutti suoi. Senza posto è un errore, non un guasto.
    fn own(&mut self, id: u64, len: usize) -> Result<(), i64> {
        let d = &mut self.nodes[id as usize].data;
        let (had, new) = (d.weight(), d.after(len));
        if new > had && (self.used - had).checked_add(new).is_none_or(|t| t > self.max) {
            return Err(ENOSPC);
        }
        if d.len() != len || matches!(d, Data::Part(..)) {
            d.own(len, &self.zero).ok_or(ENOSPC)?;
        }
        self.used = self.used - had + d.weight();
        Ok(())
    }

    /// Byte che il programma ha scritto.
    pub fn used(&self) -> usize {
        self.used
    }

    fn remove_name(&mut self, id: u64) {
        let (up, name) = (self.nodes[id as usize].parent, self.name(id));
        self.nodes[up].kids.remove(&name);
    }

    /// Cede il file `id` che sta sul disco: dall'albero sparisce, e non se ne copia niente.
    pub fn give(&mut self, id: u64) -> Option<Given> {
        let (p, d) = (self.spot(id)?, self.disk.as_ref()?);
        let Data::Disk(n, _) = self.nodes[id as usize].data else { return None };
        let g = d.store.rename(&p, &alloc::format!("{GONE}/+{n}")).then(|| Given(d.store.clone(), n))?;
        self.remove_name(id);
        Some(g)
    }

    /// Il file non è più quello del pacchetto (o non c'era).
    pub fn changed(&self, id: u64) -> bool {
        self.nodes.get(id as usize).is_some_and(|n| n.what == What::File && !matches!(n.data, Data::Part(..)))
    }
    pub fn data(&self, id: u64) -> Vec<u8> {
        let mut v = alloc::vec![0; self.nodes[id as usize].data.len()];
        self.read(id, 0, &mut v);
        v
    }
}

impl Files for Tree {
    fn root(&self) -> u64 {
        0
    }
    fn parent(&self, id: u64) -> u64 {
        self.nodes[id as usize].parent as u64
    }
    fn child(&self, dir: u64, name: &str) -> Option<u64> {
        self.nodes[dir as usize].kids.get(name).copied()
    }
    fn name(&self, id: u64) -> String {
        self.nodes[id as usize].name.clone()
    }
    fn stat(&self, id: u64) -> Option<Stat> {
        let n = self.nodes.get(id as usize)?;
        Some(Stat { what: n.what, size: n.data.len() as u64, mtime: if n.mtime == 0 { self.born } else { n.mtime }, exec: n.exec || n.what == What::Dir })
    }
    fn list(&self, dir: u64) -> Vec<(String, u64)> {
        self.nodes[dir as usize].kids.iter().map(|(n, i)| (n.clone(), *i)).collect()
    }
    fn link(&self, id: u64) -> Option<String> {
        let n = &self.nodes[id as usize];
        (n.what == What::Link).then(|| String::from_utf8_lossy(&self.data(id)).into_owned())
    }
    fn read(&self, id: u64, off: u64, buf: &mut [u8]) -> usize {
        match (&self.nodes[id as usize].data, &self.disk) {
            (Data::Disk(n, len), Some(d)) => {
                let k = (buf.len() as u64).min(len.saturating_sub(off)) as usize;
                d.read(*n, off, &mut buf[..k])
            }
            (d, _) => d.read(off, buf),
        }
    }
    fn write(&mut self, id: u64, off: u64, data: &[u8]) -> Result<(), i64> {
        let e = (off as usize).checked_add(data.len()).ok_or(ENOSPC)?;
        self.land(id)?;
        if let (Data::Disk(n, len), Some(d)) = (&mut self.nodes[id as usize].data, &self.disk) {
            // Se il file si allunga, anche il pezzo che era l'ultimo cambia.
            d.stale(*n, off.min(*len), e as u64);
            if !d.store.write(*n, off, data) {
                return Err(ENOSPC);
            }
            *len = (*len).max(e as u64);
            return Ok(());
        }
        let len = self.nodes[id as usize].data.len().max(e);
        self.own(id, len)?;
        let d = &mut self.nodes[id as usize].data;
        let new = d.fresh(off as usize, data.len(), &self.zero);
        if new > 0 && self.used + new * P > self.max {
            return Err(ENOSPC);
        }
        d.write(off as usize, data).ok_or(ENOSPC)?;
        if let Data::Pages(_, _, n) = d {
            *n += new;
        }
        self.used += new * P;
        if self.nodes[id as usize].what == What::Link {
            if let (Some(p), Some(to), Some(d)) = (self.spot(id), self.link(id), &self.disk) {
                d.store.make(&p, What::Link, &to);
            }
        }
        Ok(())
    }
    fn page(&self, id: u64, n: u64) -> Option<Rc<Page>> {
        if let Data::Pages(p, ..) = &self.nodes[id as usize].data { p.get(n as usize).cloned() } else { None }
    }
    fn resize(&mut self, id: u64, len: u64) -> Result<(), i64> {
        self.land(id)?;
        if let (Data::Disk(n, had), Some(d)) = (&mut self.nodes[id as usize].data, &self.disk) {
            d.stale(*n, len.min(*had), u64::MAX);
            if !d.store.resize(*n, len) {
                return Err(ENOSPC);
            }
            *had = len;
            return Ok(());
        }
        self.own(id, len as usize)
    }
    fn create(&mut self, dir: u64, name: &str, what: What) -> Result<u64, i64> {
        if self.child(dir, name).is_some() {
            return Err(EEXIST);
        }
        let id = self.nodes.len() as u64;
        self.nodes.push(Node { name: name.into(), parent: dir as usize, what, data: Data::Own(Vec::new()), exec: false, mtime: 0, kids: BTreeMap::new() });
        self.nodes[dir as usize].kids.insert(name.into(), id);
        match what {
            What::File => _ = self.land(id).inspect_err(|_| self.remove_name(id))?,
            What::Dir => if let (Some(p), Some(d)) = (self.spot(id), &self.disk) {
                if p.len() > 4096 {
                    self.remove_name(id);
                    return Err(crate::ENAMETOOLONG);
                }
                d.store.make(&p, What::Dir, "");
            },
            // Si fa quando si sa dove porta (`write`).
            What::Link => {}
        }
        Ok(id)
    }
    /// Il nodo resta leggibile a chi lo ha già aperto.
    fn remove(&mut self, id: u64) -> Result<(), i64> {
        if self.nodes[id as usize].what == What::Dir && !self.nodes[id as usize].kids.is_empty() {
            return Err(ENOTEMPTY);
        }
        if let (Some(p), Some(d)) = (self.spot(id), &self.disk) {
            match self.nodes[id as usize].data {
                Data::Disk(n, _) => d.store.rename(&p, &alloc::format!("{GONE}/{n}")),
                _ => d.store.remove(&p),
            };
        }
        self.remove_name(id);
        Ok(())
    }
    fn rename(&mut self, id: u64, dir: u64, name: &str) -> Result<(), i64> {
        let from = self.spot(id);
        self.remove_name(id);
        let n = &mut self.nodes[id as usize];
        (n.parent, n.name) = (dir as usize, name.into());
        self.nodes[dir as usize].kids.insert(name.into(), id);
        let to = self.spot(id);
        self.follow(id, from, to);
        Ok(())
    }
    fn set_exec(&mut self, id: u64, on: bool) {
        if core::mem::replace(&mut self.nodes[id as usize].exec, on) != on {
            if let (Some(p), Some(d), Data::Disk(..)) = (self.spot(id), &self.disk, &self.nodes[id as usize].data) {
                d.store.set_exec(&p, on);
            }
        }
    }
    fn touch(&mut self, id: u64, ns: u64) {
        self.nodes[id as usize].mtime = ns;
    }
    fn forget(&mut self, id: u64) {
        let d = core::mem::replace(&mut self.nodes[id as usize].data, Data::Own(Vec::new()));
        self.used -= d.weight();
        if let (Data::Disk(n, _), Some(d)) = (d, &self.disk) {
            d.stale(n, 0, u64::MAX);
            d.store.remove(&alloc::format!("{GONE}/{n}"));
        }
    }
    fn room(&self) -> Option<(u64, u64)> {
        self.disk.as_ref().map(|d| d.store.room())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finto::Finto;

    /// Il posto è contato: i file di pacchetto non pesano finché non cambiano, quelli buttati lo ridanno.
    #[test]
    fn posto_contato() {
        let mut t = Tree { max: 10, ..Tree::default() };
        let pack: Rc<dyn Source> = Rc::new(b"..libreria grande..".to_vec());
        let l = t.put_part("/usr/lib/l", &pack, 2, 15, false).unwrap();
        assert_eq!((&t.data(l)[..], t.used), (&b"libreria grande"[..], 0));
        let mut b = [0; 8];
        assert_eq!([9, 15, 99].map(|o| t.read(l, o, &mut b)), [6, 0, 0]);
        assert_eq!(&b[..6], b"grande");
        assert_eq!(t.write(l, 0, b"L"), Err(ENOSPC)); // copiarla non ci sta
        t.resize(l, 4).unwrap();
        t.write(l, 0, b"L").unwrap();
        assert_eq!((&t.data(l)[..], t.used), (&b"Libr"[..], 4));
        let f = t.create(0, "f", What::File).unwrap();
        assert_eq!(t.write(f, 5, b"xy"), Err(ENOSPC));
        t.write(f, 4, b"xy").unwrap();
        assert_eq!((&t.data(f)[..], t.used), (&b"\0\0\0\0xy"[..], 10));
        t.remove(f).unwrap();
        assert_eq!(t.data(f).len(), 6); // chi l'ha aperto lo legge ancora
        t.forget(f);
        assert_eq!(t.used, 4);
    }

    /// Tutto l'albero sotto `d`: percorso, che cos'è, contenuto, eseguibile.
    fn intero(t: &Tree, d: u64, pre: &str, v: &mut Vec<(String, What, Vec<u8>, bool)>) {
        for (n, i) in t.list(d) {
            let (p, s) = (alloc::format!("{pre}/{n}"), t.stat(i).unwrap());
            v.push((p.clone(), s.what, if s.what == What::Dir { Vec::new() } else { t.data(i) }, s.exec));
            intero(t, i, &p, v);
        }
    }

    /// Con le cartelle sul disco il programma vede le stesse cose che in memoria, e la volta dopo ritrova quelle.
    #[test]
    fn sul_disco() {
        let pack: Rc<dyn Source> = Rc::new((0..200_000u32).map(|i| (i * 7 >> 3) as u8).collect::<Vec<_>>());
        let nuovo = || {
            let mut t = Tree::default();
            for d in ["/home/user", "/tmp", "/app"] {
                t.dirs(d).unwrap();
            }
            t.put_part("/app/dati/grande", &pack, 9, 190_000, true).unwrap();
            t.put_part("/app/dati/piccolo", &pack, 3, 50, false).unwrap();
            t
        };
        let store = Rc::new(Finto::new(1 << 20));
        let posti = [("/home/user", ""), ("/app", ".programma")];
        let (mut a, mut b) = (nuovo(), nuovo());
        b.attach(store.clone(), &posti);
        let mut r = 11u64;
        let mut caso = |n: u64| { r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (r >> 33) % n };
        for k in 0..6000u64 {
            let (mut tutti, mut dirs) = (Vec::new(), alloc::vec![0]);
            for i in 1..a.nodes.len() as u64 {
                // Quelli raggiungibili: i tolti hanno ancora un numero.
                if a.path(i).split('/').skip(1).try_fold(0, |d, p| a.child(d, p)) == Some(i) {
                    if a.stat(i).unwrap().what == What::Dir { dirs.push(i) } else { tutti.push(i) }
                }
            }
            let (d, f) = (dirs[caso(dirs.len() as u64) as usize], tutti[caso(tutti.len() as u64) as usize]);
            let nome = alloc::format!("n{}", caso(12));
            let (off, n) = (caso(150_000), caso(70_000) as usize);
            let link = a.stat(f).unwrap().what == What::Link;
            let dati: Vec<u8> = (0..n).map(|i| (i as u64 * 13 + k) as u8).collect();
            let fai = |t: &mut Tree, caso: u64| match caso {
                0 | 1 => t.create(d, &nome, What::File).err(),
                2 if dirs.len() < 25 => t.create(d, &nome, What::Dir).err(),
                3 => t.create(d, &nome, What::Link).and_then(|i| t.write(i, 0, b"../altrove")).err(),
                4..=6 if !link => t.write(f, off, &dati).err(),
                7 if !link => t.resize(f, off).err(),
                8 if !link => { t.set_exec(f, k % 2 == 0); None }
                9 => t.remove(f).map(|_| t.forget(f)).err(),
                10 => t.remove(d).err().filter(|_| d != 0),
                11 | 12 if t.child(d, &nome).is_none() => t.rename(f, d, &nome).err(),
                13 if t.child(d, &nome).is_none() && dirs.len() > 6 => {
                    // Una cartella, ma non dentro sé stessa, e non quelle di partenza.
                    let c = dirs[dirs.len() - 1];
                    let (mut su, mut ok) = (d, a_parte(t, c));
                    while su != 0 { ok &= su != c; su = t.parent(su); }
                    if ok { t.rename(c, d, &nome).err() } else { None }
                }
                _ => None,
            };
            let c = caso(14);
            if c == 10 && !a_parte(&a, d) || tutti.len() < 4 && c == 9 {
                continue;
            }
            assert_eq!(fai(&mut a, c), fai(&mut b, c), "passo {k}, {c}");
            if k % 50 == 0 {
                let (mut x, mut y) = (Vec::new(), Vec::new());
                intero(&a, 0, "", &mut x);
                intero(&b, 0, "", &mut y);
                assert!(x == y, "passo {k}: {:?}", x.iter().zip(&y).find(|(p, q)| p != q).map(|(p, q)| (&p.0, p.2.len(), p.3, &q.0, q.2.len(), q.3)));
                // Riaperta: la casa è la stessa. (Dell'app restano i file cambiati, e quelli tolti tornano dal pacchetto.)
                let mut c = nuovo();
                c.attach(store.clone(), &posti);
                let (mut x, mut y) = (Vec::new(), Vec::new());
                for (t, v) in [(&a, &mut x), (&c, &mut y)] {
                    intero(t, t.child(t.child(0, "home").unwrap(), "user").unwrap(), "", v);
                }
                assert!(x == y, "passo {k}, riaperta");
                for (p, _, d, _) in &{ let mut v = Vec::new(); intero(&a, a.child(0, "app").unwrap(), "", &mut v); v } {
                    let i = p.split('/').skip(1).try_fold(c.child(0, "app").unwrap(), |d, p| c.child(d, p)).unwrap_or_else(|| panic!("passo {k}, manca {p}"));
                    assert!(c.stat(i).unwrap().what == What::Dir || c.data(i) == *d, "passo {k}, {p}");
                }
                assert_eq!(b.used, a_mano(&b));
            }
        }
        // Il posto finito è un errore, e quello che c'era resta.
        let f = b.put("/home/user/pieno", What::File, b"ciao".to_vec(), false).unwrap();
        assert_eq!((b.write(f, 1 << 20, b"x"), b.data(f)), (Err(ENOSPC), b"ciao".to_vec()));
    }

    fn a_parte(t: &Tree, d: u64) -> bool {
        !["", "/home", "/home/user", "/tmp", "/app", "/app/dati"].contains(&&t.path(d)[..])
    }
    fn a_mano(t: &Tree) -> usize {
        t.nodes.iter().map(|n| n.data.weight()).sum()
    }

    /// Un file lungo sta in pagine: scritture a pezzi, buchi, accorciare e allungare come in un `Vec`; chi ha preso
    /// una pagina la vede com'era.
    #[test]
    fn a_pagine() {
        let mut t = Tree::default();
        let f = t.create(0, "f", What::File).unwrap();
        let mut v: Vec<u8> = Vec::new();
        let mut r = 7u64;
        let mut caso = |n: u64| { r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (r >> 33) % n };
        for k in 0..3000u64 {
            let (off, n) = (caso(40_000) as usize, caso(9000) as usize);
            if k % 5 == 0 {
                t.resize(f, off as u64).unwrap();
                v.resize(off, 0);
            } else {
                let d: Vec<u8> = (0..n).map(|i| (i as u64 * 31 + k) as u8).collect();
                t.write(f, off as u64, &d).unwrap();
                v.resize(v.len().max(off + n), 0);
                v[off..off + n].copy_from_slice(&d);
            }
            let mut b = [0; 5000];
            let at = caso(50_000);
            let n = t.read(f, at, &mut b);
            assert_eq!(b[..n], v[(at as usize).min(v.len())..(at as usize + 5000).min(v.len())]);
        }
        assert_eq!(t.data(f), v);
        let Data::Pages(p, _, n) = &t.nodes[f as usize].data else { panic!() };
        assert_eq!((*n, t.used), (p.iter().filter(|p| !Rc::ptr_eq(p, &t.zero)).count(), n * P + p.len() * 8));
        t.resize(f, 5000).unwrap();
        t.write(f, 0, b"prima").unwrap();
        let p = t.page(f, 0).unwrap();
        t.write(f, 0, b"dopo!").unwrap();
        assert_eq!((&p.0 .0.get()[..5], &t.data(f)[..5]), (&b"prima"[..], &b"dopo!"[..]));
        assert_eq!(t.page(f, 1).unwrap().0 .0.get()[5000 - 4096..], [0; 8192 - 5000]);
        // Chiedere tanto e toccare poco pesa poco; troppo è un errore.
        t.resize(f, 1 << 30).unwrap();
        t.write(f, 1 << 29, b"x").unwrap();
        assert_eq!(t.used, 3 * P + (8 << 18));
        assert_eq!(t.resize(f, 1 << 40), Err(ENOSPC));
        t.max = t.used;
        assert_eq!((t.write(f, 1 << 28, b"x"), t.write(f, 1 << 29, b"y")), (Err(ENOSPC), Ok(())));
    }
}
