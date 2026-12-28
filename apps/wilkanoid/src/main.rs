//! Wilkanoid in finestra.
#![no_std]
#![no_main]
#[path = "../../gioco.rs"]
mod gioco;

use gioco::kit::*;
use wilkanoid::{cmd_for, Cmd, Event, Game, Storage, BLOB_LEN};

struct W {
    g: Game,
    prossimo: u32,
    /// Punti e vite già suonati.
    visto: (u32, u8),
}

/// L'archivio del gioco sopra i byte che `gioco` legge e scrive.
struct Mem<'a>(&'a mut [u8]);
impl Storage for Mem<'_> {
    fn load(&self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.0.len());
        out[..n].copy_from_slice(&self.0[..n]);
        n
    }
    fn save(&mut self, d: &[u8]) -> bool {
        self.0[..d.len()].copy_from_slice(d);
        true
    }
}

impl gioco::Gioco for W {
    fn salva(&self, b: &mut [u8]) -> usize {
        self.g.save_to(&mut Mem(b));
        BLOB_LEN
    }
    fn carica(&mut self, b: &[u8]) {
        let mut v = [0; BLOB_LEN];
        if b.len() == BLOB_LEN {
            v.copy_from_slice(b);
            self.g.load_from(&Mem(&mut v));
        }
    }
    fn suono(&mut self) -> Option<(u32, u32)> {
        let ora = (self.g.score, self.g.lives);
        let prima = core::mem::replace(&mut self.visto, ora);
        if ora.1 < prima.1 {
            Some((160, 220))
        } else {
            (ora.0 > prima.0).then_some((880, 30))
        }
    }
    fn barra(&self, d: &mut Cmds) {
        d.menu(b"Partita");
        d.item(100, 0, b"Esc", b"Pausa o menu");
    }
    fn voce(&mut self, _id: u16) {
        self.g.input(cmd_for(Event::Esc, 0, 0));
    }
    fn tasto(&mut self, k: u32) {
        self.g.input(match k {
            K_UP | 0x77 => Cmd::Up,
            K_DOWN | 0x73 => Cmd::Down,
            K_LEFT | 0x61 => Cmd::Left,
            K_RIGHT | 0x64 => Cmd::Right,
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
    gioco::gira(&mut W { g: Game::new(gioco::ms()), prossimo: 0, visto: (0, 0) })
}
gioco::avvio!(run);
