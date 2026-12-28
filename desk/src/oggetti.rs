//! Oggetti su una pagina (immagini, forme, linee, caselle di testo): come sono fatti, come si
//! disegnano, si toccano, si spostano e si ridimensionano. Li usa Scena; chi ha una pagina li riusa.
//! Le misure sono nella pagina `PW`×`PH`, i punti del `.pptx` (16:9).
use crate::geom::Rect;
use crate::paint::{Bitmap, Painter};
use alloc::{string::String, sync::Arc, vec::Vec};
use crate::raster::Seg;

pub const PW: i32 = 960;
pub const PH: i32 = 540;
/// Lato minimo di un oggetto.
const MIN: i32 = 12;
/// Entro quanto il centro si aggancia al centro della pagina.
const CALAMITA: i32 = 7;

/// Le forme, coi numeri del `.pptx` di `haiku_office::slides`.
pub use haiku_office::slides::{ELLISSE, FRECCIA, GRAFICO, IMMAGINE, LINEA, RETT, TABELLA, TESTO, TONDO};

/// Lo stile di un campo di testo, come in `haiku_office::slides::Stile`.
#[derive(Clone, Default, Debug)]
pub struct Stile {
    /// Un segno per byte (`haiku_office::rich::RUN_B`, `RUN_I`, `RUN_U`); vuoto: nessuno.
    pub segni: Vec<u8>,
    pub grande: i8,
    pub allinea: u8,
    /// La famiglia installata scelta (vuoto: quella del tema).
    pub carattere: String,
}

/// I segni mancanti in fondo valgono zero.
impl PartialEq for Stile {
    fn eq(&self, o: &Self) -> bool {
        (self.grande, self.allinea, &self.carattere) == (o.grande, o.allinea, &o.carattere) && (0..self.segni.len().max(o.segni.len())).all(|i| self.segno(i) == o.segno(i))
    }
}

impl Stile {
    pub fn segno(&self, i: usize) -> u8 {
        self.segni.get(i).copied().unwrap_or(0)
    }
    /// La grandezza `base` coi suoi passi.
    pub fn scala(&self, base: i32) -> i32 {
        (base * haiku_office::slides::SCALA[(self.grande.clamp(-3, 5) + 3) as usize] / 100).max(1)
    }
    /// Il testo fra `a` e `b` è diventato lungo `n`: quel che entra ha il segno della parola che continua.
    pub fn segui(&mut self, a: usize, b: usize, n: usize) {
        if self.segni.is_empty() {
            return;
        }
        let m = self.segno(if b > a { a } else { a.saturating_sub(1) });
        if self.segni.len() < b {
            self.segni.resize(b, 0);
        }
        self.segni.splice(a..b, core::iter::repeat_n(m, n));
    }
    /// Accende il segno `m` fra `a` e `b`, o lo spegne se c'è già dappertutto.
    pub fn alterna(&mut self, m: u8, a: usize, b: usize) {
        if self.segni.len() < b {
            self.segni.resize(b, 0);
        }
        let tutto = self.segni[a..b].iter().all(|&s| s & m != 0);
        self.segni[a..b].iter_mut().for_each(|s| *s = if tutto { *s & !m } else { *s | m });
    }
}

/// Le celle di una tabella: (riga, colonna, inizio, fine) nel testo. Righe su righe, celle divise da tab.
pub fn celle(testo: &str) -> Vec<(usize, usize, usize, usize)> {
    let mut v = Vec::new();
    let mut a = 0;
    for (r, riga) in testo.split('\n').enumerate() {
        for (c, cella) in riga.split('\t').enumerate() {
            v.push((r, c, a, a + cella.len()));
            a += cella.len() + 1;
        }
    }
    v
}

/// Quante righe e colonne ha.
pub fn griglia(testo: &str) -> (usize, usize) {
    testo.split('\n').fold((0, 1), |(r, c), riga| (r + 1, c.max(riga.split('\t').count())))
}

/// Il riquadro della cella (`r`, `c`) in una tabella `q` di `n` righe e colonne.
pub fn cella(q: Rect, (r, c): (usize, usize), n: (usize, usize)) -> Rect {
    let x = |c: usize| q.x + q.w * c as i32 / n.1.max(1) as i32;
    let y = |r: usize| q.y + q.h * r as i32 / n.0.max(1) as i32;
    Rect::new(x(c), y(r), x(c + 1) - x(c), y(r + 1) - y(r))
}

#[derive(Clone)]
pub struct Foto {
    /// Il file (JPEG o PNG) che va nel documento.
    pub file: Arc<[u8]>,
    pub b: Bitmap,
}

impl Foto {
    pub fn new(file: Vec<u8>) -> Option<Foto> {
        let img = prisma::image::decode(&file).ok()?;
        Some(Foto { b: Bitmap { w: img.w as i32, h: img.h as i32, px: img.px.into() }, file: file.into() })
    }
}

#[derive(Clone)]
pub struct Oggetto {
    pub forma: u8,
    /// Angolo e misure; una linea va da (x, y) a (x + w, y + h), anche all'indietro.
    pub r: Rect,
    pub colore: u32,
    pub testo: String,
    pub foto: Option<Foto>,
    pub stile: Stile,
}

impl PartialEq for Oggetto {
    fn eq(&self, o: &Self) -> bool {
        self.forma == o.forma && self.r == o.r && self.colore == o.colore && self.testo == o.testo && self.stile == o.stile && self.foto.as_ref().map(|f| &f.file) == o.foto.as_ref().map(|f| &f.file)
    }
}

impl Oggetto {
    /// Un oggetto nuovo in mezzo alla pagina, spostato un poco per ognuno che c'è già (`n`).
    pub fn nuovo(forma: u8, colore: u32, n: usize) -> Oggetto {
        let (w, h) = match forma {
            TESTO => (360, 60),
            LINEA | FRECCIA => (260, 0),
            ELLISSE => (220, 220),
            GRAFICO => (600, 320),
            TABELLA => (600, 180),
            _ => (300, 180),
        };
        let d = (n % 8) as i32 * 16;
        // Una casella di testo non ha un colore suo.
        let colore = if forma == TESTO { 0 } else { colore };
        // Il grafico, alto, resta sotto il titolo.
        let y = if forma == GRAFICO { 170 } else { (PH - h) / 2 };
        Oggetto { forma, r: Rect::new((PW - w) / 2 + d, y + d, w, h), colore, testo: String::new(), foto: None, stile: Stile::default() }
    }

    /// L'immagine, grande quanto può stare in due terzi della pagina, con le sue proporzioni.
    pub fn immagine(foto: Foto, n: usize) -> Oggetto {
        let (bw, bh) = (foto.b.w.max(1), foto.b.h.max(1));
        let (w, h) = if bw * 360 >= bh * 640 { (640, 640 * bh / bw) } else { (360 * bw / bh, 360) };
        let d = (n % 8) as i32 * 16;
        Oggetto { forma: IMMAGINE, r: Rect::new((PW - w) / 2 + d, (PH - h) / 2 + d, w.max(MIN), h.max(MIN)), colore: 0, testo: String::new(), foto: Some(foto), stile: Stile::default() }
    }

    pub fn linea(&self) -> bool {
        matches!(self.forma, LINEA | FRECCIA)
    }

    /// Può avere parole dentro.
    pub fn parlante(&self) -> bool {
        matches!(self.forma, TESTO | RETT | TONDO | ELLISSE | GRAFICO | TABELLA)
    }

    /// Il riquadro sullo schermo nella pagina `p` (le linee: sempre con misure positive).
    pub fn su(&self, p: Rect) -> Rect {
        let (a, b) = (punto(p, self.r.x, self.r.y), punto(p, self.r.x + self.r.w, self.r.y + self.r.h));
        Rect::new(a.0.min(b.0), a.1.min(b.1), (b.0 - a.0).abs(), (b.1 - a.1).abs())
    }

    /// Le maniglie: otto attorno al riquadro, i due capi per una linea.
    pub fn maniglie(&self, p: Rect) -> Vec<(i32, i32)> {
        let r = self.r;
        if self.linea() {
            return alloc::vec![punto(p, r.x, r.y), punto(p, r.x + r.w, r.y + r.h)];
        }
        let q = self.su(p);
        let (xs, ys) = ([q.x, q.cx(), q.r()], [q.y, q.cy(), q.b()]);
        MANI.iter().map(|&(i, j)| (xs[i], ys[j])).collect()
    }

    /// (x, y) sullo schermo tocca l'oggetto.
    pub fn tocca(&self, p: Rect, x: i32, y: i32) -> bool {
        if !self.linea() {
            return self.su(p).inset(-3).contains(x, y);
        }
        let (a, b) = (punto(p, self.r.x, self.r.y), punto(p, self.r.x + self.r.w, self.r.y + self.r.h));
        let (dx, dy) = ((b.0 - a.0) as i64, (b.1 - a.1) as i64);
        let (px, py) = ((x - a.0) as i64, (y - a.1) as i64);
        let n = (dx * dx + dy * dy).max(1);
        let t = (px * dx + py * dy).clamp(0, n);
        let (ex, ey) = (px - dx * t / n, py - dy * t / n);
        ex * ex + ey * ey <= 100
    }

    /// Sposta di (dx, dy), restando almeno in parte sulla pagina.
    pub fn sposta(&mut self, dx: i32, dy: i32) {
        let (a, b) = (self.r.w.min(0), self.r.w.max(0));
        self.r.x = (self.r.x + dx).clamp(MIN - b, PW - MIN - a);
        let (a, b) = (self.r.h.min(0), self.r.h.max(0));
        self.r.y = (self.r.y + dy).clamp(MIN - b, PH - MIN - a);
    }

    /// Come diventa `da` trascinando di (dx, dy) pagina la maniglia `m` (`CORPO`: tutto). Le immagini tenute
    /// per un angolo restano in proporzione. Ritorna se il centro è agganciato in verticale e in orizzontale.
    pub fn trascina(&mut self, da: Rect, m: usize, dx: i32, dy: i32) -> (bool, bool) {
        self.r = da;
        if m == CORPO {
            self.sposta(dx, dy);
            let (ex, ey) = (PW / 2 - (self.r.x + self.r.w / 2), PH / 2 - (self.r.y + self.r.h / 2));
            let (ox, oy) = (ex.abs() <= CALAMITA, ey.abs() <= CALAMITA);
            self.r.x += if ox { ex } else { 0 };
            self.r.y += if oy { ey } else { 0 };
            return (ox, oy);
        }
        if self.linea() {
            if m == 0 {
                self.r = Rect::new(da.x + dx, da.y + dy, da.w - dx, da.h - dy);
            } else {
                (self.r.w, self.r.h) = (da.w + dx, da.h + dy);
            }
            // Quasi dritta: dritta.
            if self.r.h.abs() <= CALAMITA {
                self.r.y += if m == 0 { self.r.h } else { 0 };
                self.r.h = 0;
            }
            if self.r.w.abs() <= CALAMITA {
                self.r.x += if m == 0 { self.r.w } else { 0 };
                self.r.w = 0;
            }
            return (false, false);
        }
        let (i, j) = MANI[m.min(7)];
        let w = match i { 0 => da.w - dx, 2 => da.w + dx, _ => da.w }.max(MIN);
        let mut h = match j { 0 => da.h - dy, 2 => da.h + dy, _ => da.h }.max(MIN);
        if self.forma == IMMAGINE && i != 1 && j != 1 {
            h = (w * da.h / da.w.max(1)).max(1);
        }
        self.r = Rect::new(if i == 0 { da.r() - w } else { da.x }, if j == 0 { da.b() - h } else { da.y }, w, h);
        (false, false)
    }

    /// Disegna forma o immagine nella pagina `p`; le parole le mette chi ha i campi di testo.
    pub fn disegna(&self, pa: &mut Painter, p: Rect) {
        let q = self.su(p);
        let c = 0xFF00_0000 | self.colore;
        match self.forma {
            RETT => pa.fill(q, c),
            TONDO => pa.rrect(q, (q.w.min(q.h) / 6).max(1), c),
            ELLISSE => ellisse(pa, q, c),
            TABELLA => {
                let n = griglia(&self.testo);
                pa.fill(q, 0xFFFF_FFFF);
                pa.fill(cella(q, (0, 0), (n.0, 1)), c);
                for i in 0..=n.1 {
                    pa.fill(Rect::new(q.x + (q.w - 1) * i as i32 / n.1 as i32, q.y, 1, q.h), 0xFFC9C3BC);
                }
                for i in 0..=n.0 {
                    pa.fill(Rect::new(q.x, q.y + (q.h - 1) * i as i32 / n.0.max(1) as i32, q.w, 1), 0xFFC9C3BC);
                }
            }
            // In un grafico `colore` è il tipo.
            GRAFICO => crate::grafico::su_carta(pa, q, self.colore, &self.testo, (p.w * 16 / PW).max(1)),
            IMMAGINE => {
                if let Some(f) = &self.foto {
                    pa.image(&f.b, q, 0);
                }
            }
            LINEA | FRECCIA => {
                let (a, b) = (punto(p, self.r.x, self.r.y), punto(p, self.r.x + self.r.w, self.r.y + self.r.h));
                let w = (p.w * 4 / PW).max(1);
                let (dx, dy) = ((b.0 - a.0) as f32, (b.1 - a.1) as f32);
                let n = crate::geom::sqrtf(dx * dx + dy * dy).max(1.0);
                let (ux, uy) = (dx / n, dy / n);
                // La linea si ferma dove comincia la punta.
                let l = if self.forma == FRECCIA { (w * 4).max(6) as f32 } else { 0.0 };
                let e = ((b.0 as f32 - ux * l * 0.8) as i32, (b.1 as f32 - uy * l * 0.8) as i32);
                pa.line(a.0, a.1, e.0, e.1, w * 16, c);
                if l > 0.0 {
                    let (bx, by, h) = (b.0 as f32, b.1 as f32, l / 2.0);
                    let (mx, my) = (bx - ux * l, by - uy * l);
                    let s = [Seg::M(bx, by), Seg::L(mx - uy * h, my + ux * h), Seg::L(mx + uy * h, my - ux * h), Seg::Z];
                    pa.path(Rect::new(0, 0, 1, 1), 1.0, &s, c);
                }
            }
            _ => {}
        }
    }

    /// Cornice e maniglie dell'oggetto scelto.
    pub fn scelto(&self, pa: &mut Painter, p: Rect, accento: u32, carta: u32) {
        if !self.linea() {
            pa.stroke(self.su(p), 0, 1, accento);
        }
        for (x, y) in self.maniglie(p) {
            pa.circle(x, y, 5, accento);
            pa.circle(x, y, 3, carta);
        }
    }
}

/// La «maniglia» che sposta tutto.
pub const CORPO: usize = 8;
/// Colonna e riga delle otto maniglie, dall'angolo in alto a sinistra in senso orario.
const MANI: [(usize, usize); 8] = [(0, 0), (1, 0), (2, 0), (2, 1), (2, 2), (1, 2), (0, 2), (0, 1)];

/// Dove cade sullo schermo il punto (x, y) della pagina.
pub fn punto(p: Rect, x: i32, y: i32) -> (i32, i32) {
    (p.x + x * p.w / PW, p.y + y * p.h / PH)
}

/// Uno spostamento sullo schermo in misure della pagina.
pub fn in_pagina(p: Rect, dx: i32, dy: i32) -> (i32, i32) {
    (dx * PW / p.w.max(1), dy * PH / p.h.max(1))
}

fn ellisse(pa: &mut Painter, q: Rect, c: u32) {
    let (rx, ry) = (q.w as f32 / 2.0, q.h as f32 / 2.0);
    let (x, y, k) = (q.x as f32 + rx, q.y as f32 + ry, 0.5523);
    let s = [
        Seg::M(x + rx, y),
        Seg::C(x + rx, y + ry * k, x + rx * k, y + ry, x, y + ry),
        Seg::C(x - rx * k, y + ry, x - rx, y + ry * k, x - rx, y),
        Seg::C(x - rx, y - ry * k, x - rx * k, y - ry, x, y - ry),
        Seg::C(x + rx * k, y - ry, x + rx, y - ry * k, x + rx, y),
        Seg::Z,
    ];
    pa.path(Rect::new(0, 0, 1, 1), 1.0, &s, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maniglie_spostano_e_ridimensionano() {
        let mut o = Oggetto::nuovo(RETT, 0, 0);
        let da = o.r;
        assert_eq!(o.trascina(da, CORPO, 3, 40), (true, false));
        assert_eq!(o.r, Rect::new(da.x, da.y + 40, da.w, da.h));
        o.trascina(da, 0, 10, 20);
        assert_eq!(o.r, Rect::new(da.x + 10, da.y + 20, da.w - 10, da.h - 20));
        o.trascina(da, 4, -9999, -9999);
        assert_eq!(o.r, Rect::new(da.x, da.y, MIN, MIN));
        let mut l = Oggetto::nuovo(FRECCIA, 0, 0);
        l.trascina(l.r, 1, -400, 3);
        assert_eq!((l.r.w, l.r.h), (-140, 0));
        let p = Rect::new(0, 0, PW, PH);
        assert!(l.tocca(p, l.r.x - 70, l.r.y + 4) && !l.tocca(p, l.r.x - 70, l.r.y + 30));
    }
}
