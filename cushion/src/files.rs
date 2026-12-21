//! I file visti da un programma Linux: il tratto `Files` e un albero in memoria (`Tree`), che fa da radice
//! dell'app con dentro le sue librerie. Un'app non vede altro che questo.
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
    /// File tolto (`remove`) che ora nessuno tiene più aperto: il contenuto si può buttare.
    fn forget(&mut self, _id: u64) {}
}

/// Contenuto di un file: suo, o un tratto di un pacchetto condiviso, copiato solo se il programma lo cambia.
#[derive(Clone)]
enum Data {
    Own(Vec<u8>),
    Part(Rc<Vec<u8>>, usize, usize),
}

impl core::ops::Deref for Data {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Data::Own(v) => v,
            Data::Part(p, a, b) => &p[*a..*b],
        }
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
}

impl Default for Tree {
    fn default() -> Tree {
        Tree { nodes: alloc::vec![Node { name: String::new(), parent: 0, what: What::Dir, data: Data::Own(Vec::new()), exec: true, mtime: 0, kids: BTreeMap::new() }], used: 0, max: 256 << 20 }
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
        self.used += data.len();
        self.nodes[i as usize].data = Data::Own(data);
        Ok(i)
    }

    /// Come `put`, ma il contenuto resta dentro `pack` (il pacchetto intero, letto una volta sola).
    pub fn put_part(&mut self, path: &str, pack: &Rc<Vec<u8>>, at: core::ops::Range<usize>, exec: bool) -> Result<u64, i64> {
        if at.start > at.end || at.end > pack.len() {
            return Err(crate::EINVAL);
        }
        let i = self.place(path, What::File, exec)?;
        self.nodes[i as usize].data = Data::Part(pack.clone(), at.start, at.end);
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
    fn own(&mut self, id: u64, len: usize) -> Result<&mut Vec<u8>, i64> {
        let d = &mut self.nodes[id as usize].data;
        let had = if let Data::Own(v) = d { v.len() } else { 0 };
        if (self.used - had).checked_add(len).is_none_or(|t| t > self.max) {
            return Err(ENOSPC);
        }
        if let Data::Part(..) = d {
            let mut v = Vec::new();
            v.try_reserve_exact(len).map_err(|_| ENOSPC)?;
            v.extend_from_slice(&d[..d.len().min(len)]);
            *d = Data::Own(v);
        }
        let Data::Own(v) = d else { return Err(ENOSPC) };
        if len > v.capacity() {
            v.try_reserve(len - v.len()).map_err(|_| ENOSPC)?;
        }
        v.resize(len, 0);
        self.used = self.used - had + len;
        Ok(v)
    }

    fn remove_name(&mut self, id: u64) {
        let (up, name) = (self.nodes[id as usize].parent, self.name(id));
        self.nodes[up].kids.remove(&name);
    }

    pub fn data(&self, id: u64) -> &[u8] {
        &self.nodes[id as usize].data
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
        Some(Stat { what: n.what, size: n.data.len() as u64, mtime: n.mtime, exec: n.exec || n.what == What::Dir })
    }
    fn list(&self, dir: u64) -> Vec<(String, u64)> {
        self.nodes[dir as usize].kids.iter().map(|(n, i)| (n.clone(), *i)).collect()
    }
    fn link(&self, id: u64) -> Option<String> {
        let n = &self.nodes[id as usize];
        (n.what == What::Link).then(|| String::from_utf8_lossy(&n.data).into_owned())
    }
    fn read(&self, id: u64, off: u64, buf: &mut [u8]) -> usize {
        let d = &self.nodes[id as usize].data;
        let s = (off as usize).min(d.len());
        let n = buf.len().min(d.len() - s);
        buf[..n].copy_from_slice(&d[s..s + n]);
        n
    }
    fn write(&mut self, id: u64, off: u64, data: &[u8]) -> Result<(), i64> {
        let e = (off as usize).checked_add(data.len()).ok_or(ENOSPC)?;
        let len = self.nodes[id as usize].data.len().max(e);
        self.own(id, len)?[off as usize..e].copy_from_slice(data);
        Ok(())
    }
    fn resize(&mut self, id: u64, len: u64) -> Result<(), i64> {
        self.own(id, len as usize).map(|_| ())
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
        if let Data::Own(v) = core::mem::replace(&mut self.nodes[id as usize].data, Data::Own(Vec::new())) {
            self.used -= v.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Il posto è contato: i file di pacchetto non pesano finché non cambiano, quelli buttati lo ridanno.
    #[test]
    fn posto_contato() {
        let mut t = Tree { max: 10, ..Tree::default() };
        let pack = Rc::new(b"..libreria grande..".to_vec());
        let l = t.put_part("/usr/lib/l", &pack, 2..17, false).unwrap();
        assert_eq!((t.data(l), t.used), (&b"libreria grande"[..], 0));
        assert_eq!(t.write(l, 0, b"L"), Err(ENOSPC)); // copiarla non ci sta
        t.resize(l, 4).unwrap();
        t.write(l, 0, b"L").unwrap();
        assert_eq!((t.data(l), t.used, pack[2]), (&b"Libr"[..], 4, b'l'));
        let f = t.create(0, "f", What::File).unwrap();
        assert_eq!(t.write(f, 5, b"xy"), Err(ENOSPC));
        t.write(f, 4, b"xy").unwrap();
        assert_eq!((t.data(f), t.used), (&b"\0\0\0\0xy"[..], 10));
        t.remove(f).unwrap();
        assert_eq!(t.data(f).len(), 6); // chi l'ha aperto lo legge ancora
        t.forget(f);
        assert_eq!(t.used, 4);
        assert!(t.put_part("/x", &pack, 5..99, false).is_err());
    }
}
