//! Scrittura di FAT16, FAT32 ed exFAT. L'ordine protegge dalla corrente che manca: prima i cluster
//! nuovi (dati e catena), barriera, poi la voce di cartella in un settore solo, barriera, e per
//! ultimo si liberano i vecchi. Il peggio che resta sono cluster persi, voci doppie o a metà:
//! li toglie `repair`. Intanto il volume è segnato "sporco" e si legge soltanto.

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use haiku_vol as hv;
use hv::{Error, Why};

use crate::vol::{Root, DIR_MAX};
use crate::{dir, le16, le32, le64, Entry, Kind, Volume};

pub(crate) const EOC: u32 = 0xFFFF_FFFF;

/// Un volume aperto in scrittura. La FAT (e la mappa exFAT) stanno in memoria.
pub struct Vol<D: hv::Disk> {
    pub disk: D,
    pub(crate) v: Volume,
    pub(crate) boot: [u8; 512],
    pub(crate) fat: Vec<u32>,
    /// exFAT: mappa dei cluster occupati, e dove sta (byte di ogni suo settore).
    pub(crate) map: Vec<u8>,
    map_at: Vec<u64>,
    /// exFAT: cluster di mappa e maiuscole.
    pub(crate) system: Vec<(u32, u64)>,
    upcase: Vec<u16>,
    /// Settori di FAT e mappa cambiati in memoria.
    pub(crate) dirty_fat: BTreeSet<usize>,
    dirty_map: BTreeSet<usize>,
    pub(crate) ro: Option<Why>,
    /// Data e ora (formato DOS: data << 16 | ora) da dare a ciò che si scrive.
    pub stamp: u32,
    /// Il file in scrittura a pezzi.
    open: Option<Open>,
    /// Da dove cercare il prossimo cluster libero.
    next: u32,
    handles: u64,
}

struct Open {
    h: u64,
    path: String,
    replace: bool,
    chain: Vec<u32>,
    size: u64,
}

/// Una cartella letta: i suoi byte e, per ogni settore da 512, dove sta.
pub(crate) struct Dir {
    pub raw: Vec<u8>,
    at: Vec<u64>,
    chain: Vec<u32>,
}

impl Dir {
    /// Byte sul disco del posto `i`.
    pub fn off(&self, i: usize) -> u64 {
        self.at[i / 16] + (i % 16 * 32) as u64
    }
}

fn parts(path: &str) -> Vec<&str> {
    path.split('/').filter(|p| !p.is_empty()).collect()
}

fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
pub(crate) fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

impl<D: hv::Disk> Vol<D> {
    /// Apre il volume. Se è sporco o rovinato si legge soltanto.
    pub fn open(disk: D) -> Result<Vol<D>, Error> {
        let mut s = Vol::load(disk)?;
        let keep = (s.fat.clone(), s.map.clone());
        let (report, _) = s.scan()?;
        (s.fat, s.map) = keep;
        s.dirty_fat.clear();
        s.dirty_map.clear();
        if !report.ok() {
            s.ro = s.ro.or(Some(Why::Dirty));
        }
        Ok(s)
    }

    pub(crate) fn load(mut disk: D) -> Result<Vol<D>, Error> {
        let mut boot = [0u8; 512];
        let len = disk.len();
        if len < 512 {
            return Err(Error::Format);
        }
        disk.read(0, &mut boot)?;
        let v = Volume::parse(&boot, 0, len).map_err(|e| match e {
            crate::Error::Format => Error::Format,
            _ => Error::Corrupt,
        })?;
        let n = v.clusters as usize + 2;
        let w = if v.kind == Kind::Fat16 { 2 } else { 4 };
        if v.kind == Kind::Fat12 {
            return Err(Error::Unsupported("FAT12"));
        }
        // FAT32 con una sola copia attiva: non si tocca.
        let ro = (v.kind == Kind::Fat32 && boot[40] & 0x80 != 0).then_some(Why::UnknownFeature);
        let mut raw = Vec::new();
        raw.try_reserve_exact(n * w).map_err(|_| Error::Unsupported("volume troppo grande per la memoria"))?;
        raw.resize(n * w, 0);
        disk.read(v.fat, &mut raw)?;
        let fat = raw.chunks_exact(w).map(|c| if w == 2 { le16(c, 0) as u32 } else { le32(c, 0) }).collect();
        let mut s = Vol { disk, v, boot, fat, map: Vec::new(), map_at: Vec::new(), system: Vec::new(), upcase: Vec::new(), dirty_fat: BTreeSet::new(), dirty_map: BTreeSet::new(), ro, stamp: (46 << 9 | 1 << 5 | 1) << 16, open: None, next: 2, handles: 0 };
        if v.kind == Kind::ExFat {
            s.load_exfat()?;
        }
        Ok(s)
    }

    /// Mappa dei cluster e tabella delle maiuscole, dalla cartella principale.
    fn load_exfat(&mut self) -> Result<(), Error> {
        let root = self.dir(&self.v.root())?;
        for e in root.raw.chunks_exact(32).take_while(|e| e[0] != 0) {
            if e[0] != 0x81 && e[0] != 0x82 {
                continue;
            }
            let (first, len) = (le32(e, 20), le64(e, 24));
            if len == 0 || len > 1 << 29 {
                return Err(Error::Corrupt);
            }
            let chain = self.chain(first, false, 0)?;
            if (chain.len() as u64) * self.v.cluster < len {
                return Err(Error::Corrupt);
            }
            let at = self.sectors(&chain);
            let mut raw = vec![0u8; len as usize];
            for (b, &o) in raw.chunks_mut(512).zip(&at) {
                self.disk.read(o, b)?;
            }
            self.system.push((first, len));
            if e[0] == 0x81 {
                (self.map, self.map_at) = (raw, at);
            } else {
                let mut up: Vec<u16> = (0..=u16::MAX).collect();
                let (mut i, mut c) = (raw.chunks_exact(2).map(|c| le16(c, 0)), 0usize);
                while let (Some(x), true) = (i.next(), c < up.len()) {
                    if x == 0xFFFF {
                        c += i.next().unwrap_or(0) as usize; // tratto che resta com'è
                    } else {
                        up[c] = x;
                        c += 1;
                    }
                }
                self.upcase = up;
            }
        }
        if self.map.len() * 8 < self.v.clusters as usize || self.upcase.is_empty() {
            return Err(Error::Corrupt);
        }
        Ok(())
    }

    pub(crate) fn exfat(&self) -> bool {
        self.v.kind == Kind::ExFat
    }

    /// Marchio "cluster guasto" del formato; sopra, la fine della catena.
    pub(crate) fn bad(&self) -> u32 {
        match self.v.kind {
            Kind::Fat16 => 0xFFF7,
            Kind::Fat32 => 0x0FFF_FFF7,
            _ => 0xFFFF_FFF7,
        }
    }

    pub(crate) fn value(&self, c: u32) -> u32 {
        self.fat[c as usize] & if self.v.kind == Kind::Fat32 { 0x0FFF_FFFF } else { EOC }
    }

    /// Scrive in memoria la voce di FAT (FAT32: i 4 bit alti restano).
    pub(crate) fn set(&mut self, c: u32, x: u32) {
        let old = self.fat[c as usize];
        self.fat[c as usize] = match self.v.kind {
            Kind::Fat16 => x & 0xFFFF,
            Kind::Fat32 => old & 0xF000_0000 | x & 0x0FFF_FFFF,
            _ => x,
        };
        self.dirty_fat.insert(c as usize * if self.v.kind == Kind::Fat16 { 2 } else { 4 } / 512);
    }

    pub(crate) fn used(&self, c: u32) -> bool {
        if self.exfat() {
            self.map[(c - 2) as usize / 8] >> ((c - 2) % 8) & 1 != 0
        } else {
            self.value(c) != 0
        }
    }

    pub(crate) fn mark(&mut self, c: u32, on: bool) {
        if self.exfat() {
            let k = (c - 2) as usize;
            self.map[k / 8] = self.map[k / 8] & !(1 << (k % 8)) | (on as u8) << (k % 8);
            self.dirty_map.insert(k / 8 / 512);
        }
    }

    pub(crate) fn free_count(&self) -> u32 {
        (2..self.v.clusters + 2).filter(|&c| !self.used(c)).count() as u32
    }

    fn at(&self, c: u32) -> u64 {
        self.v.heap + (c - 2) as u64 * self.v.cluster
    }

    /// I settori da 512 di una catena.
    fn sectors(&self, chain: &[u32]) -> Vec<u64> {
        chain.iter().flat_map(|&c| (0..self.v.cluster / 512).map(move |k| self.at(c) + k * 512)).collect()
    }

    /// I cluster di un file o cartella (`size` serve solo a quelli contigui).
    pub(crate) fn chain(&self, first: u32, contiguous: bool, size: u64) -> Result<Vec<u32>, Error> {
        let end = self.v.clusters + 2;
        let mut out = Vec::new();
        if first == 0 {
            return Ok(out);
        }
        if contiguous {
            let n = size.div_ceil(self.v.cluster);
            if first < 2 || n > end as u64 || first as u64 + n > end as u64 {
                return Err(Error::Corrupt);
            }
            return Ok((first..first + n as u32).collect());
        }
        let mut c = first;
        loop {
            if c < 2 || c >= end || out.len() >= self.v.clusters as usize {
                return Err(Error::Corrupt);
            }
            out.push(c);
            c = self.value(c);
            if c > self.bad() {
                return Ok(out);
            }
        }
    }

    pub(crate) fn dir(&mut self, e: &Entry) -> Result<Dir, Error> {
        let (chain, at) = match self.v.root {
            Root::Fixed(at, len) if e.first == 0 => (Vec::new(), (0..len / 512).map(|k| at + k * 512).collect()),
            _ => {
                if e.first == 0 || e.contiguous && e.size > DIR_MAX {
                    return Err(Error::Corrupt);
                }
                let chain = self.chain(e.first, e.contiguous, e.size)?;
                if chain.len() as u64 * self.v.cluster > DIR_MAX {
                    return Err(Error::Unsupported("cartella troppo grande"));
                }
                let at = self.sectors(&chain);
                (chain, at)
            }
        };
        let mut raw = vec![0u8; at.len() * 512];
        for (b, &o) in raw.chunks_mut(512).zip(&at) {
            self.disk.read(o, b)?;
        }
        Ok(Dir { raw, at, chain })
    }

    pub(crate) fn entries(&self, d: &Dir) -> Vec<Entry> {
        if self.exfat() {
            dir::ex_entries(&d.raw)
        } else {
            dir::fat_entries(&d.raw)
        }
    }

    fn upper(&self, c: u16) -> u16 {
        match self.upcase.get(c as usize) {
            Some(&u) => u,
            None => char::from_u32(c as u32).and_then(|c| c.to_uppercase().next()).map_or(c, |u| u16::try_from(u as u32).unwrap_or(c)),
        }
    }

    pub(crate) fn fold(&self, s: &str) -> Vec<u16> {
        s.encode_utf16().map(|c| self.upper(c)).collect()
    }

    /// La voce di nome `name` (anche il nome 8.3), senza badare alle maiuscole.
    fn lookup(&mut self, d: &Dir, name: &str) -> Result<Option<Entry>, Error> {
        let want = self.fold(name);
        let exfat = self.exfat();
        let mut hit = self.entries(d).into_iter().filter(|e| {
            let k = (e.slot.0 + e.slot.1 - 1) * 32;
            self.fold(&e.name) == want || !exfat && self.fold(&dir::short(&d.raw[k..k + 11], 0)) == want
        });
        let first = hit.next();
        if hit.next().is_some() {
            return Err(Error::Unsupported("due voci con lo stesso nome"));
        }
        Ok(first)
    }

    fn find(&mut self, path: &[&str]) -> Result<Entry, Error> {
        let mut e = self.v.root();
        for p in path {
            if !e.is_dir {
                return Err(Error::NotDir);
            }
            let d = self.dir(&e)?;
            e = self.lookup(&d, p)?.ok_or(Error::NotFound)?;
        }
        Ok(e)
    }

    // ---- scrittura sul disco ----

    /// Scrive FAT (la prima copia, poi la seconda) e mappa cambiate.
    pub(crate) fn sync(&mut self) -> Result<(), Error> {
        let sectors = core::mem::take(&mut self.dirty_fat);
        let w = if self.v.kind == Kind::Fat16 { 2 } else { 4 };
        for copy in 0..self.copies() {
            for &s in &sectors {
                let a = s * 512 / w;
                let b = (a + 512 / w).min(self.fat.len());
                let bytes: Vec<u8> = self.fat[a..b].iter().flat_map(|x| x.to_le_bytes().into_iter().take(w)).collect();
                self.disk.write(self.v.fat + copy * self.fat_bytes() + (s * 512) as u64, &bytes)?;
            }
        }
        for s in core::mem::take(&mut self.dirty_map) {
            let b = &self.map[s * 512..self.map.len().min(s * 512 + 512)];
            self.disk.write(self.map_at[s], b)?;
        }
        Ok(())
    }

    pub(crate) fn copies(&self) -> u64 {
        if self.exfat() {
            1
        } else {
            self.boot[16] as u64
        }
    }

    pub(crate) fn fat_bytes(&self) -> u64 {
        let b = &self.boot;
        let n = if le16(b, 22) != 0 { le16(b, 22) as u32 } else { le32(b, 36) };
        n as u64 * le16(b, 11) as u64
    }

    /// Dove FAT32 tiene il conto dei cluster liberi (FSInfo).
    pub(crate) fn fsinfo(&mut self) -> Result<Option<(u64, [u8; 512])>, Error> {
        let (n, bps) = (le16(&self.boot, 48), le16(&self.boot, 11));
        if self.v.kind != Kind::Fat32 || n == 0 || n >= le16(&self.boot, 14) {
            return Ok(None);
        }
        let mut b = [0u8; 512];
        let at = n as u64 * bps as u64;
        self.disk.read(at, &mut b)?;
        Ok((le32(&b, 0) == 0x4161_5252 && le32(&b, 484) == 0x6141_7272).then_some((at, b)))
    }

    /// I bit "pulito" nella voce 1 della FAT (FAT16/32).
    pub(crate) fn clean_bits(&self) -> u32 {
        match self.v.kind {
            Kind::Fat16 => 0xC000,
            Kind::Fat32 => 0x0C00_0000,
            _ => 0,
        }
    }

    /// Byte del settore di avvio con il segno "sporco", e il suo bit.
    pub(crate) fn flag(&self) -> (usize, u8) {
        match self.v.kind {
            Kind::Fat16 => (37, 1),
            Kind::Fat32 => (65, 1),
            _ => (106, 2),
        }
    }

    pub(crate) fn set_dirty(&mut self, on: bool) -> Result<(), Error> {
        let (o, bit) = self.flag();
        self.boot[o] = self.boot[o] & !bit | if on { bit } else { 0 };
        if self.exfat() {
            self.boot[112] = 0xFF; // percentuale occupata: non nota
        }
        self.disk.write(0, &self.boot)?;
        let bits = self.clean_bits();
        if bits != 0 {
            let x = self.value(1);
            let keep = core::mem::take(&mut self.dirty_fat);
            self.set(1, if on { x & !(bits & (bits << 1)) } else { x | bits });
            self.sync()?;
            self.dirty_fat = keep;
        }
        self.disk.flush()
    }

    /// Chiude un'operazione: conto dei liberi e volume di nuovo pulito.
    pub(crate) fn finish(&mut self) -> Result<(), Error> {
        self.sync()?;
        self.disk.flush()?;
        if let Some((at, mut b)) = self.fsinfo()? {
            put32(&mut b, 488, self.free_count());
            put32(&mut b, 492, 0xFFFF_FFFF);
            self.disk.write(at, &b)?;
            self.disk.flush()?;
        }
        self.set_dirty(false)
    }

    /// Allunga il file aperto: cluster in più, poi i dati.
    fn extend(&mut self, o: &mut Open, data: &[u8]) -> Result<(), Error> {
        self.writable()?;
        let size = o.size + data.len() as u64;
        if !self.exfat() && size > u32::MAX as u64 {
            return Err(Error::Unsupported("file oltre 4 GB su FAT"));
        }
        let cl = self.v.cluster;
        let more = size.div_ceil(cl) - o.chain.len() as u64;
        if more > 0 {
            self.room((more - 1) * cl + 1)?;
            let got = self.alloc(more as usize)?;
            if let Some(&last) = o.chain.last() {
                self.set(last, got[0]);
            }
            o.chain.extend(got);
        }
        let mut done = 0;
        while done < data.len() {
            let pos = o.size + done as u64;
            let n = (cl - pos % cl).min((data.len() - done) as u64) as usize;
            if let Err(e) = self.disk.write(self.at(o.chain[(pos / cl) as usize]) + pos % cl, &data[done..done + n]) {
                self.ro = Some(Why::Dirty);
                return Err(e);
            }
            done += n;
        }
        o.size = size;
        Ok(())
    }

    /// Un'operazione intera; se fallisce a metà non si scrive più.
    fn change(&mut self, f: impl FnOnce(&mut Self) -> Result<(), Error>) -> Result<(), Error> {
        self.writable()?;
        let r = self.set_dirty(true).and_then(|()| f(self)).and_then(|()| self.finish());
        // Spazio e nomi si verificano prima di toccare la cartella: il volume resta coerente.
        match r {
            Err(Error::Full) => self.finish().and(r),
            Err(_) => {
                self.ro = Some(Why::Dirty);
                r
            }
            Ok(()) => r,
        }
    }

    fn writable(&self) -> Result<(), Error> {
        self.ro.map_or(Ok(()), |w| Err(Error::ReadOnly(w)))
    }

    /// Prende `n` cluster liberi e li incatena, in memoria.
    fn alloc(&mut self, n: usize) -> Result<Vec<u32>, Error> {
        let end = self.v.clusters + 2;
        let got: Vec<u32> = (self.next..end).chain(2..self.next).filter(|&c| !self.used(c) && self.value(c) != self.bad()).take(n).collect();
        if got.len() < n {
            return Err(Error::Full);
        }
        if let Some(&c) = got.last() {
            self.next = if c + 1 < end { c + 1 } else { 2 };
        }
        for (k, &c) in got.iter().enumerate() {
            self.set(c, got.get(k + 1).copied().unwrap_or(EOC));
            self.mark(c, true);
        }
        Ok(got)
    }

    fn release(&mut self, chain: &[u32]) -> Result<(), Error> {
        for &c in chain {
            self.set(c, 0);
            self.mark(c, false);
        }
        self.sync()
    }

    /// Scrive i posti `a..b` della cartella, settore per settore.
    fn put_slots(&mut self, d: &Dir, a: usize, b: usize) -> Result<(), Error> {
        let mut i = a;
        while i < b {
            let n = (16 - i % 16).min(b - i);
            self.disk.write(d.off(i), &d.raw[i * 32..(i + n) * 32])?;
            i += n;
        }
        Ok(())
    }

    /// Un cluster in più alla cartella `path`.
    fn grow(&mut self, path: &[&str]) -> Result<(), Error> {
        let mut e = self.find(path)?;
        // exFAT: la lunghezza sta nella voce della cartella, da cambiare in un settore solo.
        if self.exfat() && !path.is_empty() {
            e = self.align(path, e)?;
        }
        let d = self.dir(&e)?;
        let last = *d.chain.last().ok_or(Error::Full)?; // radice FAT16: fissa
        if (d.chain.len() as u64 + 1) * self.v.cluster > DIR_MAX {
            return Err(Error::Full);
        }
        let new = self.alloc(1)?[0];
        self.disk.write(self.at(new), &vec![0; self.v.cluster as usize])?;
        self.sync()?;
        self.disk.flush()?;
        if e.contiguous {
            for w in d.chain.windows(2) {
                self.set(w[0], w[1]);
            }
        }
        self.set(last, new);
        self.sync()?;
        self.disk.flush()?;
        if self.exfat() && !path.is_empty() {
            let size = (d.chain.len() as u64 + 1) * self.v.cluster;
            self.update(&path[..path.len() - 1], &e, e.first, size)?;
        }
        Ok(())
    }

    /// Mette il gruppo di voci `set` nella cartella `path`; torna il primo posto usato.
    fn add(&mut self, path: &[&str], mut set: Vec<u8>) -> Result<usize, Error> {
        let n = set.len() / 32;
        let exfat = self.exfat();
        let (mut d, start) = loop {
            let e = self.find(path)?;
            let d = self.dir(&e)?;
            let slots = d.raw.len() / 32;
            let free = |i: usize| if exfat { d.raw[i * 32] & 0x80 == 0 } else { matches!(d.raw[i * 32], 0 | 0xE5) };
            // exFAT: le prime due voci del gruppo nello stesso settore.
            let start = (0..slots.saturating_sub(n - 1)).find(|&s| !(exfat && s % 16 == 15) && (s..s + n).all(free));
            match start {
                Some(s) => break (d, s),
                None => self.grow(path)?,
            }
        };
        // Un posto "fine cartella" lasciato prima del gruppo lo nasconderebbe.
        let mut from = start;
        while from > 0 && d.raw[(from - 1) * 32] == 0 {
            from -= 1;
            d.raw[from * 32] = if exfat { 0x05 } else { 0xE5 };
        }
        if exfat {
            set[0] &= 0x7F; // prima spenta, accesa per ultima
        }
        d.raw[start * 32..(start + n) * 32].copy_from_slice(&set);
        self.put_slots(&d, from, start + n)?;
        if exfat {
            self.disk.flush()?;
            d.raw[start * 32] |= 0x80;
            self.put_slots(&d, start, start + n.min(16 - start % 16))?;
        }
        self.disk.flush()?;
        Ok(start)
    }

    /// Toglie una voce: prima il settore che la fa valere, poi il resto.
    fn delete(&mut self, path: &[&str], e: &Entry) -> Result<(), Error> {
        let p = self.find(path)?;
        let mut d = self.dir(&p)?;
        let (a, b) = (e.slot.0, e.slot.0 + e.slot.1);
        for i in a..b {
            d.raw[i * 32] = if self.exfat() { d.raw[i * 32] & 0x7F } else { 0xE5 };
        }
        let cut = if self.exfat() { (a / 16 * 16 + 16).min(b) } else { ((b - 1) / 16 * 16).max(a) };
        let (first, rest) = if self.exfat() { ((a, cut), (cut, b)) } else { ((cut, b), (a, cut)) };
        self.put_slots(&d, first.0, first.1)?;
        self.disk.flush()?;
        self.put_slots(&d, rest.0, rest.1)?;
        self.disk.flush()
    }

    /// Cambia cluster e lunghezza di una voce, in un settore solo.
    fn update(&mut self, path: &[&str], e: &Entry, first: u32, size: u64) -> Result<(), Error> {
        let p = self.find(path)?;
        let mut d = self.dir(&p)?;
        let (a, n) = e.slot;
        let stamp = self.stamp;
        if self.exfat() {
            let set = &mut d.raw[a * 32..(a + n) * 32];
            set[33] = 1; // con catena nella FAT
            put64(set, 40, size);
            put32(set, 52, first);
            put64(set, 56, size);
            put32(set, 12, stamp);
            let sum = dir::set_sum(set);
            put16(set, 2, sum);
            self.put_slots(&d, a, a + 2)?;
        } else {
            let k = a + n - 1;
            let s = &mut d.raw[k * 32..k * 32 + 32];
            s[11] |= 0x20; // archivio
            put16(s, 20, (first >> 16) as u16);
            put16(s, 26, first as u16);
            put32(s, 22, stamp);
            put32(s, 28, size as u32);
            self.put_slots(&d, k, k + 1)?;
        }
        self.disk.flush()
    }

    /// exFAT: un gruppo scritto da altri a cavallo di due settori si sposta, per poterlo cambiare.
    fn align(&mut self, path: &[&str], e: Entry) -> Result<Entry, Error> {
        if e.slot.0 % 16 != 15 {
            return Ok(e);
        }
        let up = &path[..path.len() - 1];
        let p = self.find(up)?;
        let d = self.dir(&p)?;
        let at = self.add(up, d.raw[e.slot.0 * 32..(e.slot.0 + e.slot.1) * 32].to_vec())?;
        self.delete(up, &e)?;
        Ok(Entry { slot: (at, e.slot.1), ..e })
    }

    /// Il gruppo di voci per `name`. `meta`: la voce 8.3 (FAT) o le voci 0x85+0xC0 (exFAT) da
    /// cui prendere attributi, date, cluster e lunghezza.
    fn build(&self, d: &Dir, name: &str, meta: &[u8]) -> Result<Vec<u8>, Error> {
        let u: Vec<u16> = name.encode_utf16().collect();
        if u.is_empty() || u.len() > 255 || name == "." || name == ".." || name.ends_with([' ', '.']) || name.chars().any(|c| c < ' ' || "\"*/:<>?\\|".contains(c)) {
            return Err(Error::Name);
        }
        if self.exfat() {
            let mut set = meta[..64].to_vec();
            let hash = self.fold(name).iter().flat_map(|c| c.to_le_bytes()).fold(0u16, |h, b| h.rotate_right(1).wrapping_add(b as u16));
            set[35] = u.len() as u8;
            put16(&mut set, 36, hash);
            for piece in u.chunks(15) {
                let mut x = [0u8; 32];
                x[0] = 0xC1;
                for (k, &c) in piece.iter().enumerate() {
                    put16(&mut x, 2 + 2 * k, c);
                }
                set.extend_from_slice(&x);
            }
            set[1] = (set.len() / 32 - 1) as u8;
            let sum = dir::set_sum(&set);
            put16(&mut set, 2, sum);
            return Ok(set);
        }
        // FAT: un nome 8.3 in maiuscole sta da solo; gli altri hanno un alias "NOME~1".
        let taken: Vec<&[u8]> = d.raw.chunks_exact(32).take_while(|e| e[0] != 0).filter(|e| e[0] != 0xE5 && e[11] != 0x0F).map(|e| &e[..11]).collect();
        let clean = |s: &str, n: usize| -> Vec<u8> { s.chars().filter(|c| !matches!(c, ' ' | '.')).take(n).map(|c| if c.is_ascii_alphanumeric() || "$%'-_@~`!(){}^#&".contains(c) { c.to_ascii_uppercase() as u8 } else { b'_' }).collect() };
        let (stem, ext) = match name.rfind('.') {
            Some(k) if k > 0 => (&name[..k], &name[k + 1..]),
            _ => (name, ""),
        };
        let mut sn = [b' '; 11];
        let (a, b) = (clean(stem, 8), clean(ext, 3));
        sn[..a.len()].copy_from_slice(&a);
        sn[8..8 + b.len()].copy_from_slice(&b);
        let mut long = dir::short(&sn, 0) != name || taken.contains(&&sn[..]);
        if long {
            long = true;
            for k in 1u32.. {
                let tail = alloc::format!("~{k}");
                let mut base = clean(stem, 8 - tail.len());
                base.extend_from_slice(tail.as_bytes());
                sn[..8].fill(b' ');
                sn[..base.len()].copy_from_slice(&base);
                if !taken.contains(&&sn[..]) {
                    break;
                }
            }
        }
        let mut set = Vec::new();
        let count = if long { u.len().div_ceil(13) } else { 0 };
        for k in (0..count).rev() {
            let mut x = [0u8; 32];
            x[0] = (k + 1) as u8 | if k + 1 == count { 0x40 } else { 0 };
            x[11] = 0x0F;
            x[13] = dir::short_sum(&sn);
            for (j, o) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30].into_iter().enumerate() {
                let i = k * 13 + j;
                put16(&mut x, o, u.get(i).copied().unwrap_or(if i == u.len() { 0 } else { 0xFFFF }));
            }
            set.extend_from_slice(&x);
        }
        let mut s = meta[..32].to_vec();
        s[..11].copy_from_slice(&sn);
        s[12] = 0;
        set.extend(s);
        Ok(set)
    }

    /// Le voci di metadati di una cosa nuova.
    fn meta(&self, is_dir: bool, first: u32, size: u64) -> Vec<u8> {
        let attr = if is_dir { 0x10 } else { 0x20 };
        if self.exfat() {
            let mut m = vec![0u8; 64];
            (m[0], m[4], m[32], m[33]) = (0x85, attr, 0xC0, 1);
            for o in [8, 12, 16] {
                put32(&mut m, o, self.stamp);
            }
            put64(&mut m, 40, size);
            put32(&mut m, 52, first);
            put64(&mut m, 56, size);
            m
        } else {
            let mut m = vec![0u8; 32];
            m[11] = attr;
            put32(&mut m, 14, self.stamp);
            put16(&mut m, 18, (self.stamp >> 16) as u16);
            put16(&mut m, 20, (first >> 16) as u16);
            put32(&mut m, 22, self.stamp);
            put16(&mut m, 26, first as u16);
            put32(&mut m, 28, if is_dir { 0 } else { size as u32 });
            m
        }
    }

    /// Cartella (percorso, nome) di un percorso; verifica che il nome sia scrivibile e la cartella ci sia.
    fn target<'a>(&mut self, path: &'a str) -> Result<(Vec<&'a str>, &'a str, Dir), Error> {
        let mut up = parts(path);
        let name = up.pop().ok_or(Error::Name)?;
        let p = self.find(&up)?;
        if !p.is_dir {
            return Err(Error::NotDir);
        }
        let d = self.dir(&p)?;
        Ok((up, name, d))
    }

    /// Posto per `bytes` più la cartella che cresce?
    fn room(&self, bytes: u64) -> Result<(), Error> {
        let need = bytes.div_ceil(self.v.cluster) + 1024u64.div_ceil(self.v.cluster);
        if need > self.free_count() as u64 {
            return Err(Error::Full);
        }
        Ok(())
    }

    /// Dà un nome alla catena nuova; se la cartella è piena i cluster tornano liberi.
    fn link(&mut self, up: &[&str], set: Vec<u8>, first: u32) -> Result<(), Error> {
        let Err(e) = self.add(up, set) else { return Ok(()) };
        if e == Error::Full {
            let chain = self.chain(first, false, 0)?;
            self.release(&chain)?;
        }
        Err(e)
    }

    fn chain_of(&self, e: &Entry) -> Result<Vec<u32>, Error> {
        self.chain(e.first, e.contiguous, e.size)
    }

    fn label(&mut self) -> Result<String, Error> {
        let d = self.dir(&self.v.root())?;
        let l = if self.exfat() { dir::ex_label(&d.raw) } else { dir::fat_label(&d.raw) };
        Ok(l.unwrap_or_default())
    }
}

impl<D: hv::Disk> hv::Fs for Vol<D> {
    fn info(&mut self) -> Result<hv::Info, Error> {
        let free = self.free_count() as u64 * self.v.cluster;
        Ok(hv::Info { kind: self.v.kind.name(), label: self.label()?, total: self.v.clusters as u64 * self.v.cluster, free, read_only: self.ro })
    }

    fn list(&mut self, path: &str) -> Result<Vec<hv::Entry>, Error> {
        let e = self.find(&parts(path))?;
        if !e.is_dir {
            return Err(Error::NotDir);
        }
        let d = self.dir(&e)?;
        Ok(self.entries(&d).into_iter().map(|e| hv::Entry { size: if e.is_dir { 0 } else { e.size }, name: e.name, is_dir: e.is_dir }).collect())
    }

    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> Result<usize, Error> {
        let e = self.find(&parts(path))?;
        if e.is_dir {
            return Err(Error::IsDir);
        }
        let n = e.size.saturating_sub(off).min(buf.len() as u64) as usize;
        buf[..n].fill(0);
        let have = e.valid.min(e.size).saturating_sub(off).min(n as u64) as usize;
        if have == 0 {
            return Ok(n);
        }
        let chain = self.chain(e.first, e.contiguous, e.valid.min(e.size))?;
        let cl = self.v.cluster;
        let mut done = 0;
        while done < have {
            let pos = off + done as u64;
            let c = *chain.get((pos / cl) as usize).ok_or(Error::Corrupt)?;
            let k = (cl - pos % cl).min((have - done) as u64) as usize;
            self.disk.read(self.at(c) + pos % cl, &mut buf[done..done + k])?;
            done += k;
        }
        Ok(n)
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), Error> {
        let h = self.create(path, true, Some(data.len() as u64))?;
        let r = self.append(h, data);
        let end = self.close(h, r.is_ok());
        r.and(end)
    }

    fn create(&mut self, path: &str, replace: bool, size: Option<u64>) -> Result<u64, Error> {
        self.writable()?;
        if self.open.is_some() {
            return Err(Error::Busy);
        }
        if !self.exfat() && size.is_some_and(|n| n > u32::MAX as u64) {
            return Err(Error::Unsupported("file oltre 4 GB su FAT"));
        }
        let (_, name, d) = self.target(path)?;
        match self.lookup(&d, name)? {
            Some(e) if e.is_dir => return Err(Error::IsDir),
            Some(_) if !replace => return Err(Error::Exists),
            Some(_) => {}
            None => drop(self.build(&d, name, &self.meta(false, 0, 0))?), // nome buono?
        }
        self.room(size.unwrap_or(0))?;
        self.set_dirty(true)?;
        self.handles += 1;
        self.open = Some(Open { h: self.handles, path: path.into(), replace, chain: Vec::new(), size: 0 });
        Ok(self.handles)
    }

    fn append(&mut self, h: u64, data: &[u8]) -> Result<(), Error> {
        let mut o = self.open.take().filter(|o| o.h == h).ok_or(Error::NotFound)?;
        let r = self.extend(&mut o, data);
        self.open = Some(o);
        r
    }

    fn close(&mut self, h: u64, keep: bool) -> Result<(), Error> {
        let o = self.open.take().filter(|o| o.h == h).ok_or(Error::NotFound)?;
        let first = o.chain.first().copied().unwrap_or(0);
        self.change(|s| {
            s.sync()?;
            s.disk.flush()?;
            if !keep {
                return s.release(&o.chain);
            }
            // Nel frattempo la cartella può essere cambiata: si rilegge.
            let found = s.target(&o.path).and_then(|(up, name, d)| Ok((s.lookup(&d, name)?, up, name, d)));
            let (old, up, name, d) = match found {
                Ok(x) if x.0.as_ref().is_none_or(|e| o.replace && !e.is_dir) => x,
                r => {
                    s.release(&o.chain)?;
                    return Err(r.err().unwrap_or(Error::Exists));
                }
            };
            let Some(mut old) = old else {
                let set = s.build(&d, name, &s.meta(false, first, o.size))?;
                return s.link(&up, set, first);
            };
            let gone = s.chain_of(&old)?;
            if s.exfat() {
                let mut full = up.clone();
                full.push(name);
                old = s.align(&full, old)?;
            }
            s.update(&up, &old, first, o.size)?;
            s.release(&gone)
        })
    }

    fn mkdir(&mut self, path: &str) -> Result<(), Error> {
        self.writable()?;
        let (up, name, d) = self.target(path)?;
        if self.lookup(&d, name)?.is_some() {
            return Err(Error::Exists);
        }
        self.build(&d, name, &self.meta(true, 0, 0))?;
        self.room(self.v.cluster)?;
        let parent = if up.is_empty() { 0 } else { self.find(&up)?.first };
        self.change(|s| {
            let c = s.alloc(1)?[0];
            let mut raw = vec![0u8; s.v.cluster as usize];
            if !s.exfat() {
                for (k, (dots, first)) in [(b".          ", c), (b"..         ", parent)].into_iter().enumerate() {
                    let mut m = s.meta(true, first, 0);
                    m[..11].copy_from_slice(dots);
                    raw[k * 32..k * 32 + 32].copy_from_slice(&m);
                }
            }
            s.disk.write(s.at(c), &raw)?;
            s.sync()?;
            s.disk.flush()?;
            let size = if s.exfat() { s.v.cluster } else { 0 };
            let set = s.build(&d, name, &s.meta(true, c, size))?;
            s.link(&up, set, c)
        })
    }

    fn remove(&mut self, path: &str) -> Result<(), Error> {
        self.writable()?;
        let (up, name, d) = self.target(path)?;
        let e = self.lookup(&d, name)?.ok_or(Error::NotFound)?;
        if e.is_dir {
            let inside = self.dir(&e)?;
            if !self.entries(&inside).is_empty() {
                return Err(Error::NotEmpty);
            }
        }
        let gone = self.chain_of(&e)?;
        self.change(|s| {
            s.delete(&up, &e)?;
            s.release(&gone)
        })
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.writable()?;
        let (up, name, d) = self.target(from)?;
        let e = self.lookup(&d, name)?.ok_or(Error::NotFound)?;
        let (to_up, to_name, to_dir) = self.target(to)?;
        // Una cartella non va dentro sé stessa.
        let mut at = Vec::new();
        for p in &to_up {
            at.push(*p);
            if e.is_dir && self.find(&at)?.first == e.first {
                return Err(Error::Name);
            }
        }
        let same_dir = self.find(&up)?.first == self.find(&to_up)?.first;
        if let Some(o) = self.lookup(&to_dir, to_name)? {
            if !same_dir || o.slot != e.slot {
                return Err(Error::Exists);
            }
            if o.name == to_name {
                return Ok(());
            }
        }
        let (a, n) = e.slot;
        let meta = if self.exfat() { d.raw[a * 32..a * 32 + 64].to_vec() } else { d.raw[(a + n - 1) * 32..(a + n) * 32].to_vec() };
        let set = self.build(&to_dir, to_name, &meta)?;
        let parent = if to_up.is_empty() { 0 } else { self.find(&to_up)?.first };
        self.change(|s| {
            s.add(&to_up, set)?;
            // La cartella di partenza si rilegge: aggiungendo può essere cambiata la sua voce.
            s.delete(&up, &e)?;
            if e.is_dir && !s.exfat() && !same_dir {
                let mut sub = s.dir(&e)?;
                put16(&mut sub.raw, 32 + 20, (parent >> 16) as u16);
                put16(&mut sub.raw, 32 + 26, parent as u16);
                s.put_slots(&sub, 1, 2)?;
                s.disk.flush()?;
            }
            Ok(())
        })
    }
}
