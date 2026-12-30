//! Compattazione dello spazio libero, in sottofondo e a passi.
//!
//! Un record grande vuole un posto tutto in fila. Con il tempo i liberi si sbriciolano: lo spazio c'è, ma nessun
//! posto basta. Si scelgono le zone da 1 MB che costano meno da vuotare e i loro blocchi vanno nei buchi altrove,
//! ognuno nel più stretto che basta. È lo stesso spostamento del tiering: snapshot e copie istantanee restano
//! condivisi. ZFS non lo sa fare, btrfs riscrive gruppi interi da 1 GB (`balance`).
use crate::fs::{Pool, REC};
use crate::io::{Io, LABEL};
use crate::ptr::{BlockPtr, Dva};
use crate::{Error, BS};
use alloc::collections::BTreeSet;
use alloc::vec::Vec;

/// Blocchi di una zona.
const ZONE: u64 = 256;
/// Il posto più grande che serve: un record intero con il suo sigillo.
const WHOLE: u64 = (REC / BS) as u64 + 1;
/// Blocchi da spostare al massimo in un giro (256 MB).
const ROUND: u64 = 65_536;
/// Buchi ricordati per ogni misura.
const HOLES: usize = 65_536;
/// Blocchi spostati che la tabella tiene al massimo (come la deframmentazione).
const MOVED_MAX: usize = 200_000;

/// Zone da vuotare e buchi da riempire.
pub(crate) struct Compact {
    zones: BTreeSet<(u8, u64)>,
    /// Per ogni disco, i buchi lunghi 1, 2, … `WHOLE - 1`.
    holes: Vec<Vec<Vec<u64>>>,
    pub moved: u64,
}

impl Compact {
    fn hit(&self, d: &Dva) -> bool {
        self.zones.contains(&(d.dev, d.addr / ZONE))
    }

    /// Un pezzo del blocco sta in una zona da vuotare.
    pub fn hits(&self, e: &BlockPtr) -> bool {
        e.dvas().iter().any(|d| self.hit(d))
    }

    /// Il buco più stretto per `n` blocchi sul disco `d`, già preso.
    fn hole(&mut self, io: &mut Io, d: usize, n: u64) -> Option<u64> {
        let bins = self.holes.get_mut(d).filter(|b| !b.is_empty())?;
        for len in n..WHOLE {
            while let Some(a) = bins[len as usize].pop() {
                // Intanto può averlo preso qualcun altro.
                if io.devs[d].take(a, n) {
                    if len > n {
                        bins[(len - n) as usize].push(a + n);
                    }
                    return Some(a);
                }
            }
        }
        None
    }

    /// Porta altrove i pezzi di `p` che stanno in una zona da vuotare. Ritorna i blocchi spostati.
    pub fn vacate(&mut self, io: &mut Io, p: &BlockPtr) -> Result<u64, Error> {
        let e = io.eff(p);
        let mut moved = 0;
        for i in 0..e.copies as usize {
            if !self.hit(&e.dvas[i]) {
                continue;
            }
            let (d, n) = (e.dvas[i].dev as usize, e.dva_blocks());
            if io.remap.len() >= MOVED_MAX || !io.devs[d].usable() {
                break;
            }
            // Senza buchi abbastanza larghi si usa un posto intero: la zona ne rende di più.
            let hole = self.hole(io, d, n);
            let Some(a) = hole.or_else(|| io.alloc_run(d, n)) else { continue };
            match io.read_columns(p).and_then(|c| io.move_dva_to(p, i, &c[i], d, a)) {
                Ok(()) => moved += n,
                Err(e) => {
                    io.give_back(d, a, n);
                    // Un blocco rovinato resta dov'è: lo dice la verifica.
                    return if e == Error::Corrupt { Ok(moved) } else { Err(e) };
                }
            }
        }
        self.moved += moved;
        Ok(moved)
    }
}

impl Pool {
    /// Blocchi liberi del disco `d`, e quanti in posti dove sta un record intero.
    fn pieces(&self, d: usize) -> (u64, u64) {
        let s = &self.io.devs[d];
        (s.free, s.whole(WHOLE) * WHOLE)
    }

    /// Il disco ha spazio, ma più di metà è a pezzetti e i posti interi cominciano a mancare. `all`: basta che un
    /// decimo sia a pezzetti.
    fn crumbled(&self, d: usize, all: bool) -> bool {
        let s = &self.io.devs[d];
        let (free, whole) = self.pieces(d);
        s.usable() && free >= 4 * ZONE && if all { whole * 10 < free * 9 } else { whole * 2 < free && whole < s.blocks / 20 }
    }

    /// C'è da compattare. Guarda tutte le mappe: da chiedere ogni tanto.
    pub fn needs_compact(&self) -> bool {
        self.io.remap.len() < MOVED_MAX && (0..self.io.ndevs()).any(|d| self.crumbled(d, false))
    }

    /// Comincia un giro di compattazione: va avanti con [`Pool::pass_step`]. Falso se non serve, o se un altro
    /// lavoro sposta blocchi.
    pub fn start_compact(&mut self) -> Result<bool, Error> {
        if self.busy_moving() || !self.needs_compact() {
            return Ok(false);
        }
        self.compact_from(false)
    }

    fn compact_from(&mut self, all: bool) -> Result<bool, Error> {
        self.sync()?;
        let mut c = Compact { zones: BTreeSet::new(), holes: Vec::new(), moved: 0 };
        for d in 0..self.io.ndevs() {
            c.holes.push(if self.crumbled(d, all) { self.choose(d, &mut c.zones) } else { Vec::new() });
        }
        if c.zones.is_empty() {
            return Ok(false);
        }
        self.begin_compact(c)?;
        Ok(true)
    }

    /// Le zone che rendono di più per ogni blocco spostato, e i buchi fuori da quelle.
    fn choose(&self, d: usize, zones: &mut BTreeSet<(u8, u64)>) -> Vec<Vec<u64>> {
        let s = &self.io.devs[d];
        // Per ogni zona, quanti liberi stanno in pezzetti.
        let mut bits = alloc::vec![0u16; s.limit.div_ceil(ZONE) as usize];
        s.free_runs(|a, len| {
            let mut i = a;
            while len < WHOLE && i < a + len {
                let n = (ZONE - i % ZONE).min(a + len - i);
                bits[(i / ZONE) as usize] += n as u16;
                i += n;
            }
        });
        let mut v: Vec<(u64, u64, u64)> = (LABEL.div_ceil(ZONE)..s.limit / ZONE)
            .filter(|&z| bits[z as usize] as u64 >= ZONE / 16)
            .map(|z| {
                let used = s.taken(z * ZONE, ZONE);
                (used * 1024 / bits[z as usize] as u64, z, used)
            })
            .collect();
        v.sort_unstable();
        // Ciò che si sposta deve starci altrove, e intanto le zone lasciate aspettano la quarantena.
        let mut left = ROUND.min(s.free / 4);
        for (_, z, used) in v {
            if used > left {
                break;
            }
            left -= used;
            zones.insert((d as u8, z));
        }
        let mut holes = alloc::vec![Vec::new(); WHOLE as usize];
        s.free_runs(|a, len| {
            if len < WHOLE && holes[len as usize].len() < HOLES && !(a / ZONE..=(a + len - 1) / ZONE).any(|z| zones.contains(&(d as u8, z))) {
                holes[len as usize].push(a);
            }
        });
        // Si prende dal fondo: prima quelli all'inizio del disco.
        holes.iter_mut().for_each(|h| h.reverse());
        holes
    }

    /// Blocchi spostati dall'ultimo giro di compattazione.
    pub fn compacted(&self) -> u64 {
        self.compacted
    }

    /// Un giro intero di compattazione, anche se di posti ce ne sono ancora. Ritorna i blocchi spostati.
    pub fn compact(&mut self) -> Result<u64, Error> {
        if self.busy_moving() || self.io.remap.len() >= MOVED_MAX || !self.compact_from(true)? {
            return Ok(0);
        }
        self.finish_pass()?;
        // I posti lasciati tornano liberi dopo la quarantena.
        for _ in 0..3 {
            self.sync()?;
        }
        Ok(self.compacted)
    }
}
