//! Una scheda finta coi programmi compilati, e la memoria di un'app.
#![allow(dead_code)]
#[path = "../../../hgpu/tests/exec/mod.rs"]
pub mod exec;

use h3d::quadro::{Motore, Registro};
use haiku_gpu::hal::{Gpu, Heap, Lines, Mem, Span};
use haiku_gpu::soft::{Run, Soft};
use haiku_gpu::{Code, Op};
use std::sync::Mutex;
use std::time::Instant;

/// Quanto è costato ogni programma, in ordine di nascita: nanosecondi e lanci.
pub static TEMPI: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

pub fn compila(c: Code<'_>) -> Option<Box<Run>> {
    let e = exec::Exec::new(c, exec::levels().last()?);
    let mut t = TEMPI.lock().unwrap();
    let k = t.len();
    t.push((0, 0));
    Some(Box::new(move |p, b, da, n| {
        let ora = Instant::now();
        let r = e.range(p, b, da, n);
        let t = &mut TEMPI.lock().unwrap()[k];
        *t = (t.0 + ora.elapsed().as_nanos() as u64, t.1 + 1);
        r
    }))
}

pub struct Banco {
    pub gpu: Soft<'static, 64, 64>,
    linee: &'static Lines,
    pub mem: Mem,
    parole: u32,
    motore: Option<Motore>,
}

impl Banco {
    /// Con `parole` per l'app e `lavoro` per il motore.
    pub fn nuovo(parole: u32, lavoro: u32, svelto: bool) -> Banco {
        let linee: &'static Lines = Box::leak(Box::new(Lines::new()));
        let ram = Vec::leak(vec![0u32; (parole + lavoro) as usize]);
        let ops = Vec::leak(vec![Op::Loop; 1 << 18]);
        let mut gpu = Soft::new("prova", ram, ops, linee, || 0);
        if svelto {
            gpu = gpu.with(1, compila);
        }
        let mem = gpu.alloc(parole as u64 * 4, Heap::Shared).unwrap();
        let motore = Some(Motore::nuovo(&mut gpu).unwrap());
        Banco { gpu, linee, mem, parole, motore }
    }
    pub fn mem(&mut self) -> &mut [u32] {
        let b = self.gpu.map(self.mem).unwrap();
        // SAFETY: byte allineati a 4, sulla nostra RAM.
        unsafe { b.align_to_mut::<u32>().1 }
    }
    pub fn manda(&mut self, r: &Registro) {
        let app = Span { mem: self.mem, off: 0, len: self.parole as u64 * 4 };
        let mut m = self.motore.take().unwrap();
        m.manda(&mut self.gpu, r, app, 0, &[], self.linee.next(1)).unwrap();
        self.motore = Some(m);
    }
    /// Un'immagine a blocchi, riga per riga.
    pub fn immagine(&mut self, da: u32, larga: u32, alta: u32) -> Vec<u32> {
        let largo = larga.div_ceil(8).max(2);
        let mem = self.mem();
        (0..alta).flat_map(|y| (0..larga).map(move |x| (x, y))).map(|(x, y)| mem[(da + ((y / 8) * largo + x / 8) * 64 + y % 8 * 8 + x % 8) as usize]).collect()
    }
}
