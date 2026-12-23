//! L'organizzatore su core simulati: thread che avanzano di uno a ogni ms, si fermano un ms dopo la
//! richiesta e riprendono altrove dal punto in cui erano. Federazione e canale `mk` sono quelli veri.

use haiku_cpu::apps::AppCores;
use haiku_cpu::fed::{Federation, Link as _};
use haiku_cpu::ident::Class;
use haiku_cpu::pkg::CpuMk;
use haiku_cpu::run::{End, Hw, Organizer, LOST_MS, RESTART_MS};
use haiku_cpu::topo::{Cpu, Loc, Topology};
use haiku_mk::chan::Chan;
use std::collections::HashMap;

type Link = Chan<CpuMk, 32, 2>;
type Id = (u8, usize);

#[derive(Default)]
struct Sim {
    on: HashMap<usize, (Id, bool)>,
    out: HashMap<usize, End>,
    work: HashMap<Id, u64>,
    /// Lavoro dopo il quale il thread finisce.
    limit: HashMap<Id, u64>,
    stuck: Option<usize>,
    /// CPU che, come il core 0 del kernel, ferma da sé il thread a ogni ms.
    slices: Option<usize>,
    /// Thread che dopo un ms di lavoro non ha altro da fare.
    lazy: Vec<Id>,
}

impl Hw for Sim {
    fn start(&mut self, app: u8, t: usize, cpu: usize) -> bool {
        if self.on.contains_key(&cpu) || self.out.contains_key(&cpu) {
            return false;
        }
        assert!(self.on.values().all(|(i, _)| *i != (app, t)), "thread {app}/{t} su due core");
        self.on.insert(cpu, ((app, t), false));
        true
    }
    fn stop(&mut self, cpu: usize) {
        if let Some(x) = self.on.get_mut(&cpu) {
            x.1 = true;
        }
    }
    fn ended(&mut self, cpu: usize) -> Option<End> {
        self.out.remove(&cpu)
    }
}

impl Sim {
    fn ms(&mut self) {
        for c in self.on.keys().copied().collect::<Vec<_>>() {
            let (id, stop) = self.on[&c];
            let w = self.work.entry(id).or_default();
            *w += 1;
            let end = if self.limit.get(&id).is_some_and(|l| *w >= *l) {
                End::Done(7)
            } else if self.lazy.contains(&id) {
                End::Idle
            } else if (stop && self.stuck != Some(c)) || self.slices == Some(c) {
                End::Paused
            } else {
                continue;
            };
            self.on.remove(&c);
            self.out.insert(c, end);
        }
    }
}

struct Pc {
    fed: Federation,
    links: Vec<Link>,
    apps: AppCores,
    org: Organizer,
    hw: Sim,
    now: u64,
    quota: HashMap<u8, usize>,
}

impl Pc {
    fn new(t: &Topology) -> Pc {
        let (p, n) = t.packages();
        let mut links: Vec<Link> = p[..n].iter().map(|&p| Chan::new(CpuMk::new(t, p))).collect();
        let mut fed = Federation::new();
        fed.join(&mut links);
        Pc { fed, links, apps: AppCores::new(), org: Organizer::new(), hw: Sim::default(), now: 0, quota: HashMap::new() }
    }
    fn run(&mut self, ms: u64) {
        for _ in 0..ms {
            self.now += 1;
            self.hw.ms();
            let q = &self.quota;
            self.org.step(&mut self.fed, &mut self.links, &mut self.apps, &mut self.hw, self.now, &mut |a, n| q.get(&a).copied().unwrap_or(n));
        }
    }
    fn launch(&mut self, app: u8, n: usize) {
        assert!(self.org.launch(app, n, self.now));
    }
    fn end(&mut self, app: u8, t: usize) {
        self.hw.limit.insert((app, t), 0);
    }
    /// Pacchetto di ogni thread su un core.
    fn pkgs(&self, per: u16) -> Vec<u16> {
        let mut v: Vec<u16> = self.hw.on.keys().map(|c| *c as u16 / per).collect();
        v.sort();
        v
    }
    fn work(&self, app: u8, t: usize) -> u64 {
        self.hw.work.get(&(app, t)).copied().unwrap_or(0)
    }
}

fn cpu(id: u16, package: u16, core: u16, thread: u8, class: Class, capacity: u16) -> Cpu {
    Cpu { id, hwid: id as u64, loc: Loc { package, die: 0, cluster: package, core, thread }, class, capacity, node: package as u8, isa_fp: 1 }
}

fn machine(pkgs: u16, cores: u16, smt: u16) -> Topology {
    let mut t = Topology::new();
    for i in 0..pkgs * cores * smt {
        t.add(cpu(i, i / (cores * smt), i / smt, (i % smt) as u8, Class::Uniform, 1024));
    }
    t
}

#[test]
fn processore_carico_un_thread_in_corso_si_sposta() {
    let mut pc = Pc::new(&machine(2, 4, 1));
    pc.launch(1, 4);
    pc.launch(2, 4);
    pc.run(5);
    assert_eq!(pc.pkgs(4), [0, 0, 0, 0, 1, 1, 1, 1]);
    // Finiscono i thread del processore 1: restano quattro sullo stesso, l'altro vuoto.
    for (id, _) in pc.hw.on.iter().filter(|(c, _)| **c >= 4).map(|(_, v)| *v).collect::<Vec<_>>() {
        pc.end(id.0, id.1);
    }
    pc.run(100);
    assert_eq!(pc.pkgs(4), [0, 0, 1, 1]);
    assert_eq!(pc.org.stats.moves, 2);
    // A equilibrio raggiunto nessuno si muove più, e tutti hanno lavorato quasi sempre.
    pc.run(1000);
    assert_eq!(pc.org.stats.moves, 2);
    let live: Vec<_> = pc.hw.on.values().map(|(id, _)| *id).collect();
    assert!(live.iter().all(|(a, t)| pc.work(*a, *t) > pc.now - 10));
}

#[test]
fn processore_guasto_i_thread_riprendono_poi_tornano() {
    let mut pc = Pc::new(&machine(2, 4, 1));
    pc.launch(1, 4);
    pc.run(20);
    assert_eq!(pc.pkgs(4), [0, 0, 1, 1]);
    pc.links[1].kill();
    pc.run(5);
    assert_eq!(pc.pkgs(4), [0, 0, 0, 0]);
    assert_eq!(pc.fed.summary().alive, 1);
    assert!((0..4).all(|t| pc.work(1, t) >= 20), "nessuno riparte da zero");
    // Il microkernel riparte da solo e il carico si divide di nuovo.
    pc.run(RESTART_MS + 100);
    assert_eq!((pc.org.stats.restarts, pc.fed.summary().alive), (1, 2));
    assert_eq!(pc.pkgs(4), [0, 0, 1, 1]);
    assert!((0..4).all(|t| pc.work(1, t) > pc.now - 10));
}

#[test]
fn pacchetto_da_due_core_niente_ping_pong() {
    // Un thread solo vale il 40% del pacchetto: spostarlo rovescerebbe lo squilibrio.
    let mut pc = Pc::new(&machine(4, 2, 1));
    pc.launch(1, 1);
    pc.run(1000);
    assert_eq!(pc.org.stats.moves, 0);
}

#[test]
fn un_solo_processore_guasto_aspettano_e_riprendono() {
    let mut pc = Pc::new(&machine(1, 4, 1));
    pc.launch(1, 3);
    pc.run(10);
    pc.links[0].kill();
    pc.run(5);
    assert_eq!((pc.org.running(), pc.org.live(1)), (0, 3));
    pc.run(RESTART_MS + 5);
    assert_eq!(pc.org.running(), 3);
    // Un guasto che si ripete: dopo tre volte resta fermo, i thread non vanno persi.
    for _ in 0..3 {
        pc.links[0].kill();
        pc.run(RESTART_MS + 10);
    }
    assert_eq!((pc.org.stats.restarts, pc.org.running(), pc.org.live(1)), (3, 0, 3));
}

#[test]
fn piu_thread_che_core_a_turni() {
    let mut pc = Pc::new(&machine(1, 2, 1));
    pc.launch(1, 4);
    pc.launch(2, 1);
    pc.run(2000);
    let w: Vec<u64> = (0..4).map(|t| pc.work(1, t)).chain([pc.work(2, 0)]).collect();
    // Tutti avanzano, i quattro della stessa app allo stesso modo, i core restano pieni.
    assert!(w[..4].iter().max().unwrap() - w[..4].iter().min().unwrap() < 200, "{w:?}");
    assert!(w.iter().all(|x| *x > 200), "{w:?}");
    assert!(w.iter().sum::<u64>() > 2 * 2000 * 85 / 100, "{w:?}");
    assert!(pc.org.stats.turns > 20);
}

#[test]
fn quota_ristretta_a_turni_e_riallargata() {
    let mut pc = Pc::new(&machine(1, 4, 1));
    pc.launch(1, 4);
    pc.run(10);
    pc.quota.insert(1, 2);
    pc.run(5);
    assert_eq!(pc.org.running(), 2);
    let before: Vec<u64> = (0..4).map(|t| pc.work(1, t)).collect();
    for _ in 0..500 {
        pc.run(1);
        assert!(pc.org.running() <= 2);
    }
    assert!((0..4).all(|t| pc.work(1, t) > before[t] + 100), "anche con due core avanzano tutti");
    pc.quota.insert(1, 0);
    pc.run(5);
    assert_eq!(pc.org.running(), 0);
    pc.quota.remove(&1);
    pc.run(5);
    assert_eq!(pc.org.running(), 4);
}

#[test]
fn core_intero_liberato_dal_fratello_smt() {
    // Quattro thread su due core da due: finiti quelli del core 1, uno passa sul core libero.
    let mut pc = Pc::new(&machine(1, 2, 2));
    pc.launch(1, 4);
    pc.run(5);
    for (id, _) in pc.hw.on.iter().filter(|(c, _)| **c >= 2).map(|(_, v)| *v).collect::<Vec<_>>() {
        pc.end(id.0, id.1);
    }
    pc.run(200);
    let mut phys: Vec<usize> = pc.hw.on.keys().map(|c| c / 2).collect();
    phys.sort();
    assert_eq!((phys, pc.org.stats.moves), (vec![0, 1], 1));
}

#[test]
fn core_grande_liberato_ci_passa_un_thread_dal_piccolo() {
    let mut t = Topology::new();
    for i in 0..2 {
        t.add(cpu(i, 0, i, 0, Class::Performance, 1024));
    }
    for i in 2..6 {
        t.add(cpu(i, 0, i, 0, Class::Efficiency, 512));
    }
    let mut pc = Pc::new(&t);
    pc.launch(1, 3);
    pc.run(5);
    let id = pc.hw.on[&0].0;
    pc.end(id.0, id.1);
    pc.run(100);
    let mut on: Vec<_> = pc.hw.on.keys().copied().collect();
    on.sort();
    assert_eq!((on, pc.org.stats.moves), (vec![0, 1], 1));
}

#[test]
fn core_che_non_restituisce_il_thread() {
    let mut pc = Pc::new(&machine(1, 2, 1));
    pc.launch(1, 1);
    pc.run(5);
    let c = pc.org.cpu(1, 0).unwrap();
    pc.hw.stuck = Some(c as usize);
    pc.quota.insert(1, 0);
    pc.run(LOST_MS + 10);
    assert_eq!(pc.org.stats.lost, 1);
    // Il core è fuori: un'altra app da due thread ne riceve uno solo alla volta, sull'altro.
    pc.launch(2, 2);
    pc.run(100);
    assert!(pc.hw.on.iter().all(|(k, (id, _))| (*k == c as usize) == (id.0 == 1)));
    // Si fa vivo: torna in uso.
    pc.hw.stuck = None;
    pc.run(10);
    assert_eq!(pc.hw.on.values().filter(|(id, _)| id.0 == 2).count(), 2);
}

#[test]
fn esiti_chiusura_e_pausa() {
    let mut pc = Pc::new(&machine(2, 2, 1));
    pc.launch(1, 2);
    assert!(!pc.org.launch(1, 1, 0), "già in carico");
    pc.run(5);
    pc.org.pause(true);
    pc.run(5);
    assert_eq!((pc.org.running(), pc.org.live(1)), (0, 2));
    pc.org.pause(false);
    pc.run(5);
    assert_eq!(pc.org.running(), 2);
    pc.end(1, 0);
    pc.run(5);
    assert_eq!(pc.org.collect(1), None);
    pc.quota.insert(1, 0);
    pc.run(5);
    pc.org.cancel(&mut pc.fed, &mut pc.links, &mut pc.apps, 1, 99);
    assert_eq!(pc.org.collect(1).unwrap()[..3], [Some(7), Some(99), None]);
    assert_eq!(pc.fed.summary().tasks, 0);
    assert_eq!(pc.org.collect(1), None);
}

#[test]
fn un_core_solo_a_turni_brevi() {
    // Il core 0 lascia il thread a ogni tick: il turno conta da quando ha avuto il core.
    let mut pc = Pc::new(&machine(1, 1, 1));
    pc.hw.slices = Some(0);
    pc.launch(1, 3);
    pc.launch(2, 1);
    pc.run(2000);
    let w: Vec<u64> = (0..3).map(|t| pc.work(1, t)).chain([pc.work(2, 0)]).collect();
    assert!(w.iter().all(|x| *x > 250), "{w:?}");
    assert_eq!(pc.org.stats.moves, 0);
}

#[test]
fn chi_aspetta_lascia_il_core_e_riparte_alla_sveglia() {
    let mut pc = Pc::new(&machine(2, 1, 1));
    pc.hw.lazy = vec![(3, 0)];
    pc.launch(1, 2);
    pc.launch(3, 1);
    // Due thread pieni sui due core: quello svogliato ha il suo turno, poi il core torna agli altri.
    pc.run(100);
    assert_eq!((pc.work(3, 0), pc.org.live(3), pc.org.cpu(3, 0)), (1, 1, None));
    assert_eq!(pc.org.running(), 2);
    for n in 2..12 {
        pc.org.wake(3, pc.now);
        pc.run(60);
        assert_eq!(pc.work(3, 0), n);
    }
    let w: u64 = (0..2).map(|t| pc.work(1, t)).sum();
    assert!(w > 2 * pc.now * 85 / 100, "{w} su {}", pc.now);
    // Sveglia mentre è sul core: vale per la prossima attesa.
    pc.org.wake(3, pc.now);
    pc.org.wake(3, pc.now);
    pc.run(60);
    assert_eq!(pc.work(3, 0), 13);
    // Senza sveglia resta fermo; chiusa mentre aspetta, l'esito arriva.
    pc.run(200);
    assert_eq!(pc.work(3, 0), 13);
    pc.org.cancel(&mut pc.fed, &mut pc.links, &mut pc.apps, 3, 99);
    assert_eq!(pc.org.collect(3).unwrap()[0], Some(99));
}

#[test]
fn chi_aspetta_riparte_su_un_altro_processore() {
    let mut pc = Pc::new(&machine(2, 2, 1));
    pc.hw.lazy = vec![(3, 0)];
    pc.launch(3, 1);
    pc.run(5);
    pc.links[0].kill();
    pc.links[1].kill();
    pc.org.wake(3, pc.now);
    pc.run(20);
    assert_eq!(pc.work(3, 0), 1, "nessun processore: aspetta");
    pc.run(RESTART_MS + 20);
    assert_eq!(pc.work(3, 0), 2);
}

#[test]
fn thread_aggiunti_mentre_l_app_gira() {
    let mut pc = Pc::new(&machine(2, 2, 1));
    assert!(pc.org.add(1, 1, 0), "app che non c'è: richiesta chiusa");
    pc.launch(1, 1);
    pc.run(5);
    for t in 1..4 {
        assert!(pc.org.add(1, t, pc.now));
    }
    pc.run(10);
    assert_eq!((pc.org.running(), pc.org.live(1)), (4, 4));
    assert!(!pc.org.add(1, 2, pc.now), "il posto è occupato");
    // Finisce e riparte lo stesso numero; l'app è finita solo quando lo sono tutti.
    pc.end(1, 2);
    pc.run(5);
    assert_eq!(pc.org.live(1), 3);
    pc.hw.limit.clear();
    assert!(pc.org.add(1, 2, pc.now));
    pc.run(5);
    assert_eq!(pc.org.live(1), 4);
    (0..3).for_each(|t| pc.end(1, t));
    pc.run(5);
    assert_eq!(pc.org.collect(1), None);
    pc.end(1, 3);
    pc.run(5);
    assert_eq!(pc.org.collect(1).unwrap()[..4], [Some(7); 4]);
    assert_eq!(pc.fed.summary().tasks, 0);
}

/// Dopo un guasto e la ripartenza non resta niente da spostare, qualunque sia la grandezza dei
/// processori: diviso se serve, insieme se un processore basta.
#[test]
fn ripartito_e_pari_su_ogni_misura() {
    for (cores, smt) in [(1, 2), (2, 1), (2, 2), (4, 1), (4, 2), (6, 1), (6, 2), (8, 2), (12, 2), (16, 2), (24, 1)] {
        let n = 2 * cores as usize * smt as usize;
        let sys = (n / 4).clamp(1, 4) as u16;
        for v in 0..2 {
            let mut pc = Pc::new(&machine(2, cores, smt));
            for c in 0..sys {
                let p = (c as usize) / (cores as usize * smt as usize);
                pc.fed.offline(&mut pc.links, p, c);
            }
            pc.launch(1, 4);
            pc.run(200);
            pc.links[v].kill();
            pc.run(1000);
            let even = pc.fed.even(&mut pc.links);
            assert!(even, "2x{cores}x{smt}, guasto {v}: {} e {} su cento", pc.fed.pct(0), pc.fed.pct(1));
            assert_eq!(pc.org.running(), 4.min(n - sys as usize));
        }
    }
}
