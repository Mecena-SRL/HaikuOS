//! Le impostazioni del sistema salvate in `/Library`: le carica e le scrive chi ospita la scrivania
//! (il kernel, o il processo fuori dal kernel). Restano fuori utenti, password, VPN, Wi-Fi e messaggi.
use alloc::string::String;

pub struct Voce {
    /// Nome del file in `/Library`.
    pub nome: &'static str,
    /// Riga del registro quando è salvata.
    pub salvata: &'static str,
    pub carica: fn(&str),
    pub prendi: fn() -> Option<String>,
}

pub const VOCI: [Voce; 7] = [
    Voce { nome: "Language", salvata: "lingua salvata", carica: crate::lang::load, prendi: || crate::lang::take_change().map(Into::into) },
    Voce { nome: "Permissions", salvata: "permessi salvati in /Library/Permissions", carica: crate::perms::load, prendi: crate::perms::take_change },
    Voce { nome: "Bluetooth", salvata: "bluetooth: dispositivi salvati", carica: crate::bluetooth::load, prendi: crate::bluetooth::take_change },
    Voce { nome: "Sound", salvata: "suono: scelta salvata", carica: crate::porte::load, prendi: crate::porte::take_change },
    Voce { nome: "NetworkAddresses", salvata: "indirizzi a mano salvati", carica: crate::net::load, prendi: crate::net::take_change },
    Voce { nome: "NetworkPreferences", salvata: "preferenze di rete per app salvate", carica: crate::vie::load, prendi: crate::vie::take_change },
    Voce { nome: "Setup", salvata: "primo avvio salvato", carica: crate::setup::load, prendi: crate::setup::take_change },
];
