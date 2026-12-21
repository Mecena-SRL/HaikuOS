//! Microkernel CPU (crate `cpu/`, docs/cpu-microkernel.md): ogni core si presenta da sé (CPUID sul
//! core stesso: ID x2APIC, tipo ibrido, istruzioni), il kernel costruisce la topologia e i nodi
//! NUMA (SRAT/SLIT), poi un microkernel per pacchetto dietro il canale `mk` e la federazione nel
//! monolite. Con due o più processori le risorse sono unite: i lavori vanno sul pacchetto e sul
//! core migliori e girano davvero su quei core (`smp::POOL`).
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use haiku_cpu::fed::Federation;
use haiku_cpu::feat::{self, X86};
use haiku_cpu::ident::{self, Class};
use haiku_cpu::numa::Numa;
use haiku_cpu::pkg::CpuMk;
use haiku_cpu::topo::{self, Cpu, Topology};
use haiku_mk::chan::Chan;

use crate::console::{put_dec, puts};

type Link = Chan<CpuMk, { haiku_cpu::pkg::MSG }, 2>;
const N: usize = crate::idt::CPUS;

fn cpuid(leaf: u32, sub: u32) -> [u32; 4] {
    // CPUID c'è su ogni CPU a 64 bit.
    let r = core::arch::x86_64::__cpuid_count(leaf, sub);
    [r.eax, r.ebx, r.ecx, r.edx]
}

fn xcr0() -> u64 {
    if cpuid(1, 0)[2] & 1 << 27 == 0 {
        return 0;
    }
    let (lo, hi): (u32, u32);
    // SAFETY: OSXSAVE acceso (bit 27 di ECX), XGETBV è permessa.
    unsafe { core::arch::asm!("xgetbv", in("ecx") 0u32, out("eax") lo, out("edx") hi, options(nomem, nostack)) };
    (hi as u64) << 32 | lo as u64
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

fn features() -> X86 {
    X86::from_cpuid(&mut cpuid).with_xcr0(xcr0())
}

/// Risposte dei core: (ID x2APIC << 32 | foglia 0x1A >> 24), impronta delle istruzioni.
static SEEN: [AtomicU64; N] = [const { AtomicU64::new(u64::MAX) }; N];
static SEEN_FP: [AtomicU32; N] = [const { AtomicU32::new(0) }; N];
static SLOT: AtomicU32 = AtomicU32::new(0);

fn probe(_: usize) -> usize {
    let s = SLOT.fetch_add(1, Ordering::SeqCst) as usize;
    if s < N {
        SEEN_FP[s].store(feat::fingerprint(&features().0), Ordering::SeqCst);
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

/// Scoperta, federazione e prova del canale col monolite. Dopo `smp::sync_simd`.
pub fn init(cores: u32) {
    let cores = (cores as usize).min(N);
    // 1. Ogni core libero risponde da sé (i core con un lavoro fisso, la rete, sono saltati).
    let free: Vec<usize> = (0..cores).filter(|&c| c == 0 || !crate::smp::POOL.busy(c)).collect();
    let mask = free.iter().fold(0u32, |m, &c| m | 1 << c);
    SLOT.store(0, Ordering::SeqCst);
    let got = crate::smp::run(mask, probe, 0);
    let bsp = features();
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
    let (pk, np) = t.packages();
    let mut links: Vec<Link> = pk[..np].iter().map(|&p| Chan::new(CpuMk::new(&t, p))).collect();
    let mut fed = Federation::new();
    fed.join(&mut links);
    for a in 0..nodes {
        for b in 0..nodes {
            fed.set_distance(a, b, numa.distance(a, b));
        }
    }
    haiku_cpu::boot::describe(&fed, nodes, &|n| if srat { numa.mem_mb(n) } else { 0 }, &mut puts);
    if nodes >= 2 {
        puts("[cpu] distanza NUMA 0-1: ");
        put_dec(numa.distance(0, 1) as u32);
        puts(if srat { " (SRAT e SLIT)\n" } else { "\n" });
    }

    // 4. I core con un lavoro fisso (rete) sono spenti per la federazione: niente lavori sopra.
    for c in (1..cores).filter(|&c| crate::smp::POOL.busy(c)) {
        if let Some(cpu) = t.get(c as u16) {
            let p = pk[..np].iter().position(|&x| x == cpu.loc.package).unwrap_or(0);
            fed.offline(&mut links, p, c as u16);
        }
    }
    selftest(&mut fed, &mut links, cores as u16);
}

/// Lavoro vero sui core scelti dalla federazione (il core 0 è quello che chiede), confrontato con
/// lo stesso calcolo qui.
fn compute(placed: &[(u32, u8, u16)]) -> bool {
    use crate::smp::{online, wake, POOL};
    const LEN: usize = 200_000;
    let mine = |c: usize| c == 0 || !online(c) || POOL.busy(c);
    for &(_, _, c) in placed {
        if !mine(c as usize) {
            while !POOL.submit(c as usize, haiku_sched::cores::mix_work, LEN) {}
        }
    }
    wake();
    let want = haiku_sched::cores::mix_work(LEN);
    let t0 = crate::timer::now_us();
    placed.iter().filter(|p| !mine(p.2 as usize)).all(|&(_, _, c)| loop {
        if let Some(v) = POOL.take(c as usize) {
            break v == want;
        }
        if crate::timer::now_us() > t0 + 2_000_000 {
            break false;
        }
        core::hint::spin_loop();
    })
}

fn selftest(fed: &mut Federation, links: &mut [Link], cpus: u16) {
    let c = haiku_cpu::boot::run(fed, links, cpus, &mut compute);
    haiku_cpu::boot::report(&c, &mut puts);
}
