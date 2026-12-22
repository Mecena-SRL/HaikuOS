//! Le schede di un fascicolo (bibbia §7, «Il foglio»). Poche stanno nel titolo, al posto del nome, in una
//! capsula; quando non ci stanno, o se il titolo ha già gli strumenti dell'app, passano in una riga
//! propria sotto l'intestazione. Sotto ancora, sull'incavo, le schede fissate. Le app non fanno nulla:
//! chi ha «Nuova scheda» nel menu ha anche il «+».
//!
//! Si portano col puntatore: di lato cambiano ordine, giù si fissano, su si liberano, lontano dal foglio
//! diventano un foglio a sé.

use super::fogli::Head;
use super::*;
use crate::text::Face;

/// Le righe delle schede: passano da un foglio all'altro del fascicolo (`take_place`).
#[derive(Clone, Copy, Default)]
pub(super) struct Righe {
    /// Le aperte non stanno nel titolo.
    fuori: bool,
    /// Altezza di prima, di arrivo e da quando: cambia in 200 ms.
    da: i32,
    a: i32,
    t0: u32,
    /// Di quanto sono scorse le aperte, e l'ultima scheda portata in vista.
    scorri: i32,
    vista: u32,
}

/// Una scheda portata col puntatore: dove l'ho presa (dal suo lato sinistro), da dove è partita, l'altezza
/// dell'ultimo passaggio fra le righe, se si è mossa davvero.
#[derive(Clone, Copy, Debug)]
pub(super) struct Presa {
    pub id: u32,
    pub dx: i32,
    pub x: i32,
    pub y: i32,
    pub mossa: bool,
}

const FRA: i32 = 4;
const LARGA: i32 = 200;
const STRETTA: i32 = 96;

impl Desk {
    /// Altezza della riga delle aperte e di quella delle fissate; col dito di più.
    fn alte(&self) -> (i32, i32) {
        if self.th.row_h >= 44 { (44, 40) } else { (36, 32) }
    }

    /// Le schede che il foglio `i` mostra in righe proprie: aperte e fissate. Solo dove c'è il puntatore
    /// (`unica_qui`): console, terminale e telefono tengono «+N» e il menu.
    fn righe_di(&self, i: usize) -> (Vec<usize>, Vec<usize>) {
        if !self.unica_qui() || !self.seal() || self.slim(i) || self.bare(i) {
            return Default::default();
        }
        let (fisse, mut aperte): (Vec<_>, Vec<_>) = self.members(i).into_iter().partition(|&k| self.wins[k].fissa);
        // Il Browser tiene le aperte nel titolo, attorno all'indirizzo.
        if self.wins[i].app.head_tool() || fisse.is_empty() && !self.wins[i].righe.fuori {
            aperte.clear();
        }
        (aperte, fisse)
    }

    /// I fogli del tavolo per l'isola in basso, in ordine di apertura. Dove le schede si vedono nel foglio,
    /// un fascicolo è una voce sola: quella davanti, ferma al posto della più vecchia.
    pub(super) fn in_basso(&self) -> Vec<(u32, AppKind)> {
        let unico = self.unica_qui() && self.seal();
        let mut v: Vec<(u32, u32, AppKind)> = Vec::new();
        for w in self.wins.iter().filter(|w| w.space == self.space && !matches!(w.anim, Some(WinAnim { kind: AnimKind::Close, .. }))) {
            let gia = v.iter_mut().find(|e| unico && w.stack != 0 && self.index(e.1).is_some_and(|k| self.wins[k].stack == w.stack));
            match gia {
                Some(e) => *e = (e.0.min(w.id), w.id, w.app.kind()),
                None => v.push((w.id, w.id, w.app.kind())),
            }
        }
        v.sort_unstable();
        v.into_iter().map(|e| (e.1, e.2)).collect()
    }

    /// Quanto sono alte adesso le righe del foglio `i`.
    pub(super) fn righe_h(&self, i: usize) -> i32 {
        if !self.unica_qui() || !self.seal() || self.slim(i) {
            return 0;
        }
        let r = &self.wins[i].righe;
        r.da + (r.a - r.da) * ease(self.now.wrapping_sub(r.t0).min(200) as i32 * 1024 / 200, false) / 1024
    }

    /// Le righe si stanno muovendo.
    pub(super) fn righe_vive(&self, i: usize) -> bool {
        let r = &self.wins[i].righe;
        r.da != r.a && self.now.wrapping_sub(r.t0) <= 220
    }

    /// Le aperte vanno `fuori` dal titolo, o ci tornano: lo decide l'intestazione, che sa le misure.
    pub(super) fn righe_fuori(&mut self, i: usize, fuori: bool) {
        self.wins[i].righe.fuori = fuori;
        let ((a, f), (ha, hf)) = (self.righe_di(i), self.alte());
        let h = if a.is_empty() { 0 } else { ha } + if f.is_empty() { 0 } else { hf };
        let (ora, now, fermo) = (self.righe_h(i), self.now, self.cfg.anim_ms == 0);
        let r = &mut self.wins[i].righe;
        if r.a != h {
            // Un foglio appena aperto le ha già.
            r.da = if fermo || r.vista == 0 { h } else { ora };
            (r.a, r.t0) = (h, now);
        }
        r.vista = r.vista.max(1);
    }

    /// Le schede nel titolo, al posto del nome: una capsula che finisce a `end`, ognuna larga al più `per`.
    /// Dà dove comincia; `piu` = quante restano fuori (console).
    pub(super) fn paint_nel_titolo(&mut self, p: &mut Painter, i: usize, tabs: &[usize], end: i32, per: i32, piu: usize, focus: bool, hits: &mut Vec<(Rect, Head)>) -> i32 {
        let (th, f) = (self.head_theme(i), self.wins[i].frame);
        let (ts, h) = (crate::stile::corpo(&th), th.head_h * 6 / 10 + 6);
        let nomi: Vec<String> = tabs.iter().map(|&t| self.wins[t].app.title(&self.fs)).collect();
        let w: Vec<i32> = nomi.iter().map(|t| p.text_w_ex(ts, t, Face::Ui, Weight::Bold).min(per) + 24).collect();
        let piu = if piu > 0 { format!("+{piu}") } else { String::new() };
        let pw = if piu.is_empty() { 0 } else { p.text_w(th.fs_small, &piu) + 18 };
        let r = Rect::new(end - w.iter().sum::<i32>() - pw - 4, f.y + (th.head_h - h) / 2, w.iter().sum::<i32>() + pw + 4, h);
        p.rrect(r, h / 2, ui::incavo(&th));
        let mut x = r.x + 2;
        if pw > 0 {
            let q = Rect::new(x, r.y + 2, pw, h - 4);
            if self.sopra_a(p, q) {
                p.rrect(q, q.h / 2, th.hover);
            }
            p.text_center(q, th.fs_small, &piu, th.text2, Weight::Regular);
            hits.push((q, Head::More));
            x += pw;
        }
        for ((&t, nome), &w) in tabs.iter().zip(&nomi).zip(&w) {
            let q = Rect::new(x, r.y + 2, w, h - 4);
            self.pillola_scheda(p, q, nome, 0, t == i, focus, &th);
            hits.push((q, if t == i { Head::Glyph } else { Head::Tab(self.wins[t].id) }));
            x += w;
        }
        r.x
    }

    fn sopra_a(&self, p: &mut Painter, r: Rect) -> bool {
        p.tocco(r);
        p.s >= 200 && self.overlay == Overlay::None && r.contains(self.mx, self.my) && !matches!(self.drag, Drag::Scheda(q) if q.mossa)
    }

    /// La capsula di una scheda col nome al centro: davanti è di carta viva col bordo, sotto il puntatore
    /// un velo. Vero se il puntatore è sopra.
    /// `croce` = quanto tiene a destra la ×: il nome sta al centro, ma non ci finisce sotto.
    fn pillola_scheda(&self, p: &mut Painter, r: Rect, nome: &str, croce: i32, davanti: bool, focus: bool, th: &Theme) -> bool {
        let (ts, su) = (crate::stile::corpo(th), self.sopra_a(p, r));
        if davanti {
            p.rrect(r, r.h / 2, th.control);
            p.stroke(r, r.h / 2, 1, th.sep);
        } else if su {
            p.rrect(r, r.h / 2, th.hover);
        }
        let (c, peso) = if davanti { (if focus { th.text } else { th.text3 }, Weight::Bold) } else { (if focus { th.text2 } else { th.text3 }, Weight::Regular) };
        let fine = r.r() - croce.max(12);
        let w = p.text_w_ex(ts, nome, Face::Ui, peso).min(fine - r.x - 12);
        p.fit_ex((r.cx() - w / 2).min(fine - w), r.y + (r.h - ts * 5 / 4) / 2, ts, nome, c, w + 1, Face::Ui, peso);
        su
    }

    /// Le righe sotto l'intestazione del foglio `i`; dà il cartellino della scheda col nome tagliato.
    pub(super) fn paint_schede(&mut self, p: &mut Painter, i: usize, focus: bool, hits: &mut Vec<(Rect, Head)>) -> Option<(Rect, String)> {
        let h = self.righe_h(i);
        if h == 0 {
            return None;
        }
        let (th, f, dito) = (self.head_theme(i), self.wins[i].frame, self.th.row_h >= 44);
        let (aperte, fisse) = self.righe_di(i);
        let ((ha, hf), ts) = (self.alte(), crate::stile::corpo(&th));
        let tutto = Rect::new(f.x, f.y + th.head_h, f.w, h);
        let oc = p.clip_to(tutto);
        p.fill(tutto, th.toolbar);
        // Escono da sotto l'intestazione, col contenuto che scende.
        let mut y = tutto.b() - if aperte.is_empty() { 0 } else { ha } - if fisse.is_empty() { 0 } else { hf };
        let porta = match self.drag {
            Drag::Scheda(q) if q.mossa => Some(q),
            _ => None,
        };
        let (mut tip, mut alzata) = (None, None);
        if !aperte.is_empty() {
            let r = Rect::new(f.x, y, f.w, ha);
            y += ha;
            let b = ha - 8;
            // La × e il suo spazio a destra del nome.
            let d = if dito { 24 } else { 16 };
            let croce = (b - d) / 2 + d + 6;
            let nuova = self.nuova_scheda(i).is_some();
            let nomi: Vec<String> = aperte.iter().map(|&t| self.wins[t].app.title(&self.fs)).collect();
            // Larghe quanto il nome (con la × in un margine e l'aria uguale nell'altro); poi si stringono
            // tutte insieme, poi scorrono.
            let mut w: Vec<i32> = nomi.iter().map(|t| (p.text_w_ex(ts, t, Face::Ui, Weight::Bold) + 2 * croce).min(LARGA)).collect();
            let posto = f.w - 20 - if nuova { b + FRA } else { 0 };
            let somma = |w: &[i32]| w.iter().map(|w| w + FRA).sum::<i32>() - FRA;
            let mut max = LARGA;
            while somma(&w) > posto && max > STRETTA + if dito { 28 } else { 0 } {
                max -= 4;
                w.iter_mut().for_each(|w| *w = (*w).min(max));
            }
            let troppo = (somma(&w) - posto).max(0);
            let id = self.wins[i].id;
            let mut sc = self.wins[i].righe.scorri;
            if self.wins[i].righe.vista != id {
                if let Some(k) = aperte.iter().position(|&t| t == i) {
                    let a = somma(&w[..k]) + if k > 0 { FRA } else { 0 };
                    sc = sc.clamp(a + w[k] - posto, a);
                }
                self.wins[i].righe.vista = id;
            }
            let sc = sc.clamp(0, troppo);
            self.wins[i].righe.scorri = sc;
            let zona = Rect::new(f.x + 10, r.y, posto.min(somma(&w)), ha);
            let oc = p.clip_to(zona);
            let mut x = zona.x - sc;
            for ((&t, nome), &w) in aperte.iter().zip(&nomi).zip(&w) {
                let q = Rect::new(x, r.y + 4, w, b);
                x += w + FRA;
                if porta.is_some_and(|q| q.id == self.wins[t].id) {
                    alzata = Some((t, nome.clone(), q, zona));
                    continue;
                }
                let v = q.intersect(&zona);
                if v.w <= 0 {
                    continue;
                }
                let chiude = porta.is_none() && self.sopra_a(p, q) || dito && t == i;
                let su = self.pillola_scheda(p, q, nome, if chiude { croce } else { 0 }, t == i, focus, &th);
                if chiude {
                    let k = Rect::new(q.r() - (b - d) / 2 - d, q.y + (b - d) / 2, d, d);
                    let c = fade(th.text, if self.sopra_a(p, k) { 44 } else { 24 });
                    p.rrect(k, d / 2, c);
                    draw_sym(p, &mut self.icons, Sym::Close, k.centered(8, 8), th.text2);
                    hits.push((k.intersect(&zona), Head::Chiudi(self.wins[t].id)));
                }
                if su && p.text_w_ex(ts, nome, Face::Ui, if t == i { Weight::Bold } else { Weight::Regular }) > w - 12 - croce {
                    tip = Some((q, nome.clone()));
                }
                hits.push((v, Head::Tab(self.wins[t].id)));
            }
            // Dove ne restano nascoste il bordo sfuma.
            for k in 0..16 {
                let c = fade(th.toolbar, 255 - k as u32 * 16);
                if sc > 0 {
                    p.fill(Rect::new(zona.x + k, r.y + 4, 1, b), c);
                }
                if sc < troppo {
                    p.fill(Rect::new(zona.r() - 1 - k, r.y + 4, 1, b), c);
                }
            }
            p.restore(oc);
            if nuova {
                let q = Rect::new(zona.r() + FRA, r.y + 4, b, b);
                let su = self.sopra_a(p, q);
                p.rrect(q, b / 2, if su { th.hover } else { ui::incavo(&th) });
                draw_sym(p, &mut self.icons, Sym::Plus, q.centered(14, 14), if focus { th.text } else { th.text3 });
                if su {
                    tip = Some((q, crate::lang::tr("Nuova scheda").into()));
                }
                hits.push((q, Head::Nuova));
            }
            p.fill(Rect::new(f.x, r.b() - 1, f.w, 1), th.sep);
        }
        if !fisse.is_empty() {
            let r = Rect::new(f.x, y, f.w, hf);
            p.fill(r, ui::incavo(&th));
            let (b, k) = (hf - 8, 16);
            let nomi: Vec<String> = fisse.iter().map(|&t| self.wins[t].app.title(&self.fs)).collect();
            let largo = ((f.w - 20) / fisse.len() as i32 - FRA).min(LARGA);
            let mut x = f.x + 10;
            for (&t, nome) in fisse.iter().zip(&nomi) {
                let nw = p.text_w_ex(ts, nome, Face::Ui, Weight::Bold);
                let q = Rect::new(x, r.y + 4, (nw + k + 26).min(largo), b);
                x += q.w + FRA;
                if porta.is_some_and(|q| q.id == self.wins[t].id) {
                    alzata = Some((t, nome.clone(), q, Rect::new(f.x + 10, r.y, f.w - 20, hf)));
                    continue;
                }
                let su = self.fissata(p, t, q, nome, t == i, focus, &th);
                if su && nw > q.w - k - 26 {
                    tip = Some((q, nome.clone()));
                }
                hits.push((q, Head::Tab(self.wins[t].id)));
            }
            p.fill(Rect::new(f.x, r.b() - 1, f.w, 1), th.sep);
        }
        // Quella che si porta segue il puntatore nella sua riga, sollevata.
        if let (Some((t, nome, q, zona)), Some(presa)) = (alzata, porta) {
            hits.push((q, Head::Tab(presa.id)));
            let q = Rect { x: (self.mx - presa.dx).min(zona.r() - q.w).max(zona.x), ..q };
            p.shadow(q, q.h / 2, 10, 2, rgba(th.shadow, 90));
            if self.wins[t].fissa {
                self.fissata(p, t, q, &nome, true, focus, &th);
            } else {
                self.pillola_scheda(p, q, &nome, 0, true, focus, &th);
            }
        }
        p.restore(oc);
        tip.filter(|_| porta.is_none())
    }

    /// Una scheda fissata: il suo segno e il nome.
    fn fissata(&mut self, p: &mut Painter, t: usize, r: Rect, nome: &str, davanti: bool, focus: bool, th: &Theme) -> bool {
        let su = self.sopra_a(p, r);
        if davanti {
            p.rrect(r, r.h / 2, th.control);
            p.stroke(r, r.h / 2, 1, th.sep);
        } else if su {
            p.rrect(r, r.h / 2, th.hover);
        }
        let (g, c) = (Rect::new(r.x + 9, r.cy() - 8, 16, 16), if focus { th.text } else { th.text3 });
        match (self.wins[t].app.segno(&self.fs), self.wins[t].app.tile()) {
            (Some(s), _) => draw_sym(p, &mut self.icons, s, g, c),
            (_, Some((ch, bg, fg))) => {
                p.rrect(g, 4, bg);
                p.text_center(g, 10, &ch, fg, Weight::Bold);
            }
            _ => draw_app(p, &mut self.icons, self.wins[t].app.kind().icon(), g),
        }
        let ts = crate::stile::corpo(th);
        p.fit_ex(g.r() + 6, r.y + (r.h - ts * 5 / 4) / 2, ts, nome, c, r.r() - g.r() - 14, Face::Ui, if davanti { Weight::Bold } else { Weight::Regular });
        su
    }

    /// «Nuova scheda» nel menu dell'app del foglio `i`.
    fn nuova_scheda(&self, i: usize) -> Option<MenuItem> {
        let n = crate::lang::tr("Nuova scheda");
        self.wins[i].app.menus(&self.fs).into_iter().flat_map(|m| m.1).find(|v| v.id != 0 && v.label == n)
    }

    /// Clic sul «+».
    pub(super) fn apri_scheda(&mut self, id: u32) {
        if let Some(it) = self.index(id).and_then(|i| self.nuova_scheda(i)) {
            self.menu_owner = Some(id);
            self.run(it);
        }
    }

    /// Premuta la scheda `t` nel foglio `da`: viene davanti, e da qui si può portare.
    pub(super) fn premi_scheda(&mut self, da: u32, t: u32) {
        let r = self.index(da).and_then(|i| self.head_rect(i, |h| matches!(h, Head::Tab(k) if *k == t)));
        self.focus_id(t);
        if let Some(r) = r.filter(|_| self.unica_qui()) {
            self.drag = Drag::Scheda(Presa { id: t, dx: self.mx - r.x, x: self.mx, y: self.my, mossa: false });
        }
    }

    /// La scheda presa segue il puntatore in (x, y).
    pub(super) fn porta_scheda(&mut self, mut q: Presa, x: i32, y: i32) {
        let Some(i) = self.index(q.id) else { return self.drag = Drag::None };
        q.mossa |= (x - q.x).abs() > 6 || (y - q.y).abs() > 8;
        self.drag = Drag::Scheda(q);
        if !q.mossa {
            return;
        }
        let (f, (_, hf), (aperte, fisse)) = (self.wins[i].frame, self.alte(), self.righe_di(i));
        let sotto = f.y + self.head_h() + self.wins[i].righe.a;
        // Lontano dalle righe: un foglio a sé, che si continua a portare per il titolo.
        if y < f.y - 24 || y > sotto + 56 || x < f.x - 24 || x > f.r() + 24 {
            if self.wins[i].full {
                return;
            }
            self.wins[i].fissa = false;
            self.unstack(q.id);
            let Some(i) = self.index(q.id) else { return };
            let (dx, dy) = ((f.w / 2).min(240), self.th.head_h / 2);
            self.wins[i].righe = Righe::default();
            self.wins[i].frame = Rect::new(x - dx, y - dy, f.w, f.h);
            self.focus_id(q.id);
            self.drag = Drag::Move { id: q.id, dx, dy };
            return;
        }
        // Giù si fissa, su si libera; 12 punti di gioco, perché le righe intanto si spostano.
        let confine = sotto - if fisse.is_empty() { 0 } else { hf };
        let fissa = self.wins[i].fissa;
        if (y >= confine) != fissa && (y - q.y).abs() >= 12 && (y > q.y) != fissa {
            self.wins[i].fissa ^= true;
            q.y = y;
            self.drag = Drag::Scheda(q);
            return;
        }
        // Di lato cambia ordine: va dopo le schede il cui centro ha passato.
        let riga = if fissa { fisse } else if aperte.is_empty() { self.members(i).into_iter().filter(|&k| !self.wins[k].fissa).collect() } else { aperte };
        let r = |k: usize| self.head_rect(i, |h| matches!(h, Head::Tab(t) if *t == self.wins[k].id)).or_else(|| self.head_rect(i, |h| k == i && matches!(h, Head::Glyph)));
        let Some(w) = r(i).map(|r| r.w) else { return };
        let c = x - q.dx + w / 2;
        let mut nuovo: Vec<usize> = riga.iter().copied().filter(|&k| k != i).collect();
        let n = nuovo.iter().filter(|&&k| r(k).is_some_and(|r| r.cx() < c)).count();
        nuovo.insert(n, i);
        let mut ord: Vec<u32> = riga.iter().map(|&k| self.wins[k].ord).collect();
        ord.sort_unstable();
        for (k, o) in nuovo.into_iter().zip(ord) {
            self.wins[k].ord = o;
        }
    }

    /// La rotella sulle righe fa scorrere le aperte.
    pub(super) fn rotella_schede(&mut self, i: usize, d: i32) -> bool {
        let y = self.my - self.wins[i].frame.y - self.head_h();
        let su = y >= 0 && y < self.righe_h(i);
        if su {
            self.wins[i].righe.scorri -= d * 12;
        }
        su
    }

    /// Ctrl+Tab: la scheda dopo (`indietro` = prima), in giro. Falso se il foglio è da solo.
    pub(super) fn gira_scheda(&mut self, i: usize, indietro: bool) -> bool {
        let m = self.members(i);
        let Some(k) = m.iter().position(|&t| t == i).filter(|_| m.len() > 1) else { return false };
        let t = m[if indietro { k + m.len() - 1 } else { k + 1 } % m.len()];
        self.focus_id(self.wins[t].id);
        true
    }

    /// Una scheda che si chiude: si ricorda dov'era (le ultime 16).
    pub(super) fn ricorda_scheda(&mut self, id: u32) {
        let Some(a) = self.index(id).map(|i| &self.wins[i].app) else { return };
        let (k, qui, keep) = (a.kind(), a.qui(), a.keep());
        if qui.is_some() || keep.is_some() {
            self.fogli.chiuse.push((k, qui, keep.unwrap_or_default()));
            if self.fogli.chiuse.len() > 16 {
                self.fogli.chiuse.remove(0);
            }
        }
    }

    /// Riapre l'ultima scheda chiusa accanto al foglio davanti, se è della stessa app.
    pub(super) fn riapri_scheda(&mut self) {
        let Some((da, k)) = self.top_index().map(|i| (self.wins[i].id, self.wins[i].app.kind())) else { return };
        let Some((k, qui, keep)) = self.fogli.chiuse.iter().rposition(|c| c.0 == k).map(|n| self.fogli.chiuse.remove(n)) else { return };
        self.closed = None;
        let id = self.open(k, qui.filter(|&f| self.fs.exists(f)));
        self.scheda_di(id, da, &keep);
    }

    /// Il foglio `id`, appena aperto, diventa una scheda del fascicolo di `da`.
    pub(super) fn scheda_di(&mut self, id: u32, da: u32, keep: &str) {
        if let Some(i) = self.index(id) {
            if !keep.is_empty() {
                self.wins[i].app.restore(keep);
            }
            if id != da {
                self.stack_join(id, da);
            }
            // È già al suo posto: niente apertura dall'icona.
            if let Some(i) = self.index(id) {
                self.wins[i].anim = None;
            }
        }
    }

    /// Menu di una scheda (tasto destro).
    pub(super) fn menu_scheda(&self, t: u32) -> Vec<MenuItem> {
        let Some(i) = self.index(t) else { return Vec::new() };
        let fissa = self.wins[i].fissa;
        vec![
            MenuItem::new(if fissa { "Libera la scheda" } else { "Fissa la scheda" }, "", FISSA),
            MenuItem::new("Separa dal fascicolo", "", 29).sym(Sym::Split),
            MenuItem::sep(),
            MenuItem::new("Chiudi", "Ctrl W", 950).sym(Sym::Close).enabled(!fissa),
        ]
    }
}
