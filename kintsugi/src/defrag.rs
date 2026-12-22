//! Deframmentazione dei dischi rigidi, in sottofondo e a passi.
//!
//! Con il copy-on-write un file riscritto a pezzi finisce sparso: sull'SSD non conta, su un disco rigido
//! ogni salto costa circa 10 ms. Si guardano 4 MB di file per volta e, disco per disco, se i pezzi sono
//! troppi si spostano in un posto solo. È lo stesso spostamento del tiering: il blocco tiene identità e
//! impronta, quindi snapshot e copie istantanee restano condivisi (btrfs li duplica).
use crate::btree::{val_ptr, Key, Tree};
use crate::fs::{DsId, DsKind, Pool, K_EXTENT, REC};
use crate::io::{Io, Tier};
use crate::ptr::{BlockPtr, Dva};
use crate::Error;
use alloc::vec::Vec;

/// Record guardati insieme (4 MB).
const WINDOW: u64 = (4 << 20) / REC as u64;
/// Pezzi per disco che si lasciano stare: due in 4 MB costano meno di quanto si risparmia.
const RUNS_OK: usize = 2;
/// Un buco in avanti così (256 KB) il disco lo attraversa senza spostare la testina.
const NEAR: u64 = 64;
/// Blocchi spostati che la tabella tiene al massimo: sta in memoria, circa 60 byte l'uno.
const MOVED_MAX: usize = 200_000;
/// Letture nell'albero per passo.
const LOOKS: usize = 512;

/// A che punto è un giro. Si comincia da `Defrag::default()` e si passa a ogni [`Pool::defrag_step`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defrag {
    ds: DsId,
    ino: u64,
    rec: u64,
    /// Blocchi (4 KB) spostati finora.
    pub moved: u64,
    /// Pezzi tolti: salti della testina in meno per leggere tutto.
    pub joined: u64,
}

/// Una colonna o copia di un record su un disco: blocco, quale DVA, posizione, blocchi.
type Part = (BlockPtr, usize, u64, u64);

fn runs(v: &[Part]) -> usize {
    1 + v.windows(2).filter(|w| !(w[0].2 + w[0].3..=w[0].2 + w[0].3 + NEAR).contains(&w[1].2)).count()
}

/// I pezzi di questi record su ogni disco rigido, nell'ordine del file.
fn by_disk(io: &Io, ptrs: &[BlockPtr]) -> Vec<(usize, Vec<Part>)> {
    let slow = |d: &Dva| io.devs.get(d.dev as usize).is_some_and(|s| s.usable() && s.tier == Tier::Slow);
    let mut out: Vec<(usize, Vec<Part>)> = Vec::new();
    for p in ptrs {
        let e = io.eff(p);
        for (i, d) in e.dvas().iter().enumerate().filter(|(_, d)| slow(d)) {
            let part = (*p, i, d.addr, e.dva_blocks());
            match out.iter_mut().find(|(x, _)| *x == d.dev as usize) {
                Some((_, v)) => v.push(part),
                None => out.push((d.dev as usize, alloc::vec![part])),
            }
        }
    }
    out
}

fn pointers(io: &mut Io, t: &mut Tree, ino: u64, from: u64, to: u64) -> Result<Vec<BlockPtr>, Error> {
    Ok(t.range(io, Key::new(ino, K_EXTENT, from), Key::new(ino, K_EXTENT, to))?.iter().filter_map(|(_, v)| val_ptr(v)).collect())
}

impl Pool {
    /// Un passo: guarda qualche file e sposta al massimo 4 MB per disco. Vero a giro finito. Non fa niente
    /// senza dischi rigidi, con meno del 10% libero o mentre un altro lavoro sposta blocchi.
    pub fn defrag_step(&mut self, st: &mut Defrag) -> Result<bool, Error> {
        if self.progress().is_some() {
            return Ok(false);
        }
        let (free, total) = self.space();
        if !self.has_slow() || free < total / 10 {
            return Ok(true);
        }
        for _ in 0..LOOKS {
            // I volumi dal più vecchio; gli snapshot no: seguono i blocchi che condividono.
            let next = self.datasets().into_iter().filter(|d| d.id >= st.ds && d.kind == DsKind::Fs && !d.props.dedup && !self.is_locked(d.id)).map(|d| d.id).min();
            let Some(ds) = next else { return Ok(true) };
            if ds != st.ds {
                (st.ds, st.ino, st.rec) = (ds, 0, 0);
            }
            let (io, t, _) = self.parts(ds)?;
            if io.remap.len() >= MOVED_MAX {
                return Ok(true);
            }
            let Some(k) = t.next_key(io, &Key::new(st.ino, K_EXTENT, st.rec))? else {
                t.evict();
                (st.ds, st.ino, st.rec) = (ds + 1, 0, 0);
                continue;
            };
            if (k.obj, k.kind) != (st.ino, K_EXTENT) {
                // Un altro file, o un altro tipo di voce dello stesso.
                (st.ino, st.rec) = (if k.kind > K_EXTENT { k.obj + 1 } else { k.obj }, 0);
                continue;
            }
            st.rec = k.off + WINDOW;
            let ptrs = pointers(io, t, st.ino, k.off, st.rec)?;
            if by_disk(io, &ptrs).iter().any(|(_, v)| runs(v) > RUNS_OK) {
                self.gather(k.off, st)?;
                return Ok(false);
            }
        }
        Ok(false)
    }

    /// Mette in fila i record da `from` a `st.rec`.
    fn gather(&mut self, from: u64, st: &mut Defrag) -> Result<(), Error> {
        // La chiusura può riscrivere proprio questi record: i puntatori si leggono dopo.
        self.sync()?;
        let (io, t, _) = self.parts(st.ds)?;
        let ptrs = pointers(io, t, st.ino, from, st.rec)?;
        let mut r = Ok(());
        'disks: for (d, v) in by_disk(io, &ptrs) {
            let n = v.iter().map(|x| x.3).sum();
            let old = runs(&v);
            if old <= RUNS_OK {
                continue;
            }
            let Some(mut a) = io.alloc_run(d, n) else { continue };
            let end = a + n;
            for (p, i, _, len) in v {
                if let Err(e) = io.read_columns(&p).and_then(|c| io.move_dva_to(&p, i, &c[i], d, a)) {
                    // Il blocco resta dov'era: si rende il posto avanzato e si va avanti col resto.
                    io.give_back(d, a, end - a);
                    if e != Error::Corrupt {
                        r = Err(e);
                        break 'disks;
                    }
                    continue 'disks;
                }
                a += len;
                st.moved += len;
            }
            st.joined += old as u64 - 1;
        }
        self.sync()?;
        r
    }

    /// Pezzi in cui sono sparsi i dati di un file sui dischi rigidi, e quanti sarebbero se fosse tutto in fila.
    pub fn fragments(&mut self, ds: DsId, ino: u64) -> Result<(u64, u64), Error> {
        self.sync()?;
        let (io, t, _) = self.parts(ds)?;
        let ptrs = pointers(io, t, ino, 0, u64::MAX)?;
        let v = by_disk(io, &ptrs);
        Ok((v.iter().map(|x| runs(&x.1) as u64).sum(), v.len() as u64))
    }

    /// C'è un disco rigido da tenere in ordine.
    pub fn has_slow(&self) -> bool {
        (0..self.devices().len()).any(|i| self.tier(i) == Some(Tier::Slow) && !self.devices()[i].2)
    }
}
