//! Lettura minima del device tree (FDT): RAM, GIC, seriale, PSCI. Serve all'avvio su ARM64
//! (QEMU virt, telefoni, schede). Solo lettura, nessuna allocazione; blob rotto → `None`.

pub const MAGIC: u32 = 0xd00d_feed;
const BEGIN: u32 = 1;
const END: u32 = 2;
const PROP: u32 = 3;
const NOP: u32 = 4;

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Byte totali del blob (dall'intestazione), per sapere quanto leggere.
pub fn total_size(head: &[u8]) -> Option<usize> {
    (be32(head, 0)? == MAGIC).then(|| be32(head, 4).map(|n| n as usize))?
}

/// Zona di indirizzi fisici: inizio e lunghezza in byte.
pub type Area = (u64, u64);

/// Lista corta senza heap: quello che non ci sta si perde, `full` lo dice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Few<T, const N: usize> {
    v: [T; N],
    n: usize,
    pub full: bool,
}

impl<T: Copy, const N: usize> Few<T, N> {
    pub const fn new(empty: T) -> Self {
        Few { v: [empty; N], n: 0, full: false }
    }
    pub fn push(&mut self, t: T) {
        match self.v.get_mut(self.n) {
            Some(p) => (*p, self.n) = (t, self.n + 1),
            None => self.full = true,
        }
    }
}

impl<T, const N: usize> core::ops::Deref for Few<T, N> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.v[..self.n]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gic {
    pub v3: bool,
    pub dist: Area,
    /// Interfaccia CPU (v2, una zona) o ridistributori (v3).
    pub cpu: Few<Area, 8>,
    /// Passo fra due ridistributori, se la scheda lo dice; 0: quello normale.
    pub stride: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UartKind {
    Pl011,
    /// 16550 e parenti: registri ogni `1 << shift` byte, da leggere e scrivere a `width` byte.
    Ns16550 { shift: u8, width: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Uart {
    pub kind: UartKind,
    pub base: u64,
    /// Numero dell'interrupt per il GIC; 0 se non si sa.
    pub irq: u32,
}

/// Bus PCI Express con la configurazione in memoria (ECAM) e il DMA che passa dalle cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pci {
    pub ecam: Area,
    /// Dove stanno i registri delle schede.
    pub mem: Few<Window, 4>,
}

/// Finestra di memoria di un bus PCI: indirizzo sul bus, per la CPU, byte.
pub type Window = (u64, u64, u64);

/// Schermo già acceso dal firmware, a 32 bit per punto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub base: u64,
    pub w: u32,
    pub h: u32,
    /// Byte da una riga alla prossima.
    pub stride: u32,
    /// Rosso nel byte più basso, invece del blu.
    pub rgb: bool,
}

/// Lo schermo di un nodo `simple-framebuffer`, se i numeri tornano.
fn screen(n: &Node, a: Area) -> Option<Screen> {
    let [w, h, stride] = n.dim;
    let rgb = match n.format {
        b"x8r8g8b8" | b"a8r8g8b8" => false,
        b"x8b8g8r8" | b"a8b8g8r8" => true,
        _ => return None,
    };
    let ok = (1..=16384).contains(&w) && (1..=16384).contains(&h) && stride >= w * 4 && stride % 4 == 0 && a.0 % 4 == 0;
    (ok && stride as u64 * h as u64 <= a.1).then_some(Screen { base: a.0, w, h, stride, rgb })
}

/// La scheda vista dal kernel ARM64: dove stanno RAM, GIC, seriale e il resto che serve all'avvio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Board {
    pub ram: Few<Area, 16>,
    /// Zone da non mappare affatto (`/reserved-memory` con `no-map`: firmware sicuro).
    pub hidden: Few<Area, 32>,
    pub gic: Option<Gic>,
    /// Seriale: quella di `stdout-path`, se no la prima.
    pub uart: Option<Uart>,
    /// Interrupt del timer virtuale.
    pub timer: Option<u32>,
    /// PSCI con `smc` (vero) o `hvc`.
    pub psci_smc: Option<bool>,
    pub virtio: Few<u64, 64>,
    pub fwcfg: Option<u64>,
    pub pci: Option<Pci>,
    pub screen: Option<Screen>,
}

impl Board {
    pub const fn new() -> Self {
        Board {
            ram: Few::new((0, 0)),
            hidden: Few::new((0, 0)),
            gic: None,
            uart: None,
            timer: None,
            psci_smc: None,
            virtio: Few::new(0),
            fwcfg: None,
            pci: None,
            screen: None,
        }
    }
    pub fn ram_bytes(&self) -> u64 {
        self.ram.iter().fold(0, |s, a| s.saturating_add(a.1))
    }
}

impl Default for Board {
    fn default() -> Self {
        Self::new()
    }
}

/// Un nodo aperto. Le proprietà vengono sempre prima dei figli (formato FDT), quindi un nodo è
/// completo quando ne comincia un altro o quando finisce.
#[derive(Clone, Copy)]
struct Node<'a> {
    name: &'a [u8],
    compat: &'a [u8],
    kind: &'a [u8],
    method: &'a [u8],
    reg: &'a [u8],
    irq: &'a [u8],
    ranges: Option<&'a [u8]>,
    /// Celle di indirizzo e dimensione dei figli.
    ac: usize,
    sc: usize,
    irq_cells: usize,
    redist: usize,
    stride: u64,
    shift: Option<u8>,
    width: Option<u8>,
    /// Schermo: larghezza, altezza, byte per riga; formato dei punti.
    dim: [u32; 3],
    format: &'a [u8],
    off: bool,
    no_map: bool,
    coherent: bool,
    seen: bool,
}

const NODE: Node = Node {
    name: &[],
    compat: &[],
    kind: &[],
    method: &[],
    reg: &[],
    irq: &[],
    ranges: None,
    ac: 2,
    sc: 1,
    irq_cells: 3,
    redist: 1,
    stride: 0,
    shift: None,
    width: None,
    dim: [0; 3],
    format: &[],
    off: false,
    no_map: false,
    coherent: false,
    seen: false,
};

/// Livelli di nodi seguiti; quelli più in fondo si saltano.
const DEPTH: usize = 8;

fn cstr(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]
}

fn cells(v: &[u8], at: usize, n: usize) -> Option<u64> {
    (0..n).try_fold(0u64, |s, i| Some(s << 32 | be32(v, (at + i) * 4)? as u64))
}

impl Node<'_> {
    fn is(&self, what: &[&[u8]]) -> bool {
        self.compat.split(|c| *c == 0).any(|c| what.contains(&c))
    }
}

/// La zona numero `i` di `reg` del nodo `at`, tradotta attraverso le `ranges` dei bus sopra.
fn area(path: &[Node], at: usize, i: usize) -> Option<Area> {
    let up = path.get(at.checked_sub(1)?)?;
    let (n, v) = (up.ac + up.sc, path[at].reg);
    let (a, len) = (cells(v, i * n, up.ac)?, cells(v, i * n + up.ac, up.sc)?);
    let a = outside(path, at, a)?;
    a.checked_add(len)?;
    Some((a, len))
}

/// L'indirizzo per la CPU di `a`, scritto come nelle `reg` del nodo `at`.
fn outside(path: &[Node], at: usize, mut a: u64) -> Option<u64> {
    for k in (1..at).rev() {
        let (bus, out) = (&path[k], &path[k - 1]);
        // Senza `ranges` gli indirizzi dei figli non sono della CPU.
        let r = bus.ranges?;
        if r.is_empty() {
            continue;
        }
        let n = bus.ac + out.ac + bus.sc;
        a = (0..r.len() / (n * 4).max(4)).find_map(|e| {
            let (from, to) = (cells(r, e * n, bus.ac)?, cells(r, e * n + bus.ac, out.ac)?);
            let size = cells(r, e * n + bus.ac + out.ac, bus.sc)?;
            (a >= from && a - from < size).then(|| to.checked_add(a - from))?
        })?;
    }
    Some(a)
}

/// Le finestre di memoria di un bus PCI, dalle sue `ranges`.
fn pci_mem(path: &[Node], at: usize) -> Option<Few<Window, 4>> {
    let (n, up) = (&path[at], path.get(at.checked_sub(1)?)?);
    let (r, e) = (n.ranges.filter(|_| n.ac == 3)?, 3 + up.ac + n.sc);
    let mut out = Few::new((0, 0, 0));
    (0..r.len() / (e * 4))
        .filter_map(|i| {
            let (kind, bus, cpu, len) = (cells(r, i * e, 1)?, cells(r, i * e + 1, 2)?, cells(r, i * e + 3, up.ac)?, cells(r, i * e + 3 + up.ac, n.sc)?);
            // La prima cella dice che cos'è: 2 = memoria con indirizzi a 32 bit, 3 = a 64 bit.
            let top = match kind >> 24 & 3 {
                2 => 1 << 32,
                3 => u64::MAX,
                _ => return None,
            };
            let cpu = outside(path, at, cpu)?;
            (len > 0 && bus.checked_add(len)? <= top && cpu.checked_add(len).is_some()).then_some((bus, cpu, len))
        })
        .for_each(|w| out.push(w));
    (!out.is_empty()).then_some(out)
}

/// Il percorso `want` (`/soc/serial@1000`) è quello dei nodi aperti?
fn same_path(path: &[Node], want: &[u8]) -> bool {
    let mut w = want.split(|c| *c == b'/').filter(|p| !p.is_empty());
    path[1..].iter().all(|n| w.next() == Some(n.name)) && w.next().is_none()
}

/// Visita il blob: `node(percorso)` per ogni nodo acceso, quando le sue proprietà ci sono tutte;
/// `prop(percorso, nome, valore)` per ogni proprietà. `None` se il blob è rotto.
fn walk<'a>(b: &'a [u8], prop: &mut dyn FnMut(&[Node<'a>], &'a [u8], &'a [u8]), node: &mut dyn FnMut(&[Node<'a>])) -> Option<()> {
    if be32(b, 0)? != MAGIC {
        return None;
    }
    let (mut at, strs) = (be32(b, 8)? as usize, be32(b, 12)? as usize);
    let (mut path, mut depth) = ([NODE; DEPTH], 0usize);
    let mut done = |path: &mut [Node<'a>; DEPTH], depth: usize| {
        if (1..=DEPTH).contains(&depth) && !path[depth - 1].seen {
            path[depth - 1].seen = true;
            if !path[..depth].iter().any(|n| n.off) {
                node(&path[..depth]);
            }
        }
    };
    loop {
        let tok = be32(b, at)?;
        at += 4;
        match tok {
            BEGIN => {
                done(&mut path, depth);
                let name = b.get(at..)?;
                let name = &name[..name.iter().position(|c| *c == 0)?];
                at = (at + name.len() + 4) & !3;
                if depth < DEPTH {
                    path[depth] = Node { name, ..NODE };
                }
                depth += 1;
            }
            PROP => {
                let (len, off) = (be32(b, at)? as usize, be32(b, at + 4)? as usize);
                let v = b.get(at + 8..at.checked_add(8)?.checked_add(len)?)?;
                let name = cstr(b.get(strs.checked_add(off)?..)?);
                at = (at + 8 + len + 3) & !3;
                let Some(n) = depth.checked_sub(1).and_then(|d| path.get_mut(d)) else { continue };
                let num = be32(v, 0).unwrap_or(0) as usize;
                match name {
                    b"compatible" => n.compat = v,
                    b"device_type" => n.kind = cstr(v),
                    b"method" => n.method = cstr(v),
                    b"reg" => n.reg = v,
                    b"interrupts" => n.irq = v,
                    b"ranges" => n.ranges = Some(v),
                    b"#address-cells" => n.ac = num.min(4),
                    b"#size-cells" => n.sc = num.min(4),
                    b"#interrupt-cells" => n.irq_cells = num.clamp(1, 8),
                    b"#redistributor-regions" => n.redist = num.max(1),
                    b"redistributor-stride" => n.stride = cells(v, 0, (v.len() / 4).min(2)).unwrap_or(0),
                    b"reg-shift" => n.shift = Some(num.min(4) as u8),
                    b"reg-io-width" => n.width = Some(if num == 4 { 4 } else { 1 }),
                    b"width" => n.dim[0] = num as u32,
                    b"height" => n.dim[1] = num as u32,
                    b"stride" => n.dim[2] = num as u32,
                    b"format" => n.format = cstr(v),
                    b"status" => n.off = !matches!(cstr(v), b"okay" | b"ok"),
                    b"no-map" => n.no_map = true,
                    b"dma-coherent" => n.coherent = true,
                    _ => {}
                }
                prop(&path[..depth], name, v);
            }
            END => {
                done(&mut path, depth);
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(());
                }
            }
            NOP => {}
            _ => return None,
        }
    }
}

/// Numero dell'interrupt `i` di `v` per il GIC: gli SPI partono da 32, i privati (PPI) da 16.
fn irq(v: &[u8], i: usize, cells: usize) -> Option<u32> {
    let (kind, n) = (be32(v, i * cells * 4)?, be32(v, (i * cells + 1) * 4)?);
    match kind {
        0 if n < 988 => Some(n + 32),
        1 if n < 16 => Some(n + 16),
        _ => None,
    }
}

/// Di che tipo è la seriale descritta dal nodo; `None` se non è una seriale che conosciamo.
fn uart_kind(n: &Node) -> Option<UartKind> {
    if n.is(&[b"arm,pl011", b"arm,sbsa-uart"]) {
        return Some(UartKind::Pl011);
    }
    if n.is(&[b"brcm,bcm2835-aux-uart"]) {
        return Some(UartKind::Ns16550 { shift: 2, width: 4 }); // Raspberry Pi: il suo nodo non lo dice
    }
    n.is(&[b"ns16550a", b"ns16550", b"ns8250", b"snps,dw-apb-uart"])
        .then(|| UartKind::Ns16550 { shift: n.shift.unwrap_or(0), width: n.width.unwrap_or(1) })
}

/// Legge la scheda dal device tree. `None` se il blob è rotto o non dice dov'è la RAM.
pub fn board(b: &[u8]) -> Option<Board> {
    // La console di `/chosen`: un percorso o un alias, con le opzioni dopo i due punti.
    let (mut out, mut alias): (&[u8], &[u8]) = (&[], &[]);
    walk(
        b,
        &mut |p, name, v| {
            if p.len() == 2 && p[1].name == b"chosen" && name == b"stdout-path" {
                out = cstr(v).split(|c| *c == b':').next().unwrap_or(&[]);
            }
        },
        &mut |_| {},
    )?;
    if !out.is_empty() && out[0] != b'/' {
        walk(
            b,
            &mut |p, name, v| {
                if p.len() == 2 && p[1].name == b"aliases" && name == out {
                    alias = cstr(v);
                }
            },
            &mut |_| {},
        )?;
        out = alias;
    }
    let mut r = Board::new();
    let (mut uart, mut console, mut timer, mut icells): (Option<(UartKind, u64, &[u8])>, bool, &[u8], usize) = (None, false, &[], 3);
    walk(b, &mut |_, _, _| {}, &mut |p| {
        let at = p.len() - 1;
        let n = &p[at];
        // Al più 64 zone per nodo; una zona vuota non conta.
        let areas = (0..64).map_while(|i| area(p, at, i)).filter(|a| a.1 > 0);
        if at == 1 && n.kind == b"memory" {
            areas.for_each(|a| r.ram.push(a));
        } else if at == 2 && p[1].name == b"reserved-memory" {
            if n.no_map {
                areas.for_each(|a| r.hidden.push(a));
            }
        } else if n.is(&[b"arm,gic-v3", b"arm,cortex-a15-gic", b"arm,cortex-a7-gic", b"arm,cortex-a9-gic", b"arm,gic-400"]) {
            let v3 = n.is(&[b"arm,gic-v3"]);
            if let (None, Some(dist)) = (r.gic, area(p, at, 0)) {
                let mut cpu = Few::new((0, 0));
                (1..=if v3 { n.redist } else { 1 }).map_while(|i| area(p, at, i)).for_each(|a| cpu.push(a));
                icells = n.irq_cells;
                r.gic = Some(Gic { v3, dist, cpu, stride: n.stride });
            }
        } else if let Some(kind) = uart_kind(n) {
            let named = !out.is_empty() && same_path(p, out);
            if let (true, Some(a)) = (!console && (named || uart.is_none()), area(p, at, 0)) {
                uart = Some((kind, a.0, n.irq));
                console = named;
            }
        } else if n.is(&[b"arm,armv8-timer", b"arm,armv7-timer"]) {
            timer = n.irq;
        } else if n.is(&[b"arm,psci", b"arm,psci-0.2", b"arm,psci-1.0"]) {
            r.psci_smc = Some(n.method == b"smc");
        } else if n.is(&[b"virtio,mmio"]) {
            if let Some(a) = area(p, at, 0) {
                r.virtio.push(a.0);
            }
        } else if n.is(&[b"qemu,fw-cfg-mmio"]) {
            r.fwcfg = area(p, at, 0).map(|a| a.0);
        } else if n.is(&[b"simple-framebuffer"]) && r.screen.is_none() {
            r.screen = area(p, at, 0).and_then(|a| screen(n, a));
        } else if n.is(&[b"pci-host-ecam-generic"]) && n.coherent && r.pci.is_none() {
            r.pci = area(p, at, 0).zip(pci_mem(p, at)).map(|(ecam, mem)| Pci { ecam, mem });
        }
    })?;
    r.uart = uart.map(|(kind, base, i)| Uart { kind, base, irq: irq(i, 0, icells).unwrap_or(0) });
    r.timer = irq(timer, 2, icells); // sicuro, non sicuro, virtuale, hypervisor
    (!r.ram.is_empty()).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;

    /// Scrive un blob FDT.
    #[derive(Default)]
    struct W {
        s: Vec<u8>,
        names: Vec<u8>,
    }

    impl W {
        fn w(&mut self, v: u32) {
            self.s.extend_from_slice(&v.to_be_bytes());
        }
        fn pad(&mut self) {
            while self.s.len() % 4 != 0 {
                self.s.push(0);
            }
        }
        fn node(&mut self, name: &str, f: impl FnOnce(&mut W)) {
            self.w(BEGIN);
            self.s.extend_from_slice(name.as_bytes());
            self.s.push(0);
            self.pad();
            f(self);
            self.w(END);
        }
        fn p(&mut self, name: &str, v: &[u8]) {
            self.w(PROP);
            self.w(v.len() as u32);
            self.w(self.names.len() as u32);
            self.names.extend_from_slice(name.as_bytes());
            self.names.push(0);
            self.s.extend_from_slice(v);
            self.pad();
        }
        fn c(&mut self, name: &str, v: &[u32]) {
            let v: Vec<u8> = v.iter().flat_map(|x| x.to_be_bytes()).collect();
            self.p(name, &v);
        }
        fn done(mut self) -> Vec<u8> {
            self.w(9);
            let (st, so) = (40u32, 40 + self.s.len() as u32);
            let tot = so + self.names.len() as u32;
            let mut b: Vec<u8> = [MAGIC, tot, st, so, 0, 17, 16, 0, self.names.len() as u32, self.s.len() as u32].iter().flat_map(|x| x.to_be_bytes()).collect();
            b.extend_from_slice(&self.s);
            b.extend_from_slice(&self.names);
            b
        }
    }

    /// Una scheda come quelle vere: periferiche sotto `soc` con `ranges`, console da un alias, due
    /// zone di ridistributori, interrupt a 4 celle, memoria del firmware nascosta.
    fn scheda() -> Vec<u8> {
        let mut w = W::default();
        w.node("", |w| {
            w.c("#address-cells", &[2]);
            w.c("#size-cells", &[2]);
            w.node("aliases", |w| w.p("serial2", b"/soc/serial@1a0000\0"));
            w.node("chosen", |w| w.p("stdout-path", b"serial2:1500000n8\0"));
            w.node("memory@80000000", |w| {
                w.p("device_type", b"memory\0");
                w.c("reg", &[0, 0x8000_0000, 0, 0x4000_0000, 8, 0, 1, 0]);
            });
            w.node("reserved-memory", |w| {
                w.c("#address-cells", &[2]);
                w.c("#size-cells", &[2]);
                w.p("ranges", b"");
                w.node("tz@86000000", |w| {
                    w.c("reg", &[0, 0x8600_0000, 0, 0x20_0000]);
                    w.p("no-map", b"");
                });
                w.node("cma@90000000", |w| w.c("reg", &[0, 0x9000_0000, 0, 0x100_0000]));
            });
            w.node("psci", |w| {
                w.p("compatible", b"arm,psci-1.0\0");
                w.p("method", b"smc\0");
            });
            w.node("timer", |w| {
                w.p("compatible", b"arm,armv8-timer\0");
                w.c("interrupts", &[1, 13, 4, 0, 1, 14, 4, 0, 1, 11, 4, 0, 1, 10, 4, 0]);
            });
            w.node("soc", |w| {
                w.p("compatible", b"simple-bus\0");
                w.c("#address-cells", &[1]);
                w.c("#size-cells", &[1]);
                w.c("ranges", &[0, 0, 0xff00_0000, 0x100_0000]);
                w.node("pcie@c00000", |w| {
                    w.p("compatible", b"pci-host-ecam-generic\0");
                    w.p("dma-coherent", b"");
                    w.c("#address-cells", &[3]);
                    w.c("#size-cells", &[2]);
                    w.c("reg", &[0xc0_0000, 0x10_0000]);
                    // Porte di I/O, memoria a 32 bit, memoria a 64 bit.
                    w.c("ranges", &[0x100_0000, 0, 0, 0xd0_0000, 0, 0x1_0000, 0x200_0000, 0, 0x4000_0000, 0xe0_0000, 0, 0x10_0000, 0x300_0000, 8, 0, 0xf0_0000, 0, 0x1000]);
                });
                w.node("interrupt-controller@800000", |w| {
                    w.p("compatible", b"arm,gic-v3\0");
                    w.c("#interrupt-cells", &[4]);
                    w.c("#redistributor-regions", &[2]);
                    w.c("redistributor-stride", &[0, 0x4_0000]);
                    w.c("reg", &[0x80_0000, 0x1_0000, 0x90_0000, 0x4_0000, 0xa0_0000, 0x4_0000, 0xb0_0000, 0x1000]);
                });
                for (name, reg, st) in [("serial@180000", 0x18_0000, "okay\0"), ("serial@190000", 0x19_0000, "disabled\0"), ("serial@1a0000", 0x1a_0000, "okay\0")] {
                    w.node(name, |w| {
                        w.p("compatible", b"arm,pl011\0arm,primecell\0");
                        w.p("status", st.as_bytes());
                        w.c("reg", &[reg, 0x1000]);
                        w.c("interrupts", &[0, reg >> 16, 4, 0]);
                    });
                }
            });
        });
        w.done()
    }

    #[test]
    fn scheda_da_device_tree() {
        let b = scheda();
        assert_eq!(total_size(&b), Some(b.len()));
        let r = board(&b).unwrap();
        assert_eq!(&r.ram[..], [(0x8000_0000, 1 << 30), (0x8_0000_0000, 1 << 32)]);
        assert_eq!(r.ram_bytes(), 5 << 30);
        assert_eq!(&r.hidden[..], [(0x8600_0000, 0x20_0000)]); // la zona CMA resta RAM
        let g = r.gic.unwrap();
        assert_eq!((g.v3, g.dist, g.stride), (true, (0xff80_0000, 0x1_0000), 0x4_0000));
        assert_eq!(&g.cpu[..], [(0xff90_0000, 0x4_0000), (0xffa0_0000, 0x4_0000)]);
        assert_eq!(r.uart, Some(Uart { kind: UartKind::Pl011, base: 0xff1a_0000, irq: 0x1a + 32 })); // quella dell'alias, non la prima
        assert_eq!((r.timer, r.psci_smc, r.fwcfg), (Some(27), Some(true), None));
        assert!(r.virtio.is_empty());
        let p = r.pci.unwrap();
        assert_eq!(p.ecam, (0xffc0_0000, 0x10_0000));
        assert_eq!(&p.mem[..], [(0x4000_0000, 0xffe0_0000, 0x10_0000), (8 << 32, 0xfff0_0000, 0x1000)]);
    }

    #[test]
    fn schermo_del_firmware() {
        let one = |w: u32, h: u32, stride: u32, format: &[u8]| {
            let mut b = W::default();
            b.node("", |b| {
                b.c("#address-cells", &[1]);
                b.c("#size-cells", &[1]);
                b.node("memory", |b| {
                    b.p("device_type", b"memory\0");
                    b.c("reg", &[0, 0x1000_0000]);
                });
                b.node("framebuffer", |b| {
                    b.p("compatible", b"simple-framebuffer\0");
                    b.c("reg", &[0x8000_0000, 0x30_0000]);
                    [("width", w), ("height", h), ("stride", stride)].iter().for_each(|(n, v)| b.c(n, &[*v]));
                    b.p("format", format);
                });
            });
            board(&b.done()).unwrap().screen
        };
        let s = Screen { base: 0x8000_0000, w: 1024, h: 768, stride: 4096, rgb: false };
        assert_eq!(one(1024, 768, 4096, b"x8r8g8b8\0"), Some(s));
        assert_eq!(one(1024, 768, 4096, b"a8b8g8r8\0"), Some(Screen { rgb: true, ..s }));
        // Colori a 16 bit, righe più corte dello schermo, memoria troppo piccola, misure assurde.
        assert_eq!(one(1024, 768, 4096, b"r5g6b5\0"), None);
        assert_eq!(one(1024, 768, 2048, b"x8r8g8b8\0"), None);
        assert_eq!(one(1024, 769, 4096, b"x8r8g8b8\0"), None);
        assert_eq!(one(!0, 1, !0, b"x8r8g8b8\0"), None);
    }

    #[test]
    fn seriale_16550() {
        let one = |compat: &[u8], extra: &[(&str, u32)]| {
            let mut w = W::default();
            w.node("", |w| {
                w.c("#address-cells", &[1]);
                w.c("#size-cells", &[1]);
                w.node("memory", |w| {
                    w.p("device_type", b"memory\0");
                    w.c("reg", &[0, 0x1000_0000]);
                });
                w.node("serial@fe660000", |w| {
                    w.p("compatible", compat);
                    w.c("reg", &[0xfe66_0000, 0x100]);
                    extra.iter().for_each(|(n, v)| w.c(n, &[*v]));
                });
            });
            board(&w.done()).unwrap().uart.map(|u| (u.base, u.kind))
        };
        let ns = |shift, width| Some((0xfe66_0000, UartKind::Ns16550 { shift, width }));
        assert_eq!(one(b"rockchip,rk3568-uart\0snps,dw-apb-uart\0", &[("reg-shift", 2), ("reg-io-width", 4)]), ns(2, 4));
        assert_eq!(one(b"ns16550a\0", &[]), ns(0, 1));
        assert_eq!(one(b"brcm,bcm2835-aux-uart\0", &[]), ns(2, 4));
        assert_eq!(one(b"altra\0", &[]), None);
    }

    #[test]
    fn blob_rotti() {
        let b = scheda();
        for n in 0..b.len() {
            let _ = board(&b[..n]); // tagliato: mai un panico
        }
        for i in 0..b.len() {
            let mut c = b.clone();
            c[i] ^= 0xFF;
            let _ = board(&c);
        }
        assert_eq!((board(&[0; 64]), total_size(&[0; 64])), (None, None));
    }
}
