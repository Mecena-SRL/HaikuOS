//! Kanade: componi musica su un rullo di pianoforte. Il brano è `suite::kanade::Song`
//! (lo stesso degli agenti MCP); qui il disegno, i clic e la riproduzione sull'uscita audio
//! comune. Clic su una casella: mette o toglie una nota di un ottavo. Spazio: suona/ferma.
//! +/−: tempo. Il file `.kanade` si salva a ogni modifica.
use crate::app::*;
use crate::fs::{Fs, Id};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use alloc::{format, string::String};
use suite::audio::Feeder;
use suite::kanade::{name, Note, Song};

/// Ottave mostrate: due, più la nota in cima.
const ROWS: i32 = 25;

pub struct Kanade {
    pub file: Option<Id>,
    pub doc: Song,
    /// Riproduzione: inizio (ms dell'orologio) e suono, se c'è una scheda.
    play: Option<(u32, Option<Feeder>)>,
    pos: u32,
    grid: Rect,
    btn: Rect,
    lo: u8,
    steps: u32,
}

impl Kanade {
    pub fn new(fs: &Fs, file: Option<Id>) -> Kanade {
        let doc = file.and_then(|f| fs.text(f)).and_then(|t| Song::from_text(t).ok()).unwrap_or_default();
        Kanade { file, doc, play: None, pos: 0, grid: Rect::default(), btn: Rect::default(), lo: 60, steps: 32 }
    }

    fn save(&self, fs: &mut Fs) {
        if let Some(f) = self.file.filter(|&f| fs.exists(f)) {
            fs.write(f, self.doc.to_text().into_bytes());
        }
    }

    fn toggle(&mut self, cx: &mut Ctx) {
        if self.play.take().is_some() {
            cx.media.out.release(AppKind::Kanade);
            return;
        }
        let feed = cx.media.out.live().then(|| {
            cx.media.out.claim(AppKind::Kanade);
            Feeder::new(self.doc.render(suite::audio::Sink::rate(&cx.media.out)))
        });
        self.play = Some((cx.now_ms, feed));
        self.pos = 0;
    }
}

impl App for Kanade {
    fn kind(&self) -> AppKind {
        AppKind::Kanade
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Kanade".into(), |f| fs.node(f).name.clone())
    }
    fn size(&self) -> (i32, i32) {
        (960, 640)
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        p.fill(r, th.window);
        // Barra: suona/ferma, tempo, note, durata.
        let bar = Rect::new(r.x, r.y, r.w, 40.min(r.h / 6));
        self.btn = Rect::new(bar.x + 10, bar.cy() - 13, 26, 26);
        p.circle(self.btn.cx(), self.btn.cy(), 13, th.accent);
        draw_sym(p, cx.icons, if self.play.is_some() { Sym::Pause } else { Sym::Play }, self.btn.inset(6), rgb(0xFFFFFF));
        let s = self.doc.ms() / 100;
        let info = format!("{} bpm   {} note   {}.{} s", self.doc.bpm, self.doc.notes.len(), s / 10, s % 10);
        p.text_fit(self.btn.r() + 12, bar.cy() - th.fs * 5 / 8, th.fs, &info, th.text2, bar.r() - self.btn.r() - 20, Weight::Regular);
        p.fill(Rect::new(r.x, bar.b(), r.w, 1), th.sep);
        // Rullo: tasti a sinistra, griglia di sedicesimi.
        let kw = if r.w < 600 { 34 } else { 52 };
        let area = Rect::new(r.x, bar.b() + 1, r.w, r.b() - bar.b() - 1);
        let rh = (area.h / ROWS).max(4);
        let end = self.doc.notes.iter().map(|n| n.at + n.len).max().unwrap_or(0);
        self.steps = end.div_ceil(16).max(2) * 16;
        self.lo = self.doc.notes.iter().map(|n| n.key).min().map_or(60, |k| (k / 12 * 12).min(127 - ROWS as u8 + 1));
        let cw = ((area.w - kw) / self.steps as i32).max(2);
        self.grid = Rect::new(area.x + kw, area.y, cw * self.steps as i32, rh * ROWS);
        let g = self.grid;
        for row in 0..ROWS {
            let key = self.lo + (ROWS - 1 - row) as u8;
            let y = g.y + row * rh;
            let black = matches!(key % 12, 1 | 3 | 6 | 8 | 10);
            p.fill(Rect::new(g.x, y, g.w, rh), if black { mix(th.window, th.text, 14) } else { th.window });
            p.fill(Rect::new(area.x, y, kw - 1, rh - 1), if black { mix(th.control, th.text, 150) } else { th.control });
            if key % 12 == 0 && rh >= 9 {
                p.text(area.x + 4, y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, &name(key), th.text2);
            }
            p.fill(Rect::new(g.x, y + rh - 1, g.w, 1), fade(th.sep, 120));
        }
        for s in 0..=self.steps {
            let c = if s % 16 == 0 { th.text3 } else if s % 4 == 0 { th.sep } else { fade(th.sep, 90) };
            p.fill(Rect::new(g.x + s as i32 * cw, g.y, 1, g.h), c);
        }
        for n in &self.doc.notes {
            let row = ROWS - 1 - (n.key as i32 - self.lo as i32);
            if (0..ROWS).contains(&row) {
                let nr = Rect::new(g.x + n.at as i32 * cw + 1, g.y + row * rh + 1, n.len as i32 * cw - 1, rh - 2);
                p.rrect(nr, 3.min(rh / 3), mix(th.accent, rgb(0xFFFFFF), 255 - n.vel as u32 * 2));
            }
        }
        if self.play.is_some() {
            let x = g.x + (self.pos as u64 * self.doc.bpm as u64 * cw as u64 / 15_000) as i32;
            p.fill(Rect::new(x, g.y, 2, g.h), th.red);
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if self.btn.contains(x, y) {
            return self.toggle(cx);
        }
        let g = self.grid;
        if !g.contains(x, y) {
            return;
        }
        let step = ((x - g.x) * self.steps as i32 / g.w) as u32;
        let key = self.lo + (ROWS - 1 - (y - g.y) * ROWS / g.h) as u8;
        let ns = &mut self.doc.notes;
        match ns.iter().position(|n| n.key == key && (n.at..n.at + n.len).contains(&step)) {
            Some(i) => _ = ns.remove(i),
            None => {
                ns.push(Note { at: step & !1, len: 2, key, vel: 100 });
                ns.sort_by_key(|n| (n.at, n.key));
            }
        }
        self.save(cx.fs);
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, _m: Mods) -> bool {
        match k {
            Key::Char(' ') => self.toggle(cx),
            Key::Char('+') => self.doc.bpm = (self.doc.bpm + 5).min(400),
            Key::Char('-') => self.doc.bpm = self.doc.bpm.saturating_sub(5).max(20),
            _ => return false,
        }
        if matches!(k, Key::Char('+' | '-')) {
            self.save(cx.fs);
        }
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let Some((t0, feed)) = &mut self.play else { return false };
        self.pos = cx.now_ms.wrapping_sub(*t0);
        if let (Some(f), Some(out)) = (feed, cx.media.out.sink(AppKind::Kanade)) {
            f.feed(out, cx.media.volume);
        }
        if self.pos > self.doc.ms() + 200 {
            self.play = None;
            cx.media.out.release(AppKind::Kanade);
        }
        true
    }
}
