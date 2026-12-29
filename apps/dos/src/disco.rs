//! Il disco che sta altrove: chi ospita la macchina dà i byte di un file grande (uno zip, un CD) a pezzi, e qui
//! se ne ricavano i file di `C:` senza tenerli in memoria. Si legge quello che il programma legge.
use crate::{File, Pc};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

pub trait Disco {
    /// Riempie `out` coi byte da `at`.
    fn leggi(&mut self, at: u64, out: &mut [u8]) -> bool;
    /// DEFLATE: `size` byte da `raw`.
    fn gonfia(&mut self, raw: &[u8], size: usize) -> Option<Vec<u8>>;
}

/// Dove sta un file non ancora in memoria: punto, misura, e quanto è lungo compresso (0: com'è).
#[derive(Clone, Copy)]
pub struct Far {
    pub at: u64,
    pub size: u32,
    pub packed: u32,
}

/// Il più grande file che si porta in memoria tutto intero.
const INTERO: u32 = 64 << 20;
const BLOCCO: usize = 64 << 10;

#[derive(Default)]
pub(crate) struct Lettore {
    disco: Option<Box<dyn Disco>>,
    /// L'ultimo blocco letto: tanti leggono quattro byte per volta.
    blocco: Vec<u8>,
    da: u64,
    len: u64,
}

impl Lettore {
    fn leggi(&mut self, mut at: u64, mut out: &mut [u8]) -> bool {
        let Some(disco) = &mut self.disco else { return false };
        if out.len() >= BLOCCO { return disco.leggi(at, out); }
        while !out.is_empty() {
            let da = at - at % BLOCCO as u64;
            if self.blocco.is_empty() || self.da != da {
                // L'ultimo blocco del disco è corto.
                let n = self.len.saturating_sub(da).min(BLOCCO as u64) as usize;
                self.blocco.resize(n, 0);
                if n == 0 || !disco.leggi(da, &mut self.blocco) { self.blocco.clear(); return false; }
                self.da = da;
            }
            let Some(src) = self.blocco.get((at - da) as usize..).filter(|s| !s.is_empty()) else { return false };
            let n = src.len().min(out.len());
            out[..n].copy_from_slice(&src[..n]);
            out = &mut core::mem::take(&mut out)[n..];
            at += n as u64;
        }
        true
    }

    fn vec(&mut self, at: u64, n: usize) -> Option<Vec<u8>> {
        let mut v = Vec::new();
        v.try_reserve_exact(n).ok()?;
        v.resize(n, 0);
        self.leggi(at, &mut v).then_some(v)
    }
}

fn u16at(d: &[u8], a: usize) -> usize { d.get(a..a + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize) }
fn u32at(d: &[u8], a: usize) -> u32 { (u16at(d, a) | u16at(d, a + 2) << 16) as u32 }

impl Pc {
    pub(crate) fn size_of(&self, i: usize) -> usize { self.files[i].far.map_or(self.files[i].data.len(), |f| f.size as usize) }

    /// Porta il file in memoria (per scriverci, eseguirlo o perché è compresso).
    pub(crate) fn bring(&mut self, i: usize) -> bool {
        let Some(f) = self.files[i].far else { return true };
        if f.size > INTERO || f.packed > INTERO { return false; }
        let l = &mut self.lettore;
        let data = if f.packed == 0 {
            l.vec(f.at, f.size as usize)
        } else {
            l.vec(f.at, f.packed as usize).and_then(|raw| l.disco.as_mut()?.gonfia(&raw, f.size as usize))
        };
        let Some(data) = data else { return false };
        self.files[i].data = data;
        self.files[i].far = None;
        true
    }

    /// Legge da `pos` del file `i`: quanti byte.
    pub(crate) fn read_file(&mut self, i: usize, pos: usize, out: &mut [u8]) -> usize {
        let n = out.len().min(self.size_of(i).saturating_sub(pos));
        match self.files[i].far {
            Some(f) if f.packed == 0 => if self.lettore.leggi(f.at + pos as u64, &mut out[..n]) { n } else { 0 },
            Some(_) => 0,
            None => { out[..n].copy_from_slice(&self.files[i].data[pos..pos + n]); n }
        }
    }

    fn add_far(&mut self, name: &str, far: Far) {
        self.add(name, Vec::new());
        let name = name.to_ascii_uppercase().replace('/', "\\");
        if let Some(File { far: f, .. }) = self.files.iter_mut().find(|f| f.name == name) { *f = Some(far); }
    }

    /// Monta uno ZIP o un CD (ISO 9660) lungo `len` byte come `C:`. Dice quale programma lanciare: quello col
    /// nome del disco, poi il più vicino alla radice; gli installatori solo se non c'è altro. `None`: non è né
    /// l'uno né l'altro, o non ha programmi.
    pub fn mount(&mut self, disco: Box<dyn Disco>, len: u64, nome: &str) -> Option<String> {
        self.lettore = Lettore { disco: Some(disco), len, ..Default::default() };
        self.cd = self.lettore.vec(0x8001, 5).is_some_and(|v| v == b"CD001");
        let names = if self.cd { self.iso()? } else { self.zip(len)? };
        let voglio = nome.rsplit_once('.').map_or(nome, |p| p.0);
        let mut scelto: Option<(u8, String)> = None;
        for path in names {
            let file = path.rsplit('/').next().unwrap_or(&path);
            let Some((base, ext)) = file.rsplit_once('.') else { continue };
            if !(ext.eq_ignore_ascii_case("com") || ext.eq_ignore_ascii_case("exe")) || base.eq_ignore_ascii_case("cwsdpmi") { continue; }
            let voto = if base.eq_ignore_ascii_case("setup") || base.eq_ignore_ascii_case("install") { 254 }
                else if base.eq_ignore_ascii_case(voglio) { 0 } else { 1 + path.matches('/').count().min(200) as u8 };
            if scelto.as_ref().is_some_and(|s| voto >= s.0) { continue; }
            // Chi vuole il DPMI (DJGPP) viene dopo ogni altro.
            let name = path.to_ascii_uppercase().replace('/', "\\");
            let i = self.files.iter().position(|f| f.name == name)?;
            let mut head = [0; 2048];
            if !self.bring(i) { continue; }
            let n = self.read_file(i, 0, &mut head);
            let voto = if head[..n].windows(8).any(|w| w == b"go32stub") { 253 } else { voto };
            if scelto.as_ref().is_none_or(|s| voto < s.0) { scelto = Some((voto, path)); }
        }
        scelto.map(|s| s.1)
    }

    /// Il programma installato su `C:` (scritto da chi ha girato prima): il più grande che non sia un installatore.
    pub fn installed(&self) -> Option<String> {
        self.files.iter().filter(|f| f.dirty && !f.name.starts_with("D:")).filter(|f| {
            let file = f.name.rsplit('\\').next().unwrap_or("");
            file.strip_suffix(".EXE").is_some_and(|b| !["SETUP", "INSTALL", "UNINST", "UNINSTAL", "UNWISE"].contains(&b))
        }).max_by_key(|f| f.data.len()).map(|f| f.name.clone())
    }

    fn zip(&mut self, len: u64) -> Option<Vec<String>> {
        let tail = len.min(66_000);
        let d = self.lettore.vec(len - tail, tail as usize)?;
        let end = d.windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let (count, size, start) = (u16at(&d, end + 10), u32at(&d, end + 12), u32at(&d, end + 16));
        let d = self.lettore.vec(start as u64, (size as usize).min(1 << 20))?;
        let (mut at, mut names) = (0, Vec::new());
        for _ in 0..count.min(4000) {
            if d.get(at..at + 4) != Some(b"PK\x01\x02") { break; }
            let (metodo, packed, size, n) = (u16at(&d, at + 10), u32at(&d, at + 20), u32at(&d, at + 24), u16at(&d, at + 28));
            let locale = u32at(&d, at + 42) as u64;
            let path = String::from_utf8_lossy(d.get(at + 46..at + 46 + n)?).into_owned();
            at += 46 + n + u16at(&d, at + 30) + u16at(&d, at + 32);
            if path.ends_with('/') || !matches!(metodo, 0 | 8) { continue; }
            let head = self.lettore.vec(locale, 30)?;
            let da = locale + 30 + (u16at(&head, 26) + u16at(&head, 28)) as u64;
            self.add_far(&path, Far { at: da, size, packed: if metodo == 8 { packed } else { 0 } });
            names.push(path);
        }
        Some(names)
    }

    fn iso(&mut self) -> Option<Vec<String>> {
        let pvd = self.lettore.vec(0x8000, 2048)?;
        let mut names = Vec::new();
        // Cartelle da leggere: settore, byte, percorso.
        let mut todo = alloc::vec![(u32at(&pvd, 158), u32at(&pvd, 166), String::new())];
        let mut letti = 0;
        while let Some((lba, size, dir)) = todo.pop() {
            letti += 1;
            if letti > 500 { break; }
            let d = self.lettore.vec(lba as u64 * 2048, (size as usize).min(256 << 10))?;
            let mut at = 0;
            while at < d.len() && names.len() < 4000 {
                let n = d[at] as usize;
                // I record non passano da un settore all'altro: uno zero vuol dire «al prossimo».
                if n == 0 { at = (at / 2048 + 1) * 2048; continue; }
                let Some(r) = d.get(at..at + n).filter(|r| r.len() > 33) else { break };
                at += n;
                let Some(name) = r.get(33..33 + r[32] as usize).filter(|n| !matches!(n, [0] | [1])) else { continue };
                let name = String::from_utf8_lossy(name);
                let name = name.split(';').next().unwrap_or("").trim_end_matches('.');
                let path = if dir.is_empty() { String::from(name) } else { alloc::format!("{dir}/{name}") };
                if r[25] & 2 != 0 {
                    if path.matches('/').count() < 8 { todo.push((u32at(r, 2), u32at(r, 10), path)); }
                } else {
                    let path = alloc::format!("D:/{path}");
                    self.add_far(&path, Far { at: u32at(r, 2) as u64 * 2048, size: u32at(r, 10), packed: 0 });
                    names.push(path);
                }
            }
        }
        Some(names)
    }
}
