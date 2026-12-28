//! Registro dei salvataggi (idea del ZIL di ZFS e del log tree di Btrfs): rendere sicuro un file piccolo
//! costa una scrittura in fila e una barriera, invece di un'intera transazione.
//!
//! Il superblocco dice dove sta lo spazio per il registro della transazione che lo segue. Ogni voce porta
//! quella transazione, il numero d'ordine e l'impronta della voce prima: una rimasta da un altro giro, a
//! metà o fuori posto non si accetta, e la lettura si ferma lì. Al montaggio le voci si riapplicano e si
//! chiude una transazione (`Pool::replay`).

use crate::blake3;
use crate::dev::BS;
use crate::enc::{R, W};
use crate::io::{Io, Tier, LABEL};
use crate::ptr::Dva;
use alloc::vec::Vec;

const MAGIC: &[u8; 8] = b"KTSULOG1";
/// Marchio, transazione, numero, lunghezza.
const HEAD: usize = 8 + 8 + 4 + 4;
/// Copie massime del registro, ognuna su un disco suo.
pub const LOG_COPIES: usize = 3;
/// Blocchi del registro: da 64 KB a 4 MB secondo il disco.
const LOG_MIN: u64 = 16;
const LOG_MAX: u64 = 1024;

/// Dov'è il registro della transazione aperta.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Log {
    pub at: Vec<Dva>,
    pub len: u32,
    /// Blocchi già scritti.
    pos: u32,
    seq: u32,
    /// Impronta dell'ultima voce.
    last: [u8; 32],
}

impl Log {
    pub fn enc(&self, w: &mut W) {
        w.u8(self.at.len() as u8);
        for d in &self.at {
            w.u8(d.dev).u64(d.addr);
        }
        w.u32(self.len);
    }
    /// In coda al superblocco: zero copie se non c'è (come nei pool di prima).
    pub fn dec(r: &mut R) -> Option<Log> {
        let n = r.u8().ok()? as usize;
        if n == 0 || n > LOG_COPIES {
            return None;
        }
        let mut l = Log::default();
        for _ in 0..n {
            l.at.push(Dva { dev: r.u8().ok()?, addr: r.u64().ok()? });
        }
        l.len = r.u32().ok()?;
        (l.len as u64 <= LOG_MAX && l.at.iter().all(|d| d.addr < 1 << 52)).then_some(l)
    }
    pub fn is_empty(&self) -> bool {
        self.pos == 0
    }
}

fn blocks_for(n: usize) -> u32 {
    (HEAD + n + 32).div_ceil(BS) as u32
}

impl Io {
    /// Da dove comincia la catena: solo le voci di questo pool, dopo la transazione `base`.
    fn log_seed(&self, base: u64) -> [u8; 32] {
        blake3::hash(&[&self.guid[..], &base.to_le_bytes()].concat())
    }

    fn log_fits(&self, l: &Log) -> bool {
        l.at.iter().all(|d| self.devs.get(d.dev as usize).is_some_and(|s| s.usable()))
    }

    /// Sceglie il posto per la transazione dopo quella che si sta chiudendo. Quello di adesso, se non è
    /// servito, resta; altrimenti si libera con la quarantena: finché si può tornare alla transazione di
    /// prima, serve anche il suo registro.
    pub(crate) fn next_log(&mut self) {
        let want = self.log_copies.min(LOG_COPIES);
        if let Some(l) = &self.log {
            if l.is_empty() && l.at.len() == want && self.log_fits(l) {
                return;
            }
        }
        self.drop_log();
        if want == 0 {
            return;
        }
        let mut l = Log::default();
        let order = self.order(Tier::Fast);
        l.len = order.iter().map(|&d| (self.devs[d].blocks / 512).clamp(LOG_MIN, LOG_MAX)).min().unwrap_or(0) as u32;
        for d in order {
            if l.at.len() < want {
                // Un pool quasi pieno ne ha più bisogno dei salvataggi veloci.
                if let Some(addr) = self.devs[d].reserve(l.len as u64) {
                    l.at.push(Dva { dev: d as u8, addr });
                }
            }
        }
        self.log = Some(l);
        if self.log.as_ref().unwrap().at.len() < want {
            self.drop_log();
        }
    }

    /// Lascia il posto del registro.
    pub(crate) fn drop_log(&mut self) {
        if let Some(l) = self.log.take() {
            for d in l.at {
                self.give_later(d.dev, d.addr, l.len as u64);
            }
        }
    }

    /// Al montaggio, a mappe caricate: il posto del registro non si dà a nessuno, e se ne leggono le voci.
    pub(crate) fn open_log(&mut self, l: Option<Log>, base: u64) -> Vec<Vec<u8>> {
        let Some(mut l) = l else { return Vec::new() };
        let n = l.len as u64;
        let mut copies = Vec::new();
        for d in &l.at {
            let Some(s) = self.devs.get_mut(d.dev as usize) else { continue };
            if d.addr < LABEL || d.addr + n > s.blocks - LABEL || s.removed {
                continue;
            }
            if let Some(dev) = s.dev.as_mut() {
                // Un blocco per volta: uno illeggibile non deve nascondere quelli prima.
                let mut b = alloc::vec![0u8; n as usize * BS];
                if dev.read(d.addr, &mut b).is_err() {
                    for (i, c) in b.chunks_mut(BS).enumerate() {
                        if dev.read(d.addr + i as u64, c).is_err() {
                            c.fill(0);
                        }
                    }
                }
                copies.push(b);
            }
        }
        l.last = self.log_seed(base);
        let mut out = Vec::new();
        while let Some((data, h)) = copies.iter().find_map(|c| entry(&c[l.pos as usize * BS..], base, l.seq, &l.last)) {
            l.pos += blocks_for(data.len());
            l.seq += 1;
            l.last = h;
            out.push(data);
        }
        // Con posti già presi (superblocco falso) o un disco che manca non ci si scrive; ciò che c'è si legge.
        l.at.retain(|d| self.devs.get_mut(d.dev as usize).is_some_and(|s| s.hold(d.addr, n)));
        self.log = Some(l);
        out
    }

    /// Aggiunge una voce su ogni copia e aspetta che sia al sicuro. Falso: non c'è posto o un disco ha dato
    /// errore, e serve una transazione intera.
    pub(crate) fn log_write(&mut self, data: &[u8]) -> bool {
        let base = self.txg - 1;
        let Some(l) = self.log.clone() else { return false };
        let n = blocks_for(data.len());
        if l.at.len() < self.log_copies || l.at.is_empty() || l.pos + n > l.len || !self.log_fits(&l) {
            return false;
        }
        let last = if l.seq == 0 { self.log_seed(base) } else { l.last };
        let mut w = W::new();
        w.bytes(MAGIC).u64(base).u32(l.seq).u32(data.len() as u32).bytes(data);
        #[cfg(feature = "guasti")]
        crate::guasti::apply(crate::guasti::LOG, 0, &mut w.0);
        let h = chain(&last, &w.0);
        w.bytes(&h);
        w.0.resize(n as usize * BS, 0);
        for d in &l.at {
            if !self.write_at(d.dev as usize, d.addr + l.pos as u64, &w.0) || !self.barrier(d.dev as usize) {
                return false;
            }
        }
        let l = self.log.as_mut().unwrap();
        (l.pos, l.seq, l.last) = (l.pos + n, l.seq + 1, h);
        true
    }

    /// Quanti byte di voce ci stanno ancora.
    pub(crate) fn log_room(&self) -> usize {
        self.log.as_ref().map_or(0, |l| ((l.len - l.pos) as usize * BS).saturating_sub(HEAD + 32))
    }
}

fn chain(last: &[u8; 32], b: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(last);
    h.update(b);
    h.finalize()
}

/// La voce all'inizio di `b`, se è proprio quella attesa.
fn entry(b: &[u8], base: u64, seq: u32, last: &[u8; 32]) -> Option<(Vec<u8>, [u8; 32])> {
    let mut r = R::new(b);
    if r.take(8).ok()? != MAGIC || r.u64().ok()? != base || r.u32().ok()? != seq {
        return None;
    }
    let n = r.u32().ok()? as usize;
    let data = r.take(n).ok()?;
    let h = chain(last, &b[..HEAD + n]);
    (r.take(32).ok()? == h).then(|| (data.to_vec(), h))
}
