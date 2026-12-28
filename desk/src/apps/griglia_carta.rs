//! Il foglio sulla carta (Ctrl+P): pagine A4, colonne a gruppi che ci stanno, righe nascoste saltate, grafici
//! con l'angolo nella pagina. Il primo foglio del file, come lo si vede.
use crate::geom::{rgb, Rect};
use crate::grafico;
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use alloc::vec::Vec;
use haiku_griglia::{numfmt, Align, Book, Value};

const MARGINE: i32 = 36;
const RIGA: i32 = 16;
const CORPO: i32 = 9;
/// Una colonna normale, in punti.
const LARGA: i32 = 62;

/// Il carattere di una cella, se è fra quelli installati.
pub(crate) fn faccia(p: &Painter, book: &Book, st: haiku_griglia::Style) -> Face {
    let scelto = book.font_name(st.font).and_then(|n| p.fonts.as_ref()?.famiglie().iter().position(|f| f.nome == n));
    scelto.map_or(Face::Ui, |i| Face::File(i as u8))
}

pub struct Carta {
    book: Book,
    /// Per pagina: le colonne (numero, x, larghezza) e le righe.
    pagine: Vec<(Vec<(u16, i32, i32)>, Vec<u32>)>,
}

impl Carta {
    pub fn new(name: &str, data: &[u8]) -> Option<Self> {
        let book = haiku_griglia::file::read(name, data).ok()?;
        let sheet = &book.sheets[0];
        let (mut r1, mut c1) = sheet.used();
        for g in &sheet.grafici {
            (r1, c1) = (r1.max(g.pos.0 + g.misura.1 as u32 / 23), c1.max(g.pos.1 + g.misura.0 / 78));
        }
        let (mut gruppi, mut x): (Vec<Vec<(u16, i32, i32)>>, i32) = (alloc::vec![Vec::new()], MARGINE);
        for c in 0..=c1.min(255) {
            let w = (sheet.widths.get(&c).map_or(LARGA, |&w| (w as i32 * LARGA / 2890).max(8))).min(595 - 2 * MARGINE);
            if x + w > 595 - MARGINE {
                gruppi.push(Vec::new());
                x = MARGINE;
            }
            gruppi.last_mut()?.push((c, x, w));
            x += w;
        }
        let righe: Vec<u32> = (0..=r1.min(5000)).filter(|r| !sheet.extra.hidden.contains(r)).collect();
        let per = ((842 - 2 * MARGINE) / RIGA) as usize;
        let pagine = righe.chunks(per).flat_map(|r| gruppi.iter().map(move |g| (g.clone(), r.to_vec()))).take(40).collect();
        Some(Carta { book, pagine })
    }

    pub fn pagine(&self) -> usize {
        self.pagine.len().max(1)
    }

    pub fn stampa(&self, p: &mut Painter, th: &Theme, k: usize) {
        let Some((cols, rows)) = self.pagine.get(k) else { return };
        let (b, ink, filo) = (&self.book, rgb(0), rgb(0xBBBBBB));
        let regole = b.condizioni(0);
        for (i, &r) in rows.iter().enumerate() {
            let y = MARGINE + i as i32 * RIGA;
            for &(c, x, w) in cols {
                let unita = b.sheets[0].extra.unita(r, c);
                if unita.is_some_and(|a| (a.0, a.1) != (r, c)) { continue; }
                let w = unita.map_or(w, |a| cols.iter().filter(|k| (a.1..=a.3).contains(&k.0)).map(|k| k.2).sum());
                let h = unita.map_or(RIGA, |a| rows.iter().filter(|r| (a.0..=a.2).contains(r)).count() as i32 * RIGA);
                let st = b.style(0, r, c);
                let tinta = b.tinta(0, r, c, &regole);
                let q = Rect::new(x, y, w, h);
                if let Some(f) = tinta.fondo.or((st.fill != 0).then_some(st.fill & 0xFF_FFFF)) { p.fill(q, rgb(f)); }
                if let Some(n) = tinta.barra { p.fill(Rect::new(x + 2, y + 2, (w - 4) * n as i32 / 1000, h - 4), rgb(0xA9C4E8)); }
                if st.border || unita.is_some() { p.stroke(Rect::new(x - 1, y - 1, w + 1, h + 1), 0, 1, filo); }
                let s = b.shown(0, r, c, true);
                if s.is_empty() { continue; }
                let wt = if st.bold { Weight::Bold } else { Weight::Regular };
                let destra = st.align == Align::Right || st.align == Align::Auto && matches!(b.value(0, r, c), Value::Num(_));
                let face = faccia(p, b, st);
                let tw = p.width_raw(CORPO, &s, face, wt);
                let tw = if destra || st.align == Align::Center { tw.min(w - 4) } else { tw };
                let tx = if st.align == Align::Center { x + (w - tw) / 2 } else if destra { x + w - 3 - tw } else { x + 2 };
                p.slant = if st.italic { 200 } else { 0 };
                // Un testo lungo continua nelle celle vuote a destra, come a schermo.
                let mut largo = w;
                if !destra && st.align != Align::Center && unita.is_none() {
                    for k in cols.iter().skip_while(|k| k.0 <= c) {
                        if !b.input(0, r, k.0).is_empty() { break; }
                        largo += k.2;
                    }
                }
                p.fit_raw(tx, y + 2, CORPO, &s, if st.color != 0 { rgb(st.color & 0xFF_FFFF) } else { ink }, largo - 4, face, wt);
                p.slant = 0;
                if st.underline { p.fill(Rect::new(tx, y + 13, tw, 1), ink); }
            }
        }
        for g in &b.sheets[0].grafici {
            let (Some(i), Some(&(_, x, _))) = (rows.iter().position(|&r| r == g.pos.0), cols.iter().find(|c| c.0 == g.pos.1)) else { continue };
            let w = (g.misura.0 as i32 * LARGA / 78).min(595 - MARGINE - x);
            // Le scritte dello schermo sono grandi per la carta: si disegna a due terzi.
            let r = Rect::new(x * 3 / 2, (MARGINE + i as i32 * RIGA) * 3 / 2, w * 3 / 2, g.misura.1 as i32 * RIGA / 23 * 3 / 2);
            let fmt = b.style(0, g.area.0 + 1, g.area.3).fmt;
            let s = p.s;
            p.s = s * 2 / 3;
            grafico::disegna(p, r, &g.titolo, g.tipo, &b.serie(0, g.area, true), th, &|v| numfmt::format(v, fmt, true));
            p.s = s;
        }
    }
}
