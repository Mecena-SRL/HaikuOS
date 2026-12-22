//! Microkernel CPU su ARM64 (crate `cpu/`, docs/cpu-microkernel.md), come x86/kernel/src/cpumk.rs:
//! ogni core legge da sé MIDR, MPIDR e i registri ID; il device tree dà socket, cluster, core e
//! thread (`cpu-map`), i nodi NUMA e la capacità dei core (big.LITTLE); poi un microkernel per
//! pacchetto dietro il canale `mk` e la federazione nel monolite.
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use haiku_cpu::apps::{AppCores, Cores};
use haiku_cpu::dt::{self, DtCpu};
use haiku_cpu::fed::Federation;
use haiku_cpu::feat::{self, Arm64};
use haiku_cpu::ident::{self, Class};
use haiku_cpu::pkg::CpuMk;
use haiku_cpu::topo::{self, Cpu, Topology};
use haiku_mk::chan::Chan;

use crate::puts;

type Link = Chan<CpuMk, { haiku_cpu::pkg::MSG }, 2>;
const N: usize = 8;
const DTB: usize = 0x4000_0000;

macro_rules! id_reg {
    ($r:literal) => {{
        let v: u64;
        // SAFETY: registri ID (spazio op0=3, op1=0, CRn=0): quelli non implementati si leggono 0.
        unsafe { asm!(concat!("mrs {}, ", $r), out(reg) v, options(nomem, nostack)) };
        v
    }};
}

/// I 13 registri ID nell'ordine di `catalog_gen::ARM64_IDREGS`.
fn id_regs() -> [u64; 13] {
    [
        id_reg!("S3_0_C0_C4_0"),
        id_reg!("S3_0_C0_C4_1"),
        id_reg!("S3_0_C0_C4_2"),
        id_reg!("S3_0_C0_C4_4"),
        id_reg!("S3_0_C0_C4_5"),
        id_reg!("S3_0_C0_C6_0"),
        id_reg!("S3_0_C0_C6_1"),
        id_reg!("S3_0_C0_C6_2"),
        id_reg!("S3_0_C0_C6_3"),
        id_reg!("S3_0_C0_C7_0"),
        id_reg!("S3_0_C0_C7_1"),
        id_reg!("S3_0_C0_C7_2"),
        id_reg!("S3_0_C0_C7_3"),
    ]
}

fn features() -> Arm64 {
    Arm64::from_regs(&id_regs())
}

fn fp(f: &Arm64) -> u32 {
    let w = f.0;
    feat::fingerprint(&[w as u32, (w >> 32) as u32, (w >> 64) as u32, (w >> 96) as u32])
}

/// Risposte dei core, per indice logico (MPIDR Aff0 su QEMU virt, come `smp::start`).
static MPIDR: [AtomicU64; N] = [const { AtomicU64::new(u64::MAX) }; N];
static MIDR: [AtomicU32; N] = [const { AtomicU32::new(0) }; N];
static FP: [AtomicU32; N] = [const { AtomicU32::new(0) }; N];

fn probe(_: usize) -> usize {
    let c = crate::core_id() as usize;
    if c < N {
        FP[c].store(fp(&features()), Ordering::SeqCst);
        MIDR[c].store(id_reg!("MIDR_EL1") as u32, Ordering::SeqCst);
        MPIDR[c].store(id_reg!("MPIDR_EL1") & 0xFF_00FF_FFFF, Ordering::SeqCst);
    }
    1
}

fn dec(v: u32) {
    haiku_cpu::boot::dec(v, &mut puts);
}

/// Scoperta, federazione e prova del canale col monolite. Dopo `smp::start`.
pub fn init(cores: u32) {
    let cores = (cores as usize).min(N);
    let mask = (0..cores).fold(0u32, |m, c| m | 1 << c);
    let got = crate::smp::run(mask, probe, 0);
    let me = features();
    let id = ident::arm(id_reg!("MIDR_EL1") as u32, true);
    puts("[cpu] ");
    puts(id.vendor);
    if id.name.is_empty() {
        puts(" (produttore ");
        haiku_cpu::boot::hex(id.family, &mut puts);
        puts(")");
    } else {
        puts(" ");
        puts(id.name);
    }
    if !id.note.is_empty() {
        puts(" (");
        puts(id.note);
        puts(")");
    }
    puts(" parte ");
    haiku_cpu::boot::hex(id.model, &mut puts);
    puts("\n[cpu] istruzioni: armv");
    dec(me.level() as u32 / 10);
    puts(".");
    dec(me.level() as u32 % 10);
    puts(", ");
    dec(me.count());
    puts(" funzioni, ");
    dec(got as u32);
    puts(" core hanno risposto\n");

    // Device tree: posizione (cpu-map), nodo NUMA, capacità.
    // Strutture grandi sullo heap: la pila del core di avvio è piccola (linker.ld).
    let mut dts = Box::new([DtCpu::default(); dt::MAX_DT_CPUS]);
    // SAFETY: il DTB sta all'inizio della RAM (QEMU virt), mappato; lunghezza dall'intestazione.
    let nd = haiku_mk::fdt::total_size(unsafe { core::slice::from_raw_parts(DTB as *const u8, 40) })
        .filter(|n| *n <= 1 << 20)
        .map_or(0, |n| dt::cpus(unsafe { core::slice::from_raw_parts(DTB as *const u8, n) }, &mut dts[..]));
    let dts = &dts[..nd];
    let mut t = Box::new(Topology::new());
    let mut nodes = 1u8;
    let mut mapped = 0;
    let mut list: Vec<Cpu> = Vec::new();
    for c in 0..cores {
        let mpidr = MPIDR[c].load(Ordering::SeqCst);
        if mpidr == u64::MAX {
            continue;
        }
        let who = ident::arm(MIDR[c].load(Ordering::SeqCst), true);
        let d = dts.iter().find(|d| d.reg == mpidr);
        let loc = match d.and_then(|d| d.loc) {
            Some(l) => {
                mapped += 1;
                l
            }
            None => topo::arm_loc(mpidr),
        };
        let node = d.map_or(0, |d| d.node);
        nodes = nodes.max(node + 1);
        // Capacità dal device tree se c'è (`capacity-dmips-mhz`), se no dal catalogo dei core.
        let cap = d.map_or(who.capacity, |d| if d.capacity < 1024 { d.capacity } else { who.capacity });
        let class = if cap < 800 { Class::Efficiency } else { who.class };
        list.push(Cpu { id: c as u16, hwid: mpidr, loc, class, capacity: cap, node, isa_fp: FP[c].load(Ordering::SeqCst) });
    }
    // Tutti i core piccoli (telefono economico, A55 x8): nessuno è "efficienza", sono tutti uguali.
    if list.iter().all(|c| c.class == Class::Efficiency) {
        for c in list.iter_mut() {
            (c.class, c.capacity) = (Class::Uniform, 1024);
        }
    }
    for c in list {
        t.add(c);
    }
    puts("[cpu] device tree: ");
    dec(nd as u32);
    puts(" CPU, ");
    dec(mapped);
    puts(" con posizione da cpu-map\n");
    // Prova d'avvio su una federazione sua (guasta un pacchetto), poi una nuova per le app.
    let (mut fed, mut links) = federate(&t, &|_| false);
    haiku_cpu::boot::describe(&fed, nodes, &|_| 0, &mut puts);
    let c = haiku_cpu::boot::run(&mut fed, &mut links, cores as u16, &mut compute);
    haiku_cpu::boot::report(&c, &mut puts);
    // I core del dominio di sistema restano al kernel, come in `sched::governor::split`.
    let sys = haiku_sched::governor::split(cores).0.mask;
    let reserved = |c: usize| cores > 1 && sys & (1 << c) != 0;
    let (fed, links) = federate(&t, &reserved);
    let _g = Guard::enter();
    // SAFETY: sotto il lock.
    unsafe { *core::ptr::addr_of_mut!(SCHED) = Some(Sched { fed, links, apps: AppCores::new() }) };
    puts("[cpu] scheduler delle app: ");
    dec((0..cores).filter(|&c| !reserved(c)).count() as u32);
    puts(" core per le app, scelti dalla federazione\n");
}

/// Una federazione nuova sulla topologia `t`, con i core `off` spenti (nessun lavoro sopra).
fn federate(t: &Topology, off: &dyn Fn(usize) -> bool) -> (Box<Federation>, Vec<Link>) {
    let (pk, np) = t.packages();
    let mut links: Vec<Link> = pk[..np].iter().map(|&p| Chan::new(CpuMk::new(t, p))).collect();
    let mut fed = Box::new(Federation::new());
    fed.join(&mut links);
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
}

static LOCK: AtomicBool = AtomicBool::new(false);
static mut SCHED: Option<Sched> = None;

struct Guard;

impl Guard {
    fn enter() -> Guard {
        while LOCK.swap(true, Ordering::Acquire) {
            core::hint::spin_loop();
        }
        Guard
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        LOCK.store(false, Ordering::Release);
    }
}

fn with<R>(f: impl FnOnce(&mut Sched) -> R) -> Option<R> {
    let _g = Guard::enter();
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

/// L'app è finita: tutti i suoi core tornano liberi.
pub fn release(app: u8) {
    with(|s| s.apps.resize(&mut s.fed, &mut s.links, app, 0));
}

/// Riga `[cpu]` coi core dati all'app `app` e su quanti processori stanno.
pub fn report(app: u8) {
    with(|s| s.apps.report(&s.fed, app, &mut puts));
}

/// Lavoro vero sui core scelti (il core 0 è quello che chiede), confrontato con lo stesso calcolo qui.
fn compute(placed: &[(u32, u8, u16)]) -> bool {
    use crate::smp::POOL;
    const LEN: usize = 200_000;
    for &(_, _, c) in placed.iter().filter(|p| p.2 != 0) {
        while !POOL.submit(c as usize, haiku_sched::cores::mix_work, LEN) {}
    }
    // SAFETY: barriera, poi evento a tutti i core (come `smp::run`).
    unsafe { asm!("dsb ish", "sev", options(nostack)) };
    let want = haiku_sched::cores::mix_work(LEN);
    let t0 = crate::timer::count();
    let limit = 2 * crate::timer::freq();
    placed.iter().filter(|p| p.2 != 0).all(|&(_, _, c)| loop {
        if let Some(v) = POOL.take(c as usize) {
            break v == want;
        }
        if crate::timer::count() - t0 > limit {
            break false;
        }
        core::hint::spin_loop();
    })
}
