//! Gli elenchi della bibbia («Elenchi e menu»), un pezzo solo per ogni app: i rami dell'albero, i gruppi che si
//! piegano, le colonne della tabella col loro totale.
use crate::geom::*;
use crate::icons::{draw_sym, Icons, Sym};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use alloc::vec::Vec;

/// Rientro di un livello dell'albero.
pub const RAMO: i32 = 16;
/// Aria fra il bordo di una colonna e le sue parole.
const ARIA: i32 = 8;
/// Tirando il bordo una colonna non diventa più stretta di così.
const MINIMA: i32 = 56;

/// Una riga d'albero profonda `dep`: un filo per ogni livello sopra di lei (non sulla riga scelta) e, se ha
/// qualcosa dentro, la freccia. Ritorna dove si tocca la freccia e la x del contenuto.
pub fn ramo(p: &mut Painter, ic: &mut Icons, r: Rect, dep: i32, aperto: Option<bool>, sel: bool, c: Color, th: &Theme) -> (Rect, i32) {
    for l in 0..if sel { 0 } else { dep } {
        p.fill(Rect::new(r.x + 12 + l * RAMO, r.y, 1, r.h), th.sep);
    }
    let f = Rect::new(r.x + dep * RAMO, r.y, 24, r.h);
    if let Some(a) = aperto {
        let su = p.tocco(f) > 0;
        draw_sym(p, ic, if a { Sym::ChevronDown } else { Sym::Chevron }, f.centered(10, 10), if su && !sel { th.text } else { c });
    }
    (f, f.r())
}

/// Titolo di un gruppo: la freccia che lo piega, il nome, quanti sono. Si preme tutto.
pub fn gruppo(p: &mut Painter, ic: &mut Icons, r: Rect, nome: &str, n: usize, aperto: bool, th: &Theme) {
    if p.tocco(r) > 0 {
        p.rrect(r, r.h / 2, th.hover);
    }
    let y = r.cy() - th.fs * 5 / 8;
    draw_sym(p, ic, if aperto { Sym::ChevronDown } else { Sym::Chevron }, Rect::new(r.x + 7, r.cy() - 5, 10, 10), th.text2);
    let w = p.text_fit(r.x + 24, y, th.fs, nome, th.text, r.w - 60, Weight::Bold);
    p.text(r.x + 30 + w, r.cy() - th.fs_small * 5 / 8, th.fs_small, &alloc::format!("{n}"), th.text3);
}

/// Che cosa si è premuto nei titoli della tabella.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Testa {
    /// Il titolo della colonna: si ordina per lei.
    Ordina(usize),
    /// Il bordo fra due colonne: da qui si tira (`tira`), due clic rimettono le misure di partenza.
    Bordo,
}

/// Le colonne di una tabella: parti della larghezza, che la persona cambia tirando il bordo di un titolo.
/// Dove non ci stanno, spariscono dall'ultima; la prima e la seconda restano.
pub struct Colonne {
    base: &'static [i32],
    parti: Vec<i32>,
    /// Una colonna che di partenza sarebbe più stretta di così non si mostra.
    comoda: i32,
    /// I titoli come sono disegnati: la riga e la larghezza d'aiuto dei bordi. Due se la vista è divisa.
    teste: Vec<(Rect, i32)>,
    /// Il bordo che si tira: colonna alla sua destra, x di partenza, larghezza della tabella, parti di partenza.
    presa: Option<(usize, i32, i32, Vec<i32>)>,
}

impl Colonne {
    /// `base`: le parti di partenza, in millesimi della larghezza.
    pub fn new(base: &'static [i32]) -> Colonne {
        Colonne { base, parti: base.iter().map(|b| b * 16).collect(), comoda: MINIMA, teste: Vec::new(), presa: None }
    }

    /// Le celle di una riga larga come `r`; vuote quelle che non ci stanno.
    pub fn celle(&self, r: Rect) -> Vec<Rect> {
        let mut n = self.parti.len();
        let tot = |v: &[i32], n: usize| v[..n].iter().sum::<i32>().max(1);
        while n > 2 && (1..n).any(|k| r.w * self.base[k] / tot(self.base, n) < self.comoda) {
            n -= 1;
        }
        let (t, mut s, mut x) = (tot(&self.parti, n), 0, r.x);
        (0..self.parti.len())
            .map(|k| {
                s += self.parti[k];
                let b = if k < n { r.x + (r.w as i64 * s as i64 / t as i64) as i32 } else { x };
                let c = Rect::new(x, r.y, b - x, r.h);
                x = b;
                c
            })
            .collect()
    }

    /// Da chiamare prima di disegnare: i titoli di prima non valgono più.
    pub fn via(&mut self) {
        self.teste.clear();
    }

    /// I titoli in `r`: parola e, vero, colonna di numeri (a destra); `ordine` è la colonna che ordina e se va
    /// all'indietro. Ritorna le celle, per le righe sotto.
    pub fn testa(&mut self, p: &mut Painter, ic: &mut Icons, r: Rect, nomi: &[(&str, bool)], ordine: Option<(usize, bool)>, th: &Theme) -> Vec<Rect> {
        self.comoda = th.fs_small * 7;
        let (celle, fs, lato) = (self.celle(r), th.fs_small, if th.row_h >= 44 { 12 } else { 5 });
        for (k, (c, &(nome, destra))) in celle.iter().zip(nomi).enumerate().filter(|x| x.1 .0.w > 0) {
            let freccia = ordine.filter(|o| o.0 == k).map(|o| if o.1 { Sym::Down } else { Sym::Up });
            let (ink, peso) = if freccia.is_some() { (th.text, Weight::Bold) } else if ordine.is_some() && p.tocco(*c) > 0 { (th.text, Weight::Regular) } else { (th.text2, Weight::Regular) };
            let (nome, posto) = (crate::lang::tr(nome), c.w - 2 * ARIA - if freccia.is_some() { 14 } else { 0 });
            let w = p.text_w_ex(fs, nome, Face::Ui, peso).min(posto);
            let x = if destra { c.r() - ARIA - w } else { c.x + ARIA };
            p.text_fit(x, c.cy() - fs * 5 / 8, fs, nome, ink, posto, peso);
            if let Some(s) = freccia {
                draw_sym(p, ic, s, Rect::new(if destra { x - 14 } else { x + w + 4 }, c.cy() - 5, 10, 10), th.text2);
            }
            if k > 0 {
                let tira = self.presa.as_ref().is_some_and(|s| s.0 == k);
                let caldo = tira || self.presa.is_none() && p.tocco(Rect::new(c.x - lato, c.y, 2 * lato, c.h)) > 0;
                p.fill(Rect::new(c.x - caldo as i32, c.y + 5, 1 + caldo as i32, c.h - 10), if caldo { th.accent } else { th.sep });
            }
        }
        p.fill(Rect::new(r.x, r.b() - 1, r.w, 1), th.sep);
        self.teste.push((r, lato));
        celle
    }

    /// Un dato nella sua cella.
    pub fn dato(p: &mut Painter, c: Rect, fs: i32, t: &str, ink: Color, destra: bool) {
        let posto = c.w - 2 * ARIA;
        if posto > 0 {
            let x = if destra { c.r() - ARIA - p.text_w(fs, t).min(posto) } else { c.x + ARIA };
            p.text_fit(x, c.cy() - fs * 5 / 8, fs, t, ink, posto, Weight::Regular);
        }
    }

    /// L'ultima riga, il totale: resta in fondo mentre l'elenco scorre. `voci`: colonna, parole, numero.
    pub fn totale(&self, p: &mut Painter, r: Rect, voci: &[(usize, &str, bool)], th: &Theme) {
        p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        let mut c = self.celle(r);
        // Il conto può prendersi anche le colonne vuote dopo la sua.
        for &(k, t, destra) in voci {
            if !destra {
                let fine = voci.iter().map(|v| v.0).filter(|&j| j > k).min().unwrap_or(c.len());
                c[k].w = c[fine - 1].r() - c[k].x;
            }
            Colonne::dato(p, c[k], th.fs_small, t, th.text2, destra);
        }
    }

    fn sotto(&self, x: i32, y: i32) -> Option<(Rect, Testa, usize)> {
        let &(r, lato) = self.teste.iter().find(|t| t.0.contains(x, y))?;
        let c = self.celle(r);
        if let Some(k) = (1..c.len()).find(|&k| c[k].w > 0 && (x - c[k].x).abs() <= lato) {
            return Some((r, Testa::Bordo, k));
        }
        c.iter().position(|c| c.contains(x, y)).map(|k| (r, Testa::Ordina(k), k))
    }

    /// Un clic sui titoli.
    pub fn premi(&mut self, x: i32, y: i32, clicks: u8) -> Option<Testa> {
        let (r, t, k) = self.sotto(x, y)?;
        if t == Testa::Bordo {
            if clicks >= 2 {
                *self = Colonne { comoda: self.comoda, teste: core::mem::take(&mut self.teste), ..Colonne::new(self.base) };
            } else {
                self.presa = Some((k, x, r.w, self.parti.clone()));
            }
        }
        Some(t)
    }

    /// Il bordo preso segue il puntatore: quello che perde una colonna lo prende l'altra.
    pub fn tira(&mut self, x: i32) -> bool {
        let Some((k, da, w, p0)) = &self.presa else { return false };
        // Parti per punto, contando solo le colonne in vista.
        let n = self.celle(Rect::new(0, 0, *w, 1)).iter().filter(|c| c.w > 0).count();
        let tot: i32 = p0[..n].iter().sum();
        let min = MINIMA * tot / w.max(&1);
        let (a, b) = (p0[k - 1], p0[*k]);
        let d = ((x - da) * tot / w.max(&1)).clamp((min - a).min(0), (b - min).max(0));
        (self.parti[k - 1], self.parti[*k]) = (a + d, b - d);
        true
    }

    pub fn lascia(&mut self) {
        self.presa = None;
    }

    /// Il puntatore è su un bordo, o lo sta tirando.
    pub fn sul_bordo(&self, x: i32, y: i32) -> bool {
        self.presa.is_some() || matches!(self.sotto(x, y), Some((_, Testa::Bordo, _)))
    }

    /// Dove comincia la colonna `k` nei primi titoli disegnati, per le prove.
    pub fn bordo(&self, k: usize) -> Option<(i32, i32)> {
        self.teste.first().map(|t| (self.celle(t.0)[k].x, t.0.cy()))
    }
}
