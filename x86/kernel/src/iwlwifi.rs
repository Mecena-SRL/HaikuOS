//! Wi-Fi Intel AX200, AX201 e AX210 su PCI: colla del driver sans-io `haiku_iwl` (`iwl/`). La scheda sta
//! dentro la corazza dei registri, il firmware chiuso arriva dalla sandbox (`fwbox`), i dati
//! passano come una scheda di rete qualunque ("wifi" in `nic.rs`). Senza scheda o senza firmware
//! il sistema continua. Mai provato su una scheda vera.
use alloc::boxed::Box;
use alloc::format;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use haiku_iwl::{chip, identify, regs, Iwl};
use haiku_net::MTU as FRAME_MAX;
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::Nic;

use crate::console::puts;
use crate::nic::Port;
use crate::nicpci::{machine, KHw};
use crate::pci;

pub const DRIVER: &str = "wifi-iwlwifi";
/// Nome della scheda nel registro di `nic.rs`.
pub const PORT: &str = "wifi";

type Card = Iwl<'static, Cage<KHw>>;

static mut CARD: Option<Box<Card>> = None;
/// Chi usa la scheda: la rete, o un collegamento in corso (che dura secondi).
static BUSY: AtomicBool = AtomicBool::new(false);

/// La scheda, per chi ha preso `BUSY`.
fn card() -> Option<&'static mut Card> {
    // SAFETY: `CARD` si scrive solo in `init`; `BUSY` dà un solo padrone alla volta.
    unsafe { (*core::ptr::addr_of_mut!(CARD)).as_deref_mut() }
}

/// Usa la scheda se è libera. La rete non aspetta mai: durante un collegamento non ha dati.
fn try_with<R>(f: impl FnOnce(&mut Card) -> R) -> Option<R> {
    if BUSY.swap(true, Ordering::Acquire) {
        return None;
    }
    let r = card().map(f);
    BUSY.store(false, Ordering::Release);
    r
}

/// Come `try_with`, aspettando che la rete finisca il suo giro (al massimo 100 ms).
fn with<R>(f: impl FnOnce(&mut Card) -> R) -> Option<R> {
    if !crate::blkdev::wait_until(100_000, || !BUSY.swap(true, Ordering::Acquire)) {
        return None;
    }
    let r = card().map(f);
    BUSY.store(false, Ordering::Release);
    r
}

/// Le schede che questo driver riconosce.
pub fn present(key: (u16, u16)) -> bool {
    chip::known(key.0, key.1)
}

/// La scheda è partita?
pub fn ready() -> bool {
    // SAFETY: `CARD` si scrive solo in `init`, prima di chiunque la legga.
    unsafe { (*core::ptr::addr_of!(CARD)).is_some() }
}

/// Cerca la scheda, le carica il firmware e la lascia pronta a cercare reti.
pub fn init() {
    let mut found = None;
    pci::scan(|d| {
        let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
        if found.is_none() && present((d.vendor, id)) {
            found = Some((d, id));
        }
    });
    let Some((d, id)) = found else { return };
    puts(&format!("[wifi] Intel {:04x}:{:04x}: scheda mai provata su hardware vero\n", d.vendor, id));
    // Niente interrupt: si interroga.
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04);
    pci::write(d.bus, d.dev, d.func, 0x04, cmd & 0xffff | 1 << 10);
    let Some(hw) = machine(d, false, 0x4000, chip::dma_len(id)) else {
        return puts("[wifi] Intel: registri o memoria DMA non disponibili\n");
    };
    let mut hw = Cage::new(hw, regs::POLICY);
    let r = identify(&mut hw, id).map_err(|e| format!("{} ({:?})", e.text(), e)).and_then(|c| {
        let fw = crate::fwbox::get(DRIVER, c.fw)?;
        let pnvm = c.pnvm.map_or(Ok(&[][..]), |f| crate::fwbox::get(DRIVER, f))?;
        // Via dallo stack: la scheda porta con sé i buffer delle trame.
        Iwl::start(hw, c, fw, pnvm).map(Box::new).map_err(|e| format!("{} ({:?})", e.text(), e))
    });
    match r {
        Ok(c) => {
            let m = c.mac();
            puts(&format!(
                "[ok] wifi Intel {}: firmware avviato, {} canali, MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}\n",
                c.chip().name, c.channels().len(), m[0], m[1], m[2], m[3], m[4], m[5]
            ));
            // SAFETY: una volta sola all'avvio, dal core 0, prima della rete.
            unsafe { *core::ptr::addr_of_mut!(CARD) = Some(c) };
        }
        Err(e) => puts(&format!("[wifi] Intel ferma: {}\n", e)),
    }
}

/// La scheda nel registro della rete.
struct WifiPort([u8; 6]);

pub fn port() -> Option<Box<dyn Port>> {
    with(|c| c.mac()).map(|m| Box::new(WifiPort(m)) as Box<dyn Port>)
}

impl Port for WifiPort {
    fn name(&self) -> &'static str {
        PORT
    }
    fn mac(&self) -> [u8; 6] {
        self.0
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        try_with(|c| c.send(frame)).unwrap_or(false)
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], _us: u64) -> Option<usize> {
        try_with(|c| c.recv(out)).flatten()
    }
}

/// Reti viste, dalla più forte.
pub fn reti() -> Vec<haiku_desk::net::Rete> {
    match with(|c| c.scan()) {
        Some(Ok(n)) => n.iter().filter(|b| !b.ssid().is_empty()).map(crate::wifi::rete).collect(),
        Some(Err(e)) => {
            puts(&format!("[wifi] Intel, scansione: {} ({:?})\n", e.text(), e));
            Vec::new()
        }
        None => Vec::new(),
    }
}

/// Si collega e chiede un indirizzo per la rete nuova.
pub fn collega(ssid: &str, password: &str) -> Result<(), &'static str> {
    let mut rnd = [0u8; 96];
    for c in rnd.chunks_mut(32) {
        c.copy_from_slice(&crate::rng::bytes32());
    }
    let r = with(|c| c.connect(ssid.as_bytes(), password.as_bytes(), rnd)).ok_or("scheda occupata")?;
    match r {
        Ok(b) => {
            puts(&format!("[ok] wifi Intel: collegata sul canale {} ({} dBm)\n", b.channel, b.rssi));
            crate::nic::renew(PORT);
            Ok(())
        }
        Err(e) => {
            puts(&format!("[wifi] Intel, collegamento: {:?}\n", e));
            Err(e.text())
        }
    }
}
