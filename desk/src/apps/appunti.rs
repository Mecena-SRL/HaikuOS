//! Appunti (docs/appunti.md): il cuore `haiku_appunti` (`apps/appunticore`) disegnato a comandi come
//! Documenti. Le note sono i file `.md` di Documenti (anche nelle sottocartelle); ogni cambio torna
//! nel file, e quelli in Documenti anche su disco (`Ctx::office_store`).
use super::{iso, office_files};
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_appunti::{slot_char, Appunti as Core, K_CLICK, K_MENU, K_SHIFT, K_SYS, SLOTS, SYS_WHEEL};

pub struct Appunti {
    pub c: Core,
    /// File di ogni nota (stesso ordine di `c.notes`; `None` = nuova, ancora senza file).
    files: Vec<Option<Id>>,
    want: Option<Id>,
    dated: bool,
    at: (i32, i32),
    sent: (Rect, i32),
    buf: Vec<u8>,
    d: iso::Decl,
}

/// Note `.md` e lavagne `.canvas` sotto `dir`, col percorso relativo senza `.md`.
fn collect(fs: &Fs, dir: Id, pre: &str, out: &mut Vec<(String, String, Id)>) {
    for c in fs.children(dir) {
        let n = fs.node(c);
        if n.is_dir() {
            if !n.name.starts_with('.') {
                collect(fs, c, &format!("{pre}{}/", n.name), out);
            }
        } else if let Kind::Text(t) = &n.kind {
            // Note senza `.md`; le lavagne tengono `.canvas`.
            let name = n.name.strip_suffix(".md").or(n.name.ends_with(".canvas").then_some(n.name.as_str()));
            if let Some(base) = name {
                out.push((format!("{pre}{base}"), t.clone(), c));
            }
        }
    }
}

/// Righe della nota a capo entro `w` lettere (per il PDF, che non va a capo da solo).
fn wrap(l: &str, w: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in l.split(' ') {
        if !cur.is_empty() && cur.chars().count() + word.chars().count() >= w {
            out.push(core::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    out.push(cur);
    out
}

/// PDF a pagine A4: titoli in grassetto (`# `), 50 righe per pagina, un titolo grande apre una pagina nuova.
fn pdf(src: &str) -> Option<Vec<u8>> {
    let mut pages: Vec<String> = alloc::vec![String::new()];
    let mut n = 0;
    for (l, st) in super::pagine::markdown(src) {
        let rows = if st == super::pagine::MONO { alloc::vec![l] } else { wrap(&l, 88) };
        for (k, r) in rows.into_iter().enumerate() {
            if n >= 50 || st == 1 && k == 0 && n > 8 {
                pages.push(String::new());
                n = 0;
            }
            let pg = pages.last_mut().unwrap();
            if (1..super::pagine::MONO).contains(&st) {
                pg.push_str("# ");
            }
            pg.push_str(&r);
            pg.push('\n');
            n += 1;
        }
    }
    let refs: Vec<&str> = pages.iter().map(|p| p.trim_end()).collect();
    let mut out = alloc::vec![0; 256 * 1024];
    let len = haiku_office::pdf::write_text(&refs, &mut out)?;
    out.truncate(len);
    Some(out)
}

/// Documento di Documenti: titoli come stili, grassetto e corsivo come segni.
fn carta(src: &str) -> haiku_carta::Carta {
    use haiku_carta::rich::{RUN_B, RUN_I};
    let (mut lines, mut tags, mut runs) = (Vec::new(), Vec::new(), Vec::new());
    for b in haiku_md::parse(src).blocks {
        let pre = match &b.kind {
            haiku_md::Kind::Item(d, n, t) => format!("{}{}", "    ".repeat(*d as usize), match (t, n) {
                (1, _) => String::from("[ ] "),
                (2, _) => String::from("[x] "),
                (_, 0) => String::from("• "),
                _ => format!("{n}. "),
            }),
            _ => String::new(),
        };
        if let haiku_md::Kind::Code(_) | haiku_md::Kind::Math = b.kind {
            for l in b.text().lines() {
                lines.push(String::from(l));
                tags.push(0);
                runs.push(Vec::new());
            }
            continue;
        }
        let mut line = pre.clone();
        let mut r: Vec<u8> = alloc::vec![0; pre.chars().count()];
        for (k, sp) in b.spans.iter().enumerate() {
            if sp.st & haiku_md::CELL != 0 && k > 0 {
                line.push('\t');
                r.push(0);
            }
            let m = if sp.st & haiku_md::BOLD != 0 { RUN_B } else { 0 } | if sp.st & haiku_md::ITALIC != 0 { RUN_I } else { 0 };
            line.push_str(&sp.text);
            r.extend(core::iter::repeat(m).take(sp.text.chars().count()));
        }
        tags.push(match b.kind {
            haiku_md::Kind::H(l) => l.min(3),
            _ => 0,
        });
        lines.push(line);
        runs.push(r);
    }
    haiku_carta::Carta::new(lines, tags, runs)
}

/// Presentazione: una diapositiva per titolo (o per riga `---`), il titolo in cima e i punti sotto.
fn slides(src: &str) -> Option<Vec<u8>> {
    let mut sl: Vec<(String, Vec<String>)> = Vec::new();
    for b in haiku_md::parse(src).blocks {
        match b.kind {
            haiku_md::Kind::H(_) => sl.push((b.text(), Vec::new())),
            haiku_md::Kind::Rule => sl.push((String::new(), Vec::new())),
            haiku_md::Kind::Code(_) => {}
            _ => {
                if sl.is_empty() {
                    sl.push((String::new(), Vec::new()));
                }
                sl.last_mut().unwrap().1.push(b.text());
            }
        }
    }
    sl.retain(|s| !s.0.is_empty() || !s.1.is_empty());
    sl.truncate(haiku_office::slides::MAX_SLIDES);
    let texts: Vec<String> = sl.iter().map(|(t, b)| format!("{t}\n{}", b.join("\n"))).collect();
    let refs: Vec<&[u8]> = texts.iter().map(|s| s.as_bytes()).collect();
    let (mut xml, mut out) = (alloc::vec![0; 256 * 1024], alloc::vec![0; 256 * 1024]);
    let n = haiku_office::slides::write_pptx_slides(&refs, &mut xml, &mut out).ok()?;
    out.truncate(n);
    Some(out)
}

impl Appunti {
    pub fn new(fs: &Fs, file: Option<Id>) -> Appunti {
        let mut v = Vec::new();
        collect(fs, fs.docs, "", &mut v);
        let files = v.iter().map(|x| Some(x.2)).collect();
        let c = Core::new(v.into_iter().map(|x| (x.0, x.1)).collect(), "");
        let mut a = Appunti { c, files, want: file, dated: false, at: (0, 0), sent: (Rect::default(), 0), buf: Vec::new(), d: iso::Decl::default() };
        a.sync();
        a
    }

    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    /// Esporta la nota aperta accanto ai Documenti: PDF, Word (Documenti) o presentazione (Scena).
    fn export(&mut self, cx: &mut Ctx, k: u8) {
        let Some(i) = self.c.cur else { return };
        let src = self.c.notes[i].1.clone();
        let data = match k {
            0 => pdf(&src),
            1 => super::documents::package(&carta(&src), false),
            _ => slides(&src),
        };
        let ext = ["pdf", "docx", "pptx"][k.min(2) as usize];
        let Some(data) = data else {
            return office_files::notify(cx, AppKind::Notes, "Nota troppo lunga per questo formato.");
        };
        if let Some(f) = office_files::save_copy(cx, AppKind::Notes, self.files.get(i).copied().flatten(), data, ext) {
            let body = format!("Esportata nei Documenti: {}", cx.fs.node(f).name);
            office_files::notify(cx, AppKind::Notes, &body);
        }
    }

    /// Scrive le note cambiate nei loro file (e su disco quelle in Documenti).
    fn save(&mut self, cx: &mut Ctx) {
        if let Some(k) = self.c.export.take() {
            self.export(cx, k);
        }
        for i in core::mem::take(&mut self.c.changed) {
            let (path, text) = self.c.notes[i].clone();
            self.files.resize(self.c.notes.len(), None);
            let f = match self.files[i].filter(|&f| cx.fs.exists(f)) {
                Some(f) => f,
                None => {
                    // Nuova nota: nella sua cartella sotto Documenti (creata se manca).
                    let mut dir = cx.fs.docs;
                    let (folders, base) = path.rsplit_once('/').unwrap_or(("", &path));
                    for part in folders.split('/').filter(|p| !p.is_empty()) {
                        dir = match cx.fs.lookup(dir, part) {
                            Some(d) => d,
                            None => cx.fs.mkdir(dir, part, cx.now_min),
                        };
                    }
                    let file = if base.ends_with(".canvas") { String::from(base) } else { format!("{base}.md") };
                    let name = cx.fs.free_name(dir, &file);
                    let f = cx.fs.add(dir, &name, Kind::Text(String::new()), 0, cx.now_min);
                    self.files[i] = Some(f);
                    f
                }
            };
            let disk = cx.fs.node(f).parent == cx.fs.docs;
            if disk && cx.office_store.is_some_and(|w| !w(&cx.fs.node(f).name, text.as_bytes(), true)) {
                cx.reqs.push(Req::Notify { app: AppKind::Notes, title: "Appunti".into(), body: "Salvata solo in questa sessione: il disco non risponde.".into() });
            }
            let n = cx.fs.node_mut(f);
            n.size = text.len() as u64;
            n.mtime = cx.now_min;
            n.kind = Kind::Text(text);
        }
    }

    fn send(&mut self, k: u32) -> bool {
        let r = self.c.key(k);
        if r.is_some() {
            self.sync();
        }
        r.is_some()
    }

    fn click(&mut self, x: i32, y: i32, extend: bool) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(K_CLICK | if extend { K_SHIFT } else { 0 } | x << 12 | y);
    }
}

impl App for Appunti {
    fn kind(&self) -> AppKind {
        AppKind::Notes
    }
    fn title(&self, _fs: &Fs) -> String {
        self.c.cur.map_or_else(|| "Appunti".into(), |i| String::from(self.c.notes[i].0.rsplit('/').next().unwrap_or("").trim_end_matches(".canvas")))
    }
    fn size(&self) -> (i32, i32) {
        (1100, 700)
    }
    fn typing(&self) -> bool {
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        if !self.dated {
            self.dated = true;
            let t = cx.time;
            self.c.today = format!("{:04}-{:02}-{:02}", t.year, t.month, t.day);
            // Aperta con un file: quella nota.
            if let Some(i) = self.want.take().and_then(|f| self.files.iter().position(|&x| x == Some(f))) {
                self.c.open(i);
            }
        }
        let mut fresh = false;
        if self.sent != (r, th.fs) {
            self.sent = (r, th.fs);
            iso::metrics(p, &th, r).into_iter().for_each(|k| _ = self.c.key(k));
            fresh = true;
        }
        while let Some(i) = self.c.need() {
            let face = if i == 0 { Face::Ui } else { Face::Title };
            let w: Vec<u16> = (0..SLOTS).map(|s| p.fonts.as_ref().map_or(2048, |f| f.adv64(face, slot_char(s), 64, Weight::Regular)) as u16).collect();
            self.c.give(i, &w);
            fresh = true;
        }
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        let old = p.clip_to(r);
        iso::paint_cmds(p, &th, r, &self.buf);
        p.restore(old);
        if fresh {
            self.sync();
        }
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Text
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, m: Mods) {
        self.click(x, y, m.shift);
        self.save(cx);
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        self.click(x, y, true);
    }
    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(haiku_appunti::K_RELEASE | x << 12 | y);
        self.save(cx);
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.send(K_SYS | SYS_WHEEL | d.clamp(-127, 127) as i8 as u8 as u32);
    }
    /// Ctrl+tasto prima del sistema (Ctrl+N è «Nuova nota»); Ctrl+W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's'))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let used = iso::code(k, m).is_some_and(|c| self.send(c));
        self.save(cx);
        used
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            self.send(K_MENU | id as u32);
            self.save(cx);
        }
    }
    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        self.save(cx);
        self.c.cur.and_then(|i| self.files.get(i).copied().flatten()).filter(|&f| cx.fs.exists(f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrive_nel_file_e_crea_le_note() {
        let mut d = crate::Desk::new(1280, 800, 256);
        d.office_store = Some(|n, _, _| n.ends_with(".md"));
        let id = d.open(AppKind::Notes, None);
        d.settle();
        let w = d.w as usize;
        let mut frame = alloc::vec![0u32; w * d.h as usize];
        d.frame(&mut frame, w);
        let t = d.app_of(id).unwrap().title(&crate::fs::Fs::new());
        assert_eq!(t, "Benvenuto in Appunti");
        // Si scrive in fondo al titolo: il file cambia subito.
        for ch in " ok".chars() {
            d.key(Key::Char(ch), Mods::NONE);
        }
        let f = d.fs.lookup(d.fs.docs, "Benvenuto in Appunti.md").unwrap();
        let Kind::Text(t) = &d.fs.node(f).kind else { panic!() };
        assert!(t.starts_with("# Benvenuto in Appunti ok\n"));
        // Ctrl+N: nuova nota, file nuovo in Documenti.
        d.key(Key::Char('n'), Mods { ctrl: true, ..Mods::NONE });
        d.key(Key::Char('X'), Mods::NONE);
        assert!(d.fs.lookup(d.fs.docs, "Senza titolo.md").is_some());
        // Un .md si apre con Appunti.
        assert_eq!(app_for_file(&Kind::Text(String::new()), "x.md"), AppKind::Notes);
        d.frame(&mut frame, w);
    }

    #[test]
    fn esporta_pdf_word_presentazione() {
        // Senza scrivania: i negozi globali delle prove in parallelo non vanno toccati.
        let src = "# Alba\n\nUn **forte** passo.\n\n- [ ] prova\n\n## Prezzi\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let c = carta(src);
        assert_eq!(c.t.lines, ["Alba", "Un forte passo.", "[ ] prova", "Prezzi", "A\tB", "1\t2"]);
        assert_eq!((c.t.side.tags[0], c.t.side.tags[3], c.t.side.runs[1][3]), (1, 2, haiku_carta::rich::RUN_B));
        assert!(pdf(src).unwrap().starts_with(b"%PDF"));
        assert!(super::super::documents::package(&c, false).unwrap().starts_with(b"PK"));
        assert!(slides(src).unwrap().starts_with(b"PK"));
        assert_eq!(wrap("aa bb cc", 5), ["aa bb", "cc"]);
    }
}
