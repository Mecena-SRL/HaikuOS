//! XFS v5 (con checksum). Tutto big-endian, tranne i CRC.

mod format;
pub use format::format;

use crate::{be, bytes, crc32c, le, load, parts, Over, R};
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_vol::{Disk, Entry, Error, Fs, Info, Report, Why};

/// ftype, spinodes, meta_uuid, bigtime, nrext64, exchrange, parent.
const INCOMPAT_KNOWN: u64 = 0xEF;
const NEEDSREPAIR: u64 = 0x10;
/// I dati delle cartelle stanno sotto i 32 GiB; sopra ci sono gli indici.
const DIR_LEAF: u64 = 32 << 30;

fn sum(b: &[u8], at: usize) -> u32 {
    !crc32c(crc32c(crc32c(!0, &b[..at]), &[0; 4]), &b[at + 4..])
}
fn sum_ok(b: &[u8], at: usize) -> bool {
    b.len() >= at + 4 && le(b, at, 4) as u32 == sum(b, at)
}
/// Rimette il checksum (little-endian) in `at`.
fn seal(b: &mut [u8], at: usize) {
    let c = sum(b, at).to_le_bytes();
    b[at..at + 4].copy_from_slice(&c);
}
/// Scrive `v` big-endian in `n` byte.
fn put(b: &mut [u8], o: usize, n: usize, v: u64) {
    b[o..o + n].copy_from_slice(&v.to_be_bytes()[8 - n..]);
}

struct Sb {
    bs: u64,
    sect: u64,
    blocks: u64,
    agblocks: u64,
    agcount: u64,
    isize: u64,
    agblklog: u32,
    inopblog: u32,
    dirblk: u64,
    root: u64,
    logstart: u64,
    logblocks: u64,
    free: u64,
    ro_compat: u64,
    incompat: u64,
    label: String,
}

fn superblock<D: Disk>(d: &mut D) -> R<Sb> {
    if d.len() < 4096 {
        return Err(Error::Format);
    }
    let head = load(d, 0, 512)?;
    if bytes(&head, 0, 4) != b"XFSB" {
        return Err(Error::Format);
    }
    if be(&head, 100, 2) & 0xF != 5 {
        return Err(Error::Unsupported("xfs: versione 4, senza checksum"));
    }
    let (bs, sect, isize) = (be(&head, 4, 4), be(&head, 102, 2), be(&head, 104, 2));
    if !bs.is_power_of_two() || !(512..=65536).contains(&bs) || !sect.is_power_of_two() || !(512..=32768).contains(&sect) || !isize.is_power_of_two() || !(512..=2048).contains(&isize) || isize > bs {
        return Err(Error::Corrupt);
    }
    let b = load(d, 0, sect as usize)?;
    if !sum_ok(&b, 224) {
        return Err(Error::Corrupt);
    }
    let incompat = be(&b, 216, 4);
    if incompat & !(INCOMPAT_KNOWN | NEEDSREPAIR) != 0 || incompat & 1 == 0 {
        return Err(Error::Unsupported("xfs: funzioni non gestite (metadir…)"));
    }
    let (blocks, agblocks, agcount) = (be(&b, 8, 8), be(&b, 84, 4), be(&b, 88, 4));
    let (agblklog, inopblog, dirlog) = (b[124] as u32, b[123] as u32, b[192] as u32);
    if agblocks == 0 || agcount == 0 || agblklog > 31 || agblocks > 1 << agblklog || inopblog > 7 || 1 << inopblog != bs / isize || dirlog > 7 || bs << dirlog > 65536 {
        return Err(Error::Corrupt);
    }
    if blocks.checked_mul(bs).is_none_or(|n| n > d.len()) || blocks > agblocks * agcount {
        return Err(Error::Corrupt);
    }
    let label = bytes(&b, 108, 12).split(|&c| c == 0).next().unwrap_or(&[]);
    Ok(Sb {
        bs,
        sect,
        blocks,
        agblocks,
        agcount,
        isize,
        agblklog,
        inopblog,
        dirblk: 1 << dirlog,
        root: be(&b, 56, 8),
        logstart: be(&b, 48, 8),
        logblocks: be(&b, 96, 4),
        free: be(&b, 144, 8),
        ro_compat: be(&b, 212, 4),
        incompat,
        label: String::from_utf8_lossy(label).to_string(),
    })
}

/// Un tratto di file, in blocchi.
#[derive(Clone, Copy)]
struct Run {
    at: u64,
    fsb: u64,
    len: u64,
    unwritten: bool,
}

fn record(b: &[u8]) -> Run {
    let x = (be(b, 0, 8) as u128) << 64 | be(b, 8, 8) as u128;
    Run { at: (x >> 73) as u64 & ((1 << 54) - 1), fsb: (x >> 21) as u64 & ((1 << 52) - 1), len: x as u64 & 0x1F_FFFF, unwritten: x >> 127 != 0 }
}

struct Inode {
    ino: u64,
    b: Vec<u8>,
}

impl Inode {
    fn mode(&self) -> u64 {
        be(&self.b, 2, 2) & 0xF000
    }
    fn size(&self) -> u64 {
        be(&self.b, 56, 8)
    }
    fn format(&self) -> u8 {
        self.b[5]
    }
    /// La parte dei dati, dopo l'intestazione.
    fn fork(&self) -> &[u8] {
        let max = self.b.len() - 176;
        let n = match self.b[82] as usize * 8 {
            0 => max,
            n => n.min(max),
        };
        &self.b[176..176 + n]
    }
}

struct Vol<D: Disk> {
    disk: D,
    sb: Sb,
}

impl<D: Disk> Vol<D> {
    /// Blocco assoluto (numerato ag per ag) → byte, per `n` blocchi nello stesso ag.
    fn at(&self, agno: u64, agbno: u64, n: u64) -> R<u64> {
        let linear = agno.checked_mul(self.sb.agblocks).and_then(|x| x.checked_add(agbno));
        match linear {
            Some(l) if agno < self.sb.agcount && agbno.saturating_add(n) <= self.sb.agblocks && l.saturating_add(n) <= self.sb.blocks => Ok(l * self.sb.bs),
            _ => Err(Error::Corrupt),
        }
    }
    fn fsb(&self, fsb: u64, n: u64) -> R<u64> {
        self.at(fsb >> self.sb.agblklog, fsb & ((1 << self.sb.agblklog) - 1), n)
    }

    fn inode_at(&self, ino: u64) -> R<u64> {
        let bits = self.sb.agblklog + self.sb.inopblog;
        let agbno = (ino >> self.sb.inopblog) & ((1 << self.sb.agblklog) - 1);
        let slot = ino & ((1 << self.sb.inopblog) - 1);
        Ok(self.at(ino >> bits, agbno, 1)? + slot * self.sb.isize)
    }

    fn inode(&mut self, ino: u64) -> R<Inode> {
        let at = self.inode_at(ino)?;
        let b = load(&mut self.disk, at, self.sb.isize as usize)?;
        if bytes(&b, 0, 2) != b"IN" || b[4] != 3 || !sum_ok(&b, 100) || be(&b, 152, 8) != ino {
            return Err(Error::Corrupt);
        }
        Ok(Inode { ino, b })
    }

    /// Tutti i tratti di un file, in ordine.
    fn runs(&mut self, i: &Inode) -> R<Vec<Run>> {
        let fork = i.fork();
        let mut out = Vec::new();
        match i.format() {
            2 => {
                let n = if be(&i.b, 120, 8) & 0x10 != 0 { be(&i.b, 24, 8) } else { be(&i.b, 76, 4) };
                if n > fork.len() as u64 / 16 {
                    return Err(Error::Corrupt);
                }
                out.extend((0..n as usize).map(|k| record(&fork[k * 16..])));
            }
            3 => {
                let (level, n) = (be(fork, 0, 2), be(fork, 2, 2) as usize);
                let max = fork.len().saturating_sub(4) / 16;
                if level == 0 || level > 10 || n > max {
                    return Err(Error::Corrupt);
                }
                let mut seen = BTreeSet::new();
                for k in 0..n {
                    self.bmbt(be(fork, 4 + max * 8 + k * 8, 8), level - 1, i.ino, &mut seen, &mut out)?;
                }
            }
            _ => return Err(Error::Corrupt),
        }
        // In ordine e senza sovrapposizioni.
        if out.windows(2).any(|w| w[0].at.saturating_add(w[0].len) > w[1].at) {
            return Err(Error::Corrupt);
        }
        Ok(out)
    }

    fn bmbt(&mut self, fsb: u64, level: u64, ino: u64, seen: &mut BTreeSet<u64>, out: &mut Vec<Run>) -> R<()> {
        if !seen.insert(fsb) {
            return Err(Error::Corrupt);
        }
        let at = self.fsb(fsb, 1)?;
        let b = load(&mut self.disk, at, self.sb.bs as usize)?;
        let (n, max) = (be(&b, 6, 2) as usize, (b.len() - 72) / 16);
        if bytes(&b, 0, 4) != b"BMA3" || !sum_ok(&b, 64) || be(&b, 4, 2) != level || be(&b, 56, 8) != ino || n > max {
            return Err(Error::Corrupt);
        }
        for k in 0..n {
            if level == 0 {
                out.push(record(&b[72 + k * 16..]));
            } else {
                self.bmbt(be(&b, 72 + max * 8 + k * 8, 8), level - 1, ino, seen, out)?;
            }
        }
        Ok(())
    }

    /// I blocchi di cartella (lunghi `dirblk` blocchi): (blocco logico, contenuto).
    fn dir_blocks(&mut self, i: &Inode, below: u64, f: &mut dyn FnMut(u64, &[u8])) -> R<()> {
        let runs = self.runs(i)?;
        let (bs, unit) = (self.sb.bs, self.sb.dirblk);
        let (mut block, mut got, mut total) = (Vec::new(), 0, 0u64);
        for r in runs {
            for k in 0..r.len {
                let l = r.at + k;
                if l >= below / bs {
                    break;
                }
                total += 1;
                if total > self.sb.blocks {
                    return Err(Error::Corrupt);
                }
                if l % unit == 0 {
                    block.clear();
                    got = 0;
                }
                if l % unit != got {
                    return Err(Error::Corrupt);
                }
                let at = self.fsb(r.fsb.saturating_add(k), 1)?;
                block.extend(load(&mut self.disk, at, bs as usize)?);
                got += 1;
                if got == unit {
                    f(l + 1 - unit, &block);
                }
            }
        }
        Ok(())
    }

    /// Le voci di una cartella (senza `.` e `..`): (inode, nome).
    fn entries(&mut self, i: &Inode) -> R<Vec<(u64, Vec<u8>)>> {
        if i.mode() != 0x4000 {
            return Err(Error::NotDir);
        }
        let mut out = Vec::new();
        if i.format() == 1 {
            let f = bytes(i.fork(), 0, i.size().min(i.fork().len() as u64) as usize);
            let (count, wide) = (be(f, 0, 1), if be(f, 1, 1) != 0 { 8 } else { 4 });
            let mut p = 2 + wide;
            for _ in 0..count {
                let n = be(f, p, 1) as usize;
                let end = p + 3 + n + 1 + wide;
                if n == 0 || end > f.len() {
                    return Err(Error::Corrupt);
                }
                out.push((be(f, end - wide, wide), f[p + 3..p + 3 + n].to_vec()));
                p = end;
            }
            return Ok(out);
        }
        let mut bad = false;
        self.dir_blocks(i, DIR_LEAF, &mut |_, b| {
            let single = bytes(b, 0, 4) == b"XDB3";
            if !(single || bytes(b, 0, 4) == b"XDD3") || !sum_ok(b, 4) || be(b, 40, 8) != i.ino {
                bad = true;
                return;
            }
            // Il blocco unico ha in coda l'indice: (conteggio, scaduti) e 8 byte a voce.
            let mut end = b.len();
            if single {
                end = end.saturating_sub(8 + 8 * be(b, b.len() - 8, 4) as usize);
            }
            let mut p = 64;
            while p + 8 <= end {
                if be(b, p, 2) == 0xFFFF {
                    let n = be(b, p + 2, 2) as usize;
                    if n == 0 || n % 8 != 0 {
                        bad = true;
                        return;
                    }
                    p += n;
                    continue;
                }
                let n = be(b, p + 8, 1) as usize;
                let name = bytes(b, p + 9, n);
                if name.is_empty() {
                    bad = true;
                    return;
                }
                if name != b"." && name != b".." {
                    out.push((be(b, p, 8), name.to_vec()));
                }
                p += (n + 12 + 7) & !7; // inumber, len, nome, ftype, tag
            }
        })?;
        if bad {
            return Err(Error::Corrupt);
        }
        Ok(out)
    }

    /// Il registro finisce con un record di smontaggio?
    fn log_clean(&mut self) -> R<bool> {
        const HEAD: u64 = 0xFEED_BABE;
        if self.sb.logstart == 0 {
            return Ok(false); // registro su un altro dispositivo: non si sa
        }
        let start = self.fsb(self.sb.logstart, self.sb.logblocks)?;
        let n = self.sb.logblocks * self.sb.bs / 512;
        if n < 2 {
            return Err(Error::Corrupt);
        }
        let disk = &mut self.disk;
        let mut block = |i: u64| load(disk, start + (i % n) * 512, 512);
        let cycle = |b: &[u8]| be(b, if be(b, 0, 4) == HEAD { 4 } else { 0 }, 4);
        let first = cycle(&block(0)?);
        let mut head = n;
        if cycle(&block(n - 1)?) != first {
            let (mut lo, mut hi) = (0, n - 1);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if cycle(&block(mid)?) == first {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            head = hi;
        }
        // Indietro fino all'ultima intestazione (un record è al più 256 KiB).
        for back in 1..=n.min(1024) {
            let at = head + n - back;
            let h = block(at)?;
            if be(&h, 0, 4) != HEAD {
                continue;
            }
            let size = be(&h, 320, 4);
            let headers = if be(&h, 8, 4) & 2 != 0 { size.div_ceil(32768).clamp(1, 8) } else { 1 };
            if be(&h, 40, 4) != 1 || headers + be(&h, 12, 4).div_ceil(512) != back {
                return Ok(false);
            }
            return Ok(block(at + headers)?[9] & 0x20 != 0);
        }
        Ok(false)
    }
}

/// Un volume XFS aperto, in sola lettura.
pub struct Xfs<D: Disk> {
    v: Vol<D>,
    ro: Why,
    /// Tratti dell'ultimo file letto (il volume non cambia).
    last: Option<(u64, Vec<Run>)>,
}

impl<D: Disk> Xfs<D> {
    pub fn open(mut disk: D) -> R<Self> {
        let sb = superblock(&mut disk)?;
        let mut v = Vol { disk, sb };
        let clean = v.sb.incompat & NEEDSREPAIR == 0 && v.log_clean()?;
        let ro = if clean { Why::NotYet } else { Why::Dirty };
        Ok(Xfs { v, ro, last: None })
    }

    fn walk(&mut self, path: &str) -> R<Inode> {
        let mut i = self.v.inode(self.v.sb.root)?;
        for p in parts(path) {
            let found = self.v.entries(&i)?.into_iter().find(|e| e.1 == p.as_bytes());
            i = self.v.inode(found.ok_or(Error::NotFound)?.0)?;
        }
        Ok(i)
    }
}

impl<D: Disk> Fs for Xfs<D> {
    fn info(&mut self) -> R<Info> {
        let s = &self.v.sb;
        Ok(Info { kind: "XFS", label: s.label.clone(), total: s.blocks * s.bs, free: s.free.min(s.blocks) * s.bs, read_only: Some(self.ro) })
    }

    fn list(&mut self, path: &str) -> R<Vec<Entry>> {
        let dir = self.walk(path)?;
        let mut out = Vec::new();
        for (ino, name) in self.v.entries(&dir)? {
            let i = self.v.inode(ino)?;
            let is_dir = i.mode() == 0x4000;
            out.push(Entry { name: String::from_utf8_lossy(&name).to_string(), is_dir, size: if is_dir { 0 } else { i.size() } });
        }
        Ok(out)
    }

    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> R<usize> {
        let i = self.walk(path)?;
        match i.mode() {
            0x8000 => {}
            0x4000 => return Err(Error::IsDir),
            _ => return Err(Error::Unsupported("xfs: collegamento o file speciale")),
        }
        if be(&i.b, 90, 2) & 1 != 0 {
            return Err(Error::Unsupported("xfs: file sul dispositivo realtime"));
        }
        let n = i.size().saturating_sub(off).min(buf.len() as u64);
        let buf = &mut buf[..n as usize];
        buf.fill(0); // i buchi
        if n == 0 {
            return Ok(0);
        }
        if self.last.as_ref().is_none_or(|l| l.0 != i.ino) {
            self.last = Some((i.ino, self.v.runs(&i)?));
        }
        let (bs, end) = (self.v.sb.bs, off + n);
        let runs = &self.last.as_ref().ok_or(Error::Corrupt)?.1;
        let skip = runs.partition_point(|r| r.at.saturating_add(r.len).saturating_mul(bs) <= off);
        for r in &runs[skip..] {
            let at = r.at.saturating_mul(bs);
            if at >= end {
                break;
            }
            let (from, to) = (at.max(off), at.saturating_add(r.len * bs).min(end));
            if from >= to || r.unwritten {
                continue;
            }
            let p = self.v.fsb(r.fsb, r.len)? + (from - at);
            self.v.disk.read(p, &mut buf[(from - off) as usize..(to - off) as usize])?;
        }
        Ok(n as usize)
    }
}

/// Visita un albero di un ag (spazio libero, inode…), verificando ogni blocco.
/// `key` = byte di chiave per figlio; `leaf` riceve le foglie.
#[allow(clippy::too_many_arguments)]
fn ag_tree<D: Disk>(v: &mut Vol<D>, agno: u64, agbno: u64, levels: u64, magic: &[u8], key: usize, seen: &mut BTreeSet<u64>, leaf: &mut dyn FnMut(&[u8], usize)) -> R<()> {
    if levels == 0 || levels > 16 || !seen.insert(agbno) {
        return Err(Error::Corrupt);
    }
    let at = v.at(agno, agbno, 1)?;
    let b = load(&mut v.disk, at, v.sb.bs as usize)?;
    let n = be(&b, 6, 2) as usize;
    if bytes(&b, 0, 4) != magic || !sum_ok(&b, 52) || be(&b, 4, 2) != levels - 1 {
        return Err(Error::Corrupt);
    }
    if levels == 1 {
        leaf(&b, n);
        return Ok(());
    }
    let max = (b.len() - 56) / (key + 4);
    if n > max {
        return Err(Error::Corrupt);
    }
    for k in 0..n {
        ag_tree(v, agno, be(&b, 56 + max * key + k * 4, 4), levels - 1, magic, key, seen, leaf)?;
    }
    Ok(())
}

/// L'uuid che portano le intestazioni (quello dei metadati, se diverso).
fn meta_uuid(sb: &[u8]) -> &[u8] {
    bytes(sb, if be(sb, 216, 4) & 4 != 0 { 248 } else { 32 }, 16)
}

/// Il superblocco principale rifatto dalle copie. `None` se le prove non bastano: servono le
/// intestazioni del primo gruppo intatte (un'altra formattazione le avrebbe coperte), la copia del
/// secondo gruppo, nessuna copia in disaccordo sulla geometria e la cartella radice scritta.
fn rebuilt<D: Disk>(d: &mut D) -> R<Option<Vec<u8>>> {
    let mut found = None;
    for sect in [512u64, 1024, 2048, 4096] {
        if 3 * sect > d.len() {
            break;
        }
        let (agf, agi) = (load(d, sect, sect as usize)?, load(d, 2 * sect, sect as usize)?);
        if bytes(&agf, 0, 4) == b"XAGF" && sum_ok(&agf, 216) && be(&agf, 8, 4) == 0 && bytes(&agi, 0, 4) == b"XAGI" && sum_ok(&agi, 312) && agf[64..80] == agi[296..312] {
            found = Some((sect, agf));
            break;
        }
    }
    let Some((sect, agf)) = found else { return Ok(None) };
    let agblocks = be(&agf, 12, 4);
    // La copia valida del gruppo `n`, se c'è.
    let copy = |d: &mut D, n: u64, bs: u64| -> R<Option<Vec<u8>>> {
        let Some(at) = n.checked_mul(agblocks * bs).filter(|a| a + sect <= d.len()) else { return Ok(None) };
        let b = load(d, at, sect as usize)?;
        let ok = bytes(&b, 0, 4) == b"XFSB" && sum_ok(&b, 224) && be(&b, 100, 2) & 0xF == 5 && be(&b, 102, 2) == sect && be(&b, 4, 4) == bs && be(&b, 84, 4) == agblocks && meta_uuid(&b) == &agf[64..80];
        Ok(ok.then_some(b))
    };
    let mut first = None;
    for bs in (9..=16).map(|x| 1u64 << x) {
        if let Some(b) = copy(d, 1, bs)? {
            first = Some((bs, b));
            break;
        }
    }
    let Some((bs, mut sb)) = first else { return Ok(None) };
    let agcount = be(&sb, 88, 4);
    let null = u64::MAX;
    let mut root = null;
    for n in 1..agcount.min(d.len() / (agblocks * bs).max(1) + 1) {
        let Some(c) = copy(d, n, bs)? else { continue };
        // Geometria e funzioni: tutto tranne conti, nome e campi che mkfs lascia vuoti.
        if [(0, 56), (80, 106), (120, 126), (180, 194), (200, 224), (248, 264)].iter().any(|&(a, b)| c[a..b] != sb[a..b]) {
            return Ok(None);
        }
        let r = be(&c, 56, 8);
        if r != null {
            if root != null && root != r {
                return Ok(None);
            }
            root = r;
        }
    }
    if root >= null - 2 {
        return Ok(None);
    }
    put(&mut sb, 56, 8, root);
    // Gli inode di servizio stanno subito dopo la radice.
    for (o, ino) in [(64, root + 1), (72, root + 2)] {
        if be(&sb, o, 8) == null {
            put(&mut sb, o, 8, ino);
        }
    }
    sb[126] = 0; // «in costruzione»
    seal(&mut sb, 224);
    Ok(Some(sb))
}

/// Controlla superblocchi, intestazioni e alberi di ogni ag, i conteggi, ogni inode, le mappe dei
/// file e i blocchi delle cartelle. Non scrive. I dati e gli attributi estesi non si controllano.
pub fn check<D: Disk>(disk: &mut D) -> R<Report> {
    run(disk, false)
}

/// Ripara solo ciò che si ricava per certo: superblocco principale e copie, conteggi. Se resta un
/// solo guasto che non sa trattare non scrive niente. Non è `xfs_repair`: alberi, inode, cartelle
/// e registro guasti restano a lui.
pub fn repair<D: Disk>(disk: &mut D) -> R<Report> {
    run(disk, true)
}

fn run<D: Disk>(disk: &mut D, fix: bool) -> R<Report> {
    let mut rep = Report::default();
    let mut over = Over::new(disk);
    let sb = match superblock(&mut over) {
        Ok(sb) => sb,
        Err(e @ (Error::Format | Error::Corrupt)) => {
            let Some(new) = rebuilt(&mut over)? else { return Err(e) };
            over.patches.push((0, new));
            rep.push("Superblocco principale guasto: si rifà dalle copie.", true);
            superblock(&mut over)?
        }
        Err(e) => return Err(e),
    };
    let patches = analyze(Vol { disk: &mut over, sb }, &mut rep)?;
    over.patches.extend(patches);
    if fix && !rep.ok() && rep.problems.iter().all(|p| p.fixable) {
        over.apply()?;
    }
    Ok(rep)
}

/// Le foglie di un albero di spazio libero: (inizio, lunghezza).
fn extents<D: Disk>(v: &mut Vol<D>, agno: u64, root: u64, levels: u64, magic: &[u8], seen: &mut BTreeSet<u64>) -> R<Vec<(u64, u64)>> {
    let mut out = Vec::new();
    ag_tree(v, agno, root, levels, magic, 8, seen, &mut |b, n| {
        out.extend((0..n.min((b.len() - 56) / 8)).map(|k| (be(b, 56 + k * 8, 4), be(b, 60 + k * 8, 4))));
    })?;
    out.sort_unstable();
    Ok(out)
}

/// I record di un albero degli inode.
fn chunks<D: Disk>(v: &mut Vol<D>, agno: u64, root: u64, levels: u64, magic: &[u8]) -> R<Vec<[u8; 16]>> {
    let mut out: Vec<[u8; 16]> = Vec::new();
    ag_tree(v, agno, root, levels, magic, 4, &mut BTreeSet::new(), &mut |b, n| {
        out.extend(b[56..].chunks_exact(16).take(n).filter_map(|r| <[u8; 16]>::try_from(r).ok()));
    })?;
    out.sort_unstable();
    Ok(out)
}

/// Cerca i guasti; torna le correzioni per quelli riparabili.
fn analyze<D: Disk>(mut v: Vol<D>, rep: &mut Report) -> R<Vec<(u64, Vec<u8>)>> {
    let mut patches = Vec::new();
    if v.sb.incompat & NEEDSREPAIR != 0 {
        rep.push("Il volume è segnato «da riparare»: usa xfs_repair da Linux.", false);
    }
    // Col registro aperto i conteggi sul disco sono vecchi per forza: non si toccano.
    let clean = match v.log_clean() {
        Ok(true) => true,
        Err(Error::Io) => return Err(Error::Io),
        _ => {
            rep.push("Il registro non è chiuso: monta e smonta il volume da Linux.", false);
            false
        }
    };
    let sect = v.sb.sect;
    let primary = load(&mut v.disk, 0, sect as usize)?;
    // Totali per il superblocco: inode, inode liberi, blocchi liberi.
    let mut totals = [0u64; 3];
    for agno in 0..v.sb.agcount {
        let Ok(base) = v.at(agno, 0, 1) else {
            rep.push("La geometria dei gruppi non torna.", false);
            break;
        };
        // Intestazioni: superblocco, spazio libero, inode, riserva.
        let mut heads = Vec::new();
        let mut copy_bad = false;
        for (i, (magic, crc, what)) in [(b"XFSB", 224, "superblocco"), (b"XAGF", 216, "spazio libero"), (b"XAGI", 312, "indice degli inode"), (b"XAFL", 32, "riserva")].into_iter().enumerate() {
            let b = load(&mut v.disk, base + i as u64 * sect, sect as usize)?;
            if bytes(&b, 0, 4) == magic && sum_ok(&b, crc) && (i != 0 || meta_uuid(&b) == meta_uuid(&primary)) {
                heads.push(b);
            } else {
                if i == 0 {
                    copy_bad = true;
                } else {
                    rep.push(format!("Gruppo {agno}: {what} guasto."), false);
                }
                heads.push(Vec::new());
            }
        }
        let (agf, agi) = (&heads[1], &heads[2]);
        if copy_bad {
            // Si riscrive solo se il gruppo è davvero lì.
            let there = !agf.is_empty() && be(agf, 8, 4) == agno && bytes(agf, 64, 16) == meta_uuid(&primary);
            rep.push(format!("Gruppo {agno}: copia del superblocco guasta."), there && agno != 0);
            if there && agno != 0 {
                let mut c = primary.clone();
                seal(&mut c, 224);
                patches.push((base, c));
            }
        }
        let before = rep.problems.len();
        // Spazio libero: i due alberi devono dire la stessa cosa, poi i conti si ricavano.
        let mut blocks = BTreeSet::new();
        let mut btreeblks = 0;
        let mut free = Vec::new();
        if !agf.is_empty() {
            let mut trees = Vec::new();
            for (at, lev, magic) in [(16, 28, b"AB3B"), (20, 32, b"AB3C")] {
                blocks.clear();
                match extents(&mut v, agno, be(agf, at, 4), be(agf, lev, 4), magic, &mut blocks) {
                    Ok(x) => trees.push(x),
                    Err(Error::Io) => return Err(Error::Io),
                    Err(_) => rep.push(format!("Gruppo {agno}: albero {} guasto.", String::from_utf8_lossy(magic)), false),
                }
                btreeblks += blocks.len().saturating_sub(1) as u64;
            }
            if let [a, b] = &trees[..] {
                let len = be(agf, 12, 4);
                if a != b || a.iter().any(|&(s, n)| n == 0 || s + n > len) || a.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0) {
                    rep.push(format!("Gruppo {agno}: gli alberi dello spazio libero non concordano."), false);
                }
                free = a.clone();
            }
            let mut other: Vec<(u64, u64, &[u8], usize)> = Vec::new();
            if v.sb.ro_compat & 2 != 0 {
                other.push((be(agf, 24, 4), be(agf, 36, 4), b"RMB3", 40));
            }
            if v.sb.ro_compat & 4 != 0 {
                other.push((be(agf, 88, 4), be(agf, 92, 4), b"R3FC", 4));
            }
            for (root, levels, magic, key) in other {
                blocks.clear();
                match ag_tree(&mut v, agno, root, levels, magic, key, &mut blocks, &mut |_, _| {}) {
                    Ok(()) => {}
                    Err(Error::Io) => return Err(Error::Io),
                    Err(_) => rep.push(format!("Gruppo {agno}: albero {} guasto.", String::from_utf8_lossy(magic)), false),
                }
                if magic == b"RMB3" {
                    btreeblks += blocks.len().saturating_sub(1) as u64;
                }
            }
        }
        // Inode.
        let (mut count, mut idle) = (0u64, 0u64);
        if !agi.is_empty() {
            let records = match chunks(&mut v, agno, be(agi, 20, 4), be(agi, 24, 4), b"IAB3") {
                Ok(r) => r,
                Err(Error::Io) => return Err(Error::Io),
                Err(_) => {
                    rep.push(format!("Gruppo {agno}: elenco degli inode guasto."), false);
                    Vec::new()
                }
            };
            if v.sb.ro_compat & 1 != 0 {
                let with_free: Vec<[u8; 16]> = records.iter().copied().filter(|r| r[8..] != [0; 8]).collect();
                // Con i blocchi interi (senza buchi) «libero» vuol dire almeno un bit.
                let with_free: Vec<_> = if v.sb.incompat & 2 == 0 { with_free } else { records.iter().copied().filter(|r| r[7] != 0).collect() };
                match chunks(&mut v, agno, be(agi, 328, 4), be(agi, 332, 4), b"FIB3") {
                    Ok(f) if f == with_free => {}
                    Err(Error::Io) => return Err(Error::Io),
                    _ => rep.push(format!("Gruppo {agno}: elenco degli inode liberi sbagliato."), false),
                }
            }
            let mut last = None;
            for r in records {
                let (start, mask) = (be(&r, 0, 4), be(&r, 8, 8));
                let sparse = v.sb.incompat & 2 != 0;
                let holes = if sparse { be(&r, 4, 2) } else { 0 };
                if last.replace(start) == Some(start) {
                    continue;
                }
                let (mut here, mut idle_here) = (0, 0);
                for k in (0..64).filter(|k| holes >> (k / 4) & 1 == 0) {
                    let ino = agno << (v.sb.agblklog + v.sb.inopblog) | (start + k);
                    let unused = mask >> k & 1 != 0;
                    here += 1;
                    idle_here += unused as u64;
                    match check_inode(&mut v, ino) {
                        Ok(mode) if (mode == 0) == unused => {}
                        Err(Error::Io) => return Err(Error::Io),
                        _ => rep.push(format!("Inode {ino} guasto (o la sua mappa o cartella)."), false),
                    }
                    if rep.problems.len() > 1000 {
                        return Ok(patches);
                    }
                }
                let said = if sparse { (be(&r, 7, 1), be(&r, 6, 1)) } else { (be(&r, 4, 4), here) };
                if said != (idle_here, here) {
                    rep.push(format!("Gruppo {agno}: conto sbagliato in un blocco di inode."), false);
                }
                count += here;
                idle += idle_here;
            }
        }
        // I conti di gruppo, solo se ciò da cui si ricavano è sano.
        if !clean || rep.problems.len() != before || agf.is_empty() || agi.is_empty() {
            continue;
        }
        let total: u64 = free.iter().map(|x| x.1).sum();
        let longest = free.iter().map(|x| x.1).max().unwrap_or(0);
        for (head, at, crc, fields, what) in [
            (agf, base + sect, 216, &[(52, total), (56, longest), (60, btreeblks)][..], "spazio libero"),
            (agi, base + 2 * sect, 312, &[(16, count), (28, idle)][..], "inode"),
        ] {
            if fields.iter().any(|&(o, x)| be(head, o, 4) != x) {
                rep.push(format!("Gruppo {agno}: conteggi errati ({what})."), true);
                let mut h = head.clone();
                fields.iter().for_each(|&(o, x)| put(&mut h, o, 4, x));
                seal(&mut h, crc);
                patches.push((at, h));
            }
        }
        for (t, x) in totals.iter_mut().zip([count, idle, total + btreeblks + be(agf, 48, 4)]) {
            *t += x;
        }
    }
    if v.inode(v.sb.root).map_or(true, |i| i.mode() != 0x4000) {
        rep.push("La cartella principale non si legge.", false);
    }
    // I totali hanno senso solo se ogni gruppo è stato contato.
    if clean && rep.problems.iter().all(|p| p.fixable) && [128, 136, 144].iter().zip(totals).any(|(&o, x)| be(&primary, o, 8) != x) {
        rep.push("Conteggi totali errati.", true);
        let mut b = primary.clone();
        [128, 136, 144].iter().zip(totals).for_each(|(&o, x)| put(&mut b, o, 8, x));
        seal(&mut b, 224);
        patches.push((0, b));
    }
    Ok(patches)
}

/// Torna il tipo dell'inode (0 = libero).
fn check_inode<D: Disk>(v: &mut Vol<D>, ino: u64) -> R<u64> {
    let i = v.inode(ino)?;
    // Nei formati «locale» e «dispositivo» non ci sono blocchi.
    let kind = i.mode();
    if kind == 0x4000 && i.format() != 1 {
        let mut bad = false;
        v.dir_blocks(&i, u64::MAX, &mut |_, b| {
            bad |= !match (bytes(b, 0, 4), be(b, 8, 2)) {
                (b"XDB3" | b"XDD3" | b"XDF3", _) => sum_ok(b, 4),
                (_, 0x3DF1 | 0x3DFF | 0x3EBE) => sum_ok(b, 12),
                _ => false,
            };
        })?;
        if bad {
            return Err(Error::Corrupt);
        }
    } else if matches!(kind, 0x8000 | 0xA000) && i.format() == 3 {
        v.runs(&i)?;
    }
    Ok(be(&i.b, 2, 2))
}
