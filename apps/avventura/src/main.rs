//! L'avventura a mappe e sfide tra creature (`games/rpg`), in finestra.
#![no_std]
#![no_main]
#[path = "../../gioco.rs"]
mod gioco;

use gioco::kit::*;
use haiku_editor::gui::Canvas;
use rpg::battle::Creature;
use rpg::{draw, Button, Game, Mode};

struct Avventura {
    g: Game,
    sporco: bool,
    prossimo: u32,
    /// Suono da fare: una voce che parla o una sfida che comincia.
    bip: Option<(u32, u32)>,
}

impl Avventura {
    fn premi(&mut self, b: Button) {
        let prima = self.g.mode;
        self.g.press(b);
        if self.g.mode != prima {
            self.bip = match self.g.mode {
                Mode::Fight => Some((440, 150)),
                Mode::Talk => Some((660, 40)),
                Mode::Walk => None,
            };
        }
        self.sporco = true;
    }
}

/// Posizione, borsa e le tre creature: 4 + 3 + 3 x 6 byte. Una sfida non si salva a metà.
const SALVATO: usize = 25;

impl gioco::Gioco for Avventura {
    fn suono(&mut self) -> Option<(u32, u32)> {
        self.bip.take()
    }
    fn punti(&self) -> usize {
        600_000
    }
    fn tasto(&mut self, k: u32) {
        self.premi(match k {
            K_UP => Button::Up,
            K_DOWN => Button::Down,
            K_LEFT => Button::Left,
            K_RIGHT => Button::Right,
            13 | 32 => Button::A,
            8 | 27 => Button::B,
            _ => return,
        });
    }
    fn clic(&mut self, _x: i32, _y: i32, _w: i32, _h: i32) {
        self.premi(Button::A);
    }
    fn salva(&self, b: &mut [u8]) -> usize {
        let g = &self.g;
        if g.mode != Mode::Walk {
            return 0;
        }
        b[..7].copy_from_slice(&[g.map, g.x as u8, g.y as u8, g.dir as u8, g.n as u8, g.active as u8, g.flags]);
        for (c, o) in g.party.iter().zip(b[7..SALVATO].chunks_mut(6)) {
            let (xp, hp) = (c.xp.to_le_bytes(), (c.hp as i16).to_le_bytes());
            o.copy_from_slice(&[c.sp as u8, c.lv, xp[0], xp[1], hp[0], hp[1]]);
        }
        b[SALVATO] = g.balls.min(255) as u8;
        SALVATO + 1
    }
    fn carica(&mut self, b: &[u8]) {
        if b.len() != SALVATO + 1 || b[3] > 3 || !(1..=3).contains(&b[4]) || b[5] >= b[4] {
            return;
        }
        let g = &mut self.g;
        (g.map, g.x, g.y, g.dir) = (b[0], b[1] as i32, b[2] as i32, b[3] as usize);
        (g.n, g.active, g.flags, g.balls) = (b[4] as usize, b[5] as usize, b[6], b[SALVATO] as u32);
        for (c, o) in g.party.iter_mut().zip(b[7..SALVATO].chunks(6)) {
            *c = Creature { sp: o[0] as usize, lv: o[1], xp: u16::from_le_bytes([o[2], o[3]]), hp: i16::from_le_bytes([o[4], o[5]]) as i32 };
        }
        self.sporco = true;
    }
    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        // La transizione a barre avanza a 60 passi al secondo.
        if self.g.fade > 0 && ms.wrapping_sub(self.prossimo) >= 16 {
            self.prossimo = ms;
            self.g.tick();
            self.sporco = true;
        }
        if !(nuovo || self.sporco) {
            return false;
        }
        self.sporco = false;
        draw::draw(&mut Canvas { px, w: w as usize, h: h as usize }, &self.g);
        true
    }
}

extern "C" fn run() -> ! {
    gioco::gira(&mut Avventura { g: Game::new(gioco::ms()), sporco: true, prossimo: 0, bip: None })
}
gioco::avvio!(run);
