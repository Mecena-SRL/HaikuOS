//! Radio Wi-Fi del kernel viste da Impostazioni › Rete: la scheda Intel (`iwlwifi`), che porta
//! anche i dati, e la chiavetta AR9271.
use alloc::vec::Vec;

use haiku_desk::net::Rete;
use haiku_wifi::mac::{Bss, Security};

use crate::{ar9271, iwlwifi};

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
    if iwlwifi::ready() { iwlwifi::reti() } else { ar9271::reti() }
}

/// Collegamento scelto dalle Impostazioni.
pub fn collega(ssid: &str, password: &str) -> Result<(), &'static str> {
    if iwlwifi::ready() { iwlwifi::collega(ssid, password) } else { ar9271::collega(ssid, password) }
}
