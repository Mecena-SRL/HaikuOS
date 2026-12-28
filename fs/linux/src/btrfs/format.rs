//! Un Btrfs vuoto, come `mkfs.btrfs -O ^free-space-tree`: metadati in doppia copia (DUP), alberi
//! di un blocco solo, nessun pezzo di dati (il kernel lo crea quando serve).

use super::{name_hash, MAGIC, SB_AT};
use crate::{crc32c, R};
use alloc::vec;
use alloc::vec::Vec;
use haiku_vol::{Disk, Error};

const NODE: usize = 16384;
const MIB: u64 = 1 << 20;
/// Pezzo di sistema e dei metadati: (logico, lunghezza, tipo | DUP, due copie fisiche).
const SYS: (u64, u64, u64, [u64; 2]) = (MIB, 4 * MIB, 2 | 0x20, [MIB, 5 * MIB]);
const META: (u64, u64, u64, [u64; 2]) = (9 * MIB, 32 * MIB, 4 | 0x20, [9 * MIB, 41 * MIB]);
const GEN: u64 = 1;

/// Una voce: (chiave, contenuto). Il contenuto si compone un campo alla volta.
type Item = ((u64, u8, u64), Vec<u8>);

#[derive(Default)]
struct B(Vec<u8>);
impl B {
    fn n(mut self, v: u64, len: usize) -> B {
        self.0.extend_from_slice(&v.to_le_bytes()[..len]);
        self
    }
    fn q(self, v: u64) -> B {
        self.n(v, 8)
    }
    fn raw(mut self, v: &[u8]) -> B {
        self.0.extend_from_slice(v);
        self
    }
    /// Zeri fino alla lunghezza `len`.
    fn to(mut self, len: usize) -> B {
        self.0.resize(len, 0);
        self
    }
}

fn put(b: &mut [u8], o: usize, v: &[u8]) {
    b[o..o + v.len()].copy_from_slice(v);
}

fn seal(b: &mut [u8]) {
    let c = !crc32c(!0, &b[32..]);
    put(b, 0, &c.to_le_bytes());
}

fn leaf(fsid: &[u8], chunk_uuid: &[u8], at: u64, owner: u64, mut items: Vec<Item>) -> Vec<u8> {
    items.sort_by_key(|i| i.0);
    let mut b = vec![0; NODE];
    put(&mut b, 32, fsid);
    put(&mut b, 48, &at.to_le_bytes());
    put(&mut b, 56, &(1u64 | 1 << 56).to_le_bytes()); // scritto, riferimenti nuovo stile
    put(&mut b, 64, chunk_uuid);
    put(&mut b, 80, &GEN.to_le_bytes());
    put(&mut b, 88, &owner.to_le_bytes());
    put(&mut b, 96, &(items.len() as u32).to_le_bytes());
    let mut end = NODE;
    for (i, ((obj, kind, off), data)) in items.into_iter().enumerate() {
        end -= data.len();
        put(&mut b, end, &data);
        let k = B::default().q(obj).n(kind as u64, 1).q(off).n((end - 101) as u64, 4).n(data.len() as u64, 4);
        put(&mut b, 101 + i * 25, &k.0);
    }
    seal(&mut b);
    b
}

/// Inode di una cartella vuota.
fn dir_inode() -> B {
    B::default().q(GEN).q(0).q(0).q(NODE as u64).q(0).n(1, 4).q(0).n(0o40755, 4).to(160)
}

pub fn format<D: Disk>(disk: &mut D, label: &str, serial: u64) -> R<()> {
    if label.len() > 255 || label.contains(['\0', '/']) {
        return Err(Error::Name);
    }
    let total = disk.len() / 4096 * 4096;
    if total < 128 * MIB {
        return Err(Error::Full);
    }
    // Tre uuid diversi ricavati dal numero di serie.
    let uuid = |k: u8| {
        let mut u = [0; 16];
        for (i, c) in u.chunks_mut(4).enumerate() {
            c.copy_from_slice(&crc32c(!(i as u32) ^ (k as u32) << 8, &serial.to_le_bytes()).to_le_bytes());
        }
        u[..8].iter_mut().zip(serial.to_le_bytes()).for_each(|(a, b)| *a ^= b);
        u
    };
    let (fsid, chunk_uuid, dev_uuid) = (uuid(1), uuid(2), uuid(3));
    let used = 2 * (SYS.1 + META.1);
    let dev_item = B::default().q(1).q(total).q(used).n(4096, 4).n(4096, 4).n(4096, 4).q(0).q(0).q(0).n(0, 4).n(0, 2).raw(&dev_uuid).raw(&fsid).0;
    let chunk_item = |c: (u64, u64, u64, [u64; 2])| {
        let io = if c.0 == SYS.0 { 4096 } else { 65536 };
        let head = B::default().q(c.1).q(2).q(65536).q(c.2).n(io, 4).n(io, 4).n(4096, 4).n(2, 2).n(1, 2);
        c.3.iter().fold(head, |b, &p| b.q(1).q(p).raw(&dev_uuid)).0
    };

    // Gli alberi: il primo nel pezzo di sistema, gli altri in fila in quello dei metadati.
    let chunk_at = SYS.0;
    let at = |i: u64| META.0 + i * NODE as u64;
    let (root_at, extent_at) = (at(0), at(1));
    // (albero, blocco, ha una cartella radice)
    let others = [(4u64, at(2), false), (5, at(3), true), (7, at(4), false), (u64::MAX - 8, at(5), true)];
    let dir = || vec![((256, 1, 0), dir_inode().0), ((256, 12, 256), B::default().q(0).n(2, 2).raw(b"..").0)];

    let mut chunks = vec![((1, 216, 1), dev_item.clone())];
    let mut dev = Vec::new();
    for c in [SYS, META] {
        chunks.push(((256, 228, c.0), chunk_item(c)));
        for p in c.3 {
            dev.push(((1, 204, p), B::default().q(3).q(256).q(c.0).q(c.1).raw(&chunk_uuid).0));
        }
    }

    let mut extents = Vec::new();
    let mut roots = vec![];
    for (tree, addr) in [(3u64, chunk_at), (1, root_at), (2, extent_at)].into_iter().chain(others.iter().map(|t| (t.0, t.1))) {
        extents.push(((addr, 169, 0), B::default().q(1).q(GEN).q(2).n(176, 1).q(tree).0));
        if tree != 1 && tree != 3 {
            let dirid = if tree == 5 || tree == u64::MAX - 8 { 256 } else { 0 };
            let item = dir_inode().q(GEN).q(dirid).q(addr).q(0).q(NODE as u64).q(0).q(0).n(1, 4).to(239).q(GEN).to(439);
            roots.push(((tree, 132, 0), item.0));
        }
    }
    for (c, n) in [(SYS, 1u64), (META, 6)] {
        extents.push(((c.0, 192, c.1), B::default().q(n * NODE as u64).q(256).q(c.2).0));
    }
    // La cartella dell'albero delle radici dice qual è il sottovolume predefinito.
    roots.push(((6, 1, 0), dir_inode().0));
    roots.push(((6, 12, 6), B::default().q(0).n(2, 2).raw(b"..").0));
    roots.push(((6, 84, name_hash(b"default")), B::default().q(5).n(132, 1).q(u64::MAX).q(0).n(0, 2).n(7, 2).n(2, 1).raw(b"default").0));

    let mut blocks = vec![(SYS, chunk_at, 3, chunks), (META, root_at, 1, roots), (META, extent_at, 2, extents)];
    for (tree, addr, has_dir) in others {
        let items = if has_dir { dir() } else if tree == 4 { core::mem::take(&mut dev) } else { Vec::new() };
        blocks.push((META, addr, tree, items));
    }

    // Via i vecchi superblocchi (di qualunque formato in testa): a metà non resta un volume.
    disk.write(0, &vec![0; 128 * 1024])?;
    for at in SB_AT.into_iter().skip(1).filter(|a| a + 4096 <= total) {
        disk.write(at, &[0; 4096])?;
    }
    disk.flush()?;
    for (c, addr, tree, items) in blocks {
        let b = leaf(&fsid, &chunk_uuid, addr, tree, items);
        for p in c.3 {
            disk.write(p + (addr - c.0), &b)?;
        }
    }
    disk.flush()?;

    let mut sb = vec![0; 4096];
    put(&mut sb, 32, &fsid);
    put(&mut sb, 56, &1u64.to_le_bytes());
    put(&mut sb, 64, MAGIC);
    let head = [GEN, root_at, chunk_at, 0, 0, total, 7 * NODE as u64, 6, 1];
    for (i, v) in head.into_iter().enumerate() {
        put(&mut sb, 72 + i * 8, &v.to_le_bytes());
    }
    // sectorsize, nodesize, leafsize, stripesize, lunghezza dei pezzi di sistema.
    let sys = B::default().q(256).n(228, 1).q(SYS.0).raw(&chunk_item(SYS)).0;
    for (i, v) in [4096, NODE as u32, NODE as u32, 4096, sys.len() as u32].into_iter().enumerate() {
        put(&mut sb, 0x90 + i * 4, &v.to_le_bytes());
    }
    put(&mut sb, 0xA4, &GEN.to_le_bytes());
    // mixed_backref, extended_iref, skinny_metadata, no_holes.
    put(&mut sb, 0xBC, &0x341u64.to_le_bytes());
    put(&mut sb, 0xC9, &dev_item);
    put(&mut sb, 0x12B, label.as_bytes());
    put(&mut sb, 0x22B, &u64::MAX.to_le_bytes()); // nessuna cache dello spazio
    put(&mut sb, 0x32B, &sys);
    for at in SB_AT.into_iter().filter(|a| a + 4096 <= total) {
        put(&mut sb, 48, &at.to_le_bytes());
        seal(&mut sb);
        disk.write(at, &sb)?;
    }
    disk.flush()
}
