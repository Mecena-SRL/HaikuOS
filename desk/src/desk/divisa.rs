//! L'opera divisa (bibbia, «Il linguaggio delle app»): in un foglio due documenti, o due punti dello stesso, accanto o
//! uno sotto l'altro. La metà dove si scrive è sempre `Win::app`: titolo, menu, ricerca e riga in fondo sono i suoi
//! senza che le app facciano niente. L'altra sta qui, e se il documento è lo stesso ne riprende i cambiamenti
//! (`App::riprendi`) appena si salva.
use super::*;

pub(super) const DIVIDI: u16 = 46;
const VERSO: u16 = 47;
pub(super) const CHIUDI: u16 = 48;
/// Da qui i documenti che si possono mettere nella metà dove si scrive.
pub(super) const DOCUMENTO: u16 = 3040;
pub(super) const DOCUMENTO_FINE: u16 = DOCUMENTO + 7;
/// Quanto è larga o alta almeno una metà.
const MINIMA: (i32, i32) = (200, 110);
/// Da quanto non si tocca niente prima di salvare per l'altra metà.
pub(super) const PAUSA: u32 = 300;

pub(super) struct Divisa {
    pub(super) altra: Box<dyn App>,
    pub(super) doc: Option<Id>,
    /// Si scrive nella seconda.
    seconda: bool,
    sotto: bool,
    /// Quanto prende la prima, in millesimi.
    taglio: i32,
    /// Il documento letto l'ultima volta e da quando è così: le app fuori dal kernel si salvano da sé, a pezzi.
    visto: (u64, u32, bool),
    gen: u32,
}

/// Le app che si dividono. File e Terminale lo fanno da sé.
fn si_divide(k: AppKind) -> bool {
    matches!(k, AppKind::Editor | AppKind::Documents | AppKind::Griglia)
}

/// Un numero per dire se un documento è cambiato.
pub(crate) fn impronta(b: &[u8]) -> u64 {
    b.iter().fold(0xCBF2_9CE4_8422_2325, |h, &c| (h ^ c as u64).wrapping_mul(0x100_0000_01B3))
}

impl Divisa {
    /// Le due metà di `r`, e la maniglia fra loro.
    fn parti(&self, r: Rect) -> ([Rect; 2], Rect) {
        let (l, min) = if self.sotto { (r.h, MINIMA.1) } else { (r.w, MINIMA.0) };
        let a = (l * self.taglio / 1000).clamp(min.min(l / 2), (l - min).max(l / 2));
        if self.sotto {
            ([Rect::new(r.x, r.y, r.w, a), Rect::new(r.x, r.y + a + 1, r.w, r.h - a - 1)], Rect::new(r.cx() - 18, r.y + a - 2, 36, 5))
        } else {
            ([Rect::new(r.x, r.y, a, r.h), Rect::new(r.x + a + 1, r.y, r.w - a - 1, r.h)], Rect::new(r.x + a - 2, r.cy() - 18, 5, 36))
        }
    }
}

/// Il titolo di una metà e quel che c'è sotto.
fn testa(r: Rect, th: &Theme) -> (Rect, Rect) {
    r.split_top(if th.row_h >= 44 { th.fs * 3 } else { th.fs * 2 })
}

fn croce(t: Rect) -> Rect {
    Rect::new(t.r() - 6 - t.h + 6, t.y + 3, t.h - 6, t.h - 6)
}

/// Dove sta la riga degli strumenti `v` (`App::riga`) sopra alle due metà, che cominciano in `r`.
pub(super) fn riga(contenuto: Rect, r: Rect, v: [i32; 5]) -> Rect {
    Rect::new(contenuto.cx() - v[2] / 2, r.y - v[4] + v[1], v[2], v[3])
}

impl Win {
    /// L'app sotto (x, y), in un foglio diviso nelle metà `m`.
    pub(super) fn app_in(&mut self, m: Option<[Rect; 2]>, x: i32, y: i32) -> &mut Box<dyn App> {
        match (&mut self.divisa, m) {
            (Some(d), Some(m)) if m[!d.seconda as usize].contains(x, y) => &mut d.altra,
            _ => &mut self.app,
        }
    }

    /// Il foglio diviso in `r`: titoli, filo, e le app ognuna nel suo ritaglio, alzate della riga degli strumenti che
    /// sta sopra a tutte e due.
    pub(super) fn draw_divisa(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool, tira: bool) {
        let (Some(d), th) = (&mut self.divisa, *cx.th) else { return };
        let (m, maniglia) = d.parti(r);
        let mano = p.mano;
        p.fill(r, th.sep);
        for k in 0..2 {
            let qui = (k == 1) == d.seconda;
            let app = if qui { &mut self.app } else { &mut d.altra };
            let (t, q) = testa(m[k], &th);
            p.fill(t, th.toolbar);
            p.fill(Rect::new(t.x, t.b() - 1, t.w, 1), th.sep);
            let via = croce(t);
            let su = p.tocco(t) > 0;
            p.nome(t, crate::lang::tr(if qui { "Cambia documento" } else { "Scrivi qui · F6" }));
            if su || th.row_h >= 44 {
                ui::icon_button(p, cx.icons, via, Sym::Close, false, &th);
                p.nome(via, crate::lang::tr("Chiudi questa metà"));
            }
            let s = app.title(cx.fs);
            p.text_fit(t.x + 14, t.cy() - th.fs / 2 - 1, th.fs, &s, if qui && focus { th.text } else { th.text3 }, via.x - t.x - 18, if qui { Weight::Bold } else { Weight::Regular });
            if !qui {
                app.riga_su(true, 0);
            }
            let su = app.riga(p, &th).map_or(0, |v| v[4]);
            let old = p.clip_to(q);
            p.fill(q, th.window);
            // Nell'altra metà si clicca per andarci: niente si accende.
            p.mano = mano.filter(|_| qui);
            app.draw(cx, p, Rect::new(q.x, q.y - su, q.w, q.h + su), focus && qui);
            p.mano = mano;
            p.restore(old);
        }
        let zona = maniglia.inset_xy(if d.sotto { 0 } else { -4 }, if d.sotto { -4 } else { 0 });
        let calda = tira || p.tocco(zona) > 0;
        p.rrect(maniglia, 2, if calda { th.accent } else { fade(th.accent, 170) });
    }
}

impl Desk {
    /// Fra l'intestazione del foglio `i` e la riga in fondo.
    pub(super) fn intero(&self, i: usize) -> Rect {
        let (f, t) = (self.wins[i].frame, self.testa_h(i));
        Rect::new(f.x, f.y + t, f.w, f.h - t - self.foot_h(i))
    }

    /// Dove sta il contenuto del foglio `i`: sopra alla console, se c'è.
    pub(super) fn contenuto(&self, i: usize) -> Rect {
        let r = self.intero(i);
        Rect { h: r.h - self.prova_r(i, r).map_or(0, |s| s.h), ..r }
    }

    /// Quel che resta al foglio diviso sotto la riga degli strumenti, se non è salita nell'intestazione.
    pub(super) fn foglio_diviso(&self, i: usize) -> Option<Rect> {
        self.wins[i].divisa.as_ref().filter(|_| !self.bare(i))?;
        let mut r = self.contenuto(i);
        let h = self.unica(i).map_or(0, |(.., v)| v[4] * (1024 - self.su_e(i).0) / 1024);
        (r.y, r.h) = (r.y + h, r.h - h);
        Some(r)
    }

    /// Le due metà del foglio `i`, coi titoli.
    pub(super) fn meta(&self, i: usize) -> Option<[Rect; 2]> {
        let r = self.foglio_diviso(i)?;
        self.wins[i].divisa.as_ref().map(|d| d.parti(r).0)
    }

    /// Dove disegna l'app del foglio `i` (o la metà dove si scrive), sotto l'eventuale titolo della metà.
    pub(super) fn area_app(&self, i: usize) -> Rect {
        match (self.meta(i), &self.wins[i].divisa) {
            (Some(m), Some(d)) => testa(m[d.seconda as usize], &self.th).1,
            _ => self.contenuto(i),
        }
    }

    pub(super) fn riga_divisa(&self, i: usize, v: [i32; 5]) -> Rect {
        riga(self.contenuto(i), self.foglio_diviso(i).unwrap_or_default(), v)
    }

    /// Il titolo di una metà.
    pub(super) fn sul_titolo(&self, i: usize, x: i32, y: i32) -> bool {
        self.meta(i).is_some_and(|m| m.iter().any(|&m| testa(m, &self.th).0.contains(x, y)))
    }

    pub(super) fn divide(&self, i: usize) -> bool {
        self.wins[i].divisa.is_some()
    }

    fn puo_dividere(&self, i: usize) -> bool {
        let r = self.contenuto(i);
        self.unica_qui() && si_divide(self.wins[i].app.kind()) && (r.w > 2 * MINIMA.0 || r.h > 2 * MINIMA.1)
    }

    /// Le voci per i menu del foglio.
    pub(super) fn voci_divisa(&self, i: usize) -> Vec<MenuItem> {
        let mut v = Vec::new();
        if let Some(d) = &self.wins[i].divisa {
            v.push(MenuItem::new("Un foglio solo", "Ctrl Alt D", DIVIDI).sym(Sym::Doc));
            v.push(MenuItem::new(if d.sotto { "Una metà accanto all'altra" } else { "Una metà sotto l'altra" }, "", VERSO).sym(if d.sotto { Sym::Split } else { Sym::Sotto }));
        } else if self.puo_dividere(i) {
            v.push(MenuItem::new("Dividi in due", "Ctrl Alt D", DIVIDI).sym(Sym::Split));
        }
        v
    }

    /// I documenti da mettere nella metà dove si scrive: gli ultimi aperti con la stessa app.
    fn documenti_di(&self, k: AppKind) -> Vec<Id> {
        let vivo = |f: &Id| self.fs.get(*f).is_some_and(|n| crate::app::app_for_file(&n.kind, &n.name) == k) && !self.fs.is_within(*f, self.fs.trash);
        self.fs.recents.iter().rev().copied().filter(vivo).take(8).collect()
    }

    fn menu_meta(&mut self, i: usize, t: Rect) {
        let (id, qui) = (self.wins[i].id, self.wins[i].doc);
        let mut v: Vec<MenuItem> = Vec::new();
        for (k, f) in self.documenti_di(self.wins[i].app.kind()).into_iter().enumerate() {
            v.push(MenuItem::vera(self.fs.display_name(f), DOCUMENTO + k as u16).on(qui == Some(f)));
        }
        v.push(MenuItem::sep());
        v.extend(self.voci_divisa(i));
        v.push(MenuItem::new("Chiudi questa metà", "", CHIUDI).sym(Sym::Close));
        self.open_context(v, t.x + 8, t.b() + 2, Some(id));
    }

    /// `DIVIDI`, `VERSO`, `CHIUDI` e i documenti: vero se `id` è uno di loro.
    pub(super) fn divisa_menu(&mut self, w: u32, id: u16) {
        let Some(i) = self.index(w) else { return };
        match id {
            DIVIDI if self.divide(i) => self.chiudi_meta(i, false),
            DIVIDI => self.dividi(i),
            VERSO => self.wins[i].divisa.iter_mut().for_each(|d| d.sotto = !d.sotto),
            CHIUDI => self.chiudi_meta(i, true),
            _ => {
                let f = self.documenti_di(self.wins[i].app.kind()).get(id.wrapping_sub(DOCUMENTO) as usize).copied();
                f.into_iter().for_each(|f| self.metti_qui(w, f));
            }
        }
        self.scene_ok = false;
    }

    /// Divide il foglio `i`: accanto se c'è posto, se no sotto, con lo stesso documento dal suo inizio.
    fn dividi(&mut self, i: usize) {
        if !self.puo_dividere(i) {
            return;
        }
        let id = self.wins[i].id;
        self.congedate.clear();
        let doc = self.autosave(id);
        let Some(i) = self.index(id) else { return };
        let sotto = self.contenuto(i).w < 3 * MINIMA.0;
        self.affianca(i, doc, [0, sotto as i32, 500]);
    }

    /// Mette `doc` nell'altra metà del foglio `i`: se si scrive nella seconda, se sta sotto, quanto prende la prima.
    fn affianca(&mut self, i: usize, doc: Option<Id>, [seconda, sotto, taglio]: [i32; 3]) {
        let mut altra = self.wins[i].app.gemella(&self.fs, doc).unwrap_or_else(|| Self::make_app(self.wins[i].app.kind(), doc, &self.fs));
        altra.dorme(true);
        let visto = (doc.map_or(0, |f| impronta(self.fs.testo(f))), self.now, true);
        self.wins[i].divisa = Some(Box::new(Divisa { altra, doc, seconda: seconda > 0, sotto: sotto > 0, taglio: taglio.clamp(0, 1000), visto, gen: 0 }));
        self.scene_ok = false;
    }

    /// Com'è diviso il foglio `w`, per ritrovarlo alla prossima accensione (`tables_text`).
    pub(super) fn divisa_testo(&self, w: &Win) -> String {
        w.divisa.as_ref().map_or(String::new(), |d| {
            let f = d.doc.filter(|&f| self.fs.exists(f)).map_or("-".into(), |f| self.fs.path(f));
            format!("diviso {} {} {} {f}\n", d.seconda as u8, d.sotto as u8, d.taglio)
        })
    }

    /// Il contrario di `divisa_testo`, senza «diviso »; se il documento non c'è più il foglio resta intero.
    pub(super) fn divisa_leggi(&mut self, id: u32, t: &str) {
        let mut it = t.splitn(4, ' ');
        let v = [(); 3].map(|_| it.next().and_then(|n| n.parse().ok()).unwrap_or(0));
        let (Some(i), Some(path)) = (self.index(id), it.next()) else { return };
        let doc = self.fs.resolve(crate::fs::ROOT, path).filter(|_| path != "-");
        if self.puo_dividere(i) && (doc.is_some() || path == "-") {
            self.affianca(i, doc, v);
        }
    }

    /// Si scrive nell'altra metà.
    fn scambia(&mut self, i: usize) {
        let id = self.wins[i].id;
        self.cerca_su(i, false);
        self.autosave(id);
        let (Some(i), now) = (self.index(id), self.now) else { return };
        let w = &mut self.wins[i];
        let Some(d) = &mut w.divisa else { return };
        w.app.dorme(true);
        w.app.codice(haiku_testo::FERMO);
        core::mem::swap(&mut w.app, &mut d.altra);
        w.app.dorme(false);
        w.app.esegue();
        let di = w.doc.or(w.file);
        (w.file, w.doc) = (d.doc, d.doc);
        d.doc = di;
        d.seconda = !d.seconda;
        d.visto.1 = now;
        w.stato = (w.app.stato(), 0);
        w.fatto = None;
        w.scelti_r.clear();
        self.scene_ok = false;
    }

    /// Resta una metà sola: se ne va l'altra, o quella dove si scrive (`questa`).
    fn chiudi_meta(&mut self, i: usize, questa: bool) {
        let id = self.wins[i].id;
        if questa {
            self.scambia(i);
        } else {
            self.autosave(id);
        }
        let Some(i) = self.index(id) else { return };
        if let Some(d) = self.wins[i].divisa.take() {
            if let Some(f) = d.doc.filter(|&f| self.wins[i].doc != Some(f)) {
                self.fs.seal(f, self.now_min());
            }
            self.congeda(d.altra);
        }
        self.wins[i].app.dorme(false);
        self.scene_ok = false;
    }

    /// Un'app che si salva da sé dopo una pausa ha ancora un attimo per farlo, col foglio già chiuso.
    pub(super) fn congeda(&mut self, mut app: Box<dyn App>) {
        if app.is_iso() && app.kind() == AppKind::Editor {
            app.dorme(true);
            self.congedate.push((app, self.now));
        }
    }

    /// Il documento `f` nella metà dove si scrive; se è aperto in un altro foglio, viene qui.
    fn metti_qui(&mut self, id: u32, f: Id) {
        self.autosave(id);
        if self.index(id).is_none_or(|i| self.wins[i].doc == Some(f)) {
            return;
        }
        let altrove = self.wins.iter().find(|w| w.id != id && (w.doc == Some(f) || w.file == Some(f) || w.divisa.as_ref().is_some_and(|d| d.doc == Some(f)))).map(|w| (w.id, w.divisa.is_some(), w.doc == Some(f)));
        match altrove {
            Some((w, true, questa)) => self.index(w).into_iter().for_each(|i| self.chiudi_meta(i, questa)),
            Some((w, ..)) => self.close(w),
            None => {}
        }
        let ora = self.now_min();
        self.fs.touch_recent(f, ora);
        let Some(i) = self.index(id) else { return };
        if let Some(v) = self.wins[i].doc {
            self.fs.seal(v, ora);
        }
        if !self.wins[i].app.give(f) {
            self.wins[i].app = Self::make_app(self.wins[i].app.kind(), Some(f), &self.fs);
        }
        (self.wins[i].file, self.wins[i].doc) = (Some(f), Some(f));
    }

    /// Il foglio che ha `f` nell'altra metà: ci si va.
    pub(super) fn apri_meta(&mut self, f: Id) -> Option<u32> {
        let i = self.wins.iter().position(|w| w.doc != Some(f) && w.divisa.as_ref().is_some_and(|d| d.doc == Some(f)))?;
        let id = self.wins[i].id;
        self.scambia(i);
        self.focus_id(id);
        Some(id)
    }

    /// Il foglio `i` si è salvato in `f` (`prima` era un altro, o nessuno): l'altra metà lo riprende se è il suo.
    pub(super) fn divisa_salvata(&mut self, i: usize, prima: Option<Id>, f: Option<Id>) {
        let Some(d) = &mut self.wins[i].divisa else { return };
        if let Some(f) = f.filter(|_| d.doc == prima && prima.is_some() || d.doc == f) {
            d.doc = Some(f);
            if !d.altra.is_iso() {
                d.altra.riprendi(&self.fs, f);
            }
        }
    }

    /// Le app fuori dal kernel si salvano da sé, un pezzo per volta: quando il documento è fermo, chi non lo ha scritto
    /// lo rilegge. E le congedate se ne vanno.
    pub(super) fn divisa_tick(&mut self) {
        let now = self.now;
        self.congedate.retain(|c| now.wrapping_sub(c.1) < 1000);
        for w in &mut self.wins {
            let Some(d) = w.divisa.as_mut().filter(|d| d.altra.is_iso() && d.doc.is_some() && d.doc == w.doc) else { continue };
            let Some(f) = d.doc.filter(|&f| self.fs.exists(f)) else { continue };
            // Si rilegge solo se qualcosa nel disco è cambiato.
            let h = if core::mem::replace(&mut d.gen, self.fs.gen) == self.fs.gen { d.visto.0 } else { impronta(self.fs.testo(f)) };
            if h != d.visto.0 {
                d.visto = (h, now, false);
            } else if !d.visto.2 && now.wrapping_sub(d.visto.1) >= 120 {
                d.visto.2 = true;
                w.app.riprendi(&self.fs, f);
                d.altra.riprendi(&self.fs, f);
            }
        }
    }

    /// Un clic nel foglio diviso `i`: vero se era del filo o di un titolo. Nell'altra metà prima ci si va.
    pub(super) fn divisa_premi(&mut self, i: usize, x: i32, y: i32, clicks: u8) -> bool {
        let Some(r) = self.foglio_diviso(i) else { return false };
        if let Some((_, d)) = self.riga_alta(i).filter(|(b, _)| y < r.y && b.contains(x, y)) {
            let mut cx = ctx!(self);
            self.wins[i].app.down(&mut cx, x + d.0, y + d.1, clicks, self.mods);
            self.process_reqs();
            return true;
        }
        let id = self.wins[i].id;
        let Some(d) = &self.wins[i].divisa else { return false };
        let (m, seconda) = (d.parti(r).0, d.seconda);
        if self.filo_at(i, x, y).is_some() {
            if clicks == 2 {
                self.wins[i].divisa.iter_mut().for_each(|d| d.taglio = 500);
            } else {
                self.drag = Drag::Meta { id };
            }
            return true;
        }
        let Some(k) = (0..2).find(|&k| m[k].contains(x, y)) else { return y < r.y };
        let (altra, t) = ((k == 1) != seconda, testa(m[k], &self.th).0);
        if t.contains(x, y) {
            match (croce(t).inset(-2).contains(x, y), altra) {
                (true, _) => self.chiudi_meta(i, !altra),
                (_, true) => self.scambia(i),
                _ => self.menu_meta(i, t),
            }
            return true;
        }
        if altra {
            self.scambia(i);
        }
        false
    }

    /// Il filo fra le due metà, in (x, y): è in piedi?
    pub(super) fn filo_at(&self, i: usize, x: i32, y: i32) -> Option<bool> {
        let r = self.foglio_diviso(i)?;
        let d = self.wins[i].divisa.as_ref()?;
        let a = d.parti(r).0[0];
        let (dove, largo) = (if d.sotto { y - a.b() } else { x - a.r() }, if self.th.row_h >= 44 { 12 } else { 4 });
        (r.contains(x, y) && dove.abs() <= largo).then_some(!d.sotto)
    }

    pub(super) fn tira_filo(&mut self, id: u32, x: i32, y: i32) {
        let Some((i, r)) = self.index(id).and_then(|i| Some((i, self.foglio_diviso(i)?))) else { return };
        if let Some(d) = &mut self.wins[i].divisa {
            d.taglio = if d.sotto { (y - r.y) * 1000 / r.h.max(1) } else { (x - r.x) * 1000 / r.w.max(1) }.clamp(0, 1000);
        }
    }

    /// Ctrl+Alt+D divide o riunisce, F6 passa all'altra metà.
    pub(super) fn divisa_tasto(&mut self, k: Key, m: Mods) -> bool {
        let Some(i) = self.top_index().filter(|_| self.overlay == Overlay::None) else { return false };
        match k {
            Key::Char('d' | 'D') if m == (Mods { ctrl: true, alt: true, ..Mods::NONE }) && (self.divide(i) || self.puo_dividere(i)) => self.divisa_menu(self.wins[i].id, DIVIDI),
            Key::F(6) if m == Mods::NONE && self.divide(i) => self.scambia(i),
            _ => return false,
        }
        true
    }

    /// Le metà, il titolo di quella dove si scrive e quello dell'altra, per le prove.
    pub fn divisa_di(&self, id: u32) -> Option<([Rect; 2], bool, [String; 2])> {
        let i = self.index(id)?;
        let d = self.wins[i].divisa.as_ref()?;
        Some((self.meta(i)?, d.seconda, [self.wins[i].app.title(&self.fs), d.altra.title(&self.fs)]))
    }
}
