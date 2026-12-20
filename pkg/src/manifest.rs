//! Manifest `haiku-package.toml`: un sottoinsieme minimo di TOML, una chiave per riga.
//! Stringhe `"…"` senza escape, elenchi di stringhe `[…]`, `quota = { k = n, … }`.
//! Chiave ignota o ripetuta, valore malformato o campo obbligatorio mancante → `Error::Manifest`.

use crate::{safe_path, Error};
use haiku_caps::Caps;

pub const ARCH: [&str; 4] = ["x86_64", "aarch64", "armv7", "any"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Quota {
    pub threads: u32,
    pub ram_kb: u32,
    pub vram_kb: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Manifest<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub version: [u16; 3],
    /// Bit sugli indici di `ARCH`.
    pub arch: u8,
    pub entry: &'a str,
    pub caps: Caps,
    pub quota: Quota,
    pub icon: Option<&'a str>,
}

fn string(v: &str) -> Result<&str, Error> {
    let s = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')).ok_or(Error::Manifest)?;
    if s.contains(['"', '\\']) {
        return Err(Error::Manifest);
    }
    Ok(s)
}

fn list(v: &str) -> Result<impl Iterator<Item = Result<&str, Error>>, Error> {
    let s = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')).ok_or(Error::Manifest)?;
    Ok(s.split(',').map(str::trim).filter(|x| !x.is_empty()).map(string))
}

fn cap(n: &str) -> Result<Caps, Error> {
    Ok(match n {
        "display" => Caps::DISPLAY,
        "input" => Caps::INPUT,
        "audio" => Caps::AUDIO,
        "fs-read" => Caps::FS_READ,
        "fs-write" => Caps::FS_WRITE,
        "net" => Caps::NET,
        "spawn" => Caps::SPAWN,
        "background" => Caps::BACKGROUND,
        "camera" => Caps::CAMERA,
        _ => return Err(Error::Manifest),
    })
}

fn version(v: &str) -> Result<[u16; 3], Error> {
    let mut out = [0u16; 3];
    let mut it = v.split('.');
    for o in &mut out {
        *o = it.next().and_then(|x| x.parse().ok()).ok_or(Error::Manifest)?;
    }
    if it.next().is_some() {
        return Err(Error::Manifest);
    }
    Ok(out)
}

fn quota(v: &str) -> Result<Quota, Error> {
    let s = v.strip_prefix('{').and_then(|s| s.strip_suffix('}')).ok_or(Error::Manifest)?;
    let mut q = Quota::default();
    let mut seen = 0u8;
    for kv in s.split(',').map(str::trim).filter(|x| !x.is_empty()) {
        let (k, n) = kv.split_once('=').ok_or(Error::Manifest)?;
        let n: u32 = n.trim().parse().map_err(|_| Error::Manifest)?;
        let (bit, slot) = match k.trim() {
            "threads" => (1, &mut q.threads),
            "ram_kb" => (2, &mut q.ram_kb),
            "vram_kb" => (4, &mut q.vram_kb),
            _ => return Err(Error::Manifest),
        };
        if seen & bit != 0 {
            return Err(Error::Manifest);
        }
        seen |= bit;
        *slot = n;
    }
    Ok(q)
}

fn id_ok(id: &str) -> bool {
    id.split('.').count() >= 2
        && id.split('.').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
}

impl<'a> Manifest<'a> {
    pub fn parse(t: &'a str) -> Result<Self, Error> {
        let (mut id, mut name, mut ver, mut entry) = (None, None, None, None);
        let (mut arch, mut caps, mut q, mut icon) = (0u8, Caps::none(), None, None);
        let mut seen = 0u16;
        for line in t.lines() {
            let line = line.split_once('#').map_or(line, |(a, _)| a).trim();
            if line.is_empty() {
                continue;
            }
            let (k, v) = line.split_once('=').ok_or(Error::Manifest)?;
            let (k, v) = (k.trim(), v.trim());
            const KEYS: [&str; 8] = ["id", "name", "version", "arch", "entry", "caps", "quota", "icon"];
            let i = KEYS.iter().position(|x| *x == k).ok_or(Error::Manifest)?;
            if seen & (1 << i) != 0 {
                return Err(Error::Manifest);
            }
            seen |= 1 << i;
            match i {
                0 => id = Some(string(v)?),
                1 => name = Some(string(v)?),
                2 => ver = Some(version(string(v)?)?),
                3 => {
                    // `arch = "any"` o un elenco.
                    let mut add = |a: &str| -> Result<(), Error> {
                        arch |= 1 << ARCH.iter().position(|x| *x == a).ok_or(Error::Manifest)?;
                        Ok(())
                    };
                    if v.starts_with('"') {
                        add(string(v)?)?;
                    } else {
                        for a in list(v)? {
                            add(a?)?;
                        }
                    }
                }
                4 => entry = Some(safe_path(string(v)?.as_bytes())?),
                5 => {
                    for c in list(v)? {
                        caps = caps.union(cap(c?)?);
                    }
                }
                6 => q = Some(quota(v)?),
                _ => icon = Some(safe_path(string(v)?.as_bytes())?),
            }
        }
        let id = id.filter(|i| id_ok(i)).ok_or(Error::Manifest)?;
        let name = name.filter(|n| !n.is_empty()).ok_or(Error::Manifest)?;
        if arch == 0 {
            return Err(Error::Manifest);
        }
        Ok(Manifest {
            id,
            name,
            version: ver.ok_or(Error::Manifest)?,
            arch,
            entry: entry.ok_or(Error::Manifest)?,
            caps,
            quota: q.unwrap_or_default(),
            icon,
        })
    }

    pub fn has_arch(&self, a: &str) -> bool {
        let any = 1 << 3;
        self.arch & any != 0 || ARCH.iter().position(|x| *x == a).is_some_and(|i| self.arch & (1 << i) != 0)
    }
}
