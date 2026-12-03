//! Moviola: montaggio video. Il progetto è `suite::moviola::Project` (lo stesso degli agenti
//! MCP): una sequenza di clip, ciascuna un intervallo di un filmato della cartella Inizio.
//! Qui: i miei media a sinistra (clic: aggiunge la clip in fondo), anteprima del fotogramma
//! sotto la testina, linea temporale a pellicola proporzionale alle durate, riproduzione.
//! Clic sulla linea: seleziona la clip e sposta la testina. Spazio: riproduci/pausa.
//! ←/→ con Cmd: sposta la clip. Canc: toglie. Cmd Z: annulla. Il `.moviola` si salva a ogni
//! modifica. Esportare il filmato: non ancora.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui;
use alloc::{format, string::String, vec, vec::Vec};
use suite::moviola::{Clip, Project};

/// Larghezza del pannello dei media.
const MEDIA: i32 = 220;
const HUES: [u32; 5] = [0x3B82F6, 0x10B981, 0xF59E0B, 0xEC4899, 0x8B5CF6];

pub struct Moviola {
    pub file: Option<Id>,
    pub doc: Project,
    sel: Option<usize>,
    /// Testina in ms dall'inizio della sequenza; riproduzione: ultimo istante dell'orologio.
    head: u32,
    playing: Option<u32>,
    clips: Vec<Rect>,
    line: Rect,
    media: Vec<(Rect, Id)>,
    tool: Vec<(Rect, u8)>,
    /// File delle clip risolti per nome, validi per la generazione `ids_gen` del disco.
    ids: Vec<Option<Id>>,
    ids_gen: u32,
    undo: Vec<Project>,
    redo: Vec<Project>,
}

/// Il file della clip: per nome, ovunque nella cartella Inizio.
fn find(fs: &Fs, path: &str) -> Option<Id> {
    let name = path.rsplit('/').next().unwrap_or(path);
    fs.all_of(fs.home, |k| matches!(k, Kind::Video { .. }) || k.is_real_video()).into_iter().find(|&i| fs.node(i).name == name)
}

/// Durata in ms di un filmato.
fn len_ms(fs: &Fs, id: Id) -> u32 {
    match &fs.node(id).kind {
        Kind::Video { secs, .. } => secs * 1000,
        Kind::Blob(b) => prisma::probe::probe(b).map_or(0, |i| i.ms.min(u32::MAX as u64) as u32),
        _ => 0,
    }
}

fn mmss(ms: u32) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
}

impl Moviola {
    pub fn new(fs: &Fs, file: Option<Id>) -> Moviola {
        let doc = file.and_then(|f| fs.text(f)).and_then(|t| Project::from_text(t).ok()).unwrap_or_default();
        Moviola { file, doc, sel: None, head: 0, playing: None, clips: Vec::new(), line: Rect::default(), media: Vec::new(), tool: Vec::new(), ids: Vec::new(), ids_gen: u32::MAX, undo: Vec::new(), redo: Vec::new() }
    }

    fn save(&self, fs: &mut Fs) {
        if let Some(f) = self.file.filter(|&f| fs.exists(f)) {
            fs.write(f, self.doc.to_text().into_bytes());
        }
    }

    /// Ogni modifica passa di qui: annullabile e salvata subito.
    fn edit(&mut self, cx: &mut Ctx, f: impl FnOnce(&mut Project)) {
        self.undo.push(self.doc.clone());
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.redo.clear();
        f(&mut self.doc);
        self.head = self.head.min(self.doc.ms());
        self.save(cx.fs);
    }

    fn undo(&mut self, cx: &mut Ctx, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(s) = from.pop() {
            to.push(core::mem::replace(&mut self.doc, s));
            self.sel = None;
            self.head = self.head.min(self.doc.ms());
            self.save(cx.fs);
        }
    }

    /// Risolve i file delle clip solo quando il disco o il progetto cambiano.
    fn resolve(&mut self, fs: &Fs) {
        if self.ids_gen != fs.gen || self.ids.len() != self.doc.clips.len() {
            self.ids = self.doc.clips.iter().map(|c| find(fs, &c.path)).collect();
            self.ids_gen = fs.gen;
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

    fn toggle(&mut self, now: u32) {
        if self.playing.take().is_none() && !self.doc.clips.is_empty() {
            if self.head >= self.doc.ms() {
                self.head = 0;
            }
            self.playing = Some(now);
        }
    }

    fn delete(&mut self, cx: &mut Ctx) {
        if let Some(i) = self.sel.take() {
            self.edit(cx, |d| _ = d.clips.remove(i));
        }
    }
}

/// Fotogramma di un filmato a `ms`: un indice ogni mezzo secondo (pochi in cache).
fn frame_at(fs: &Fs, f: Id, ms: u32) -> i32 {
    match fs.node(f).kind {
        Kind::Video { cap, .. } if cap > 0 => (ms / 200) as i32 * 16,
        Kind::Video { .. } => (ms / 500 % 16) as i32 * 64,
        // filmato vero: passi di 40 ms (vedi `Thumbs::frame`)
        _ => (ms / 40) as i32,
    }
}

impl App for Moviola {
    fn kind(&self) -> AppKind {
        AppKind::Moviola
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Moviola".into(), |f| {
            let n = &fs.node(f).name;
            n.rsplit_once('.').map_or(n.as_str(), |x| x.0).into()
        })
    }
    fn size(&self) -> (i32, i32) {
        (960, 640)
    }
    fn sidebar(&self) -> i32 {
        MEDIA
    }

    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.tool.clear();
        let b = (th.title_h * 7 / 10).max(18);
        let title = self.title(cx.fs);
        p.text_fit(r.x + 12, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &title, th.text, r.w / 3, Weight::Bold);
        let t = format!("{} / {}", mmss(self.head), mmss(self.doc.ms()));
        let tw = p.text_w_ex(th.fs, &t, Face::Mono, Weight::Medium);
        let x = (r.x + (r.w - b - 10 - tw) / 2).max(r.x + r.w / 3 + 20);
        let br = Rect::new(x, r.y + (r.h - b) / 2, b, b);
        ui::icon_button(p, cx.icons, br, if self.playing.is_some() { Sym::Pause } else { Sym::Play }, false, &th);
        self.tool.push((br, 1));
        p.text_ex(br.r() + 10, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &t, th.text2, Face::Mono, Weight::Medium);
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let hit = self.tool.iter().any(|(r, _)| r.contains(x, y));
        if hit {
            self.toggle(cx.now_ms);
        }
        hit
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.resolve(cx.fs);
        // I miei media: i filmati della cartella Inizio, clic per aggiungerli in fondo.
        let sb = if r.w < 520 { 0 } else { MEDIA };
        self.media.clear();
        if sb > 0 {
            ui::sidebar_header(p, r.x + 14, r.y + 10, "I miei media", &th);
            let mut y = r.y + 16 + th.fs_small;
            for id in cx.fs.all_of(cx.fs.home, |k| matches!(k, Kind::Video { .. }) || k.is_real_video()) {
                let row = Rect::new(r.x + 8, y, sb - 16, 44);
                if row.b() > r.b() {
                    break;
                }
                let tr = Rect::new(row.x + 4, row.y + 4, 64, 36);
                let d = p.dev(tr);
                p.image(cx.thumbs.frame(cx.fs, id, d.w, d.h, 0), tr, 4);
                let n = &cx.fs.node(id).name;
                p.text_fit(tr.r() + 8, row.y + 7, th.fs, n.rsplit_once('.').map_or(n.as_str(), |x| x.0), th.text, row.r() - tr.r() - 12, Weight::Medium);
                p.text(tr.r() + 8, row.y + 9 + th.fs, th.fs_small, &mmss(len_ms(cx.fs, id)), th.text2);
                self.media.push((row, id));
                y += 48;
            }
        }
        let r = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1, r.h);
        p.fill(r, th.window);
        let total = self.doc.ms().max(1);
        // Anteprima 16:9.
        let tl_h = (r.h / 4).clamp(44, 120);
        let area = Rect::new(r.x + 12, r.y + 12, r.w - 24, r.h - tl_h - 48);
        let k = (area.w * 1024 / 16).min(area.h * 1024 / 9);
        let (w, h) = (16 * k / 1024, 9 * k / 1024);
        let vr = Rect::new(area.x + (area.w - w) / 2, area.y, w, h);
        p.rrect(vr, 8, rgb(0));
        match self.at(self.head).and_then(|(i, ms)| self.ids[i].map(|f| (f, ms))) {
            Some((f, ms)) => {
                let d = p.dev(vr);
                p.image(cx.thumbs.frame(cx.fs, f, d.w.min(720), d.h.min(405), frame_at(cx.fs, f, ms)), vr, 8);
            }
            None if !self.doc.clips.is_empty() => p.text_center(vr, th.fs, "Clip non trovata", rgb(0x9A9A9A), Weight::Regular),
            None => {}
        }
        let info = format!("{} clip · {}", self.doc.clips.len(), mmss(self.doc.ms()));
        p.text_center(Rect::new(r.x, vr.b() + 4, r.w, 28), th.fs_small, &info, th.text2, Weight::Regular);
        // Linea temporale a pellicola.
        self.line = Rect::new(r.x + 12, r.b() - tl_h - 8, r.w - 24, tl_h);
        let l = self.line;
        p.rrect(l, 6, th.control);
        self.clips.clear();
        if self.doc.clips.is_empty() {
            let hint = if sb > 0 { "Fai clic su un video a sinistra per aggiungerlo" } else { "Nessuna clip" };
            p.stroke(l.inset(4), 5, 1, th.sep);
            p.text_center(l, th.fs, hint, th.text3, Weight::Regular);
        }
        let mut x = l.x;
        for (i, c) in self.doc.clips.iter().enumerate() {
            let cw = ((c.to - c.from) as i64 * l.w as i64 / total as i64) as i32;
            let cr = Rect::new(x + 1, l.y + 4, (cw - 2).max(2), l.h - 8);
            let hue = rgb(HUES[i % 5]);
            p.rrect(cr, 5, hue);
            if let Some(f) = self.ids[i] {
                let (aw, ah) = aspect(cx.fs, f);
                let tw = (cr.h * aw / ah.max(1)).max(8);
                let old = p.clip_to(cr);
                let mut tx = cr.x;
                while tx < cr.r() {
                    let ms = c.from + ((tx - cr.x) as i64 * (c.to - c.from) as i64 / cr.w.max(1) as i64) as u32;
                    let tr = Rect::new(tx, cr.y, tw, cr.h);
                    let d = p.dev(tr);
                    p.image(cx.thumbs.frame(cx.fs, f, d.w, d.h, frame_at(cx.fs, f, ms)), tr, 0);
                    if tx > cr.x {
                        p.fill(Rect::new(tx, cr.y, 1, cr.h), rgba(0, 110));
                    }
                    tx += tw;
                }
                p.restore(old);
            }
            let sel = self.sel == Some(i);
            p.stroke(cr, 5, if sel { 3 } else { 2 }, if sel { rgb(0xFFD60A) } else { hue });
            // nome su un'etichetta scura in basso a sinistra
            let name = c.path.rsplit('/').next().unwrap_or(&c.path);
            let name = name.rsplit_once('.').map_or(name, |x| x.0);
            let nw = p.text_w_ex(th.fs_small, name, Face::Ui, Weight::Bold).min(cr.w - 20);
            if nw > 12 {
                let chip = Rect::new(cr.x + 6, cr.b() - th.fs_small - 12, (nw + 12 + nw / 8).min(cr.w - 12), th.fs_small + 7);
                p.rrect(chip, 4, rgba(0, 150));
                p.text_fit(chip.x + 6, chip.y + 3, th.fs_small, name, rgb(0xFFFFFF), chip.w - 10, Weight::Bold);
            }
            self.clips.push(cr);
            x += cw;
        }
        if !self.doc.clips.is_empty() {
            let hx = l.x + (self.head as i64 * l.w as i64 / total as i64) as i32;
            p.fill(Rect::new(hx - 1, l.y - 4, 2, l.h + 8), th.red);
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if let Some(&(_, id)) = self.media.iter().find(|(r, _)| r.contains(x, y)) {
            let clip = Clip { path: cx.fs.node(id).name.clone(), from: 0, to: len_ms(cx.fs, id).max(1) };
            self.edit(cx, |d| d.clips.push(clip));
            self.sel = Some(self.doc.clips.len() - 1);
            return;
        }
        if self.line.contains(x, y) {
            self.head = ((x - self.line.x) as i64 * self.doc.ms() as i64 / self.line.w.max(1) as i64) as u32;
            self.sel = self.clips.iter().position(|c| c.x <= x && x < c.r());
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let n = self.doc.clips.len();
        match (k, self.sel) {
            (Key::Char(' '), _) => self.toggle(cx.now_ms),
            (Key::Char('z' | 'Z'), _) if m.cmd() => self.undo(cx, !m.shift),
            (Key::Delete | Key::Backspace, Some(_)) => self.delete(cx),
            (Key::Left, Some(i)) if m.cmd() && i > 0 => {
                self.edit(cx, |d| d.clips.swap(i, i - 1));
                self.sel = Some(i - 1);
            }
            (Key::Right, Some(i)) if m.cmd() && i + 1 < n => {
                self.edit(cx, |d| d.clips.swap(i, i + 1));
                self.sel = Some(i + 1);
            }
            _ => return false,
        }
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let Some(t0) = self.playing else { return false };
        self.head += cx.now_ms.wrapping_sub(t0).min(500);
        self.playing = Some(cx.now_ms);
        if self.head >= self.doc.ms() {
            self.head = self.doc.ms();
            self.playing = None;
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![
            ("Archivio", vec![MenuItem::new("Mostra nella cartella", "", 700)]),
            (
                "Modifica",
                vec![
                    MenuItem::new("Annulla", "Cmd Z", 710).enabled(!self.undo.is_empty()),
                    MenuItem::new("Ripeti", "Maiusc Cmd Z", 711).enabled(!self.redo.is_empty()),
                    MenuItem::sep(),
                    MenuItem::new("Elimina clip", "Canc", 712).enabled(self.sel.is_some()),
                ],
            ),
            ("Controlli", vec![MenuItem::new(if self.playing.is_some() { "Pausa" } else { "Riproduci" }, "Spazio", 720)]),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            700 => {
                if let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) {
                    cx.reqs.push(Req::Open(cx.fs.node(f).parent));
                }
            }
            710 | 711 => self.undo(cx, id == 710),
            712 => self.delete(cx),
            720 => self.toggle(cx.now_ms),
            _ => {}
        }
    }
}
