//! Orologio minimo: ora grande, cronometro e timer (minuti con + e −).
use super::mini::Hits;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use alloc::format;
use alloc::string::String;

pub struct Clock {
    /// Cronometro: avvio (ms) se in corsa, tempo accumulato.
    pub sw_start: Option<u32>,
    pub sw_acc: u32,
    /// Timer: durata impostata (minuti) e scadenza (ms) se attivo.
    pub timer_min: u32,
    pub timer_end: Option<u32>,
    pub rang: bool,
    hits: Hits,
    /// Ultimo decimo di secondo disegnato: si ridisegna solo quando cambia.
    shown: u32,
}

pub fn mmss(ms: u32) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02},{}", s / 60, s % 60, ms % 1000 / 100)
}

impl Clock {
    pub fn new() -> Clock {
        Clock { sw_start: None, sw_acc: 0, timer_min: 5, timer_end: None, rang: false, hits: Hits::default(), shown: 0 }
    }
    pub fn stopwatch(&self, now: u32) -> u32 {
        self.sw_acc + self.sw_start.map_or(0, |s| now.wrapping_sub(s))
    }
    pub fn toggle_sw(&mut self, now: u32) {
        match self.sw_start.take() {
            Some(s) => self.sw_acc += now.wrapping_sub(s),
            None => self.sw_start = Some(now),
        }
    }
    pub fn toggle_timer(&mut self, now: u32) {
        self.timer_end = match self.timer_end {
            Some(_) => None,
            None => Some(now.wrapping_add(self.timer_min * 60_000)),
        };
        self.rang = false;
    }
    /// Millisecondi rimasti al timer.
    pub fn left(&self, now: u32) -> u32 {
        self.timer_end.map_or(self.timer_min * 60_000, |e| (e.wrapping_sub(now) as i32).max(0) as u32)
    }
}

impl App for Clock {
    fn kind(&self) -> AppKind {
        AppKind::Clock
    }
    fn title(&self, _fs: &Fs) -> String {
        "Orologio".into()
    }
    fn size(&self) -> (i32, i32) {
        (420, 460)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let now = cx.now_ms;
        let t = cx.time;
        self.hits.clear();
        let big = (r.w / 5).min(72);
        p.text_center(Rect::new(r.x, r.y + 12, r.w, big * 5 / 4), big, &format!("{:02}:{:02}:{:02}", t.hour, t.min, t.sec), th.text, Weight::Bold);
        let mut y = r.y + 24 + big * 5 / 4;
        // Cronometro.
        p.text_b(r.x + 20, y, th.fs, "Cronometro", th.text2);
        y += th.fs + 8;
        p.text(r.x + 20, y, th.fs_title, &mmss(self.stopwatch(now)), th.text);
        let run = self.sw_start.is_some();
        self.hits.button(p, &th, Rect::new(r.r() - 196, y, 86, 28), if run { "Ferma" } else { "Avvia" }, !run, 1);
        self.hits.button(p, &th, Rect::new(r.r() - 102, y, 86, 28), "Azzera", false, 2);
        y += 52;
        // Timer.
        p.text_b(r.x + 20, y, th.fs, "Timer", th.text2);
        y += th.fs + 8;
        let left = self.left(now);
        if self.timer_end.is_some() && left == 0 && !self.rang {
            self.rang = true;
            cx.reqs.push(Req::Notify { app: AppKind::Clock, title: "Timer finito".into(), body: format!("{} minuti", self.timer_min) });
        }
        p.text(r.x + 20, y, th.fs_title, &mmss(left), if self.rang { th.red } else { th.text });
        let on = self.timer_end.is_some();
        self.hits.button(p, &th, Rect::new(r.r() - 196, y, 86, 28), if on { "Annulla" } else { "Avvia" }, !on, 3);
        self.hits.button(p, &th, Rect::new(r.r() - 102, y, 40, 28), "−", false, 4);
        self.hits.button(p, &th, Rect::new(r.r() - 56, y, 40, 28), "+", false, 5);
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // Cronometro o timer in corsa: un fotogramma ogni decimo; altrimenti uno al secondo.
        let step = if self.sw_start.is_some() || self.timer_end.is_some() { 100 } else { 1000 };
        let k = cx.now_ms / step;
        core::mem::replace(&mut self.shown, k) != k
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let now = cx.now_ms;
        match self.hits.at(x, y) {
            Some(1) => self.toggle_sw(now),
            Some(2) => {
                self.sw_start = None;
                self.sw_acc = 0;
            }
            Some(3) => self.toggle_timer(now),
            Some(4) if self.timer_end.is_none() => self.timer_min = self.timer_min.saturating_sub(1).max(1),
            Some(5) if self.timer_end.is_none() => self.timer_min = (self.timer_min + 1).min(180),
            _ => {}
        }
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, _m: Mods) -> bool {
        match k {
            Key::Char(' ') => self.toggle_sw(cx.now_ms),
            Key::Enter => self.toggle_timer(cx.now_ms),
            _ => return false,
        }
        true
    }
}
