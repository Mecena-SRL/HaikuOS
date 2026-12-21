//! Fusion GPU nel simulatore (docs/fusion-gpu.md): i microkernel GPU di `gpu.rs` diventano
//! backend del coordinatore `haiku_fusion::Coordinator`.
//!
//! Ogni parte ricevuta diventa un comando nel "linguaggio" di quella GPU (`Cmd::Fill` sulla sua
//! VRAM), passa dalla sua coda fissa e dalla sua fence. Il risultato torna al coordinatore come
//! messaggio. Il tempo è quello del modello (`Measure`): la GPU simulata non ha un orologio.
//! Il monolite può fermare una GPU (`Gpu::halt`) a un istante dato: il coordinatore se ne
//! accorge dal rifiuto `Stopped` o dal timeout, e ridistribuisce le parti.

use haiku_fusion::model::run_ns;
use haiku_fusion::{range_sum, Backend, DeviceSpec, FromDevice, Measure, ToDevice};

use crate::gpu::{Cmd, Gpu, GpuError, GPU_EXTERNAL};
use crate::resource::{Error, Manifest, Microkernel, Queue, Status};

/// Seconda GPU esterna (altra marca): stesso componente, nome proprio per il monolite.
pub const GPU_EXTERNAL_B: Manifest = Manifest { name: "gpu-external-b", ..GPU_EXTERNAL };

/// Durata della sonda in ns (come `haiku_fusion::simdev::PROBE_NS`).
pub const PROBE_NS: u64 = 50_000;

pub struct GpuBackend {
    pub gpu: Gpu,
    pub spec: DeviceSpec,
    /// Comportamento temporale (modello, **da verificare**).
    pub measure: Measure,
    /// Istante in cui il monolite ferma questa GPU (`u64::MAX` = mai).
    pub halt_at: u64,
    busy_until: u64,
    out: Queue<(u64, FromDevice), 8>,
}

impl GpuBackend {
    pub fn new(gpu: Gpu, spec: DeviceSpec, measure: Measure) -> Self {
        Self { gpu, spec, measure, halt_at: u64::MAX, busy_until: 0, out: Queue::new(8) }
    }

    /// Il monolite ferma la GPU all'istante `halt_at` (simulato al primo contatto dopo).
    fn monolith(&mut self, now: u64) {
        if now >= self.halt_at && self.gpu.status() == Status::Ready {
            self.gpu.halt();
        }
    }

    /// Esegue un comando sulla GPU simulata e controlla la sua fence.
    fn exec(&mut self, cmd: Cmd) -> Result<(), Error> {
        let seq = self.gpu.submit(cmd).map_err(|e| match e {
            GpuError::Full => Error::Full,
            GpuError::Stopped | GpuError::OutOfVram => Error::Stopped,
        })?;
        let _ = self.gpu.run();
        if self.gpu.is_done(seq) { Ok(()) } else { Err(Error::Stopped) }
    }
}

impl Backend for GpuBackend {
    fn send(&mut self, now: u64, msg: ToDevice) -> Result<(), Error> {
        self.monolith(now);
        if self.out.is_full() {
            return Err(Error::Full);
        }
        match msg {
            ToDevice::Probe => {
                self.exec(Cmd::Fill { offset: 0, len: 1, value: 0 })?;
                self.out.push((now + PROBE_NS, FromDevice::Measured(self.measure)))
            }
            ToDevice::Run { seq, seed, start, end, bytes_per_unit } => {
                let n = end.saturating_sub(start);
                let sum = range_sum(seed, start, end);
                // La parte nel linguaggio di questa GPU: scrive il risultato nella sua VRAM.
                let len = (n as usize).min(self.gpu.vram().len());
                self.exec(Cmd::Fill { offset: 0, len, value: sum as u8 })?;
                let begin = (now + self.measure.launch_ns).max(self.busy_until);
                let fin = begin + run_ns(n, self.measure.unit_ps(bytes_per_unit, self.spec.copy_engine));
                self.busy_until = fin;
                if fin >= self.halt_at {
                    return Ok(()); // fermata prima di finire: nessuna risposta
                }
                self.out.push((fin, FromDevice::Done { seq, sum, start_ns: begin, end_ns: fin }))
            }
        }
    }

    fn poll(&mut self, now: u64) -> Option<FromDevice> {
        self.monolith(now);
        let &(at, ev) = self.out.peek()?;
        if at <= now {
            self.out.pop();
            Some(ev)
        } else {
            None
        }
    }

    fn next_event(&self) -> Option<u64> {
        self.out.peek().map(|e| e.0)
    }
}
