//! Scena: presentazioni testuali in Rust, con esportazione PPTX non distruttiva.
use crate::app::{App, AppKind, Ctx, Cursor, Menu, MenuItem, Req};
use crate::fs::{Fs, Id, Kind};
use crate::geom::Rect;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui;
use alloc::{format, string::String, vec, vec::Vec};
use haiku_office::slides::{read_pptx_slides, write_pptx_slides, MAX_SLIDES};

const SLIDE_BYTES: usize = 4096;
const SAVE: u16 = 1;
const ADD: u16 = 2;
const REMOVE: u16 = 3;
const PRESENT: u16 = 4;
const IMPORT_NOTE: &str = "Importato il testo. Nota: grafica e formattazione originali non saranno nella copia.";
const IMPORT_ERROR: &str = "PPTX illeggibile, non supportato o oltre i limiti (8 slide, 4 KiB di testo ciascuna).";

#[derive(Default)]
struct Slide {
    title: String,
    body: String,
}

fn unpack(pptx: &[u8]) -> Option<Vec<Slide>> {
    let mut scratch = vec![0; 256 * 1024];
    let mut text = vec![0; SLIDE_BYTES * MAX_SLIDES];
    let mut ends = [0; MAX_SLIDES];
    let n = read_pptx_slides(pptx, &mut scratch, &mut text, &mut ends).ok()?;
    let mut start = 0;
    let mut slides = Vec::with_capacity(n);
    for &end in &ends[..n] {
        let s = core::str::from_utf8(text.get(start..end)?).ok()?;
        if s.len() > SLIDE_BYTES {
            return None;
        }
        let (title, body) = s.split_once('\n').unwrap_or((s, ""));
        slides.push(Slide { title: title.into(), body: body.into() });
        start = end;
    }
    Some(slides)
}

fn package(slides: &[Slide]) -> Option<Vec<u8>> {
    if slides.is_empty() || slides.len() > MAX_SLIDES {
        return None;
    }
    let mut joined = Vec::with_capacity(slides.len());
    for slide in slides {
        let line = if slide.body.is_empty() {
            slide.title.clone()
        } else {
            format!("{}\n{}", slide.title, slide.body)
        };
        if line.len() > SLIDE_BYTES {
            return None;
        }
        joined.push(line);
    }
    // Stesso limite dell'archivio della scrivania. Una presentazione con moltissimi
    // paragrafi può superarlo anche se il testo è corto: il codec fallisce senza scrivere.
    let cap = 256 * 1024;
    let mut scratch = vec![0; cap];
    let mut out = vec![0; cap];
    let refs: Vec<_> = joined.iter().map(|s| s.as_bytes()).collect();
    let n = write_pptx_slides(&refs, &mut scratch, &mut out).ok()?;
    out.truncate(n);
    Some(out)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Title,
    Body,
}

pub struct Scena {
    source: Option<Id>,
    saved: Option<Id>,
    slides: Vec<Slide>,
    current: usize,
    field: Field,
    cursor: usize,
    pub dirty: bool,
    present: bool,
    confirm_remove: Option<usize>,
    read_failed: bool,
    notice: &'static str,
    tools: [(Rect, u16); 4],
    rows: Vec<(Rect, usize)>,
    title_box: Rect,
    body_box: Rect,
    exit_box: Rect,
}

impl Scena {
    pub fn new(fs: &Fs, file: Option<Id>) -> Self {
        let node = file.and_then(|id| fs.get(id));
        let decoded = node.and_then(|n| match &n.kind {
            Kind::Office(data) if n.name.get(n.name.len().saturating_sub(5)..)
                .is_some_and(|ext| ext.eq_ignore_ascii_case(".pptx")) => unpack(data),
            _ => None,
        });
        let (slides, read_failed, notice) = match decoded {
            Some(slides) => (slides, false, IMPORT_NOTE),
            None if file.is_some() => (vec![Slide::default()], true, IMPORT_ERROR),
            None => (vec![Slide::default()], false, "Tab cambia campo. F5 presenta. Ctrl+S salva una copia."),
        };
        Self {
            source: file,
            saved: None,
            slides,
            current: 0,
            field: Field::Title,
            cursor: 0,
            dirty: false,
            present: false,
            confirm_remove: None,
            read_failed,
            notice,
            tools: [(Rect::default(), 0); 4],
            rows: Vec::new(),
            title_box: Rect::default(),
            body_box: Rect::default(),
            exit_box: Rect::default(),
        }
    }

    fn select(&mut self, n: usize) {
        self.current = n.min(self.slides.len() - 1);
        self.confirm_remove = None;
        self.focus(Field::Title);
    }

    fn focus(&mut self, field: Field) {
        self.field = field;
        self.cursor = self.text().len();
    }

    fn text(&self) -> &str {
        let s = &self.slides[self.current];
        match self.field { Field::Title => &s.title, Field::Body => &s.body }
    }

    fn text_mut(&mut self) -> &mut String {
        let s = &mut self.slides[self.current];
        match self.field { Field::Title => &mut s.title, Field::Body => &mut s.body }
    }

    fn insert(&mut self, ch: char) {
        let s = &self.slides[self.current];
        if s.title.len() + s.body.len() + 1 + ch.len_utf8() > SLIDE_BYTES {
            self.notice = "Limite del testo della diapositiva raggiunto.";
            return;
        }
        let i = self.cursor;
        self.text_mut().insert(i, ch);
        self.cursor += ch.len_utf8();
        self.dirty = true;
        self.confirm_remove = None;
    }

    fn previous(&self) -> usize {
        self.text()[..self.cursor].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next(&self) -> usize {
        self.cursor + self.text()[self.cursor..].chars().next().map_or(0, char::len_utf8)
    }

    fn vertical(&mut self, down: bool) {
        let s = self.text();
        let start = s[..self.cursor].rfind('\n').map_or(0, |i| i + 1);
        let col = s[start..self.cursor].chars().count();
        let next_start = if down {
            match s[self.cursor..].find('\n') {
                Some(offset) => self.cursor + offset + 1,
                None => return,
            }
        } else if start > 0 {
            s[..start - 1].rfind('\n').map_or(0, |i| i + 1)
        } else { return };
        let row = s[next_start..].split('\n').next().unwrap_or("");
        self.cursor = next_start + row.char_indices().nth(col).map_or(row.len(), |(i, _)| i);
    }

    fn add(&mut self) {
        if self.slides.len() >= MAX_SLIDES {
            self.notice = "Questa versione supporta al massimo 8 diapositive.";
            return;
        }
        let at = self.current + 1;
        self.slides.insert(at, Slide::default());
        self.select(at);
        self.dirty = true;
        self.notice = "Diapositiva aggiunta.";
    }

    fn remove(&mut self) {
        if self.slides.len() == 1 {
            self.notice = "La presentazione deve avere almeno una diapositiva.";
            return;
        }
        if self.confirm_remove != Some(self.current) {
            self.confirm_remove = Some(self.current);
            self.notice = "Premi di nuovo Elimina per confermare, Esc per annullare.";
            return;
        }
        self.slides.remove(self.current);
        self.select(self.current);
        self.dirty = true;
        self.notice = "Diapositiva eliminata.";
    }

    fn save(&mut self, cx: &mut Ctx) {
        let Some(data) = package(&self.slides) else {
            self.notice = "Esportazione PPTX fallita; nessun file modificato.";
            return;
        };
        if let Some(id) = crate::apps::office_files::save_copy(cx, AppKind::Scena, self.source, data, "pptx") {
            self.saved = Some(id);
            self.dirty = false;
            self.notice = "Copia PPTX salvata in Documenti.";
        } else {
            self.notice = "Salvataggio della copia non riuscito.";
        }
    }

    fn act(&mut self, cx: &mut Ctx, id: u16) {
        if self.read_failed || self.present { return; }
        if id != REMOVE { self.confirm_remove = None; }
        match id {
            ADD => self.add(),
            REMOVE => self.remove(),
            PRESENT => self.present = true,
            SAVE => self.save(cx),
            _ => {}
        }
    }

    fn draw_present(&mut self, cx: &Ctx, p: &mut Painter, r: Rect) {
        let th = cx.th;
        p.fill(r, 0xff101318);
        let w = (r.w - 24).min((r.h - 42) * 4 / 3).max(1);
        let h = w * 3 / 4;
        let slide = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - 24 - h) / 2, w, h);
        p.fill(slide, 0xfffafafa);
        let txt = &self.slides[self.current];
        let sz = (w / 18).clamp(14, 42);
        let body_sz = (w / 28).clamp(12, 27);
        let inset = (w / 12).max(4);
        let max_w = (w - inset * 2).max(1);
        let clip = p.clip_to(slide);
        p.text_fit(slide.x + inset, slide.y + inset, sz, &txt.title, 0xff161821, max_w, Weight::Bold);
        for (i, line) in txt.body.lines().enumerate() {
            let y = slide.y + inset + sz + 8 + i as i32 * (body_sz + 6);
            if y + body_sz > slide.b() { break; }
            p.text_fit(slide.x + inset, y, body_sz, line, 0xff202333, max_w, Weight::Regular);
        }
        p.set_clip_dev(clip);
        self.exit_box = Rect::new(r.r() - 90, r.b() - 25, 82, 20);
        ui::button(p, self.exit_box, "Esci (Esc)", false, th);
        p.text_fit(r.x + 10, r.b() - 23, th.fs, &format!("{} / {}   ← →", self.current + 1, self.slides.len()), 0xffeeeeee,
            (r.w - 105).max(1), Weight::Regular);
    }

    fn draw_field(&self, cx: &Ctx, p: &mut Painter, r: Rect, field: Field, focus: bool) {
        let th = cx.th;
        p.fill(r, if self.field == field && focus { th.accent } else { th.sep });
        let inside = Rect::new(r.x + 1, r.y + 1, (r.w - 2).max(1), (r.h - 2).max(1));
        p.fill(inside, th.window);
        let s = if field == Field::Title { &self.slides[self.current].title } else { &self.slides[self.current].body };
        let editing = self.field == field && focus;
        let cursor = self.cursor.min(s.len());
        let current_line = if editing { s[..cursor].bytes().filter(|&b| b == b'\n').count() } else { 0 };
        let line_height = th.fs + 5;
        let visible = ((r.h - 8) / line_height).max(1) as usize;
        let first = (current_line + 1).saturating_sub(visible);
        let clip = p.clip_to(inside);
        let mut start = 0;
        for (i, line) in s.split('\n').enumerate() {
            let end = start + line.len();
            if i >= first && i - first < visible {
                let x = r.x + 6;
                let y = r.y + 4 + (i - first) as i32 * line_height;
                let active = editing && i == current_line;
                let col = if active { cursor - start } else { 0 };
                let pre = &line[..col];
                let room = (r.w - 11).max(1);
                let shift = if active { (p.text_w(th.fs, pre) - room + 2).max(0) } else { 0 };
                p.text(x - shift, y, th.fs, line, th.text);
                if active && (cx.now_ms / 530) % 2 == 0 {
                    let caret = x - shift + p.text_w(th.fs, pre);
                    p.fill(Rect::new(caret, y, 1, th.fs), th.text);
                }
            }
            start = end + 1;
        }
        p.set_clip_dev(clip);
    }
}

impl App for Scena {
    fn kind(&self) -> AppKind { AppKind::Scena }

    fn title(&self, fs: &Fs) -> String {
        let name = self.saved.or(self.source).and_then(|id| fs.get(id))
            .map_or("Senza titolo", |n| n.name.as_str());
        format!("Scena · {name}{}", if self.dirty { " *" } else { "" })
    }

    fn size(&self) -> (i32, i32) { (820, 540) }
    fn min_size(&self) -> (i32, i32) { (320, 220) }
    fn typing(&self) -> bool { !self.present && !self.read_failed }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        self.rows.clear();
        if self.present {
            self.draw_present(cx, p, r);
            return;
        }
        let th = cx.th;
        p.fill(r, th.window);
        let w = ((r.w - 24) / 4).max(1);
        for (i, (name, id)) in [("+ Slide", ADD), ("Elimina", REMOVE), ("Presenta", PRESENT), ("Salva copia", SAVE)].into_iter().enumerate() {
            let rect = Rect::new(r.x + 8 + i as i32 * w, r.y + 8, (w - 4).max(1), 26);
            self.tools[i] = (rect, id);
            if !self.read_failed { ui::button(p, rect, name, id == PRESENT, th); }
        }
        if self.read_failed {
            p.text_fit(r.x + 12, r.y + 24, th.fs, "Impossibile aprire questa presentazione.", th.text, r.w - 24, Weight::Bold);
            p.text_fit(r.x + 12, r.y + 48, th.fs, IMPORT_ERROR, th.text, r.w - 24, Weight::Regular);
            return;
        }
        let nav_width = (r.w / 4).clamp(68, 210);
        let avail = ((r.h - 70) / 30).max(1) as usize;
        let start = (self.current + 1).saturating_sub(avail);
        for (i, s) in self.slides.iter().enumerate().skip(start).take(avail) {
            let rect = Rect::new(r.x + 8, r.y + 47 + (i - start) as i32 * 30, nav_width - 8, 24);
            self.rows.push((rect, i));
            if i == self.current {
                p.fill(rect, th.sep);
            }
            let name = if s.title.is_empty() { "Vuota" } else { &s.title };
            p.text_fit(rect.x + 4, rect.y + 4, th.fs, &format!("{}  {name}", i + 1), th.text, rect.w - 8, Weight::Regular);
        }
        let x = r.x + nav_width + 12;
        let width = (r.r() - x - 12).max(1);
        p.text_fit(x, r.y + 46, th.fs, "Titolo", th.text, width, Weight::Bold);
        self.title_box = Rect::new(x, r.y + 65, width, th.fs + 11);
        let body_y = self.title_box.b() + 12;
        p.text_fit(x, body_y, th.fs, "Testo", th.text, width, Weight::Bold);
        self.body_box = Rect::new(x, body_y + 19, width, (r.b() - body_y - 51).max(1));
        self.draw_field(cx, p, self.title_box, Field::Title, focus);
        self.draw_field(cx, p, self.body_box, Field::Body, focus);
        p.text_fit(r.x + 10, r.b() - 22, th.fs, self.notice, th.text, (r.w - 20).max(1), Weight::Regular);
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if self.present {
            if self.exit_box.contains(x, y) { self.present = false; }
            else { self.select(self.current + 1); }
            return;
        }
        if self.read_failed { return; }
        if let Some((_, id)) = self.tools.iter().find(|(r, _)| r.contains(x, y)).copied() {
            self.act(cx, id);
        } else if let Some((_, i)) = self.rows.iter().find(|(r, _)| r.contains(x, y)).copied() {
            self.select(i);
        } else if self.title_box.contains(x, y) {
            self.focus(Field::Title);
        } else if self.body_box.contains(x, y) {
            self.focus(Field::Body);
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if !self.present && !self.read_failed && (self.title_box.contains(x, y) || self.body_box.contains(x, y)) {
            Cursor::Text
        } else { Cursor::Arrow }
    }

    fn key(&mut self, cx: &mut Ctx, key: Key, mods: Mods) -> bool {
        if self.read_failed { return false; }
        if self.present {
            match key {
                Key::Esc | Key::F(5) => self.present = false,
                Key::Right | Key::Down | Key::PgDn | Key::Enter | Key::Char(' ') => self.select(self.current + 1),
                Key::Left | Key::Up | Key::PgUp | Key::Backspace => self.select(self.current.saturating_sub(1)),
                Key::Home => self.select(0),
                Key::End => self.select(self.slides.len() - 1),
                _ => return false,
            }
            return true;
        }
        if mods.cmd() {
            return match key {
                Key::Char('s' | 'S') => { self.act(cx, SAVE); true }
                Key::Enter => { self.act(cx, ADD); true }
                _ => false,
            };
        }
        match key {
            Key::F(5) => self.act(cx, PRESENT),
            Key::PgUp => self.select(self.current.saturating_sub(1)),
            Key::PgDn => self.select(self.current + 1),
            Key::Tab => self.focus(if self.field == Field::Title { Field::Body } else { Field::Title }),
            Key::Esc if self.confirm_remove.take().is_some() => self.notice = "Eliminazione annullata.",
            Key::Enter if self.field == Field::Title => self.focus(Field::Body),
            Key::Enter => self.insert('\n'),
            Key::Char(c) if !c.is_control() && !mods.alt => self.insert(c),
            Key::Left => self.cursor = self.previous(),
            Key::Right => self.cursor = self.next(),
            Key::Up if self.field == Field::Body => self.vertical(false),
            Key::Down if self.field == Field::Body => self.vertical(true),
            Key::Home => self.cursor = self.text()[..self.cursor].rfind('\n').map_or(0, |i| i + 1),
            Key::End => self.cursor += self.text()[self.cursor..].find('\n').unwrap_or(self.text().len() - self.cursor),
            Key::Backspace | Key::Delete => {
                let (a, b) = if key == Key::Backspace { (self.previous(), self.cursor) } else { (self.cursor, self.next()) };
                if a != b {
                    self.text_mut().replace_range(a..b, "");
                    self.cursor = a;
                    self.dirty = true;
                    self.confirm_remove = None;
                }
            }
            _ => return false,
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let editing = !self.read_failed && !self.present;
        vec![
            ("File", vec![MenuItem::new("Salva copia PPTX", "Ctrl S", SAVE).enabled(editing)]),
            ("Diapositiva", vec![
                MenuItem::new("Aggiungi", "Ctrl Invio", ADD).enabled(editing && self.slides.len() < MAX_SLIDES),
                MenuItem::new("Elimina…", "", REMOVE).enabled(editing && self.slides.len() > 1),
                MenuItem::new("Presenta", "F5", PRESENT).enabled(editing),
            ]),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) { self.act(cx, id); }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if self.read_failed && self.notice != "" {
            cx.reqs.push(Req::Notify { app: AppKind::Scena, title: "PPTX non aperto".into(), body: IMPORT_ERROR.into() });
            // Il pannello conserva comunque IMPORT_ERROR durante il disegno.
            self.notice = "";
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textual_presentation_round_trips_unicode_blank_slides_and_delimiters() {
        let slides = vec![
            Slide { title: "È scena & luce".into(), body: "caffè\n---\n\n≤ & <".into() },
            Slide::default(),
            Slide { title: " fine ".into(), body: " Corpo  ".into() },
        ];
        let bytes = package(&slides).unwrap();
        let out = unpack(&bytes).unwrap();
        assert_eq!(out.len(), 3);
        for (a, b) in slides.iter().zip(&out) {
            assert_eq!(a.title, b.title);
            assert_eq!(a.body, b.body);
        }
        assert!(unpack(&bytes[..100]).is_none());
    }

    #[test]
    fn delete_requires_confirmation_and_keeps_a_slide() {
        let mut scene = Scena::new(&Fs::new(), None);
        scene.remove();
        assert_eq!(scene.slides.len(), 1);
        scene.add();
        scene.remove();
        assert_eq!(scene.slides.len(), 2);
        scene.select(0);
        scene.remove();
        assert_eq!(scene.slides.len(), 2);
        scene.remove();
        assert_eq!(scene.slides.len(), 1);
        assert_eq!(scene.current, 0);
        assert!(scene.dirty);
    }
}
