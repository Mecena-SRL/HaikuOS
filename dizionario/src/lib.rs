//! Lettore del Dizionario, senza `alloc`: tiene in memoria un indice e un blocco per volta.
//! Il file (lo scrive `fai.py`): `HDZ1`, per le due tabelle (italiano, inglese) `posto u32, byte u32,
//! blocchi u16` dell'indice, poi `posto u32, byte u32` del filtro del correttore (`haiku-testo`, parole.rs); una voce d'indice è `posto u32, compressi u16, sciolti u16, n u8, prima
//! parola piegata`; un blocco (deflate) è una fila di `n u8, byte u16, parola, testo`, in ordine di
//! parola piegata. Il testo è a righe, la prima lettera dice cos'è: `I` pronuncia, `P` tipo, `D`
//! significato, `E` esempio, `S` sinonimi, `A` contrari, `O` origine, `T` traduzioni.
#![cfg_attr(not(test), no_std)]

use miniz_oxide::inflate::core::{decompress, inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF, DecompressorOxide};
use miniz_oxide::inflate::TINFLStatus;

pub const IT: usize = 0;
pub const EN: usize = 1;
const INDICE: usize = 64 << 10;
const BLOCCO: usize = 16 << 10;
/// Parola piegata o meno: mai più lunga.
pub const PAROLA: usize = 64;

/// Legge dal file: riempie il buffer dal byte dato; falso se non può.
pub type Leggi<'a> = dyn FnMut(u32, &mut [u8]) -> bool + 'a;

pub struct Diz {
    indice: [u8; INDICE],
    zip: [u8; BLOCCO],
    out: [u8; BLOCCO],
    infl: Option<DecompressorOxide>,
    /// Per tabella: byte dell'indice in `indice` (da, lungo), blocchi.
    tab: [(usize, usize, u16); 2],
    /// Blocco in `out`: posto nel file e byte.
    ora: (u32, usize),
}

/// Minuscole senza accenti, per cercare e ordinare (la stessa tabella di `fai.py`).
pub fn piega(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'à' | 'á' | 'â' | 'ä' | 'ã' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        '’' => '\'',
        c => c,
    }
}

/// `s` piegata in `b`.
pub fn piegata<'a>(s: &str, b: &'a mut [u8; PAROLA]) -> &'a [u8] {
    let mut n = 0;
    for c in s.chars().map(piega) {
        if n + c.len_utf8() > PAROLA {
            break;
        }
        n += c.encode_utf8(&mut b[n..]).len();
    }
    &b[..n]
}

fn u16_at(b: &[u8], i: usize) -> usize {
    u16::from_le_bytes([b[i], b[i + 1]]) as usize
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

impl Diz {
    pub const fn new() -> Diz {
        Diz { indice: [0; INDICE], zip: [0; BLOCCO], out: [0; BLOCCO], infl: None, tab: [(0, 0, 0); 2], ora: (0, 0) }
    }

    /// Carica gli indici. Falso se il file non c'è o non è un dizionario.
    pub fn apri(&mut self, leggi: &mut Leggi) -> bool {
        let mut h = [0; 24];
        (self.tab, self.ora) = ([(0, 0, 0); 2], (0, 0));
        if !leggi(0, &mut h) || &h[..4] != b"HDZ1" {
            return false;
        }
        let mut da = 0;
        for t in 0..2 {
            let (at, n) = (u32_at(&h, 4 + t * 10), u32_at(&h, 8 + t * 10) as usize);
            let Some(b) = self.indice.get_mut(da..).and_then(|b| b.get_mut(..n)) else { return false };
            if !leggi(at, b) {
                return false;
            }
            self.tab[t] = (da, n, u16_at(&h, 12 + t * 10) as u16);
            da += n;
        }
        true
    }

    /// Voce d'indice che comincia in `i`: posto, compressi, sciolti, prima parola, la dopo.
    fn voce(&self, i: usize) -> (u32, usize, usize, &[u8], usize) {
        let b = &self.indice[i..];
        let n = b[8] as usize;
        (u32_at(b, 0), u16_at(b, 4), u16_at(b, 6), &b[9..9 + n], i + 9 + n)
    }

    fn blocco(&mut self, leggi: &mut Leggi, i: usize) -> Option<usize> {
        let (at, z, n, _, _) = self.voce(i);
        if self.ora.0 == at && self.ora.1 != 0 {
            return Some(self.ora.1);
        }
        self.ora = (0, 0);
        if z > BLOCCO || n > BLOCCO || !leggi(at, &mut self.zip[..z]) {
            return None;
        }
        let d = self.infl.get_or_insert_with(Default::default);
        d.init();
        let (st, _, fatti) = decompress(d, &self.zip[..z], &mut self.out[..n], 0, TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF);
        if st != TINFLStatus::Done || fatti != n {
            return None;
        }
        self.ora = (at, n);
        Some(n)
    }

    /// Le voci di `t` che cominciano per `q` (piegate), in ordine, finché `f` dice di continuare.
    pub fn cerca(&mut self, leggi: &mut Leggi, t: usize, q: &str, mut f: impl FnMut(&str, &str) -> bool) {
        let mut pb = [0; PAROLA];
        let q = piegata(q, &mut pb);
        let (da, n, quanti) = self.tab[t];
        if q.is_empty() || quanti == 0 {
            return;
        }
        // L'ultimo blocco che comincia prima di `q`: parole uguali piegate possono stare a cavallo.
        let (mut i, mut j) = (da, da);
        while j < da + n {
            let (_, _, _, prima, dopo) = self.voce(j);
            if prima >= q {
                break;
            }
            (i, j) = (j, dopo);
        }
        while i < da + n {
            let Some(len) = self.blocco(leggi, i) else { return };
            let mut k = 0;
            while k + 3 <= len {
                let (a, b) = (self.out[k] as usize, u16_at(&self.out, k + 1));
                let Some(rec) = self.out[..len].get(k + 3..k + 3 + a + b) else { return };
                k += 3 + a + b;
                let (Ok(w), Ok(testo)) = (core::str::from_utf8(&rec[..a]), core::str::from_utf8(&rec[a..])) else { return };
                let mut wb = [0; PAROLA];
                let p = piegata(w, &mut wb);
                if p < q {
                    continue;
                }
                if !p.starts_with(q) || !f(w, testo) {
                    return;
                }
            }
            i = self.voce(i).4;
        }
    }

    /// La voce di `parola` (quella scritta uguale, se no la prima che si piega uguale): parola e testo in `out`.
    pub fn voce_di<'a>(&mut self, leggi: &mut Leggi, t: usize, parola: &str, out: &'a mut [u8]) -> Option<(&'a str, &'a str)> {
        let mut qb = [0; PAROLA];
        let q = piegata(parola, &mut qb);
        let (mut a, mut b) = (0, 0);
        self.cerca(leggi, t, parola, |w, testo| {
            let mut wb = [0; PAROLA];
            if piegata(w, &mut wb) != q {
                return false;
            }
            if a == 0 || w == parola {
                let Some(d) = out.get_mut(..w.len() + testo.len()) else { return false };
                d[..w.len()].copy_from_slice(w.as_bytes());
                d[w.len()..].copy_from_slice(testo.as_bytes());
                (a, b) = (w.len(), testo.len());
            }
            w != parola
        });
        let (w, testo) = out[..a + b].split_at(a);
        (a > 0).then_some((core::str::from_utf8(w).ok()?, core::str::from_utf8(testo).ok()?))
    }

    /// «Forse cercavi»: parole che ci sono, a un errore tipico da `q` (due lettere scambiate, una in
    /// più, una doppia mancata). Chiama `f` al più `max` volte.
    pub fn forse(&mut self, leggi: &mut Leggi, t: usize, q: &str, max: usize, mut f: impl FnMut(&str)) {
        let mut l = ['\0'; 24];
        let mut n = 0;
        for c in q.chars().map(piega) {
            if n == l.len() - 1 {
                return;
            }
            l[n] = c;
            n += 1;
        }
        let mut dati = 0;
        let mut visti = [0u32; 8];
        for mossa in 0..3 {
            for i in 0..n {
                let (mut v, mut m) = (l, n);
                match mossa {
                    0 if i + 1 < n && v[i] != v[i + 1] => v.swap(i, i + 1),
                    1 => {
                        v.copy_within(i..n, i + 1);
                        m += 1;
                    }
                    2 if n > 2 => {
                        v.copy_within(i + 1..n, i);
                        m -= 1;
                    }
                    _ => continue,
                }
                let mut s = [0; 96];
                let mut k = 0;
                for &c in &v[..m] {
                    k += c.encode_utf8(&mut s[k..]).len();
                }
                let Ok(s) = core::str::from_utf8(&s[..k]) else { continue };
                let mut trovata = None;
                let mut pb = [0; PAROLA];
                let p = piegata(s, &mut pb);
                self.cerca(leggi, t, s, |w, _| {
                    let mut wb = [0; PAROLA];
                    if piegata(w, &mut wb) == p {
                        let mut b = [0; PAROLA];
                        if let Some(d) = b.get_mut(..w.len()) {
                            d.copy_from_slice(w.as_bytes());
                            trovata = Some((b, w.len()));
                        }
                    }
                    false
                });
                let Some((b, len)) = trovata else { continue };
                let h = b[..len].iter().fold(1u32, |h, &c| h.wrapping_mul(31).wrapping_add(c as u32));
                if dati < max.min(visti.len()) && !visti[..dati].contains(&h) {
                    visti[dati] = h;
                    dati += 1;
                    f(core::str::from_utf8(&b[..len]).unwrap_or(""));
                }
                if dati >= max.min(visti.len()) {
                    return;
                }
            }
        }
    }
}

impl Default for Diz {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    fn prova(file: &[u8], casa: &str) {
        let mut d = std::boxed::Box::new(Diz::new());
        let mut leggi = |at: u32, out: &mut [u8]| file.get(at as usize..at as usize + out.len()).map(|p| out.copy_from_slice(p)).is_some();
        assert!(d.apri(&mut leggi));
        let mut buf = std::vec![0; BLOCCO];
        let (w, t) = d.voce_di(&mut leggi, IT, "Casa", &mut buf).expect("casa");
        assert!(w == "casa" && t.contains(casa));
        assert!(d.voce_di(&mut leggi, EN, "water", &mut buf).expect("water").1.contains("acqua"));
        let mut v = std::vec::Vec::new();
        d.cerca(&mut leggi, IT, "citta", |w, _| {
            v.push(w.to_string());
            v.len() < 3
        });
        assert_eq!(v[0], "città");
        let mut f = std::vec::Vec::new();
        d.forse(&mut leggi, IT, "csaa", 4, |w| f.push(w.to_string()));
        assert!(f.contains(&"casa".to_string()), "{f:?}");
        assert!(d.voce_di(&mut leggi, IT, "qqqqq", &mut buf).is_none());
    }

    #[test]
    fn piccolo() {
        prova(include_bytes!("../dati/piccolo.hdz"), "house");
    }

    /// Il file grande, se c'è (`HDZ=percorso cargo test --release`).
    #[test]
    fn grande() {
        if let Ok(p) = std::env::var("HDZ") {
            prova(&std::fs::read(p).unwrap(), "abitazione");
        }
    }
}
