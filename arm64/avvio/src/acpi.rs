//! ACPI → device tree, per i server Arm (SBBR) che danno solo ACPI. Dalla specifica ACPI 6.5:
//! MADT (CPU e GIC), GTDT (timer), FADT (PSCI), SPCR (console, specifica Microsoft), SRAT (nodi NUMA),
//! PPTT (processori, cluster, core, thread). I dispositivi del DSDT (AML) non si leggono.
use alloc::format;
use alloc::vec::Vec;

use crate::fdt::Fdt;

/// Le tabelle trovate, ognuna intera; vuota se manca.
#[derive(Clone, Copy, Default)]
pub struct Tables<'a> {
    pub madt: &'a [u8],
    pub gtdt: &'a [u8],
    pub fadt: &'a [u8],
    pub spcr: &'a [u8],
    pub srat: &'a [u8],
    pub pptt: &'a [u8],
}

fn le(b: &[u8], at: usize, n: usize) -> Option<u64> {
    b.get(at..at.checked_add(n)?).map(|v| v.iter().rev().fold(0, |s, x| s << 8 | *x as u64))
}

/// La somma dei byte di una tabella ACPI è zero.
pub fn checksum_ok(t: &[u8]) -> bool {
    !t.is_empty() && t.iter().fold(0u8, |s, b| s.wrapping_add(*b)) == 0
}

impl<'a> Tables<'a> {
    /// Mette da parte la tabella `t` se serve ed è sana (firma, lunghezza, somma).
    pub fn add(&mut self, t: &'a [u8]) {
        if !checksum_ok(t) {
            return;
        }
        match t.get(..4) {
            Some(b"APIC") => self.madt = t,
            Some(b"GTDT") => self.gtdt = t,
            Some(b"FACP") => self.fadt = t,
            Some(b"SPCR") => self.spcr = t,
            Some(b"SRAT") => self.srat = t,
            Some(b"PPTT") => self.pptt = t,
            _ => {}
        }
    }
}

/// Voci (tipo, voce intera) di MADT, SRAT e PPTT: un byte di tipo, uno di lunghezza.
fn entries(t: &[u8], first: usize) -> impl Iterator<Item = (usize, u8, &[u8])> {
    let mut at = first;
    core::iter::from_fn(move || {
        let len = *t.get(at + 1)? as usize;
        let e = t.get(at..at + len).filter(|e| e.len() >= 2)?;
        at += len;
        Some((at - len, e[0], e))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cpu {
    uid: u32,
    mpidr: u64,
    node: u32,
    /// (processore, cluster, core, thread) dalla PPTT.
    place: Option<(u32, u32, u32, u32)>,
}

/// Le CPU accese (o accendibili) della MADT.
fn cpus(t: &Tables) -> Vec<Cpu> {
    let mut v: Vec<Cpu> = entries(t.madt, 44)
        .filter(|e| e.1 == 0xB)
        .filter_map(|(_, _, e)| {
            let on = le(e, 12, 4)? & (1 | 1 << 3) != 0;
            on.then_some(Cpu { uid: le(e, 8, 4)? as u32, mpidr: le(e, 68, 8)? & 0xFF_00FF_FFFF, node: 0, place: None })
        })
        .collect();
    // SRAT tipo 3: nodo NUMA per numero ACPI della CPU.
    for (_, _, e) in entries(t.srat, 48).filter(|e| e.1 == 3) {
        let (Some(node), Some(uid), Some(on)) = (le(e, 2, 4), le(e, 6, 4), le(e, 10, 4)) else { continue };
        v.iter_mut().filter(|c| on & 1 != 0 && c.uid as u64 == uid).for_each(|c| c.node = node as u32);
    }
    places(t.pptt, &mut v);
    v
}

/// Posizione delle CPU dalla PPTT: un albero di nodi, dalla CPU logica al processore fisico.
fn places(pptt: &[u8], v: &mut [Cpu]) {
    const PACKAGE: u64 = 1;
    const UID_OK: u64 = 1 << 1;
    const THREAD: u64 = 1 << 2;
    const LEAF: u64 = 1 << 3;
    // (posizione nella tabella, flag, padre, numero ACPI)
    let nodes: Vec<(u64, u64, u64, u64)> = entries(pptt, 36)
        .filter(|e| e.1 == 0)
        .filter_map(|(at, _, e)| Some((at as u64, le(e, 4, 4)?, le(e, 8, 4)?, le(e, 12, 4)?)))
        .collect();
    let find = |at: u64| nodes.iter().find(|n| n.0 == at);
    // Numeri piccoli e in fila, nell'ordine in cui si incontrano: prima dentro chi.
    let mut seen: Vec<(u64, u64, u32)> = Vec::new();
    let mut num = |inside: u64, what: u64| {
        if let Some(s) = seen.iter().find(|s| s.0 == inside && s.1 == what) {
            return s.2;
        }
        let n = seen.iter().filter(|s| s.0 == inside).count() as u32;
        seen.push((inside, what, n));
        n
    };
    for c in v.iter_mut() {
        // Foglia: lo dice il flag (ACPI 6.3) o il fatto che nessuno l'ha per padre.
        let leaf = nodes.iter().find(|n| n.1 & UID_OK != 0 && n.3 == c.uid as u64 && (n.1 & LEAF != 0 || !nodes.iter().any(|m| m.2 == n.0)));
        let Some(leaf) = leaf else { continue };
        let core = if leaf.1 & THREAD != 0 { find(leaf.2).unwrap_or(leaf) } else { leaf };
        // Su fino al processore; il figlio diretto del processore, se non è il core, è il cluster.
        let (mut up, mut cluster, mut steps) = (core, core, 0);
        while up.1 & PACKAGE == 0 && steps < 16 {
            let Some(p) = find(up.2) else { break };
            (cluster, up, steps) = (up, p, steps + 1);
        }
        if up.1 & PACKAGE == 0 {
            continue;
        }
        let place_cluster = if cluster.0 == core.0 { up.0 } else { cluster.0 };
        // Chiavi: 0 = la macchina; `at << 2 | 1` = i cluster di un processore; `| 2` = i core di un
        // cluster; `| 3` = i thread di un core.
        let socket = num(0, up.0);
        let cl = num(up.0 << 2 | 1, place_cluster);
        let co = num(place_cluster << 2 | 2, core.0);
        c.place = Some((socket, cl, co, num(core.0 << 2 | 3, leaf.0)));
    }
}

/// Interrupt del device tree per il numero GSIV `n`: PPI da 16 a 31, SPI da 32; a livello alto.
fn irq(n: u64) -> [u32; 3] {
    match n {
        16..=31 => [1, n as u32 - 16, 4],
        _ => [0, (n as u32).wrapping_sub(32), 4],
    }
}

/// Zona per i ridistributori quando la MADT li dà CPU per CPU: due pagine da 64 KB l'uno.
const REDIST: u64 = 0x2_0000;
/// Zone di RAM che il kernel tiene in conto (`haiku_mk::fdt::Board::ram`).
const RAMS: usize = 16;

/// Costruisce il device tree. `ram`: zone (inizio, byte) dalla mappa di memoria UEFI, in ordine.
/// `None` se dalle tabelle non escono CPU e GIC.
pub fn device_tree(t: &Tables, ram: &[(u64, u64)]) -> Option<Vec<u8>> {
    let cpus = cpus(t);
    if cpus.is_empty() {
        return None;
    }
    let dist = entries(t.madt, 44).find(|e| e.1 == 0xC)?.2;
    let gicd = le(dist, 8, 8)?;
    let gicc = |at| entries(t.madt, 44).filter(|e| e.1 == 0xB).filter_map(move |e| le(e.2, at, 8)).filter(|a| *a != 0);
    // Ridistributori: zone intere (tipo 0xE), se no quello di ogni CPU, uniti quando sono in fila.
    let mut redist: Vec<(u64, u64)> = entries(t.madt, 44).filter(|e| e.1 == 0xE).filter_map(|e| Some((le(e.2, 4, 8)?, le(e.2, 12, 4)?))).collect();
    if redist.is_empty() {
        let mut one: Vec<u64> = gicc(60).collect();
        one.sort_unstable();
        one.dedup();
        for a in one {
            match redist.last_mut() {
                Some(l) if l.0 + l.1 == a => l.1 += REDIST,
                _ => redist.push((a, REDIST)),
            }
        }
    }
    // Versione dichiarata (0 = non detta): senza ridistributori non è una v3.
    let v3 = !redist.is_empty() && !matches!(le(dist, 20, 1), Some(1 | 2));

    // Le zone più grandi, poi di nuovo in ordine di indirizzo.
    let mut ram = ram.to_vec();
    ram.sort_unstable_by_key(|r| core::cmp::Reverse(r.1));
    ram.truncate(RAMS);
    ram.sort_unstable();

    let mut f = Fdt::default();
    f.node("", |f| {
        f.cells("#address-cells", &[2]);
        f.cells("#size-cells", &[2]);
        f.text("compatible", "haikuos,acpi");
        f.cells("interrupt-parent", &[1]);
        f.node("memory", |f| {
            f.text("device_type", "memory");
            f.wide("reg", &ram.iter().flat_map(|r| [r.0, r.1]).collect::<Vec<_>>());
        });
        let flags = le(t.fadt, 129, 2).unwrap_or(0);
        if flags & 1 != 0 {
            f.node("psci", |f| {
                f.text("compatible", "arm,psci-1.0");
                f.text("method", if flags & 2 != 0 { "hvc" } else { "smc" });
            });
        }
        f.node("cpus", |f| {
            f.cells("#address-cells", &[2]);
            f.cells("#size-cells", &[0]);
            cpu_map(f, &cpus);
            for (i, c) in cpus.iter().enumerate() {
                f.node(&format!("cpu@{:x}", c.mpidr), |f| {
                    f.text("device_type", "cpu");
                    f.wide("reg", &[c.mpidr]);
                    f.text("enable-method", "psci");
                    f.cells("numa-node-id", &[c.node]);
                    f.cells("phandle", &[PHANDLE + i as u32]);
                });
            }
        });
        f.node(&format!("interrupt-controller@{gicd:x}"), |f| {
            f.text("compatible", if v3 { "arm,gic-v3" } else { "arm,gic-400" });
            f.cells("#interrupt-cells", &[3]);
            f.bytes("interrupt-controller", &[]);
            f.cells("phandle", &[1]);
            let mut reg = alloc::vec![gicd, 0x1_0000];
            if v3 {
                f.cells("#redistributor-regions", &[redist.len() as u32]);
                redist.iter().for_each(|r| reg.extend([r.0, r.1]));
            } else {
                reg.extend(gicc(32).next().map_or([0, 0], |a| [a, 0x2000]));
            }
            f.wide("reg", &reg);
        });
        f.node("timer", |f| {
            f.text("compatible", "arm,armv8-timer");
            // Sicuro, non sicuro, virtuale, hypervisor: nella GTDT ogni 8 byte da 48.
            let v: Vec<u32> = [48, 56, 64, 72].iter().flat_map(|&at| irq(le(t.gtdt, at, 4).filter(|n| *n >= 16).unwrap_or(27))).collect();
            f.cells("interrupts", &v);
        });
        console(f, t.spcr);
    });
    Some(f.done())
}

/// Primo `phandle` delle CPU (1 è il GIC).
const PHANDLE: u32 = 0x100;

/// `/cpus/cpu-map`: processori, cluster, core, thread. Solo se la PPTT dice dove stanno tutte.
fn cpu_map(f: &mut Fdt, cpus: &[Cpu]) {
    if cpus.iter().any(|c| c.place.is_none()) {
        return;
    }
    let mut v: Vec<_> = cpus.iter().enumerate().filter_map(|(i, c)| Some((c.place?, PHANDLE + i as u32))).collect();
    v.sort_unstable();
    let threads = v.iter().any(|(p, _)| p.3 > 0);
    f.node("cpu-map", |f| {
        for s in v.chunk_by(|a, b| a.0 .0 == b.0 .0) {
            f.node(&format!("socket{}", s[0].0 .0), |f| {
                for cl in s.chunk_by(|a, b| a.0 .1 == b.0 .1) {
                    f.node(&format!("cluster{}", cl[0].0 .1), |f| {
                        for co in cl.chunk_by(|a, b| a.0 .2 == b.0 .2) {
                            f.node(&format!("core{}", co[0].0 .2), |f| {
                                for (p, cpu) in co {
                                    if threads {
                                        f.node(&format!("thread{}", p.3), |f| f.cells("cpu", &[*cpu]));
                                    } else {
                                        f.cells("cpu", &[*cpu]);
                                    }
                                }
                            });
                        }
                    });
                }
            });
        }
    });
}

/// La console della SPCR, se è in memoria e di un tipo che il kernel conosce.
fn console(f: &mut Fdt, t: &[u8]) {
    let (Some(kind), Some(0), Some(bits), Some(access), Some(base)) = (le(t, 36, 1), le(t, 40, 1), le(t, 41, 1), le(t, 43, 1), le(t, 44, 8)) else { return };
    let compat = match kind {
        0x00 | 0x01 | 0x12 => "ns16550a",
        0x03 => "arm,pl011",
        0x0D | 0x0E => "arm,sbsa-uart",
        _ => return,
    };
    if base == 0 {
        return;
    }
    let name = format!("serial@{base:x}");
    f.node(&name, |f| {
        f.text("compatible", compat);
        f.wide("reg", &[base, 0x1000]);
        if compat == "ns16550a" {
            // Registri larghi 32 bit: uno ogni quattro byte.
            f.cells("reg-shift", &[if bits == 32 { 2 } else { 0 }]);
            f.cells("reg-io-width", &[if access == 3 { 4 } else { 1 }]);
        }
        // Bit 3 del tipo: il numero per il GIC è quello a 32 bit.
        if let (Some(1..), Some(n @ 32..)) = (le(t, 52, 1).map(|k| k & 1 << 3), le(t, 54, 4)) {
            f.cells("interrupts", &irq(n));
        }
    });
    f.node("chosen", |f| f.text("stdout-path", &format!("/{name}")));
}

/// Tipi di memoria UEFI che, usciti dal firmware, sono RAM libera: codice e dati del caricatore e dei
/// servizi d'avvio, memoria convenzionale.
pub fn is_ram(kind: u32) -> bool {
    matches!(kind, 1..=4 | 7)
}

/// Aggiunge una zona (la mappa UEFI è quasi sempre in ordine) unendola alla precedente se è in fila.
pub fn add_ram(v: &mut Vec<(u64, u64)>, start: u64, len: u64) {
    match v.last_mut() {
        Some(l) if l.0 + l.1 == start => l.1 += len,
        _ => v.push((start, len)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use haiku_cpu::dt::{cpus as dt_cpus, DtCpu};
    use haiku_mk::fdt::{board, Uart, UartKind};

    /// Tabella con firma, corpo da `36`, lunghezza e somma giuste.
    fn table(sig: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut t = vec![0u8; 36];
        t[..4].copy_from_slice(sig);
        t.extend_from_slice(body);
        let n = t.len() as u32;
        t[4..8].copy_from_slice(&n.to_le_bytes());
        t[9] = 0u8.wrapping_sub(t.iter().fold(0, |s: u8, b| s.wrapping_add(*b)));
        t
    }
    fn put(b: &mut [u8], at: usize, v: u64, n: usize) {
        b[at..at + n].copy_from_slice(&v.to_le_bytes()[..n]);
    }
    fn gicc(uid: u32, mpidr: u64, flags: u32, gicr: u64) -> Vec<u8> {
        let mut e = vec![0u8; 80];
        (e[0], e[1]) = (0xB, 80);
        put(&mut e, 8, uid as u64, 4);
        put(&mut e, 12, flags as u64, 4);
        put(&mut e, 32, 0x2C00_0000, 8);
        put(&mut e, 60, gicr, 8);
        put(&mut e, 68, mpidr, 8);
        e
    }
    fn gicd(base: u64, ver: u8) -> Vec<u8> {
        let mut e = vec![0u8; 24];
        (e[0], e[1], e[20]) = (0xC, 24, ver);
        put(&mut e, 8, base, 8);
        e
    }
    fn node(flags: u32, parent: u32, uid: u32) -> Vec<u8> {
        let mut e = vec![0u8; 20];
        e[1] = 20;
        put(&mut e, 4, flags as u64, 4);
        put(&mut e, 8, parent as u64, 4);
        put(&mut e, 12, uid as u64, 4);
        e
    }

    /// Server a due processori, due core con due thread l'uno, due nodi NUMA, 16550, una CPU spenta.
    fn server() -> [Vec<u8>; 6] {
        let mut madt = vec![0u8; 8];
        for i in 0..8u32 {
            // Thread in Aff0, core in Aff1, processore in Aff3.
            let mpidr = (i as u64 / 4) << 32 | (i as u64 / 2 % 2) << 8 | i as u64 % 2;
            madt.extend(gicc(i + 10, mpidr, 1, 0x4010_0000 + (i as u64 / 4) * 0x1000_0000 + (i as u64 % 4) * REDIST));
        }
        madt.extend(gicc(99, 0x9900, 0, 0));
        madt.extend(gicd(0x4000_0000, 3));
        let mut gtdt = vec![0u8; 60];
        for (at, n) in [(48, 29), (56, 30), (64, 27), (72, 26)] {
            put(&mut gtdt, at - 36, n, 4);
        }
        let mut fadt = vec![0u8; 240];
        put(&mut fadt, 129 - 36, 1, 2);
        let mut spcr = vec![0u8; 44];
        spcr[36 - 36] = 0x12;
        (spcr[41 - 36], spcr[43 - 36], spcr[52 - 36]) = (32, 3, 8);
        put(&mut spcr, 44 - 36, 0x1260_0000, 8);
        put(&mut spcr, 54 - 36, 70, 4);
        let mut srat = vec![0u8; 12];
        for i in 0..8u32 {
            let mut e = vec![0u8; 18];
            (e[0], e[1]) = (3, 18);
            put(&mut e, 2, i as u64 / 4, 4);
            put(&mut e, 6, i as u64 + 10, 4);
            put(&mut e, 10, 1, 4);
            srat.extend(e);
        }
        let mut pptt = Vec::new();
        for s in 0..2u32 {
            let sock = 36 + pptt.len() as u32;
            pptt.extend(node(1, 0, 0));
            for c in 0..2u32 {
                let core = 36 + pptt.len() as u32;
                pptt.extend(node(0, sock, 0));
                for t in 0..2u32 {
                    pptt.extend(node(2 | 4 | 8, core, 10 + s * 4 + c * 2 + t));
                }
            }
        }
        [table(b"APIC", &madt), table(b"GTDT", &gtdt), table(b"FACP", &fadt), table(b"SPCR", &spcr), table(b"SRAT", &srat), table(b"PPTT", &pptt)]
    }

    #[test]
    fn server_a_due_processori() {
        let raw = server();
        let mut t = Tables::default();
        raw.iter().for_each(|x| t.add(x));
        let dt = device_tree(&t, &[(0x8000_0000, 1 << 30), (0x80_0000_0000, 1 << 35)]).unwrap();
        // Lo leggono gli stessi lettori del kernel.
        let b = board(&dt).unwrap();
        assert_eq!(&b.ram[..], [(0x8000_0000, 1 << 30), (0x80_0000_0000, 1 << 35)]);
        let g = b.gic.unwrap();
        assert_eq!((g.v3, g.dist.0), (true, 0x4000_0000));
        assert_eq!(&g.cpu[..], [(0x4010_0000, 4 * REDIST), (0x5010_0000, 4 * REDIST)]);
        assert_eq!(b.uart, Some(Uart { kind: UartKind::Ns16550 { shift: 2, width: 4 }, base: 0x1260_0000, irq: 70 }));
        assert_eq!((b.timer, b.psci_smc), (Some(27), Some(true)));
        let mut c = [DtCpu::default(); 16];
        assert_eq!(dt_cpus(&dt, &mut c), 8); // quella spenta non c'è
        let l: Vec<_> = c[..8].iter().map(|c| (c.reg, c.node, c.loc.unwrap())).collect();
        assert_eq!((l[5].0, l[5].1), (1 << 32 | 1, 1));
        assert_eq!((l[0].2.package, l[3].2.package, l[4].2.package), (0, 0, 1));
        assert_eq!((l[0].2.core, l[0].2.thread, l[1].2.thread), (l[1].2.core, 0, 1));
        assert_ne!(l[1].2.core, l[2].2.core);
    }

    #[test]
    fn gic_v2_e_tabelle_mancanti() {
        let mut m = vec![0u8; 8];
        m.extend(gicc(0, 0, 1, 0));
        m.extend(gicd(0x2C01_0000, 2));
        let m = table(b"APIC", &m);
        let mut t = Tables::default();
        t.add(&m);
        let b = board(&device_tree(&t, &[(0, 1 << 28)]).unwrap()).unwrap();
        let g = b.gic.unwrap();
        assert_eq!((g.v3, &g.cpu[..]), (false, &[(0x2C00_0000, 0x2000)][..]));
        assert_eq!((b.uart, b.timer, b.psci_smc), (None, Some(27), None));
        assert!(device_tree(&Tables::default(), &[(0, 1 << 28)]).is_none());
        // Somma sbagliata: la tabella non si usa.
        let mut bad = m.clone();
        bad[50] ^= 1;
        let mut t = Tables::default();
        t.add(&bad);
        assert!(t.madt.is_empty());
    }

    #[test]
    fn tabelle_rotte() {
        // Tagliate o con un byte cambiato (somma saltata apposta): mai un panico, mai senza fine.
        let raw = server();
        let all = |r: &[Vec<u8>]| Tables { madt: &r[0], gtdt: &r[1], fadt: &r[2], spcr: &r[3], srat: &r[4], pptt: &r[5] }.go();
        for k in 0..6 {
            for i in 0..raw[k].len() {
                let mut r = raw.clone();
                r[k].truncate(i);
                all(&r);
                let mut r = raw.clone();
                r[k][i] ^= 0xFF;
                all(&r);
            }
        }
    }

    impl Tables<'_> {
        fn go(&self) {
            if let Some(d) = device_tree(self, &[(0, 1 << 30)]) {
                board(&d).unwrap();
            }
        }
    }

    #[test]
    fn ram_dalla_mappa_uefi() {
        let mut v = Vec::new();
        for (kind, start, len) in [(7, 0, 0x1000), (4, 0x1000, 0x1000), (6, 0x2000, 0x1000), (2, 0x3000, 0x5000), (0, 0x9000, 0x1000)] {
            if is_ram(kind) {
                add_ram(&mut v, start, len);
            }
        }
        assert_eq!(v, [(0, 0x2000), (0x3000, 0x5000)]); // servizi del firmware e riservate restano fuori
    }
}
