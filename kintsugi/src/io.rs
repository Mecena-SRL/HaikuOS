//! Livello fisico del pool: dispositivi, allocatore, space map persistente, superblocchi a
//! anello, scrittura (compressione, cifratura, copie su dispositivi diversi) e lettura con
//! verifica e auto-riparazione.

use crate::blake3;
use crate::crypto::Keys;
use crate::dev::{BlockDevice, BS};
use crate::enc::{R, W};
use crate::lz;
use crate::ptr::*;
use crate::Error;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec::Vec;

/// Blocchi riservati a inizio e fine di ogni dispositivo (etichette e superblocchi).
pub const LABEL: u64 = 16;
/// Superblocchi nell'anello: le ultime `RING` transazioni restano montabili.
pub const RING: u64 = 8;
/// Transazioni per cui un blocco liberato non viene riusato (riavvolgimento sicuro).
pub const QUARANTINE: u64 = 2;
pub const MAX_DEVS: usize = 16;
const MAGIC: &[u8; 8] = b"KINTSUGI";
const VERSION: u32 = 1;
const CHUNK_BITS: u64 = (BS * 8) as u64;
const IDX_FAN: usize = BS / 40;

#[derive(Clone)]
pub struct Bitmap(pub Vec<u64>);

impl Bitmap {
    pub fn new(n: u64) -> Self {
        Bitmap(alloc::vec![0; ((n + 63) / 64) as usize])
    }
    #[inline]
    pub fn get(&self, i: u64) -> bool {
        self.0[(i / 64) as usize] >> (i % 64) & 1 == 1
    }
    #[inline]
    pub fn set(&mut self, i: u64, v: bool) {
        let w = &mut self.0[(i / 64) as usize];
        if v {
            *w |= 1 << (i % 64);
        } else {
            *w &= !(1 << (i % 64));
        }
    }
    pub fn set_range(&mut self, a: u64, n: u64, v: bool) {
        for i in a..a + n {
            self.set(i, v);
        }
    }
    /// Prima sequenza di `n` bit liberi in [from, end).
    fn find(&self, n: u64, from: u64, end: u64) -> Option<u64> {
        let mut i = from;
        let mut run = 0;
        while i < end {
            if run == 0 && i % 64 == 0 && self.0[(i / 64) as usize] == u64::MAX {
                i += 64;
                continue;
            }
            if self.get(i) {
                run = 0;
            } else {
                run += 1;
                if run == n {
                    return Some(i + 1 - n);
                }
            }
            i += 1;
        }
        None
    }
}

pub struct DevSlot {
    pub dev: Option<Box<dyn BlockDevice>>,
    pub blocks: u64,
    pub guid: [u8; 16],
    /// Bitmap persistita (stato dell'ultimo commit più le modifiche della txg aperta).
    persist: Bitmap,
    /// Bitmap per l'allocazione: include i blocchi in quarantena.
    avail: Bitmap,
    pub free: u64,
    cursor: u64,
    dirty: BTreeSet<u64>,
    chunks: Vec<(u64, [u8; 32])>,
    idx: Vec<(u64, [u8; 32])>,
    pub top: (u64, [u8; 32]),
}

impl DevSlot {
    fn new(dev: Option<Box<dyn BlockDevice>>, blocks: u64, guid: [u8; 16]) -> Self {
        let nch = ((blocks + CHUNK_BITS - 1) / CHUNK_BITS) as usize;
        let nidx = (nch + IDX_FAN - 1) / IDX_FAN;
        let mut s = DevSlot {
            dev,
            blocks,
            guid,
            persist: Bitmap::new(blocks),
            avail: Bitmap::new(blocks),
            free: blocks,
            cursor: LABEL,
            dirty: BTreeSet::new(),
            chunks: alloc::vec![(0, [0; 32]); nch],
            idx: alloc::vec![(0, [0; 32]); nidx],
            top: (0, [0; 32]),
        };
        s.mark_used(0, LABEL);
        s.mark_used(blocks - LABEL, LABEL);
        s
    }
    fn mark_used(&mut self, a: u64, n: u64) {
        for i in a..a + n {
            if !self.persist.get(i) {
                self.persist.set(i, true);
                self.dirty.insert(i / CHUNK_BITS);
            }
            if !self.avail.get(i) {
                self.avail.set(i, true);
                self.free -= 1;
            }
        }
    }
    fn alloc(&mut self, n: u64) -> Option<u64> {
        let end = self.blocks - LABEL;
        let a = self.avail.find(n, self.cursor, end).or_else(|| self.avail.find(n, LABEL, end))?;
        self.mark_used(a, n);
        self.cursor = a + n;
        Some(a)
    }
    fn persist_free(&mut self, a: u64, n: u64) {
        for i in a..a + n {
            if self.persist.get(i) {
                self.persist.set(i, false);
                self.dirty.insert(i / CHUNK_BITS);
            }
        }
    }
    fn avail_free(&mut self, a: u64, n: u64) {
        for i in a..a + n {
            if self.avail.get(i) && !self.persist.get(i) {
                self.avail.set(i, false);
                self.free += 1;
            }
        }
    }
    pub fn is_used(&self, a: u64) -> bool {
        self.persist.get(a)
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Stats {
    pub reads: u64,
    pub writes: u64,
    pub bytes_logical: u64,
    pub bytes_stored: u64,
    /// Copie trovate danneggiate e riscritte da una copia valida.
    pub healed: u64,
    /// Blocchi senza nessuna copia valida.
    pub lost: u64,
}

pub struct Io {
    pub devs: Vec<DevSlot>,
    /// Transazione aperta.
    pub txg: u64,
    pub guid: [u8; 16],
    pending_free: Vec<(u8, u64, u64)>,
    quarantine: VecDeque<(u64, Vec<(u8, u64, u64)>)>,
    pub stats: Stats,
}

/// Blocco pronto da scrivere: contenuto memorizzato e puntatore senza indirizzi.
pub struct Prepared {
    pub stored: Vec<u8>,
    pub ptr: BlockPtr,
}

pub struct SuperBlock {
    pub txg: u64,
    pub guid: [u8; 16],
    pub meta: BlockPtr,
    pub devs: Vec<(u64, [u8; 16], u64, [u8; 32])>,
}

fn blocks_of(n: usize) -> usize {
    (n + BS - 1) / BS
}

impl Io {
    pub fn new(devs: Vec<Option<Box<dyn BlockDevice>>>, sizes: &[(u64, [u8; 16])], guid: [u8; 16], txg: u64) -> Self {
        let devs = devs.into_iter().zip(sizes).map(|(d, (b, g))| DevSlot::new(d, *b, *g)).collect();
        Io { devs, txg, guid, pending_free: Vec::new(), quarantine: VecDeque::new(), stats: Stats::default() }
    }

    pub fn ndevs(&self) -> usize {
        self.devs.len()
    }

    // ---------- scrittura ----------

    /// Trasforma `payload`: i primi `clear` byte restano in chiaro (ma autenticati), il resto è
    /// compresso (se conviene) e cifrato (se ci sono chiavi).
    pub fn prepare(&self, payload: &[u8], clear: usize, kind: u8, level: u8, crypt: Option<&Keys>, compress: bool) -> Prepared {
        let secret = &payload[clear..];
        let mut comp = COMP_NONE;
        let mut body = None;
        if compress && secret.len() >= 256 {
            let c = lz::compress(secret);
            if blocks_of(clear + c.len()) < blocks_of(payload.len()) {
                comp = COMP_LZ;
                body = Some(c);
            }
        }
        let mut body = body.unwrap_or_else(|| secret.to_vec());
        let mut ptr = BlockPtr { kind, level, comp, lsize: payload.len() as u32, clear: clear as u32, birth: self.txg, ..Default::default() };
        if let Some(k) = crypt {
            ptr.enc = 1;
            let ctx = Self::ctx(&ptr);
            ptr.siv = k.siv(&ctx, payload);
            k.xor(&ptr.siv, &mut body);
        }
        let mut stored = Vec::with_capacity(clear + body.len());
        stored.extend_from_slice(&payload[..clear]);
        stored.extend_from_slice(&body);
        ptr.csize = stored.len() as u32;
        ptr.psize = blocks_of(stored.len()).max(1) as u32;
        ptr.sum = blake3::hash(&stored);
        Prepared { stored, ptr }
    }

    fn ctx(p: &BlockPtr) -> [u8; 11] {
        let mut c = [0u8; 11];
        c[0] = p.kind;
        c[1] = p.level;
        c[2] = p.comp;
        c[3..7].copy_from_slice(&p.lsize.to_le_bytes());
        c[7..11].copy_from_slice(&p.clear.to_le_bytes());
        c
    }

    /// Alloca e scrive `copies` copie, su dispositivi diversi quando possibile, scegliendo
    /// quelli con più spazio libero (dischi di taglie diverse usati per intero, come SHR).
    pub fn place(&mut self, mut pr: Prepared, copies: u8) -> Result<BlockPtr, Error> {
        let n = pr.ptr.psize as u64;
        pr.stored.resize(n as usize * BS, 0);
        let mut order: Vec<usize> = (0..self.devs.len()).filter(|&i| self.devs[i].dev.is_some()).collect();
        order.sort_by(|a, b| self.devs[*b].free.cmp(&self.devs[*a].free));
        let want = copies.max(1).min(MAX_COPIES as u8) as usize;
        let mut got = 0usize;
        let mut round = 0;
        while got < want && round < want {
            let mut progress = false;
            for &d in &order {
                if got == want {
                    break;
                }
                // Prima passata: un dispositivo per copia. Poi copie "ditto" sullo stesso disco.
                if round == 0 && pr.ptr.dvas[..got].iter().any(|x| x.dev as usize == d) {
                    continue;
                }
                let Some(a) = self.devs[d].alloc(n) else { continue };
                let ok = self.devs[d].dev.as_mut().map(|dv| dv.write(a, &pr.stored).is_ok()).unwrap_or(false);
                if !ok {
                    self.devs[d].persist_free(a, n);
                    self.devs[d].avail_free(a, n);
                    continue;
                }
                pr.ptr.dvas[got] = Dva { dev: d as u8, addr: a };
                got += 1;
                progress = true;
            }
            if !progress && round > 0 {
                break;
            }
            round += 1;
        }
        if got == 0 {
            return Err(Error::NoSpace);
        }
        pr.ptr.copies = got as u8;
        self.stats.writes += 1;
        self.stats.bytes_logical += pr.ptr.lsize as u64;
        self.stats.bytes_stored += pr.ptr.csize as u64 * got as u64;
        Ok(pr.ptr)
    }

    pub fn write(&mut self, payload: &[u8], clear: usize, kind: u8, level: u8, copies: u8, crypt: Option<&Keys>, compress: bool) -> Result<BlockPtr, Error> {
        let pr = self.prepare(payload, clear, kind, level, crypt, compress);
        self.place(pr, copies)
    }

    /// Libera le copie di un blocco. Nato nella txg aperta: subito riusabile. Altrimenti resta
    /// occupato in memoria per `QUARANTINE` transazioni (riavvolgimento possibile).
    pub fn free(&mut self, p: &BlockPtr) {
        for d in p.dvas() {
            self.free_raw(d.dev, d.addr, p.psize as u64, p.birth);
        }
    }

    pub fn free_raw(&mut self, dev: u8, addr: u64, n: u64, birth: u64) {
        let Some(s) = self.devs.get_mut(dev as usize) else { return };
        if addr + n > s.blocks {
            return;
        }
        s.persist_free(addr, n);
        if birth == self.txg {
            s.avail_free(addr, n);
        } else {
            self.pending_free.push((dev, addr, n));
        }
    }

    // ---------- lettura ----------

    fn read_copy(&mut self, d: Dva, n: u32) -> Option<Vec<u8>> {
        let slot = self.devs.get_mut(d.dev as usize)?;
        let dev = slot.dev.as_mut()?;
        if d.addr + n as u64 > slot.blocks {
            return None;
        }
        let mut buf = alloc::vec![0u8; n as usize * BS];
        dev.read(d.addr, &mut buf).ok()?;
        Some(buf)
    }

    /// Legge i byte memorizzati verificando l'impronta; ripara le copie danneggiate.
    pub fn read_stored(&mut self, p: &BlockPtr) -> Result<Vec<u8>, Error> {
        self.stats.reads += 1;
        let mut good: Option<Vec<u8>> = None;
        let mut bad: Vec<Dva> = Vec::new();
        for &d in p.dvas() {
            if good.is_some() {
                // Lettura normale: le altre copie si controllano solo nello scrub.
                break;
            }
            match self.read_copy(d, p.psize) {
                Some(b) if blake3::hash(&b[..p.csize as usize]) == p.sum => good = Some(b),
                _ => bad.push(d),
            }
        }
        let Some(buf) = good else {
            self.stats.lost += 1;
            return Err(Error::Corrupt);
        };
        for d in bad {
            self.heal(d, &buf);
        }
        Ok(buf)
    }

    fn heal(&mut self, d: Dva, buf: &[u8]) {
        if let Some(dev) = self.devs.get_mut(d.dev as usize).and_then(|s| s.dev.as_mut()) {
            if dev.write(d.addr, buf).is_ok() {
                self.stats.healed += 1;
            }
        }
    }

    /// Verifica tutte le copie (scrub) e ripara quelle danneggiate. Ritorna (copie riparate, perso).
    pub fn scrub_block(&mut self, p: &BlockPtr) -> (u64, bool) {
        let mut good: Option<Vec<u8>> = None;
        let mut bad = Vec::new();
        for &d in p.dvas() {
            match self.read_copy(d, p.psize) {
                Some(b) if blake3::hash(&b[..p.csize as usize]) == p.sum => {
                    if good.is_none() {
                        good = Some(b)
                    }
                }
                _ => bad.push(d),
            }
        }
        match good {
            None => {
                self.stats.lost += 1;
                (0, true)
            }
            Some(buf) => {
                let n = bad.len() as u64;
                for d in bad {
                    self.heal(d, &buf);
                }
                (n, false)
            }
        }
    }

    /// Solo il prefisso in chiaro (puntatori dei figli), verificato: non servono chiavi.
    pub fn read_clear(&mut self, p: &BlockPtr) -> Result<Vec<u8>, Error> {
        let mut b = self.read_stored(p)?;
        b.truncate(p.clear as usize);
        Ok(b)
    }

    /// Legge, decifra e decomprime. Il SIV autentica anche il prefisso in chiaro.
    pub fn read(&mut self, p: &BlockPtr, crypt: Option<&Keys>) -> Result<Vec<u8>, Error> {
        let stored = self.read_stored(p)?;
        let clear = p.clear as usize;
        let csize = p.csize as usize;
        if clear > csize {
            return Err(Error::Corrupt);
        }
        let mut body = stored[clear..csize].to_vec();
        if p.enc != 0 {
            let k = crypt.ok_or(Error::Locked)?;
            k.xor(&p.siv, &mut body);
        }
        let secret = if p.comp == COMP_LZ {
            lz::decompress(&body, p.lsize as usize - clear).ok_or(Error::Corrupt)?
        } else {
            body
        };
        let mut out = Vec::with_capacity(p.lsize as usize);
        out.extend_from_slice(&stored[..clear]);
        out.extend_from_slice(&secret);
        if out.len() != p.lsize as usize {
            return Err(Error::Corrupt);
        }
        if p.enc != 0 && crypt.unwrap().siv(&Self::ctx(p), &out) != p.siv {
            return Err(Error::BadKey);
        }
        Ok(out)
    }

    // ---------- space map ----------

    fn chunk_bytes(&self, d: usize, c: usize) -> Vec<u8> {
        let words = &self.devs[d].persist.0;
        let per = BS / 8;
        let mut out = alloc::vec![0u8; BS];
        for i in 0..per {
            if let Some(w) = words.get(c * per + i) {
                out[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
            }
        }
        out
    }

    fn write_raw(&mut self, d: usize, addr: u64, buf: &[u8]) -> Result<(), Error> {
        let dev = self.devs[d].dev.as_mut().ok_or(Error::Io)?;
        dev.write(addr, buf).map_err(|_| Error::Io)
    }

    /// Riscrive in copy-on-write le parti della space map cambiate. Le nuove posizioni allocate
    /// cambiano a loro volta la bitmap: si itera fino al punto fisso, poi si scrive.
    fn commit_spacemap(&mut self, d: usize) -> Result<(), Error> {
        if self.devs[d].dev.is_none() {
            return Ok(());
        }
        let mut moved_c: BTreeSet<usize> = BTreeSet::new();
        let mut moved_i: BTreeSet<usize> = BTreeSet::new();
        let mut moved_top = false;
        let old_txg = self.txg.wrapping_sub(1);
        loop {
            let mut changed = false;
            let dirty: Vec<u64> = self.devs[d].dirty.iter().copied().collect();
            for c in dirty {
                let c = c as usize;
                if moved_c.insert(c) {
                    let a = self.devs[d].alloc(1).ok_or(Error::NoSpace)?;
                    let old = self.devs[d].chunks[c].0;
                    self.devs[d].chunks[c].0 = a;
                    if old != 0 {
                        self.free_raw(d as u8, old, 1, old_txg);
                    }
                    changed = true;
                }
            }
            let want_i: BTreeSet<usize> = moved_c.iter().map(|c| c / IDX_FAN).collect();
            for i in want_i {
                if moved_i.insert(i) {
                    let a = self.devs[d].alloc(1).ok_or(Error::NoSpace)?;
                    let old = self.devs[d].idx[i].0;
                    self.devs[d].idx[i].0 = a;
                    if old != 0 {
                        self.free_raw(d as u8, old, 1, old_txg);
                    }
                    changed = true;
                }
            }
            if !moved_top && !moved_i.is_empty() {
                moved_top = true;
                let a = self.devs[d].alloc(1).ok_or(Error::NoSpace)?;
                let old = self.devs[d].top.0;
                self.devs[d].top.0 = a;
                if old != 0 {
                    self.free_raw(d as u8, old, 1, old_txg);
                }
                changed = true;
            }
            if !changed {
                break;
            }
        }
        self.devs[d].dirty.clear();
        for &c in &moved_c {
            let b = self.chunk_bytes(d, c);
            self.devs[d].chunks[c].1 = blake3::hash(&b);
            let a = self.devs[d].chunks[c].0;
            self.write_raw(d, a, &b)?;
        }
        for &i in &moved_i {
            let mut w = W::new();
            let lo = i * IDX_FAN;
            let hi = (lo + IDX_FAN).min(self.devs[d].chunks.len());
            for c in lo..hi {
                let (a, h) = self.devs[d].chunks[c];
                w.u64(a).bytes(&h);
            }
            w.0.resize(BS, 0);
            self.devs[d].idx[i].1 = blake3::hash(&w.0);
            let a = self.devs[d].idx[i].0;
            self.write_raw(d, a, &w.0)?;
        }
        if moved_top {
            let mut w = W::new();
            for &(a, h) in &self.devs[d].idx {
                w.u64(a).bytes(&h);
            }
            w.0.resize(BS, 0);
            self.devs[d].top.1 = blake3::hash(&w.0);
            let a = self.devs[d].top.0;
            self.write_raw(d, a, &w.0)?;
        }
        Ok(())
    }

    fn read_verified(&mut self, d: usize, addr: u64, sum: &[u8; 32]) -> Result<Vec<u8>, Error> {
        let n = self.devs[d].blocks;
        if addr < LABEL || addr >= n - LABEL {
            return Err(Error::Corrupt);
        }
        let mut b = alloc::vec![0u8; BS];
        self.devs[d].dev.as_mut().ok_or(Error::Io)?.read(addr, &mut b).map_err(|_| Error::Io)?;
        if blake3::hash(&b) != *sum {
            return Err(Error::Corrupt);
        }
        Ok(b)
    }

    /// Carica la space map di un dispositivo dal superblocco. Errore: va ricostruita.
    pub fn load_spacemap(&mut self, d: usize, top: (u64, [u8; 32])) -> Result<(), Error> {
        let tb = self.read_verified(d, top.0, &top.1)?;
        let nidx = self.devs[d].idx.len();
        let mut r = R::new(&tb);
        let mut idx = Vec::new();
        for _ in 0..nidx {
            idx.push((r.u64()?, r.arr::<32>()?));
        }
        let nch = self.devs[d].chunks.len();
        let mut chunks = Vec::new();
        for (i, (a, h)) in idx.iter().enumerate() {
            let ib = self.read_verified(d, *a, h)?;
            let mut r = R::new(&ib);
            let lo = i * IDX_FAN;
            for _ in lo..(lo + IDX_FAN).min(nch) {
                chunks.push((r.u64()?, r.arr::<32>()?));
            }
        }
        let per = BS / 8;
        let mut words = alloc::vec![0u64; self.devs[d].persist.0.len()];
        for (c, (a, h)) in chunks.iter().enumerate() {
            let cb = self.read_verified(d, *a, h)?;
            for i in 0..per {
                if let Some(w) = words.get_mut(c * per + i) {
                    *w = u64::from_le_bytes(cb[i * 8..i * 8 + 8].try_into().unwrap());
                }
            }
        }
        let s = &mut self.devs[d];
        s.persist = Bitmap(words);
        s.avail = s.persist.clone();
        s.free = (0..s.blocks).filter(|&i| !s.persist.get(i)).count() as u64;
        s.idx = idx;
        s.chunks = chunks;
        s.top = top;
        s.dirty.clear();
        Ok(())
    }

    /// Sostituisce la bitmap di un dispositivo con l'insieme dei blocchi raggiungibili
    /// (ricostruzione dopo space map persa o disco sostituito).
    pub fn rebuild_spacemap(&mut self, d: usize, used: &Bitmap) {
        let s = &mut self.devs[d];
        let blocks = s.blocks;
        let guid = s.guid;
        let dev = s.dev.take();
        *s = DevSlot::new(dev, blocks, guid);
        for i in 0..blocks {
            if used.get(i) {
                s.mark_used(i, 1);
            }
        }
        let nch = s.chunks.len() as u64;
        s.dirty = (0..nch).collect();
    }

    // ---------- superblocchi e commit ----------

    fn sb_lbas(blocks: u64, txg: u64) -> [u64; 2] {
        let s = txg % RING;
        [2 + s, blocks - 2 - s]
    }

    fn encode_sb(&self, meta: &BlockPtr, me: usize) -> Vec<u8> {
        let mut w = W::new();
        w.bytes(MAGIC).u32(VERSION).u64(self.txg).bytes(&self.guid).u8(self.devs.len() as u8).u8(me as u8);
        meta.encode(&mut w);
        for s in &self.devs {
            w.u64(s.blocks).bytes(&s.guid).u64(s.top.0).bytes(&s.top.1);
        }
        w.0.resize(BS - 32, 0);
        let h = blake3::hash(&w.0);
        w.bytes(&h);
        w.0
    }

    pub fn decode_sb(b: &[u8]) -> Option<(SuperBlock, usize)> {
        if b.len() < BS || &b[..8] != MAGIC || blake3::hash(&b[..BS - 32]) != b[BS - 32..BS] {
            return None;
        }
        let mut r = R::new(&b[8..]);
        if r.u32().ok()? != VERSION {
            return None;
        }
        let txg = r.u64().ok()?;
        let guid = r.arr::<16>().ok()?;
        let n = r.u8().ok()? as usize;
        let me = r.u8().ok()? as usize;
        let meta = BlockPtr::decode(&mut r).ok()?;
        let mut devs = Vec::new();
        for _ in 0..n.min(MAX_DEVS) {
            devs.push((r.u64().ok()?, r.arr::<16>().ok()?, r.u64().ok()?, r.arr::<32>().ok()?));
        }
        Some((SuperBlock { txg, guid, meta, devs }, me))
    }

    /// Tutti i superblocchi validi di un dispositivo.
    pub fn scan_sbs(dev: &mut dyn BlockDevice) -> Vec<(SuperBlock, usize)> {
        let n = dev.blocks();
        let mut out = Vec::new();
        if n < 2 * LABEL + 8 {
            return out;
        }
        for s in 0..RING {
            for lba in Self::sb_lbas(n, s) {
                let mut b = alloc::vec![0u8; BS];
                if dev.read(lba, &mut b).is_ok() {
                    if let Some(sb) = Self::decode_sb(&b) {
                        out.push(sb);
                    }
                }
            }
        }
        out
    }

    /// Chiude la transazione: space map, barriera, superblocco su ogni dispositivo, barriera.
    /// Il superblocco è l'unico punto di commit: prima di lui niente è visibile al montaggio.
    pub fn commit(&mut self, meta: &BlockPtr) -> Result<(), Error> {
        for d in 0..self.devs.len() {
            self.commit_spacemap(d)?;
        }
        let mut ok = 0;
        for s in self.devs.iter_mut() {
            if let Some(dev) = s.dev.as_mut() {
                if dev.flush().is_ok() {
                    ok += 1;
                }
            }
        }
        if ok == 0 {
            return Err(Error::Io);
        }
        let sbs: Vec<Vec<u8>> = (0..self.devs.len()).map(|i| self.encode_sb(meta, i)).collect();
        // Il commit vale solo se almeno un dispositivo ha scritto e reso persistente il
        // superblocco. Dopo un errore qui lo stato in memoria non è affidabile: rimontare.
        let mut durable = 0;
        for (s, sb) in self.devs.iter_mut().zip(sbs) {
            let blocks = s.blocks;
            if let Some(dev) = s.dev.as_mut() {
                let mut w = 0;
                for lba in Self::sb_lbas(blocks, self.txg) {
                    if dev.write(lba, &sb).is_ok() {
                        w += 1;
                    }
                }
                if w > 0 && dev.flush().is_ok() {
                    durable += 1;
                }
            }
        }
        if durable == 0 {
            return Err(Error::Io);
        }
        let freed = core::mem::take(&mut self.pending_free);
        self.quarantine.push_back((self.txg, freed));
        while let Some((t, _)) = self.quarantine.front() {
            if *t + QUARANTINE > self.txg {
                break;
            }
            let (_, list) = self.quarantine.pop_front().unwrap();
            for (d, a, n) in list {
                if let Some(s) = self.devs.get_mut(d as usize) {
                    s.avail_free(a, n);
                }
            }
        }
        self.txg += 1;
        Ok(())
    }

    /// Spazio (liberi, totali) in blocchi su tutti i dispositivi presenti.
    pub fn space(&self) -> (u64, u64) {
        self.devs.iter().filter(|s| s.dev.is_some()).fold((0, 0), |(f, t), s| (f + s.free, t + s.blocks))
    }

    /// Blocchi occupati dalla space map (per la marcatura nel GC e nella verifica).
    pub fn spacemap_blocks(&self, d: usize) -> Vec<u64> {
        let s = &self.devs[d];
        let mut v: Vec<u64> = s.chunks.iter().chain(s.idx.iter()).map(|x| x.0).filter(|&a| a != 0).collect();
        if s.top.0 != 0 {
            v.push(s.top.0);
        }
        v
    }

    /// Blocchi occupati per dispositivo secondo la bitmap persistita.
    pub fn used_blocks(&self, d: usize) -> Vec<u64> {
        let s = &self.devs[d];
        (LABEL..s.blocks - LABEL).filter(|&i| s.persist.get(i)).collect()
    }

    /// Blocchi liberati in questa txg o in quarantena (non riusabili, ma già liberi su disco).
    pub fn in_flight_frees(&self) -> BTreeMap<u8, Vec<(u64, u64)>> {
        let mut m: BTreeMap<u8, Vec<(u64, u64)>> = BTreeMap::new();
        for (d, a, n) in self.pending_free.iter().chain(self.quarantine.iter().flat_map(|(_, l)| l.iter())) {
            m.entry(*d).or_default().push((*a, *n));
        }
        m
    }

    pub fn mark_all_spacemap_dirty(&mut self, d: usize) {
        let s = &mut self.devs[d];
        let nch = s.chunks.len() as u64;
        s.chunks.iter_mut().for_each(|c| *c = (0, [0; 32]));
        s.idx.iter_mut().for_each(|c| *c = (0, [0; 32]));
        s.top = (0, [0; 32]);
        s.dirty = (0..nch).collect();
    }
}

impl Io {
    /// Verifica la space map senza caricarla.
    pub fn load_spacemap_check(&mut self, d: usize, top: (u64, [u8; 32])) -> Result<(), Error> {
        let tb = self.read_verified(d, top.0, &top.1)?;
        let mut r = R::new(&tb);
        let nidx = self.devs[d].idx.len();
        let nch = self.devs[d].chunks.len();
        for i in 0..nidx {
            let (a, h) = (r.u64()?, r.arr::<32>()?);
            let ib = self.read_verified(d, a, &h)?;
            let mut rr = R::new(&ib);
            let lo = i * IDX_FAN;
            for _ in lo..(lo + IDX_FAN).min(nch) {
                let (ca, ch) = (rr.u64()?, rr.arr::<32>()?);
                self.read_verified(d, ca, &ch)?;
            }
        }
        Ok(())
    }

    /// Dopo un riavvolgimento: cancella i superblocchi delle transazioni scartate, così un
    /// montaggio futuro non può tornare su una linea temporale abbandonata.
    pub fn forget_newer(&mut self, txg: u64) {
        for s in self.devs.iter_mut() {
            let blocks = s.blocks;
            if let Some(dev) = s.dev.as_mut() {
                for slot in 0..RING {
                    for lba in Self::sb_lbas(blocks, slot) {
                        let mut b = alloc::vec![0u8; BS];
                        if dev.read(lba, &mut b).is_ok() {
                            if let Some(sb) = Self::decode_sb(&b) {
                                if sb.0.txg > txg {
                                    let _ = dev.write(lba, &alloc::vec![0u8; BS]);
                                }
                            }
                        }
                    }
                }
                let _ = dev.flush();
            }
        }
    }

    pub fn into_devs(self) -> Vec<Option<Box<dyn BlockDevice>>> {
        self.devs.into_iter().map(|s| s.dev).collect()
    }

    pub fn add_device(&mut self, dev: Box<dyn BlockDevice>, guid: [u8; 16]) -> usize {
        let b = dev.blocks();
        self.devs.push(DevSlot::new(Some(dev), b, guid));
        self.devs.len() - 1
    }
}
