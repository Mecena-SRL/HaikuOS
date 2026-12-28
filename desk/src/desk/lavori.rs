//! Attività lunghe (docs/manuale-design.md, «La barra in alto»; Ivan 22/12/2026: nella barra del sistema,
//! non nel titolo dell'app): un'isola accanto allo stato con l'anello di quanto è fatto; un tocco apre il
//! foglietto, un lavoro per riga col tempo che resta e la ×. Le app dicono solo nome e percento.
use super::*;

const ARRIVI: usize = usize::MAX;

/// Un lavoro visto: il foglio che lo fa, il suo posto lì, quando è comparso e a che punto era.
pub(super) struct Visto {
    id: u32,
    n: usize,
    l: Lavoro,
    t0: u32,
    p0: u8,
}

impl Visto {
    /// «restano 2 min», appena il passo tenuto finora lo fa capire; prima, quello che dice l'app.
    fn resta(&self, now: u32) -> String {
        let (t, fatto) = (now.wrapping_sub(self.t0) as u64, self.l.percento.saturating_sub(self.p0) as u64);
        if t < 3000 || fatto < 5 {
            return if self.l.testo.is_empty() { format!("{}%", self.l.percento) } else { self.l.testo.clone() };
        }
        let s = t * (100 - self.l.percento.min(100)) as u64 / fatto / 1000;
        match s.div_ceil(60) {
            0 | 1 => crate::lang::tr("meno di un minuto").into(),
            m if m < 60 => format!("{} {m} min", crate::lang::tr("restano")),
            m => format!("{} {} h {} min", crate::lang::tr("restano"), m / 60, m % 60),
        }
    }
}

/// L'anello di quanto è fatto: il giro intero sbiadito, la parte fatta di luce, da mezzogiorno.
fn anello(p: &mut Painter, r: Rect, percento: i32, fondo: Color, luce: Color) {
    let (cx, cy, rad) = (r.x * 16 + r.w * 8, r.y * 16 + r.h * 8, r.w * 8 - 16);
    let punto = |k: i32| (cx + sin1024(k * 16) * rad / 1024, cy - cos1024(k * 16) * rad / 1024);
    p.stroke(r, r.w / 2, 2, fondo);
    for k in 0..percento.clamp(3, 100) * 64 / 100 {
        let ((a, b), (x, y)) = (punto(k), punto(k + 1));
        p.seg(a, b, x, y, 36, luce);
    }
}

impl Desk {
    /// Guarda che cosa fanno le app, al più quattro volte al secondo: si ridisegna solo se è cambiato.
    pub(super) fn lavori_tick(&mut self) {
        if self.now.wrapping_sub(self.lavori_t) < 250 {
            return;
        }
        self.lavori_t = self.now;
        let mut v: Vec<Visto> = Vec::new();
        // Le stampe sono del sistema (foglio 0): vanno avanti anche col foglio chiuso.
        let fogli = self.wins.iter().filter(|w| !matches!(w.anim, Some(WinAnim { kind: AnimKind::Close, .. }))).map(|w| (w.id, w.app.lavori()));
        for (id, ll) in fogli.chain([(0, self.stampe_lavori())]) {
            for (n, l) in ll.into_iter().enumerate() {
                let (t0, p0) = self.lavori.iter().find(|o| (o.id, o.n) == (id, n) && o.l.nome == l.nome && o.p0 <= l.percento).map_or((self.now, l.percento), |o| (o.t0, o.p0));
                v.push(Visto { id, n, l, t0, p0 });
            }
        }
        // Le copie dai volumi: le fa il sistema (foglio 0, posto `ARRIVI` per non confonderle con le stampe).
        let a = &self.fs.arrivi;
        if !a.fila.is_empty() {
            let testo = format!("{} {} {}", a.quanti - a.fila.len(), crate::lang::tr("di"), a.quanti);
            let l = Lavoro { nome: crate::lang::tr(if a.zip.is_empty() { "Copia" } else { "Estrazione" }).into(), testo, percento: (a.fatti * 100 / a.byte.max(1)) as u8 };
            let (t0, p0) = self.lavori.iter().find(|o| (o.id, o.n) == (0, ARRIVI) && o.p0 <= l.percento).map_or((self.now, l.percento), |o| (o.t0, o.p0));
            v.push(Visto { id: 0, n: ARRIVI, l, t0, p0 });
        }
        if v.len() != self.lavori.len() || v.iter().zip(&self.lavori).any(|(a, b)| a.id != b.id || a.l != b.l) {
            self.scene_ok = false;
        }
        self.lavori = v;
        if self.lavori.is_empty() && self.overlay == Overlay::Lavori {
            self.overlay = Overlay::None;
        }
    }

    /// Larghezza dell'isola: l'anello e «2 attività», solo l'anello dove la barra è stretta; 0 se non serve.
    pub(super) fn lavori_w(&self, p: &mut Painter) -> i32 {
        match self.lavori.len() {
            0 => 0,
            _ if self.w < 1100 => self.th.bar_h - 4,
            _ => self.th.bar_h + p.text_w(self.th.fs, &self.lavori_nome()) + 6,
        }
    }

    fn lavori_nome(&self) -> String {
        format!("{} {}", self.lavori.len(), crate::lang::tr("attività"))
    }

    pub(super) fn paint_isola_lavori(&mut self, p: &mut Painter, r: Rect, t: Tinta) {
        if r.w == 0 {
            return;
        }
        let fg = self.pillola(p, r, self.overlay == Overlay::Lavori, t);
        let luce = if fg == t.inv { fg } else { self.th.accent };
        let media = self.lavori.iter().map(|v| v.l.percento as i32).sum::<i32>() / self.lavori.len().max(1) as i32;
        let d = (self.th.bar_h / 4 * 2).max(10);
        let o = (r.h - d) / 2;
        anello(p, Rect::new(r.x + o, r.y + o, d, d), media, fade(fg, 60), luce);
        if r.w > r.h {
            p.text(r.x + o + d + 6, r.cy() - self.th.fs * 5 / 8, self.th.fs, &self.lavori_nome(), fg);
        }
    }

    /// Il foglietto sotto l'isola: la carta, e per ogni lavoro la sua riga e la ×.
    fn lavori_layout(&self) -> (Rect, Vec<(Rect, Rect)>) {
        let th = &self.th;
        let w = 320.min(self.w - 12);
        let h = (th.fs * 5 / 4 + 25).max(if self.pollice() { 48 } else { 0 });
        let n = self.lavori.len().min(6) as i32;
        let r = Rect::new((self.lavori_x - w).clamp(6, self.w - w - 6), th.bar_h + 4, w, n * h + 8);
        (r, (0..n).map(|k| Rect::new(r.x + 4, r.y + 4 + k * h, w - 8, h)).map(|q| (q, Rect::new(q.r() - 30, q.cy() - 13, 26, 26))).collect())
    }

    pub(super) fn paint_lavori(&mut self, p: &mut Painter) {
        let (th, m, tr) = (self.th, (self.mx, self.my), crate::lang::tr);
        let (r, righe) = self.lavori_layout();
        self.paper(p, r, th.radius.min(18));
        let mut tip = None;
        for (k, (q, x)) in righe.into_iter().enumerate() {
            let v = &self.lavori[k];
            let su = x.contains(m.0, m.1);
            if self.ksel == k + 1 {
                p.rrect(q, 10, th.sel_soft);
            } else if q.contains(m.0, m.1) && !su {
                p.rrect(q, 10, th.hover);
            }
            let (x0, fine, y) = (q.x + 12, x.x - 6, q.cy() - (th.fs * 5 / 4 + 9) / 2);
            let resta = v.resta(self.now);
            let rw = p.text_w(th.fs_small, &resta).min((fine - x0) * 3 / 5);
            p.text_fit(x0, y, th.fs, &v.l.nome, th.text, fine - x0 - rw - 12, Weight::Regular);
            p.text_fit(fine - rw, y + (th.fs - th.fs_small) * 5 / 8, th.fs_small, &resta, th.text2, rw + 1, Weight::Regular);
            let b = Rect::new(x0, y + th.fs * 5 / 4 + 5, fine - x0, 4);
            ui::avanza(p, b, v.l.percento as i32 * 10, th.accent, &th);
            if su {
                p.circle(x.cx(), x.cy(), 11, th.hover);
                tip = Some((x, tr("Ferma").into()));
            }
            draw_sym(p, &mut self.icons, Sym::Close, x.inset(8), if su { th.text } else { th.text2 });
        }
        if let Some(t) = tip {
            self.paint_tip(p, t);
        }
    }

    /// Un clic sul foglietto: la × ferma il lavoro, la riga porta davanti il foglio che lo fa. Falso: era fuori.
    pub(super) fn lavori_press(&mut self, x: i32, y: i32) -> bool {
        let (r, righe) = self.lavori_layout();
        if let Some(k) = righe.iter().position(|q| q.0.contains(x, y)) {
            self.lavoro_premi(k, righe[k].1.contains(x, y));
        }
        r.contains(x, y)
    }

    fn lavoro_premi(&mut self, k: usize, ferma: bool) {
        let Some((id, n)) = self.lavori.get(k).map(|v| (v.id, v.n)) else { return };
        if (id, n) == (0, ARRIVI) {
            if ferma {
                self.fs.arrivi_ferma();
                self.lavori_t = self.now.wrapping_sub(250);
                self.lavori_tick();
                self.scene_ok = false;
            }
            return;
        }
        if !ferma && id > 0 {
            self.overlay = Overlay::None;
            return self.focus_id(id);
        }
        match self.index(id) {
            Some(i) => self.wins[i].app.ferma(n),
            None if ferma => self.stampa_ferma(n),
            None => {}
        }
        self.lavori_t = self.now.wrapping_sub(250);
        self.lavori_tick();
        (self.scene_ok, self.ksel) = (false, self.ksel.min(self.lavori.len()));
    }

    /// Frecce, Invio e Canc nel foglietto.
    pub(super) fn lavori_key(&mut self, k: Key) {
        let n = self.lavori.len();
        match k {
            Key::Down => self.ksel = self.ksel % n.max(1) + 1,
            Key::Up => self.ksel = if self.ksel < 2 { n } else { self.ksel - 1 },
            Key::Enter | Key::Delete if self.ksel > 0 => return self.lavoro_premi(self.ksel - 1, k == Key::Delete),
            Key::Esc => self.overlay = Overlay::None,
            _ => {}
        }
        self.scene_ok = false;
    }

    /// Le parole del foglietto per il lettore di schermo.
    pub(super) fn lavori_parla(&self) -> String {
        self.lavori.get(self.ksel.wrapping_sub(1)).map_or_else(|| self.lavori_nome(), |v| format!("{}, {}%, {}", v.l.nome, v.l.percento, v.resta(self.now)))
    }

    /// Le attività in corso come si leggono nel foglietto, e l'isola che le apre, per le prove.
    pub fn attivita(&mut self) -> (Vec<(String, String)>, Rect) {
        let r = if self.menu_alto() { self.measure(|d, p| d.status_rects(p))[6] } else { self.measure(|d, p| d.gbar_lavori(p)) };
        (self.lavori.iter().map(|v| (v.l.nome.clone(), v.resta(self.now))).collect(), r)
    }
}
