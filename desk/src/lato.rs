//! Barra laterale dichiarata (docs/interfaccia-di-sistema.md §4.1): l'app dà l'elenco, il sistema
//! disegna l'isola, le righe, la scelta, lo scorrimento e dice su cosa si è cliccato. Misure, tessere,
//! punti e filo sono regole di sistema: cambiate qui, cambiano in tutte le app che la usano.
use crate::app::Ctx;
use crate::geom::*;
use crate::icons::{draw_sym, Icons, Sym};
use crate::paint::Painter;
use crate::text::Weight;
use crate::stile::{self as st, FILO, MARGINE_RIGA, MARGINE_TESTO, SEGNO_MARGINE, SPAZIO_RIGHE};
use crate::ui;
use alloc::string::String;
use alloc::vec::Vec;

/// Il segno a sinistra della riga: niente, un segno nudo o una tessera tonda piena col segno bianco.
pub enum Segno {
    No,
    Sym(Sym),
    Tessera(Sym, Color),
    /// La prima lettera di un nome su un tondo pieno: una persona, un servizio.
    Sigla(char, Color),
    /// Pallino del colore di un'etichetta.
    Punto(Color),
    /// Casella del suo colore, piena con la spunta o vuota (i calendari da mostrare).
    Casella(Color, bool),
    /// Disegno dell'app (icona di file, colore di un'etichetta): lo chiede al gancio di `righe_con`.
    Altro,
}

/// Una riga: `sotto` non vuoto la fa a due righe; `rosso` colora il sotto di allarme; `punto` è il
/// segno di stato a destra (in riga scelta prende l'inchiostro).
pub struct Voce<T = u16> {
    pub id: T,
    pub segno: Segno,
    pub testo: String,
    pub sotto: String,
    pub rosso: bool,
    pub punto: Option<Color>,
    /// In fondo a destra: quanti sono, o il tasto; d'allarme se `coda_rossa`.
    pub coda: String,
    pub coda_rossa: bool,
    pub on: bool,
    /// Barra d'uso sotto il nome (spazio usato di un disco), in centesimi.
    pub barra: Option<i32>,
    /// Riga fitta (elenchi lunghi come i Luoghi di File): alta `row_h`, senza spazio tra le righe.
    pub fitta: bool,
    /// Il nome nel suo carattere e corpo (elenco dei Caratteri).
    pub carattere: Option<(crate::text::Face, i32)>,
}

impl<T> Voce<T> {
    pub fn new(id: T, segno: Segno, testo: &str, on: bool) -> Voce<T> {
        Voce { id, segno, testo: testo.into(), sotto: String::new(), rosso: false, punto: None, coda: String::new(), coda_rossa: false, on, barra: None, fitta: false, carattere: None }
    }
    pub fn sotto(mut self, s: String, rosso: bool) -> Voce<T> {
        (self.sotto, self.rosso) = (s, rosso);
        self
    }
    pub fn carattere(mut self, f: crate::text::Face, corpo: i32) -> Self {
        self.carattere = Some((f, corpo));
        self
    }
    pub fn fitta(mut self) -> Self {
        self.fitta = true;
        self
    }
    pub fn barra(mut self, cento: i32) -> Self {
        self.barra = Some(cento);
        self
    }
    pub fn punto(mut self, c: Option<Color>) -> Voce<T> {
        self.punto = c;
        self
    }
    pub fn coda(mut self, s: &str, rossa: bool) -> Voce<T> {
        (self.coda, self.coda_rossa) = (s.into(), rossa);
        self
    }

    /// Disegna la riga in `ir` (anche per le app a comandi, `iso.rs` comando 14). Torna il quadrato
    /// del segno, che per `Segno::Altro` riempie l'app.
    pub fn disegna(&self, p: &mut Painter, ic: Option<&mut Icons>, ir: Rect, caldo: bool, th: &crate::theme::Theme) -> Rect {
        let (v, two) = (self, !self.sotto.is_empty());
        let fg = ui::riga(p, ir, v.on, caldo, th);
        let mut x = ir.x + SEGNO_MARGINE;
        let k = th.row_h - 10;
        let mut q = Rect::new(x, ir.y + (ir.h - k) / 2, k, k);
        let mut segno = None;
        match v.segno {
            Segno::No => {}
            // Col dito la riga cresce, il segno no: resta 24 come in File.
            Segno::Sym(s) => segno = Some((s, q.inset((k - 24).max(0) / 2), if v.on { fg } else { th.text2 })),
            Segno::Tessera(s, c) => {
                let k = ir.h - if two { 12 } else { 6 };
                q = Rect::new(ir.x + (ir.h - k) / 2, ir.y + (ir.h - k) / 2, k, k);
                p.rrect(q, k / 2, c);
                segno = Some((s, q.inset(k / 5), 0xFFFF_FFFF));
            }
            Segno::Sigla(s, c) => {
                p.circle(q.cx(), q.cy(), k / 2, c);
                p.text_center(q, th.fs_small, s.encode_utf8(&mut [0; 4]), 0xFFFF_FFFF, Weight::Bold);
            }
            Segno::Punto(c) => p.circle(q.cx(), q.cy(), 5, if v.on { fg } else { c }),
            Segno::Casella(c, si) => {
                let b = Rect::new(q.cx() - 8, q.cy() - 8, 16, 16);
                if si {
                    p.rrect(b, 4, c);
                    segno = Some((Sym::Check, b.inset(3), 0xFFFF_FFFF));
                } else {
                    p.stroke(b, 4, 1, th.text3);
                }
            }
            Segno::Altro => q = Rect::new(x, ir.y + 4, th.row_h - 8, th.row_h - 8),
        }
        if let (Some((s, r, c)), Some(ic)) = (segno, ic) {
            draw_sym(p, ic, s, r, c);
        }
        x = match v.segno {
            Segno::No => x,
            Segno::Tessera(..) => q.r() + if two { 10 } else { 8 },
            Segno::Altro => q.r() + 8,
            _ => q.r() + 10,
        };
        let mut w = ir.r() - x - if v.punto.is_some() { 26 } else { 8 };
        if !v.coda.is_empty() {
            let cw = p.text_w(th.fs_small, &v.coda);
            w -= cw + 10;
            p.text(ir.r() - 12 - cw, ir.y + (ir.h - th.fs_small * 5 / 4) / 2, th.fs_small, &v.coda, if v.on { fg } else if v.coda_rossa { th.red } else { th.text3 });
        }
        if two {
            match v.carattere {
                Some((f, c)) => {
                    p.fit_raw(x, ir.y + 7, c, &v.testo, fg, w, f, Weight::Regular);
                }
                None => {
                    p.text_fit(x, ir.y + 6, th.fs, &v.testo, fg, w, Weight::Regular);
                }
            }
            let sub = if v.on { fg } else if v.rosso { th.red } else { th.text2 };
            p.text_fit(x, ir.y + 8 + v.carattere.map_or(th.fs, |c| c.1) * 5 / 4, th.fs_small, &v.sotto, sub, w, Weight::Regular);
        } else {
            p.text_fit(x, ir.y + ((if v.fitta { st::riga_fitta(th) } else { ir.h.min(st::riga(th)) }) - th.fs * 5 / 4) / 2, th.fs, &v.testo, fg, w, Weight::Regular);
        }
        if let Some(c) = v.barra {
            let b = Rect::new(x, ir.b() - 6, ir.r() - x - 10, 3);
            p.rrect(b, 1, fade(fg, 50));
            p.rrect(Rect::new(b.x, b.y, b.w * c / 100, 3), 1, if v.on { fg } else { th.accent });
        }
        if let Some(c) = v.punto {
            p.circle(ir.r() - 14, ir.cy(), 4, if v.on { fg } else { c });
        }
        q
    }
}

pub enum El<T = u16> {
    Occhiello(String),
    /// Filo tra due gruppi.
    Filo,
    /// Più aria prima della riga che segue.
    Aria(i32),
    Voce(Voce<T>),
}

/// Stato della barra: dove sta, quanto è scorsa, dove si clicca.
pub struct Lato<T = u16> {
    pub col: Rect,
    pub scroll: i32,
    fondo: i32,
    /// Una riga da portare in vista al prossimo disegno (frecce, ricerca).
    pub mostra: Option<T>,
    hits: Vec<(Rect, T)>,
    /// Le sezioni piegate, e i titoli che si premono.
    chiuse: Vec<String>,
    teste: Vec<(Rect, String)>,
}

impl<T> Default for Lato<T> {
    fn default() -> Self {
        Lato { col: Rect::default(), scroll: 0, fondo: 0, mostra: None, hits: Vec::new(), chiuse: Vec::new(), teste: Vec::new() }
    }
}

impl<T: Copy + PartialEq> Lato<T> {
    /// L'isola l'ha già disegnata l'app (nel rettangolo `r`): la barra riparte da zero.
    pub fn sul(&mut self, r: Rect) {
        self.hits.clear();
        (self.col, self.fondo) = (r, r.b());
    }

    /// Le righe finiscono a `b` (sotto c'è un altro pannello dell'app, come le Cartelle di File).
    pub fn fino(&mut self, b: i32) {
        self.fondo = b.min(self.col.b());
    }

    /// Disegna l'isola nella colonna `col` e la restituisce: la testata, se c'è, la disegna l'app.
    pub fn isola(&mut self, p: &mut Painter, col: Rect, th: &crate::theme::Theme) -> Rect {
        self.hits.clear();
        self.col = ui::posto(p, 0, col, th);
        self.fondo = self.col.b();
        self.col
    }

    /// Le righe, da `y0` (sotto la testata). Ritorna l'altezza totale.
    pub fn righe(&mut self, cx: &mut Ctx, p: &mut Painter, y0: i32, els: &[El<T>]) -> i32 {
        self.righe_con(cx, p, y0, els, &|_| false, &mut |_, _, _, _| {})
    }

    /// Come `righe`, con i comportamenti dell'app: `caldo` dice se una riga è sotto il puntatore o
    /// destinataria di un trascinamento; `altro` disegna i `Segno::Altro` nel quadrato dato.
    pub fn righe_con(&mut self, cx: &mut Ctx, p: &mut Painter, y0: i32, els: &[El<T>], caldo: &dyn Fn(&T) -> bool, altro: &mut dyn FnMut(&mut Ctx, &mut Painter, T, Rect)) -> i32 {
        let (th, l) = (*cx.th, self.col);
        let vista = Rect::new(l.x, l.y, l.w, self.fondo - l.y);
        let (h1, h2) = (st::riga(&th), st::riga_doppia(&th));
        let alto = |v: &Voce<T>| if !v.sotto.is_empty() { h2 + v.carattere.map_or(0, |c| (c.1 - th.fs) * 5 / 4) } else if v.fitta { st::riga_fitta(&th) + if v.barra.is_some() { 6 } else { 0 } } else { h1 + if v.barra.is_some() { 4 } else { 0 } };
        let passo = |v: &Voce<T>| alto(v) + if v.fitta { 0 } else { SPAZIO_RIGHE };
        // Più sezioni si piegano dal titolo; una sola no. Quella che contiene la riga da mostrare si apre.
        let piega = els.iter().filter(|e| matches!(e, El::Occhiello(_))).count() > 1;
        let titolo = if th.row_h >= 44 { h1 } else { th.fs_small * 2 };
        if let Some(m) = self.mostra {
            let da = els.iter().position(|e| matches!(e, El::Voce(v) if v.id == m)).unwrap_or(0);
            if let Some(El::Occhiello(s)) = els[..da].iter().rfind(|e| matches!(e, El::Occhiello(_))) {
                self.chiuse.retain(|c| c != s);
            }
        }
        let mut chiusa = false;
        let si: Vec<bool> = els.iter().map(|e| match e {
            El::Voce(_) => !chiusa,
            El::Occhiello(s) => {
                chiusa = piega && self.chiuse.contains(s);
                true
            }
            El::Filo => {
                chiusa = false;
                true
            }
            El::Aria(_) => true,
        }).collect();
        let tot: i32 = els.iter().zip(&si).filter(|e| *e.1).map(|(e, _)| match e {
            El::Occhiello(_) => titolo,
            El::Filo => FILO,
            El::Aria(a) => *a,
            El::Voce(v) => passo(v),
        }).sum::<i32>() + (y0 - l.y) + 6;
        if let Some(m) = self.mostra.take() {
            let mut y = y0 - l.y;
            for (e, _) in els.iter().zip(&si).filter(|e| *e.1) {
                match e {
                    El::Voce(v) if v.id == m => {
                        self.scroll = self.scroll.clamp(y + passo(v) - vista.h, y);
                        break;
                    }
                    El::Voce(v) => y += passo(v),
                    El::Occhiello(_) => y += titolo,
                    El::Filo => y += FILO,
                    El::Aria(a) => y += *a,
                }
            }
        }
        self.scroll = self.scroll.clamp(0, (tot - vista.h).max(0));
        self.teste.clear();
        let oc = p.clip_to(vista);
        let mut y = y0 - self.scroll;
        for (i, e) in els.iter().enumerate().filter(|(i, _)| si[*i]) {
            match e {
                El::Occhiello(s) => {
                    let r = Rect::new(l.x + MARGINE_RIGA, y, l.w - 2 * MARGINE_RIGA, titolo);
                    let n = els[i + 1..].iter().take_while(|e| !matches!(e, El::Occhiello(_) | El::Filo)).filter(|e| matches!(e, El::Voce(_))).count();
                    let st = if piega { ui::PIEGA | if self.chiuse.contains(s) { ui::PIEGATA } else { 0 } } else { 0 };
                    ui::sezione(p, Some(cx.icons), r, s, &alloc::format!("{n}"), st, &th);
                    if piega {
                        self.teste.push((r.intersect(&vista), s.clone()));
                    }
                    y += titolo;
                }
                El::Filo => {
                    p.fill(Rect::new(l.x + MARGINE_TESTO, y, l.w - 2 * MARGINE_TESTO, 1), th.sep);
                    y += FILO;
                }
                El::Aria(a) => y += a,
                El::Voce(v) => {
                    let ir = Rect::new(l.x + MARGINE_RIGA, y, l.w - 2 * MARGINE_RIGA, alto(v));
                    let q = v.disegna(p, Some(cx.icons), ir, caldo(&v.id), &th);
                    if matches!(v.segno, Segno::Altro) {
                        altro(cx, p, v.id, q);
                    }
                    self.hits.push((ir.intersect(&vista), v.id));
                    y += passo(v);
                }
            }
        }
        p.restore(oc);
        tot
    }

    /// Le zone delle righe nell'ultimo disegno (per chi le usa anche per trascinare).
    pub fn aree(&self) -> &[(Rect, T)] {
        &self.hits
    }

    /// La riga sotto (x, y).
    pub fn hit(&self, x: i32, y: i32) -> Option<T> {
        self.hits.iter().find(|h| h.0.contains(x, y)).map(|h| h.1)
    }

    /// Dov'è il titolo della sezione `nome`, se si piega (per le prove).
    pub fn testa(&self, nome: &str) -> Option<Rect> {
        self.teste.iter().find(|t| t.1 == nome).map(|t| t.0)
    }

    /// Un clic sul titolo di una sezione la piega o la riapre: vero se era lì.
    pub fn piega(&mut self, x: i32, y: i32) -> bool {
        let Some((_, s)) = self.teste.iter().find(|t| t.0.contains(x, y)).cloned() else { return false };
        match self.chiuse.iter().position(|c| *c == s) {
            Some(i) => _ = self.chiuse.remove(i),
            None => self.chiuse.push(s),
        }
        true
    }

    /// Non c'è (più) a schermo: niente clic né rotella.
    pub fn togli(&mut self) {
        (self.hits, self.col, self.fondo) = (Vec::new(), Rect::default(), 0);
        self.teste.clear();
    }

    /// Dov'è la riga `id` nell'ultimo disegno (per le prove).
    pub fn dove(&self, id: T) -> Option<Rect> {
        self.hits.iter().find(|h| h.1 == id).map(|h| h.0)
    }

    /// Rotella sopra la barra: vero se l'ha presa.
    pub fn wheel(&mut self, x: i32, y: i32, d: i32) -> bool {
        let su = self.col.contains(x, y);
        if su {
            self.scroll = (self.scroll - d * 16).max(0);
        }
        su
    }
}
