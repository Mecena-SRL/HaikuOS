//! Controlli comuni, secondo le scelte del configuratore: pulsante primario solo testo in
//! accento (q053), secondario grigio con bordo (q054), campo di ricerca con lente (q058),
//! switch a capsula (q062), slider a pollice tondo (q063), riga selezionata in accento (q068),
//! barra laterale e ispettore a isole (21/12/2026), scrollbar overlay sottile (q071).
use crate::geom::*;
use crate::icons::{draw_sym, Icons, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use crate::theme::Theme;
use alloc::string::String;

pub fn button(p: &mut Painter, r: Rect, label: &str, primary: bool, th: &Theme) {
    if primary {
        p.rrect(r, r.h / 2, th.accent);
        p.text_center(r, th.fs, label, rgb(0xFFFFFF), Weight::Bold);
    } else {
        p.rrect(r, r.h / 2, th.control);
        p.stroke(r, r.h / 2, 1, th.sep);
        p.text_center(r, th.fs, label, th.text, Weight::Regular);
    }
}

pub fn icon_button(p: &mut Painter, ic: &mut Icons, r: Rect, s: Sym, active: bool, th: &Theme) {
    if active {
        p.rrect(r, r.h / 2, th.sel_soft);
    }
    let k = r.h * 55 / 100;
    draw_sym(p, ic, s, r.centered(k, k), if active { th.text } else { th.text2 });
}

/// Controllo segmentato a icone. Ritorna i rettangoli dei segmenti tramite `seg_rect`.
pub fn segmented(p: &mut Painter, ic: &mut Icons, r: Rect, items: &[Sym], sel: usize, th: &Theme) {
    // Piatto (Ivan 21/12/2026): capsula di carta col filo, la scelta è una capsula di luce piena.
    p.rrect(r, r.h / 2, th.control);
    p.stroke(r, r.h / 2, 1, th.sep);
    for (i, s) in items.iter().enumerate() {
        let sr = seg_rect(r, items.len(), i);
        if i == sel {
            p.rrect(sr.inset(2), sr.inset(2).h / 2, th.accent);
        }
        let k = r.h * 50 / 100;
        draw_sym(p, ic, *s, sr.centered(k, k), if i == sel { th.on(th.accent) } else { th.text });
    }
}

pub fn seg_rect(r: Rect, n: usize, i: usize) -> Rect {
    let w = r.w / n.max(1) as i32;
    Rect::new(r.x + w * i as i32, r.y, w, r.h)
}

pub fn search_field(p: &mut Painter, ic: &mut Icons, r: Rect, text: &str, focus: bool, placeholder: &str, th: &Theme) {
    p.rrect(r, r.h / 2, th.sel_soft);
    if focus {
        p.stroke(r.inset(-2), r.h / 2 + 2, 2, fade(th.accent, 140));
    }
    let k = r.h * 50 / 100;
    draw_sym(p, ic, Sym::Search, Rect::new(r.x + r.h / 3, r.y + (r.h - k) / 2, k, k), th.text2);
    let tx = r.x + r.h / 3 + 4 + k;
    let ty = r.y + (r.h - th.fs * 5 / 4) / 2;
    if text.is_empty() {
        p.text_fit(tx, ty, th.fs, placeholder, th.text3, r.w - k - 16, Weight::Regular);
    } else {
        let w = p.text_fit(tx, ty, th.fs, text, th.text, r.w - k - 16, Weight::Regular);
        if focus {
            p.fill(Rect::new(tx + w + 1, r.y + 4, 1, r.h - 8), th.accent);
        }
    }
}

pub fn toggle(p: &mut Painter, r: Rect, on: bool, th: &Theme) {
    let r = Rect::new(r.x, r.y + (r.h - 20) / 2, 34, 20);
    // Piatto, senza ombre: spento carta col filo e pomo grigio, acceso luce piena e pomo bianco.
    p.rrect(r, 10, if on { th.accent } else { th.control });
    if !on {
        p.stroke(r, 10, 1, th.sep);
    }
    let kx = if on { r.r() - 16 } else { r.x + 4 };
    p.circle(kx + 6, r.y + 10, 6, if on { th.on(th.accent) } else { th.text3 });
}

/// Slider: `v` 0..=1000.
pub fn slider(p: &mut Painter, r: Rect, v: i32, th: &Theme) {
    let cy = r.cy();
    let tr = Rect::new(r.x, cy - 2, r.w, 4);
    // Piatto: traccia incavata col filo, parte piena di luce, pomo di luce con l'anello di carta.
    p.rrect(tr, 2, th.field);
    p.stroke(tr, 2, 1, th.sep);
    let x = r.x + r.w * v.clamp(0, 1000) / 1000;
    p.rrect(Rect::new(r.x, cy - 2, x - r.x, 4), 2, th.accent);
    p.circle(x, cy, 11, th.window);
    p.circle(x, cy, 8, th.accent);
}

pub fn slider_value(r: Rect, x: i32) -> i32 {
    ((x - r.x) * 1000 / r.w.max(1)).clamp(0, 1000)
}

// ------------------------------------------------------------ barra laterale e ispettore

/// Barra laterale (a sinistra, per spostarsi) e ispettore (a destra, su ciò che è scelto, sempre con
/// la ×): isole di carta staccate `ISOLA` punti dai bordi del foglio, con gli angoli concentrici ai
/// suoi (21/12/2026). Larghezze delle colonne: l'isola sta `ISOLA` punti dentro da ogni lato.
pub use crate::stile::{ISOLA, ISPETTORE, LATO};

/// Disegna l'isola nella colonna `col` e la restituisce.
pub fn isola(p: &mut Painter, col: Rect, th: &Theme) -> Rect {
    let r = col.inset(ISOLA);
    p.rrect(r, th.radius, th.sidebar | 0xFF00_0000);
    r
}

/// Titolo di un gruppo: occhiello maiuscolo del colore della luce (manuale §3).
pub fn occhiello(p: &mut Painter, x: i32, y: i32, w: i32, s: &str, th: &Theme) {
    p.text_fit(x, y, th.fs_small, &s.to_uppercase(), th.accent, w, Weight::Bold);
}

/// Fondo di una riga: pillola d'accento se scelta, velo se sotto il puntatore. Restituisce l'inchiostro.
pub fn riga(p: &mut Painter, r: Rect, sel: bool, hot: bool, th: &Theme) -> Color {
    // Righe alte (due righe di testo): lo stesso angolo di una riga sola.
    let k = r.h.min(th.row_h + 2) / 2;
    // Col foglio dietro la riga scelta è morbida: velo di luce, parole di luce (bibbia).
    if sel && p.dietro {
        p.rrect(r, k, fade(th.accent, 28));
        return th.accent;
    }
    if sel {
        p.rrect(r, k, th.accent);
        return th.on(th.accent);
    }
    if hot {
        p.rrect(r, k, fade(th.accent, 28));
    }
    th.text
}

/// × dell'ispettore, in alto a destra dell'isola `r`: restituisce dove cliccarla.
pub fn chiudi(p: &mut Painter, ic: &mut Icons, r: Rect, th: &Theme) -> Rect {
    let x = Rect::new(r.r() - 32, r.y + 10, 22, 22);
    p.circle(x.cx(), x.cy(), 11, th.sel_soft);
    draw_sym(p, ic, Sym::Close, x.inset(6), th.text2);
    x
}

/// Campo dell'ispettore: etichetta piccola sopra il valore. Restituisce dove va il campo dopo.
pub fn campo(p: &mut Painter, x: i32, y: i32, w: i32, label: &str, value: &str, th: &Theme) -> i32 {
    p.text_fit(x, y, th.fs_small, label, th.text3, w, Weight::Regular);
    p.text_fit(x, y + th.fs_small + 4, th.fs, value, th.text, w, Weight::Regular);
    y + th.fs_small + th.fs + 16
}

/// Scrollbar overlay: `total` e `view` in punti, `off` lo scorrimento.
pub fn scrollbar(p: &mut Painter, r: Rect, total: i32, view: i32, off: i32, th: &Theme) {
    if total <= view || view <= 0 {
        return;
    }
    let h = (r.h * view / total).max(24);
    let y = r.y + (r.h - h) * off / (total - view).max(1);
    p.rrect(Rect::new(r.r() - 7, y, 5, h), 3, if th.dark { rgba(0xFFFFFF, 90) } else { rgba(0x000000, 80) });
}

pub fn checkbox(p: &mut Painter, ic: &mut Icons, r: Rect, on: bool, th: &Theme) {
    let b = Rect::new(r.x, r.y + (r.h - 16) / 2, 16, 16);
    if on {
        p.rrect(b, 3, th.accent);
        draw_sym(p, ic, Sym::Check, b.inset(3), rgb(0xFFFFFF));
    } else {
        p.rrect(b, 3, th.control);
        p.stroke(b, 3, 1, th.sep);
    }
}

pub fn radio(p: &mut Painter, r: Rect, on: bool, th: &Theme) {
    let (cx, cy) = (r.x + 8, r.cy());
    if on {
        p.circle(cx, cy, 8, th.accent);
        p.circle(cx, cy, 3, rgb(0xFFFFFF));
    } else {
        p.circle(cx, cy, 8, th.control);
        p.ring(cx, cy, 8, 1, th.sep);
    }
}

/// Riquadro raggruppato (stile pannelli delle impostazioni).
/// Gruppo di righe: un foglio appena più scuro della carta, angoli di 6 punti (Carta e luce).
pub fn group(p: &mut Painter, r: Rect, th: &Theme) {
    p.rrect(r, 8, th.sidebar | 0xFF00_0000);
}

/// Campo di testo con cursore. Gestisce i tasti di modifica comuni.
#[derive(Clone, Default, Debug)]
pub struct TextField {
    pub text: String,
    /// Indice del cursore in caratteri.
    pub cur: usize,
    /// Àncora della selezione: il testo scelto sta tra `anc` e `cur` (Maiusc+frecce, Maiusc+clic, doppio clic).
    pub anc: Option<usize>,
}

impl TextField {
    pub fn new(s: &str) -> TextField {
        TextField { text: s.into(), cur: s.chars().count(), anc: None }
    }
    pub fn set(&mut self, s: &str) {
        self.text = s.into();
        self.cur = s.chars().count();
        self.anc = None;
    }
    fn byte(&self, i: usize) -> usize {
        self.text.char_indices().nth(i).map_or(self.text.len(), |(b, _)| b)
    }
    /// Il tratto scelto, in caratteri (vuoto = nessuno).
    pub fn scelta(&self) -> Option<(usize, usize)> {
        self.anc.filter(|&a| a != self.cur).map(|a| (a.min(self.cur), a.max(self.cur)))
    }
    /// Il testo scelto.
    pub fn scelto(&self) -> Option<String> {
        self.scelta().map(|(a, b)| self.text[self.byte(a)..self.byte(b)].into())
    }
    /// Toglie il tratto scelto; vero se c'era.
    fn taglia(&mut self) -> bool {
        let Some((a, b)) = self.scelta() else { return false };
        let (ba, bb) = (self.byte(a), self.byte(b));
        self.text.replace_range(ba..bb, "");
        (self.cur, self.anc) = (a, None);
        true
    }
    /// Inizio della parola prima di `i`, e fine di quella dopo.
    fn parola(&self, i: usize, avanti: bool) -> usize {
        let v: alloc::vec::Vec<char> = self.text.chars().collect();
        let w = |c: char| c.is_alphanumeric() || c == '_';
        let mut i = i.min(v.len());
        if avanti {
            while i < v.len() && !w(v[i]) { i += 1 }
            while i < v.len() && w(v[i]) { i += 1 }
        } else {
            while i > 0 && !w(v[i - 1]) { i -= 1 }
            while i > 0 && w(v[i - 1]) { i -= 1 }
        }
        i
    }
    /// Clic a `x` dentro `r`: mette il cursore; Maiusc allarga la scelta, il doppio clic prende la
    /// parola, il triplo tutta la riga.
    /// Il tondo × che cancella tutto, a destra dentro il campo: c'è solo se c'è testo.
    pub fn cancella(&self, r: Rect) -> Option<Rect> {
        (!self.text.is_empty()).then(|| {
            let k = (r.h - 10).clamp(12, 20);
            Rect::new(r.r() - k - (r.h - k) / 2, r.y + (r.h - k) / 2, k, k)
        })
    }
    /// Vero se il clic ha toccato la ×: il testo è stato cancellato tutto.
    pub fn click(&mut self, p: &mut Painter, r: Rect, x: i32, shift: bool, clicks: u32, th: &Theme) -> bool {
        if let Some(c) = self.cancella(r).filter(|c| x >= c.x - 2) {
            let _ = c;
            self.set("");
            return true;
        }
        let pad = (r.h / 3).max(6);
        let mut i = 0;
        for k in 0..=self.text.chars().count() {
            let pre: String = self.text.chars().take(k).collect();
            if r.x + pad + p.text_w(th.fs, &pre) <= x + 3 { i = k } else { break }
        }
        match clicks {
            0 | 1 => {
                if shift { self.anc.get_or_insert(self.cur); } else { self.anc = None }
                self.cur = i;
            }
            2 => (self.anc, self.cur) = (Some(self.parola(i, false)), self.parola(i, true)),
            _ => (self.anc, self.cur) = (Some(0), self.text.chars().count()),
        }
        false
    }
    /// Ritorna true se il tasto ha modificato il testo o il cursore.
    pub fn key(&mut self, k: Key, m: Mods) -> bool {
        let n = self.text.chars().count();
        // Spostamenti: con Maiusc allargano la scelta, senza la chiudono.
        let vai = |s: &mut TextField, to: usize| {
            if m.shift { s.anc.get_or_insert(s.cur); } else { s.anc = None }
            s.cur = to;
        };
        match k {
            Key::Char(c) if m.cmd() && matches!(c, 'a' | 'A') => (self.anc, self.cur) = (Some(0), n),
            Key::Char(c) if !m.cmd() => {
                self.taglia();
                let b = self.byte(self.cur);
                self.text.insert(b, c);
                self.cur += 1;
            }
            Key::Backspace if self.taglia() => {}
            // Alt+Backspace (Mac) o Ctrl+Backspace (PC): la parola prima; Super: tutto fino all'inizio.
            Key::Backspace if self.cur > 0 && (m.alt || m.ctrl) && !m.sup => {
                let (a, b) = (self.parola(self.cur, false), self.cur);
                (self.anc, self.cur) = (Some(a), b);
                self.taglia();
            }
            Key::Delete if self.cur < n && (m.alt || m.ctrl) && !m.sup => {
                let (a, b) = (self.cur, self.parola(self.cur, true));
                (self.anc, self.cur) = (Some(b), a);
                self.taglia();
            }
            Key::Backspace if self.cur > 0 => {
                if m.cmd() || m.alt {
                    let b = self.byte(self.cur);
                    self.text.replace_range(..b, "");
                    self.cur = 0;
                } else {
                    let b = self.byte(self.cur - 1);
                    self.text.remove(b);
                    self.cur -= 1;
                }
            }
            Key::Delete if self.taglia() => {}
            Key::Delete if self.cur < n => {
                let b = self.byte(self.cur);
                self.text.remove(b);
            }
            Key::Left if m.cmd() || m.alt => { let t = self.parola(self.cur, false); vai(self, t) }
            Key::Right if m.cmd() || m.alt => { let t = self.parola(self.cur, true); vai(self, t) }
            Key::Left => {
                let t = match self.scelta() { Some((a, _)) if !m.shift => a, _ => self.cur.saturating_sub(1) };
                vai(self, t)
            }
            Key::Right => {
                let t = match self.scelta() { Some((_, b)) if !m.shift => b, _ => (self.cur + 1).min(n) };
                vai(self, t)
            }
            Key::Home => vai(self, 0),
            Key::End => vai(self, n),
            _ => return false,
        }
        true
    }

    pub fn draw(&self, p: &mut Painter, r: Rect, focus: bool, th: &Theme) {
        p.rrect(r, r.h / 2, th.field);
        p.stroke(r, r.h / 2, if focus { 2 } else { 1 }, if focus { th.accent } else { th.sep });
        let ty = r.y + (r.h - th.fs * 5 / 4) / 2;
        let old = p.clip_to(r.inset(2));
        let pad = (r.h / 3).max(6);
        let x_of = |p: &mut Painter, k: usize| r.x + pad + p.text_w(th.fs, &self.text.chars().take(k).collect::<String>());
        // La scelta: velo di luce (col fuoco più denso), sotto il testo.
        if let Some((a, b)) = self.scelta() {
            let (xa, xb) = (x_of(p, a), x_of(p, b));
            p.fill(Rect::new(xa, r.y + 4, xb - xa, r.h - 8), fade(th.accent, if focus { 64 } else { 36 }));
        }
        p.text(r.x + pad, ty, th.fs, &self.text, th.text);
        if let Some(c) = self.cancella(r) {
            p.circle(c.cx(), c.cy(), c.w / 2, th.sel_soft);
            draw_sym_plain(p, c, th);
        }
        if focus {
            let cx = x_of(p, self.cur);
            p.fill(Rect::new(cx, r.y + 4, 1, r.h - 8), th.accent);
        }
        p.restore(old);
    }
}

/// Avviso in basso con «Annulla» (i toast di GNOME), d'inchiostro sulla carta: ritorna il pulsante.
pub fn toast(p: &mut Painter, main: Rect, t: &str, th: &Theme) -> Rect {
    let w = (p.text_w(th.fs_small, t) + 130).min(main.w - 20);
    let tr = Rect::new(main.cx() - w / 2, main.b() - 48, w, 34);
    p.rrect(tr, tr.h / 2, fade(th.text, 240));
    p.text_fit(tr.x + 16, tr.y + (tr.h - th.fs_small * 5 / 4) / 2, th.fs_small, t, th.window, w - 124, Weight::Regular);
    let ub = Rect::new(tr.r() - 100, tr.y + 4, 92, tr.h - 8);
    p.rrect(ub, ub.h / 2, fade(th.window, 50));
    // «Annulla» qui è Undo, non Cancel: stessa parola in italiano.
    p.text_center(ub, th.fs_small, crate::lang::say("Annulla", "Undo"), th.window, Weight::Bold);
    ub
}

/// Come `toast` ma senza «Annulla», per ciò che non si disfa («Dettagli copiati»).
pub fn notice(p: &mut Painter, main: Rect, t: &str, th: &Theme) {
    let w = (p.text_w(th.fs_small, t) + 40).min(main.w - 20);
    let tr = Rect::new(main.cx() - w / 2, main.b() - 48, w, 34);
    p.rrect(tr, tr.h / 2, fade(th.text, 240));
    p.text_center(tr, th.fs_small, t, th.window, Weight::Regular);
}

/// Fuoco della tastiera su celle in ordine di lettura (griglie ed elenchi; console e PSP senza
/// puntatore). La prima freccia lo mostra, le altre lo muovono: su e giù alla riga vicina, nella
/// colonna più vicina. `None`: tasto non usato; `Some(Some(t))`: Invio su `t`.
pub fn focus<T: Copy>(kb: &mut Option<usize>, cells: &[(T, Rect)], k: Key, scroll: &mut i32, view: Rect, total: i32) -> Option<Option<T>> {
    let n = cells.len();
    let Some(i) = kb.filter(|_| n > 0).map(|i| i.min(n - 1)) else {
        *kb = (n > 0 && k != Key::Enter).then_some(0);
        return kb.map(|_| None);
    };
    let c = |j: usize| cells[j].1;
    let j = match k {
        Key::Enter => return Some(Some(cells[i].0)),
        Key::Left => i.saturating_sub(1),
        Key::Right => (i + 1).min(n - 1),
        _ => {
            let y = if k == Key::Down { (i..n).map(|j| c(j).y).find(|&y| y > c(i).y) } else { (0..i).rev().map(|j| c(j).y).find(|&y| y < c(i).y) };
            y.and_then(|y| (0..n).filter(|&j| c(j).y == y).min_by_key(|&j| (c(j).x - c(i).x).abs())).unwrap_or(i)
        }
    };
    let r = c(j);
    *kb = Some(j);
    *scroll = (*scroll + if r.y < view.y { r.y - view.y - 48 } else { (r.b() + 48 - view.b()).max(0) }).clamp(0, (total - view.h).max(0));
    Some(None)
}

#[cfg(test)]
mod campo_tests {
    use super::*;
    #[test]
    fn il_campo_sceglie_e_sostituisce() {
        let mut t = TextField::new("ciao mondo");
        let sh = Mods { shift: true, ..Mods::NONE };
        t.key(Key::Left, sh);
        t.key(Key::Left, sh);
        assert_eq!(t.scelto().as_deref(), Some("do"));
        t.key(Key::Char('X'), Mods::NONE);
        assert_eq!(t.text, "ciao monX");
        t.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
        assert_eq!(t.scelto().as_deref(), Some("ciao monX"));
        t.key(Key::Backspace, Mods::NONE);
        assert_eq!(t.text, "");
        t.set("uno due");
        t.key(Key::Left, Mods { ctrl: true, shift: true, ..Mods::NONE });
        assert_eq!(t.scelto().as_deref(), Some("due"));
    }
}

/// La × del tondo di cancellazione: due tratti, senza passare dalle icone (il campo non le ha).
fn draw_sym_plain(p: &mut Painter, c: Rect, th: &Theme) {
    let k = c.w / 4;
    for d in -k..=k {
        p.fill(Rect::new(c.cx() + d, c.cy() + d, 1, 1), th.text2);
        p.fill(Rect::new(c.cx() + d, c.cy() - d, 1, 1), th.text2);
    }
}

#[cfg(test)]
mod campo_parole_tests {
    use super::*;
    #[test]
    fn alt_cancella_la_parola() {
        let alt = Mods { alt: true, ..Mods::NONE };
        let mut t = TextField::new("uno due tre");
        t.key(Key::Backspace, alt);
        assert_eq!(t.text, "uno due ");
        t.key(Key::Left, alt);
        t.key(Key::Delete, alt);
        assert_eq!(t.text, "uno  ");
        assert!(t.cancella(Rect::new(0, 0, 100, 30)).is_some());
        t.set("");
        assert!(t.cancella(Rect::new(0, 0, 100, 30)).is_none());
    }
}
