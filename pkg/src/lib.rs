//! Pacchetto nativo `.hpk` (docs/package-format.md). `no_std`, senza allocazione: il chiamante
//! tiene il pacchetto in memoria, qui si legge, si verifica e si consegnano i file.
//!
//! Formato (interi little endian):
//! `HPK1` · u32 versione=1 · u32 len manifest · manifest · u32 n file ·
//! per file: u16 len percorso, percorso, u64 dimensione, [32] sha256, u32 flag ·
//! dati dei file in ordine · [64] firma dello sviluppatore sul SHA-256 di tutto ciò che precede ·
//! [32] chiave dello sviluppatore · [64] firma della radice su `CHAIN_TAG ‖ chiave`.
//!
//! Versione 2 (`capo`, app di altri sistemi, con dentro tutte le loro librerie): i file si leggono dal disco
//! uno per volta, quindi l'indice dice anche dove cominciano e la firma copre solo il capo.
#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "alloc")]
pub mod capo;
pub mod manifest;
#[cfg(feature = "alloc")]
pub use capo::Capo;
pub use manifest::{Manifest, Origin};

use ed25519_compact::{PublicKey, Signature};
use haiku_caps::Caps;
use sha2::{Digest, Sha256};

pub const MAGIC: &[u8; 4] = b"HPK1";
pub const VERSION: u32 = 1;
pub const MANIFEST_MAX: usize = 16 * 1024;
pub const FILES_MAX: usize = 256;
pub const FILE_MAX: u64 = 64 * 1024 * 1024;
/// Prefisso di ciò che la radice firma: una chiave di sviluppatore non vale per altro.
pub const CHAIN_TAG: &[u8] = b"haiku-hpk-dev-key-v1";
/// Il file è un programma da eseguire.
pub const EXEC: u32 = 1;
/// Il file è un collegamento: i suoi byte sono il percorso a cui porta.
pub const LINK: u32 = 2;
/// Gli altri bit del flag dicono quando il file è stato fatto, in secondi dal 2001; 0 non si sa. C'è chi riconosce così i suoi file.
const DAL_2001: u64 = 978_307_200;
/// `flags` con dentro la data `unix`, se ci sta (fino al 2035).
pub fn datato(flags: u32, unix: u64) -> u32 {
    flags | (unix.saturating_sub(DAL_2001) as u32) * (unix.saturating_sub(DAL_2001) < 1 << 30) as u32 * 4
}
/// La data nel flag, in secondi dal 1970.
pub fn data(flags: u32) -> Option<u64> {
    (flags > 3).then(|| (flags >> 2) as u64 + DAL_2001)
}
/// Coda di ogni pacchetto: firma, chiave dello sviluppatore, firma della radice.
pub const TAIL: usize = 64 + 32 + 64;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    /// Magic o versione sbagliati.
    Magic,
    /// Pacchetto troncato o con byte in più.
    Truncated,
    /// Oltre i limiti (manifest, numero o dimensione dei file).
    TooBig,
    /// Percorso assoluto, con `..`, componenti vuote, NUL o `\`.
    UnsafePath,
    /// Manifest non valido (sintassi, chiave ignota o mancante).
    Manifest,
    /// Chiave dello sviluppatore non firmata dalla radice.
    Chain,
    /// Firma del pacchetto non valida.
    Signature,
    /// Contenuto di un file diverso dal suo SHA-256.
    Digest,
}

/// Un file del pacchetto, percorso già validato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct File<'a> {
    pub path: &'a str,
    pub data: &'a [u8],
    pub sha256: &'a [u8; 32],
    pub flags: u32,
}

/// Pacchetto letto ma **non ancora verificato**: usare `verify` prima di fidarsi.
pub struct Package<'a> {
    pub manifest: &'a str,
    index: &'a [u8],
    count: usize,
    data: &'a [u8],
    signed: &'a [u8],
    pub sig: &'a [u8; 64],
    pub dev_key: &'a [u8; 32],
    pub chain: &'a [u8; 64],
}

struct Rd<'a>(&'a [u8]);
impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.0.len() < n {
            return Err(Error::Truncated);
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn arr<const N: usize>(&mut self) -> Result<&'a [u8; N], Error> {
        Ok(self.take(N)?.try_into().unwrap())
    }
    fn u16(&mut self) -> Result<usize, Error> {
        Ok(u16::from_le_bytes(*self.arr()?) as usize)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(*self.arr()?))
    }
    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(*self.arr()?))
    }
}

/// Percorso relativo sicuro: niente `/` iniziale o finale, `.`, `..`, componenti vuote, NUL, `\`.
pub fn safe_path(p: &[u8]) -> Result<&str, Error> {
    let s = core::str::from_utf8(p).map_err(|_| Error::UnsafePath)?;
    if s.is_empty() || s.contains(['\0', '\\']) || s.split('/').any(|c| c.is_empty() || c == "." || c == "..") {
        return Err(Error::UnsafePath);
    }
    Ok(s)
}

impl<'a> Package<'a> {
    /// Legge la struttura e valida percorsi e limiti. Non controlla firme né digest.
    pub fn parse(b: &'a [u8]) -> Result<Self, Error> {
        if b.len() < TAIL {
            return Err(Error::Truncated);
        }
        let (body, tail) = b.split_at(b.len() - TAIL);
        let mut r = Rd(body);
        if r.take(4)? != MAGIC || r.u32()? != VERSION {
            return Err(Error::Magic);
        }
        let ml = r.u32()? as usize;
        if ml > MANIFEST_MAX {
            return Err(Error::TooBig);
        }
        let manifest = core::str::from_utf8(r.take(ml)?).map_err(|_| Error::Manifest)?;
        let count = r.u32()? as usize;
        if count > FILES_MAX {
            return Err(Error::TooBig);
        }
        let start = r.0;
        let mut total: u64 = 0;
        for _ in 0..count {
            let pl = r.u16()?;
            safe_path(r.take(pl)?)?;
            let size = r.u64()?;
            if size > FILE_MAX {
                return Err(Error::TooBig);
            }
            total += size;
            r.take(36)?;
        }
        let index = &start[..start.len() - r.0.len()];
        if r.0.len() as u64 != total {
            return Err(Error::Truncated);
        }
        let mut t = Rd(tail);
        Ok(Package {
            manifest,
            index,
            count,
            data: r.0,
            signed: body,
            sig: t.arr()?,
            dev_key: t.arr()?,
            chain: t.arr()?,
        })
    }

    /// I file, nell'ordine del pacchetto.
    pub fn files(&self) -> impl Iterator<Item = File<'a>> + '_ {
        let mut r = Rd(self.index);
        let mut d = Rd(self.data);
        (0..self.count).map(move |_| {
            // Struttura già controllata da `parse`: qui non può fallire.
            let pl = r.u16().unwrap();
            let path = safe_path(r.take(pl).unwrap()).unwrap();
            let size = r.u64().unwrap() as usize;
            let sha256 = r.arr().unwrap();
            let flags = r.u32().unwrap();
            File { path, data: d.take(size).unwrap(), sha256, flags }
        })
    }

    /// Un gioco di Haiku Studio: solo dati, li esegue il programma del sistema. Senza programma
    /// non serve la firma di nessuno: si controllano digest e descrizione, e che non chieda permessi.
    pub fn gioco(&self) -> Option<Manifest<'a>> {
        let m = Manifest::parse(self.manifest).ok()?;
        let dati = m.id.starts_with("gioco.") && m.entry.ends_with(".hgame") && m.origin == Origin::Haiku && m.caps.bits() & !Caps::FREE.bits() == 0;
        (dati && self.files().all(|f| Sha256::digest(f.data).as_slice() == f.sha256)).then_some(m)
    }

    /// Un sito come app: nessun programma, solo l'indirizzo (`site`) e l'icona. Come un gioco di soli dati
    /// non ha codice da garantire: niente firma, niente permessi, lo apre il Browser.
    pub fn sito(&self) -> Option<Manifest<'a>> {
        let m = Manifest::parse(self.manifest).ok()?;
        let dati = m.id.starts_with("sito.") && m.entry == "sito" && m.site.is_some() && m.origin == Origin::Haiku && m.caps.bits() == 0;
        (dati && self.files().count() <= 1 && self.files().all(|f| Sha256::digest(f.data).as_slice() == f.sha256)).then_some(m)
    }

    /// Catena (radice → sviluppatore), firma del pacchetto, digest di ogni file, manifest.
    pub fn verify(&self, root: &[u8; 32]) -> Result<Manifest<'a>, Error> {
        check(self.signed, self.sig, self.dev_key, self.chain, root)?;
        for f in self.files() {
            if Sha256::digest(f.data).as_slice() != f.sha256 {
                return Err(Error::Digest);
            }
        }
        Manifest::parse(self.manifest)
    }
}

/// Catena (radice → sviluppatore) e firma dello sviluppatore su `signed`.
fn check(signed: &[u8], sig: &[u8; 64], dev_key: &[u8; 32], chain: &[u8; 64], root: &[u8; 32]) -> Result<(), Error> {
    let mut m = [0u8; CHAIN_TAG.len() + 32];
    m[..CHAIN_TAG.len()].copy_from_slice(CHAIN_TAG);
    m[CHAIN_TAG.len()..].copy_from_slice(dev_key);
    PublicKey::new(*root).verify(m, &Signature::new(*chain)).map_err(|_| Error::Chain)?;
    let h: [u8; 32] = Sha256::digest(signed).into();
    PublicKey::new(*dev_key).verify(h, &Signature::new(*sig)).map_err(|_| Error::Signature)
}

/// Firma della radice su una chiave di sviluppatore (`hpk sign-root`).
pub fn sign_dev_key(root_seed: &[u8; 32], dev_key: &[u8; 32]) -> [u8; 64] {
    let kp = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(*root_seed));
    let mut m = [0u8; CHAIN_TAG.len() + 32];
    m[..CHAIN_TAG.len()].copy_from_slice(CHAIN_TAG);
    m[CHAIN_TAG.len()..].copy_from_slice(dev_key);
    *kp.sk.sign(m, None)
}

/// Chiave pubblica di un seme Ed25519.
pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    *ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(*seed)).pk
}

/// Crea un `.hpk` (lo usa `hpk build`). `files`: (percorso, dati, flag).
#[cfg(feature = "alloc")]
pub fn pack(manifest: &str, files: &[(&str, &[u8], u32)], dev_seed: &[u8; 32], chain: &[u8; 64]) -> Result<alloc::vec::Vec<u8>, Error> {
    if manifest.len() > MANIFEST_MAX || files.len() > FILES_MAX {
        return Err(Error::TooBig);
    }
    let mut o = alloc::vec::Vec::new();
    o.extend_from_slice(MAGIC);
    o.extend_from_slice(&VERSION.to_le_bytes());
    o.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
    o.extend_from_slice(manifest.as_bytes());
    o.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (p, d, fl) in files {
        safe_path(p.as_bytes())?;
        if p.len() > u16::MAX as usize || d.len() as u64 > FILE_MAX {
            return Err(Error::TooBig);
        }
        o.extend_from_slice(&(p.len() as u16).to_le_bytes());
        o.extend_from_slice(p.as_bytes());
        o.extend_from_slice(&(d.len() as u64).to_le_bytes());
        o.extend_from_slice(&Sha256::digest(d));
        o.extend_from_slice(&fl.to_le_bytes());
    }
    for (_, d, _) in files {
        o.extend_from_slice(d);
    }
    let t = tail(&o, dev_seed, chain);
    o.extend_from_slice(&t);
    Ok(o)
}

/// La coda firmata per `signed`: tutto il pacchetto (versione 1) o il suo capo (versione 2).
pub fn tail(signed: &[u8], dev_seed: &[u8; 32], chain: &[u8; 64]) -> [u8; TAIL] {
    let kp = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(*dev_seed));
    let h: [u8; 32] = Sha256::digest(signed).into();
    let mut t = [0; TAIL];
    t[..64].copy_from_slice(&*kp.sk.sign(h, None));
    t[64..96].copy_from_slice(&*kp.pk);
    t[96..].copy_from_slice(chain);
    t
}

/// Chiave radice dei pacchetti fissata a compilazione (`HAIKU_PKG_ROOTKEY`, 64 cifre esadecimali).
/// Senza variabile: `None`, e il sistema non installa nessun `.hpk`.
pub fn root_key() -> Option<[u8; 32]> {
    let s = option_env!("HAIKU_PKG_ROOTKEY")?.trim().as_bytes();
    let mut k = [0u8; 32];
    if s.len() != 64 {
        return None;
    }
    let nib = |c: u8| (c as char).to_digit(16);
    for (i, o) in k.iter_mut().enumerate() {
        *o = (nib(s[2 * i])? << 4 | nib(s[2 * i + 1])?) as u8;
    }
    Some(k)
}
