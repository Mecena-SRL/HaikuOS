//! Formattazione FAT16/FAT32 ed exFAT, settori da 512. L'avvio si scrive per ultimo: un formato
//! interrotto non passa per un volume buono.

/// Scrive zeri da `at` per `len` byte.
fn zero<D: haiku_vol::Disk + ?Sized>(d: &mut D, mut at: u64, len: u64) -> Result<(), haiku_vol::Error> {
    let z = [0u8; 4096];
    let end = at + len;
    while at < end {
        let n = (end - at).min(4096);
        d.write(at, &z[..n as usize])?;
        at += n;
    }
    Ok(())
}

pub mod fat {
    //! FAT16 sotto i 260 MB, FAT32 sopra (le soglie di Microsoft).
    pub use crate::{check, repair};
    use haiku_vol::{Disk, Error};

    /// `label`: al massimo 11 caratteri ASCII (diventano maiuscoli).
    pub fn format<D: Disk + ?Sized>(d: &mut D, label: &str, serial: u32) -> Result<(), Error> {
        if label.len() > 11 || label.chars().any(|c| !(' '..='~').contains(&c) || "\"*+,./:;<=>?[\\]|".contains(c)) {
            return Err(Error::Name);
        }
        let mut name = *b"           ";
        for (a, c) in name.iter_mut().zip(label.bytes()) {
            *a = c.to_ascii_uppercase();
        }
        let total = d.len() / 512;
        if total > u32::MAX as u64 {
            return Err(Error::Unsupported("volume troppo grande per FAT32"));
        }
        let fat32 = total >= 260 << 11;
        let (reserved, root_secs, w) = if fat32 { (32u64, 0u64, 4) } else { (1, 32, 2) };
        let mut spc = match total >> 21 {
            _ if !fat32 => 1,
            0..=7 => 8,
            8..=15 => 16,
            16..=31 => 32,
            _ => 64,
        };
        // FAT: abbastanza lunga per tutti i cluster che restano.
        let (fat_len, clusters) = loop {
            let fat_len = ((total - reserved - root_secs) / spc + 2).saturating_mul(w).div_ceil(512);
            let clusters = total.saturating_sub(reserved + root_secs + 2 * fat_len) / spc;
            if fat32 || clusters < 65525 {
                break (fat_len, clusters);
            }
            spc *= 2;
        };
        if !fat32 && clusters < 4085 {
            return Err(Error::Full);
        }
        let mut b = [0u8; 512];
        let put = |b: &mut [u8; 512], o: usize, v: &[u8]| b[o..o + v.len()].copy_from_slice(v);
        put(&mut b, 0, &[0xEB, if fat32 { 0x58 } else { 0x3C }, 0x90]);
        put(&mut b, 3, b"MSWIN4.1");
        put(&mut b, 11, &512u16.to_le_bytes());
        b[13] = spc as u8;
        put(&mut b, 14, &(reserved as u16).to_le_bytes());
        b[16] = 2;
        b[21] = 0xF8;
        put(&mut b, 24, &63u16.to_le_bytes());
        put(&mut b, 26, &255u16.to_le_bytes());
        put(&mut b, 32, &(total as u32).to_le_bytes());
        let ext = if fat32 {
            put(&mut b, 36, &(fat_len as u32).to_le_bytes());
            put(&mut b, 44, &2u32.to_le_bytes());
            put(&mut b, 48, &1u16.to_le_bytes());
            put(&mut b, 50, &6u16.to_le_bytes());
            64
        } else {
            put(&mut b, 17, &512u16.to_le_bytes());
            put(&mut b, 22, &(fat_len as u16).to_le_bytes());
            36
        };
        b[ext] = 0x80;
        b[ext + 2] = 0x29;
        put(&mut b, ext + 3, &serial.to_le_bytes());
        put(&mut b, ext + 7, if label.is_empty() { b"NO NAME    " } else { &name });
        put(&mut b, ext + 18, if fat32 { b"FAT32   " } else { b"FAT16   " });
        put(&mut b, 510, &[0x55, 0xAA]);

        let root = (reserved + 2 * fat_len) * 512;
        super::zero(d, 0, root + if fat32 { spc } else { root_secs } * 512)?;
        let head: &[u8] = if fat32 { &[0xF8, 0xFF, 0xFF, 0x0F, 0xFF, 0xFF, 0xFF, 0x0F, 0xF8, 0xFF, 0xFF, 0x0F] } else { &[0xF8, 0xFF, 0xFF, 0xFF] };
        for k in 0..2 {
            d.write((reserved + k * fat_len) * 512, head)?;
        }
        if !label.is_empty() {
            let mut e = [0u8; 32];
            e[..11].copy_from_slice(&name);
            e[11] = 0x08;
            d.write(root, &e)?;
        }
        if fat32 {
            let mut info = [0u8; 512];
            put(&mut info, 0, &0x4161_5252u32.to_le_bytes());
            put(&mut info, 484, &0x6141_7272u32.to_le_bytes());
            put(&mut info, 488, &(clusters as u32 - 1).to_le_bytes());
            put(&mut info, 492, &u32::MAX.to_le_bytes());
            put(&mut info, 510, &[0x55, 0xAA]);
            d.write(512, &info)?;
            d.write(7 * 512, &info)?;
            d.write(6 * 512, &b)?;
        }
        d.flush()?;
        d.write(0, &b)?;
        d.flush()
    }
}

pub mod exfat {
    pub use crate::{check, repair};
    use crate::rw::put32;
    use alloc::vec;
    use alloc::vec::Vec;
    use haiku_vol::{Disk, Error};

    /// Tabella delle maiuscole, compressa: `0xFFFF, n` = n caratteri che restano come sono.
    fn upcase() -> Vec<u8> {
        let up = |c: u32| {
            let mut it = char::from_u32(c).map(char::to_uppercase);
            match it.as_mut().map(|i| (i.next(), i.next())) {
                Some((Some(u), None)) if (u as u32) < 0xFFFF => u as u16,
                _ => c as u16,
            }
        };
        let mut out: Vec<u16> = Vec::new();
        let mut c = 0u32;
        while c <= 0xFFFF {
            let same = (c..=0xFFFF).take_while(|&x| up(x) == x as u16).count() as u32;
            if same > 2 {
                out.extend([0xFFFF, same as u16]);
                c += same;
            } else {
                out.push(up(c));
                c += 1;
            }
        }
        out.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    fn sum(data: &[u8], skip: &[usize]) -> u32 {
        data.iter().enumerate().filter(|(i, _)| !skip.contains(i)).fold(0u32, |s, (_, &b)| s.rotate_right(1).wrapping_add(b as u32))
    }

    /// `label`: al massimo 11 unità UTF-16.
    pub fn format<D: Disk + ?Sized>(d: &mut D, label: &str, serial: u32) -> Result<(), Error> {
        let name: Vec<u16> = label.encode_utf16().collect();
        if name.len() > 11 {
            return Err(Error::Name);
        }
        let total = d.len() / 512;
        if total < 2048 {
            return Err(Error::Full);
        }
        // Cluster: 4 KiB fino a 256 MB, 32 KiB fino a 32 GB, poi 128 KiB.
        let shift: u32 = if total <= 1 << 19 { 3 } else if total <= 1 << 26 { 6 } else { 8 };
        let spc = 1u64 << shift;
        let fat_at: u64 = if total < 1 << 17 { 128 } else { 2048 };
        let fat_len = ((total / spc + 2) * 4).div_ceil(512);
        let heap = (fat_at + fat_len).next_multiple_of(fat_at);
        let clusters = (total - heap) / spc;
        if clusters > 0xFFFF_FFF0 {
            return Err(Error::Unsupported("volume troppo grande"));
        }
        let cl = spc * 512;
        let table = upcase();
        let map_len = clusters.div_ceil(8);
        let map_n = map_len.div_ceil(cl);
        let table_n = (table.len() as u64).div_ceil(cl);
        let (table_at, root_at) = (2 + map_n, 2 + map_n + table_n);
        let used = map_n + table_n + 1;
        if used >= clusters {
            return Err(Error::Full);
        }
        let at = |c: u64| (heap + (c - 2) * spc) * 512;

        super::zero(d, 0, 24 * 512)?;
        super::zero(d, fat_at * 512, fat_len * 512)?;
        super::zero(d, heap * 512, used * cl)?;
        // FAT: le due voci riservate e le tre catene (mappa, maiuscole, radice).
        let mut fat: Vec<u32> = vec![0xFFFF_FFF8, 0xFFFF_FFFF];
        for end in [table_at, root_at, root_at + 1] {
            fat.extend((fat.len() as u64 + 1..end).map(|c| c as u32));
            fat.push(0xFFFF_FFFF);
        }
        d.write(fat_at * 512, &fat.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>())?;
        let mut map = vec![0u8; used.div_ceil(8) as usize];
        for k in 0..used as usize {
            map[k / 8] |= 1 << (k % 8);
        }
        d.write(at(2), &map)?;
        d.write(at(table_at), &table)?;
        let mut root = [0u8; 96];
        root[0] = if name.is_empty() { 0x03 } else { 0x83 };
        root[1] = name.len() as u8;
        for (k, c) in name.iter().enumerate() {
            root[2 + 2 * k..4 + 2 * k].copy_from_slice(&c.to_le_bytes());
        }
        (root[32], root[64]) = (0x81, 0x82);
        put32(&mut root, 32 + 20, 2);
        put32(&mut root, 32 + 24, map_len as u32);
        put32(&mut root, 64 + 4, sum(&table, &[]));
        put32(&mut root, 64 + 20, table_at as u32);
        put32(&mut root, 64 + 24, table.len() as u32);
        d.write(at(root_at), &root)?;

        // Regione di avvio: 11 settori più quello della somma, in doppia copia.
        let mut boot = vec![0u8; 12 * 512];
        boot[..11].copy_from_slice(b"\xEB\x76\x90EXFAT   ");
        boot[72..80].copy_from_slice(&total.to_le_bytes());
        for (o, v) in [(80, fat_at), (84, fat_len), (88, heap), (92, clusters), (96, root_at), (100, serial as u64)] {
            put32(&mut boot, o, v as u32);
        }
        boot[105] = 1; // versione 1.00
        (boot[108], boot[109], boot[110], boot[111]) = (9, shift as u8, 1, 0x80);
        boot[112] = 0xFF;
        boot[120..510].fill(0xF4);
        for s in 0..9 {
            boot[s * 512 + 510..s * 512 + 512].copy_from_slice(&[0x55, 0xAA]);
        }
        let check = sum(&boot[..11 * 512], &[106, 107, 112]).to_le_bytes();
        for x in boot[11 * 512..].chunks_mut(4) {
            x.copy_from_slice(&check);
        }
        d.write(12 * 512, &boot)?;
        d.flush()?;
        d.write(0, &boot)?;
        d.flush()
    }
}
