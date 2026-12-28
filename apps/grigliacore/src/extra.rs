//! Quel che sta sopra le celle: filtri, celle unite e colori secondo il valore.
use crate::{Book, Value};
use alloc::{collections::{BTreeMap, BTreeSet}, string::{String, ToString}, vec::Vec};

/// Prima riga, prima colonna, ultima riga, ultima colonna.
pub type Area = (u32, u16, u32, u16);

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Filtro {
    /// La prima riga sono i titoli, coi loro menu.
    pub area: Area,
    /// Per colonna, i valori (come si leggono) che restano in vista; una colonna che non c'è li tiene tutti.
    pub tieni: BTreeMap<u16, BTreeSet<String>>,
}

/// Le regole pronte, con lo stesso nome in Excel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Regola {
    Negativi,
    SopraMedia,
    SottoMedia,
    Doppioni,
    Scala,
    Barre,
}

pub const REGOLE: [Regola; 6] = [Regola::Negativi, Regola::SopraMedia, Regola::SottoMedia, Regola::Doppioni, Regola::Scala, Regola::Barre];

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Extra {
    pub filtro: Option<Filtro>,
    /// Righe che il filtro nasconde.
    pub hidden: BTreeSet<u32>,
    pub unite: Vec<Area>,
    pub regole: Vec<(Area, Regola)>,
}

impl Extra {
    pub fn unita(&self, r: u32, c: u16) -> Option<Area> {
        self.unite.iter().copied().find(|a| (a.0..=a.2).contains(&r) && (a.1..=a.3).contains(&c))
    }

    /// Dopo righe (o colonne) inserite o tolte: `mv` dice dove finisce ognuna.
    pub(crate) fn sposta(&mut self, rows: bool, at: u32, mv: impl Fn(u32) -> Option<u32>) {
        let area = |a: Area| -> Option<Area> {
            let (lo, hi) = if rows { (a.0, a.2) } else { (a.1 as u32, a.3 as u32) };
            let (lo, hi) = (mv(lo).unwrap_or(at), mv(hi).or_else(|| at.checked_sub(1))?);
            (hi >= lo).then(|| if rows { (lo, a.1, hi, a.3) } else { (a.0, lo as u16, a.2, hi as u16) })
        };
        self.unite = self.unite.iter().filter_map(|&a| area(a)).filter(|a| a.0 != a.2 || a.1 != a.3).collect();
        self.regole = self.regole.iter().filter_map(|&(a, k)| Some((area(a)?, k))).collect();
        if rows { self.hidden = self.hidden.iter().filter_map(|&r| mv(r)).collect(); }
        if let Some(mut f) = self.filtro.take() {
            if !rows { f.tieni = f.tieni.into_iter().filter_map(|(c, v)| Some((mv(c as u32)? as u16, v))).collect(); }
            match area(f.area) {
                Some(a) => self.filtro = Some(Filtro { area: a, tieni: f.tieni }),
                None => self.hidden.clear(),
            }
        }
    }
}

/// Come colorare una cella: il fondo (0xRRGGBB) e, per le barre, quanta parte è piena (su 1000).
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Tinta {
    pub fondo: Option<u32>,
    pub barra: Option<u16>,
}

/// Una regola coi numeri della sua area già contati.
pub struct Condizione {
    area: Area,
    regola: Regola,
    min: f64,
    max: f64,
    media: f64,
    doppi: BTreeSet<String>,
}

impl Book {
    pub fn set_extra(&mut self, s: usize, e: Extra) {
        if self.sheets[s].extra != e { self.apply(crate::Op::Extra(s, alloc::boxed::Box::new(e))); }
    }

    /// I valori diversi di una colonna del filtro, in ordine (al più 1000).
    pub fn valori(&self, s: usize, col: u16, it: bool) -> Vec<String> {
        let Some(f) = &self.sheets[s].extra.filtro else { return Vec::new() };
        let end = f.area.2.min(self.sheets[s].used().0);
        let mut v: Vec<u32> = (f.area.0 + 1..=end).collect();
        v.sort_by(|&a, &b| crate::eval::compare(&self.value(s, a, col), &self.value(s, b, col)));
        let mut seen = BTreeSet::new();
        v.into_iter().map(|r| self.shown(s, r, col, it)).filter(|t| seen.insert(t.to_string())).take(1000).collect()
    }

    /// Rifà l'elenco delle righe nascoste dal filtro.
    pub fn filtra(&self, s: usize, e: &mut Extra, it: bool) {
        e.hidden.clear();
        let Some(f) = &e.filtro else { return };
        for r in f.area.0 + 1..=f.area.2.min(self.sheets[s].used().0) {
            if f.tieni.iter().any(|(&c, v)| !v.contains(&self.shown(s, r, c, it))) { e.hidden.insert(r); }
        }
    }

    /// Le regole del foglio, pronte da chiedere cella per cella.
    pub fn condizioni(&self, s: usize) -> Vec<Condizione> {
        let used = self.sheets[s].used();
        self.sheets[s].extra.regole.iter().map(|&(area, regola)| {
            let (mut min, mut max, mut sum, mut n) = (f64::MAX, f64::MIN, 0.0, 0);
            let (mut visti, mut doppi) = (BTreeSet::new(), BTreeSet::new());
            for (&(r, c), cell) in self.sheets[s].cells.range((area.0, 0)..=(area.2.min(used.0), crate::MAXC - 1)) {
                if !(area.1..=area.3).contains(&c) || cell.input.is_empty() { continue; }
                let v = self.value(s, r, c);
                if let Value::Num(x) = v { (min, max, sum, n) = (min.min(x), max.max(x), sum + x, n + 1); }
                if regola == Regola::Doppioni {
                    let t = self.shown(s, r, c, false).to_lowercase();
                    if !visti.insert(t.clone()) { doppi.insert(t); }
                }
            }
            Condizione { area, regola, min, max, media: sum / n.max(1) as f64, doppi }
        }).collect()
    }

    pub fn tinta(&self, s: usize, r: u32, c: u16, regole: &[Condizione]) -> Tinta {
        let mut t = Tinta::default();
        for q in regole.iter().filter(|q| (q.area.0..=q.area.2).contains(&r) && (q.area.1..=q.area.3).contains(&c) && !self.input(s, r, c).is_empty()) {
            if q.regola == Regola::Doppioni {
                if q.doppi.contains(&self.shown(s, r, c, false).to_lowercase()) { t.fondo = Some(0xFFC7CE); }
                continue;
            }
            let Value::Num(x) = self.value(s, r, c) else { continue };
            let parte = if q.max > q.min { (x - q.min) / (q.max - q.min) } else { 0.5 };
            match q.regola {
                Regola::Negativi if x < 0.0 => t.fondo = Some(0xFFC7CE),
                Regola::SopraMedia if x > q.media => t.fondo = Some(0xC6EFCE),
                Regola::SottoMedia if x < q.media => t.fondo = Some(0xFFEB9C),
                Regola::Scala => {
                    // Rosso, giallo, verde come Excel.
                    let (a, b, k) = if parte < 0.5 { (0xF8696B, 0xFFEB84, parte * 2.0) } else { (0xFFEB84, 0x63BE7B, parte * 2.0 - 1.0) };
                    let mix = |sh: u32| { let (p, q) = ((a >> sh & 255) as f64, (b >> sh & 255) as f64); ((p + (q - p) * k) as u32) << sh };
                    t.fondo = Some(mix(16) | mix(8) | mix(0));
                }
                Regola::Barre => t.barra = Some((((x - q.min.min(0.0)) / (q.max - q.min.min(0.0)).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0) * 1000.0) as u16),
                _ => {}
            }
        }
        t
    }
}
