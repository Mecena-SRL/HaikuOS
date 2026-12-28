//! CPU dal device tree (ARM, RISC-V, PowerPC, LoongArch): nodi `/cpus/cpu@…` (`reg` = MPIDR o
//! hart, `numa-node-id`, `capacity-dmips-mhz`) e `/cpus/cpu-map` (socket, cluster, core, thread).
//! Binding: Documentation/devicetree/bindings/cpu/cpu-topology.txt e arm/cpus.yaml (solo i nomi
//! dei nodi e delle proprietà, che sono l'interfaccia del firmware). Formato FDT: devicetree.org.
use crate::topo::Loc;

pub const MAX_DT_CPUS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct DtCpu {
    pub reg: u64,
    pub phandle: u32,
    pub node: u8,
    /// `capacity-dmips-mhz` grezzo (0 se assente); `cpus` lo riporta a 1024 = il più veloce.
    pub capacity: u16,
    /// Posizione da `cpu-map`, se il device tree la dà.
    pub loc: Option<Loc>,
}

const BEGIN: u32 = 1;
const END: u32 = 2;
const PROP: u32 = 3;
const NOP: u32 = 4;
const DONE: u32 = 9;

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn cstr(b: &[u8], at: usize) -> &[u8] {
    let s = b.get(at..).unwrap_or(&[]);
    &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]
}

/// Numero dopo il prefisso: `socket1` → 1, `cluster12` → 12.
fn idx(name: &[u8], prefix: &[u8]) -> Option<u16> {
    let rest = name.strip_prefix(prefix)?;
    if rest.is_empty() {
        return None;
    }
    rest.iter().try_fold(0u16, |n, &c| c.is_ascii_digit().then(|| n.saturating_mul(10).saturating_add((c - b'0') as u16)))
}

/// Legge le CPU di `dtb` in `out`. Restituisce quante (0 se il blob non è valido o non ha `/cpus`).
pub fn cpus(dtb: &[u8], out: &mut [DtCpu]) -> usize {
    if be32(dtb, 0) != Some(0xD00D_FEED) {
        return 0;
    }
    let (Some(st), Some(strs)) = (be32(dtb, 8), be32(dtb, 12)) else { return 0 };
    let (st, strs) = (st as usize, strs as usize);
    let mut at = st;
    // Pila dei nomi (fino a 8 livelli) e stato.
    let mut stack: [&[u8]; 8] = [&[]; 8];
    let mut depth = 0usize;
    let mut addr_cells = 1u32;
    let mut n = 0usize;
    // Il nodo CPU aperto non sta in `out`: le sue proprietà non sono dell'ultima presa.
    let mut over = false;
    // Posizione in costruzione dentro cpu-map.
    let (mut socket, mut cluster, mut core, mut thread) = (0u16, 0u16, 0u16, 0u8);
    let mut maps: [(u32, Loc); MAX_DT_CPUS] = [(0, Loc::default()); MAX_DT_CPUS];
    let mut nm = 0usize;
    loop {
        let Some(tok) = be32(dtb, at) else { return 0 };
        at += 4;
        match tok {
            BEGIN => {
                let name = cstr(dtb, at);
                at += (name.len() + 4) & !3;
                if depth < stack.len() {
                    stack[depth] = name;
                }
                depth += 1;
                let in_cpus = depth >= 2 && stack[1] == b"cpus";
                if in_cpus && depth == 3 && (name == b"cpu" || name.starts_with(b"cpu@")) {
                    over = n == out.len();
                    if !over {
                        out[n] = DtCpu::default();
                        n += 1;
                    }
                }
                if in_cpus && depth >= 4 && stack[2] == b"cpu-map" {
                    if let Some(i) = idx(name, b"socket") {
                        (socket, cluster, core, thread) = (i, 0, 0, 0);
                    } else if let Some(i) = idx(name, b"cluster") {
                        // Cluster annidati: il numero interno si somma a quello esterno.
                        cluster = if depth > 4 && stack[depth - 2].starts_with(b"cluster") { cluster << 4 | i } else { i };
                        (core, thread) = (0, 0);
                    } else if let Some(i) = idx(name, b"core") {
                        (core, thread) = (i, 0);
                    } else if let Some(i) = idx(name, b"thread") {
                        thread = i as u8;
                    }
                }
            }
            END => {
                if depth == 0 {
                    return 0;
                }
                depth -= 1;
                if depth == 1 && stack[1] == b"cpus" {
                    break;
                }
            }
            PROP => {
                let (Some(len), Some(off)) = (be32(dtb, at), be32(dtb, at + 4)) else { return 0 };
                at += 8;
                let v = dtb.get(at..at + len as usize).unwrap_or(&[]);
                at += (len as usize + 3) & !3;
                let pname = cstr(dtb, strs + off as usize);
                let in_cpus = depth >= 2 && stack[1] == b"cpus";
                if !in_cpus {
                    continue;
                }
                let w = |i: usize| be32(v, i * 4).unwrap_or(0);
                if depth == 2 && pname == b"#address-cells" {
                    addr_cells = w(0);
                } else if depth == 3 && n > 0 && !over && (stack[2] == b"cpu" || stack[2].starts_with(b"cpu@")) {
                    let c = &mut out[n - 1];
                    match pname {
                        b"reg" => c.reg = if addr_cells >= 2 { (w(0) as u64) << 32 | w(1) as u64 } else { w(0) as u64 },
                        b"phandle" | b"linux,phandle" => c.phandle = w(0),
                        b"numa-node-id" => c.node = w(0).min(7) as u8,
                        b"capacity-dmips-mhz" => c.capacity = w(0).min(u16::MAX as u32) as u16,
                        _ => {}
                    }
                } else if depth >= 4 && stack[2] == b"cpu-map" && pname == b"cpu" && nm < maps.len() {
                    // Senza `threadN` il core è il nodo foglia: thread 0.
                    let core_id = socket << 12 | (cluster & 0xF) << 8 | (core & 0xFF);
                    maps[nm] = (w(0), Loc { package: socket, die: 0, cluster: socket << 8 | cluster, core: core_id, thread });
                    nm += 1;
                }
            }
            NOP => {}
            DONE => break,
            _ => return 0,
        }
        if at < st {
            return 0;
        }
    }
    let max = out[..n].iter().map(|c| c.capacity).max().unwrap_or(0);
    for c in out[..n].iter_mut() {
        c.loc = maps[..nm].iter().find(|(p, _)| *p == c.phandle && *p != 0).map(|(_, l)| *l);
        c.capacity = if max == 0 || c.capacity == 0 { 1024 } else { ((c.capacity as u32 * 1024) / max as u32) as u16 };
    }
    n
}
