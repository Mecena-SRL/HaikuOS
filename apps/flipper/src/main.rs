//! Il flipper (`games/pinball`, «Lamplight»), in finestra.
#![no_std]
#![no_main]
extern crate alloc;
#[path = "../../gioco.rs"]
mod gioco;
#[path = "../../heap.rs"]
mod heap;
/// Il disegno del tavolo è quello del programma di prova sul PC.
#[allow(dead_code)]
#[path = "../../../games/pinball/src/screen.rs"]
mod screen;

/// Le funzioni con la virgola che `core` non ha.
mod mate {
    pub trait Mate {
        fn sqrt(self) -> f32;
        fn floor(self) -> f32;
        fn ceil(self) -> f32;
        fn sin(self) -> f32;
        fn cos(self) -> f32;
    }
    impl Mate for f32 {
        fn sqrt(self) -> f32 {
            // SAFETY: SSE è di ogni x86-64.
            unsafe {
                use core::arch::x86_64::*;
                _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(self)))
            }
        }
        fn floor(self) -> f32 {
            let t = self as i32 as f32;
            t - (t > self) as i32 as f32
        }
        fn ceil(self) -> f32 {
            -Mate::floor(-self)
        }
        /// Parabola raddrizzata: errore sotto lo 0,1%, per disegnare basta.
        fn sin(self) -> f32 {
            use core::f32::consts::{PI, TAU};
            let x = self - TAU * Mate::floor((self + PI) / TAU);
            let y = 4.0 / PI * x - 4.0 / (PI * PI) * x * x.abs();
            0.225 * (y * y.abs() - y) + y
        }
        fn cos(self) -> f32 {
            Mate::sin(self + core::f32::consts::FRAC_PI_2)
        }
    }
}

use gioco::kit::*;
use pinball::{Input, Pinball, State};
use screen::{Renderer, Screen, Ui};

struct Flipper {
    g: Pinball,
    ui: Ui,
    disegno: Renderer,
    giu: Input,
    prossimo: u32,
    sporco: bool,
    punti_fatti: u32,
}

impl Flipper {
    fn comando(&mut self, k: u32, giu: bool) {
        match k {
            K_LEFT | 0x7A => self.giu.left = giu,
            K_RIGHT | 0x6D => self.giu.right = giu,
            32 | K_DOWN => self.giu.plunger = giu,
            _ => {}
        }
    }
    fn avvia(&mut self) {
        self.g.reset();
        self.ui.screen = Screen::Play;
    }
}

impl gioco::Gioco for Flipper {
    fn suono(&mut self) -> Option<(u32, u32)> {
        let prima = core::mem::replace(&mut self.punti_fatti, self.g.score);
        (self.g.score > prima).then_some((880, 30))
    }
    fn punti(&self) -> usize {
        220_000
    }
    fn tasto(&mut self, k: u32) {
        self.sporco = true;
        match (self.ui.screen, k) {
            (Screen::Title, K_UP) => self.ui.sel = 0,
            (Screen::Title, K_DOWN) => self.ui.sel = 1,
            (Screen::Title, 13 | 32) if self.ui.sel == 0 => self.avvia(),
            (Screen::Title, 13 | 32) => self.ui.screen = Screen::Scores,
            (Screen::Scores, _) => self.ui.screen = Screen::Title,
            (Screen::Over, 13 | 32) => self.avvia(),
            (Screen::Over, 27 | 8) => self.ui.screen = Screen::Title,
            (Screen::Pause, 13 | 32 | 0x70) => self.ui.screen = Screen::Play,
            (Screen::Play, 0x70 | 27) => self.ui.screen = Screen::Pause,
            (Screen::Play, _) => self.comando(k, true),
            _ => {}
        }
    }
    fn su(&mut self, k: u32) {
        self.comando(k, false);
    }
    /// Come un tasto: sinistra o destra della finestra muovono quella paletta per un colpo.
    fn clic(&mut self, x: i32, _y: i32, w: i32, _h: i32) {
        if self.ui.screen != Screen::Play {
            self.tasto(13);
        } else if x < w / 2 {
            self.giu.left = !self.giu.left;
        } else {
            self.giu.right = !self.giu.right;
        }
    }
    fn barra(&self, d: &mut Cmds) {
        d.menu(b"Partita");
        d.item(1, 0, b"", b"Nuova");
        d.item(2, 0, b"", b"Classifica");
    }
    fn voce(&mut self, id: u16) {
        match id {
            1 => self.avvia(),
            _ => self.ui.screen = Screen::Scores,
        }
        self.sporco = true;
    }
    fn salva(&self, b: &mut [u8]) -> usize {
        for (o, p) in b.chunks_mut(4).zip(self.ui.top) {
            o.copy_from_slice(&p.to_le_bytes());
        }
        20
    }
    fn carica(&mut self, b: &[u8]) {
        for (p, o) in self.ui.top.iter_mut().zip(b.chunks_exact(4)) {
            *p = u32::from_le_bytes([o[0], o[1], o[2], o[3]]);
        }
        self.g.high = self.ui.top[0];
    }
    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        // Il gioco va a 60 passi al secondo; dopo una sosta lunga non si recupera.
        if ms.wrapping_sub(self.prossimo) > 200 {
            self.prossimo = ms;
        }
        while ms >= self.prossimo {
            self.prossimo += 16 + (self.prossimo % 3 == 0) as u32;
            if self.ui.screen != Screen::Play {
                continue;
            }
            self.g.tick(self.giu);
            self.sporco = true;
            if self.g.state == State::Over {
                let mut t = [0; 6];
                t[..5].copy_from_slice(&self.ui.top);
                t[5] = self.g.score;
                t.sort_unstable_by(|a, b| b.cmp(a));
                self.ui.top.copy_from_slice(&t[..5]);
                self.ui.screen = Screen::Over;
            }
        }
        if !(nuovo || self.sporco) {
            return false;
        }
        self.sporco = false;
        let f = self.disegno.frame(&self.g, &self.ui, w as usize, h as usize);
        for (o, c) in px.iter_mut().zip(f.px) {
            *o = u32::from_be_bytes([0xFF, c[0], c[1], c[2]]);
        }
        true
    }
}

extern "C" fn run() -> ! {
    gioco::gira(&mut Flipper {
        g: Pinball::new(),
        ui: Ui::new(Screen::Title),
        disegno: Renderer::new(),
        giu: Input::default(),
        prossimo: 0,
        sporco: true,
        punti_fatti: 0,
    })
}
gioco::avvio!(run);
