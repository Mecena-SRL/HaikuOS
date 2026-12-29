//! Lo scambio con gli altri programmi (docs/moviola.md §5): [`leggi`] dà un film di Moviola e un resoconto,
//! [`scrivi`] un file e un resoconto. I file vengono da fuori: niente panico, mai un film a metà senza dirlo.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod aaf;
pub mod aaf_scrive;
mod ale;
mod avb;
mod cantiere;
pub mod cfb;
mod drp;
mod edl;
mod fcpxml;
mod otio;
mod prproj;
mod xmeml;
mod xml;

use alloc::{string::String, vec::Vec};
pub use haiku_moviola::{Cadenza, Film, Id};

/// Che fine ha fatto una cosa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sorte {
    /// Non passa tale e quale: ci va vicino.
    Avvicinato,
    Perso,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Voce {
    pub sorte: Sorte,
    pub cosa: String,
    /// Il primo pezzo (o riga) in cui è successo.
    pub dove: String,
    pub quante: u32,
}

/// Ciò che non è passato intero. Vuoto = è passato tutto.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resoconto {
    pub voci: Vec<Voce>,
    /// Quanti pezzi sono passati.
    pub pezzi: u32,
}

impl Resoconto {
    pub(crate) fn nota(&mut self, sorte: Sorte, cosa: &str, dove: &str) {
        match self.voci.iter_mut().find(|v| v.sorte == sorte && v.cosa == cosa) {
            Some(v) => v.quante += 1,
            None => self.voci.push(Voce { sorte, cosa: cosa.into(), dove: dove.into(), quante: 1 }),
        }
    }
    pub(crate) fn perso(&mut self, cosa: &str, dove: &str) {
        self.nota(Sorte::Perso, cosa, dove)
    }
    pub(crate) fn vicino(&mut self, cosa: &str, dove: &str) {
        self.nota(Sorte::Avvicinato, cosa, dove)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formato {
    /// Lista di tagli CMX 3600.
    Edl,
    /// Avid Log Exchange: l'elenco delle riprese, senza montaggio.
    Ale,
    /// XML di Final Cut 7: lo leggono Premiere e Resolve.
    Xmeml,
    /// Final Cut Pro.
    Fcpxml,
    /// OpenTimelineIO.
    Otio,
    /// AAF, per Avid e Pro Tools (e lo aprono Premiere e Resolve).
    Aaf,
    /// Il progetto di Premiere. Solo lettura.
    Prproj,
    /// Il contenitore di Avid. Solo lettura.
    Avb,
    /// Il progetto di DaVinci Resolve. Solo lettura.
    Drp,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Errore {
    /// Non è un formato che si conosce.
    Sconosciuto,
    /// È di quel formato ma non si legge: dove e perché.
    Rotto(String),
}

pub struct Letto {
    pub formato: Formato,
    pub film: Film,
    pub resoconto: Resoconto,
}

/// Riconosce il formato dal contenuto (e dal nome, se non basta).
pub fn riconosci(nome: &str, byte: &[u8]) -> Option<Formato> {
    let t = testo(&byte[..byte.len().min(4096)]);
    let t = t.trim_start_matches('\u{feff}').trim_start();
    let est = nome.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if byte.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        Some(Formato::Aaf)
    } else if byte.starts_with(&[0x1f, 0x8b]) {
        Some(Formato::Prproj)
    } else if byte.get(2..8) == Some(b"Domain") {
        Some(Formato::Avb)
    } else if byte.starts_with(b"PK\x03\x04") {
        Some(Formato::Drp)
    } else if t.starts_with("Heading") {
        Some(Formato::Ale)
    } else if t.starts_with('{') && (est == "otio" || t.contains("OTIO_SCHEMA")) {
        Some(Formato::Otio)
    } else if est == "edl" || t.starts_with("TITLE:") {
        Some(Formato::Edl)
    } else if t.starts_with('<') && t.contains("<xmeml") {
        Some(Formato::Xmeml)
    } else if t.starts_with('<') && t.contains("<PremiereData") {
        Some(Formato::Prproj)
    } else if t.starts_with('<') && t.contains("<fcpxml") {
        Some(Formato::Fcpxml)
    } else {
        None
    }
}

/// `fps` serve dove il file non lo dice (EDL); `None` = lo si indovina.
pub fn leggi(nome: &str, byte: &[u8], fps: Option<Cadenza>) -> Result<Letto, Errore> {
    let formato = riconosci(nome, byte).ok_or(Errore::Sconosciuto)?;
    let base = nome.rsplit(['/', '\\']).next().unwrap_or(nome);
    let base = base.rsplit_once('.').map_or(base, |x| x.0);
    let (film, resoconto) = match formato {
        Formato::Edl => edl::leggi(base, &testo(byte), fps)?,
        Formato::Ale => ale::leggi(base, &testo(byte), fps)?,
        Formato::Xmeml => xmeml::leggi(base, &testo(byte))?,
        Formato::Fcpxml => fcpxml::leggi(base, &testo(byte))?,
        Formato::Otio => otio::leggi(base, &testo(byte))?,
        Formato::Aaf => aaf::leggi(base, byte)?,
        Formato::Prproj => prproj::leggi(base, byte)?,
        Formato::Avb => avb::leggi(base, byte)?,
        Formato::Drp => drp::leggi(base, byte)?,
    };
    Ok(Letto { formato, film, resoconto })
}

/// La sequenza `serie` del film nel formato chiesto. `None` = quel formato si legge soltanto. `ora`: i secondi dal 1970.
///
/// Un AAF rimanda ai file delle riprese; per metterci dentro il suono c'è [`aaf_scrive`].
pub fn scrivi(film: &Film, serie: Id, formato: Formato, ora: u64) -> Option<(Vec<u8>, Resoconto)> {
    let (s, r) = match formato {
        Formato::Prproj | Formato::Avb | Formato::Drp => return None,
        Formato::Aaf => {
            let mut n = cfb::Nastro::default();
            let (mut b, r) = aaf_scrive::chiudi(film, serie, (0, film.lunga(serie)), ora, &mut n, None);
            b.append(&mut n.esce);
            return Some((b, r));
        }
        Formato::Edl => edl::scrivi(film, serie),
        Formato::Ale => ale::scrivi(film),
        Formato::Xmeml => xmeml::scrivi(film, serie),
        Formato::Fcpxml => fcpxml::scrivi(film, serie),
        Formato::Otio => otio::scrivi(film, serie),
    };
    Some((s.into_bytes(), r))
}

/// UTF-8, UTF-16 col segno in testa, o Latin-1 (le EDL vecchie).
fn testo(b: &[u8]) -> alloc::borrow::Cow<'_, str> {
    let sedici =
        |f: fn([u8; 2]) -> u16| char::decode_utf16(b[2..].as_chunks::<2>().0.iter().map(|c| f(*c))).map(|c| c.unwrap_or('\u{fffd}')).collect::<String>();
    match b {
        [0xff, 0xfe, ..] => sedici(u16::from_le_bytes).into(),
        [0xfe, 0xff, ..] => sedici(u16::from_be_bytes).into(),
        _ => core::str::from_utf8(b).map_or_else(|_| b.iter().map(|&c| c as char).collect::<String>().into(), Into::into),
    }
}
