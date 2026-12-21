//! Capo di un pacchetto versione 2: `HPK1` · u32 versione=2 · u32 lunghezza del capo · u32 len manifest ·
//! manifest · u32 n file · per file: u16 len percorso, percorso, u64 dove comincia, u64 dimensione,
//! [32] sha256, u32 flag. Poi i dati, a distanze qualsiasi, e in fondo la coda firmata (`TAIL`).
//! Chi apre l'app legge il capo e i soli byte che usa: un'app Linux può pesare centinaia di MB.
use crate::{check, safe_path, Error, Manifest, Rd, MAGIC, MANIFEST_MAX, TAIL};
use alloc::string::String;
use alloc::vec::Vec;

const VERSION: u32 = 2;
/// Primi byte da leggere per sapere quanto è lungo il capo.
pub const START: usize = 12;
pub const CAPO_MAX: usize = 16 << 20;
pub const FILES_MAX: usize = 1 << 17;
/// I file grandi cominciano a un multiplo di questo: due app con la stessa libreria hanno sul disco gli
/// stessi blocchi, e Kintsugi li tiene una volta sola.
pub const ALIGN: u64 = 65536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voce {
    pub path: String,
    pub at: u64,
    pub size: u64,
    pub sha256: [u8; 32],
    pub flags: u32,
}

pub struct Capo {
    pub manifest: String,
    pub files: Vec<Voce>,
}

/// Quanto è lungo il capo, dai primi `START` byte. `None`: non è un pacchetto versione 2.
pub fn capo_len(b: &[u8]) -> Option<Result<usize, Error>> {
    let mut r = Rd(b);
    if r.take(4).ok()? != MAGIC || r.u32().ok()? != VERSION {
        return None;
    }
    let n = r.u32().ok()? as usize;
    Some(if (START..=CAPO_MAX).contains(&n) { Ok(n) } else { Err(Error::TooBig) })
}

impl Capo {
    /// `b` è il capo intero, `len` tutto il pacchetto con la coda. Non controlla la firma.
    pub fn parse(b: &[u8], len: u64) -> Result<Capo, Error> {
        if capo_len(b).ok_or(Error::Magic)?? != b.len() {
            return Err(Error::Truncated);
        }
        let mut r = Rd(&b[START..]);
        let ml = r.u32()? as usize;
        if ml > MANIFEST_MAX {
            return Err(Error::TooBig);
        }
        let manifest = core::str::from_utf8(r.take(ml)?).map_err(|_| Error::Manifest)?.into();
        let n = r.u32()? as usize;
        if n > FILES_MAX {
            return Err(Error::TooBig);
        }
        let end = len.checked_sub(TAIL as u64).ok_or(Error::Truncated)?;
        let mut files = Vec::new();
        for _ in 0..n {
            let pl = r.u16()?;
            let path = safe_path(r.take(pl)?)?.into();
            let v = Voce { path, at: r.u64()?, size: r.u64()?, sha256: *r.arr()?, flags: r.u32()? };
            if v.at < b.len() as u64 || v.at.checked_add(v.size).is_none_or(|e| e > end) {
                return Err(Error::Truncated);
            }
            files.push(v);
        }
        if r.0.is_empty() { Ok(Capo { manifest, files }) } else { Err(Error::Truncated) }
    }

    /// Il capo da scrivere; `files` prende i posti (`at`) dei dati. Dà anche dove finiscono i dati.
    pub fn build(manifest: &str, files: &mut [Voce]) -> Result<(Vec<u8>, u64), Error> {
        let len = START + 8 + manifest.len() + files.iter().map(|f| 2 + f.path.len() + 8 + 8 + 32 + 4).sum::<usize>();
        if len > CAPO_MAX || manifest.len() > MANIFEST_MAX || files.len() > FILES_MAX {
            return Err(Error::TooBig);
        }
        let mut o = Vec::with_capacity(len);
        o.extend(MAGIC);
        for n in [VERSION, len as u32, manifest.len() as u32] {
            o.extend(n.to_le_bytes());
        }
        o.extend(manifest.as_bytes());
        o.extend((files.len() as u32).to_le_bytes());
        let mut at = len as u64;
        for f in files {
            safe_path(f.path.as_bytes())?;
            at = if f.size >= ALIGN { at.next_multiple_of(ALIGN) } else { at };
            f.at = at;
            at += f.size;
            o.extend((f.path.len() as u16).to_le_bytes());
            o.extend(f.path.as_bytes());
            o.extend(f.at.to_le_bytes());
            o.extend(f.size.to_le_bytes());
            o.extend(f.sha256);
            o.extend(f.flags.to_le_bytes());
        }
        Ok((o, at))
    }

    /// Catena e firma sul capo (`b`), con la coda del pacchetto: da qui ogni file vale per il suo sha256.
    pub fn verify(&self, b: &[u8], tail: &[u8; TAIL], root: &[u8; 32]) -> Result<Manifest<'_>, Error> {
        let mut t = Rd(tail);
        check(b, t.arr()?, t.arr()?, t.arr()?, root)?;
        Manifest::parse(&self.manifest)
    }
}
