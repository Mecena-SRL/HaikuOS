//! Identità, istruzioni, topologia e NUMA con registri come quelli delle CPU vere.

use haiku_cpu::feat::{self, Arm64, X86};
use haiku_cpu::ident::{self, Class};
use haiku_cpu::numa::Numa;
use haiku_cpu::topo::{self, Loc};
use haiku_cpu::{catalog, Isa};

/// Foglia 0 di un produttore: (ebx, edx, ecx) dalla stringa di 12 caratteri.
fn vendor(s: &[u8; 12]) -> [u32; 3] {
    let w = |i: usize| u32::from_le_bytes(s[i..i + 4].try_into().unwrap());
    [w(0), w(4), w(8)]
}

#[test]
fn produttori_x86() {
    let skx = ident::x86(vendor(b"GenuineIntel"), 0x0005_0654, 0, true);
    assert_eq!((skx.vendor, skx.family, skx.model, skx.name), ("Intel", 6, 0x55, "SKYLAKE_X"));
    assert_eq!(skx.isa, Isa::X86_64);
    // Alder Lake: un core Gracemont (foglia 0x1A = 0x20) è di efficienza, Golden Cove (0x40) veloce.
    let e = ident::x86(vendor(b"GenuineIntel"), 0x0009_0672, 0x2000_0000, true);
    let p = ident::x86(vendor(b"GenuineIntel"), 0x0009_0672, 0x4000_0000, true);
    assert_eq!((e.name, e.class, p.class), ("ALDERLAKE", Class::Efficiency, Class::Performance));
    assert!(e.capacity < p.capacity);
    // AMD Zen 4 (Genoa, famiglia 0x19 modello 0x11) e Zen 2 (Rome, 0x17 modello 0x31).
    assert_eq!(ident::x86(vendor(b"AuthenticAMD"), 0x00A1_0F11, 0, true).zen, 4);
    assert_eq!(ident::x86(vendor(b"AuthenticAMD"), 0x0083_0F10, 0, true).zen, 2);
    // Hygon Dhyana (Cina): famiglia 0x18, derivato di Zen 1.
    let h = ident::x86(vendor(b"HygonGenuine"), 0x0090_0F01, 0, true);
    assert_eq!((h.vendor, h.family, h.zen), ("Hygon", 0x18, 1));
    // Zhaoxin (Cina, KaiXian): stringa "  Shanghai  ".
    assert_eq!(ident::x86(vendor(b"  Shanghai  "), 0x0007_0B00, 0, true).vendor, "Zhaoxin");
    assert_eq!(ident::x86(vendor(b"CentaurHauls"), 0x0006_06F0, 0, false).isa, Isa::X86);
    assert_eq!(ident::x86(vendor(b"NessunoDiQua"), 0x0006_06F0, 0, true).vendor, "sconosciuto");
}

#[test]
fn produttori_arm_e_altri() {
    // Cortex-A55 (MediaTek, Snapdragon, Exynos usano core Arm): piccolo.
    let a55 = ident::arm(0x412F_D050, true);
    assert_eq!((a55.vendor, a55.name, a55.class), ("Arm", "CORTEX-A55", Class::Efficiency));
    assert_eq!(ident::arm(0x414F_D0B0, true).class, Class::Performance); // Cortex-A76
    // Qualcomm Kryo 4xx Silver.
    let k = ident::arm(0x51DF_8050, true);
    assert_eq!((k.vendor, k.class), ("Qualcomm", Class::Efficiency));
    // Apple M1: Icestorm (E) e Firestorm (P); classe da XNU, nome da Linux.
    let ice = ident::arm(0x6100_0220, true);
    let fire = ident::arm(0x6100_0230, true);
    assert_eq!((ice.vendor, ice.name, ice.class, fire.class), ("Apple", "M1-ICESTORM", Class::Efficiency, Class::Performance));
    // Apple M4 (H16G Donan): solo in XNU.
    assert_eq!(ident::arm(0x6100_0530, true).class, Class::Performance);
    assert_eq!(catalog::apple_part(0x053).unwrap().2, 'P');
    // Cinesi su ARM: Phytium FT-2000+ (dai sorgenti openEuler) e HiSilicon TaiShan (Kunpeng 920).
    assert_eq!(ident::arm(0x701F_6620, true).vendor, "Phytium");
    assert_eq!(ident::arm(0x701F_6620, true).name, "2000PLUS");
    assert_eq!(ident::arm(0x481F_D010, true).name, "TSV110");
    assert_eq!(ident::arm(0x410F_C090, false).isa, Isa::Arm32); // Cortex-A9 a 32 bit
    // PowerPC, LoongArch (Loongson 3A5000 = LA464), RISC-V (T-Head).
    assert!(ident::ppc(0x004E_1202, true).name.starts_with("POWER9"));
    let l = ident::loongarch(0x0014_C010);
    assert_eq!((l.vendor, l.name), ("Loongson", "LA464"));
    assert_eq!(ident::riscv(0x5B7, 0, true).vendor, "THEAD");
    assert!(catalog::microcode("Intel", 0x50654).is_some());
}

#[test]
fn nome_dichiarato() {
    let s = b"  Intel(R) Xeon(R) CPU   \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
    let mut r = [[0u32; 4]; 3];
    for i in 0..12 {
        r[i / 4][i % 4] = u32::from_le_bytes(s[i * 4..i * 4 + 4].try_into().unwrap());
    }
    let mut out = [0u8; 48];
    let n = ident::x86_brand(&r, &mut out);
    assert_eq!(&out[..n], b"Intel(R) Xeon(R) CPU");
}

/// CPUID finto: una CPU Haswell/Skylake (x86-64-v3) senza AVX-512.
fn haswell(leaf: u32, sub: u32) -> [u32; 4] {
    match (leaf, sub) {
        (0, _) => [0xD, 0, 0, 0],
        (1, _) => [0x306C3, 0, 1 | 1 << 1 | 1 << 9 | 1 << 12 | 1 << 13 | 1 << 19 | 1 << 20 | 1 << 22 | 1 << 23 | 1 << 25 | 1 << 26 | 1 << 27 | 1 << 28 | 1 << 29 | 1 << 30, 0x178B_FBFF],
        (7, 0) => [0, 1 << 3 | 1 << 5 | 1 << 8 | 1 << 9, 0, 0],
        (0x8000_0000, _) => [0x8000_0008, 0, 0, 0],
        (0x8000_0001, _) => [0, 0, 1 | 1 << 5, 1 << 29 | 1 << 11 | 1 << 20],
        _ => [0; 4],
    }
}

#[test]
fn istruzioni_x86() {
    let f = X86::from_cpuid(&mut haswell);
    assert_eq!(f.level(), 3);
    for n in ["sse2", "pni", "ssse3", "sse4_2", "avx", "avx2", "fma", "bmi2", "aes", "lm", "nx"] {
        assert!(f.has(n), "{n}");
    }
    assert!(!f.has("avx512f"));
    assert!(f.names().any(|n| n == "avx2") && f.count() > 30);
    // Il sistema non ha acceso lo stato YMM in XCR0: niente AVX, la CPU scende a v2.
    let no_ymm = f.with_xcr0(0b11);
    assert!(!no_ymm.has("avx") && !no_ymm.has("avx2") && !no_ymm.has("fma") && no_ymm.has("sse4_2"));
    assert_eq!(no_ymm.level(), 2);
    // Dipendenze di Linux: AVX2 senza AVX (macchina virtuale mal configurata) è spento.
    let mut broken = |l: u32, s: u32| {
        let mut r = haswell(l, s);
        if l == 1 {
            r[2] &= !(1 << 28);
        }
        r
    };
    let g = X86::from_cpuid(&mut broken);
    assert!(!g.has("avx") && !g.has("avx2"));
    // Impronta e insieme comune.
    assert_ne!(feat::fingerprint(&f.0), feat::fingerprint(&g.0));
    assert!(f.covers(&f.and(&g)) && !g.covers(&f));
}

#[test]
fn istruzioni_arm64() {
    // ISAR0: AES 2 (PMULL), SHA1 1, SHA2 1, CRC32 1, atomiche 2 (LSE), RDM 1, DP 1. PFR0: FP e
    // AdvSIMD 0 (presenti, senza mezza precisione), niente SVE. ISAR1: DPB 1, JSCVT, FCMA, LRCPC.
    let mut r = [0u64; 13];
    r[5] = 2 << 4 | 1 << 8 | 1 << 12 | 1 << 16 | 2 << 20 | 1 << 28 | 1 << 44;
    r[6] = 1 | 1 << 12 | 1 << 16 | 1 << 20;
    let a = Arm64::from_regs(&r);
    for n in ["fp", "asimd", "aes", "pmull", "sha1", "sha2", "crc32", "atomics", "asimdrdm", "asimddp", "dcpop", "lrcpc"] {
        assert!(a.has(n), "{n}");
    }
    assert!(!a.has("sve") && !a.has("fphp") && !a.has("sha512"));
    assert_eq!(a.level(), 83);
    // FP e AdvSIMD assenti (0xF = -1 con segno).
    r[0] = 0xF << 16 | 0xF << 20;
    assert!(!Arm64::from_regs(&r).has("fp"));
    // Estensioni SVE2 senza SVE non contano.
    let mut s = [0u64; 13];
    s[3] = 1;
    assert!(!Arm64::from_regs(&s).has("sve2"));
    s[0] = 1 << 32;
    assert!(Arm64::from_regs(&s).has("sve2"));
}

/// Foglia 0xB di uno Xeon a 2 thread per core e 8 core per pacchetto (shift 1 e 4).
fn xeon(leaf: u32, sub: u32) -> [u32; 4] {
    match (leaf, sub) {
        (0, _) => [0xB, 0, 0, 0],
        (0xB, 0) => [1, 2, 1 << 8, 0],
        (0xB, 1) => [4, 16, 2 << 8 | 1, 0],
        _ => [0; 4],
    }
}

#[test]
fn topologia_x86() {
    let s = topo::x86_shifts(&mut xeon, false);
    assert_eq!((s.smt, s.core, s.pkg), (1, 4, 4));
    // x2APIC 0x13 = pacchetto 1, core (globale) 9, thread 1.
    let l = topo::x86_loc(0x13, &s);
    assert_eq!((l.package, l.core, l.thread), (1, 9, 1));
    // Foglia 0x1F con il die: 2 thread, 4 core per die, 2 die per pacchetto (shift 1, 3, 4).
    let mut die = |leaf: u32, sub: u32| match (leaf, sub) {
        (0, _) => [0x1F, 0, 0, 0],
        (0x1F, 0) => [1, 2, 1 << 8, 0],
        (0x1F, 1) => [3, 8, 2 << 8 | 1, 0],
        (0x1F, 2) => [4, 16, 5 << 8 | 2, 0],
        _ => [0; 4],
    };
    let d = topo::x86_shifts(&mut die, false);
    assert_eq!((d.smt, d.core, d.module, d.pkg), (1, 3, 3, 4));
    assert_eq!(topo::x86_loc(0b1_1010, &d).die, 1);
    assert_eq!(topo::x86_loc(0b1_1010, &d).package, 1);
    // Senza foglie di topologia (Pentium 4 HT): 2 logici, 1 core.
    let mut p4 = |leaf: u32, _: u32| match leaf {
        0 => [2, 0, 0, 0],
        1 => [0xF29, 2 << 16, 0, 1 << 28],
        _ => [0; 4],
    };
    let o = topo::x86_shifts(&mut p4, false);
    assert_eq!((o.smt, o.pkg), (1, 1));
    // AMD senza 0xB: 8 core dalla foglia 0x80000008 (ApicIdCoreIdSize = 3).
    let mut amd = |leaf: u32, _: u32| match leaf {
        0 => [1, 0, 0, 0],
        1 => [0x00A2_0F12, 8 << 16, 0, 1 << 28],
        0x8000_0000 => [0x8000_0008, 0, 0, 0],
        0x8000_0008 => [0, 0, 3 << 12 | 7, 0],
        _ => [0; 4],
    };
    let a = topo::x86_shifts(&mut amd, true);
    assert_eq!((a.smt, a.pkg), (0, 3));
}

#[test]
fn topologia_arm() {
    // Server senza MT: Aff2 = pacchetto, Aff1 = cluster, Aff0 = core.
    let l = topo::arm_loc(0x0001_0203);
    assert_eq!((l.package, l.cluster & 0xFF, l.core & 0xFF, l.thread), (1, 2, 3, 0));
    // Con MT (Neoverse con SMT, Cavium ThunderX2): Aff0 = thread.
    let m = topo::arm_loc(1 << 24 | 0x0001_0302);
    assert_eq!(m.thread, 2);
    assert_eq!(Loc::default().package, 0);
}

fn table(sig: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut t = vec![0u8; 36];
    t[..4].copy_from_slice(sig);
    t.extend_from_slice(body);
    let n = t.len() as u32;
    t[4..8].copy_from_slice(&n.to_le_bytes());
    let s = t.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    t[9] = 0u8.wrapping_sub(s);
    t
}

#[test]
fn numa_da_acpi() {
    // SRAT: APIC 0 e 1 nel nodo 0, x2APIC 0x10 nel nodo 1, una CPU spenta; due zone di RAM.
    let mut b = vec![0u8; 12];
    let apic = |id: u8, node: u8, on: u8| [0, 16, node, id, on, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    b.extend_from_slice(&apic(0, 0, 1));
    b.extend_from_slice(&apic(1, 0, 1));
    b.extend_from_slice(&apic(7, 1, 0));
    let mut x2 = [0u8; 24];
    x2[..2].copy_from_slice(&[2, 24]);
    x2[4] = 1;
    x2[8] = 0x10;
    x2[12] = 1;
    b.extend_from_slice(&x2);
    for (node, base) in [(0u8, 0u64), (1, 1 << 30)] {
        let mut m = [0u8; 40];
        m[..2].copy_from_slice(&[1, 40]);
        m[2] = node;
        m[8..16].copy_from_slice(&base.to_le_bytes());
        m[16..24].copy_from_slice(&(1u64 << 30).to_le_bytes());
        m[28] = 1;
        b.extend_from_slice(&m);
    }
    let mut n = Numa::default();
    assert!(n.parse_srat(&table(b"SRAT", &b)));
    assert_eq!((n.nodes, n.cpu_count()), (2, 3));
    assert_eq!((n.node_of(1), n.node_of(0x10), n.node_of(7)), (0, 1, 0));
    assert_eq!(n.node_of_addr((1 << 30) + 5), Some(1));
    assert_eq!(n.mem_mb(1), 1024);
    // SLIT 2x2: 10 locale, 21 tra i socket.
    let mut s = 2u64.to_le_bytes().to_vec();
    s.extend_from_slice(&[10, 21, 21, 10]);
    assert!(n.parse_slit(&table(b"SLIT", &s)));
    assert_eq!((n.distance(0, 0), n.distance(0, 1)), (10, 21));
    // Somma di controllo sbagliata: rifiutata.
    let mut bad = table(b"SLIT", &s);
    bad[40] ^= 1;
    assert!(!Numa::default().parse_slit(&bad));
}

#[test]
fn madt_conta_le_cpu_accese() {
    use haiku_cpu::numa::madt_cpus;
    let lapic = |id: u8, on: u32| [&[0, 8, id, id][..], &on.to_le_bytes()].concat();
    let x2 = |id: u32, on: u32| [&[9, 16, 0, 0][..], &id.to_le_bytes(), &on.to_le_bytes(), &[0; 4]].concat();
    let t = |e: &[Vec<u8>]| [vec![0; 44], e.concat()].concat();
    // Spenta, solo «accendibile» e di un tipo che non interessa: non contano.
    assert_eq!(madt_cpus(&t(&[lapic(0, 1), lapic(2, 1), lapic(4, 0), lapic(6, 2), vec![1, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]])), 2);
    // La stessa in tutte e due le forme vale una; da 255 in su l'APIC a 8 bit non la chiama.
    assert_eq!(madt_cpus(&t(&[lapic(0, 1), x2(0, 1), x2(130, 1), x2(255, 1), x2(300, 1)])), 2);
    // Tabella rovinata: ci si ferma.
    assert_eq!((madt_cpus(&[]), madt_cpus(&t(&[lapic(0, 1), vec![0, 0, 9, 9]])), madt_cpus(&t(&[lapic(0, 1), vec![0, 80, 1]]))), (0, 1, 1));
}
#[test]
fn core_delle_app_oltre_il_trentadue() {
    use haiku_cpu::apps::Cores;
    let m = 1 << 5 | 1 << 40 | 1 << 63;
    assert_eq!(Cores::from_mask(m).mask(), m);
}
