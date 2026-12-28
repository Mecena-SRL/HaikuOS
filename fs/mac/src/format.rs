//! Formattazione HFS+ (senza registro, senza distinzione di maiuscole).

use alloc::vec;
use alloc::vec::Vec;

use haiku_vol::{Disk, Error};

use crate::btree::{build, Rec, Tree};
use crate::hfs::{ALLOC, ATTRS, CATALOG, EXTENTS, ROOT, UNMOUNTED};
use crate::write::{key, mark, thread};
use crate::{name, put16, put32, put64};

/// 28 dicembre 2026, contato dal 1904: un orologio qui non c'è.
const DATE: u32 = 1_798_416_000u32.wrapping_add(2_082_844_800);
const BS: u64 = 4096;

pub fn format<D: Disk + ?Sized>(disk: &mut D, label: &str, serial: u64) -> Result<(), Error> {
    let len = disk.len() & !511;
    let total = len / BS;
    if len < 4 << 20 || total > u32::MAX as u64 {
        return Err(Error::Unsupported("misura del volume"));
    }
    let total = total as u32;
    let label = name::writable(label).filter(|n| !n.contains(&('/' as u16))).ok_or(Error::Name)?;

    let mut root = vec![0; 88];
    put16(&mut root, 0, 1);
    put32(&mut root, 8, ROOT);
    for at in [12, 16, 20, 24] {
        put32(&mut root, at, DATE);
    }
    put16(&mut root, 42, 0o40755);
    let catalog: Vec<Rec> = vec![(key(1, &label), root), (key(ROOT, &[]), thread(3, 1, &label))];

    let shape = |node, max_key, attrs, clump| Tree { runs: Vec::new(), node, depth: 0, root: 0, leaves: 0, first: 0, max_key, total: 0, free: 0, clump, kind: 0, compare: 0, attrs };
    let room = |div: u64, lo: u64, hi: u64| (len / div).clamp(lo, hi) & !0xFFFF;
    let (esize, asize, csize) = (room(1024, 64 << 10, 4 << 20), room(1024, 64 << 10, 4 << 20), room(256, 128 << 10, 16 << 20));
    let bitmap_blocks = (total as u64).div_ceil(8).div_ceil(BS);
    let extents = shape(4096, 10, 2, esize as u32);
    let attrs = shape(8192, 266, 6, asize as u32);
    let cat = shape(8192, 516, 6, csize as u32);
    // Disposizione: blocco 0, mappa, i tre alberi; l'ultimo blocco per la seconda intestazione.
    let mut at = 1u64;
    let mut place = |bytes: u64| {
        let r = (at as u32, (bytes / BS) as u32);
        at += bytes / BS;
        r
    };
    let runs = [place(bitmap_blocks * BS), place(esize), place(asize), place(csize)];
    if at + 16 >= total as u64 {
        return Err(Error::Unsupported("volume troppo piccolo"));
    }
    let trees = [build(&extents, &[], esize, BS)?, build(&attrs, &[], asize, BS)?, build(&cat, &catalog, csize, BS)?];

    let mut map = vec![0; (bitmap_blocks * BS) as usize];
    mark(&mut map, &[(0, 1)], true);
    mark(&mut map, &runs, true);
    // I blocchi che contengono gli ultimi 1024 byte dei blocchi del volume.
    let first_tail = ((total as u64 * BS - 1024) / BS) as u32;
    mark(&mut map, &[(first_tail, total - first_tail)], true);
    let used: u32 = map.iter().map(|b| b.count_ones()).sum();

    let mut h = [0u8; 512];
    put16(&mut h, 0, 0x482B);
    put16(&mut h, 2, 4);
    put32(&mut h, 4, UNMOUNTED);
    h[8..12].copy_from_slice(b"HvnX");
    for at in [16, 20, 28] {
        put32(&mut h, at, DATE);
    }
    put32(&mut h, 36, 0);
    put32(&mut h, 40, BS as u32);
    put32(&mut h, 44, total);
    put32(&mut h, 48, total - used);
    put32(&mut h, 56, 1 << 16);
    put32(&mut h, 60, 1 << 16);
    put32(&mut h, 64, 16);
    put64(&mut h, 72, 1);
    put64(&mut h, 104, serial);
    for (i, (at, size)) in [(ALLOC, bitmap_blocks * BS), (EXTENTS, esize), (ATTRS, asize), (CATALOG, csize)].into_iter().enumerate() {
        put64(&mut h, at, size);
        put32(&mut h, at + 8, size as u32);
        put32(&mut h, at + 12, runs[i].1);
        put32(&mut h, at + 16, runs[i].0);
        put32(&mut h, at + 20, runs[i].1);
    }

    // Prima si spegne ciò che c'era; l'intestazione nuova va per ultima.
    disk.write(0, &[0; 4096])?;
    disk.write(len - 1024, &[0; 1024])?;
    disk.flush()?;
    disk.write(runs[0].0 as u64 * BS, &map)?;
    for (i, t) in trees.iter().enumerate() {
        disk.write(runs[i + 1].0 as u64 * BS, t)?;
    }
    disk.flush()?;
    disk.write(len - 1024, &h)?;
    disk.write(1024, &h)?;
    disk.flush()
}
