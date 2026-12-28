//! Permessi delle app isolate scelti dall'utente, salvati in `/Library/Permissions`.
//! Schermo e tastiera sono liberi (`Caps::FREE`); gli altri si chiedono una volta all'apertura e
//! si possono togliere dopo. Una riga per app: `nome<TAB>decisi<TAB>concessi` (bit esadecimali).
use alloc::{format, string::String, vec::Vec};
#[cfg(not(test))]
use core::ptr::addr_of_mut;
use haiku_caps::Caps;

struct Store {
    apps: Vec<(String, u32, u32)>,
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

/// (decisi, concessi) per `app`.
pub fn get(app: &str) -> (u32, u32) {
    store().apps.iter().find(|a| a.0 == app).map_or((0, 0), |a| (a.1, a.2))
}

/// Tra i permessi chiesti (`wants`): quelli concessi e quelli ancora da chiedere all'utente.
pub fn check(app: &str, wants: u32) -> (u32, u32) {
    let ((d, a), free) = (get(app), Caps::FREE.bits());
    (wants & (free | a), wants & !free & !d)
}

/// L'utente concede (`allow`) o nega i permessi `bits` ad `app`.
pub fn set(app: &str, bits: u32, allow: bool) {
    let s = store();
    let i = s.apps.iter().position(|a| a.0 == app).unwrap_or_else(|| {
        s.apps.push((app.into(), 0, 0));
        s.apps.len() - 1
    });
    let e = &mut s.apps[i];
    e.1 |= bits;
    e.2 = if allow { e.2 | bits } else { e.2 & !bits };
    s.dirty = true;
}

/// App cancellata, o aperta senza installarla e poi chiusa: le sue scelte non restano.
pub fn forget(app: &str) {
    crate::vie::set(app, crate::vie::Via::Tutte);
    let s = store();
    let n = s.apps.len();
    s.apps.retain(|a| a.0 != app);
    s.dirty |= s.apps.len() != n;
}

/// Testo di `/Library/Permissions`; le righe rovinate si saltano.
pub fn load(text: &str) {
    let hex = |s: Option<&str>| s.and_then(|v| u32::from_str_radix(v, 16).ok());
    store().apps = text
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let n = f.next()?;
            Some((n.into(), hex(f.next())?, hex(f.next())?))
        })
        .collect();
}

/// Testo da salvare, se qualcosa è cambiato dall'ultima chiamata.
pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| s.apps.iter().map(|(n, d, a)| format!("{n}\t{d:x}\t{a:x}\n")).collect())
}

/// Bit di `haiku-caps`, nell'ordine.
const NAMES: [&str; 13] = ["usare lo schermo", "usare la tastiera", "suonare", "leggere i file", "scrivere i file", "usare la rete", "avviare altre app", "restare attiva in background", "usare la fotocamera", "vedere le tue immagini", "vedere la tua musica e i tuoi filmati", "ascoltare dal microfono", "leggere i tuoi contatti"];

/// Nomi dei permessi in `bits`, tradotti.
pub fn names(bits: u32) -> Vec<&'static str> {
    (0..NAMES.len()).filter(|b| bits >> b & 1 != 0).map(|b| crate::lang::tr(NAMES[b])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chiede_una_volta_e_si_salva() {
        let bg = Caps::BACKGROUND.bits() | Caps::FREE.bits();
        assert_eq!(check("prova-perm", bg), (Caps::FREE.bits(), Caps::BACKGROUND.bits()));
        set("prova-perm", Caps::BACKGROUND.bits(), true);
        assert_eq!(check("prova-perm", bg), (bg, 0));
        let t = take_change().unwrap();
        assert!(take_change().is_none());
        set("prova-perm", Caps::BACKGROUND.bits(), false);
        assert_eq!(check("prova-perm", bg), (Caps::FREE.bits(), 0));
        load(&t);
        assert_eq!(get("prova-perm"), (0x80, 0x80));
        assert_eq!(names(0x81), ["usare lo schermo", "restare attiva in background"]);
    }
}
