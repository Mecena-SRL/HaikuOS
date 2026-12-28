//! Parallelismo senza dipendere da un sistema di thread: il pool riceve un esecutore. Il
//! kernel usa `Serial` finché non ha più core attivi; sull'host (feature `std`) `Threads`
//! distribuisce il lavoro su più thread.

use alloc::boxed::Box;
use alloc::vec::Vec;

/// Poca memoria: i record si comprimono con LZ (128 KB di appoggio) e non con Zstd (circa 1,3 MB). Si leggono in
/// ogni caso tutti e due. È della macchina, non del pool: serve già al montaggio, che riscrive i salvataggi del registro.
static SMALL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub fn set_small(on: bool) {
    SMALL.store(on, core::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn small() -> bool {
    SMALL.load(core::sync::atomic::Ordering::Relaxed)
}

pub type Job<'a> = Box<dyn FnOnce() + Send + 'a>;

pub trait Executor {
    /// Esegue tutti i lavori e ritorna quando sono finiti.
    fn run<'a>(&self, jobs: Vec<Job<'a>>);

    /// Quanti lavori tenere pronti insieme, con `each` byte di appoggio l'uno. Uno solo se non c'è
    /// parallelismo: di più occuperebbe memoria per niente.
    fn batch(&self, _each: usize) -> usize {
        1
    }
}

/// Un lavoro dopo l'altro.
pub struct Serial;

impl Executor for Serial {
    fn run<'a>(&self, jobs: Vec<Job<'a>>) {
        for j in jobs {
            j();
        }
    }
}

/// Thread del sistema ospite, a lavori condivisi (chi finisce prima prende il successivo).
#[cfg(feature = "std")]
pub struct Threads(pub usize);

#[cfg(feature = "std")]
impl Threads {
    /// `n` thread; 0 = quanti core ci sono.
    pub fn new(n: usize) -> Self {
        let n = if n == 0 { std::thread::available_parallelism().map(|x| x.get()).unwrap_or(1) } else { n };
        Threads(n)
    }
}

#[cfg(feature = "std")]
impl Executor for Threads {
    fn batch(&self, _each: usize) -> usize {
        if self.0 > 1 { 256 } else { 1 }
    }
    fn run<'a>(&self, jobs: Vec<Job<'a>>) {
        if jobs.len() <= 1 || self.0 <= 1 {
            return Serial.run(jobs);
        }
        let queue = std::sync::Mutex::new(jobs.into_iter());
        std::thread::scope(|s| {
            for _ in 0..self.0 {
                s.spawn(|| loop {
                    let j = queue.lock().unwrap().next();
                    match j {
                        Some(j) => j(),
                        None => break,
                    }
                });
            }
        });
    }
}
