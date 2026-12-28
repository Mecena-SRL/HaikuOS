//! Device tree delle CPU (cpu-map, NUMA, capacità) e prova d'avvio comune ai due kernel.

use haiku_cpu::boot;
use haiku_cpu::dt::{cpus, DtCpu};
use haiku_cpu::fed::Federation;
use haiku_cpu::ident::Class;
use haiku_cpu::pkg::CpuMk;
use haiku_cpu::topo::{Cpu, Loc, Topology};
use haiku_mk::chan::Chan;

/// FDT minimo: struttura e stringhe, come lo scrive il firmware.
struct Fdt {
    st: Vec<u8>,
    strs: Vec<u8>,
}

impl Fdt {
    fn new() -> Self {
        Fdt { st: Vec::new(), strs: Vec::new() }
    }
    fn tok(&mut self, t: u32) {
        self.st.extend_from_slice(&t.to_be_bytes());
    }
    fn begin(&mut self, name: &str) -> &mut Self {
        self.tok(1);
        self.st.extend_from_slice(name.as_bytes());
        self.st.push(0);
        while !self.st.len().is_multiple_of(4) {
            self.st.push(0);
        }
        self
    }
    fn end(&mut self) -> &mut Self {
        self.tok(2);
        self
    }
    fn prop(&mut self, name: &str, cells: &[u32]) -> &mut Self {
        let off = self.strs.len() as u32;
        self.strs.extend_from_slice(name.as_bytes());
        self.strs.push(0);
        self.tok(3);
        self.tok(cells.len() as u32 * 4);
        self.tok(off);
        for c in cells {
            self.tok(*c);
        }
        self
    }
    fn blob(mut self) -> Vec<u8> {
        self.tok(9);
        let st_off = 40u32;
        let strs_off = st_off + self.st.len() as u32;
        let mut b = Vec::new();
        for v in [0xD00D_FEEDu32, strs_off + self.strs.len() as u32, st_off, strs_off, 0, 17, 16, 0, self.strs.len() as u32, self.st.len() as u32] {
            b.extend_from_slice(&v.to_be_bytes());
        }
        b.extend_from_slice(&self.st);
        b.extend_from_slice(&self.strs);
        b
    }
}

/// Come QEMU virt con `-smp 8,sockets=2,cores=2,threads=2` e due nodi NUMA.
fn qemu_like() -> Vec<u8> {
    let mut f = Fdt::new();
    f.begin("").prop("#address-cells", &[2]).begin("cpus").prop("#address-cells", &[1]).prop("#size-cells", &[0]);
    f.begin("cpu-map");
    let mut ph = 0x8008;
    for s in 0..2 {
        f.begin(&format!("socket{s}")).begin("cluster0");
        for c in 0..2 {
            f.begin(&format!("core{c}"));
            for t in 0..2 {
                f.begin(&format!("thread{t}")).prop("cpu", &[ph]).end();
                ph -= 1;
            }
            f.end();
        }
        f.end().end();
    }
    f.end();
    for i in 0..8u32 {
        f.begin(&format!("cpu@{i}")).prop("phandle", &[0x8008 - i]).prop("numa-node-id", &[i / 4]).prop("reg", &[i]).end();
    }
    f.end().begin("memory@40000000").prop("reg", &[0, 0x4000_0000, 0, 0x1000_0000]).end().end();
    f.blob()
}

#[test]
fn device_tree_qemu() {
    let b = qemu_like();
    let mut out = [DtCpu::default(); 16];
    let n = cpus(&b, &mut out);
    assert_eq!(n, 8);
    assert_eq!(out[0].reg, 0);
    assert_eq!(out[5].node, 1);
    // Con meno posti che CPU, quelle in più non toccano l'ultima presa.
    let mut few = [DtCpu::default(); 3];
    assert_eq!((cpus(&b, &mut few), &few[..]), (3, &out[..3]));
    let l0 = out[0].loc.unwrap();
    let l1 = out[1].loc.unwrap();
    let l4 = out[4].loc.unwrap();
    // cpu@0 e cpu@1: stesso core, thread 0 e 1; cpu@4 nel secondo socket.
    assert_eq!((l0.package, l0.thread, l1.thread), (0, 0, 1));
    assert_eq!(l0.core, l1.core);
    assert_eq!(l4.package, 1);
    assert_ne!(l4.core, l0.core);
    assert!(out[..n].iter().all(|c| c.capacity == 1024));
}

#[test]
fn device_tree_big_little() {
    // Telefono: 4 core piccoli (capacità 485) e 4 grandi (1024) in due cluster, senza thread.
    let mut f = Fdt::new();
    f.begin("").begin("cpus").prop("#address-cells", &[2]).begin("cpu-map");
    for cl in 0..2u32 {
        f.begin(&format!("cluster{cl}"));
        for c in 0..4u32 {
            f.begin(&format!("core{c}")).prop("cpu", &[1 + cl * 4 + c]).end();
        }
        f.end();
    }
    f.end();
    for i in 0..8u32 {
        let r = ((i / 4) << 8) | (i % 4);
        f.begin(&format!("cpu@{r:x}")).prop("reg", &[0, r]).prop("phandle", &[1 + i]).prop("capacity-dmips-mhz", &[if i < 4 { 485 } else { 1024 }]).end();
    }
    f.end().end();
    let b = f.blob();
    let mut out = [DtCpu::default(); 16];
    assert_eq!(cpus(&b, &mut out), 8);
    assert_eq!(out[4].reg, 0x100);
    assert_eq!(out[0].capacity, 485);
    assert_eq!(out[7].capacity, 1024);
    let (a, z) = (out[0].loc.unwrap(), out[7].loc.unwrap());
    assert_eq!((a.package, z.package), (0, 0));
    assert_ne!(a.cluster, z.cluster);
    // Blob rovinati: nessuna CPU, nessun panico.
    assert_eq!(cpus(&b[..30], &mut out), 0);
    assert_eq!(cpus(&[0u8; 64], &mut out), 0);
    let mut bad = b.clone();
    bad[44] = 7;
    let _ = cpus(&bad, &mut out);
}

fn machine(pkgs: u16, cores: u16, smt: u8) -> Topology {
    let mut t = Topology::new();
    let mut id = 0;
    for p in 0..pkgs {
        for c in 0..cores {
            for th in 0..smt {
                t.add(Cpu { id, hwid: id as u64, loc: Loc { package: p, die: 0, cluster: p, core: p * cores + c, thread: th }, class: Class::Uniform, capacity: 1024, node: p as u8, isa_fp: 7 });
                id += 1;
            }
        }
    }
    t
}

#[test]
fn prova_d_avvio() {
    for (pkgs, cores, smt) in [(2, 2, 2), (2, 4, 1), (4, 2, 1), (1, 4, 1)] {
        let t = machine(pkgs, cores, smt);
        let (p, n) = t.packages();
        let mut links: Vec<Chan<CpuMk, 32, 2>> = p[..n].iter().map(|&p| Chan::new(CpuMk::new(&t, p))).collect();
        let mut fed = Federation::new();
        fed.join(&mut links);
        let mut seen = 0;
        let c = boot::run(&mut fed, &mut links, t.len() as u16, &mut |placed| {
            seen = placed.len();
            true
        });
        assert!(c.place_ok(), "{pkgs}x{cores}x{smt}: {c:?}");
        assert_eq!(seen, c.heavy as usize);
        assert!(c.monolith && c.threads >= 1);
        assert!(c.fault_ok() && c.closed, "{c:?}");
        assert_eq!(c.victim.is_some(), pkgs >= 2);
        if pkgs >= 2 {
            assert_eq!(c.waiting, 0, "{c:?}");
        }
    }
}

#[test]
fn righe_di_avvio() {
    let t = machine(2, 2, 2);
    let (p, n) = t.packages();
    let mut links: Vec<Chan<CpuMk, 32, 2>> = p[..n].iter().map(|&p| Chan::new(CpuMk::new(&t, p))).collect();
    let mut fed = Federation::new();
    fed.join(&mut links);
    let mut s = String::new();
    boot::describe(&fed, 2, &|n| 512 + n as u64, &mut |x| s.push_str(x));
    let c = boot::run(&mut fed, &mut links, 8, &mut |_| true);
    boot::report(&c, &mut |x| s.push_str(x));
    boot::hex(0x55, &mut |x| s.push_str(x));
    boot::dec(0, &mut |x| s.push_str(x));
    assert!(s.contains("[cpu] 2 pacchetti, 8 CPU logiche, 4 core fisici, nodi NUMA 2, istruzioni uguali\n"), "{s}");
    assert!(s.contains("[cpu] pacchetto 1: 4 logiche, 2 core, nodo 1, 513 MB\n"), "{s}");
    assert!(s.contains("[cpu] ok: 2 lavori pesanti su 2 pacchetti, calcolati sui core scelti\n"), "{s}");
    assert!(s.contains("[cpu] ok: pacchetto "), "{s}");
    assert!(s.ends_with("risorse libere\n0x550"), "{s}");
}
