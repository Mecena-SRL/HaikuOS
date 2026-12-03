//! Biblioteca: lettore di libri e documenti. Lo scaffale è `suite::biblioteca::Shelf` (pagina e
//! segnalibri per libro, come per gli agenti MCP). Legge testi e Markdown: titoli `#` e
//! `##` più grandi, a capo sulle parole, pagine sull'altezza della finestra.
//! Barra: Libreria (torna allo scaffale), indice, dimensione del testo, segnalibro.
//! ←/→ o clic sulle metà: pagina. B: segnalibro. Esc: scaffale. PDF ed EPUB: non ancora.
use crate::app::*;
use crate::fs::{genre, Fs, Genre, Id};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui;
use alloc::{format, string::String, vec::Vec};
use suite::biblioteca::{Book, Shelf};

/// Riga impaginata: testo, livello (0 corpo, 1 `#`, 2 `##`), altezza.
struct Line {
    text: String,
    lv: u8,
    h: i32,
}

/// Impaginazione in cache: chiave (file, generazione del disco, colonna, corpo),
/// righe, prima riga di ogni pagina, indice (titolo, pagina).
struct Layout {
    key: (Id, u32, i32, i32, i32),
    lines: Vec<Line>,
    pages: Vec<usize>,
    toc: Vec<(String, u32)>,
}

pub struct Biblioteca {
    pub file: Option<Id>,
    pub doc: Shelf,
    /// Si mostra lo scaffale (anche con un libro aperto prima).
    shelf: bool,
    /// Corpo del testo in percento (100, 115, 130) e indice aperto.
    scale: i32,
    toc: bool,
    lay: Option<Layout>,
    page_r: Rect,
    list: Vec<(Id, Rect)>,
    tool: Vec<(Rect, u8)>,
    toc_r: Vec<(Rect, u32)>,
}

fn level(l: &str) -> (u8, &str) {
    match l.strip_prefix("# ") {
        Some(h) => (1, h),
        None => l.strip_prefix("## ").or(l.strip_prefix("### ")).map_or((0, l), |h| (2, h)),
    }
}

/// Corpo per livello: titoli a 3/2 e 5/4 del testo.
fn fsize(size: i32, lv: u8) -> i32 {
    [size, size * 3 / 2, size * 5 / 4][lv as usize]
}

/// Righe visive. Le parole si misurano una volta sola e si sommano.
fn layout(p: &mut Painter, t: &str, size: i32, w: i32) -> Vec<Line> {
    let mut out = Vec::new();
    let mut after_head = false;
    for l in t.lines() {
        let (lv, body) = level(l);
        if body.trim().is_empty() {
            // dopo un titolo basta poco spazio: il titolo resta attaccato al suo paragrafo
            out.push(Line { text: String::new(), lv: 0, h: size * 3 / 2 * if after_head { 2 } else { 3 } / 3 });
            after_head = false;
            continue;
        }
        after_head = lv > 0;
        let (fs, wt) = (fsize(size, lv), if lv > 0 { Weight::Bold } else { Weight::Regular });
        let space = p.text_w_ex(fs, " ", Face::Ui, wt);
        let (mut cur, mut cw) = (String::new(), 0);
        for word in body.split(' ') {
            let ww = p.text_w_ex(fs, word, Face::Ui, wt);
            if !cur.is_empty() && cw + space + ww > w {
                out.push(Line { text: core::mem::take(&mut cur), lv, h: fs * 3 / 2 });
                cw = 0;
            }
            if !cur.is_empty() {
                cur.push(' ');
                cw += space;
            }
            cur.push_str(word);
            cw += ww;
        }
        out.push(Line { text: cur, lv, h: fs * 3 / 2 });
    }
    out
}

/// Colore della copertina dal titolo.
fn cover_color(t: &str) -> u32 {
    const C: [u32; 8] = [0x2E5A88, 0x8E3B46, 0x3E7C59, 0xB8734A, 0x5B4B8A, 0x2F6F73, 0x9A7B2F, 0x4A4E69];
    C[t.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) as usize % C.len()]
}

impl Biblioteca {
    pub fn new(fs: &Fs, file: Option<Id>) -> Biblioteca {
        let mut s = Biblioteca { file: None, doc: Shelf::default(), shelf: true, scale: 100, toc: false, lay: None, page_r: Rect::default(), list: Vec::new(), tool: Vec::new(), toc_r: Vec::new() };
        if let Some(f) = file {
            s.open(fs, f);
        }
        s
    }

    fn open(&mut self, fs: &Fs, f: Id) {
        let path = fs.path(f);
        if !self.doc.books.iter().any(|b| b.path == path) {
            let title = suite::biblioteca::title(&fs.node(f).name, fs.text(f).unwrap_or(""));
            self.doc.books.push(Book { path, title, ..Default::default() });
        }
        (self.file, self.shelf, self.toc) = (Some(f), false, false);
    }

    /// Libro aperto (stato sullo scaffale).
    fn book(&mut self, fs: &Fs) -> Option<&mut Book> {
        let path = fs.path(self.file.filter(|&f| fs.exists(f))?);
        self.doc.books.iter_mut().find(|b| b.path == path)
    }

    fn pages(&self) -> u32 {
        self.lay.as_ref().map_or(1, |l| l.pages.len() as u32)
    }

    fn turn(&mut self, fs: &Fs, d: i32) {
        let n = self.pages() as i32;
        if let Some(b) = self.book(fs) {
            b.page = (b.page as i32 + d).clamp(0, n - 1) as u32;
        }
    }

    fn mark(&mut self, fs: &Fs) {
        if let Some(b) = self.book(fs) {
            match b.marks.binary_search(&b.page) {
                Ok(i) => _ = b.marks.remove(i),
                Err(i) => b.marks.insert(i, b.page),
            }
        }
    }

    fn reading(&self) -> bool {
        !self.shelf && self.file.is_some()
    }

    fn draw_shelf(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.list.clear();
        let mut books: Vec<Id> = cx.fs.all_of(cx.fs.home, |_| true).into_iter().filter(|&i| genre(&cx.fs.node(i).name) == Genre::Book).collect();
        books.sort_by_key(|&i| cx.fs.text(i).is_none()); // i non leggibili in fondo
        if books.is_empty() {
            p.text_center(r, th.fs, "Nessun libro: apri un testo o un .md da File", th.text3, Weight::Regular);
            return;
        }
        // copertine 120×170, più piccole se la finestra è bassa
        let ch = 170.min(r.h - 24 - 56).max(60);
        let (cw, gap) = (ch * 12 / 17, 28);
        let tf = if cw < 100 { th.fs } else { th.fs_title };
        let cols = ((r.w - 32 + gap) / (cw + gap)).max(1).min(books.len() as i32);
        let x0 = r.x + (r.w - cols * (cw + gap) + gap) / 2;
        for (k, &id) in books.iter().enumerate() {
            let (cx0, cy0) = (x0 + (k as i32 % cols) * (cw + gap), r.y + 24 + (k as i32 / cols) * (ch + 64));
            let c = Rect::new(cx0, cy0, cw, ch);
            if c.y > r.b() {
                break;
            }
            let n = cx.fs.node(id).name.clone();
            let text = cx.fs.text(id);
            let title = suite::biblioteca::title(&n, text.unwrap_or(""));
            let old = p.opacity;
            if text.is_none() {
                p.opacity = 110;
            }
            let col = cover_color(&title);
            p.shadow(c, 6, 12, 4, rgba(0, 70));
            p.rrect_grad(c, 6, rgb(col), mix(rgb(col), rgb(0), 70));
            p.fill(Rect::new(c.x + 8, c.y, 2, c.h), rgba(0, 50));
            // titolo sulla copertina, a capo sulle parole (al più 4 righe)
            let mut y = c.y + cw / 8;
            for l in layout(p, &title, tf, c.w - 26).iter().take(4) {
                p.text_fit(c.x + 16, y, tf, &l.text, rgb(0xFFFFFF), c.w - 22, Weight::Bold);
                y += tf * 5 / 4;
            }
            p.opacity = old;
            p.text_fit(c.x, c.b() + 8, th.fs, &title, th.text, cw, Weight::Medium);
            let sub = match (text, self.doc.books.iter().find(|b| b.path == cx.fs.path(id))) {
                (None, _) => {
                    let badge = Rect::new(c.x, c.b() + 12 + th.fs, p.text_w(th.fs_small, "Non supportato") + 12, th.fs_small + 6);
                    p.rrect(badge, 4, th.sel_soft);
                    p.text(badge.x + 6, badge.y + 2, th.fs_small, "Non supportato", th.text2);
                    continue;
                }
                (Some(_), Some(b)) if Some(id) == self.file => format!("Pagina {} di {}", b.page + 1, self.pages()),
                (Some(_), Some(b)) => format!("Pagina {}", b.page + 1),
                (Some(t), None) => format!("Nuovo · {} min", (t.split_whitespace().count() / 200).max(1)),
            };
            p.text(c.x, c.b() + 10 + th.fs + 2, th.fs_small, &sub, th.text2);
            self.list.push((id, c));
        }
    }
}

impl App for Biblioteca {
    fn kind(&self) -> AppKind {
        AppKind::Biblioteca
    }
    fn title(&self, fs: &Fs) -> String {
        if !self.reading() {
            return "Libreria".into();
        }
        let path = self.file.filter(|&f| fs.exists(f)).map(|f| fs.path(f));
        self.doc.books.iter().find(|b| Some(&b.path) == path.as_ref()).map_or_else(|| "Biblioteca".into(), |b| b.title.clone())
    }
    fn size(&self) -> (i32, i32) {
        (720, 760)
    }

    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.tool.clear();
        let b = (th.title_h * 7 / 10).max(18);
        let y = r.y + (r.h - b) / 2;
        let ty = r.y + (r.h - th.fs * 5 / 4) / 2;
        let mut x = r.x + 8;
        if self.reading() {
            let lw = p.text_w(th.fs, "Libreria");
            let br = Rect::new(x, y, b + lw + 6, b);
            draw_sym(p, cx.icons, Sym::Back, Rect::new(x, y, b, b).inset(b / 4), th.accent);
            p.text(x + b, ty, th.fs, "Libreria", th.accent);
            self.tool.push((br, 1));
            x = br.r() + 16;
        }
        let mut rx = r.r() - 8;
        if self.reading() {
            let marked = self.book(cx.fs).is_some_and(|bk| bk.marks.contains(&bk.page));
            for (s, id, on) in [(Some(Sym::Bookmark), 4u8, marked), (None, 3, self.scale > 100), (Some(Sym::List), 2, self.toc)] {
                rx -= b + 4;
                let br = Rect::new(rx, y, b, b);
                match s {
                    Some(s) => ui::icon_button(p, cx.icons, br, s, on, &th),
                    None => {
                        if on {
                            p.rrect(br, 6, th.sel_soft);
                        }
                        p.text_center(br, th.fs, "Aa", th.text, Weight::Medium);
                    }
                }
                if s == Some(Sym::Bookmark) && on {
                    draw_sym(p, cx.icons, Sym::Bookmark, br.centered(b * 60 / 100, b * 60 / 100), th.red);
                }
                self.tool.push((br, id));
            }
        }
        let t = self.title(cx.fs);
        p.text_fit(x, ty, th.fs, &t, th.text, rx - x - 12, Weight::Bold);
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(_, id)) = self.tool.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        match id {
            1 => (self.shelf, self.toc) = (true, false),
            2 => self.toc = !self.toc,
            3 => self.scale = if self.scale >= 130 { 100 } else { self.scale + 15 },
            _ => self.mark(cx.fs),
        }
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let paper = if th.dark { rgb(0x22201C) } else { rgb(0xFBF7EE) };
        p.fill(r, paper);
        let Some(f) = self.file.filter(|&f| cx.fs.exists(f) && !self.shelf) else {
            return self.draw_shelf(cx, p, r);
        };
        let Some(text) = cx.fs.text(f) else {
            p.text_center(r, th.fs, "PDF ed EPUB non ancora supportati", th.text3, Weight::Regular);
            return;
        };
        // Colonna di lettura: al massimo ~70 caratteri.
        let size = (if r.w < 500 { th.fs } else { th.fs * 9 / 8 }) * self.scale / 100;
        let col_w = (r.w - 48).min(size * 36);
        let col = Rect::new(r.x + (r.w - col_w) / 2, r.y + 24, col_w, r.h - 24 - size * 3);
        self.page_r = r;
        let key = (f, cx.fs.gen, col.w, col.h, size);
        if self.lay.as_ref().is_none_or(|l| l.key != key) {
            let lines = layout(p, text, size, col.w);
            let (mut pages, mut acc) = (alloc::vec![0], 0);
            let mut toc = Vec::new();
            for (i, l) in lines.iter().enumerate() {
                if acc + l.h > col.h && acc > 0 {
                    pages.push(i);
                    acc = 0;
                }
                if !(acc == 0 && l.text.is_empty()) {
                    acc += l.h;
                }
                if l.lv > 0 && (i == 0 || lines[i - 1].lv != l.lv) {
                    toc.push((l.text.clone(), pages.len() as u32 - 1));
                }
            }
            self.lay = Some(Layout { key, lines, pages, toc });
        }
        let pages = self.pages();
        let Some(b) = self.book(cx.fs) else { return };
        b.page = b.page.min(pages - 1);
        let (page, marked) = (b.page as usize, b.marks.contains(&b.page));
        let lay = self.lay.as_ref().unwrap();
        let end = lay.pages.get(page + 1).copied().unwrap_or(lay.lines.len());
        let mut y = col.y;
        for l in &lay.lines[lay.pages[page]..end] {
            if y == col.y && l.text.is_empty() {
                continue;
            }
            let (c, wt) = if l.lv > 0 { (th.text, Weight::Bold) } else { (mix(th.text, paper, 30), Weight::Regular) };
            p.text_ex(col.x, y + l.h - fsize(size, l.lv) * 3 / 2, fsize(size, l.lv), &l.text, c, Face::Ui, wt);
            y += l.h;
        }
        let foot = format!("{} / {}", page + 1, pages);
        p.text_center(Rect::new(r.x, r.b() - size * 2, r.w, size * 3 / 2), th.fs_small, &foot, th.text3, Weight::Regular);
        if marked {
            // Nastro del segnalibro in alto a destra.
            p.fill(Rect::new(r.r() - 40, r.y, 14, 34), th.red);
        }
        // Indice: pannello in alto a destra, clic per andare alla pagina.
        self.toc_r.clear();
        if self.toc {
            let lay = self.lay.as_ref().unwrap();
            let pw = 260.min(r.w - 24);
            let pr = Rect::new(r.r() - pw - 12, r.y + 8, pw, (lay.toc.len() as i32 * th.row_h + 16).min(r.h - 16));
            p.shadow(pr, 10, 18, 6, rgba(0, 80));
            p.rrect(pr, 10, th.window);
            let mut ry = pr.y + 8;
            for (t, pg) in &lay.toc {
                let row = Rect::new(pr.x + 6, ry, pr.w - 12, th.row_h);
                if row.b() > pr.b() {
                    break;
                }
                let n = format!("{}", pg + 1);
                let nw = p.text_w(th.fs_small, &n);
                p.text_fit(row.x + 8, row.y + (row.h - th.fs * 5 / 4) / 2, th.fs, t, th.text, row.w - nw - 24, Weight::Regular);
                p.text(row.r() - nw - 8, row.y + (row.h - th.fs_small * 5 / 4) / 2, th.fs_small, &n, th.text2);
                self.toc_r.push((row, *pg));
                ry += th.row_h;
            }
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if !self.reading() {
            if let Some(&(id, _)) = self.list.iter().find(|(_, r)| r.contains(x, y)) {
                self.open(cx.fs, id);
            }
            return;
        }
        if self.toc {
            let hit = self.toc_r.iter().find(|(r, _)| r.contains(x, y)).map(|e| e.1);
            if let (Some(pg), Some(b)) = (hit, self.book(cx.fs)) {
                b.page = pg;
            }
            self.toc = false;
            return;
        }
        self.turn(cx.fs, if x < self.page_r.cx() { -1 } else { 1 });
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let r = self.reading();
        alloc::vec![
            ("Archivio", alloc::vec![MenuItem::new("Libreria", "Esc", 800).enabled(r), MenuItem::new("Mostra nella cartella", "", 801).enabled(self.file.is_some())]),
            ("Vista", alloc::vec![MenuItem::new("Indice", "", 810).on(self.toc).enabled(r), MenuItem::new("Dimensione del testo", "", 811).enabled(r), MenuItem::new("Segnalibro", "B", 812).enabled(r)]),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            800 => (self.shelf, self.toc) = (true, false),
            801 => {
                if let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) {
                    cx.reqs.push(Req::Open(cx.fs.node(f).parent));
                }
            }
            810 => self.toc = !self.toc,
            811 => self.scale = if self.scale >= 130 { 100 } else { self.scale + 15 },
            812 => self.mark(cx.fs),
            _ => {}
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, _m: Mods) -> bool {
        if !self.reading() {
            return false;
        }
        match k {
            Key::Left | Key::PgUp => self.turn(cx.fs, -1),
            Key::Right | Key::PgDn | Key::Char(' ') => self.turn(cx.fs, 1),
            Key::Char('b' | 'B') => self.mark(cx.fs),
            Key::Esc => (self.shelf, self.toc) = (true, false),
            _ => return false,
        }
        true
    }
}
