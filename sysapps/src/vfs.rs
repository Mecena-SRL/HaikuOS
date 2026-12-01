//! File system in memoria con cartelle: albero a capacità fissa (`N` nodi), senza heap.
//! Usato da file manager e terminale. Il contenuto dei file è un `&'static str` (letto dal
//! disco o incorporato): copiare un file copia il riferimento, non i byte. I file nuovi sono vuoti.
//! Nessuna persistenza: al riavvio l'albero si ricostruisce dalle sorgenti.

use crate::Store;

pub const NAME_MAX: usize = 16;
/// Profondità massima seguita da `path` e dalle copie ricorsive.
pub const DEPTH_MAX: usize = 8;
pub type Id = u8;
pub const ROOT: Id = 0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Dir,
    File,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FsError {
    /// Nessun nodo libero.
    Full,
    /// Esiste già un elemento con quel nome nella cartella.
    Exists,
    /// Nome vuoto, troppo lungo, con `/`, oppure `.` o `..`.
    BadName,
    NotFound,
    NotDir,
    IsDir,
    /// La radice non si rinomina, non si sposta, non si cancella.
    Root,
    /// Una cartella non può finire dentro sé stessa.
    Loop,
}

impl FsError {
    /// Messaggio per l'utente (italiano, ASCII).
    pub fn message(self) -> &'static str {
        match self {
            FsError::Full => "spazio esaurito",
            FsError::Exists => "esiste gia'",
            FsError::BadName => "nome non valido",
            FsError::NotFound => "non trovato",
            FsError::NotDir => "non e' una cartella",
            FsError::IsDir => "e' una cartella",
            FsError::Root => "operazione non ammessa sulla radice",
            FsError::Loop => "cartella dentro se stessa",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Node {
    used: bool,
    kind: Kind,
    parent: Id,
    name: [u8; NAME_MAX],
    nlen: u8,
    body: &'static str,
}

const FREE: Node = Node { used: false, kind: Kind::File, parent: ROOT, name: [0; NAME_MAX], nlen: 0, body: "" };

pub struct Vfs<const N: usize> {
    nodes: [Node; N],
}

impl<const N: usize> Default for Vfs<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Nome valido: 1..=NAME_MAX byte ASCII stampabili, senza `/`, diverso da `.` e `..`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX
        && name != "."
        && name != ".."
        && name.bytes().all(|b| (b' '..=b'~').contains(&b) && b != b'/')
}

impl<const N: usize> Vfs<N> {
    /// Solo la radice.
    pub const fn new() -> Self {
        let mut nodes = [FREE; N];
        nodes[0] = Node { used: true, kind: Kind::Dir, parent: ROOT, name: [0; NAME_MAX], nlen: 0, body: "" };
        Vfs { nodes }
    }

    fn node(&self, id: Id) -> Option<&Node> {
        self.nodes.get(id as usize).filter(|n| n.used)
    }

    pub fn exists(&self, id: Id) -> bool {
        self.node(id).is_some()
    }

    /// Nome dell'elemento; la radice ha nome vuoto.
    pub fn name(&self, id: Id) -> &str {
        self.node(id).map_or("", |n| core::str::from_utf8(&n.name[..n.nlen as usize]).unwrap_or(""))
    }

    pub fn kind(&self, id: Id) -> Option<Kind> {
        self.node(id).map(|n| n.kind)
    }

    pub fn is_dir(&self, id: Id) -> bool {
        self.kind(id) == Some(Kind::Dir)
    }

    pub fn parent(&self, id: Id) -> Id {
        self.node(id).map_or(ROOT, |n| n.parent)
    }

    /// Contenuto di un file (vuoto per le cartelle).
    pub fn body(&self, id: Id) -> &'static str {
        self.node(id).map_or("", |n| n.body)
    }

    /// Nodi liberi.
    pub fn free(&self) -> usize {
        self.nodes.iter().filter(|n| !n.used).count()
    }

    /// Figli diretti di `dir`, in ordine di creazione.
    pub fn children(&self, dir: Id) -> impl Iterator<Item = Id> + '_ {
        (1..N).filter(move |&i| self.nodes[i].used && self.nodes[i].parent == dir).map(|i| i as Id)
    }

    pub fn count(&self, dir: Id) -> usize {
        self.children(dir).count()
    }

    /// Figli di `dir` in `out`, cartelle prima, poi per nome (senza distinzione di maiuscole).
    /// Ritorna quanti ne ha scritti (al massimo `out.len()`).
    pub fn list(&self, dir: Id, out: &mut [Id]) -> usize {
        let mut n = 0;
        for id in self.children(dir) {
            if n == out.len() {
                break;
            }
            out[n] = id;
            n += 1;
        }
        // Ordinamento per inserzione: poche decine di voci, nessuna allocazione.
        for i in 1..n {
            let mut j = i;
            while j > 0 && self.before(out[j], out[j - 1]) {
                out.swap(j, j - 1);
                j -= 1;
            }
        }
        n
    }

    fn before(&self, a: Id, b: Id) -> bool {
        let (da, db) = (self.is_dir(a), self.is_dir(b));
        if da != db {
            return da;
        }
        let (x, y) = (self.name(a).bytes().map(|c| c.to_ascii_lowercase()), self.name(b).bytes().map(|c| c.to_ascii_lowercase()));
        x.lt(y)
    }

    /// Elemento `name` dentro `dir`.
    pub fn lookup(&self, dir: Id, name: &str) -> Option<Id> {
        self.children(dir).find(|&i| self.name(i) == name)
    }

    /// Risolve un percorso assoluto (`/a/b`) o relativo a `cwd` (`a/b`, `..`, `.`).
    pub fn resolve(&self, cwd: Id, path: &str) -> Option<Id> {
        let mut cur = if path.starts_with('/') { ROOT } else { cwd };
        self.node(cur)?;
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => cur = self.parent(cur),
                p => {
                    if !self.is_dir(cur) {
                        return None;
                    }
                    cur = self.lookup(cur, p)?;
                }
            }
        }
        Some(cur)
    }

    /// Percorso assoluto di `id` in `buf` (`/` per la radice). Troncato se `buf` è corto.
    pub fn path<'b>(&self, id: Id, buf: &'b mut [u8]) -> &'b str {
        let mut chain = [ROOT; DEPTH_MAX];
        let mut depth = 0;
        let mut cur = id;
        while cur != ROOT && depth < DEPTH_MAX && self.exists(cur) {
            chain[depth] = cur;
            depth += 1;
            cur = self.parent(cur);
        }
        let mut n = 0;
        if depth == 0 && !buf.is_empty() {
            buf[0] = b'/';
            n = 1;
        }
        for &c in chain[..depth].iter().rev() {
            for &b in b"/".iter().chain(self.name(c).as_bytes()) {
                if n < buf.len() {
                    buf[n] = b;
                    n += 1;
                }
            }
        }
        core::str::from_utf8(&buf[..n]).unwrap_or("/")
    }

    /// `anc` è `id` o una sua cartella antenata.
    pub fn is_within(&self, id: Id, anc: Id) -> bool {
        let mut cur = id;
        for _ in 0..N {
            if cur == anc {
                return true;
            }
            if cur == ROOT {
                return false;
            }
            cur = self.parent(cur);
        }
        false
    }

    fn alloc(&mut self, parent: Id, name: &str, kind: Kind, body: &'static str) -> Result<Id, FsError> {
        if !valid_name(name) {
            return Err(FsError::BadName);
        }
        if !self.is_dir(parent) {
            return Err(FsError::NotDir);
        }
        if self.lookup(parent, name).is_some() {
            return Err(FsError::Exists);
        }
        let i = (1..N.min(256)).find(|&i| !self.nodes[i].used).ok_or(FsError::Full)?;
        let mut nm = [0u8; NAME_MAX];
        nm[..name.len()].copy_from_slice(name.as_bytes());
        self.nodes[i] = Node { used: true, kind, parent, name: nm, nlen: name.len() as u8, body };
        Ok(i as Id)
    }

    pub fn mkdir(&mut self, parent: Id, name: &str) -> Result<Id, FsError> {
        self.alloc(parent, name, Kind::Dir, "")
    }

    pub fn add_file(&mut self, parent: Id, name: &str, body: &'static str) -> Result<Id, FsError> {
        self.alloc(parent, name, Kind::File, body)
    }

    pub fn rename(&mut self, id: Id, name: &str) -> Result<(), FsError> {
        if id == ROOT {
            return Err(FsError::Root);
        }
        self.node(id).ok_or(FsError::NotFound)?;
        if !valid_name(name) {
            return Err(FsError::BadName);
        }
        if self.name(id) == name {
            return Ok(());
        }
        if self.lookup(self.parent(id), name).is_some() {
            return Err(FsError::Exists);
        }
        let n = &mut self.nodes[id as usize];
        n.name = [0; NAME_MAX];
        n.name[..name.len()].copy_from_slice(name.as_bytes());
        n.nlen = name.len() as u8;
        Ok(())
    }

    /// Cancella `id` e, se è una cartella, tutto il suo contenuto. Ritorna i nodi liberati.
    pub fn remove(&mut self, id: Id) -> Result<usize, FsError> {
        if id == ROOT {
            return Err(FsError::Root);
        }
        self.node(id).ok_or(FsError::NotFound)?;
        // Prima si marcano i discendenti (servono i genitori per riconoscerli), poi si liberano.
        let mut gone = [false; N];
        for (i, g) in gone.iter_mut().enumerate().skip(1) {
            *g = self.nodes[i].used && self.is_within(i as Id, id);
        }
        let mut freed = 0;
        for (n, &g) in self.nodes.iter_mut().zip(gone.iter()) {
            if g {
                *n = FREE;
                freed += 1;
            }
        }
        Ok(freed)
    }

    /// Sposta `id` nella cartella `dir` (stesso nome).
    pub fn move_to(&mut self, id: Id, dir: Id) -> Result<(), FsError> {
        if id == ROOT {
            return Err(FsError::Root);
        }
        self.node(id).ok_or(FsError::NotFound)?;
        if !self.is_dir(dir) {
            return Err(FsError::NotDir);
        }
        if self.is_within(dir, id) {
            return Err(FsError::Loop);
        }
        if self.parent(id) == dir {
            return Ok(());
        }
        if self.lookup(dir, self.name(id)).is_some() {
            return Err(FsError::Exists);
        }
        self.nodes[id as usize].parent = dir;
        Ok(())
    }

    /// Nodi necessari per copiare `id` (sé stesso più i discendenti).
    pub fn weight(&self, id: Id) -> usize {
        (0..N).filter(|&i| self.nodes[i].used && self.is_within(i as Id, id)).count()
    }

    /// Copia `id` (ricorsiva per le cartelle) dentro `dir`. Se il nome è già preso nella
    /// destinazione, usa `nome-1`, `nome-2`, ... (prima dell'estensione). Ritorna la copia.
    pub fn copy_to(&mut self, id: Id, dir: Id) -> Result<Id, FsError> {
        if id == ROOT {
            return Err(FsError::Root);
        }
        self.node(id).ok_or(FsError::NotFound)?;
        if !self.is_dir(dir) {
            return Err(FsError::NotDir);
        }
        if self.is_within(dir, id) {
            return Err(FsError::Loop);
        }
        if self.weight(id) > self.free() {
            return Err(FsError::Full);
        }
        let mut buf = [0u8; NAME_MAX];
        let name = self.free_name(dir, self.name(id), &mut buf)?;
        let mut tmp = [0u8; NAME_MAX];
        tmp[..name.len()].copy_from_slice(name.as_bytes());
        let name = core::str::from_utf8(&tmp[..name.len()]).unwrap_or("");
        self.copy_rec(id, dir, name, 0)
    }

    fn copy_rec(&mut self, id: Id, dir: Id, name: &str, depth: usize) -> Result<Id, FsError> {
        let src = *self.node(id).ok_or(FsError::NotFound)?;
        let new = self.alloc(dir, name, src.kind, src.body)?;
        if src.kind == Kind::Dir && depth < DEPTH_MAX {
            let mut kids = [ROOT; 64];
            let mut k = 0;
            for c in self.children(id) {
                if k < kids.len() {
                    kids[k] = c;
                    k += 1;
                }
            }
            for &c in &kids[..k] {
                let mut nb = [0u8; NAME_MAX];
                let cn = self.name(c);
                nb[..cn.len()].copy_from_slice(cn.as_bytes());
                let cn = core::str::from_utf8(&nb[..cn.len()]).unwrap_or("");
                self.copy_rec(c, new, cn, depth + 1)?;
            }
        }
        Ok(new)
    }

    /// Nome libero in `dir` a partire da `base`: `base` stesso, poi `nome-1.ext`, `nome-2.ext`...
    pub fn free_name<'b>(&self, dir: Id, base: &str, buf: &'b mut [u8; NAME_MAX]) -> Result<&'b str, FsError> {
        if self.lookup(dir, base).is_none() && valid_name(base) {
            buf[..base.len()].copy_from_slice(base.as_bytes());
            return core::str::from_utf8(&buf[..base.len()]).map_err(|_| FsError::BadName);
        }
        let (stem, ext) = match base.rfind('.') {
            Some(i) if i > 0 => (&base[..i], &base[i..]),
            _ => (base, ""),
        };
        for k in 1..10u8 {
            let room = NAME_MAX - ext.len() - 2;
            let stem = &stem[..stem.len().min(room)];
            let mut n = 0;
            for &b in stem.as_bytes().iter().chain(&[b'-', b'0' + k]).chain(ext.as_bytes()) {
                buf[n] = b;
                n += 1;
            }
            let cand = core::str::from_utf8(&buf[..n]).map_err(|_| FsError::BadName)?;
            if self.lookup(dir, cand).is_none() {
                // Rilettura per restituire il prestito con la durata di `buf`.
                return core::str::from_utf8(&buf[..n]).map_err(|_| FsError::BadName);
            }
        }
        Err(FsError::Exists)
    }
}

/// Vista del file system come `Store` dalla cartella `cwd`: i comandi della shell
/// (`cat`, `run`, `browse`, `ls`) trovano i file con percorsi relativi o assoluti.
pub struct View<'a, const N: usize> {
    pub fs: &'a Vfs<N>,
    pub cwd: Id,
}

impl<const N: usize> Store for View<'_, N> {
    fn file(&self, name: &str) -> Option<&'static str> {
        let id = self.fs.resolve(self.cwd, name)?;
        (!self.fs.is_dir(id)).then(|| self.fs.body(id))
    }
    fn names(&self, out: &mut dyn FnMut(&str)) {
        let mut ids = [ROOT; 64];
        let n = self.fs.list(self.cwd, &mut ids);
        for &id in &ids[..n] {
            if self.fs.is_dir(id) {
                let mut b = [0u8; NAME_MAX + 1];
                let nm = self.fs.name(id);
                b[..nm.len()].copy_from_slice(nm.as_bytes());
                b[nm.len()] = b'/';
                out(core::str::from_utf8(&b[..nm.len() + 1]).unwrap_or(nm));
            } else {
                out(self.fs.name(id));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;
    use std::vec::Vec;

    fn sample() -> (Vfs<32>, Id, Id) {
        let mut fs = Vfs::<32>::new();
        let home = fs.mkdir(ROOT, "home").unwrap();
        let docs = fs.mkdir(home, "docs").unwrap();
        fs.add_file(home, "note.txt", "ciao").unwrap();
        fs.add_file(docs, "a.txt", "uno").unwrap();
        fs.add_file(docs, "B.txt", "due").unwrap();
        (fs, home, docs)
    }

    fn names(fs: &Vfs<32>, dir: Id) -> Vec<String> {
        let mut ids = [0; 32];
        let n = fs.list(dir, &mut ids);
        ids[..n].iter().map(|&i| fs.name(i).into()).collect()
    }

    #[test]
    fn list_dirs_first_then_name() {
        let (mut fs, home, _) = sample();
        fs.add_file(home, "Alfa.txt", "").unwrap();
        assert_eq!(names(&fs, home), ["docs", "Alfa.txt", "note.txt"]);
    }

    #[test]
    fn resolve_and_path() {
        let (fs, home, docs) = sample();
        assert_eq!(fs.resolve(ROOT, "/home/docs"), Some(docs));
        assert_eq!(fs.resolve(docs, ".."), Some(home));
        assert_eq!(fs.resolve(docs, "../../home/./docs/a.txt").map(|i| fs.body(i)), Some("uno"));
        assert_eq!(fs.resolve(home, "note.txt/x"), None, "un file non ha figli");
        assert_eq!(fs.resolve(ROOT, ".."), Some(ROOT));
        let mut b = [0u8; 32];
        assert_eq!(fs.path(docs, &mut b), "/home/docs");
        assert_eq!(fs.path(ROOT, &mut b), "/");
    }

    #[test]
    fn names_are_checked() {
        let (mut fs, home, _) = sample();
        assert_eq!(fs.mkdir(home, "docs"), Err(FsError::Exists));
        assert_eq!(fs.mkdir(home, "a/b"), Err(FsError::BadName));
        assert_eq!(fs.mkdir(home, ".."), Err(FsError::BadName));
        assert_eq!(fs.mkdir(home, "nome-troppo-lungo-xx"), Err(FsError::BadName));
        let f = fs.lookup(home, "note.txt").unwrap();
        assert_eq!(fs.mkdir(f, "x"), Err(FsError::NotDir));
    }

    #[test]
    fn rename_keeps_unique_names() {
        let (mut fs, home, docs) = sample();
        let n = fs.lookup(home, "note.txt").unwrap();
        assert_eq!(fs.rename(n, "docs"), Err(FsError::Exists));
        fs.rename(n, "appunti.txt").unwrap();
        assert_eq!(fs.name(n), "appunti.txt");
        assert_eq!(fs.rename(ROOT, "x"), Err(FsError::Root));
        fs.rename(docs, "documenti").unwrap();
        assert_eq!(fs.resolve(ROOT, "/home/documenti/a.txt").is_some(), true);
    }

    #[test]
    fn remove_is_recursive() {
        let (mut fs, home, docs) = sample();
        let before = fs.free();
        assert_eq!(fs.remove(docs), Ok(3));
        assert_eq!(fs.free(), before + 3);
        assert_eq!(names(&fs, home), ["note.txt"]);
        assert_eq!(fs.remove(ROOT), Err(FsError::Root));
    }

    #[test]
    fn move_rejects_loops_and_clashes() {
        let (mut fs, home, docs) = sample();
        assert_eq!(fs.move_to(home, docs), Err(FsError::Loop));
        let n = fs.lookup(home, "note.txt").unwrap();
        fs.move_to(n, docs).unwrap();
        assert_eq!(names(&fs, docs), ["a.txt", "B.txt", "note.txt"]);
        let m = fs.add_file(home, "note.txt", "altra").unwrap();
        assert_eq!(fs.move_to(m, docs), Err(FsError::Exists));
    }

    #[test]
    fn copy_dir_recursively_with_new_name() {
        let (mut fs, home, docs) = sample();
        let c = fs.copy_to(docs, home).unwrap();
        assert_eq!(fs.name(c), "docs-1");
        assert_eq!(names(&fs, c), ["a.txt", "B.txt"]);
        let n = fs.lookup(home, "note.txt").unwrap();
        let k = fs.copy_to(n, home).unwrap();
        assert_eq!(fs.name(k), "note-1.txt");
        assert_eq!(fs.body(k), "ciao");
        assert_eq!(fs.copy_to(home, docs), Err(FsError::Loop));
    }

    #[test]
    fn copy_fails_cleanly_when_full() {
        let mut fs = Vfs::<4>::new();
        let d = fs.mkdir(ROOT, "d").unwrap();
        fs.add_file(d, "x", "").unwrap();
        assert_eq!(fs.copy_to(d, ROOT), Err(FsError::Full));
        assert_eq!(fs.free(), 1, "nessun nodo consumato");
    }

    #[test]
    fn view_as_store() {
        let (fs, home, _) = sample();
        let v = View { fs: &fs, cwd: home };
        assert_eq!(v.file("note.txt"), Some("ciao"));
        assert_eq!(v.file("docs/a.txt"), Some("uno"));
        assert_eq!(v.file("docs"), None);
        let mut out = Vec::new();
        v.names(&mut |s: &str| out.push(String::from(s)));
        assert_eq!(out, ["docs/", "note.txt"]);
    }
}
