//! L'elenco a riquadro (Impostazioni, Server, Dischi, Informazioni, Installa): il titolo, il riquadro coi
//! fili e in ogni riga segno, nome e nota; in fondo un dato, le pillole, la freccia o il posto di un
//! controllo dell'app. Le misure stanno qui: cambiarle cambia tutte le app (docs/interfaccia-di-sistema.md §4.3).
use crate::geom::{rgba, Color, Rect};
use crate::icons::{draw_sym, Icons, Sym};
use crate::lang::tr;
use crate::lato::Segno;
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui;
use alloc::{borrow::Cow, format, string::String, vec::Vec};

/// Margine dentro il riquadro, e lato di tessere e sigle.
pub const M: i32 = 14;
const TESSERA: i32 = 30;

/// Che cosa c'è in fondo alla riga.
pub enum Fine<'a> {
    No,
    /// Il valore; dove non sta accanto al nome passa sotto, o con una nota è il nome che si accorcia.
    Dato(Cow<'a, str>),
    /// Parole nel loro colore su una capsula tenue; dove non c'è posto passano nella nota.
    Pillole(Vec<(Cow<'a, str>, Color)>),
    /// Si entra.
    Freccia,
    /// Un controllo dell'app, largo così.
    Posto(i32),
}

pub struct Riga<'a> {
    segno: Segno,
    nome: Cow<'a, str>,
    nota: Cow<'a, str>,
    fine: Fine<'a>,
    /// Pallino di stato prima della nota; senza nota, in fondo.
    punto: Option<Color>,
    /// Inchiostro di nome e dato: un allarme.
    tinta: Option<Color>,
    /// Il nome l'ha scritto qualcuno (una persona, un sito, un disco): non si traduce.
    vera: bool,
    /// `Some`: la riga si preme; vero se è quella scelta.
    scelta: Option<bool>,
}

impl<'a> Riga<'a> {
    pub fn new(nome: impl Into<Cow<'a, str>>, nota: impl Into<Cow<'a, str>>) -> Riga<'a> {
        Riga { segno: Segno::No, nome: nome.into(), nota: nota.into(), fine: Fine::No, punto: None, tinta: None, vera: false, scelta: None }
    }
    pub fn dato(nome: impl Into<Cow<'a, str>>, v: impl Into<Cow<'a, str>>) -> Riga<'a> {
        Riga::new(nome, "").fine(Fine::Dato(v.into()))
    }
    pub fn segno(self, segno: Segno) -> Self {
        Riga { segno, ..self }
    }
    pub fn fine(self, fine: Fine<'a>) -> Self {
        Riga { fine, ..self }
    }
    pub fn punto(self, c: Option<Color>) -> Self {
        Riga { punto: c, ..self }
    }
    pub fn tinta(self, c: Option<Color>) -> Self {
        Riga { tinta: c, ..self }
    }
    pub fn vera(self) -> Self {
        Riga { vera: true, ..self }
    }
    pub fn scelta(self, si: bool) -> Self {
        Riga { scelta: Some(si), ..self }
    }
    pub fn scelto(&self) -> bool {
        self.scelta == Some(true)
    }
    /// Il dato sta accanto al nome in una riga larga `w`?
    fn ci_sta(&self, p: &mut Painter, w: i32, th: &Theme) -> bool {
        let Fine::Dato(d) = &self.fine else { return true };
        testo_x(&self.segno) + p.text_w(th.fs, &self.nome) + 20 + p.text_w(th.fs, d) + M <= w
    }
    /// Le pillole lasciano meno di 170 punti al nome?
    fn stretta(&self, p: &mut Painter, w: i32, th: &Theme) -> bool {
        let Fine::Pillole(l) = &self.fine else { return false };
        !l.is_empty() && w - testo_x(&self.segno) - M - l.iter().map(|q| p.text_w(th.fs_small, &q.0) + 22).sum::<i32>() < 170
    }
}

/// Da dove comincia il testo, dal bordo della riga.
fn testo_x(s: &Segno) -> i32 {
    match s {
        Segno::No => M,
        Segno::Punto(_) => M + 22,
        Segno::Tessera(..) | Segno::Sigla(..) | Segno::Altro => M + TESSERA + 12,
        _ => M + 32,
    }
}

/// Altezza delle righe: con una nota o un controllo, o solo nome e dato.
pub fn alta(th: &Theme) -> i32 {
    th.row_h + 18
}
pub fn bassa(th: &Theme) -> i32 {
    th.row_h + 8
}

/// Il titolo di un gruppo sopra il suo riquadro; ritorna dove il riquadro comincia.
pub fn titolo(p: &mut Painter, x: i32, y: i32, w: i32, s: &str, th: &Theme) -> i32 {
    ui::occhiello(p, x + 4, y, w - 8, s, th);
    y + th.fs_small * 2
}

/// Il riquadro di `n` righe alte `h`, coi fili.
pub fn riquadro(p: &mut Painter, x: i32, y: i32, w: i32, n: i32, h: i32, th: &Theme) -> Rect {
    let g = Rect::new(x, y, w, h * n);
    ui::group(p, g, th);
    for k in 1..n {
        p.fill(Rect::new(g.x + M, g.y + k * h, g.w - 2 * M, 1), th.sep);
    }
    g
}

/// Le parole sotto un riquadro (che cosa comporta, dove va): a capo, dentro la larghezza del gruppo.
pub fn nota(p: &mut Painter, x: i32, y: i32, w: i32, s: &str, th: &Theme) -> i32 {
    let y = ui::a_capo(p, th.fs_small, tr(s), w - 8).iter().fold(y - 6, |y, l| {
        p.text(x + 4, y, th.fs_small, l, th.text2);
        y + th.fs_small + 5
    });
    y + 13
}

/// Dove sta il segno della riga (per `Segno::Altro` lo disegna l'app).
pub fn segno_r(r: Rect) -> Rect {
    let k = TESSERA.min(r.h - 8);
    Rect::new(r.x + M + (TESSERA - k) / 2, r.cy() - k / 2, k, k)
}

/// Una riga; ritorna il posto in fondo, per il controllo dell'app.
pub fn riga(p: &mut Painter, ic: &mut Icons, r: Rect, v: &Riga, th: &Theme) -> Rect {
    let stretta = v.stretta(p, r.w, th);
    disegna(p, ic, r, v, stretta, th)
}

/// `stretta`: le pillole passano nella nota.
fn disegna(p: &mut Painter, ic: &mut Icons, r: Rect, v: &Riga, stretta: bool, th: &Theme) -> Rect {
    if let Some(si) = v.scelta {
        let q = r.inset(3);
        let caldo = p.tocco(q) > 0;
        ui::scelta(p, q, th, si, !p.dietro, caldo);
    }
    let s = segno_r(r);
    match &v.segno {
        Segno::No | Segno::Altro | Segno::Casella(..) => {}
        Segno::Punto(c) => p.circle(r.x + M + 6, r.cy(), 5, *c),
        Segno::Sym(y) => draw_sym(p, ic, *y, Rect::new(r.x + M, r.cy() - 10, 20, 20), th.text2),
        Segno::Tessera(y, c) => {
            p.circle(s.cx(), s.cy(), s.w / 2, *c);
            draw_sym(p, ic, *y, s.inset(s.w / 5), 0xFFFF_FFFF);
        }
        Segno::Sigla(c, tinta) => {
            p.circle(s.cx(), s.cy(), s.w / 2, *tinta);
            p.text_center(s, th.fs, c.encode_utf8(&mut [0; 4]), th.on(*tinta), Weight::Bold);
        }
    }
    let (tx, mut fine) = (r.x + testo_x(&v.segno), r.r() - M);
    let mut nota = String::from(tr(&v.nota));
    let (a, b) = (th.fs * 5 / 4, th.fs_small * 5 / 4);
    let (alto, mut largo) = (r.cy() - (a + 2 + b) / 2, 0);
    let sotto = |a: &str, b: &str| if b.is_empty() { a.into() } else { format!("{a} · {b}") };
    match &v.fine {
        Fine::No => {}
        Fine::Dato(d) if r.h >= alta(th) && nota.is_empty() && !v.ci_sta(p, r.w, th) => nota = tr(d).into(),
        Fine::Dato(d) => {
            let posto = (fine - tx - p.text_w(th.fs, &v.nome) - 20).max((fine - tx) / 2);
            let w = p.text_w(th.fs, d).min(posto);
            // La nota lunga passa sotto il dato, che sale accanto al nome.
            let sale = !nota.is_empty() && tx + p.text_w(th.fs_small, &nota) > fine - w - 12;
            p.text_fit(fine - w, if sale { alto } else { r.cy() - a / 2 }, th.fs, d, v.tinta.unwrap_or(th.text2), w + 1, Weight::Regular);
            if sale {
                largo = fine - tx;
            }
            fine -= w + 12;
        }
        Fine::Pillole(l) => {
            if stretta {
                nota = l.iter().rev().fold(nota, |n, q| sotto(tr(&q.0), &n));
            } else {
                for q in l {
                    let (w, h) = (p.text_w(th.fs_small, &q.0) + 16, th.fs_small + 8);
                    let b = Rect::new(fine - w, r.cy() - h / 2, w, h);
                    p.rrect(b, h / 2, rgba(q.1 & 0xFF_FFFF, 46));
                    p.text_center(b, th.fs_small, &q.0, q.1, Weight::Regular);
                    fine -= w + 6;
                }
                fine -= 6;
            }
        }
        Fine::Freccia => {
            draw_sym(p, ic, Sym::Forward, Rect::new(fine - 14, r.cy() - 8, 16, 16), th.text3);
            fine -= 24;
        }
        Fine::Posto(w) => fine -= w + 12,
    }
    let posto = Rect::new(fine + 12, r.y, r.r() - M - fine - 12, r.h);
    let c = v.tinta.unwrap_or(th.text);
    let nome = |p: &mut Painter, y: i32, w: i32| if v.vera { p.fit_raw(tx, y, th.fs, &v.nome, c, w, Face::Ui, Weight::Regular) } else { p.text_fit(tx, y, th.fs, &v.nome, c, w, Weight::Regular) };
    if nota.is_empty() {
        if let Some(c) = v.punto {
            p.circle(fine - 4, r.cy(), 4, c);
            fine -= 16;
        }
        nome(p, r.cy() - a / 2, fine - tx);
        return posto;
    }
    nome(p, alto, fine - tx);
    let dx = v.punto.map_or(0, |c| {
        p.circle(tx + 4, alto + a + 3 + b / 2, 4, c);
        14
    });
    p.text_fit(tx + dx, alto + a + 2, th.fs_small, &nota, th.text2, largo.max(fine - tx) - dx, Weight::Regular);
    posto
}

/// Un gruppo intero: di ogni riga dove si tocca e il posto in fondo, e la y dove si continua.
pub fn righe(p: &mut Painter, ic: &mut Icons, (x, y, w): (i32, i32, i32), v: &[Riga], th: &Theme) -> (Vec<(Rect, Rect)>, i32) {
    let due = v.iter().any(|q| !q.nota.is_empty() || matches!(q.fine, Fine::Posto(_)) || !matches!(q.segno, Segno::No | Segno::Punto(_)) || !q.ci_sta(p, w, th));
    let h = if due { alta(th) } else { bassa(th) };
    let stretta = v.iter().any(|q| q.stretta(p, w, th));
    let g = riquadro(p, x, y, w, v.len() as i32, h, th);
    // I fili accanto alla riga scelta si tolgono: ha già il suo.
    for k in (1..v.len()).filter(|&k| v[k - 1].scelta == Some(true) || v[k].scelta == Some(true)) {
        p.fill(Rect::new(g.x + M, g.y + k as i32 * h, g.w - 2 * M, 1), th.sidebar | 0xFF00_0000);
    }
    let zone = v.iter().enumerate().map(|(k, q)| {
        let r = Rect::new(g.x, g.y + k as i32 * h, g.w, h);
        (r, disegna(p, ic, r, q, stretta, th))
    });
    (zone.collect(), g.b() + 18)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Fonts;

    /// Le righe di un gruppo sono tutte alte uguale e il posto in fondo finisce sempre allo stesso margine;
    /// dove le pillole di una non ci stanno, passano nella nota per tutte.
    #[test]
    fn le_righe_di_un_gruppo_stanno_in_riga() {
        let (th, mut fonts, mut ic) = (Theme::new(&crate::config::Config::from_configurator(), 12, 800), Fonts::new(), Icons::new());
        let mut px = alloc::vec![0u32; 700 * 400];
        let mut p = Painter::new(&mut px, 700, 400, 700, 256, Some(&mut fonts));
        let pillola = |s: &'static str| Fine::Pillole(alloc::vec![(s.into(), th.accent)]);
        let v = [Riga::new("admin", "Senza password").fine(pillola("Amministratore")).scelta(true), Riga::new("ospite", "").fine(Fine::Posto(38)), Riga::dato("Versione", "0.1.0")];
        for w in [680, 300] {
            let (z, y) = righe(&mut p, &mut ic, (10, 10, w), &v, &th);
            assert!(z.iter().all(|(r, _)| r.h == alta(&th) && r.w == w));
            assert_eq!((z[1].1.w, z[1].1.r()), (38, 10 + w - M));
            assert_eq!(y, z[2].0.b() + 18);
        }
        assert!(!v[0].stretta(&mut p, 680, &th) && v[0].stretta(&mut p, 260, &th));
        assert!(v[2].ci_sta(&mut p, 300, &th) && !v[2].ci_sta(&mut p, 100, &th));
        // Solo nomi e dati: righe basse.
        assert_eq!(righe(&mut p, &mut ic, (10, 10, 300), &v[2..], &th).0[0].0.h, bassa(&th));
    }
}
