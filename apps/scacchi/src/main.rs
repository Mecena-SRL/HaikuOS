//! Scacchi in finestra (`games/chess`). Il motore pensa sul core dell'app: la scrivania non se ne accorge.
#![no_std]
#![no_main]
#[path = "../../gioco.rs"]
mod gioco;

use chess::app::{Action, App, Key};
use chess::raster::{mix, Surface};
use chess::search::{TimeSource, TtEntry};
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;
use gioco::kit::*;

/// Voci della tabella di trasposizione (16 byte l'una).
const TT: usize = 1 << 16;
static mut TAVOLA: MaybeUninit<[TtEntry; TT]> = MaybeUninit::uninit();
static mut APP: MaybeUninit<App> = MaybeUninit::uninit();

struct Ms;
impl TimeSource for Ms {
    fn now_ms(&self) -> u64 {
        gioco::ms() as u64
    }
}

struct Foglio<'a>(&'a mut [u32], i32, i32);
impl Surface for Foglio<'_> {
    fn width(&self) -> i32 {
        self.1
    }
    fn height(&self) -> i32 {
        self.2
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        let p = &mut self.0[(y * self.1 + x) as usize];
        *p = if a == 255 { rgb } else { mix(*p, rgb, a as u32) };
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, x1) = (x.max(0), (x + w).min(self.1));
        for yy in y.max(0)..(y + h).min(self.2) {
            let r = (yy * self.1) as usize;
            self.0[r + x0 as usize..r + x1.max(x0) as usize].fill(rgb);
        }
    }
}

struct Scacchi {
    a: &'static mut App,
    tt: &'static mut [TtEntry],
    sporco: bool,
}

impl Scacchi {
    fn fa(&mut self, x: Action) {
        match x {
            Action::Hint => self.a.hint(self.tt, &Ms),
            Action::Save | Action::Load => self.a.set_message("Salvare e caricare le partite non è ancora possibile."),
            Action::None => {}
        }
        self.sporco = true;
    }
}

impl gioco::Gioco for Scacchi {
    fn misura(&mut self, w: i32, h: i32) {
        self.a.resize(w, h);
    }
    fn tasto(&mut self, k: u32) {
        let k = match k {
            K_UP => Key::Up,
            K_DOWN => Key::Down,
            K_LEFT => Key::Left,
            K_RIGHT => Key::Right,
            13 => Key::Enter,
            27 => Key::Esc,
            32..=126 => Key::Char(k as u8),
            _ => return,
        };
        let x = self.a.key(k);
        self.fa(x);
    }
    fn clic(&mut self, x: i32, y: i32, _w: i32, _h: i32) {
        let x = self.a.click(x, y);
        self.fa(x);
    }
    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        let prima = self.a.anim.is_some();
        self.a.tick(ms as u64);
        // La mossa dell'uomo si vede prima che il motore si metta a pensare: un giro dopo.
        if self.a.engine_to_move() && !self.sporco && !prima {
            self.a.think(self.tt, &Ms);
            self.a.tick(gioco::ms() as u64);
            self.sporco = true;
        }
        if !(nuovo || self.sporco || prima || self.a.anim.is_some() || self.a.clock.running.is_some()) {
            return false;
        }
        self.sporco = false;
        chess::draw::draw(&mut Foglio(px, w, h), self.a);
        true
    }
}

extern "C" fn run() -> ! {
    // SAFETY: un solo thread; le due statiche le usa solo il gioco.
    let (a, tt) = unsafe {
        let t = (*addr_of_mut!(TAVOLA)).as_mut_ptr().cast::<TtEntry>();
        (0..TT).for_each(|i| t.add(i).write(TtEntry::default()));
        ((*addr_of_mut!(APP)).write(App::new(880, 600)), core::slice::from_raw_parts_mut(t, TT))
    };
    a.seed = gioco::ms() as u64;
    a.tick(gioco::ms() as u64);
    gioco::gira(&mut Scacchi { a, tt, sporco: true })
}
gioco::avvio!(run);
