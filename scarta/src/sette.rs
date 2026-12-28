//! Gli archivi `.7z` (formato pubblico di 7-Zip): copiati, LZMA, LZMA2, e il filtro BCJ2 dei programmi.
use crate::{lzma, ROTTO, TROPPO, Esito};
use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

pub const FIRMA: &[u8] = b"7z\xBC\xAF\x27\x1C";
const TIPO: &str = "È un archivio .7z di un tipo che HaikuOS non apre ancora.";
/// Più di tanti, un archivio vero non ne ha.
const TANTI: usize = 1 << 20;

/// L'indice, letto un pezzo per volta.
struct Testa<'a>(&'a [u8]);
impl<'a> Testa<'a> {
    fn byte(&mut self) -> Option<u8> {
        self.pezzo(1).map(|b| b[0])
    }
    fn pezzo(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    /// I primi bit a uno dicono quanti byte seguono.
    fn num(&mut self) -> Option<usize> {
        let c = self.byte()?;
        let n = c.leading_ones() as usize;
        let v = self.pezzo(n)?.iter().rev().fold(0, |v, &b| v << 8 | b as u64);
        let alto = if n < 7 { (c as u64 & (0x7F >> n)) << (8 * n) } else { 0 };
        (v | alto).try_into().ok()
    }
    fn conta(&mut self) -> Option<usize> {
        self.num().filter(|&n| n <= TANTI)
    }
    fn numeri(&mut self, n: usize) -> Option<Vec<usize>> {
        (0..n).map(|_| self.num()).collect()
    }
    fn bit(&mut self, n: usize) -> Option<Vec<bool>> {
        let b = self.pezzo(n.div_ceil(8))?;
        Some((0..n).map(|i| b[i / 8] & 0x80 >> (i % 8) != 0).collect())
    }
    /// Le somme di controllo di `n` cose non servono: chi ce l'ha.
    fn somme(&mut self, n: usize) -> Option<Vec<bool>> {
        let c = if self.byte()? == 0 { self.bit(n)? } else { alloc::vec![true; n] };
        self.pezzo(4 * c.iter().filter(|b| **b).count()).map(|_| c)
    }
}

/// Un giro di filtri: chi sono (numero, proprietà, entrate), quali entrate prendono da quale filtro, quali da fuori.
#[derive(Default)]
struct Giro<'a> {
    filtri: Vec<(&'a [u8], &'a [u8], usize)>,
    legami: Vec<(usize, usize)>,
    fuori: Vec<usize>,
    /// Quanto esce da ogni filtro.
    lungo: Vec<usize>,
    /// La somma di controllo è già stata detta.
    somma: bool,
    /// Il primo dei suoi pezzi, e le misure dei file che ne escono.
    da: usize,
    file: Vec<usize>,
}
impl Giro<'_> {
    /// L'uscita è quella che non va in nessun altro filtro.
    fn ultimo(&self) -> Option<usize> {
        (0..self.filtri.len()).find(|i| !self.legami.iter().any(|l| l.1 == *i))
    }
    fn copia(&self) -> bool {
        self.filtri.len() == 1 && self.filtri[0].0 == [0]
    }
    /// Quello che esce dal filtro `i`, con `posto` per chi lo riceve. `giu`: quanti filtri si possono ancora attraversare.
    fn esce<'b>(&self, i: usize, pezzi: &[&'b [u8]], max: usize, giu: usize, posto: usize) -> Esito<Cow<'b, [u8]>> {
        let (&(id, prop, n), &lungo) = (self.filtri.get(i).ok_or(ROTTO)?, self.lungo.get(i).ok_or(ROTTO)?);
        if lungo > max { return Err(TROPPO); }
        let prima: usize = self.filtri[..i].iter().map(|f| f.2).sum();
        let mut e = Vec::new();
        for k in prima..prima + n {
            e.push(match self.legami.iter().find(|l| l.0 == k) {
                Some(l) if giu > 0 => self.esce(l.1, pezzi, max, giu - 1, if k == prima { lungo } else { 0 })?,
                _ => Cow::Borrowed(*self.fuori.iter().position(|&f| f == k).and_then(|p| pezzi.get(self.da + p)).ok_or(ROTTO)?),
            });
        }
        if let ([3, 3, 1, 0x1B], [a, b, c, d]) = (id, &mut e[..]) {
            return bcj2(core::mem::take(a).into_owned(), b, c, d, lungo).map(Cow::Owned).ok_or(ROTTO);
        }
        let o = match (id, &e[..]) {
            ([0], [Cow::Borrowed(a)]) => return a.get(..lungo).map(Cow::Borrowed).ok_or(ROTTO),
            ([3, 1, 1], [a]) => lzma::esatti(*prop.first().ok_or(ROTTO)?, a, lungo, posto),
            ([0x21], [a]) => lzma::apri2(a, max),
            _ => return Err(TIPO),
        };
        o.filter(|o| o.len() == lungo).map(Cow::Owned).ok_or(ROTTO)
    }
}

/// Dove stanno i pezzi, e come se ne esce.
fn giri<'a>(t: &mut Testa<'a>) -> Option<(Vec<(usize, usize)>, Vec<Giro<'a>>)> {
    let (mut pezzi, mut g) = (Vec::new(), Vec::<Giro>::new());
    loop {
        match t.byte()? {
            0 => break,
            6 => {
                let (mut at, n) = (t.num()?.checked_add(32)?, t.conta()?);
                loop {
                    match t.byte()? {
                        0 => break,
                        9 => for l in t.numeri(n)? {
                            pezzi.push((at, l));
                            at = at.checked_add(l)?;
                        },
                        10 => _ = t.somme(n)?,
                        _ => return None,
                    }
                }
            }
            7 => loop {
                match t.byte()? {
                    0 => break,
                    11 => {
                        let n = t.conta()?;
                        if t.byte()? != 0 { return None; }
                        let mut da = 0;
                        for _ in 0..n {
                            let mut x = Giro { da, ..Giro::default() };
                            let mut entrate = 0;
                            for _ in 0..t.num().filter(|n| (1..=8).contains(n))? {
                                let c = t.byte()?;
                                let id = t.pezzo(c as usize & 15)?;
                                let (e, u) = if c & 0x10 != 0 { (t.num()?, t.num()?) } else { (1, 1) };
                                if e > 8 || u != 1 { return None; }
                                let p = if c & 0x20 != 0 { t.num()? } else { 0 };
                                x.filtri.push((id, t.pezzo(p)?, e));
                                entrate += e;
                            }
                            x.legami = (1..x.filtri.len()).map(|_| Some((t.num()?, t.num()?))).collect::<Option<_>>()?;
                            x.fuori = match entrate.checked_sub(x.legami.len())? {
                                1 => (0..entrate).filter(|e| !x.legami.iter().any(|l| l.0 == *e)).collect(),
                                n => t.numeri(n)?,
                            };
                            da += x.fuori.len();
                            g.push(x);
                        }
                    }
                    12 => for x in &mut g { x.lungo = t.numeri(x.filtri.len())?; },
                    10 => t.somme(g.len())?.into_iter().zip(&mut g).for_each(|(s, x)| x.somma = s),
                    _ => return None,
                }
            },
            8 => {
                let mut n = alloc::vec![1; g.len()];
                loop {
                    match t.byte()? {
                        13 => for n in &mut n { *n = t.conta()?; },
                        9 => for (x, &n) in g.iter_mut().zip(&n).filter(|x| *x.1 > 0) { x.file = t.numeri(n - 1)?; },
                        10 => _ = t.somme(g.iter().zip(&n).map(|(x, &n)| if n == 1 && x.somma { 0 } else { n }).sum())?,
                        0 => break,
                        _ => return None,
                    }
                }
                // L'ultimo file prende quello che resta.
                for (x, &n) in g.iter_mut().zip(&n) {
                    if n == 0 { continue; }
                    let resta = x.lungo.get(x.ultimo()?)?.checked_sub(x.file.iter().try_fold(0usize, |a, &b| a.checked_add(b))?)?;
                    x.file.push(resta);
                }
                return (t.byte()? == 0).then_some((pezzi, g));
            }
            _ => return None,
        }
    }
    for x in &mut g { x.file = Vec::from([*x.lungo.get(x.ultimo()?)?]); }
    Some((pezzi, g))
}

/// I file, coi percorsi scritti dentro. Un archivio che è già in memoria, e che ha solo copie, si taglia senza farne un'altra.
pub fn apri(b: Cow<[u8]>, max: usize) -> Esito<Vec<(String, Vec<u8>)>> {
    let n = |at: usize| b.get(at..at + 8).and_then(|x| usize::try_from(u64::from_le_bytes(x.try_into().ok()?)).ok());
    let testa = n(12).and_then(|d| b.get(d.checked_add(32)?..)?.get(..n(20)?)).ok_or(ROTTO)?;
    let mut testa = Cow::Borrowed(testa);
    // L'indice può essere chiuso anche lui.
    for _ in 0..4 {
        if testa.first() != Some(&23) { break; }
        let (p, g) = giri(&mut Testa(&testa[1..])).ok_or(ROTTO)?;
        testa = Cow::Owned(uno(&b, &p, g.first().ok_or(ROTTO)?, max.min(64 << 20))?.into_owned());
    }
    let mut t = Testa(&testa);
    let (mut p, mut g, mut nomi, mut vuoti) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    if t.byte() != Some(1) { return Err(ROTTO); }
    loop {
        match t.byte().ok_or(ROTTO)? {
            0 => break,
            4 => (p, g) = giri(&mut t).ok_or(ROTTO)?,
            5 => (nomi, vuoti) = elenco(&mut t).ok_or(ROTTO)?,
            _ => return Err(TIPO),
        }
    }
    let mut nomi = nomi.into_iter().enumerate().filter(|(i, _)| vuoti.get(*i) != Some(&true)).map(|x| x.1);
    let mut nome = || nomi.next().ok_or(ROTTO);
    if g.iter().map(|g| g.file.iter().fold(0usize, |a, &b| a.saturating_add(b))).fold(0usize, usize::saturating_add) > max { return Err(TROPPO); }
    let mut o = Vec::new();
    if g.iter().all(|g| g.copia()) {
        let mut posti = Vec::new();
        for g in &g {
            let mut at = p.get(g.da).ok_or(ROTTO)?.0;
            for &l in &g.file {
                posti.push((at, l, nome()?));
                at = at.checked_add(l).filter(|&e| e <= b.len()).ok_or(ROTTO)?;
            }
        }
        taglia(b, posti, &mut o);
        return Ok(o);
    }
    for g in &g {
        let v = uno(&b, &p, g, max)?;
        let mut at = 0;
        let posti = g.file.iter().map(|&l| { at += l; Ok((at - l, l, nome()?)) }).collect::<Esito<Vec<_>>>()?;
        if at > v.len() { return Err(ROTTO); }
        taglia(v, posti, &mut o);
    }
    Ok(o)
}

fn uno<'b>(b: &'b [u8], pezzi: &[(usize, usize)], g: &Giro, max: usize) -> Esito<Cow<'b, [u8]>> {
    let p = pezzi.iter().map(|&(at, l)| b.get(at..at.checked_add(l)?)).collect::<Option<Vec<_>>>().ok_or(ROTTO)?;
    g.esce(g.ultimo().ok_or(ROTTO)?, &p, max, g.filtri.len(), 0)
}

/// Dal fondo, così quello che è già uscito non occupa più posto.
fn taglia(b: Cow<[u8]>, mut posti: Vec<(usize, usize, String)>, o: &mut Vec<(String, Vec<u8>)>) {
    posti.sort();
    match b {
        Cow::Borrowed(b) => o.extend(posti.into_iter().map(|(at, l, n)| (n, b[at..at + l].to_vec()))),
        Cow::Owned(mut b) => while let Some((at, l, n)) = posti.pop() {
            b.truncate(at + l);
            let f = if at == 0 { core::mem::take(&mut b) } else { b.split_off(at) };
            b.shrink_to_fit();
            o.push((n, f));
        },
    }
}

/// I nomi, e quali non hanno niente dentro (cartelle e file vuoti).
fn elenco(t: &mut Testa) -> Option<(Vec<String>, Vec<bool>)> {
    let (n, mut nomi, mut vuoti) = (t.conta()?, Vec::new(), Vec::new());
    loop {
        let c = t.byte()?;
        if c == 0 { return Some((nomi, vuoti)); }
        let l = t.num()?;
        let mut d = Testa(t.pezzo(l)?);
        match c {
            14 => vuoti = d.bit(n)?,
            17 => {
                if d.byte()? != 0 { return None; }
                let u: Vec<u16> = d.0.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                nomi = u.split(|&c| c == 0).take(n).map(|n| String::from_utf16_lossy(n).replace('\\', "/")).collect();
            }
            _ => {}
        }
    }
}

/// Nei programmi i salti sono scritti come posti fissi, in due file a parte: qui tornano distanze, al loro posto.
/// `r`: per ogni salto, se era stato spostato. Si riscrive al suo posto: quello da leggere sta in fondo, e resta sempre più avanti.
pub fn bcj2(mut b: Vec<u8>, chiama: &[u8], salta: &[u8], r: &[u8], lungo: usize) -> Option<Vec<u8>> {
    let (mut r, mut p) = (lzma::Range::new(r)?, [lzma::P; 258]);
    let (mut chiama, mut salta) = (Testa(chiama), Testa(salta));
    let n = b.len();
    let (mut o, mut i, mut prima) = (0, lungo.checked_sub(n)?, 0u8);
    b.try_reserve_exact(i).ok()?;
    b.resize(lungo, 0);
    b.copy_within(..n, i);
    while o < lungo {
        let x = *b.get(i)?;
        b[o] = x;
        (o, i) = (o + 1, i + 1);
        if x & 0xFE != 0xE8 && !(prima == 0x0F && x & 0xF0 == 0x80) {
            prima = x;
            continue;
        }
        if o == lungo { break; }
        let k = match x { 0xE8 => prima as usize, 0xE9 => 256, _ => 257 };
        prima = x;
        if r.bit(&mut p[k])? == 1 {
            let d = u32::from_be_bytes(if x == 0xE8 { &mut chiama } else { &mut salta }.pezzo(4)?.try_into().ok()?);
            let d = d.wrapping_sub(o as u32 + 4).to_le_bytes();
            let n = d.len().min(lungo - o);
            if o + n > i { return None; }
            b[o..o + n].copy_from_slice(&d[..n]);
            o += n;
            prima = d[3];
        }
    }
    Some(b)
}
