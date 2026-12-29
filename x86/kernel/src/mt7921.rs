//! Wi-Fi MediaTek MT7921, MT7922, MT7920, MT7902 e MT7925 su PCI: come si avvia il driver sans-io
//! `haiku_mt7921` (`mt7921/`).
//! Il resto, comune alle altre schede, sta in `wifi.rs`. Mai provato su una scheda vera.
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;

use haiku_mt7921::{Mt, DMA_LEN};
use haiku_nicdrv::cage::Cage;
use haiku_wifi::mac::{Bss, Scan};

use crate::nicpci::{machine_mem, KHw};
use crate::pci;
use crate::wifi::{why, Boot, Radio};

pub fn known(vendor: u16, device: u16) -> bool {
    haiku_mt7921::known(vendor, device).is_some()
}

/// Prende la scheda; il resto l'accende e le carica il firmware.
pub fn open(d: pci::Dev, id: u16) -> Result<Boot, String> {
    let model = haiku_mt7921::known(d.vendor, id).ok_or("scheda sconosciuta")?;
    let (span, policy) = model.registers();
    let hw = machine_mem(d, span as u64, DMA_LEN).ok_or("registri o memoria DMA non disponibili")?.calm();
    Ok(Box::new(move || {
        let [patch, ram] = model.files();
        let get = |f| crate::fwbox::get_packed(crate::fwbox::MT, f);
        let (patch, ram) = (get(patch)?, get(ram)?);
        // Via dalla pila: la scheda porta con sé i buffer delle trame.
        Ok(Mt::start(Cage::new(hw, policy), model, patch, ram).map(Box::new).map_err(|e| why(e.text(), e))?)
    }))
}

impl Radio for Mt<'static, Cage<KHw>> {
    fn about(&self) -> String {
        let (model, streams) = self.about();
        format!("MediaTek {}, {} flussi", model.name(), streams)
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
        self.plan()
    }
}
