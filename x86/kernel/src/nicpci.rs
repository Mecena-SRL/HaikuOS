//! Schede di rete PCI dei driver sans-io (`nicdrv/`): RTL8139, PCnet, igb. Ogni scheda parte
//! dentro la sua corazza (`haiku_nicdrv::cage`): il driver tocca solo i registri del suo elenco e la
//! sua zona DMA. Le schede di rete che nessun driver prende vengono riconosciute col catalogo
//! (ID da Linux) e il registro dice quale famiglia serve e cosa manca. docs/rete-driver-linux.md.
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use haiku_net::MTU as FRAME_MAX;
use haiku_nicdrv::cage::{Cage, Policy};
use haiku_nicdrv::catalog;
use haiku_nicdrv::{igb, pcnet, rtl8139, Error, Hw, Nic, W};

use crate::blkdev::{reach, Dma};
use crate::console::{put_dec, puts};
use crate::io::{inb, inl, inw, outb, outl, outw};
use crate::nic::Port;
use crate::{pci, timer};

/// Registri della scheda (porte I/O o memoria) e zona DMA, come li vede un driver sans-io.
pub struct KHw {
    io: Option<u16>,
    mmio: usize,
    dma: Dma,
}

impl Hw for KHw {
    fn read(&mut self, w: W, off: u32) -> u32 {
        unsafe {
            match (self.io, w) {
                (Some(p), W::B8) => inb(p + off as u16) as u32,
                (Some(p), W::B16) => inw(p + off as u16) as u32,
                (Some(p), W::B32) => inl(p + off as u16),
                (None, W::B8) => read_volatile((self.mmio + off as usize) as *const u8) as u32,
                (None, W::B16) => read_volatile((self.mmio + off as usize) as *const u16) as u32,
                (None, W::B32) => read_volatile((self.mmio + off as usize) as *const u32),
            }
        }
    }
    fn write(&mut self, w: W, off: u32, v: u32) {
        // Le scritture in memoria del driver devono arrivare prima del campanello.
        fence(Ordering::SeqCst);
        unsafe {
            match (self.io, w) {
                (Some(p), W::B8) => outb(p + off as u16, v as u8),
                (Some(p), W::B16) => outw(p + off as u16, v as u16),
                (Some(p), W::B32) => outl(p + off as u16, v),
                (None, W::B8) => write_volatile((self.mmio + off as usize) as *mut u8, v as u8),
                (None, W::B16) => write_volatile((self.mmio + off as usize) as *mut u16, v as u16),
                (None, W::B32) => write_volatile((self.mmio + off as usize) as *mut u32, v),
            }
        }
    }
    fn dma_base(&self) -> u64 {
        self.dma.phys
    }
    fn dma_len(&self) -> usize {
        self.dma.len()
    }
    fn dma_read(&mut self, off: usize, out: &mut [u8]) {
        if off + out.len() <= self.dma.len() {
            fence(Ordering::SeqCst);
            unsafe { core::ptr::copy_nonoverlapping((self.dma.phys as usize + off) as *const u8, out.as_mut_ptr(), out.len()) };
        }
    }
    fn dma_write(&mut self, off: usize, data: &[u8]) {
        if off + data.len() <= self.dma.len() {
            unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), (self.dma.phys as usize + off) as *mut u8, data.len()) };
            fence(Ordering::SeqCst);
        }
    }
    fn now_us(&mut self) -> u64 {
        timer::now_us()
    }
}

type Caged = Cage<KHw>;

/// Un driver nella corazza, visto dal registro delle schede (`nic.rs`).
struct CagedNic<N: Nic> {
    n: N,
    cage: fn(&mut N) -> &mut Caged,
    told: bool,
}

impl<N: Nic> CagedNic<N> {
    /// Corazza chiusa: la scheda resta muta e il registro lo dice una volta.
    fn closed(&mut self) -> bool {
        let c = (self.cage)(&mut self.n);
        if !c.stopped() {
            return false;
        }
        if !self.told {
            self.told = true;
            puts("[rete] corazza chiusa: ");
            puts(c.policy().name);
            if let Some(f) = c.last_fault() {
                puts(if f.dma { " DMA fuori zona a " } else if f.write { " scrittura vietata in " } else { " lettura vietata in " });
                puts("0x");
                put_hex16(f.off as u16);
            }
            puts(", scheda ferma\n");
        }
        true
    }
}

impl<N: Nic + 'static> Port for CagedNic<N> {
    fn name(&self) -> &'static str {
        self.n.name()
    }
    fn mac(&self) -> [u8; 6] {
        self.n.mac()
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        !self.closed() && self.n.send(frame)
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], _us: u64) -> Option<usize> {
        if self.closed() {
            return None;
        }
        self.n.recv(out)
    }
}

/// Schede che altri driver del kernel prendono già (vnet.rs, e1000.rs).
const ELSEWHERE: &[(u16, u16)] = &[(0x1AF4, 0x1000), (0x1AF4, 0x1041), (0x8086, 0x100E), (0x8086, 0x100F), (0x8086, 0x1004), (0x8086, 0x10D3)];

/// BAR `n`: porta I/O o indirizzo fisico di memoria (32 o 64 bit).
fn bar(d: pci::Dev, n: u8) -> (bool, u64) {
    let r = 0x10 + 4 * n;
    let lo = pci::read(d.bus, d.dev, d.func, r);
    if lo & 1 != 0 {
        return (true, (lo & 0xFFFC) as u64);
    }
    let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, r + 4) } else { 0 };
    (false, (hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64)
}

fn order_for(len: usize) -> usize {
    let mut o = 0;
    while 4096 << o < len {
        o += 1;
    }
    o
}

/// Registri e DMA per la scheda: `io` vuole la BAR0 di I/O, altrimenti BAR0 di memoria lunga `len`.
fn machine(d: pci::Dev, io: bool, len: u64, dma: usize) -> Option<KHw> {
    let (is_io, base) = bar(d, 0);
    if is_io != io || base == 0 {
        return None;
    }
    if !io && !reach(base, len) {
        puts("[rete] BAR fuori dalla mappa\n");
        return None;
    }
    // I/O o memoria, più bus master per il DMA.
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04);
    pci::write(d.bus, d.dev, d.func, 0x04, cmd & 0xFFFF | if io { 0x5 } else { 0x6 });
    let dma = Dma::new(order_for(dma))?;
    Some(KHw { io: io.then_some(base as u16), mmio: base as usize, dma })
}

fn report(name: &str, e: Error) {
    puts("[rete] ");
    puts(name);
    puts(match e {
        Error::Reset => ": reset non finito\n",
        Error::Dma => ": zona DMA non adatta\n",
        Error::Init => ": la scheda non risponde all'avvio\n",
        Error::Mac => ": MAC non valido\n",
    });
}

fn start<N: Nic + 'static>(
    hw: Option<KHw>,
    policy: Policy,
    init: fn(Caged) -> Result<N, Error>,
    cage: fn(&mut N) -> &mut Caged,
    name: &str,
) -> Option<Box<dyn Port>> {
    match init(Cage::new(hw?, policy)) {
        Ok(n) => {
            puts("[ok] ");
            puts(name);
            puts(": nella corazza\n");
            Some(Box::new(CagedNic { n, cage, told: false }))
        }
        Err(e) => {
            report(name, e);
            None
        }
    }
}

fn put_hex16(x: u16) {
    const H: &[u8; 16] = b"0123456789abcdef";
    let s: [u8; 4] = core::array::from_fn(|j| H[(x >> (12 - 4 * j) & 0xF) as usize]);
    puts(core::str::from_utf8(&s).unwrap_or("?"));
}

fn put_id(v: u16, d: u16) {
    put_hex16(v);
    puts(":");
    put_hex16(d);
}

/// Cerca le schede dei driver sans-io e le avvia; per ogni altra scheda di rete o modem PCI
/// scrive cosa è e cosa manca. `rtl8168`: una RTL8168 è già di `r8169.rs`, non va elencata.
pub fn probe(rtl8168: bool) -> Vec<Box<dyn Port>> {
    let mut found = Vec::new();
    pci::scan(|d| {
        let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
        found.push((d, d.vendor, id));
    });
    let mut ports = Vec::new();
    for (d, v, id) in found {
        let key = (v, id);
        let p = if rtl8139::IDS.contains(&key) {
            start(machine(d, true, 0x100, rtl8139::DMA_LEN), rtl8139::POLICY, rtl8139::Rtl8139::init, rtl8139::Rtl8139::hw, "rtl8139")
        } else if pcnet::IDS.contains(&key) {
            start(machine(d, true, 0x20, pcnet::DMA_LEN), pcnet::POLICY, pcnet::Pcnet::init, pcnet::Pcnet::hw, "pcnet")
        } else if igb::IDS.contains(&key) {
            if !igb::VERIFIED.contains(&key) {
                puts("[rete] igb ");
                put_id(v, id);
                puts(": modello da verificare su hardware vero\n");
            }
            start(machine(d, false, 0x2_0000, igb::DMA_LEN), igb::POLICY, igb::Igb::init, igb::Igb::hw, "igb")
        } else {
            if !ELSEWHERE.contains(&key) && !(rtl8168 && key == (0x10EC, 0x8168)) {
                tell(v, id, d.class, d.sub);
            }
            continue;
        };
        ports.extend(p);
    }
    ports
}

/// Schede trovate senza driver, per Impostazioni › Rete.
static mut SENZA: Vec<String> = Vec::new();

pub fn senza_driver() -> Vec<String> {
    // SAFETY: scritto solo all'avvio (`probe`), poi solo letto.
    unsafe { (*core::ptr::addr_of!(SENZA)).clone() }
}

/// Scheda senza driver: famiglia Linux, licenza, firmware e cosa serve.
fn tell(v: u16, id: u16, class: u8, sub: u8) {
    let fam = catalog::pci(v, id);
    let kind = fam.map(|f| f.kind).or_else(|| catalog::pci_class(class, sub));
    let Some(kind) = kind else { return };
    let t = match fam {
        Some(f) => format!("{} {v:04x}:{id:04x} · {} · {}", kind.name(), f.linux, catalog::advice(f)),
        None => format!("{} {v:04x}:{id:04x} · sconosciuta al catalogo", kind.name()),
    };
    // SAFETY: come sopra.
    unsafe { (*core::ptr::addr_of_mut!(SENZA)).push(t) };
    puts("[rete] ");
    puts(kind.name());
    puts(" ");
    put_id(v, id);
    match fam {
        Some(f) => {
            puts(": famiglia Linux ");
            puts(f.linux);
            puts(", ");
            puts(catalog::advice(f));
            puts("\n");
        }
        None => puts(": sconosciuta al catalogo\n"),
    }
}

/// Riga del registro all'avvio: quante schede conosce il catalogo.
pub fn banner() {
    let (p, u) = catalog::counts();
    puts("[ok] catalogo schede di rete: ");
    put_dec(p as u32);
    puts(" ID PCI, ");
    put_dec(u as u32);
    puts(" ID USB (Linux v7.4 e kernel derivati)\n");
}
