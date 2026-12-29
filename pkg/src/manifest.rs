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

/// Sistema per cui è nata l'app (`origin`): se non è HaikuOS gira col suo strato di compatibilità,
/// e la sua icona porta un segno piccolo in basso a destra.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origin {
    #[default]
    Haiku,
    Linux,
    Windows,
    Android,
    Mac,
}

impl Origin {
    /// Fine del nome del file. Il pacchetto dentro è lo stesso per tutti: cambia solo da dove viene.
    pub fn ext(self) -> &'static str {
        match self {
            Origin::Haiku | Origin::Android => "hpk",
            Origin::Linux => "hlw",
            Origin::Windows => "hwin",
            Origin::Mac => "hmac",
        }
    }

    /// `ext` (minuscola) è di un pacchetto?
    pub fn is_ext(ext: &str) -> bool {
        matches!(ext, "hpk" | "hlw" | "hwin" | "hmac")
    }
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
    /// PNG quadrata nel pacchetto; senza, il sistema fa una tessera con l'iniziale.
    pub icon: Option<&'a str>,
    pub origin: Origin,
    /// Finestra all'apertura (punti), da `window = "640x480"`.
    pub window: Option<(u16, u16)>,
    /// Nomi che il Terminale capisce, separati da virgole (`commands`): solo app Linux.
    commands: &'a str,
    /// Le anteprime che l'app sa fare (`previews`): `estensioni:comando;…`, solo app Linux.
    previews: &'a str,
    /// Le estensioni dei file che l'app apre, separate da spazi: solo app Linux.
    pub opens: &'a str,
    /// L'app è questo sito, `https://…`: `entry` è chi lo apre.
    pub site: Option<&'a str>,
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
        "pictures" => Caps::PICTURES,
        "music" => Caps::MUSIC,
        "microphone" => Caps::MIC,
        "contacts" => Caps::CONTACTS,
        _ => return Err(Error::Manifest),
    })
}

fn origin(v: &str) -> Result<Origin, Error> {
    Ok(match v {
        "haiku" => Origin::Haiku,
        "linux" => Origin::Linux,
        "windows" => Origin::Windows,
        "android" => Origin::Android,
        "mac" => Origin::Mac,
        _ => return Err(Error::Manifest),
    })
}

/// `LxA`, da 160x120 a 4096x4096.
fn window(v: &str) -> Result<(u16, u16), Error> {
    let n = |x: &str, min: u16| x.parse().ok().filter(|n| (min..=4096).contains(n)).ok_or(Error::Manifest);
    let (w, h) = v.split_once('x').ok_or(Error::Manifest)?;
    Ok((n(w, 160)?, n(h, 120)?))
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

/// Il nome diventa il nome del file in Applicazioni: niente `/`, `\`, punto iniziale o caratteri di controllo.
fn name_ok(n: &str) -> bool {
    !n.trim().is_empty() && n.trim() == n && n.len() <= 64 && !n.starts_with('.') && !n.contains(['/', '\\']) && !n.chars().any(char::is_control)
}

impl<'a> Manifest<'a> {
    pub fn parse(t: &'a str) -> Result<Self, Error> {
        let (mut id, mut name, mut ver, mut entry) = (None, None, None, None);
        let (mut arch, mut caps, mut q, mut icon) = (0u8, Caps::none(), None, None);
        let (mut from, mut win, mut cmds, mut site, mut prev, mut apre) = (Origin::Haiku, None, "", None, "", "");
        let mut seen = 0u16;
        for line in t.lines() {
            let line = line.split_once('#').map_or(line, |(a, _)| a).trim();
            if line.is_empty() {
                continue;
            }
            let (k, v) = line.split_once('=').ok_or(Error::Manifest)?;
            let (k, v) = (k.trim(), v.trim());
            const KEYS: [&str; 14] = ["id", "name", "version", "arch", "entry", "caps", "quota", "icon", "origin", "window", "commands", "previews", "opens", "site"];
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
                7 => icon = Some(safe_path(string(v)?.as_bytes())?),
                8 => from = origin(string(v)?)?,
                9 => win = Some(window(string(v)?)?),
                10 => cmds = string(v)?,
                11 => prev = string(v)?,
                12 => apre = string(v)?,
                _ => site = Some(string(v)?).filter(|s| s.len() > 8 && s.starts_with("https://") && s.bytes().all(|c| c.is_ascii_graphic())),
            }
        }
        let id = id.filter(|i| id_ok(i)).ok_or(Error::Manifest)?;
        let name = name.filter(|n| name_ok(n)).ok_or(Error::Manifest)?;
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
            origin: from,
            window: win,
            commands: cmds,
            previews: prev,
            opens: apre,
            site,
        })
    }

    /// Comandi per il Terminale: nome e file nel pacchetto (`nome` da solo sta in `usr/bin`).
    pub fn commands(&self) -> impl Iterator<Item = &'a str> {
        self.commands.split(',').map(str::trim).filter(|c| safe_path(c.as_bytes()).is_ok())
    }

    /// Estensioni (separate da spazi) e comando di ogni anteprima, come le scrive `apps/officina/src/anteprime.rs`.
    pub fn previews(&self) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.previews.split(';').filter_map(|p| p.split_once(':'))
    }

    pub fn has_arch(&self, a: &str) -> bool {
        let any = 1 << 3;
        self.arch & any != 0 || ARCH.iter().position(|x| *x == a).is_some_and(|i| self.arch & (1 << i) != 0)
    }
}
