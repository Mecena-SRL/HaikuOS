//! Impostazioni di sistema: le scelte del configuratore diventano controlli che cambiano la
//! scrivania a caldo (aspetto, accento, dock, finestre, scrivanie, testo). L'ultimo pannello
//! mostra le 104 risposte del configuratore incorporate nel sistema.
use crate::app::*;
use crate::config::{ButtonStyle, DockHide, DockPos, Forma, Mode, TitleAlign, Wallpaper, ACCENTS, QUESTIONS};
use crate::fs::Fs;
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui;
use crate::updates::{self, Status, Updates};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Appearance,
    Dock,
    Windows,
    Spaces,
    Display,
    Keys,
    Updates,
    Security,
    Privacy,
    Configurator,
}

const PANES: [(Pane, Sym, &str, u32); 10] = [
    (Pane::Appearance, Sym::Brush, "Aspetto", 0x3F5FA8),
    (Pane::Spaces, Sym::Spaces, "Tavoli", 0x5E9B62),
    (Pane::Dock, Sym::Dock, "Orizzonte e Indice", 0x4B4E9A),
    (Pane::Windows, Sym::Window, "Fogli e finestre", 0x30B0C7),
    (Pane::Keys, Sym::Keyboard, "Tasti e comandi", 0x636366),
    (Pane::Display, Sym::Display, "Schermo e testo", 0xD9813B),
    (Pane::Privacy, Sym::Control, "Permessi", 0x5856D6),
    (Pane::Security, Sym::Lock, "Persone e password", 0xC8553D),
    (Pane::Updates, Sym::Download, "Sistema e aggiornamenti", 0x32ADE6),
    (Pane::Configurator, Sym::Sliders, "Avanzate", 0x7A7F8C),
];

/// Parole che fanno trovare un pannello in Cerca, nell'ordine di `PANES` (sinonimi di carta).
pub const PANE_WORDS: [&str; 10] = [
    "sfondo tema scuro colori luce",
    "tavoli scrivanie spazi",
    "orizzonte dock barra indice launchpad",
    "finestre fogli sigillo",
    "tastiera scorciatoie tasti mouse mano comandi",
    "schermo testo carattere dimensione forma telefono tablet console",
    "permessi privacy fotocamera microfono",
    "password persone utenti sicurezza",
    "aggiornamenti sistema versione",
    "avanzate configuratore",
];

/// Nomi dei pannelli, nell'ordine delle voci di menu 1000+ (Indice e Cerca).
pub fn pane_names() -> impl Iterator<Item = &'static str> {
    PANES.iter().map(|p| p.2)
}

/// Scorciatoie da tastiera: Super è del sistema, Ctrl e i tasti F sono dell'app (docs/carta-e-luce.md §4).
pub const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("Sistema", "Super", "Indice: app, fogli recenti e comandi"),
    ("Sistema", "Super Spazio", "Cerca app, file e comandi"),
    ("Sistema", "Super Tab", "Tavoli"),
    ("Sistema", "Super Ctrl ← →", "Tavolo precedente o successivo"),
    ("Sistema", "Alt Tab", "Passa tra le finestre con miniature"),
    ("Sistema", "Super ò", "Passa tra le finestre dell'app"),
    ("Sistema", "Super D", "Mostra la scrivania"),
    ("Sistema", "Super I", "Impostazioni"),
    ("Sistema", "Super L", "Blocca lo schermo"),
    ("Sistema", "Ctrl Alt Esc", "Forza l'uscita dalle app"),
    ("Cattura", "Stamp", "Schermo, finestra, zona o registrazione"),
    ("Cattura", "Maiusc Stamp", "Subito tutto lo schermo"),
    ("Finestre", "Super ← →", "Affianca a sinistra o a destra"),
    ("Finestre", "Super ↑", "Massimizza o ripristina"),
    ("Finestre", "Super ↓", "Riduci"),
    ("Finestre", "Super H", "Nascondi l'app"),
    ("Finestre", "F11", "Schermo intero"),
    ("Finestre", "Ctrl W", "Chiudi la finestra"),
    ("Finestre", "Ctrl Q", "Esci dall'app"),
    ("File", "Invio", "Apri"),
    ("File", "F2", "Rinomina"),
    ("File", "Spazio", "Anteprima rapida"),
    ("File", "Canc", "Sposta nel Cestino"),
    ("File", "Alt ← →", "Indietro e avanti"),
    ("File", "Alt ↑", "Cartella superiore"),
    ("File", "Ctrl Maiusc N", "Nuova cartella"),
    ("File", "Ctrl 1 2 3 4", "Icone, compatta, dettagli, colonne"),
    ("File", "Ctrl L", "Scrivi il percorso"),
    ("File", "Ctrl F", "Cerca"),
    ("File", "Ctrl H", "File nascosti"),
    ("File", "Ctrl T", "Nuova scheda"),
    ("File", "F3", "Dividi la vista"),
    ("File", "F4", "Terminale"),
];

pub struct Settings {
    pub pane: Pane,
    side: Vec<(Rect, Pane)>,
    hits: Vec<(Rect, u16)>,
    sliders: Vec<(Rect, u16)>,
    drag: Option<u16>,
    scroll: i32,
    view: Rect,
    content_h: i32,
    pub updates: Updates,
    /// Nuova password (mostrata a pallini).
    pub pw: ui::TextField,
    /// Pagina con le categorie a caselle (Indietro dal pannello la riapre).
    pub home: bool,
    /// Casella selezionata nella pagina delle categorie (frecce + Conferma).
    sel: usize,
    /// Colonne della pagina delle categorie, dall'ultimo disegno.
    cols: usize,
    /// Passo del primo avvio (0-4); 5 = fatto o saltato.
    wizard: usize,
}

impl Settings {
    pub fn new() -> Settings {
        Settings { pane: Pane::Appearance, side: Vec::new(), hits: Vec::new(), sliders: Vec::new(), drag: None, scroll: 0, view: Rect::default(), content_h: 0, updates: Updates::new(), pw: ui::TextField::default(), home: true, sel: 0, cols: 1, wizard: if crate::setup::is_done() { 5 } else { 0 } }
    }

    /// Applica un controllo (id) alla configurazione.
    fn apply(&mut self, cx: &mut Ctx, id: u16) {
        // Aggiornamenti: nessuna sorgente GitHub è ancora collegata: il controllo risulta "non configurato".
        match id {
            110 => {
                self.updates.check(None);
                return;
            }
            111 => {
                self.updates.install(None);
                return;
            }
            // Permessi delle app isolate: 200 + programma * 8 + bit.
            200..=263 => {
                let (prog, bit) = ((id - 200) / 8, 1u32 << ((id - 200) % 8));
                let name = crate::apps::iso::PROGS[prog as usize].title;
                crate::perms::set(name, bit, crate::perms::get(name).1 & bit == 0);
                return;
            }
            112 => {
                self.updates.auto = !self.updates.auto;
                return;
            }
            120 if !self.pw.text.is_empty() => {
                cx.reqs.push(Req::SetPassword(Some(core::mem::take(&mut self.pw.text))));
                self.pw.set("");
                return;
            }
            94 | 95 => {
                crate::lang::set(if id == 95 { crate::lang::Lang::En } else { crate::lang::Lang::It });
                cx.reqs.push(Req::Restyle);
                return;
            }
            121 => {
                cx.reqs.push(Req::SetPassword(None));
                self.pw.set("");
                return;
            }
            130 => {
                self.wizard += 1;
                if self.wizard >= 5 {
                    crate::setup::finish();
                }
            }
            131 => {
                crate::setup::finish();
                self.wizard = 5;
            }
            132 => {
                crate::setup::finish();
                self.pane = WIZARD[self.wizard.min(4)].2;
                self.wizard = 5;
                self.home = false;
            }
            _ => {}
        }
        let c = &mut *cx.cfg;
        match id {
            1 => c.mode = Mode::Light,
            2 => c.mode = Mode::Dark,
            3 => c.mode = Mode::Auto,
            10..=17 => c.accent = (id - 10) as usize,
            20 => c.blur = !c.blur,
            30 => c.dock = if c.dock == DockPos::Bottom { DockPos::Bottom } else { DockPos::Floating },
            31 => c.dock = DockPos::Bottom,
            32 => c.dock = DockPos::Left,
            33 => c.dock = DockPos::Right,
            70 => c.dock = if c.dock == DockPos::Floating { DockPos::Bottom } else { DockPos::Floating },
            71 => c.dock_start = !c.dock_start,
            72 => c.dock_hide = DockHide::Never,
            73 => c.dock_hide = DockHide::Auto,
            74 => c.dock_hide = DockHide::Dodge,
            75 => c.dock_hide = DockHide::Fullscreen,
            76 => c.task_line = false,
            77 => c.task_line = true,
            78 => c.dock_trash = !c.dock_trash,
            79 => c.dock_minimized = !c.dock_minimized,
            80 => c.launch = if c.launch == crate::config::Launch::Bounce { crate::config::Launch::Progress } else { crate::config::Launch::Bounce },
            81 => c.dynamic_spaces = !c.dynamic_spaces,
            82 => c.hot_corner = !c.hot_corner,
            83 => c.full_space = !c.full_space,
            84 => c.clock_center = !c.clock_center,
            85 => c.status_pill = !c.status_pill,
            34 => c.magnify = if c.magnify > 100 { 100 } else { 150 },
            35 => c.dock_hide = if c.dock_hide == DockHide::Auto { DockHide::Fullscreen } else { DockHide::Auto },
            36 => c.desktop_icons = !c.desktop_icons,
            37 => c.wallpaper = Wallpaper::Dynamic,
            38 => c.wallpaper = Wallpaper::Single,
            39 => c.wallpaper = Wallpaper::Solid,
            40 => c.buttons_left = true,
            41 => c.buttons_left = false,
            42 => c.buttons = ButtonStyle::Lights,
            43 => c.buttons = ButtonStyle::Flat,
            44 => c.title = TitleAlign::Toolbar,
            45 => c.title = TitleAlign::Center,
            46 => c.title = TitleAlign::Left,
            47 => c.anim_ms = if c.anim_ms > 0 { 0 } else { 260 },
            48 => c.spring = !c.spring,
            49 => c.tiling = !c.tiling,
            50 => c.hover_symbols = !c.hover_symbols,
            51 => c.buttons = ButtonStyle::Boxed,
            29 => c.dock = DockPos::Panel,
            28 => c.dock = DockPos::Horizon,
            90..=93 => c.preset((id - 90) as u8),
            130..=134 => c.forma = [Forma::Auto, Forma::Scrivania, Forma::Tablet, Forma::Telefono, Forma::Console][(id - 130) as usize],
            60 => c.spaces = (c.spaces + 1).min(9),
            61 => c.spaces = c.spaces.saturating_sub(1).max(1),
            _ => return,
        }
        cx.reqs.push(Req::Restyle);
    }

    fn slider_set(&mut self, cx: &mut Ctx, id: u16, v: i32) {
        let c = &mut *cx.cfg;
        match id {
            100 => c.radius_u = 1 + v * 4 / 1000,
            103 => c.magnify = 100 + v * 100 / 1000,
            101 => c.dock_size = 32 + v * 48 / 1000,
            102 => c.text_pct = 100 + v * 100 / 1000,
            _ => return,
        }
        cx.reqs.push(Req::Restyle);
    }

    fn row(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, label: &str, sub: &str) -> Rect {
        let th = cx.th;
        let (label, sub) = (crate::lang::tr(label), crate::lang::tr(sub));
        if sub.is_empty() {
            p.text(r.x + 14, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, label, th.text);
        } else {
            p.text(r.x + 14, r.y + 6, th.fs, label, th.text);
            p.text(r.x + 14, r.y + 8 + th.fs + 2, th.fs_small, sub, th.text2);
        }
        Rect::new(r.r() - 220, r.y, 206, r.h)
    }

    fn choice(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, opts: &[(&str, u16, bool)]) {
        let th = *cx.th;
        let n = opts.len() as i32;
        let seg = Rect::new(r.x, r.y + (r.h - 26) / 2, r.w, 26);
        p.rrect(seg, 7, th.sel_soft);
        for (i, (label, id, on)) in opts.iter().enumerate() {
            let sr = ui::seg_rect(seg, n as usize, i);
            if *on {
                p.shadow(sr.inset(2), 5, 3, 1, rgba(0, 40));
                p.rrect(sr.inset(2), 5, if th.dark { rgb(0x5A5A5E) } else { rgb(0xFFFFFF) });
            }
            p.text_center(sr, th.fs_small, label, th.text, if *on { Weight::Medium } else { Weight::Regular });
            self.hits.push((sr, *id));
        }
    }

    fn toggle_at(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, on: bool, id: u16) {
        let tr = Rect::new(r.r() - 40, r.y, 40, r.h);
        ui::toggle(p, tr, on, cx.th);
        self.hits.push((tr, id));
    }
}

/// Passi del primo avvio: titolo, cosa si sceglie e il pannello dove sta.
const WIZARD: [(&str, &str, Pane); 5] = [
    ("Lingua e ora", "Lingua, data e ora stanno in Sistema e aggiornamenti.", Pane::Updates),
    ("Luce", "Automatica segue l'ora; fissa tiene una luce sola. Sta in Aspetto.", Pane::Appearance),
    ("Mano e tasti", "Mano destra o sinistra e profilo dei tasti. Stanno in Tasti e comandi.", Pane::Keys),
    ("Atmosfera", "Carta, luce e accento come li vuoi tu. Sta in Aspetto.", Pane::Appearance),
    ("Password", "Password e chiave di recupero. Stanno in Persone e password.", Pane::Security),
];

impl Settings {
    /// Primo avvio in cinque passi, una pagina alla volta (1a: caselle grandi per il resto).
    fn draw_wizard(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let area = r.inset_xy(20, 8);
        self.view = area;
        let (title, text, _) = WIZARD[self.wizard];
        let n = format!("Primo avvio · passo {} di 5", self.wizard + 1);
        p.text_b(area.x, area.y + 6, th.fs, &n, th.text2);
        p.text_b(area.x, area.y + 14 + th.fs, th.fs * 3 / 2, crate::lang::tr(title), th.text);
        p.text(area.x, area.y + 26 + th.fs * 5 / 2, th.fs, crate::lang::tr(text), th.text2);
        let by = area.b() - th.row_h - 12;
        let bw = 96;
        let last = self.wizard == 4;
        let (go, goid) = if last { ("Fatto", 130) } else { ("Avanti", 130) };
        let btns = [("Salta", 131, false), ("Apri", 132, false), (go, goid, true)];
        for (i, (label, id, primary)) in btns.iter().enumerate() {
            let br = Rect::new(area.x + area.w - (3 - i as i32) * (bw + 12), by, bw, th.row_h + 4);
            ui::button(p, br, crate::lang::tr(label), *primary, &th);
            self.hits.push((br, *id));
        }
    }

    /// Pagina delle categorie: una casella per pannello, con icona e parola (1a).
    fn draw_home(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let area = r.inset_xy(20, 8);
        self.view = area;
        let small = r.h < 400;
        let (tw_min, th_h) = if small { (120, 44) } else { (170, 92) };
        let cols = ((area.w + 16) / (tw_min + 16)).max(1);
        self.cols = cols as usize;
        let tw = (area.w - (cols - 1) * 16) / cols;
        let k = if small { 26 } else { 44 };
        for (i, (pn, sym, label, col)) in PANES.iter().enumerate() {
            let (c, rw) = (i as i32 % cols, i as i32 / cols);
            let tr = Rect::new(area.x + c * (tw + 16), area.y + rw * (th_h + 16), tw, th_h);
            let on = self.sel == i;
            p.rrect(tr, 6, if on { th.accent } else { th.sel_soft });
            let ib = if small { Rect::new(tr.x + 10, tr.y + (tr.h - k) / 2, k, k) } else { Rect::new(tr.x + (tr.w - k) / 2, tr.y + 12, k, k) };
            p.rrect(ib, 6, rgb(*col));
            draw_sym(p, cx.icons, *sym, ib.inset(k / 5), rgb(0xFFFFFF));
            let ty = if small { tr.y + (tr.h - th.fs) / 2 } else { tr.y + 12 + k + 10 };
            let (tx, tww) = if small { (ib.r() + 10, tr.w - k - 30) } else { (tr.x + 8, tr.w - 16) };
            let tc = if on { rgb(0xFFFFFF) } else { th.text };
            p.text_fit(tx, ty, th.fs, crate::lang::tr(label), tc, tww, Weight::Regular);
            self.side.push((tr, *pn));
        }
        self.content_h = area.h;
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

impl App for Settings {
    fn kind(&self) -> AppKind {
        AppKind::Settings
    }
    fn title(&self, _fs: &Fs) -> String {
        if self.home {
            return crate::lang::tr("Impostazioni").into();
        }
        crate::lang::tr(PANES.iter().find(|p| p.0 == self.pane).map(|p| p.2).unwrap_or("Impostazioni")).into()
    }
    fn size(&self) -> (i32, i32) {
        (780, 560)
    }
    fn min_size(&self) -> (i32, i32) {
        (420, 320)
    }
    fn sidebar(&self) -> i32 {
        if self.home {
            0
        } else {
            210
        }
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let sb = if r.w < 520 { 0 } else { 210 };
        self.side.clear();
        self.hits.clear();
        self.sliders.clear();
        if self.home {
            if self.wizard < 5 {
                self.draw_wizard(cx, p, r);
            } else {
                self.draw_home(cx, p, r);
            }
            return;
        }
        if sb > 0 {
            let mut y = r.y + 6;
            // Utente in cima.
            p.circle(r.x + 30, y + 18, 16, th.sel_soft);
            draw_sym(p, cx.icons, Sym::User, Rect::new(r.x + 20, y + 8, 20, 20), th.text2);
            p.text_m(r.x + 54, y + 6, th.fs, cx.user.0, th.text);
            p.text(r.x + 54, y + 8 + th.fs, th.fs_small, crate::lang::tr(if cx.user.1 { "Amministratore" } else { "Utente standard" }), th.text2);
            y += 50;
            for (pn, s, label, col) in PANES {
                let ir = Rect::new(r.x + 8, y, sb - 16, th.row_h + 2);
                if self.pane == pn {
                    p.rrect(ir, 6, th.accent);
                }
                let k = th.row_h - 6;
                let ib = Rect::new(ir.x + 6, ir.y + (ir.h - k) / 2, k, k);
                p.rrect(ib, 5, rgb(col));
                draw_sym(p, cx.icons, s, ib.inset(k / 5), rgb(0xFFFFFF));
                p.text_fit(ib.r() + 8, ir.y + (ir.h - th.fs * 5 / 4) / 2, th.fs, crate::lang::tr(label), if self.pane == pn { rgb(0xFFFFFF) } else { th.text }, ir.w - k - 20, Weight::Regular);
                self.side.push((ir, pn));
                y += th.row_h + 4;
            }
        }
        let area = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1, r.h).inset_xy(20, 8);
        self.view = area;
        let old = p.clip_to(Rect::new(area.x - 20, area.y - 8, area.w + 40, area.h + 16));
        let mut y = area.y + 6 - self.scroll;
        let rh = th.row_h + 18;
        let cfg = *cx.cfg;
        macro_rules! group {
            ($n:expr) => {{
                let g = Rect::new(area.x, y, area.w, rh * $n);
                ui::group(p, g, &th);
                for k in 1..$n {
                    p.fill(Rect::new(g.x + 14, g.y + k * rh, g.w - 28, 1), th.sep);
                }
                let gy = y;
                y += rh * $n + 18;
                gy
            }};
        }
        match self.pane {
            Pane::Appearance => {
                // Anteprime chiaro / scuro / automatico.
                let pw = ((area.w - 40) / 3).min(150);
                for (i, (label, id, on)) in [("Chiaro", 1u16, cfg.mode == Mode::Light), ("Scuro", 2, cfg.mode == Mode::Dark), ("Automatico", 3, cfg.mode == Mode::Auto)].iter().enumerate() {
                    let pr = Rect::new(area.x + i as i32 * (pw + 20), y, pw, pw * 2 / 3);
                    let (bg, fg) = match i {
                        0 => (rgb(0xE8EBF0), rgb(0xFFFFFF)),
                        1 => (rgb(0x1E2430), rgb(0x22355A)),
                        _ => (rgb(0x8A95A8), rgb(0xE5E5EA)),
                    };
                    p.rrect(pr, 8, bg);
                    if i == 2 {
                        let half = Rect::new(pr.x + pr.w / 2, pr.y, pr.w / 2, pr.h);
                        let oc = p.clip_to(half);
                        p.rrect(pr, 8, rgb(0x1E2430));
                        p.restore(oc);
                    }
                    p.rrect(Rect::new(pr.x + 12, pr.y + 12, pr.w - 24, pr.h - 24), 5, fg);
                    p.rrect(Rect::new(pr.x + 12, pr.y + 12, pr.w - 24, 8), 3, rgb(cfg.accent_rgb()));
                    if *on {
                        p.stroke(pr.inset(-3), 10, 3, th.accent);
                    }
                    p.text_center(Rect::new(pr.x, pr.b() + 4, pr.w, th.fs + 8), th.fs_small, crate::lang::tr(label), th.text, Weight::Medium);
                    self.hits.push((pr, *id));
                }
                y += pw * 2 / 3 + th.fs + 24;
                let g = group!(2);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Lingua", "");
                let en = crate::lang::get() == crate::lang::Lang::En;
                self.choice(p, cx, c, &[("Italiano", 94, !en), ("English", 95, en)]);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Disposizione", "Barra, pannello, finestre e panoramica");
                let k = cfg.dock == DockPos::Panel && cfg.status_pill && !cfg.global_menu;
                self.choice(p, cx, Rect::new(c.x - 60, c.y, c.w + 60, c.h), &[("HaikuOS", 90, k), ("macOS", 91, cfg.global_menu), ("GNOME", 92, cfg.dock == DockPos::Floating && !cfg.global_menu), ("KDE", 93, cfg.buttons == ButtonStyle::Boxed)]);
                let g = group!(3);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Colore d'accento", "");
                let n = ACCENTS.len() as i32;
                for (i, (col, _)) in ACCENTS.iter().enumerate() {
                    let cx2 = c.x + 10 + i as i32 * (c.w - 10) / n;
                    let cr = Rect::new(cx2, c.cy() - 9, 18, 18);
                    p.circle(cr.cx(), cr.cy(), 9, rgb(*col));
                    if cfg.accent == i {
                        p.circle(cr.cx(), cr.cy(), 3, rgb(0xFFFFFF));
                    }
                    self.hits.push((cr.inset(-2), 10 + i as u16));
                }
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Raggio degli angoli", "Finestre e pannelli");
                let sr = Rect::new(c.x + 10, c.y, c.w - 10, c.h);
                ui::slider(p, sr, (cfg.radius_u - 1) * 1000 / 4, &th);
                self.sliders.push((sr, 100));
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Materiale sfocato", "Barra, dock, menu e pannelli");
                self.toggle_at(p, cx, c, cfg.blur, 20);
            }
            Pane::Dock => {
                let g = group!(4);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Posizione", "");
                let bottom = matches!(cfg.dock, DockPos::Floating | DockPos::Bottom);
                self.choice(p, cx, Rect::new(c.x - 200, c.y, c.w + 200, c.h), &[("Orizzonte", 28, cfg.dock == DockPos::Horizon), ("Sinistra", 32, cfg.dock == DockPos::Left), ("In basso", 30, bottom), ("Destra", 33, cfg.dock == DockPos::Right), ("Pannello", 29, cfg.dock == DockPos::Panel)]);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Staccato dai bordi", "Dock fluttuante con margine");
                self.toggle_at(p, cx, c, cfg.dock == DockPos::Floating, 70);
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Allinea all'inizio", "Icone a sinistra (o in alto) invece che al centro");
                self.toggle_at(p, cx, c, cfg.dock_start, 71);
                let c = self.row(p, cx, Rect::new(area.x, g + 3 * rh, area.w, rh), "Dimensione", &format!("{} punti", cfg.dock_size));
                let sr = Rect::new(c.x + 10, c.y, c.w - 10, c.h);
                ui::slider(p, sr, (cfg.dock_size - 32) * 1000 / 48, &th);
                self.sliders.push((sr, 101));
                let g = group!(2);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Ingrandimento", "Le icone crescono sotto il puntatore");
                self.toggle_at(p, cx, c, cfg.magnify > 100, 34);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Quanto ingrandire", &format!("{}%", cfg.magnify.max(100)));
                let sr = Rect::new(c.x + 10, c.y, c.w - 10, c.h);
                ui::slider(p, sr, (cfg.magnify - 100).clamp(0, 100) * 10, &th);
                self.sliders.push((sr, 103));
                let g = group!(1);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Nascondi", "");
                self.choice(p, cx, Rect::new(c.x - 180, c.y, c.w + 180, c.h), &[("Mai", 72, cfg.dock_hide == DockHide::Never), ("Sempre", 73, cfg.dock_hide == DockHide::Auto), ("Evita finestre", 74, cfg.dock_hide == DockHide::Dodge), ("Schermo intero", 75, cfg.dock_hide == DockHide::Fullscreen)]);
                let g = group!(4);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Indicatore delle app aperte", "");
                self.choice(p, cx, c, &[("Punto", 76, !cfg.task_line), ("Linea", 77, cfg.task_line)]);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Rimbalzo all'avvio", "Altrimenti barra di avanzamento");
                self.toggle_at(p, cx, c, cfg.launch == crate::config::Launch::Bounce, 80);
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Finestre ridotte nel Dock", "Altrimenti nell'icona dell'app");
                self.toggle_at(p, cx, c, cfg.dock_minimized, 79);
                let c = self.row(p, cx, Rect::new(area.x, g + 3 * rh, area.w, rh), "Cestino nel Dock", "");
                self.toggle_at(p, cx, c, cfg.dock_trash, 78);
                let g = group!(2);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Icone sulla scrivania", "");
                self.toggle_at(p, cx, c, cfg.desktop_icons, 36);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Sfondo", "");
                self.choice(p, cx, Rect::new(c.x - 60, c.y, c.w + 60, c.h), &[("Dinamico", 37, cfg.wallpaper == Wallpaper::Dynamic), ("Tramonto", 38, cfg.wallpaper == Wallpaper::Single), ("Tinta", 39, cfg.wallpaper == Wallpaper::Solid)]);
                self.row(p, cx, Rect::new(area.x, y, area.w, rh), "Suggerimento", "Trascina un'icona del Dock per riordinarla, fuori per toglierla");
                y += rh;
            }
            Pane::Windows => {
                let g = group!(7);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Pulsanti della finestra", "");
                self.choice(p, cx, c, &[("A sinistra", 40, cfg.buttons_left), ("A destra", 41, !cfg.buttons_left)]);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Stile dei pulsanti", "");
                self.choice(p, cx, Rect::new(c.x - 60, c.y, c.w + 60, c.h), &[("Simboli", 43, cfg.buttons == ButtonStyle::Flat), ("Riquadri", 51, cfg.buttons == ButtonStyle::Boxed), ("Semafori", 42, cfg.buttons == ButtonStyle::Lights)]);
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Titolo", "");
                self.choice(p, cx, Rect::new(c.x - 60, c.y, c.w + 60, c.h), &[("Nella barra", 44, cfg.title == TitleAlign::Toolbar), ("Centrato", 45, cfg.title == TitleAlign::Center), ("A sinistra", 46, cfg.title == TitleAlign::Left)]);
                let c = self.row(p, cx, Rect::new(area.x, g + 3 * rh, area.w, rh), "Animazioni", "Apertura dal dock, chiusura, scrivanie");
                self.toggle_at(p, cx, c, cfg.anim_ms > 0, 47);
                let c = self.row(p, cx, Rect::new(area.x, g + 4 * rh, area.w, rh), "Movimento a molla", "Leggero rimbalzo alla fine");
                self.toggle_at(p, cx, c, cfg.spring, 48);
                let c = self.row(p, cx, Rect::new(area.x, g + 5 * rh, area.w, rh), "Affianca trascinando ai bordi", "Metà sinistra, destra o tutto lo schermo");
                self.toggle_at(p, cx, c, cfg.tiling, 49);
                let c = self.row(p, cx, Rect::new(area.x, g + 6 * rh, area.w, rh), "Simboli sui pulsanti", "Al passaggio del puntatore");
                self.toggle_at(p, cx, c, cfg.hover_symbols, 50);
            }
            Pane::Spaces => {
                let g = group!(5);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Numero di scrivanie", &format!("{} scrivanie", cfg.spaces));
                let b1 = Rect::new(c.r() - 70, c.cy() - 13, 32, 26);
                let b2 = Rect::new(c.r() - 32, c.cy() - 13, 32, 26);
                ui::button(p, b1, "−", false, &th);
                ui::button(p, b2, "+", false, &th);
                self.hits.push((b1, 61));
                self.hits.push((b2, 60));
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Scrivanie dinamiche", "Sempre una vuota in fondo; quelle vuote si chiudono");
                self.toggle_at(p, cx, c, cfg.dynamic_spaces, 81);
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Schermo intero su una scrivania propria", "Come su Mac");
                self.toggle_at(p, cx, c, cfg.full_space, 83);
                let c = self.row(p, cx, Rect::new(area.x, g + 3 * rh, area.w, rh), "Angolo attivo in alto a sinistra", "Apre Mission Control");
                self.toggle_at(p, cx, c, cfg.hot_corner, 82);
                self.row(p, cx, Rect::new(area.x, g + 4 * rh, area.w, rh), "Scorciatoie", "Ctrl+↑ Mission Control, Ctrl+←/→ scrivania, Ctrl+1…9 salta");
            }
            Pane::Keys => {
                let mut cat = "";
                for (c2, k, d) in SHORTCUTS.iter() {
                    if *c2 != cat {
                        cat = c2;
                        y += 8;
                        p.text_b(area.x, y, th.fs, c2, th.text);
                        y += th.fs + 10;
                    }
                    if y > area.y - 30 && y < area.b() + 20 {
                        let kw = p.text_w(th.fs_small, k);
                        p.rrect(Rect::new(area.x + 6, y - 2, kw + 14, th.fs_small + 8), 5, th.sel_soft);
                        p.text(area.x + 13, y + 1, th.fs_small, k, th.text);
                        p.text_fit(area.x + 190, y + 1, th.fs_small, d, th.text2, area.w - 190, Weight::Regular);
                    }
                    y += th.fs_small + 12;
                }
            }
            Pane::Display => {
                let g = group!(4);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Risoluzione", "");
                let s = format!("{} × {} punti", cx.screen.0, cx.screen.1);
                let sw = p.text_w(th.fs, &s);
                p.text(c.r() - sw, c.y + (c.h - th.fs * 5 / 4) / 2, th.fs, &s, th.text2);
                // Forma (docs/forme.md): sotto il nome quella in uso, a destra la scelta.
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Forma", cx.forma.nome());
                let all = [Forma::Auto, Forma::Scrivania, Forma::Tablet, Forma::Telefono, Forma::Console];
                if area.w < 500 {
                    // Stretto: un solo pulsante, che passa alla forma dopo.
                    let k = all.iter().position(|&f| f == cfg.forma).unwrap_or(0);
                    self.choice(p, cx, c, &[(cfg.forma.nome(), 130 + (k as u16 + 1) % 5, true)]);
                } else {
                    let opts: Vec<(&str, u16, bool)> = all.iter().enumerate().map(|(k, &f)| (f.nome(), 130 + k as u16, cfg.forma == f)).collect();
                    self.choice(p, cx, Rect::new(c.x - 200, c.y, c.w + 200, c.h), &opts);
                }
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Dimensione del testo", &format!("{}%", cfg.text_pct));
                let sr = Rect::new(c.x + 10, c.y, c.w - 10, c.h);
                ui::slider(p, sr, (cfg.text_pct - 100) * 10, &th);
                self.sliders.push((sr, 102));
                self.row(p, cx, Rect::new(area.x, g + 3 * rh, area.w, rh), "Accelerazione grafica", "Compositore software con cache; GPU non ancora supportata");
            }
            Pane::Updates => {
                let g = group!(3);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Versione attuale", "");
                let s = format!("{} · build {}", updates::VERSION, updates::BUILD);
                let sw = p.text_w(th.fs, &s);
                p.text(c.r() - sw, c.y + (c.h - th.fs * 5 / 4) / 2, th.fs, &s, th.text2);
                let st = updates::describe(self.updates.status);
                self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Stato", &st);
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Verifica e installa", "");
                let ri = Rect::new(c.r() - 96, c.cy() - 13, 96, 26);
                ui::button(p, ri, "Installa", matches!(self.updates.status, Status::Available(_)), &th);
                self.hits.push((ri, 111));
                let rc = Rect::new(ri.x - 104, c.cy() - 13, 96, 26);
                ui::button(p, rc, "Controlla", false, &th);
                self.hits.push((rc, 110));
                let g = group!(1);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Aggiornamenti automatici", "Controllo in background");
                self.toggle_at(p, cx, c, self.updates.auto, 112);
            }
            Pane::Security => {
                let g = group!(2);
                let st = if cx.has_password { "Impostata: serve per sbloccare lo schermo" } else { "Nessuna: lo schermo si sblocca con Invio" };
                self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Password di accesso", st);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Nuova password", "Scrivi e premi Invio o Imposta");
                let fr = Rect::new(c.x - 120, c.cy() - 13, 200, 26);
                p.rrect(fr, 6, th.sep);
                let dots: String = self.pw.text.chars().map(|_| '•').collect();
                p.text_fit(fr.x + 8, fr.y + (26 - th.fs * 5 / 4) / 2, th.fs, &dots, th.text, fr.w - 16, Weight::Regular);
                let ri = Rect::new(c.r() - 96, c.cy() - 13, 96, 26);
                ui::button(p, ri, "Imposta", !self.pw.text.is_empty(), &th);
                self.hits.push((ri, 120));
                if cx.has_password {
                    let g = group!(1);
                    let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Togli la password", "Sconsigliato");
                    let rr = Rect::new(c.r() - 96, c.cy() - 13, 96, 26);
                    ui::button(p, rr, "Togli", false, &th);
                    self.hits.push((rr, 121));
                }
                p.text(area.x, y, th.fs_small, "Solo l'hash Argon2id va su disco. Dopo 3 errori l'attesa raddoppia (fino a 5 minuti).", th.text2);
                y += th.fs + 12;
            }
            Pane::Privacy => {
                let rows: Vec<(usize, u32)> = (0..crate::apps::iso::PROGS.len())
                    .flat_map(|i| (0..8).map(move |b| (i, 1u32 << b)))
                    .filter(|&(i, b)| crate::apps::iso::wants(i as u8) & b & !haiku_caps::Caps::FREE.bits() != 0)
                    .collect();
                if rows.is_empty() {
                    self.row(p, cx, Rect::new(area.x, y, area.w, rh), "Nessuna app ha chiesto permessi", "Schermo e tastiera sono liberi per ogni app");
                    y += rh;
                } else {
                    let g = group!(rows.len() as i32);
                    for (k, &(i, b)) in rows.iter().enumerate() {
                        let name = crate::apps::iso::PROGS[i].title;
                        let sub = crate::perms::names(b)[0];
                        let c = self.row(p, cx, Rect::new(area.x, g + k as i32 * rh, area.w, rh), name, sub);
                        self.toggle_at(p, cx, c, crate::perms::get(name).1 & b != 0, 200 + i as u16 * 8 + b.trailing_zeros() as u16);
                    }
                }
                p.text(area.x, y, th.fs_small, crate::lang::tr("Un permesso tolto vale subito; senza background l'app ridotta si ferma."), th.text2);
                y += th.fs + 12;
            }
            Pane::Configurator => {
                p.text(area.x, y, th.fs_small, "Scelte del configuratore incorporate (design/configurator/defaults.json)", th.text2);
                y += th.fs + 12;
                let mut cat = "";
                for (_, c, q, a) in QUESTIONS.iter() {
                    if *c != cat {
                        cat = c;
                        y += 6;
                        p.text_b(area.x, y, th.fs, c, th.text);
                        y += th.fs + 8;
                    }
                    if y > area.y - 40 && y < area.b() + 20 {
                        p.text_fit(area.x + 8, y, th.fs_small, q, th.text2, area.w * 55 / 100, Weight::Regular);
                        p.text_fit(area.x + area.w * 58 / 100, y, th.fs_small, a, th.text, area.w * 42 / 100, Weight::Medium);
                    }
                    y += th.fs_small + 8;
                }
            }
        }
        self.content_h = y + self.scroll - area.y + 20;
        ui::scrollbar(p, area.inset_xy(-14, 0), self.content_h, area.h, self.scroll, &th);
        p.restore(old);
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        if let Some(&(_, pn)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
            self.pane = pn;
            self.home = false;
            self.scroll = 0;
            return;
        }
        if let Some(&(r, id)) = self.sliders.iter().find(|(r, _)| r.inset(-4).contains(x, y)) {
            self.drag = Some(id);
            self.slider_set(cx, id, ui::slider_value(r, x));
            return;
        }
        if let Some(&(_, id)) = self.hits.iter().find(|(r, _)| r.contains(x, y)) {
            self.apply(cx, id);
        }
    }
    fn drag(&mut self, cx: &mut Ctx, x: i32, _y: i32) {
        if let Some(id) = self.drag {
            if let Some(&(r, _)) = self.sliders.iter().find(|(_, i)| *i == id) {
                self.slider_set(cx, id, ui::slider_value(r, x));
            }
        }
    }
    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.drag = None;
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        let max = (self.content_h - self.view.h).max(0);
        self.scroll = (self.scroll - d * 16).clamp(0, max);
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.pane == Pane::Security && !self.home && !matches!(k, Key::Up | Key::Down | Key::Esc) {
            if k == Key::Enter {
                self.apply(cx, 120);
                return true;
            }
            return self.pw.key(k, m);
        }
        if self.home && self.wizard < 5 {
            match k {
                Key::Enter => self.apply(cx, 130),
                Key::Esc => self.apply(cx, 131),
                _ => return false,
            }
            return true;
        }
        if self.home {
            let n = PANES.len();
            match k {
                Key::Right => self.sel = (self.sel + 1) % n,
                Key::Left => self.sel = (self.sel + n - 1) % n,
                Key::Down => self.sel = (self.sel + self.cols.max(1)) % n,
                Key::Up => self.sel = (self.sel + n - self.cols.max(1)) % n,
                Key::Enter => {
                    self.pane = PANES[self.sel].0;
                    self.home = false;
                }
                _ => return false,
            }
            return true;
        }
        let i = PANES.iter().position(|p| p.0 == self.pane).unwrap_or(0);
        match k {
            Key::Down => self.pane = PANES[(i + 1) % PANES.len()].0,
            Key::Up => self.pane = PANES[(i + PANES.len() - 1) % PANES.len()].0,
            Key::Esc => self.home = true,
            _ => return false,
        }
        self.scroll = 0;
        true
    }
    fn goto(&mut self, what: &str) {
        self.home = false;
        self.pane = match what {
            "dock" => Pane::Dock,
            "finestre" => Pane::Windows,
            "scrivanie" => Pane::Spaces,
            "schermo" => Pane::Display,
            "tasti" => Pane::Keys,
            "sicurezza" | "password" => Pane::Security,
            "privacy" | "permessi" => Pane::Privacy,
            _ => Pane::Appearance,
        };
        self.scroll = 0;
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![("Vista", core::iter::once(MenuItem::new("Tutte le categorie", "", 1100)).chain(PANES.iter().enumerate().map(|(i, p)| MenuItem::new(p.2, "", 1000 + i as u16).on(p.0 == self.pane))).collect())]
    }
    fn menu(&mut self, _cx: &mut Ctx, id: u16) {
        if id == 1100 {
            self.home = true;
        } else if (1000..1000 + PANES.len() as u16).contains(&id) {
            self.pane = PANES[(id - 1000) as usize].0;
            self.home = false;
        }
    }
}

/// Per i test: apre un pannello.
pub fn open_pane(s: &mut Settings, p: Pane) {
    s.pane = p;
    s.home = false;
}
