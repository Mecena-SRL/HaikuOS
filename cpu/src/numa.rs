//! NUMA dalle tabelle ACPI: SRAT (a quale nodo appartiene ogni CPU e ogni zona di RAM) e SLIT
//! (distanza tra i nodi, 10 = locale). Su due socket ogni socket ha di solito la sua RAM: un lavoro
//! che usa la RAM dell'altro socket paga la distanza (tipico 20-32 contro 10, **da verificare**).
//! Formato: specifica ACPI 6.5, 5.2.16 (SRAT) e 5.2.17 (SLIT). Solo lettura di byte.

pub const MAX_NODES: usize = 8;
const MAX_ITEMS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mem {
    pub base: u64,
    pub len: u64,
    pub node: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct Numa {
    /// (ID APIC/x2APIC o UID ACPI del GICC, nodo) per ogni CPU abilitata.
    cpus: [(u32, u8); MAX_ITEMS],
    ncpu: usize,
    mem: [Mem; 16],
    nmem: usize,
    /// Distanze; 0 = sconosciuta (si usa 10 sul nodo stesso e 20 altrove).
    dist: [[u8; MAX_NODES]; MAX_NODES],
    pub nodes: u8,
}

impl Default for Numa {
    fn default() -> Self {
        Numa { cpus: [(0, 0); MAX_ITEMS], ncpu: 0, mem: [Mem { base: 0, len: 0, node: 0 }; 16], nmem: 0, dist: [[0; MAX_NODES]; MAX_NODES], nodes: 1 }
    }
}

fn u32at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn u64at(b: &[u8], i: usize) -> u64 {
    u32at(b, i) as u64 | (u32at(b, i + 4) as u64) << 32
}

/// Somma dei byte di una tabella ACPI: deve fare 0.
pub fn checksum_ok(t: &[u8]) -> bool {
    t.iter().fold(0u8, |a, b| a.wrapping_add(*b)) == 0
}

impl Numa {
    /// Legge la SRAT (intera, con l'intestazione di 36 byte). Voci non abilitate ignorate.
    pub fn parse_srat(&mut self, t: &[u8]) -> bool {
        if t.len() < 48 || &t[..4] != b"SRAT" || !checksum_ok(t) {
            return false;
        }
        let len = (u32at(t, 4) as usize).min(t.len());
        let mut o = 48;
        let mut top = 0u32;
        while o + 2 <= len {
            let (kind, l) = (t[o], t[o + 1] as usize);
            if l < 2 || o + l > len {
                break;
            }
            let e = &t[o..o + l];
            let (id, node, on) = match (kind, l) {
                // Processore con APIC locale: dominio = byte 2 | byte 9..12 << 8.
                (0, 16) => (Some(e[3] as u32), e[2] as u32 | (u32at(e, 8) & 0xFF_FFFF00) , u32at(e, 4) & 1 != 0),
                // x2APIC.
                (2, 24) => (Some(u32at(e, 8)), u32at(e, 4), u32at(e, 12) & 1 != 0),
                // GICC (ARM): UID del processore ACPI.
                (3, 18) => (Some(u32at(e, 6)), u32at(e, 2), u32at(e, 10) & 1 != 0),
                // Memoria.
                (1, 40) => {
                    if u32at(e, 28) & 1 != 0 && self.nmem < 16 {
                        self.mem[self.nmem] = Mem { base: u64at(e, 8), len: u64at(e, 16), node: (u32at(e, 2) as usize % MAX_NODES) as u8 };
                        self.nmem += 1;
                        top = top.max(u32at(e, 2));
                    }
                    (None, 0, false)
                }
                _ => (None, 0, false),
            };
            if let (Some(id), true) = (id, on) {
                if self.ncpu < MAX_ITEMS {
                    self.cpus[self.ncpu] = (id, (node as usize % MAX_NODES) as u8);
                    self.ncpu += 1;
                    top = top.max(node);
                }
            }
            o += l;
        }
        self.nodes = (top as usize + 1).min(MAX_NODES) as u8;
        true
    }

    /// Legge la SLIT: matrice `n x n` di byte dopo il conteggio a 64 bit.
    pub fn parse_slit(&mut self, t: &[u8]) -> bool {
        if t.len() < 44 || &t[..4] != b"SLIT" || !checksum_ok(t) {
            return false;
        }
        let n = u64at(t, 36) as usize;
        if 44 + n * n > t.len() {
            return false;
        }
        for i in 0..n.min(MAX_NODES) {
            for j in 0..n.min(MAX_NODES) {
                self.dist[i][j] = t[44 + i * n + j];
            }
        }
        self.nodes = self.nodes.max(n.min(MAX_NODES) as u8);
        true
    }

    /// Nodo di una CPU per ID hardware; 0 se la SRAT non la elenca (macchina senza NUMA).
    pub fn node_of(&self, hwid: u32) -> u8 {
        self.cpus[..self.ncpu].iter().find(|c| c.0 == hwid).map(|c| c.1).unwrap_or(0)
    }

    /// Nodo di un indirizzo fisico.
    pub fn node_of_addr(&self, pa: u64) -> Option<u8> {
        self.mem[..self.nmem].iter().find(|m| pa >= m.base && pa - m.base < m.len).map(|m| m.node)
    }

    pub fn mem(&self) -> &[Mem] {
        &self.mem[..self.nmem]
    }

    /// RAM di un nodo in MB.
    pub fn mem_mb(&self, node: u8) -> u64 {
        self.mem().iter().filter(|m| m.node == node).map(|m| m.len >> 20).sum()
    }

    pub fn distance(&self, a: u8, b: u8) -> u8 {
        let d = self.dist[(a as usize) % MAX_NODES][(b as usize) % MAX_NODES];
        match d {
            0 if a == b => 10,
            0 => 20,
            d => d,
        }
    }

    /// Nodi elencati, per i test e il registro.
    pub fn cpu_count(&self) -> usize {
        self.ncpu
    }

    /// Imposta una distanza (device tree `distance-map`).
    pub fn set_distance(&mut self, a: u8, b: u8, d: u8) {
        self.dist[(a as usize) % MAX_NODES][(b as usize) % MAX_NODES] = d;
        self.nodes = self.nodes.max(a.max(b) + 1);
    }
}

/// CPU accese secondo la MADT (tabella ACPI "APIC"), quella di avvio compresa: quante ne risponderanno.
/// Solo quelle che un APIC a 8 bit sa indirizzare (numero sotto 255), ognuna una volta. 0 se non c'è.
pub fn madt_cpus(t: &[u8]) -> usize {
    let mut on = [0u64; 4];
    let mut b = t.get(44..).unwrap_or(&[]);
    while b.len() >= 2 {
        let Some(e) = b.get(..b[1] as usize).filter(|e| e.len() >= 2) else { break };
        let u32at = |i: usize| e.get(i..i + 4).map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
        let (id, flags) = match (e[0], e.len()) {
            (0, 8..) => (e[3] as u32, u32at(4)),
            (9, 16..) => (u32at(4), u32at(8)),
            _ => (u32::MAX, 0),
        };
        if flags & 1 != 0 && id < 255 {
            on[id as usize / 64] |= 1 << (id % 64);
        }
        b = &b[e.len()..];
    }
    on.iter().map(|w| w.count_ones() as usize).sum()
}
