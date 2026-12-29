//! I programmi di installazione di Windows letti **senza eseguirli** (docs/compat-layer.md §0.1): `.msi`, NSIS, Inno Setup, RAR e quelli fatti come Chrome. Se ne prendono
//! i file, il nome e le voci del menu Start; Installa ne fa un'app in un file solo. Quello che farebbero in più al computer
//! (servizi, driver, chiavi) non succede. In `mac` lo stesso per i pacchetti del Mac. Formati dai documenti pubblici, codice nostro.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod bit;
mod bz;
pub use bz::intero as bunzip;
mod cab;
mod cromo;
mod inno;
pub mod lzma;
pub mod mac;
mod msi;
mod msix;
pub use msix::rimando;
mod nsis;
mod rar;
mod sette;
mod setup;
pub use setup::raccolto;
pub mod app;
pub mod zip;

use alloc::string::String;
use alloc::vec::Vec;

pub type Esito<T> = Result<T, &'static str>;
pub use haiku_cushion::is_mac;
pub const ROTTO: &str = "Il programma di installazione è rovinato.";
pub const TROPPO: &str = "Dentro c'è troppa roba per la memoria di questo computer.";

/// Quello che c'è in un programma di installazione, coi percorsi come li vorrebbe lui: cominciano con una cartella che si sa
/// solo installando, col `$` davanti (`$INSTDIR`, `$ProgramFiles`, `$System`…, i nomi dei pacchetti `.msi`).
#[derive(Default)]
struct Voce {
    nome: String,
    versione: String,
    file: Vec<(String, Vec<u8>)>,
    menu: Vec<String>,
}

/// Così cominciano i caratteri che il programma vuole in quella di Windows.
pub const CARATTERI: &str = "$Fonts/";

/// Il programma, coi percorsi dalla sua cartella.
#[derive(Debug, Default)]
pub struct Dentro {
    pub nome: String,
    pub versione: String,
    pub file: Vec<(String, Vec<u8>)>,
    /// I programmi del menu Start.
    pub menu: Vec<String>,
    /// I percorsi partono dalla radice, e restano quelli: il programma li ha già scritti nel suo registro (`setup.rs`).
    pub radice: bool,
    /// Il programma serve solo ad aprire questo sito, che ha la sua icona (PNG o SVG).
    pub sito: Option<(String, Vec<u8>)>,
    /// Le estensioni dei file che apre.
    pub apre: Vec<String>,
    /// Quella che dice il pacchetto (PNG), se il programma non ne ha una sua.
    pub icona: Option<Vec<u8>>,
}

/// Le estensioni delle app nuove di Windows; con la `e` davanti sono cifrate dallo Store.
pub const MSIX: [&str; 8] = ["msix", "appx", "msixbundle", "appxbundle", "emsix", "eappx", "emsixbundle", "eappxbundle"];

/// È uno di quelli che si sanno aprire?
pub fn riconosci(b: &[u8]) -> bool {
    b.starts_with(msi::FIRMA) || nsis::inizio(b).is_some() || inno::riconosci(b) || rar::inizio(b).is_some() || cromo::riconosci(b) || msix::riconosci(b)
}

fn voce(b: &[u8], max: usize) -> Esito<Voce> {
    if b.starts_with(msi::FIRMA) { msi::apri(b, max) } else if inno::riconosci(b) { inno::apri(b, max) } else if rar::inizio(b).is_some() { rar::apri(b, max) } else if cromo::riconosci(b) { cromo::apri(b, max) } else { nsis::apri(b, max) }
}

/// `max`: quanti byte possono uscirne.
pub fn apri(b: &[u8], max: usize) -> Esito<Dentro> {
    if msix::riconosci(b) { return msix::apri(b, max); }
    let v = voce(b, max)?;
    let di_windows = |p: &str| !["$INSTDIR", "$TARGETDIR", "$ProgramFiles", "$LocalAppData"].iter().any(|s| p.starts_with(s));
    // La cartella del programma: quella comune a tutto quello che non va in una di Windows.
    let casa = |v: &[&str]| {
        let mut c = v.first().map_or(0, |p| p.rfind('/').map_or(0, |i| i + 1));
        for p in v {
            while !p.starts_with(&v[0][..c]) { c = v[0][..c - 1].rfind('/').map_or(0, |i| i + 1); }
        }
        v.first().map_or(String::new(), |p| p[..c].into())
    };
    let radice = casa(&v.file.iter().map(|f| f.0.as_str()).filter(|p| !di_windows(p)).collect::<Vec<_>>());
    let suo = |p: &str| p.strip_prefix(&*radice).filter(|_| !di_windows(p)).map(String::from);
    let mut d = Dentro { nome: v.nome, versione: v.versione, ..Dentro::default() };
    d.menu = v.menu.iter().filter_map(|p| suo(p)).collect();
    // Una libreria che andrebbe in Windows sta bene accanto al programma.
    let accanto = d.menu.first().and_then(|p| Some(p[..=p.rfind('/')?].into())).unwrap_or(String::new());
    let fuori = |p: &str| {
        let n = p.rsplit('/').next()?;
        match n.to_lowercase() {
            l if p.starts_with("$System") && l.ends_with(".dll") => Some(giunta(&accanto, n)),
            l if p.starts_with("$Font") && l.ends_with(".ttf") => Some(giunta(CARATTERI, n)),
            _ => None,
        }
    };
    let qui = |p: &str| suo(p).or_else(|| fuori(p));
    for (p, b) in v.file {
        let Some(p) = qui(&p) else { continue };
        // Due versioni dello stesso file: quella a 64 bit.
        match d.file.iter_mut().find(|f| f.0.eq_ignore_ascii_case(&p)) {
            Some(f) if a_64(&b) || !a_64(&f.1) => f.1 = b,
            Some(_) => {}
            None => d.file.push((p, b)),
        }
    }
    if d.file.is_empty() { return Err("Non contiene nessun programma: forse lo scarica da internet."); }
    Ok(d)
}

fn a_64(b: &[u8]) -> bool {
    b.starts_with(b"MZ") && n32(b, 0x3C).is_some_and(|p| n32(b, p) == Some(0x4550) && n16(b, p + 4) == Some(0x8664))
}
fn n16(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at.checked_add(2)?).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize)
}
fn n32(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at.checked_add(4)?).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
}
/// Testo UTF-8, o delle lingue dell'Europa occidentale.
fn testo(b: &[u8]) -> String {
    core::str::from_utf8(b).map_or_else(|_| b.iter().map(|&c| c as char).collect(), Into::into)
}
fn giunta(a: &str, b: &str) -> String {
    [a, b].concat()
}
