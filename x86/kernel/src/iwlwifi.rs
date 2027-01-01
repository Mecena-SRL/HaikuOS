//! Wi-Fi Intel AX200, AX201, AX210, AX211, BE200 e BE201 su PCI: come si avvia il driver sans-io `haiku_iwl` (`iwl/`). Il
//! resto, comune alle altre schede, sta in `wifi.rs`. Mai provato su una scheda vera.
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;

use haiku_iwl::{chip, identify, regs, Error, Iwl};
use haiku_nicdrv::cage::Cage;
use haiku_wifi::mac::{Bss, Scan};

use crate::nicpci::{machine, KHw};
use crate::pci;
use crate::wifi::{why, Boot, Radio};

pub const DRIVER: &str = crate::fwbox::IW;

pub use chip::known;

/// Riconosce la scheda; il resto le carica il firmware.
pub fn open(d: pci::Dev, id: u16) -> Result<Boot, String> {
    let hw = machine(d, false, 0x4000, chip::dma_len(id)).ok_or("registri o memoria DMA non disponibili")?.calm();
    Ok(Box::new(move || {
        let mut hw = Cage::new(hw, regs::POLICY);
        let e = |e: Error| why(e.text(), e);
        let c = identify(&mut hw, id).map_err(|x| why(x.text(), x))?;
        let fw = crate::fwbox::get_packed(DRIVER, c.fw)?;
        let pnvm = c.pnvm.map_or(Ok(&[][..]), |f| crate::fwbox::get_packed(DRIVER, f))?;
        // Via dalla pila: la scheda porta con sé i buffer delle trame.
        Ok(Iwl::start(hw, c, fw, pnvm).map(Box::new).map_err(e)?)
    }))
}

impl Radio for Iwl<'static, Cage<KHw>> {
    fn about(&self) -> String {
        format!("Intel {}: {} canali", self.chip().name, self.channels().len())
    }
    fn reti(&mut self) -> Result<Scan<32>, String> {
        self.scan().map_err(|e| why(e.text(), e))
    }
    fn collega(&mut self, ssid: &[u8], password: &[u8], rnd: [u8; 96]) -> Result<Bss, (&'static str, String)> {
        self.connect(ssid, password, rnd).map_err(|e| (e.text(), why(e.text(), e)))
    }
    fn lascia(&mut self) {
        self.leave()
    }
    fn modo(&self) -> haiku_wifi::ht::Plan {
        self.plan().copied().unwrap_or_default()
    }
}
