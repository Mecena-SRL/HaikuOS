//! Thunderbolt sui Mac (`haiku-tbolt`): all'avvio, prima dei driver dei dischi, si aprono i
//! collegamenti PCIe verso ciò che è attaccato e gli si danno bus e indirizzi. Niente collegamento a
//! macchina accesa. Mai provato su un Mac vero.
use crate::blkdev::{wait_until, window, Dma};
use crate::{console, pci};
use haiku_tbolt::{pci::Cfg, Bus, Nhi};

struct Hw {
    bar: usize,
    mem: Dma,
}

impl Bus for Hw {
    fn r32(&mut self, reg: usize) -> u32 {
        // SAFETY: registri del NHI, dentro la finestra di BAR0 (256 KB).
        unsafe { ((self.bar + reg) as *const u32).read_volatile() }
    }
    fn w32(&mut self, reg: usize, v: u32) {
        // SAFETY: come sopra.
        unsafe { ((self.bar + reg) as *mut u32).write_volatile(v) }
    }
    fn mem(&mut self) -> &mut [u8] {
        self.mem.bytes()
    }
    fn phys(&self) -> u64 {
        self.mem.phys
    }
    fn now_us(&mut self) -> u64 {
        crate::timer::now_us()
    }
}

struct Config;

impl Cfg for Config {
    fn read(&mut self, bdf: u16, reg: u8) -> u32 {
        pci::read((bdf >> 8) as u8, (bdf >> 3) as u8 & 31, bdf as u8 & 7, reg)
    }
    fn write(&mut self, bdf: u16, reg: u8, v: u32) {
        pci::write((bdf >> 8) as u8, (bdf >> 3) as u8 & 31, bdf as u8 & 7, reg, v)
    }
}

/// Cactus Ridge (MacBook Pro di inizio 2013) e Falcon Ridge (fine 2013).
fn is_nhi(d: pci::Dev) -> bool {
    d.vendor == 0x8086 && matches!(pci::read(d.bus, d.dev, d.func, 0) >> 16, 0x1547 | 0x1548 | 0x156A | 0x156C) && d.class == 0x08
}

pub fn init() {
    // Solo sui Mac: sui PC il collegamento lo fa il firmware.
    if pci::read(0, 0, 0, 0x2C) & 0xFFFF != 0x106B {
        return;
    }
    let mut nhi = None;
    pci::scan(|d| {
        if is_nhi(d) {
            nhi = Some(d);
        }
    });
    let Some(d) = nhi else { return };
    let bar = (pci::read(d.bus, d.dev, d.func, 0x10) & 0xFFFF_FFF0) as u64;
    let (Some(bar), Some(mem)) = (window(bar, 0x4_0000), Dma::new(0)) else { return };
    pci::write(d.bus, d.dev, d.func, 4, pci::read(d.bus, d.dev, d.func, 4) & 0xFFFF | 6);
    let mut n = Nhi::new(Hw { bar: bar as usize, mem });
    let mut new = 0;
    let done = n.scan(|r, fresh| {
        new += fresh as u32;
        console::puts(&alloc::format!("[ok] Thunderbolt: dispositivo {:04x}:{:04x}{}\n", r.vendor, r.device, if fresh { ", PCIe collegato" } else { "" }));
    });
    // Anelli spenti: la memoria torna libera.
    n.bus.w32(haiku_tbolt::TX_OPTIONS, 0);
    n.bus.w32(haiku_tbolt::RX_OPTIONS, 0);
    if let Err(e) = done {
        console::puts(&alloc::format!("[avviso] Thunderbolt: il controller non risponde ({e:?})\n"));
    }
    if new > 0 {
        wait_until(200_000, || false); // il collegamento PCIe si allena
    }
    // La porta del NHI sta accanto a quelle PCIe: i fratelli del suo ponte.
    let mut found = 0;
    let sec = |b, s| pci::read(b, s, 0, 0x18) >> 8 & 0xFF;
    let parent = (0..d.bus).find(|&b| (0..32).any(|s| pci::read(b, s, 0, 0x0C) >> 16 & 0x7F == 1 && sec(b, s) == d.bus as u32));
    for (bus, dev) in parent.into_iter().flat_map(|b| (0..32).map(move |s| (b, s))) {
        if sec(bus, dev) != d.bus as u32 {
            found += haiku_tbolt::pci::assign(&mut Config, (bus as u16) << 8 | (dev as u16) << 3);
        }
    }
    if found > 0 {
        console::puts(&alloc::format!("[ok] Thunderbolt: {found} dispositivi PCIe pronti\n"));
    }
}
