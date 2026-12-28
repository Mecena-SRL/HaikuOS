//! Carte napoletane in finestra (`games/napoletane`).
#![no_std]
#![no_main]
#[path = "../../gioco.rs"]
mod gioco;

use gioco::kit::*;
use haiku_gui::palette::ACCENTS;
use haiku_gui::render::Canvas;
use haiku_gui::layout::Rect;
use haiku_gui::Tok;
use napoletane::app::{App, Key};

/// Inchiostro, carta e sigillo di «Carta e luce»; il quarto è l'accento del sistema.
const TEMA: [u32; 4] = [0x0D_1B_2E, 0xFF_FC_F7, 0xC0_3A_20, 0x95_AC_F3];

/// Il `Canvas` della vista sopra la bitmap: un pixel logico per pixel.
struct Foglio<'a>(&'a mut [u32], i32, i32, u32);

fn col(t: Tok, accento: u32) -> u32 {
    match t {
        Tok::T0 => TEMA[0],
        Tok::T1 => TEMA[1],
        Tok::T2 => TEMA[2],
        Tok::T3 => accento,
        Tok::A(k) => ACCENTS[k as usize % ACCENTS.len()],
    }
}

impl Canvas for Foglio<'_> {
    fn smooth(&self) -> bool {
        true
    }
    fn blend(&mut self, x: i32, y: i32, a: u8, t: Tok) {
        if x >= 0 && y >= 0 && x < self.1 && y < self.2 {
            let p = &mut self.0[(y * self.1 + x) as usize];
            let (c, a) = (col(t, self.3), a as u32 + (a as u32 >> 7));
            let m = |s: u32| ((c >> s & 255) * a + (*p >> s & 255) * (256 - a)) >> 8 << s;
            *p = m(16) | m(8) | m(0);
        }
    }
    fn fill(&mut self, r: Rect, t: Tok) {
        let (x0, x1) = (r.x.max(0), (r.x + r.w).min(self.1));
        for y in r.y.max(0)..(r.y + r.h).min(self.2) {
            let o = (y * self.1) as usize;
            if x0 < x1 {
                self.0[o + x0 as usize..o + x1 as usize].fill(col(t, self.3));
            }
        }
    }
    fn rect_rounded(&mut self, r: Rect, radius: i32, t: Tok) {
        let rad = radius.clamp(0, r.w.min(r.h) / 2);
        self.fill(Rect::new(r.x, r.y + rad, r.w, r.h - 2 * rad), t);
        for j in 0..rad {
            // Mezza corda del cerchio d'angolo alla riga `j`, in mezzi pixel.
            let d = 2 * (rad - j) - 1;
            let mut i = 0;
            while i < rad && (2 * (rad - i) - 1).pow(2) + d * d > 4 * rad * rad {
                i += 1;
            }
            for y in [r.y + j, r.y + r.h - 1 - j] {
                self.fill(Rect::new(r.x + i, y, r.w - 2 * i, 1), t);
            }
        }
    }
    fn text(&mut self, _x: i32, _y: i32, _s: &str, _t: Tok) {}
}

struct Carte {
    a: App,
    accento: u32,
    mossa: u32,
    visto: (u32, u8, bool),
    sporco: bool,
}

impl gioco::Gioco for Carte {
    fn tema(&mut self, _scuro: bool, accento: u32) {
        // Schiarito: si legge sul panno e sulla riga scura.
        self.accento = (accento >> 1 & 0x7F_7F_7F) + 0x7F_7F_7F;
    }
    /// I punteggi: partite, vinte, mani, mano migliore, per i quattro giochi.
    fn salva(&self, b: &mut [u8]) -> usize {
        let r = &self.a.records;
        for (i, v) in [r.played, r.won, r.hands, r.best].into_iter().flatten().enumerate() {
            b[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        32
    }
    fn carica(&mut self, b: &[u8]) {
        if b.len() == 32 {
            let r = &mut self.a.records;
            for (i, v) in r.played.iter_mut().chain(&mut r.won).chain(&mut r.hands).chain(&mut r.best).enumerate() {
                *v = u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
            }
        }
    }
    fn suono(&mut self) -> Option<(u32, u32)> {
        let m = self.a.last_move as u32;
        (m != core::mem::replace(&mut self.mossa, m)).then_some((440, 40))
    }
    fn barra(&self, d: &mut Cmds) {
        d.menu(b"Partita");
        d.item(100, 0, b"Esc", b"Menu delle carte");
        d.item(101, 0, b"Backspace", b"Indietro");
    }
    fn voce(&mut self, id: u16) {
        self.a.key(if id == 100 { Key::Menu } else { Key::Back });
        self.sporco = true;
    }
    fn tasto(&mut self, k: u32) {
        self.a.key(match k {
            K_UP => Key::Up,
            K_DOWN => Key::Down,
            K_LEFT => Key::Left,
            K_RIGHT => Key::Right,
            13 | 32 => Key::Ok,
            8 => Key::Back,
            27 => Key::Menu,
            _ => return,
        });
        self.sporco = true;
    }
    fn clic(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.a.click(x, y, w, h);
        self.sporco = true;
    }
    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        self.a.tick(ms);
        let ora = (self.a.last_move as u32, self.a.screen as u8, self.a.banner.is_some());
        if !(nuovo || self.sporco || self.a.animating() || ora != self.visto) {
            return false;
        }
        (self.visto, self.sporco) = (ora, false);
        napoletane::view::draw(&mut Foglio(px, w, h, self.accento), &self.a, w, h);
        true
    }
}

extern "C" fn run() -> ! {
    gioco::gira(&mut Carte { a: App::new(gioco::ms() | 1), accento: TEMA[3], mossa: 0, visto: (0, 0, false), sporco: true })
}
gioco::avvio!(run);
