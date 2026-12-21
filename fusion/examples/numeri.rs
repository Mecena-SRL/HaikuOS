//! Numeri della simulazione per docs/fusion-gpu.md: `cargo run --example numeri`.
//! Tutti i valori sono del modello (simdev), **da verificare** su hardware vero.

use haiku_fusion::simdev::{machine, SimDevice};
use haiku_fusion::*;

fn backends(devs: &mut [SimDevice]) -> Vec<&mut dyn Backend> {
    devs.iter_mut().map(|d| d as &mut dyn Backend).collect()
}

fn run(grant: Grant, job: Job, tweak: impl Fn(&mut [SimDevice], u64), steal: bool) -> Report {
    let mut devs = machine();
    let mut c = Coordinator::new();
    for (i, d) in devs.iter().enumerate() {
        c.attach(i, d.spec).unwrap();
    }
    c.set_grant(grant);
    c.probe(&mut backends(&mut devs));
    c.steal = steal;
    tweak(&mut devs, c.now_ns());
    c.submit(job).unwrap();
    let r = c.run_next(&mut backends(&mut devs)).unwrap().unwrap();
    assert_eq!(r.sum, range_sum(job.seed, 0, job.units));
    r
}

fn ms(ns: u64) -> String {
    format!("{}.{:03}", ns / 1_000_000, ns / 1000 % 1000)
}

fn main() {
    let all = Grant::all(u32::MAX);
    let only_fast = Grant { devices: 1, power_cap_mw: u32::MAX };
    let none = |_: &mut [SimDevice], _: u64| {};

    println!("| Lavoro | Veloce da sola (ms) | Fusione (ms) | Rapporto | Unità per dispositivo (veloce/media/integrata/CPU) | Energia fusione (mJ) |");
    println!("|---|---|---|---|---|---|");
    for (name, units, bpu) in [
        ("calcolo, 10⁶ unità × 64 B", 1_000_000u64, 64u32),
        ("calcolo, 10⁵ unità × 64 B", 100_000, 64),
        ("trasferimenti, 10⁶ unità × 4 KiB", 1_000_000, 4096),
    ] {
        let job = Job::new(units, bpu);
        let a = run(only_fast, job, none, true);
        let f = run(all, job, none, true);
        println!(
            "| {name} | {} | {} | {}% | {}/{}/{}/{} | {} |",
            ms(a.makespan_ns),
            ms(f.makespan_ns),
            f.makespan_ns * 100 / a.makespan_ns,
            f.units[0],
            f.units[1],
            f.units[2],
            f.units[3],
            f.energy_uj / 1000
        );
    }

    println!();
    println!("Soglia di divisione (calcolo, 64 B per unità):");
    let mut last = 0;
    for units in (500..=60_000).step_by(100) {
        let r = run(all, Job::new(units, 64), none, true);
        if r.devices_used() != last {
            println!("- da {units} unità: {} dispositivi, {} µs", r.devices_used(), r.makespan_ns / 1000);
            last = r.devices_used();
        }
    }

    let big = Job::new(1_000_000, 64);
    println!();
    let slow = |d: &mut [SimDevice], _: u64| d[1].slow_pct = 300;
    let w = run(all, big, slow, true);
    let wo = run(all, big, slow, false);
    println!("Media a un terzo della velocità misurata: con furto {} ms ({} furti), senza {} ms", ms(w.makespan_ns), w.steals, ms(wo.makespan_ns));

    let gone = |d: &mut [SimDevice], t: u64| d[1].vanish_at = t + 3_000_000;
    let g = run(all, big, gone, true);
    println!("Media sparita dopo 3 ms: {} ms, {} guasto, somma corretta", ms(g.makespan_ns), g.faults);
    let hang = |d: &mut [SimDevice], t: u64| d[0].hang_at = t + 1_000_000;
    let h = run(all, big, hang, true);
    println!("Veloce bloccata dopo 1 ms: {} ms (timeout compreso), {} guasto, somma corretta", ms(h.makespan_ns), h.faults);

    let mut saver = big;
    saver.intent = Intent::Saver;
    let f = run(all, big, none, true);
    let s = run(all, saver, none, true);
    println!("Energia: veloce {} mJ in {} ms; risparmio (integrata) {} mJ in {} ms", f.energy_uj / 1000, ms(f.makespan_ns), s.energy_uj / 1000, ms(s.makespan_ns));
    let p = run(Grant::all(400_000), big, none, true);
    println!("Tetto 400 W: {} ms, unità {:?}", ms(p.makespan_ns), &p.units[..4]);
}
