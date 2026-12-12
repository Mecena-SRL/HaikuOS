//! File: gestore di file come Dolphin (KDE) e File (GNOME), in Carta e luce. Schede, vista divisa
//! (F3), quattro viste (icone, compatta, dettagli ad albero, colonne), pannelli Luoghi (F9),
//! Informazioni (F11, con le etichette) e Terminale (F4), stella, ricerca e filtro, file nascosti
//! (Ctrl+H), cestino con Annulla (Ctrl+Z), trascinamento, selezione a riquadro, appunti, rinomina
//! (F2), anteprima con Spazio. Invio apre, come in KDE, GNOME e Windows.
use crate::app::*;
use crate::fs::{date_str, human_size, Fs, Id, Kind, Sort, STAR, TAGS};
use crate::geom::*;
use crate::icons::{draw_app, draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use crate::theme::Theme;
use crate::ui::{self, TextField};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Cartelle virtuali.
const RECENTS: Id = usize::MAX - 40;
const TAG0: Id = usize::MAX - 20;
/// File con la stella (GNOME): l'etichetta `STAR` dei nodi.
const STARRED: Id = TAG0 + STAR as Id;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Icons,
    /// Compatta (Dolphin): icone piccole e nomi in colonne.
    Compact,
    /// Dettagli con cartelle espandibili ad albero (Dolphin).
    List,
    /// Colonne di Miller (Dolphin 26.12, Finder): dal menu Vista.
    Columns,
}

/// Le prime tre stanno nella barra (Dolphin: Icone, Compatta, Dettagli).
const VIEWS: [View; 4] = [View::Icons, View::Compact, View::List, View::Columns];

/// Ultima azione annullabile con Ctrl+Z (GNOME e KDE).
#[derive(Clone, Debug)]
enum Undo {
    Trash(Vec<Id>),
    Rename(Id, String),
}

#[derive(Clone, Debug)]
pub struct Pane {
    pub dir: Id,
    back: Vec<Id>,
    fwd: Vec<Id>,
    pub sel: Vec<Id>,
    anchor: Option<Id>,
    scroll: i32,
    pub view: View,
    rename: Option<(Id, TextField)>,
    /// Ultima disposizione: (file, rettangolo) per i clic.
    cells: Vec<(Id, Rect)>,
    content_h: i32,
    rect: Rect,
    /// Cartelle aperte ad albero nella vista Dettagli.
    expanded: Vec<Id>,
}

impl Pane {
    fn new(dir: Id) -> Pane {
        Pane { dir, back: Vec::new(), fwd: Vec::new(), sel: Vec::new(), anchor: None, scroll: 0, view: View::Icons, rename: None, cells: Vec::new(), content_h: 0, rect: Rect::default(), expanded: Vec::new() }
    }
}

#[derive(Clone, Debug)]
struct Tab {
    panes: Vec<Pane>,
    active: usize,
}

#[derive(Clone, Copy, Debug)]
enum FDrag {
    None,
    /// Possibile trascinamento di file dalla posizione iniziale.
    Item { x: i32, y: i32, moving: bool },
    Band { x: i32, y: i32 },
    Zoom,
}

pub struct Files {
    tabs: Vec<Tab>,
    cur: usize,
    pub sort: Sort,
    pub desc: bool,
    /// Lato delle icone in punti.
    pub icon: i32,
    pub info: bool,
    search: TextField,
    search_focus: bool,
    clip: Vec<Id>,
    cut: bool,
    drag: FDrag,
    band: Option<Rect>,
    drop_target: Option<Id>,
    mouse: (i32, i32),
    // Rettangoli per i clic (ultimo disegno).
    side: Vec<(Rect, Id)>,
    tool: Vec<(Rect, u8)>,
    tabs_r: Vec<(Rect, usize)>,
    header: Vec<(Rect, Sort)>,
    crumbs: Vec<(Rect, Id)>,
    zoom_r: Rect,
    empty_btn: Rect,
    last_key: (u32, String),
    err: Option<(String, u32)>,
    /// Barra del percorso in modifica (Dolphin Ctrl+L, Finder Cmd+Maiusc+G).
    loc_edit: Option<TextField>,
    loc_r: Rect,
    /// Barra del filtro (Dolphin Ctrl+I).
    filter: Option<TextField>,
    /// Terminale integrato (Dolphin F4), segue la cartella.
    term: Option<crate::apps::terminal::Terminal>,
    term_focus: bool,
    term_r: Rect,
    /// Pannello Luoghi (F9), file nascosti (Ctrl+H).
    places: bool,
    hidden: bool,
    undo: Option<Undo>,
    /// Avviso in basso con «Annulla» (GNOME).
    toast: Option<(String, u32)>,
    toast_r: Rect,
    /// Pallini delle etichette nel pannello Informazioni (Dolphin).
    tag_r: Vec<(Rect, u8)>,
}

impl Files {
    pub fn new(dir: Id, _fs: &Fs) -> Files {
        Files {
            tabs: vec![Tab { panes: vec![Pane::new(dir)], active: 0 }],
            cur: 0,
            sort: Sort::Name,
            desc: false,
            icon: 64,
            info: false,
            search: TextField::default(),
            search_focus: false,
            clip: Vec::new(),
            cut: false,
            drag: FDrag::None,
            band: None,
            drop_target: None,
            mouse: (0, 0),
            side: Vec::new(),
            tool: Vec::new(),
            tabs_r: Vec::new(),
            header: Vec::new(),
            crumbs: Vec::new(),
            zoom_r: Rect::default(),
            empty_btn: Rect::default(),
            last_key: (0, String::new()),
            err: None,
            loc_edit: None,
            loc_r: Rect::default(),
            filter: None,
            term: None,
            term_focus: false,
            term_r: Rect::default(),
            places: true,
            hidden: false,
            undo: None,
            toast: None,
            toast_r: Rect::default(),
            tag_r: Vec::new(),
        }
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.cur]
    }
    pub fn pane(&self) -> &Pane {
        let t = self.tab();
        &t.panes[t.active]
    }
    fn pane_mut(&mut self) -> &mut Pane {
        let t = &mut self.tabs[self.cur];
        &mut t.panes[t.active]
    }

    pub fn split(&self) -> bool {
        self.tab().panes.len() > 1
    }

    pub fn toggle_split(&mut self) {
        let t = &mut self.tabs[self.cur];
        if t.panes.len() > 1 {
            t.panes.truncate(1);
            t.active = 0;
        } else {
            let p = Pane { sel: Vec::new(), rename: None, ..t.panes[0].clone() };
            t.panes.push(p);
            t.active = 1;
        }
    }

    pub fn new_tab(&mut self) {
        let d = self.pane().dir;
        self.tabs.push(Tab { panes: vec![Pane::new(d)], active: 0 });
        self.cur = self.tabs.len() - 1;
    }

    pub fn tabs(&self) -> usize {
        self.tabs.len()
    }

    pub fn set_view(&mut self, v: View) {
        self.pane_mut().view = v;
        self.pane_mut().scroll = 0;
    }

    pub fn go(&mut self, d: Id) {
        let p = self.pane_mut();
        if p.dir != d {
            p.back.push(p.dir);
            p.fwd.clear();
            p.dir = d;
            p.sel.clear();
            p.scroll = 0;
            p.rename = None;
        }
        self.search.set("");
        if let Some(t) = self.term.as_mut() {
            if d < TAG0 {
                t.cwd = d;
            }
        }
    }

    fn go_up(&mut self, fs: &Fs) {
        let d = self.pane().dir;
        if d < TAG0 && d != crate::fs::ROOT && fs.exists(d) {
            let p = fs.node(d).parent;
            self.go(p);
            self.select_only(d);
        }
    }

    fn edit_location(&mut self, fs: &Fs) {
        let d = self.pane().dir;
        let path = if d < TAG0 && fs.exists(d) { fs.path(d) } else { "/".into() };
        self.loc_edit = Some(TextField::new(&path));
    }

    fn commit_location(&mut self, cx: &mut Ctx) {
        if let Some(tf) = self.loc_edit.take() {
            let t = tf.text.trim();
            let base = if self.pane().dir < TAG0 { self.pane().dir } else { cx.fs.home };
            match cx.fs.resolve(base, t) {
                Some(id) if cx.fs.node(id).is_dir() => self.go(id),
                Some(id) => {
                    let parent = cx.fs.node(id).parent;
                    self.go(parent);
                    self.select_only(id);
                }
                None => self.err = Some((format!("Percorso non trovato: {}", t), cx.now_ms)),
            }
        }
    }

    fn back(&mut self) {
        let p = self.pane_mut();
        if let Some(d) = p.back.pop() {
            p.fwd.push(p.dir);
            p.dir = d;
            p.sel.clear();
            p.scroll = 0;
        }
    }

    fn forward(&mut self) {
        let p = self.pane_mut();
        if let Some(d) = p.fwd.pop() {
            p.back.push(p.dir);
            p.dir = d;
            p.sel.clear();
            p.scroll = 0;
        }
    }

    /// Elementi visibili della vista attiva (cartella, ricerca, recenti o etichetta).
    fn items_of(&self, fs: &Fs, p: &Pane) -> Vec<Id> {
        let q = self.search.text.trim();
        if !q.is_empty() {
            return fs.search(if p.dir >= TAG0 { fs.home } else { p.dir }, q, 200);
        }
        if p.dir == RECENTS {
            return fs.recents.iter().rev().copied().filter(|&i| fs.exists(i)).collect();
        }
        if p.dir >= TAG0 {
            return fs.tagged(p.dir - TAG0);
        }
        if !fs.exists(p.dir) {
            return Vec::new();
        }
        let mut v = fs.sorted_ex(p.dir, self.sort, self.desc, self.hidden);
        if !self.hidden {
            v.retain(|&i| !fs.hidden(i));
        }
        // Barra del filtro (Dolphin): solo i nomi che contengono il testo.
        if let Some(f) = self.filter.as_ref().filter(|f| !f.text.is_empty()) {
            let q = crate::fs::lower(&f.text);
            v.retain(|&i| crate::fs::lower(fs.label(i)).contains(&q));
        }
        // Albero nella vista Dettagli: figli subito sotto le cartelle aperte.
        if p.view == View::List && !p.expanded.is_empty() {
            let mut out = Vec::new();
            fn push(fs: &Fs, id: Id, exp: &[Id], sort: Sort, desc: bool, out: &mut Vec<Id>) {
                out.push(id);
                if exp.contains(&id) && fs.node(id).is_dir() {
                    for c in fs.sorted(id, sort, desc) {
                        push(fs, c, exp, sort, desc, out);
                    }
                }
            }
            for id in v {
                push(fs, id, &p.expanded, self.sort, self.desc, &mut out);
            }
            return out;
        }
        v
    }

    /// Profondità di `id` sotto la cartella della vista (0 = figlio diretto).
    fn depth(fs: &Fs, p: &Pane, id: Id) -> i32 {
        let mut d = 0;
        let mut c = fs.node(id).parent;
        while c != p.dir && c != crate::fs::ROOT && fs.exists(c) && d < 12 {
            d += 1;
            c = fs.node(c).parent;
        }
        d
    }

    pub fn items(&self, fs: &Fs) -> Vec<Id> {
        self.items_of(fs, self.pane())
    }

    fn dir_name(fs: &Fs, d: Id) -> String {
        if d == RECENTS {
            "Recenti".into()
        } else if d == STARRED {
            "Con stella".into()
        } else if d >= TAG0 {
            TAGS[(d - TAG0).min(TAGS.len() - 1)].1.into()
        } else if d == fs.home {
            "Casa".into()
        } else if fs.exists(d) {
            fs.display_name(d)
        } else {
            "?".into()
        }
    }

    fn open_item(&mut self, cx: &mut Ctx, id: Id) {
        if !cx.fs.exists(id) {
            return;
        }
        if cx.fs.node(id).is_dir() {
            self.go(id);
        } else {
            cx.reqs.push(Req::Open(id));
        }
    }

    fn select_only(&mut self, id: Id) {
        let p = self.pane_mut();
        p.sel = vec![id];
        p.anchor = Some(id);
    }

    fn start_rename(&mut self, fs: &Fs) {
        if let Some(&id) = self.pane().sel.first() {
            if fs.exists(id) && fs.glyph(id).is_none() {
                let name = fs.node(id).name.clone();
                let mut tf = TextField::new(&name);
                // Cursore prima dell'estensione.
                if let Some(dot) = name.rfind('.') {
                    if dot > 0 && !fs.node(id).is_dir() {
                        tf.cur = name[..dot].chars().count();
                    }
                }
                self.pane_mut().rename = Some((id, tf));
            }
        }
    }

    fn commit_rename(&mut self, cx: &mut Ctx) {
        if let Some((id, tf)) = self.pane_mut().rename.take() {
            let old = cx.fs.node(id).name.clone();
            match cx.fs.rename(id, &tf.text) {
                Err(e) => self.err = Some((e.into(), cx.now_ms)),
                Ok(()) if old != cx.fs.node(id).name => self.undo = Some(Undo::Rename(id, old)),
                Ok(()) => {}
            }
        }
    }

    fn trash_sel(&mut self, cx: &mut Ctx) {
        let sel = core::mem::take(&mut self.pane_mut().sel);
        let n = sel.len();
        if self.pane().dir == cx.fs.trash {
            return;
        }
        let moved: Vec<Id> = sel.into_iter().filter(|&id| {
            cx.fs.trash_it(id);
            cx.fs.node(id).parent == cx.fs.trash
        }).collect();
        if !moved.is_empty() {
            // GNOME: un avviso con «Annulla» al posto di una notifica.
            let t = if n == 1 { format!("«{}» nel Cestino", cx.fs.label(moved[0])) } else { format!("{} elementi nel Cestino", moved.len()) };
            self.toast = Some((t, cx.now_ms));
            self.undo = Some(Undo::Trash(moved));
        }
    }

    /// Ctrl+Z: annulla l'ultimo spostamento nel Cestino o l'ultima rinomina.
    fn undo(&mut self, cx: &mut Ctx) {
        match self.undo.take() {
            Some(Undo::Trash(v)) => {
                for &id in &v {
                    cx.fs.restore(id);
                }
                self.pane_mut().sel = v;
            }
            Some(Undo::Rename(id, old)) => {
                let _ = cx.fs.rename(id, &old);
            }
            None => return,
        }
        self.toast = None;
    }

    fn paste(&mut self, cx: &mut Ctx) {
        let dir = self.pane().dir;
        if dir >= TAG0 || !cx.fs.exists(dir) {
            return;
        }
        let mut new = Vec::new();
        for &id in &self.clip.clone() {
            if !cx.fs.exists(id) {
                continue;
            }
            let r = if self.cut { cx.fs.move_to(id, dir).map(|_| id) } else { cx.fs.copy_to(id, dir, cx.now_min) };
            match r {
                Ok(n) => new.push(n),
                Err(e) => self.err = Some((e.into(), cx.now_ms)),
            }
        }
        if self.cut {
            self.clip.clear();
        }
        self.pane_mut().sel = new;
    }

    fn new_folder(&mut self, cx: &mut Ctx) {
        let dir = self.pane().dir;
        if dir >= TAG0 || !cx.fs.exists(dir) {
            return;
        }
        let id = cx.fs.mkdir(dir, "Cartella senza titolo", cx.now_min);
        self.select_only(id);
        self.start_rename(cx.fs);
    }

    fn move_sel(&mut self, cx: &mut Ctx, dx: i32, dy: i32, extend: bool) {
        let items = self.items(cx.fs);
        if items.is_empty() {
            return;
        }
        let cols = match self.pane().view {
            View::Icons => {
                let p = self.pane();
                let cells = &p.cells;
                let y0 = cells.first().map(|c| c.1.y).unwrap_or(0);
                cells.iter().filter(|c| c.1.y == y0).count().max(1) as i32
            }
            _ => 1,
        };
        let cur = self.pane().sel.last().and_then(|s| items.iter().position(|i| i == s));
        let step = dx + dy * cols;
        let ni = match cur {
            Some(c) => (c as i32 + step).clamp(0, items.len() as i32 - 1) as usize,
            None => 0,
        };
        let id = items[ni];
        if extend {
            let p = self.pane_mut();
            if !p.sel.contains(&id) {
                p.sel.push(id);
            }
        } else {
            self.select_only(id);
        }
        self.ensure_visible(id);
    }

    fn ensure_visible(&mut self, id: Id) {
        let p = self.pane_mut();
        if let Some((_, r)) = p.cells.iter().find(|c| c.0 == id) {
            let top = p.rect.y;
            if r.y < top {
                p.scroll -= top - r.y;
            } else if r.b() > p.rect.b() {
                p.scroll += r.b() - p.rect.b();
            }
            p.scroll = p.scroll.max(0);
        }
    }

    fn type_select(&mut self, cx: &mut Ctx, c: char) {
        if cx.now_ms.wrapping_sub(self.last_key.0) > 900 {
            self.last_key.1.clear();
        }
        self.last_key.0 = cx.now_ms;
        self.last_key.1.push(c);
        let pre = crate::fs::lower(&self.last_key.1);
        let items = self.items(cx.fs);
        if let Some(&id) = items.iter().find(|&&i| crate::fs::lower(&cx.fs.node(i).name).starts_with(&pre)) {
            self.select_only(id);
            self.ensure_visible(id);
        }
    }

    // ------------------------------------------------------------ disegno

    fn sidebar_entries(fs: &Fs) -> Vec<(Option<&'static str>, Sym, String, Id)> {
        let mut v = vec![
            (None, Sym::Clock, "Recenti".into(), RECENTS),
            (None, Sym::Star, "Con stella".into(), STARRED),
            (None, Sym::Home, "Casa".into(), fs.home),
            (None, Sym::Desktop, "Scrivania".into(), fs.desktop),
            (None, Sym::Doc, "Documenti".into(), fs.docs),
            (None, Sym::Download, "Download".into(), fs.downloads),
            (None, Sym::Photo, "Immagini".into(), fs.pictures),
            (None, Sym::Music, "Musica".into(), fs.music),
            (None, Sym::Film, "Filmati".into(), fs.movies),
            (None, Sym::Trash, "Cestino".into(), fs.trash),
            (Some("Dispositivi"), Sym::Disk, "HaikuOS".into(), crate::fs::ROOT),
        ];
        // Etichette: solo quelle in uso (Dolphin); si assegnano dal pannello Informazioni.
        let used = fs.used_tags();
        let mut head = Some("Etichette");
        for (i, (_, n)) in TAGS.iter().enumerate().filter(|(i, _)| used & (1 << i) != 0) {
            v.push((head.take(), Sym::Tag, (*n).into(), TAG0 + i));
        }
        v
    }

    fn draw_sidebar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.side.clear();
        let row = th.row_h;
        let mut y = r.y + th.title_h + 4;
        let cur = self.pane().dir;
        for (head, sym, label, id) in Self::sidebar_entries(cx.fs) {
            if let Some(h) = head {
                y += 6;
                ui::sidebar_header(p, r.x + 14, y, h, &th);
                y += th.fs_small + 8;
            }
            if y + row > r.b() {
                break;
            }
            let ir = Rect::new(r.x + 8, y, r.w - 16, row);
            let hot = self.drop_target == Some(id) && id < TAG0;
            if id >= TAG0 && id != STARRED {
                if cur == id {
                    p.rrect(ir, 6, th.sel_soft);
                }
                p.circle(ir.x + 15, ir.cy(), 5, rgb(TAGS[id - TAG0].0));
                p.text(ir.x + 30, ir.y + (row - th.fs * 5 / 4) / 2, th.fs, &label, th.text);
            } else {
                ui::sidebar_item(p, cx.icons, ir, sym, &label, cur == id || hot, &th);
                if hot {
                    p.stroke(ir, 6, 2, th.accent);
                }
            }
            self.side.push((ir, id));
            y += row;
        }
    }

    fn draw_pane(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, pi: usize, active: bool) {
        let th = *cx.th;
        let pane = self.tabs[self.cur].panes[pi].clone();
        let items = self.items_of(cx.fs, &pane);
        let mut cells = Vec::new();
        let old = p.clip_to(r);
        // Banner del cestino.
        let mut area = r;
        if pane.dir == cx.fs.trash {
            let (b, rest) = r.split_top(th.row_h + 10);
            p.fill(b, th.toolbar);
            p.text(b.x + 12, b.y + (b.h - th.fs * 5 / 4) / 2, th.fs, "Cestino", th.text2);
            let br = Rect::new(b.r() - 140, b.y + 5, 128, b.h - 10);
            ui::button(p, br, "Svuota…", false, &th);
            self.empty_btn = br;
            area = rest;
        }
        let scroll = pane.scroll;
        let content_h;
        match pane.view {
            View::Compact => {
                // Colonne di voci con icona piccola, scorrimento verticale (Dolphin «Compatta»).
                let rh = th.row_h;
                let colw = 220.min(area.w - 16).max(120);
                let cols = ((area.w - 16) / colw).max(1);
                let rows_per = ((items.len() as i32 + cols - 1) / cols).max(1);
                for (i, &id) in items.iter().enumerate() {
                    let (c, rr) = (i as i32 / rows_per, i as i32 % rows_per);
                    let row = Rect::new(area.x + 8 + c * colw, area.y + 8 + rr * rh - scroll, colw - 8, rh);
                    cells.push((id, row));
                    if row.b() < area.y || row.y > area.b() {
                        continue;
                    }
                    let sel = pane.sel.contains(&id);
                    if sel {
                        p.rrect(row, 5, sel_bg(&th, active));
                    }
                    let k = rh - 6;
                    self.draw_icon(cx, p, id, Rect::new(row.x + 4, row.y + 3, k, k));
                    let name = cx.fs.display_name(id);
                    if let Some((rid, tf)) = &pane.rename {
                        if *rid == id {
                            tf.draw(p, Rect::new(row.x + k + 8, row.y + 2, row.w - k - 10, rh - 4), true, &th);
                            continue;
                        }
                    }
                    p.text_fit(row.x + k + 10, row.y + (rh - th.fs * 5 / 4) / 2, th.fs, &name, th.text, row.w - k - 14, Weight::Regular);
                }
                content_h = rows_per * rh + 16;
            }
            View::Icons => {
                let isz = self.icon;
                let cw = isz + 40;
                let ch = isz + th.fs * 3 + 10;
                let cols = ((area.w - 16) / cw).max(1);
                let cw = (area.w - 16) / cols;
                for (i, &id) in items.iter().enumerate() {
                    let cell = Rect::new(area.x + 8 + (i as i32 % cols) * cw, area.y + 10 + (i as i32 / cols) * ch - scroll, cw, ch);
                    cells.push((id, cell));
                    if cell.b() < area.y || cell.y > area.b() {
                        continue;
                    }
                    let sel = pane.sel.contains(&id);
                    let ir = Rect::new(cell.x + (cell.w - isz) / 2, cell.y + 4, isz, isz);
                    let lr = Rect::new(cell.x + 2, ir.b() + 6, cell.w - 4, th.fs + 6);
                    // Un solo riquadro per icona e nome (Dolphin, GNOME).
                    let box_r = Rect::new(cell.x + 4, cell.y, cell.w - 8, lr.b() - cell.y + 3);
                    if sel {
                        p.rrect(box_r, 8, sel_bg(&th, active));
                    }
                    if self.drop_target == Some(id) {
                        p.stroke(box_r, 8, 2, th.accent);
                    }
                    self.draw_icon(cx, p, id, ir);
                    if let Some((rid, tf)) = &pane.rename {
                        if *rid == id {
                            tf.draw(p, Rect::new(cell.x - 4, lr.y - 2, cell.w + 8, lr.h + 4), true, &th);
                            continue;
                        }
                    }
                    let name = cx.fs.display_name(id);
                    let tw = p.text_w(th.fs_small, &name).min(lr.w - 4);
                    p.text_fit(lr.x + (lr.w - tw) / 2, lr.y + 2, th.fs_small, &name, th.text, lr.w - 4, Weight::Regular);
                    if cx.fs.node(id).tags & (1 << STAR) != 0 {
                        draw_sym(p, cx.icons, Sym::Star, Rect::new(ir.r() - 10, ir.y - 2, 12, 12), th.accent);
                    }
                }
                content_h = ((items.len() as i32 + cols - 1) / cols) * ch + 20;
            }
            View::List => {
                let rh = th.row_h;
                let (hdr, body) = area.split_top(rh);
                self.header.clear();
                let cols = list_cols(hdr);
                for (k, (label, sort, cr)) in cols.iter().enumerate() {
                    let on = self.sort == *sort;
                    p.text_fit(cr.x + 8, cr.y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, label, if on { th.text } else { th.text2 }, cr.w - 24, if on { Weight::Bold } else { Weight::Regular });
                    if on {
                        draw_sym(p, cx.icons, if self.desc { Sym::Down } else { Sym::Up }, Rect::new(cr.r() - 18, cr.y + rh / 2 - 5, 10, 10), th.text2);
                    }
                    if k > 0 {
                        p.fill(Rect::new(cr.x, cr.y + 5, 1, rh - 10), th.sep);
                    }
                    self.header.push((*cr, *sort));
                }
                p.fill(Rect::new(hdr.x, hdr.b() - 1, hdr.w, 1), th.sep);
                let oc = p.clip_to(body);
                for (i, &id) in items.iter().enumerate() {
                    let row = Rect::new(body.x, body.y + i as i32 * rh - scroll, body.w, rh);
                    cells.push((id, row));
                    if row.b() < body.y || row.y > body.b() {
                        continue;
                    }
                    let sel = pane.sel.contains(&id);
                    let rr = row.inset_xy(6, 1);
                    if sel {
                        p.rrect(rr, 5, sel_bg(&th, active));
                    } else if i % 2 == 1 {
                        p.rrect(rr, 5, if th.dark { rgba(0xFFFFFF, 8) } else { rgba(0, 8) });
                    }
                    if self.drop_target == Some(id) {
                        p.stroke(rr, 5, 2, th.accent);
                    }
                    let (fg, fg2) = (th.text, th.text2);
                    let k = rh - 8;
                    // Albero (Dolphin): rientro per livello e triangolo per le cartelle.
                    let dep = Self::depth(cx.fs, &pane, id);
                    let ind = dep * 16 + 14;
                    if cx.fs.node(id).is_dir() {
                        let open = pane.expanded.contains(&id);
                        draw_sym(p, cx.icons, if open { Sym::ChevronDown } else { Sym::Chevron }, Rect::new(row.x + dep * 16 + 6, row.cy() - 4, 8, 8), fg2);
                    }
                    self.draw_icon(cx, p, id, Rect::new(row.x + ind + 4, row.y + 4, k, k));
                    let n = cx.fs.node(id).clone();
                    let mut c = list_cols(Rect::new(row.x, row.y, row.w, rh));
                    c[0].2.x += ind - 10;
                    c[0].2.w -= ind - 10;
                    let ty = row.y + (rh - th.fs * 5 / 4) / 2;
                    if let Some((rid, tf)) = &pane.rename {
                        if *rid == id {
                            tf.draw(p, Rect::new(c[0].2.x + k + 14, row.y + 2, c[0].2.w - k - 18, rh - 4), true, &th);
                        } else {
                            p.text_fit(c[0].2.x + k + 16, ty, th.fs, cx.fs.label(id), fg, c[0].2.w - k - 24, Weight::Regular);
                        }
                    } else {
                        let w = p.text_fit(c[0].2.x + k + 16, ty, th.fs, cx.fs.label(id), fg, c[0].2.w - k - 40, Weight::Regular);
                        if n.tags & (1 << STAR) != 0 {
                            draw_sym(p, cx.icons, Sym::Star, Rect::new(c[0].2.x + k + 22 + w, row.cy() - 6, 12, 12), th.accent);
                        }
                    }
                    let fs2 = th.fs_small;
                    let ty2 = row.y + (rh - fs2 * 5 / 4) / 2;
                    p.text_fit(c[1].2.x + 8, ty2, fs2, &date_str(n.mtime, cx.now_min), fg2, c[1].2.w - 10, Weight::Regular);
                    let sz = if n.is_dir() { format!("{} elementi", cx.fs.count(id)) } else { human_size(n.size) };
                    p.text_fit(c[2].2.x + 8, ty2, fs2, &sz, fg2, c[2].2.w - 10, Weight::Regular);
                    p.text_fit(c[3].2.x + 8, ty2, fs2, n.type_name(), fg2, c[3].2.w - 10, Weight::Regular);
                }
                p.restore(oc);
                content_h = items.len() as i32 * rh + rh;
            }
            View::Columns => {
                // Colonne di Miller dalla cartella utente (o dalla radice) fino alla cartella corrente.
                let mut chain: Vec<Id> = if pane.dir < TAG0 && cx.fs.exists(pane.dir) { cx.fs.chain(pane.dir) } else { vec![cx.fs.home] };
                if chain.len() > 1 && cx.fs.is_within(pane.dir, cx.fs.home) {
                    let k = chain.iter().position(|&c| c == cx.fs.home).unwrap_or(0);
                    chain.drain(..k);
                }
                let colw = 200.min(area.w / 2).max(120);
                let ncol = chain.len() as i32 + 1;
                let total = ncol * colw;
                let x0 = area.x - (total - area.w).max(0);
                let rh = th.row_h;
                for (ci, &d) in chain.iter().enumerate() {
                    let cr = Rect::new(x0 + ci as i32 * colw, area.y, colw, area.h);
                    let next = chain.get(ci + 1).copied();
                    let list = cx.fs.sorted(d, self.sort, self.desc);
                    let oc = p.clip_to(cr);
                    for (i, &id) in list.iter().enumerate() {
                        let row = Rect::new(cr.x, cr.y + 4 + i as i32 * rh, cr.w, rh);
                        if row.y > cr.b() {
                            break;
                        }
                        let last = ci == chain.len() - 1;
                        let sel = if last { pane.sel.contains(&id) } else { Some(id) == next };
                        let rr = row.inset_xy(5, 1);
                        if sel {
                            p.rrect(rr, 5, sel_bg(&th, last && active));
                        }
                        let fg = th.text;
                        let k = rh - 8;
                        self.draw_icon(cx, p, id, Rect::new(row.x + 10, row.y + 4, k, k));
                        let name = cx.fs.display_name(id);
                        p.text_fit(row.x + k + 16, row.y + (rh - th.fs * 5 / 4) / 2, th.fs, &name, fg, cr.w - k - 40, Weight::Regular);
                        if cx.fs.node(id).is_dir() {
                            draw_sym(p, cx.icons, Sym::Chevron, Rect::new(row.r() - 18, row.cy() - 5, 10, 10), th.text3);
                        }
                        if last {
                            cells.push((id, row));
                        } else {
                            cells.push((id | (1 << 40), row)); // colonna precedente: naviga
                        }
                    }
                    p.restore(oc);
                    p.fill(Rect::new(cr.r() - 1, cr.y, 1, cr.h), th.sep);
                }
                // Ultima colonna: anteprima della selezione.
                let pr = Rect::new(x0 + chain.len() as i32 * colw, area.y, colw.max(area.r() - (x0 + chain.len() as i32 * colw)), area.h);
                if let Some(&s) = pane.sel.last() {
                    if cx.fs.exists(s) && !cx.fs.node(s).is_dir() {
                        self.draw_info(cx, p, pr.inset(12), s);
                    }
                }
                content_h = area.h;
            }
        }
        if items.is_empty() {
            let msg = if !self.search.text.is_empty() { "Nessun risultato" } else if pane.dir == cx.fs.trash { "Il Cestino è vuoto" } else { "Cartella vuota" };
            p.text_center(area, th.fs_title, msg, th.text3, Weight::Medium);
        }
        if let Some(b) = self.band {
            if active {
                p.rrect(b, 2, fade(th.accent, 50));
                p.stroke(b, 2, 1, th.accent);
            }
        }
        ui::scrollbar(p, area.inset(2), content_h, area.h, scroll, &th);
        if self.split() && active {
            p.fill(Rect::new(r.x, r.y, r.w, 2), th.accent);
        }
        p.restore(old);
        let pn = &mut self.tabs[self.cur].panes[pi];
        pn.cells = cells;
        pn.content_h = content_h;
        pn.rect = area;
    }

    /// Icona o miniatura vera (foto, fotogramma, copertina).
    fn draw_icon(&self, cx: &mut Ctx, p: &mut Painter, id: Id, r: Rect) {
        let n = cx.fs.node(id);
        match n.kind {
            Kind::Image { .. } | Kind::Video { .. } if r.w >= 20 => {
                let (aw, ah) = aspect(cx.fs, id);
                let (w, h) = if aw >= ah { (r.w, r.w * ah / aw) } else { (r.h * aw / ah, r.h) };
                let tr = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w.max(2), h.max(2));
                let d = p.dev(tr);
                let video = matches!(n.kind, Kind::Video { .. });
                p.shadow(tr, 2, 3, 1, rgba(0, 60));
                let b = cx.thumbs.get(cx.fs, id, d.w, d.h);
                p.image(b, tr, if r.w > 40 { 3 } else { 1 });
                if video && r.w >= 40 {
                    let k = r.w / 4;
                    p.circle(tr.cx(), tr.cy(), k / 2 + 3, rgba(0, 120));
                    draw_sym(p, cx.icons, Sym::Play, Rect::new(tr.cx() - k / 4 + 1, tr.cy() - k / 4, k / 2, k / 2), rgb(0xFFFFFF));
                }
            }
            Kind::Audio { .. } if r.w >= 40 => {
                let d = p.dev(r.inset(r.w / 10));
                let b = cx.thumbs.get(cx.fs, id, d.w, d.h);
                p.shadow(r.inset(r.w / 10), 3, 3, 1, rgba(0, 60));
                p.image(b, r.inset(r.w / 10), 3);
                draw_sym(p, cx.icons, Sym::Music, r.inset(r.w * 35 / 100), rgba(0xFFFFFF, 220));
            }
            _ => {
                draw_app(p, cx.icons, file_icon(&n.kind, &n.name), r);
                // Cartella di sistema: simbolo inciso sul davanti.
                if let Some(g) = cx.fs.glyph(id).filter(|_| r.w >= 24) {
                    let k = r.w * 7 / 20;
                    draw_sym(p, cx.icons, g, Rect::new(r.cx() - k / 2, r.y + r.h * 57 / 100 - k / 2, k, k), rgba(0x8C6A2E, 200));
                }
            }
        }
    }

    fn draw_info(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, id: Id) {
        let th = *cx.th;
        let k = r.w.min(r.h / 2).min(220);
        self.draw_icon(cx, p, id, Rect::new(r.cx() - k / 2, r.y + 8, k, k));
        let n = cx.fs.node(id).clone();
        let mut y = r.y + k + 20;
        p.text_fit(r.x, y, th.fs, cx.fs.label(id), th.text, r.w, Weight::Bold);
        y += th.fs + 6;
        let size = if n.is_dir() { format!("{} elementi", cx.fs.count(id)) } else { human_size(n.size) };
        p.text_fit(r.x, y, th.fs_small, &format!("{} — {}", n.type_name(), size), th.text2, r.w, Weight::Regular);
        y += th.fs + 12;
        p.fill(Rect::new(r.x, y, r.w, 1), th.sep);
        y += 10;
        let mut rows: Vec<(&str, String)> = vec![("Modificato", date_str(n.mtime, cx.now_min)), ("Posizione", Self::dir_name(cx.fs, n.parent))];
        match &n.kind {
            Kind::Image { w, h, .. } => rows.push(("Dimensioni", format!("{} × {}", w, h))),
            Kind::Audio { artist, album, secs, .. } => {
                rows.push(("Artista", artist.clone()));
                rows.push(("Album", album.clone()));
                rows.push(("Durata", format!("{}:{:02}", secs / 60, secs % 60)));
            }
            Kind::Video { secs, .. } => rows.push(("Durata", format!("{}:{:02}", secs / 60, secs % 60))),
            _ => {}
        }
        for (a, b) in rows {
            if y + th.fs > r.b() {
                break;
            }
            p.text(r.x, y, th.fs_small, a, th.text3);
            p.text_fit(r.x + r.w * 4 / 10, y, th.fs_small, &b, th.text, r.w * 6 / 10, Weight::Regular);
            y += th.fs + 4;
        }
        // Etichette (Dolphin): un clic sul pallino la mette o la toglie.
        if y + th.fs * 2 < r.b() {
            p.text(r.x, y + 1, th.fs_small, "Etichette", th.text3);
            let d = th.fs_small + 2;
            let mut x = r.x + r.w * 4 / 10;
            for (k, (c, _)) in TAGS.iter().enumerate() {
                let cr = Rect::new(x, y, d, d);
                p.circle(cr.cx(), cr.cy(), d / 2, rgb(*c));
                if n.tags & (1 << k) == 0 {
                    p.circle(cr.cx(), cr.cy(), d / 2 - 2, th.window);
                }
                self.tag_r.push((cr, k as u8));
                x += d + 3;
            }
            y += th.fs + 8;
        }
        if let Kind::Text(t) | Kind::Code(t) = &n.kind {
            y += 6;
            let tr = Rect::new(r.x, y, r.w, (r.b() - y).max(0));
            p.rrect(tr, 6, th.field);
            let oc = p.clip_to(tr.inset(6));
            for (i, l) in t.lines().take(20).enumerate() {
                p.text_ex(tr.x + 8, tr.y + 6 + i as i32 * (th.fs_small + 4), th.fs_small, l, th.text2, crate::text::Face::Mono, Weight::Regular);
            }
            p.restore(oc);
        }
    }

    fn pane_at(&self, x: i32, y: i32) -> Option<usize> {
        self.tab().panes.iter().position(|p| p.rect.inset_xy(0, -40).contains(x, y))
    }

    fn hit(&self, x: i32, y: i32) -> Option<Id> {
        self.pane().cells.iter().find(|(_, r)| r.contains(x, y)).map(|c| c.0)
    }
}

/// «Annulla» qui è Undo, non Cancel: in italiano è la stessa parola.
fn undo_label() -> &'static str {
    if matches!(crate::lang::get(), crate::lang::Lang::En) { "Undo" } else { "Annulla" }
}

/// Selezione: velo del sigillo sotto il testo d'inchiostro (GNOME, KDE); grigio se non a fuoco.
fn sel_bg(th: &Theme, active: bool) -> Color {
    if active { fade(th.accent, 64) } else { th.sel_soft }
}

fn list_cols(r: Rect) -> [(&'static str, Sort, Rect); 4] {
    let w = r.w;
    let (a, b, c) = (w * 44 / 100, w * 24 / 100, w * 14 / 100);
    [
        ("Nome", Sort::Name, Rect::new(r.x, r.y, a, r.h)),
        ("Data di modifica", Sort::Date, Rect::new(r.x + a, r.y, b, r.h)),
        ("Dimensione", Sort::Size, Rect::new(r.x + a + b, r.y, c, r.h)),
        ("Tipo", Sort::Kind, Rect::new(r.x + a + b + c, r.y, w - a - b - c, r.h)),
    ]
}

impl App for Files {
    fn kind(&self) -> AppKind {
        AppKind::Files
    }
    fn title(&self, fs: &Fs) -> String {
        if !self.search.text.is_empty() {
            return format!("Ricerca: {}", self.search.text);
        }
        Self::dir_name(fs, self.pane().dir)
    }
    fn size(&self) -> (i32, i32) {
        (920, 560)
    }
    fn min_size(&self) -> (i32, i32) {
        (360, 240)
    }
    fn sidebar(&self) -> i32 {
        if self.places { 190 } else { 0 }
    }
    fn typing(&self) -> bool {
        self.search_focus || self.pane().rename.is_some() || self.loc_edit.is_some() || self.filter.is_some() || self.term_focus
    }
    /// Tasti di Dolphin e GNOME prima del sistema: F3 divisa, F4 terminale, F9 luoghi, F10 nuova
    /// cartella, F11 informazioni, Ctrl+H nascosti, Ctrl+W chiude la scheda.
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // L'avviso con «Annulla» se ne va da solo dopo 8 s; Ctrl+Z resta valido.
        let gone = self.toast.as_ref().map_or(false, |t| cx.now_ms.wrapping_sub(t.1) >= 8000);
        if gone {
            self.toast = None;
        }
        gone
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        matches!(k, Key::F(3 | 4 | 9 | 10 | 11))
            || (m.ctrl && !m.sup && !m.alt && matches!(k, Key::Char('h' | 'H')))
            || (m.cmd() && k == Key::Char('w') && self.tabs.len() > 1)
    }
    fn selected(&self) -> Option<Id> {
        self.pane().sel.last().copied()
    }

    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.tool.clear();
        let b = (th.title_h * 6 / 10).max(14);
        let y = r.y + (r.h - b) / 2;
        let mut x = r.x + 8;
        let pn = self.pane().clone();
        for (s, id, on) in [(Sym::Back, 1u8, !pn.back.is_empty()), (Sym::Forward, 2, !pn.fwd.is_empty())] {
            let br = Rect::new(x, y, b, b);
            draw_sym(p, cx.icons, s, br.inset(b / 4), if on { th.text } else { th.text3 });
            self.tool.push((br, id));
            x += b + 2;
        }
        // Su (Dolphin).
        let ur = Rect::new(x, y, b, b);
        let can_up = pn.dir < TAG0 && pn.dir != crate::fs::ROOT && cx.fs.exists(pn.dir);
        draw_sym(p, cx.icons, Sym::Up, ur.inset(b / 4), if can_up { th.text } else { th.text3 });
        self.tool.push((ur, 3));
        x += b + 8;
        // Barra del percorso: briciole cliccabili, clic sul vuoto per scrivere (Dolphin).
        let lw = (r.w * 40 / 100).max(120);
        let lr = Rect::new(x, y - 2, lw, b + 4);
        self.loc_r = lr;
        self.crumbs.clear();
        match &self.loc_edit {
            Some(tf) => tf.draw(p, lr, true, &th),
            None => {
                p.rrect(lr, 6, th.sel_soft);
                let mut chain = if pn.dir < TAG0 && cx.fs.exists(pn.dir) { cx.fs.chain(pn.dir) } else { Vec::new() };
                // Dentro la casa il percorso parte da «Casa» (GNOME, Dolphin).
                if let Some(k) = chain.iter().position(|&c| c == cx.fs.home) {
                    chain.drain(..k);
                }
                let ty = lr.y + (lr.h - th.fs_small * 5 / 4) / 2;
                // Mostra le ultime briciole che stanno nel campo.
                let mut widths: Vec<i32> = chain.iter().map(|&c| p.text_w(th.fs_small, &Self::dir_name(cx.fs, c)) + 14).collect();
                let mut first = 0;
                while widths.iter().skip(first).sum::<i32>() > lr.w - 16 && first + 1 < widths.len() {
                    first += 1;
                }
                let mut cxp = lr.x + 8;
                if chain.is_empty() {
                    let t = self.title(cx.fs);
                    p.text_fit(cxp, ty, th.fs_small, &t, th.text, lr.w - 16, Weight::Medium);
                }
                for (k, &c) in chain.iter().enumerate().skip(first) {
                    let name = Self::dir_name(cx.fs, c);
                    let last = c == pn.dir;
                    let w = p.text_fit(cxp, ty, th.fs_small, &name, if last { th.text } else { th.text2 }, lr.r() - cxp - 6, if last { Weight::Bold } else { Weight::Regular });
                    self.crumbs.push((Rect::new(cxp - 3, lr.y, w + 6, lr.h), c));
                    cxp += w + 4;
                    if !last {
                        draw_sym(p, cx.icons, Sym::Chevron, Rect::new(cxp, lr.cy() - 4, 8, 8), th.text3);
                        cxp += 10;
                    }
                    widths[k] = 0;
                }
            }
        }
        self.tool.push((lr, 30));
        let left_end = lr.r() + 10;
        // Da destra: ricerca, info, divisa, viste.
        let sw = (r.w / 4).clamp(90, 200);
        let sr = Rect::new(r.r() - sw - 10, y, sw, b);
        if sr.x > left_end + 4 * b {
            ui::search_field(p, cx.icons, sr, &self.search.text, self.search_focus, "Cerca", &th);
            self.tool.push((sr, 10));
        }
        let mut rx = sr.x - 8;
        for (s, id, on) in [(Sym::Info, 11u8, self.info), (Sym::Split, 12, self.split())] {
            rx -= b + 4;
            if rx < left_end {
                break;
            }
            let br = Rect::new(rx, y, b, b);
            ui::icon_button(p, cx.icons, br, s, on, &th);
            self.tool.push((br, id));
        }
        let segw = b * 3 + 6;
        let seg = Rect::new(rx - segw - 10, y, segw, b);
        if seg.x > left_end {
            let sel = VIEWS.iter().position(|v| *v == pn.view).unwrap_or(0);
            ui::segmented(p, cx.icons, seg, &[Sym::Grid, Sym::Tabs, Sym::List], sel, &th);
            for i in 0..3 {
                self.tool.push((ui::seg_rect(seg, 3, i), 20 + i as u8));
            }
        }
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(_, id)) = self.tool.iter().find(|(r, _)| r.contains(x, y)) else {
            self.search_focus = false;
            return false;
        };
        match id {
            1 => self.back(),
            2 => self.forward(),
            10 => self.search_focus = true,
            11 => self.info = !self.info,
            12 => self.toggle_split(),
            13 => self.new_tab(),
            3 => self.go_up(cx.fs),
            30 => {
                if let Some(&(_, d)) = self.crumbs.iter().find(|(r, _)| r.contains(x, y)) {
                    self.go(d);
                } else {
                    self.edit_location(cx.fs);
                }
            }
            20..=23 => self.set_view(VIEWS[(id - 20) as usize]),
            _ => {}
        }
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = *cx.th;
        self.tag_r.clear();
        let win = Rect::new(r.x, r.y - th.title_h, r.w, r.h + th.title_h);
        let sb = if r.w < 520 { 0 } else { self.sidebar() };
        if sb > 0 {
            self.draw_sidebar(cx, p, Rect::new(win.x, win.y, sb, win.h));
        } else {
            self.side.clear();
        }
        let mut body = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1, r.h);
        // Barra delle schede (q073: linguetta piena).
        self.tabs_r.clear();
        if self.tabs.len() > 1 {
            let (tb, rest) = body.split_top(th.row_h + 4);
            p.fill(tb, th.toolbar);
            let n = self.tabs.len() as i32;
            let tw = tb.w / n;
            for i in 0..self.tabs.len() {
                let rr = Rect::new(tb.x + i as i32 * tw, tb.y, tw, tb.h);
                if i == self.cur {
                    p.fill(rr, th.window);
                }
                let t = &self.tabs[i];
                let name = Self::dir_name(cx.fs, t.panes[t.active].dir);
                p.text_center(rr, th.fs_small, &name, if i == self.cur { th.text } else { th.text2 }, Weight::Medium);
                if i > 0 {
                    p.fill(Rect::new(rr.x, rr.y + 4, 1, rr.h - 8), th.sep);
                }
                self.tabs_r.push((rr, i));
            }
            p.fill(Rect::new(tb.x, tb.b() - 1, tb.w, 1), th.sep);
            body = rest;
        }
        // Stato in basso, poi filtro e terminale integrato (Dolphin).
        let (status, mut main) = body.split_bottom(th.row_h + 2);
        if self.filter.is_some() {
            let (fb, rest) = main.split_bottom(th.row_h + 8);
            main = rest;
            p.fill(fb, th.toolbar);
            p.fill(Rect::new(fb.x, fb.y, fb.w, 1), th.sep);
            p.text(fb.x + 12, fb.y + (fb.h - th.fs * 5 / 4) / 2, th.fs, "Filtro:", th.text2);
            if let Some(tf) = &self.filter {
                tf.draw(p, Rect::new(fb.x + 70, fb.y + 4, (fb.w - 120).min(360), fb.h - 8), !self.term_focus, &th);
            }
        }
        self.term_r = Rect::default();
        if self.term.is_some() {
            let th2 = (main.h / 3).clamp(90, 260);
            let (tr, rest) = main.split_bottom(th2);
            main = rest;
            self.term_r = tr;
            let tf = focus && self.term_focus;
            if let Some(t) = self.term.as_mut() {
                t.draw(cx, p, tr, tf);
            }
            p.fill(Rect::new(tr.x, tr.y, tr.w, 1), th.sep);
        }
        let (info_r, main) = if self.info && main.w > 500 { main.split_right(230) } else { (Rect::default(), main) };
        let np = self.tab().panes.len();
        let active = self.tab().active;
        for i in 0..np {
            let pw = main.w / np as i32;
            let pr = Rect::new(main.x + i as i32 * pw, main.y, pw - if i + 1 < np as usize { 1 } else { 0 }, main.h);
            self.draw_pane(cx, p, pr, i, focus && i == active);
            if i + 1 < np {
                p.fill(Rect::new(pr.r(), pr.y, 1, pr.h), th.sep);
            }
        }
        if !info_r.is_empty() {
            p.fill(Rect::new(info_r.x, info_r.y, 1, info_r.h), th.sep);
            if let Some(&s) = self.pane().sel.last() {
                if cx.fs.exists(s) {
                    self.draw_info(cx, p, info_r.inset(14), s);
                }
            } else {
                p.text_center(info_r, th.fs_small, "Nessuna selezione", th.text3, Weight::Regular);
            }
        }
        // Stato: conteggio, dimensione e spazio libero con barra (Dolphin).
        p.fill(Rect::new(status.x, status.y, status.w, 1), th.sep);
        let items = self.items(cx.fs);
        let ty = status.y + (status.h - th.fs_small * 5 / 4) / 2;
        let ns = self.pane().sel.len();
        let (nd, nf) = items.iter().fold((0, 0), |a, &i| if cx.fs.node(i).is_dir() { (a.0 + 1, a.1) } else { (a.0, a.1 + 1) });
        let st = if ns > 0 {
            let size: u64 = self.pane().sel.iter().filter(|&&i| cx.fs.exists(i)).map(|&i| cx.fs.size(i)).sum();
            format!("{} di {} selezionati ({})", ns, items.len(), human_size(size))
        } else {
            format!("{} cartelle, {} file", nd, nf)
        };
        p.text_fit(status.x + 10, ty, th.fs_small, &st, th.text2, status.w / 2, Weight::Regular);
        let zx = status.r() - 110;
        let fr = Rect::new(zx - 230, status.cy() - 7, 200, 14);
        if fr.x > status.x + status.w / 2 {
            p.rrect(fr, 4, th.sel_soft);
            p.rrect(Rect::new(fr.x, fr.y, fr.w * 38 / 100, fr.h), 4, fade(th.accent, 160));
            p.text_center(fr, th.fs_small - 2, "412 GB liberi su 1 TB", th.text, Weight::Medium);
        }
        if self.pane().view == View::Icons {
            self.zoom_r = Rect::new(zx, status.y, 96, status.h);
            ui::slider(p, self.zoom_r.inset_xy(4, 0), (self.icon - 32) * 1000 / 96, &th);
        } else {
            self.zoom_r = Rect::default();
        }
        // Avviso con «Annulla» (GNOME), d'inchiostro sulla carta.
        self.toast_r = Rect::default();
        if let Some((t, _)) = &self.toast {
            let w = (p.text_w(th.fs_small, t) + 130).min(main.w - 20);
            let tr = Rect::new(main.cx() - w / 2, main.b() - 48, w, 34);
            p.rrect(tr, tr.h / 2, fade(th.text, 240));
            p.text_fit(tr.x + 16, tr.y + (tr.h - th.fs_small * 5 / 4) / 2, th.fs_small, t, th.window, w - 124, Weight::Regular);
            let ub = Rect::new(tr.r() - 100, tr.y + 4, 92, tr.h - 8);
            p.rrect(ub, ub.h / 2, fade(th.window, 50));
            p.text_center(ub, th.fs_small, undo_label(), th.window, Weight::Bold);
            self.toast_r = ub;
        }
        // Errore temporaneo.
        if let Some((e, t)) = &self.err {
            if cx.now_ms.wrapping_sub(*t) < 3000 {
                let er = Rect::new(main.cx() - 160, main.b() - 44, 320, 32);
                p.rrect(er, 8, rgba(0xC8553D, 230));
                p.text_center(er, th.fs_small, e, rgb(0xFFFFFF), Weight::Medium);
            }
        }
        // Fantasma del trascinamento.
        if let FDrag::Item { moving: true, .. } = self.drag {
            let n = self.pane().sel.len();
            let g = Rect::new(self.mouse.0 - 20, self.mouse.1 - 20, 40, 40);
            let old = p.opacity;
            p.opacity = 180;
            if let Some(&s) = self.pane().sel.first() {
                self.draw_icon(cx, p, s, g);
            }
            p.opacity = old;
            if n > 1 {
                p.circle(g.r(), g.y, 9, rgb(0xC8553D));
                let s = format!("{}", n);
                p.text_center(Rect::new(g.r() - 9, g.y - 9, 18, 18), th.fs_small, &s, rgb(0xFFFFFF), Weight::Bold);
            }
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        self.mouse = (x, y);
        self.search_focus = false;
        if self.toast_r.contains(x, y) {
            self.undo(cx);
            return;
        }
        if let Some(&(_, k)) = self.tag_r.iter().find(|(r, _)| r.contains(x, y)) {
            for &s in &self.pane().sel {
                if cx.fs.exists(s) {
                    cx.fs.node_mut(s).tags ^= 1 << k;
                }
            }
            return;
        }
        self.term_focus = self.term_r.contains(x, y);
        if self.term_focus {
            return;
        }
        if self.loc_edit.is_some() && !self.loc_r.contains(x, y) {
            self.loc_edit = None;
        }
        if self.pane().rename.is_some() {
            self.commit_rename(cx);
        }
        // Triangolo dell'albero nella vista Dettagli.
        if self.pane().view == View::List {
            if let Some(&(id, row)) = self.pane().cells.iter().find(|(_, r)| r.contains(x, y)) {
                let dep = Self::depth(cx.fs, self.pane(), id);
                if cx.fs.node(id).is_dir() && x < row.x + dep * 16 + 16 {
                    let p = self.pane_mut();
                    if let Some(i) = p.expanded.iter().position(|&e| e == id) {
                        p.expanded.remove(i);
                    } else {
                        p.expanded.push(id);
                    }
                    return;
                }
            }
        }
        if let Some(&(_, id)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
            self.go(id);
            return;
        }
        if let Some(&(_, i)) = self.tabs_r.iter().find(|(r, _)| r.contains(x, y)) {
            if clicks >= 2 && self.tabs.len() > 1 {
                self.tabs.remove(i);
                self.cur = self.cur.min(self.tabs.len() - 1);
            } else {
                self.cur = i;
            }
            return;
        }
        if let Some(&(_, d)) = self.crumbs.iter().find(|(r, _)| r.contains(x, y)) {
            self.go(d);
            return;
        }
        if self.zoom_r.contains(x, y) {
            self.drag = FDrag::Zoom;
            self.drag(cx, x, y);
            return;
        }
        if self.empty_btn.contains(x, y) && self.pane().dir == cx.fs.trash {
            let n = cx.fs.empty_trash();
            cx.reqs.push(Req::Notify { app: AppKind::Files, title: "Cestino svuotato".into(), body: format!("{} elementi eliminati", n) });
            return;
        }
        if let Some(pi) = self.pane_at(x, y) {
            self.tabs[self.cur].active = pi;
        }
        if let Some(&(_, s)) = self.header.iter().find(|(r, _)| r.contains(x, y)) {
            if self.pane().view == View::List && y < self.pane().rect.y {
                if self.sort == s {
                    self.desc = !self.desc;
                } else {
                    self.sort = s;
                    self.desc = false;
                }
                return;
            }
        }
        match self.hit(x, y) {
            Some(id) if id & (1 << 40) != 0 => {
                // Colonna precedente: apri quella cartella.
                let id = id & !(1 << 40);
                if cx.fs.node(id).is_dir() {
                    let p = self.pane_mut();
                    p.back.push(p.dir);
                    p.dir = id;
                    p.sel.clear();
                } else {
                    let parent = cx.fs.node(id).parent;
                    self.pane_mut().dir = parent;
                    self.select_only(id);
                }
            }
            Some(id) => {
                if clicks >= 2 {
                    if self.pane().view == View::Columns && cx.fs.node(id).is_dir() {
                        self.go(id);
                    } else {
                        self.open_item(cx, id);
                    }
                    return;
                }
                if m.cmd() {
                    let p = self.pane_mut();
                    if let Some(i) = p.sel.iter().position(|&s| s == id) {
                        p.sel.remove(i);
                    } else {
                        p.sel.push(id);
                    }
                } else if m.shift {
                    let items = self.items(cx.fs);
                    let a = self.pane().anchor.and_then(|a| items.iter().position(|&i| i == a)).unwrap_or(0);
                    let b = items.iter().position(|&i| i == id).unwrap_or(0);
                    let (lo, hi) = (a.min(b), a.max(b));
                    self.pane_mut().sel = items[lo..=hi].to_vec();
                } else {
                    if !self.pane().sel.contains(&id) {
                        self.select_only(id);
                    }
                    // Colonne: un clic su cartella apre la colonna successiva.
                    if self.pane().view == View::Columns && cx.fs.node(id).is_dir() {
                        self.go(id);
                        return;
                    }
                }
                self.drag = FDrag::Item { x, y, moving: false };
            }
            None => {
                if !m.cmd() && !m.shift {
                    self.pane_mut().sel.clear();
                }
                if matches!(self.pane().view, View::Icons | View::List) {
                    self.drag = FDrag::Band { x, y };
                }
            }
        }
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        self.mouse = (x, y);
        match self.drag {
            FDrag::Zoom => {
                let v = ui::slider_value(self.zoom_r.inset_xy(4, 0), x);
                self.icon = 32 + v * 96 / 1000;
            }
            FDrag::Item { x: sx, y: sy, moving } => {
                if !moving && ((x - sx).abs() > 5 || (y - sy).abs() > 5) {
                    self.drag = FDrag::Item { x: sx, y: sy, moving: true };
                }
                // Destinazione: cartella sotto il puntatore (vista o barra laterale).
                let sel = self.pane().sel.clone();
                self.drop_target = self
                    .side
                    .iter()
                    .find(|(r, _)| r.contains(x, y))
                    .map(|c| c.1)
                    .or_else(|| self.hit(x, y).map(|i| i & !(1 << 40)))
                    .filter(|&d| d < TAG0 && d != RECENTS && cx.fs.exists(d) && cx.fs.node(d).is_dir() && !sel.contains(&d));
            }
            FDrag::Band { x: sx, y: sy } => {
                let b = Rect::new(sx.min(x), sy.min(y), (x - sx).abs(), (y - sy).abs());
                self.band = Some(b);
                let sel: Vec<Id> = self.pane().cells.iter().filter(|(_, r)| !r.intersect(&b).is_empty()).map(|c| c.0).collect();
                self.pane_mut().sel = sel;
            }
            FDrag::None => {}
        }
    }

    fn up(&mut self, cx: &mut Ctx, _x: i32, _y: i32) {
        if let FDrag::Item { moving: true, .. } = self.drag {
            if let Some(d) = self.drop_target {
                let sel = self.pane().sel.clone();
                for id in sel {
                    if d == cx.fs.trash {
                        cx.fs.trash_it(id);
                    } else if let Err(e) = cx.fs.move_to(id, d) {
                        self.err = Some((e.into(), cx.now_ms));
                    }
                }
            }
        }
        self.drop_target = None;
        self.band = None;
        self.drag = FDrag::None;
    }

    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if let Some(pi) = self.pane_at(x, y) {
            let pn = &mut self.tabs[self.cur].panes[pi];
            let max = (pn.content_h - pn.rect.h).max(0);
            pn.scroll = (pn.scroll - d * 16).clamp(0, max);
        }
    }

    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        if self.typing() {
            Cursor::Text
        } else {
            Cursor::Arrow
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        // Terminale integrato: riceve i tasti finché ha il fuoco (Esc lo lascia).
        if self.term_focus {
            if k == Key::Esc || k == Key::F(4) {
                self.term_focus = false;
                if k == Key::F(4) {
                    self.term = None;
                }
                return true;
            }
            if let Some(t) = self.term.as_mut() {
                return t.key(cx, k, m);
            }
        }
        if let Some(tf) = self.loc_edit.as_mut() {
            match k {
                Key::Enter => self.commit_location(cx),
                Key::Esc => self.loc_edit = None,
                _ => {
                    tf.key(k, m);
                }
            }
            return true;
        }
        if let Some(tf) = self.filter.as_mut() {
            match k {
                Key::Esc => {
                    self.filter = None;
                    return true;
                }
                Key::Char(_) | Key::Backspace | Key::Delete if !m.cmd() => {
                    tf.key(k, m);
                    return true;
                }
                _ => {}
            }
        }
        // Scorciatoie di Dolphin, GNOME e Windows, più quelle del Finder (non mentre si scrive).
        let cmd = m.cmd();
        let busy = self.pane().rename.is_some() || self.search_focus;
        if !busy { match k {
            Key::F(3) => {
                self.toggle_split();
                return true;
            }
            Key::F(9) => {
                self.places = !self.places;
                return true;
            }
            Key::F(10) => {
                self.new_folder(cx);
                return true;
            }
            Key::F(11) => {
                self.info = !self.info;
                return true;
            }
            // Proprietà (KDE, Windows).
            Key::Enter if m.alt => {
                self.info = true;
                return true;
            }
            Key::Char('h' | 'H') if m.ctrl && !m.shift => {
                self.hidden = !self.hidden;
                return true;
            }
            Key::Char('z' | 'Z') if cmd => {
                self.undo(cx);
                return true;
            }
            Key::Char('w') if cmd && self.tabs.len() > 1 => {
                self.tabs.remove(self.cur);
                self.cur = self.cur.min(self.tabs.len() - 1);
                return true;
            }
            Key::Home if m.alt => {
                self.go(cx.fs.home);
                return true;
            }
            Key::Char('l') if cmd => {
                self.edit_location(cx.fs);
                return true;
            }
            Key::Char('g' | 'G') if cmd && m.shift => {
                self.edit_location(cx.fs);
                return true;
            }
            Key::Char('i') if m.ctrl && !m.sup => {
                self.filter = Some(TextField::default());
                return true;
            }
            Key::F(4) => {
                if self.term.is_some() {
                    self.term = None;
                    self.term_focus = false;
                } else {
                    let mut t = crate::apps::terminal::Terminal::new(cx.fs);
                    let d = self.pane().dir;
                    if d < TAG0 {
                        t.cwd = d;
                    }
                    self.term = Some(t);
                    self.term_focus = true;
                }
                return true;
            }
            Key::Char(c) if cmd && m.shift && "dDhHoOaA".contains(c) => {
                let d = match c.to_ascii_lowercase() {
                    'd' => cx.fs.desktop,
                    'h' => cx.fs.home,
                    'o' => cx.fs.docs,
                    _ => cx.fs.apps,
                };
                self.go(d);
                return true;
            }
            Key::Char('l') if cmd && m.alt => {
                self.go(cx.fs.downloads);
                return true;
            }
            Key::Char('[') | Key::Char('è') if cmd => {
                self.back();
                return true;
            }
            Key::Char(']') | Key::Char('+') if cmd && m.shift == false && k == Key::Char(']') => {
                self.forward();
                return true;
            }
            Key::Char('o') if cmd => {
                if let Some(&s) = self.pane().sel.first() {
                    self.open_item(cx, s);
                }
                return true;
            }
            Key::Char('y') if cmd => {
                if let Some(&s) = self.pane().sel.first() {
                    cx.reqs.push(Req::QuickLook(s));
                }
                return true;
            }
            Key::Backspace if cmd && m.shift => {
                let n = cx.fs.empty_trash();
                cx.reqs.push(Req::Notify { app: AppKind::Files, title: "Cestino svuotato".into(), body: format!("{} elementi eliminati", n) });
                return true;
            }
            _ => {}
        } }
        if self.search_focus {
            match k {
                Key::Esc => {
                    self.search.set("");
                    self.search_focus = false;
                }
                Key::Enter | Key::Down => self.search_focus = false,
                _ => {
                    self.search.key(k, m);
                }
            }
            return true;
        }
        if let Some((_, tf)) = &mut self.pane_mut().rename {
            match k {
                Key::Enter => self.commit_rename(cx),
                Key::Esc => self.pane_mut().rename = None,
                _ => {
                    tf.key(k, m);
                }
            }
            return true;
        }
        let cmd = m.cmd();
        let sel = self.pane().sel.clone();
        match k {
            Key::Left if cmd || m.alt => self.back(),
            Key::Right if cmd || m.alt => self.forward(),
            Key::Up if cmd || m.alt => {
                let d = self.pane().dir;
                if d < TAG0 && d != crate::fs::ROOT && cx.fs.exists(d) {
                    let parent = cx.fs.node(d).parent;
                    self.go(parent);
                    self.select_only(d);
                }
            }
            Key::Down if cmd => {
                if let Some(&s) = sel.first() {
                    self.open_item(cx, s);
                }
            }
            Key::Left => self.move_sel(cx, -1, 0, m.shift),
            Key::Right => self.move_sel(cx, 1, 0, m.shift),
            Key::Up => self.move_sel(cx, 0, -1, m.shift),
            Key::Down => self.move_sel(cx, 0, 1, m.shift),
            Key::Enter => {
                if let Some(&s) = sel.first() {
                    self.open_item(cx, s);
                }
            }
            Key::F(2) => self.start_rename(cx.fs),
            Key::Char(' ') if !cmd => {
                if let Some(&s) = sel.first() {
                    cx.reqs.push(Req::QuickLook(s));
                }
            }
            Key::Backspace | Key::Delete if cmd || k == Key::Delete => self.trash_sel(cx),
            // Indietro (Dolphin, Windows).
            Key::Backspace => self.back(),
            Key::Char('a') if cmd => {
                let all = self.items(cx.fs);
                self.pane_mut().sel = all;
            }
            Key::Char('c') if cmd => {
                self.clip = sel;
                self.cut = false;
            }
            Key::Char('x') if cmd => {
                self.clip = sel;
                self.cut = true;
            }
            Key::Char('v') if cmd => self.paste(cx),
            Key::Char('d') if cmd => {
                let dir = self.pane().dir;
                for s in sel {
                    let _ = cx.fs.copy_to(s, dir, cx.now_min);
                }
            }
            Key::Char('N') if cmd => self.new_folder(cx),
            Key::Char('n') if cmd && m.shift => self.new_folder(cx),
            Key::Char('t') if cmd => self.new_tab(),
            Key::Char('f') if cmd => self.search_focus = true,
            Key::Char('i') if cmd => self.info = !self.info,
            Key::Char(c @ '1'..='4') if cmd => self.set_view(VIEWS[c as usize - '1' as usize]),
            Key::Char('+') if cmd => self.icon = (self.icon + 16).min(128),
            Key::Char('-') if cmd => self.icon = (self.icon - 16).max(32),
            Key::Char(c) if !cmd && c.is_alphanumeric() => self.type_select(cx, c),
            Key::Tab if self.split() => {
                let t = &mut self.tabs[self.cur];
                t.active = (t.active + 1) % t.panes.len();
            }
            _ => return false,
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let v = self.pane().view;
        vec![
            (
                "File",
                vec![
                    MenuItem::new("Nuova finestra", "Ctrl N", 100),
                    MenuItem::new("Nuova scheda", "Ctrl T", 101),
                    MenuItem::new("Nuova cartella", "Ctrl Maiusc N", 102),
                    MenuItem::sep(),
                    MenuItem::new("Apri", "Invio", 103),
                    MenuItem::new("Anteprima rapida", "Spazio", 104),
                    MenuItem::new("Rinomina", "F2", 105),
                    MenuItem::new("Duplica", "Ctrl D", 106),
                    MenuItem::new("Sposta nel Cestino", "Canc", 107),
                    MenuItem::sep(),
                    MenuItem::new("Proprietà", "Alt Invio", 146),
                ],
            ),
            (
                "Modifica",
                vec![
                    MenuItem::new(undo_label(), "Ctrl Z", 115).enabled(self.undo.is_some()),
                    MenuItem::sep(),
                    MenuItem::new("Taglia", "Ctrl X", 110),
                    MenuItem::new("Copia", "Ctrl C", 111),
                    MenuItem::new("Incolla", "Ctrl V", 112).enabled(!self.clip.is_empty()),
                    MenuItem::new("Seleziona tutto", "Ctrl A", 113),
                    MenuItem::sep(),
                    MenuItem::new("Cerca", "Ctrl F", 114),
                    MenuItem::new("Filtro", "Ctrl I", 140).on(self.filter.is_some()),
                ],
            ),
            (
                "Vista",
                vec![
                    MenuItem::new("Icone", "Ctrl 1", 120).on(v == View::Icons),
                    MenuItem::new("Compatta", "Ctrl 2", 121).on(v == View::Compact),
                    MenuItem::new("Dettagli", "Ctrl 3", 122).on(v == View::List),
                    MenuItem::new("Colonne", "Ctrl 4", 123).on(v == View::Columns),
                    MenuItem::sep(),
                    MenuItem::new("Mostra i file nascosti", "Ctrl H", 143).on(self.hidden),
                    MenuItem::sep(),
                    MenuItem::new("Luoghi", "F9", 144).on(self.places),
                    MenuItem::new("Informazioni", "F11", 125).on(self.info),
                    MenuItem::new("Terminale", "F4", 141).on(self.term.is_some()),
                    MenuItem::new("Dividi la vista", "F3", 138).on(self.split()),
                    MenuItem::sep(),
                    MenuItem::new("Ordina per nome", "", 126).on(self.sort == Sort::Name),
                    MenuItem::new("Ordina per data", "", 127).on(self.sort == Sort::Date),
                    MenuItem::new("Ordina per dimensione", "", 128).on(self.sort == Sort::Size),
                    MenuItem::new("Ordina per tipo", "", 129).on(self.sort == Sort::Kind),
                ],
            ),
            (
                "Vai",
                vec![
                    MenuItem::new("Indietro", "Alt ←", 130),
                    MenuItem::new("Avanti", "Alt →", 131),
                    MenuItem::new("Cartella superiore", "Alt ↑", 132),
                    MenuItem::new("Modifica percorso", "Ctrl L", 142),
                    MenuItem::sep(),
                    MenuItem::new("Casa", "Alt Home", 139),
                    MenuItem::new("Recenti", "", 133),
                    MenuItem::new("Con stella", "", 145),
                    MenuItem::new("Documenti", "", 134),
                    MenuItem::new("Scrivania", "", 135),
                    MenuItem::new("Download", "", 136),
                    MenuItem::new("Cestino", "", 137),
                ],
            ),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        let sel = self.pane().sel.clone();
        let first = sel.first().copied();
        match id {
            100 => cx.reqs.push(Req::Launch(AppKind::Files)),
            101 => self.new_tab(),
            102 | 200 => self.new_folder(cx),
            103 | 201 => {
                if let Some(s) = first {
                    self.open_item(cx, s);
                }
            }
            104 | 202 => {
                if let Some(s) = first {
                    cx.reqs.push(Req::QuickLook(s));
                }
            }
            105 | 203 => self.start_rename(cx.fs),
            106 | 204 => {
                let dir = self.pane().dir;
                for s in sel {
                    let _ = cx.fs.copy_to(s, dir, cx.now_min);
                }
            }
            107 | 205 => self.trash_sel(cx),
            110 => {
                self.clip = sel;
                self.cut = true;
            }
            111 | 206 => {
                self.clip = sel;
                self.cut = false;
            }
            112 | 207 => self.paste(cx),
            113 => {
                let all = self.items(cx.fs);
                self.pane_mut().sel = all;
            }
            114 => self.search_focus = true,
            115 => self.undo(cx),
            120..=123 => self.set_view(VIEWS[(id - 120) as usize]),
            139 => self.go(cx.fs.home),
            143 => self.hidden = !self.hidden,
            144 => self.places = !self.places,
            145 => self.go(STARRED),
            146 => self.info = true,
            310 => {
                let on = sel.iter().all(|&s| cx.fs.node(s).tags & (1 << STAR) != 0);
                for s in sel {
                    let t = cx.fs.node(s).tags;
                    cx.fs.node_mut(s).tags = if on { t & !(1 << STAR) } else { t | (1 << STAR) };
                }
            }
            140 => self.filter = if self.filter.is_some() { None } else { Some(TextField::default()) },
            141 => {
                let d = self.pane().dir;
                let mut t = crate::apps::terminal::Terminal::new(cx.fs);
                if d < TAG0 {
                    t.cwd = d;
                }
                self.term = Some(t);
                self.term_focus = true;
            }
            142 => self.edit_location(cx.fs),
            138 => self.toggle_split(),
            125 => self.info = !self.info,
            126..=129 => self.sort = [Sort::Name, Sort::Date, Sort::Size, Sort::Kind][(id - 126) as usize],
            130 => self.back(),
            131 => self.forward(),
            132 => {
                let d = self.pane().dir;
                if d < TAG0 && d != crate::fs::ROOT && cx.fs.exists(d) {
                    let p = cx.fs.node(d).parent;
                    self.go(p);
                }
            }
            133 => self.go(RECENTS),
            134 => self.go(cx.fs.docs),
            135 => self.go(cx.fs.desktop),
            136 => self.go(cx.fs.downloads),
            137 => self.go(cx.fs.trash),
            208 => {
                for s in sel {
                    cx.fs.restore(s);
                }
            }
            209 => {
                if let Some(s) = first {
                    cx.reqs.push(Req::OpenWith(AppKind::Preview, s));
                }
            }
            _ => {}
        }
    }

    fn context(&mut self, cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        if let Some(pi) = self.pane_at(x, y) {
            self.tabs[self.cur].active = pi;
        }
        let hit = self.hit(x, y).map(|i| i & !(1 << 40));
        let in_trash = self.pane().dir == cx.fs.trash;
        match hit {
            Some(id) => {
                if !self.pane().sel.contains(&id) {
                    self.select_only(id);
                }
                let mut v = vec![MenuItem::new("Apri", "Invio", 201).sym(Sym::Folder)];
                if !cx.fs.node(id).is_dir() {
                    v.push(MenuItem::new("Apri con Anteprima", "", 209).sym(Sym::Eye));
                }
                v.push(MenuItem::new("Anteprima rapida", "Spazio", 202).sym(Sym::Eye));
                v.push(MenuItem::sep());
                if in_trash {
                    v.push(MenuItem::new("Ripristina", "", 208).sym(Sym::Back));
                } else {
                    v.push(MenuItem::new("Taglia", "Ctrl X", 110));
                    v.push(MenuItem::new("Copia", "Ctrl C", 206).sym(Sym::Doc));
                    v.push(MenuItem::new("Rinomina", "F2", 203).sym(Sym::Brush));
                    v.push(MenuItem::new("Duplica", "Ctrl D", 204).sym(Sym::Plus));
                    v.push(MenuItem::new("Sposta nel Cestino", "Canc", 205).sym(Sym::Trash));
                }
                v.push(MenuItem::sep());
                let star = cx.fs.node(id).tags & (1 << STAR) != 0;
                v.push(MenuItem::new(if star { "Togli la stella" } else { "Aggiungi la stella" }, "", 310).sym(Sym::Star));
                v.push(MenuItem::new("Apri il terminale qui", "F4", 141).sym(Sym::Keyboard));
                v.push(MenuItem::new("Proprietà", "Alt Invio", 146).sym(Sym::Info));
                Some(v)
            }
            None => Some(vec![
                MenuItem::new("Nuova cartella", "Ctrl Maiusc N", 200).sym(Sym::Folder),
                MenuItem::new("Incolla", "Ctrl V", 207).sym(Sym::Doc).enabled(!self.clip.is_empty()),
                MenuItem::sep(),
                MenuItem::new("Icone", "", 120).sym(Sym::Grid).on(self.pane().view == View::Icons),
                MenuItem::new("Compatta", "", 121).sym(Sym::Tabs).on(self.pane().view == View::Compact),
                MenuItem::new("Dettagli", "", 122).sym(Sym::List).on(self.pane().view == View::List),
                MenuItem::new("Colonne", "", 123).sym(Sym::Columns).on(self.pane().view == View::Columns),
                MenuItem::sep(),
                MenuItem::new("Mostra i file nascosti", "Ctrl H", 143).sym(Sym::Eye).on(self.hidden),
                MenuItem::new("Apri il terminale qui", "F4", 141).sym(Sym::Keyboard),
            ]),
        }
    }
}

/// Per i test: cartella della vista attiva.
pub fn current_dir(f: &Files) -> Id {
    f.pane().dir
}


