//! Radio Wi-Fi del kernel viste da Impostazioni › Rete: una scheda PCI (Intel `iwlwifi`, Realtek
//! `rtw89`), che porta anche i dati come scheda di rete "wifi", o la chiavetta AR9271.
//!
//! La scheda sta dentro la corazza dei registri e il firmware chiuso arriva dalla sandbox
//! (`fwbox`). Senza scheda o senza firmware il sistema continua.
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Debug;
use core::sync::atomic::{AtomicBool, Ordering};

use haiku_desk::net::Rete;
use haiku_net::MTU as FRAME_MAX;
use haiku_nicdrv::Nic;
use haiku_wifi::mac::{Bss, Scan, Security};

use crate::console::puts;
use crate::nic::Port;
use crate::{ar9271, iwlwifi, pci, rtw89};

/// Nome della scheda nel registro di `nic.rs`.
pub const PORT: &str = "wifi";

/// Una scheda Wi-Fi PCI già avviata: rete cablata finta (`Nic`) più scansione e collegamento.
pub trait Radio: Nic {
    fn about(&self) -> String;
    fn reti(&mut self) -> Result<Scan<32>, String>;
    /// In errore: il testo per chi usa il computer e quello per il registro.
    fn collega(&mut self, ssid: &[u8], password: &[u8], rnd: [u8; 96]) -> Result<Bss, (&'static str, String)>;
}

/// Errore di un driver per il registro.
pub fn why(text: &str, e: impl Debug) -> String {
    format!("{} ({:?})", text, e)
}

static mut CARD: Option<Box<dyn Radio>> = None;
/// Chi usa la scheda: la rete, o un collegamento in corso (che dura secondi).
static BUSY: AtomicBool = AtomicBool::new(false);

/// Usa la scheda, per chi ha preso `BUSY`, e la lascia.
fn held<R>(f: impl FnOnce(&mut dyn Radio) -> R) -> Option<R> {
    // SAFETY: `CARD` si scrive solo in `init`; `BUSY` dà un solo padrone alla volta.
    let card = unsafe { (*core::ptr::addr_of_mut!(CARD)).as_deref_mut() };
    let r = card.map(|c| f(c));
    BUSY.store(false, Ordering::Release);
    r
}

/// Usa la scheda se è libera. La rete non aspetta mai: durante un collegamento non ha dati.
fn try_with<R>(f: impl FnOnce(&mut dyn Radio) -> R) -> Option<R> {
    if BUSY.swap(true, Ordering::Acquire) { None } else { held(f) }
}

/// Come `try_with`, aspettando che la rete finisca il suo giro (al massimo 100 ms).
fn with<R>(f: impl FnOnce(&mut dyn Radio) -> R) -> Option<R> {
    crate::blkdev::wait_until(100_000, || !BUSY.swap(true, Ordering::Acquire)).then(|| held(f)).flatten()
}

type Start = fn(pci::Dev, u16) -> Result<Box<dyn Radio>, String>;

/// Il driver della scheda, se c'è.
fn driver((vendor, device): (u16, u16)) -> Option<Start> {
    if iwlwifi::known(vendor, device) {
        Some(iwlwifi::start)
    } else if rtw89::known(vendor, device) {
        Some(rtw89::start)
    } else {
        None
    }
}

/// Le schede PCI che questi driver riconoscono.
pub fn present(key: (u16, u16)) -> bool {
    driver(key).is_some()
}

/// La scheda PCI è partita?
fn ready() -> bool {
    // SAFETY: `CARD` si scrive solo in `init`, prima di chiunque la legga.
    unsafe { (*core::ptr::addr_of!(CARD)).is_some() }
}

/// Cerca la prima scheda, le carica il firmware e la lascia pronta a cercare reti.
pub fn init() {
    let mut found = None;
    pci::scan(|d| {
        let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
        if found.is_none() {
            found = driver((d.vendor, id)).map(|s| (d, id, s));
        }
    });
    let Some((d, id, start)) = found else { return };
    puts(&format!("[wifi] {:04x}:{:04x}: scheda mai provata su hardware vero\n", d.vendor, id));
    // Niente interrupt: si interroga.
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04);
    pci::write(d.bus, d.dev, d.func, 0x04, cmd & 0xffff | 1 << 10);
    match start(d, id) {
        Ok(c) => {
            let m = c.mac();
            puts(&format!(
                "[ok] wifi {}, MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}\n",
                c.about(), m[0], m[1], m[2], m[3], m[4], m[5]
            ));
            // SAFETY: una volta sola all'avvio, dal core 0, prima della rete.
            unsafe { *core::ptr::addr_of_mut!(CARD) = Some(c) };
        }
        Err(e) => puts(&format!("[wifi] ferma: {}\n", e)),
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

/// Una rete trovata, per la scrivania.
pub fn rete(b: &Bss) -> Rete {
    Rete {
        nome: core::str::from_utf8(b.ssid()).unwrap_or("?").into(),
        canale: b.channel,
        segnale: b.rssi,
        protetta: b.security != Security::Open,
        ok: b.security != Security::Other,
    }
}

/// Reti viste, dalla più forte (alcuni secondi).
pub fn reti() -> Vec<Rete> {
    if !ready() {
        return ar9271::reti();
    }
    match with(|c| c.reti()) {
        Some(Ok(n)) => n.iter().filter(|b| !b.ssid().is_empty()).map(rete).collect(),
        Some(Err(e)) => {
            puts(&format!("[wifi] scansione: {}\n", e));
            Vec::new()
        }
        None => Vec::new(),
    }
}

/// Collegamento scelto dalle Impostazioni; poi si chiede un indirizzo per la rete nuova.
pub fn collega(ssid: &str, password: &str) -> Result<(), &'static str> {
    if !ready() {
        return ar9271::collega(ssid, password);
    }
    let mut rnd = [0u8; 96];
    for c in rnd.chunks_mut(32) {
        c.copy_from_slice(&crate::rng::bytes32());
    }
    match with(|c| c.collega(ssid.as_bytes(), password.as_bytes(), rnd)).ok_or("scheda occupata")? {
        Ok(b) => {
            puts(&format!("[ok] wifi: collegata sul canale {} ({} dBm)\n", b.channel, b.rssi));
            crate::nic::renew(PORT);
            Ok(())
        }
        Err((text, log)) => {
            puts(&format!("[wifi] collegamento: {}\n", log));
            Err(text)
        }
    }
}
