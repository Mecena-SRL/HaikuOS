//! Ottone, il platformer (`games/platformer`), in finestra.
#![no_std]
#![no_main]
#[path = "../../gioco.rs"]
mod gioco;

use core::ptr::addr_of_mut;
use gioco::kit::*;
use platformer::storage::{decode, encode, SAVE_LEN};
use platformer::{render, Game, State, BTN_JUMP, BTN_LEFT, BTN_RIGHT, BTN_RUN, BTN_START};

/// Piani lontani a metà risoluzione più la loro cache.
static mut SFONDO: [u32; 600_000] = [0; 600_000];

/// Il passo a 60 Hz: dopo una sosta lunga non si recupera.
fn passi(prossimo: &mut u32, ms: u32) -> u32 {
    if ms.wrapping_sub(*prossimo) > 200 {
        *prossimo = ms;
    }
    let mut n = 0;
    while ms >= *prossimo && n < 4 {
        *prossimo += 16 + (*prossimo % 3 == 0) as u32;
        n += 1;
    }
    n
}

fn tasto(k: u32) -> u8 {
    match k {
        K_LEFT => BTN_LEFT,
        K_RIGHT => BTN_RIGHT,
        K_UP | 32 => BTN_JUMP,
        13 => BTN_JUMP | BTN_START,
        K_DOWN | 0x78 => BTN_RUN,
        _ => 0,
    }
}

struct Ottone {
    g: Game,
    /// Tenuti, e premuti dall'ultimo passo (un tocco più breve di un fotogramma vale lo stesso).
    tenuti: u8,
    premuti: u8,
    prossimo: u32,
    visto: (u32, u8),
    /// Il livello aspetta un tasto: all’ingresso e dopo una vita persa, per non morire da fermi.
    fermo: bool,
    /// In pausa, e il velo già consegnato.
    pausa: bool,
    velato: bool,
}

impl gioco::Gioco for Ottone {
    fn punti(&self) -> usize {
        500_000
    }
    fn tasto(&mut self, k: u32) {
        if k == 27 || self.pausa {
            (self.pausa, self.velato, self.tenuti) = (!self.pausa, false, 0);
            return;
        }
        self.tenuti |= tasto(k);
        self.premuti |= tasto(k);
        // A partita finita ogni tasto del gioco la ricomincia, non solo Invio.
        if matches!(self.g.state, State::Over | State::Won) && tasto(k) != 0 {
            self.premuti |= BTN_START;
        }
        self.fermo &= tasto(k) == 0;
    }
    fn su(&mut self, k: u32) {
        self.tenuti &= !tasto(k);
    }
    fn barra(&self, d: &mut Cmds) {
        d.menu(b"Partita");
        d.item(100, self.pausa as u8 * 2, b"Esc", b"Pausa");
        d.status(b"Frecce: cammina \xc2\xb7 Spazio: salta \xc2\xb7 X: corri \xc2\xb7 Esc: pausa");
    }
    fn voce(&mut self, _id: u16) {
        (self.pausa, self.velato) = (!self.pausa, false);
    }
    fn stato(&self) -> u32 {
        self.pausa as u32
    }
    fn clic(&mut self, _x: i32, _y: i32, _w: i32, _h: i32) {
        self.pausa = false;
        if self.g.state != State::Playing {
            self.premuti |= BTN_START;
        }
    }
    fn salva(&self, b: &mut [u8]) -> usize {
        b[..SAVE_LEN].copy_from_slice(&encode(&self.g));
        SAVE_LEN
    }
    fn carica(&mut self, b: &[u8]) {
        decode(&mut self.g, b);
    }
    fn suono(&mut self) -> Option<(u32, u32)> {
        let ora = (self.g.coins, self.g.lives);
        let prima = core::mem::replace(&mut self.visto, ora);
        if ora.1 < prima.1 {
            Some((160, 220))
        } else {
            (ora.0 > prima.0).then_some((990, 40))
        }
    }
    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        let n = if self.pausa { 0 } else { passi(&mut self.prossimo, ms) };
        for _ in 0..n {
            let prima = (self.g.state, self.g.lives);
            if !(self.fermo && self.g.state == State::Playing) {
                self.g.update(self.tenuti | core::mem::take(&mut self.premuti));
            }
            let dopo = (self.g.state, self.g.lives);
            self.fermo |= dopo.0 == State::Playing && dopo != prima;
        }
        if n == 0 && !nuovo && !(self.pausa && !self.velato) {
            return false;
        }
        // SAFETY: un solo thread; lo sfondo lo usa solo il disegno.
        render::draw(&self.g, px, unsafe { &mut *addr_of_mut!(SFONDO) }, w as usize, h as usize);
        if self.pausa {
            gioco::velo(px, w, h);
            self.velato = true;
        }
        true
    }
}

extern "C" fn run() -> ! {
    gioco::gira(&mut Ottone { g: Game::new(), tenuti: 0, premuti: 0, prossimo: 0, visto: (0, 3), fermo: false, pausa: false, velato: false })
}
gioco::avvio!(run);
