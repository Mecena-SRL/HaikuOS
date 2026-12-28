//! Record letti di recente, con un tetto di memoria. La politica è S3-FIFO (Yang et al., SOSP 2023): ciò che
//! si legge una volta sola esce presto da una coda piccola, quindi copiare un file enorme non butta via i
//! dati usati spesso. Un registro degli usciti fa rientrare dalla porta grande chi si richiede subito.
//!
//! La chiave è l'impronta del blocco: un blocco riscritto ne ha un'altra, non c'è niente da invalidare.

use crate::ptr::BlockPtr;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;

type Id = ([u8; 32], u32);

struct Entry {
    data: Arc<Vec<u8>>,
    /// Richieste da quando è in coda (fino a 3).
    hits: u8,
    main: bool,
}

#[derive(Default)]
pub struct Cache {
    max: usize,
    map: BTreeMap<Id, Entry>,
    small: VecDeque<Id>,
    main: VecDeque<Id>,
    ghost: VecDeque<Id>,
    small_bytes: usize,
    main_bytes: usize,
    pub hits: u64,
    pub misses: u64,
}

fn id(p: &BlockPtr) -> Id {
    (p.sum, p.lsize)
}

/// Memoria di una voce, con ciò che costa tenerla.
fn cost(d: &Arc<Vec<u8>>) -> usize {
    d.len() + 160
}

impl Cache {
    pub fn set_max(&mut self, max: usize) {
        self.max = max;
        self.make_room(0);
        if max == 0 {
            self.clear();
        }
    }
    pub fn max(&self) -> usize {
        self.max
    }
    pub fn bytes(&self) -> usize {
        self.small_bytes + self.main_bytes
    }

    pub fn clear(&mut self) {
        *self = Cache { max: self.max, hits: self.hits, misses: self.misses, ..Cache::default() };
    }

    pub fn has(&self, p: &BlockPtr) -> bool {
        self.map.contains_key(&id(p))
    }

    pub fn get(&mut self, p: &BlockPtr) -> Option<Arc<Vec<u8>>> {
        let e = self.map.get_mut(&id(p));
        *if e.is_some() { &mut self.hits } else { &mut self.misses } += 1;
        e.map(|e| {
            e.hits = (e.hits + 1).min(3);
            e.data.clone()
        })
    }

    pub fn put(&mut self, p: &BlockPtr, data: &Arc<Vec<u8>>) {
        let (k, n) = (id(p), cost(data));
        if n > self.max / 8 || self.map.contains_key(&k) {
            return;
        }
        self.make_room(n);
        let main = self.ghost.iter().position(|g| *g == k).map(|i| self.ghost.remove(i)).is_some();
        if main {
            self.main.push_back(k);
            self.main_bytes += n;
        } else {
            self.small.push_back(k);
            self.small_bytes += n;
        }
        self.map.insert(k, Entry { data: data.clone(), hits: 0, main });
    }

    fn make_room(&mut self, n: usize) {
        while self.bytes() + n > self.max {
            // La coda piccola si tiene a un decimo.
            if self.small_bytes > self.max / 10 || self.main.is_empty() {
                let Some(k) = self.small.pop_front() else { return };
                let e = self.map.get_mut(&k).unwrap();
                let c = cost(&e.data);
                self.small_bytes -= c;
                if e.hits > 0 {
                    (e.hits, e.main) = (0, true);
                    self.main.push_back(k);
                    self.main_bytes += c;
                } else {
                    self.map.remove(&k);
                    self.ghost.push_back(k);
                    // Se ne ricordano tanti quanti ce ne stanno, con un limite: si cerca scorrendo.
                    while self.ghost.len() > self.map.len().clamp(16, 512) {
                        self.ghost.pop_front();
                    }
                }
            } else {
                let k = self.main.pop_front().unwrap();
                let e = self.map.get_mut(&k).unwrap();
                if e.hits > 0 {
                    e.hits -= 1;
                    self.main.push_back(k);
                } else {
                    self.main_bytes -= cost(&e.data);
                    self.map.remove(&k);
                }
            }
        }
    }

    #[cfg(test)]
    fn check(&self) {
        let sum = |m: bool| self.map.values().filter(|e| e.main == m).map(|e| cost(&e.data)).sum::<usize>();
        assert_eq!((sum(false), sum(true)), (self.small_bytes, self.main_bytes));
        assert_eq!(self.map.len(), self.small.len() + self.main.len());
        assert!(self.bytes() <= self.max);
    }
}

/// Letture in fila: quanto conviene leggere in anticipo.
#[derive(Default)]
pub struct Ahead {
    /// Volume, file, dove è finita l'ultima lettura, record da anticipare.
    seen: VecDeque<(u64, u64, u64, u32)>,
}

/// Record anticipati al massimo (2 MB) e file seguiti insieme.
const AHEAD_MAX: u32 = 32;
const STREAMS: usize = 16;

impl Ahead {
    /// Si legge `off..end`: quanti record oltre la fine valgono la pena.
    pub fn next(&mut self, ds: u64, ino: u64, off: u64, end: u64) -> u32 {
        let old = self.seen.iter().position(|s| (s.0, s.1) == (ds, ino)).and_then(|i| self.seen.remove(i));
        let win = match old {
            Some((.., at, w)) if at == off => (w * 2).clamp(2, AHEAD_MAX),
            _ => 0,
        };
        if self.seen.len() >= STREAMS {
            self.seen.pop_front();
        }
        self.seen.push_back((ds, ino, end, win));
        win
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(n: u32) -> BlockPtr {
        let mut b = BlockPtr::default();
        b.sum[..4].copy_from_slice(&n.to_le_bytes());
        b
    }

    #[test]
    fn a_long_scan_leaves_the_hot_ones() {
        let mut c = Cache::default();
        c.set_max(100 * 1160);
        let d = Arc::new(alloc::vec![0; 1000]);
        let read = |c: &mut Cache, n: u32| {
            let hit = c.get(&p(n)).is_some();
            if !hit {
                c.put(&p(n), &d);
            }
            c.check();
            hit
        };
        for _ in 0..4 {
            for n in 0..40 {
                read(&mut c, n);
            }
        }
        // Mille letture di passaggio, con qualche richiamo dei soliti.
        for n in 0..1000 {
            read(&mut c, 1000 + n);
            if n % 5 == 0 {
                read(&mut c, n / 5 % 40);
            }
        }
        assert!((0..40).all(|n| c.has(&p(n))));
        c.set_max(10 * 1160);
        c.check();
        c.set_max(0);
        assert_eq!((c.bytes(), read(&mut c, 1), read(&mut c, 1)), (0, false, false));
    }

    #[test]
    fn windows_grow_only_in_sequence() {
        let mut a = Ahead::default();
        assert_eq!([a.next(1, 1, 0, 10), a.next(1, 1, 10, 20), a.next(1, 1, 20, 30), a.next(1, 1, 5, 9), a.next(1, 1, 9, 12)], [0, 2, 4, 0, 2]);
    }
}
