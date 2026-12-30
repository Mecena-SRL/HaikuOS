//! I pacchetti del Mac letti **senza eseguirli** (docs/compat-layer.md §0.4): immagini disco `.dmg` (con dentro HFS+ o APFS) e pacchetti
//! `.pkg`. Se ne prendono i file, coi permessi e i collegamenti; gli script di installazione non girano. Formati dai documenti
//! pubblici di Apple e dalle descrizioni libere di chi li ha studiati, codice nostro.
mod apfs;
pub mod app;
mod dmg;
mod hfs;
mod iso;
mod pkg;
pub mod plist;
pub use pkg::xz;
#[cfg(test)]
mod prove;
mod lzfse;
mod zfs;

use crate::Esito;
use alloc::string::String;
use alloc::vec::Vec;

/// Un file con il suo percorso dalla cima, senza `/` davanti.
#[derive(Debug, Clone, PartialEq)]
pub enum Cosa {
    /// `segni`: quelli di un pacchetto, se si esegue e la data.
    File { byte: Vec<u8>, segni: u32 },
    /// Porta a un altro percorso.
    Link(String),
}
impl Cosa {
    /// Un file coi permessi `modo` di Unix, cambiato l'ultima volta a `unix`.
    fn file(byte: Vec<u8>, modo: usize, unix: u64) -> Cosa {
        Cosa::File { byte, segni: haiku_pkg::datato((modo & 0o111 != 0) as u32 * haiku_pkg::EXEC, unix) }
    }
}
pub type Roba = Vec<(String, Cosa)>;

/// Quello che c'è nel pacchetto.
#[derive(Debug, Default)]
pub struct Aperto {
    pub nome: String,
    pub versione: String,
    pub roba: Roba,
}

pub fn riconosci(b: &[u8]) -> bool {
    b.starts_with(b"xar!") || dmg::riconosci(b)
}

/// `max`: quanti byte possono uscirne.
pub fn apri(b: &[u8], max: usize) -> Esito<Aperto> {
    let a = intero(b, max)?;
    // Nessun file esce dalla sua cartella.
    if a.roba.iter().any(|r| r.0.split('/').any(|x| matches!(x, "" | "." | ".."))) { return Err(ROTTO); }
    Ok(a)
}
fn intero(b: &[u8], max: usize) -> Esito<Aperto> {
    if b.starts_with(b"xar!") { return pkg::apri(b, max); }
    let mut a = dmg::apri(b, max)?;
    // Un disco con dentro solo un pacchetto da installare (e i suoi «leggimi»): si apre quello.
    let app = a.roba.iter().any(|f| f.0.contains(".app/Contents/"));
    let pacchi: Vec<usize> = (0..a.roba.len()).filter(|&i| matches!(&a.roba[i].1, Cosa::File { byte, .. } if byte.starts_with(b"xar!"))).collect();
    if let ([i], false) = (&pacchi[..], app) {
        let Cosa::File { byte, .. } = a.roba.swap_remove(*i).1 else { return Err(ROTTO) };
        return pkg::apri(&byte, max);
    }
    Ok(a)
}

const ROTTO: &str = "Il pacchetto è rovinato.";
/// Quanti file al massimo.
const FILE_MAX: usize = 200_000;

fn b16(b: &[u8], at: usize) -> Option<usize> { b.get(at..at.checked_add(2)?).map(|x| u16::from_be_bytes([x[0], x[1]]) as usize) }
fn b32(b: &[u8], at: usize) -> Option<usize> { b.get(at..at.checked_add(4)?).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as usize) }
fn b64(b: &[u8], at: usize) -> Option<usize> { usize::try_from((b32(b, at)? as u64) << 32 | b32(b, at + 4)? as u64).ok() }
fn l16(b: &[u8], at: usize) -> Option<usize> { b.get(at..at.checked_add(2)?).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize) }
fn l32(b: &[u8], at: usize) -> Option<usize> { b.get(at..at.checked_add(4)?).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize) }
fn l64(b: &[u8], at: usize) -> Option<u64> { Some(l32(b, at)? as u64 | (l32(b, at + 4)? as u64) << 32) }

/// Un disco da leggere a pezzi.
trait Disco {
    fn leggi(&mut self, at: u64, n: usize) -> Esito<Vec<u8>>;
}
