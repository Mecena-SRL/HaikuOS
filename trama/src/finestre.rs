//! Finestre: i telefoni aprono la rete solo a orari concordati sull'orologio vero (non da quando
//! si imposta). Gli intervalli sono divisori dell'ora, così due persone con intervalli diversi si
//! incontrano sempre alla finestra dell'intervallo più lungo. Dentro la finestra l'inizio è
//! sfasato di qualche secondo in modo uguale sui due telefoni (deriva dal segreto condiviso): chi
//! guarda da fuori non vede orari regolari.
use crate::mac;

/// Intervalli ammessi, in minuti (tutti dividono 60).
pub const INTERVALS: [u32; 6] = [1, 5, 10, 15, 30, 60];

/// Quanto resta aperta la finestra, in secondi, e di quanto può slittare l'inizio.
pub const OPEN_S: u64 = 20;
pub const SPREAD_S: u64 = 25;

/// Porta un intervallo a uno ammesso (il più vicino per eccesso, al massimo 60).
pub fn clamp(minutes: u32) -> u32 {
    *INTERVALS.iter().find(|&&i| i >= minutes).unwrap_or(&60)
}

/// Intervallo con cui due persone si incontrano.
pub fn common(a: u32, b: u32) -> u32 {
    clamp(a).max(clamp(b))
}

/// Inizio (in secondi) della finestra numero `slot` per l'intervallo `interval` (minuti).
pub fn slot_start(key: &[u8; 32], interval: u32, slot: u64) -> u64 {
    let off = u64::from_le_bytes(mac(key, &[b"trama-window", &slot.to_le_bytes(), &interval.to_le_bytes()])[..8].try_into().expect("8")) % SPREAD_S;
    slot * clamp(interval) as u64 * 60 + off
}

/// Prossima finestra comune che non è ancora finita (la corrente, se `now_s` ci cade dentro).
/// `key`: segreto della conversazione, uguale sui due telefoni; `a`, `b`: gli intervalli scelti.
pub fn next(key: &[u8; 32], a: u32, b: u32, now_s: u64) -> u64 {
    let i = common(a, b);
    let mut slot = now_s / (i as u64 * 60);
    loop {
        let s = slot_start(key, i, slot);
        if s + OPEN_S > now_s {
            return s;
        }
        slot += 1;
    }
}

/// La finestra comune è aperta adesso.
pub fn is_open(key: &[u8; 32], a: u32, b: u32, now_s: u64) -> bool {
    let s = next(key, a, b, now_s);
    s <= now_s && now_s < s + OPEN_S
}
