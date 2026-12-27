//! Registra a finestra intera (docs/diapason.md §6): il brano in piccolo, la prova che nasce, sotto le altre da
//! evidenziare, e il tasto grande. Sono le stesse prove della cartella di una traccia, larghe una sezione per volta.
use super::facile::Quale;
use super::*;
use crate::banco::Banco;
use crate::geom::{fade, rgb};
use crate::icons::{draw_sym, Sym};
use crate::text::{Face, Weight};
use suite::diapason::segni::{ROSSO, VERDE};

/// La disposizione, e le tracce fra cui scegliere, da `TRACCE` in poi.
pub(super) const CANTA: u16 = 4747;
pub(super) const TRACCE: u16 = 4750;
pub(super) const FINE: u16 = 4849;
/// Quanto è alta una prova, e la banda dei colori in fondo.
pub(super) const FILA: i32 = 62;
pub(super) const BANDA: i32 = 20;
const TESTA: i32 = 62;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Cosa {
    /// Su quale traccia.
    Chi,
    /// Il colore da passare.
    Penna(u8),
    /// La riga grande: porta lì la testina.
    Qui,
    /// I colori di una prova: ci si passa sopra.
    Banda(u8),
    /// Una frase del testo: si riscrive, tirandola si sposta.
    Verso(usize),
    /// Dove una frase non c'è ancora.
    Frase(u32),
    /// Il testo intero, dagli appunti.
    Incolla,
}

pub(super) struct Canto {
    pub voto: u8,
    /// Quanto si sente il resto del brano mentre si registra, su cento.
    pub musica: u8,
    /// Di quanto sono scorse le prove.
    y: i32,
    /// Il più forte che è entrato da poco, e quando.
    picco: (f32, u32),
    /// Com'era la vista delle tracce: ingrandimento, da dove, scorsa, cartella aperta.
    era: Option<(i32, u32, i32, Option<usize>)>,
    /// La frase che si scrive: da dove, quanto è lunga, le parole.
    pub scrive: Option<(u32, u32, crate::ui::TextField)>,
    /// Quella su cui si è aperto il menu.
    pub verso: usize,
}

impl Default for Canto {
    fn default() -> Canto {
        Canto { voto: VERDE, musica: 100, y: 0, picco: (-120.0, 0), era: None, scrive: None, verso: 0 }
    }
}

impl Diapason {
    pub(super) fn canta_su(&self) -> bool {
        self.momento == 2
    }
    /// Si passa a un'altra disposizione: la vista delle tracce resta com'era.
    pub(super) fn va_a(&mut self, momento: u8) {
        let da = core::mem::replace(&mut self.momento, momento);
        if (da == 2) == (momento == 2) {
            return;
        }
        if momento == 2 {
            self.can.era = Some((self.zoom, self.x0, self.y0, self.aperta));
            self.can.y = 0;
            self.su_traccia(self.traccia);
        } else {
            self.frase_scritta();
            if let Some(v) = self.can.era.take() {
                (self.zoom, self.x0, self.y0, self.aperta) = v;
            }
            if !self.presa.su {
                self.dal_vivo(false);
            }
        }
        self.forme.get_mut().clear();
    }
    /// Uno strumento risponde subito; un microfono si apre solo quando si registra.
    pub(super) fn su_traccia(&mut self, t: usize) {
        if self.presa.su || t >= self.song.tracks.len() {
            return;
        }
        self.traccia = t;
        self.scelti.clear();
        self.dal_vivo(!suona::canta(&self.song, t));
    }
    pub(super) fn voci_canta(&self) -> Vec<MenuItem> {
        let mut v: Vec<MenuItem> = self.song.tracks.iter().enumerate().take((FINE - TRACCE) as usize).map(|(i, t)| MenuItem::vera(t.name.clone(), TRACCE + i as u16).on(i == self.traccia)).collect();
        v.extend([MenuItem::sep(), MenuItem::new("Nuova traccia di voce", "", NUOVA + 8), MenuItem::new("Nuova chitarra dal vivo", "", NUOVA + 9)]);
        v
    }
    /// A finestra intera si ripete quello che si vede.
    pub(super) fn gira_pagina(&mut self) {
        if self.canta_su() && core::mem::take(&mut self.song.cycle_on) {
            let ((da, a), bar) = (self.pagina(), self.song.bar());
            (self.song.cycle, self.song.cycle_on) = ((da / bar, a / bar), true);
            (self.motore.vecchio, self.modificato) = (true, true);
        }
    }
    /// Le battute che si vedono: la sezione, o otto per volta se è lunga; il ciclo, se gira.
    pub(super) fn pagina(&self) -> (u32, u32) {
        let (s, bar) = (&self.song, self.song.bar());
        let prima = self.presa.su && (self.presa.fin.is_some() || self.testina < self.presa.da);
        let b = if prima { self.presa.da } else { self.testina } / bar;
        let (da, n) = if s.cycle_on && (s.cycle.0..s.cycle.1).contains(&b) {
            (s.cycle.0, s.cycle.1 - s.cycle.0)
        } else {
            s.markers.iter().find(|m| (m.at..m.at + m.len).contains(&b)).map_or((b / 8 * 8, 8), |m| (m.at, m.len))
        };
        let (da, n) = if n > 12 { (da + (b - da) / 8 * 8, 8.min(n - (b - da) / 8 * 8)) } else { (da, n) };
        (da * bar, (da + n.max(1)) * bar)
    }

    pub(super) fn giu_canta(&mut self, cx: &Ctx, z: Cosa, r: Rect, x: i32) {
        match z {
            Cosa::Chi => self.chiede = Some(Chiede::Menu(self.voci_canta(), r.x, r.b() + 4)),
            Cosa::Penna(v) => self.can.voto = v,
            Cosa::Qui if !self.presa.su => {
                let q = self.song.beat();
                self.vai(self.tick_di(x).max(0) as u32 / q * q);
            }
            Cosa::Qui => {}
            Cosa::Verso(i) => self.giu_verso(i, x),
            Cosa::Frase(at) => self.scrivi_frase(at, 2 * self.song.bar()),
            Cosa::Incolla => self.incolla_parole(cx, self.pagina().0),
            Cosa::Banda(n) => {
                let t = self.tick_di(x).max(0) as u32;
                self.gesto = Gesto::Penna { n, da: t, a: t };
            }
        }
    }
    /// Il tratto sotto la penna: tutto il blocco se la mano è ferma, se no le parole o i movimenti che ha passato.
    fn passata(&self, n: u8, da: u32, a: u32) -> Option<segna::Tratto> {
        let t = self.traccia;
        let g = self.song.tracks.get(t)?.prove.get(n as usize - 1)?.iter().find(|g| (g.at..g.end()).contains(&da))?;
        let mov = self.song.beat();
        let (x, y) = if da.abs_diff(a) < mov / 4 {
            // Un clic prende la frase intera.
            let frase = self.song.versi.iter().map(|v| (v.at, v.end()));
            frase.chain(self.song.blocchi(t)).find(|b| (b.0..b.1).contains(&da))?
        } else if let (Some(x), Some(y)) = (self.parola_a(da.min(a)), self.parola_a(da.max(a))) {
            (x.0, y.1)
        } else {
            (da.min(a) / mov * mov, da.max(a).div_ceil(mov) * mov)
        };
        Some((n, x.max(g.at), y.min(g.end())))
    }
    pub(super) fn su_penna(&mut self, n: u8, da: u32, a: u32) {
        if let Some(q) = self.passata(n, da, a) {
            self.colora(self.traccia, q, self.can.voto);
        }
    }
    pub(super) fn rotella_canta(&mut self, d: i32) {
        self.can.y -= d * 8;
    }

    // ------------------------------------------------------------ il disegno

    pub(super) fn disegna_canta(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let t = self.viva();
        let m = if r.w >= 900 { 40 } else { 16 };
        let r = Rect::new(r.x + m, r.y, r.w - 2 * m, r.h);
        self.testa_canta(cx, p, b, Rect::new(r.x, r.y, r.w, TESTA), t);
        let capo = if r.w >= 700 { 110 } else { 80 };
        // Dove c'è poco posto si stringe ciò che sta intorno alle prove.
        let largo = r.h >= 700;
        let base = if largo { 124 } else { 92 };
        let c = Rect::new(r.x + capo, r.y + TESTA, r.w - capo, r.h - TESTA - base);
        self.base_canta(p, b, Rect::new(r.x, r.b() - base, r.w, base), t);
        if t >= self.song.tracks.len() {
            return;
        }
        self.aperta = Some(t);
        // Qui si lavora sulle prove: nessun pezzo resta scelto senza che si veda.
        self.scelti.clear();
        // La vista delle tracce, larga questa pagina.
        let (da, a) = self.pagina();
        (self.corsie, self.x0) = (c, da);
        self.zoom = (c.w as i64 * 64 * self.song.bar() as i64 / (a - da) as i64) as i32;
        let alto = if largo { 88 } else if c.h >= 330 { 62 } else { 0 };
        if alto > 0 {
            self.in_piccolo(p, b, Rect::new(c.x, c.y, c.w, alto), t, (da, a));
        }
        let y = c.y + alto + if largo { 22 } else if alto > 0 { 12 } else { 0 };
        let parole = if self.con_testo(t) && c.b() - y >= 260 { 52 } else { 0 };
        let grande = ((c.b() - y - parole) * 2 / 5).clamp(64, 158);
        let nasce = self.presa.su;
        let voce = self.e_voce(t);
        let unica = if voce { "Voce unica" } else { "Traccia unica" };
        let vecchia = p.clip_to(Rect::new(r.x, y, r.w, c.b() - y));
        let q = Rect::new(c.x, y, c.w, grande);
        self.corsie = Rect::new(c.x, y, c.w, c.b() - y);
        self.zone.push((q, Zona::Canta(Cosa::Qui)));
        let nome = |p: &mut Painter, y: i32, h: i32, s: &str, forte: bool| b.testo(p, Rect::new(r.x, y, capo - 8, h), 1, s, if forte { b.ink } else { b.ink2 }, forte);
        let bar = self.song.bar();
        let battute = |p: &mut Painter, q: Rect| (da / bar..a / bar).skip(1).for_each(|n| p.fill(Rect::new(self.x_di(n * bar), q.y, 1, q.h), if n % 4 == 0 { b.linea } else { b.riga }));
        p.rrect(q, 6, b.incavo);
        battute(p, q);
        let mut zone = Vec::new();
        let mut y = q.b() + 8;
        if parole > 0 {
            self.parole_grandi(cx, p, b, Rect::new(c.x, y, c.w, parole - 6));
            y += parole;
        }
        if nasce {
            nome(p, q.y, q.h - 18, "Prova nuova", true);
            b.testo(p, Rect::new(r.x, q.cy() - 2, capo, 20), 1, "adesso", b.sigillo, false);
            // Davanti alla testina, in grigio, ciò che c'è già.
            let dopo = p.clip_to(Rect::new(self.x_di(self.testina.max(self.presa.da)), q.y, c.w, q.h));
            for (i, g) in self.song.tracks[t].regions.iter().enumerate().filter(|(_, g)| g.at < a && da < g.end()) {
                self.note_di(p, (t, i), g, Rect::new(self.x_di(g.at), q.y + 4, self.x_di(g.end()) - self.x_di(g.at) - 1, q.h - 8), b.linea, false);
            }
            p.restore(dopo);
            if let Some(g) = self.nasce() {
                let x = self.x_di(g.at);
                self.nato(p, b, Rect::new(x, q.y, (self.x_di(g.end()) - x).max(2), q.h), &g);
            }
            if !self.song.tracks[t].prove.is_empty() && c.b() - y >= 3 * FILA + FILA / 2 {
                nome(p, y, FILA - 6, unica, false);
                self.pezzi(p, b, t, Rect::new(c.x, y, c.w, FILA - 6), &mut Vec::new(), &mut Vec::new());
                y += FILA;
            }
        } else {
            nome(p, q.y, q.h, unica, true);
            let mut tutte = Vec::new();
            self.pezzi(p, b, t, q, &mut tutte, &mut Vec::new());
            zone.extend(tutte.into_iter().filter(|z| matches!(z.1, Zona::Quale(_))));
        }
        // Le prove, dall'ultima.
        let righe = self.file(t).len() as i32 * FILA;
        self.can.y = self.can.y.clamp(0, (righe - (c.b() - y)).max(0));
        self.corsie = Rect::new(c.x, y, c.w, c.b() - y);
        let sotto = p.clip_to(Rect::new(r.x, y, r.w, c.b() - y));
        self.cartella(p, b, t, capo, Rect::new(r.x, y - self.can.y, r.w, 0), &mut zone);
        p.restore(sotto);
        zone.iter_mut().filter(|z| !matches!(z.1, Zona::Quale(_))).for_each(|z| z.0 = z.0.intersect(&Rect::new(r.x, y, r.w, c.b() - y)));
        self.zone.extend(zone);
        if righe == 0 && !nasce && self.song.tracks[t].regions.is_empty() {
            p.center_ex(q, b.t[2], if voce { "Premi il tasto rosso e canta" } else { "Premi il tasto rosso e suona" }, b.ink3, Face::Ui, Weight::Regular);
        }
        let x = self.x_di(self.testina);
        if (c.x..c.r()).contains(&x) {
            p.fill(Rect::new(x, q.y, 1, y.max(q.b()) + righe.min(c.b() - y) - q.y), b.ink);
            p.rrect(Rect::new(x - 4, q.y - 2, 9, 9), 3, b.ink);
        }
        p.restore(vecchia);
    }

    /// Chi si registra, se si sente bene, e i tre colori.
    fn testa_canta(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect, t: usize) {
        let (nome, aspetto) = self.song.tracks.get(t).map_or((None, (Sym::Voce, b.ink3)), |k| (Some(k.name.clone()), vista::aspetto(k)));
        draw_sym(p, cx.icons, aspetto.0, Rect::new(r.x, r.cy() - 9, 18, 18), aspetto.1);
        let di = nome.as_deref().unwrap_or(crate::lang::tr("Scegli che cosa registrare"));
        let w = p.width_raw(b.t[2] + 1, di, Face::Ui, Weight::Bold).min(r.w / 3);
        p.fit_raw(r.x + 28, r.cy() - 10, b.t[2] + 1, di, b.ink, w + 2, Face::Ui, Weight::Bold);
        draw_sym(p, cx.icons, Sym::ChevronDown, Rect::new(r.x + 34 + w, r.cy() - 5, 10, 10), b.ink3);
        self.zone.push((Rect::new(r.x, r.y + 12, w + 48, r.h - 24), Zona::Canta(Cosa::Chi)));
        let mut x = r.x + w + 76;
        // Da destra i colori: quello acceso è ciò che si passa sulle prove.
        let c = Rect::new(r.r() - 3 * 34, r.cy() - 13, 3 * 34, 26);
        for (i, v) in (ROSSO..=VERDE).rev().enumerate() {
            let q = Rect::new(c.x + 34 * i as i32, c.y, 32, c.h);
            if self.can.voto == v || p.tocco(q) > 0 {
                p.rrect(q, 7, if self.can.voto == v { b.viva } else { b.riga });
                p.stroke(q, 7, 1, if self.can.voto == v { b.forte } else { b.linea });
            }
            segna::banda(p, b, q.centered(16, 14), v, false);
            p.nome(q, &format!("{} · {v}", crate::lang::tr(segna::NOMI[v as usize - 1])));
            self.zone.push((q, Zona::Canta(Cosa::Penna(v))));
        }
        // Quanto è forte ciò che entra, a parole: il più forte dell'ultimo secondo e mezzo.
        let l = if self.dita.su { self.dita.livello[0].max(self.dita.livello[1]) } else { -120.0 };
        if l >= self.can.picco.0 || self.prima.wrapping_sub(self.can.picco.1) > 1500 {
            self.can.picco = (l, self.prima);
        }
        let voce = self.song.tracks.get(t).is_some_and(|_| suona::canta(&self.song, t));
        let (dice, col) = match self.can.picco.0 {
            _ if self.dita.sordo && nome.is_some() => (if voce { "Nessun microfono" } else { "Nessuna scheda audio" }, b.ambra),
            _ if !self.dita.su || !voce => return,
            l if l > -1.5 => ("Troppo forte: allontanati un poco", b.ambra),
            l if l > -24.0 => ("Il volume è giusto", b.ink2),
            l if l > -50.0 => ("Un po' piano: avvicinati", b.ink2),
            _ => ("Non sento niente", b.ink3),
        };
        if self.dita.su {
            b.misura(p, Rect::new(x, r.y, 130, r.h), l, b.linea);
            x += 144;
        }
        if x < c.x - 60 {
            b.testo(p, Rect::new(x, r.y, c.x - 12 - x, r.h), 1, dice, col, false);
        }
    }

    /// Il brano intero, il riquadro di dove si è, e sotto il colore migliore di ogni blocco: vuoto è da rifare.
    fn in_piccolo(&mut self, p: &mut Painter, b: &Banco, r: Rect, t: usize, (da, a): (u32, u32)) {
        let q = Rect::new(r.x, r.y, r.w, r.h - 14);
        self.volume_brano(p, b, q);
        let fine = self.fine_brano() as i64;
        let x_di = |t: u32| q.x + ((t as i64).min(fine) * q.w as i64 / fine) as i32;
        let segni = &self.song.tracks[t].segni;
        for (x, y) in self.song.blocchi(t).into_iter().filter(|_| !segni.is_empty()) {
            let m = x + (y - x) / 2;
            let v = segni.iter().filter(|s| s.da <= m && m < s.a).map(|s| s.voto).max().unwrap_or(0);
            let z = Rect::new(x_di(x) + 1, r.b() - 10, (x_di(y) - x_di(x) - 2).max(2), 6);
            if v > 0 { segna::segno(p, b, z, v) } else { p.stroke(z, 2, 1, b.forte) }
        }
        let z = Rect::new(x_di(da), r.y, (x_di(a) - x_di(da)).max(8), r.h);
        p.rrect(z, 5, fade(b.accento, 40));
        p.stroke(z, 5, 2, b.accento);
    }

    /// In fondo: quanto ci si sente, il tasto grande, e quante frasi mancano.
    fn base_canta(&mut self, p: &mut Painter, b: &Banco, r: Rect, t: usize) {
        let d = r.h.min(116) - 32;
        let grande = Rect::new(r.cx() - d / 2, r.cy() - d / 2, d, d);
        let (su, si) = (self.presa.su, t < self.song.tracks.len());
        if si {
            p.stroke(grande, d / 2, 2, b.sigillo);
            let dentro = grande.inset(if p.tocco(grande) > 0 && !su { 4 } else { 6 });
            p.rrect(dentro, dentro.w / 2, b.sigillo);
            match self.motore.contando(&self.song) {
                Some(n) if su => p.center_ex(grande, d * 2 / 5, &format!("{n}"), rgb(0xFFFFFF), Face::Ui, Weight::Bold),
                _ if su => p.rrect(grande.centered(24, 24), 5, rgb(0xFFFFFF)),
                _ => {}
            }
            p.nome(grande, if su { "Smetti di registrare · R" } else { "Registra · R" });
            self.zone.push((grande, Zona::Voce(REGISTRA)));
        }
        let mut x = r.x;
        for (nome, che, v) in [("Tu", Quale::Tu, self.song.tracks.get(t).map_or(0.0, |k| k.vol as f32 / 100.0)), ("La musica", Quale::Musica, self.can.musica as f32 / 100.0)] {
            let w = p.text_w(b.t[2], nome);
            if !si || x + w + 14 + 110 > grande.x - 16 {
                break;
            }
            b.testo(p, Rect::new(x, r.y, w + 4, r.h), 2, nome, b.ink, false);
            let q = Rect::new(x + w + 14, r.cy() - 16, 110, 32);
            b.cursa(p, q, v);
            if che == Quale::Musica {
                p.nome(q, "Solo mentre registri: il brano resta com'è");
            }
            self.zone.push((q, Zona::Faci(facile::Cosa::Corsa(che))));
            x = q.r() + 36;
        }
        if !si || self.song.tracks[t].segni.is_empty() {
            return;
        }
        let n = self.song.da_rifare(t).len();
        if n == 0 {
            b.destra(p, Rect::new(grande.r() + 16, r.y, r.r() - grande.r() - 16, r.h), 1, "Ogni frase ne ha una buona", b.ink2);
            return;
        }
        let gira = su && self.presa.fin.is_some();
        let s = if gira { "Smetti di rifare" } else { "Rifai solo quelle" };
        let w = p.text_w(b.t[2], s) + 36;
        let q = Rect::new(r.r() - w, r.cy() - 17, w, 34);
        b.bottone(p, q, s, false);
        self.zone.push((q, Zona::Rifai(0)));
        let dice = if n == 1 { crate::lang::tr("Manca una frase").into() } else { crate::lang::tr("Mancano {} frasi").replace("{}", &format!("{n}")) };
        if q.x - 16 - grande.r() > 130 {
            let w = p.width_raw(b.t[1], &dice, Face::Ui, Weight::Regular);
            b.vero(p, Rect::new(q.x - 16 - w, r.y, w + 2, r.h), 1, &dice, b.ink2, false);
        }
    }

    /// I colori della prova `n` fra `a` e `e`, larghi quanto la banda `z`; quello sotto la penna si vede già.
    pub(super) fn banda_colori(&self, p: &mut Painter, b: &Banco, t: usize, n: u8, (a, e): (u32, u32), z: Rect) {
        let penna = match self.gesto {
            Gesto::Penna { n: k, da, a } if k == n => self.passata(n, da, a).map(|(_, x, y)| (x, y, self.can.voto)),
            _ => None,
        };
        let v: Vec<_> = self.song.tracks[t].segni.iter().filter(|s| s.prova == n).map(|s| (s.da, s.a, s.voto)).chain(penna).filter(|s| s.0 < e && a < s.1).collect();
        self.banda_parole(p, b, (a, e), z, &v);
        // Sotto il puntatore, ciò che un clic colorerebbe.
        let mut qui = if p.tocco(z) > 0 && self.gesto == Gesto::No { a } else { e };
        while let Some((_, x, y)) = self.passata(n, qui, qui).filter(|_| qui < e) {
            let r = Rect::new(self.x_di(x) + 1, z.y, self.x_di(y) - self.x_di(x) - 3, z.h - 1);
            if p.tocco(r) > 0 {
                p.stroke(r, 4, 1, segna::colore(b, self.can.voto));
            }
            qui = y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Event;
    use suite::diapason::segni::GIALLO;

    /// La finestra intera: il testo si incolla e si riscrive, l'evidenziatore prende una frase o le parole su cui passa,
    /// il tasto grande registra; tornando a Crea la vista è quella di prima.
    #[test]
    fn si_registra_a_finestra_intera() {
        nastri::set_casa(&nastri::tests::FINTA);
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        let (no, ctrl) = (Mods::NONE, Mods { ctrl: true, ..Mods::NONE });
        let a = io(&mut d, id);
        (a.motore, a.nome) = (suona::tests::insieme(), "Canto".into());
        a.nuova_traccia(0);
        a.nuova_traccia(8);
        let (t, bar) = (a.traccia, a.song.bar());
        a.song.markers = vec![suite::diapason::Marker { at: 0, len: 4, name: "Intro".into() }, suite::diapason::Marker { at: 4, len: 8, name: "Strofa".into() }];
        for _ in 0..3 {
            a.song.prova(t, Region::new(4 * bar, 8 * bar, "", Body::Midi(Vec::new())));
        }
        let prima = (a.zoom, a.x0, a.aperta);
        a.testina = 5 * bar;
        d.menu_action(CANTA);
        assert_eq!(io(&mut d, id).pagina(), (4 * bar, 12 * bar), "si vede la strofa");
        assert_eq!(io(&mut d, id).file(t), [3, 2, 1]);
        let posto = |d: &mut crate::Desk, z: Cosa| io(d, id).zone.iter().rev().find(|q| q.1 == Zona::Canta(z)).unwrap_or_else(|| panic!("{z:?} si vede")).0;
        // Il testo dagli appunti, una riga per frase dalla strofa; una si riscrive, una si sposta.
        d.clip = "Porta via le barche\ne il sale\nresta la mia voce\nsul mare".into();
        let z = posto(&mut d, Cosa::Incolla);
        d.click(z.cx(), z.cy());
        assert_eq!(io(&mut d, id).song.versi.iter().map(|v| v.at / bar).collect::<Vec<_>>(), [4, 6, 8, 10]);
        let z = posto(&mut d, Cosa::Verso(1));
        d.click(z.cx(), z.cy());
        io(&mut d, id);
        " caldo".chars().for_each(|c| d.key(Key::Char(c), no));
        d.key(Key::Enter, no);
        assert_eq!(io(&mut d, id).song.versi[1].testo, "e il sale caldo", "le lettere non fanno partire niente");
        assert!(!io(&mut d, id).presa.su);
        // Un clic colora la frase, una passata le parole intere; di nuovo, e si toglie.
        let voti = |d: &mut crate::Desk, n: u8| io(d, id).song.tracks[t].segni.iter().filter(|s| s.prova == n).map(|s| (s.da, s.a, s.voto)).collect::<Vec<_>>();
        let riga = posto(&mut d, Cosa::Banda(2));
        let x = io(&mut d, id).x_di(4 * bar);
        d.click(x + 30, riga.cy());
        assert_eq!((voti(&mut d, 2), io(&mut d, id).song.si_sente(t, 4 * bar, 6 * bar)), (vec![(4 * bar, 6 * bar, VERDE)], 2));
        let z = posto(&mut d, Cosa::Penna(GIALLO));
        d.click(z.cx(), z.cy());
        let (riga, le) = (posto(&mut d, Cosa::Banda(1)), io(&mut d, id).song.versi[0].parole()[2].0);
        let fin = io(&mut d, id).x_di(le + 40);
        d.pointer(x + 6, riga.cy());
        d.event(Event::Button { left: true, right: false, middle: false });
        d.pointer(fin, riga.cy());
        d.event(Event::Motion(1, 0));
        d.event(Event::Button { left: false, right: false, middle: false });
        let barche = io(&mut d, id).song.versi[0].parole()[3].0;
        assert_eq!(voti(&mut d, 1), [(4 * bar, barche, GIALLO)], "fino alla fine della parola");
        // Il tasto grande: la musica più bassa vale solo per chi registra, e il verde resta quello che si sente.
        let z = io(&mut d, id).zone.iter().rev().find(|q| q.1 == Zona::Voce(REGISTRA)).unwrap().0;
        io(&mut d, id).song.count_in = false;
        d.click(z.cx(), z.cy());
        assert!(io(&mut d, id).presa.su && io(&mut d, id).file(t) == [3, 2, 1]);
        let vol = io(&mut d, id).song.tracks[0].vol;
        io(&mut d, id).can.musica = 50;
        assert_eq!((io(&mut d, id).silenzio().tracks[0].vol, io(&mut d, id).song.tracks[0].vol), (vol - 40, vol));
        d.click(z.cx(), z.cy());
        assert!(!io(&mut d, id).presa.su);
        // Annullare toglie l'ultimo colore, non il testo; Crea ritrova la sua vista.
        d.key(Key::Char('z'), ctrl);
        assert!(voti(&mut d, 1).is_empty() && io(&mut d, id).song.versi.len() == 4);
        d.menu_action(CREA);
        assert_eq!({ let a = io(&mut d, id); (a.zoom, a.x0, a.aperta) }, prima);
        assert!(!io(&mut d, id).dita.su);
    }
}
