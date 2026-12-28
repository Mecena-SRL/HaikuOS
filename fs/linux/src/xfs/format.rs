//! Un XFS v5 vuoto: blocchi da 4 KiB, settori da 512, finobt e bigtime; senza rmap, reflink né
//! inode sparsi. Registro di 64 MiB nel gruppo centrale.

use super::{put, seal};
use crate::R;
use alloc::vec;
use alloc::vec::Vec;
use haiku_vol::{Disk, Error};

const BS: u64 = 4096;
const SECT: usize = 512;
const LOG: u64 = 16384;
/// Blocchi in testa a ogni gruppo: intestazioni, bno, cnt, inodi, inodi liberi.
const HEAD: u64 = 5;
const FREELIST: u64 = 4;
/// Il blocco dei primi 64 inode (quello che xfs_repair si aspetta).
const INODES_AT: u64 = 12;
const ROOT: u64 = INODES_AT * BS / 512;
/// L'epoca Unix in «bigtime» (nanosecondi dal 1901).
const EPOCH: u64 = 1_000_000_000 << 31;

/// Formatta il volume (almeno 300 MiB, come mkfs.xfs). `serial` diventa l'UUID.
pub fn format<D: Disk>(disk: &mut D, label: &str, serial: u64) -> R<()> {
    if label.len() > 12 || label.contains('\0') {
        return Err(Error::Name);
    }
    let blocks = disk.len() / BS;
    if blocks < 300 << 8 {
        return Err(Error::Full);
    }
    let agcount = blocks.div_ceil((1 << 28) - 1).max(4);
    let agblocks = blocks.div_ceil(agcount);
    if agcount > 1 << 20 {
        return Err(Error::Unsupported("xfs: volume troppo grande"));
    }
    let agblklog = agblocks.next_power_of_two().trailing_zeros() as u64;
    let logag = agcount / 2;
    let logstart = logag << agblklog | HEAD;

    let mut uuid = [0u8; 16];
    uuid[..8].copy_from_slice(&serial.to_le_bytes());
    uuid[8..].copy_from_slice(&serial.wrapping_mul(0x9E37_79B9_7F4A_7C15).to_le_bytes());
    uuid[6] = uuid[6] & 0x0F | 0x40;
    uuid[8] = uuid[8] & 0x3F | 0x80;

    // Lo spazio libero di un gruppo: (inizio, lunghezza) e il primo blocco della riserva.
    let layout = |ag: u64| {
        let len = if ag == agcount - 1 { blocks - ag * agblocks } else { agblocks };
        let list = HEAD + if ag == logag { LOG } else { 0 };
        let start = list + FREELIST;
        let free = if ag == 0 { vec![(start, INODES_AT - start), (INODES_AT + 8, len - INODES_AT - 8)] } else { vec![(start, len - start)] };
        (len, list, free)
    };
    let fdblocks: u64 = (0..agcount).map(|a| layout(a).2.iter().map(|x| x.1).sum::<u64>() + FREELIST).sum();

    let mut sb = vec![0u8; SECT];
    sb[..4].copy_from_slice(b"XFSB");
    sb[32..48].copy_from_slice(&uuid);
    sb[108..108 + label.len()].copy_from_slice(label.as_bytes());
    for (o, n, v) in [
        (4, 4, BS), (8, 8, blocks), (48, 8, logstart), (56, 8, ROOT), (64, 8, ROOT + 1), (72, 8, ROOT + 2),
        (80, 4, 1), (84, 4, agblocks), (88, 4, agcount), (96, 4, LOG), (100, 2, 0xB4A5), (102, 2, SECT as u64),
        (104, 2, 512), (106, 2, 8), (120, 1, 12), (121, 1, 9), (122, 1, 9), (123, 1, 3), (124, 1, agblklog),
        (127, 1, 25), (128, 8, 64), (136, 8, 61), (144, 8, fdblocks), (180, 4, 4), (196, 4, 1),
        (200, 4, 0x18A), (204, 4, 0x18A), (212, 4, 1), (216, 4, 9),
    ] {
        put(&mut sb, o, n, v);
    }
    seal(&mut sb, 224);

    // Via i vecchi superblocchi di qualunque formato: a metà non resta un volume.
    disk.write(0, &vec![0; 128 * 1024])?;
    disk.write(64 << 20, &[0; 4096])?;
    disk.flush()?;

    for ag in 0..agcount {
        let (len, list, free) = layout(ag);
        let base = ag * agblocks * BS;
        let total: u64 = free.iter().map(|x| x.1).sum();
        let longest = free.iter().map(|x| x.1).max().unwrap_or(0);
        let head = |magic: &[u8; 4], fields: &[(usize, u64)], uuid_at: usize, crc: usize| {
            let mut b = vec![0u8; SECT];
            b[..4].copy_from_slice(magic);
            fields.iter().for_each(|&(o, v)| put(&mut b, o, 4, v));
            b[uuid_at..uuid_at + 16].copy_from_slice(&uuid);
            (b, crc)
        };
        let agf = head(b"XAGF", &[(4, 1), (8, ag), (12, len), (16, 1), (20, 2), (28, 1), (32, 1), (40, 1), (44, FREELIST), (48, FREELIST), (52, total), (56, longest)], 64, 216);
        let first = ag == 0;
        let none = u32::MAX as u64;
        let mut agi = head(b"XAGI", &[(4, 1), (8, ag), (12, len), (16, if first { 64 } else { 0 }), (20, 3), (24, 1), (28, if first { 61 } else { 0 }), (32, if first { ROOT } else { none }), (36, none), (328, 4), (332, 1)], 296, 312);
        agi.0[40..296].fill(0xFF);
        let mut agfl = head(b"XAFL", &[(4, ag)], 8, 32);
        agfl.0[36..].fill(0xFF);
        (0..FREELIST).for_each(|k| put(&mut agfl.0, 40 + k as usize * 4, 4, list + k));
        for (i, (mut b, crc)) in [agf, agi, agfl].into_iter().enumerate() {
            seal(&mut b, crc);
            disk.write(base + (i as u64 + 1) * SECT as u64, &b)?;
        }
        // Gli alberi, di una foglia sola: spazio libero per posizione e per lunghezza, inode.
        let by_start: Vec<u8> = free.iter().flat_map(|&(s, n)| [(s as u32).to_be_bytes(), (n as u32).to_be_bytes()]).flatten().collect();
        let mut by_len = free.clone();
        by_len.sort_unstable_by_key(|&(s, n)| (n, s));
        let by_len: Vec<u8> = by_len.iter().flat_map(|&(s, n)| [(s as u32).to_be_bytes(), (n as u32).to_be_bytes()]).flatten().collect();
        let mut chunk = Vec::new();
        if first {
            // Primo inode, liberi, maschera dei liberi.
            chunk.extend((ROOT as u32).to_be_bytes());
            chunk.extend(61u32.to_be_bytes());
            chunk.extend((!7u64).to_be_bytes());
        }
        let trees = [(b"AB3B", &by_start, free.len()), (b"AB3C", &by_len, free.len()), (b"IAB3", &chunk, first as usize), (b"FIB3", &chunk, first as usize)];
        for (i, (magic, records, n)) in trees.into_iter().enumerate() {
            let at = i as u64 + 1;
            let mut b = vec![0u8; BS as usize];
            b[..4].copy_from_slice(magic);
            put(&mut b, 6, 2, n as u64);
            put(&mut b, 8, 8, u64::MAX); // nessun vicino
            put(&mut b, 16, 8, (base + at * BS) / 512);
            b[32..48].copy_from_slice(&uuid);
            put(&mut b, 48, 4, ag);
            b[56..56 + records.len()].copy_from_slice(records);
            seal(&mut b, 52);
            disk.write(base + at * BS, &b)?;
        }
        if ag > 0 {
            disk.write(base, &sb)?;
        }
    }

    // I primi 64 inode: radice, i due del volume «realtime» (vuoti), il resto liberi.
    let mut chunk = vec![0u8; 64 * 512];
    for (k, b) in chunk.chunks_mut(512).enumerate() {
        b[..2].copy_from_slice(b"IN");
        b[4] = 3;
        put(b, 96, 4, u32::MAX as u64);
        put(b, 152, 8, ROOT + k as u64);
        b[160..176].copy_from_slice(&uuid);
        if k < 3 {
            let (mode, fork, links) = if k == 0 { (0o40755, 1, 2) } else { (0o100000, 2, 1) };
            put(b, 2, 2, mode);
            b[5] = fork;
            put(b, 16, 4, links);
            [32, 40, 48, 144].iter().for_each(|&o| put(b, o, 8, EPOCH));
            b[83] = 2;
            put(b, 120, 8, 8); // bigtime
            if k == 0 {
                put(b, 56, 8, 6);
                put(b, 178, 4, ROOT); // cartella vuota: solo il padre
            } else if k == 1 {
                put(b, 90, 2, 4);
            }
        }
        seal(b, 100);
    }
    disk.write(INODES_AT * BS, &chunk)?;

    // Registro pulito: un solo record di smontaggio, il resto a zero.
    let log = (logag * agblocks + HEAD) * BS;
    let zero = vec![0u8; 64 * 1024];
    for k in 0..LOG * BS / zero.len() as u64 {
        disk.write(log + k * zero.len() as u64, &zero)?;
    }
    let mut rec = vec![0u8; 2 * SECT];
    for (o, n, v) in [(0, 4, 0xFEED_BABE), (4, 4, 1), (8, 4, 2), (12, 4, 512), (16, 8, 1 << 32), (24, 8, 1 << 32), (36, 4, u32::MAX as u64), (40, 4, 1), (44, 4, 0xB0C0_D0D0), (300, 4, 1), (320, 4, 32768)] {
        put(&mut rec, o, n, v);
    }
    rec[304..320].copy_from_slice(&uuid);
    // L'operazione: il primo campo porta il ciclo (quello vero è salvato nell'intestazione).
    for (o, n, v) in [(512, 4, 1), (516, 4, 8), (520, 1, 0xAA), (521, 1, 0x20)] {
        put(&mut rec, o, n, v);
    }
    rec[524..526].copy_from_slice(&0x556Eu16.to_le_bytes());
    disk.write(log, &rec)?;

    disk.flush()?;
    disk.write(0, &sb)?;
    disk.flush()
}
