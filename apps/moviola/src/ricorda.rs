//! Come si è lasciato il banco: una riga di numeri, che il guscio tiene per ogni persona e per ogni film. Nel film non c'è.
use crate::{
    banco::{Lungo, Nodo, Quale},
    consegna::CONSEGNE,
    linea::VEDUTE,
    Moviola,
};
use alloc::{format, string::String, vec, vec::Vec};
use haiku_moviola::film::Id;

const TESSERE: [Quale; 6] = [Quale::Materiale, Quale::Visore, Quale::Aspetto, Quale::Verbi, Quale::Tempo, Quale::Misure];

/// L'albero delle tessere: 0 e quale; o 1 (affiancate) o 2 (una sull'altra), quante, e di ognuna quanto è lunga e il suo albero.
fn scrivi(n: &Nodo, o: &mut Vec<i64>) {
    let (come, v) = match n {
        Nodo::Foglio(q) => return o.extend([0, TESSERE.iter().position(|x| x == q).unwrap_or(0) as i64]),
        Nodo::Riga(v) => (1, v),
        Nodo::Pila(v) => (2, v),
    };
    o.extend([come, v.len() as i64]);
    for (l, n) in v {
        // I punti col meno, le parti in decimillesimi.
        o.push(match l { Lungo::Punti(p) => -*p as i64, Lungo::Parte(k) => (k * 10_000.0) as i64 });
        scrivi(n, o);
    }
}
fn leggi(n: &mut dyn Iterator<Item = i64>, fondo: u8) -> Option<Nodo> {
    let (come, k) = (n.next()?, n.next()?);
    if come == 0 {
        return Some(Nodo::Foglio(*TESSERE.get(k as usize)?));
    }
    if fondo == 0 || !(1..=8).contains(&k) {
        return None;
    }
    let mut v = vec![];
    for _ in 0..k {
        let l = n.next().filter(|l| *l != 0 && l.abs() < 1_000_000)?;
        v.push((if l < 0 { Lungo::Punti(-l as i32) } else { Lungo::Parte(l as f32 / 10_000.0) }, leggi(n, fondo - 1)?));
    }
    Some(if come == 1 { Nodo::Riga(v) } else { Nodo::Pila(v) })
}
fn tessere(n: &Nodo) -> Vec<u8> {
    let mut v = match n {
        Nodo::Foglio(q) => vec![*q as u8],
        Nodo::Riga(v) | Nodo::Pila(v) => v.iter().flat_map(|x| tessere(&x.1)).collect(),
    };
    v.sort();
    v
}

impl Moviola {
    pub fn vista(&self) -> String {
        let (v, no) = (&self.v, |t: Option<i64>| t.unwrap_or(-1));
        let si = [v.spinge, v.unito, v.aggancio, v.scheda_tempo].iter().rev().fold(0, |n, b| n * 2 + *b as i64);
        let [a, b, c] = v.veduta.map(|x| x as i64);
        let mut n = vec![1, v.modo as i64, v.t, si, v.arrivo, no(v.entrata), no(v.uscita), v.ripresa.unwrap_or(0) as i64, a, b, c, v.da];
        n.extend([(v.scala * 1000.0) as i64, v.giu as i64, v.scheda_m as i64, v.scheda_a as i64, v.chiusi as i64]);
        self.banchi.iter().for_each(|b| scrivi(b, &mut n));
        v.segni.iter().for_each(|(id, s)| n.extend([*id as i64, no(s.0), no(s.1)]));
        // Un numero negativo non è una ripresa: sono la pagina e le consegne.
        n.extend([-1, v.pagina as i64 * 16 + v.consegna as i64, v.escono as i64, -2, v.misure.iter().rev().fold(0, |n, m| n * 8 + *m as i64), 0]);
        n.iter().map(|x| format!("{x} ")).collect()
    }
    /// Rimette il banco com'era in `s`, scritta da [`Moviola::vista`]. Ciò che non torna più resta com'è.
    pub fn riprendi(&mut self, s: &str) {
        let n: Vec<i64> = s.split_whitespace().map_while(|x| x.parse().ok()).collect();
        let [1, modo, t, si, arrivo, entrata, uscita, ripresa, a, b, c, da, scala, giu, scheda_m, scheda_a, chiusi, resto @ ..] = &n[..] else { return };
        let (v, forse) = (&mut self.v, |x: &i64| (*x >= 0).then_some(*x));
        (v.modo, v.t, v.arrivo, v.ripresa) = (*modo.clamp(&0, &2) as usize, *t, *arrivo.clamp(&0, &5), Some(*ripresa as Id));
        [v.spinge, v.unito, v.aggancio, v.scheda_tempo] = [1, 2, 4, 8].map(|k| si & k != 0);
        (v.entrata, v.uscita, v.da, v.scala) = (forse(entrata), forse(uscita), *da.max(&0), (*scala as f64 / 1000.0).clamp(0.01, 2000.0));
        v.veduta = [a, b, c].map(|x| (*x).clamp(0, VEDUTE.len() as i64 - 1) as usize);
        (v.giu, v.scheda_m, v.scheda_a, v.chiusi) = (*giu.max(&0) as i32, *scheda_m.clamp(&0, &3) as u8, *scheda_a as u8, *chiusi as u32);
        let mut n = resto.iter().copied();
        for b in &mut self.banchi {
            let Some(x) = leggi(&mut n, 6) else { break };
            if tessere(&x) == tessere(b) {
                *b = x;
            }
        }
        while let (Some(id), Some(a), Some(b)) = (n.next(), n.next(), n.next()) {
            match id {
                -1 => (self.v.pagina, self.v.consegna, self.v.escono) = ((a / 16).clamp(0, 1) as u8, (a & 15).min(CONSEGNE.len() as i64 - 1) as usize, b as u32 & ((1 << CONSEGNE.len()) - 1)),
                -2 => self.v.misure = core::array::from_fn(|i| (a >> (3 * i) & 7) as usize),
                _ => drop(self.v.segni.insert(id as Id, (forse(&a), forse(&b)))),
            }
        }
        self.dopo_un_gesto();
        self.ricalcola();
    }
}
