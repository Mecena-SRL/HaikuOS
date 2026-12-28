//! Formattazione: NTFS 3.1, cluster da 4 KiB, record da 1 KiB, senza codice d'avvio.

use crate::check::Borrow;
use crate::write::*;
use crate::*;

const CS: u64 = 4096;

/// Permessi: proprietario Administrators, tutti possono tutto (come un disco dati appena fatto).
fn security() -> Vec<u8> {
    let admins: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 32, 2, 0, 0];
    let everyone: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    let mut sd = vec![1, 0, 4, 0x80, 20, 0, 0, 0, 36, 0, 0, 0, 0, 0, 0, 0, 52, 0, 0, 0];
    sd.extend_from_slice(admins);
    sd.extend_from_slice(admins);
    // DACL con una voce: tutti, controllo completo, ereditato da file e cartelle.
    sd.extend_from_slice(&[2, 0, 28, 0, 1, 0, 0, 0, 0, 3, 20, 0, 0xFF, 1, 0x1F, 0]);
    sd.extend_from_slice(everyone);
    sd
}

/// La tabella `$AttrDef`.
fn attr_def() -> Vec<u8> {
    const T: [(&str, u32, u32, u64, u64); 15] = [
        ("$STANDARD_INFORMATION", SI, 0x40, 48, 72),
        ("$ATTRIBUTE_LIST", LIST, 0x80, 0, u64::MAX),
        ("$FILE_NAME", NAME, 0x42, 68, 578),
        ("$OBJECT_ID", OBJECT_ID, 0x40, 0, 256),
        ("$SECURITY_DESCRIPTOR", 0x50, 0x80, 0, u64::MAX),
        ("$VOLUME_NAME", VOLUME_NAME, 0x40, 2, 256),
        ("$VOLUME_INFORMATION", VOLUME_INFO, 0x40, 12, 12),
        ("$DATA", DATA, 0, 0, u64::MAX),
        ("$INDEX_ROOT", INDEX_ROOT, 0x40, 0, u64::MAX),
        ("$INDEX_ALLOCATION", INDEX_ALLOC, 0x80, 0, u64::MAX),
        ("$BITMAP", BITMAP, 0x80, 0, u64::MAX),
        ("$REPARSE_POINT", REPARSE, 0x80, 0, 16384),
        ("$EA_INFORMATION", 0xD0, 0x40, 8, 8),
        ("$EA", 0xE0, 0, 0, 65536),
        ("$LOGGED_UTILITY_STREAM", 0x100, 0x80, 0, 65536),
    ];
    let mut out = vec![0; 2560];
    for (i, (name, t, flags, min, max)) in T.iter().enumerate() {
        let e = &mut out[i * 160..][..160];
        for (j, c) in name.encode_utf16().enumerate() {
            put(e, j * 2, &c.to_le_bytes());
        }
        put(e, 128, &t.to_le_bytes());
        put(e, 140, &flags.to_le_bytes());
        put(e, 144, &min.to_le_bytes());
        put(e, 152, &max.to_le_bytes());
    }
    out
}

fn upcase() -> Vec<u8> {
    (0..=0xFFFFu32)
        .flat_map(|c| {
            let up = char::from_u32(c).and_then(|x| {
                let mut u = x.to_uppercase();
                u.next().filter(|_| u.next().is_none())
            });
            (up.and_then(|u| u16::try_from(u as u32).ok()).unwrap_or(c as u16)).to_le_bytes()
        })
        .collect()
}

/// Indice di `$Secure` (chiave → intestazione del descrittore) tutto nel record.
fn view(collation: u32, key: &[u8], head: &[u8]) -> Vec<u8> {
    let mut v = vec![0; 32];
    put(&mut v, 4, &collation.to_le_bytes());
    put(&mut v, 8, &4096u32.to_le_bytes());
    v[12] = 1;
    let mut e = vec![0; al8(16 + key.len() + 20)];
    let len = e.len() as u16;
    put(&mut e, 0, &((16 + key.len()) as u16).to_le_bytes());
    put(&mut e, 2, &20u16.to_le_bytes());
    put(&mut e, 8, &len.to_le_bytes());
    put(&mut e, 10, &(key.len() as u16).to_le_bytes());
    put(&mut e, 16, key);
    put(&mut e, 16 + key.len(), head);
    v.extend(e);
    v.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 16, 0, 0, 0, 2, 0, 0, 0]);
    let used = v.len() as u32 - 16;
    for (o, x) in [(16, 16), (20, used), (24, used)] {
        put(&mut v, o, &x.to_le_bytes());
    }
    v
}

pub fn format(disk: &mut dyn Disk, label: &str, serial: u64) -> Result<(), Error> {
    let name = utf16(label);
    if name.len() > 32 {
        return Err(Error::Name);
    }
    let mut d = Borrow(disk);
    let sectors = (d.len() / 512).saturating_sub(1);
    let clusters = sectors / 8;
    if clusters < 4096 {
        return Err(Error::Full);
    }
    if clusters >= 1 << 32 {
        return Err(Error::Unsupported("volume oltre 16 TiB"));
    }
    let now = 0x01dc_7a9d_0000_0000u64;
    let mut next = 2;
    let mut take = |n: u64| {
        let r: Runs = vec![(next, n)];
        next += n;
        r
    };
    let map_len = clusters.div_ceil(64) * 8;
    let log_len = (clusters / 100).clamp(512, 16384);
    let mft_bits = take(8); // fino a 256 mila file
    let mft = take(16);
    let map = take(map_len.div_ceil(CS));
    let def = take(1);
    let up = take(32);
    let sds = take(65);
    let root = take(1);
    let log = take(log_len);
    let mirror: Runs = vec![((clusters / 2).max(next), 1)];
    let boot: Runs = vec![(0, 2)];
    if mirror[0].0 >= clusters {
        return Err(Error::Full);
    }

    // Niente settore di avvio finché non c'è tutto il resto.
    d.write(0, &[0; 512])?;
    d.flush()?;
    let write = |d: &mut Borrow, r: &Runs, data: &[u8]| {
        let mut b = data.to_vec();
        b.resize((r[0].1 * CS) as usize, 0);
        d.write(r[0].0 * CS, &b)
    };

    let sd = security();
    let hash = sd.chunks(4).fold(0u32, |h, c| g32(c, 0).wrapping_add(h.rotate_left(3)));
    let mut head = vec![0; 20];
    put(&mut head, 0, &hash.to_le_bytes());
    put(&mut head, 4, &0x100u32.to_le_bytes());
    put(&mut head, 16, &(20 + sd.len() as u32).to_le_bytes());
    let mut stream_sds = vec![0; 0x40000];
    put(&mut stream_sds, 0, &head);
    put(&mut stream_sds, 20, &sd);
    stream_sds.extend_from_within(..20 + sd.len());
    write(&mut d, &sds, &stream_sds)?;

    let table = upcase();
    write(&mut d, &up, &table)?;
    write(&mut d, &def, &attr_def())?;
    write(&mut d, &mft_bits, &[0xFF, 0xFF])?;
    let mut bits = vec![0u8; map_len as usize];
    for c in (0..next).chain([mirror[0].0]).chain(clusters..map_len * 8) {
        bits[c as usize / 8] |= 1 << (c % 8);
    }
    write(&mut d, &map, &bits)?;
    for i in 0..log_len {
        d.write((log[0].0 + i) * CS, &[0xFF; CS as usize])?;
    }

    let mut si = vec![0; 72];
    for i in 0..4 {
        put(&mut si, i * 8, &now.to_le_bytes());
    }
    put(&mut si, 32, &6u32.to_le_bytes());
    put(&mut si, 52, &0x100u32.to_le_bytes());
    let data = |r: &Runs, size: u64| nonresident(DATA, "", r, size, CS);
    let mut info = vec![0; 12];
    info[8] = 3;
    info[9] = 1;
    let vname: Vec<u8> = name.iter().flat_map(|c| c.to_le_bytes()).collect();
    let mut bad = nonresident(DATA, "$Bad", &vec![(SPARSE, clusters)], clusters * CS, CS);
    put(&mut bad, 56, &0u64.to_le_bytes());

    const DIR: u32 = 0x1000_0000;
    const VIEW: u32 = 0x2000_0000;
    let system: [(&str, u64, u32, Vec<Vec<u8>>); 12] = [
        ("$MFT", 16 * CS, 0, vec![data(&mft, 16 * CS), nonresident(BITMAP, "", &mft_bits, 8, CS)]),
        ("$MFTMirr", CS, 0, vec![data(&mirror, CS)]),
        ("$LogFile", log_len * CS, 0, vec![data(&log, log_len * CS)]),
        (
            "$Volume",
            0,
            0,
            vec![resident(VOLUME_NAME, "", &vname), resident(VOLUME_INFO, "", &info), resident(DATA, "", &[])],
        ),
        ("$AttrDef", 2560, 0, vec![data(&def, 2560)]),
        (".", 0, DIR, Vec::new()),
        ("$Bitmap", map_len, 0, vec![data(&map, map_len)]),
        ("$Boot", 8192, 0, vec![data(&boot, 8192)]),
        ("$BadClus", 0, 0, vec![resident(DATA, "", &[]), bad]),
        (
            "$Secure",
            0,
            VIEW,
            vec![
                nonresident(DATA, "$SDS", &sds, stream_sds.len() as u64, CS),
                resident(
                    INDEX_ROOT,
                    "$SDH",
                    &view(0x12, &[hash.to_le_bytes(), 0x100u32.to_le_bytes()].concat(), &head),
                ),
                resident(INDEX_ROOT, "$SII", &view(0x10, &0x100u32.to_le_bytes(), &head)),
            ],
        ),
        ("$UpCase", 0x20000, 0, vec![data(&up, 0x20000)]),
        ("$Extend", 0, DIR, vec![resident(INDEX_ROOT, I30, &index_root(4096, CS, &Node { ents: &[], last: None }))]),
    ];

    let seq = |n: u64| if n == 0 { 1 } else { n as u16 };
    let parent = ROOT | (ROOT << 48);
    let mut entries = Vec::new();
    for (n, (fname, size, flags, _)) in system.iter().enumerate() {
        let n = n as u64;
        let key = file_name(parent, now, size.next_multiple_of(CS), *size, flags | 6, &utf16(fname));
        entries.push(Ent { r: n | (seq(n) as u64) << 48, key });
    }
    let mut records = Vec::new();
    for (n, (_, _, flags, extra)) in system.into_iter().enumerate() {
        let n64 = n as u64;
        let mut at = vec![resident(SI, "", &si), resident(NAME, "", &entries[n].key)];
        at.extend(extra);
        if n64 == ROOT {
            at.push(resident(INDEX_ROOT, I30, &index_root(4096, CS, &Node { ents: &[], last: Some(0) })));
            at.push(nonresident(INDEX_ALLOC, I30, &root, CS, CS));
            at.push(resident(BITMAP, I30, &1u64.to_le_bytes()));
        }
        let kind = if flags == DIR {
            3
        } else if flags == VIEW {
            9
        } else {
            1
        };
        records.push((kind, at, 1));
    }
    records.resize(16, (1, vec![resident(SI, "", &si), resident(DATA, "", &[])], 0));
    let mut all = Vec::new();
    for n in 0..64u64 {
        let (flags, at, links) = records.get(n as usize).cloned().unwrap_or((0, Vec::new(), 0));
        let mut r = blank(1024, n, seq(n), flags);
        set_attrs(&mut r, at)?;
        put(&mut r, 18, &(links as u16).to_le_bytes());
        protect(&mut r);
        all.extend(r);
    }
    write(&mut d, &mft, &all)?;
    write(&mut d, &mirror, &all[..4096])?;

    // L'indice della radice, nell'ordine dei nomi.
    let table: Vec<u16> = table.chunks(2).map(|c| g16(c, 0)).collect();
    entries.sort_by_cached_key(|e| e.name().iter().map(|&c| table[c as usize]).collect::<Vec<u16>>());
    let ents: Vec<(Ent, Option<u64>)> = entries.into_iter().map(|e| (e, None)).collect();
    write(&mut d, &root, &index_block(4096, 0, &Node { ents: &ents, last: None }))?;

    let mut b = vec![0; 8192];
    put(&mut b, 0, &[0xEB, 0x52, 0x90]);
    put(&mut b, 3, b"NTFS    ");
    put(&mut b, 11, &512u16.to_le_bytes());
    b[13] = 8;
    b[21] = 0xF8;
    put(&mut b, 24, &63u16.to_le_bytes());
    put(&mut b, 26, &255u16.to_le_bytes());
    put(&mut b, 36, &0x0080_0080u32.to_le_bytes());
    for (o, x) in [(0x28, sectors), (0x30, mft[0].0), (0x38, mirror[0].0), (0x48, serial)] {
        put(&mut b, o, &x.to_le_bytes());
    }
    b[0x40] = -10i8 as u8;
    b[0x44] = 1;
    put(&mut b, 510, &[0x55, 0xAA]);
    d.write(512, &b[512..])?;
    d.flush()?;
    d.write(sectors * 512, &b[..512])?;
    d.write(0, &b[..512])?;
    d.flush()
}
