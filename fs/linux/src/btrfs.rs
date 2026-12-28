//! Btrfs, un solo dispositivo (profili single e DUP).

mod format;
pub use format::format;

use crate::{bytes, crc32c, le, load, parts, Over, R};
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use haiku_vol::{Disk, Entry, Error, Fs, Info, Report, Why};

const SB_AT: [u64; 3] = [0x1_0000, 0x400_0000, 0x40_0000_0000];
const MAGIC: &[u8] = b"_BHRfS_M";
const HDR: usize = 101;
/// filetype… raid1c34: tutto tranne raid56, zoned, extent tree v2 e successivi.
const INCOMPAT_KNOWN: u64 = 0xF7F;

// Tipi di chiave e alberi.
const INODE: u8 = 1;
const DIR_ITEM: u8 = 84;
const DIR_INDEX: u8 = 96;
const EXTENT: u8 = 108;
const ROOT_ITEM: u8 = 132;
const CHUNK: u8 = 228;
const ROOT_TREE: u64 = 1;
const FS_TREE: u64 = 5;
const FIRST_INO: u64 = 256;

type Key = (u64, u8, u64);

fn key(b: &[u8], o: usize) -> Key {
    (le(b, o, 8), le(b, o + 8, 1) as u8, le(b, o + 9, 8))
}

fn sum_ok(b: &[u8]) -> bool {
    b.len() > 32 && le(b, 0, 4) as u32 == !crc32c(!0, &b[32..])
}

fn name_hash(n: &[u8]) -> u64 {
    crc32c(!1, n) as u64
}

/// Un pezzo di spazio logico: inizio, lunghezza, una o due copie fisiche.
struct Chunk {
    at: u64,
    len: u64,
    phys: Vec<u64>,
}

fn chunk(k: Key, b: &[u8]) -> R<Chunk> {
    let (len, kind, n) = (le(b, 0, 8), le(b, 24, 8), le(b, 44, 2) as usize);
    // raid0/1/10/5/6/1c3/1c4 vogliono più dispositivi.
    if kind & 0x7D8 != 0 {
        return Err(Error::Unsupported("btrfs: profilo RAID"));
    }
    if n == 0 || n > 2 || b.len() < 48 + n * 32 || len == 0 || k.2.checked_add(len).is_none() {
        return Err(Error::Corrupt);
    }
    Ok(Chunk { at: k.2, len, phys: (0..n).map(|i| le(b, 48 + i * 32 + 8, 8)).collect() })
}

/// Un albero: indirizzo logico, livello e generazione della radice.
#[derive(Clone, Copy)]
struct Root {
    at: u64,
    level: u8,
    gen: u64,
}

struct Vol<D: Disk> {
    disk: D,
    fsid: [u8; 16],
    nodesize: usize,
    chunks: Vec<Chunk>,
    tree: Root,
}

impl<D: Disk> Vol<D> {
    fn phys(&self, at: u64, len: u64) -> R<(&Chunk, u64)> {
        let c = self.chunks.iter().find(|c| at >= c.at && at - c.at < c.len).ok_or(Error::Corrupt)?;
        if len > c.len - (at - c.at) {
            return Err(Error::Corrupt);
        }
        Ok((c, at - c.at))
    }

    /// Legge spazio logico (dati): a tratti se attraversa più pezzi.
    fn logical(&mut self, mut at: u64, mut buf: &mut [u8]) -> R<()> {
        while !buf.is_empty() {
            let (c, o) = self.phys(at, 1)?;
            let n = (c.len - o).min(buf.len() as u64) as usize;
            let p = c.phys[0].checked_add(o).ok_or(Error::Corrupt)?;
            let (a, b) = buf.split_at_mut(n);
            self.disk.read(p, a)?;
            buf = b;
            at = at.checked_add(n as u64).ok_or(Error::Corrupt)?;
        }
        Ok(())
    }

    /// La copia `i` di un blocco d'albero è integra, sta dove dice ed è quella attesa (una copia
    /// vecchia ha il checksum giusto ma la generazione no).
    fn copy(&mut self, r: Root, i: usize) -> R<(u64, Vec<u8>)> {
        let Root { at, level, gen } = r;
        let (c, o) = self.phys(at, self.nodesize as u64)?;
        let p = c.phys.get(i).and_then(|p| p.checked_add(o)).ok_or(Error::Corrupt)?;
        let b = load(&mut self.disk, p, self.nodesize)?;
        let n = le(&b, 96, 4) as usize;
        let max = (self.nodesize - HDR) / if level == 0 { 25 } else { 33 };
        if !sum_ok(&b) || b[32..48] != self.fsid || le(&b, 48, 8) != at || le(&b, 80, 8) != gen || b[100] != level || level > 7 || n > max {
            return Err(Error::Corrupt);
        }
        // Chiavi strettamente crescenti: nessun blocco si visita due volte.
        let size = if level == 0 { 25 } else { 33 };
        if (1..n).any(|i| key(&b, HDR + (i - 1) * size) >= key(&b, HDR + i * size)) {
            return Err(Error::Corrupt);
        }
        Ok((p, b))
    }

    fn node(&mut self, r: Root) -> R<Vec<u8>> {
        match self.copy(r, 0) {
            Ok(b) => Ok(b.1),
            Err(e) => self.copy(r, 1).map(|b| b.1).map_err(|_| e),
        }
    }

    /// Figlio `i` di un nodo: la sua prima chiave deve essere quella scritta nel padre.
    fn child(&mut self, b: &[u8], i: usize) -> R<Vec<u8>> {
        let p = HDR + i * 33;
        let c = self.node(Root { at: le(b, p + 17, 8), level: b[100] - 1, gen: le(b, p + 25, 8) })?;
        if le(&c, 96, 4) == 0 || key(&c, HDR) != key(b, p) {
            return Err(Error::Corrupt);
        }
        Ok(c)
    }

    /// Le voci con chiave in `lo..=hi`, in ordine; `f` torna `false` per fermarsi.
    fn scan(&mut self, root: Root, lo: Key, hi: Key, f: &mut dyn FnMut(Key, &[u8]) -> R<bool>) -> R<()> {
        let b = self.node(root)?;
        self.scan_in(&b, lo, hi, f).map(drop)
    }

    fn scan_in(&mut self, b: &[u8], lo: Key, hi: Key, f: &mut dyn FnMut(Key, &[u8]) -> R<bool>) -> R<bool> {
        let n = le(b, 96, 4) as usize;
        for i in 0..n {
            if b[100] == 0 {
                let p = HDR + i * 25;
                let k = key(b, p);
                if k < lo {
                    continue;
                }
                let data = bytes(b, HDR + le(b, p + 17, 4) as usize, le(b, p + 21, 4) as usize);
                if k > hi || !f(k, data)? {
                    return Ok(false);
                }
            } else {
                if i + 1 < n && key(b, HDR + (i + 1) * 33) <= lo {
                    continue;
                }
                if key(b, HDR + i * 33) > hi {
                    return Ok(false);
                }
                let c = self.child(b, i)?;
                if !self.scan_in(&c, lo, hi, f)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// L'ultima chiave `<= k`.
    fn floor(&mut self, root: Root, k: Key) -> R<Option<Key>> {
        let mut b = self.node(root)?;
        loop {
            let size = if b[100] == 0 { 25 } else { 33 };
            let n = le(&b, 96, 4) as usize;
            let Some(i) = (0..n).rev().find(|&i| key(&b, HDR + i * size) <= k) else {
                return Ok(None);
            };
            if b[100] == 0 {
                return Ok(Some(key(&b, HDR + i * size)));
            }
            b = self.child(&b, i)?;
        }
    }

    fn get(&mut self, root: Root, k: Key) -> R<Option<Vec<u8>>> {
        let mut out = None;
        self.scan(root, k, k, &mut |_, d| {
            out = Some(d.to_vec());
            Ok(false)
        })?;
        Ok(out)
    }

    /// La radice dell'albero `id` (file system, sottovolume, csum…).
    fn root(&mut self, id: u64) -> R<Root> {
        let mut out = None;
        self.scan(self.tree, (id, ROOT_ITEM, 0), (id, ROOT_ITEM, u64::MAX), &mut |_, d| {
            out = Some(root_item(d)?);
            Ok(true)
        })?;
        out.ok_or(Error::Corrupt)
    }
}

fn root_item(d: &[u8]) -> R<Root> {
    if d.len() < 239 {
        return Err(Error::Corrupt);
    }
    Ok(Root { at: le(d, 176, 8), level: d[238], gen: le(d, 160, 8) })
}

/// Le radici scritte nel superblocco: (albero delle radici, albero dei pezzi).
fn sb_roots(sb: &[u8]) -> (Root, Root) {
    (Root { at: le(sb, 0x50, 8), level: sb[0xC6], gen: le(sb, 72, 8) }, Root { at: le(sb, 0x58, 8), level: sb[0xC7], gen: le(sb, 0xA4, 8) })
}

/// La copia `i` del superblocco, se è integra e al suo posto.
fn mirror<D: Disk>(disk: &mut D, i: usize) -> R<Option<Vec<u8>>> {
    if SB_AT[i] + 4096 > disk.len() {
        return Ok(None);
    }
    let c = load(disk, SB_AT[i], 4096)?;
    Ok((sum_ok(&c) && bytes(&c, 64, 8) == MAGIC && le(&c, 48, 8) == SB_AT[i]).then_some(c))
}

/// Riporta `sb` al posto `i`.
fn moved(sb: &[u8], i: usize) -> Vec<u8> {
    let mut b = sb.to_vec();
    b[48..56].copy_from_slice(&SB_AT[i].to_le_bytes());
    let c = !crc32c(!0, &b[32..]);
    b[..4].copy_from_slice(&c.to_le_bytes());
    b
}

/// Il superblocco principale rifatto dalla copia più recente. Solo se il principale è ancora
/// riconoscibile (firma o identificativo: un'altra formattazione li avrebbe cancellati), non
/// dichiara una generazione più nuova della copia e la copia non ha un registro da rigiocare.
fn rebuilt<D: Disk>(disk: &mut D) -> R<Option<Vec<u8>>> {
    if disk.len() < SB_AT[0] + 4096 {
        return Ok(None);
    }
    let old = load(disk, SB_AT[0], 4096)?;
    let mut best: Option<Vec<u8>> = None;
    for i in 1..SB_AT.len() {
        if let Some(c) = mirror(disk, i)? {
            if best.as_ref().is_none_or(|b| le(&c, 72, 8) > le(b, 72, 8)) {
                best = Some(c);
            }
        }
    }
    Ok(best.and_then(|c| {
        let magic = bytes(&old, 64, 8) == MAGIC;
        let ours = magic || old[32..48] == c[32..48];
        let newer = magic && le(&old, 72, 8) > le(&c, 72, 8);
        (ours && !newer && le(&c, 0x60, 8) == 0).then(|| moved(&c, 0))
    }))
}

/// Il superblocco principale, con checksum e geometria verificati.
fn superblock<D: Disk>(disk: &mut D) -> R<Vec<u8>> {
    if disk.len() < SB_AT[0] + 4096 {
        return Err(Error::Format);
    }
    let sb = load(disk, SB_AT[0], 4096)?;
    if bytes(&sb, 64, 8) != MAGIC {
        return Err(Error::Format);
    }
    if le(&sb, 0xC4, 2) != 0 {
        return Err(Error::Unsupported("btrfs: checksum diverso da crc32c"));
    }
    if !sum_ok(&sb) || le(&sb, 48, 8) != SB_AT[0] {
        return Err(Error::Corrupt);
    }
    if le(&sb, 0xBC, 8) & !INCOMPAT_KNOWN != 0 {
        return Err(Error::Unsupported("btrfs: funzioni non gestite (raid56, zoned, extent tree v2…)"));
    }
    if le(&sb, 0x88, 8) != 1 {
        return Err(Error::Unsupported("btrfs: volume su più dispositivi"));
    }
    let (sector, node) = (le(&sb, 0x90, 4), le(&sb, 0x94, 4));
    if !sector.is_power_of_two() || !node.is_power_of_two() || sector < 4096 || node < sector || node > 65536 {
        return Err(Error::Corrupt);
    }
    Ok(sb)
}

fn open_vol<D: Disk>(mut disk: D) -> R<(Vol<D>, Vec<u8>)> {
    let sb = superblock(&mut disk)?;
    // METADATA_UUID: i blocchi portano l'uuid dei metadati.
    let id = if le(&sb, 0xBC, 8) & 0x400 != 0 { 0x23B } else { 32 };
    let mut fsid = [0; 16];
    fsid.copy_from_slice(&sb[id..id + 16]);
    let mut v = Vol { disk, fsid, nodesize: le(&sb, 0x94, 4) as usize, chunks: Vec::new(), tree: sb_roots(&sb).0 };
    // Prima i pezzi di sistema dal superblocco, con cui si legge l'albero dei pezzi.
    let sys = bytes(&sb, 0x32B, le(&sb, 0xA0, 4) as usize);
    let mut p = 0;
    while p < sys.len() {
        let k = key(sys, p);
        let n = 48 + 32 * le(sys, p + 17 + 44, 2) as usize;
        v.chunks.push(chunk(k, bytes(sys, p + 17, n))?);
        p += 17 + n;
    }
    let root = sb_roots(&sb).1;
    let mut all = Vec::new();
    v.scan(root, (0, CHUNK, 0), (u64::MAX, CHUNK, u64::MAX), &mut |k, d| {
        if k.1 == CHUNK {
            all.push(chunk(k, d)?);
        }
        Ok(true)
    })?;
    v.chunks = all;
    Ok((v, sb))
}

/// Un volume Btrfs aperto, in sola lettura. I sottovolumi e le istantanee sono cartelle.
pub struct Btrfs<D: Disk> {
    v: Vol<D>,
    info: Info,
}

/// Un punto dell'albero dei file: in che albero, che inode, che tipo (1 file, 2 cartella).
#[derive(Clone, Copy)]
struct Node {
    root: Root,
    ino: u64,
    kind: u8,
}

/// Le voci impacchettate in un DIR_ITEM/DIR_INDEX: (chiave puntata, tipo, nome).
fn dirents(mut d: &[u8]) -> impl Iterator<Item = (Key, u8, &[u8])> {
    core::iter::from_fn(move || {
        if d.len() < 30 {
            return None;
        }
        let (data, n) = (le(d, 25, 2) as usize, le(d, 27, 2) as usize);
        let out = (key(d, 0), d[29], bytes(d, 30, n));
        d = d.get(30 + n + data..).unwrap_or(&[]);
        Some(out)
    })
}

impl<D: Disk> Btrfs<D> {
    pub fn open(disk: D) -> R<Self> {
        let (v, sb) = open_vol(disk)?;
        let label = bytes(&sb, 0x12B, 256).split(|&c| c == 0).next().unwrap_or(&[]);
        let total = le(&sb, 0x70, 8);
        let ro = if le(&sb, 0x60, 8) != 0 {
            Why::Dirty // c'è un registro di fsync non rigiocato
        } else if le(&sb, 0xB4, 8) & !0xF != 0 {
            Why::UnknownFeature
        } else {
            Why::NotYet
        };
        let info = Info {
            kind: "Btrfs",
            label: String::from_utf8_lossy(label).to_string(),
            total,
            free: total.saturating_sub(le(&sb, 0x78, 8)),
            read_only: Some(ro),
        };
        Ok(Btrfs { v, info })
    }

    /// Segue una voce di cartella: inode dello stesso albero o radice di un sottovolume.
    fn follow(&mut self, at: Node, to: Key, kind: u8) -> R<Node> {
        match to.1 {
            INODE => Ok(Node { root: at.root, ino: to.0, kind }),
            ROOT_ITEM => Ok(Node { root: self.v.root(to.0)?, ino: FIRST_INO, kind: 2 }),
            _ => Err(Error::Corrupt),
        }
    }

    fn walk(&mut self, path: &str) -> R<Node> {
        let mut at = Node { root: self.v.root(FS_TREE)?, ino: FIRST_INO, kind: 2 };
        for p in parts(path) {
            if at.kind != 2 {
                return Err(Error::NotDir);
            }
            let k = (at.ino, DIR_ITEM, name_hash(p.as_bytes()));
            let item = self.v.get(at.root, k)?.ok_or(Error::NotFound)?;
            let (to, kind, _) = dirents(&item).find(|e| e.2 == p.as_bytes()).ok_or(Error::NotFound)?;
            at = self.follow(at, to, kind)?;
        }
        Ok(at)
    }

    fn size(&mut self, n: Node) -> R<u64> {
        let i = self.v.get(n.root, (n.ino, INODE, 0))?.ok_or(Error::Corrupt)?;
        Ok(le(&i, 16, 8))
    }
}

impl<D: Disk> Fs for Btrfs<D> {
    fn info(&mut self) -> R<Info> {
        Ok(self.info.clone())
    }

    fn list(&mut self, path: &str) -> R<Vec<Entry>> {
        let dir = self.walk(path)?;
        if dir.kind != 2 {
            return Err(Error::NotDir);
        }
        let mut found = Vec::new();
        self.v.scan(dir.root, (dir.ino, DIR_INDEX, 0), (dir.ino, DIR_INDEX, u64::MAX), &mut |_, d| {
            found.extend(dirents(d).map(|(to, kind, n)| (to, kind, String::from_utf8_lossy(n).to_string())));
            Ok(true)
        })?;
        let mut out = Vec::new();
        for (to, kind, name) in found {
            let is_dir = kind == 2 || to.1 == ROOT_ITEM;
            let size = if is_dir { 0 } else { self.follow(dir, to, kind).and_then(|n| self.size(n))? };
            out.push(Entry { name, is_dir, size });
        }
        Ok(out)
    }

    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> R<usize> {
        let f = self.walk(path)?;
        match f.kind {
            1 => {}
            2 => return Err(Error::IsDir),
            _ => return Err(Error::Unsupported("btrfs: collegamento o file speciale")),
        }
        let n = self.size(f)?.saturating_sub(off).min(buf.len() as u64);
        let buf = &mut buf[..n as usize];
        buf.fill(0); // i buchi
        if n == 0 {
            return Ok(0);
        }
        let end = off + n;
        let lo = match self.v.floor(f.root, (f.ino, EXTENT, off))? {
            Some(k) if k.0 == f.ino && k.1 == EXTENT => k,
            _ => (f.ino, EXTENT, 0),
        };
        let mut runs = Vec::new();
        self.v.scan(f.root, lo, (f.ino, EXTENT, end - 1), &mut |k, d| {
            runs.push((k.2, d.to_vec()));
            Ok(true)
        })?;
        for (at, d) in runs {
            if d.len() < 21 {
                return Err(Error::Corrupt);
            }
            let kind = d[20];
            let len = if kind == 0 { (d.len() - 21) as u64 } else { le(&d, 45, 8) };
            // La parte dell'estensione che interessa.
            let (from, to) = (at.max(off), at.saturating_add(len).min(end));
            if d[16] != 0 {
                // Compresso: il contenuto è lungo `ram_bytes`, non quanto i byte sul disco.
                let len = if kind == 0 { le(&d, 8, 8) } else { len };
                if at < end && at.saturating_add(len) > off {
                    return Err(Error::Unsupported("btrfs: file compresso"));
                }
                continue;
            }
            if d[17] != 0 || le(&d, 18, 2) != 0 {
                return Err(Error::Unsupported("btrfs: estensione cifrata o codificata"));
            }
            if from >= to {
                continue;
            }
            let dst = &mut buf[(from - off) as usize..(to - off) as usize];
            match kind {
                0 => dst.copy_from_slice(bytes(&d, 21 + (from - at) as usize, dst.len())),
                1 if le(&d, 21, 8) != 0 => {
                    let p = le(&d, 21, 8).checked_add(le(&d, 37, 8)).and_then(|p| p.checked_add(from - at));
                    self.v.logical(p.ok_or(Error::Corrupt)?, dst)?;
                }
                1 | 2 => {} // buco o preallocato: zeri
                _ => return Err(Error::Corrupt),
            }
        }
        Ok(n as usize)
    }
}

/// Controlla superblocchi e ogni blocco d'albero (tutte le copie). Non scrive.
/// I checksum dei dati non si controllano.
pub fn check<D: Disk>(disk: &mut D) -> R<Report> {
    run(disk, false)
}

/// Ripara solo ciò che ha una copia buona: superblocco principale, sue copie e copie dei blocchi
/// d'albero. Se resta un solo guasto che non sa trattare non scrive niente. Non è `btrfs check
/// --repair`: un blocco perso in tutte le copie, o i conti dello spazio, restano a Linux.
pub fn repair<D: Disk>(disk: &mut D) -> R<Report> {
    run(disk, true)
}

fn run<D: Disk>(disk: &mut D, fix: bool) -> R<Report> {
    let mut rep = Report::default();
    let mut over = Over::new(disk);
    if let Err(e) = superblock(&mut over) {
        if !matches!(e, Error::Format | Error::Corrupt) {
            return Err(e);
        }
        let Some(new) = rebuilt(&mut over)? else { return Err(e) };
        over.patches.push((SB_AT[0], new));
        rep.push("Superblocco principale guasto: si rifà da una copia.", true);
    }
    let patches = analyze(&mut over, &mut rep)?;
    over.patches.extend(patches);
    if fix && !rep.ok() && rep.problems.iter().all(|p| p.fixable) {
        over.apply()?;
    }
    Ok(rep)
}

/// Cerca i guasti; torna le correzioni per quelli riparabili.
fn analyze<D: Disk>(disk: &mut D, rep: &mut Report) -> R<Vec<(u64, Vec<u8>)>> {
    let mut patches = Vec::new();
    let sb = superblock(disk)?;
    let clean = le(&sb, 0x60, 8) == 0;
    for (i, &at) in SB_AT.iter().enumerate().skip(1) {
        if at + 4096 <= disk.len() && mirror(disk, i)?.is_none_or(|c| c[32..48] != sb[32..48]) {
            rep.push(format!("La copia {i} del superblocco è guasta."), clean);
            patches.push((at, moved(&sb, i)));
        }
    }
    if !clean {
        rep.push("Il volume non è stato chiuso bene (registro da rigiocare): smontalo da Linux.", false);
    }
    let (mut v, sb) = match open_vol(disk) {
        Ok(x) => x,
        Err(Error::Corrupt) => {
            rep.push("La mappa dello spazio (albero dei pezzi) è guasta.", false);
            return Ok(patches);
        }
        Err(e) => return Err(e),
    };
    let mut todo: Vec<(u64, Root)> = vec![(ROOT_TREE, v.tree), (3, sb_roots(&sb).1)];
    let mut seen = BTreeSet::new();
    while let Some((tree, r)) = todo.pop() {
        // Albero in ampiezza: (blocco atteso, chiave attesa).
        let mut blocks: Vec<(Root, Option<Key>)> = vec![(r, None)];
        while let Some((r, first)) = blocks.pop() {
            let (at, level) = (r.at, r.level);
            if !seen.insert(at) {
                continue; // condiviso tra istantanee
            }
            let copies = v.phys(at, 1).map_or(1, |(c, _)| c.phys.len());
            let (mut good, mut bad) = (None, Vec::new());
            for i in 0..copies {
                match v.copy(r, i) {
                    Ok(b) => good = Some(b.1),
                    Err(Error::Io) => return Err(Error::Io),
                    Err(_) => bad.push(i),
                }
            }
            // Una copia guasta si riscrive da quella buona, se ce n'è una.
            for i in bad {
                rep.push(format!("Albero {tree}: blocco {at} guasto (copia {}).", i + 1), good.is_some() && clean);
                let p = v.phys(at, v.nodesize as u64).ok().and_then(|(c, o)| c.phys.get(i)?.checked_add(o));
                if let (Some(p), Some(b)) = (p, &good) {
                    patches.push((p, b.clone()));
                }
            }
            let Some(b) = good else { continue };
            let n = le(&b, 96, 4) as usize;
            if first.is_some_and(|k| n == 0 || key(&b, HDR) != k) {
                rep.push(format!("Albero {tree}: blocco {at} fuori posto."), false);
            }
            for i in 0..n {
                if level > 0 {
                    let p = HDR + i * 33;
                    let child = Root { at: le(&b, p + 17, 8), level: level - 1, gen: le(&b, p + 25, 8) };
                    blocks.push((child, Some(key(&b, p))));
                } else if tree == ROOT_TREE {
                    let p = HDR + i * 25;
                    let k = key(&b, p);
                    if k.1 == ROOT_ITEM {
                        match root_item(bytes(&b, HDR + le(&b, p + 17, 4) as usize, le(&b, p + 21, 4) as usize)) {
                            Ok(r) => todo.push((k.0, r)),
                            Err(_) => rep.push(format!("Albero {}: radice illeggibile.", k.0), false),
                        }
                    }
                }
            }
        }
    }
    Ok(patches)
}
