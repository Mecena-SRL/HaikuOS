//! Da un programma Windows, coi suoi file, a un'app in un file solo (`.hwin`): che cosa vuole, come si chiama, la sua icona, il
//! pacchetto; e da un pacchetto del Mac un `.hmac`. Lavora solo su byte: lo usano la scrivania (`desk/src/exe.rs`) e l'officina, che ha più memoria (`apps/officina`).
use crate::mac::{self, Cosa};
use crate::{a_64, n16, n32, Dentro};
use alloc::borrow::Cow;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_pkg::capo::{Capo, Voce};
use sha2::{Digest, Sha256};

/// Nel pacchetto, la cartella dei file del programma.
pub const APP: &str = "app";
/// Librerie accanto al programma che si portano dentro.
const DLL_MAX: usize = 64;
/// Un `.exe` o una `.dll`, letti per quello che serve qui. Il file lo scrive chiunque: ogni posto si controlla.
pub struct Pe<'a> {
    b: &'a [u8],
    opt: usize,
    sezioni: Vec<[usize; 4]>,
}

impl<'a> Pe<'a> {
    pub fn apri(b: &'a [u8]) -> Option<Pe<'a>> {
        let pe = n32(b, 0x3C).filter(|_| b.starts_with(b"MZ"))?;
        let opt = pe.checked_add(24).filter(|_| n32(b, pe) == Some(0x4550))?;
        let da = opt + n16(b, pe + 20)?;
        let sezioni = (0..n16(b, pe + 6)?.min(96)).filter_map(|i| Some([8, 12, 16, 20].map(|o| n32(b, da + 40 * i + o).unwrap_or(0)))).collect();
        Some(Pe { b, opt, sezioni })
    }
    /// Dove sta nel file quello che in memoria è a `rva`.
    fn posto(&self, rva: usize) -> Option<usize> {
        let s = self.sezioni.iter().find(|s| rva >= s[1] && rva - s[1] < s[2])?;
        (rva - s[1]).checked_add(s[3]).filter(|&p| p < self.b.len())
    }
    /// Quello che viene dopo l'ultima parte del programma.
    pub fn coda(&self) -> &'a [u8] {
        self.sezioni.iter().map(|s| s[2].saturating_add(s[3])).max().and_then(|p| self.b.get(p..)).unwrap_or(&[])
    }
    fn cartella(&self, i: usize) -> Option<usize> {
        // Nei programmi a 32 bit comincia prima.
        n32(self.b, self.opt + if n16(self.b, self.opt) == Some(0x10B) { 96 } else { 112 } + 8 * i).filter(|&r| r != 0)
    }
    /// Le librerie che vuole.
    fn vuole(&self) -> Vec<String> {
        let mut v = Vec::new();
        let Some(da) = self.cartella(1).and_then(|r| self.posto(r)) else { return v };
        for i in 0..4 * DLL_MAX {
            let Some(p) = n32(self.b, da + 20 * i + 12).filter(|&r| r != 0).and_then(|r| self.posto(r)) else { break };
            let t = self.b[p..].iter().take(256).take_while(|&&c| c != 0).map(|&c| c as char).collect::<String>();
            v.push(t.to_lowercase());
        }
        v
    }
    /// Le risorse del tipo dato, che è un numero o un nome: numero e byte.
    pub fn risorse(&self, tipo: &str) -> Vec<(usize, &'a [u8])> {
        let (b, mut v) = (self.b, Vec::new());
        let Some(base) = self.cartella(2).and_then(|r| self.posto(r)) else { return v };
        // Voci di una cartella: numero, e dove porta (il bit alto dice «un'altra cartella»).
        let voci = |at: usize| {
            let n = n16(b, at + 12).unwrap_or(0) + n16(b, at + 14).unwrap_or(0);
            (0..n.min(256)).filter_map(move |i| Some((n32(b, at + 16 + 8 * i)?, n32(b, at + 20 + 8 * i)?)))
        };
        let dentro = |o: usize| base + (o & 0x7FFF_FFFF);
        let detto = |t: usize| if t >> 31 == 0 { format!("{t}") } else {
            let at = dentro(t);
            b.get(at + 2..at + 2 + 2 * n16(b, at).unwrap_or(0)).map_or(String::new(), |b| b.iter().step_by(2).map(|&c| c as char).collect())
        };
        for (_, o) in voci(base).filter(|x| detto(x.0) == tipo) {
            for (id, o) in voci(dentro(o)) {
                let Some((_, o)) = voci(dentro(o)).next() else { continue };
                let (Some(p), Some(n)) = (n32(b, dentro(o)).and_then(|r| self.posto(r)), n32(b, dentro(o) + 4)) else { continue };
                v.extend(p.checked_add(n).and_then(|e| b.get(p..e)).map(|d| (id, d)));
            }
        }
        v
    }
}

/// Una riga della scheda «Versione», come `ProductName`.
fn scritta(v: &[u8], nome: &str) -> Option<String> {
    let k: Vec<u8> = nome.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let at = (v.windows(k.len()).position(|w| w == k)? + k.len()).next_multiple_of(4);
    let t: Vec<u16> = v.get(at..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).take(200).collect();
    // Nella descrizione del pacchetto virgolette, `\`, `/` e `#` non ci stanno.
    let t: String = String::from_utf16_lossy(&t).chars().filter(|c| !c.is_control() && !['"', '\\', '/', '#'].contains(c)).collect();
    Some(t.trim().trim_start_matches('.').into()).filter(|t: &String| !t.is_empty())
}

/// L'icona più grande fino a 256 punti, in PNG.
pub fn icona(pe: &Pe) -> Option<Vec<u8>> {
    let gruppo = pe.risorse("14").into_iter().next()?.1;
    let lato = |i: usize| gruppo.get(6 + 14 * i).map(|&w| if w == 0 { 256 } else { w as usize });
    let i = (0..n16(gruppo, 4)?.min(64)).filter(|&i| lato(i).is_some_and(|w| w >= 16)).max_by_key(|&i| (lato(i), n16(gruppo, 6 + 14 * i + 6)))?;
    let id = n16(gruppo, 6 + 14 * i + 12)?;
    let d = pe.risorse("3").into_iter().find(|r| r.0 == id)?.1;
    if d.starts_with(b"\x89PNG") {
        return Some(d.to_vec());
    }
    // Bitmap a 32 bit dal basso in alto, alta il doppio (sotto c'è la maschera).
    let (da, w, h) = (n32(d, 0)?, n32(d, 4)?, n32(d, 8)? / 2);
    if n16(d, 14)? != 32 || w != h || !(16..=256).contains(&w) {
        return None;
    }
    let mut righe = Vec::with_capacity(h * (4 * w + 1));
    for y in (0..h).rev() {
        righe.push(0);
        for c in d.get(da + y * w * 4..da + (y + 1) * w * 4)?.chunks_exact(4) {
            righe.extend([c[2], c[1], c[0], c[3]]);
        }
    }
    Some(png(w as u32, h as u32, &righe))
}

/// PNG a colori con trasparenza, senza comprimere: `righe` ha già il byte del filtro davanti a ognuna.
pub fn png(w: u32, h: u32, righe: &[u8]) -> Vec<u8> {
    let mut o = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut pezzo = |nome: &[u8; 4], d: &[u8]| {
        o.extend((d.len() as u32).to_be_bytes());
        let da = o.len();
        o.extend(nome);
        o.extend(d);
        let crc = !o[da..].iter().fold(!0u32, |c, &b| (0..8).fold(c ^ b as u32, |c, _| c >> 1 ^ (0xEDB8_8320 & (c & 1).wrapping_neg())));
        o.extend(crc.to_be_bytes());
    };
    pezzo(b"IHDR", &[&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 6, 0, 0, 0]].concat());
    let mut z = alloc::vec![0x78, 1];
    let n = righe.chunks(65535).count();
    for (i, c) in righe.chunks(65535).enumerate() {
        z.push((i + 1 == n) as u8);
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    let (a, b) = righe.iter().fold((1u32, 0u32), |(a, b), &x| { let a = (a + x as u32) % 65521; (a, (a + b) % 65521) });
    z.extend((b << 16 | a).to_be_bytes());
    pezzo(b"IDAT", &z);
    pezzo(b"IEND", &[]);
    o
}

/// `jq-windows-amd64.exe` → `jq`, e la versione se c'è (`tool-1.2.3-win64.exe`).
pub fn dal_nome(file: &str) -> (String, [u16; 3]) {
    let t = file.rsplit_once('.').map_or(file, |x| x.0);
    let (mut nome, mut ver) = (String::new(), [0; 3]);
    for (i, p) in t.split(['-', '_', ' ', '(', ')']).filter(|p| !p.is_empty()).enumerate() {
        let l = p.to_lowercase();
        let v = l.strip_prefix('v').unwrap_or(&l);
        let numero = v.starts_with(|c: char| c.is_ascii_digit()) && v.contains('.');
        if i > 0 && (numero || ["windows", "win", "win64", "win32", "x64", "x86", "x86_64", "amd64", "64bit", "pc", "msvc", "gnu", "setup", "portable", "darwin", "macos", "osx", "mac", "apple", "universal", "universal2"].contains(&l.as_str())) {
            if numero {
                ver = tre(v);
            }
            break;
        }
        if i > 0 {
            nome.push('-');
        }
        nome += p;
    }
    (nome.chars().filter(|c| c.is_alphanumeric() || "-+.".contains(*c)).take(40).collect::<String>().trim_matches(['.', '-']).into(), ver)
}

/// `7-Zip 24.09 (x64 edition)` → `7-Zip`.
pub fn senza_numeri(nome: &str) -> String {
    let via = |p: &str| p.starts_with('(') || p.contains('.') && p.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()) || ["release", "version", "x64", "amd64", "64-bit", "-"].contains(&p.to_lowercase().as_str());
    let v: Vec<&str> = nome.split_whitespace().enumerate().take_while(|(i, p)| *i == 0 || !via(p)).map(|x| x.1).collect();
    v.join(" ").chars().filter(|c| !['"', '\\', '/', '#'].contains(c)).collect()
}

/// I primi tre numeri di una versione scritta.
pub fn tre(v: &str) -> [u16; 3] {
    let mut o = [0; 3];
    for (o, n) in o.iter_mut().zip(v.split(|c: char| !c.is_ascii_digit())) {
        *o = n.parse().unwrap_or(0);
    }
    o
}

/// Un programma che si può aprire: ha le finestre? Se no, perché.
pub fn parte(pe: &Pe) -> Result<bool, &'static str> {
    let tipo = n16(pe.b, pe.opt);
    if n32(pe.b, pe.opt + if tipo == Some(0x10B) { 208 } else { 224 }).is_some_and(|r| r != 0) {
        return Err("È fatto con .NET, che HaikuOS non ha ancora.");
    }
    match (tipo, n16(pe.b, pe.opt - 20)) {
        (Some(0x10B), Some(0x14C)) | (Some(0x20B), Some(0x8664)) => {}
        _ => return Err("È fatto per un altro processore."),
    }
    // Con le finestre (2) o da terminale (3).
    match n16(pe.b, pe.opt + 68) {
        Some(n @ 2..=3) => Ok(n == 2),
        _ => Err("Non è un programma che si apre: è un pezzo di Windows."),
    }
}

/// Apre finestre? Anche chi nasce da terminale può farlo, da sé o con una sua libreria: i giochi con SDL, per esempio.
pub fn finestre(pe: &Pe, vicini: &[(String, &[u8])]) -> Result<bool, String> {
    let crea = |b: &[u8]| b.windows(14).any(|w| w == b"CreateWindowEx");
    Ok(parte(pe)? || crea(pe.b) || librerie(pe, vicini)?.iter().any(|&d| crea(vicini[d].1)))
}

/// Le librerie di `pe`, e quelle che vogliono loro, fra `vicini`: nomi in minuscolo.
pub fn librerie(pe: &Pe, vicini: &[(String, &[u8])]) -> Result<Vec<usize>, String> {
    let (mut dll, mut i, mut vuole) = (Vec::new(), 0, pe.vuole());
    while let Some(n) = vuole.get(i).cloned() {
        i += 1;
        if haiku_cushion::known_dll(&n) || dll.iter().any(|&d: &usize| vicini[d].0 == n) {
            continue;
        }
        let d = vicini.iter().position(|v| v.0 == n).filter(|_| dll.len() < DLL_MAX).ok_or_else(|| format!("Gli manca «{n}»: deve stare nella stessa cartella."))?;
        vuole.extend(Pe::apri(vicini[d].1).map(|p| p.vuole()).unwrap_or_default());
        dll.push(d);
    }
    Ok(dll)
}

/// Nome e versione scritti dentro al programma.
pub fn presenta(pe: &Pe) -> (Option<String>, Option<[u16; 3]>) {
    let v = pe.risorse("16").first().map_or(&[][..], |r| r.1);
    let ver = scritta(v, "ProductVersion").or_else(|| scritta(v, "FileVersion")).map(|t| tre(&t)).filter(|v| *v != [0; 3]);
    (scritta(v, "ProductName").filter(|n| n.len() <= 64), ver)
}

/// È un programma che ne installa un altro? Lo dice il nome, o quello che c'è scritto dentro.
pub fn installatore(file: &str, pe: Option<&Pe>) -> bool {
    let v = pe.and_then(|p| p.risorse("16").into_iter().next()).map_or(&[][..], |r| r.1);
    ["ProductName", "FileDescription", "OriginalFilename"].iter().filter_map(|n| scritta(v, n)).chain([file.into()]).any(|t| {
        let t = t.to_lowercase();
        (t.contains("setup") || t.contains("install")) && !t.contains("uninstall")
    })
}

/// Un'app da un programma di installazione, che non si esegue: si apre quello che metterebbe nel menu Start.
pub fn da_installare(d: &Dentro) -> Result<Pacco<'_>, String> {
    let dati: Vec<(String, &[u8])> = d.file.iter().map(|f| (f.0.clone(), &f.1[..])).collect();
    // Se non parte niente, il perché che conta è quello di un programma del menu Start.
    let (mut buoni, mut perche) = (Vec::new(), (false, "Non contiene nessun programma da aprire."));
    for (i, (p, b)) in dati.iter().enumerate().filter(|x| est(&x.1 .0) == "exe" && !(d.radice && crate::setup::di_servizio(&x.1 .0))) {
        let menu = d.menu.iter().position(|m| m.eq_ignore_ascii_case(p));
        match Pe::apri(b).map(|pe| parte(&pe)) {
            // Prima quelli del menu Start, poi quelli con le finestre, quelli a 64 bit, il più grosso.
            Some(Ok(finestre)) => buoni.push((menu.unwrap_or(usize::MAX), !finestre, !a_64(b), usize::MAX - b.len(), i)),
            Some(Err(e)) if menu.is_some() || !perche.0 => perche = (menu.is_some(), e),
            _ => {}
        }
    }
    let perche = perche.1;
    buoni.sort();
    let (prog, b) = &dati[buoni.first().ok_or(perche)?.4];
    let pe = Pe::apri(b).ok_or(perche)?;
    let dove = |p: &str| p.rsplit_once('/').map_or(String::new(), |x| x.0.to_lowercase());
    let vicini: Vec<(String, &[u8])> = dati.iter().filter(|x| dove(&x.0) == dove(prog) || d.radice && matches!(dove(&x.0).as_str(), "windows/system32" | "windows/syswow64")).map(|(p, b)| (p.rsplit('/').next().unwrap_or(p).to_lowercase(), *b)).collect();
    let finestre = finestre(&pe, &vicini)?;
    let (nome, ver) = presenta(&pe);
    let nome = Some(senza_numeri(&d.nome)).filter(|n| !n.is_empty() && n.len() <= 64).or(nome).unwrap_or_else(|| dal_nome(prog.rsplit('/').next().unwrap_or(prog)).0);
    let comandi: Vec<&str> = buoni.iter().take(if d.sito.is_some() { 0 } else { 16 }).map(|b| &*dati[b.4].0).collect();
    let (sito, icona) = d.sito.as_ref().map_or_else(|| ("", icona(&pe).or_else(|| d.icona.clone())), |s| (&s.0, Some(s.1.clone())));
    let ver = Some(tre(&d.versione)).filter(|v| *v != [0; 3]).or(ver).unwrap_or_default();
    if d.radice {
        let comandi: Vec<String> = comandi.into_iter().map(Into::into).collect();
        return insieme("windows", &nome, &nome, ver, dati.iter().map(|d| (d.0.clone(), d.1.into(), segni(&d.0))).collect(), prog, &comandi, finestre, icona, sito, &d.apre);
    }
    impacca("windows", &nome, &nome, ver, dati.clone(), prog, &comandi, finestre, icona, sito)
}

fn segni(p: &str) -> u32 {
    if est(p) == "exe" { haiku_pkg::EXEC } else { 0 }
}

/// Un pacchetto da scrivere, non ancora firmato: il capo, e i file ognuno al suo posto.
pub struct Pacco<'a> {
    pub nome: String,
    pub versione: [u16; 3],
    pub capo: Vec<u8>,
    pub lungo: u64,
    file: Vec<(u64, Cow<'a, [u8]>)>,
}

impl Pacco<'_> {
    /// Tutti i byte, in fila.
    pub fn scrivi<E>(&self, mut f: impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        f(&self.capo)?;
        let mut at = self.capo.len() as u64;
        for (da, b) in &self.file {
            f(&[0; haiku_pkg::capo::ALIGN as usize][..(da - at) as usize])?;
            f(b)?;
            at = da + b.len() as u64;
        }
        Ok(())
    }
    /// Tutto in memoria.
    pub fn intero(&self) -> Result<Vec<u8>, String> {
        let mut o = Vec::new();
        o.try_reserve_exact(self.lungo as usize).map_err(|_| "Memoria finita.")?;
        let _ = self.scrivi(|b| { o.extend_from_slice(b); Ok::<_, ()>(()) });
        Ok(o)
    }
}

/// Un'app di `os` (`windows`) con `dati` (percorsi dalla cartella del programma), che apre `prog`.
#[allow(clippy::too_many_arguments)]
pub fn impacca<'a>(os: &str, corto: &str, nome: &str, ver: [u16; 3], dati: Vec<(String, &'a [u8])>, prog: &str, comandi: &[&str], finestre: bool, icona: Option<Vec<u8>>, sito: &str) -> Result<Pacco<'a>, String> {
    let posto = |p: &str| p.strip_prefix(crate::CARATTERI).map_or_else(|| format!("{APP}/{p}"), |p| format!("Windows/Fonts/{p}"));
    let file = dati.into_iter().map(|d| (posto(&d.0), d.1.into(), segni(&d.0))).collect();
    let comandi: Vec<String> = comandi.iter().map(|c| format!("{APP}/{c}")).collect();
    insieme(os, corto, nome, ver, file, &format!("{APP}/{prog}"), &comandi, finestre, icona, sito, &[])
}

/// Un'app del Mac. I file restano ai percorsi che avrebbero lì, perché i programmi se li aspettano a quel posto.
pub fn da_mac(a: mac::Aperto) -> Result<Pacco<'static>, String> {
    let p = mac::app::programma(a)?;
    let file = p.roba.into_iter().map(|(q, c)| match c {
        Cosa::File { byte, segni } => (q, byte.into(), segni),
        Cosa::Link(a) => (q, a.into_bytes().into(), haiku_pkg::LINK),
    }).collect();
    let nome = Some(senza_numeri(&p.nome)).filter(|n| !n.is_empty() && n.len() <= 64).unwrap_or_else(|| p.prog.rsplit('/').next().unwrap_or("programma").into());
    insieme("mac", &nome, &nome, tre(&p.versione), file, &p.prog, &p.comandi, p.finestre, p.icona, "", &[])
}
/// Un programma del Mac da solo, senza pacchetto: il nome è quello del file.
pub fn mac_solo(file: &str, b: &[u8]) -> mac::Aperto {
    let (nome, v) = dal_nome(&format!("{file}.mac"));
    let nome = if nome.is_empty() { "programma".into() } else { nome };
    mac::Aperto { versione: v.map(|n| format!("{n}")).join("."), roba: Vec::from([(format!("usr/local/bin/{nome}"), Cosa::File { byte: b.into(), segni: haiku_pkg::EXEC })]), nome }
}

/// Mette insieme il pacchetto: `file` coi percorsi e i segni che avrà.
#[allow(clippy::too_many_arguments)]
fn insieme<'a>(os: &str, corto: &str, nome: &str, ver: [u16; 3], mut file: Vec<(String, Cow<'a, [u8]>, u32)>, prog: &str, comandi: &[String], finestre: bool, icona: Option<Vec<u8>>, sito: &str, apre: &[String]) -> Result<Pacco<'a>, String> {
    let id: String = corto.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    // Un nome con uno spazio nel Terminale non si scrive: quell'app si apre dalla sua icona.
    let comandi: Vec<&str> = comandi.iter().map(|c| &**c).filter(|c| !c.contains(['"', ',', '#']) && !c.rsplit('/').next().unwrap_or("").contains(' ')).collect();
    let m = format!(
        "id = \"{os}.{}\"\nname = \"{nome}\"\nversion = \"{}.{}.{}\"\narch = \"x86_64\"\nentry = \"{prog}\"\norigin = \"{os}\"\n{}{}{}{}{}",
        id.trim_matches('-'), ver[0], ver[1], ver[2],
        if comandi.is_empty() { String::new() } else { format!("commands = \"{}\"\n", comandi.join(", ")) },
        if finestre { "window = \"640x480\"\n" } else { "" },
        if icona.is_some() { "icon = \"icona.png\"\n" } else { "" },
        if sito.is_empty() { String::new() } else { format!("site = \"{sito}\"\n") },
        if apre.is_empty() { String::new() } else { format!("opens = \"{}\"\n", apre.join(" ")) }
    );
    file.extend(icona.map(|p| ("icona.png".into(), p.into(), 0)));
    let mut voci: Vec<Voce> = file.iter().map(|d| Voce { path: d.0.clone(), at: 0, size: d.1.len() as u64, sha256: Sha256::digest(&d.1).into(), flags: d.2 }).collect();
    let (capo, lungo) = Capo::build(&m, &mut voci).map_err(|_| "Il nome del programma non va bene.")?;
    Ok(Pacco { nome: nome.into(), versione: ver, capo, lungo, file: voci.iter().zip(file).map(|(v, d)| (v.at, d.1)).collect() })
}

pub(crate) fn est(nome: &str) -> String {
    nome.rsplit_once('.').map_or(String::new(), |x| x.1.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomi() {
        for (f, n, v) in [("jq-windows-amd64.exe", "jq", [0; 3]), ("yq_windows_amd64.exe", "yq", [0; 3]), ("tool-v1.2.3-win64.exe", "tool", [1, 2, 3]), ("rg.exe", "rg", [0; 3]), ("win-dll-x86_64.exe", "win-dll", [0; 3]), ("7z.exe", "7z", [0; 3]), ("(1).exe", "1", [0; 3])] {
            assert_eq!(dal_nome(f), (n.into(), v), "{f}");
        }
    }

    #[test]
    fn nomi_dei_setup() {
        for (f, n) in [("7-Zip 24.09 (x64 edition)", "7-Zip"), ("PuTTY release 0.83 (64-bit)", "PuTTY"), ("Notepad++ (64-bit x64)", "Notepad++"), ("Node.js", "Node.js"), ("VLC media player", "VLC media player"), ("", "")] {
            assert_eq!(senza_numeri(f), n);
        }
    }

    #[test]
    fn png_si_rilegge() {
        let mut righe = Vec::new();
        for y in 0..200u32 {
            righe.push(0);
            (0..200u32).for_each(|x| righe.extend([x as u8, y as u8, 9, 255]));
        }
        let i = prisma::image::decode(&png(200, 200, &righe)).unwrap();
        assert_eq!((i.w, i.h, i.px[201] & 0xFFFFFF), (200, 200, 0x010109));
    }

    /// Un file rotto in ogni punto non ferma il sistema.
    #[test]
    fn rotto() {
        let buono = include_bytes!("../../apps/bin/win-dll-x86_64.exe");
        let mut s = 7u32;
        for _ in 0..3000 {
            let mut b = buono[..4096].to_vec();
            for _ in 0..4 {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (s >> 8) as usize % 1024;
                b[at] = s as u8;
            }
            if let Some(p) = Pe::apri(&b) {
                let _ = (p.vuole(), p.risorse("16"), icona(&p));
            }
        }
    }
}
