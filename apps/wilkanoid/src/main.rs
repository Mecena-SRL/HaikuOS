//! Wilkanoid in finestra.
#![no_std]
#![no_main]
#[path = "../../gioco.rs"]
mod gioco;

use gioco::kit::*;
use wilkanoid::{cmd_for, Cmd, Event, Game};

struct W {
    g: Game,
    prossimo: u32,
}

impl gioco::Gioco for W {
    fn barra(&self, d: &mut Cmds) {
        d.menu(b"Partita");
        d.item(100, 0, b"Esc", b"Pausa o menu");
    }
    fn voce(&mut self, _id: u16) {
        self.g.input(cmd_for(Event::Esc, 0, 0));
    }
    fn tasto(&mut self, k: u32) {
        self.g.input(match k {
            K_UP => Cmd::Up,
            K_DOWN => Cmd::Down,
            K_LEFT => Cmd::Left,
            K_RIGHT => Cmd::Right,
            13 | 32 => Cmd::Fire,
            27 => cmd_for(Event::Esc, 0, 0),
            _ => return,
        });
    }
    fn clic(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.g.input(cmd_for(Event::Click { x, y }, w, h));
    }
    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        // 60 passi al secondo; dopo una sosta lunga non si recupera.
        if ms.wrapping_sub(self.prossimo) > 200 {
            self.prossimo = ms;
        }
        let mut passi = 0;
        while ms >= self.prossimo && passi < 4 {
            self.g.tick();
            self.prossimo += 16 + (self.prossimo % 3 == 0) as u32;
            passi += 1;
        }
        if passi == 0 && !nuovo {
            return false;
        }
        wilkanoid::render::render(&self.g, px, w as usize, h as usize);
        true
    }
}

extern "C" fn run() -> ! {
    gioco::gira(&mut W { g: Game::new(gioco::ms()), prossimo: 0 })
}
gioco::avvio!(run);
