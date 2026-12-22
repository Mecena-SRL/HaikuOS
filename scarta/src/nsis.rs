//! I programmi di installazione fatti con NSIS (nsis.sourceforge.io). Sono una lista di istruzioni: si scorrono una volta
//! dall'alto senza fare quello che dicono, tenendo la cartella dove metterebbero i file.
use crate::{bz, giunta, lzma, n16, n32, testo, Esito, Voce, TROPPO};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::Cell;

const ROTTO: &str = "Il programma di installazione è rovinato.";
/// Le istruzioni che servono: cartella, file, valore a una variabile, voce del menu Start, valore nel registro.
const CARTELLA: usize = 11;
const FILE: usize = 20;
const VALORE: usize = 25;
const VOCE: usize = 45;
const REGISTRO: usize = 51;

/// Dove comincia la parte di NSIS, dopo il programma che la apre.
pub fn inizio(b: &[u8]) -> Option<usize> {
    if !b.starts_with(b"MZ") { return None; }
    (0..b.len()).step_by(512).find(|&i| b.get(i + 4..i + 20) == Some(b"\xEF\xBE\xAD\xDENullsoftInst"))
}

#[derive(Clone, Copy, PartialEq)]
enum Modo { Niente, Deflate, Bzip2, Lzma }
fn sciogli(modo: Modo, b: &[u8], max: usize) -> Option<Vec<u8>> {
    match modo {
        Modo::Niente => Some(b.to_vec()),
        Modo::Deflate => web::inflate::inflate_raw(b, max).ok().map(|x| x.0),
        Modo::Bzip2 => bz::apri(b, max),
        Modo::Lzma => lzma::apri(b, max),
    }
}

struct Libro<'a> {
    parole: &'a [u8],
    /// Le frasi della prima lingua.
    frasi: &'a [u8],
    largo: bool,
    /// I numeri dei segni speciali: NSIS 3 li ha in basso, il 2 in alto.
    tre: bool,
    var: Vec<String>,
    /// Quante lettere si leggono ancora: un file fatto apposta può richiamare le sue frasi all'infinito.
    resta: Cell<u32>,
}
impl Libro<'_> {
    fn unita(&self, at: usize) -> Option<usize> {
        if self.largo { n16(self.parole, at) } else { self.parole.get(at).map(|&c| c as usize) }
    }
    /// La parola numero `i`, con le variabili già al loro posto.
    fn parola(&self, i: usize, dentro: u32) -> String {
        if i >> 31 == 1 {
            // Una frase tradotta.
            let k = !(i as u32) as usize;
            return n32(self.frasi, 10 + 4 * k).filter(|_| dentro < 4).map_or(String::new(), |i| self.parola(i, dentro + 1));
        }
        let l = if self.largo { 2 } else { 1 };
        let (mut at, mut o, mut lettere) = (i * l, String::new(), Vec::new());
        while let Some(c) = self.unita(at).filter(|&c| c != 0 && self.resta.get() > 0) {
            self.resta.set(self.resta.get() - 1);
            at += l;
            // Che segno è: frase, cartella di Windows, variabile, lettera così com'è.
            let segno = if self.tre { c } else { 256usize.wrapping_sub(c) };
            if !(1..=4).contains(&segno) || o.len() > 1024 {
                if self.largo { o.extend(char::from_u32(c as u32)) } else { lettere.push(c as u8) }
                continue;
            }
            o += &testo(&core::mem::take(&mut lettere));
            // Il numero dopo sta in due byte, sette bit per uno.
            let (a, b) = if self.largo { let x = self.unita(at).unwrap_or(0); (x & 255, x >> 8) } else { (self.unita(at).unwrap_or(0), self.unita(at + 1).unwrap_or(0)) };
            at += 2;
            let n = (a & 127) | (b & 127) << 7;
            match segno {
                1 => o += &self.parola(!(n as u32) as usize, dentro + 1),
                2 => o += cartella(a, b, self.parole, self.largo),
                3 => o += self.var.get(n).map_or("", |s| s),
                _ if self.largo => o.extend(char::from_u32((b << 8 | a) as u32)),
                _ => { lettere.push(a as u8); at -= 1; }
            }
        }
        o + &testo(&lettere)
    }
}
/// Le cartelle di Windows per numero (`CSIDL_…`), coi nomi che usano i pacchetti `.msi`.
fn cartella(a: usize, b: usize, parole: &[u8], largo: bool) -> &'static str {
    // Col bit alto si cerca nel registro una parola: `ProgramFilesDir` o `CommonFilesDir`.
    if a & 128 != 0 {
        let i = (a & 63) * if largo { 2 } else { 1 };
        return if parole.get(i) == Some(&b'C') { "$CommonFiles" } else { "$ProgramFiles" };
    }
    let di = |n| match n {
        0 | 16 | 25 => "$Desktop",
        2 | 11 | 23 | 22 => "$ProgramMenu",
        5 | 46 => "$Personal",
        7 | 24 => "$Startup",
        20 => "$Fonts",
        26 | 35 => "$AppData",
        28 => "$LocalAppData",
        36 => "$Windows",
        37 | 41 => "$System",
        38 | 42 => "$ProgramFiles",
        43 | 44 => "$CommonFiles",
        _ => "$Temp",
    };
    di(a)
        .strip_prefix("$Temp").map_or(di(a), |_| di(b))
}

pub fn apri(b: &[u8], max: usize) -> Esito<Voce> {
    leggi(b, max).ok_or(ROTTO)?
}
fn leggi(b: &[u8], max: usize) -> Option<Esito<Voce>> {
    let da = inizio(b)?;
    let (testa, tutto) = (n32(b, da + 20)?, n32(b, da + 24)?);
    let d = b.get(da + 28..b.len().min(da.checked_add(tutto)?))?;
    let di_lzma = |d: &[u8]| d.starts_with(&[0x5D, 0, 0]) && d.get(5) == Some(&0);
    let di_bzip2 = |d: &[u8]| d.first() == Some(&0x31) && d.get(1).is_some_and(|&x| x < 14);
    let modo = |d: &[u8]| if di_lzma(d) { Modo::Lzma } else if di_bzip2(d) { Modo::Bzip2 } else { Modo::Deflate };
    let n = n32(d, 0)?;
    // Ogni pezzo compresso per conto suo (il bit alto della lunghezza lo dice), o tutto insieme.
    let a_pezzi = n == testa || n >> 31 == 1 && !di_lzma(d);
    let m = modo(if a_pezzi { d.get(4..)? } else { d });
    let intero;
    let (capo, dati, m) = if a_pezzi {
        let k = n & 0x7FFF_FFFF;
        (sciogli(if n >> 31 == 1 { m } else { Modo::Niente }, d.get(4..4 + k)?, max)?, &d[4 + k..], m)
    } else {
        intero = sciogli(m, d, max)?;
        (intero.get(4..4 + n32(&intero, 0)?)?.to_vec(), &intero[4 + n32(&intero, 0)?..], Modo::Niente)
    };
    // Otto parti: dove comincia ognuna e quante voci ha.
    let parte = |i: usize| Some((n32(&capo, 4 + 8 * i)?, n32(&capo, 8 + 8 * i)?));
    let ((istr, quante), (parole, _), (frasi, _)) = (parte(2)?, parte(3)?, parte(4)?);
    let parole = capo.get(parole..frasi.max(parole))?;
    let largo = parole.starts_with(&[0, 0]);
    let mut l = Libro { parole, frasi: capo.get(frasi..)?, largo, tre: largo || !parole.windows(3).any(|w| w[0] == 253 && w[1] & 128 != 0 && w[2] & 128 != 0), var: alloc::vec![String::new(); 32], resta: Cell::new(1 << 25) };
    for (i, n) in [(21, "$INSTDIR"), (22, "$INSTDIR"), (25, "$Temp"), (26, "$Temp"), (31, "$INSTDIR")] { l.var[i] = n.into(); }
    let (mut v, mut preso) = (Voce::default(), 0usize);
    for i in 0..quante.min(1 << 20) {
        let p = |k: usize| n32(&capo, istr + 28 * i + 4 * k).unwrap_or(0);
        let percorso = |l: &Libro, k: usize| {
            let s = l.parola(p(k), 0).replace('\\', "/");
            if s.contains(":/") || s.starts_with('$') { s } else { giunta(&giunta(&l.var[22], "/"), &s) }
        };
        match p(0) {
            CARTELLA if p(2) != 0 => l.var[22] = percorso(&l, 1).trim_end_matches('/').to_string(),
            VALORE if p(3) == 0 && p(4) == 0 => {
                let (n, s) = (p(1), l.parola(p(2), 0));
                // La cartella del programma la sceglie chi installa: qui ha sempre lo stesso nome.
                if n != 21 && n < 4096 {
                    if l.var.len() <= n { l.var.resize(n + 1, String::new()); }
                    l.var[n] = s;
                }
            }
            FILE => {
                let (nome, at) = (percorso(&l, 2), p(3));
                // I pezzi che servono solo mentre si installa.
                if nome.starts_with("$Temp") { continue; }
                let n = n32(dati, at)?;
                let d = dati.get(at + 4..at + 4 + (n & 0x7FFF_FFFF))?;
                let d = sciogli(if n >> 31 == 1 { m } else { Modo::Niente }, d, max - preso)?;
                preso += d.len();
                if preso > max { return Some(Err(TROPPO)); }
                v.file.push((nome, d));
            }
            VOCE => {
                let (nome, f) = (l.parola(p(1), 0), percorso(&l, 2));
                let nome = nome.rsplit(['\\', '/']).next().unwrap_or("");
                if l.parola(p(3), 0).is_empty() { v.menu.push((nome.strip_suffix(".lnk").unwrap_or(nome).into(), f)); }
            }
            // Come si presenta nell'elenco dei programmi.
            REGISTRO => match l.parola(p(3), 0).as_str() {
                "DisplayName" => v.nome = l.parola(p(4), 0),
                "DisplayVersion" => v.versione = l.parola(p(4), 0),
                _ => {}
            },
            _ => {}
        }
    }
    Some(Ok(v))
}
