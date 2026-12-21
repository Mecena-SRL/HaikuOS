//! Dispositivi simulati per i test sull'host. Nessun hardware reale.
//!
//! Ogni `SimDevice` è un microkernel di risorsa finto: coda di risposte fissa (`haiku_mk::Queue`),
//! esecuzione in serie, tempo simulato. Si possono iniettare: misura sbagliata (`reported` diverso
//! da `real`), rallentamento (`slow_pct`, es. limite termico), sparizione, errore, blocco.
//!
//! I numeri dei preset sono ordini di grandezza plausibili, **da verificare** su hardware vero:
//! - discreta veloce: PCIe 4.0 x16 (circa 25 GB/s effettivi), VRAM circa 1 TB/s, 350 W;
//! - discreta media: PCIe 4.0 x8 (circa 12 GB/s), VRAM circa 500 GB/s, 200 W;
//! - integrata: RAM condivisa (niente copia), circa 90 GB/s, 30 W;
//! - CPU: 16 core, RAM condivisa, 120 W.

use haiku_mk::{Error as MkError, Queue};

use crate::model::{run_ns, DevClass, DeviceSpec, Measure};
use crate::msg::{range_sum, Backend, FromDevice, ToDevice};

/// Durata della sonda (lavoro di prova) in ns.
pub const PROBE_NS: u64 = 50_000;
/// Ritardo di una risposta da un dispositivo bloccato: arriva, ma molto dopo il timeout.
pub const HANG_NS: u64 = 10_000_000_000;
/// Mai.
pub const NEVER: u64 = u64::MAX;

pub struct SimDevice {
    pub spec: DeviceSpec,
    /// Comportamento vero.
    pub real: Measure,
    /// Cosa risponde alla sonda (di solito uguale a `real`).
    pub reported: Measure,
    /// Tempo di calcolo reale in percentuale (100 = come `real`; 200 = metà velocità).
    pub slow_pct: u64,
    /// Da questo istante il dispositivo sparisce: invii rifiutati, parti non completate.
    pub vanish_at: u64,
    /// Da questo istante le parti finiscono con errore.
    pub fail_at: u64,
    /// Da questo istante le risposte arrivano con `HANG_NS` di ritardo.
    pub hang_at: u64,
    busy_until: u64,
    out: Queue<(u64, FromDevice), 8>,
    /// Unità eseguite davvero (anche quelle di parti poi scartate).
    pub units_run: u64,
}

impl SimDevice {
    pub fn new(spec: DeviceSpec, m: Measure) -> SimDevice {
        SimDevice {
            spec,
            real: m,
            reported: m,
            slow_pct: 100,
            vanish_at: NEVER,
            fail_at: NEVER,
            hang_at: NEVER,
            busy_until: 0,
            out: Queue::new(8),
            units_run: 0,
        }
    }
}

impl Backend for SimDevice {
    fn send(&mut self, now: u64, msg: ToDevice) -> Result<(), MkError> {
        if now >= self.vanish_at {
            return Err(MkError::Stopped);
        }
        if self.out.is_full() {
            return Err(MkError::Full);
        }
        match msg {
            ToDevice::Probe => self.out.push((now + PROBE_NS, FromDevice::Measured(self.reported))),
            ToDevice::Run { seq, seed, start, end, bytes_per_unit } => {
                let n = end.saturating_sub(start);
                let begin = (now + self.real.launch_ns).max(self.busy_until);
                let unit = self.real.unit_ps(bytes_per_unit, self.spec.copy_engine).saturating_mul(self.slow_pct) / 100;
                let fin = begin.saturating_add(run_ns(n, unit));
                self.busy_until = fin;
                if fin >= self.vanish_at {
                    return Ok(()); // accettata, ma non finirà mai
                }
                self.units_run += n;
                let ev = if fin >= self.fail_at {
                    FromDevice::Failed { seq }
                } else {
                    FromDevice::Done { seq, sum: range_sum(seed, start, end), start_ns: begin, end_ns: fin }
                };
                let at = if fin >= self.hang_at { fin.saturating_add(HANG_NS) } else { fin };
                self.out.push((at, ev))
            }
        }
    }

    fn poll(&mut self, now: u64) -> Option<FromDevice> {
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

pub const FAST_SPEC: DeviceSpec =
    DeviceSpec { name: "dgpu-veloce", class: DevClass::Discrete, compute_units: 128, vram_mb: 24 * 1024, copy_engine: true };
pub const FAST: Measure = Measure { ps_per_unit: 20_000, launch_ns: 10_000, link_mb_s: 25_000, local_gb_s: 1000, power_mw: 350_000 };

pub const MID_SPEC: DeviceSpec =
    DeviceSpec { name: "dgpu-media", class: DevClass::Discrete, compute_units: 60, vram_mb: 16 * 1024, copy_engine: true };
pub const MID: Measure = Measure { ps_per_unit: 40_000, launch_ns: 12_000, link_mb_s: 12_000, local_gb_s: 500, power_mw: 200_000 };

pub const IGPU_SPEC: DeviceSpec =
    DeviceSpec { name: "igpu", class: DevClass::Integrated, compute_units: 96, vram_mb: 0, copy_engine: false };
pub const IGPU: Measure = Measure { ps_per_unit: 130_000, launch_ns: 8_000, link_mb_s: 0, local_gb_s: 90, power_mw: 30_000 };

pub const CPU_SPEC: DeviceSpec =
    DeviceSpec { name: "cpu", class: DevClass::Cpu, compute_units: 16, vram_mb: 0, copy_engine: false };
pub const CPU: Measure = Measure { ps_per_unit: 400_000, launch_ns: 2_000, link_mb_s: 0, local_gb_s: 90, power_mw: 120_000 };

/// La macchina dei test: discreta veloce, discreta media, integrata, CPU (in quest'ordine di id).
pub fn machine() -> [SimDevice; 4] {
    [
        SimDevice::new(FAST_SPEC, FAST),
        SimDevice::new(MID_SPEC, MID),
        SimDevice::new(IGPU_SPEC, IGPU),
        SimDevice::new(CPU_SPEC, CPU),
    ]
}
