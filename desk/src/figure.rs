//! Le figure del cartellino grande: che cosa fa un comando, in un riquadro di 104 × 96 (bibbia §7).
//! Pochi pezzi uguali per tutte (foglio, righe, bollo) e un accento solo: la cosa che cambia.
use crate::geom::{rgba, Color, Rect};
use crate::icons::{draw_sym, Icons, Sym};
use crate::paint::Painter;
use crate::theme::Theme;

struct Figura<'a, 'b> {
    p: &'a mut Painter<'b>,
    ic: &'a mut Icons,
    r: Rect,
    th: &'a Theme,
}

impl Figura<'_, '_> {
    fn q(&self, x: i32, y: i32, w: i32, h: i32) -> Rect {
        let k = |v: i32| v * self.r.w / 104;
        Rect::new(self.r.x + k(x), self.r.y + k(y), k(x + w) - k(x), k(y + h) - k(y))
    }
    fn pieno(&mut self, x: i32, y: i32, w: i32, h: i32, rad: i32, c: Color) {
        let r = self.q(x, y, w, h);
        self.p.rrect(r, rad, c);
    }
    /// Un foglio di carta; `vivo` è quello di cui si parla.
    fn foglio(&mut self, x: i32, y: i32, w: i32, h: i32, vivo: bool) {
        let (r, th) = (self.q(x, y, w, h), self.th);
        self.p.rrect(r, 4, th.window);
        self.p.stroke(r, 4, if vivo { 2 } else { 1 }, if vivo { th.accent } else { rgba(th.text, 60) });
    }
    /// Righe di testo larghe `ws`, una ogni 9 punti; `viva` è quella che cambia.
    fn righe(&mut self, x: i32, y: i32, ws: &[i32], viva: usize) {
        for (k, &w) in ws.iter().enumerate() {
            let c = if k == viva { self.th.accent } else { rgba(self.th.text, 56) };
            self.pieno(x, y + k as i32 * 9, w, 3, 1, c);
        }
    }
    fn segno(&mut self, s: Sym, x: i32, y: i32, l: i32, c: Color) {
        let r = self.q(x, y, l, l);
        draw_sym(self.p, self.ic, s, r, c);
    }
    /// Il bollo in basso a destra: il segno del comando sul tondo di luce.
    fn bollo(&mut self, s: Sym, c: Color) {
        let r = self.q(62, 58, 28, 28);
        self.p.circle(r.cx(), r.cy(), r.w / 2, c);
        self.segno(s, 69, 65, 14, self.th.window);
    }
    /// Una finestra in piccolo coi suoi tre cerchi.
    fn finestra(&mut self) {
        self.foglio(12, 18, 80, 60, false);
        for k in 0..3 {
            self.pieno(17 + k * 6, 23, 4, 4, 2, rgba(self.th.text, 70));
        }
    }
}

/// La figura del comando `nome` (voce di `verbs.rs`) o, se non ne ha una sua, il foglio col bollo del suo
/// segno. Falso se non c'è niente da disegnare.
pub fn figura(p: &mut Painter, ic: &mut Icons, r: Rect, nome: &str, sym: Option<Sym>, th: &Theme) -> bool {
    let (luce, velo, grigio) = (th.accent, rgba(th.accent, 70), rgba(th.text, 40));
    let mut f = Figura { p, ic, r, th };
    match nome {
        "Indietro" | "Avanti" => {
            let v = nome == "Avanti";
            f.foglio(12, 16, 36, 46, !v);
            f.righe(18, 25, &[24, 18, 22], 9);
            f.foglio(56, 16, 36, 46, v);
            f.righe(62, 25, &[20, 24, 14], 9);
            f.segno(if v { Sym::Forward } else { Sym::Back }, 44, 68, 16, luce);
        }
        "Dividi la vista" | "Dividi" => {
            f.finestra();
            f.pieno(51, 31, 2, 43, 1, luce);
            f.pieno(17, 32, 30, 42, 3, velo);
            f.pieno(57, 32, 30, 42, 3, velo);
        }
        "Barra laterale" | "Ispettore" | "Pannello sotto" | "Terminale" => {
            f.finestra();
            let (z, resto) = match nome {
                "Barra laterale" => ([16, 32, 22, 42], [42, 32, 46, 42]),
                "Ispettore" => ([66, 32, 22, 42], [16, 32, 46, 42]),
                _ => ([16, 57, 72, 17], [16, 32, 72, 21]),
            };
            f.pieno(resto[0], resto[1], resto[2], resto[3], 3, grigio);
            f.pieno(z[0], z[1], z[2], z[3], 3, luce);
        }
        "Zoom avanti" | "Zoom indietro" | "Ingrandisci" | "Ingrandisci miniature" | "Riduci miniature" => {
            let su = matches!(nome, "Zoom avanti" | "Ingrandisci" | "Ingrandisci miniature");
            f.foglio(20, 14, 64, 68, su);
            f.foglio(38, 34, 28, 30, !su);
            f.segno(if su { Sym::Plus } else { Sym::Minus }, 45, 42, 14, luce);
        }
        "Ruota" => {
            f.pieno(14, 34, 66, 40, 4, grigio);
            f.foglio(40, 14, 40, 60, true);
            f.segno(Sym::Rotate, 52, 36, 16, luce);
        }
        "Nuova scheda" => {
            f.foglio(12, 26, 80, 54, false);
            f.pieno(12, 16, 34, 13, 4, grigio);
            f.pieno(49, 16, 34, 13, 4, luce);
            f.segno(Sym::Plus, 43, 45, 18, luce);
        }
        "Icone" | "Compatta" | "Dettagli" => {
            f.finestra();
            for k in 0..if nome == "Compatta" { 8 } else { 6 } {
                match nome {
                    "Icone" => f.pieno(21 + k % 3 * 22, 34 + k / 3 * 20, 16, 14, 3, if k == 0 { luce } else { grigio }),
                    "Compatta" => f.pieno(17 + k / 4 * 37, 34 + k % 4 * 10, 32, 5, 2, if k == 0 { luce } else { grigio }),
                    _ => {
                        f.pieno(17, 33 + k * 7, 34, 4, 1, if k == 0 { luce } else { grigio });
                        f.pieno(57, 33 + k * 7, 12, 4, 1, grigio);
                        f.pieno(75, 33 + k * 7, 12, 4, 1, grigio);
                    }
                }
            }
        }
        "Oggi" => {
            f.foglio(14, 16, 76, 64, false);
            for k in 0..20 {
                let (x, y) = (21 + k % 5 * 13, 30 + k / 5 * 12);
                if k == 7 {
                    f.pieno(x - 3, y - 3, 13, 13, 6, th.seal);
                } else {
                    f.pieno(x, y, 7, 7, 3, grigio);
                }
            }
        }
        "Trova" | "Cerca" => {
            f.foglio(18, 12, 56, 72, false);
            f.righe(26, 22, &[40, 32, 40, 24, 36], 9);
            f.pieno(36, 38, 20, 7, 2, rgba(0xE8A33D, 150));
            f.bollo(Sym::Search, luce);
        }
        "Annulla" | "Ripeti" => {
            f.foglio(18, 12, 56, 72, false);
            f.righe(26, 22, &[40, 32, 40], 9);
            f.pieno(26, 49, 28, 3, 1, if nome == "Ripeti" { luce } else { velo });
            f.bollo(if nome == "Ripeti" { Sym::Redo } else { Sym::Undo }, luce);
        }
        _ => {
            let Some(s) = sym else { return false };
            f.foglio(18, 12, 56, 72, false);
            f.righe(26, 22, &[40, 32, 40, 24], 9);
            let via = matches!(nome, "Cestino" | "Sposta nel Cestino" | "Elimina" | "Svuota il Cestino");
            f.bollo(s, if via { th.seal } else { luce });
        }
    }
    true
}
