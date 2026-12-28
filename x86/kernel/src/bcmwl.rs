//! Wi-Fi interno del MacBook Pro di inizio 2013 (`haiku_wifi::bcm4331`). Per ora si riconosce la
//! scheda e se ne legge l'indirizzo: non manda né riceve. Mai provato su un Mac vero.
use crate::blkdev::window;
use crate::{console, pci};
use haiku_wifi::bcm4331::{probe, Card, D11};

struct Hw {
    bar: usize,
    d: pci::Dev,
}

impl Card for Hw {
    fn cfg_w32(&mut self, reg: u8, v: u32) {
        pci::write(self.d.bus, self.d.dev, self.d.func, reg, v);
    }
    fn cfg_r32(&mut self, reg: u8) -> u32 {
        pci::read(self.d.bus, self.d.dev, self.d.func, reg)
    }
    // SAFETY (le tre): `off` sta nei 16 KB di BAR0 mappati.
    fn r16(&mut self, off: usize) -> u16 {
        unsafe { ((self.bar + off) as *const u16).read_volatile() }
    }
    fn r32(&mut self, off: usize) -> u32 {
        unsafe { ((self.bar + off) as *const u32).read_volatile() }
    }
    fn w32(&mut self, off: usize, v: u32) {
        unsafe { ((self.bar + off) as *mut u32).write_volatile(v) }
    }
}

pub fn init() {
    let mut card = None;
    pci::scan(|d| {
        if d.vendor == 0x14E4 && pci::read(d.bus, d.dev, d.func, 0) >> 16 == 0x4331 {
            card = Some(d);
        }
    });
    let Some(d) = card else { return };
    let bar = (pci::read(d.bus, d.dev, d.func, 0x14) as u64) << 32 | (pci::read(d.bus, d.dev, d.func, 0x10) & 0xFFFF_FFF0) as u64;
    let Some(bar) = window(bar, 0x4000) else { return };
    pci::write(d.bus, d.dev, d.func, 4, pci::read(d.bus, d.dev, d.func, 4) & 0xFFFF | 2);
    let Some(i) = probe(&mut Hw { bar: bar as usize, d }) else { return };
    let radio = i.cores.iter().find(|c| c.id == D11).map_or(0, |c| c.rev);
    let mac = i.mac.map_or_else(|| "sconosciuto".into(), |m| m.map(|b| alloc::format!("{b:02x}")).join(":"));
    console::puts(&alloc::format!("[avviso] Wi-Fi BCM4331 (radio rev {radio}, MAC {mac}): il driver non e' ancora pronto\n"));
}
