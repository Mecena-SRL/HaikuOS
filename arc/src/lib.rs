//! Archivi letti come cartelle: l'elenco viene dall'indice, un file si scompatta solo quando serve.
//! Legge ZIP, RAR 4 e 5, 7z, tar (gz, bz2, xz, zst, lzma), i file compressi da soli e Origami (`.ori`);
//! scrive Origami, ZIP, 7z e tar. RAR solo in lettura: la licenza unrar vieta di ricrearne il compressore.
//! I dati sono di altri: niente `unsafe`, percorsi ripuliti, uscita sempre limitata (docs/archivi.md).
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod codec;
mod cripto;
mod flusso;
pub mod ori;
mod rar;
mod sevenz;
mod tar;
mod zip;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Errore {
    Rotto,
    /// Manca la password, o è sbagliata.
    Password,
    /// Più grande di quanto concesso (o una bomba).
    Troppo,
    /// Un metodo o una variante che non si legge.
    NonSupportato,
}

impl Errore {
    pub fn parole(self) -> &'static str {
        match self {
            Errore::Rotto => "L'archivio è rovinato.",
            Errore::Password => "Password mancante o sbagliata.",
            Errore::Troppo => "Dentro c'è troppa roba per la memoria di questo computer.",
            Errore::NonSupportato => "È fatto in un modo che non si sa ancora leggere.",
        }
    }
}

pub type Esito<T> = Result<T, Errore>;
/// Da dove si legge l'archivio: a intervalli, così non serve averlo tutto in memoria.
pub trait Sorgente {
    fn lungo(&self) -> u64;
    /// Riempie `o` coi byte da `da` (già controllato: stanno dentro).
    fn in_(&self, da: u64, o: &mut [u8]) -> Esito<()>;
}

impl Sorgente for Vec<u8> {
    fn lungo(&self) -> u64 {
        self.len() as u64
    }
    fn in_(&self, da: u64, o: &mut [u8]) -> Esito<()> {
        o.copy_from_slice(fetta(self, da, o.len() as u64)?);
        Ok(())
    }
}

pub type Dati = alloc::rc::Rc<dyn Sorgente>;

/// `[da, da + n)` sta nell'archivio.
pub(crate) fn dentro(b: &Dati, da: u64, n: u64) -> Esito<()> {
    da.checked_add(n).filter(|&f| f <= b.lungo()).map(|_| ()).ok_or(Errore::Rotto)
}

/// I byte `[da, da + n)`; `Troppo` se non stanno in memoria.
pub(crate) fn leggi(b: &Dati, da: u64, n: u64) -> Esito<Vec<u8>> {
    dentro(b, da, n)?;
    let n = usize::try_from(n).map_err(|_| Errore::Troppo)?;
    let mut o = Vec::new();
    o.try_reserve_exact(n).map_err(|_| Errore::Troppo)?;
    o.resize(n, 0);
    b.in_(da, &mut o)?;
    Ok(o)
}

/// I primi byte, quanti ce ne sono fino a `n`.
pub(crate) fn inizio(b: &Dati, n: u64) -> Esito<Vec<u8>> {
    leggi(b, 0, n.min(b.lungo()))
}

/// Misura massima di un indice o di un'intestazione.
pub(crate) const MAX_INDICE: usize = 16 << 20;
pub(crate) const MAX_VOCI: usize = 1 << 16;

#[derive(Debug, Clone, Default)]
pub struct Voce {
    /// Percorso relativo con `/`, già ripulito (niente `..`, niente radice).
    pub nome: String,
    pub cartella: bool,
    pub size: u64,
    /// Secondi dal 1970 (0 = non si sa).
    pub mtime: u64,
    pub cifrata: bool,
}

/// Dove vanno i byte, un pezzo per volta.
pub type Uscita<'a> = &'a mut dyn FnMut(&[u8]) -> Esito<()>;

pub(crate) trait Formato {
    fn voci(&self) -> &[Voce];
    fn estrai_su(&mut self, i: usize, out: Uscita) -> Esito<()>;
    fn estrai(&mut self, i: usize) -> Esito<Vec<u8>> {
        let mut o = Vec::new();
        o.try_reserve_exact(self.voci()[i].size as usize).map_err(|_| Errore::Troppo)?;
        self.estrai_su(i, &mut |d| {
            o.extend_from_slice(d);
            Ok(())
        })?;
        Ok(o)
    }
}

pub struct Archivio {
    f: Box<dyn Formato>,
    pub tipo: Tipo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    Origami,
    Zip,
    SetteZ,
    Rar,
    Tar,
    Uno,
}

/// Il tipo dai primi byte (il nome conta solo per `.lzma`, che non ne ha).
pub fn riconosci(b: &[u8], nome: &str) -> Option<Tipo> {
    Some(if b.starts_with(ori::FIRMA) {
        Tipo::Origami
    } else if b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06") {
        Tipo::Zip
    } else if b.starts_with(b"7z\xBC\xAF\x27\x1C") {
        Tipo::SetteZ
    } else if b.starts_with(b"Rar!\x1A\x07") {
        Tipo::Rar
    } else if b.get(257..262) == Some(b"ustar") {
        Tipo::Tar
    } else if tar::flusso(b, nome).is_some() {
        Tipo::Uno
    } else {
        return None;
    })
}

impl Archivio {
    /// `nome` del file (serve per i file compressi da soli).
    pub fn apri(b: Dati, nome: &str, password: Option<&str>) -> Esito<Archivio> {
        let tipo = riconosci(&inizio(&b, 512)?, nome).ok_or(Errore::NonSupportato)?;
        let f: Box<dyn Formato> = match tipo {
            Tipo::Origami => Box::new(ori::Origami::apri(b, password)?),
            Tipo::Zip => Box::new(zip::Zip::apri(b, password)?),
            Tipo::SetteZ => Box::new(sevenz::SetteZ::apri(b, password)?),
            Tipo::Rar => Box::new(rar::Rar::apri(b, password)?),
            Tipo::Tar | Tipo::Uno => return tar::apri(b, nome),
        };
        Ok(Archivio { f, tipo })
    }

    pub fn voci(&self) -> &[Voce] {
        self.f.voci()
    }

    pub fn estrai(&mut self, i: usize, max: usize) -> Esito<Vec<u8>> {
        let v = self.f.voci().get(i).ok_or(Errore::Rotto)?;
        if v.size > max as u64 {
            return Err(Errore::Troppo);
        }
        self.f.estrai(i)
    }

    /// Come `estrai`, ma a pezzi e senza tetto. Un errore può arrivare dopo i primi pezzi: chi riceve li butta.
    pub fn estrai_su(&mut self, i: usize, out: Uscita) -> Esito<()> {
        self.f.voci().get(i).ok_or(Errore::Rotto)?;
        self.f.estrai_su(i, out)
    }
}

/// Un file da mettere in un archivio nuovo; una cartella ha `dati` vuoti.
pub struct File<'a> {
    pub nome: &'a str,
    pub cartella: bool,
    pub dati: &'a dyn Sorgente,
    pub mtime: u64,
}

/// I dati di una cartella.
pub static NIENTE: Vec<u8> = Vec::new();

/// Un file tutto in memoria, per i formati che non si scrivono a pezzi (tar).
pub(crate) struct Intero<'a> {
    pub nome: &'a str,
    pub cartella: bool,
    pub dati: Vec<u8>,
    pub mtime: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crea {
    Origami,
    Zip,
    SetteZ,
    Tar,
    TarGz,
    TarXz,
    TarZst,
}

/// Un archivio nuovo. La password vale per Origami, ZIP (AES-256) e 7z (AES-256, nomi compresi); `seme`
/// sono 32 byte casuali, obbligatori se c'è la password.
pub fn crea(come: Crea, file: &[File], password: Option<&str>, seme: &[u8; 32]) -> Esito<Vec<u8>> {
    let mut o = Vec::new();
    let testa = crea_su(come, file, password, seme, &mut |d| {
        o.extend_from_slice(d);
        Ok(())
    })?;
    if let Some(t) = testa {
        o[..32].copy_from_slice(&t);
    }
    Ok(o)
}

/// Come `crea`, ma esce a pezzi e in coda. Origami, ZIP e 7z leggono anche i file a pezzi; tar no. Il 7z
/// rende i 32 byte di testa, da riscrivere all'inizio a lavoro finito.
pub fn crea_su(come: Crea, file: &[File], password: Option<&str>, seme: &[u8; 32], out: Uscita) -> Esito<Option<[u8; 32]>> {
    let password = password.filter(|p| !p.is_empty());
    if password.is_some() && !matches!(come, Crea::Origami | Crea::Zip | Crea::SetteZ) {
        return Err(Errore::NonSupportato);
    }
    let interi = || -> Esito<Vec<Intero>> { file.iter().map(|f| Ok(Intero { nome: f.nome, cartella: f.cartella, dati: leggi_tutto(f.dati)?, mtime: f.mtime })).collect() };
    match come {
        Crea::Origami => ori::crea_su(file, password, seme, ori::Opzioni::default(), out)?,
        Crea::Zip => zip::crea_su(file, password, seme, out)?,
        Crea::SetteZ => return sevenz::crea_su(file, password, seme, out).map(Some),
        _ => out(&tar::crea(come, &interi()?)?)?,
    }
    Ok(None)
}

fn leggi_tutto(s: &dyn Sorgente) -> Esito<Vec<u8>> {
    pezzo(s, 0, usize::try_from(s.lungo()).map_err(|_| Errore::Troppo)?)
}

/// `n` byte di un file da mettere nell'archivio.
pub(crate) fn pezzo(s: &dyn Sorgente, da: u64, n: usize) -> Esito<Vec<u8>> {
    let mut o = Vec::new();
    o.try_reserve_exact(n).map_err(|_| Errore::Troppo)?;
    o.resize(n, 0);
    s.in_(da, &mut o)?;
    Ok(o)
}

/// Il percorso senza insidie: niente `..`, radici, lettere di disco o caratteri di controllo.
pub(crate) fn pulito(n: &str) -> Option<String> {
    let mut out = String::new();
    for p in n.split(['/', '\\']) {
        if matches!(p, "" | "." | "..") || (out.is_empty() && p.len() == 2 && p.ends_with(':')) {
            continue;
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.extend(p.chars().map(|c| if c.is_control() { '_' } else { c }));
    }
    (!out.is_empty() && out.len() < 4096).then_some(out)
}

pub(crate) fn crc32(d: &[u8]) -> u32 {
    let mut c = compcol::checksum::Crc32::new();
    c.update(d);
    c.finalize()
}
pub(crate) fn u16le(b: &[u8], at: usize) -> Esito<u64> {
    le(b, at, 2)
}
pub(crate) fn u32le(b: &[u8], at: usize) -> Esito<u64> {
    le(b, at, 4)
}
pub(crate) fn u64le(b: &[u8], at: usize) -> Esito<u64> {
    le(b, at, 8)
}
fn le(b: &[u8], at: usize, n: usize) -> Esito<u64> {
    let x = fetta(b, at as u64, n as u64)?;
    Ok(x.iter().rev().fold(0, |a, &c| a << 8 | c as u64))
}
/// `b[da..da + n]`, controllato.
pub(crate) fn fetta(b: &[u8], da: u64, n: u64) -> Esito<&[u8]> {
    let fine = da.checked_add(n).filter(|&f| f <= b.len() as u64).ok_or(Errore::Rotto)?;
    Ok(&b[da as usize..fine as usize])
}

/// Secondi dal 1970 di una data MS-DOS (ZIP e RAR 4).
pub(crate) fn da_dos(q: u32) -> u64 {
    let (d, t) = ((q >> 16) as u64, (q & 0xFFFF) as u64);
    if d == 0 {
        return 0;
    }
    let (a, m, g) = (1980 + (d >> 9), (d >> 5 & 15).clamp(1, 12), d & 31);
    // Giorni dal 1970 (calendario gregoriano, anno che comincia a marzo).
    let (a, m) = if m < 3 { (a - 1, m + 9) } else { (a, m - 3) };
    let giorni = a * 365 + a / 4 - a / 100 + a / 400 + (m * 153 + 2) / 5 + g - 719_469;
    giorni * 86400 + (t >> 11) * 3600 + (t >> 5 & 63) * 60 + (t & 31) * 2
}
/// Il contrario, per scrivere lo ZIP.
pub(crate) fn a_dos(s: u64) -> u32 {
    let z = s / 86400 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (g, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let a = yoe + era * 400 + (m <= 2) as u64;
    if a < 1980 {
        return 1 << 21 | 1 << 16;
    }
    let t = s % 86400;
    (((a - 1980).min(127) << 9 | m << 5 | g) << 16 | (t / 3600) << 11 | (t / 60 % 60) << 5 | (t % 60 / 2)) as u32
}
