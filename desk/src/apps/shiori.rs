//! Shiori: lettore di libri e documenti. Lo scaffale è `suite::shiori::Shelf` (pagina e
//! segnalibri per libro, come per gli agenti MCP). Legge testi e Markdown (titoli `#` in
//! grassetto), a capo sulle parole e impaginati sull'altezza della finestra.
//! ←/→ o clic sulle metà: pagina. B: segnalibro. PDF ed EPUB: non ancora.
use crate::app::*;
use crate::fs::{genre, Fs, Genre, Id};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::{format, string::String, vec::Vec};
use suite::shiori::{Book, Shelf};

pub struct Shiori {
    pub file: Option<Id>,
    pub doc: Shelf,
    pages: u32,
    page_r: Rect,
    /// Senza libro aperto: i libri trovati nella cartella Inizio.
    list: Vec<(Id, Rect)>,
}

/// Righe visive: (testo, è un titolo).
fn layout(p: &mut Painter, t: &str, size: i32, w: i32) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for l in t.lines() {
        let (l, head) = l.strip_prefix("# ").or(l.strip_prefix("## ")).map_or((l, false), |h| (h, true));
        let mut cur = String::new();
        for word in l.split(' ') {
            let try_ = if cur.is_empty() { String::from(word) } else { format!("{cur} {word}") };
            if !cur.is_empty() && p.text_w(size, &try_) > w {
                out.push((core::mem::replace(&mut cur, word.into()), head));
            } else {
                cur = try_;
            }
        }
        out.push((cur, head));
    }
    out
}

impl Shiori {
    pub fn new(fs: &Fs, file: Option<Id>) -> Shiori {
        let mut doc = Shelf::default();
        if let Some(f) = file {
            let path = fs.node(f).name.clone();
            let title = suite::shiori::title(&path, fs.text(f).unwrap_or(""));
            doc.books.push(Book { path, title, ..Default::default() });
        }
        Shiori { file, doc, pages: 1, page_r: Rect::default(), list: Vec::new() }
    }

    fn book(&mut self) -> Option<&mut Book> {
        self.doc.books.first_mut()
    }

    fn turn(&mut self, d: i32) {
        let n = self.pages as i32;
        if let Some(b) = self.book() {
            b.page = (b.page as i32 + d).clamp(0, n - 1) as u32;
        }
    }
}

impl App for Shiori {
    fn kind(&self) -> AppKind {
        AppKind::Shiori
    }
    fn title(&self, fs: &Fs) -> String {
        self.doc.books.first().filter(|b| !b.title.is_empty()).map_or_else(|| self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Shiori".into(), |f| fs.node(f).name.clone()), |b| b.title.clone())
    }
    fn size(&self) -> (i32, i32) {
        (720, 760)
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let paper = if th.dark { rgb(0x22201C) } else { rgb(0xFBF7EE) };
        p.fill(r, paper);
        let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) else {
            // Scaffale: i libri della cartella Inizio.
            let books = cx.fs.all_of(cx.fs.home, |_| true);
            self.list.clear();
            let mut y = r.y + 16;
            p.text_b(r.x + 20, y, th.fs_title, "Scaffale", th.text);
            y += th.fs_title * 2;
            for id in books.into_iter().filter(|&i| genre(&cx.fs.node(i).name) == Genre::Book) {
                let row = Rect::new(r.x + 12, y, r.w - 24, th.row_h);
                p.text_fit(row.x + 8, row.y + (row.h - th.fs * 5 / 4) / 2, th.fs, &cx.fs.node(id).name, th.text, row.w - 16, Weight::Regular);
                self.list.push((id, row));
                y += th.row_h;
            }
            if self.list.is_empty() {
                p.text_center(r, th.fs, "Nessun libro: apri un .md, .pdf o .epub da File", th.text3, Weight::Regular);
            }
            return;
        };
        let Some(text) = cx.fs.text(f).map(String::from) else {
            p.text_center(r, th.fs, "PDF ed EPUB non ancora supportati", th.text3, Weight::Regular);
            return;
        };
        // Colonna di lettura: al massimo ~70 caratteri.
        let size = if r.w < 500 { th.fs } else { th.fs * 9 / 8 };
        let col_w = (r.w - 48).min(size * 36);
        let col = Rect::new(r.x + (r.w - col_w) / 2, r.y + 24, col_w, r.h - 24 - size * 3);
        self.page_r = r;
        let lh = size * 3 / 2;
        let per = (col.h / lh).max(1) as usize;
        let lines = layout(p, &text, size, col.w);
        self.pages = lines.len().div_ceil(per).max(1) as u32;
        let pages = self.pages;
        let Some(b) = self.book() else { return };
        b.page = b.page.min(pages - 1);
        let (page, marked) = (b.page, b.marks.contains(&b.page));
        for (i, (l, head)) in lines.iter().skip(page as usize * per).take(per).enumerate() {
            let y = col.y + i as i32 * lh;
            let (c, wt) = if *head { (th.text, Weight::Bold) } else { (mix(th.text, paper, 30), Weight::Regular) };
            p.text_ex(col.x, y, size, l, c, Face::Ui, wt);
        }
        let foot = format!("{} / {}", page + 1, pages);
        p.text_center(Rect::new(r.x, r.b() - size * 2, r.w, size * 3 / 2), th.fs_small, &foot, th.text3, Weight::Regular);
        if marked {
            // Nastro del segnalibro in alto a destra.
            p.fill(Rect::new(r.r() - 40, r.y, 14, 34), th.red);
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if self.file.is_none() {
            if let Some(&(id, _)) = self.list.iter().find(|(_, r)| r.contains(x, y)) {
                *self = Shiori::new(cx.fs, Some(id));
            }
            return;
        }
        self.turn(if x < self.page_r.cx() { -1 } else { 1 });
    }

    fn key(&mut self, _cx: &mut Ctx, k: Key, _m: Mods) -> bool {
        match k {
            Key::Left | Key::PgUp => self.turn(-1),
            Key::Right | Key::PgDn | Key::Char(' ') => self.turn(1),
            Key::Char('b' | 'B') => {
                if let Some(b) = self.book() {
                    match b.marks.binary_search(&b.page) {
                        Ok(i) => _ = b.marks.remove(i),
                        Err(i) => b.marks.insert(i, b.page),
                    }
                }
            }
            _ => return false,
        }
        true
    }
}
