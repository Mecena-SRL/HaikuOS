//! Portare col puntatore (bibbia §7, «Puntatore e trascinamento»). L'app dice cosa si porta
//! (`App::carried`) e in che cartella cadrebbe (`App::posa`); il sistema fa il resto, uguale ovunque:
//! dentro il foglio la cosa stessa sollevata, fuori un gettone, l'anello dove cade, il cartellino che
//! dice cosa succede, Ctrl per copiare, Esc per rinunciare.
use super::*;

/// Dove cadrebbe ciò che si porta.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Posa {
    /// Il Cestino, sull'Orizzonte o tra i luoghi di un foglio di File.
    Cestino(Option<u32>),
    /// L'app che lo apre.
    Apri(AppKind),
    /// Il foglio che se lo prende da sé, nel punto in cui cade.
    Dai(u32),
    /// La cartella che lo riceve e il foglio di File che la mostra (nessuno: la scrivania). Vero se è
    /// una cartella sotto il puntatore, che fermandosi si apre, e non quella già aperta.
    Cartella(Id, Option<(u32, bool)>),
}

/// Dove fermandosi 0,8 s succede qualcosa: un foglio viene davanti, una cartella si apre.
#[derive(Clone, Copy, PartialEq)]
enum Sosta {
    Foglio(u32),
    Cartella(u32, Id),
}

pub(super) struct Porta {
    /// I file, prima quello preso.
    ids: Vec<Id>,
    /// Il foglio da cui vengono (nessuno: la scrivania).
    foglio: Option<u32>,
    /// Dove stava quello preso, e dove l'ha preso la punta.
    da: Rect,
    presa: (i32, i32),
    sosta: Option<(Sosta, u32)>,
    scorso: u32,
}

/// «Sposta qui» e «Copia qui», lasciando ciò che si portava col tasto destro.
pub(super) const SPOSTA_QUI: u16 = 3027;
pub(super) const COPIA_QUI: u16 = 3028;

/// Quanto dura il ritorno al suo posto.
const TORNA: u32 = 200;

impl Desk {
    /// La figura e il nome di una cosa portata fuori dal suo foglio, nella pillola del sistema.
    pub(super) fn paint_gettone(&mut self, p: &mut Painter, x: i32, y: i32, nome: &str, f: Result<Id, AppIcon>) -> Rect {
        let th = self.th;
        let w = (p.text_w(th.fs, nome) + 54).min(260);
        let r = Rect::new(x.min(self.w - w - 8), y, w, 36);
        self.paper(p, r, 18);
        let t = Rect::new(r.x + 4, r.y + 4, 28, 28);
        match f {
            Ok(f) if matches!(self.fs.node(f).kind, Kind::Image { .. } | Kind::Video { .. }) => {
                let d = p.dev(t);
                p.image(self.thumbs.get(&self.fs, f, d.w, d.h), t, 14);
            }
            Ok(f) => draw_app(p, &mut self.icons, icona_di(&self.fs, f), t),
            Err(ic) => draw_tonda(p, &mut self.icons, ic, t),
        }
        p.text_fit(r.x + 40, r.y + (36 - th.fs * 5 / 4) / 2, th.fs, nome, th.text, w - 54, Weight::Regular);
        r
    }

    /// Si è mosso il puntatore, o Ctrl: dopo 4 punti si prende, poi si guarda dove cadrebbe.
    pub(super) fn porta_passo(&mut self) {
        let (x, y) = (self.mx, self.my);
        if self.porta.is_none() {
            let (_, px, py, _) = self.last_click;
            let (ids, da, foglio) = match self.drag {
                Drag::Icon { id } if crate::stile::mosso(x - px, y - py) => (vec![id], self.desk_icon_rect(id).unwrap_or_default(), None),
                Drag::App { id } => match self.index(id).and_then(|i| self.wins[i].app.carried()) {
                    Some((v, r)) => (v, r, Some(id)),
                    None => return,
                },
                _ => return,
            };
            let presa = ((px - da.x).clamp(0, da.w.max(0)), (py - da.y).clamp(0, da.h.max(0)));
            self.porta = Some(Porta { ids, foglio, da, presa, sosta: None, scorso: self.now });
        }
        let copia = self.mods.ctrl && matches!(self.posa(), Some((_, Posa::Cartella(..))));
        self.cursor = if copia { Cursor::Copy } else { Cursor::Arrow };
        self.scene_ok = false;
    }

    /// Il posto sotto il puntatore: il riquadro da accendere (vuoto: tutta la scrivania) e cosa succede.
    pub(super) fn posa(&self) -> Option<(Rect, Posa)> {
        let (x, y) = (self.mx, self.my);
        let ids = &self.porta.as_ref()?.ids;
        let fs = &self.fs;
        let apri = |r: Rect, k: AppKind| (k != AppKind::Files && ids.iter().any(|&f| fs.exists(f) && !fs.node(f).is_dir())).then_some((r, Posa::Apri(k)));
        // Mai dentro sé stessa, né (spostando) dove sta già.
        let ci_sta = |d: Id| ids.iter().all(|&f| fs.exists(f) && !fs.is_within(d, f)) && (self.mods.ctrl || ids.iter().any(|&f| fs.node(f).parent != d));
        let cade = |r: Rect, d: Id, w: Option<(u32, bool)>| if d == fs.trash { Some((r, Posa::Cestino(w.map(|w| w.0)))) } else { ci_sta(d).then_some((r, Posa::Cartella(d, w))) };
        if self.dock_visible() {
            if let Some(&(it, r)) = self.dock_layout().0.iter().find(|(_, r)| r.inset(-6).contains(x, y)) {
                return match it {
                    DockItem::Trash => Some((r, Posa::Cestino(None))),
                    DockItem::Scaricati => cade(r, fs.downloads, None),
                    DockItem::App(k) | DockItem::Gruppo(k) => apri(r, k),
                    DockItem::Sheet(w) => self.index(w).and_then(|i| apri(r, self.wins[i].app.kind())),
                    _ => None,
                };
            }
        }
        if let Some(i) = self.win_at(x, y) {
            let w = &self.wins[i];
            if w.app.prende(x, y) {
                return Some((w.frame, Posa::Dai(w.id)));
            }
            if w.app.kind() != AppKind::Files {
                return apri(w.frame, w.app.kind());
            }
            let (r, d, sua) = w.app.posa(fs, x, y)?;
            return cade(r, d, Some((w.id, !sua)));
        }
        let icona = self.desk_icons().into_iter().find(|e| e.1.contains(x, y) && fs.node(e.0).is_dir() && !ids.contains(&e.0));
        icona.map_or_else(|| cade(Rect::default(), fs.desktop, None), |(d, r)| cade(r, d, None))
    }

    /// Vero se in (x, y) c'è un file che si può prendere: lì il tasto destro può anche portarlo.
    pub(super) fn si_porta(&self, x: i32, y: i32) -> bool {
        if self.overlay != Overlay::None || self.aiuto.asking || y < self.th.bar_h || self.dock_visible() && self.sulle_isole(x, y) && self.dock_layout().1.contains(x, y) {
            return false;
        }
        match self.win_at(x, y) {
            Some(i) => self.wins[i].app.si_porta(x, y),
            None => self.cfg.desktop_icons && self.desk_icons().iter().any(|e| e.1.contains(x, y)),
        }
    }

    /// Lasciato: succede quello che diceva il cartellino, senza domande; dove non si può, torna. Col
    /// tasto destro, se il posto è una cartella, prima si sceglie nel menu.
    pub(super) fn porta_lascia(&mut self) {
        let (dove, scegli) = (self.posa(), core::mem::take(&mut self.scegli));
        let Some(c) = self.porta.take() else { return };
        if let (true, Some((_, Posa::Cartella(d, _)))) = (scegli, dove) {
            let altrove = c.ids.iter().any(|&f| self.fs.node(f).parent != d);
            self.lasciata = Some((c, dove));
            let v = vec![MenuItem::new("Sposta qui", "", SPOSTA_QUI).enabled(altrove), MenuItem::new("Copia qui", "", COPIA_QUI)];
            return self.open_context(v, self.mx, self.my, None);
        }
        // La mano ha tremato: era un clic, si apre il menu del file.
        let (_, px, py, _) = self.last_click;
        if scegli && dove.is_none() && (self.mx - px).abs().max((self.my - py).abs()) < 16 {
            return self.right_click(px, py);
        }
        self.porta_posa(c, dove, self.mods.ctrl);
    }

    /// Scelto nel menu dopo averla portata col tasto destro.
    pub(super) fn porta_scelta(&mut self, copia: bool) {
        if let Some((c, dove)) = self.lasciata.take() {
            self.porta_posa(c, dove, copia);
        }
    }

    fn porta_posa(&mut self, c: Porta, dove: Option<(Rect, Posa)>, copia: bool) {
        match dove.map(|d| d.1) {
            None => self.torna = Some((c, (self.mx, self.my), self.now)),
            Some(Posa::Cestino(None)) => {
                self.butta(c.ids);
                self.desk_sel = None;
            }
            Some(Posa::Apri(k)) => {
                for f in c.ids {
                    if self.fs.exists(f) && !self.fs.node(f).is_dir() {
                        self.open(k, Some(f));
                    }
                }
            }
            Some(Posa::Dai(w)) => {
                self.focus_id(w);
                if let Some(i) = self.index(w) {
                    let mut cx = ctx!(self);
                    self.wins[i].app.molla(&mut cx, &c.ids, self.mx, self.my);
                }
            }
            Some(q @ (Posa::Cestino(Some(w)) | Posa::Cartella(_, Some((w, _))))) => {
                if let Some(i) = self.index(w) {
                    let d = if let Posa::Cartella(d, _) = q { d } else { self.fs.trash };
                    let mut cx = ctx!(self);
                    self.wins[i].app.riceve(&mut cx, &c.ids, d, copia);
                    self.process_reqs();
                    self.touched(w);
                }
            }
            Some(Posa::Cartella(d, None)) => self.sposta(c.ids, d, copia),
        }
    }

    /// Sposta o copia sulla scrivania (o da lì), e lo dice con «Annulla» per 8 s.
    fn sposta(&mut self, ids: Vec<Id>, d: Id, copia: bool) {
        let (mut nuovi, mut mossi, min) = (Vec::new(), Vec::new(), self.now_min());
        let copia = copia || ids.first().is_some_and(|&i| self.fs.altro_disco(i, d));
        for f in ids {
            let da = self.fs.node(f).parent;
            let r = if copia { self.fs.copy_to(f, d, min).map(|n| nuovi.push(n)) } else { self.fs.move_to(f, d).map(|_| mossi.push((f, da))) };
            if let Err(e) = r {
                self.notify(AppKind::Files, &self.fs.display_name(f), e);
            }
        }
        let n = nuovi.len() + mossi.len();
        if n > 0 && !self.fs.si_scrive(d) {
            if copia { self.segna(Passo::Nuovi(nuovi), "Copia") } else { self.segna(Passo::Spostati(mossi), "Sposta") }
            self.avviso = Some((spostati(n, copia), self.now));
        }
    }

    /// Esc: niente succede, la cosa torna al suo posto. Vero se si portava qualcosa.
    pub(super) fn porta_rinuncia(&mut self) -> bool {
        let Some(c) = self.porta.take() else { return false };
        self.scegli = false;
        if let Drag::App { id } = self.drag {
            if let Some(i) = self.index(id) {
                let mut cx = ctx!(self);
                self.wins[i].app.up(&mut cx, i32::MIN / 2, i32::MIN / 2);
            }
            self.process_reqs();
        }
        self.torna = Some((c, (self.mx, self.my), self.now));
        self.drag = Drag::None;
        self.scene_ok = false;
        true
    }

    /// Col tempo: fermi 0,8 s un foglio viene davanti o una cartella si apre, vicino al bordo l'elenco
    /// scorre, chi torna arriva. Vero se c'è da ridisegnare presto.
    pub(super) fn porta_tick(&mut self) -> bool {
        if let Some((_, _, t0)) = self.torna {
            self.scene_ok = false;
            if self.now.wrapping_sub(t0) >= TORNA {
                self.torna = None;
            }
        }
        let (x, y, now) = (self.mx, self.my, self.now);
        let Some(c) = &self.porta else { return self.torna.is_some() };
        let (prima, scorso) = (c.sosta, c.scorso);
        let pillola = self.dock_layout().0.into_iter().find(|(_, r)| self.dock_visible() && r.contains(x, y)).map(|e| e.0);
        let su = match pillola {
            Some(DockItem::Sheet(w)) => Some(Sosta::Foglio(w)),
            Some(DockItem::App(k) | DockItem::Gruppo(k)) => self.wins.iter().rev().find(|w| w.space == self.space && w.app.kind() == k).map(|w| Sosta::Foglio(w.id)),
            _ => match (self.win_at(x, y).and_then(|i| self.head_at(i, x, y)), self.posa()) {
                (Some(fogli::Head::Tab(t)), _) => Some(Sosta::Foglio(t)),
                (_, Some((_, Posa::Cartella(d, Some((w, true)))))) => Some(Sosta::Cartella(w, d)),
                _ => None,
            },
        };
        let sosta = su.map(|s| prima.filter(|p| p.0 == s).unwrap_or((s, now)));
        let pronta = sosta.filter(|s| s.1 != u32::MAX && now.wrapping_sub(s.1) >= 800);
        let c = self.porta.as_mut().unwrap();
        // Fatta una volta non si ripete finché non ci si sposta.
        c.sosta = if pronta.is_some() { sosta.map(|s| (s.0, u32::MAX)) } else { sosta };
        match pronta.map(|s| s.0) {
            Some(Sosta::Foglio(w)) => {
                self.focus_id(w);
                self.scene_ok = false;
            }
            Some(Sosta::Cartella(w, d)) => {
                if let Some(i) = self.index(w) {
                    self.wins[i].app.give(d);
                    self.touched(w);
                    self.scene_ok = false;
                }
            }
            None => {}
        }
        if let Some(i) = self.win_at(x, y).filter(|&i| now.wrapping_sub(scorso) >= 60 && self.wins[i].app.kind() == AppKind::Files) {
            let f = self.wins[i].frame;
            let (su, giu) = (f.y + self.top_h(i), f.b() - self.foot_h(i));
            let v = if (su..su + 28).contains(&y) { 1 } else if (giu - 28..giu).contains(&y) { -1 } else { 0 };
            if v != 0 {
                self.porta.as_mut().unwrap().scorso = now;
                let mut cx = ctx!(self);
                self.wins[i].app.wheel(&mut cx, x, y, v);
                self.scene_ok = false;
            }
        }
        true
    }

    /// Ciò che si porta, l'anello dove cade e il cartellino.
    pub(super) fn paint_porta(&mut self, p: &mut Painter) {
        if let Some((c, da, t0)) = self.torna.take() {
            let e = ease((self.now.wrapping_sub(t0) * 1024 / TORNA).min(1024) as i32, false);
            let a = (c.da.x + c.presa.0, c.da.y + c.presa.1);
            let old = p.opacity;
            p.opacity = old * (1024 - e as u32 * 3 / 4) / 1024;
            self.paint_cosa(p, &c, da.0 + (a.0 - da.0) * e / 1024, da.1 + (a.1 - da.1) * e / 1024);
            p.opacity = old;
            self.torna = Some((c, da, t0));
        }
        // Una tessera dell'Orizzonte: il gettone sopra la punta, fuori dall'Orizzonte si toglie.
        if let Drag::Dock { k, moving: true, .. } = self.drag {
            let (x, y) = (self.mx, self.my);
            // Sulla barra il gettone sta sopra, per non coprire le altre che fanno posto.
            let via = self.posto_via();
            let su = self.dock_layout_raw(false).1.y - 42;
            let r = self.paint_gettone(p, x - 18, if via || su < self.h / 2 { y - 44 } else { su.min(y - 44) }, k.name(), Err(k.icon()));
            if via {
                self.paint_tip(p, (Rect::new(r.x, r.y, r.w, self.h - r.y), crate::lang::tr("Togli dall'Orizzonte").into()));
            }
            return;
        }
        let dove = self.posa();
        let Some(c) = self.porta.take() else { return };
        if let Some((r, _)) = dove.filter(|d| !d.0.is_empty()) {
            // Righe e tessere hanno l'anello tondo, cartelle e fogli gli angoli della carta.
            p.stroke(r.inset(-4), if r.h <= 48 { r.h / 2 + 4 } else { 12 }, 2, self.th.accent);
        }
        let r = self.paint_cosa(p, &c, self.mx, self.my);
        if let Some((_, q)) = dove {
            let tr = crate::lang::tr;
            let t = match q {
                Posa::Cestino(_) => crate::lang::say("Nel Cestino", "To the Trash").into(),
                Posa::Dai(w) => format!("{} {}", crate::lang::say("Lascia in", "Drop in"), self.index(w).map_or("", |i| self.wins[i].app.kind().name())),
                Posa::Apri(k) => format!("{} {}", tr("Apri con"), k.name()),
                Posa::Cartella(d, _) => {
                    let say = crate::lang::say;
                    let verbo = if self.scegli { say("Sposta o copia", "Move or copy") } else if self.mods.ctrl { say("Copia", "Copy") } else { say("Sposta", "Move") };
                    format!("{verbo} {} {}", say(if d == self.fs.desktop { "sulla" } else { "in" }, "to"), self.fs.display_name(d))
                }
            };
            // In fondo allo schermo il cartellino sale sopra il gettone.
            self.paint_tip(p, (if r.b() < self.my { Rect::new(r.x, r.y, r.w, self.h - r.y) } else { r }, t));
        }
        self.porta = Some(c);
    }

    /// La cosa portata con la punta in (x, y): sollevata dentro il suo foglio, fuori un gettone; se sono
    /// di più la pila e il numero.
    fn paint_cosa(&mut self, p: &mut Painter, c: &Porta, x: i32, y: i32) -> Rect {
        let th = self.th;
        let n = c.ids.len() as i32;
        let Some(&f) = c.ids.first().filter(|&&f| self.fs.exists(f)) else { return Rect::default() };
        let casa = self.win_at(x, y).filter(|&i| Some(self.wins[i].id) == c.foglio && !c.da.is_empty());
        let r = if let Some(i) = casa {
            let r = Rect::new(x - c.presa.0, y - c.presa.1, c.da.w, c.da.h);
            for k in (1..n.min(3)).rev() {
                let q = r.offset(4 * k, 4 * k);
                p.rrect(q, 8, th.window);
                p.stroke(q, 8, 1, th.glass_border);
            }
            self.paper(p, r, 8);
            let mut cx = ctx!(self);
            self.wins[i].app.paint_carried(&mut cx, p, r);
            r
        } else {
            let y = if y + 84 > self.h { y - 48 } else { y + 20 };
            let nome = self.fs.display_name(f);
            self.paint_gettone(p, x + 24, y, &nome, Ok(f))
        };
        if n > 1 {
            let t = format!("{n}");
            let w = (p.text_w(th.fs_small, &t) + 12).max(20);
            let b = Rect::new(r.r() + 6 - w, r.y - 6, w, 20);
            p.rrect(b, 10, th.accent);
            p.text_center(b, th.fs_small, &t, th.on(th.accent), Weight::Bold);
        }
        r
    }
}

/// «3 file spostati», per l'avviso con «Annulla».
pub fn spostati(n: usize, copia: bool) -> String {
    use crate::lang::say;
    match (n, copia) {
        (1, false) => say("File spostato", "File moved").into(),
        (1, true) => say("File copiato", "File copied").into(),
        (_, false) => format!("{n} {}", say("file spostati", "files moved")),
        (_, true) => format!("{n} {}", say("file copiati", "files copied")),
    }
}
