//! Un ext4 semplice (blocchi da 4 KiB, registro, estensioni, 64 bit, metadata_csum; senza
//! flex_bg): tabelle degli inode azzerate solo nel primo gruppo, il resto lo fa Linux.
//! ext2 ed ext3: senza estensioni né checksum (ext3 ha il registro), tutte le tabelle azzerate.
use super::*;

const BS: u64 = 4096;
const BPG: u64 = BS * 8;

/// Formatta il volume in ext4. `serial` diventa l'UUID.
pub fn format<D: Disk>(disk: &mut D, label: &str, serial: u64) -> R<()> {
    format_as(disk, label, serial, 4)
}

/// Formatta in ext2, ext3 o ext4 (`version`).
pub fn format_as<D: Disk>(disk: &mut D, label: &str, serial: u64, version: u8) -> R<()> {
    if !(2..=4).contains(&version) {
        return Err(Error::Unsupported("ext: versione sconosciuta"));
    }
    let ext4 = version == 4;
    let dsz = if ext4 { 64 } else { 32 };
    if label.len() > 16 || label.contains('\0') {
        return Err(Error::Name);
    }
    let mut blocks = disk.len() / BS;
    if blocks < 2048 {
        return Err(Error::Full);
    }
    let ipg = (BPG.min(blocks) * BS / 16384).next_multiple_of(16);
    let itb = ipg / 16;
    // Un ultimo gruppo troppo piccolo per i suoi metadati si lascia fuori.
    let gdt_of = |blocks: u64| (blocks.div_ceil(BPG) * dsz as u64).div_ceil(BS);
    if !blocks.is_multiple_of(BPG) && blocks % BPG < gdt_of(blocks) + itb + 64 {
        blocks -= blocks % BPG;
    }
    let groups = blocks.div_ceil(BPG);
    let gdt = gdt_of(blocks);
    let inodes = groups * ipg;
    let journal = if version == 2 { 0 } else { (blocks / 64).clamp(1024, 16384) };
    // Senza estensioni il registro vuole anche i suoi blocchi indiretti.
    let indirect = if ext4 { 0 } else { indirect_blocks(journal) };
    if inodes > u32::MAX as u64 || gdt + itb + journal + indirect + 64 > BPG || (!ext4 && blocks > u32::MAX as u64) {
        return Err(Error::Unsupported("ext: volume troppo grande per questa formattazione"));
    }

    let mut uuid = [0u8; 16];
    uuid[..8].copy_from_slice(&serial.to_le_bytes());
    uuid[8..].copy_from_slice(&serial.wrapping_mul(0x9E37_79B9_7F4A_7C15).to_le_bytes());
    uuid[6] = uuid[6] & 0x0F | 0x40;
    uuid[8] = uuid[8] & 0x3F | 0x80;

    // Il vecchio superblocco sparisce per primo, il nuovo arriva per ultimo.
    disk.write(0, &[0; 4096])?;
    disk.flush()?;
    let mut e = Ext {
        disk: Ref(disk),
        bs: BS,
        bpg: BPG,
        ipg,
        first: 0,
        blocks,
        groups,
        dsz,
        isz: 256,
        compat: if version == 2 { 8 } else { C_JOURNAL | 8 },
        incompat: if ext4 { I_FILETYPE | I_EXTENTS | I_64BIT } else { I_FILETYPE },
        // Il driver ext2/3 di Linux rifiuta di montare con funzioni in più.
        rocompat: if ext4 { 1 | RO_LARGE | 8 | RO_DIR_NLINK | 0x40 | RO_CSUM } else { 1 | RO_LARGE },
        seed: crc32c(!0, &uuid),
        ro: None,
        meta: Vec::new(),
        dirty: BTreeMap::new(),
        now: 0,
        open: None,
        handles: 0,
    };

    // Metadati di ogni gruppo: [superblocco, descrittori], bitmap blocchi, bitmap inode, tabella.
    let layout = |g: u64| g * BPG + if has_super(true, g) { 1 + gdt } else { 0 };
    for g in 0..groups {
        let s = layout(g);
        if has_super(true, g) {
            e.meta.push((g * BPG, s));
        }
        e.meta.push((s, s + 2 + itb));
    }
    // Il registro, contiguo nel primo gruppo.
    let jstart = layout(0) + 2 + itb;
    e.meta.push((jstart, jstart + journal + indirect));
    e.meta.sort_unstable();

    let mut free_total = 0;
    for g in 0..groups {
        let s = layout(g);
        let mut d = vec![0u8; dsz];
        set_wide(&mut d, 0, 32, 4, s);
        set_wide(&mut d, 4, 36, 4, s + 1);
        set_wide(&mut d, 8, 40, 4, s + 2);
        put16(&mut d, 18, BLOCK_UNINIT as u16);
        let bm = e.block_bitmap(g, &d)?;
        let nb = BPG.min(blocks - g * BPG);
        let free = (0..nb).filter(|&i| !bit(&bm, i)).count() as u64;
        // «Non inizializzato» esiste solo coi checksum.
        put16(&mut d, 18, if ext4 { BLOCK_UNINIT as u16 } else { 0 });
        free_total += free;
        set_wide(&mut d, 12, 44, 2, free);
        set_wide(&mut d, 14, 46, 2, ipg);
        if ext4 {
            set_wide(&mut d, 24, 56, 2, crc32c(e.seed, &bm[..BPG as usize / 8]) as u64);
        }
        let mut ib = vec![0u8; BS as usize];
        for i in ipg..BS * 8 {
            set_bit(&mut ib, i, true);
        }
        if g == 0 {
            // Inode 1-10 riservati, 2 radice (poi 11 lost+found).
            (0..10).for_each(|i| set_bit(&mut ib, i, true));
            set_wide(&mut d, 14, 46, 2, ipg - 10);
            set_wide(&mut d, 16, 48, 2, 1);
            set_wide(&mut d, 28, 50, 2, ipg - 10);
            put16(&mut d, 18, if ext4 { 4 } else { 0 });
        } else {
            set_wide(&mut d, 28, 50, 2, ipg);
            put16(&mut d, 18, if ext4 { INODE_UNINIT as u16 } else { 0 });
        }
        if g == 0 || !ext4 {
            for i in 0..itb {
                e.disk.write((s + 2 + i) * BS, &[0; BS as usize])?;
            }
        }
        if ext4 {
            set_wide(&mut d, 26, 58, 2, crc32c(e.seed, &ib[..ipg as usize / 8]) as u64);
        } else {
            set_wide(&mut d, 28, 50, 2, 0); // inode mai usati: campo di gdt_csum
        }
        e.disk.write(s * BS, &bm)?;
        e.disk.write((s + 1) * BS, &ib)?;
        // I descrittori si accumulano in memoria.
        let (n, o) = e.desc_at(g);
        let mut b = e.dirty.remove(&n).unwrap_or_else(|| vec![0u8; BS as usize]);
        if ext4 {
            let c = e.desc_sum(g, &d);
            put16(&mut d, 30, c);
        }
        b[o..o + dsz].copy_from_slice(&d);
        e.set(n, b);
    }

    let mut sb = vec![0u8; 1024];
    for (o, v) in [(0, inodes), (4, blocks), (8, blocks / 20), (12, free_total), (16, inodes - 10), (24, 2), (28, 2), (32, BPG), (36, BPG), (40, ipg), (76, 1), (84, 11)] {
        put32(&mut sb, o, v as u32);
    }
    for (o, v) in [(54, 0xFFFF), (56, 0xEF53), (58, 1), (60, 1), (88, 256), (254, if ext4 { 64 } else { 0 }), (348, if ext4 { 32 } else { 0 }), (350, if ext4 { 32 } else { 0 })] {
        put16(&mut sb, o, v);
    }
    put32(&mut sb, 92, e.compat);
    put32(&mut sb, 96, e.incompat);
    put32(&mut sb, 100, e.rocompat);
    sb[104..120].copy_from_slice(&uuid);
    sb[120..120 + label.len()].copy_from_slice(label.as_bytes());
    put32(&mut sb, 224, if version == 2 { 0 } else { 8 });
    put32(&mut sb, 0x158, (free_total >> 32) as u32);
    put32(&mut sb, 0x160, 1);
    if ext4 {
        sb[0x175] = 1;
        let c = crc32c(!0, &sb[..0x3FC]);
        put32(&mut sb, 0x3FC, c);
    }
    let mut block0 = vec![0u8; BS as usize];
    block0[1024..2048].copy_from_slice(&sb);
    e.set(0, block0);

    if version != 2 {
        // Registro vuoto: superblocco JBD2 (in ext4 con checksum v3 e 64 bit), il resto a zero.
        let mut j = vec![0u8; BS as usize];
        for (o, v) in [(0, 0xC03B_3998u32), (4, 4), (12, BS as u32), (16, journal as u32), (20, 1), (24, 1), (40, if ext4 { 0x12 } else { 0 }), (64, 1)] {
            j[o..o + 4].copy_from_slice(&v.to_be_bytes());
        }
        j[48..64].copy_from_slice(&uuid);
        if ext4 {
            j[0x50] = 4;
            let c = crc32c(!0, &j[..1024]);
            j[0xFC..0x100].copy_from_slice(&c.to_be_bytes());
        }
        for i in 1..journal {
            e.disk.write((jstart + i) * BS, &[0; BS as usize])?;
        }
        e.disk.write(jstart * BS, &j)?;
    }

    let first_data = jstart + journal + indirect;
    // Inode 8 (registro), radice e lost+found.
    if version != 2 {
        new_inode_run(&mut e, 8, REG | 0o600, 1, Run { l: 0, p: jstart, len: journal, init: true })?;
    }
    // I blocchi delle due cartelle si prendono dalla bitmap, con i conti giusti.
    let d = e.desc(0)?;
    let mut bm = e.block(wide(&d, 0, 32, 4))?;
    (first_data..first_data + 2).for_each(|b| set_bit(&mut bm, b, true));
    e.put_block_bitmap(0, d, bm, -2)?;
    new_inode_run(&mut e, ROOT, DIR | 0o755, 3, Run { l: 0, p: first_data, len: 1, init: true })?;
    let (lf, mut d) = (11u32, e.desc(0)?);
    let mut ib = e.block(wide(&d, 4, 36, 4))?;
    set_bit(&mut ib, 10, true);
    set_wide(&mut d, 14, 46, 2, ipg - 11);
    set_wide(&mut d, 16, 48, 2, 2);
    if ext4 {
        set_wide(&mut d, 28, 50, 2, ipg - 11);
        set_wide(&mut d, 26, 58, 2, crc32c(e.seed, &ib[..ipg as usize / 8]) as u64);
    }
    e.set(wide(&d, 4, 36, 4), ib);
    e.put_desc(0, d)?;
    let mut sb = e.sb()?;
    put32(&mut sb, 16, (inodes - 11) as u32);
    e.put_sb(sb)?;
    new_inode_run(&mut e, lf, DIR | 0o700, 2, Run { l: 0, p: first_data + 1, len: 1, init: true })?;
    for (ino, at) in [(ROOT, first_data), (lf, first_data + 1)] {
        let mut b = vec![0u8; BS as usize];
        for (o, i, len, name) in [(0, ino, 12, &b"."[..]), (12, ROOT, BS - 12 - e.tail() as u64, b"..")] {
            put32(&mut b, o, i);
            put16(&mut b, o + 4, len as u16);
            b[o + 6] = name.len() as u8;
            b[o + 7] = 2;
            b[o + 8..o + 8 + name.len()].copy_from_slice(name);
        }
        e.put_dir(ino, at, b)?;
    }
    e.dir_add(ROOT, b"lost+found", lf, DIR)?;

    let first = e.dirty.remove(&0).ok_or(Error::Corrupt)?;
    // Copie di superblocco e descrittori nei gruppi che le prevedono.
    for g in (1..groups).filter(|&g| has_super(true, g)) {
        let mut b = vec![0u8; BS as usize];
        b[..1024].copy_from_slice(&first[1024..2048]);
        put16(&mut b, 90, g as u16);
        let c = crc32c(!0, &b[..0x3FC]);
        if ext4 {
            put32(&mut b, 0x3FC, c);
        }
        e.disk.write(g * BPG * BS, &b)?;
        for n in 1..=gdt {
            let d = e.block(n)?;
            e.disk.write((g * BPG + n) * BS, &d)?;
        }
    }
    for (&n, b) in &e.dirty {
        e.disk.write(n * BS, b)?;
    }
    e.disk.flush()?;
    e.disk.write(0, &first)?;
    e.disk.flush()
}

/// Un inode nuovo con un solo tratto di blocchi (cartella o registro).
fn new_inode_run<D: Disk>(e: &mut Ext<D>, ino: u32, mode: u16, links: u16, run: Run) -> R<()> {
    let mut v = vec![0u8; 256];
    put16(&mut v, 0, mode);
    put16(&mut v, 26, links);
    put16(&mut v, 128, 32);
    if e.incompat & I_EXTENTS != 0 {
        e.set_map(ino, &mut v, &[run], 0)?;
    } else {
        block_map(e, &mut v, run)?;
    }
    put32(&mut v, 4, (run.len * BS) as u32);
    put32(&mut v, 108, ((run.len * BS) >> 32) as u32);
    e.put_inode(ino, v)
}

/// Indirizzi per blocco indiretto.
const APB: u64 = BS / 4;

/// Blocchi indiretti che servono per `len` blocchi di dati.
fn indirect_blocks(len: u64) -> u64 {
    match len.saturating_sub(12) {
        0 => 0,
        n if n <= APB => 1,
        n => 2 + (n - APB).div_ceil(APB),
    }
}

/// La mappa a blocchi di ext2/3, per un tratto contiguo; gli indiretti stanno subito dopo i dati.
fn block_map<D: Disk>(e: &mut Ext<D>, v: &mut [u8], run: Run) -> R<()> {
    let data: Vec<u32> = (run.p..run.p + run.len).map(|b| b as u32).collect();
    let mut next = run.p + run.len;
    // Scrive un blocco di puntatori e ne torna il numero.
    let mut pointers = |e: &mut Ext<D>, list: &[u32]| {
        let mut b = vec![0u8; BS as usize];
        list.iter().enumerate().for_each(|(i, &p)| put32(&mut b, i * 4, p));
        e.set(next, b);
        next += 1;
        next as u32 - 1
    };
    let (direct, rest) = data.split_at(data.len().min(12));
    direct.iter().enumerate().for_each(|(i, &p)| put32(v, 40 + i * 4, p));
    let (single, double) = rest.split_at(rest.len().min(APB as usize));
    if !single.is_empty() {
        let at = pointers(e, single);
        put32(v, 40 + 12 * 4, at);
    }
    if !double.is_empty() {
        let lists: Vec<u32> = double.chunks(APB as usize).map(|c| pointers(e, c)).collect();
        let at = pointers(e, &lists);
        put32(v, 40 + 13 * 4, at);
    }
    put32(v, 28, ((run.len + indirect_blocks(run.len)) * (BS / 512)) as u32);
    Ok(())
}
