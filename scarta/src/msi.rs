//! I pacchetti `.msi`: un file composto ([MS-CFB]) con dentro le tabelle di una base di dati e gli archivi `.cab`.
use crate::{ROTTO, TROPPO, cab, giunta, n16, n32, testo, Esito, Voce};
use alloc::borrow::Cow;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;

pub const FIRMA: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
/// Come cominciano i nomi delle cartelle di Windows (`ProgramFiles64Folder`…).
const DI_WINDOWS: [&str; 16] = ["ProgramFiles", "CommonFiles", "LocalAppData", "AppData", "CommonAppData", "System", "Windows", "Fonts", "ProgramMenu", "StartMenu", "Startup", "Desktop", "Temp", "Personal", "SendTo", "Admin"];

/// I flussi del file composto, coi nomi già letti (`!` davanti alle tabelle).
struct Composto<'a>(BTreeMap<String, Cow<'a, [u8]>>);

impl<'a> Composto<'a> {
    /// Se gli archivi dentro già chiusi passano `max`, aperti non ci starebbero di sicuro.
    fn apri(b: &'a [u8], max: usize) -> Option<Esito<Self>> {
        let lato = 1usize << n16(b, 30).filter(|s| (9..=12).contains(s))?;
        let settore = |s: u32| b.get((s as usize + 1).checked_mul(lato)?..).map(|d| &d[..d.len().min(lato)]);
        let numeri = |d: &[u8]| d.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect::<Vec<_>>();
        // Dove sta la tabella che dice, per ogni settore, qual è il prossimo.
        let mut dove = numeri(b.get(76..512)?);
        let mut altro = n32(b, 68)? as u32;
        while altro < 0xFFFF_FFFC && dove.len() < b.len() / lato + 128 {
            let mut v = numeri(settore(altro)?);
            altro = v.pop()?;
            dove.extend(v);
        }
        let mut fat = Vec::new();
        for s in dove.into_iter().filter(|&s| s < 0xFFFF_FFFC) {
            fat.extend(numeri(settore(s)?));
        }
        // I settori di un flusso; se stanno tutti in fila non si copiano.
        let catena = |da: u32| {
            let (mut o, mut s, mut giri) = (Cow::Borrowed(&b[..0]), da, 0);
            while s < 0xFFFF_FFFC {
                let inizio = (s as usize + 1).checked_mul(lato)?;
                let fine = loop {
                    let qui = s;
                    s = *fat.get(s as usize)?;
                    giri += 1;
                    if s != qui + 1 || giri > b.len() / lato { break (qui as usize + 2) * lato; }
                };
                let d = b.get(inizio..fine.min(b.len()))?;
                if o.is_empty() { o = Cow::Borrowed(d) } else { o.to_mut().extend(d) }
                if giri > b.len() / lato { break; }
            }
            Some(o)
        };
        let indice = catena(n32(b, 48)? as u32)?;
        let piccoli = numeri(&catena(n32(b, 60)? as u32)?);
        let (soglia, mini) = (n32(b, 56)?, 1usize << n16(b, 32).filter(|&s| s <= 9)?);
        let vasca = catena(n32(&indice, 116)? as u32)?;
        let (mut m, mut tot) = (BTreeMap::new(), 0);
        // Solo la cartella principale: le altre sono traduzioni, con tabelle che si chiamano uguale.
        let (mut coda, mut visti) = (alloc::vec![n32(&indice, 76)?], 0);
        while let Some(k) = coda.pop() {
            let Some(v) = indice.chunks_exact(128).nth(k) else { continue };
            visti += 1;
            if visti > indice.len() / 128 { return None; }
            coda.extend([n32(v, 68)?, n32(v, 72)?]);
            if v[66] != 2 { continue; }
            let nome: Vec<u16> = v[..64].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            let (mut s, n) = (n32(v, 116)? as u32, n32(v, 120)?);
            tot += n;
            if tot > b.len() { return None; }
            if tot > max { return Some(Err(TROPPO)); }
            let mut d = if n >= soglia { catena(s)? } else {
                let mut o = Vec::new();
                while s < 0xFFFF_FFFC && o.len() < n {
                    o.extend(vasca.get(s as usize * mini..(s as usize + 1) * mini)?);
                    s = *piccoli.get(s as usize)?;
                }
                o.into()
            };
            match &mut d {
                Cow::Borrowed(d) => *d = d.get(..n)?,
                Cow::Owned(d) if d.len() >= n => d.truncate(n),
                _ => return None,
            }
            m.insert(nome_vero(&nome), d);
        }
        Some(Ok(Composto(m)))
    }
}

/// I nomi dei flussi tengono due lettere in una.
fn nome_vero(n: &[u16]) -> String {
    let c = |i: u16| b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._"[i as usize & 63] as char;
    let mut o = String::new();
    for &x in n {
        match x {
            0x3800..=0x47FF => o.extend([c(x - 0x3800), c((x - 0x3800) >> 6)]),
            0x4800..=0x483F => o.push(c(x - 0x4800)),
            0x4840 => o.push('!'),
            _ => o.push(char::from_u32(x as u32).unwrap_or('?')),
        }
    }
    o
}

struct Base<'a> {
    c: Composto<'a>,
    parole: Vec<String>,
    /// Quanto è lungo il numero di una parola.
    largo: usize,
    /// Tabella, colonna, tipo.
    colonne: Vec<(usize, usize, usize)>,
}
impl<'b> Base<'b> {
    fn apri(b: &'b [u8], max: usize) -> Option<Esito<Self>> {
        let c = match Composto::apri(b, max)? { Ok(c) => c, Err(e) => return Some(Err(e)) };
        let (indice, dati) = (c.0.get("!_StringPool")?, c.0.get("!_StringData")?);
        let mut parole = alloc::vec![String::new()];
        let (mut i, mut at) = (4, 0usize);
        while let (Some(mut n), Some(usi)) = (n16(indice, i), n16(indice, i + 2)) {
            i += 4;
            // Più di 64 KB: la lunghezza sta nella voce dopo.
            if n == 0 && usi > 0 {
                n = n32(indice, i)?;
                i += 4;
            }
            parole.push(testo(dati.get(at..at + n)?));
            at += n;
        }
        let mut s = Base { largo: if n16(indice, 2)? & 0x8000 != 0 { 3 } else { 2 }, c, parole, colonne: Vec::new() };
        // La tabella delle colonne è descritta da sé: tabella, numero, nome, tipo.
        let (d, l) = (s.c.0.get("!_Columns")?, s.largo);
        let n = d.len() / (2 * l + 4);
        let mut v: Vec<_> = (0..n).filter_map(|r| Some((numero(d, r * l, l)?, n16(d, n * l + 2 * r)?, numero(d, n * (l + 2) + r * l, l)?, n16(d, n * (2 * l + 2) + 2 * r)? ^ 0x8000))).collect();
        v.sort();
        s.colonne = v.into_iter().map(|c| (c.0, c.2, c.3)).collect();
        Some(Ok(s))
    }
    fn parola(&self, i: usize) -> &str {
        self.parole.get(i).map_or("", |s| s)
    }
    /// Le righe di una tabella, con le colonne chieste (solo parole). Se non c'è, nessuna.
    fn righe<'a, const N: usize>(&'a self, tab: &str, col: [&str; N]) -> Vec<[&'a str; N]> {
        let Some(d) = self.c.0.get(&giunta("!", tab)) else { return Vec::new() };
        // Una colonna dopo l'altra: posto, larghezza, è una parola.
        let (mut mie, mut da) = (Vec::new(), 0);
        for &(_, nome, tipo) in self.colonne.iter().filter(|c| self.parola(c.0) == tab) {
            let parola = tipo & 0x800 != 0;
            let l = if parola && tipo & 0xFFF != 0x900 { self.largo } else if tipo & 0xFF == 4 { 4 } else { 2 };
            mie.push((self.parola(nome), da, l, parola));
            da += l;
        }
        let n = if da == 0 { 0 } else { d.len() / da };
        (0..n).map(|r| col.map(|c| {
            let Some(&(_, da, l, parola)) = mie.iter().find(|m| m.0 == c) else { return "" };
            numero(d, n * da + r * l, l).filter(|_| parola).map_or("", |x| self.parola(x))
        })).collect()
    }
}
fn numero(b: &[u8], at: usize, l: usize) -> Option<usize> {
    b.get(at..at + l).map(|x| x.iter().rev().fold(0, |v, &b| v << 8 | b as usize))
}
/// `CORTO~1|nome lungo`, e nelle cartelle `dove:da dove`.
fn lungo(s: &str) -> &str {
    let s = s.split(':').next().unwrap_or(s);
    s.rsplit('|').next().unwrap_or(s)
}

/// Le lingue del sistema: di un programma che ne ha a decine si prendono queste, come fa lui installandosi.
const LINGUE: [&str; 2] = ["en", "it"];

/// I componenti che servono solo alle altre lingue. Una scelta per lingua: tante funzioni sorelle, uguali fino alla sigla (`Langpack_it`, `Langpack_pt_BR`).
fn altre_lingue<'a>(s: &'a Base) -> BTreeSet<&'a str> {
    let mut figlie: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for [f, su] in s.righe("Feature", ["Feature", "Feature_Parent"]) { figlie.entry(su).or_default().push(f); }
    let mut coda = Vec::new();
    for v in figlie.values().filter(|v| v.len() >= 10) {
        let n = v.iter().map(|f| f.bytes().zip(v[0].bytes()).take_while(|(a, b)| a == b).count()).min().unwrap_or(0);
        let sigla = |f: &str| f.get(n..).and_then(|f| f.split(['_', '-']).next()).unwrap_or("").to_lowercase();
        if v.iter().all(|f| matches!(sigla(f).len(), 2..=3)) && v.iter().any(|f| sigla(f) == LINGUE[0]) {
            coda.extend(v.iter().copied().filter(|f| !LINGUE.contains(&&*sigla(f))));
        }
    }
    let mut via = BTreeSet::new();
    while let Some(f) = coda.pop() {
        if via.insert(f) { coda.extend(figlie.get(f).into_iter().flatten()); }
    }
    let di = s.righe("FeatureComponents", ["Feature_", "Component_"]);
    let restano: BTreeSet<&str> = di.iter().filter(|r| !via.contains(r[0])).map(|r| r[1]).collect();
    di.iter().map(|r| r[1]).filter(|c| !restano.contains(c)).collect()
}

pub fn apri(b: &[u8], max: usize) -> Esito<Voce> {
    let s = Base::apri(b, max).ok_or(ROTTO)??;
    let proprieta = |k: &str| s.righe("Property", ["Property", "Value"]).iter().find(|r| r[0] == k).map_or(String::new(), |r| r[1].into());
    let cartelle: BTreeMap<&str, (&str, &str)> = s.righe("Directory", ["Directory", "Directory_Parent", "DefaultDir"]).iter().map(|r| (r[0], (r[1], r[2]))).collect();
    let dove = |k: &str| {
        let (mut k, mut p) = (k, String::new());
        for _ in 0..64 {
            let Some(&(su, nome)) = cartelle.get(k) else { break };
            // I pezzi presi da un altro pacchetto hanno il suo numero in fondo (`System64Folder.DFEF…`).
            let corto = k.split('.').next().unwrap_or(k);
            if DI_WINDOWS.iter().any(|s| corto.starts_with(s) && corto.ends_with("Folder")) { k = corto; break; }
            if su.is_empty() || su == k { break; }
            if lungo(nome) != "." { p = giunta(&giunta(lungo(nome), "/"), &p); }
            k = su;
        }
        giunta(&giunta(&giunta("$", k), "/"), &p)
    };
    let pezzi: BTreeMap<&str, (&str, &str)> = s.righe("Component", ["Component", "Directory_", "KeyPath"]).iter().map(|r| (r[0], (r[1], r[2]))).collect();
    let mut posti: BTreeMap<&str, String> = BTreeMap::new();
    let via = altre_lingue(&s);
    for r in s.righe("File", ["File", "Component_", "FileName"]).into_iter().filter(|r| !via.contains(r[1])) {
        if let Some(p) = pezzi.get(r[1]) { posti.insert(r[0], giunta(&dove(p.0), lungo(r[2]))); }
    }
    let mut v = Voce { nome: proprieta("ProductName"), versione: proprieta("ProductVersion"), ..Voce::default() };
    let mut max = max;
    for r in s.righe("Media", ["Cabinet"]).iter().filter(|_| !posti.is_empty()) {
        let Some(n) = r[0].strip_prefix('#') else {
            return Err("I suoi file stanno in altri archivi: per ora si aprono solo i pacchetti interi.");
        };
        for (k, d) in cab::apri(s.c.0.get(n).ok_or(ROTTO)?, max, |k| posti.contains_key(k))? {
            max = max.checked_sub(d.len()).ok_or(TROPPO)?;
            v.file.push((posti[k.as_str()].clone(), d));
        }
    }
    // Un pacchetto fatto solo per far partire l'altro programma di installazione che ha dentro.
    if posti.is_empty() {
        if let Some((_, b)) = s.c.0.iter().find(|(k, b)| k.starts_with("Binary.") && b.starts_with(b"MZ") && crate::riconosci(b)) {
            return Ok(Voce { nome: v.nome, ..crate::voce(b, max)? });
        }
    }
    for r in s.righe("Shortcut", ["Component_", "Target", "Arguments"]) {
        // `[#file]`, `[cartella]\nome`, o il file principale del suo pezzo.
        let p = match r[1].strip_prefix('[').and_then(|t| t.split_once(']')) {
            Some((k, n)) => k.strip_prefix('#').map_or_else(|| Some(giunta(&dove(k), &n.trim_start_matches('\\').replace('\\', "/"))), |f| posti.get(f).cloned()),
            None => pezzi.get(r[0]).and_then(|p| posti.get(p.1)).cloned(),
        };
        if r[2].is_empty() { v.menu.extend(p); }
    }
    Ok(v)
}
