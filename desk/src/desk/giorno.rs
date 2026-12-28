//! Il Foglio del giorno (docs/manuale-design.md, «Superfici del sistema»): scende dall'ora. A sinistra
//! gli avvisi, uno per app; a destra il giorno, il mese a cerchi e quel che c'è in programma, preso
//! dagli avvisi a tempo delle app (`Req::Alarms`). Senza avvisi resta solo il giorno.
use super::*;
use haiku_orologio::{days, wd, ymd};

/// Le parti del foglio, uguali per il disegno, i clic e le frecce.
pub(super) struct Giorno {
    pub r: Rect,
    /// Colonna degli avvisi (w = 0: nessuno) e colonna del giorno.
    avvisi: Rect,
    giorno: Rect,
    /// Margine, grandezza della data, passo delle celle, righe del programma.
    m: i32,
    big: i32,
    passo: (i32, i32),
    righe: i32,
    /// Il cartello del mese e le lettere dei giorni (y).
    mese: i32,
    lettere: i32,
}

/// Quel che si può premere nel foglio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Pezzo {
    Togli(usize),
    Avviso(usize),
    Silenzio,
    Cancella,
    Mese(i32),
    Oggi,
    Di(i32),
    Programma(usize),
}

/// Una cosa in programma: app, ora (vuota = tutto il giorno), titolo e il resto.
pub(super) struct Voce(AppKind, String, String, String);

impl Desk {
    /// Avvisi per app, il più nuovo davanti: (app, primo, quanti).
    fn gruppi(&self) -> Vec<(AppKind, usize, usize)> {
        let mut v: Vec<(AppKind, usize, usize)> = Vec::new();
        for (i, n) in self.notifs.iter().enumerate() {
            match v.iter_mut().find(|e| e.0 == n.app) {
                Some(e) => e.2 += 1,
                None => v.push((n.app, i, 1)),
            }
        }
        v
    }

    /// Alta una riga di avviso: di più se dietro ce ne sono altri della stessa app.
    fn alta_avviso(&self, quanti: usize) -> i32 {
        let th = &self.th;
        (th.fs * 5 / 2 + 24).max(52) + if quanti > 1 { th.fs_small * 5 / 4 + 4 } else { 0 }
    }

    pub(super) fn giorno_layout(&self) -> Giorno {
        let th = &self.th;
        let (wmax, hmax) = (self.w - 16, self.h - th.bar_h - 14);
        let g = self.gruppi();
        let serve = th.fs * 5 / 4 + 40 + g.iter().map(|e| self.alta_avviso(e.2) + 4).sum::<i32>() + 60;
        let largo = wmax >= 440;
        let stretto = wmax < 600 || hmax < 440;
        let m = if stretto { 14 } else { 24 };
        let (due, sopra) = (largo && !g.is_empty(), !largo && !g.is_empty());
        let px = ((if due { wmax * 48 / 100 } else { wmax } - 2 * m) / 7).clamp(18, if largo { 38 } else { 50 });
        // In piedi (telefono) gli avvisi stanno sopra il giorno e ne prendono al massimo metà.
        let testa = if sopra { serve.min(hmax / 2) } else { 0 };
        let h = hmax - testa;
        let big = if h < 340 { th.fs_title } else { th.fs * 2 };
        let mese = m + th.fs_small * 5 / 4 + big * 5 / 4 + if big < th.fs * 2 { 8 } else if stretto { 14 } else { 20 };
        let lettere = mese + if stretto { 28 } else { 36 };
        let griglia = lettere + th.fs_small * 5 / 4 + 4;
        let prog = |n: i32| if n > 0 { 22 + th.fs_small * 5 / 4 + n * (th.fs * 2 + 2) } else { 0 };
        let righe = if (h - griglia - m - prog(3)) / 5 >= 22 { 3 } else { 0 };
        let py = ((h - griglia - m - prog(righe)) / 5).clamp(13, px.min(33));
        let alto = (griglia + 5 * py + prog(righe) + m).min(h);
        let gw = 7 * px + 2 * m;
        let (w, tot) = if due { (gw + (wmax - gw).min(332), alto.max(serve.min(hmax))) } else { (gw, testa + alto) };
        let x = if self.cfg.notif_top { (self.w - w) / 2 } else { self.w - w - 8 };
        let r = Rect::new(x, th.bar_h + 6, w, tot);
        let avvisi = if due { Rect::new(r.x, r.y, w - gw, tot) } else { Rect::new(r.x, r.y, if sopra { w } else { 0 }, testa) };
        let giorno = Rect::new(r.r() - gw, r.y + testa, gw, tot - testa);
        Giorno { r, avvisi, giorno, m, big, passo: (px, py), righe, mese: giorno.y + mese, lettere: giorno.y + lettere }
    }

    /// Le righe degli avvisi: app e dove stanno.
    pub(super) fn notif_rows(&self) -> Vec<(AppKind, Rect)> {
        let g = self.giorno_layout();
        let a = g.avvisi;
        let mut y = a.y + g.m + self.th.fs * 5 / 4 + 12;
        let mut v = Vec::new();
        for (app, _, n) in self.gruppi() {
            let h = self.alta_avviso(n);
            if a.w == 0 || y + h > a.b() - 52 {
                break;
            }
            v.push((app, Rect::new(a.x + g.m - 8, y, a.w - 2 * g.m + 16, h)));
            y += h + 4;
        }
        v
    }

    /// Il mese in vista: primo giorno (dal 2000), giorno d'oggi.
    fn mese_in_vista(&self) -> (i32, i32) {
        let t = self.time;
        let k = t.year as i32 * 12 + t.month as i32 - 1 + self.foglio_mese;
        (days(k.div_euclid(12), k.rem_euclid(12) as u32 + 1, 1), days(t.year as i32, t.month, t.day))
    }

    /// Le celle dei giorni del mese in vista.
    fn giorni_mese(&self, g: &Giorno) -> Vec<(i32, Rect)> {
        let (n0, _) = self.mese_in_vista();
        let (_, m, _) = ymd(n0);
        let quanti = (28..=31).take_while(|&d| ymd(n0 + d - 1).1 == m).count() as i32 + 27;
        let y0 = g.lettere + self.th.fs_small * 5 / 4 + 4;
        // Sei settimane nello spazio di cinque: le righe si stringono, il foglio resta alto uguale.
        let sett = (wd(n0) as i32 + quanti + 6) / 7;
        let py = if sett > 5 { g.passo.1 * 5 / sett } else { g.passo.1 };
        (0..quanti)
            .map(|d| {
                let k = wd(n0) as i32 + d;
                (n0 + d, Rect::new(g.giorno.x + g.m + k % 7 * g.passo.0, y0 + k / 7 * py, g.passo.0, py))
            })
            .collect()
    }

    /// Quel che le app hanno in programma nel giorno `n` (giorni dal 2000). I timer stanno nei cartellini.
    pub(super) fn programma(&self, n: i32) -> Vec<Voce> {
        let mut v: Vec<&(AppKind, u32, String)> = self.alarms.iter().filter(|a| (a.1 / 86_400) as i32 == n && !a.2.starts_with("Timer finito") && !(a.0 == AppKind::Calendar && a.1 % 60 == 2)).collect();
        v.sort_by_key(|a| a.1);
        v.into_iter()
            .map(|a| {
                let (t, b) = a.2.split_once(": ").unwrap_or((&a.2, ""));
                // L'ora è già davanti: «Sveglia delle 07:30» qui è «Sveglia».
                let t = if a.0 == AppKind::Clock && t.starts_with("Sveglia delle ") { "Sveglia" } else { t };
                let m = a.1 % 86_400 / 60;
                Voce(a.0, if m == 0 { String::new() } else { format!("{}:{:02}", m / 60, m % 60) }, t.into(), b.into())
            })
            .collect()
    }

    /// Il giorno scelto nel mese, se no oggi.
    fn giorno_scelto(&self) -> i32 {
        self.foglio_giorno.unwrap_or(self.mese_in_vista().1)
    }

    /// Righe del programma disegnate: zona e posto in `programma` (l'ultima può dire «e altri N»).
    fn righe_programma(&self, g: &Giorno) -> Vec<Rect> {
        let h = self.th.fs * 2 + 2;
        let y = g.giorno.b() - g.m - g.righe * h + 4;
        (0..g.righe).map(|i| Rect::new(g.giorno.x + g.m - 8, y + i * h, g.giorno.w - 2 * g.m + 16, h)).collect()
    }

    /// I pezzi che si premono, da quello più sopra.
    pub(super) fn giorno_pezzi(&self) -> Vec<(Rect, Pezzo)> {
        let g = self.giorno_layout();
        let mut v = Vec::new();
        for (i, (_, r)) in self.notif_rows().into_iter().enumerate() {
            v.push((Rect::new(r.r() - 32, r.y + 8, 24, 24), Pezzo::Togli(i)));
            v.push((r, Pezzo::Avviso(i)));
        }
        let a = g.avvisi;
        if a.w > 0 {
            let y = a.b() - g.m - 24;
            v.push((Rect::new(a.x + g.m, y, a.w / 2 - g.m, 28), Pezzo::Silenzio));
            let w = (self.th.fs * 9).min(a.w / 2 - g.m);
            v.push((Rect::new(a.r() - g.m - w, y, w, 28), Pezzo::Cancella));
        }
        let d = g.giorno;
        let k = 26;
        v.push((Rect::new(d.r() - g.m - k, g.mese, k, k), Pezzo::Mese(1)));
        v.push((Rect::new(d.r() - g.m - 2 * k - 6, g.mese, k, k), Pezzo::Mese(-1)));
        v.push((Rect::new(d.x + g.m - 8, d.y + g.m, d.w - 2 * g.m - 2 * k, g.mese + k - d.y - g.m), Pezzo::Oggi));
        v.extend(self.giorni_mese(&g).into_iter().map(|(n, r)| (r, Pezzo::Di(n))));
        let n = self.programma(self.giorno_scelto()).len();
        v.extend(self.righe_programma(&g).into_iter().take(n).enumerate().map(|(i, r)| (r, Pezzo::Programma(i))));
        v
    }

    /// Per i test: dove sta un pezzo del foglio («Togli(0)», «Mese(1)», «Silenzio»…).
    pub fn giorno_rect(&self, nome: &str) -> Option<Rect> {
        self.giorno_pezzi().into_iter().find(|e| format!("{:?}", e.1) == nome).map(|e| e.0)
    }

    pub(super) fn giorno_premi(&mut self, p: Pezzo) {
        self.scene_ok = false;
        match p {
            Pezzo::Togli(i) => self.notif_open(i, true),
            Pezzo::Avviso(i) => self.notif_open(i, false),
            Pezzo::Silenzio => self.focus_mode = !self.focus_mode,
            Pezzo::Cancella => {
                self.notifs.clear();
                self.ksel = 0;
            }
            Pezzo::Mese(d) => self.foglio_mese = (self.foglio_mese + d).clamp(-1200, 1200),
            Pezzo::Oggi => (self.foglio_mese, self.foglio_giorno) = (0, None),
            Pezzo::Di(n) => self.foglio_giorno = Some(n),
            Pezzo::Programma(i) => {
                if let Some(&Voce(a, ..)) = self.programma(self.giorno_scelto()).get(i).as_deref() {
                    self.overlay = Overlay::None;
                    self.open(a, None);
                }
            }
        }
    }

    pub(super) fn notif_click(&mut self, x: i32, y: i32) {
        if let Some(e) = self.giorno_pezzi().into_iter().find(|e| e.0.contains(x, y)) {
            self.giorno_premi(e.1);
        }
    }

    /// Avviso `i` (riga di `notif_rows`): toglie quelli della sua app e, se non `togli`, la apre.
    pub(super) fn notif_open(&mut self, i: usize, togli: bool) {
        let Some(&(a, _)) = self.notif_rows().get(i) else { return };
        self.notifs.retain(|n| n.app != a);
        self.ksel = self.ksel.min(self.notif_rows().len());
        if !togli {
            self.overlay = Overlay::None;
            self.open(a, None);
        }
    }

    /// Una riga degli avvisi: l'app, il più nuovo e quanti altri.
    fn paint_avviso(&self, p: &mut Painter, ic: &mut Icons, app: AppKind, r: Rect, n: &Notif, quanti: usize) {
        let (th, tr) = (self.th, crate::lang::tr);
        let sotto = |r: &Rect, d: &Desk| r.contains(d.mx, d.my);
        let hot = sotto(&r, self);
        if hot {
            p.rrect(r, 14, th.hover);
        }
        draw_app(p, ic, app.icon(), Rect::new(r.x + 8, r.y + 8, 36, 36));
        let (tx, ty) = (r.x + 54, r.y + 9);
        // L'ora a destra; sotto il puntatore al suo posto c'è la × che toglie l'avviso.
        let min = self.now.wrapping_sub(n.at) / 60_000;
        let ago = if min == 0 { tr("ora").to_string() } else if min < 60 { format!("{min} min") } else { format!("{} h", min / 60) };
        let aw = p.text_w(th.fs_small, &ago);
        if hot {
            let q = Rect::new(r.r() - 32, r.y + 8, 24, 24);
            p.circle(q.cx(), q.cy(), 11, if sotto(&q, self) { th.control } else { th.sel_soft });
            draw_sym(p, ic, Sym::Close, q.centered(10, 10), th.text2);
        } else {
            p.text(r.r() - aw - 10, ty + 1, th.fs_small, &ago, th.text3);
        }
        p.text_fit(tx, ty, th.fs, &n.title, th.text, r.r() - tx - aw.max(24) - 16, Weight::Bold);
        p.text_fit(tx, ty + th.fs * 5 / 4 + 1, th.fs, &n.body, th.text2, r.r() - tx - 12, Weight::Regular);
        if quanti > 1 {
            // Chi scrive ha un nome nel titolo: «e un altro da Luca».
            let da = self.notifs.iter().filter(|m| m.app == app).nth(1).filter(|m| quanti == 2 && m.title != n.title && matches!(app, AppKind::Messages | AppKind::Mail | AppKind::Phone));
            let s = match da {
                Some(m) => format!("{} {}", tr("e un altro da"), m.title),
                None if quanti == 2 => tr("e un altro").into(),
                None => format!("{} {}", tr("e altri"), quanti - 1),
            };
            let y = ty + th.fs * 5 / 2 + 6;
            p.rrect(Rect::new(tx, y + th.fs_small / 2 - 1, 12, 5), 2, th.sel_soft);
            p.text_fit(tx + 18, y, th.fs_small, &s, th.text2, r.r() - tx - 30, Weight::Regular);
        }
    }

    pub(super) fn paint_notifications(&mut self, p: &mut Painter) {
        let (th, tr) = (self.th, crate::lang::tr);
        let t = ease((self.now.wrapping_sub(self.overlay_t0) * 1024 / 240).min(1024) as i32, self.cfg.spring);
        let (old, oy) = (p.opacity, p.oy);
        p.opacity = (t * 255 / 1024).clamp(0, 255) as u32;
        p.oy -= (1024 - t) * 16 / 1024 * p.s / 256;
        let g = self.giorno_layout();
        self.paper(p, g.r, 34.min(g.m + 10));
        let sotto = |r: &Rect, d: &Desk| r.contains(d.mx, d.my);
        let (a, d) = (g.avvisi, g.giorno);
        if a.w > 0 {
            let x = a.x + g.m;
            p.text_b(x, a.y + g.m, th.fs, "Avvisi", th.text);
            let w = p.text_w_ex(th.fs, "Avvisi", crate::text::Face::Ui, Weight::Bold);
            p.text(x + w + 8, a.y + g.m, th.fs, &self.notifs.len().to_string(), th.text3);
            match a.b() == d.b() {
                true => p.fill(Rect::new(a.r(), a.y + g.m, 1, a.h - 2 * g.m), th.sep),
                false => p.fill(Rect::new(x, a.b(), a.w - 2 * g.m, 1), th.sep),
            }
            self.avvisi_righe.inizio();
            self.avvisi_righe.azioni[1] = Some((Sym::Trash, "Togli".into()));
            for ((app, r), (_, i, quanti)) in self.notif_rows().into_iter().zip(self.gruppi()) {
                let n = self.notifs[i].clone();
                let (mut righe, mut ic) = (core::mem::take(&mut self.avvisi_righe), core::mem::take(&mut self.icons));
                righe.posa(p, Some(&mut ic), r, &th, |p, ic, r| ic.into_iter().for_each(|ic| self.paint_avviso(p, ic, app, r, &n, quanti)));
                (self.avvisi_righe, self.icons) = (righe, ic);
            }
        }
        // Il giorno: di oggi, sempre; il mese si sfoglia sotto.
        let (n0, oggi) = self.mese_in_vista();
        let (x, scelto) = (d.x + g.m, self.giorno_scelto());
        let nome = |n: i32| tr(WEEKDAYS_LONG[(wd(n) + 1) % 7]);
        let data = |n: i32| format!("{} {}", ymd(n).2, crate::fs::lower(tr(MONTHS_LONG[ymd(n).1 as usize - 1])));
        ui::occhiello(p, x, d.y + g.m, d.w - 2 * g.m, nome(oggi), &th);
        p.title_fit(x - 1, d.y + g.m + th.fs_small * 5 / 4 + 4, g.big, &data(oggi), th.text, d.w - 2 * g.m);
        let (y, m, _) = ymd(n0);
        p.text(x, g.mese + (26 - th.fs * 5 / 4) / 2, th.fs, &format!("{} {y}", tr(MONTHS_LONG[m as usize - 1])), th.text2);
        let pezzi = self.giorno_pezzi();
        for (r, k) in &pezzi {
            match *k {
                Pezzo::Mese(v) => {
                    p.circle(r.cx(), r.cy(), 13, if sotto(r, self) { th.sel_soft } else { th.hover });
                    draw_sym(p, &mut self.icons, if v < 0 { Sym::Back } else { Sym::Forward }, r.centered(12, 12), th.text);
                }
                Pezzo::Silenzio => {
                    ui::toggle(p, Rect::new(r.x, r.y, 34, r.h), self.focus_mode, &th);
                    p.text_fit(r.x + 44, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, "Silenzio", th.text2, r.w - 44, Weight::Regular);
                }
                Pezzo::Cancella => ui::button(p, *r, "Cancella tutti", false, &th),
                _ => {}
            }
        }
        for (i, l) in ["L", "M", "M", "G", "V", "S", "D"].iter().enumerate() {
            p.text_center(Rect::new(x + i as i32 * g.passo.0, g.lettere, g.passo.0, th.fs_small * 5 / 4), th.fs_small, l, th.text3, Weight::Regular);
        }
        for (n, r) in self.giorni_mese(&g) {
            let k = (r.h.min(r.w) / 2 - 1).max(6);
            let bianco = th.on(th.accent);
            if n == oggi {
                p.circle(r.cx(), r.cy(), k, th.accent);
            } else if n == scelto || sotto(&r, self) {
                p.circle(r.cx(), r.cy(), k, if n == scelto { th.sel_soft } else { th.hover });
            }
            let c = if n == oggi { bianco } else if wd(n) > 4 { th.text2 } else { th.text };
            p.text_center(r, th.fs.min(r.h - 2), &ymd(n).2.to_string(), c, if n == oggi { Weight::Bold } else { Weight::Regular });
            // Un puntino sotto i giorni con qualcosa (accanto, se le righe sono strette); le sveglie di
            // ogni giorno non contano.
            if self.programma(n).iter().any(|e| e.0 != AppKind::Clock) {
                let (x, y) = if r.h >= 26 { (r.cx(), r.cy() + k - 4) } else { (r.cx() + k + 3, r.cy() - 4) };
                p.circle(x, y, 2, if n == oggi && r.h >= 26 { bianco } else { th.green });
            }
        }
        let righe = self.righe_programma(&g);
        if let Some(r0) = righe.first() {
            let y = r0.y - 8 - th.fs_small * 5 / 4;
            p.fill(Rect::new(x, y - 12, d.w - 2 * g.m, 1), th.sep);
            let s = if scelto == oggi { tr("Oggi").to_uppercase() } else { format!("{} {}", nome(scelto), data(scelto)).to_uppercase() };
            p.text_fit(x, y, th.fs_small, &s, th.text3, d.w - 2 * g.m, Weight::Bold);
            let mut v = self.programma(scelto);
            let suona = |v: &Voce| v.0 == AppKind::Clock;
            // La prossima sveglia, se non è già nell'elenco di oggi.
            let sveglia = (scelto == oggi && !v.iter().any(suona)).then(|| (1..8).find_map(|k| self.programma(oggi + k).into_iter().find(suona).map(|e| (k, e.1)))).flatten();
            let posti = righe.len() - (sveglia.is_some() && v.len() < righe.len()) as usize;
            let resto = if v.len() > posti { v.len() + 1 - posti } else { 0 };
            v.truncate(posti - (resto > 0) as usize);
            let mut dove = righe.iter();
            if v.is_empty() {
                let r = dove.next().unwrap();
                p.text_fit(x, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, "Niente in programma", th.text2, d.w - 2 * g.m, Weight::Regular);
            }
            for Voce(app, ora, titolo, luogo) in v {
                let Some(r) = dove.next() else { break };
                if sotto(r, self) {
                    p.rrect(*r, r.h / 2, th.hover);
                }
                let y = r.y + (r.h - th.fs * 5 / 4) / 2;
                p.circle(x + 4, r.cy(), 4, if app == AppKind::Calendar { th.green } else { th.accent });
                let mut tx = x + 16;
                if !ora.is_empty() {
                    p.text(tx, y, th.fs, &ora, th.text2);
                    tx += p.text_w(th.fs, &ora) + 8;
                }
                let fine = r.r() - 10;
                tx += p.fit_raw(tx, y, th.fs, &titolo, th.text, fine - tx, crate::text::Face::Ui, Weight::Bold) + 6;
                if !luogo.is_empty() && fine - tx > 40 {
                    p.text_fit(tx, y, th.fs, &format!("· {}", tr(&luogo)), th.text2, fine - tx, Weight::Regular);
                }
            }
            if let Some(r) = if resto > 0 { dove.next() } else { None } {
                p.text(x + 16, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &format!("{} {resto}", tr("e altri")), th.text2);
            }
            if let (Some((k, ora)), Some(r)) = (sveglia, dove.next()) {
                draw_sym(p, &mut self.icons, Sym::Alarm, Rect::new(x - 2, r.cy() - 6, 13, 13), th.text2);
                let quando = if k == 1 { tr("domani").into() } else { crate::fs::lower(nome(oggi + k)) };
                p.text_fit(x + 16, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &format!("{} {quando} {} {ora}", tr("Sveglia"), tr("alle")), th.text2, d.w - 2 * g.m - 16, Weight::Regular);
            }
        }
        // I cerchi del mese dicono cosa fanno.
        if let Some((r, k)) = pezzi.into_iter().find(|e| matches!(e.1, Pezzo::Mese(_) | Pezzo::Togli(_)) && e.0.contains(self.mx, self.my)) {
            let s = match k {
                Pezzo::Mese(1) => "Mese dopo",
                Pezzo::Mese(_) => "Mese prima",
                _ => "Togli l'avviso · Canc",
            };
            self.paint_tip(p, (r, tr(s).into()));
        }
        p.opacity = old;
        p.oy = oy;
    }
}
