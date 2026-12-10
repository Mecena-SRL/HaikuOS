//! Parallelismo senza dipendere da un sistema di thread: il pool riceve un esecutore. Il
//! kernel usa `Serial` finché non ha più core attivi; sull'host (feature `std`) `Threads`
//! distribuisce il lavoro su più thread.

use alloc::boxed::Box;
use alloc::vec::Vec;

pub type Job<'a> = Box<dyn FnOnce() + Send + 'a>;

pub trait Executor {
    /// Esegue tutti i lavori e ritorna quando sono finiti.
    fn run<'a>(&self, jobs: Vec<Job<'a>>);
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
