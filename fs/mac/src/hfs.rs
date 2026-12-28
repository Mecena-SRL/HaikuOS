//! Un volume HFS+ / HFSX aperto: intestazione, catalogo, lettura a pezzi.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;

use haiku_vol::{Disk, Entry, Error, Fs, Info, Why};

use crate::btree::{read_runs, Rec, Runs, Tree};
use crate::{be16, be32, be64, name, parts};

// Posti dei file speciali nell'intestazione (80 byte l'uno).
pub const ALLOC: usize = 112;
pub const EXTENTS: usize = 192;
pub const CATALOG: usize = 272;
pub const ATTRS: usize = 352;
pub const STARTUP: usize = 432;

pub const ROOT: u32 = 2;
const PRIVATE: &str = "\0\0\0\0HFS+ Private Data";

pub const UNMOUNTED: u32 = 1 << 8;
pub const INCONSISTENT: u32 = 1 << 11;
pub const JOURNALED: u32 = 1 << 13;
pub const LOCKED: u32 = 1 << 15;

/// (tipo di file speciale, gruppi) di una ramificazione: dove sta e quanto è lunga.
#[derive(Clone)]
pub struct Fork {
    pub size: u64,
    pub blocks: u32,
    pub runs: Runs,
}

pub fn fork(b: &[u8], at: usize) -> Fork {
    let runs = (0..8).map(|i| (be32(b, at + 16 + 8 * i), be32(b, at + 20 + 8 * i))).filter(|r| r.1 != 0).collect();
    Fork { size: be64(b, at), blocks: be32(b, at + 12), runs }
}

/// Nome dentro la chiave (o la voce "filo"): lunghezza e unità.
pub fn units(b: &[u8], at: usize) -> Result<Vec<u16>, Error> {
    let n = b.get(at..at + 2).map(|x| be16(x, 0) as usize).ok_or(Error::Corrupt)?;
    let s = b.get(at + 2..at + 2 + 2 * n).ok_or(Error::Corrupt)?;
    Ok((0..n).map(|i| be16(s, 2 * i)).collect())
}

/// La voce del catalogo di un file o di una cartella.
#[derive(Clone)]
pub struct Found {
    pub parent: u32,
    pub name: Vec<u16>,
    pub data: Vec<u8>,
}

impl Found {
    pub fn is_dir(&self) -> bool {
        be16(&self.data, 0) == 1
    }
    pub fn id(&self) -> u32 {
        be32(&self.data, 8)
    }
}

fn found(k: &[u8], v: &[u8]) -> Result<Option<Found>, Error> {
    let want = match v.get(..2).map(|x| be16(x, 0)) {
        Some(1) => 88,
        Some(2) => 248,
        Some(3 | 4) => return Ok(None),
        _ => return Err(Error::Corrupt),
    };
    if v.len() < want {
        return Err(Error::Corrupt);
    }
    Ok(Some(Found { parent: be32(k, 2), name: units(k, 6)?, data: v.to_vec() }))
}

/// Cartelle e file di sistema che non si mostrano e non si toccano.
pub fn hidden(parent: u32, n: &[u16]) -> bool {
    parent == ROOT && {
        let t = String::from_utf16_lossy(n);
        t.starts_with("\0\0\0\0") || t.starts_with(".HFS+ Private") || t == ".journal" || t == ".journal_info_block"
    }
}

pub struct Hfs<D: Disk> {
    pub(crate) d: D,
    /// L'intestazione del volume (settore a 1024).
    pub(crate) h: [u8; 512],
    pub(crate) bs: u32,
    pub(crate) total: u32,
    pub(crate) ro: Option<Why>,
    /// L'intestazione principale era illeggibile: si usa la copia.
    pub(crate) from_copy: bool,
    /// Già controllato per scriverci.
    pub(crate) verified: bool,
    pub(crate) sensitive: bool,
    pub(crate) pending: Option<crate::write::Pending>,
    pub(crate) bitmap: Vec<u8>,
    pub(crate) now: u32,
    handles: u64,
    last: Option<(String, Found)>,
}

fn valid(h: &[u8], len: u64) -> bool {
    let (sig, bs, total) = (be16(h, 0), be32(h, 40), be32(h, 44));
    matches!((sig, be16(h, 2)), (0x482B, 4) | (0x4858, 5)) && bs.is_power_of_two() && (512..=1 << 20).contains(&bs) && total > 0 && bs as u64 * total as u64 <= len
}

impl<D: Disk> Hfs<D> {
    pub fn open(d: D) -> Result<Hfs<D>, Error> {
        let mut s = Self::load(d)?;
        s.ro = s.why_ro()?;
        Ok(s)
    }

    /// Senza giudicare se si può scrivere.
    pub(crate) fn load(mut d: D) -> Result<Hfs<D>, Error> {
        let len = d.len();
        if len < 4096 {
            return Err(Error::Format);
        }
        let mut h = [0; 512];
        d.read(1024, &mut h)?;
        let mut from_copy = false;
        if !valid(&h, len) {
            d.read((len - 1024) & !511, &mut h)?;
            from_copy = true;
            if !valid(&h, len) {
                return Err(Error::Format);
            }
        }
        let (bs, total) = (be32(&h, 40), be32(&h, 44));
        let sensitive = be16(&h, 0) == 0x4858;
        let now = be32(&h, 20);
        let mut s = Hfs { d, h, bs, total, ro: None, from_copy, verified: false, sensitive, pending: None, bitmap: Vec::new(), now, handles: 0, last: None };
        // In HFSX il confronto lo decide l'albero.
        if sensitive {
            s.sensitive = s.tree(CATALOG)?.compare == 0xBC;
        }
        Ok(s)
    }

    /// Data dei prossimi cambiamenti, in secondi Unix.
    pub fn set_time(&mut self, unix: u64) {
        self.now = (unix + 2_082_844_800).min(u32::MAX as u64) as u32;
    }

    /// Il registro (journal) ha modifiche non ancora portate a posto?
    pub(crate) fn journal_pending(&mut self) -> Result<bool, Error> {
        if be32(&self.h, 4) & JOURNALED == 0 {
            return Ok(false);
        }
        let mut info = [0; 512];
        let at = be32(&self.h, 12);
        if at == 0 || at >= self.total {
            return Ok(true);
        }
        self.d.read(at as u64 * self.bs as u64, &mut info)?;
        let flags = be32(&info, 0);
        if flags & 4 != 0 {
            return Ok(false); // da inizializzare: vuoto
        }
        let off = be64(&info, 36);
        if flags & 1 == 0 || off % 512 != 0 || off.saturating_add(512) > self.d.len() {
            return Ok(true);
        }
        let mut head = [0; 512];
        self.d.read(off, &mut head)?;
        // Magia e inizio == fine: vale in tutti e due gli ordini dei byte.
        let magic = be32(&head, 0);
        Ok(!(magic == 0x4A4E_4C78 || magic == 0x784C_4E4A) || head[8..16] != head[16..24])
    }

    fn why_ro(&mut self) -> Result<Option<Why>, Error> {
        let a = be32(&self.h, 4);
        Ok(if a & LOCKED != 0 {
            Some(Why::UnknownFeature)
        } else if a & UNMOUNTED == 0 || a & INCONSISTENT != 0 || self.from_copy || self.journal_pending()? {
            Some(Why::Dirty)
        } else {
            None
        })
    }

    /// Tutti i gruppi di una ramificazione, anche quelli oltre i primi otto.
    pub(crate) fn runs(&mut self, id: u32, kind: u8, f: &Fork) -> Result<Runs, Error> {
        let mut runs = f.runs.clone();
        let count = |r: &Runs| r.iter().map(|x| x.1 as u64).sum::<u64>();
        if count(&runs) < f.blocks as u64 && id != 3 {
            let t = self.tree(EXTENTS)?;
            let (mut have, bs) = (count(&runs), self.bs);
            let from = have.min(u32::MAX as u64) as u32;
            let key = |k: &[u8]| (be32(k, 4), k[2], be32(k, 8));
            t.scan(&mut self.d, bs, |k| if k.len() < 12 { Ordering::Less } else { key(k).cmp(&(id, kind, from)) }, |k, v| {
                if k.len() < 12 || v.len() < 64 || be32(k, 4) != id || k[2] != kind || be32(k, 8) as u64 != have {
                    return Ok(false);
                }
                for i in 0..8 {
                    let r = (be32(v, 8 * i), be32(v, 8 * i + 4));
                    if r.1 != 0 {
                        runs.push(r);
                        have += r.1 as u64;
                    }
                }
                Ok(have < f.blocks as u64)
            })?;
        }
        if count(&runs) < f.blocks as u64 || runs.iter().any(|r| r.0 as u64 + r.1 as u64 > self.total as u64) || f.size > f.blocks as u64 * self.bs as u64 {
            return Err(Error::Corrupt);
        }
        Ok(runs)
    }

    pub(crate) fn tree(&mut self, at: usize) -> Result<Tree, Error> {
        let f = fork(&self.h, at);
        let id = match at {
            EXTENTS => 3,
            CATALOG => 4,
            _ => 8,
        };
        let runs = self.runs(id, 0, &f)?;
        Tree::open(&mut self.d, self.bs, runs, f.size)
    }

    /// Le voci di una cartella, in ordine di disco, finché `f` torna vero.
    pub(crate) fn children(&mut self, id: u32, mut f: impl FnMut(Found) -> bool) -> Result<(), Error> {
        let t = self.tree(CATALOG)?;
        let bs = self.bs;
        t.scan(&mut self.d, bs, |k| be32(k, 2).cmp(&id).then(if k[6..8] == [0, 0] { Ordering::Equal } else { Ordering::Greater }), |k, v| {
            if be32(k, 2) != id {
                return Ok(false);
            }
            Ok(match found(k, v)? {
                Some(x) => f(x),
                None => true,
            })
        })
    }

    pub(crate) fn child(&mut self, dir: u32, n: &[u16]) -> Result<Option<Found>, Error> {
        let sensitive = self.sensitive;
        let (mut exact, mut near) = (None, None);
        self.children(dir, |x| {
            if x.name == n {
                exact = Some(x);
                return false;
            }
            if near.is_none() && name::same(&x.name, n, sensitive) {
                near = Some(x);
            }
            true
        })?;
        Ok(exact.or(near))
    }

    /// La voce di un percorso; `None` per la radice.
    pub(crate) fn find(&mut self, path: &str) -> Result<Option<Found>, Error> {
        let p = parts(path)?;
        let mut cur: Option<Found> = None;
        for c in p {
            let dir = match &cur {
                None => ROOT,
                Some(f) if f.is_dir() => f.id(),
                Some(_) => return Err(Error::NotDir),
            };
            let n = name::units(c);
            if hidden(dir, &n) {
                return Err(Error::NotFound);
            }
            cur = Some(self.child(dir, &n)?.ok_or(Error::NotFound)?);
        }
        Ok(cur)
    }

    /// Un collegamento fisso porta al file vero, nella cartella nascosta.
    fn resolve(&mut self, f: Found) -> Result<Found, Error> {
        if f.is_dir() || f.data[48..56] != *b"hlnkhfs+" {
            return Ok(f);
        }
        let private: Vec<u16> = PRIVATE.encode_utf16().collect();
        let dir = self.child(ROOT, &private)?.ok_or(Error::Corrupt)?;
        let n: Vec<u16> = ["iNode", &be32(&f.data, 44).to_string()].concat().encode_utf16().collect();
        let real = self.child(dir.id(), &n)?.ok_or(Error::Corrupt)?;
        if real.is_dir() {
            return Err(Error::Corrupt);
        }
        Ok(real)
    }

    fn file(&mut self, path: &str) -> Result<Found, Error> {
        if let Some((p, f)) = &self.last {
            if p == path {
                return Ok(f.clone());
            }
        }
        let f = self.find(path)?.ok_or(Error::IsDir)?;
        if f.is_dir() {
            return Err(Error::IsDir);
        }
        let f = self.resolve(f)?;
        self.last = Some((path.into(), f.clone()));
        Ok(f)
    }

    pub(crate) fn forget(&mut self) {
        self.last = None;
    }

    pub(crate) fn next_handle(&mut self) -> u64 {
        self.handles += 1;
        self.handles
    }

    fn entry(&mut self, x: Found) -> Entry {
        let is_dir = x.is_dir();
        let name = name::text(&x.name);
        let size = if is_dir { 0 } else { self.resolve(x).map_or(0, |f| be64(&f.data, 88)) };
        Entry { name, is_dir, size }
    }

    /// Tutte le voci di catalogo (per scrivere e controllare).
    pub(crate) fn catalog(&mut self) -> Result<Vec<Rec>, Error> {
        let t = self.tree(CATALOG)?;
        let bs = self.bs;
        t.all(&mut self.d, bs)
    }

    pub(crate) fn read_fork(&mut self, id: u32, f: &Fork, off: u64, buf: &mut [u8]) -> Result<(), Error> {
        let runs = self.runs(id, 0, f)?;
        read_runs(&mut self.d, self.bs, &runs, off, buf)
    }
}

impl<D: Disk> Fs for Hfs<D> {
    fn info(&mut self) -> Result<Info, Error> {
        let mut label = String::new();
        let t = self.tree(CATALOG)?;
        let bs = self.bs;
        t.scan(&mut self.d, bs, |k| be32(k, 2).cmp(&ROOT).then(if k[6..8] == [0, 0] { Ordering::Equal } else { Ordering::Greater }), |k, v| {
            if be32(k, 2) == ROOT && v.len() >= 10 && be16(v, 0) == 3 {
                label = name::text(&units(v, 8)?);
            }
            Ok(false)
        })?;
        let free = be32(&self.h, 48).min(self.total) as u64 * bs as u64;
        Ok(Info { kind: "HFS+", label, total: self.total as u64 * bs as u64, free, read_only: self.ro })
    }

    fn list(&mut self, path: &str) -> Result<Vec<Entry>, Error> {
        self.list_page(path, 0, usize::MAX)
    }

    fn list_page(&mut self, path: &str, from: usize, max: usize) -> Result<Vec<Entry>, Error> {
        let id = match self.find(path)? {
            None => ROOT,
            Some(f) if f.is_dir() => f.id(),
            Some(_) => return Err(Error::NotDir),
        };
        let (mut skip, mut out) = (from, Vec::new());
        self.children(id, |x| {
            if out.len() >= max {
                return false;
            }
            if !hidden(id, &x.name) {
                if skip > 0 {
                    skip -= 1;
                } else {
                    out.push(x);
                }
            }
            true
        })?;
        Ok(out.into_iter().map(|x| self.entry(x)).collect())
    }

    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> Result<usize, Error> {
        let f = self.file(path)?;
        // UF_COMPRESSED: il contenuto sta altrove, compresso.
        if f.data[41] & 0x20 != 0 {
            return Err(Error::Unsupported("file compresso da macOS"));
        }
        let fk = fork(&f.data, 88);
        let n = fk.size.saturating_sub(off).min(buf.len() as u64) as usize;
        if n > 0 {
            self.read_fork(f.id(), &fk, off, &mut buf[..n])?;
        }
        Ok(n)
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), Error> {
        let h = self.create(path, true, Some(data.len() as u64))?;
        match self.append(h, data) {
            Ok(()) => self.close(h, true),
            Err(e) => {
                let _ = self.close(h, false);
                Err(e)
            }
        }
    }
    fn create(&mut self, path: &str, replace: bool, size: Option<u64>) -> Result<u64, Error> {
        self.w_create(path, replace, size)
    }
    fn append(&mut self, h: u64, data: &[u8]) -> Result<(), Error> {
        self.w_append(h, data)
    }
    fn close(&mut self, h: u64, keep: bool) -> Result<(), Error> {
        self.w_close(h, keep)
    }
    fn mkdir(&mut self, path: &str) -> Result<(), Error> {
        self.w_mkdir(path)
    }
    fn remove(&mut self, path: &str) -> Result<(), Error> {
        self.w_remove(path)
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.w_rename(from, to)
    }
}
