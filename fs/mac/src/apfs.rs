//! APFS ("Apple File System Reference"), la lettura: contenitore, un volume, il suo albero com'è
//! all'ultimo salvataggio completo (senza istantanee). Ogni struttura letta ha la sua somma di
//! controllo verificata. Cifrati, sigillati e Fusion si rifiutano; i file compressi non si leggono.

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

use haiku_vol::{Disk, Entry, Error, Fs, Info, Why};

use crate::{name, parts};

pub(crate) fn le16(b: &[u8], o: usize) -> Result<usize, Error> {
    Ok(u16::from_le_bytes(take(b, o)?) as usize)
}
pub(crate) fn le32(b: &[u8], o: usize) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(take(b, o)?))
}
pub(crate) fn le64(b: &[u8], o: usize) -> Result<u64, Error> {
    Ok(u64::from_le_bytes(take(b, o)?))
}
fn take<const N: usize>(b: &[u8], o: usize) -> Result<[u8; N], Error> {
    b.get(o..).and_then(|s| s.first_chunk::<N>()).copied().ok_or(Error::Corrupt)
}

/// Scrive la somma al suo posto.
pub(crate) fn seal(b: &mut [u8]) {
    let s = sum(b);
    b[..8].copy_from_slice(&s.to_le_bytes());
}

pub(crate) fn sealed(b: &[u8]) -> bool {
    le64(b, 0) == Ok(sum(b))
}

/// Fletcher-64 di un oggetto, saltando il posto della somma.
fn sum(b: &[u8]) -> u64 {
    const M: u64 = 0xFFFF_FFFF;
    let (mut a, mut c) = (0u64, 0u64);
    for w in b[8..].chunks_exact(4) {
        a = (a + u32::from_le_bytes([w[0], w[1], w[2], w[3]]) as u64) % M;
        c = (c + a) % M;
    }
    let low = M - (a + c) % M;
    (M - (a + low) % M) << 32 | low
}

/// Dove si trova un albero: la cima e, se i figli sono oggetti virtuali, la mappa che li traduce.
#[derive(Clone, Copy)]
struct Tree {
    root: u64,
    omap: Option<u64>,
}

struct Inode {
    private: u64,
    mode: usize,
    size: u64,
    compressed: bool,
}

pub struct Apfs<D: Disk> {
    pub(crate) d: D,
    /// Lo stato per scrivere, letto e controllato alla prima modifica.
    pub(crate) w: Option<Box<crate::apfs_ops::State>>,
    /// Quale volume (`None`: quello dei dati).
    index: Option<usize>,
    /// Si sa già che non si scrive (volumi, istantanee).
    pub(crate) refused: Option<Why>,
    bs: u64,
    xid: u64,
    tree: Tree,
    hashed: bool,
    insensitive: bool,
    label: String,
    total: u64,
    free: u64,
    /// Pezzi (da, lunghezza, blocco) dell'ultimo file letto.
    extents: (u64, Vec<(u64, u64, u64)>),
}

impl<D: Disk> Apfs<D> {
    /// Apre il volume dei dati se c'è, se no il primo.
    pub fn open(d: D) -> Result<Apfs<D>, Error> {
        Self::open_with(d, None)
    }

    pub fn open_volume(d: D, index: usize) -> Result<Apfs<D>, Error> {
        Self::open_with(d, Some(index))
    }

    fn open_with(d: D, index: Option<usize>) -> Result<Apfs<D>, Error> {
        let mut s = Apfs { d, w: None, index, refused: None, bs: 0, xid: 0, tree: Tree { root: 0, omap: None }, hashed: false, insensitive: false, label: String::new(), total: 0, free: 0, extents: (0, Vec::new()) };
        s.mount()?;
        Ok(s)
    }

    /// Legge (di nuovo) l'ultimo salvataggio.
    pub(crate) fn mount(&mut self) -> Result<(), Error> {
        let index = self.index;
        let s = self;
        let d = &mut s.d;
        let mut first = [0; 4096];
        d.read(0, &mut first).map_err(|_| Error::Format)?;
        if &first[32..36] != b"NXSB" {
            return Err(Error::Format);
        }
        let bs = le32(&first, 36)? as u64;
        if !bs.is_power_of_two() || !(4096..=65536).contains(&bs) {
            return Err(Error::Corrupt);
        }
        s.bs = bs;
        s.extents = (0, Vec::new());
        // La copia più nuova e intera sta fra i salvataggi.
        let block0 = s.block(0)?;
        let (count, base) = (le32(&block0, 104)?, le64(&block0, 112)?);
        if count & 0x8000_0000 != 0 {
            return Err(Error::Unsupported("salvataggi non contigui"));
        }
        let mut sb: Option<Vec<u8>> = None;
        for i in 0..count.min(4096) as u64 {
            let b = s.block(base.checked_add(i).ok_or(Error::Corrupt)?)?;
            if &b[32..36] == b"NXSB" && sealed(&b) && sb.as_ref().is_none_or(|o| le64(o, 16).unwrap_or(0) < le64(&b, 16).unwrap_or(0)) {
                sb = Some(b);
            }
        }
        let sb = sb.ok_or(Error::Corrupt)?;
        if le64(&sb, 64)? & !3 != 0 {
            return Err(Error::Unsupported("contenitore Fusion o sconosciuto"));
        }
        s.xid = le64(&sb, 16)?;
        s.total = le64(&sb, 40)?.saturating_mul(bs);
        let container = s.omap_root(le64(&sb, 160)?)?;
        let (mut chosen, mut used, mut n) = (None, 0u64, 0);
        for i in 0..100 {
            let oid = le64(&sb, 184 + 8 * i)?;
            if oid == 0 {
                continue;
            }
            let at = s.lookup(container, oid)?;
            let v = s.object(at)?;
            if &v[32..36] != b"APSB" {
                return Err(Error::Corrupt);
            }
            used = used.saturating_add(le64(&v, 88)?);
            let wanted = match index {
                Some(x) => x == n,
                None => chosen.is_none() || le16(&v, 964)? == 0x40,
            };
            if wanted {
                chosen = Some(v);
            }
            n += 1;
        }
        let v = chosen.ok_or(Error::NotFound)?;
        s.free = s.total.saturating_sub(used.saturating_mul(bs));
        let features = le64(&v, 56)?;
        if features & !0x1F != 0 {
            return Err(Error::Unsupported("volume sigillato o sconosciuto"));
        }
        if le64(&v, 264)? & 1 == 0 {
            return Err(Error::ReadOnly(Why::Encrypted));
        }
        let simple = n == 1 && le64(&v, 216)? == 0 && features & !9 == 0;
        s.refused = if !simple { Some(Why::UnknownFeature) } else { (!crate::apfs_vol::proven(&v)).then_some(Why::NotYet) };
        s.insensitive = features & 1 != 0;
        s.hashed = features & 9 != 0;
        s.label = String::from_utf8_lossy(v[704..960].split(|&c| c == 0).next().unwrap_or_default()).into_owned();
        let omap = s.omap_root(le64(&v, 128)?)?;
        s.tree = Tree { root: s.lookup(omap, le64(&v, 136)?)?, omap: Some(omap) };
        Ok(())
    }

    fn block(&mut self, at: u64) -> Result<Vec<u8>, Error> {
        let off = at.checked_mul(self.bs).filter(|o| o.saturating_add(self.bs) <= self.d.len()).ok_or(Error::Corrupt)?;
        let mut b = vec![0; self.bs as usize];
        self.d.read(off, &mut b)?;
        Ok(b)
    }

    fn object(&mut self, at: u64) -> Result<Vec<u8>, Error> {
        let b = self.block(at)?;
        if !sealed(&b) {
            return Err(Error::Corrupt);
        }
        Ok(b)
    }

    fn omap_root(&mut self, at: u64) -> Result<u64, Error> {
        le64(&self.object(at)?, 48)
    }

    /// Dov'è la versione più nuova (non oltre il salvataggio) dell'oggetto `oid`.
    fn lookup(&mut self, omap: u64, oid: u64) -> Result<u64, Error> {
        let xid = self.xid;
        let mut best = None;
        self.scan(Tree { root: omap, omap: None }, &|k| Ok(le64(k, 0)?.cmp(&oid)), &mut |k, v| {
            if le64(k, 8)? <= xid {
                best = Some((le32(v, 0)?, le64(v, 8)?));
            }
            Ok(true)
        })?;
        match best {
            Some((flags, at)) if flags & 1 == 0 => Ok(at),
            _ => Err(Error::Corrupt),
        }
    }

    /// Le voci per cui `cmp` dice `Equal`, in ordine, finché `f` torna vero.
    fn scan(&mut self, t: Tree, cmp: &dyn Fn(&[u8]) -> Result<Ordering, Error>, f: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Error>) -> Result<(), Error> {
        let mut budget = 1 << 20;
        self.node(t, t.root, None, cmp, f, &mut budget).map(|_| ())
    }

    /// Falso: basta così.
    fn node(&mut self, t: Tree, at: u64, level: Option<usize>, cmp: &dyn Fn(&[u8]) -> Result<Ordering, Error>, f: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Error>, budget: &mut u32) -> Result<bool, Error> {
        *budget = budget.checked_sub(1).ok_or(Error::Corrupt)?;
        let n = self.object(at)?;
        let (flags, here) = (le16(&n, 32)?, le16(&n, 34)?);
        // I livelli scendono di uno: nessun giro.
        if level.is_some_and(|l| l != here) || here > 16 || (here == 0) != (flags & 2 != 0) {
            return Err(Error::Corrupt);
        }
        let table = 56 + le16(&n, 40)?;
        let keys = table + le16(&n, 42)?;
        let end = n.len() - if flags & 1 != 0 { 40 } else { 0 };
        let count = le32(&n, 36)? as usize;
        if count > n.len() / 4 {
            return Err(Error::Corrupt);
        }
        let entry = |i: usize| -> Result<(&[u8], &[u8]), Error> {
            let (k, kl, v, vl) = if flags & 4 != 0 {
                let e = table + 4 * i;
                // Misure fisse, solo nelle mappe: chiave e valore di 16 byte (8 nell'indice).
                (le16(&n, e)?, 16, le16(&n, e + 2)?, if here == 0 { 16 } else { 8 })
            } else {
                let e = table + 8 * i;
                (le16(&n, e)?, le16(&n, e + 2)?, le16(&n, e + 4)?, le16(&n, e + 6)?)
            };
            let v = end.checked_sub(v).ok_or(Error::Corrupt)?;
            Ok((n.get(keys + k..keys + k + kl).ok_or(Error::Corrupt)?, n.get(v..(v + vl).min(end)).ok_or(Error::Corrupt)?))
        };
        for i in 0..count {
            let (k, v) = entry(i)?;
            let o = cmp(k)?;
            if o == Ordering::Greater {
                return Ok(false);
            }
            if here == 0 {
                if o == Ordering::Equal && !f(k, v)? {
                    return Ok(false);
                }
                continue;
            }
            // Tutto il figlio sta prima di quello cercato.
            if i + 1 < count && cmp(entry(i + 1)?.0)? == Ordering::Less {
                continue;
            }
            let id = le64(v, 0)?;
            let child = match t.omap {
                Some(m) => self.lookup(m, id)?,
                None => id,
            };
            if !self.node(t, child, Some(here - 1), cmp, f, budget)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Le voci dell'oggetto `id` di un certo tipo.
    fn records(&mut self, id: u64, kind: u64, f: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Error>) -> Result<(), Error> {
        let t = self.tree;
        self.scan(
            t,
            &|k| {
                let x = le64(k, 0)?;
                Ok((x & ((1 << 60) - 1), x >> 60).cmp(&(id, kind)))
            },
            f,
        )
    }

    fn inode(&mut self, id: u64) -> Result<Inode, Error> {
        let mut out = None;
        self.records(id, 3, &mut |_, v| {
            let mut n = Inode { private: le64(v, 8)?, mode: le16(v, 80)?, size: 0, compressed: le32(v, 68)? & 0x20 != 0 };
            // Campi in più: l'8 dice quanto è lungo il file.
            let fields = le16(v, 92).unwrap_or(0).min(64);
            let mut at = 96 + 4 * fields;
            for i in 0..fields {
                if v.get(96 + 4 * i) == Some(&8) {
                    n.size = le64(v, at)?;
                }
                at += le16(v, 96 + 4 * i + 2)?.next_multiple_of(8);
            }
            out = Some(n);
            Ok(false)
        })?;
        out.ok_or(Error::Corrupt)
    }

    /// Nomi di una cartella con il loro oggetto, finché `f` torna vero.
    fn children(&mut self, dir: u64, f: &mut dyn FnMut(&str, u64) -> bool) -> Result<(), Error> {
        let at = if self.hashed { 12 } else { 10 };
        self.records(dir, 9, &mut |k, v| {
            let n = k.get(at..).ok_or(Error::Corrupt)?;
            let n = n.split(|&c| c == 0).next().unwrap_or_default();
            Ok(f(&String::from_utf8_lossy(n), le64(v, 0)?))
        })
    }

    fn find(&mut self, path: &str) -> Result<u64, Error> {
        let mut id = 2;
        for (i, c) in parts(path)?.into_iter().enumerate() {
            if i > 0 && self.inode(id)?.mode & 0xF000 != 0x4000 {
                return Err(Error::NotDir);
            }
            let insensitive = self.insensitive;
            let plain = |s: &str| {
                let s = if insensitive { s.to_lowercase() } else { s.to_string() };
                name::units(&s)
            };
            let want = plain(c);
            let (mut exact, mut near) = (None, None);
            self.children(id, &mut |n, child| {
                if n == c {
                    exact = Some(child);
                    return false;
                }
                if near.is_none() && plain(n) == want {
                    near = Some(child);
                }
                true
            })?;
            id = exact.or(near).ok_or(Error::NotFound)?;
        }
        Ok(id)
    }

    /// Il bersaglio di un collegamento: un attributo tenuto dentro l'albero.
    fn link(&mut self, id: u64) -> Result<Vec<u8>, Error> {
        let mut out = None;
        self.records(id, 4, &mut |k, v| {
            if k.get(10..) != Some(b"com.apple.fs.symlink\0".as_slice()) {
                return Ok(true);
            }
            let d = v.get(4..4 + le16(v, 2)?).filter(|_| le16(v, 0).is_ok_and(|f| f & 2 != 0)).ok_or(Error::Corrupt)?;
            out = Some(d.split(|&c| c == 0).next().unwrap_or_default().to_vec());
            Ok(false)
        })?;
        out.ok_or(Error::Corrupt)
    }
}

impl<D: Disk> Fs for Apfs<D> {
    fn info(&mut self) -> Result<Info, Error> {
        Ok(Info { kind: "APFS", label: self.label.clone(), total: self.total, free: self.free, read_only: self.read_only() })
    }

    fn list(&mut self, path: &str) -> Result<Vec<Entry>, Error> {
        self.list_page(path, 0, usize::MAX)
    }

    fn list_page(&mut self, path: &str, from: usize, max: usize) -> Result<Vec<Entry>, Error> {
        let dir = self.find(path)?;
        if dir != 2 && self.inode(dir)?.mode & 0xF000 != 0x4000 {
            return Err(Error::NotDir);
        }
        let (mut skip, mut names) = (from, Vec::new());
        self.children(dir, &mut |n, id| {
            if skip > 0 {
                skip -= 1;
            } else if names.len() < max {
                names.push((n.to_string(), id));
            }
            names.len() < max
        })?;
        names
            .into_iter()
            .map(|(name, id)| {
                let n = self.inode(id)?;
                let is_dir = n.mode & 0xF000 == 0x4000;
                let size = match n.mode & 0xF000 {
                    0x4000 => 0,
                    0xA000 => self.link(id)?.len() as u64,
                    _ => n.size,
                };
                Ok(Entry { name, is_dir, size })
            })
            .collect()
    }

    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> Result<usize, Error> {
        let id = self.find(path)?;
        let node = self.inode(id)?;
        match node.mode & 0xF000 {
            0x4000 => return Err(Error::IsDir),
            0xA000 => {
                let t = self.link(id)?;
                let t = t.get(off.min(t.len() as u64) as usize..).unwrap_or_default();
                let n = t.len().min(buf.len());
                buf[..n].copy_from_slice(&t[..n]);
                return Ok(n);
            }
            _ => {}
        }
        if node.compressed {
            return Err(Error::Unsupported("file compresso da macOS"));
        }
        let want = node.size.saturating_sub(off).min(buf.len() as u64) as usize;
        if want == 0 {
            return Ok(0);
        }
        if self.extents.0 != node.private || self.extents.1.is_empty() {
            let mut list = Vec::new();
            self.records(node.private, 8, &mut |k, v| {
                list.push((le64(k, 8)?, le64(v, 0)? & ((1 << 56) - 1), le64(v, 8)?));
                Ok(list.len() < 1 << 20)
            })?;
            self.extents = (node.private, list);
        }
        // Buchi: zeri.
        buf[..want].fill(0);
        let end = off + want as u64;
        for i in 0..self.extents.1.len() {
            let (at, len, phys) = self.extents.1[i];
            let (a, z) = (at.max(off), at.saturating_add(len).min(end));
            if a >= z || phys == 0 {
                continue;
            }
            let from = phys.checked_mul(self.bs).and_then(|p| p.checked_add(a - at)).ok_or(Error::Corrupt)?;
            self.d.read(from, &mut buf[(a - off) as usize..(z - off) as usize])?;
        }
        Ok(want)
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), Error> {
        let h = self.create(path, true, Some(data.len() as u64))?;
        let r = self.append(h, data);
        let c = self.close(h, r.is_ok());
        r.and(c)
    }

    fn create(&mut self, path: &str, replace: bool, size: Option<u64>) -> Result<u64, Error> {
        self.state()?.create(path, replace, size)
    }

    fn append(&mut self, h: u64, data: &[u8]) -> Result<(), Error> {
        self.put(h, data)
    }

    fn close(&mut self, h: u64, keep: bool) -> Result<(), Error> {
        self.end(h, keep)
    }

    fn mkdir(&mut self, path: &str) -> Result<(), Error> {
        self.change(|s| s.mkdir(path))
    }

    fn remove(&mut self, path: &str) -> Result<(), Error> {
        self.change(|s| s.remove(path))
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.change(|s| s.rename(from, to))
    }
}
