//! Documenti: editor di testo ricco su foglio bianco (titoli, allineamento, grassetto, corsivo).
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
use haiku_office::rich::{read_docx_fmt, read_odt_fmt, write_docx_fmt, write_odt_fmt, Fmt, CENTER, RIGHT};
use haiku_office::zip;

const CODE: u32 = 0x40;

/// Testo ricco in formato nativo.
pub fn encode(lines: &[String], fmts: &[Fmt]) -> String {
    let mut s = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            s.push('\n');
        }
        let f = fmts.get(i).map_or(0, |f| f.0) & 0x3F;
        s.push(char::from_u32(CODE + f as u32).unwrap_or('@'));
        s.push_str(l);
    }
    s
}

pub fn decode(text: &str) -> (Vec<String>, Vec<Fmt>) {
    let (mut lines, mut fmts) = (Vec::new(), Vec::new());
    for piece in text.split('\n') {
        let mut cs = piece.chars();
        let code = cs.next().map_or(0, |c| (c as u32).saturating_sub(CODE).min(63) as u8);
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
    let n = if odt { write_odt_fmt(text.as_bytes(), &f, &[], &mut xml, &mut z) } else { write_docx_fmt(text.as_bytes(), &f, &[], &mut xml, &mut z) }.ok()?;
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
        read_odt_fmt(&xml[..d], &mut out, &mut fm, &mut []).ok()?
    } else {
        let d = zip::extract(data, b"word/document.xml", &mut xml).ok()?;
        read_docx_fmt(&xml[..d], &mut out, &mut fm, &mut []).ok()?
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
const TOOLS: [(&str, u8); 11] = [("Testo", 1), ("Titolo 1", 2), ("Titolo 2", 3), ("Titolo 3", 4), ("B", 5), ("I", 6), ("Sinistra", 7), ("Centro", 8), ("Destra", 9), ("Giustifica", 10), ("Salva", 11)];

pub struct Documents {
    pub file: Option<Id>,
    lines: Vec<String>,
    fmts: Vec<Fmt>,
    row: usize,
    col: usize,
    pub dirty: bool,
    scroll: usize,
    /// Righe visibili nell'ultimo disegno: (riga, y, altezza).
    geo: Vec<(usize, i32, i32)>,
    tool: Vec<(Rect, u8)>,
    /// Bordo sinistro del testo nell'ultimo disegno (per il clic).
    left: i32,
}

impl Documents {
    pub fn new(fs: &Fs, file: Option<Id>) -> Documents {
        let node = file.and_then(|f| fs.get(f));
        let (lines, fmts) = match node.map(|n| (&n.kind, n.name.as_str())) {
            Some((Kind::Rich(t), _)) => decode(t),
            Some((Kind::Office(d), name)) => unpack(d, name.ends_with(".odt")).unwrap_or((vec![String::new()], vec![Fmt(0)])),
            _ => (vec![String::new()], vec![Fmt(0)]),
        };
        Documents { file, lines, fmts, row: 0, col: 0, dirty: false, scroll: 0, geo: Vec::new(), tool: Vec::new(), left: 0 }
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
            11 => {
                self.save(cx);
                return;
            }
            _ => return,
        };
        self.fmts[self.row] = new;
        self.dirty = true;
    }

    pub fn save(&mut self, cx: &mut Ctx) {
        let text = encode(&self.lines, &self.fmts);
        // Un file Word/ODT aperto si salva come nuovo documento .hdoc, senza sovrascriverlo.
        let own = self.file.filter(|&f| cx.fs.exists(f) && matches!(cx.fs.node(f).kind, Kind::Rich(_)));
        let f = match own {
            Some(f) => f,
            None => {
                let base = self.file.filter(|&f| cx.fs.exists(f)).map_or("Senza titolo".into(), |f| String::from(stem(&cx.fs.node(f).name)));
                let n = cx.fs.free_name(cx.fs.docs, &format!("{}.hdoc", base));
                let docs = cx.fs.docs;
                let f = cx.fs.add(docs, &n, Kind::Rich(String::new()), 0, cx.now_min);
                self.file = Some(f);
                f
            }
        };
        let node = cx.fs.node_mut(f);
        node.size = text.len() as u64;
        node.mtime = cx.now_min;
        node.kind = Kind::Rich(text);
        self.dirty = false;
    }

    /// Esporta come nuovo file docx o odt nella cartella Documenti.
    fn export(&mut self, cx: &mut Ctx, odt: bool) {
        let Some(data) = package(&self.lines, &self.fmts, odt) else { return };
        let base = self.file.filter(|&f| cx.fs.exists(f)).map_or("Senza titolo".into(), |f| String::from(stem(&cx.fs.node(f).name)));
        let ext = if odt { "odt" } else { "docx" };
        let n = cx.fs.free_name(cx.fs.docs, &format!("{}.{}", base, ext));
        let docs = cx.fs.docs;
        let size = data.len() as u64;
        cx.fs.add(docs, &n, Kind::Office(data), size, cx.now_min);
    }

    /// Righe visibili a partire da `scroll`, con la posizione in pagina.
    fn layout(&self, th: &crate::theme::Theme, bottom: i32, top: i32) -> Vec<(usize, i32, i32)> {
        let mut out = Vec::new();
        let mut y = top;
        for i in self.scroll..self.lines.len() {
            let size = size_of(th, self.fmts[i]);
            let lh = size + size / 3;
            if y > bottom {
                break;
            }
            out.push((i, y, lh));
            y += lh;
        }
        out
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
        let mut x = r.x + 8;
        for (label, id) in TOOLS {
            let w = label.chars().count() as i32 * th.fs * 6 / 10 + 20;
            let b = Rect::new(x, r.y + (r.h - 26) / 2, w, 26);
            ui::button(p, b, label, on(id), &th);
            self.tool.push((b, id));
            x += w + 6;
        }
    }
    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(_, id)) = self.tool.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        self.apply(cx, id);
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x2A2A2E) } else { rgb(0xE6E6EA) });
        let pw = (r.w - 48).clamp(200, 640);
        let page = Rect::new(r.x + (r.w - pw) / 2, r.y + 16, pw, (r.h - 32).max(1));
        // Il foglio resta visibile mentre si scorre: scorri finché la riga del cursore è nella pagina.
        let top = page.y + 40;
        loop {
            if self.row < self.scroll {
                self.scroll = self.row;
                continue;
            }
            let g = self.layout(&th, page.b() - 16, top);
            if self.row > self.scroll && g.last().map_or(true, |l| self.row > l.0) {
                self.scroll += 1;
                continue;
            }
            break;
        }
        p.shadow(page, 4, 18, 4, th.shadow);
        p.rrect(page, 4, rgb(0xFFFFFF));
        let x0 = page.x + 56;
        let cw = pw - 112;
        self.left = x0;
        self.geo = self.layout(&th, page.b() - 16, top);
        for &(i, y, _) in &self.geo {
            let f = self.fmts[i];
            let size = size_of(&th, f);
            let wt = if f.heading() > 0 || f.bold() { Weight::Bold } else { Weight::Regular };
            let l = &self.lines[i];
            let w = p.text_w_ex(size, l, Face::Ui, wt);
            let x = match f.align() {
                CENTER => x0 + (cw - w) / 2,
                RIGHT => x0 + cw - w,
                _ => x0,
            };
            p.slant = if f.italic() { 200 } else { 0 };
            p.text_ex(x, y, size, l, rgb(0x1D1D1F), Face::Ui, wt);
            p.slant = 0;
            if i == self.row && focus && (cx.now_ms / 530) % 2 == 0 {
                let pre: String = l.chars().take(self.col).collect();
                let cwid = p.text_w_ex(size, &pre, Face::Ui, wt);
                p.fill(Rect::new(x + cwid, y, 2, size), th.accent);
            }
        }
        let words: usize = self.lines.iter().map(|l| l.split_whitespace().count()).sum();
        let st = format!("{} parole — riga {}", words, self.row + 1);
        let sw = p.text_w(th.fs_small, &st);
        p.text(r.r() - sw - 12, r.b() - th.fs_small - 8, th.fs_small, &st, th.text3);
    }
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Text
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let Some(&(i, _, _)) = self.geo.iter().rev().find(|g| y >= g.1).or(self.geo.first()) else { return };
        self.row = i;
        let size = size_of(cx.th, self.fmts[i]);
        let avg = (size * 55 / 100).max(1);
        self.col = (((x - self.left) / avg).max(0) as usize).min(self.len(i));
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.scroll = (self.scroll as i32 - d).clamp(0, self.lines.len() as i32 - 1) as usize;
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.cmd() {
            return match k {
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
            Key::Enter => {
                let b = Self::byte(&self.lines[self.row], self.col);
                let rest = self.lines[self.row].split_off(b);
                let f = self.fmts[self.row];
                // Dopo un titolo il paragrafo successivo torna testo normale.
                let next = if f.heading() > 0 { Fmt::new(0, f.align(), f.bold(), f.italic()) } else { f };
                self.lines.insert(self.row + 1, rest);
                self.fmts.insert(self.row + 1, next);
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
                } else if self.row + 1 < self.lines.len() {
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
                    MenuItem::new("Nuovo", "Cmd N", 800),
                    MenuItem::new("Salva", "Cmd S", 801),
                    MenuItem::new("Esporta come Word (.docx)", "", 808),
                    MenuItem::new("Esporta come OpenDocument (.odt)", "", 809),
                ],
            ),
            (
                "Formato",
                vec![
                    MenuItem::new("Testo normale", "", 802).on(f.heading() == 0),
                    MenuItem::new("Titolo 1", "", 803).on(f.heading() == 1),
                    MenuItem::new("Titolo 2", "", 804).on(f.heading() == 2),
                    MenuItem::new("Titolo 3", "", 805).on(f.heading() == 3),
                    MenuItem::new("Grassetto", "Cmd B", 806).on(f.bold()),
                    MenuItem::new("Corsivo", "Cmd I", 807).on(f.italic()),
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
            802..=807 => self.apply(cx, (id - 801) as u8),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
