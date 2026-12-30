//! Batteria e alimentatore dall'AML (`haiku-aml`): DSDT e SSDT, EC sulle porte del suo `_CRS`.
//! L'interprete parte solo se le tabelle dichiarano una batteria (PNP0C0A), un dispositivo HID su I2C
//! (PNP0C50, `i2chid.rs`) o un controller dei Mac (APP0001, APP000B, `mac.rs`): desktop e VM non lo usano.
//! Da qui passa anche ciò che il firmware dice degli altoparlanti di un portatile.
use crate::io::{inb, inl, inw, outb, outl, outw};
use haiku_aml::{Aml, Battery, Host, CMOS, EC, IO, MEM, PCI};

pub struct Hw {
    ec: (u16, u16),
}

impl Hw {
    fn wait(&self, full: bool) -> Result<(), &'static str> {
        // Stato EC: bit 0 OBF (dato pronto), bit 1 IBF (ingresso occupato).
        for _ in 0..1_000_000 {
            let s = unsafe { inb(self.ec.1) };
            if if full { s & 1 != 0 } else { s & 2 == 0 } {
                return Ok(());
            }
        }
        Err("EC non risponde")
    }
    fn ec(&self, addr: u8, val: Option<u8>) -> Result<u8, &'static str> {
        self.wait(false)?;
        unsafe { outb(self.ec.1, if val.is_some() { 0x81 } else { 0x80 }) };
        self.wait(false)?;
        unsafe { outb(self.ec.0, addr) };
        if let Some(v) = val {
            self.wait(false)?;
            unsafe { outb(self.ec.0, v) };
            return Ok(0);
        }
        self.wait(true)?;
        Ok(unsafe { inb(self.ec.0) })
    }
}

impl Host for Hw {
    fn read(&mut self, space: u8, addr: u64, w: u8) -> Result<u64, &'static str> {
        let mut v = 0;
        for i in 0..w as u64 {
            let b = match space {
                EC => self.ec((addr + i) as u8, None)? as u64,
                CMOS => unsafe {
                    outb(0x70, (addr + i) as u8 & 0x7F);
                    inb(0x71) as u64
                },
                IO if w == 2 => return Ok(unsafe { inw(addr as u16) } as u64),
                IO if w == 4 => return Ok(unsafe { inl(addr as u16) } as u64),
                IO => unsafe { inb((addr + i) as u16) as u64 },
                PCI => {
                    let (adr, r) = ((addr >> 32) as u32, (addr + i) as u8);
                    (crate::pci::read(0, (adr >> 16) as u8, adr as u8, r & 0xFC) >> (8 * (r & 3))) as u64 & 0xFF
                }
                MEM if addr + i < 1 << 32 => unsafe { ((addr + i) as *const u8).read_volatile() as u64 },
                _ => return Err("spazio non gestito"),
            };
            v |= b << (8 * i);
        }
        Ok(v)
    }
    fn write(&mut self, space: u8, addr: u64, w: u8, v: u64) -> Result<(), &'static str> {
        match space {
            IO if w == 2 => return Ok(unsafe { outw(addr as u16, v as u16) }),
            IO if w == 4 => return Ok(unsafe { outl(addr as u16, v as u32) }),
            _ => {}
        }
        for i in 0..w as u64 {
            let b = (v >> (8 * i)) as u8;
            match space {
                EC => self.ec((addr + i) as u8, Some(b)).map(|_| ())?,
                CMOS => unsafe {
                    outb(0x70, (addr + i) as u8 & 0x7F);
                    outb(0x71, b)
                },
                IO => unsafe { outb((addr + i) as u16, b) },
                PCI => {
                    let (adr, r) = ((addr >> 32) as u32, (addr + i) as u8);
                    let (d, fun) = ((adr >> 16) as u8, adr as u8);
                    let old = crate::pci::read(0, d, fun, r & 0xFC) & !(0xFF << (8 * (r & 3)));
                    crate::pci::write(0, d, fun, r & 0xFC, old | (b as u32) << (8 * (r & 3)));
                }
                MEM if addr + i < 1 << 32 => unsafe { ((addr + i) as *mut u8).write_volatile(b) },
                _ => return Err("spazio non gestito"),
            }
        }
        Ok(())
    }
    fn sleep(&mut self, ms: u64) {
        let end = crate::timer::now_us() + ms.min(100) * 1000;
        while crate::timer::now_us() < end {}
    }
}

static mut AML: Option<Aml<Hw>> = None;
static mut TRIED: bool = false;

/// L'interprete con DSDT e SSDT caricate, se serve a qualcuno.
pub fn aml() -> Option<&'static mut Aml<Hw>> {
    // SAFETY: solo il core di avvio usa l'interprete (avvio, scrivania, risveglio).
    unsafe {
        if !TRIED {
            TRIED = true;
            let aml_tabs = || crate::acpi::tables().filter(|t| matches!(crate::acpi::bytes(*t).get(..4), Some(b"DSDT" | b"SSDT")));
            // Gli EISAID di quei nomi come li scrive iasl, o il secondo per esteso.
            let used = |w: &[u8]| matches!(w, [0x0C, 0x41, 0xD0, 0x0C, 0x0A | 0x50, ..] | [0x0C, 0x06, 0x10, 0, 1 | 0x0B, ..] | b"PNP0C50");
            if aml_tabs().any(|t| crate::acpi::bytes(t).windows(7).any(used)) {
                let mut a = Aml::new(Hw { ec: (0x62, 0x66) });
                for t in aml_tabs() {
                    let _ = a.load(crate::acpi::bytes(t));
                }
                if let Some(p) = a.ec_ports() {
                    a.host.ec = p;
                }
                a.init();
                AML = Some(a);
            }
        }
        (*core::ptr::addr_of_mut!(AML)).as_mut()
    }
}

/// Porte PCIe rivolte all'esterno secondo il firmware (`Aml::external_ports`). Con un interprete a parte: serve
/// prima di ogni driver, e solo a chi ha tabelle che ne parlano.
pub fn external_ports() -> alloc::vec::Vec<(u8, alloc::vec::Vec<(u8, u8)>)> {
    let tabs = || crate::acpi::tables().map(crate::acpi::bytes).filter(|t| matches!(t.get(..4), Some(b"DSDT" | b"SSDT")));
    if !tabs().any(|t| t.windows(18).any(|w| w == b"ExternalFacingPort")) {
        return alloc::vec::Vec::new();
    }
    let mut a = Aml::new(Hw { ec: (0x62, 0x66) });
    for t in tabs() {
        let _ = a.load(t);
    }
    a.external_ports()
}

/// Chiede al firmware il comando dell'USB4 (`Aml::usb4_control`). Con l'interprete di sempre, se c'è: ciò che il
/// firmware si segna deve restare.
pub fn usb4_control(want: u32) -> Option<u32> {
    if let Some(a) = aml() {
        return a.usb4_control(want);
    }
    let mut a = Aml::new(Hw { ec: (0x62, 0x66) });
    for t in crate::acpi::tables().map(crate::acpi::bytes).filter(|t| matches!(t.get(..4), Some(b"DSDT" | b"SSDT"))) {
        let _ = a.load(t);
    }
    a.usb4_control(want)
}

/// Batterie presenti (vuoto senza batteria o senza ACPI).
pub fn status() -> alloc::vec::Vec<Battery> {
    aml().map(|a| a.batteries()).unwrap_or_default()
}

/// Coperchio aperto, se le tabelle lo dicono.
pub fn lid_open() -> Option<bool> {
    aml()?.lid_open()
}

/// Alimentatore collegato, se le tabelle lo dicono.
pub fn ac() -> Option<bool> {
    aml()?.ac_online()
}

/// I collegamenti SoundWire del controller audio, coi valori che li descrivono.
pub fn soundwire() -> alloc::vec::Vec<(u8, alloc::collections::BTreeMap<alloc::string::String, u64>)> {
    aml().map(|a| a.soundwire()).unwrap_or_default()
}

/// Che cosa dice il firmware dei microfoni attaccati a un processore AMD. `None`: non è un portatile.
pub fn amd_mics() -> Option<haudio::acp::Said> {
    let (mics, wov) = aml()?.amd_mics();
    Some(haudio::acp::Said { mics, wov })
}
