//! Testo: editor di testo semplice. Il lavoro si salva da solo (`App::autosave`); i file in
//! Documenti vanno anche su disco (`Ctx::office_store`).
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::icons::Sym;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub struct Editor {
    pub file: Option<Id>,
    pub lines: Vec<String>,
    /// Riga e colonna (caratteri).
    pub row: usize,
    pub col: usize,
    pub dirty: bool,
    mono: bool,
    scroll: i32,
    area: Rect,
    status: String,
}

impl Editor {
    pub fn new(fs: &Fs, file: Option<Id>) -> Editor {
        let (text, mono) = match file.and_then(|f| fs.get(f)).map(|n| &n.kind) {
            Some(Kind::Text(t)) => (t.clone(), false),
            Some(Kind::Code(t)) => (t.clone(), true),
            _ => (String::new(), false),
        };
        let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        Editor { file, lines, row: 0, col: 0, dirty: false, mono, scroll: 0, area: Rect::default(), status: String::new() }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn byte(s: &str, c: usize) -> usize {
        s.char_indices().nth(c).map_or(s.len(), |(b, _)| b)
    }

    fn len(&self, r: usize) -> usize {
        self.lines[r].chars().count()
    }

    pub fn save(&mut self, cx: &mut Ctx) {
        let text = self.text();
        let f = match self.file {
            Some(f) if cx.fs.exists(f) => f,
            _ => {
                let n = cx.fs.free_name(cx.fs.docs, "Senza titolo.txt");
                let docs = cx.fs.docs;
                let f = cx.fs.add(docs, &n, Kind::Text(String::new()), 0, cx.now_min);
                self.file = Some(f);
                f
            }
        };
        let disk = cx.fs.node(f).parent == cx.fs.docs && cx.fs.node(f).name.ends_with(".txt");
        if disk && cx.office_store.is_some_and(|write| !write(&cx.fs.node(f).name, text.as_bytes(), true)) {
            cx.reqs.push(Req::Notify { app: AppKind::Editor, title: "Testo".into(), body: "Salvato solo in questa sessione: il disco non risponde.".into() });
        }
        let node = cx.fs.node_mut(f);
        node.size = text.len() as u64;
        node.mtime = cx.now_min;
        node.kind = if self.mono { Kind::Code(text) } else { Kind::Text(text) };
        self.dirty = false;
    }

    fn insert(&mut self, c: char) {
        let b = Self::byte(&self.lines[self.row], self.col);
        self.lines[self.row].insert(b, c);
        self.col += 1;
        self.dirty = true;
    }
}

impl App for Editor {
    fn kind(&self) -> AppKind {
        AppKind::Editor
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map(|f| fs.node(f).name.clone()).unwrap_or_else(|| "Senza titolo".into())
    }
    fn size(&self) -> (i32, i32) {
        (680, 480)
    }
    fn typing(&self) -> bool {
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = *cx.th;
        p.fill(r, th.window);
        p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        self.area = r;
        let face = if self.mono { Face::Mono } else { Face::Ui };
        let lh = th.fs + 7;
        let x0 = r.x + 20;
        let rows = (r.h - 20) / lh;
        if (self.row as i32) < self.scroll {
            self.scroll = self.row as i32;
        } else if self.row as i32 >= self.scroll + rows {
            self.scroll = self.row as i32 - rows + 1;
        }
        for (i, l) in self.lines.iter().enumerate().skip(self.scroll as usize) {
            let y = r.y + 12 + (i as i32 - self.scroll) * lh;
            if y > r.b() {
                break;
            }
            p.text_ex(x0, y, th.fs, l, th.text, face, Weight::Regular);
            if i == self.row && focus && (cx.now_ms / 530) % 2 == 0 {
                let pre: String = l.chars().take(self.col).collect();
                let w = p.text_w_ex(th.fs, &pre, face, Weight::Regular);
                p.fill(Rect::new(x0 + w, y, 2, lh - 2), th.accent);
            }
        }
        let words: usize = self.lines.iter().map(|l| l.split_whitespace().count()).sum();
        self.status = format!("{} parole — riga {}, colonna {}", words, self.row + 1, self.col + 1);
    }
    fn status(&self) -> Option<&str> {
        Some(&self.status)
    }
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Text
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let lh = cx.th.fs + 7;
        let row = ((y - self.area.y - 12) / lh + self.scroll).clamp(0, self.lines.len() as i32 - 1) as usize;
        self.row = row;
        // Colonna: avanza finché la larghezza supera x (approssimata dal numero di caratteri).
        let l = &self.lines[row];
        let avg = (cx.th.fs * 55 / 100).max(1);
        self.col = (((x - self.area.x - 20) / avg).max(0) as usize).min(l.chars().count());
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.scroll = (self.scroll - d).clamp(0, self.lines.len() as i32);
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.cmd() {
            return false;
        }
        match k {
            Key::Char(c) => self.insert(c),
            Key::Tab => {
                for _ in 0..4 {
                    self.insert(' ');
                }
            }
            Key::Enter => {
                let b = Self::byte(&self.lines[self.row], self.col);
                let rest = self.lines[self.row].split_off(b);
                self.lines.insert(self.row + 1, rest);
                self.row += 1;
                self.col = 0;
                self.dirty = true;
            }
            Key::Backspace => {
                if self.col > 0 {
                    let b = Self::byte(&self.lines[self.row], self.col - 1);
                    self.lines[self.row].remove(b);
                    self.col -= 1;
                } else if self.row > 0 {
                    let l = self.lines.remove(self.row);
                    self.row -= 1;
                    self.col = self.len(self.row);
                    self.lines[self.row].push_str(&l);
                }
                self.dirty = true;
            }
            Key::Delete => {
                if self.col < self.len(self.row) {
                    let b = Self::byte(&self.lines[self.row], self.col);
                    self.lines[self.row].remove(b);
                } else if self.row + 1 < self.lines.len() {
                    let l = self.lines.remove(self.row + 1);
                    self.lines[self.row].push_str(&l);
                }
                self.dirty = true;
            }
            Key::Left => {
                if self.col > 0 {
                    self.col -= 1;
                } else if self.row > 0 {
                    self.row -= 1;
                    self.col = self.len(self.row);
                }
            }
            Key::Right => {
                if self.col < self.len(self.row) {
                    self.col += 1;
                } else if self.row + 1 < self.lines.len() {
                    self.row += 1;
                    self.col = 0;
                }
            }
            Key::Up => {
                self.row = self.row.saturating_sub(1);
                self.col = self.col.min(self.len(self.row));
            }
            Key::Down => {
                self.row = (self.row + 1).min(self.lines.len() - 1);
                self.col = self.col.min(self.len(self.row));
            }
            Key::Home => self.col = 0,
            Key::End => self.col = self.len(self.row),
            _ => return false,
        }
        true
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![("Archivio", vec![MenuItem::new("Nuovo foglio", "Ctrl N", 800).sym(Sym::Plus)]), ("Formato", vec![MenuItem::new("Spaziatura fissa", "", 802).on(self.mono)])]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            800 => cx.reqs.push(Req::Launch(AppKind::Editor)),
            802 => {
                self.mono = !self.mono;
                self.dirty = true;
            }
            _ => {}
        }
    }
    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        if self.dirty {
            self.save(cx);
        }
        self.file.filter(|&f| cx.fs.exists(f))
    }
}
