//! Microkernel GPU nel simulatore: VRAM propria, code di comandi fisse, nessuna condivisione
//! con la RAM della CPU. Una GPU è un dispositivo separato, non una modalità della CPU.
//! Nessun hardware reale. Regole: docs/resource-microkernels.md, sezione 8.

use crate::fence::Fence;
use crate::resource::{Arch, Error, Kind, Manifest, Microkernel, Queue, Stats, Status};

/// Manifest del driver video generico: framebuffer e VRAM, su tutte le architetture.
pub const GPU_GENERIC: Manifest = Manifest {
    name: "gpu-generic",
    kind: Kind::Gpu,
    archs: &[Arch::Gba, Arch::Arm64, Arch::X86_64],
    required: true,
    bytes: 4 * 1024,
    queue_depth: 8,
    deps: &[Kind::Memory],
};

/// Componente specifico per una GPU esterna: caricato solo su ARM64 e x86-64.
pub const GPU_EXTERNAL: Manifest = Manifest {
    name: "gpu-external",
    kind: Kind::Gpu,
    archs: &[Arch::Arm64, Arch::X86_64],
    required: false,
    bytes: 16 * 1024,
    queue_depth: 32,
    // Componente specifico sopra il generico: si attiva dopo `gpu-generic`.
    deps: &[Kind::Gpu],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Riempie `len` byte di VRAM da `offset` con `value`.
    Fill { offset: usize, len: usize, value: u8 },
    /// Copia `len` byte da `src` a `dst` dentro la VRAM (le zone possono sovrapporsi, come memmove).
    Copy { src: usize, dst: usize, len: usize },
    /// Fusione con trasparenza (compositore): `dst = (src·α + dst·(255−α)) / 255`, byte per byte.
    /// Zone sovrapposte: come se `src` fosse letto tutto prima di scrivere.
    Blend { src: usize, dst: usize, len: usize, alpha: u8 },
}

impl Cmd {
    /// Controllo dei limiti fatto all'invio: un comando non valido non entra mai in coda.
    fn fits(&self, vram: usize) -> bool {
        let inside = |at: usize, len: usize| at.checked_add(len).is_some_and(|e| e <= vram);
        match *self {
            Cmd::Fill { offset, len, .. } => inside(offset, len),
            Cmd::Copy { src, dst, len } | Cmd::Blend { src, dst, len, .. } => inside(src, len) && inside(dst, len),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuError {
    Full,
    OutOfVram,
    /// GPU fermata dal monolite: niente nuovi comandi.
    Stopped,
}

impl From<Error> for GpuError {
    fn from(e: Error) -> Self {
        match e {
            Error::Full => GpuError::Full,
            Error::Stopped => GpuError::Stopped,
        }
    }
}

/// Comando in coda con il suo numero di sequenza (fence).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Job {
    seq: u64,
    cmd: Cmd,
}

pub struct Gpu {
    manifest: Manifest,
    vram: Vec<u8>,
    queue: Queue<Job>,
    fence: Fence,
    running: bool,
    stats: Stats,
}

impl Gpu {
    /// GPU generica (framebuffer e VRAM).
    pub fn new(vram_bytes: usize, depth: usize) -> Self {
        Self::with_manifest(GPU_GENERIC, vram_bytes, depth)
    }

    /// Istanza con il proprio manifest (es. `GPU_EXTERNAL`): così il monolite le distingue.
    pub fn with_manifest(manifest: Manifest, vram_bytes: usize, depth: usize) -> Self {
        Self {
            manifest,
            vram: vec![0; vram_bytes],
            queue: Queue::new(depth),
            fence: Fence::new(),
            running: true,
            stats: Stats::default(),
        }
    }

    /// Asincrono: il comando entra in coda, si esegue con `run`. Ritorna il numero di sequenza
    /// da passare a `is_done`. Un comando fuori VRAM è rifiutato qui, senza effetti.
    pub fn submit(&mut self, cmd: Cmd) -> Result<u64, GpuError> {
        let r = if !self.running {
            Err(GpuError::Stopped)
        } else if !cmd.fits(self.vram.len()) {
            Err(GpuError::OutOfVram)
        } else if self.queue.is_full() {
            Err(GpuError::Full)
        } else {
            let seq = self.fence.next_seq();
            self.queue.push(Job { seq, cmd }).map(|_| seq).map_err(GpuError::from)
        };
        match r {
            Ok(_) => self.stats.accepted += 1,
            Err(_) => self.stats.rejected += 1,
        }
        r
    }

    /// Esegue tutti i comandi in coda e segnala la fence. I limiti sono già verificati all'invio.
    pub fn run(&mut self) -> Result<usize, GpuError> {
        let mut done = 0;
        while let Some(job) = self.queue.pop() {
            match job.cmd {
                Cmd::Fill { offset, len, value } => self.vram[offset..offset + len].fill(value),
                Cmd::Copy { src, dst, len } => self.vram.copy_within(src..src + len, dst),
                Cmd::Blend { src, dst, len, alpha } => {
                    let a = alpha as u32;
                    let s: Vec<u8> = self.vram[src..src + len].to_vec();
                    for (d, &x) in self.vram[dst..dst + len].iter_mut().zip(&s) {
                        *d = ((x as u32 * a + *d as u32 * (255 - a) + 127) / 255) as u8;
                    }
                }
            }
            self.fence.signal(job.seq);
            self.stats.completed += 1;
            done += 1;
        }
        Ok(done)
    }

    /// Vero se il comando con questo numero è stato eseguito.
    pub fn is_done(&self, seq: u64) -> bool {
        self.fence.is_done(seq)
    }

    pub fn pending(&self) -> usize {
        self.queue.len()
    }

    /// Ferma la GPU: i comandi in coda si scartano (non segnalati), i nuovi si rifiutano.
    /// La VRAM resta leggibile per l'ultimo fotogramma.
    pub fn halt(&mut self) {
        self.running = false;
        while self.queue.pop().is_some() {}
    }

    pub fn vram(&self) -> &[u8] {
        &self.vram
    }
}

impl Microkernel for Gpu {
    fn manifest(&self) -> Manifest {
        self.manifest.clone()
    }
    fn status(&self) -> Status {
        if self.running { Status::Ready } else { Status::Stopped }
    }
    fn stats(&self) -> Stats {
        self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copia_sovrapposta_come_memmove() {
        let mut g = Gpu::new(8, 4);
        g.submit(Cmd::Fill { offset: 0, len: 4, value: 1 }).unwrap();
        g.submit(Cmd::Fill { offset: 2, len: 2, value: 2 }).unwrap();
        g.submit(Cmd::Copy { src: 0, dst: 2, len: 4 }).unwrap();
        g.run().unwrap();
        assert_eq!(g.vram(), &[1, 1, 1, 1, 2, 2, 0, 0]);
    }

    #[test]
    fn fusione_con_alpha() {
        let mut g = Gpu::new(4, 8);
        g.submit(Cmd::Fill { offset: 0, len: 2, value: 200 }).unwrap(); // sorgente
        g.submit(Cmd::Fill { offset: 2, len: 2, value: 100 }).unwrap(); // destinazione
        g.submit(Cmd::Blend { src: 0, dst: 2, len: 2, alpha: 255 }).unwrap();
        g.run().unwrap();
        assert_eq!(&g.vram()[2..], &[200, 200]); // opaco: vince la sorgente
        g.submit(Cmd::Fill { offset: 2, len: 2, value: 100 }).unwrap();
        g.submit(Cmd::Blend { src: 0, dst: 2, len: 2, alpha: 128 }).unwrap();
        g.submit(Cmd::Blend { src: 0, dst: 3, len: 2, alpha: 0 }).unwrap_err(); // fuori VRAM
        g.run().unwrap();
        assert_eq!(&g.vram()[2..], &[150, 150]); // metà e metà
    }

    #[test]
    fn fence_segnala_solo_dopo_run() {
        let mut g = Gpu::new(4, 4);
        let a = g.submit(Cmd::Fill { offset: 0, len: 1, value: 1 }).unwrap();
        let b = g.submit(Cmd::Fill { offset: 1, len: 1, value: 1 }).unwrap();
        assert!(b > a && !g.is_done(a));
        g.run().unwrap();
        assert!(g.is_done(a) && g.is_done(b));
    }

    #[test]
    fn comando_non_valido_non_ferma_il_lotto() {
        let mut g = Gpu::new(4, 4);
        g.submit(Cmd::Fill { offset: 0, len: 2, value: 3 }).unwrap();
        assert_eq!(g.submit(Cmd::Copy { src: 0, dst: 3, len: 2 }), Err(GpuError::OutOfVram));
        assert_eq!(g.submit(Cmd::Fill { offset: usize::MAX, len: 2, value: 0 }), Err(GpuError::OutOfVram));
        assert_eq!(g.run(), Ok(1));
        assert_eq!(g.vram(), &[3, 3, 0, 0]);
    }

    #[test]
    fn fermata_rifiuta_e_scarta_la_coda() {
        let mut g = Gpu::with_manifest(GPU_EXTERNAL, 4, 4);
        let s = g.submit(Cmd::Fill { offset: 0, len: 1, value: 1 }).unwrap();
        g.halt();
        assert_eq!(g.status(), Status::Stopped);
        assert_eq!(g.submit(Cmd::Fill { offset: 0, len: 1, value: 1 }), Err(GpuError::Stopped));
        assert_eq!(g.run(), Ok(0));
        assert!(!g.is_done(s));
        assert_eq!(g.manifest().name, "gpu-external");
    }
}
