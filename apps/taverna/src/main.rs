//! Il gioco di carte da taverna (`games/gwent`), in finestra.
#![no_std]
#![no_main]
extern crate alloc;
#[path = "../../gioco.rs"]
mod gioco;
#[path = "../../heap.rs"]
mod heap;
/// Partita e disegno sono quelli del programma sul PC.
#[allow(dead_code)]
#[path = "../../../games/gwent/src/ui.rs"]
mod ui;
#[allow(dead_code)]
#[path = "../../../games/gwent/src/view.rs"]
mod view;

use gioco::kit::*;
use gwent::run::Run;
use gwent::Act;
use ui::Ui;
use view::{Hit, Pane};

fn mazzo_giocatore() -> [u8; 22] {
    gwent::cards::DECK_A
}
/// La run si salva da sé col giro dei giochi.
fn salva(_: &Run) {}

struct Taverna {
    ui: Ui,
    pane: Pane,
    sporco: bool,
    bip: Option<(u32, u32)>,
}

impl Taverna {
    fn mossa(&mut self, a: Act) {
        if self.ui.human(a) {
            self.bip = Some((if self.ui.g.over.is_some() { 440 } else { 660 }, 40));
        }
    }
    fn livello(&mut self) {
        self.ui.livello = (self.ui.livello + 1) % 3;
        self.ui.msg = ["Livello: facile.", "Livello: normale.", "Livello: difficile."][self.ui.livello as usize].into();
    }
}

impl gioco::Gioco for Taverna {
    fn punti(&self) -> usize {
        900_000
    }
    fn misura(&mut self, w: i32, h: i32) {
        // Prima si libera la vecchia: nello heap non ce ne stanno due grandi.
        self.pane = Pane::new(1, 1);
        self.pane = Pane::new(w as usize, h as usize);
    }
    fn tasto(&mut self, k: u32) {
        self.sporco = true;
        let finita = self.ui.g.over.is_some();
        let n = self.ui.g.side[0].hand.n as usize;
        match k {
            K_LEFT => self.ui.cur = self.ui.cur.saturating_sub(1),
            K_RIGHT => self.ui.cur = (self.ui.cur + 1).min(n.saturating_sub(1)),
            13 | 32 if finita => self.ui.restart(),
            13 | 32 => self.mossa(Act::Play(self.ui.cur)),
            0x70 => self.mossa(Act::Pass),
            0x31 => self.ui.compra(0),
            0x32 => self.ui.compra(1),
            0x6C => self.livello(),
            _ => {}
        }
    }
    fn clic(&mut self, x: i32, y: i32, _w: i32, _h: i32) {
        self.sporco = true;
        if self.ui.g.over.is_some() {
            return self.ui.restart();
        }
        let (dx, dy) = self.pane.to_design(x, y);
        match view::hit(dx, dy, self.ui.g.side[0].hand.n as usize, self.ui.cur) {
            Some(Hit::Pass) => self.mossa(Act::Pass),
            Some(Hit::Card(i)) => {
                self.ui.cur = i;
                self.mossa(Act::Play(i));
            }
            None => {}
        }
    }
    fn suono(&mut self) -> Option<(u32, u32)> {
        self.bip.take()
    }
    fn barra(&self, d: &mut Cmds) {
        d.menu(b"Partita");
        d.item(1, 0, b"", b"Nuova");
        d.item(2, 0, b"P", b"Passa");
        d.item(3, 0, b"L", b"Cambia livello");
        d.item(4, 0, b"1", b"Compra il primo jolly");
        d.item(5, 0, b"2", b"Compra il secondo jolly");
    }
    fn voce(&mut self, id: u16) {
        match id {
            1 => {
                self.ui.restart();
                self.sporco = true;
            }
            _ => self.tasto(match id {
                2 => 0x70,
                3 => 0x6C,
                4 => 0x31,
                _ => 0x32,
            }),
        }
    }
    fn salva(&self, b: &mut [u8]) -> usize {
        b[..10].copy_from_slice(&self.ui.run.to_bytes());
        b[10] = self.ui.livello;
        11
    }
    fn carica(&mut self, b: &[u8]) {
        let Some(run) = b.first_chunk::<10>().and_then(Run::from_bytes) else { return };
        self.ui.run = run;
        self.ui.livello = b.get(10).map_or(1, |&l| l.min(2));
        run.applica(&mut self.ui.g);
    }
    fn disegna(&mut self, _ms: u32, px: &mut [u32], _w: i32, _h: i32, nuovo: bool) -> bool {
        if !(nuovo || self.sporco) || self.pane.im.px.len() != px.len() {
            return false;
        }
        self.sporco = false;
        view::frame_into(&mut self.pane, &self.ui.g, &self.ui.run, self.ui.cur, &self.ui.msg);
        for (o, c) in px.iter_mut().zip(&self.pane.im.px) {
            *o = 0xFF00_0000 | c;
        }
        true
    }
}

extern "C" fn run() -> ! {
    gioco::gira(&mut Taverna { ui: Ui::new(gioco::ms()), pane: Pane::new(1, 1), sporco: true, bip: None })
}
gioco::avvio!(run);
