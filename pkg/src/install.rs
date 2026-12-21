//! Installazione transazionale di un `.hpk` (passo 5 di docs/package-format.md).
//! Tutto va prima in `<base>/.<id>.new`; solo alla fine un `rename` lo rende visibile come `<base>/<id>`.
//! Un errore a metà toglie la cartella temporanea e rimette la versione vecchia: o tutto, o niente.
//! Il disco è un `Store` del chiamante (Kintsugi nel kernel, l'albero di `desk`, un finto nelle prove).

use crate::{Error, Manifest, Package};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Il disco ha rifiutato un'operazione.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskError;

/// Accesso minimo al disco. Percorsi assoluti con `/`; `rename` sostituisce in un colpo solo.
pub trait Store {
    fn read(&self, path: &str) -> Option<Vec<u8>>;
    fn exists(&self, path: &str) -> bool;
    fn mkdir(&mut self, path: &str) -> Result<(), DiskError>;
    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), DiskError>;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), DiskError>;
    fn remove_all(&mut self, path: &str) -> Result<(), DiskError>;
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum InstallError {
    /// Pacchetto non valido (firma, catena, digest, manifest...).
    Package(Error),
    /// Il pacchetto non è per questa architettura.
    Arch,
    /// Stessa app già installata con versione uguale o più nuova.
    NotNewer,
    /// Stesso `id` ma chiave di sviluppatore diversa: per il wizard è un'altra app.
    OtherDeveloper,
    /// Il disco ha rifiutato un'operazione; nulla è cambiato.
    Disk,
}

/// File scritti accanto ai file dell'app.
pub const MANIFEST_FILE: &str = ".haiku-package.toml";
pub const DEV_FILE: &str = ".haiku-dev.key";

fn mkdirs(s: &mut impl Store, base: &str, rel: &str) -> Result<(), DiskError> {
    let mut p = String::from(base);
    let dirs = rel.rsplit_once('/').map_or("", |(d, _)| d);
    for c in dirs.split('/').filter(|c| !c.is_empty()) {
        p.push('/');
        p.push_str(c);
        if !s.exists(&p) {
            s.mkdir(&p)?;
        }
    }
    Ok(())
}

fn write_all(s: &mut impl Store, dir: &str, p: &Package) -> Result<(), DiskError> {
    s.mkdir(dir)?;
    for f in p.files() {
        mkdirs(s, dir, f.path)?;
        s.write(&format!("{dir}/{}", f.path), f.data)?;
    }
    s.write(&format!("{dir}/{MANIFEST_FILE}"), p.manifest.as_bytes())?;
    s.write(&format!("{dir}/{DEV_FILE}"), p.dev_key)?;
    Ok(())
}

/// Verifica e installa in `<base>/<id>`. Ritorna il manifest dell'app installata.
pub fn install<'a>(s: &mut impl Store, b: &'a [u8], root: &[u8; 32], base: &str, arch: &str) -> Result<Manifest<'a>, InstallError> {
    let p = Package::parse(b).map_err(InstallError::Package)?;
    let m = p.verify(root).map_err(InstallError::Package)?;
    if !m.has_arch(arch) {
        return Err(InstallError::Arch);
    }
    let (dest, tmp, old) = (format!("{base}/{}", m.id), format!("{base}/.{}.new", m.id), format!("{base}/.{}.old", m.id));
    let had = s.exists(&dest);
    if had {
        if s.read(&format!("{dest}/{DEV_FILE}")).as_deref() != Some(&p.dev_key[..]) {
            return Err(InstallError::OtherDeveloper);
        }
        let prev = s.read(&format!("{dest}/{MANIFEST_FILE}")).unwrap_or_default();
        let prev = core::str::from_utf8(&prev).ok().and_then(|t| Manifest::parse(t).ok());
        if prev.is_some_and(|o| o.version >= m.version) {
            return Err(InstallError::NotNewer);
        }
    }
    // Resti di un'installazione interrotta.
    for d in [&tmp, &old] {
        if s.exists(d) {
            s.remove_all(d).map_err(|_| InstallError::Disk)?;
        }
    }
    if !s.exists(base) && mkdirs(s, "", &format!("{base}/x")).is_err() {
        return Err(InstallError::Disk);
    }
    if write_all(s, &tmp, &p).is_err() {
        let _ = s.remove_all(&tmp);
        return Err(InstallError::Disk);
    }
    if had && s.rename(&dest, &old).is_err() {
        let _ = s.remove_all(&tmp);
        return Err(InstallError::Disk);
    }
    if s.rename(&tmp, &dest).is_err() {
        let _ = s.remove_all(&tmp);
        if had {
            let _ = s.rename(&old, &dest);
        }
        return Err(InstallError::Disk);
    }
    if had {
        // La nuova è al suo posto: se la pulizia fallisce resta solo spazzatura, ripresa al prossimo giro.
        let _ = s.remove_all(&old);
    }
    Ok(m)
}

/// Toglie l'app `id` da `base`. I permessi salvati li toglie il chiamante (`desk/src/perms.rs`).
pub fn uninstall(s: &mut impl Store, base: &str, id: &str) -> Result<(), InstallError> {
    let dest = format!("{base}/{id}");
    if crate::safe_path(id.as_bytes()).is_err() || id.contains('/') || !s.exists(&dest) {
        return Err(InstallError::Disk);
    }
    s.remove_all(&dest).map_err(|_| InstallError::Disk)
}
