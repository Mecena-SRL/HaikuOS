//! Memoria veloce: un SSD che tiene una copia in più di ciò che si legge spesso da un disco lento. Il pool non ci
//! conta mai: se si rompe o si stacca non si perde niente. Sul superblocco è una scorta con un segno in più, quindi un
//! sistema più vecchio lo lascia stare.
//!
//! Sul disco c'è un anello di tratti da 1 MB, scritti in fila: un blocco di testa (che impronte ci sono) e i blocchi
//! così come stanno nel pool, compressi e cifrati uguali. La chiave è l'impronta: riscrivere un file ne fa un'altra, e
//! ciò che si legge si ricontrolla, quindi un contenuto vecchio o rovinato non passa mai e non serve nessuna barriera.
//!
//! Entra ciò che si chiede due volte; non un file letto in fila, che un disco rotante dà già in fretta. Quando
//! l'anello torna su un tratto, ciò che nel frattempo è servito si riscrive e il resto si perde.
//!
//! In memoria 8 byte per blocco, circa 170 KB per GB di SSD, fino a un tetto.

use crate::blake3;
use crate::dev::BS;
use crate::enc::{R, W};
use crate::io::{Io, Tier, LABEL};
use crate::ptr::{BlockPtr, Dva, KIND_DATA};
use alloc::vec::Vec;

/// Blocchi di un tratto, testa compresa.
const SEG: u64 = 256;
const MAGIC: &[u8; 8] = b"KINTSCIA";
/// Impronta accorciata: chi legge controlla quella intera.
const KEY: usize = 12;
type Key = [u8; KEY];
/// Posti dell'indice per ogni tratto, a gruppi di `WAYS`.
const SLOTS: u64 = 21;
const WAYS: usize = 8;
/// Il blocco è servito da quando è entrato.
const HIT: u32 = 1 << 31;
/// Impronte viste una volta sola, ricordate al massimo.
const GHOSTS: usize = 1 << 16;
/// Teste lette per volta dopo un montaggio.
const SCAN: u64 = 256;
/// Una lettura in fila così lunga (blocchi) resta al disco lento.
pub const LONG: u64 = 128;
/// Letture non riuscite di fila dopo le quali il disco non si usa più.
const TRIES: u8 = 8;
/// Blocchi salvati al massimo quando l'anello ripassa su un tratto: il resto fa posto a cose nuove.
const KEEP: u64 = SEG * 7 / 8;
/// Memoria per l'indice al massimo, se nessuno dice altro.
pub const RAM: usize = 64 << 20;

/// Quanto lavora la memoria veloce.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Scie {
    /// Blocchi letti dall'SSD invece che dal disco lento.
    pub hits: u64,
    /// Blocchi cercati e non trovati.
    pub misses: u64,
    /// Blocchi scritti sull'SSD, teste comprese.
    pub written: u64,
}

pub struct Scia {
    pub dev: usize,
    guid: [u8; 16],
    base: u64,
    segs: u64,
    /// Etichetta (con `HIT`) e blocco sul disco; blocco 0: posto vuoto.
    table: Vec<[u32; 2]>,
    ghost: Vec<u32>,
    /// Il tratto che si riempie: contenuto dopo la testa, e impronta e blocchi di ognuno.
    buf: Vec<u8>,
    keys: Vec<(Key, u8)>,
    open: bool,
    head: u64,
    seq: u64,
    /// Prossima testa da leggere dopo un montaggio, e il tratto più recente visto.
    scan: Option<u64>,
    last: Option<(u64, u64)>,
    errs: u8,
    pub stats: Scie,
}

fn key(p: &BlockPtr) -> Key {
    p.sum[..KEY].try_into().unwrap()
}
fn word(k: &Key, i: usize) -> u32 {
    u32::from_le_bytes(k[i * 4..][..4].try_into().unwrap())
}

/// Blocchi in testa al disco lasciati alla sua mappa (vuota, ma riscritta a ogni cambio).
fn apart(blocks: u64) -> u64 {
    (blocks / 4096 + 64).next_multiple_of(SEG)
}

/// Fin dove il resto del pool può scrivere su un disco così.
pub(crate) fn limit(blocks: u64) -> u64 {
    (LABEL + apart(blocks)).min(blocks - LABEL)
}

/// Un disco più piccolo non serve.
pub(crate) fn fits(blocks: u64) -> bool {
    blocks > limit(blocks) + LABEL + 4 * SEG
}

impl Scia {
    fn new(dev: usize, guid: [u8; 16], blocks: u64, ram: usize, fresh: bool) -> Option<Scia> {
        if !fits(blocks) {
            return None;
        }
        let base = limit(blocks);
        let segs = ((blocks - LABEL - base) / SEG).min((u32::MAX as u64 - base) / SEG);
        let slots = (segs * SLOTS).min((ram / 8) as u64).max(WAYS as u64) as usize / WAYS * WAYS;
        let mut table = Vec::new();
        table.try_reserve_exact(slots).ok()?;
        table.resize(slots, [0; 2]);
        Some(Scia { dev, guid, base, segs, table, ghost: alloc::vec![0; GHOSTS], buf: Vec::new(), keys: Vec::new(), open: false, head: 0, seq: 1, scan: (!fresh).then_some(0), last: None, errs: 0, stats: Scie::default() })
    }

    fn group(&mut self, k: &Key) -> &mut [[u32; 2]] {
        let n = (self.table.len() / WAYS) as u64;
        let g = (word(k, 0) as u64 * n >> 32) as usize;
        &mut self.table[g * WAYS..][..WAYS]
    }
    fn find(&mut self, k: &Key) -> Option<&mut [u32; 2]> {
        let tag = word(k, 1) & !HIT;
        self.group(k).iter_mut().find(|e| e[1] != 0 && e[0] & !HIT == tag)
    }
    fn insert(&mut self, k: &Key, at: u64) {
        let tag = word(k, 1) & !HIT;
        if let Some(e) = self.find(k) {
            *e = [tag, at as u32];
            return;
        }
        let r = word(k, 2) as usize;
        let g = self.group(k);
        // Gruppo pieno: esce uno che non è servito.
        let i = g.iter().position(|e| e[1] == 0).or_else(|| (0..WAYS).map(|i| (r + i) % WAYS).find(|&i| g[i][0] & HIT == 0)).unwrap_or(r % WAYS);
        g[i] = [tag, at as u32];
    }
    fn drop_key(&mut self, k: &Key) {
        if let Some(e) = self.find(k) {
            *e = [0; 2];
        }
    }

    fn seg_at(&self, s: u64) -> u64 {
        self.base + s * SEG
    }

    /// Le impronte di un tratto, dalla sua testa.
    fn parse(&self, b: &[u8]) -> Option<(u64, Vec<(Key, u8)>)> {
        if b.len() < BS || &b[..8] != MAGIC || blake3::hash(&b[..BS - 32]) != b[BS - 32..BS] {
            return None;
        }
        let mut r = R::new(&b[8..BS - 32]);
        if r.arr::<16>().ok()? != self.guid {
            return None;
        }
        let (seq, n) = (r.u64().ok()?, r.u8().ok()?);
        let keys: Vec<(Key, u8)> = (0..n).map(|_| Some((r.arr().ok()?, r.u8().ok()?))).collect::<Option<_>>()?;
        (keys.iter().map(|k| k.1 as u64).sum::<u64>() < SEG).then_some((seq, keys))
    }

    fn header(&self) -> Vec<u8> {
        let mut w = W::new();
        w.bytes(MAGIC).bytes(&self.guid).u64(self.seq).u8(self.keys.len() as u8);
        for (k, n) in &self.keys {
            w.bytes(k).u8(*n);
        }
        w.0.resize(BS - 32, 0);
        let h = blake3::hash(&w.0);
        w.bytes(&h);
        w.0
    }

    /// Vista per la seconda volta di recente.
    fn again(&mut self, k: &Key) -> bool {
        let tag = word(k, 1) | 1;
        core::mem::replace(&mut self.ghost[word(k, 0) as usize % GHOSTS], tag) == tag
    }

    fn append(&mut self, k: Key, b: &[u8]) {
        let at = self.seg_at(self.head) + 1 + (self.buf.len() / BS) as u64;
        self.buf.extend_from_slice(b);
        self.keys.push((k, (b.len() / BS) as u8));
        self.insert(&k, at);
    }
}

/// Dove si trova un blocco.
pub(crate) enum Found {
    /// Ancora nel tratto aperto.
    Here(Vec<u8>),
    At(Dva),
}

impl Io {
    /// Accende la memoria veloce, se nel pool c'è un disco che la fa. `fresh`: appena entrato, è vuoto.
    pub(crate) fn open_scia(&mut self, ram: usize, fresh: bool) {
        self.scia = None;
        let d = self.devs.iter().position(|s| s.alive() && s.scia);
        self.scia = d.and_then(|d| Scia::new(d, self.devs[d].guid, self.devs[d].blocks, ram, fresh));
    }

    /// Il blocco si leggerebbe da un disco lento.
    fn is_slow(&self, e: &BlockPtr) -> bool {
        let slow = |d: &Dva| self.devs.get(d.dev as usize).is_none_or(|s| !s.alive() || s.tier == Tier::Slow);
        if e.parity > 0 { e.dvas[..e.data_cols()].iter().any(slow) } else { e.dvas().iter().all(slow) }
    }

    /// Il blocco (puntatore effettivo `e`) nella memoria veloce. Il contenuto è da controllare.
    pub(crate) fn scia_find(&mut self, e: &BlockPtr) -> Option<Found> {
        let d = self.scia.as_ref()?.dev;
        if !self.devs[d].alive() || !self.devs[d].scia {
            self.scia = None;
            return None;
        }
        if !self.is_slow(e) {
            return None;
        }
        let s = self.scia.as_mut()?;
        let (n, k) = (e.psize as u64, key(e));
        let Some(slot) = s.find(&k) else {
            s.stats.misses += 1;
            return None;
        };
        slot[0] |= HIT;
        let at = slot[1] as u64;
        let (seg, off) = ((at - s.base) / SEG, (at - s.base) % SEG);
        if off + n > SEG {
            s.drop_key(&k); // un'altra impronta con la stessa etichetta
            return None;
        }
        s.stats.hits += 1;
        if s.open && seg == s.head {
            let from = (off as usize - 1) * BS;
            return s.buf.get(from..from + n as usize * BS).map(|b| Found::Here(b.to_vec()));
        }
        Some(Found::At(Dva { dev: d as u8, addr: at }))
    }

    /// Ciò che `scia_find` ha trovato non si è letto o non era giusto.
    pub(crate) fn scia_wrong(&mut self, e: &BlockPtr, read: bool) {
        let Some(s) = self.scia.as_mut() else { return };
        s.stats.hits = s.stats.hits.saturating_sub(1);
        s.stats.misses += 1;
        s.drop_key(&key(e));
        if !read {
            s.errs += 1;
            if s.errs >= TRIES {
                self.scia_off();
            }
        } else {
            s.errs = 0;
        }
    }

    /// Il disco non va più: il pool non ne risente.
    fn scia_off(&mut self) {
        if let Some(s) = self.scia.take() {
            let s = &mut self.devs[s.dev];
            (s.failed, s.top) = (true, (0, [0; 32]));
        }
    }

    /// Un blocco appena letto da un disco lento: se torna spesso entra nella memoria veloce. `b` non serve che sia
    /// già controllato.
    pub(crate) fn scia_put(&mut self, e: &BlockPtr, b: &[u8]) {
        if self.scia.is_none() || !self.is_slow(e) {
            return;
        }
        let visiting = self.visit.is_some();
        let Some(s) = self.scia.as_mut() else { return };
        let (k, n) = (key(e), e.psize as u64);
        // I nodi degli alberi subito, ma non durante una visita di tutto il pool.
        if n == 0 || n >= SEG || b.len() < n as usize * BS || (e.kind == KIND_DATA || visiting) && !s.again(&k) || s.find(&k).is_some() {
            return;
        }
        if s.scan.is_some() {
            return self.scia_scan();
        }
        if s.open && s.buf.len() as u64 / BS as u64 + n >= SEG {
            self.scia_seal();
        }
        if self.scia.as_ref().is_some_and(|s| !s.open) {
            self.scia_begin();
        }
        if let Some(s) = self.scia.as_mut() {
            s.append(k, &b[..n as usize * BS]);
        }
    }

    /// Scrive il tratto aperto e passa al prossimo. Se si perde per strada, la testa o le impronte lo dicono.
    fn scia_seal(&mut self) {
        let Some(s) = self.scia.as_mut() else { return };
        let mut b = s.header();
        b.append(&mut s.buf);
        let at = s.seg_at(s.head);
        s.stats.written += (b.len() / BS) as u64;
        s.keys.clear();
        s.open = false;
        s.seq = s.seq.wrapping_add(1);
        s.head = (s.head + 1) % s.segs;
        let d = s.dev;
        if !self.devs[d].dev.as_mut().is_some_and(|v| v.write(at, &b).is_ok()) {
            self.scia_off();
        }
    }

    /// Comincia a riempire un tratto: ciò che c'era esce dall'indice, tranne quel che è servito
    /// (`KEEP`).
    fn scia_begin(&mut self) {
        let Some(s) = self.scia.as_mut() else { return };
        s.open = true;
        let (d, at) = (s.dev, s.seg_at(s.head));
        let mut top = alloc::vec![0; BS];
        let Some(dev) = self.devs[d].dev.as_mut() else { return };
        if dev.read(at, &mut top).is_err() {
            return;
        }
        let Some((_, keys)) = s.parse(&top) else { return };
        let mut off = 1;
        let mut keep = Vec::new();
        for (k, n) in keys {
            let here = at + off;
            off += n as u64;
            if let Some(e) = s.find(&k).filter(|e| e[1] as u64 == here) {
                if e[0] & HIT != 0 {
                    keep.push((k, here, n));
                }
                *e = [0; 2];
            }
        }
        if keep.is_empty() {
            return;
        }
        let mut all = alloc::vec![0; SEG as usize * BS];
        if dev.read(at, &mut all).is_err() {
            return;
        }
        for (k, here, n) in keep {
            if (s.buf.len() / BS) as u64 + n as u64 > KEEP {
                break;
            }
            s.append(k, &all[(here - at) as usize * BS..][..n as usize * BS]);
        }
    }

    /// Dopo un montaggio: legge un po' di teste per ritrovare ciò che c'era. Finché non ha finito non si scrive.
    pub(crate) fn scia_scan(&mut self) {
        let Some(s) = self.scia.as_mut() else { return };
        let Some(from) = s.scan else { return };
        let to = (from + SCAN).min(s.segs);
        let mut r: Vec<(u64, Vec<u8>)> = (from..to).map(|i| (s.seg_at(i), alloc::vec![0; BS])).collect();
        let Some(dev) = self.devs[s.dev].dev.as_mut() else { return };
        let ok = dev.read_many(&mut r);
        let mut any = false;
        for (i, ((at, b), ok)) in (from..to).zip(r.iter().zip(ok)) {
            let Some((seq, keys)) = s.parse(b).filter(|_| ok) else { continue };
            any = true;
            s.last = s.last.max(Some((seq, i)));
            let mut a = at + 1;
            for (k, n) in keys {
                s.insert(&k, a);
                a += n as u64;
            }
        }
        // L'anello si riempie dall'inizio: un pezzo senza teste vuol dire che non è mai arrivato lì.
        s.scan = (any && to < s.segs).then_some(to);
        if s.scan.is_none() {
            (s.seq, s.head) = s.last.map_or((1, 0), |(q, i)| (q.wrapping_add(1), (i + 1) % s.segs));
        }
    }
}
