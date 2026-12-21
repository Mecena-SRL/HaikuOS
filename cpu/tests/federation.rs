//! Due (o più) processori uniti: un microkernel CPU per pacchetto dietro il canale `mk`, la
//! federazione nel monolite. Le chiamate passano davvero dalle code del canale (`Chan`), con
//! buffer, supervisore e guasti, come la rete e i dischi.

use haiku_cpu::fed::{FedError, Federation};
use haiku_cpu::ident::Class;
use haiku_cpu::pkg::{CpuMk, Task, Work, ANY_NODE};
use haiku_cpu::topo::{Cpu, Loc, Topology};
use haiku_mk::chan::Chan;

type Link = Chan<CpuMk, 32, 2>;

/// `pkgs` pacchetti da `cores` core con `smt` thread; il pacchetto `p` è il nodo NUMA `p`.
fn machine(pkgs: u16, cores: u16, smt: u8, isa: &[u32]) -> Topology {
    let mut t = Topology::new();
    let mut id = 0;
    for p in 0..pkgs {
        for c in 0..cores {
            for th in 0..smt {
                let core = p * cores + c;
                t.add(Cpu { id, hwid: id as u64, loc: Loc { package: p, die: 0, cluster: p * 16 + c / 4, core, thread: th }, class: Class::Uniform, capacity: 1024, node: p as u8, isa_fp: isa[p as usize % isa.len()] });
                id += 1;
            }
        }
    }
    t
}

fn links(t: &Topology) -> Vec<Link> {
    let (p, n) = t.packages();
    p[..n].iter().map(|&p| Chan::new(CpuMk::new(t, p))).collect()
}

fn task(id: u32, work: Work, load: u16) -> Task {
    Task { id, work, group: 0, load, need: 0, node: ANY_NODE }
}

#[test]
fn saluto_e_risorse_unite() {
    let t = machine(2, 4, 2, &[0xAAAA]);
    let mut l = links(&t);
    let mut f = Federation::new();
    assert_eq!(f.join(&mut l), 2);
    let s = f.summary();
    // Due socket da 4 core e 8 thread: il monolite vede una CPU sola da 16 thread.
    assert_eq!((s.packages, s.alive, s.logical, s.physical), (2, 2, 16, 8));
    assert_eq!(s.common_isa, 0xAAAA);
    assert_eq!(f.hello(1).unwrap().node, 1);
    assert_eq!(f.usage(), 0);
}

#[test]
fn carico_alto_si_distribuisce_leggero_si_raccoglie() {
    let t = machine(2, 4, 1, &[1]);
    let mut l = links(&t);
    let mut f = Federation::new();
    f.join(&mut l);
    // Carico leggero: tre lavori piccoli restano sullo stesso pacchetto (l'altro può dormire).
    for i in 0..3 {
        f.place(&mut l, task(i, Work::Background, 100)).unwrap();
    }
    let on0 = (0..3).filter(|&i| f.where_is(i).unwrap().0 == 0).count();
    assert!(on0 == 3 || on0 == 0, "raccolti: {on0}");
    assert_eq!(f.tick(&mut l), 1, "il pacchetto vuoto va a riposo profondo");
    // Carico alto: otto lavori pesanti si dividono tra i due pacchetti.
    for i in 10..18 {
        f.place(&mut l, task(i, Work::Heavy, 800)).unwrap();
    }
    let per = |p: u8| (10..18).filter(|&i| f.where_is(i).unwrap().0 == p).count();
    assert!(per(0) >= 3 && per(1) >= 3, "{} {}", per(0), per(1));
    assert_eq!(f.summary().asleep, 0, "il pacchetto a riposo si è svegliato");
    // Pieno: il lavoro in più non entra (il monolite lo tiene in coda).
    assert_eq!(f.place(&mut l, task(99, Work::Heavy, 900)), Err(FedError::Busy));
    assert_eq!(f.usage(), 7, "8×0,8 + 3×0,1 core = 6,7 → 7 thread");
    assert_eq!(f.place(&mut l, task(10, Work::Heavy, 10)), Err(FedError::Dup));
}

#[test]
fn memoria_vicina_e_gruppi_insieme() {
    let t = machine(2, 4, 1, &[1]);
    let mut l = links(&t);
    let mut f = Federation::new();
    f.join(&mut l);
    f.set_distance(0, 1, 32);
    f.set_distance(1, 0, 32);
    // Riempie un po' entrambi, così non si è in modalità "raccogli".
    for i in 0..4 {
        f.place(&mut l, task(i, Work::Heavy, 500)).unwrap();
    }
    // Un lavoro con la memoria sul nodo 1 va sul pacchetto 1.
    let mut m = task(50, Work::Interactive, 200);
    m.node = 1;
    assert_eq!(f.place(&mut l, m).unwrap().0, 1);
    // I lavori dello stesso gruppo stanno sullo stesso pacchetto.
    let mut g = task(60, Work::Interactive, 150);
    g.group = 7;
    let first = f.place(&mut l, g).unwrap().0;
    for i in 61..64 {
        let mut x = task(i, Work::Interactive, 150);
        x.group = 7;
        assert_eq!(f.place(&mut l, x).unwrap().0, first);
    }
}

#[test]
fn istruzioni_diverse_tra_i_socket() {
    // Il pacchetto 1 ha AVX-512, il pacchetto 0 no (impronte diverse).
    let t = machine(2, 2, 1, &[0x1111, 0x2222]);
    let mut l = links(&t);
    let mut f = Federation::new();
    f.join(&mut l);
    assert_eq!(f.summary().common_isa, 0);
    let mut a = task(1, Work::Heavy, 300);
    a.need = 0x2222;
    assert_eq!(f.place(&mut l, a).unwrap().0, 1);
    a.id = 2;
    a.need = 0x9999;
    assert_eq!(f.place(&mut l, a), Err(FedError::NoIsa));
}

#[test]
fn bilanciamento_senza_ping_pong() {
    let t = machine(2, 4, 1, &[1]);
    let mut l = links(&t);
    let mut f = Federation::new();
    f.join(&mut l);
    // Otto lavori pesanti, quattro per socket; poi finiscono quelli del socket 1: squilibrio.
    for i in 0..8 {
        f.place(&mut l, task(i, Work::Heavy, 500)).unwrap();
    }
    for i in 0..8 {
        if f.where_is(i).unwrap().0 == 1 {
            f.end(&mut l, i).unwrap();
        }
    }
    assert!(f.pct(0) >= 50 && f.pct(1) == 0);
    // Il primo giro non sposta (serve uno squilibrio per due giri di fila), il secondo sì.
    assert!(!f.balance(&mut l));
    assert!(f.balance(&mut l));
    for _ in 0..10 {
        f.balance(&mut l);
    }
    assert!(f.pct(0).abs_diff(f.pct(1)) < 25, "{} {}", f.pct(0), f.pct(1));
    // A equilibrio raggiunto non si sposta più nulla.
    let m = f.migrations;
    for _ in 0..6 {
        f.balance(&mut l);
    }
    assert!(f.migrations - m <= 1);
}

#[test]
fn socket_guasto_i_lavori_ripartono() {
    let t = machine(2, 4, 1, &[1]);
    let mut l = links(&t);
    let mut f = Federation::new();
    f.join(&mut l);
    for i in 0..6 {
        f.place(&mut l, task(i, Work::Heavy, 400)).unwrap();
    }
    let on1: Vec<u32> = (0..6).filter(|&i| f.where_is(i).unwrap().0 == 1).collect();
    assert!(!on1.is_empty());
    // Il pacchetto 1 si guasta (o si spegne per calore): risponde DEAD.
    l[1].dev.fail();
    let moved = f.check(&mut l);
    assert_eq!(moved as usize, on1.len());
    assert!(!f.alive(1));
    for i in 0..6 {
        assert_eq!(f.where_is(i).unwrap().0, 0, "lavoro {i}");
    }
    assert_eq!(f.summary().alive, 1);
    // Nuovi lavori vanno solo sul pacchetto vivo.
    assert_eq!(f.place(&mut l, task(20, Work::System, 50)).unwrap().0, 0);
}

#[test]
fn canale_rotto_supervisore_poi_stop() {
    let t = machine(2, 2, 1, &[1]);
    let mut l = links(&t);
    let mut f = Federation::new();
    f.join(&mut l);
    for i in 0..3 {
        f.place(&mut l, task(i, Work::Heavy, 300)).unwrap();
    }
    // Un messaggio che rompe il protocollo (lavoro con carico 0) è un errore, non un guasto.
    assert_eq!(l[0].call(haiku_cpu::pkg::PLACE, 0, &[0u8; 14], &mut [0u8; 32]), Err(haiku_cpu::pkg::BAD));
    assert!(l[0].fault.is_none());
    // Un codice riservato del canale viene rifiutato dal canale stesso.
    assert!(l[0].call(0xF0, 0, &[], &mut []).is_err());
    assert_eq!(f.check(&mut l), 0);
    assert_eq!(f.summary().alive, 2);
}

#[test]
fn core_spento_i_lavori_si_spostano() {
    // Un pacchetto da 2 core: spegnendone uno, il suo lavoro va sull'altro core; se non c'è posto,
    // esce dal pacchetto (EVICT) e la federazione lo mette sull'altro socket.
    let t = machine(2, 2, 1, &[1]);
    let mut l = links(&t);
    let mut f = Federation::new();
    f.join(&mut l);
    for i in 0..3 {
        f.place(&mut l, task(i, Work::Heavy, 700)).unwrap();
    }
    // Pacchetto 0: due core pieni (lavori 0 e 2); pacchetto 1: un core libero.
    let (p, cpu) = f.where_is(0).unwrap();
    assert_eq!(f.where_is(2).unwrap().0, p);
    let moved = f.offline(&mut l, p as usize, cpu);
    assert_eq!(moved, 1);
    let (np, ncpu) = f.where_is(0).unwrap();
    assert!(np != p && ncpu != cpu);
    // Un socket solo da 2 core pieni: spento un core, il lavoro aspetta (non sparisce) e torna
    // appena si libera posto.
    let t = machine(1, 2, 1, &[1]);
    let mut l = links(&t);
    let mut f = Federation::new();
    f.join(&mut l);
    f.place(&mut l, task(0, Work::Heavy, 700)).unwrap();
    f.place(&mut l, task(1, Work::Heavy, 700)).unwrap();
    let (p, cpu) = f.where_is(0).unwrap();
    assert_eq!(f.offline(&mut l, p as usize, cpu), 0);
    assert_eq!((f.waiting(), f.where_is(0)), (1, None));
    f.end(&mut l, 1).unwrap();
    assert_eq!(f.check(&mut l), 1);
    assert_eq!(f.waiting(), 0);
    assert!(f.where_is(0).is_some_and(|w| w.1 != cpu));
}

#[test]
fn smt_e_classi_nel_pacchetto() {
    // Pacchetto ibrido: 2 core veloci con SMT (4 thread) e 4 core di efficienza.
    let mut t = Topology::new();
    let mut id = 0;
    for c in 0..2u16 {
        for th in 0..2 {
            t.add(Cpu { id, hwid: id as u64, loc: Loc { package: 0, die: 0, cluster: 0, core: c, thread: th }, class: Class::Performance, capacity: 1024, node: 0, isa_fp: 1 });
            id += 1;
        }
    }
    for c in 2..6u16 {
        t.add(Cpu { id, hwid: id as u64, loc: Loc { package: 0, die: 0, cluster: 1, core: c, thread: 0 }, class: Class::Efficiency, capacity: 512, node: 0, isa_fp: 1 });
        id += 1;
    }
    let mut m = CpuMk::new(&t, 0);
    let h = m.hello();
    assert_eq!((h.logical, h.physical, h.perf, h.eff), (8, 6, 2, 4));
    // Due lavori pesanti: due core veloci diversi (non fratelli SMT).
    let a = m.place(task(1, Work::Heavy, 500)).unwrap();
    let b = m.place(task(2, Work::Heavy, 500)).unwrap();
    assert!(a < 4 && b < 4 && a / 2 != b / 2, "{a} {b}");
    // Sottofondo e sistema: sui core di efficienza.
    assert!(m.place(task(3, Work::Background, 100)).unwrap() >= 4);
    assert!(m.place(task(4, Work::System, 100)).unwrap() >= 4);
    // A carico basso il governatore parcheggia i core vuoti e abbassa il clock.
    for _ in 0..8 {
        m.tick();
    }
    assert!(m.load().parked >= 1);
    let (lvl, parked) = m.core_state(a).unwrap();
    assert!(lvl >= 1 && !parked, "il core occupato resta acceso");
}

#[test]
fn quattro_socket() {
    let t = machine(4, 2, 2, &[5]);
    let mut l = links(&t);
    let mut f = Federation::new();
    assert_eq!(f.join(&mut l), 4);
    assert_eq!(f.summary().logical, 16);
    for i in 0..8 {
        f.place(&mut l, task(i, Work::Heavy, 900)).unwrap();
    }
    for p in 0..4u8 {
        assert_eq!((0..8).filter(|&i| f.where_is(i).unwrap().0 == p).count(), 2);
    }
}
