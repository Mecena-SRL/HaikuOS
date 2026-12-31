//! NTFS 3.x (docs/filesystems.md). Senza `$LogFile`: ogni modifica si conclude con **un solo
//! settore** che passa dal vecchio al nuovo (se manca la corrente resta uno dei due) e intanto il
//! volume è «sporco», così Windows ripassa `chkdsk`. Ciò che non si può fare così dà `Unsupported`.
#![no_std]

extern crate alloc;

mod check;
mod format;
mod write;

pub use check::{check, repair};
pub use format::format;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use haiku_vol::{Disk, Entry, Error, Fs, Info, Why};

pub(crate) type Res<T> = Result<T, Error>;
/// Estensioni (lcn, cluster); `SPARSE` = buco.
pub(crate) type Runs = Vec<(u64, u64)>;
pub(crate) const SPARSE: u64 = u64::MAX;
/// Numero di record dentro un riferimento (il resto è la sequenza).
pub(crate) const NUM: u64 = 0xFFFF_FFFF_FFFF;
pub(crate) const ROOT: u64 = 5;
/// Primo record non di sistema.
pub(crate) const FIRST_USER: u64 = 24;

pub(crate) const SI: u32 = 0x10;
pub(crate) const LIST: u32 = 0x20;
pub(crate) const NAME: u32 = 0x30;
pub(crate) const OBJECT_ID: u32 = 0x40;
pub(crate) const VOLUME_NAME: u32 = 0x60;
pub(crate) const VOLUME_INFO: u32 = 0x70;
pub(crate) const DATA: u32 = 0x80;
pub(crate) const INDEX_ROOT: u32 = 0x90;
pub(crate) const INDEX_ALLOC: u32 = 0xA0;
pub(crate) const BITMAP: u32 = 0xB0;
pub(crate) const REPARSE: u32 = 0xC0;
pub(crate) const I30: &str = "$I30";

fn le<const N: usize>(b: &[u8], o: usize) -> [u8; N] {
    b.get(o..o + N).and_then(|s| s.try_into().ok()).unwrap_or([0; N])
}
pub(crate) fn g16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(le(b, o))
}
pub(crate) fn g32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(le(b, o))
}
pub(crate) fn g64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(le(b, o))
}
pub(crate) fn put(b: &mut [u8], o: usize, v: &[u8]) {
    b[o..o + v.len()].copy_from_slice(v);
}
pub(crate) fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Toglie i byte di controllo (update sequence); falso se il blocco è scritto a metà o strano.
pub(crate) fn unprotect(r: &mut [u8]) -> bool {
    let (o, n) = (g16(r, 4) as usize, g16(r, 6) as usize);
    if n != r.len() / 512 + 1 || o + n * 2 > 510 {
        return false;
    }
    for i in 1..n {
        let p = i * 512 - 2;
        if r[p..p + 2] != r[o..o + 2] {
            return false;
        }
        r.copy_within(o + i * 2..o + i * 2 + 2, p);
    }
    true
}

/// Rimette i byte di controllo, con lo stesso numero: cambiano solo i settori davvero cambiati.
pub(crate) fn protect(r: &mut [u8]) {
    let (o, n) = (g16(r, 4) as usize, g16(r, 6) as usize);
    for i in 1..n {
        let p = i * 512 - 2;
        r.copy_within(p..p + 2, o + i * 2);
        r.copy_within(o..o + 2, p);
    }
}

/// Gli attributi di un record, lunghezze già controllate.
pub(crate) fn attrs(r: &[u8]) -> Res<Vec<&[u8]>> {
    let mut o = g16(r, 0x14) as usize;
    let mut out = Vec::new();
    while g32(r, o) != 0xFFFF_FFFF {
        let l = g32(r, o + 4) as usize;
        if l < 24 || l % 8 != 0 || o + l > r.len() {
            return Err(Error::Corrupt);
        }
        out.push(&r[o..o + l]);
        o += l;
    }
    Ok(out)
}

pub(crate) fn ty(a: &[u8]) -> u32 {
    g32(a, 0)
}
pub(crate) fn name_of(a: &[u8]) -> Vec<u16> {
    let o = g16(a, 10) as usize;
    (0..a[9] as usize).map(|i| g16(a, o + i * 2)).collect()
}
/// Valore di un attributo residente (vuoto se non lo è).
pub(crate) fn value(a: &[u8]) -> &[u8] {
    let (o, l) = (g16(a, 20) as usize, g32(a, 16) as usize);
    if a[8] != 0 {
        return &[];
    }
    a.get(o..o + l).unwrap_or(&[])
}

pub(crate) fn runs(a: &[u8]) -> Res<Runs> {
    let mut p = g16(a, 32) as usize;
    let (mut lcn, mut out) = (0i64, Vec::new());
    while p < a.len() && a[p] != 0 {
        let (ls, os) = ((a[p] & 15) as usize, (a[p] >> 4) as usize);
        p += 1;
        if ls == 0 || ls > 8 || os > 8 || p + ls + os > a.len() {
            return Err(Error::Corrupt);
        }
        let int = |s: &[u8]| s.iter().rev().fold(0u64, |v, &b| v << 8 | b as u64);
        let len = int(&a[p..p + ls]);
        p += ls;
        if os == 0 {
            out.push((SPARSE, len));
        } else {
            lcn = lcn.wrapping_add((int(&a[p..p + os]) as i64) << (64 - 8 * os) >> (64 - 8 * os));
            out.push((u64::try_from(lcn).map_err(|_| Error::Corrupt)?, len));
        }
        p += os;
    }
    Ok(out)
}

/// Un flusso (dati, indice, bitmap...) anche spezzato su più record.
pub(crate) struct Stream {
    pub res: Option<Vec<u8>>,
    pub runs: Runs,
    pub size: u64,
    pub init: u64,
    pub flags: u16,
}

pub(crate) fn stream(at: &[Vec<u8>], t: u32, name: &str) -> Res<Option<Stream>> {
    let n = utf16(name);
    let mut f: Vec<&Vec<u8>> = at.iter().filter(|a| ty(a) == t && name_of(a) == n).collect();
    f.sort_by_key(|a| if a[8] != 0 { g64(a, 16) } else { 0 });
    let Some(&a) = f.first() else { return Ok(None) };
    let flags = g16(a, 12);
    if a[8] == 0 {
        let v = value(a).to_vec();
        let size = v.len() as u64;
        return Ok(Some(Stream { res: Some(v), runs: Vec::new(), size, init: size, flags }));
    }
    let mut all = Vec::new();
    let mut vcn = 0;
    for x in &f {
        if x[8] == 0 || g64(x, 16) != vcn {
            return Err(Error::Corrupt);
        }
        for r in runs(x)? {
            vcn += r.1;
            all.push(r);
        }
    }
    Ok(Some(Stream { res: None, runs: all, size: g64(a, 48), init: g64(a, 56), flags }))
}

/// Voce di una cartella: riferimento al file e copia del suo `$FILE_NAME`.
#[derive(Clone)]
pub(crate) struct Ent {
    pub r: u64,
    pub key: Vec<u8>,
}

impl Ent {
    pub fn name(&self) -> Vec<u16> {
        (0..self.key.get(64).copied().unwrap_or(0) as usize).map(|i| g16(&self.key, 66 + i * 2)).collect()
    }
}

/// Un volume NTFS aperto.
pub struct Ntfs<D: Disk> {
    pub disk: D,
    /// Ora per ciò che si scrive (FILETIME: 100 ns dal 1601).
    pub now: u64,
    pub(crate) cs: u64,
    pub(crate) rs: usize,
    pub(crate) sectors: u64,
    pub(crate) clusters: u64,
    pub(crate) mirror: u64,
    /// Record copiati in `$MFTMirr` (4, o di più con cluster grandi).
    pub(crate) mirrored: u64,
    pub(crate) mft: Runs,
    pub(crate) records: u64,
    pub(crate) up: Vec<u16>,
    /// `$Bitmap` in memoria e dove sta.
    pub(crate) map: Vec<u8>,
    pub(crate) map_runs: Runs,
    pub(crate) ro: Option<Why>,
    /// Il record che una scrittura interrotta ha lasciato tra vecchio e nuovo: vale questo.
    pub(crate) redo: Option<(u64, Vec<u8>)>,
    label: String,
    open: Option<write::Open>,
    handles: u64,
}

impl<D: Disk> Ntfs<D> {
    pub fn open(disk: D) -> Res<Self> {
        let mut v = Self::mount(disk)?;
        v.ro = v.why()?;
        Ok(v)
    }

    pub(crate) fn mount(mut disk: D) -> Res<Self> {
        let mut b = [0u8; 512];
        disk.read(0, &mut b)?;
        if &b[3..11] == b"-FVE-FS-" {
            return Err(Error::ReadOnly(Why::Encrypted));
        }
        if &b[3..11] != b"NTFS    " {
            return Err(Error::Format);
        }
        if g16(&b, 11) != 512 {
            return Err(Error::Unsupported("settori non da 512 byte"));
        }
        let spc = if b[13] > 0x80 { 1u64 << (256 - b[13] as u32).min(20) } else { b[13] as u64 };
        let cs = spc * 512;
        let c = b[0x40] as i8;
        let rs = if c > 0 { c as u64 * cs } else { 1u64 << (-(c as i32)).min(20) };
        let sectors = g64(&b, 0x28);
        if !spc.is_power_of_two() || !(rs == 1024 || rs == 4096) || sectors == 0 || sectors >= disk.len() / 512 {
            return Err(Error::Corrupt);
        }
        let clusters = sectors / spc;
        let (mft, mirror) = (g64(&b, 0x30), g64(&b, 0x38));
        if mft >= clusters || mirror >= clusters {
            return Err(Error::Corrupt);
        }
        let mut v = Ntfs {
            disk,
            now: 0x01dc_7a9d_0000_0000,
            cs,
            rs: rs as usize,
            sectors,
            clusters,
            mirror,
            mirrored: 4,
            mft: vec![(mft, (rs * 16).div_ceil(cs))],
            records: 16,
            up: Vec::new(),
            map: Vec::new(),
            map_runs: Vec::new(),
            ro: None,
            redo: None,
            label: String::new(),
            open: None,
            handles: 0,
        };
        // Due giri: il secondo vede i pezzi di $MFT nei record di estensione.
        for _ in 0..2 {
            let a = v.file(0)?;
            let s = stream(&a, DATA, "")?.ok_or(Error::Corrupt)?;
            v.records = s.size / rs;
            v.mft = s.runs;
        }
        v.redo = v.load_redo()?;
        let size = stream(&v.file(1)?, DATA, "")?.ok_or(Error::Corrupt)?.size;
        if size > clusters.min(256) * cs {
            return Err(Error::Corrupt);
        }
        v.mirrored = (size / rs).clamp(4, v.records);
        let up = v.load(10, DATA, "")?;
        if up.len() != 0x20000 {
            return Err(Error::Corrupt);
        }
        v.up = up.chunks_exact(2).map(|c| g16(c, 0)).collect();
        v.map_runs = stream(&v.file(6)?, DATA, "")?.ok_or(Error::Corrupt)?.runs;
        v.map = v.load(6, DATA, "")?;
        if (v.map.len() as u64) < clusters.div_ceil(8) {
            return Err(Error::Corrupt);
        }
        let vol = v.file(ROOT - 2)?;
        if let Some(s) = stream(&vol, VOLUME_NAME, "")? {
            let n: Vec<u16> = s.res.unwrap_or_default().chunks_exact(2).map(|c| g16(c, 0)).collect();
            v.label = String::from_utf16_lossy(&n);
        }
        Ok(v)
    }

    /// Quanti record ha `$MFT`.
    pub fn mft_records(&self) -> u64 {
        self.records
    }

    /// Perché non si deve scrivere, se c'è un motivo.
    pub(crate) fn why(&mut self) -> Res<Option<Why>> {
        match self.lookup(ROOT, &utf16("hiberfil.sys")) {
            Ok(Some(e)) => {
                let mut h = [0u8; 4];
                let s = stream(&self.file(e.r & NUM)?, DATA, "")?.ok_or(Error::Corrupt)?;
                self.pull(&s, 0, &mut h)?;
                if !matches!(&h, [0, 0, 0, 0] | b"wake" | b"WAKE") {
                    return Ok(Some(Why::Hibernated));
                }
            }
            Ok(None) => {}
            Err(_) => return Ok(Some(Why::Dirty)),
        }
        let vol = self.file(3)?;
        let info = stream(&vol, VOLUME_INFO, "")?.and_then(|s| s.res).ok_or(Error::Corrupt)?;
        let flags = g16(&info, 10);
        if info.get(8) != Some(&3) || info[9] > 1 || flags & 0x3E != 0 {
            return Ok(Some(Why::UnknownFeature));
        }
        if flags & 1 != 0 || !self.log_clean()? || !self.mirror_ok()? {
            return Ok(Some(Why::Dirty));
        }
        Ok(None)
    }

    /// `$LogFile` senza niente da rifare (Windows spento del tutto).
    pub(crate) fn log_clean(&mut self) -> Res<bool> {
        let s = stream(&self.file(2)?, DATA, "")?.ok_or(Error::Corrupt)?;
        let mut h = [0u8; 4096];
        self.pull(&s, 0, &mut h)?;
        let area = g16(&h, 0x18) as usize;
        Ok(if &h[..4] == b"RSTR" { g16(&h, area + 14) & 2 != 0 } else { h[..8] == [0xFF; 8] })
    }

    pub(crate) fn mirror_ok(&mut self) -> Res<bool> {
        let len = self.mirrored as usize * self.rs;
        let (mut a, mut b) = (vec![0; len], vec![0; len]);
        let m = self.mft.clone();
        self.read_runs(&m, 0, &mut a)?;
        self.disk.read(self.mirror * self.cs, &mut b)?;
        Ok(a == b)
    }

    /// Il record `n` com'è sul disco, coi byte di controllo.
    pub(crate) fn raw(&mut self, n: u64) -> Res<Vec<u8>> {
        if let Some((_, r)) = self.redo.as_ref().filter(|r| r.0 == n) {
            return Ok(r.clone());
        }
        let mut r = vec![0; self.rs];
        let m = self.mft.clone();
        self.read_runs(&m, n * self.rs as u64, &mut r)?;
        Ok(r)
    }

    pub(crate) fn read_runs(&mut self, runs: &Runs, mut off: u64, buf: &mut [u8]) -> Res<()> {
        let (mut start, mut done) = (0u64, 0);
        for &(lcn, len) in runs {
            let end = len.checked_mul(self.cs).and_then(|l| l.checked_add(start)).ok_or(Error::Corrupt)?;
            if done < buf.len() && off < end {
                let k = (end - off).min((buf.len() - done) as u64) as usize;
                if lcn == SPARSE {
                    buf[done..done + k].fill(0);
                } else if lcn.checked_add(len).is_some_and(|e| e <= self.clusters) {
                    self.disk.read(lcn * self.cs + off - start, &mut buf[done..done + k])?;
                } else {
                    return Err(Error::Corrupt);
                }
                done += k;
                off += k as u64;
            }
            start = end;
        }
        if done < buf.len() {
            return Err(Error::Corrupt);
        }
        Ok(())
    }

    /// Legge da un flusso; torna i byte letti (meno di `buf` solo alla fine).
    pub(crate) fn pull(&mut self, s: &Stream, off: u64, buf: &mut [u8]) -> Res<usize> {
        if s.flags & 0x40FF != 0 {
            return Err(Error::Unsupported("file compresso o cifrato"));
        }
        let n = s.size.saturating_sub(off).min(buf.len() as u64) as usize;
        if let Some(v) = &s.res {
            buf[..n].copy_from_slice(v.get(off as usize..off as usize + n).unwrap_or(&[]));
        } else {
            let k = s.init.saturating_sub(off).min(n as u64) as usize;
            self.read_runs(&s.runs, off, &mut buf[..k])?;
            buf[k..n].fill(0);
        }
        Ok(n)
    }

    pub(crate) fn load(&mut self, n: u64, t: u32, name: &str) -> Res<Vec<u8>> {
        let s = stream(&self.file(n)?, t, name)?.ok_or(Error::Corrupt)?;
        if s.size > self.disk.len() {
            return Err(Error::Corrupt);
        }
        let mut v = vec![0; s.size as usize];
        self.pull(&s, 0, &mut v)?;
        Ok(v)
    }

    pub(crate) fn rec(&mut self, n: u64) -> Res<Vec<u8>> {
        if n >= self.records {
            return Err(Error::Corrupt);
        }
        let mut r = self.raw(n)?;
        if &r[..4] != b"FILE" || !unprotect(&mut r) {
            return Err(Error::Corrupt);
        }
        Ok(r)
    }

    /// Tutti gli attributi di un file, compresi quelli nei record di estensione.
    pub(crate) fn file(&mut self, n: u64) -> Res<Vec<Vec<u8>>> {
        let r = self.rec(n)?;
        if g16(&r, 22) & 1 == 0 {
            return Err(Error::Corrupt);
        }
        let mut out: Vec<Vec<u8>> = attrs(&r)?.iter().map(|a| a.to_vec()).collect();
        let Some(list) = stream(&out, LIST, "")? else { return Ok(out) };
        if list.size > 0x40000 {
            return Err(Error::Corrupt);
        }
        let mut l = vec![0; list.size as usize];
        self.pull(&list, 0, &mut l)?;
        let (mut p, mut seen) = (0, vec![n]);
        while p + 26 <= l.len() {
            let e = g64(&l, p + 16) & NUM;
            if !seen.contains(&e) {
                seen.push(e);
                let r = self.rec(e)?;
                if g64(&r, 32) & NUM != n || g16(&r, 22) & 1 == 0 {
                    return Err(Error::Corrupt);
                }
                out.extend(attrs(&r)?.iter().map(|a| a.to_vec()));
            }
            p += (g16(&l, p + 4) as usize).max(26);
        }
        Ok(out)
    }

    pub(crate) fn upper(&self, n: &[u16]) -> Vec<u16> {
        n.iter().map(|&c| self.up[c as usize]).collect()
    }

    /// Le voci di una cartella, in ordine.
    pub(crate) fn index(&mut self, n: u64) -> Res<Vec<Ent>> {
        let a = self.file(n)?;
        let root = stream(&a, INDEX_ROOT, I30)?.and_then(|s| s.res).ok_or(Error::NotDir)?;
        let alloc = stream(&a, INDEX_ALLOC, I30)?;
        let blk = g32(&root, 8) as usize;
        if !blk.is_power_of_two() || !(512..=65536).contains(&blk) || root.len() < 32 {
            return Err(Error::Corrupt);
        }
        let mut out = Vec::new();
        self.node(&root[16..], alloc.as_ref(), blk, &mut out, &mut Vec::new())?;
        Ok(out)
    }

    fn node(
        &mut self,
        h: &[u8],
        alloc: Option<&Stream>,
        blk: usize,
        out: &mut Vec<Ent>,
        seen: &mut Vec<u64>,
    ) -> Res<()> {
        let mut p = g32(h, 0) as usize;
        loop {
            let (len, klen, flags) = (g16(h, p + 8) as usize, g16(h, p + 10) as usize, g16(h, p + 12));
            if len < 16 || p + len > h.len() || 16 + klen > len {
                return Err(Error::Corrupt);
            }
            if flags & 1 != 0 {
                let vcn = g64(h, p + len - 8);
                let alloc = alloc.ok_or(Error::Corrupt)?;
                if seen.contains(&vcn) || seen.len() > 1 << 20 {
                    return Err(Error::Corrupt);
                }
                seen.push(vcn);
                let unit = if self.cs <= blk as u64 { self.cs } else { 512 };
                let mut b = vec![0; blk];
                self.read_runs(&alloc.runs, vcn.checked_mul(unit).ok_or(Error::Corrupt)?, &mut b)?;
                if &b[..4] != b"INDX" || !unprotect(&mut b) || g64(&b, 16) != vcn {
                    return Err(Error::Corrupt);
                }
                self.node(&b[24..], Some(alloc), blk, out, seen)?;
            }
            if flags & 2 != 0 {
                return Ok(());
            }
            if klen < 66 || klen < 66 + 2 * h[p + 16 + 64] as usize {
                return Err(Error::Corrupt);
            }
            out.push(Ent { r: g64(h, p), key: h[p + 16..p + 16 + klen].to_vec() });
            p += len;
        }
    }

    /// Il nome esatto, altrimenti il primo uguale senza badare alle maiuscole.
    pub(crate) fn lookup(&mut self, dir: u64, name: &[u16]) -> Res<Option<Ent>> {
        let mut all = self.index(dir)?;
        all.retain(|e| !(dir == ROOT && e.r & NUM == ROOT));
        let want = self.upper(name);
        let exact = all.iter().position(|e| e.name() == name);
        let i = exact.or_else(|| all.iter().position(|e| self.upper(&e.name()) == want));
        Ok(i.map(|i| all.swap_remove(i)))
    }

    /// Record della cartella che contiene l'ultimo pezzo del percorso, e il pezzo.
    pub(crate) fn parent<'p>(&mut self, path: &'p str) -> Res<(u64, &'p str)> {
        let p = path.trim_matches('/');
        let (dirs, last) = p.rsplit_once('/').unwrap_or(("", p));
        Ok((self.find(dirs)?, last))
    }

    pub(crate) fn find(&mut self, path: &str) -> Res<u64> {
        let mut n = ROOT;
        for c in path.split('/').filter(|c| !c.is_empty()) {
            if g16(&self.rec(n)?, 22) & 2 == 0 {
                return Err(Error::NotDir);
            }
            let e = self.lookup(n, &utf16(c))?.ok_or(Error::NotFound)?;
            n = e.r & NUM;
            if n < FIRST_USER {
                return Err(Error::NotFound);
            }
        }
        Ok(n)
    }
}

impl<D: Disk> Fs for Ntfs<D> {
    fn info(&mut self) -> Res<Info> {
        let used: u64 = (0..self.clusters).filter(|&c| self.map[c as usize / 8] >> (c % 8) & 1 != 0).count() as u64;
        let held: u64 = self.open.iter().flat_map(|o| &o.runs).map(|r| r.1).sum();
        Ok(Info {
            kind: "NTFS",
            label: self.label.clone(),
            total: self.clusters * self.cs,
            free: (self.clusters - used - held) * self.cs,
            read_only: self.ro,
        })
    }

    fn list(&mut self, path: &str) -> Res<Vec<Entry>> {
        let n = self.find(path)?;
        if g16(&self.rec(n)?, 22) & 2 == 0 {
            return Err(Error::NotDir);
        }
        Ok(self
            .index(n)?
            .iter()
            // Via i file di sistema e i nomi 8.3 doppioni.
            .filter(|e| e.r & NUM >= FIRST_USER && e.key[65] != 2)
            .map(|e| Entry {
                name: String::from_utf16_lossy(&e.name()),
                is_dir: g32(&e.key, 56) & 0x1000_0000 != 0,
                size: g64(&e.key, 48),
            })
            .collect())
    }

    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> Res<usize> {
        let n = self.find(path)?;
        if g16(&self.rec(n)?, 22) & 2 != 0 {
            return Err(Error::IsDir);
        }
        let a = self.file(n)?;
        if a.iter().any(|a| ty(a) == REPARSE) {
            return Err(Error::Unsupported("collegamento o file compresso da Windows"));
        }
        let s = stream(&a, DATA, "")?.ok_or(Error::Corrupt)?;
        self.pull(&s, off, buf)
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Res<()> {
        let h = self.open_file(path, true, Some(data.len() as u64))?;
        let r = self.append_file(h, data);
        let end = self.close_file(h, r.is_ok());
        r.and(end)
    }
    fn create(&mut self, path: &str, replace: bool, size: Option<u64>) -> Res<u64> {
        self.open_file(path, replace, size)
    }
    fn append(&mut self, h: u64, data: &[u8]) -> Res<()> {
        self.append_file(h, data)
    }
    fn close(&mut self, h: u64, keep: bool) -> Res<()> {
        self.close_file(h, keep)
    }
    fn mkdir(&mut self, path: &str) -> Res<()> {
        self.make_dir(path)
    }
    fn remove(&mut self, path: &str) -> Res<()> {
        self.delete(path)
    }
    fn rename(&mut self, from: &str, to: &str) -> Res<()> {
        self.move_entry(from, to)
    }
}
