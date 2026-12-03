//! Diapason: componi musica su un rullo di pianoforte. Il brano è `suite::diapason::Song`
//! (lo stesso degli agenti MCP); qui il disegno, i clic e la riproduzione sull'uscita audio
//! comune. Clic su una casella: mette o toglie una nota di un ottavo; clic sul righello:
//! sposta la testina. Barra in alto: trasporto, display (battuta.tempo, bpm, durata) e
//! tempo con − e +. Rotella o frecce: scorre le ottave. Il file `.diapason` si salva a ogni
//! modifica; Cmd Z annulla.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui;
use alloc::{format, string::String, vec, vec::Vec};
use suite::audio::Feeder;
use suite::diapason::{name, Note, Song, MAX_STEPS};

/// Righe che si vorrebbero vedere (due ottave e la nota in cima) e altezza minima di riga.
const ROWS: i32 = 25;
const ROW_MIN: i32 = 14;
/// Altezza del righello delle battute.
const RULER: i32 = 18;

pub struct Diapason {
    pub file: Option<Id>,
    pub doc: Song,
    /// Riproduzione: inizio (ms dell'orologio) e suono, se c'è una scheda.
    play: Option<(u32, Option<Feeder>)>,
    /// ms suonati dalla partenza; la partenza è il sedicesimo `start` (righello).
    pos: u32,
    start: u32,
    grid: Rect,
    ruler: Rect,
    tool: Vec<(Rect, u8)>,
    /// Nota più bassa visibile (si scorre) e righe visibili.
    lo: u8,
    rows: i32,
    steps: u32,
    undo: Vec<Song>,
    redo: Vec<Song>,
}

impl Diapason {
    pub fn new(fs: &Fs, file: Option<Id>) -> Diapason {
        let doc = file.and_then(|f| fs.text(f)).and_then(|t| Song::from_text(t).ok()).unwrap_or_default();
        let lo = doc.notes.iter().map(|n| n.key).min().map_or(60, |k| k / 12 * 12);
        Diapason { file, doc, play: None, pos: 0, start: 0, grid: Rect::default(), ruler: Rect::default(), tool: Vec::new(), lo, rows: ROWS, steps: 32, undo: Vec::new(), redo: Vec::new() }
    }

    fn save(&self, fs: &mut Fs) {
        if let Some(f) = self.file.filter(|&f| fs.exists(f)) {
            fs.write(f, self.doc.to_text().into_bytes());
        }
    }

    /// Ogni modifica passa di qui: annullabile e salvata subito.
    fn edit(&mut self, cx: &mut Ctx, f: impl FnOnce(&mut Song)) {
        self.undo.push(self.doc.clone());
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.redo.clear();
        f(&mut self.doc);
        self.save(cx.fs);
    }

    fn undo(&mut self, cx: &mut Ctx, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(s) = from.pop() {
            to.push(core::mem::replace(&mut self.doc, s));
            self.save(cx.fs);
        }
    }

    fn tempo(&mut self, cx: &mut Ctx, d: i32) {
        self.edit(cx, |s| s.bpm = (s.bpm as i32 + d).clamp(20, 400) as u32);
    }

    fn step_ms(&self, s: u32) -> u32 {
        (s as u64 * 15_000 / self.doc.bpm.max(1) as u64) as u32
    }

    /// Posizione della testina in ms dall'inizio del brano.
    fn head_ms(&self) -> u32 {
        self.step_ms(self.start) + if self.play.is_some() { self.pos } else { 0 }
    }

    fn toggle(&mut self, cx: &mut Ctx) {
        if self.play.take().is_some() {
            cx.media.out.release(AppKind::Diapason);
            return;
        }
        let at = self.step_ms(self.start);
        let feed = cx.media.out.live().then(|| {
            cx.media.out.claim(AppKind::Diapason);
            let mut f = Feeder::new(self.doc.render(suite::audio::Sink::rate(&cx.media.out)));
            f.seek(at);
            f
        });
        self.play = Some((cx.now_ms, feed));
        self.pos = 0;
    }

    /// Esporta il brano in WAV accanto al file (sovrascrive l'esportazione precedente).
    fn export(&self, cx: &mut Ctx) {
        let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) else { return };
        let Ok(b) = prisma::audio::encode(&self.doc.render(44100), prisma::audio::Format::Wav) else { return };
        let (dir, n) = (cx.fs.node(f).parent, format!("{}.wav", stem(&cx.fs.node(f).name)));
        let id = match cx.fs.children(dir).into_iter().find(|&c| cx.fs.node(c).name == n) {
            Some(id) => id,
            None => cx.fs.add(dir, &n, Kind::Blob(Vec::new()), 0, cx.now_min),
        };
        cx.fs.write(id, b);
        cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Esportato".into(), body: n });
    }
}

/// Nome senza estensione.
fn stem(n: &str) -> &str {
    n.rsplit_once('.').map_or(n, |x| x.0)
}

impl App for Diapason {
    fn kind(&self) -> AppKind {
        AppKind::Diapason
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Diapason".into(), |f| stem(&fs.node(f).name).into())
    }
    fn size(&self) -> (i32, i32) {
        (960, 640)
    }

    fn has_toolbar(&self) -> bool {
        true
    }
    /// Trasporto e display alla GarageBand: ⏮ ▶, battuta.tempo, bpm con − e +, durata.
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.tool.clear();
        let narrow = r.w < 460;
        let b = (th.title_h * 7 / 10).max(18);
        let y = r.y + (r.h - b) / 2;
        let lcd_w = if narrow { 150 } else { 230 };
        let group = 2 * (b + 6) + lcd_w + 2 * (b + 4) + 6;
        let title = self.title(cx.fs);
        let tx = r.x + 12;
        let tw = p.text_w_ex(th.fs, &title, Face::Ui, Weight::Bold).min(r.w / 4);
        let mut x = (r.x + (r.w - group) / 2).max(tx + tw + 16);
        p.text_fit(tx, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &title, th.text, x - tx - 12, Weight::Bold);
        for (s, id) in [(Sym::Prev, 4u8), (if self.play.is_some() { Sym::Pause } else { Sym::Play }, 1)] {
            let br = Rect::new(x, y, b, b);
            ui::icon_button(p, cx.icons, br, s, id == 1 && self.play.is_some(), &th);
            self.tool.push((br, id));
            x += b + 6;
        }
        // display: posizione grande a spaziatura fissa, poi tempo e durata
        let lcd = Rect::new(x, r.y + 5, lcd_w, r.h - 10);
        p.rrect(lcd, 7, th.control);
        p.stroke(lcd, 7, 1, th.sep);
        let step = (self.head_ms() as u64 * self.doc.bpm as u64 / 15_000) as u32;
        let pos = format!("{}.{}", step / 16 + 1, step % 16 / 4 + 1);
        let big = th.fs_title + 2;
        p.text_ex(lcd.x + 10, lcd.cy() - big * 5 / 8, big, &pos, th.text, Face::Mono, Weight::Bold);
        let mut fx = lcd.x + if narrow { 62 } else { 78 };
        let cell = |p: &mut Painter, fx: i32, v: &str, unit: &str| {
            p.fill(Rect::new(fx - 8, lcd.y + 6, 1, lcd.h - 12), th.sep);
            let w = p.text_ex(fx, lcd.cy() - th.fs * 5 / 8, th.fs, v, th.text, Face::Mono, Weight::Medium);
            p.text(fx + w + 4, lcd.cy() - th.fs_small * 5 / 8 + 1, th.fs_small, unit, th.text2);
        };
        cell(p, fx, &format!("{}", self.doc.bpm), "bpm");
        if !narrow {
            fx += 76;
            let s = self.doc.ms() / 100;
            cell(p, fx, &format!("{}:{:02}", s / 600, s / 10 % 60), "min");
        }
        x = lcd.r() + 6;
        for (s, id) in [(Sym::Minus, 2u8), (Sym::Plus, 3)] {
            let br = Rect::new(x, y, b, b);
            ui::icon_button(p, cx.icons, br, s, false, &th);
            self.tool.push((br, id));
            x += b + 4;
        }
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(_, id)) = self.tool.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        match id {
            1 => self.toggle(cx),
            2 => self.tempo(cx, -5),
            3 => self.tempo(cx, 5),
            _ => {
                self.start = 0;
                if self.play.is_some() {
                    self.toggle(cx);
                    self.toggle(cx);
                }
            }
        }
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        p.fill(r, th.window);
        // Rullo: tasti a sinistra, righello delle battute sopra la griglia di sedicesimi.
        let kw = if r.w < 600 { 40 } else { 56 };
        let area = Rect::new(r.x, r.y + RULER, r.w, r.h - RULER);
        let rh = (area.h / ROWS).max(ROW_MIN);
        self.rows = (area.h / rh).clamp(1, 128);
        self.lo = self.lo.min(128 - self.rows as u8);
        self.steps = ((self.doc.end().div_ceil(16) + 1).max(2) * 16).min(MAX_STEPS);
        self.grid = Rect::new(area.x + kw, area.y, area.w - kw, rh * self.rows);
        self.ruler = Rect::new(self.grid.x, r.y, self.grid.w, RULER);
        let (g, steps) = (self.grid, self.steps as i64);
        // colonne in virgola fissa: la griglia arriva esatta al bordo destro
        let sx = |s: u32| g.x + (s as i64 * g.w as i64 / steps) as i32;
        p.fill(Rect::new(r.x, r.y, r.w, RULER), th.sidebar | 0xFF00_0000);
        for s in (0..self.steps).step_by(16) {
            p.fill(Rect::new(sx(s), r.y + 4, 1, RULER - 4), th.text3);
            p.text(sx(s) + 4, r.y + (RULER - th.fs_small * 5 / 4) / 2, th.fs_small, &format!("{}", s / 16 + 1), th.text3);
        }
        p.fill(Rect::new(r.x, area.y - 1, r.w, 1), th.sep);
        for row in 0..self.rows {
            let key = self.lo + (self.rows - 1 - row) as u8;
            let y = g.y + row * rh;
            let black = matches!(key % 12, 1 | 3 | 6 | 8 | 10);
            p.fill(Rect::new(g.x, y, g.w, rh), if black { mix(th.window, th.text, 14) } else { th.window });
            p.fill(Rect::new(g.x, y + rh - 1, g.w, 1), fade(th.sep, 120));
            // tastiera: bianchi con il filo sotto, neri corti sopra
            p.fill(Rect::new(area.x, y, kw, rh), rgb(0xFFFFFF));
            p.fill(Rect::new(area.x, y + rh - 1, kw, 1), rgb(0xD1D1D6));
            if black {
                p.rrect(Rect::new(area.x, y, kw * 62 / 100, rh), 2, rgb(0x1C1C1E));
            }
            if key % 12 == 0 {
                let t = name(key);
                let w = p.text_w(th.fs_small, &t);
                p.text(area.x + kw - w - 4, y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, &t, rgb(0x8E8E93));
            }
        }
        p.fill(Rect::new(g.x - 1, g.y, 1, g.h), th.sep);
        for s in 0..=self.steps {
            let c = if s % 16 == 0 { th.text3 } else if s % 4 == 0 { th.sep } else { fade(th.sep, 90) };
            p.fill(Rect::new(sx(s).min(g.r() - 1), g.y, 1, g.h), c);
        }
        for n in &self.doc.notes {
            let row = self.rows - 1 - (n.key as i32 - self.lo as i32);
            if (0..self.rows).contains(&row) {
                let nr = Rect::new(sx(n.at) + 1, g.y + row * rh + 1, sx(n.end()) - sx(n.at) - 1, rh - 2);
                p.rrect(nr, 3.min(rh / 3), mix(th.accent, rgb(0xFFFFFF), 255 - n.vel as u32 * 2));
            }
        }
        // note fuori vista: una freccia sul bordo dice da che parte sono
        let (above, below) = (self.doc.notes.iter().any(|n| n.key as i32 >= self.lo as i32 + self.rows), self.doc.notes.iter().any(|n| n.key < self.lo));
        for (on, s, y) in [(above, Sym::Up, g.y + 2), (below, Sym::Down, g.b() - 16)] {
            if on {
                draw_sym(p, cx.icons, s, Rect::new(g.r() - 18, y, 14, 14), th.accent);
            }
        }
        if self.play.is_some() || self.start > 0 {
            let x = g.x + (self.head_ms() as u64 * self.doc.bpm as u64 * g.w as u64 / (15_000 * steps as u64)) as i32;
            p.fill(Rect::new(x, r.y, 2, g.b() - r.y), th.red);
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        let (g, steps) = (self.grid, self.steps as i32);
        if self.ruler.contains(x, y) {
            // testina sul tempo più vicino; se suona, riparte da lì
            self.start = ((x - g.x) * steps / g.w.max(1)) as u32 & !3;
            if self.play.is_some() {
                self.toggle(cx);
                self.toggle(cx);
            }
            return;
        }
        if !g.contains(x, y) {
            return;
        }
        let step = ((x - g.x) * steps / g.w) as u32;
        let key = self.lo + (self.rows - 1 - (y - g.y) / (g.h / self.rows).max(1)).max(0) as u8;
        let hit = self.doc.notes.iter().position(|n| n.key == key && (n.at..n.end()).contains(&step));
        self.edit(cx, |s| match hit {
            Some(i) => _ = s.notes.remove(i),
            None => {
                s.notes.push(Note::new((step & !1) as i64, 2, key as i64, 100));
                s.notes.sort_by_key(|n| (n.at, n.key));
            }
        });
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.lo = (self.lo as i32 + d.signum()).clamp(0, 128 - self.rows) as u8;
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Char(' ') => self.toggle(cx),
            Key::Char('z' | 'Z') if m.cmd() => self.undo(cx, !m.shift),
            Key::Char('+') => self.tempo(cx, 5),
            Key::Char('-') => self.tempo(cx, -5),
            Key::Up => self.wheel(cx, 0, 0, 1),
            Key::Down => self.wheel(cx, 0, 0, -1),
            _ => return false,
        }
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let Some((t0, feed)) = &mut self.play else { return false };
        self.pos = cx.now_ms.wrapping_sub(*t0);
        if let (Some(f), Some(out)) = (feed, cx.media.out.sink(AppKind::Diapason)) {
            f.feed(out, cx.media.volume);
        }
        if self.head_ms() > self.doc.ms() + 200 {
            self.play = None;
            cx.media.out.release(AppKind::Diapason);
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![
            ("Archivio", vec![MenuItem::new("Mostra nella cartella", "", 600), MenuItem::new("Esporta in WAV", "", 601)]),
            ("Modifica", vec![MenuItem::new("Annulla", "Cmd Z", 610).enabled(!self.undo.is_empty()), MenuItem::new("Ripeti", "Maiusc Cmd Z", 611).enabled(!self.redo.is_empty())]),
            ("Controlli", vec![MenuItem::new(if self.play.is_some() { "Ferma" } else { "Suona" }, "Spazio", 620), MenuItem::new("Tempo più veloce", "+", 621), MenuItem::new("Tempo più lento", "-", 622)]),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            600 => {
                if let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) {
                    cx.reqs.push(Req::Open(cx.fs.node(f).parent));
                }
            }
            601 => self.export(cx),
            610 | 611 => self.undo(cx, id == 610),
            620 => self.toggle(cx),
            621 => self.tempo(cx, 5),
            622 => self.tempo(cx, -5),
            _ => {}
        }
    }
}
