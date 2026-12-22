//! Wi-Fi Realtek RTL8852BE su PCI: come si avvia il driver sans-io `haiku_rtw89` (`rtw89/`). Il
//! resto, comune alle altre schede, sta in `wifi.rs`. Mai provato su una scheda vera.
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;

use haiku_nicdrv::cage::Cage;
use haiku_rtw89::{regs, Rtw, DMA_LEN};
use haiku_wifi::mac::{Bss, Scan};

use crate::nicpci::{machine_mem, KHw};
use crate::pci;
use crate::wifi::{why, Radio};

pub const DRIVER: &str = "wifi-rtw89";
const FIRMWARE: &str = "rtw8852b_fw-2.bin";

pub use haiku_rtw89::known;

/// Accende la scheda e le carica il firmware.
pub fn start(d: pci::Dev, _id: u16) -> Result<Box<dyn Radio>, String> {
    let hw = machine_mem(d, regs::BAR_LEN as u64, DMA_LEN).ok_or("registri o memoria DMA non disponibili")?;
    let fw = crate::fwbox::get(DRIVER, FIRMWARE)?;
    // Via dallo stack: la scheda porta con sé i buffer delle trame.
    Ok(Rtw::start(Cage::new(hw, regs::POLICY), fw).map(Box::new).map_err(|e| why(e.text(), e))?)
}

impl Radio for Rtw<'static, Cage<KHw>> {
    fn about(&self) -> String {
        let (cv, rfe, _) = self.about();
        format!("Realtek RTL8852BE versione {}, radio {}", cv, rfe)
    }
    fn reti(&mut self) -> Result<Scan<32>, String> {
        self.scan().map_err(|e| why(e.text(), e))
    }
    fn collega(&mut self, ssid: &[u8], password: &[u8], rnd: [u8; 96]) -> Result<Bss, (&'static str, String)> {
        self.connect(ssid, password, rnd).map_err(|e| (e.text(), why(e.text(), e)))
    }
}
