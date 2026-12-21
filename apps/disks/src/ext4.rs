//! ext2/3/4: fin dove è occupato il volume e riduzione **senza spostare file** (docs/boot-plan.md §7).
//! Si tolgono solo gruppi di blocchi in coda che contengono soltanto i propri metadati: bitmap
//! uguale all'attesa, nessun inode. Come `resize2fs` si aggiornano superblocco (e le sue copie) e
//! l'inode 7 (blocchi GDT riservati). Nel dubbio si rifiuta: funzioni non note, volume non pulito
//! o da riparare (`needs_recovery`, orfani), `meta_bg`, `bigalloc`, `sparse_super2`.
use crate::prelude::*;
use alloc::collections::BTreeMap;

use crate::gpt::Part;
use crate::sector::{self, Dev};

const fn table() -> [u32; 256] {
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
}
static T: [u32; 256] = table();

/// CRC32C come lo usa ext4 (senza inversione finale).
fn crc32c(mut c: u32, b: &[u8]) -> u32 {
    for &x in b {
        c = T[((c ^ x as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c
}

fn crc16(mut c: u16, b: &[u8]) -> u16 {
    for &x in b {
        c ^= x as u16;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xA001 } else { c >> 1 };
        }
    }
    c
}

fn le16(b: &[u8], o: usize) -> u64 {
    u16::from_le_bytes([b[o], b[o + 1]]) as u64
}
fn le32(b: &[u8], o: usize) -> u64 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as u64
}
fn put(b: &mut [u8], o: usize, v: u64, n: usize) {
    b[o..o + n].copy_from_slice(&v.to_le_bytes()[..n]);
}

/// Legge `len` byte dal byte `at` della partizione (anche non allineati).
fn rd(d: &Dev, p: &Part, at: u64, len: usize) -> Result<Vec<u8>, String> {
    let (lba, off) = (at / 512, (at % 512) as usize);
    let b = sector::read(d, p.first + lba, (off + len).div_ceil(512) as u64).map_err(|_| "ext4: lettura non riuscita")?;
    Ok(b[off..off + len].to_vec())
}

fn wr(d: &Dev, p: &Part, at: u64, data: &[u8]) -> Result<(), String> {
    let (lba, off) = (at / 512, (at % 512) as usize);
    let n = (off + data.len()).div_ceil(512);
    let mut b = sector::read(d, p.first + lba, n as u64).map_err(|_| "ext4: lettura non riuscita")?;
    b[off..off + data.len()].copy_from_slice(data);
    sector::write(d, p.first + lba, &b).map_err(|_| "ext4: scrittura non riuscita".into())
}

struct Fs {
    bs: u64,
    bpg: u64,
    ipg: u64,
    first: u64,
    blocks: u64,
    n: u64,
    gdt: u64,
    dsz: usize,
    res: u64,
    isz: usize,
    itb: u64,
    sparse: bool,
    resize: bool,
    csum: bool,
    big: bool,
    csum16: bool,
    seed: u32,
    /// Estensioni del registro (journal), se c'è; l'inode 8 vive nel gruppo 0.
    jour: Vec<(u64, u64)>,
    sb: Vec<u8>,
    desc: Vec<u8>,
}

impl Fs {
    /// Checksum del descrittore `g` (metadata_csum o gdt_csum), `desc` = i suoi byte.
    fn gcsum(&self, g: u64, desc: &[u8]) -> u64 {
        if self.csum {
            let c = crc32c(crc32c(self.seed, &(g as u32).to_le_bytes()), &desc[..0x1E]);
            let c = crc32c(c, &[0, 0]);
            (if desc.len() > 0x20 { crc32c(c, &desc[0x20..]) } else { c } & 0xFFFF) as u64
        } else {
            let c = crc16(crc16(crc16(0xFFFF, &self.sb[104..120]), &(g as u32).to_le_bytes()), &desc[..0x1E]);
            (if desc.len() > 0x20 { crc16(c, &desc[0x20..]) } else { c }) as u64
        }
    }
    fn d(&self, g: u64, o: usize, n: usize) -> u64 {
        let b = &self.desc[g as usize * self.dsz..];
        if n == 2 { le16(b, o) } else { le32(b, o) }
    }
    fn hi(&self, g: u64, lo: usize, hi: usize, n: usize) -> u64 {
        self.d(g, lo, n) | if self.big { self.d(g, hi, n) << (8 * n) } else { 0 }
    }
    fn bb(&self, g: u64) -> u64 {
        self.hi(g, 0, 32, 4)
    }
    fn ib(&self, g: u64) -> u64 {
        self.hi(g, 4, 36, 4)
    }
    fn it(&self, g: u64) -> u64 {
        self.hi(g, 8, 40, 4)
    }
    fn free_blocks(&self, g: u64) -> u64 {
        self.hi(g, 12, 44, 2)
    }
    fn free_inodes(&self, g: u64) -> u64 {
        self.hi(g, 14, 46, 2)
    }
    fn flags(&self, g: u64) -> u64 {
        self.d(g, 18, 2)
    }
    /// Il gruppo ha una copia di superblocco e GDT.
    fn has_super(&self, g: u64) -> bool {
        if !self.sparse || g <= 1 {
            return true;
        }
        [3u64, 5, 7].iter().any(|&b| {
            let mut x = b;
            while x < g {
                x *= b;
            }
            x == g
        })
    }
    fn apb(&self) -> u64 {
        self.bs / 4
    }
    /// Blocchi GDT per `k` gruppi.
    fn gdt_for(&self, k: u64) -> u64 {
        (k * self.dsz as u64).div_ceil(self.bs)
    }
    /// Senza inode 7 il numero dei blocchi GDT deve restare (liberarli toccherebbe ogni copia).
    fn k_floor(&self) -> u64 {
        if self.resize || self.gdt <= 1 { 1 } else { (self.gdt - 1) * (self.bs / self.dsz as u64) + 1 }
    }
}

fn load(d: &Dev, p: &Part) -> Result<Fs, String> {
    let sb = rd(d, p, 1024, 1024)?;
    if le16(&sb, 56) != 0xEF53 {
        return Err("non è un volume ext".into());
    }
    let (compat, incompat, ro) = (le32(&sb, 92), le32(&sb, 96), le32(&sb, 100));
    // Solo funzioni note e innocue per questa riduzione.
    if compat & !0x83C != 0 || incompat & !0x3_E6C2 != 0 || ro & !0xA57B != 0 {
        return Err("ext4: funzioni non gestite (meta_bg, bigalloc, sparse_super2…): riducilo da Linux".into());
    }
    if le16(&sb, 58) & 1 == 0 || le16(&sb, 58) & 2 != 0 || le32(&sb, 232) != 0 {
        return Err("Linux non è stato spento del tutto (volume sporco): avvialo e spegnilo bene, o usa e2fsck".into());
    }
    let bs = 1024u64 << le32(&sb, 24).min(6);
    let (bpg, ipg, first) = (le32(&sb, 32), le32(&sb, 40), le32(&sb, 20));
    let big = incompat & 0x80 != 0;
    let blocks = le32(&sb, 4) | if big { le32(&sb, 336) << 32 } else { 0 };
    let isz = if le32(&sb, 76) >= 1 { le16(&sb, 88) as usize } else { 128 };
    let dsz = if big { le16(&sb, 254) as usize } else { 32 };
    if bpg == 0 || bpg > bs * 8 || ipg == 0 || first > 1 || blocks <= first || isz < 128 || isz > bs as usize || !dsz.is_power_of_two() || dsz < if big { 64 } else { 32 } || dsz as u64 > bs {
        return Err("ext4: parametri strani".into());
    }
    let n = (blocks - first).div_ceil(bpg);
    if le32(&sb, 0) != n * ipg || blocks * bs / 512 > p.sectors() {
        return Err("ext4: parametri strani".into());
    }
    let gdt = (n * dsz as u64).div_ceil(bs);
    let resize = compat & 0x10 != 0;
    let csum = ro & 0x400 != 0;
    let seed = if csum && incompat & 0x2000 != 0 { le32(&sb, 624) as u32 } else { crc32c(!0, &sb[104..120]) };
    let desc = rd(d, p, (first + 1) * bs, (gdt * bs) as usize)?;
    let mut f = Fs { bs, bpg, ipg, first, blocks, n, gdt, dsz, res: if resize { le16(&sb, 206) } else { 0 }, isz, itb: (ipg * isz as u64).div_ceil(bs), sparse: ro & 1 != 0, resize, csum, big, csum16: !csum && ro & 0x10 != 0, seed, jour: vec![], sb, desc };
    if compat & 4 != 0 {
        f.jour = journal(d, p, &f)?;
    }
    Ok(f)
}

/// Estensioni del registro. Si rifiuta se non si legge bene o c'è qualcosa da rigiocare.
fn journal(d: &Dev, p: &Part, f: &Fs) -> Result<Vec<(u64, u64)>, String> {
    let no = || String::from("ext4: registro (journal) non leggibile: riducilo da Linux");
    if le32(&f.sb, 224) != 8 || f.it(0) == 0 {
        return Err(no());
    }
    let ino = rd(d, p, f.it(0) * f.bs + 7 * f.isz as u64, f.isz)?;
    // Solo estensioni senza indici (come le fa mke2fs): magic, voci, profondità 0.
    if le32(&ino, 32) & 0x8_0000 == 0 || le16(&ino, 40) != 0xF30A || le16(&ino, 46) != 0 || le16(&ino, 42) == 0 || le16(&ino, 42) > 4 {
        return Err(no());
    }
    let mut v = Vec::new();
    for i in 0..le16(&ino, 42) as usize {
        let (len, hi, lo) = (le16(&ino, 40 + 12 + i * 12 + 4), le16(&ino, 40 + 12 + i * 12 + 6), le32(&ino, 40 + 12 + i * 12 + 8));
        let (len, start) = (if len > 32768 { len - 32768 } else { len }, hi << 32 | lo);
        if len == 0 || start == 0 || start + len > f.blocks {
            return Err(no());
        }
        v.push((start, start + len));
        if i == 0 && le32(&ino, 52) != 0 {
            return Err(no());
        }
    }
    // Registro vuoto: s_start (big endian) a zero nel suo superblocco.
    let j = rd(d, p, v[0].0 * f.bs, 64)?;
    if u32::from_be_bytes(j[0..4].try_into().unwrap()) != 0xC03B_3998 || u32::from_be_bytes(j[28..32].try_into().unwrap()) != 0 {
        return Err("Linux non è stato spento del tutto (registro da rigiocare): avvialo e spegnilo bene".into());
    }
    Ok(v)
}

impl Fs {
    /// Bitmap attesa del gruppo `g` con solo i metadati dei primi `k` gruppi (e il registro se `jour`).
    fn expect(&self, g: u64, metas: &[(u64, u64, u64)], k: u64, jour: bool, gr: u64) -> Vec<u8> {
        let gs = self.first + g * self.bpg;
        let nb = self.bpg.min(self.blocks - gs);
        let mut exp = vec![0u8; self.bs as usize];
        let mut mark = |s: u64, e: u64| {
            for b in s.max(gs)..e.min(gs + nb) {
                let i = (b - gs) as usize;
                exp[i / 8] |= 1 << (i % 8);
            }
        };
        if self.has_super(g) {
            mark(gs, gs + 1 + gr);
        }
        for &(a, b) in self.jour.iter().filter(|_| jour) {
            mark(a, b);
        }
        for m in metas.iter().filter(|m| m.0 < gs + nb && m.1 > gs && m.2 < k) {
            mark(m.0, m.1);
        }
        exp
    }

    /// Il gruppo `g` ha solo i suoi metadati: nessun inode, bitmap uguale all'attesa.
    fn empty(&self, d: &Dev, p: &Part, g: u64, metas: &[(u64, u64, u64)]) -> Result<bool, String> {
        if self.flags(g) & 1 == 0 && self.free_inodes(g) != self.ipg {
            return Ok(false);
        }
        if self.flags(g) & 2 != 0 {
            return Ok(true);
        }
        let nb = self.bpg.min(self.blocks - self.first - g * self.bpg);
        let exp = self.expect(g, metas, self.n, true, self.gdt + self.res);
        let bm = rd(d, p, self.bb(g) * self.bs, self.bs as usize)?;
        Ok((0..nb as usize).all(|i| (bm[i / 8] >> (i % 8)) & 1 == (exp[i / 8] >> (i % 8)) & 1))
    }
}

/// Il volume e quanti gruppi servono come minimo.
fn analyze(d: &Dev, p: &Part) -> Result<(Fs, Vec<(u64, u64, u64)>, u64), String> {
    let f = load(d, p)?;
    let mut metas: Vec<(u64, u64, u64)> = Vec::new();
    for g in 0..f.n {
        metas.extend([(f.bb(g), f.bb(g) + 1, g), (f.ib(g), f.ib(g) + 1, g), (f.it(g), f.it(g) + f.itb, g)]);
    }
    metas.sort();
    let mut k = f.n;
    while k > 1 && f.empty(d, p, k - 1, &metas)? {
        k -= 1;
    }
    k = settle(&f, &metas, k.max(f.k_floor()).min(f.n));
    Ok((f, metas, k))
}

/// Alza `k` finché i metadati dei gruppi tenuti restano nella parte tenuta (e viceversa) e il
/// registro non resta a cavallo del taglio.
fn settle(f: &Fs, metas: &[(u64, u64, u64)], mut k: u64) -> u64 {
    let (jmin, jmax) = f.jour.iter().fold((u64::MAX, 0), |(a, b), &(s, e)| (a.min(s), b.max(e)));
    while k < f.n {
        let ks = f.first + k * f.bpg;
        let mut nk = k;
        for &(s, e, g) in metas {
            if g < k && e > ks {
                nk = nk.max((e - 1 - f.first) / f.bpg + 1);
            }
            let _ = (s, g);
        }
        if jmin < ks && jmax > ks {
            nk = nk.max((jmax - 1 - f.first) / f.bpg + 1);
        }
        if nk == k {
            break;
        }
        k = nk.min(f.n);
    }
    k
}

/// Byte occupati: fin dove si può ridurre.
pub fn extent(d: &Dev, p: &Part) -> Result<u64, String> {
    let (f, _, k) = analyze(d, p)?;
    Ok(if k >= f.n { f.blocks * f.bs } else { (f.first + k * f.bpg) * f.bs })
}

/// Riduce a `new_sectors` (la partizione la riduce poi `ops`): il file system si ferma all'ultimo
/// gruppo intero che ci sta. Il volume resta segnato «da controllare» (e2fsck lo ripassa).
pub fn shrink(d: &Dev, p: &Part, new_sectors: u64) -> Result<(), String> {
    let (f, metas, kmin) = analyze(d, p)?;
    let fit = (new_sectors * 512 / f.bs).saturating_sub(f.first) / f.bpg;
    let mut k = fit.min(f.n);
    // Registro a cavallo del taglio: ci si ferma prima (poi sparisce con i gruppi tolti).
    let jmin = f.jour.iter().map(|j| j.0).min().unwrap_or(u64::MAX);
    if k < f.n && jmin < f.first + k * f.bpg && jmin >= f.first + kmin * f.bpg {
        k = (jmin - f.first) / f.bpg;
    }
    if k < kmin {
        return Err("ext4: i dati occupano più di così (i file non si spostano): riduci da Linux con resize2fs o GParted".into());
    }
    if k == f.n {
        return Ok(());
    }
    if settle(&f, &metas, k) != k {
        return Err("ext4: disposizione dei metadati non adatta: riducilo da Linux".into());
    }
    let (bs, n, gdt2) = (f.bs, f.n, f.gdt_for(k));
    let new_blocks = f.first + k * f.bpg;
    let res2 = if f.resize { (f.res + f.gdt - gdt2).min(f.apb()) } else { f.res };
    let mut sb = f.sb.clone();
    let sub = |a: u64, b: u64| a.checked_sub(b).ok_or(String::from("ext4: conti non tornano"));
    // I metadati dei gruppi tolti che stanno nella parte tenuta (flex_bg) tornano liberi.
    let ks = new_blocks;
    let mut clear: BTreeMap<u64, Vec<(u64, bool)>> = BTreeMap::new();
    for g in k..n {
        for (a, b) in [(f.bb(g), f.bb(g) + 1), (f.ib(g), f.ib(g) + 1), (f.it(g), f.it(g) + f.itb)] {
            for x in a..b.min(ks) {
                clear.entry((x - f.first) / f.bpg).or_default().push((x, false));
            }
        }
    }
    // Blocchi GDT che non entrano più tra i riservati: liberi in ogni copia tenuta.
    for g in (0..k).filter(|&g| f.has_super(g)) {
        let gs = f.first + g * f.bpg;
        for x in gs + 1 + gdt2 + res2..gs + 1 + f.gdt + f.res {
            clear.entry(g).or_default().push((x, true));
        }
    }
    let back: u64 = clear.values().map(|v| v.len() as u64).sum();
    let gone: u64 = (k..n).map(|g| f.free_blocks(g)).sum();
    let free = sub(le32(&sb, 12) | if f.big { le32(&sb, 344) << 32 } else { 0 }, gone)? + back;
    let r = le32(&sb, 8) | if f.big { le32(&sb, 340) << 32 } else { 0 };
    put(&mut sb, 4, new_blocks, 4);
    put(&mut sb, 12, free, 4);
    put(&mut sb, 8, r * k / n, 4);
    if f.big {
        put(&mut sb, 336, new_blocks >> 32, 4);
        put(&mut sb, 344, free >> 32, 4);
        put(&mut sb, 340, (r * k / n) >> 32, 4);
    }
    put(&mut sb, 0, k * f.ipg, 4);
    let fi = sub(le32(&sb, 16), (n - k) * f.ipg)?;
    put(&mut sb, 16, fi, 4);
    put(&mut sb, 206, res2, 2);
    let st = le16(&sb, 58) & !1;
    put(&mut sb, 58, st, 2);
    // Registro tutto nella parte tolta: si toglie (come `tune2fs -O ^has_journal`; si rimette con `tune2fs -j`).
    let drop_j = !f.jour.is_empty() && jmin >= new_blocks;
    if drop_j {
        let c = le32(&sb, 92) & !4;
        put(&mut sb, 92, c, 4);
        sb[224..228].fill(0);
        sb[0xFD] = 0;
        sb[0x10C..0x150].fill(0);
        let ino0 = vec![0u8; f.isz];
        wr(d, p, f.it(0) * bs + 7 * f.isz as u64, &ino0)?;
    }
    let seal = |b: &mut [u8]| {
        if f.csum {
            let c = crc32c(!0, &b[..0x3FC]);
            put(b, 0x3FC, c as u64, 4);
        }
    };
    seal(&mut sb);
    let backups: Vec<u64> = (1..k).filter(|&g| f.has_super(g)).collect();

    // Inode 7 (blocchi GDT riservati): rifatto con i blocchi GDT liberati in più.
    if f.resize {
        if backups.len() as u64 > f.apb() {
            return Err("ext4: troppi gruppi con copie".into());
        }
        let at = f.it(0) * bs + 6 * f.isz as u64;
        let mut ino = rd(d, p, at, f.isz)?;
        let dind = le32(&ino, 40 + 13 * 4);
        if dind == 0 {
            return Err("ext4: inode 7 senza blocco indiretto".into());
        }
        let mut di = vec![0u8; bs as usize];
        for r in 0..res2 {
            let blk = f.first + 1 + gdt2 + r;
            put(&mut di, ((gdt2 + r) % f.apb()) as usize * 4, blk, 4);
            let mut ind = vec![0u8; bs as usize];
            for (j, g) in backups.iter().enumerate() {
                put(&mut ind, j * 4, blk + g * f.bpg, 4);
            }
            wr(d, p, blk * bs, &ind)?;
        }
        wr(d, p, dind * bs, &di)?;
        let sectors = (1 + res2 + res2 * backups.len() as u64) * bs / 512;
        put(&mut ino, 28, sectors & 0xFFFF_FFFF, 4);
        put(&mut ino, 116, sectors >> 32, 2);
        if f.csum {
            let extra = f.isz > 128 && le16(&ino, 128) >= 4;
            put(&mut ino, 124, 0, 2);
            if extra {
                put(&mut ino, 130, 0, 2);
            }
            let s = crc32c(crc32c(f.seed, &7u32.to_le_bytes()), &ino[100..104]);
            let c = crc32c(s, &ino);
            put(&mut ino, 124, c as u64 & 0xFFFF, 2);
            if extra {
                put(&mut ino, 130, (c >> 16) as u64, 2);
            }
        }
        wr(d, p, at, &ino)?;
    }
    // GDT: via i descrittori dei gruppi tolti.
    let mut desc = f.desc.clone();
    let seg = (f.bpg / 8) as usize;
    for (&h, blocks) in &clear {
        // Gruppo «non inizializzato»: la bitmap si ricalcola dal superblocco, bastano i conti.
        let uninit = f.flags(h) & 2 != 0;
        if uninit && blocks.iter().any(|b| !b.1) {
            return Err("ext4: bitmap dei blocchi non inizializzata: riducilo da Linux".into());
        }
        let gs = f.first + h * f.bpg;
        let mut bm = if uninit { vec![] } else { rd(d, p, f.bb(h) * bs, bs as usize)? };
        for &(x, _) in blocks.iter().filter(|_| !uninit) {
            let i = (x - gs) as usize;
            if bm[i / 8] >> (i % 8) & 1 == 0 {
                return Err("ext4: conti non tornano (bitmap)".into());
            }
            bm[i / 8] &= !(1 << (i % 8));
        }
        if !uninit {
            wr(d, p, f.bb(h) * bs, &bm)?;
        }
        let o = h as usize * f.dsz;
        let fb = f.free_blocks(h) + blocks.len() as u64;
        put(&mut desc, o + 12, fb & 0xFFFF, 2);
        if f.big {
            put(&mut desc, o + 44, fb >> 16, 2);
        }
        if f.csum && !uninit {
            let c = crc32c(f.seed, &bm[..seg]) as u64;
            put(&mut desc, o + 24, c & 0xFFFF, 2);
            if f.big {
                put(&mut desc, o + 56, c >> 16, 2);
            }
        }
        if f.csum || f.csum16 {
            let c = f.gcsum(h, &desc[o..o + f.dsz]);
            put(&mut desc, o + 30, c, 2);
        }
    }
    // L'ultimo gruppo tenuto non può essere «non inizializzato»: la bitmap si scrive.
    let h = k - 1;
    if f.flags(h) & 2 != 0 {
        let mut bm = f.expect(h, &metas, k, !drop_j, gdt2 + res2);
        for i in f.bpg as usize..bs as usize * 8 {
            bm[i / 8] |= 1 << (i % 8);
        }
        wr(d, p, f.bb(h) * bs, &bm)?;
        let o = h as usize * f.dsz;
        put(&mut desc, o + 18, f.flags(h) & !2, 2);
        if f.csum {
            let c = crc32c(f.seed, &bm[..seg]) as u64;
            put(&mut desc, o + 24, c & 0xFFFF, 2);
            if f.big {
                put(&mut desc, o + 56, c >> 16, 2);
            }
        }
        if f.csum || f.csum16 {
            let c = f.gcsum(h, &desc[o..o + f.dsz]);
            put(&mut desc, o + 30, c, 2);
        }
    }
    desc[(k as usize * f.dsz)..].fill(0);
    wr(d, p, (f.first + 1) * bs, &desc[..(gdt2 * bs) as usize])?;
    // Copie del superblocco, poi per ultimo quello vero.
    for g in backups {
        let at = (f.first + g * f.bpg) * bs;
        let mut b = rd(d, p, at, 1024)?;
        if le16(&b, 56) == 0xEF53 {
            for (o, l) in [(0, 20), (58, 2), (206, 2), (336, 12)] {
                b[o..o + l].copy_from_slice(&sb[o..o + l]);
            }
            seal(&mut b);
            wr(d, p, at, &b)?;
        }
    }
    wr(d, p, 1024, &sb)
}
