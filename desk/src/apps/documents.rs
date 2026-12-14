//! Carta: editor nativo, stili di paragrafo e interruzioni strutturali.
//! Formato nativo (`Kind::Rich`): una riga per paragrafo; il primo carattere codifica lo stile (`Fmt + 0x40`).
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use haiku_office::rich::{read_docx_fmt, read_odt_fmt, write_docx_fmt, write_odt_fmt, BreakBefore, Fmt, CENTER, RIGHT};
use haiku_office::zip;

const CODE: u32 = 0x40;

/// Testo ricco in formato nativo.
pub fn encode(lines: &[String], fmts: &[Fmt]) -> String {
    let mut s = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            s.push('\n');
        }
        let f = fmts.get(i).map_or(0, |f| f.0);
        s.push(char::from_u32(CODE + f as u32).unwrap_or('@'));
        s.push_str(l);
    }
    s
}

pub fn decode(text: &str) -> (Vec<String>, Vec<Fmt>) {
    let (mut lines, mut fmts) = (Vec::new(), Vec::new());
    for piece in text.split('\n') {
        let mut cs = piece.chars();
        let code = cs.next().map_or(0, |c| (c as u32).saturating_sub(CODE).min(255) as u8);
        lines.push(String::from(cs.as_str()));
        fmts.push(Fmt(code));
    }
    if lines.is_empty() {
        lines.push(String::new());
        fmts.push(Fmt(0));
    }
    (lines, fmts)
}

/// Pacchetto docx (o odt) del testo. None se non entra nei buffer.
pub fn package(lines: &[String], fmts: &[Fmt], odt: bool) -> Option<Vec<u8>> {
    let text = lines.join("\n");
    let f: Vec<u8> = fmts.iter().map(|f| f.0).collect();
    let cap = text.len() * 8 + lines.len() * 256 + 16 * 1024;
    let mut xml = vec![0u8; cap];
    let mut z = vec![0u8; cap];
    let n = if odt { write_odt_fmt(text.as_bytes(), &f, &mut xml, &mut z) } else { write_docx_fmt(text.as_bytes(), &f, &mut xml, &mut z) }.ok()?;
    z.truncate(n);
    Some(z)
}

/// Legge un docx o un odt esportato o ricevuto. None se il file non è leggibile.
pub fn unpack(data: &[u8], odt: bool) -> Option<(Vec<String>, Vec<Fmt>)> {
    const CAP: usize = 256 * 1024;
    let mut xml = vec![0u8; CAP];
    let mut out = vec![0u8; CAP];
    let mut fm = vec![0u8; CAP];
    let (k, lines) = if odt {
        let d = zip::extract(data, b"content.xml", &mut xml).ok()?;
        read_odt_fmt(&xml[..d], &mut out, &mut fm).ok()?
    } else {
        let d = zip::extract(data, b"word/document.xml", &mut xml).ok()?;
        read_docx_fmt(&xml[..d], &mut out, &mut fm).ok()?
    };
    let text = core::str::from_utf8(&out[..k]).ok()?;
    let mut lines_out: Vec<String> = text.split('\n').map(String::from).collect();
    lines_out.truncate(lines.max(1));
    let fmts: Vec<Fmt> = (0..lines_out.len()).map(|i| Fmt(fm[i])).collect();
    Some((lines_out, fmts))
}

/// Nome senza estensione.
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

fn size_of(th: &crate::theme::Theme, f: Fmt) -> i32 {
    match f.heading() {
        1 => th.fs * 2,
        2 => th.fs * 3 / 2,
        3 => th.fs * 5 / 4,
        _ => th.fs,
    }
}

// Pulsanti della barra: (etichetta, id).
const STYLE: u8 = 12;
const BREAKS: u8 = 13;
const FORMAT: u8 = 14;
const PAGE: u8 = 15;
const SECTION_NEXT: u8 = 16;
const SECTION_CONT: u8 = 17;
const CLEAR_BREAK: u8 = 18;

const STYLE_MENU: &[(&str, u8)] = &[("Corpo", 1), ("Titolo 1", 2), ("Titolo 2", 3), ("Titolo 3", 4)];
const BREAK_MENU: &[(&str, u8)] = &[
    ("Interruzione di pagina", PAGE), ("Sezione · pagina successiva", SECTION_NEXT),
    ("Sezione · continua", SECTION_CONT), ("Rimuovi interruzione", CLEAR_BREAK),
];

#[derive(Clone, Copy)]
struct Visual {
    row: usize,
    start: usize,
    end: usize,
    page: usize,
    section: usize,
    y: i32,
    h: i32,
    x: i32,
}

fn a4(w: i32, h: i32) -> (i32, i32) {
    let w = w.min(h * 210 / 297).max(1);
    (w, (w * 297 + 105) / 210)
}


pub struct Documents {
    pub file: Option<Id>,
    lines: Vec<String>,
    fmts: Vec<Fmt>,
    row: usize,
    col: usize,
    pub dirty: bool,
    page: usize,
    pages: usize,
    follow: bool,
    geo: Vec<Visual>,
    tool: Vec<(Rect, u8)>,
    overlay: Vec<(Rect, u8)>,
    popup: Option<(u8, i32)>,
    inspector: bool,
    page_w: i32,
    page_text: Rect,
}

impl Documents {
    pub fn new(fs: &Fs, file: Option<Id>) -> Documents {
        let node = file.and_then(|f| fs.get(f));
        let (lines, fmts) = match node.map(|n| (&n.kind, n.name.as_str())) {
            Some((Kind::Rich(t), _)) => decode(t),
            Some((Kind::Office(d), name)) => unpack(d, name.ends_with(".odt")).unwrap_or((vec![String::new()], vec![Fmt(0)])),
            _ => (vec![String::new()], vec![Fmt(0)]),
        };
        Documents { file, lines, fmts, row: 0, col: 0, dirty: false, page: 0, pages: 1, follow: true, geo: Vec::new(), tool: Vec::new(), overlay: Vec::new(), popup: None, inspector: false, page_w: 0, page_text: Rect::new(0, 0, 0, 0) }
    }

    fn byte(s: &str, c: usize) -> usize {
        s.char_indices().nth(c).map_or(s.len(), |(b, _)| b)
    }

    fn len(&self, r: usize) -> usize {
        self.lines[r].chars().count()
    }

    fn insert(&mut self, c: char) {
        let b = Self::byte(&self.lines[self.row], self.col);
        self.lines[self.row].insert(b, c);
        self.col += 1;
        self.dirty = true;
    }

    fn split(&mut self, kind: BreakBefore) {
        let b = Self::byte(&self.lines[self.row], self.col);
        let rest = self.lines[self.row].split_off(b);
        let f = self.fmts[self.row];
        let f = if f.heading() > 0 { Fmt::new(0, f.align(), false, false) } else { f };
        self.lines.insert(self.row + 1, rest);
        self.fmts.insert(self.row + 1, f.with_break(kind));
        self.row += 1;
        self.col = 0;
        self.follow = true;
        self.dirty = true;
    }

    fn remove_break(&mut self, row: usize) -> bool {
        let f = self.fmts[row];
        if f.break_before() == BreakBefore::None { return false; }
        self.fmts[row] = f.with_break(BreakBefore::None);
        self.dirty = true;
        true
    }

    fn save_error(cx: &mut Ctx, message: &str) {
        cx.reqs.push(Req::Notify { app: AppKind::Documents, title: "Carta".into(), body: message.into() });
    }

    /// Applica uno stile alla riga corrente (id dei pulsanti della barra).
    fn apply(&mut self, cx: &mut Ctx, id: u8) {
        let f = self.fmts[self.row];
        let (h, a, b, it) = (f.heading(), f.align(), f.bold(), f.italic());
        let new = match id {
            1 => Fmt::new(0, a, b, it),
            2..=4 => Fmt::new(if h == id - 1 { 0 } else { id - 1 }, a, b, it),
            5 => Fmt::new(h, a, !b, it),
            6 => Fmt::new(h, a, b, !it),
            7..=10 => Fmt::new(h, id - 7, b, it),
            11 => { self.save(cx); return; }
            FORMAT => { self.inspector = !self.inspector; return; }
            PAGE => { self.split(BreakBefore::Page); return; }
            SECTION_NEXT => { self.split(BreakBefore::SectionNext); return; }
            SECTION_CONT => { self.split(BreakBefore::SectionContinuous); return; }
            CLEAR_BREAK => { self.remove_break(self.row); return; }
            _ => return,
        }.with_break(f.break_before());
        self.fmts[self.row] = new;
        self.follow = true;
        self.dirty = true;
    }

    pub fn save(&mut self, cx: &mut Ctx) {
        let text = encode(&self.lines, &self.fmts);
        // Un file Word/ODT aperto si salva come nuovo documento .hdoc, senza sovrascriverlo.
        let own = self.file.filter(|&f| cx.fs.exists(f) && matches!(cx.fs.node(f).kind, Kind::Rich(_)));
        let name = match own {
            Some(f) => cx.fs.node(f).name.clone(),
            None => {
                let base = self.file.filter(|&f| cx.fs.exists(f)).map_or("Senza titolo".into(), |f| String::from(stem(&cx.fs.node(f).name)));
                cx.fs.free_name(cx.fs.docs, &format!("{}.hdoc", base))
            }
        };
        if cx.office_store.is_some_and(|write| !write(&name, text.as_bytes(), own.is_some())) {
            Self::save_error(cx, "Salvataggio su disco non riuscito. Le modifiche restano nella finestra.");
            return;
        }
        let f = own.unwrap_or_else(|| {
            let docs = cx.fs.docs;
            let f = cx.fs.add(docs, &name, Kind::Rich(String::new()), 0, cx.now_min);
            self.file = Some(f);
            f
        });
        let node = cx.fs.node_mut(f);
        node.size = text.len() as u64;
        node.mtime = cx.now_min;
        node.kind = Kind::Rich(text);
        self.dirty = false;
    }

    /// Esporta come nuovo file docx o odt nella cartella Documenti.
    fn export(&mut self, cx: &mut Ctx, odt: bool) {
        if odt && self.fmts.iter().any(|f| f.break_before().section()) {
            Self::save_error(cx, "ODT non conserva ancora le sezioni: salva in .hdoc o esporta in DOCX.");
            return;
        }
        let Some(data) = package(&self.lines, &self.fmts, odt) else {
            Self::save_error(cx, "Esportazione non riuscita. Il documento originale è invariato.");
            return;
        };
        let base = self.file.filter(|&f| cx.fs.exists(f)).map_or("Senza titolo".into(), |f| String::from(stem(&cx.fs.node(f).name)));
        let ext = if odt { "odt" } else { "docx" };
        let n = cx.fs.free_name(cx.fs.docs, &format!("{}.{}", base, ext));
        if cx.office_store.is_some_and(|write| !write(&n, &data, false)) {
            Self::save_error(cx, "Impossibile scrivere il file esportato su disco.");
            return;
        }
        let docs = cx.fs.docs;
        let size = data.len() as u64;
        cx.fs.add(docs, &n, Kind::Office(data), size, cx.now_min);
    }

    fn points(th: &crate::theme::Theme, f: Fmt, page_w: i32) -> i32 {
        (size_of(th, f) * page_w / 460).max(7)
    }

    /// Avvolge in corrispondenza di parole (o caratteri UTF-8 per parole lunghe).
    /// Ogni riga visuale è una vista sul paragrafo, non nuova formattazione.
    fn wrap(p: &mut Painter, s: &str, from: usize, cap: i32, size: i32, wt: Weight) -> usize {
        let mut end = from;
        let mut space = from;
        for (off, ch) in s[from..].char_indices() {
            let at = from + off + ch.len_utf8();
            if end != from && p.text_w_ex(size, &s[from..at], Face::Ui, wt) > cap {
                return if space > from { space } else { end };
            }
            end = at;
            if ch.is_whitespace() { space = at; }
        }
        end
    }

    fn layout(&self, p: &mut Painter, th: &crate::theme::Theme, region: Rect) -> Vec<Visual> {
        let mut lines = Vec::new();
        let (mut y, mut page, mut section) = (0, 0, 1);
        for (row, s) in self.lines.iter().enumerate() {
            let f = self.fmts[row];
            let br = f.break_before();
            if row > 0 {
                if br.section() { section += 1; }
                if br.new_page() {
                    page += 1;
                    y = 0;
                }
            }
            let size = Self::points(th, f, self.page_w);
            let wt = if f.heading() > 0 || f.bold() { Weight::Bold } else { Weight::Regular };
            let h = size + size / 3 + 2;
            let mut start = 0;
            loop {
                let end = Self::wrap(p, s, start, region.w, size, wt);
                if y > 0 && y + h > region.h {
                    page += 1;
                    y = 0;
                }
                let width = p.text_w_ex(size, &s[start..end], Face::Ui, wt);
                let x = region.x + match f.align() {
                    CENTER => ((region.w - width) / 2).max(0),
                    RIGHT => (region.w - width).max(0),
                    _ => 0,
                };
                lines.push(Visual { row, start, end, page, section, y: region.y + y, h, x });
                y += h;
                if end >= s.len() { break; }
                start = end;
            }
        }
        lines
    }

}

impl App for Documents {
    fn kind(&self) -> AppKind {
        AppKind::Documents
    }
    fn title(&self, fs: &Fs) -> String {
        let n = self.file.filter(|&f| fs.exists(f)).map(|f| fs.node(f).name.clone()).unwrap_or_else(|| "Senza titolo".into());
        if self.dirty {
            format!("{} — modificato", n)
        } else {
            n
        }
    }
    fn size(&self) -> (i32, i32) {
        (920, 560)
    }
    fn typing(&self) -> bool {
        true
    }
    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.tool.clear();
        let f = self.fmts[self.row];
        let on = |id: u8| match id {
            1 => f.heading() == 0,
            2..=4 => f.heading() == id - 1,
            5 => f.bold(),
            6 => f.italic(),
            7..=10 => f.align() == id - 7,
            _ => false,
        };
        let style = match f.heading() { 1 => "Titolo 1", 2 => "Titolo 2", 3 => "Titolo 3", _ => "Corpo" };
        // Comandi diretti come in Pages; i gruppi non diventano schede.
        let tools = [(STYLE, style, 76), (5, "B", 24), (6, "I", 24),
                     (BREAKS, "Interruzioni", 112), (FORMAT, "Formato", 73), (11, "Salva", 55)];
        let total: i32 = tools.iter().map(|t| t.2 + 5).sum();
        let compact = r.w < total + 12;
        let mut x = if compact { r.x + 6 } else { r.x + (r.w - total) / 2 };
        for (id, label, w) in tools {
            // Le interruzioni restano visibili anche in finestre strette.
            if compact && matches!(id, 5 | 6 | 11) { continue; }
            let w = if compact { w.min((r.w - 24).max(1) / 3) } else { w };
            if x + w > r.r() { break; }
            let rect = Rect::new(x, r.y + (r.h - 26) / 2, w, 26);
            ui::button(p, rect, label, on(id) || self.popup.is_some_and(|(k, _)| k == id)
                || (id == FORMAT && self.inspector), &th);
            self.tool.push((rect, id));
            x += w + 5;
        }
    }
    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(r, id)) = self.tool.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        if matches!(id, STYLE | BREAKS) {
            self.popup = if self.popup.is_some_and(|(k, _)| k == id) { None } else { Some((id, r.x)) };
        } else {
            self.popup = None;
            self.apply(cx, id);
        }
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = *cx.th;
        self.overlay.clear();
        p.fill(r, if th.dark { rgb(0x2A2A2E) } else { rgb(0xE6E6EA) });
        let panel_w = if self.inspector && r.w >= 620 { 187 } else { 0 };
        let viewport = Rect::new(r.x, r.y, (r.w - panel_w).max(1), r.h);
        let footer = 22;
        let (pw, ph) = a4((viewport.w - 22).max(1), (viewport.h - footer - 16).max(1));
        self.page_w = pw;
        let page = Rect::new(viewport.x + (viewport.w - pw) / 2, viewport.y + 8, pw, ph);
        let margin = (pw / 10).max(1);
        let region = Rect::new(page.x + margin, page.y + margin, (pw - margin * 2).max(1), (ph - margin * 2).max(1));
        p.shadow(page, 4, 12, 3, th.shadow);
        p.rrect(page, 3, rgb(0xFFFFFF));
        let layout = self.layout(p, &th, region);
        let caret = Self::byte(&self.lines[self.row], self.col);
        let active = layout.iter().find(|v| v.row == self.row && v.start <= caret &&
            (caret < v.end || v.end == self.lines[self.row].len()));
        self.pages = layout.last().map_or(1, |v| v.page + 1);
        self.page = if self.follow { active.map_or(0, |v| v.page) } else { self.page.min(self.pages - 1) };
        let section = active.filter(|v| v.page == self.page).or_else(|| layout.iter().find(|v| v.page == self.page)).map_or(1, |v| v.section);
        self.geo = layout.into_iter().filter(|v| v.page == self.page).collect();
        self.page_text = region;
        let clip = p.clip_to(region);
        for v in &self.geo {
            let f = self.fmts[v.row];
            let size = Self::points(&th, f, self.page_w);
            let wt = if f.heading() > 0 || f.bold() { Weight::Bold } else { Weight::Regular };
            let s = &self.lines[v.row];
            p.slant = if f.italic() { 200 } else { 0 };
            p.text_ex(v.x, v.y, size, &s[v.start..v.end], rgb(0x102139), Face::Ui, wt);
            p.slant = 0;
            if focus && v.row == self.row && v.start <= caret && (caret < v.end || v.end == s.len())
                && (cx.now_ms / 530) % 2 == 0 {
                let w = p.text_w_ex(size, &s[v.start..caret], Face::Ui, wt);
                p.fill(Rect::new(v.x + w, v.y, 2, size), th.accent);
            }
        }
        p.restore(clip);
        let st = format!("Pagina {} di {}   ·   Sezione {}   ·   A4", self.page + 1, self.pages, section);
        p.text(r.x + 8, r.b() - th.fs_small - 6, th.fs_small, &st, th.text2);
        if panel_w != 0 {
            let panel = Rect::new(viewport.r(), r.y, panel_w, r.h);
            p.fill(panel, th.toolbar);
            p.fill(Rect::new(panel.x, panel.y, 1, panel.h), th.sep);
            p.text(panel.x + 12, panel.y + 12, th.fs, "Formato", th.text);
            let f = self.fmts[self.row];
            p.text(panel.x + 12, panel.y + 38, th.fs_small, "Stile di paragrafo", th.text2);
            let rect = Rect::new(panel.x + 12, panel.y + 55, panel_w - 24, 26);
            ui::button(p, rect, STYLE_MENU[f.heading() as usize].0, false, &th);
            self.overlay.push((rect, STYLE));
            p.text(panel.x + 12, panel.y + 95, th.fs_small, "Allineamento", th.text2);
            for (i, label) in ["SX", "CT", "DX"].into_iter().enumerate() {
                let rect = Rect::new(panel.x + 12 + i as i32 * 51, panel.y + 113, 48, 25);
                ui::button(p, rect, label, f.align() == i as u8, &th);
                self.overlay.push((rect, 7 + i as u8));
            }
            let br = match f.break_before() {
                BreakBefore::None => "Nessuna",
                BreakBefore::Page => "Pagina",
                BreakBefore::SectionNext => "Sezione · pagina successiva",
                BreakBefore::SectionContinuous => "Sezione · continua",
            };
            p.text(panel.x + 12, panel.y + 155, th.fs_small, "Interruzione prima", th.text2);
            p.text(panel.x + 12, panel.y + 173, th.fs_small, br, th.text);
        }
        if let Some((kind, anchor)) = self.popup {
            self.overlay.clear(); // menu modale locale, non fa clic attraverso al foglio
            let choices = if kind == STYLE { STYLE_MENU } else { BREAK_MENU };
            let w = r.w.min(236);
            let x = anchor.clamp(r.x, r.r() - w);
            let h = 26;
            let q = Rect::new(x, r.y + 2, w, h * choices.len() as i32 + 8);
            p.shadow(q, 4, 12, 4, th.shadow);
            p.rrect(q, 5, th.window);
            for (i, &(label, id)) in choices.iter().enumerate() {
                let row = Rect::new(x + 4, q.y + 4 + i as i32 * h, (w - 8).max(1), h);
                let active = kind == STYLE && self.fmts[self.row].heading() as usize == i;
                if active { p.rrect(row, 4, th.sel_soft); }
                let color = if id == CLEAR_BREAK && self.fmts[self.row].break_before() == BreakBefore::None { th.text3 } else { th.text };
                p.text(row.x + 7, row.y + (h - th.fs_small) / 2, th.fs_small, label, color);
                self.overlay.push((row, id));
            }
        }
    }
    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if self.page_text.contains(x, y) && self.popup.is_none() { Cursor::Text } else { Cursor::Arrow }
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        if let Some(&(_, id)) = self.overlay.iter().find(|(q, _)| q.contains(x, y)) {
            self.popup = if id == STYLE { Some((STYLE, x)) } else { None };
            if id != STYLE { self.apply(cx, id); }
            return;
        }
        if self.popup.take().is_some() || !self.page_text.contains(x, y) { return; }
        let Some(v) = self.geo.iter().rev().find(|v| y >= v.y).or(self.geo.first()) else { return; };
        self.row = v.row;
        let f = self.fmts[v.row];
        let avg = (Self::points(cx.th, f, self.page_w) * 55 / 100).max(1);
        let s = &self.lines[v.row];
        let col0 = s[..v.start].chars().count();
        let visible = s[v.start..v.end].chars().count();
        self.col = col0 + (((x - v.x) / avg).max(0) as usize).min(visible);
        self.follow = true;
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        if d != 0 {
            self.page = (self.page as i32 - d.signum()).clamp(0, self.pages as i32 - 1) as usize;
            self.follow = false;
        }
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if k == Key::Esc && self.popup.take().is_some() { return true; }
        if matches!(k, Key::PgUp | Key::PgDn) {
            self.page = if k == Key::PgUp { self.page.saturating_sub(1) } else { (self.page + 1).min(self.pages - 1) };
            self.follow = false;
            return true;
        }
        self.follow = true;
        self.popup = None;
        if m.cmd() {
            return match k {
                Key::Enter if m.shift => { self.apply(cx, SECTION_NEXT); true }
                Key::Enter => { self.apply(cx, PAGE); true }
                Key::Char('s') => {
                    self.save(cx);
                    true
                }
                Key::Char('b') => {
                    self.apply(cx, 5);
                    true
                }
                Key::Char('i') => {
                    self.apply(cx, 6);
                    true
                }
                _ => false,
            };
        }
        match k {
            Key::Char(c) => self.insert(c),
            Key::Tab => {
                for _ in 0..4 {
                    self.insert(' ');
                }
            }
            Key::Enter => self.split(BreakBefore::None),
            Key::Backspace => {
                if self.col > 0 {
                    let b = Self::byte(&self.lines[self.row], self.col - 1);
                    self.lines[self.row].remove(b);
                    self.col -= 1;
                } else if self.row > 0 && !self.remove_break(self.row) {
                    let l = self.lines.remove(self.row);
                    self.fmts.remove(self.row);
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
                } else if self.row + 1 < self.lines.len() && !self.remove_break(self.row + 1) {
                    let l = self.lines.remove(self.row + 1);
                    self.fmts.remove(self.row + 1);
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
        let f = self.fmts[self.row];
        vec![
            (
                "Archivio",
                vec![
                    MenuItem::new("Nuovo", "Ctrl N", 800),
                    MenuItem::new("Salva", "Ctrl S", 801),
                    MenuItem::new("Esporta come Word (.docx)", "", 808),
                    MenuItem::new("Esporta come OpenDocument (.odt)", "", 809),
                ],
            ),
            (
                "Inserisci",
                vec![
                    MenuItem::new("Interruzione di pagina", "Ctrl Invio", 811),
                    MenuItem::new("Sezione · pagina successiva", "Ctrl Maiusc Invio", 812),
                    MenuItem::new("Sezione · continua", "", 813),
                    MenuItem::new("Rimuovi interruzione", "", 814),
                ],
            ),
            (
                "Formato",
                vec![
                    MenuItem::new("Testo normale", "", 802).on(f.heading() == 0),
                    MenuItem::new("Titolo 1", "", 803).on(f.heading() == 1),
                    MenuItem::new("Titolo 2", "", 804).on(f.heading() == 2),
                    MenuItem::new("Titolo 3", "", 805).on(f.heading() == 3),
                    MenuItem::new("Grassetto", "Ctrl B", 806).on(f.bold()),
                    MenuItem::new("Corsivo", "Ctrl I", 807).on(f.italic()),
                    MenuItem::new("Ispettore Formato", "", 810).on(self.inspector),
                ],
            ),
        ]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            800 => cx.reqs.push(Req::Launch(AppKind::Documents)),
            801 => self.save(cx),
            808 => self.export(cx, false),
            809 => self.export(cx, true),
            810 => self.apply(cx, FORMAT),
            811 => self.apply(cx, PAGE),
            812 => self.apply(cx, SECTION_NEXT),
            813 => self.apply(cx, SECTION_CONT),
            814 => self.apply(cx, CLEAR_BREAK),
            802..=807 => self.apply(cx, (id - 801) as u8),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interruzioni_via_scrivania_salva_e_riapri() {
        use crate::Desk;
        let mut d = Desk::new(1080, 800, 256);
        let id = d.open(AppKind::Documents, None);
        d.settle();
        for ch in "Capitolo ès".chars() { d.key(Key::Char(ch), Mods::NONE); }
        d.key(Key::Left, Mods::NONE); // divide accanto a una lettera UTF-8
        d.key(Key::Enter, Mods::CMD);
        d.key(Key::End, Mods::NONE);
        d.key(Key::Enter, Mods { shift: true, ..Mods::CMD });
        for ch in "Appendice".chars() { d.key(Key::Char(ch), Mods::NONE); }
        d.key(Key::Char('s'), Mods::CMD);

        let file = d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").unwrap();
        let a = Documents::new(&d.fs, Some(file));
        assert_eq!(a.lines, ["Capitolo è", "s", "Appendice"]);
        let stored: Vec<_> = a.fmts.iter().map(|f| f.break_before()).collect();
        assert_eq!(stored, [BreakBefore::None, BreakBefore::Page, BreakBefore::SectionNext]);
        let w = d.w as usize;
        let mut frame = vec![0u32; w * d.h as usize];
        d.frame(&mut frame, w);
        assert!(d.app_of(id).is_some());
        // Il primo Backspace toglie l'interruzione, non fonde i paragrafi.
        d.key(Key::Home, Mods::NONE);
        d.key(Key::Backspace, Mods::NONE);
        d.key(Key::Char('s'), Mods::CMD);
        let a = Documents::new(&d.fs, Some(file));
        assert_eq!(a.lines, ["Capitolo è", "s", "Appendice"]);
        assert_eq!(a.fmts[2].break_before(), BreakBefore::None);
    }

    #[test]
    fn pagine_a4_e_continua_non_incrementa_la_pagina() {
        use crate::{config::Config, theme::Theme};
        let fs = Fs::new();
        let mut d = Documents::new(&fs, None);
        d.lines = ["I", "II", "III", "IV"].map(String::from).to_vec();
        d.fmts = [BreakBefore::None, BreakBefore::Page, BreakBefore::SectionContinuous, BreakBefore::SectionNext]
            .map(|x| Fmt(0).with_break(x)).to_vec();
        d.page_w = 420;
        assert_eq!(a4(420, 800), (420, 594));
        let th = Theme::new(&Config::reference(), 10, 800);
        let mut px = [0; 1];
        let mut p = Painter::new(&mut px, 1, 1, 1, 256, None);
        let v = d.layout(&mut p, &th, Rect::new(0, 0, 336, 490));
        assert_eq!(v.iter().map(|l| (l.page, l.section)).collect::<Vec<_>>(), [(0,1),(1,1),(1,2),(2,3)]);
    }

    #[test]
    fn errore_disco_non_finge_un_salvataggio() {
        let mut d = crate::Desk::new(1080, 800, 256);
        d.office_store = Some(|_, _, _| false);
        d.open(AppKind::Documents, None);
        d.settle();
        d.key(Key::Char('a'), Mods::NONE);
        d.key(Key::Char('s'), Mods::CMD);
        assert!(d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").is_none());
        d.office_store = Some(|n, b, replace| n == "Senza titolo.hdoc" && b == b"@a" && !replace);
        d.key(Key::Char('s'), Mods::CMD);
        assert!(d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").is_some());
    }

    #[test]
    fn formato_nativo_andata_e_ritorno() {
        let lines: Vec<String> = ["Titolo", "", "Corpo è"].iter().map(|s| String::from(*s)).collect();
        let fmts = [Fmt::new(1, CENTER, false, false), Fmt::new(0, 0, true, true), Fmt::new(0, RIGHT, false, false)];
        let s = encode(&lines, &fmts);
        let (l2, f2) = decode(&s);
        assert_eq!(l2, lines);
        assert_eq!(f2, fmts.to_vec());
    }

    #[test]
    fn decode_vuoto() {
        let (l, f) = decode("");
        assert_eq!(l, vec![String::new()]);
        assert_eq!(f, vec![Fmt(0)]);
    }

    #[test]
    fn esporta_e_rileggi_docx_e_odt() {
        let lines: Vec<String> = ["Titolo", "Centro grassetto", "Riga & <fine>"].iter().map(|s| String::from(*s)).collect();
        let fmts = [Fmt::new(1, 0, false, false), Fmt::new(0, CENTER, true, false), Fmt::new(0, 0, false, false)];
        for odt in [false, true] {
            let data = package(&lines, &fmts, odt).unwrap();
            let (l2, f2) = unpack(&data, odt).unwrap();
            assert_eq!(l2, lines);
            assert_eq!(f2[0].heading(), 1);
            assert_eq!(f2[1].align(), CENTER);
            assert!(f2[1].bold());
        }
    }
}
