//! Microkernel CPU (crate `cpu/`, docs/cpu-microkernel.md): ogni core si presenta da sé (CPUID sul
//! core stesso: ID x2APIC, tipo ibrido, istruzioni), il kernel costruisce la topologia e i nodi
//! NUMA (SRAT/SLIT), poi un microkernel per pacchetto dietro il canale `mk` e la federazione nel
//! monolite. Con due o più processori le risorse sono unite: i lavori vanno sul pacchetto e sul
//! core migliori e girano davvero su quei core (`smp::POOL`).
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use haiku_cpu::apps::{AppCores, Cores};
use haiku_cpu::fed::Federation;
use haiku_cpu::feat::{self, X86};
use haiku_cpu::ident::{self, Class};
use haiku_cpu::numa::Numa;
use haiku_cpu::pkg::CpuMk;
use haiku_cpu::run::{End, Hw, Organizer};
use haiku_cpu::topo::{self, Cpu, Topology};
use haiku_mk::chan::Chan;
use haiku_mk::userland::{MAX_APPS, MAX_THREADS};

use crate::console::{put_dec, puts};

type Link = Chan<CpuMk, { haiku_cpu::pkg::MSG }, 2>;
const N: usize = crate::idt::CPUS;

pub fn cpuid(leaf: u32, sub: u32) -> [u32; 4] {
    // CPUID c'è su ogni CPU a 64 bit.
    let r = core::arch::x86_64::__cpuid_count(leaf, sub);
    [r.eax, r.ebx, r.ecx, r.edx]
}

/// ID x2APIC (foglia 0xB/0x1F), altrimenti l'ID APIC iniziale della foglia 1.
fn apic_id() -> u32 {
    let max = cpuid(0, 0)[0];
    if max >= 0xB && cpuid(0xB, 0)[1] & 0xFFFF != 0 {
        cpuid(0xB, 0)[3]
    } else {
        cpuid(1, 0)[1] >> 24
    }
}

/// Foglia 0x1A (tipo di core) se la CPU è ibrida (foglia 7, EDX bit 15).
fn hybrid() -> u32 {
    let max = cpuid(0, 0)[0];
    if max >= 0x1A && cpuid(7, 0)[3] & 1 << 15 != 0 { cpuid(0x1A, 0)[0] } else { 0 }
}

/// Risposte dei core: (ID x2APIC << 32 | foglia 0x1A >> 24), impronta delle istruzioni.
static SEEN: [AtomicU64; N] = [const { AtomicU64::new(u64::MAX) }; N];
static SEEN_FP: [AtomicU32; N] = [const { AtomicU32::new(0) }; N];
static SLOT: AtomicU32 = AtomicU32::new(0);

fn probe(_: usize) -> usize {
    let s = SLOT.fetch_add(1, Ordering::SeqCst) as usize;
    if s < N {
        // Impronta dalle istruzioni dell'hardware, senza XCR0: non dipende da cosa accende il sistema.
        SEEN_FP[s].store(feat::fingerprint(&X86::from_cpuid(&mut cpuid).0), Ordering::SeqCst);
        SEEN[s].store((apic_id() as u64) << 32 | (hybrid() >> 24) as u64, Ordering::SeqCst);
    }
    1
}

/// Risposta di `probe` per l'ID APIC `apic` (nessuna per i core con un lavoro fisso).
fn seen(apic: u32) -> Option<(u32, u32)> {
    let n = (SLOT.load(Ordering::SeqCst) as usize).min(N);
    SEEN[..n].iter().zip(&SEEN_FP[..n]).map(|(a, f)| (a.load(Ordering::SeqCst), f.load(Ordering::SeqCst))).find(|(a, _)| (*a >> 32) as u32 & 0xFF == apic & 0xFF).map(|(a, f)| (a as u32, f))
}

fn put_hex(v: u32) {
    haiku_cpu::boot::hex(v, &mut puts);
}

/// Scoperta, federazione e prova del canale col monolite. Dopo `nic::start_core`, prima delle app.
pub fn init(cores: u32) {
    let cores = (cores as usize).min(N);
    // 1. Ogni core libero risponde da sé (i core con un lavoro fisso, la rete, sono saltati).
    let free: Vec<usize> = (0..cores).filter(|&c| c == 0 || !crate::smp::POOL.busy(c)).collect();
    let mask = free.iter().fold(0u64, |m, &c| m | 1 << c);
    SLOT.store(0, Ordering::SeqCst);
    let got = crate::smp::run(mask, probe, 0);
    // Le istruzioni della CPU: AVX si accende dopo (`profile::init`), qui XCR0 non conta.
    let bsp = X86::from_cpuid(&mut cpuid);
    let bsp_fp = feat::fingerprint(&bsp.0);
    let v = cpuid(0, 0);
    let id = ident::x86([v[1], v[3], v[2]], cpuid(1, 0)[0], hybrid(), true);
    let amd_like = matches!(id.vendor, "AMD" | "Hygon");
    let shifts = topo::x86_shifts(&mut cpuid, amd_like);
    let mut brand = [0u8; 48];
    let ext = cpuid(0x8000_0000, 0)[0];
    let b = if ext >= 0x8000_0004 {
        let regs = [cpuid(0x8000_0002, 0), cpuid(0x8000_0003, 0), cpuid(0x8000_0004, 0)];
        let n = ident::x86_brand(&regs, &mut brand);
        core::str::from_utf8(&brand[..n]).unwrap_or("")
    } else {
        ""
    };
    puts("[cpu] ");
    puts(id.vendor);
    puts(" famiglia ");
    put_hex(id.family);
    puts(" modello ");
    put_hex(id.model);
    if !id.name.is_empty() {
        puts(" (");
        puts(id.name);
        puts(")");
    }
    if id.zen != 0 {
        puts(" Zen ");
        put_dec(id.zen as u32);
    }
    if !b.is_empty() {
        puts(": ");
        puts(b);
    }
    puts("\n[cpu] istruzioni: x86-64-v");
    put_dec(bsp.level() as u32);
    puts(", ");
    put_dec(bsp.count());
    puts(" funzioni, ");
    put_dec(got as u32);
    puts(" core hanno risposto\n");

    // 2. NUMA dal firmware: SRAT (CPU e memoria per nodo), SLIT (distanze).
    let mut numa = Numa::default();
    let srat = crate::acpi::table(b"SRAT").map(crate::acpi::bytes).is_some_and(|t| numa.parse_srat(t));
    if let Some(t) = crate::acpi::table(b"SLIT").map(crate::acpi::bytes) {
        numa.parse_slit(t);
    }

    // 3. Topologia: posizione dall'ID x2APIC, classe dal tipo ibrido, nodo dalla SRAT.
    let mut t = Topology::new();
    let mut nodes = 0u8;
    for c in 0..cores {
        let apic = crate::smp::apic_id(c);
        let (hyb, fp) = seen(apic).map_or((0, bsp_fp), |(h, f)| (h & 0xFF, f));
        let class = match hyb {
            0x20 => Class::Efficiency,
            0x40 => Class::Performance,
            _ => Class::Uniform,
        };
        let loc = topo::x86_loc(apic, &shifts);
        let node = if srat { numa.node_of(apic) } else { loc.package.min(7) as u8 };
        nodes = nodes.max(node + 1);
        t.add(Cpu { id: c as u16, hwid: apic as u64, loc, class, capacity: if class == Class::Efficiency { 512 } else { 1024 }, node, isa_fp: fp });
    }
    let dist = |a: u8, b: u8| numa.distance(a, b);
    // Prova d'avvio su una federazione sua (guasta un pacchetto), poi una nuova per le app.
    let busy = |c: usize| c != 0 && crate::smp::POOL.busy(c);
    let (mut fed, mut links) = federate(&t, nodes, &dist, &busy);
    haiku_cpu::boot::describe(&fed, nodes, &|n| if srat { numa.mem_mb(n) } else { 0 }, &mut puts);
    if nodes >= 2 {
        puts("[cpu] distanza NUMA 0-1: ");
        put_dec(numa.distance(0, 1) as u32);
        puts(if srat { " (SRAT e SLIT)\n" } else { "\n" });
    }
    selftest(&mut fed, &mut links, cores as u16);

    // Per le app: i core del dominio di sistema restano al kernel (rete, console), come in
    // `sched::governor::split`; le app pesanti vanno dove dice la federazione.
    let sys = haiku_sched::governor::split(cores).0.mask;
    let fixed = |c: usize| busy(c) || (cores > 1 && sys & (1 << c) != 0);
    // Con pochi core non ne resta nessuno: le app dividono il core 0 col kernel, a turni.
    let none = (0..cores).all(fixed);
    let reserved = |c: usize| if none { c != 0 } else { fixed(c) };
    let (fed, links) = federate(&t, nodes, &dist, &reserved);
    let free = (0..cores).filter(|&c| !reserved(c)).count();
    let _g = SCHED_LOCK.enter();
    // SAFETY: sotto il lock.
    unsafe { *core::ptr::addr_of_mut!(SCHED) = Some(Sched { fed, links, apps: AppCores::new(), org: Box::new(Organizer::new()), zero: None }) };
    puts("[cpu] scheduler delle app: ");
    put_dec(free as u32);
    puts(" core per le app, scelti dalla federazione\n");
}

/// Una federazione nuova sulla topologia `t`, con i core `off` spenti (nessun lavoro sopra).
fn federate(t: &Topology, nodes: u8, dist: &dyn Fn(u8, u8) -> u8, off: &dyn Fn(usize) -> bool) -> (Box<Federation>, Vec<Link>) {
    let (pk, np) = t.packages();
    let mut links: Vec<Link> = pk[..np].iter().map(|&p| Chan::new(CpuMk::new(t, p))).collect();
    let mut fed = Box::new(Federation::new());
    fed.join(&mut links);
    for a in 0..nodes {
        for b in 0..nodes {
            fed.set_distance(a, b, dist(a, b));
        }
    }
    for cpu in t.iter().filter(|c| off(c.id as usize)) {
        let p = pk[..np].iter().position(|&x| x == cpu.loc.package).unwrap_or(0);
        fed.offline(&mut links, p, cpu.id);
    }
    (fed, links)
}

struct Sched {
    fed: Box<Federation>,
    links: Vec<Link>,
    apps: AppCores,
    org: Box<Organizer>,
    /// Esito del turno fatto sul core 0 (lo esegue `organize`, qui dentro).
    zero: Option<usize>,
}

/// Ingresso di ogni thread delle app affidate all'organizzatore.
static ENTRY: [[AtomicU64; MAX_THREADS]; MAX_APPS] = [const { [const { AtomicU64::new(0) }; MAX_THREADS] }; MAX_APPS];
/// Thread chiesti dalle app e non ancora presi in carico (bit = numero del thread).
static ASKED: [AtomicU32; MAX_APPS] = [const { AtomicU32::new(0) }; MAX_APPS];
/// App chiuse (bit) di cui l'organizzatore deve ancora dimenticare i thread fermi.
static CLOSED: AtomicU32 = AtomicU32::new(0);
/// App (bit) che hanno di nuovo qualcosa da fare.
static WAKE: AtomicU32 = AtomicU32::new(0);
/// Ultimo posto del primo thread di ogni app: processore << 16 | core, più uno (0 = mai partito).
static PLACE: [AtomicU32; MAX_APPS] = [const { AtomicU32::new(0) }; MAX_APPS];
/// Millisecondo dell'ultimo passo, e se c'era un thread con qualcosa da fare.
static BEAT: AtomicU64 = AtomicU64::new(0);
static LAVORA: AtomicBool = AtomicBool::new(false);

fn thread_job(arg: usize) -> usize {
    let (app, t) = (arg >> 8, arg & 0xFF);
    crate::user::run_turn(app as u8, t, ENTRY[app][t.min(MAX_THREADS - 1)].load(Ordering::Relaxed)) as usize
}

struct Cpus<'a>(&'a mut Option<usize>);

impl Hw for Cpus<'_> {
    fn start(&mut self, app: u8, t: usize, cpu: usize) -> bool {
        let arg = (app as usize) << 8 | t;
        if cpu == 0 {
            // Il core che organizza: un turno adesso (`SLICE_TICKS`), poi si torna al kernel.
            return self.0.is_none() && {
                *self.0 = Some(thread_job(arg));
                true
            };
        }
        let ok = crate::smp::online(cpu) && crate::smp::POOL.submit(cpu, thread_job, arg);
        if ok {
            crate::smp::wake_one(cpu as u32);
        }
        ok
    }
    fn stop(&mut self, cpu: usize) {
        if cpu != 0 {
            crate::smp::preempt(cpu);
        }
    }
    fn ended(&mut self, cpu: usize) -> Option<End> {
        let v = if cpu == 0 { self.0.take() } else { crate::smp::POOL.take(cpu) }? as u64;
        Some(match v {
            crate::user::PREEMPTED => End::Paused,
            crate::user::WAITING => End::Idle,
            _ => End::Done(v),
        })
    }
}

fn now_ms() -> u64 {
    crate::timer::now_us() / 1000
}

impl Sched {
    /// I thread fermi delle app chiuse non devono ripartire: l'app dopo può avere lo stesso numero.
    fn forget_closed(&mut self) {
        let mask = CLOSED.swap(0, Ordering::AcqRel);
        for app in (0..MAX_APPS as u8).filter(|a| mask & 1 << a != 0) {
            self.org.cancel(&mut self.fed, &mut self.links, &mut self.apps, app, haiku_mk::userland::KILLED);
        }
    }

    fn step(&mut self) -> bool {
        self.forget_closed();
        let mask = WAKE.swap(0, Ordering::AcqRel);
        for app in (0..MAX_APPS as u8).filter(|a| mask & 1 << a != 0) {
            self.org.wake(app, now_ms());
        }
        for app in 0..MAX_APPS {
            let asked = ASKED[app].load(Ordering::Acquire);
            for t in (1..MAX_THREADS).filter(|t| asked & 1 << t != 0) {
                if self.org.add(app as u8, t, now_ms()) {
                    ASKED[app].fetch_and(!(1 << t), Ordering::AcqRel);
                }
            }
        }
        let any = self.org.step(&mut self.fed, &mut self.links, &mut self.apps, &mut Cpus(&mut self.zero), now_ms(), &mut crate::user::cpu_threads);
        for app in 0..MAX_APPS as u8 {
            if let (Some(_), Some((p, c))) = (self.org.cpu(app, 0), self.apps.place_of(&self.fed, app, 0)) {
                PLACE[app as usize].store(((p as u32) << 16 | c as u32) + 1, Ordering::Relaxed);
            }
        }
        any
    }
}

/// Affida all'organizzatore `n` thread dell'app `app` (già caricata), da `entry`: partono al prossimo
/// battito e da lì cambiano core da soli quando serve.
pub fn launch(app: u8, n: usize, entry: u64) -> bool {
    with(|s| {
        s.forget_closed();
        let _ = s.org.collect(app); // esiti vecchi mai letti
        s.org.launch(app, n, now_ms()) && {
            ENTRY[app as usize].iter().for_each(|e| e.store(entry, Ordering::Relaxed));
            ASKED[app as usize].store(0, Ordering::Relaxed);
            PLACE[app as usize].store(0, Ordering::Relaxed);
            true
        }
    })
    .unwrap_or(false)
}

/// Il battito del monolite (al massimo uno per ms): thread, core, quote, carichi e guasti
/// (`haiku_cpu::run`). Solo dal core 0, dai cicli della scrivania.
pub fn organize() {
    let now = now_ms();
    if BEAT.swap(now, Ordering::Relaxed) != now {
        let _t = crate::misure::per(0, crate::misure::MK_CPU);
        LAVORA.store(with(Sched::step) == Some(true), Ordering::Relaxed);
    }
}

/// Un'app lavora, o deve cominciare: il battito serve a ogni millesimo.
pub fn al_lavoro() -> bool {
    LAVORA.load(Ordering::Relaxed) || WAKE.load(Ordering::Relaxed) != 0
}

/// L'app si è chiusa. Si chiama anche da una trappola su un altro core: niente lock.
pub fn closed(app: u8) {
    CLOSED.fetch_or(1 << app, Ordering::AcqRel);
}

/// L'app `app` ha qualcosa da fare (un tasto, una risposta, un fotogramma nuovo): se aspettava, riparte al
/// prossimo battito. Niente lock.
pub fn wake(app: u8) {
    WAKE.fetch_or(1 << app, Ordering::AcqRel);
}

/// L'app `app` chiede il thread `t`, da `entry`: parte al prossimo battito. Da una trappola, niente lock.
pub fn spawn(app: u8, t: usize, entry: u64) {
    ENTRY[app as usize][t].store(entry, Ordering::Relaxed);
    ASKED[app as usize].fetch_or(1 << t, Ordering::AcqRel);
}

/// Tutti i thread dell'app sono finiti, e non ne ha chiesti altri: vero una volta sola.
pub fn ended(app: u8) -> bool {
    with(|s| if ASKED[app as usize].load(Ordering::Acquire) == 0 { s.org.collect(app) } else { None }).flatten().is_some()
}

/// L'app ha ancora thread (il suo posto non si può riusare).
pub fn live(app: u8) -> bool {
    with(|s| s.org.live(app) > 0).unwrap_or(false)
}

/// Dove ha girato l'ultima volta il primo thread dell'app: (processore, core).
pub fn place(app: u8) -> Option<(u8, usize)> {
    PLACE[app as usize].load(Ordering::Relaxed).checked_sub(1).map(|v| ((v >> 16) as u8, (v & 0xFFFF) as usize))
}

/// Dopo `closed`: aspetta che l'app lasci i core (un tick, 1 ms) e la dimentica. Falso se un core non
/// risponde. Solo dal core 0.
pub fn drain(app: u8) -> bool {
    let t0 = now_ms();
    loop {
        let left = with(|s| {
            s.step();
            s.org.live(app)
        });
        if left.unwrap_or(0) == 0 {
            ASKED[app as usize].store(0, Ordering::Relaxed);
            ended(app);
            return true;
        }
        if now_ms() > t0 + 200 {
            return false;
        }
        core::hint::spin_loop();
    }
}

/// Prima della sospensione: ogni thread lascia il suo core e resta fermo, col contesto salvato.
/// Falso se un core non risponde. `resume` li fa ripartire.
pub fn hold() -> bool {
    let t0 = now_ms();
    loop {
        let left = with(|s| {
            s.org.pause(true);
            s.step();
            s.org.running()
        });
        if left.unwrap_or(0) == 0 {
            return true;
        }
        if now_ms() > t0 + 200 {
            return false;
        }
        core::hint::spin_loop();
    }
}

/// Il core `c` passa a chi suona (`away`), o torna alle app: i loro thread che ci girano si spostano.
pub fn lend(c: usize, away: bool) {
    with(|s| if away { s.fed.core_off(&mut s.links, c as u16) } else { s.fed.core_on(&mut s.links, c as u16) });
}

pub fn resume() {
    with(|s| s.org.pause(false));
}

/// Volte che il microkernel di un processore è ripartito.
pub fn conta() -> Option<u32> {
    with(|s| s.org.stats.restarts)
}

/// Fili vivi dell'app.
pub fn fili(app: u8) -> usize {
    with(|s| s.org.live(app)).unwrap_or(0)
}

/// Processori in funzione.
pub fn alive() -> u8 {
    with(|s| s.fed.summary().alive).unwrap_or(0)
}

/// Per le prove: guasta il microkernel del processore `p`.
pub fn break_package(p: u8) {
    with(|s| haiku_cpu::fed::Link::kill(&mut s.links[p as usize]));
}

/// Nessun thread su un core, e nessun core tenuto da un'app.
pub fn quiet() -> bool {
    with(|s| s.org.running() == 0 && s.fed.summary().tasks == 0).unwrap_or(true)
}

/// Fine delle prove d'avvio: un processore ha di nuovo tutti i suoi tentativi di ripartenza.
pub fn fresh() {
    with(|s| s.org.fresh());
}

struct FlowApp(u8);

impl haiku_cpu::boot::Flow for FlowApp {
    fn now_ms(&self) -> u64 {
        now_ms()
    }
    fn beat(&mut self) {
        organize();
    }
    fn count(&self, t: usize) -> u64 {
        crate::user::count_of(self.0, t)
    }
    fn on(&self, t: usize) -> (Option<u16>, Option<(u8, u16)>) {
        with(|s| (s.org.cpu(self.0, t), s.apps.place_of(&s.fed, self.0, t))).unwrap_or_default()
    }
    fn alive(&self) -> u8 {
        alive()
    }
    fn even(&self) -> bool {
        with(|s| s.fed.even(&mut s.links)).unwrap_or(false)
    }
    fn kill(&mut self, pkg: u8) {
        break_package(pkg);
    }
    fn stats(&self) -> haiku_cpu::run::Stats {
        with(|s| s.org.stats).unwrap_or_default()
    }
}

/// Prova della sospensione: due thread in corso prima di S3. Restituisce i loro conti.
#[cfg(feature = "prova-s3")]
pub fn s3_begin() -> [u64; 2] {
    const N: usize = 2;
    let ok = crate::user::load(2, &haiku_mk::userland::TEST_APP, crate::user::count_code()) && launch(2, N, crate::paging::USER_BASE);
    let t0 = now_ms();
    while ok && (0..N).any(|t| crate::user::count_of(2, t) == 0) && now_ms() < t0 + 2000 {
        organize();
    }
    core::array::from_fn(|t| crate::user::count_of(2, t))
}

/// Dopo il risveglio i conti riprendono da dove erano, senza ripartire da zero.
#[cfg(feature = "prova-s3")]
pub fn s3_end(before: [u64; 2]) -> bool {
    let count = |t| crate::user::count_of(2, t);
    let woke: [u64; 2] = core::array::from_fn(count);
    let t0 = now_ms();
    while (0..2).any(|t| count(t) <= woke[t]) && now_ms() < t0 + 2000 {
        organize();
    }
    let ok = (0..2).all(|t| before[t] > 0 && woke[t] >= before[t] && count(t) > woke[t]);
    crate::user::kill(2);
    ok
}

/// Prova d'avvio dell'organizzatore: un'app vera a quattro thread, un processore che si guasta mentre
/// gira, i thread che riprendono sugli altri e poi si dividono di nuovo. Con meno core che thread, a turni.
pub fn flow_selftest() {
    const APP: u8 = 2;
    const N: usize = haiku_mk::userland::MAX_THREADS;
    if !crate::user::ready() {
        return; // senza ring 3 non ci sono app
    }
    if !crate::user::load(APP, &haiku_mk::userland::TEST_APP, crate::user::count_code()) || !launch(APP, N, crate::paging::USER_BASE) {
        puts("[cpu] ERRORE: organizzatore, app non partita\n");
        return;
    }
    let mut m = haiku_cpu::boot::flow(&mut FlowApp(APP), N);
    crate::user::kill(APP);
    // I thread si fermano, i core e le quote tornano al sistema.
    let t0 = now_ms();
    let done = loop {
        organize();
        if let Some(r) = with(|s| s.org.collect(APP)).flatten() {
            break r[..N].iter().all(|c| *c == Some(haiku_mk::userland::KILLED));
        }
        if now_ms() > t0 + 2000 {
            break false;
        }
    };
    m.ok &= done && with(|s| s.fed.summary().tasks == 0).unwrap_or(false) && crate::user::idle();
    haiku_cpu::boot::flow_report(&m, &mut puts);
}

static SCHED_LOCK: crate::corelock::CoreLock = crate::corelock::CoreLock::new();
static mut SCHED: Option<Sched> = None;

fn with<R>(f: impl FnOnce(&mut Sched) -> R) -> Option<R> {
    let _g = SCHED_LOCK.enter();
    // SAFETY: sotto il lock; `init` lo riempie una volta.
    unsafe { (*core::ptr::addr_of_mut!(SCHED)).as_mut().map(f) }
}

/// Core per gli `n` thread che il monolite ha concesso all'app `app`: li sceglie la federazione.
/// Prima di `init` (o fuori tabella): i primi del dominio pesante.
pub fn app_cores(app: u8, n: usize, online: usize) -> Cores {
    with(|s| s.apps.resize(&mut s.fed, &mut s.links, app, n))
        .flatten()
        .unwrap_or_else(|| Cores::from_mask(haiku_sched::cores::pick(&haiku_sched::governor::split(online).1, online, n)))
}

/// Il thread dell'app sul core `c` è finito: il core torna libero per le altre app.
pub fn finished(app: u8, c: usize) {
    with(|s| s.apps.finished(&mut s.fed, &mut s.links, app, c as u16));
}

/// L'app è finita: tutti i suoi core tornano liberi.
pub fn release(app: u8) {
    with(|s| s.apps.resize(&mut s.fed, &mut s.links, app, 0));
}

/// Riga `[cpu]` coi core dati all'app `app` e su quanti processori stanno.
pub fn report(app: u8) {
    with(|s| s.apps.report(&s.fed, app, &mut puts));
}

/// Lavoro vero sui core scelti dalla federazione (il core 0 è quello che chiede), confrontato con
/// lo stesso calcolo qui.
fn compute(placed: &[(u32, u8, u16)]) -> bool {
    use crate::smp::{online, wake, POOL};
    const LEN: usize = 200_000;
    // Deciso prima di mandare i lavori: dopo, ogni core scelto risulta occupato.
    let mut sent = 0;
    for c in placed.iter().map(|p| p.2 as usize).filter(|&c| c != 0) {
        if !online(c) || !POOL.submit(c, haiku_sched::cores::mix_work, LEN) {
            return false;
        }
        sent |= 1 << c;
    }
    wake();
    let want = haiku_sched::cores::mix_work(LEN);
    let t0 = crate::timer::now_us();
    // Si leggono tutti, anche dopo un errore: un risultato non ritirato tiene il core occupato.
    haiku_sched::cores::each(sent).fold(true, |ok, c| {
        ok & loop {
            if let Some(v) = POOL.take(c) {
                break v == want;
            }
            if crate::timer::now_us() > t0 + 2_000_000 {
                break false;
            }
            core::hint::spin_loop();
        }
    })
}

fn selftest(fed: &mut Federation, links: &mut [Link], cpus: u16) {
    let c = haiku_cpu::boot::run(fed, links, cpus, &mut compute);
    haiku_cpu::boot::report(&c, &mut puts);
}
