//! Lavoro sui core: una casella per core, senza lock e senza heap. Il core di avvio (o il
//! monolite) mette un lavoro nella casella di un core; quel core lo esegue nel suo ciclo e
//! lascia il risultato. Quale core usare lo decide `governor::place_in` con il dominio di clock
//! della classe (sistema o pesante); quanti core lo decide la quota del monolite.

use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering::{AcqRel, Acquire, Release}};

/// Insieme di core: bit = numero logico. Al massimo `MASK_BITS` core.
pub type Mask = u64;
pub const MASK_BITS: usize = Mask::BITS as usize;

/// I primi `n` core.
pub fn first(n: usize) -> Mask {
    if n >= MASK_BITS { Mask::MAX } else { (1 << n) - 1 }
}

/// I core di `m`, in ordine.
pub fn each(m: Mask) -> impl Iterator<Item = usize> {
    (0..MASK_BITS).filter(move |c| m & 1 << c != 0)
}

/// Lavoro: funzione pura su un argomento. Niente chiusure: entra in due parole.
pub type Job = fn(usize) -> usize;

const FREE: u8 = 0;
const QUEUED: u8 = 1;
const RUNNING: u8 = 2;
const DONE: u8 = 3;

pub struct Slot {
    state: AtomicU8,
    job: AtomicUsize,
    arg: AtomicUsize,
    out: AtomicUsize,
}

impl Slot {
    const fn new() -> Self {
        Self { state: AtomicU8::new(FREE), job: AtomicUsize::new(0), arg: AtomicUsize::new(0), out: AtomicUsize::new(0) }
    }
}

pub struct Cores<const N: usize> {
    slots: [Slot; N],
}

impl<const N: usize> Cores<N> {
    pub const fn new() -> Self {
        Self { slots: [const { Slot::new() }; N] }
    }

    /// Mette `job(arg)` sul core `c`. Falso se il core ha già un lavoro o non esiste.
    pub fn submit(&self, c: usize, job: Job, arg: usize) -> bool {
        let Some(s) = self.slots.get(c) else { return false };
        if s.state.load(Acquire) != FREE {
            return false;
        }
        s.job.store(job as usize, Release);
        s.arg.store(arg, Release);
        s.state.store(QUEUED, Release);
        true
    }

    /// Lo chiama il core `c` nel suo ciclo. Vero se ha eseguito un lavoro.
    pub fn poll(&self, c: usize) -> bool {
        let Some(s) = self.slots.get(c) else { return false };
        if s.state.compare_exchange(QUEUED, RUNNING, AcqRel, Acquire).is_err() {
            return false;
        }
        // SAFETY: `job` è stato scritto da `submit` con un `Job` valido prima di QUEUED.
        let f: Job = unsafe { core::mem::transmute::<usize, Job>(s.job.load(Acquire)) };
        s.out.store(f(s.arg.load(Acquire)), Release);
        s.state.store(DONE, Release);
        true
    }

    /// Risultato del core `c`, se pronto. Libera la casella.
    pub fn take(&self, c: usize) -> Option<usize> {
        let s = self.slots.get(c)?;
        if s.state.load(Acquire) != DONE {
            return None;
        }
        let v = s.out.load(Acquire);
        s.state.store(FREE, Release);
        Some(v)
    }

    /// Il core `c` ha un lavoro da fare o in corso: spegnerlo adesso lo perderebbe.
    pub fn working(&self, c: usize) -> bool {
        self.slots.get(c).is_some_and(|s| matches!(s.state.load(Acquire), QUEUED | RUNNING))
    }

    pub fn busy(&self, c: usize) -> bool {
        self.slots.get(c).is_some_and(|s| s.state.load(Acquire) != FREE)
    }
}

impl<const N: usize> Default for Cores<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Core da usare per una classe: quelli del dominio, presenti (`online` core), al massimo `grant`
/// (thread concessi dal monolite). Bitmask.
pub fn pick(d: &crate::governor::Domain, online: usize, grant: usize) -> Mask {
    let mut m: Mask = 0;
    for c in 0..online.min(MASK_BITS) {
        if m.count_ones() as usize >= grant {
            break;
        }
        if d.mask & (1 << c) != 0 {
            m |= 1 << c;
        }
    }
    m
}

/// Lavoro di prova per misurare: somma di splitmix64 su `len` numeri da `start`.
/// `arg` = start << 32 | len. Solo interi: uguale su x86-64 e ARM64.
pub fn mix_work(arg: usize) -> usize {
    let (start, len) = ((arg >> 32) as u64, (arg & 0xFFFF_FFFF) as u64);
    let mut acc = 0u64;
    for i in start..start + len {
        let mut z = i.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        acc = acc.wrapping_add(z ^ (z >> 31));
    }
    acc as usize
}
