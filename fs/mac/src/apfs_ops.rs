//! APFS: controllo e modifiche ai file. Ogni modifica è un salvataggio nuovo (`apfs_write`).

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use haiku_vol::{Disk, Error, Report, Why};

use crate::apfs::{le16, le32, le64, Apfs};
use crate::apfs_vol::*;
use crate::apfs_write::{w16, w32, w64, Writer};
use crate::{name, parts};

/// Controlla contenitore e volumi. Non scrive mai e non ripara.
pub fn check_apfs<D: Disk>(d: &mut D) -> Result<Report, Error> {
    let mut r = Report::default();
    match load(d, &mut r) {
        Ok(_) => {}
        Err(Error::Corrupt) => r.push("Le strutture del disco sono rovinate", false),
        Err(e) => return Err(e),
    }
    Ok(r)
}

fn drec_key(dir: u64, n: &str, incompat: u64) -> Result<Vec<u8>, Error> {
    let mut k = (9u64 << 60 | dir).to_le_bytes().to_vec();
    if incompat != 0 {
        let f = name::apfs_fold(n, incompat & 1 != 0).ok_or(Error::Name)?;
        k.extend(name::apfs_hash(&f, n.len() + 1).to_le_bytes());
    } else {
        k.extend((n.len() as u16 + 1).to_le_bytes());
    }
    k.extend(n.bytes().chain([0]));
    Ok(k)
}

fn drec_val(id: u64, time: u64, kind: u16) -> Vec<u8> {
    let mut v = vec![0; 18];
    w64(&mut v, 0, id);
    w64(&mut v, 8, time);
    w16(&mut v, 16, kind);
    v
}

/// Campi in più: (tipo, segni, dato).
fn pack(fields: &[(u8, u8, Vec<u8>)]) -> Vec<u8> {
    let used: usize = fields.iter().map(|f| f.2.len().next_multiple_of(8)).sum();
    let mut o = (fields.len() as u16).to_le_bytes().to_vec();
    o.extend((used as u16).to_le_bytes());
    for (t, flags, d) in fields {
        o.extend([*t, *flags]);
        o.extend((d.len() as u16).to_le_bytes());
    }
    for (_, _, d) in fields {
        let end = o.len() + d.len().next_multiple_of(8);
        o.extend(d);
        o.resize(end, 0);
    }
    o
}

/// `data`: (byte, byte occupati) per i file con contenuto.
fn inode(id: u64, parent: u64, mode: u16, n: &[u8], time: u64, data: Option<(u64, u64)>) -> Vec<u8> {
    let mut v = vec![0; 92];
    w64(&mut v, 0, parent);
    w64(&mut v, 8, id);
    for at in [16, 24, 32, 40] {
        w64(&mut v, at, time);
    }
    if mode & 0xF000 != 0x4000 {
        w32(&mut v, 56, 1);
    }
    w16(&mut v, 80, mode);
    let mut fields = vec![(4, 2, n.to_vec())];
    if let Some((size, alloced)) = data {
        let mut s = vec![0; 40];
        w64(&mut s, 0, size);
        w64(&mut s, 8, alloced);
        w64(&mut s, 24, size);
        fields.push((8, 0x20, s));
    }
    v.extend(pack(&fields));
    v
}

fn insert(recs: &mut Recs, raw: Vec<u8>, val: Vec<u8>, hashed: bool) {
    // Le chiavi le facciamo noi: si leggono sempre.
    if let Ok(k) = key(&raw, hashed) {
        recs.insert(k, (raw, val));
    }
}

fn plain(id: u64, kind: u64) -> Vec<u8> {
    (kind << 60 | id).to_le_bytes().to_vec()
}

/// La radice e la cartella privata di un volume nuovo.
pub fn add_root(recs: &mut Recs, id: u64, n: &[u8]) {
    let s = core::str::from_utf8(&n[..n.len() - 1]).unwrap_or_default();
    insert(recs, plain(id, 3), inode(id, 1, 0x41ED, n, 0, None), true);
    if let Ok(k) = drec_key(1, s, 1) {
        insert(recs, k, drec_val(id, 0, 4), true);
    }
}

struct Pending {
    handle: u64,
    dir: u64,
    name: alloc::string::String,
    replace: bool,
    size: u64,
    /// Pezzi (blocco, quanti) e l'avanzo non ancora scritto.
    runs: Vec<(u64, u64)>,
    tail: Vec<u8>,
}

pub struct State {
    w: Writer,
    file: Option<Pending>,
    handles: u64,
}

/// Una voce di cartella.
struct Found {
    key: Key,
    id: u64,
}

impl State {
    fn incompat(&self) -> u64 {
        le64(&self.w.v.vsb, 56).unwrap_or(0)
    }

    fn time(&self) -> u64 {
        le64(&self.w.v.vsb, 256).unwrap_or(0)
    }

    fn val(&self, id: u64, kind: u8) -> Result<&Vec<u8>, Error> {
        self.w.v.recs.get(&(id, kind, 0, Vec::new())).map(|r| &r.1).ok_or(Error::Corrupt)
    }

    fn mode(&self, id: u64) -> Result<u16, Error> {
        Ok(le16(self.val(id, 3)?, 80)? as u16 & 0xF000)
    }

    /// La voce `n` di `dir`, con le regole dei nomi del volume.
    fn child(&self, dir: u64, n: &str) -> Result<Option<Found>, Error> {
        let inc = self.incompat();
        let fold = name::apfs_fold(n, inc & 1 != 0);
        let mine = fold.as_ref().map(|f| name::apfs_hash(f, n.len() + 1) >> 10);
        for (k, (_, v)) in self.w.v.recs.range((dir, 9, 0, Vec::new())..(dir, 10, 0, Vec::new())) {
            let other = k.3.split(|&c| c == 0).next().unwrap_or_default();
            let s = core::str::from_utf8(other).ok();
            let same = other == n.as_bytes() || inc != 0 && fold.is_some() && s.and_then(|s| name::apfs_fold(s, inc & 1 != 0)) == fold;
            if same {
                return Ok(Some(Found { key: k.clone(), id: le64(v, 0)? }));
            }
            // Stessa impronta con caratteri che non si conoscono: per macOS può essere lo stesso.
            if inc != 0 && mine == Some(k.2 as u32 >> 10) && s.and_then(|s| name::apfs_fold(s, false)).is_none() {
                return Err(Error::Name);
            }
        }
        Ok(None)
    }

    /// La cartella che contiene `path` e l'ultimo nome.
    fn parent<'a>(&self, path: &'a str) -> Result<(u64, &'a str), Error> {
        let mut p = parts(path)?;
        let last = p.pop().ok_or(Error::Name)?;
        let mut id = 2;
        for c in p {
            id = self.child(id, c)?.ok_or(Error::NotFound)?.id;
            if self.mode(id)? != 0x4000 {
                return Err(Error::NotDir);
            }
        }
        Ok((id, last))
    }

    /// Un nome che si può scrivere.
    fn usable(&self, n: &str) -> Result<(), Error> {
        if n.len() > 255 || n.contains(['\0', '/']) || name::apfs_fold(n, true).is_none() {
            return Err(Error::Name);
        }
        Ok(())
    }

    /// Cambia il contenuto di una cartella di `by` voci.
    fn count(&mut self, dir: u64, by: i32) -> Result<(), Error> {
        let (_, v) = self.w.v.recs.get_mut(&(dir, 3, 0, Vec::new())).ok_or(Error::Corrupt)?;
        let n = (le32(v, 56)? as i32).checked_add(by).filter(|n| *n >= 0).ok_or(Error::Corrupt)?;
        w32(v, 56, n as u32);
        Ok(())
    }

    /// Conti del volume: 184 file, 192 cartelle, 200 collegamenti, 208 altro.
    fn total(&mut self, mode: u16, by: i64) {
        let at = match mode {
            0x8000 => 184,
            0x4000 => 192,
            0xA000 => 200,
            _ => 208,
        };
        let v = le64(&self.w.v.vsb, at).unwrap_or(0).saturating_add_signed(by);
        w64(&mut self.w.v.vsb, at, v);
    }

    fn next_id(&mut self) -> Result<u64, Error> {
        let id = le64(&self.w.v.vsb, 176)?;
        w64(&mut self.w.v.vsb, 176, id + 1);
        Ok(id)
    }

    /// Blocchi da tenere da parte perché si possa ancora salvare (e cancellare).
    fn reserve(&self) -> u64 {
        self.w.v.meta.len() as u64 * 2 + 16
    }

    fn room(&self, blocks: u64) -> Result<(), Error> {
        if self.w.free() < blocks.saturating_add(self.reserve()) {
            return Err(Error::Full);
        }
        Ok(())
    }

    fn add(&mut self, dir: u64, n: &str, id: u64, mode: u16, data: Option<(u64, u64)>) -> Result<(), Error> {
        let t = self.time();
        let inc = self.incompat();
        let k = drec_key(dir, n, inc)?;
        let zname: Vec<u8> = n.bytes().chain([0]).collect();
        insert(&mut self.w.v.recs, plain(id, 3), inode(id, dir, mode, &zname, t, data), inc != 0);
        insert(&mut self.w.v.recs, k, drec_val(id, t, if mode & 0xF000 == 0x4000 { 4 } else { 8 }), inc != 0);
        self.total(mode & 0xF000, 1);
        self.count(dir, 1)
    }

    /// Toglie una voce e il suo file, dopo aver controllato che si possa.
    fn drop_file(&mut self, dir: u64, f: Found) -> Result<(), Error> {
        let inode = self.val(f.id, 3)?;
        let (mode, private, links) = (le16(inode, 80)? as u16 & 0xF000, le64(inode, 8)?, le32(inode, 56)?);
        if f.id < 16 {
            return Err(Error::Unsupported("cartella di sistema"));
        }
        if mode == 0x4000 && links != 0 {
            return Err(Error::NotEmpty);
        }
        if mode != 0x4000 && (links != 1 || private != f.id) {
            return Err(Error::Unsupported("file con più nomi o clonato"));
        }
        let (mut keys, mut runs) = (Vec::new(), Vec::new());
        for (k, (_, v)) in self.w.v.recs.range((f.id, 0, 0, Vec::new())..(f.id + 1, 0, 0, Vec::new())) {
            match k.1 {
                8 => {
                    let (len, at) = (le64(v, 0)? & ((1 << 56) - 1), le64(v, 8)?);
                    if at != 0 {
                        // Solo estensioni tutte sue.
                        if self.w.v.ext.get(&at).is_none_or(|e| e.0 & ((1 << 60) - 1) != len / BS || e.2 != 1) {
                            return Err(Error::Unsupported("file che divide i blocchi con un altro"));
                        }
                        runs.push((at, len / BS));
                    }
                }
                3 | 4 | 6 => {}
                _ => return Err(Error::Unsupported("file con più nomi")),
            }
            keys.push(k.clone());
        }
        for k in keys.iter().chain([&f.key]) {
            self.w.v.recs.remove(k);
        }
        for (at, n) in runs {
            self.w.v.ext.remove(&at);
            for i in at..at + n {
                set(&mut self.w.v.map, i, false);
            }
        }
        self.total(mode, -1);
        self.count(dir, -1)
    }

    pub(crate) fn mkdir(&mut self, path: &str) -> Result<(), Error> {
        let (dir, n) = self.parent(path)?;
        if self.child(dir, n)?.is_some() {
            return Err(Error::Exists);
        }
        self.usable(n)?;
        self.room(8)?;
        let id = self.next_id()?;
        self.add(dir, n, id, 0x41ED, None)
    }

    pub(crate) fn remove(&mut self, path: &str) -> Result<(), Error> {
        let (dir, n) = self.parent(path)?;
        let f = self.child(dir, n)?.ok_or(Error::NotFound)?;
        self.drop_file(dir, f)
    }

    pub(crate) fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let (a, an) = self.parent(from)?;
        let f = self.child(a, an)?.ok_or(Error::NotFound)?;
        let (b, bn) = self.parent(to)?;
        self.usable(bn)?;
        if let Some(t) = self.child(b, bn)? {
            if (b, t.key) != (a, f.key.clone()) {
                return Err(Error::Exists);
            }
        }
        if f.id < 16 {
            return Err(Error::Unsupported("cartella di sistema"));
        }
        // Una cartella non entra in se stessa.
        let mut up = b;
        for _ in 0..1000 {
            if up <= 2 {
                break;
            }
            if up == f.id {
                return Err(Error::Name);
            }
            up = le64(self.val(up, 3)?, 0)?;
        }
        if up > 2 {
            return Err(Error::Unsupported("cartelle troppo annidate"));
        }
        let v = self.val(f.id, 3)?.clone();
        let mut fields = xfields(&v, 92)?;
        if le32(&v, 56)? != 1 && le16(&v, 80)? & 0xF000 != 0x4000 {
            return Err(Error::Unsupported("file con più nomi"));
        }
        if self.w.v.recs.range((f.id, 5, 0, Vec::new())..(f.id, 6, 0, Vec::new())).next().is_some() {
            return Err(Error::Unsupported("file con più nomi"));
        }
        self.room(8)?;
        let inc = self.incompat();
        let k = drec_key(b, bn, inc)?;
        for x in fields.iter_mut().filter(|x| x.0 == 4) {
            x.2 = bn.bytes().chain([0]).collect();
        }
        let mut v = v[..92].to_vec();
        w64(&mut v, 0, b);
        v.extend(pack(&fields));
        let old = self.w.v.recs.remove(&f.key).ok_or(Error::Corrupt)?.1;
        insert(&mut self.w.v.recs, k, old, inc != 0);
        insert(&mut self.w.v.recs, plain(f.id, 3), v, inc != 0);
        self.count(a, -1)?;
        self.count(b, 1)
    }

    /// Controlli che valgono sia all'apertura sia alla chiusura.
    fn target(&self, dir: u64, n: &str, replace: bool) -> Result<Option<Found>, Error> {
        let f = self.child(dir, n)?;
        if let Some(f) = &f {
            match self.mode(f.id)? {
                0x4000 => return Err(Error::IsDir),
                _ if !replace => return Err(Error::Exists),
                0x8000 => {}
                _ => return Err(Error::Unsupported("non è un file normale")),
            }
        }
        Ok(f)
    }

    pub(crate) fn create(&mut self, path: &str, replace: bool, size: Option<u64>) -> Result<u64, Error> {
        if self.file.is_some() {
            return Err(Error::Busy);
        }
        let (dir, n) = self.parent(path)?;
        self.target(dir, n, replace)?;
        self.usable(n)?;
        self.room(size.unwrap_or(0).div_ceil(BS))?;
        self.handles += 1;
        self.file = Some(Pending { handle: self.handles, dir, name: n.into(), replace, size: 0, runs: Vec::new(), tail: Vec::new() });
        Ok(self.handles)
    }

    /// Scrive blocchi interi in posti liberi.
    fn blocks<D: Disk>(&mut self, d: &mut D, mut data: &[u8]) -> Result<(), Error> {
        while !data.is_empty() {
            self.room(1)?;
            let want = (data.len() as u64 / BS).min(self.w.free() - self.reserve());
            let (at, n) = self.w.take(want)?;
            let (now, rest) = data.split_at((n * BS) as usize);
            d.write(at * BS, now)?;
            for i in at..at + n {
                set(&mut self.w.pending, i, true);
            }
            let f = self.file.as_mut().ok_or(Error::NotFound)?;
            match f.runs.last_mut() {
                Some(r) if r.0 + r.1 == at => r.1 += n,
                _ => f.runs.push((at, n)),
            }
            data = rest;
        }
        Ok(())
    }

    /// Lascia il file aperto: i suoi blocchi tornano liberi.
    fn abandon(&mut self) {
        self.file = None;
        self.w.pending.fill(0);
    }

    fn finish<D: Disk>(&mut self, d: &mut D) -> Result<(), Error> {
        let f = self.file.as_mut().ok_or(Error::NotFound)?;
        let mut tail = core::mem::take(&mut f.tail);
        if !tail.is_empty() {
            tail.resize(B, 0);
            self.blocks(d, &tail)?;
        }
        let f = self.file.take().ok_or(Error::NotFound)?;
        let old = self.target(f.dir, &f.name, f.replace);
        // La cartella può essere sparita mentre si scriveva.
        let old = old.and_then(|o| if self.mode(f.dir) == Ok(0x4000) { Ok(o) } else { Err(Error::NotFound) });
        let old = match old.and_then(|o| self.room(0).map(|_| o)) {
            Ok(o) => o,
            Err(e) => {
                self.w.pending.fill(0);
                return Err(e);
            }
        };
        if let Some(old) = old {
            if let Err(e) = self.drop_file(f.dir, old) {
                self.w.pending.fill(0);
                return Err(e);
            }
        }
        self.w.pending.fill(0);
        let id = self.next_id()?;
        let hashed = self.incompat() != 0;
        let mut at = 0;
        for &(phys, n) in &f.runs {
            let mut k = plain(id, 8);
            k.extend((at * BS).to_le_bytes());
            let mut v = vec![0; 24];
            w64(&mut v, 0, n * BS);
            w64(&mut v, 8, phys);
            insert(&mut self.w.v.recs, k, v, hashed);
            self.w.v.ext.insert(phys, (1 << 60 | n, id, 1));
            for i in phys..phys + n {
                set(&mut self.w.v.map, i, true);
            }
            at += n;
        }
        if f.size > 0 {
            insert(&mut self.w.v.recs, plain(id, 6), 1u32.to_le_bytes().to_vec(), hashed);
        }
        self.add(f.dir, &f.name, id, 0x81A4, (f.size > 0).then_some((f.size, at * BS)))
    }
}

impl<D: Disk> Apfs<D> {
    /// Cosa si sa senza controllare tutto: volumi di un genere che non si scrive mai.
    pub(crate) fn read_only(&self) -> Option<Why> {
        self.refused
    }

    /// Lo stato per scrivere: solo se il controllo non trova niente e il volume è di quelli semplici.
    pub(crate) fn state(&mut self) -> Result<&mut State, Error> {
        if let Some(why) = self.refused {
            return Err(Error::ReadOnly(why));
        }
        if self.w.is_none() {
            let mut r = Report::default();
            let v = load(&mut self.d, &mut r).map_err(|e| match e {
                Error::Unsupported(_) => Error::ReadOnly(Why::UnknownFeature),
                e => e,
            })?;
            if !r.ok() {
                return Err(Error::ReadOnly(Why::Dirty));
            }
            if v.limits.is_some() {
                return Err(Error::ReadOnly(Why::UnknownFeature));
            }
            self.w = Some(Box::new(State { w: Writer::new(v), file: None, handles: 0 }));
        }
        self.w.as_deref_mut().ok_or(Error::Io)
    }

    /// Salva; se non riesce lo stato in memoria si butta e il disco resta com'era.
    fn save(&mut self) -> Result<(), Error> {
        let s = self.w.as_deref_mut().ok_or(Error::Io)?;
        let r = s.w.commit(&mut self.d);
        if r.is_err() {
            self.w = None;
        }
        let m = self.mount();
        r.and(m)
    }

    /// Una modifica: `f` rifiuta prima di toccare lo stato, se no si salva.
    pub(crate) fn change(&mut self, f: impl FnOnce(&mut State) -> Result<(), Error>) -> Result<(), Error> {
        let s = self.state()?;
        let before = (s.w.v.recs.len(), s.w.v.vsb.clone());
        match f(s) {
            Ok(()) => self.save(),
            Err(e) => {
                // Uno stato cambiato a metà non si tiene.
                if (s.w.v.recs.len(), &s.w.v.vsb) != (before.0, &before.1) {
                    self.w = None;
                }
                Err(e)
            }
        }
    }

    pub(crate) fn put(&mut self, h: u64, data: &[u8]) -> Result<(), Error> {
        let s = self.w.as_deref_mut().ok_or(Error::NotFound)?;
        let f = s.file.as_mut().filter(|f| f.handle == h).ok_or(Error::NotFound)?;
        f.size += data.len() as u64;
        let mut tail = core::mem::take(&mut f.tail);
        tail.extend_from_slice(data);
        let whole = tail.len() / B * B;
        let r = s.blocks(&mut self.d, &tail[..whole]);
        match (&r, s.file.as_mut()) {
            (Ok(()), Some(f)) => f.tail = tail.split_off(whole),
            _ => s.abandon(),
        }
        r
    }

    pub(crate) fn end(&mut self, h: u64, keep: bool) -> Result<(), Error> {
        let s = self.w.as_deref_mut().ok_or(Error::NotFound)?;
        if s.file.as_ref().is_none_or(|f| f.handle != h) {
            return Err(Error::NotFound);
        }
        if !keep {
            s.abandon();
            return Ok(());
        }
        match s.finish(&mut self.d) {
            Ok(()) => self.save(),
            Err(e) => {
                self.w = None;
                Err(e)
            }
        }
    }
}
