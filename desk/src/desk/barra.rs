//! «Personalizza la barra…» (bibbia §7, tavola `design/banco/barre.html`): il cassetto sotto l'intestazione
//! con gli strumenti che l'app ha già nei suoi menu. Un clic li mette o li toglie; trascinando vanno dentro,
//! fuori o in un altro posto. L'app non fa nulla; il sistema ricorda la scelta per persona e per app.
use super::fogli::Head;
use super::*;

/// I verbi del titolo con la parola accanto al segno: sta in `nascosti` come i pezzi tolti.
pub(super) const PAROLE: u16 = 3026;
/// La voce del menu che apre il cassetto.
pub(super) const PERSONALIZZA: u16 = 3024;
/// «Togli dal titolo», col tasto destro su un verbo o su un pezzo della barra (`Cassetto::togli`).
pub(super) const TOGLI: u16 = 3025;
/// Il filo fra due gruppi, nell'elenco dei verbi scelti.
const FILO: u16 = 0;
/// Dal posto fisso di un pezzo dell'app, non dai verbi.
const PEZZO: usize = usize::MAX;

/// Il segno di una voce di menu che non ne ha, dal suo tasto: è lo stesso in ogni app e in ogni lingua.
const SEGNI: [(&str, Sym); 15] = [
    ("Ctrl Z", Sym::Undo),
    ("Ctrl Maiusc Z", Sym::Redo),
    ("Ctrl X", Sym::Cut),
    ("Ctrl C", Sym::Copy),
    ("Ctrl V", Sym::Paste),
    ("Canc", Sym::Trash),
    ("F2", Sym::Rename),
    ("F10", Sym::Folder),
    ("Spazio", Sym::Play),
    ("Alt Invio", Sym::Info),
    ("Alt ↑", Sym::Up),
    ("Alt Home", Sym::Home),
    ("Ctrl N", Sym::Window),
    ("Ctrl T", Sym::Plus),
    ("Ctrl +", Sym::Zoom),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Parte {
    Voce(u16),
    Inizio,
    Parole(bool),
    Fondo(u8),
    Fatto,
}

/// Il cassetto aperto: di che foglio, dove sta e che cosa c'è disegnato, per il clic e le frecce.
#[derive(Default)]
pub(super) struct Cassetto {
    id: u32,
    r: Rect,
    parti: Vec<(Rect, Parte, String)>,
    togli: u16,
}

/// Una voce che si porta: dal cassetto (`da` nessuno), dai verbi del titolo (il suo posto) o un pezzo dell'app.
#[derive(Clone, Copy, Debug)]
pub(super) struct Portata {
    id: u16,
    da: Option<usize>,
    x: i32,
    y: i32,
    mossa: bool,
}

impl Desk {
    /// Che cosa può stare nel titolo del foglio `i`: i pezzi della sua riga, i suoi verbi, le voci dei menu
    /// che hanno un segno. I primi `n` sono pezzi: si tolgono, ma il loro posto lo sa l'app.
    fn offerte(&self, i: usize) -> (Vec<MenuItem>, usize) {
        let a = &self.wins[i].app;
        if a.head_tool() {
            return (Vec::new(), 0);
        }
        let mut v = a.pezzi();
        let n = v.len();
        let suoi: Vec<u16> = a.lati().iter().flatten().map(|l| l.0).collect();
        let menu = a.menus(&self.fs).into_iter().flat_map(|m| m.1).filter_map(|mut m| {
            // La barra spaziatrice in File guarda, altrove suona.
            let guarda = m.key == "Spazio" && a.kind() == AppKind::Files;
            m.sym = m.sym.or(guarda.then_some(Sym::Eye)).or_else(|| SEGNI.iter().find(|s| s.0 == m.key).map(|s| s.1));
            m.sym.is_some().then_some(m)
        });
        for m in a.head().into_iter().chain(menu) {
            if !m.is_sep() && m.id != 0 && v.len() < 24 && !suoi.contains(&m.id) && !v.iter().any(|e| e.id == m.id || e.label == m.label) {
                v.push(m);
            }
        }
        (v, n)
    }

    /// I verbi nel titolo e quanti al più: quelli scelti dalla persona nel suo ordine, se no quelli dell'app.
    pub(super) fn verbi_del_titolo(&self, i: usize) -> (Vec<MenuItem>, usize) {
        let a = &self.wins[i].app;
        let (k, testa) = (a.kind(), if a.head_tool() { Vec::new() } else { a.head() });
        // Chi esce da un modo dell'app (il player a tutta finestra) resta sempre.
        match self.titoli.iter().find(|t| t.0 == k).filter(|_| !testa.iter().any(|m| m.key == "Esc")) {
            Some((_, v)) => {
                let o = self.offerte(i).0;
                (v.iter().filter_map(|&id| if id == FILO { Some(MenuItem::sep()) } else { o.iter().find(|m| m.id == id).cloned() }).collect(), 9)
            }
            None => {
                let n = 3 + testa.iter().any(|v| v.checked) as usize;
                (testa.into_iter().filter(|v| v.id == 0 || !self.nascosti.contains(&(k, v.id))).collect(), n)
            }
        }
    }

    pub(super) fn con_parole(&self, k: AppKind) -> bool {
        self.nascosti.contains(&(k, PAROLE))
    }

    /// La scelta della persona per l'app del foglio `i`, che nasce da quello che si vede.
    fn scelta(&mut self, i: usize) -> &mut Vec<u16> {
        let k = self.wins[i].app.kind();
        let v: Vec<u16> = self.verbi_del_titolo(i).0.iter().map(|m| m.id).collect();
        self.titoli.retain(|t| t.0 != k);
        self.titoli.push((k, v));
        &mut self.titoli.last_mut().unwrap().1
    }

    pub(super) fn gira(&mut self, k: (AppKind, u16)) {
        match self.nascosti.iter().position(|&x| x == k) {
            Some(p) => drop(self.nascosti.remove(p)),
            None => self.nascosti.push(k),
        }
    }

    /// `id` va al posto `n` fra i verbi (`None`: fuori), da `da` se c'era già. Il filo sta solo fra due verbi.
    fn metti(&mut self, i: usize, id: u16, da: Option<usize>, n: Option<usize>) {
        let v = self.scelta(i);
        let da = da.or_else(|| v.iter().position(|&x| x == id && id != FILO)).filter(|&d| d < v.len());
        if let Some(d) = da {
            v.remove(d);
        }
        if let Some(n) = n {
            let n = n - da.is_some_and(|d| d < n) as usize;
            v.insert(n.min(v.len()), id);
        }
        let mut prima = FILO;
        v.retain(|&x| core::mem::replace(&mut prima, x) != FILO || x != FILO);
        if v.last() == Some(&FILO) {
            v.pop();
        }
    }

    /// Il menu del tasto destro su un verbo del titolo o un pezzo della barra; `None` altrove.
    pub(super) fn menu_verbo(&mut self, i: usize, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        let a = &self.wins[i].app;
        let id = match self.head_at(i, x, y) {
            Some(Head::Verb(m)) if !a.head_tool() && !a.lati().iter().flatten().any(|l| l.0 == m.id) => m.id,
            None => a.pezzo_in(x, y)?,
            _ => return None,
        };
        self.cassetto.togli = id;
        Some(vec![MenuItem::new("Togli dal titolo", "", TOGLI), MenuItem::sep(), MenuItem::new("Personalizza la barra…", "", PERSONALIZZA).sym(Sym::Sliders)])
    }

    pub(super) fn togli_verbo(&mut self, i: usize) {
        let (id, k) = (self.cassetto.togli, self.wins[i].app.kind());
        if self.wins[i].app.pezzi().iter().any(|v| v.id == id) {
            self.gira((k, id));
        } else {
            self.metti(i, id, None, None);
        }
    }

    pub fn apri_cassetto(&mut self, id: u32) {
        self.focus_id(id);
        self.overlay = Overlay::None;
        self.cassetto = Cassetto { id, ..Default::default() };
        self.show_overlay(Overlay::Barra);
    }

    /// La barra dell'app quando non sta nel titolo ma in una riga sua, sotto le schede.
    fn riga_sotto(&self, i: usize) -> Rect {
        let w = &self.wins[i];
        let h = if w.app.has_toolbar() && !w.app.head_tool() && !w.unica.is_some_and(|u| u.0) { self.th.title_h } else { 0 };
        Rect::new(w.frame.x, w.frame.y + self.head_h() + self.righe_h(i), w.frame.w, h)
    }

    /// I verbi disegnati nel titolo, in ordine (senza i tasti dei lati, che sono del sistema).
    fn verbi_visti(&self, i: usize) -> Vec<Rect> {
        let lati = self.wins[i].app.lati();
        self.wins[i].head.iter().filter(|h| matches!(&h.1, Head::Verb(m) if !lati.iter().flatten().any(|l| l.0 == m.id))).map(|h| h.0).collect()
    }

    /// La zona del titolo che si può cambiare: i verbi e la riga dell'app se è salita, o un posto vuoto.
    fn zona_titolo(&self, i: usize) -> Rect {
        let w = &self.wins[i];
        let h = self.th.head_h * 6 / 10 + 8;
        let y = w.frame.y + (self.th.head_h - 1 - h) / 2;
        let x = self.head_x0(&w.frame) + 8 + if w.app.lati()[0].is_some() { h + 8 } else { 0 };
        let zona = Some(Rect::new(w.zone.x + 4, y, w.zone.w - 4, h)).filter(|_| w.zone.w > 0);
        // Senza verbi, il posto libero prima di Cerca.
        let vuoto = (self.head_rect(i, |h| matches!(h, Head::Cerca(_))).map_or(x + 120, |r| r.x - 8) - x).min(120);
        self.verbi_visti(i).into_iter().chain(zona).reduce(|a, b| a.union(&b)).map_or(Rect::new(x, y, vuoto, h), |r| Rect::new(r.x - 5, y, r.w + 10, h))
    }

    pub(super) fn paint_cassetto(&mut self, p: &mut Painter) {
        let Some(i) = self.index(self.cassetto.id).filter(|&i| Some(i) == self.top_index()) else { return self.overlay = Overlay::None };
        let (th, tr, m) = (self.th, crate::lang::tr, (self.mx, self.my));
        let (f, k, dito) = (self.wins[i].frame, self.wins[i].app.kind(), self.th.row_h >= 44);
        let (offerte, pezzi) = self.offerte(i);
        let scelti: Vec<u16> = self.verbi_del_titolo(i).0.iter().map(|m| m.id).collect();
        let dentro: Vec<bool> = offerte.iter().enumerate().map(|(n, m)| if n < pezzi { !self.nascosti.contains(&(k, m.id)) } else { scelti.contains(&m.id) }).collect();
        // Su uno schermo basso (console) i soli segni: il nome di quello scelto sta al posto della spiegazione.
        let corte = self.h < 400;
        let (b, g, fs, seg) = (if dito { 40 } else { 28 }, if corte { 4 } else { 8 }, th.fs, 16);
        let w = (f.w - 12).min(860).max(440.min(self.w - 12));
        let x = (f.cx() - w / 2).clamp(6, (self.w - 6 - w).max(6));
        // Prima le misure (da y 0), poi il disegno: le voci vanno a capo, i comandi in fondo.
        let (x0, x1, mut y) = (x + 14, x + w - 14, 14);
        let mut parti: Vec<(Rect, Parte, String)> = Vec::new();
        let mut righe = Vec::new();
        let testo = (!offerte.is_empty()).then_some("Tocca quello che vuoi nel titolo, o trascinalo dove ti serve; fuori si toglie.");
        if let Some(t) = testo {
            let qui = self.cassetto.parti.iter().enumerate().find(|(n, e)| matches!(e.1, Parte::Voce(_)) && if self.ksel > 0 { n + 1 == self.ksel } else { e.0.contains(m.0, m.1) });
            righe = match qui.filter(|_| corte) {
                Some((_, e)) => vec![e.2.clone()],
                None => ui::a_capo(p, fs, tr(t), x1 - x0),
            };
            y += righe.len() as i32 * (fs + 5) + 8;
            let mut cx = x0;
            let voci = offerte.iter().map(|m| (m.id, m.label.trim_end_matches('…').to_string(), true)).chain([(FILO, tr("Filo").to_string(), false)]);
            for (id, nome, s) in voci {
                let vw = if corte && s { seg + 24 } else { p.text_w(fs, &nome) + 24 + if s { seg + 7 } else { 0 } }.min(x1 - x0);
                if cx > x0 && cx + vw > x1 {
                    (cx, y) = (x0, y + b + g);
                }
                parti.push((Rect::new(cx, y, vw, b), Parte::Voce(id), nome));
                cx += vw + g;
            }
            y += b + 14;
        }
        let voci = parti.len();
        // In fondo: i gruppi vanno a capo interi; «Fatto» a destra.
        let mut gruppi: Vec<(&str, Vec<(Parte, &str)>, usize)> = Vec::new();
        if testo.is_some() {
            gruppi.push(("Mostra", vec![(Parte::Parole(false), "Segni"), (Parte::Parole(true), "Segni e parole")], self.con_parole(k) as usize));
        }
        gruppi.push(("Barra in fondo", vec![(Parte::Fondo(0), "Nessuna"), (Parte::Fondo(1), "Una riga"), (Parte::Fondo(2), "Due righe")], self.sotto_di(k) as usize));
        let mut cx = x0;
        let mut etichette = Vec::new();
        for (nome, v, sel) in gruppi {
            let (lw, larghe) = (p.text_w(fs, tr(nome)) + 10, v.iter().map(|e| p.text_w(fs, tr(e.1)) + 24).collect::<Vec<_>>());
            let tw = lw + larghe.iter().sum::<i32>();
            if cx > x0 && cx + tw > x1 {
                (cx, y) = (x0, y + b + g);
            }
            etichette.push((cx, y, tr(nome), parti.len()..parti.len() + v.len(), sel));
            cx += lw;
            for ((e, t), vw) in v.into_iter().zip(larghe) {
                parti.push((Rect::new(cx, y, vw, b), e, tr(t).into()));
                cx += vw;
            }
            cx += g + 12;
        }
        let (tf, ti) = (tr("Fatto"), tr("Come all'inizio"));
        let (wf, wi) = (p.text_w_ex(fs, tf, crate::text::Face::Ui, Weight::Bold) + 32, p.text_w(fs, ti) + 24);
        if cx + wf + wi + g > x1 {
            y += b + g;
        }
        parti.push((Rect::new(x1 - wf - g - wi, y, wi, b), Parte::Inizio, ti.into()));
        parti.push((Rect::new(x1 - wf, y, wf, b), Parte::Fatto, tf.into()));
        let h = y + b + 14;
        // Scende da sotto l'intestazione in 200 ms.
        let su = self.riga_sotto(i).b();
        let r = Rect::new(x, (su + 6).min(self.h - h - 6).max(0), w, h);
        let e = if self.cfg.anim_ms == 0 { 1024 } else { ease((self.now.wrapping_sub(self.overlay_t0) * 1024 / 200).min(1024) as i32, false) };
        let dy = r.y - (h + 12) * (1024 - e) / 1024;
        for q in &mut parti {
            q.0.y += dy;
        }
        let old = p.clip_to(Rect::new(0, su.min(r.y), self.w, self.h));
        self.paper(p, Rect { y: dy, ..r }, 14);
        p.mano = Some(((p.dx(m.0), p.dy(m.1)), self.left.then(|| (p.dx(self.last_click.1), p.dy(self.last_click.2)))));
        for (n, t) in righe.iter().enumerate() {
            p.text(x0, dy + 12 + n as i32 * (fs + 5), fs, t, th.text2);
        }
        let porta = match self.drag {
            Drag::Voce(q) if q.mossa => Some(q),
            _ => None,
        };
        for (n, (q, e, nome)) in parti[..voci].iter().enumerate() {
            let &Parte::Voce(id) = e else { continue };
            let t = p.tocco(*q) as usize;
            let si = dentro.get(n) == Some(&true);
            p.rrect(*q, b / 2, if si { fade(th.accent, if th.dark { 48 } else { 34 }) } else { mix(th.control, th.text, [0, 18, 36][t]) });
            p.stroke(*q, b / 2, 1, if si { fade(th.accent, 120) } else { th.sep });
            self.paint_voce(p, *q, offerte.get(n).and_then(|m| m.sym), nome, if porta.is_some_and(|v| v.id == id) { th.spento } else if id == FILO { th.text2 } else { th.text });
        }
        let pt = |y: i32| y + (b - fs * 5 / 4) / 2;
        for (x, y, nome, quali, sel) in etichette {
            p.text(x, pt(y + dy), fs, nome, th.text2);
            let v = &parti[quali];
            ui::segmenti_in(p, &v.iter().map(|e| e.0).collect::<Vec<_>>(), &v.iter().map(|e| &*e.2).collect::<Vec<_>>(), sel, fs, (-1, -1), &th);
        }
        let n = parti.len();
        ui::tasto(p, parti[n - 2].0, ti, ui::Peso::Quieto, false, &th);
        ui::tasto(p, parti[n - 1].0, tf, ui::Peso::Principale, false, &th);
        if let Some(q) = parti.get(self.ksel.wrapping_sub(1)) {
            p.stroke(q.0.inset(-3), b / 2 + 3, 2, th.accent);
        }
        p.restore(old);
        // Nel titolo: il tratteggio attorno a quel che si può cambiare, il segno di dove cadrà, la voce portata.
        if testo.is_some() {
            let (z, luce) = (self.zona_titolo(i), self.head_theme(i).accent);
            if z.w > z.h {
                tratteggio(p, z, luce);
            }
            if let Some(q) = porta {
                let pezzo = offerte[..pezzi].iter().any(|v| v.id == q.id);
                if !pezzo && self.nel_titolo(i, m.0, m.1) {
                    let v = self.verbi_visti(i);
                    let c = self.posto_verbo(i, m.0);
                    let cx = if v.is_empty() { z.x + 8 } else if c == 0 { v[0].x - 2 } else { v[c - 1].r() + 2 };
                    p.rrect(Rect::new(cx - 1, z.y + 3, 2, z.h - 6), 1, luce);
                }
                let voce = offerte.iter().find(|v| v.id == q.id);
                let nome = voce.map_or(tr("Filo").into(), |v| v.label.trim_end_matches('…').to_string());
                let vw = p.text_w(fs, &nome) + 24 + if voce.is_some() { seg + 7 } else { 0 };
                // Sotto il puntatore, che non copra il segno.
                let r = Rect::new(m.0 - 14, m.1 + 10, vw, b);
                p.shadow(r, b / 2, 10, 2, rgba(th.shadow, 90));
                p.rrect(r, b / 2, th.control);
                p.stroke(r, b / 2, 1, th.accent);
                self.paint_voce(p, r, voce.and_then(|v| v.sym), &nome, th.text);
            }
        }
        p.mano = None;
        (self.cassetto.r, self.cassetto.parti) = (r, parti);
    }

    /// Segno e nome dentro la capsula `r`.
    fn paint_voce(&mut self, p: &mut Painter, r: Rect, s: Option<Sym>, nome: &str, c: Color) {
        let mut x = r.x + 12;
        if let Some(s) = s {
            draw_sym(p, &mut self.icons, s, Rect::new(x, r.cy() - 8, 16, 16), c);
            x += 23;
        }
        if r.r() - x > 12 {
            p.text_fit(x, r.y + (r.h - self.th.fs * 5 / 4) / 2, self.th.fs, nome, c, r.r() - 11 - x, Weight::Regular);
        }
    }

    fn nel_titolo(&self, i: usize, x: i32, y: i32) -> bool {
        let f = self.wins[i].frame;
        Rect::new(f.x, f.y - 10, f.w, self.th.head_h + 16).contains(x, y) || self.riga_sotto(i).contains(x, y)
    }

    /// Fra quali verbi del titolo cade la x.
    fn posto_verbo(&self, i: usize, x: i32) -> usize {
        self.verbi_visti(i).iter().filter(|r| r.cx() < x).count()
    }

    /// Un clic col cassetto aperto; falso se era fuori: allora si chiude e il clic va dove deve.
    pub(super) fn cassetto_press(&mut self, x: i32, y: i32) -> bool {
        let Some(i) = self.index(self.cassetto.id) else { return false };
        if let Some(e) = self.cassetto.parti.iter().find(|e| e.0.contains(x, y)).map(|e| e.1) {
            match e {
                Parte::Voce(id) => self.drag = Drag::Voce(Portata { id, da: None, x, y, mossa: false }),
                e => self.cassetto_fai(i, e),
            }
            return true;
        }
        if self.cassetto.r.contains(x, y) {
            return true;
        }
        let f = self.wins[i].frame;
        if !self.nel_titolo(i, x, y) || x < self.head_x0(&f) {
            return false;
        }
        let verbo = self.verbi_visti(i).iter().position(|r| r.contains(x, y)).and_then(|n| Some((self.verbi_del_titolo(i).0.get(n)?.id, n)));
        if let Some((id, n)) = verbo.or_else(|| Some((self.wins[i].app.pezzo_in(x, y)?, PEZZO))) {
            self.drag = Drag::Voce(Portata { id, da: Some(n), x, y, mossa: false });
        }
        true
    }

    fn cassetto_fai(&mut self, i: usize, e: Parte) {
        let k = self.wins[i].app.kind();
        self.scene_ok = false;
        match e {
            // Il filo da solo va prima dell'ultimo verbo: fra due.
            Parte::Voce(FILO) => {
                let n = self.scelta(i).len();
                self.metti(i, FILO, None, n.checked_sub(1));
            }
            Parte::Voce(id) if self.wins[i].app.pezzi().iter().any(|v| v.id == id) => self.gira((k, id)),
            Parte::Voce(id) => {
                let v = self.scelta(i);
                let n = (!v.contains(&id)).then_some(v.len());
                self.metti(i, id, None, n);
            }
            Parte::Inizio => {
                self.titoli.retain(|t| t.0 != k);
                self.nascosti.retain(|t| t.0 != k || t.1 == RIGA_SCHEDE);
                self.sotto_app.retain(|s| s.0 != k);
            }
            Parte::Parole(si) if si != self.con_parole(k) => self.gira((k, PAROLE)),
            Parte::Parole(_) => {}
            Parte::Fondo(n) => {
                self.sotto_app.retain(|s| s.0 != k);
                self.sotto_app.push((k, n));
            }
            Parte::Fatto => self.overlay = Overlay::None,
        }
    }

    pub(super) fn porta_voce(&mut self, mut q: Portata, x: i32, y: i32) {
        q.mossa |= (x - q.x).abs() + (y - q.y).abs() > 6;
        self.drag = Drag::Voce(q);
    }

    pub(super) fn posa_voce(&mut self, q: Portata, x: i32, y: i32) {
        let Some(i) = self.index(self.cassetto.id) else { return };
        if !q.mossa {
            if q.da.is_none() {
                self.cassetto_fai(i, Parte::Voce(q.id));
            }
            return;
        }
        let (k, dentro) = (self.wins[i].app.kind(), self.nel_titolo(i, x, y));
        if self.wins[i].app.pezzi().iter().any(|v| v.id == q.id) {
            // Un pezzo dell'app ha il suo posto: dentro c'è, fuori no. Dal cassetto lasciato altrove, niente.
            if dentro == self.nascosti.contains(&(k, q.id)) && (dentro || q.da.is_some()) {
                self.gira((k, q.id));
            }
        } else if dentro {
            let n = self.posto_verbo(i, x);
            self.metti(i, q.id, q.da, Some(n));
        } else if q.da.is_some() {
            self.metti(i, q.id, q.da, None);
        }
    }

    /// Frecce fra le voci, Invio o Spazio le mette e le toglie, Maiusc+←→ le sposta nel titolo; Esc chiude.
    pub(super) fn cassetto_key(&mut self, k: Key, m: Mods) {
        self.scene_ok = false;
        let Some(i) = self.index(self.cassetto.id) else { return self.overlay = Overlay::None };
        let (n, sel) = (self.cassetto.parti.len(), self.cassetto.parti.get(self.ksel.wrapping_sub(1)).map(|e| e.1));
        match (k, sel) {
            (Key::Esc, _) | (Key::Enter, None) => self.overlay = Overlay::None,
            (Key::Enter | Key::Char(' '), Some(e)) => self.cassetto_fai(i, e),
            (Key::Left | Key::Right, Some(Parte::Voce(id))) if m.shift && id != FILO => {
                let Some(p) = self.scelta(i).iter().position(|&x| x == id) else { return };
                let a = if k == Key::Right { p + 2 } else { p.saturating_sub(1) };
                self.metti(i, id, Some(p), Some(a));
            }
            (Key::Tab, _) => self.ksel = if m.shift { if self.ksel < 2 { n } else { self.ksel - 1 } } else { self.ksel % n.max(1) + 1 },
            (Key::Left | Key::Right | Key::Up | Key::Down, None) => self.ksel = 1,
            (Key::Left | Key::Right | Key::Up | Key::Down, _) => {
                let rs: Vec<Rect> = self.cassetto.parti.iter().map(|e| e.0).collect();
                self.ksel = vicino(&rs, self.ksel - 1, k).map_or(self.ksel, |j| j + 1);
            }
            _ => {}
        }
    }

    /// La voce col fuoco, per il lettore di schermo.
    pub(super) fn cassetto_parla(&self) -> String {
        let tr = crate::lang::tr;
        let Some((_, e, nome)) = self.cassetto.parti.get(self.ksel.wrapping_sub(1)) else { return tr("Personalizza la barra…").trim_end_matches('…').into() };
        let su = match (*e, self.index(self.cassetto.id)) {
            (Parte::Voce(id), Some(i)) => {
                let pezzo = self.wins[i].app.pezzi().iter().any(|v| v.id == id);
                if pezzo { !self.nascosti.contains(&(self.wins[i].app.kind(), id)) } else { self.verbi_del_titolo(i).0.iter().any(|v| v.id == id && id != FILO) }
            }
            _ => return nome.clone(),
        };
        format!("{nome}. {}", tr(if su { "Nel titolo" } else { "Non nel titolo" }))
    }

    /// Le voci del cassetto aperto e dove sono, per le prove e le anteprime.
    pub fn cassetto_view(&self) -> Vec<(Rect, String)> {
        if self.overlay != Overlay::Barra {
            return Vec::new();
        }
        self.cassetto.parti.iter().map(|e| (e.0, e.2.clone())).collect()
    }
}

/// Il contorno a trattini di una capsula: qui si può posare.
fn tratteggio(p: &mut Painter, r: Rect, c: Color) {
    let k = r.h / 2;
    let mut x = r.x + k;
    while x < r.r() - k {
        let w = 5.min(r.r() - k - x);
        p.fill(Rect::new(x, r.y, w, 1), c);
        p.fill(Rect::new(x, r.b() - 1, w, 1), c);
        x += 9;
    }
    // Le due curve, a tratti di un sedicesimo di giro.
    for a in (0..16).step_by(2) {
        let punto = |a: i32| (sin1024(a * 64 + 24) * (k * 16 - 8) / 1024, cos1024(a * 64 + 24) * (k * 16 - 8) / 1024);
        let ((x0, y0), (x1, y1)) = (punto(a), punto(a + 1));
        let cx = if a < 8 { r.r() - k } else { r.x + k } * 16;
        p.seg(cx + x0, r.cy() * 16 + y0, cx + x1, r.cy() * 16 + y1, 16, c);
    }
}
