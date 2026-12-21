//! Fusion GPU nel simulatore: tre microkernel GPU di `gpu.rs` (discreta veloce, discreta media,
//! integrata) più la CPU simulata, coordinati da `haiku_fusion::Coordinator`.

use haiku_alloc_sim::cpu::CPU_MANIFEST;
use haiku_alloc_sim::fusion_gpu::{GpuBackend, GPU_EXTERNAL_B};
use haiku_alloc_sim::gpu::{Gpu, GPU_EXTERNAL, GPU_GENERIC};
use haiku_alloc_sim::memory::MEMORY_MANIFEST;
use haiku_alloc_sim::resource::{self, Arch, Microkernel, Status, Target};
use haiku_fusion::simdev::{self, SimDevice};
use haiku_fusion::*;

struct Machine {
    fast: GpuBackend,
    mid: GpuBackend,
    igpu: GpuBackend,
    cpu: SimDevice,
}

impl Machine {
    fn new() -> Self {
        Machine {
            fast: GpuBackend::new(Gpu::with_manifest(GPU_EXTERNAL, 4096, 8), simdev::FAST_SPEC, simdev::FAST),
            mid: GpuBackend::new(Gpu::with_manifest(GPU_EXTERNAL_B, 4096, 8), simdev::MID_SPEC, simdev::MID),
            igpu: GpuBackend::new(Gpu::new(4096, 8), simdev::IGPU_SPEC, simdev::IGPU),
            cpu: SimDevice::new(simdev::CPU_SPEC, simdev::CPU),
        }
    }

    fn backends(&mut self) -> [&mut dyn Backend; 4] {
        [&mut self.fast, &mut self.mid, &mut self.igpu, &mut self.cpu]
    }

    fn coordinator(&mut self, grant: Grant) -> Coordinator {
        let mut c = Coordinator::new();
        for (i, s) in [simdev::FAST_SPEC, simdev::MID_SPEC, simdev::IGPU_SPEC, simdev::CPU_SPEC].into_iter().enumerate() {
            c.attach(i, s).unwrap();
        }
        c.set_grant(grant);
        assert_eq!(c.probe(&mut self.backends()), 4);
        c
    }
}

fn run(c: &mut Coordinator, m: &mut Machine, job: Job) -> Report {
    c.submit(job).unwrap();
    c.run_next(&mut m.backends()).unwrap().unwrap()
}

fn job(units: u64, seed: u64) -> Job {
    let mut j = Job::new(units, 64);
    j.seed = seed;
    j
}

#[test]
fn il_coordinatore_si_carica_dopo_i_microkernel_gpu() {
    let ms = [FUSION, GPU_EXTERNAL_B, GPU_EXTERNAL, GPU_GENERIC, MEMORY_MANIFEST, CPU_MANIFEST];
    let p = resource::plan(Target { arch: Some(Arch::X86_64), ram_free: 1 << 20 }, &ms).unwrap();
    let order = p.active.as_slice();
    let at = |n: &str| order.iter().position(|&x| x == n).unwrap();
    assert!(at("gpu-fusion") > at("gpu-generic"));
    assert!(at("gpu-external") > at("gpu-generic") && at("gpu-external-b") > at("gpu-generic"));
    // Sul GBA niente fusione: un solo dispositivo grafico.
    let p = resource::plan(Target { arch: Some(Arch::Gba), ram_free: 1 << 20 }, &ms).unwrap();
    assert!(p.skipped.contains("gpu-fusion"));
}

#[test]
fn tre_gpu_e_cpu_battono_la_gpu_piu_veloce() {
    let mut m = Machine::new();
    let mut alone = m.coordinator(Grant { devices: 0b0001, power_cap_mw: u32::MAX });
    let a = run(&mut alone, &mut m, job(1_000_000, 3));

    let mut m = Machine::new();
    let mut c = m.coordinator(Grant::all(u32::MAX));
    let r = run(&mut c, &mut m, job(1_000_000, 3));
    assert_eq!(r.sum, range_sum(3, 0, 1_000_000));
    assert_eq!(r.devices_used(), 4);
    assert!(r.makespan_ns * 100 < a.makespan_ns * 62, "{} contro {}", r.makespan_ns, a.makespan_ns);
    // Ogni GPU ha eseguito i suoi comandi sulla propria coda e fence.
    for g in [&m.fast.gpu, &m.mid.gpu, &m.igpu.gpu] {
        let s = g.stats();
        assert!(s.completed >= 2 && s.rejected == 0, "{s:?}");
    }
}

#[test]
fn lavoro_piccolo_su_una_sola_gpu() {
    let mut m = Machine::new();
    let mut c = m.coordinator(Grant::all(u32::MAX));
    let before = m.mid.gpu.stats().accepted;
    let r = run(&mut c, &mut m, job(300, 1));
    assert_eq!((r.devices_used(), r.units[0]), (1, 300));
    assert_eq!(m.mid.gpu.stats().accepted, before); // la media non ha ricevuto nulla
}

#[test]
fn il_monolite_ferma_una_gpu_e_il_lavoro_non_si_perde() {
    let mut m = Machine::new();
    let mut c = m.coordinator(Grant::all(u32::MAX));
    m.mid.halt_at = c.now_ns() + 4_000_000;
    let r = run(&mut c, &mut m, job(1_000_000, 11));
    assert_eq!(r.sum, range_sum(11, 0, 1_000_000));
    assert_eq!(r.units.iter().sum::<u64>(), 1_000_000);
    assert!(r.faults >= 1);
    assert_eq!(m.mid.gpu.status(), Status::Stopped);
    assert_eq!(c.state(1), Some(DevState::Down));
    // Dopo il guasto: un solo dispositivo per i lavori grandi.
    let r2 = run(&mut c, &mut m, job(1_000_000, 12));
    assert_eq!(r2.devices_used(), 1);
    assert_eq!(r2.sum, range_sum(12, 0, 1_000_000));
}
