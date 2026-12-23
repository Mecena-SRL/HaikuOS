//! I file visti da un programma Linux: il tratto `Files` e un albero in memoria (`Tree`), che fa da radice
//! dell'app con dentro le sue librerie. Un'app non vede altro che questo.
use crate::mem::{Page, PAGE};
use crate::{EEXIST, EISDIR, ENOENT, ENOSPC, ENOTEMPTY};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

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

/// Contenuto di un file: suo, o un tratto del pacchetto (inizio, byte), copiato solo se il programma lo cambia.
#[derive(Clone)]
enum Data {
    Own(Vec<u8>),
    /// Suo e lungo: pagine, quanti byte, e quante pagine sono state scritte. Dopo la fine ci sono zeri; quelle mai scritte
    /// sono tutte la stessa (`Tree::zero`) e non pesano: i giochi chiedono 64 MB alla volta e ne toccano pochi.
    Pages(Vec<Rc<Page>>, usize, usize),
    Part(Rc<dyn Source>, u64, u64),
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
            Data::Part(_, _, n) => *n as usize,
        }
    }
    /// Memoria che occupa.
    fn weight(&self) -> usize {
        match self {
            Data::Own(v) => v.len(),
            Data::Pages(p, _, n) => n * P + p.len() * 8,
            Data::Part(..) => 0,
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
            Data::Part(..) => return None,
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
    /// La data dei file che non ne hanno una loro.
    pub born: u64,
}

impl Default for Tree {
    fn default() -> Tree {
        Tree { nodes: alloc::vec![Node { name: String::new(), parent: 0, what: What::Dir, data: Data::Own(Vec::new()), exec: true, mtime: 0, kids: BTreeMap::new() }], used: 0, max: 256 << 20, zero: Page::zero(), born: 0 }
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
        self.nodes[i as usize].data = Data::Part(pack.clone(), at, len);
        Ok(i)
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
        self.nodes[i as usize].exec = exec;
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

    /// Il file non è più quello del pacchetto (o non c'era).
    pub fn changed(&self, id: u64) -> bool {
        self.nodes.get(id as usize).is_some_and(|n| n.what == What::File && !matches!(n.data, Data::Part(..)))
    }
    pub fn data(&self, id: u64) -> Vec<u8> {
        let d = &self.nodes[id as usize].data;
        let mut v = alloc::vec![0; d.len()];
        d.read(0, &mut v);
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
        self.nodes[id as usize].data.read(off, buf)
    }
    fn write(&mut self, id: u64, off: u64, data: &[u8]) -> Result<(), i64> {
        let e = (off as usize).checked_add(data.len()).ok_or(ENOSPC)?;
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
        Ok(())
    }
    fn page(&self, id: u64, n: u64) -> Option<Rc<Page>> {
        if let Data::Pages(p, ..) = &self.nodes[id as usize].data { p.get(n as usize).cloned() } else { None }
    }
    fn resize(&mut self, id: u64, len: u64) -> Result<(), i64> {
        self.own(id, len as usize)
    }
    fn create(&mut self, dir: u64, name: &str, what: What) -> Result<u64, i64> {
        if self.child(dir, name).is_some() {
            return Err(EEXIST);
        }
        let id = self.nodes.len() as u64;
        self.nodes.push(Node { name: name.into(), parent: dir as usize, what, data: Data::Own(Vec::new()), exec: false, mtime: 0, kids: BTreeMap::new() });
        self.nodes[dir as usize].kids.insert(name.into(), id);
        Ok(id)
    }
    /// Il nodo resta leggibile a chi lo ha già aperto.
    fn remove(&mut self, id: u64) -> Result<(), i64> {
        if self.nodes[id as usize].what == What::Dir && !self.nodes[id as usize].kids.is_empty() {
            return Err(ENOTEMPTY);
        }
        self.remove_name(id);
        Ok(())
    }
    fn rename(&mut self, id: u64, dir: u64, name: &str) -> Result<(), i64> {
        self.remove_name(id);
        let n = &mut self.nodes[id as usize];
        (n.parent, n.name) = (dir as usize, name.into());
        self.nodes[dir as usize].kids.insert(name.into(), id);
        Ok(())
    }
    fn set_exec(&mut self, id: u64, on: bool) {
        self.nodes[id as usize].exec = on;
    }
    fn touch(&mut self, id: u64, ns: u64) {
        self.nodes[id as usize].mtime = ns;
    }
    fn forget(&mut self, id: u64) {
        let d = core::mem::replace(&mut self.nodes[id as usize].data, Data::Own(Vec::new()));
        self.used -= d.weight();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
