//! Il costruttore di città (`games/citybuilder`), in finestra.
#![no_std]
#![no_main]
extern crate alloc;
#[path = "../../gioco.rs"]
mod gioco;
#[path = "../../heap.rs"]
mod heap;
#[path = "../../mate.rs"]
mod mate;
/// Regole e disegno sono quelli del programma sul PC.
#[allow(dead_code)]
#[path = "../../../games/citybuilder/src/logica.rs"]
mod logica;
#[allow(dead_code)]
#[path = "../../../games/citybuilder/src/menu.rs"]
mod menu;
#[allow(dead_code)]
#[path = "../../../games/citybuilder/src/raster.rs"]
mod raster;
#[allow(dead_code)]
#[path = "../../../games/citybuilder/src/view.rs"]
mod view;

use alloc::vec::Vec;
use gioco::kit::*;
pub use logica::*;
use menu::Screen;

const EDIFICI: [(Building, &[u8]); 6] = [
    (Building::House, b"Casa"),
    (Building::Farm, b"Fattoria"),
    (Building::Lumber, b"Segheria"),
    (Building::Quarry, b"Cava"),
    (Building::Market, b"Mercato"),
    (Building::Library, b"Biblioteca"),
];
/// Mosse: 0 turno, 1-6 cantiere, 7 demolisci, 8 mercante, 9 irrigazione.
const TURNO: u8 = 0;
const DEMOLISCI: u8 = 7;
const SCAMBIA: u8 = 8;
const IRRIGA: u8 = 9;

struct Citta {
    g: Game,
    /// La partita si salva come seme e mosse (3 byte l'una): rigiocate, la ridanno uguale.
    seme: u32,
    mosse: Vec<u8>,
    schermo: Screen,
    sporco: bool,
    bip: Option<(u32, u32)>,
}

fn partita(seme: u32) -> Game {
    Game::new(24, 12, seme as u64)
}

/// Fa la mossa nella casella `i`; falso se non si può.
fn muovi(g: &mut Game, m: u8, i: usize) -> bool {
    if g.status() != Status::Playing || i >= g.map.w * g.map.h {
        return false;
    }
    match m {
        TURNO => {
            g.end_turn();
            true
        }
        1..=6 => g.player.build(&g.map, i, EDIFICI[m as usize - 1].0).is_ok(),
        DEMOLISCI => g.player.demolish(i).is_ok(),
        SCAMBIA => g.player.trade_gold().is_ok(),
        IRRIGA => g.player.research_irrigation(),
        _ => false,
    }
}

impl Citta {
    fn nuova(&mut self, seme: u32) {
        (self.seme, self.g, self.schermo, self.sporco) = (seme, partita(seme), Screen::Play, true);
        self.mosse.clear();
    }
    fn fa(&mut self, m: u8) {
        let i = self.g.map.idx(self.g.cursor.0, self.g.cursor.1);
        let fatta = muovi(&mut self.g, m, i);
        if fatta && self.mosse.len() < 3900 {
            self.mosse.extend_from_slice(&[m, i as u8, (i >> 8) as u8]);
        }
        self.bip = Some(match (fatta, m) {
            (false, _) => (180, 80),
            (true, TURNO) => (520, 60),
            _ => (760, 40),
        });
        self.sporco = true;
    }
}

impl gioco::Gioco for Citta {
    fn punti(&self) -> usize {
        700_000
    }
    fn tasto(&mut self, k: u32) {
        self.sporco = true;
        if self.schermo != Screen::Play {
            if k == 13 || k == 32 {
                self.schermo = Screen::Play;
            }
            return;
        }
        if self.g.status() != Status::Playing && (k == 13 || k == 32) {
            return self.nuova(gioco::ms());
        }
        match k {
            K_LEFT => self.g.move_cursor(-1, 0),
            K_RIGHT => self.g.move_cursor(1, 0),
            K_UP => self.g.move_cursor(0, -1),
            K_DOWN => self.g.move_cursor(0, 1),
            0x31..=0x36 => self.fa((k - 0x30) as u8),
            0x78 => self.fa(DEMOLISCI),
            0x6D => self.fa(SCAMBIA),
            0x72 => self.fa(IRRIGA),
            13 | 32 | 0x74 => self.fa(TURNO),
            27 | 0x70 => self.schermo = Screen::Pause,
            _ => {}
        }
    }
    /// Il clic porta il cursore nella casella.
    fn clic(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.sporco = true;
        if self.schermo != Screen::Play {
            self.schermo = Screen::Play;
        } else if let Some(c) = view::casella(&self.g, w as usize, h as usize, x as f32, y as f32) {
            self.g.cursor = c;
        }
    }
    fn suono(&mut self) -> Option<(u32, u32)> {
        self.bip.take()
    }
    fn barra(&self, d: &mut Cmds) {
        d.menu(b"Costruisci");
        for (i, (_, nome)) in EDIFICI.iter().enumerate() {
            d.item(i as u16 + 1, 0, &[b'1' + i as u8], nome);
        }
        d.item(DEMOLISCI as u16, 0, b"X", b"Demolisci");
        d.menu(b"Partita");
        d.item(10, 0, b"T", b"Fine turno");
        d.item(SCAMBIA as u16, 0, b"M", b"Scambia 5 oro in 6 cibo");
        d.item(IRRIGA as u16, 0, b"R", b"Ricerca l'irrigazione");
        d.item(11, 0, b"", b"Nuova");
    }
    fn voce(&mut self, id: u16) {
        match id {
            11 => self.nuova(gioco::ms()),
            10 => self.fa(TURNO),
            _ => self.fa(id as u8),
        }
    }
    fn salva(&self, b: &mut [u8]) -> usize {
        b[..4].copy_from_slice(&self.seme.to_le_bytes());
        b[4..4 + self.mosse.len()].copy_from_slice(&self.mosse);
        4 + self.mosse.len()
    }
    fn carica(&mut self, b: &[u8]) {
        let Some((seme, mosse)) = b.split_first_chunk::<4>() else { return };
        self.nuova(u32::from_le_bytes(*seme));
        for m in mosse.chunks_exact(3) {
            muovi(&mut self.g, m[0], u16::from_le_bytes([m[1], m[2]]) as usize);
        }
        self.mosse.extend_from_slice(mosse);
    }
    fn disegna(&mut self, _ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        if !(nuovo || self.sporco) {
            return false;
        }
        self.sporco = false;
        let mut f = view::render(&self.g, w as usize, h as usize);
        view::overlay(&mut f, self.schermo);
        match self.g.status() {
            Status::Playing => {}
            Status::Won => view::cartello(&mut f, "Hai vinto!"),
            Status::Lost => view::cartello(&mut f, "Hai perso"),
            Status::Draw => view::cartello(&mut f, "Pareggio"),
        }
        for (o, c) in px.iter_mut().zip(&f.px) {
            *o = u32::from_be_bytes([0xFF, c[0], c[1], c[2]]);
        }
        true
    }
}

extern "C" fn run() -> ! {
    let seme = gioco::ms();
    gioco::gira(&mut Citta {
        g: partita(seme),
        seme,
        mosse: Vec::new(),
        schermo: Screen::Title,
        sporco: true,
        bip: None,
    })
}
gioco::avvio!(run);
