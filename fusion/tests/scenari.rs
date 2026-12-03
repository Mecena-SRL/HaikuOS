//! Scenari del coordinatore con tre GPU simulate e la CPU (simdev::machine):
//! id 0 discreta veloce, 1 discreta media, 2 integrata, 3 CPU.

use haiku_fusion::simdev::{machine, SimDevice, CPU, MID};
use haiku_fusion::*;
use haiku_mk::{Arch, Error as MkError, Microkernel, Status, Target};

fn backends(devs: &mut [SimDevice]) -> Vec<&mut dyn Backend> {
    devs.iter_mut().map(|d| d as &mut dyn Backend).collect()
}

fn coordinator(devs: &mut [SimDevice], grant: Grant) -> Coordinator {
    let mut c = Coordinator::new();
    for (i, d) in devs.iter().enumerate() {
        c.attach(i, d.spec).unwrap();
    }
    c.set_grant(grant);
    assert_eq!(c.probe(&mut backends(devs)), devs.len());
    c
}

fn run(c: &mut Coordinator, devs: &mut [SimDevice], job: Job) -> Result<Report, FusionError> {
    c.submit(job).unwrap();
    c.run_next(&mut backends(devs)).unwrap()
}

fn big() -> Job {
    let mut j = Job::new(1_000_000, 64);
    j.seed = 42;
    j
}

/// Tempo della discreta veloce da sola sullo stesso lavoro.
fn fastest_alone(job: Job) -> u64 {
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant { devices: 0b0001, power_cap_mw: u32::MAX });
    let r = run(&mut c, &mut devs, job).unwrap();
    assert_eq!(r.devices_used(), 1);
    r.makespan_ns
}

#[test]
fn lavoro_grande_scende_sotto_la_gpu_piu_veloce() {
    let alone = fastest_alone(big());
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    let r = run(&mut c, &mut devs, big()).unwrap();
    assert_eq!(r.sum, range_sum(42, 0, 1_000_000));
    assert_eq!(r.units.iter().sum::<u64>(), 1_000_000);
    assert_eq!(r.devices_used(), 4);
    assert_eq!(r.faults, 0);
    // 1/20 + 1/40 + 1/130 + 1/400 unità per ns: circa 0,59 del tempo della veloce da sola.
    assert!(r.makespan_ns * 100 < alone * 62, "fusione {} ns, veloce da sola {} ns", r.makespan_ns, alone);
    // Nessuno aspetta il più lento: la veloce fa circa il doppio della media.
    let ratio = r.units[0] * 100 / r.units[1];
    assert!((170..=230).contains(&ratio), "rapporto {ratio}");
    // La stima del piano è vicina al tempo simulato (entro il 5%).
    assert!(r.makespan_ns.abs_diff(r.plan.est_ns) * 100 < r.plan.est_ns * 5, "{} contro {}", r.makespan_ns, r.plan.est_ns);
}

#[test]
fn lavoro_con_molti_trasferimenti_cambia_la_gerarchia() {
    let mut job = big();
    job.bytes_per_unit = 4096; // un blocco da 4 KiB per unità: il PCIe pesa
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    let lv = c.levels_for(&job);
    assert_eq!(lv[2], Some(Level::Performance)); // integrata: niente copia
    assert_eq!(lv[1], Some(Level::Support)); // media su PCIe x8: aspetta il bus
    let compute = c.levels_for(&big());
    assert_eq!((compute[0], compute[2], compute[3]), (Some(Level::Performance), Some(Level::Efficiency), Some(Level::Support)));
    let alone = fastest_alone(job);
    let r = run(&mut c, &mut devs, job).unwrap();
    assert_eq!(r.sum, range_sum(42, 0, 1_000_000));
    assert!(r.makespan_ns < alone);
    // La integrata ora fa più della discreta veloce.
    assert!(r.units[2] > r.units[0], "{:?}", r.units);
}

#[test]
fn lavori_piccoli_un_solo_dispositivo() {
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    for units in [1u64, 50, 300, 1_000] {
        let mut j = Job::new(units, 64);
        j.seed = units;
        let r = run(&mut c, &mut devs, j).unwrap();
        assert_eq!(r.devices_used(), 1, "{units} unità: {:?}", r.units);
        assert_eq!(r.sum, range_sum(units, 0, units));
    }
}

#[test]
fn dispositivo_che_sparisce_non_perde_lavoro() {
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    devs[1].vanish_at = c.now_ns() + 3_000_000; // la media sparisce dopo 3 ms
    let r = run(&mut c, &mut devs, big()).unwrap();
    assert_eq!(r.sum, range_sum(42, 0, 1_000_000));
    assert_eq!(r.units.iter().sum::<u64>(), 1_000_000);
    assert_eq!(r.faults, 1);
    assert_eq!(c.state(1), Some(DevState::Down));
    assert!(r.units[1] > 0); // le parti finite prima del guasto valgono
    // Ritorno sicuro: la strategia divisa è scartata, il prossimo lavoro grande va su uno solo.
    assert_eq!(c.tuned(1), Strategy::Single);
    let mut j = big();
    j.seed = 7;
    let r2 = run(&mut c, &mut devs, j).unwrap();
    assert_eq!((r2.devices_used(), r2.units[0]), (1, 1_000_000));
    assert_eq!(r2.sum, range_sum(7, 0, 1_000_000));
}

#[test]
fn dispositivo_che_sbaglia_non_perde_lavoro() {
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    devs[2].fail_at = c.now_ns() + 2_000_000;
    let r = run(&mut c, &mut devs, big()).unwrap();
    assert_eq!(r.sum, range_sum(42, 0, 1_000_000));
    assert_eq!((r.faults, c.state(2)), (1, Some(DevState::Down)));
}

#[test]
fn dispositivo_bloccato_scade_e_le_risposte_tardive_si_ignorano() {
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    devs[0].hang_at = c.now_ns() + 1_000_000; // la più veloce si blocca dopo 1 ms
    let r = run(&mut c, &mut devs, big()).unwrap();
    assert_eq!(r.sum, range_sum(42, 0, 1_000_000));
    assert_eq!(r.faults, 1);
    // Gli altri hanno rifatto anche le parti della veloce: in tutto più unità eseguite che contate.
    let executed: u64 = devs.iter().map(|d| d.units_run).sum();
    assert!(executed > 1_000_000);
    // Le risposte tardive della bloccata arrivano dopo: il lavoro seguente non le conta.
    let mut j = big();
    j.seed = 9;
    let r2 = run(&mut c, &mut devs, j).unwrap();
    assert_eq!(r2.sum, range_sum(9, 0, 1_000_000));
    assert_eq!(r2.units[0], 0);
}

#[test]
fn tutti_guasti_errore_con_lavoro_fatto() {
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    let t = c.now_ns() + 1_000_000;
    for d in devs.iter_mut() {
        d.vanish_at = t;
    }
    match run(&mut c, &mut devs, big()) {
        Err(FusionError::AllDown { done }) => assert!(done < 1_000_000),
        other => panic!("{other:?}"),
    }
    // Una nuova sonda non trova nessuno: niente piano.
    assert_eq!(c.probe(&mut backends(&mut devs)), 0);
    assert_eq!(run(&mut c, &mut devs, big()), Err(FusionError::Plan(PlanError::NoDevice)));
}

#[test]
fn furto_di_lavoro_corregge_una_misura_sbagliata() {
    let run_with = |steal: bool| {
        let mut devs = machine();
        // La media dichiara la velocità piena ma va a un terzo (limite termico).
        devs[1].slow_pct = 300;
        let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
        c.steal = steal;
        let r = run(&mut c, &mut devs, big()).unwrap();
        assert_eq!(r.sum, range_sum(42, 0, 1_000_000));
        (r, c.correction(1).unwrap())
    };
    let (with, corr) = run_with(true);
    let (without, _) = run_with(false);
    assert!(with.steals > 0);
    assert_eq!(without.steals, 0);
    assert!(with.makespan_ns * 100 < without.makespan_ns * 85, "{} contro {}", with.makespan_ns, without.makespan_ns);
    // Il modello ha imparato che la media è più lenta della sonda.
    assert!(corr > 1300, "correzione {corr}");
}

#[test]
fn la_correzione_appresa_entra_nel_piano_successivo() {
    let mut devs = machine();
    devs[1].reported = haiku_fusion::Measure { ps_per_unit: MID.ps_per_unit / 2, ..MID }; // sonda ottimista
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    let before = c.plan_for(&big(), Strategy::All).unwrap().share[1];
    for s in 0..3 {
        let mut j = big();
        j.seed = s;
        run(&mut c, &mut devs, j).unwrap();
    }
    let after = c.plan_for(&big(), Strategy::All).unwrap().share[1];
    assert!(after * 100 < before * 80, "parte della media: {before} → {after}");
}

#[test]
fn il_monolite_decide_solo_permessi_e_potenza() {
    let mut devs = machine();
    // Senza la discreta veloce.
    let mut c = coordinator(&mut devs, Grant { devices: 0b1110, power_cap_mw: u32::MAX });
    let r = run(&mut c, &mut devs, big()).unwrap();
    assert_eq!(r.units[0], 0);
    assert_eq!(devs[0].units_run, 0);
    // Tetto di 400 W: escono CPU e discreta media (le meno efficienti), restano 350 + 30 W.
    c.set_grant(Grant::all(400_000));
    let r = run(&mut c, &mut devs, big()).unwrap();
    assert_eq!((r.units[1], r.units[3]), (0, 0));
    assert!(r.units[0] > 0 && r.units[2] > 0);
    // Nessun permesso: nessun piano.
    c.set_grant(Grant::NONE);
    assert_eq!(run(&mut c, &mut devs, big()), Err(FusionError::Plan(PlanError::NoDevice)));
}

#[test]
fn intento_risparmio_consuma_meno() {
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    let fast = run(&mut c, &mut devs, big()).unwrap();
    let mut j = big();
    j.intent = Intent::Saver;
    let saver = run(&mut c, &mut devs, j).unwrap();
    assert_eq!((saver.devices_used(), saver.units[2]), (1, 1_000_000));
    assert!(saver.energy_uj * 2 < fast.energy_uj, "{} contro {} µJ", saver.energy_uj, fast.energy_uj);
    assert!(saver.makespan_ns > fast.makespan_ns);
    j.intent = Intent::Balanced;
    let bal = run(&mut c, &mut devs, j).unwrap();
    assert_eq!(bal.units[3], 0); // la CPU (supporto) resta ai programmi
}

#[test]
fn contratto_microkernel() {
    // Il coordinatore si attiva dopo i microkernel GPU (dipendenza dichiarata).
    let gpu = haiku_mk::Manifest {
        name: "gpu-generic",
        kind: haiku_mk::Kind::Gpu,
        archs: &[Arch::X86_64],
        required: true,
        bytes: 4096,
        queue_depth: 8,
        deps: &[],
    };
    let p = haiku_mk::plan(Target { arch: Some(Arch::X86_64), ram_free: 1 << 20 }, &[FUSION, gpu.clone()]).unwrap();
    assert_eq!(p.active.as_slice(), &["gpu-generic", "gpu-fusion"]);
    // Su GBA il coordinatore (opzionale) si salta.
    let p = haiku_mk::plan(Target { arch: Some(Arch::Gba), ram_free: 1 << 20 }, &[FUSION]).unwrap();
    assert_eq!(p.skipped.as_slice(), &["gpu-fusion"]);

    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    assert_eq!(c.manifest().name, "gpu-fusion");
    for _ in 0..8 {
        c.submit(Job::new(10, 64)).unwrap();
    }
    assert_eq!(c.submit(Job::new(10, 64)), Err(MkError::Full));
    c.stop();
    assert_eq!(c.status(), Status::Stopped);
    assert_eq!(c.submit(Job::new(10, 64)), Err(MkError::Stopped));
    assert!(c.run_next(&mut backends(&mut devs)).is_none());
    let s = c.stats();
    assert_eq!((s.accepted, s.rejected, s.completed), (8, 2, 8));
}

#[test]
fn sonda_riammette_un_dispositivo_guarito() {
    let mut devs = machine();
    let mut c = coordinator(&mut devs, Grant::all(u32::MAX));
    devs[3].fail_at = 0;
    devs[3].reported = CPU;
    let r = run(&mut c, &mut devs, big()).unwrap();
    assert_eq!(c.state(3), Some(DevState::Down));
    assert_eq!(r.sum, range_sum(42, 0, 1_000_000));
    devs[3].fail_at = u64::MAX;
    assert_eq!(c.probe(&mut backends(&mut devs)), 4);
    assert_eq!(c.tuned(2), Strategy::All);
    let r = run(&mut c, &mut devs, big()).unwrap();
    assert_eq!((r.devices_used(), r.faults), (4, 0));
}
