//! Utsushi: montaggio video. Il progetto è `suite::utsushi::Project` (lo stesso degli agenti
//! MCP): una sequenza di clip, ciascuna un intervallo di un filmato della cartella Inizio.
//! Qui: anteprima del fotogramma sotto la testina, linea temporale proporzionale alle durate.
//! Clic: seleziona la clip e sposta la testina. ←/→ con Cmd: sposta la clip. Canc: toglie.
//! Il `.utsushi` si salva a ogni modifica. Esportare il filmato: non ancora.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use alloc::{format, string::String, vec::Vec};
use suite::utsushi::Project;

pub struct Utsushi {
    pub file: Option<Id>,
    pub doc: Project,
    sel: Option<usize>,
    /// Testina in ms dall'inizio della sequenza.
    head: u32,
    clips: Vec<Rect>,
    line: Rect,
}

/// Il file della clip: per nome, ovunque nella cartella Inizio.
fn find(fs: &Fs, path: &str) -> Option<Id> {
    let name = path.rsplit('/').next().unwrap_or(path);
    fs.all_of(fs.home, |k| matches!(k, Kind::Video { .. } | Kind::Blob(_))).into_iter().find(|&i| fs.node(i).name == name)
}

impl Utsushi {
    pub fn new(fs: &Fs, file: Option<Id>) -> Utsushi {
        let doc = file.and_then(|f| fs.text(f)).and_then(|t| Project::from_text(t).ok()).unwrap_or_default();
        Utsushi { file, doc, sel: None, head: 0, clips: Vec::new(), line: Rect::default() }
    }

    fn save(&self, fs: &mut Fs) {
        if let Some(f) = self.file.filter(|&f| fs.exists(f)) {
            fs.write(f, self.doc.to_text().into_bytes());
        }
    }

    /// Clip e ms dentro il file sotto la testina.
    fn at(&self, t: u32) -> Option<(usize, u32)> {
        let mut acc = 0;
        for (i, c) in self.doc.clips.iter().enumerate() {
            if t < acc + c.to - c.from {
                return Some((i, c.from + t - acc));
            }
            acc += c.to - c.from;
        }
        None
    }
}

impl App for Utsushi {
    fn kind(&self) -> AppKind {
        AppKind::Utsushi
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Utsushi".into(), |f| fs.node(f).name.clone())
    }
    fn size(&self) -> (i32, i32) {
        (960, 640)
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        p.fill(r, th.window);
        let total = self.doc.ms().max(1);
        // Anteprima 16:9.
        let tl_h = (r.h / 4).clamp(44, 120);
        let area = Rect::new(r.x + 12, r.y + 12, r.w - 24, r.h - tl_h - 48);
        let k = (area.w * 1024 / 16).min(area.h * 1024 / 9);
        let (w, h) = (16 * k / 1024, 9 * k / 1024);
        let vr = Rect::new(area.x + (area.w - w) / 2, area.y, w, h);
        p.rrect(vr, 8, rgb(0));
        match self.at(self.head).and_then(|(i, ms)| find(cx.fs, &self.doc.clips[i].path).map(|f| (f, ms))) {
            Some((f, ms)) if matches!(cx.fs.node(f).kind, Kind::Video { .. }) => {
                let d = p.dev(vr);
                let b = cx.thumbs.frame(cx.fs, f, d.w.min(720), d.h.min(405), (ms / 125) as i32 % 64 * 16).clone();
                p.image(&b, vr, 8);
            }
            _ => p.text_center(vr, th.fs, if self.doc.clips.is_empty() { "Nessuna clip" } else { "Clip non trovata" }, rgb(0x9A9A9A), Weight::Regular),
        }
        let s = self.head / 1000;
        let info = format!("{}:{:02} / {}:{:02}   {} clip", s / 60, s % 60, total / 60_000, total / 1000 % 60, self.doc.clips.len());
        p.text_center(Rect::new(r.x, vr.b() + 4, r.w, 28), th.fs_small, &info, th.text2, Weight::Regular);
        // Linea temporale.
        self.line = Rect::new(r.x + 12, r.b() - tl_h - 8, r.w - 24, tl_h);
        let l = self.line;
        p.rrect(l, 6, th.control);
        self.clips.clear();
        let mut x = l.x;
        for (i, c) in self.doc.clips.iter().enumerate() {
            let cw = ((c.to - c.from) as i64 * l.w as i64 / total as i64) as i32;
            let cr = Rect::new(x + 1, l.y + 4, (cw - 2).max(2), l.h - 8);
            let hue = [0x3B82F6, 0x10B981, 0xF59E0B, 0xEC4899, 0x8B5CF6][i % 5];
            p.rrect(cr, 5, if self.sel == Some(i) { rgb(hue) } else { mix(rgb(hue), th.control, 90) });
            if self.sel == Some(i) {
                p.stroke(cr, 5, 2, th.text);
            }
            let name = c.path.rsplit('/').next().unwrap_or(&c.path);
            p.text_fit(cr.x + 6, cr.y + 6, th.fs_small, name.trim_end_matches(".mp4"), rgb(0xFFFFFF), cr.w - 12, Weight::Medium);
            self.clips.push(cr);
            x += cw;
        }
        let hx = l.x + (self.head as i64 * l.w as i64 / total as i64) as i32;
        p.fill(Rect::new(hx - 1, l.y - 4, 2, l.h + 8), th.red);
    }

    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if self.line.contains(x, y) {
            self.head = ((x - self.line.x) as i64 * self.doc.ms() as i64 / self.line.w.max(1) as i64) as u32;
            self.sel = self.clips.iter().position(|c| c.x <= x && x < c.r());
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let Some(i) = self.sel else { return false };
        let n = self.doc.clips.len();
        match k {
            Key::Delete | Key::Backspace => {
                self.doc.clips.remove(i);
                self.sel = None;
            }
            Key::Left if m.cmd() && i > 0 => {
                self.doc.clips.swap(i, i - 1);
                self.sel = Some(i - 1);
            }
            Key::Right if m.cmd() && i + 1 < n => {
                self.doc.clips.swap(i, i + 1);
                self.sel = Some(i + 1);
            }
            _ => return false,
        }
        self.head = self.head.min(self.doc.ms());
        self.save(cx.fs);
        true
    }
}
