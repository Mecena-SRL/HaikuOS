//! Corsa di kart (`games/kart`) in finestra: otto in pista, tre circuiti a giro.
#![no_std]
#![no_main]
#[path = "../../gioco.rs"]
mod gioco;

use gioco::kit::*;
use kart::kart::Input;
use kart::race::Race;
use kart::render;
use kart::track::TRACKS;

struct Kart {
    r: Race<'static>,
    pista: usize,
    in_: Input,
    sinistra: bool,
    destra: bool,
    pausa: bool,
    velato: bool,
    prossimo: u32,
}

impl Kart {
    fn via(&mut self, pista: usize) {
        self.pista = pista % TRACKS.len();
        self.r = Race::new(&TRACKS[self.pista], 8, gioco::ms() | 1);
        self.pausa = false;
    }
    fn comando(&mut self, k: u32, giu: bool) {
        match k {
            K_UP => self.in_.gas = giu,
            K_DOWN => self.in_.brake = giu,
            K_LEFT => self.sinistra = giu,
            K_RIGHT => self.destra = giu,
            32 => self.in_.item = giu,
            _ => {}
        }
        self.in_.steer = self.destra as i8 - self.sinistra as i8;
    }
    fn arrivato(&self) -> bool {
        self.r.karts[0].finish.is_some()
    }
}

impl gioco::Gioco for Kart {
    fn punti(&self) -> usize {
        600_000
    }
    fn tasto(&mut self, k: u32) {
        match k {
            27 => self.pausa = !self.pausa,
            13 if self.arrivato() => self.via(self.pista + 1),
            _ => self.comando(k, true),
        }
    }
    fn su(&mut self, k: u32) {
        self.comando(k, false);
    }
    fn clic(&mut self, _x: i32, _y: i32, _w: i32, _h: i32) {
        if self.arrivato() {
            self.via(self.pista + 1);
        }
    }
    fn barra(&self, d: &mut Cmds) {
        d.menu(b"Gara");
        d.item(100, self.pausa as u8 * 2, b"Esc", b"Pausa");
        d.item(101, 0, b"", b"Ricomincia");
        d.item(102, 0, b"", b"Circuito seguente");
        // «3\u{ba} \u{b7} giro 2 di 3», senza allocare.
        let k = &self.r.karts[0];
        let mut s = *b"Posto 0, giro 0 di 0 ";
        s[6] += self.r.order.iter().position(|&i| i == 0).unwrap_or(0) as u8 + 1;
        s[14] += (k.count as i32 + 1).clamp(1, TRACKS[self.pista].laps as i32) as u8;
        s[19] += TRACKS[self.pista].laps;
        d.status(if self.arrivato() { b"Arrivato: Invio per il circuito seguente" } else { &s[..20] });
    }
    fn voce(&mut self, id: u16) {
        match id {
            100 => self.pausa = !self.pausa,
            101 => self.via(self.pista),
            _ => self.via(self.pista + 1),
        }
    }
    fn stato(&self) -> u32 {
        let k = &self.r.karts[0];
        let posto = self.r.order.iter().position(|&i| i == 0).unwrap_or(0) as u32;
        posto | (k.count as u32 & 0xFF) << 4 | (self.arrivato() as u32) << 12 | (self.pausa as u32) << 13 | (self.pista as u32) << 14
    }
    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        if ms.wrapping_sub(self.prossimo) > 200 {
            self.prossimo = ms;
        }
        let mut n = 0;
        while ms >= self.prossimo && n < 4 {
            self.prossimo += 16 + (self.prossimo % 3 == 0) as u32;
            n += 1;
            if !self.pausa {
                self.r.tick(Some(self.in_));
            }
        }
        if !nuovo && if self.pausa { self.velato } else { n == 0 } {
            return false;
        }
        render::draw(&self.r, px, w as usize, h as usize, 0);
        if self.pausa {
            gioco::velo(px, w, h);
        }
        self.velato = self.pausa;
        true
    }
}

extern "C" fn run() -> ! {
    let r = Race::new(&TRACKS[0], 8, gioco::ms() | 1);
    gioco::gira(&mut Kart { r, pista: 0, in_: Input::default(), sinistra: false, destra: false, pausa: false, velato: false, prossimo: 0 })
}
gioco::avvio!(run);
