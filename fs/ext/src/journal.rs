//! Registro JBD2 (numeri big-endian): rilettura e scrittura di una transazione per volta.
use super::*;

const MAGIC: u32 = 0xC03B_3998;
const DESCRIPTOR: u32 = 1;
const COMMIT: u32 = 2;
const REVOKE: u32 = 5;
// incompat del registro: revoche, 64 bit, checksum v3. Il resto (checksum v2, fast_commit…) non è
// provato e si rifiuta.
const J_64BIT: u32 = 2;
const J_CSUM3: u32 = 0x10;

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn put(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_be_bytes());
}

struct Journal {
    /// Blocco fisico di ogni blocco del registro.
    map: Vec<u64>,
    sb: Vec<u8>,
    first: u32,
    len: u32,
    feat: u32,
    seed: u32,
}

impl Journal {
    fn next(&self, b: u32) -> u32 {
        if b + 1 >= self.len { self.first } else { b + 1 }
    }
    fn sums(&self) -> bool {
        self.feat & J_CSUM3 != 0
    }
    /// Byte di una voce del descrittore.
    fn tag(&self) -> usize {
        match (self.sums(), self.feat & J_64BIT != 0) {
            (true, _) => 16,
            (false, true) => 12,
            (false, false) => 8,
        }
    }
    /// Checksum di un blocco di controllo, con il campo in `at` contato a zero.
    fn sum(&self, b: &[u8], at: usize) -> u32 {
        crc32c(crc32c(crc32c(self.seed, &b[..at]), &[0; 4]), &b[at + 4..])
    }
    /// Il superblocco del registro non usa il seme dell'uuid.
    fn sb_sum(&self) -> u32 {
        let mut b = self.sb[..1024].to_vec();
        b[0xFC..0x100].fill(0);
        crc32c(!0, &b)
    }
    fn header(&self, b: &mut [u8], kind: u32, seq: u32) {
        put(b, 0, MAGIC);
        put(b, 4, kind);
        put(b, 8, seq);
    }
}

impl<D: Disk> Ext<D> {
    fn journal(&mut self) -> R<Journal> {
        if le32(&self.sb()?, 228) != 0 {
            return Err(Error::Unsupported("ext: registro su un altro disco"));
        }
        let ino = self.inode(8)?;
        let (mut runs, _) = self.map(8, &ino)?;
        runs.sort_unstable_by_key(|r| r.l);
        let mut map = Vec::new();
        for r in runs {
            if r.l != map.len() as u64 || !r.init {
                return Err(Error::Corrupt);
            }
            map.extend(r.p..r.p + r.len);
        }
        let sb = self.block(*map.first().ok_or(Error::Corrupt)?)?;
        let (kind, first, len) = (be32(&sb, 4), be32(&sb, 20), be32(&sb, 16));
        let v2 = kind == 4;
        let feat = if v2 { be32(&sb, 40) } else { 0 };
        if be32(&sb, 0) != MAGIC || !(3..=4).contains(&kind) || be32(&sb, 12) as u64 != self.bs || first == 0 || first >= len || len as usize > map.len() {
            return Err(Error::Corrupt);
        }
        if feat & !(1 | J_64BIT | J_CSUM3) != 0 || (v2 && be32(&sb, 44) != 0) {
            return Err(Error::Unsupported("ext: registro con funzioni non gestite"));
        }
        let seed = crc32c(!0, &sb[48..64]);
        let j = Journal { map, sb, first, len, feat, seed };
        if j.sums() && j.sb_sum() != be32(&j.sb, 0xFC) {
            return Err(Error::Corrupt);
        }
        Ok(j)
    }

    /// Segna nel registro dove comincia ciò che va rigiocato (0 = niente). Cambia un solo settore.
    fn mark(&mut self, j: &mut Journal, start: u32, seq: u32) -> R<()> {
        put(&mut j.sb, 24, seq);
        put(&mut j.sb, 28, start);
        if j.sums() {
            let c = j.sb_sum();
            put(&mut j.sb, 0xFC, c);
        }
        self.disk.write(j.map[0] * self.bs, &j.sb[..512])?;
        self.disk.flush()
    }

    /// Accende o spegne il segno «da rigiocare» nel superblocco sul disco.
    fn flag(&mut self, on: bool) -> R<()> {
        let mut sb = vec![0u8; 1024];
        self.disk.read(1024, &mut sb)?;
        let f = le32(&sb, 96) & !I_RECOVER | if on { I_RECOVER } else { 0 };
        put32(&mut sb, 96, f);
        if self.csum() {
            let c = crc32c(!0, &sb[..0x3FC]);
            put32(&mut sb, 0x3FC, c);
        }
        self.disk.write(1024, &sb)?;
        self.disk.flush()
    }

    /// Mette in `dirty` le transazioni complete del registro. `Some(seq)` se poi va chiuso con
    /// [`Ext::checkpoint`].
    pub(crate) fn replay(&mut self) -> R<Option<u32>> {
        if self.compat & C_JOURNAL == 0 {
            return Ok(None);
        }
        let sb = self.sb()?;
        let j = self.journal()?;
        let (start, mut seq) = (be32(&j.sb, 28), be32(&j.sb, 24));
        if start == 0 {
            let stale = le32(&sb, 96) & I_RECOVER != 0 || (self.csum() && !self.sb_sum_ok(&sb));
            return Ok(stale.then_some(seq));
        }
        if start < j.first || start >= j.len {
            return Err(Error::Corrupt);
        }
        let mut at = start;
        let mut seen = 0;
        // Copie da rigiocare (destinazione, blocco del registro, transazione, marcata) e revoche.
        let mut copies: Vec<(u64, u32, u32, bool)> = Vec::new();
        let mut revoked: BTreeMap<u64, u32> = BTreeMap::new();
        let (mut tx_copies, mut tx_revoked, mut bad) = (Vec::new(), Vec::new(), false);
        while seen < j.len {
            let b = self.block(j.map[at as usize])?;
            if be32(&b, 0) != MAGIC || be32(&b, 8) != seq {
                break;
            }
            let kind = be32(&b, 4);
            if (kind == DESCRIPTOR || kind == REVOKE) && j.sums() && j.sum(&b, b.len() - 4) != be32(&b, b.len() - 4) {
                break;
            }
            at = j.next(at);
            seen += 1;
            match kind {
                DESCRIPTOR => {
                    let end = b.len() - if j.sums() { 4 } else { 0 };
                    let mut o = 12;
                    while o + j.tag() <= end {
                        let v3 = j.sums();
                        let flags = if v3 { be32(&b, o + 4) } else { be16(&b, o + 6) as u32 };
                        let mut to = be32(&b, o) as u64;
                        if j.feat & J_64BIT != 0 {
                            to |= (be32(&b, o + 8) as u64) << 32;
                        }
                        if v3 {
                            let data = self.block(j.map[at as usize])?;
                            let c = crc32c(crc32c(j.seed, &seq.to_be_bytes()), &data);
                            bad |= c != be32(&b, o + 12);
                        }
                        tx_copies.push((to, at, seq, flags & 1 != 0));
                        at = j.next(at);
                        seen += 1;
                        o += j.tag() + if flags & 2 != 0 { 0 } else { 16 };
                        if flags & 8 != 0 {
                            break;
                        }
                    }
                }
                REVOKE => {
                    let n = (be32(&b, 12) as usize).min(b.len());
                    let w = if j.feat & J_64BIT != 0 { 8 } else { 4 };
                    let mut o = 16;
                    while o + w <= n {
                        let hi = if w == 8 { (be32(&b, o) as u64) << 32 } else { 0 };
                        tx_revoked.push((hi | be32(&b, o + w - 4) as u64, seq));
                        o += w;
                    }
                }
                COMMIT => {
                    if j.sums() && j.sum(&b, 16) != be32(&b, 16) {
                        break;
                    }
                    // Transazione chiusa ma con dati guasti: non si rigioca nulla.
                    if bad {
                        return Err(Error::Corrupt);
                    }
                    copies.append(&mut tx_copies);
                    revoked.extend(tx_revoked.drain(..));
                    seq = seq.wrapping_add(1);
                }
                _ => break,
            }
        }
        for (to, from, s, escaped) in copies {
            if revoked.get(&to).is_some_and(|&r| r >= s) {
                continue;
            }
            if to >= self.blocks {
                return Err(Error::Corrupt);
            }
            let mut data = self.block(j.map[from as usize])?;
            if escaped {
                put(&mut data, 0, MAGIC);
            }
            self.dirty.insert(to, data);
        }
        Ok(Some(seq))
    }

    /// Porta `dirty` al suo posto e chiude il registro: la prossima transazione sarà `seq`.
    pub(crate) fn checkpoint(&mut self, seq: u32) -> R<()> {
        // Il superblocco riscritto tiene il segno: finché il registro è pieno deve restare.
        if !self.dirty.is_empty() {
            let mut sb = self.sb()?;
            let f = le32(&sb, 96) | I_RECOVER;
            put32(&mut sb, 96, f);
            self.put_sb(sb)?;
        }
        for (&n, b) in &self.dirty {
            self.disk.write(n * self.bs, b)?;
        }
        self.disk.flush()?;
        self.dirty.clear();
        let mut j = self.journal()?;
        self.mark(&mut j, 0, seq)?;
        self.flag(false)
    }

    /// Scrive la transazione nel registro, la rende valida e la porta al suo posto. Un errore di
    /// scrittura lascia il volume in sola lettura.
    pub(crate) fn commit(&mut self) -> R<()> {
        if self.dirty.is_empty() {
            return Ok(());
        }
        let r = self.try_commit();
        if !matches!(r, Ok(()) | Err(Error::Full)) {
            self.ro = Some(Why::Dirty);
        }
        r
    }

    fn try_commit(&mut self) -> R<()> {
        let mut sb = self.sb()?;
        let f = le32(&sb, 96) | I_RECOVER;
        put32(&mut sb, 96, f);
        put32(&mut sb, 48, self.now);
        self.put_sb(sb)?;
        let mut j = self.journal()?;
        if be32(&j.sb, 28) != 0 || (j.feat & J_64BIT == 0 && self.blocks > u32::MAX as u64) {
            return Err(Error::ReadOnly(Why::Dirty));
        }
        let seq = be32(&j.sb, 24);
        let bs = self.bs as usize;
        let tail = if j.sums() { 4 } else { 0 };
        let per = (bs - 12 - tail - 16) / j.tag();
        let n = self.dirty.len();
        if n + n.div_ceil(per) + 1 > (j.len - j.first) as usize {
            return Err(Error::Full);
        }
        // I dati dei file (già scritti) arrivano sul disco prima di ciò che li nomina.
        self.disk.flush()?;
        let blocks: Vec<(u64, Vec<u8>)> = self.dirty.iter().map(|(&n, b)| (n, b.clone())).collect();
        let mut at = j.first;
        for chunk in blocks.chunks(per) {
            let mut d = vec![0u8; bs];
            j.header(&mut d, DESCRIPTOR, seq);
            let desc_at = at;
            at += 1;
            let mut o = 12;
            for (i, (to, data)) in chunk.iter().enumerate() {
                let mut data = data.clone();
                let mut flags = if i == 0 { 0 } else { 2 };
                if be32(&data, 0) == MAGIC {
                    put(&mut data, 0, 0);
                    flags |= 1;
                }
                if i + 1 == chunk.len() {
                    flags |= 8;
                }
                put(&mut d, o, *to as u32);
                if j.sums() {
                    put(&mut d, o + 4, flags);
                    put(&mut d, o + 12, crc32c(crc32c(j.seed, &seq.to_be_bytes()), &data));
                } else {
                    d[o + 6..o + 8].copy_from_slice(&(flags as u16).to_be_bytes());
                }
                if j.feat & J_64BIT != 0 {
                    put(&mut d, o + 8, (*to >> 32) as u32);
                }
                // Dopo la prima voce senza «stesso uuid» viene l'uuid del registro.
                o += j.tag();
                if i == 0 {
                    d[o..o + 16].copy_from_slice(&j.sb[48..64]);
                    o += 16;
                }
                self.disk.write(j.map[at as usize] * self.bs, &data)?;
                at += 1;
            }
            if j.sums() {
                let c = j.sum(&d, bs - 4);
                put(&mut d, bs - 4, c);
            }
            self.disk.write(j.map[desc_at as usize] * self.bs, &d)?;
        }
        let mut c = vec![0u8; bs];
        j.header(&mut c, COMMIT, seq);
        if j.sums() {
            let s = j.sum(&c, 16);
            put(&mut c, 16, s);
        }
        self.disk.write(j.map[at as usize] * self.bs, &c)?;
        self.disk.flush()?;
        self.flag(true)?;
        let first = j.first;
        self.mark(&mut j, first, seq)?;
        self.checkpoint(seq.wrapping_add(1))
    }
}
