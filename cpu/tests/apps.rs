//! I core delle app scelti dalla federazione, attraverso il vero canale `mk`.

use haiku_cpu::apps::{AppCores, Cores};
use haiku_cpu::fed::Federation;
use haiku_cpu::ident::Class;
use haiku_cpu::pkg::CpuMk;
use haiku_cpu::topo::{Cpu, Loc, Topology};
use haiku_mk::chan::Chan;

type Link = Chan<CpuMk, 32, 2>;

fn setup(t: &Topology) -> (Federation, Vec<Link>, AppCores) {
    let (p, n) = t.packages();
    let mut l: Vec<Link> = p[..n].iter().map(|&p| Chan::new(CpuMk::new(t, p))).collect();
    let mut f = Federation::new();
    f.join(&mut l);
    (f, l, AppCores::new())
}

fn cpu(id: u16, package: u16, core: u16, thread: u8, class: Class, capacity: u16) -> Cpu {
    Cpu { id, hwid: id as u64, loc: Loc { package, die: 0, cluster: package, core, thread }, class, capacity, node: package as u8, isa_fp: 1 }
}

/// `pkgs` processori da due core con due thread.
fn smt(pkgs: u16) -> Topology {
    let mut t = Topology::new();
    for i in 0..pkgs * 4 {
        t.add(cpu(i, i / 4, i / 2, (i % 2) as u8, Class::Uniform, 1024));
    }
    t
}

#[test]
fn core_interi_prima_dei_fratelli_smt() {
    let (mut f, mut l, mut a) = setup(&smt(2));
    let c = a.resize(&mut f, &mut l, 1, 4).unwrap();
    let mut phys: Vec<usize> = c.iter().map(|(_, c)| c / 2).collect();
    phys.sort();
    assert_eq!(phys, [0, 1, 2, 3], "{c:?}");
}

#[test]
fn stringere_e_riallargare_tiene_i_thread_al_loro_posto() {
    let (mut f, mut l, mut a) = setup(&smt(2));
    let wide = a.resize(&mut f, &mut l, 1, 4).unwrap();
    let narrow = a.resize(&mut f, &mut l, 1, 1).unwrap();
    assert_eq!((narrow.cpu[0], narrow.len()), (wide.cpu[0], 1));
    // Intanto un'altra app prende i core liberati: nessun core in comune.
    let other = a.resize(&mut f, &mut l, 2, 4).unwrap();
    let again = a.resize(&mut f, &mut l, 1, 4).unwrap();
    assert_eq!(again.cpu[0], wide.cpu[0]);
    assert_eq!((again.len(), other.len()), (4, 4));
    assert_eq!(again.mask() & other.mask(), 0);
    // Macchina piena: la terza app non riceve core già usati.
    assert!(a.resize(&mut f, &mut l, 3, 2).unwrap().is_empty());
    // Un thread finito libera solo il suo core.
    let c = again.cpu[1].unwrap();
    a.finished(&mut f, &mut l, 1, c);
    assert_eq!(a.resize(&mut f, &mut l, 3, 2).unwrap().mask(), 1 << c);
    for app in 1..=3 {
        a.resize(&mut f, &mut l, app, 0);
    }
    assert_eq!(f.summary().tasks, 0);
    assert_eq!(a.resize(&mut f, &mut l, 200, 1), None);
}

#[test]
fn ibrida_prima_i_core_grandi_poi_i_piccoli() {
    let mut t = Topology::new();
    for i in 0..4u16 {
        t.add(cpu(i, 0, i, 0, Class::Efficiency, 512));
    }
    for i in 4..6u16 {
        t.add(cpu(i, 0, i, 0, Class::Performance, 1024));
    }
    let (mut f, mut l, mut a) = setup(&t);
    assert_eq!(a.resize(&mut f, &mut l, 1, 2).unwrap().mask(), 0b11_0000);
    let c = a.resize(&mut f, &mut l, 1, 6).unwrap();
    assert_eq!((c.len(), c.mask()), (6, 0b11_1111));
}

#[test]
fn core_riservati_e_maschera() {
    let (mut f, mut l, mut a) = setup(&smt(1));
    f.offline(&mut l, 0, 0);
    assert_eq!(a.resize(&mut f, &mut l, 1, 8).unwrap().mask(), 0b1110);
    let mut s = String::new();
    a.report(&f, 1, &mut |x| s.push_str(x));
    assert!(s.starts_with("[cpu] app 1: core ") && s.ends_with(", processori 1\n"), "{s}");
    assert_eq!(Cores::from_mask(0b1010).cpu[..3], [Some(1), Some(3), None]);
}
