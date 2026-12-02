//! Scacchi a schermo intero (`games/chess`): si apre dall'icona SCACCHI, si chiude con F4.
//! Il gioco non fa I/O: qui si collegano mouse, tastiera, timer, motore e disegno sul buffer di lavoro.

use crate::fb::Fb;
use crate::input::{GameEvent, Input, Pointer};
use crate::timer;
use alloc::boxed::Box;
use alloc::vec::Vec;
use chess::app::{Action, App, Key};
use chess::raster::{mix, Surface};
use chess::search::{TimeSource, TtEntry};
use haiku_gui::Key as GKey;

/// Voci della tabella di trasposizione (16 byte l'una): 256 KB, dentro l'heap da 2 MB.
const TT_ENTRIES: usize = 1 << 14;

/// Orologio del motore: millisecondi dal timer di sistema.
struct Ms;
impl TimeSource for Ms {
    fn now_ms(&self) -> u64 {
        timer::now_us() / 1000
    }
}

/// Il buffer di lavoro del framebuffer come `Surface` (pixel 0x00RRGGBB).
struct Back<'a> {
    px: &'a mut [u32],
    w: i32,
    h: i32,
}

impl Surface for Back<'_> {
    fn width(&self) -> i32 {
        self.w
    }
    fn height(&self) -> i32 {
        self.h
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        let p = &mut self.px[(y * self.w + x) as usize];
        *p = if a == 255 { rgb } else { mix(*p, rgb, a as u32) };
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            self.px[row + x0 as usize..row + x1.max(x0) as usize].fill(rgb);
        }
    }
}

pub struct Chess {
    app: App,
    tt: Vec<TtEntry>,
    ptr: Pointer,
    dirty: bool,
}

impl Chess {
    pub fn new(w: i32, h: i32) -> Box<Chess> {
        let mut app = App::new(w, h);
        app.seed = timer::now_us();
        app.tick(timer::now_us() / 1000);
        Box::new(Chess { app, tt: alloc::vec![TtEntry::default(); TT_ENTRIES], ptr: Pointer::new(w, h), dirty: true })
    }

    /// Instrada un evento. Ritorna `true` se il gioco va chiuso (F4).
    pub fn input(&mut self, ev: Input) -> bool {
        let key = match ev {
            Input::Key { key: Some(GKey::B), .. } => return true,
            Input::Key { key: Some(GKey::Up), .. } => Some(Key::Up),
            Input::Key { key: Some(GKey::Down), .. } => Some(Key::Down),
            Input::Key { key: Some(GKey::Left), .. } => Some(Key::Left),
            Input::Key { key: Some(GKey::Right), .. } => Some(Key::Right),
            Input::Key { key: None, ch: 0x0D } => Some(Key::Enter),
            Input::Key { key: None, ch: 0x1B } => Some(Key::Esc),
            Input::Key { key: None, ch } if ch >= 0x20 && ch < 0x7F => Some(Key::Char(ch)),
            _ => None,
        };
        if let Some(k) = key {
            let a = self.app.key(k);
            self.act(a);
            self.dirty = true;
        }
        if let Input::Mouse { dx, dy, .. } = ev {
            self.dirty |= dx != 0 || dy != 0;
        }
        if !matches!(ev, Input::Key { ch: 0x1B, .. }) {
            self.ptr.feed(&ev);
        }
        while let Some(e) = self.ptr.next() {
            if let GameEvent::Click { x, y } = e {
                let a = self.app.click(x, y);
                self.act(a);
                self.dirty = true;
            }
        }
        false
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::Hint => self.app.hint(&mut self.tt, &Ms),
            Action::Save => {
                // Nessun file utente su disco ancora: la partita va sulla seriale in PGN.
                let mut s = alloc::string::String::new();
                let _ = self.app.write_pgn(&mut s, "????.??.??");
                crate::console::puts("[scacchi] PGN della partita:\n");
                crate::console::puts(&s);
                self.app.set_message("Partita scritta in PGN sulla seriale (file su disco: da fare).");
            }
            Action::Load => self.app.set_message("Caricare da file non è ancora possibile: manca il file system utente."),
            Action::None => {}
        }
    }

    /// Un fotogramma: tempo, motore, disegno se serve.
    pub fn frame(&mut self, f: &Fb) {
        let now = timer::now_us() / 1000;
        let had_anim = self.app.anim.is_some();
        self.app.tick(now);
        if self.app.engine_to_move() {
            self.app.think(&mut self.tt, &Ms);
            self.app.tick(timer::now_us() / 1000);
            self.dirty = true;
        }
        let live = had_anim || self.app.anim.is_some() || self.app.clock.running.is_some();
        if !(self.dirty || live) {
            return;
        }
        let mut s = Back { px: f.back_px(), w: f.w, h: f.h };
        chess::draw::draw(&mut s, &self.app);
        cursor(&mut s, self.ptr.x, self.ptr.y);
        f.flush();
        self.dirty = false;
    }
}

/// Freccia del mouse: bianca con bordo scuro (bibbia grafica §13).
fn cursor(s: &mut Back, x: i32, y: i32) {
    let k = (s.h / 400).max(1);
    for row in 0..14 * k {
        let w = (row / k) * 2 / 3 + 1;
        for col in 0..w * k {
            let (px, py) = (x + col, y + row);
            if px < s.w && py < s.h {
                let edge = col < k || col >= (w - 1) * k || row >= 13 * k;
                s.blend(px, py, if edge { 0x10_21_39 } else { 0xFF_FF_FF }, 255);
            }
        }
    }
}
