//! ext2/3/4 dalla documentazione pubblica (kernel.org, «ext4 disk layout»). Ogni operazione è una
//! transazione del registro JBD2: se manca la corrente resta il prima o il dopo. Si scrive solo su
//! ext4 con registro ed estensioni; ext2, ext3 (che si possono formattare) e il resto si leggono soltanto.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod check;
mod format;
mod journal;

pub use check::{check, repair};
pub use format::{format, format_as};

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use haiku_vol::{Disk, Entry, Error, Fs, Info, Why};

type R<T> = Result<T, Error>;

// Funzioni (compat, incompat, ro_compat).
const C_JOURNAL: u32 = 0x4;
const I_FILETYPE: u32 = 0x2;
const I_RECOVER: u32 = 0x4;
const I_EXTENTS: u32 = 0x40;
const I_64BIT: u32 = 0x80;
const I_CSUM_SEED: u32 = 0x2000;
const RO_LARGE: u32 = 0x2;
const RO_GDT_CSUM: u32 = 0x10;
const RO_DIR_NLINK: u32 = 0x20;
const RO_CSUM: u32 = 0x400;
const RO_ORPHANS: u32 = 0x1_0000;
/// Si leggono: anche mmp, flex_bg, ea_inode, largedir, casefold.
const I_READ: u32 = 0x2_67C6;
/// Capite fino in fondo (controllo): filetype, recover, extents, 64bit, flex_bg, csum_seed.
const I_KNOWN: u32 = 0x22C6;
/// sparse_super, large_file, huge_file, gdt_csum, dir_nlink, extra_isize, metadata_csum.
const RO_KNOWN: u32 = 0x47B;
/// Compatibili con la scrittura: registro, ext_attr, resize_inode, dir_index, orphan_file.
const C_WRITE: u32 = 0x103C;

// Stato dei gruppi e degli inode.
const INODE_UNINIT: u64 = 1;
const BLOCK_UNINIT: u64 = 2;
const F_INDEX: u32 = 0x1000;
const F_EXTENTS: u32 = 0x8_0000;
const F_HUGE: u32 = 0x4_0000;
/// compresso, cifrato, dati nell'inode: non si leggono.
const F_OPAQUE: u32 = 0x1000_0804;
/// immutabile, solo aggiunta.
const F_LOCKED: u32 = 0x30;

const DIR: u16 = 0x4000;
const REG: u16 = 0x8000;
const LINK: u16 = 0xA000;
const ROOT: u32 = 2;

fn crc32c(mut c: u32, b: &[u8]) -> u32 {
    const T: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut j = 0;
            while j < 8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0x82F6_3B78 } else { c >> 1 };
                j += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    for &x in b {
        c = T[((c ^ x as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
/// Campo diviso in parte bassa e (se c'è) alta, di `n` byte ciascuna.
fn wide(b: &[u8], lo: usize, hi: usize, n: usize) -> u64 {
    let g = |o: usize| if n == 2 { le16(b, o) as u64 } else { le32(b, o) as u64 };
    g(lo) | if hi + n <= b.len() { g(hi) << (8 * n) } else { 0 }
}
fn set_wide(b: &mut [u8], lo: usize, hi: usize, n: usize, v: u64) {
    b[lo..lo + n].copy_from_slice(&v.to_le_bytes()[..n]);
    if hi + n <= b.len() {
        b[hi..hi + n].copy_from_slice(&(v >> (8 * n)).to_le_bytes()[..n]);
    }
}
/// Somma `delta` a un contatore di gruppo (a 16 bit, con parte alta).
fn bump(d: &mut [u8], lo: usize, hi: usize, delta: i64) {
    let v = wide(d, lo, hi, 2).saturating_add_signed(delta);
    set_wide(d, lo, hi, 2, v);
}
fn bit(b: &[u8], i: u64) -> bool {
    b[i as usize / 8] >> (i % 8) & 1 != 0
}
fn set_bit(b: &mut [u8], i: u64, on: bool) {
    let m = 1 << (i % 8);
    if on {
        b[i as usize / 8] |= m;
    } else {
        b[i as usize / 8] &= !m;
    }
}

/// Il gruppo `g` ha una copia di superblocco e descrittori (sparse_super).
fn has_super(sparse: bool, g: u64) -> bool {
    !sparse
        || g <= 1
        || [3u64, 5, 7].iter().any(|&b| {
            let mut x = b;
            while x < g {
                x *= b;
            }
            x == g
        })
}

/// Voce di cartella: (posizione, lunghezza, inode, nome).
type Dirent<'a> = (usize, usize, u32, &'a [u8]);

/// Un tratto di file: blocco logico, blocco fisico, lunghezza, scritto davvero.
#[derive(Clone, Copy)]
struct Run {
    l: u64,
    p: u64,
    len: u64,
    init: bool,
}

/// Il disco in prestito, per non consumarlo.
pub(crate) struct Ref<'a, D: Disk>(&'a mut D);
impl<D: Disk> Disk for Ref<'_, D> {
    fn len(&self) -> u64 {
        self.0.len()
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> R<()> {
        self.0.read(off, buf)
    }
    fn write(&mut self, off: u64, data: &[u8]) -> R<()> {
        self.0.write(off, data)
    }
    fn flush(&mut self) -> R<()> {
        self.0.flush()
    }
}

/// Inode che si sostituisce.
type Old = Option<(u32, Vec<u8>)>;

/// Il file in scrittura a pezzi. I suoi blocchi sono presi solo in memoria: sul disco non cambia
/// nessun metadato fino alla chiusura, e se manca la corrente prima non resta niente.
struct Open {
    h: u64,
    path: String,
    replace: bool,
    size: u64,
    goal: u64,
    /// Tratti (blocco, quanti), al più 32768 l'uno.
    runs: Vec<(u64, u64)>,
    /// Coda non ancora scritta, meno di un blocco.
    buf: Vec<u8>,
}

/// Un volume ext aperto.
pub struct Ext<D: Disk> {
    disk: D,
    bs: u64,
    bpg: u64,
    ipg: u64,
    first: u64,
    blocks: u64,
    groups: u64,
    dsz: usize,
    isz: usize,
    compat: u32,
    incompat: u32,
    rocompat: u32,
    seed: u32,
    ro: Option<Why>,
    /// Blocchi di metadati di sistema (e del registro), ordinati: mai assegnati né liberati.
    meta: Vec<(u64, u64)>,
    /// Blocchi della transazione in corso (o riletti dal registro): vincono sul disco.
    dirty: BTreeMap<u64, Vec<u8>>,
    /// Ora (secondi Unix) per le date; senza orologio resta l'ultima scrittura del volume.
    pub now: u32,
    open: Option<Open>,
    handles: u64,
}

impl<D: Disk> Ext<D> {
    /// Apre il volume. Un registro da rigiocare si rigioca (se si può scrivere); altrimenti il
    /// volume si legge soltanto, come apparirebbe dopo averlo rigiocato.
    pub fn open(disk: D) -> R<Self> {
        let mut e = Self::load(disk)?;
        match e.replay() {
            Ok(pending) => {
                if let (Some(seq), None) = (pending, e.ro) {
                    e.checkpoint(seq)?;
                }
                if pending.is_some() {
                    e.reload()?;
                }
            }
            Err(_) => {
                e.dirty.clear();
                e.ro = Some(Why::Dirty);
            }
        }
        if e.ro.is_none() {
            e.meta = e.system_ranges()?;
        }
        Ok(e)
    }

    /// Geometria e funzioni dal superblocco; non scrive nulla.
    fn load(mut disk: D) -> R<Self> {
        let mut sb = vec![0u8; 1024];
        if disk.len() < 2048 {
            return Err(Error::Format);
        }
        disk.read(1024, &mut sb)?;
        if le16(&sb, 56) != 0xEF53 {
            return Err(Error::Format);
        }
        let (compat, incompat, rocompat) = (le32(&sb, 92), le32(&sb, 96), le32(&sb, 100));
        if incompat & !I_READ != 0 {
            return Err(Error::Unsupported("ext: funzioni non gestite (meta_bg, inline_data, cifratura…)"));
        }
        if le32(&sb, 24) > 2 {
            return Err(Error::Unsupported("ext: blocchi oltre 4 KiB"));
        }
        let bs = 1024u64 << le32(&sb, 24);
        let big = incompat & I_64BIT != 0;
        let (first, bpg, ipg) = (le32(&sb, 20) as u64, le32(&sb, 32) as u64, le32(&sb, 40) as u64);
        let blocks = le32(&sb, 4) as u64 | if big { (le32(&sb, 336) as u64) << 32 } else { 0 };
        let isz = if le32(&sb, 76) >= 1 { le16(&sb, 88) as usize } else { 128 };
        let dsz = if big { le16(&sb, 254) as usize } else { 32 };
        if first != (bs == 1024) as u64 || bpg == 0 || bpg > bs * 8 || bpg % 8 != 0 || ipg == 0 || ipg > bs * 8 || ipg % 8 != 0 || blocks <= first {
            return Err(Error::Corrupt);
        }
        if !isz.is_power_of_two() || isz < 128 || isz as u64 > bs || !dsz.is_power_of_two() || dsz < if big { 64 } else { 32 } || dsz > 1024 {
            return Err(Error::Corrupt);
        }
        let groups = (blocks - first).div_ceil(bpg);
        if blocks.checked_mul(bs).is_none_or(|n| n > disk.len()) || le32(&sb, 0) as u64 != groups * ipg {
            return Err(Error::Corrupt);
        }
        let seed = if incompat & I_CSUM_SEED != 0 { le32(&sb, 0x270) } else { crc32c(!0, &sb[104..120]) };
        let state = le16(&sb, 58);
        let writable = C_JOURNAL & compat != 0 && incompat & I_EXTENTS != 0 && incompat & I_FILETYPE != 0;
        let ro = if incompat & !I_KNOWN != 0 || rocompat & !(RO_KNOWN | RO_ORPHANS) != 0 {
            Some(Why::UnknownFeature)
        } else if state & 1 == 0 || state & 2 != 0 || le32(&sb, 232) != 0 || rocompat & RO_ORPHANS != 0 {
            Some(Why::Dirty)
        } else if !writable || compat & !C_WRITE != 0 || rocompat & RO_GDT_CSUM != 0 || le32(&sb, 228) != 0 {
            Some(Why::NotYet)
        } else {
            None
        };
        let now = le32(&sb, 48).max(le32(&sb, 44));
        let e = Ext { disk, bs, bpg, ipg, first, blocks, groups, dsz, isz, compat, incompat, rocompat, seed, ro, meta: Vec::new(), dirty: BTreeMap::new(), now, open: None, handles: 0 };
        // Il superblocco sono due settori: se la corrente li ha separati si tollera solo quando il
        // registro lo riscriverà, o quando è a metà il solo segno «da rigiocare».
        if e.csum() && !e.sb_sum_ok(&sb) {
            let mut sb = sb;
            sb[96] ^= I_RECOVER as u8;
            let torn_flag = e.sb_sum_ok(&sb);
            if !torn_flag && incompat & I_RECOVER == 0 {
                return Err(Error::Corrupt);
            }
        }
        Ok(e)
    }

    /// Rilegge il superblocco dopo aver rigiocato il registro.
    fn reload(&mut self) -> R<()> {
        if self.ro.is_none() {
            self.dirty.clear();
        }
        let sb = self.sb()?;
        if self.csum() && !self.sb_sum_ok(&sb) {
            return Err(Error::Corrupt);
        }
        if self.ro.is_none() && (le16(&sb, 58) != 1 || le32(&sb, 232) != 0) {
            self.ro = Some(Why::Dirty);
        }
        Ok(())
    }

    fn csum(&self) -> bool {
        self.rocompat & RO_CSUM != 0
    }
    fn sb_sum_ok(&self, sb: &[u8]) -> bool {
        crc32c(!0, &sb[..0x3FC]) == le32(sb, 0x3FC)
    }

    // ---- Blocchi e superblocco ----

    fn block(&mut self, n: u64) -> R<Vec<u8>> {
        if n >= self.blocks {
            return Err(Error::Corrupt);
        }
        if let Some(b) = self.dirty.get(&n) {
            return Ok(b.clone());
        }
        let mut b = vec![0u8; self.bs as usize];
        self.disk.read(n * self.bs, &mut b)?;
        Ok(b)
    }

    fn set(&mut self, n: u64, b: Vec<u8>) {
        self.dirty.insert(n, b);
    }

    fn sb_at(&self) -> (u64, usize) {
        (1024 / self.bs, (1024 % self.bs) as usize)
    }
    fn sb(&mut self) -> R<Vec<u8>> {
        let (n, o) = self.sb_at();
        Ok(self.block(n)?[o..o + 1024].to_vec())
    }
    fn put_sb(&mut self, mut sb: Vec<u8>) -> R<()> {
        if self.csum() {
            let c = crc32c(!0, &sb[..0x3FC]);
            put32(&mut sb, 0x3FC, c);
        }
        let (n, o) = self.sb_at();
        let mut b = self.block(n)?;
        b[o..o + 1024].copy_from_slice(&sb);
        self.set(n, b);
        Ok(())
    }

    // ---- Descrittori di gruppo e bitmap ----

    fn desc_at(&self, g: u64) -> (u64, usize) {
        let at = g * self.dsz as u64;
        (self.first + 1 + at / self.bs, (at % self.bs) as usize)
    }
    fn desc_sum(&self, g: u64, d: &[u8]) -> u16 {
        let c = crc32c(crc32c(self.seed, &(g as u32).to_le_bytes()), &d[..0x1E]);
        crc32c(crc32c(c, &[0, 0]), &d[0x20..]) as u16
    }
    fn desc(&mut self, g: u64) -> R<Vec<u8>> {
        let (n, o) = self.desc_at(g);
        let d = self.block(n)?[o..o + self.dsz].to_vec();
        if self.csum() && le16(&d, 30) != self.desc_sum(g, &d) {
            return Err(Error::Corrupt);
        }
        Ok(d)
    }
    fn put_desc(&mut self, g: u64, mut d: Vec<u8>) -> R<()> {
        if self.csum() {
            let c = self.desc_sum(g, &d);
            put16(&mut d, 30, c);
        }
        let (n, o) = self.desc_at(g);
        let mut b = self.block(n)?;
        b[o..o + self.dsz].copy_from_slice(&d);
        self.set(n, b);
        Ok(())
    }

    fn itable_blocks(&self) -> u64 {
        (self.ipg * self.isz as u64).div_ceil(self.bs)
    }

    /// Superblocchi, descrittori (anche riservati), bitmap, tabelle degli inode e registro.
    fn system_ranges(&mut self) -> R<Vec<(u64, u64)>> {
        let gdt = (self.groups * self.dsz as u64).div_ceil(self.bs);
        let reserved = if self.compat & 0x10 != 0 { le16(&self.sb()?, 206) as u64 } else { 0 };
        let mut v = Vec::new();
        for g in 0..self.groups {
            let gs = self.first + g * self.bpg;
            if has_super(self.rocompat & 1 != 0, g) {
                v.push((gs, gs + 1 + gdt + reserved));
            }
            let d = self.desc(g)?;
            let (bb, ib, it) = (wide(&d, 0, 32, 4), wide(&d, 4, 36, 4), wide(&d, 8, 40, 4));
            v.extend([(bb, bb + 1), (ib, ib + 1), (it, it + self.itable_blocks())]);
        }
        if self.compat & C_JOURNAL != 0 {
            let j = self.inode(8)?;
            let (runs, tree) = self.map(8, &j)?;
            v.extend(runs.iter().map(|r| (r.p, r.p + r.len)));
            v.extend(tree.iter().map(|&b| (b, b + 1)));
        }
        if v.iter().any(|r| r.1 > self.blocks || r.0 < self.first) {
            return Err(Error::Corrupt);
        }
        v.sort_unstable();
        Ok(v)
    }

    fn is_system(&self, start: u64, len: u64) -> bool {
        self.meta.iter().any(|&(a, b)| a < start + len && b > start)
    }

    /// Bitmap dei blocchi del gruppo; se «non inizializzata» si ricava dai metadati di sistema.
    fn block_bitmap(&mut self, g: u64, d: &[u8]) -> R<Vec<u8>> {
        if le16(d, 18) as u64 & BLOCK_UNINIT == 0 {
            let b = self.block(wide(d, 0, 32, 4))?;
            if self.csum() {
                let c = crc32c(self.seed, &b[..self.bpg as usize / 8]);
                if wide(d, 24, 56, 2) != if self.dsz >= 64 { c as u64 } else { c as u64 & 0xFFFF } {
                    return Err(Error::Corrupt);
                }
            }
            return Ok(b);
        }
        let gs = self.first + g * self.bpg;
        let nb = self.bpg.min(self.blocks - gs);
        let mut b = vec![0u8; self.bs as usize];
        for &(s, e) in &self.meta {
            for x in s.max(gs)..e.min(gs + nb) {
                set_bit(&mut b, x - gs, true);
            }
        }
        for i in nb..self.bs * 8 {
            set_bit(&mut b, i, true);
        }
        Ok(b)
    }

    fn inode_bitmap(&mut self, d: &[u8]) -> R<Vec<u8>> {
        let b = self.block(wide(d, 4, 36, 4))?;
        if self.csum() {
            let c = crc32c(self.seed, &b[..self.ipg as usize / 8]);
            if wide(d, 26, 58, 2) != if self.dsz >= 64 { c as u64 } else { c as u64 & 0xFFFF } {
                return Err(Error::Corrupt);
            }
        }
        Ok(b)
    }

    /// Scrive la bitmap e aggiorna conti e checksum di gruppo e superblocco (`delta` blocchi liberi).
    fn put_block_bitmap(&mut self, g: u64, mut d: Vec<u8>, bm: Vec<u8>, delta: i64) -> R<()> {
        let free = wide(&d, 12, 44, 2).checked_add_signed(delta).ok_or(Error::Corrupt)?;
        set_wide(&mut d, 12, 44, 2, free);
        let flags = le16(&d, 18) & !(BLOCK_UNINIT as u16);
        put16(&mut d, 18, flags);
        if self.csum() {
            let c = crc32c(self.seed, &bm[..self.bpg as usize / 8]);
            set_wide(&mut d, 24, 56, 2, c as u64);
        }
        self.set(wide(&d, 0, 32, 4), bm);
        self.put_desc(g, d)?;
        let mut sb = self.sb()?;
        let total = wide(&sb[..], 12, 0x158, 4).checked_add_signed(delta).ok_or(Error::Corrupt)?;
        self.set_sb_free(&mut sb, total);
        self.put_sb(sb)
    }
    fn set_sb_free(&self, sb: &mut [u8], v: u64) {
        put32(sb, 12, v as u32);
        if self.incompat & I_64BIT != 0 {
            put32(sb, 0x158, (v >> 32) as u32);
        }
    }
    fn sb_free(&self, sb: &[u8]) -> u64 {
        le32(sb, 12) as u64 | if self.incompat & I_64BIT != 0 { (le32(sb, 0x158) as u64) << 32 } else { 0 }
    }

    /// Assegna `want` blocchi, a tratti contigui, cercando dal gruppo `goal`.
    fn alloc(&mut self, want: u64, goal: u64) -> R<Vec<(u64, u64)>> {
        let mut out: Vec<(u64, u64)> = Vec::new();
        let sb = self.sb()?;
        let reserved = le32(&sb, 8) as u64;
        if want > 0 && self.sb_free(&sb).saturating_sub(reserved) < want + self.held() {
            return Err(Error::Full);
        }
        let mut left = want;
        for k in 0..self.groups {
            if left == 0 {
                break;
            }
            let g = (goal + k) % self.groups;
            let d = self.desc(g)?;
            if wide(&d, 12, 44, 2) == 0 {
                continue;
            }
            let mut bm = self.block_bitmap(g, &d)?;
            let gs = self.first + g * self.bpg;
            let nb = self.bpg.min(self.blocks - gs);
            let before = left;
            // I blocchi del file in scrittura risultano liberi ma non si toccano.
            let mut busy = bm.clone();
            for &(p, len) in self.open.iter().flat_map(|o| &o.runs) {
                (p.max(gs)..(p + len).min(gs + nb)).for_each(|x| set_bit(&mut busy, x - gs, true));
            }
            let mut i = 0;
            while i < nb && left > 0 {
                if bit(&busy, i) {
                    i += 1;
                    continue;
                }
                let mut n = 0;
                while i + n < nb && n < left.min(32768) && !bit(&busy, i + n) {
                    set_bit(&mut bm, i + n, true);
                    n += 1;
                }
                // Una bitmap che dà per libero un metadato è rotta: meglio fermarsi.
                if self.is_system(gs + i, n) {
                    return Err(Error::Corrupt);
                }
                out.push((gs + i, n));
                left -= n;
                i += n;
            }
            if before != left {
                self.put_block_bitmap(g, d, bm, -((before - left) as i64))?;
            }
        }
        if left > 0 {
            return Err(Error::Full);
        }
        Ok(out)
    }

    fn held(&self) -> u64 {
        self.open.iter().flat_map(|o| &o.runs).map(|r| r.1).sum()
    }

    fn free(&mut self, start: u64, len: u64) -> R<()> {
        self.mark_blocks(start, len, false)
    }

    /// Segna occupati (`on`) o liberi i blocchi, che devono essere nello stato opposto.
    fn mark_blocks(&mut self, mut start: u64, mut len: u64, on: bool) -> R<()> {
        if start < self.first || start + len > self.blocks || self.is_system(start, len) {
            return Err(Error::Corrupt);
        }
        while len > 0 {
            let g = (start - self.first) / self.bpg;
            let gs = self.first + g * self.bpg;
            let n = len.min(gs + self.bpg - start);
            let d = self.desc(g)?;
            let mut bm = self.block_bitmap(g, &d)?;
            for i in start - gs..start - gs + n {
                if bit(&bm, i) == on {
                    return Err(Error::Corrupt);
                }
                set_bit(&mut bm, i, on);
            }
            self.put_block_bitmap(g, d, bm, if on { -(n as i64) } else { n as i64 })?;
            start += n;
            len -= n;
        }
        Ok(())
    }

    // ---- Inode ----

    fn inode_at(&mut self, ino: u32) -> R<(u64, usize)> {
        if ino == 0 || ino as u64 > self.groups * self.ipg {
            return Err(Error::Corrupt);
        }
        let (g, i) = ((ino as u64 - 1) / self.ipg, (ino as u64 - 1) % self.ipg);
        let (n, o) = self.desc_at(g);
        let d = self.block(n)?[o..o + self.dsz].to_vec();
        let at = i * self.isz as u64;
        Ok((wide(&d, 8, 40, 4) + at / self.bs, (at % self.bs) as usize))
    }

    /// Seme dei checksum legati a un inode (suo, delle sue cartelle e delle sue estensioni).
    fn inode_seed(&self, ino: u32, inode: &[u8]) -> u32 {
        crc32c(crc32c(self.seed, &ino.to_le_bytes()), &inode[100..104])
    }
    fn inode_sum(&self, ino: u32, inode: &[u8]) -> (u32, bool) {
        let extra = self.isz > 128 && le16(inode, 128) >= 4;
        let mut c = inode.to_vec();
        put16(&mut c, 124, 0);
        if extra {
            put16(&mut c, 130, 0);
        }
        (crc32c(self.inode_seed(ino, inode), &c), extra)
    }

    fn inode(&mut self, ino: u32) -> R<Vec<u8>> {
        let (n, o) = self.inode_at(ino)?;
        let v = self.block(n)?[o..o + self.isz].to_vec();
        if self.csum() && v.iter().any(|&x| x != 0) {
            let (c, extra) = self.inode_sum(ino, &v);
            if le16(&v, 124) != c as u16 || (extra && le16(&v, 130) != (c >> 16) as u16) {
                return Err(Error::Corrupt);
            }
        }
        Ok(v)
    }

    fn put_inode(&mut self, ino: u32, mut v: Vec<u8>) -> R<()> {
        if self.csum() {
            let (c, extra) = self.inode_sum(ino, &v);
            put16(&mut v, 124, c as u16);
            if extra {
                put16(&mut v, 130, (c >> 16) as u16);
            }
        }
        let (n, o) = self.inode_at(ino)?;
        let mut b = self.block(n)?;
        b[o..o + self.isz].copy_from_slice(&v);
        self.set(n, b);
        Ok(())
    }

    fn size(v: &[u8]) -> u64 {
        le32(v, 4) as u64 | (le32(v, 108) as u64) << 32
    }
    fn kind(v: &[u8]) -> u16 {
        le16(v, 0) & 0xF000
    }

    /// L'inode ha una mappa di blocchi (e non, per esempio, il bersaglio di un collegamento).
    fn has_map(&self, v: &[u8]) -> bool {
        let acl = if wide(v, 104, 118, 4) != 0 { self.bs / 512 } else { 0 };
        match Self::kind(v) {
            REG | DIR => true,
            LINK => le32(v, 28) as u64 > acl,
            _ => false,
        }
    }

    /// Tratti di dati e blocchi dell'albero (estensioni o indiretti) di un inode.
    fn map(&mut self, ino: u32, v: &[u8]) -> R<(Vec<Run>, Vec<u64>)> {
        let (mut runs, mut tree) = (Vec::new(), Vec::new());
        if le32(v, 32) & F_OPAQUE != 0 {
            return Err(Error::Unsupported("ext: file compresso, cifrato o nell'inode"));
        }
        if le32(v, 32) & F_EXTENTS != 0 {
            let seed = self.inode_seed(ino, v);
            self.extents(&v[40..100], seed, 5, &mut runs, &mut tree)?;
        } else {
            let apb = self.bs / 4;
            let mut l = 0;
            for i in 0..15 {
                let depth = (i as u32).saturating_sub(11);
                self.indirect(le32(v, 40 + i * 4) as u64, depth, l, &mut runs, &mut tree)?;
                l += apb.pow(depth);
            }
        }
        if runs.iter().any(|r| r.p < self.first || r.p + r.len > self.blocks) || tree.len() as u64 > self.blocks {
            return Err(Error::Corrupt);
        }
        Ok((runs, tree))
    }

    fn extents(&mut self, node: &[u8], seed: u32, max_depth: u16, runs: &mut Vec<Run>, tree: &mut Vec<u64>) -> R<()> {
        let (n, depth) = (le16(node, 2) as usize, le16(node, 6));
        if le16(node, 0) != 0xF30A || 12 + n * 12 > node.len() || depth > max_depth {
            return Err(Error::Corrupt);
        }
        for e in node[12..12 + n * 12].chunks(12) {
            if depth == 0 {
                let len = le16(e, 4) as u64;
                let init = len <= 32768;
                let len = if init { len } else { len - 32768 };
                runs.push(Run { l: le32(e, 0) as u64, p: (le16(e, 6) as u64) << 32 | le32(e, 8) as u64, len, init });
            } else {
                let at = le32(e, 4) as u64 | (le16(e, 8) as u64) << 32;
                let b = self.block(at)?;
                let tail = 12 + le16(&b, 4) as usize * 12;
                if self.csum() && (tail + 4 > b.len() || crc32c(seed, &b[..tail]) != le32(&b, tail)) {
                    return Err(Error::Corrupt);
                }
                tree.push(at);
                self.extents(&b, seed, depth - 1, runs, tree)?;
            }
        }
        Ok(())
    }

    fn indirect(&mut self, at: u64, depth: u32, l: u64, runs: &mut Vec<Run>, tree: &mut Vec<u64>) -> R<()> {
        if at == 0 {
            return Ok(());
        }
        if depth == 0 {
            match runs.last_mut() {
                Some(r) if r.p + r.len == at && r.l + r.len == l => r.len += 1,
                _ => runs.push(Run { l, p: at, len: 1, init: true }),
            }
            return Ok(());
        }
        let b = self.block(at)?;
        tree.push(at);
        let step = (self.bs / 4).pow(depth - 1);
        for i in 0..self.bs / 4 {
            self.indirect(le32(&b, i as usize * 4) as u64, depth - 1, l + i * step, runs, tree)?;
        }
        Ok(())
    }

    /// Costruisce l'albero delle estensioni di `runs` nell'inode (profondità 0 o 1) e ne conta i blocchi.
    fn set_map(&mut self, ino: u32, v: &mut [u8], runs: &[Run], goal: u64) -> R<()> {
        let mut ents: Vec<[u8; 12]> = Vec::new();
        for r in runs {
            let mut e = [0u8; 12];
            put32(&mut e, 0, r.l as u32);
            put16(&mut e, 4, r.len as u16 + if r.init { 0 } else { 32768 });
            put16(&mut e, 6, (r.p >> 32) as u16);
            put32(&mut e, 8, r.p as u32);
            ents.push(e);
        }
        let node = |ents: &[[u8; 12]], max: usize, depth: u16, out: &mut [u8]| {
            out.fill(0);
            put16(out, 0, 0xF30A);
            put16(out, 2, ents.len() as u16);
            put16(out, 4, max as u16);
            put16(out, 6, depth);
            out[12..12 + ents.len() * 12].copy_from_slice(&ents.concat());
        };
        let mut blocks = runs.iter().map(|r| r.len).sum::<u64>();
        let mut root = [0u8; 60];
        if ents.len() <= 4 {
            node(&ents, 4, 0, &mut root);
        } else {
            let per = (self.bs as usize - 12) / 12;
            if ents.len() > 4 * per {
                return Err(Error::Full);
            }
            let seed = self.inode_seed(ino, v);
            let mut idx = Vec::new();
            for leaf in ents.chunks(per) {
                let at = self.alloc(1, goal)?[0].0;
                let mut b = vec![0u8; self.bs as usize];
                node(leaf, per, 0, &mut b);
                if self.csum() {
                    let c = crc32c(seed, &b[..12 + per * 12]);
                    put32(&mut b, 12 + per * 12, c);
                }
                self.set(at, b);
                let mut e = [0u8; 12];
                e[..4].copy_from_slice(&leaf[0][..4]);
                put32(&mut e, 4, at as u32);
                put16(&mut e, 8, (at >> 32) as u16);
                idx.push(e);
                blocks += 1;
            }
            node(&idx, 4, 1, &mut root);
        }
        v[40..100].copy_from_slice(&root);
        let flags = le32(v, 32) & !F_HUGE | F_EXTENTS;
        put32(v, 32, flags);
        let sectors = (blocks + (wide(v, 104, 118, 4) != 0) as u64) * (self.bs / 512);
        put32(v, 28, sectors as u32);
        put16(v, 116, (sectors >> 32) as u16);
        Ok(())
    }

    /// Libera dati e albero.
    fn free_map(&mut self, ino: u32, v: &[u8]) -> R<()> {
        if self.has_map(v) {
            let (runs, tree) = self.map(ino, v)?;
            for r in runs {
                self.free(r.p, r.len)?;
            }
            for b in tree {
                self.free(b, 1)?;
            }
        }
        Ok(())
    }

    fn new_inode(&mut self, parent: u32, mode: u16) -> R<(u32, Vec<u8>)> {
        let goal = (parent as u64 - 1) / self.ipg;
        let first_ino = le32(&self.sb()?, 84) as u64;
        for k in 0..self.groups {
            let g = (goal + k) % self.groups;
            let mut d = self.desc(g)?;
            if wide(&d, 14, 46, 2) == 0 {
                continue;
            }
            let ib = wide(&d, 4, 36, 4);
            let uninit = le16(&d, 18) as u64 & INODE_UNINIT != 0;
            let mut bm = if uninit { vec![0u8; self.bs as usize] } else { self.inode_bitmap(&d)? };
            if uninit {
                (self.ipg..self.bs * 8).for_each(|i| set_bit(&mut bm, i, true));
            }
            let Some(i) = (0..self.ipg).find(|&i| !bit(&bm, i) && g * self.ipg + i + 1 >= first_ino) else { continue };
            let ino = (g * self.ipg + i + 1) as u32;
            // Un inode in uso dato per libero sarebbe una bitmap rotta.
            let (n, o) = self.inode_at(ino)?;
            if !uninit && le16(&self.block(n)?, o + 26) != 0 {
                return Err(Error::Corrupt);
            }
            set_bit(&mut bm, i, true);
            let flags = le16(&d, 18) & !(INODE_UNINIT as u16);
            put16(&mut d, 18, flags);
            bump(&mut d, 14, 46, -1);
            if mode & 0xF000 == DIR {
                bump(&mut d, 16, 48, 1);
            }
            if self.csum() {
                let unused = wide(&d, 28, 50, 2).min(self.ipg - i - 1);
                set_wide(&mut d, 28, 50, 2, unused);
                let c = crc32c(self.seed, &bm[..self.ipg as usize / 8]);
                set_wide(&mut d, 26, 58, 2, c as u64);
            }
            self.set(ib, bm);
            self.put_desc(g, d)?;
            let mut sb = self.sb()?;
            let free = le32(&sb, 16).checked_sub(1).ok_or(Error::Corrupt)?;
            put32(&mut sb, 16, free);
            self.put_sb(sb)?;
            let mut v = vec![0u8; self.isz];
            put16(&mut v, 0, mode);
            for o in [8, 12, 16] {
                put32(&mut v, o, self.now);
            }
            put16(&mut v, 26, 1);
            put32(&mut v, 32, F_EXTENTS);
            put32(&mut v, 100, self.now ^ ino.wrapping_mul(0x9E37_79B1));
            if self.isz > 128 {
                put16(&mut v, 128, 32.min(self.isz - 128) as u16);
            }
            put16(&mut v, 40, 0xF30A);
            put16(&mut v, 44, 4);
            return Ok((ino, v));
        }
        Err(Error::Full)
    }

    /// Toglie un riferimento; senza più riferimenti libera blocchi, attributi e inode.
    fn release(&mut self, ino: u32) -> R<()> {
        let mut v = self.inode(ino)?;
        let dir = Self::kind(&v) == DIR;
        let links = le16(&v, 26);
        if !dir && links > 1 {
            put16(&mut v, 26, links - 1);
            put32(&mut v, 12, self.now);
            return self.put_inode(ino, v);
        }
        self.free_map(ino, &v)?;
        let acl = wide(&v, 104, 118, 4);
        if acl != 0 {
            let mut b = self.block(acl)?;
            let refs = le32(&b, 4);
            if le32(&b, 0) != 0xEA02_0000 || refs == 0 {
                return Err(Error::Corrupt);
            }
            if refs == 1 {
                self.free(acl, 1)?;
            } else {
                put32(&mut b, 4, refs - 1);
                if self.csum() {
                    put32(&mut b, 16, 0);
                    let c = crc32c(crc32c(self.seed, &acl.to_le_bytes()), &b);
                    put32(&mut b, 16, c);
                }
                self.set(acl, b);
            }
        }
        let g = (ino as u64 - 1) / self.ipg;
        let mut d = self.desc(g)?;
        let ib = wide(&d, 4, 36, 4);
        let mut bm = self.inode_bitmap(&d)?;
        if !bit(&bm, (ino as u64 - 1) % self.ipg) {
            return Err(Error::Corrupt);
        }
        set_bit(&mut bm, (ino as u64 - 1) % self.ipg, false);
        bump(&mut d, 14, 46, 1);
        if dir {
            bump(&mut d, 16, 48, -1);
        }
        if self.csum() {
            let c = crc32c(self.seed, &bm[..self.ipg as usize / 8]);
            set_wide(&mut d, 26, 58, 2, c as u64);
        }
        self.set(ib, bm);
        self.put_desc(g, d)?;
        let mut sb = self.sb()?;
        let free = le32(&sb, 16) + 1;
        put32(&mut sb, 16, free);
        self.put_sb(sb)?;
        self.put_inode(ino, vec![0u8; self.isz])
    }

    // ---- Cartelle ----

    /// Blocchi di una cartella, in ordine.
    fn dir_blocks(&mut self, ino: u32) -> R<Vec<u64>> {
        let v = self.inode(ino)?;
        if Self::kind(&v) != DIR {
            return Err(Error::NotDir);
        }
        let (mut runs, _) = self.map(ino, &v)?;
        runs.sort_unstable_by_key(|r| r.l);
        Ok(runs.iter().filter(|r| r.init).flat_map(|r| r.p..r.p + r.len).collect())
    }

    /// Voci di un blocco di cartella.
    fn dirents(b: &[u8]) -> R<Vec<Dirent<'_>>> {
        let (mut o, mut out) = (0, Vec::new());
        while o < b.len() {
            if o + 8 > b.len() {
                return Err(Error::Corrupt);
            }
            let (len, n) = (le16(b, o + 4) as usize, b[o + 6] as usize);
            if len < 8 || len % 4 != 0 || o + len > b.len() || 8 + n > len {
                return Err(Error::Corrupt);
            }
            out.push((o, len, le32(b, o), &b[o + 8..o + 8 + n]));
            o += len;
        }
        Ok(out)
    }

    /// Tutte le voci vere di una cartella: (inode, nome).
    fn entries(&mut self, ino: u32) -> R<Vec<(u32, Vec<u8>)>> {
        let mut out = Vec::new();
        for n in self.dir_blocks(ino)? {
            let b = self.block(n)?;
            out.extend(Self::dirents(&b)?.iter().filter(|e| e.2 != 0).map(|e| (e.2, e.3.to_vec())));
        }
        Ok(out)
    }

    fn find(&mut self, dir: u32, name: &[u8]) -> R<Option<u32>> {
        Ok(self.entries(dir)?.into_iter().find(|e| e.1 == name).map(|e| e.0))
    }

    /// Byte di coda con il checksum in ogni blocco di cartella.
    fn tail(&self) -> usize {
        if self.csum() { 12 } else { 0 }
    }
    fn dir_sum_ok(&mut self, ino: u32, b: &[u8]) -> R<bool> {
        let v = self.inode(ino)?;
        let at = b.len() - 12;
        Ok(!self.csum() || (b[at + 7] == 0xDE && crc32c(self.inode_seed(ino, &v), &b[..at]) == le32(b, at + 8)))
    }
    fn put_dir(&mut self, ino: u32, n: u64, mut b: Vec<u8>) -> R<()> {
        if self.csum() {
            let v = self.inode(ino)?;
            let at = b.len() - 12;
            b[at..].copy_from_slice(&[0, 0, 0, 0, 12, 0, 0, 0xDE, 0, 0, 0, 0]);
            let c = crc32c(self.inode_seed(ino, &v), &b[..at]);
            put32(&mut b, at + 8, c);
        }
        self.set(n, b);
        Ok(())
    }

    /// Una cartella con indice (htree) torna lineare prima di cambiarla: i blocchi di indice
    /// diventano blocchi vuoti qualsiasi (`e2fsck -D` può rifare l'indice).
    fn linearize(&mut self, ino: u32) -> R<()> {
        let mut v = self.inode(ino)?;
        if le32(&v, 32) & F_INDEX == 0 {
            return Ok(());
        }
        let (bs, end) = (self.bs as usize, self.bs as usize - self.tail());
        for (i, n) in self.dir_blocks(ino)?.into_iter().enumerate() {
            let mut b = self.block(n)?;
            if i == 0 {
                put16(&mut b, 16, (end - 12) as u16);
            } else if le32(&b, 0) == 0 && le16(&b, 4) as usize == bs {
                put16(&mut b, 4, end as u16);
                b[6] = 0;
            } else {
                continue;
            }
            self.put_dir(ino, n, b)?;
        }
        let flags = le32(&v, 32) & !F_INDEX;
        put32(&mut v, 32, flags);
        self.put_inode(ino, v)
    }

    fn dir_add(&mut self, dir: u32, name: &[u8], ino: u32, mode: u16) -> R<()> {
        self.linearize(dir)?;
        let ftype = match mode & 0xF000 {
            REG => 1,
            DIR => 2,
            0x2000 => 3,
            0x6000 => 4,
            0x1000 => 5,
            0xC000 => 6,
            LINK => 7,
            _ => 0,
        };
        let need = (8 + name.len() + 3) & !3;
        let end = self.bs as usize - self.tail();
        let write = |b: &mut [u8], o: usize, len: usize| {
            put32(b, o, ino);
            put16(b, o + 4, len as u16);
            b[o + 6] = name.len() as u8;
            b[o + 7] = ftype;
            b[o + 8..o + 8 + name.len()].copy_from_slice(name);
        };
        for n in self.dir_blocks(dir)? {
            let mut b = self.block(n)?;
            if !self.dir_sum_ok(dir, &b)? {
                return Err(Error::Corrupt);
            }
            let spot = Self::dirents(&b[..end])?.iter().find_map(|&(o, len, i, nm)| {
                let used = if i == 0 { 0 } else { (8 + nm.len() + 3) & !3 };
                (len - used >= need).then_some((o, len, used))
            });
            if let Some((o, len, used)) = spot {
                if used > 0 {
                    put16(&mut b, o + 4, used as u16);
                }
                write(&mut b, o + used, len - used);
                return self.put_dir(dir, n, b);
            }
        }
        // Nessun posto: un blocco in più.
        let mut v = self.inode(dir)?;
        let (mut runs, tree) = self.map(dir, &v)?;
        let goal = (dir as u64 - 1) / self.ipg;
        let at = self.alloc(1, goal)?[0].0;
        let l = Self::size(&v) / self.bs;
        runs.sort_unstable_by_key(|r| r.l);
        match runs.last_mut() {
            Some(r) if r.init && r.p + r.len == at && r.l + r.len == l && r.len < 32768 => r.len += 1,
            _ => runs.push(Run { l, p: at, len: 1, init: true }),
        }
        for t in tree {
            self.free(t, 1)?;
        }
        self.set_map(dir, &mut v, &runs, goal)?;
        put32(&mut v, 4, ((l + 1) * self.bs) as u32);
        self.put_inode(dir, v)?;
        let mut b = vec![0u8; self.bs as usize];
        write(&mut b, 0, end);
        self.put_dir(dir, at, b)
    }

    /// Cambia la voce `name`: `Some(inode)` la ripunta, `None` la toglie.
    fn dir_set(&mut self, dir: u32, name: &[u8], to: Option<u32>) -> R<()> {
        if name == b".." {
            self.linearize(dir)?;
        }
        let end = self.bs as usize - self.tail();
        for n in self.dir_blocks(dir)? {
            let mut b = self.block(n)?;
            // I blocchi di indice non hanno voci con questo nome: si saltano.
            let ents = Self::dirents(&b)?;
            let Some(i) = ents.iter().position(|e| e.2 != 0 && e.3 == name) else { continue };
            let (o, len) = (ents[i].0, ents[i].1);
            let prev = i.checked_sub(1).map(|p| (ents[p].0, ents[p].1));
            if !self.dir_sum_ok(dir, &b)? || o >= end {
                return Err(Error::Corrupt);
            }
            match (to, prev) {
                (Some(ino), _) => put32(&mut b, o, ino),
                (None, Some((po, plen))) => put16(&mut b, po + 4, (plen + len) as u16),
                (None, None) => put32(&mut b, o, 0),
            }
            return self.put_dir(dir, n, b);
        }
        Err(Error::NotFound)
    }

    /// Conto dei riferimenti di una cartella (con dir_nlink oltre 65000 resta 1).
    fn dir_links(&mut self, ino: u32, delta: i32) -> R<()> {
        let mut v = self.inode(ino)?;
        let n = le16(&v, 26) as i32;
        let new = match n + delta {
            _ if n == 1 && self.rocompat & RO_DIR_NLINK != 0 => 1,
            x if x >= 65000 && self.rocompat & RO_DIR_NLINK != 0 => 1,
            x if x >= 65000 => return Err(Error::Full),
            x => x,
        };
        put16(&mut v, 26, new as u16);
        put32(&mut v, 12, self.now);
        put32(&mut v, 16, self.now);
        self.put_inode(ino, v)
    }

    // ---- Percorsi e transazioni ----

    fn parts(path: &str) -> R<Vec<&[u8]>> {
        let v: Vec<&[u8]> = path.split('/').filter(|p| !p.is_empty()).map(str::as_bytes).collect();
        if v.iter().any(|p| p.len() > 255 || p.contains(&0) || *p == b"." || *p == b"..") {
            return Err(Error::Name);
        }
        Ok(v)
    }

    fn walk(&mut self, parts: &[&[u8]]) -> R<u32> {
        let mut ino = ROOT;
        for p in parts {
            ino = self.find(ino, p)?.ok_or(Error::NotFound)?;
        }
        Ok(ino)
    }

    /// Cartella che contiene `path`, da modificare, e il nome.
    fn parent<'a>(&mut self, path: &'a str) -> R<(u32, &'a [u8])> {
        let parts = Self::parts(path)?;
        let (name, up) = parts.split_last().ok_or(Error::Name)?;
        let dir = self.walk(up)?;
        let v = self.inode(dir)?;
        if Self::kind(&v) != DIR {
            return Err(Error::NotDir);
        }
        if le32(&v, 32) & (F_LOCKED | F_OPAQUE | 0x4000_0000) != 0 {
            return Err(Error::Unsupported("ext: cartella protetta, cifrata o senza maiuscole"));
        }
        Ok((dir, name))
    }

    fn unlocked(&mut self, ino: u32) -> R<Vec<u8>> {
        let v = self.inode(ino)?;
        if le32(&v, 32) & F_LOCKED != 0 {
            return Err(Error::Unsupported("ext: file protetto (immutabile o solo aggiunta)"));
        }
        Ok(v)
    }

    /// Esegue `f` come un'unica transazione: tutta o niente.
    fn tx(&mut self, f: impl FnOnce(&mut Self) -> R<()>) -> R<()> {
        if let Some(why) = self.ro {
            return Err(Error::ReadOnly(why));
        }
        let done = f(self).and_then(|()| self.commit());
        self.dirty.clear();
        done
    }

    /// Dove andrebbe il file: cartella, nome e l'inode che sostituisce.
    fn place<'a>(&mut self, path: &'a str, replace: bool) -> R<(u32, &'a [u8], Old)> {
        let (dir, name) = self.parent(path)?;
        let old = match self.find(dir, name)? {
            None => None,
            Some(i) => {
                let v = self.unlocked(i)?;
                match Self::kind(&v) {
                    REG if replace => Some((i, v)),
                    REG => return Err(Error::Exists),
                    DIR => return Err(Error::IsDir),
                    _ => return Err(Error::Unsupported("ext: non è un file normale")),
                }
            }
        };
        Ok((dir, name, old))
    }

    fn writable(&self) -> R<()> {
        self.ro.map_or(Ok(()), |w| Err(Error::ReadOnly(w)))
    }

    fn fits(&self, size: u64) -> R<()> {
        if size >= 1 << 31 && self.rocompat & RO_LARGE == 0 {
            return Err(Error::Unsupported("ext: file oltre 2 GiB senza large_file"));
        }
        Ok(())
    }

    /// Scrive blocchi interi nei tratti del file, da `off`.
    fn put_data(&mut self, runs: &[(u64, u64)], off: u64, data: &[u8]) -> R<()> {
        let (mut start, mut done) = (0, 0);
        for &(p, len) in runs {
            let end = start + len * self.bs;
            let pos = off + done as u64;
            if done < data.len() && pos < end {
                let k = (end - pos).min((data.len() - done) as u64) as usize;
                if let Err(e) = self.disk.write(p * self.bs + pos - start, &data[done..done + k]) {
                    self.ro = Some(Why::Dirty);
                    return Err(e);
                }
                done += k;
            }
            start = end;
        }
        Ok(())
    }

    fn extend(&mut self, o: &mut Open, data: &[u8]) -> R<()> {
        let bs = self.bs as usize;
        let mut at = o.size - o.buf.len() as u64;
        o.size += data.len() as u64;
        let head = if o.buf.is_empty() { 0 } else { (bs - o.buf.len()).min(data.len()) };
        let (head, mut rest) = data.split_at(head);
        o.buf.extend_from_slice(head);
        if o.buf.len() == bs {
            self.put_data(&o.runs, at, &o.buf)?;
            at += self.bs;
            o.buf.clear();
        }
        if o.buf.is_empty() {
            let whole;
            (whole, rest) = rest.split_at(rest.len() / bs * bs);
            self.put_data(&o.runs, at, whole)?;
            o.buf.extend_from_slice(rest);
        }
        Ok(())
    }

    /// Il file compare: blocchi segnati, inode e voce in una sola transazione.
    fn publish(&mut self, o: &Open) -> R<()> {
        let (dir, name, old) = self.place(&o.path, o.replace)?;
        let mut runs = Vec::new();
        let mut l = 0;
        for &(p, len) in &o.runs {
            self.mark_blocks(p, len, true)?;
            runs.push(Run { l, p, len, init: true });
            l += len;
        }
        let new = old.is_none();
        let (ino, mut v) = match old {
            Some(x) => {
                self.free_map(x.0, &x.1)?;
                x
            }
            None => self.new_inode(dir, REG | 0o644)?,
        };
        self.set_map(ino, &mut v, &runs, (ino as u64 - 1) / self.ipg)?;
        put32(&mut v, 4, o.size as u32);
        put32(&mut v, 108, (o.size >> 32) as u32);
        put32(&mut v, 12, self.now);
        put32(&mut v, 16, self.now);
        self.put_inode(ino, v)?;
        if new {
            self.dir_add(dir, name, ino, REG)?;
        }
        Ok(())
    }

    fn do_mkdir(&mut self, path: &str) -> R<()> {
        let (dir, name) = self.parent(path)?;
        if self.find(dir, name)?.is_some() {
            return Err(Error::Exists);
        }
        let (ino, mut v) = self.new_inode(dir, DIR | 0o755)?;
        let goal = (ino as u64 - 1) / self.ipg;
        let at = self.alloc(1, goal)?[0].0;
        self.set_map(ino, &mut v, &[Run { l: 0, p: at, len: 1, init: true }], goal)?;
        put32(&mut v, 4, self.bs as u32);
        put16(&mut v, 26, 2);
        self.put_inode(ino, v)?;
        let mut b = vec![0u8; self.bs as usize];
        let end = b.len() - self.tail();
        for (o, i, len, n) in [(0, ino, 12, &b"."[..]), (12, dir, end - 12, b"..")] {
            put32(&mut b, o, i);
            put16(&mut b, o + 4, len as u16);
            b[o + 6] = n.len() as u8;
            b[o + 7] = 2;
            b[o + 8..o + 8 + n.len()].copy_from_slice(n);
        }
        self.put_dir(ino, at, b)?;
        self.dir_add(dir, name, ino, DIR)?;
        self.dir_links(dir, 1)
    }

    fn empty_dir(&mut self, ino: u32) -> R<bool> {
        Ok(self.entries(ino)?.iter().all(|e| e.1 == b"." || e.1 == b".."))
    }

    fn do_remove(&mut self, path: &str) -> R<()> {
        let (dir, name) = self.parent(path)?;
        let ino = self.find(dir, name)?.ok_or(Error::NotFound)?;
        let v = self.unlocked(ino)?;
        let is_dir = Self::kind(&v) == DIR;
        if is_dir && !self.empty_dir(ino)? {
            return Err(Error::NotEmpty);
        }
        self.dir_set(dir, name, None)?;
        self.dir_links(dir, -(is_dir as i32))?;
        self.release(ino)
    }

    fn do_rename(&mut self, from: &str, to: &str) -> R<()> {
        let (a, b) = (Self::parts(from)?, Self::parts(to)?);
        let (fd, fname) = self.parent(from)?;
        let ino = self.find(fd, fname)?.ok_or(Error::NotFound)?;
        if a == b {
            return Ok(());
        }
        if b.starts_with(&a) {
            return Err(Error::Unsupported("ext: cartella dentro sé stessa"));
        }
        let (td, tname) = self.parent(to)?;
        let mut v = self.unlocked(ino)?;
        let is_dir = Self::kind(&v) == DIR;
        match self.find(td, tname)? {
            // Due nomi dello stesso file: non c'è nulla da fare.
            Some(x) if x == ino => return Ok(()),
            Some(x) => {
                if is_dir || Self::kind(&self.unlocked(x)?) == DIR {
                    return Err(Error::Exists);
                }
                self.dir_set(td, tname, None)?;
                self.release(x)?;
            }
            None => {}
        }
        self.dir_add(td, tname, ino, le16(&v, 0))?;
        self.dir_set(fd, fname, None)?;
        if is_dir && fd != td {
            self.dir_set(ino, b"..", Some(td))?;
            v = self.inode(ino)?;
        }
        put32(&mut v, 12, self.now);
        self.put_inode(ino, v)?;
        let moved = (is_dir && fd != td) as i32;
        self.dir_links(fd, -moved)?;
        self.dir_links(td, moved)
    }
}

/// Una voce di [`Ext::tree`]: percorso dalla radice (senza `/` davanti), inode, tipo e permessi come in `st_mode`, byte,
/// ora di modifica (secondi) e, per un collegamento, dove porta.
pub struct Node {
    pub path: String,
    pub ino: u32,
    pub mode: u16,
    pub size: u64,
    pub mtime: u32,
    pub to: String,
}

impl<D: Disk> Ext<D> {
    /// Tutto quello che c'è sotto la radice, le cartelle prima di quello che contengono. Per chi monta il volume in sola
    /// lettura e gli servono anche permessi e collegamenti (le immagini di Android).
    pub fn tree(&mut self) -> R<Vec<Node>> {
        let mut out = Vec::new();
        let mut todo = vec![(ROOT, String::new())];
        while let Some((dir, at)) = todo.pop() {
            for (ino, name) in self.entries(dir)? {
                if name == b"." || name == b".." {
                    continue;
                }
                let v = self.inode(ino)?;
                let path = alloc::format!("{at}{}", String::from_utf8_lossy(&name));
                let (mode, size) = (le16(&v, 0), Self::size(&v));
                let mut to = Vec::new();
                match Self::kind(&v) {
                    // Più di così: un anello di cartelle in un volume guasto.
                    DIR if out.len() < 1 << 20 => todo.push((ino, alloc::format!("{path}/"))),
                    DIR => return Err(Error::Corrupt),
                    LINK if size <= 4096 => {
                        to = vec![0; size as usize];
                        // Corto sta nell'inode stesso, lungo in un blocco.
                        if self.has_map(&v) {
                            self.read_at(ino, 0, &mut to)?;
                        } else {
                            to.copy_from_slice(v.get(40..40 + size as usize).ok_or(Error::Corrupt)?);
                        }
                    }
                    _ => {}
                }
                out.push(Node { path, ino, mode, size, mtime: le32(&v, 16), to: String::from_utf8_lossy(&to).into() });
            }
        }
        Ok(out)
    }

    /// Come `read`, di un inode di [`Ext::tree`].
    pub fn read_at(&mut self, ino: u32, off: u64, buf: &mut [u8]) -> R<usize> {
        let v = self.inode(ino)?;
        match Self::kind(&v) {
            REG | LINK => {}
            DIR => return Err(Error::IsDir),
            _ => return Err(Error::Unsupported("ext: file speciale")),
        }
        let n = Self::size(&v).saturating_sub(off).min(buf.len() as u64) as usize;
        let buf = &mut buf[..n];
        buf.fill(0);
        let (runs, _) = self.map(ino, &v)?;
        for r in runs.iter().filter(|r| r.init) {
            let (start, end) = ((r.l * self.bs).max(off), ((r.l + r.len) * self.bs).min(off + n as u64));
            if start < end {
                let at = r.p * self.bs + (start - r.l * self.bs);
                let part = &mut buf[(start - off) as usize..(end - off) as usize];
                self.disk.read(at, part)?;
                // Con data=journal i dati stanno ancora solo nel registro riletto.
                for (&n, b) in self.dirty.range(at / self.bs..(at + end - start).div_ceil(self.bs)) {
                    let (from, to) = ((n * self.bs).max(at), ((n + 1) * self.bs).min(at + end - start));
                    part[(from - at) as usize..(to - at) as usize].copy_from_slice(&b[(from - n * self.bs) as usize..(to - n * self.bs) as usize]);
                }
            }
        }
        Ok(n)
    }
}

impl<D: Disk> Fs for Ext<D> {
    fn info(&mut self) -> R<Info> {
        let sb = self.sb()?;
        let label = &sb[120..136];
        let n = label.iter().position(|&c| c == 0).unwrap_or(16);
        let kind = if self.incompat & (I_EXTENTS | I_64BIT) != 0 { "ext4" } else if self.compat & C_JOURNAL != 0 { "ext3" } else { "ext2" };
        Ok(Info { kind, label: String::from_utf8_lossy(&label[..n]).into(), total: self.blocks * self.bs, free: (self.sb_free(&sb) - self.held()) * self.bs, read_only: self.ro })
    }

    fn list(&mut self, path: &str) -> R<Vec<Entry>> {
        let dir = self.walk(&Self::parts(path)?)?;
        let mut out = Vec::new();
        for (ino, name) in self.entries(dir)? {
            if name == b"." || name == b".." {
                continue;
            }
            let v = self.inode(ino)?;
            let is_dir = Self::kind(&v) == DIR;
            out.push(Entry { name: String::from_utf8_lossy(&name).into(), is_dir, size: if is_dir { 0 } else { Self::size(&v) } });
        }
        Ok(out)
    }

    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> R<usize> {
        let ino = self.walk(&Self::parts(path)?)?;
        if Self::kind(&self.inode(ino)?) == LINK {
            return Err(Error::Unsupported("ext: collegamento"));
        }
        self.read_at(ino, off, buf)
    }

    fn write(&mut self, path: &str, data: &[u8]) -> R<()> {
        let h = self.create(path, true, Some(data.len() as u64))?;
        let r = self.append(h, data);
        let end = self.close(h, r.is_ok());
        r.and(end)
    }
    fn create(&mut self, path: &str, replace: bool, size: Option<u64>) -> R<u64> {
        self.writable()?;
        if self.open.is_some() {
            return Err(Error::Busy);
        }
        let dir = self.place(path, replace)?.0;
        let size = size.unwrap_or(0);
        self.fits(size)?;
        let sb = self.sb()?;
        if size.div_ceil(self.bs) > self.sb_free(&sb).saturating_sub(le32(&sb, 8) as u64) {
            return Err(Error::Full);
        }
        self.handles += 1;
        let (h, path, goal) = (self.handles, path.into(), (dir as u64 - 1) / self.ipg);
        self.open = Some(Open { h, path, replace, size: 0, goal, runs: Vec::new(), buf: Vec::new() });
        Ok(h)
    }
    fn append(&mut self, h: u64, data: &[u8]) -> R<()> {
        self.writable()?;
        let o = self.open.as_ref().filter(|o| o.h == h).ok_or(Error::NotFound)?;
        let (size, goal) = (o.size + data.len() as u64, o.goal);
        self.fits(size)?;
        let want = size.div_ceil(self.bs) - self.held();
        // Si scelgono i blocchi e si butta la bitmap: si segnano solo alla chiusura.
        let got = self.alloc(want, goal);
        self.dirty.clear();
        let got = got?;
        let mut o = self.open.take().ok_or(Error::NotFound)?;
        for (p, len) in got {
            match o.runs.last_mut() {
                Some(r) if r.0 + r.1 == p && r.1 + len <= 32768 => r.1 += len,
                _ => o.runs.push((p, len)),
            }
        }
        let r = self.extend(&mut o, data);
        self.open = Some(o);
        r
    }
    fn close(&mut self, h: u64, keep: bool) -> R<()> {
        let mut o = self.open.take_if(|o| o.h == h).ok_or(Error::NotFound)?;
        if !keep {
            return Ok(());
        }
        self.writable()?;
        if !o.buf.is_empty() {
            let at = o.size - o.buf.len() as u64;
            o.buf.resize(self.bs as usize, 0);
            self.put_data(&o.runs, at, &o.buf)?;
        }
        self.tx(|e| e.publish(&o))
    }
    fn mkdir(&mut self, path: &str) -> R<()> {
        self.tx(|e| e.do_mkdir(path))
    }
    fn remove(&mut self, path: &str) -> R<()> {
        self.tx(|e| e.do_remove(path))
    }
    fn rename(&mut self, from: &str, to: &str) -> R<()> {
        self.tx(|e| e.do_rename(from, to))
    }
}
