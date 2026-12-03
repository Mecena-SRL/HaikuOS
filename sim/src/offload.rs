//! Scarico del lavoro sulla GPU: per ogni lavoro decide CPU o GPU con un modello di costo che
//! impara dai tempi misurati. Nessun hardware reale. Regole: docs/fusion-memory.md, sezione 5.
//!
//! Stima per dispositivo: `avvio + unità × costo_per_unità`, più per la GPU il trasferimento dei
//! byte che non sono già in VRAM (la memoria unificata dice dove stanno) e il lavoro già in coda.
//! A parità di costo (entro `GPU_BIAS_PCT`) vince la GPU: libera la CPU per i programmi.
//! Dopo ogni lavoro il chiamante riporta il tempo misurato e la stima si corregge (media mobile).
//! Ogni `EXPLORE_EVERY` decisioni per tipo si prova la strada scartata, così un cambio (GPU più
//! veloce con un driver nuovo, CPU carica) viene scoperto.

use crate::fusion::Tier;

/// Tipi di lavoro noti.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    /// Riempimento di memoria (sfondi, cancellazione di superfici).
    Fill,
    /// Copia di blocchi (blit, scorrimento).
    Copy,
    /// Fusione con trasparenza (compositore di finestre).
    Blend,
    /// Rasterizzazione di forme vettoriali.
    Raster,
    /// Moltiplicazione di matrici (inferenza di modelli, filtri).
    MatMul,
    /// Ridimensionamento di immagini.
    Scale,
    /// Compressione LZSS: sequenziale, resta sulla CPU.
    Compress,
    /// Checksum CRC: sequenziale, resta sulla CPU.
    Checksum,
}

pub const JOBS: usize = 8;

impl Job {
    fn idx(self) -> usize {
        self as usize
    }

    /// Lavori che la GPU sa fare. Gli algoritmi seriali (LZSS, CRC) restano sulla CPU.
    pub fn gpu_capable(self) -> bool {
        !matches!(self, Job::Compress | Job::Checksum)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Cpu,
    Gpu,
}

/// Stime iniziali in nanosecondi (da misurare: valori plausibili per una GPU discreta).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    /// ns per unità (unità = byte, o operazione per MatMul) su [CPU, GPU], per tipo.
    pub per_unit: [[u32; 2]; JOBS],
    /// Avvio di un lavoro su GPU (comando, sincronizzazione).
    pub gpu_launch_ns: u64,
    /// Trasferimento RAM→VRAM, ns per KiB.
    pub bus_ns_per_kib: u64,
}

impl Default for Model {
    fn default() -> Self {
        // Unità in centesimi di ns per evitare la virgola mobile: [cpu, gpu].
        let mut per_unit = [[100, 5]; JOBS];
        per_unit[Job::MatMul.idx()] = [100, 2];
        per_unit[Job::Raster.idx()] = [300, 10];
        per_unit[Job::Compress.idx()] = [500, u32::MAX];
        per_unit[Job::Checksum.idx()] = [50, u32::MAX];
        Self { per_unit, gpu_launch_ns: 20_000, bus_ns_per_kib: 80 }
    }
}

/// Margine a favore della GPU: si scarica se costa al massimo il 25% in più della CPU.
pub const GPU_BIAS_PCT: u64 = 25;
/// Ogni quante decisioni per tipo si prova l'altro dispositivo.
pub const EXPLORE_EVERY: u32 = 16;

/// Una richiesta di lavoro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    pub job: Job,
    /// Unità di lavoro (byte, pixel, moltiplicazioni).
    pub units: u64,
    /// Byte da leggere o scrivere.
    pub bytes: u64,
    /// Dove stanno i dati (dalla memoria unificata).
    pub data_in: Tier,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub device: Device,
    pub cpu_ns: u64,
    pub gpu_ns: u64,
    /// Scelta di esplorazione (non la migliore stimata).
    pub explore: bool,
    /// Tempo stimato di questo solo lavoro, aggiunto alla coda della GPU (0 se va sulla CPU).
    /// A lavoro finito `report` toglie esattamente questo: la coda non deriva nel tempo.
    pub charge_ns: u64,
}

pub struct Offload {
    model: Model,
    gpu_present: bool,
    /// Lavoro stimato già in coda sulla GPU (ns).
    gpu_backlog_ns: u64,
    decisions: [u32; JOBS],
    pub offloaded: u32,
    pub kept: u32,
}

impl Offload {
    pub fn new(model: Model, gpu_present: bool) -> Self {
        Self { model, gpu_present, gpu_backlog_ns: 0, decisions: [0; JOBS], offloaded: 0, kept: 0 }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    fn estimate(&self, w: &Work, d: Device) -> u64 {
        let rate = self.model.per_unit[w.job.idx()][d as usize];
        if rate == u32::MAX {
            return u64::MAX;
        }
        let run = w.units.saturating_mul(rate as u64) / 100;
        match d {
            Device::Cpu => {
                // Dati in VRAM: la CPU deve prima riportarli indietro.
                let back = if w.data_in == Tier::Vram { self.bus(w.bytes) } else { 0 };
                run + back + self.slow_tier(w)
            }
            Device::Gpu => {
                let send = if w.data_in == Tier::Vram { 0 } else { self.bus(w.bytes) };
                self.model.gpu_launch_ns + run + send + self.gpu_backlog_ns + self.slow_tier(w)
            }
        }
    }

    fn bus(&self, bytes: u64) -> u64 {
        bytes.div_ceil(1024) * self.model.bus_ns_per_kib
    }

    /// Dati compressi o su SSD costano uguale ai due dispositivi: vanno prima portati su.
    fn slow_tier(&self, w: &Work) -> u64 {
        match w.data_in {
            Tier::Zram => w.bytes / 4,
            Tier::Ssd => w.bytes * 4,
            _ => 0,
        }
    }

    /// Sceglie dove eseguire. Se va sulla GPU, la stima entra nella coda della GPU.
    pub fn choose(&mut self, w: Work) -> Choice {
        let cpu_ns = self.estimate(&w, Device::Cpu);
        let gpu_ok = self.gpu_present && w.job.gpu_capable();
        let gpu_ns = if gpu_ok { self.estimate(&w, Device::Gpu) } else { u64::MAX };
        let best = if gpu_ok && gpu_ns.saturating_mul(100) <= cpu_ns.saturating_mul(100 + GPU_BIAS_PCT) {
            Device::Gpu
        } else {
            Device::Cpu
        };
        let n = &mut self.decisions[w.job.idx()];
        *n += 1;
        let explore = gpu_ok && *n % EXPLORE_EVERY == 0;
        let device = match (explore, best) {
            (true, Device::Gpu) => Device::Cpu,
            (true, Device::Cpu) => Device::Gpu,
            (false, d) => d,
        };
        let mut charge_ns = 0;
        if device == Device::Gpu {
            // `gpu_ns` comprende la coda già presente: si addebita solo la parte di questo lavoro.
            charge_ns = gpu_ns.saturating_sub(self.gpu_backlog_ns);
            self.gpu_backlog_ns += charge_ns;
            self.offloaded += 1;
        } else {
            self.kept += 1;
        }
        Choice { device, cpu_ns, gpu_ns, explore, charge_ns }
    }

    /// Lavoro stimato ancora in coda sulla GPU.
    pub fn gpu_backlog(&self) -> u64 {
        self.gpu_backlog_ns
    }

    /// Lavoro finito: toglie dalla coda l'addebito della scelta e impara dal tempo misurato.
    pub fn report(&mut self, w: Work, c: &Choice, measured_ns: u64) {
        if c.device == Device::Gpu {
            self.gpu_backlog_ns = self.gpu_backlog_ns.saturating_sub(c.charge_ns);
        }
        self.learn(w, c.device, measured_ns);
    }

    /// La GPU ha finito lavoro per `ns`: la coda stimata scende.
    pub fn gpu_progress(&mut self, ns: u64) {
        self.gpu_backlog_ns = self.gpu_backlog_ns.saturating_sub(ns);
    }

    /// Tempo misurato di un lavoro: aggiorna il costo per unità del dispositivo usato
    /// (media mobile: 3/4 vecchio, 1/4 nuovo). Avvio e trasferimento si tolgono prima.
    pub fn learn(&mut self, w: Work, d: Device, measured_ns: u64) {
        if w.units == 0 {
            return;
        }
        let fixed = match d {
            Device::Gpu => self.model.gpu_launch_ns + if w.data_in == Tier::Vram { 0 } else { self.bus(w.bytes) },
            Device::Cpu => if w.data_in == Tier::Vram { self.bus(w.bytes) } else { 0 },
        } + self.slow_tier(&w);
        let run = measured_ns.saturating_sub(fixed);
        let seen = (run.saturating_mul(100) / w.units).min(u32::MAX as u64 - 1) as u32;
        let r = &mut self.model.per_unit[w.job.idx()][d as usize];
        *r = ((*r as u64 * 3 + seen as u64) / 4).max(1) as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(job: Job, units: u64, data_in: Tier) -> Work {
        Work { job, units, bytes: units, data_in }
    }

    #[test]
    fn lavori_piccoli_restano_sulla_cpu_grandi_vanno_alla_gpu() {
        let mut o = Offload::new(Model::default(), true);
        assert_eq!(o.choose(work(Job::Fill, 1_000, Tier::Ram)).device, Device::Cpu);
        assert_eq!(o.choose(work(Job::Fill, 4_000_000, Tier::Ram)).device, Device::Gpu);
    }

    #[test]
    fn dati_gia_in_vram_spingono_verso_la_gpu() {
        // Due pianificatori separati: la prima scelta non deve riempire la coda della seconda.
        let units = 40_000;
        let in_ram = Offload::new(Model::default(), true).choose(work(Job::Blend, units, Tier::Ram));
        let in_vram = Offload::new(Model::default(), true).choose(work(Job::Blend, units, Tier::Vram));
        assert!(in_vram.gpu_ns < in_ram.gpu_ns);
        assert!(in_vram.cpu_ns > in_ram.cpu_ns);
        assert_eq!(in_vram.device, Device::Gpu);
    }

    #[test]
    fn lavori_seriali_e_niente_gpu_restano_sulla_cpu() {
        let mut o = Offload::new(Model::default(), true);
        for _ in 0..40 {
            assert_eq!(o.choose(work(Job::Compress, 10_000_000, Tier::Ram)).device, Device::Cpu);
        }
        let mut senza = Offload::new(Model::default(), false);
        assert_eq!(senza.choose(work(Job::MatMul, 10_000_000, Tier::Vram)).device, Device::Cpu);
    }

    #[test]
    fn impara_che_una_gpu_lenta_non_conviene() {
        let mut o = Offload::new(Model::default(), true);
        let w = work(Job::MatMul, 2_000_000, Tier::Vram);
        assert_eq!(o.choose(w).device, Device::Gpu);
        // La GPU vera è un'integrata debole: 3 ns per unità invece di 0,02.
        for _ in 0..12 {
            o.learn(w, Device::Gpu, o.model().gpu_launch_ns + 6_000_000);
        }
        let c = o.choose(w);
        assert_eq!(c.device, Device::Cpu, "{c:?}");
    }

    #[test]
    fn esplorazione_riscopre_una_gpu_diventata_veloce() {
        let mut slow = Model::default();
        slow.per_unit[Job::Scale.idx()][Device::Gpu as usize] = 1_000;
        let mut o = Offload::new(slow, true);
        let w = work(Job::Scale, 100_000, Tier::Vram);
        let mut tried_gpu = 0;
        // Una esplorazione ogni EXPLORE_EVERY decisioni; la media mobile ne vuole circa 8.
        for _ in 0..200 {
            let c = o.choose(w);
            let measured = match c.device {
                Device::Gpu => {
                    tried_gpu += 1;
                    o.model().gpu_launch_ns + 1_000 // in realtà velocissima
                }
                Device::Cpu => 100_000,
            };
            o.report(w, &c, measured);
        }
        assert!(tried_gpu >= 8, "provata {tried_gpu} volte");
        // Ogni lavoro è stato riportato: la coda stimata è tornata a zero.
        assert_eq!(o.gpu_backlog(), 0);
        assert_eq!(o.choose(w).device, Device::Gpu);
    }

    #[test]
    fn coda_della_gpu_piena_rimanda_lavoro_alla_cpu() {
        let mut o = Offload::new(Model::default(), true);
        let w = work(Job::Fill, 200_000, Tier::Vram);
        let mut cpu = 0;
        for _ in 0..10 {
            if o.choose(w).device == Device::Cpu {
                cpu += 1;
            }
        }
        // La coda cresce a ogni invio: a un certo punto la CPU diventa più conveniente.
        assert!(cpu > 0 && cpu < 10, "cpu {cpu}");
        o.gpu_progress(u64::MAX);
        assert_eq!(o.choose(w).device, Device::Gpu);
    }
}
