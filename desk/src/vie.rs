//! Preferenze di rete per app (Impostazioni › Rete, docs/rete-fusione.md): da quali schede può uscire
//! ogni app. Il kernel le legge a ogni connessione nuova; stanno in `/Library/NetworkPreferences`, una
//! riga per app: `nome<TAB>scelta`. Chi non è nell'elenco usa tutte le schede.
use alloc::{format, string::String, vec::Vec};
#[cfg(not(test))]
use core::ptr::addr_of_mut;

/// Nomi delle voci di sistema (le app installate usano la loro chiave dei permessi).
pub const BROWSER: &str = "Browser";
pub const AGGIORNAMENTI: &str = "Aggiornamenti di sistema";
pub const ASSISTENTE: &str = "Assistente";
pub const PASSWORD: &str = "Password trapelate";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Via {
    /// Tutte le schede, sceglie il sistema.
    #[default]
    Tutte,
    /// Solo cavo: se è staccato, l'app resta senza rete.
    Cavo,
    /// Solo Wi-Fi: se è spento, l'app resta senza rete.
    Wifi,
    /// Evita modem e telefono via USB finché c'è un'altra scheda che funziona.
    NoModem,
    /// Solo VPN (`crate::vpn`): se è spenta o cade, l'app resta senza rete.
    Vpn,
}

pub const SCELTE: [(Via, &str, &str); 5] = [(Via::Tutte, "Tutte", "tutte"), (Via::Cavo, "Cavo", "cavo"), (Via::Wifi, "Wi-Fi", "wifi"), (Via::NoModem, "No modem", "no-modem"), (Via::Vpn, "VPN", "vpn")];

struct Store {
    apps: Vec<(String, Via)>,
    dirty: bool,
}

#[cfg(not(test))]
fn store() -> &'static mut Store {
    static mut STORE: Store = Store { apps: Vec::new(), dirty: false };
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

/// Le prove girano su più thread: a ognuna il suo.
#[cfg(test)]
fn store() -> &'static mut Store {
    std::thread_local!(static S: *mut Store = Box::into_raw(Box::new(Store { apps: Vec::new(), dirty: false })));
    // SAFETY: il puntatore è di questo thread e non si libera mai.
    unsafe { &mut *S.with(|s| *s) }
}

pub fn get(app: &str) -> Via {
    store().apps.iter().find(|a| a.0 == app).map_or(Via::Tutte, |a| a.1)
}

pub fn set(app: &str, v: Via) {
    if get(app) == v {
        return;
    }
    let s = store();
    s.apps.retain(|a| a.0 != app);
    if v != Via::Tutte {
        s.apps.push((app.into(), v));
    }
    s.dirty = true;
}

/// Testo di `/Library/NetworkPreferences`; le righe rovinate si saltano.
pub fn load(text: &str) {
    store().apps = text
        .lines()
        .filter_map(|l| {
            let (n, v) = l.split_once('\t')?;
            let v = SCELTE.iter().find(|s| s.2 == v)?.0;
            (v != Via::Tutte).then(|| (n.into(), v))
        })
        .collect();
}

/// Testo da salvare, se qualcosa è cambiato dall'ultima chiamata.
pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| s.apps.iter().map(|(n, v)| format!("{n}\t{}\n", SCELTE[*v as usize].2)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scelte_salvate_e_rilette() {
        for (i, s) in SCELTE.iter().enumerate() {
            assert_eq!(s.0 as usize, i);
        }
        assert_eq!(get(BROWSER), Via::Tutte);
        set(BROWSER, Via::Tutte);
        assert_eq!(take_change(), None);
        set(BROWSER, Via::Cavo);
        set("org.prova.chat", Via::NoModem);
        let t = take_change().unwrap();
        assert_eq!(t, "Browser\tcavo\norg.prova.chat\tno-modem\n");
        assert_eq!(take_change(), None);
        load("");
        assert_eq!(get(BROWSER), Via::Tutte);
        load(&format!("{t}rovinata\nX\tboh\n"));
        assert_eq!((get(BROWSER), get("org.prova.chat"), get("X")), (Via::Cavo, Via::NoModem, Via::Tutte));
        // App disinstallata: va via anche la sua scelta.
        crate::perms::forget("org.prova.chat");
        assert_eq!(take_change().unwrap(), "Browser\tcavo\n");
    }
}
