//! Menu delle app del telefono a tasti (docs/tastierino.md): come il menu di un Symbian o di un
//! Nokia, a **icone** (griglia 3 colonne) o a **elenco**, a scelta (Impostazioni › Menu, o il tasto
//! sinistro nel menu). Ci sono solo le app che stanno bene su uno schermo piccolo; le altre sono nella
//! cartella «Altre app». Le cifre 1-9 aprono la voce con quel numero.
use super::*;

/// Una voce del menu: app, la scheda Messaggi del Telefono, o la cartella delle altre app.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Voce {
    App(AppKind),
    Messaggi,
    Altre,
}

/// App adatte a 240×320 (provate una per una con `preview 240 320 DIR tastierino_app`), nell'ordine
/// del menu: comunicare, organizzare, ascoltare e guardare, strumenti, impostazioni.
const BASE: [Voce; 12] = [
    Voce::Messaggi,
    Voce::App(AppKind::Contacts),
    Voce::App(AppKind::Phone),
    Voce::App(AppKind::Calendar),
    Voce::App(AppKind::Clock),
    Voce::App(AppKind::Calculator),
    Voce::App(AppKind::Editor),
    Voce::App(AppKind::Photos),
    Voce::App(AppKind::Music),
    Voce::App(AppKind::Tools),
    Voce::App(AppKind::Dictionary),
    Voce::App(AppKind::Settings),
];

impl Desk {
    /// Voci del menu: le base e in fondo «Altre app»; dentro la cartella tutte le altre.
    fn voci_tasti(&self) -> Vec<Voce> {
        if self.tm_dentro {
            let mut v: Vec<AppKind> = ALL_APPS.iter().copied().chain([AppKind::About]).filter(|a| !BASE.contains(&Voce::App(*a))).collect();
            v.sort_by_key(|a| a.name());
            return v.into_iter().map(Voce::App).collect();
        }
        BASE.iter().copied().chain([Voce::Altre]).collect()
    }

    fn voce_nome(v: Voce) -> &'static str {
        match v {
            Voce::App(a) => a.name(),
            Voce::Messaggi => "Messaggi",
            Voce::Altre => "Altre app",
        }
    }

    fn voce_icona(v: Voce) -> AppIcon {
        match v {
            Voce::App(a) => a.icon(),
            Voce::Messaggi => AppKind::Mail.icon(),
            Voce::Altre => AppIcon::Folder,
        }
    }

    /// Colonne della griglia: tre, due sotto i 160 punti.
    fn tm_cols(&self) -> i32 {
        if !self.cfg.menu_icone {
            1
        } else if self.w < 160 {
            2
        } else {
            3
        }
    }

    /// Rettangolo di ogni voce visibile: la scelta resta sempre in vista.
    fn tm_celle(&self) -> Vec<(usize, Rect)> {
        let th = self.th;
        let area = Rect::new(0, th.bar_h + th.row_h, self.w, self.h - th.bar_h - 2 * th.row_h);
        let n = self.voci_tasti().len();
        let cols = self.tm_cols();
        let (cw, ch) = if cols == 1 { (area.w, th.row_h + 2) } else { (area.w / cols, (th.fs_small + 30).max(area.h / 4)) };
        let vis = (area.h / ch).max(1) * cols;
        let riga = (self.search_sel as i32 / cols) * cols;
        let first = (riga + cols - vis).max(0).min(((n as i32 + cols - 1) / cols * cols - vis).max(0));
        (first as usize..n.min((first + vis) as usize)).map(|i| {
            let k = i as i32 - first;
            (i, Rect::new(area.x + (k % cols) * cw, area.y + (k / cols) * ch, cw, ch))
        }).collect()
    }

    fn tm_apri(&mut self, v: Voce) {
        match v {
            Voce::Altre => {
                self.tm_dentro = true;
                self.search_sel = 0;
            }
            Voce::App(a) => self.hit_open(SearchHit::App(a)),
            Voce::Messaggi => {
                self.hit_open(SearchHit::App(AppKind::Phone));
                self.key(Key::Right, Mods::NONE);
            }
        }
    }

    /// Tasti del menu: croce, OK, Indietro (esce dalla cartella, poi chiude), cifre 1-9, tasto sinistro
    /// (cambia vista) gestito in `event`.
    pub(super) fn menu_tasti_key(&mut self, k: Key) {
        let v = self.voci_tasti();
        let (n, cols) = (v.len() as i32, self.tm_cols());
        let s = self.search_sel as i32;
        match k {
            Key::Esc if self.tm_dentro => {
                self.tm_dentro = false;
                self.search_sel = BASE.len();
            }
            Key::Esc => self.overlay = Overlay::None,
            Key::Enter => {
                if let Some(&x) = v.get(self.search_sel) {
                    self.tm_apri(x);
                }
            }
            Key::Left if cols > 1 => self.search_sel = ((s + n - 1) % n) as usize,
            Key::Right if cols > 1 => self.search_sel = ((s + 1) % n) as usize,
            Key::Up => self.search_sel = ((s - cols).rem_euclid(n)) as usize,
            Key::Down => self.search_sel = if s + cols < n { (s + cols) as usize } else { (s % cols) as usize },
            Key::Char(c @ '1'..='9') => {
                if let Some(&x) = v.get(c as usize - '1' as usize) {
                    self.tm_apri(x);
                }
            }
            _ => {}
        }
    }

    /// Tasto funzione sinistro dentro il menu: passa da icone a elenco e viceversa.
    pub(super) fn menu_tasti_vista(&mut self) {
        self.cfg.menu_icone = !self.cfg.menu_icone;
        self.scene_ok = false;
    }

    pub(super) fn paint_menu_tasti(&mut self, p: &mut Painter) {
        let th = self.th;
        let (voci, sel) = (self.voci_tasti(), self.search_sel);
        p.fill(Rect::new(0, th.bar_h, self.w, self.h - th.bar_h), th.window);
        let titolo = Rect::new(0, th.bar_h, self.w, th.row_h);
        p.fill(titolo, th.toolbar);
        p.text_b(6, titolo.y + (titolo.h - th.fs * 5 / 4) / 2, th.fs, crate::lang::tr(if self.tm_dentro { "Altre app" } else { "Menu" }), th.text);
        let num = format!("{}/{}", sel + 1, voci.len());
        let nw = p.text_w(th.fs_small, &num);
        p.text(self.w - nw - 6, titolo.y + (titolo.h - th.fs_small * 5 / 4) / 2, th.fs_small, &num, th.text2);
        let cols = self.tm_cols();
        for (i, r) in self.tm_celle() {
            let v = voci[i];
            let on = i == sel;
            let nome = crate::lang::tr(Self::voce_nome(v));
            if cols == 1 {
                if on {
                    p.rrect(r.inset_xy(3, 0), 3, th.text);
                }
                let ink = if on { th.window } else { th.text };
                let k = r.h - 6;
                draw_app(p, &mut self.icons, Self::voce_icona(v), Rect::new(r.x + 6, r.y + 3, k, k));
                let cifra = if i < 9 { format!("{} ", i + 1) } else { String::new() };
                p.text(r.x + 10 + k, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &format!("{cifra}{nome}"), ink);
            } else {
                if on {
                    p.rrect(r.inset(3), 4, th.text);
                }
                let ink = if on { th.window } else { th.text };
                let k = (r.w * 40 / 100).min(r.h - th.fs_small - 12);
                draw_app(p, &mut self.icons, Self::voce_icona(v), Rect::new(r.cx() - k / 2, r.y + 6, k, k));
                let lw = p.text_w(th.fs_small, nome).min(r.w - 6);
                p.text_fit(r.cx() - lw / 2, r.b() - th.fs_small - 6, th.fs_small, nome, ink, r.w - 6, Weight::Medium);
            }
        }
        // Tasti funzione: a sinistra la vista che si avrebbe premendo, OK al centro, Indietro a destra.
        let r = Rect::new(0, self.h - th.row_h, self.w, th.row_h);
        p.fill(r, th.toolbar);
        p.fill(Rect::new(0, r.y, r.w, 1), th.sep);
        let ty = r.y + (r.h - th.fs * 5 / 4) / 2;
        p.text(6, ty, th.fs + 1, crate::lang::tr(if self.cfg.menu_icone { "Elenco" } else { "Icone" }), th.text);
        let c = crate::lang::tr("Apri");
        let cw = p.text_w(th.fs_small, c);
        p.text(r.cx() - cw / 2, ty, th.fs_small, c, th.text2);
        let d = crate::lang::tr("Indietro");
        let dw = p.text_w(th.fs + 1, d);
        p.text(self.w - 6 - dw, ty, th.fs + 1, d, th.text);
    }
}
