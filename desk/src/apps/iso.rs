//! Finestra di un'app isolata: il suo codice gira fuori dal kernel (ring 3 / EL0) dietro la
//! sandbox; qui arrivano solo i suoi pixel (fino a `W`x`H`, indici di colore) e partono i tasti.
//! Il kernel collega l'app con `set_hooks`; senza ganci la finestra lo dice e basta.
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;

/// Finestra massima di un'app isolata (come `haiku_mk::userland::WIN_W`/`WIN_H`).
pub const W: usize = 160;
pub const H: usize = 240;

/// Programmi isolati noti al kernel: titolo e parte della finestra che usano.
pub struct Prog {
    pub title: &'static str,
    pub w: usize,
    pub h: usize,
}
pub const PROGS: [Prog; 1] = [Prog { title: "Punto (app isolata)", w: 64, h: 32 }];
/// Tasti speciali oltre Unicode, come `haiku_mk::sandbox::KEY_UP` e seguenti.
const KEY_UP: u32 = 0x11_0000;

#[derive(Clone, Copy)]
pub struct Hooks {
    /// Un turno all'app, poi copia i suoi pixel. Falso se l'app non c'è (più).
    pub frame: fn(u8, &mut [u8]) -> bool,
    pub key: fn(u8, u32),
    /// Finestra chiusa: l'app si chiude e le sue risorse tornano al sistema.
    pub close: fn(u8),
}

static mut HOOKS: Option<Hooks> = None;

/// Dal kernel, prima della scrivania (un solo thread).
pub fn set_hooks(h: Hooks) {
    // SAFETY: scritto una volta all'avvio, prima che la scrivania legga.
    unsafe { HOOKS = Some(h) };
}
fn hooks() -> Option<Hooks> {
    // SAFETY: vedi `set_hooks`.
    unsafe { *core::ptr::addr_of!(HOOKS) }
}

pub struct Iso {
    prog: u8,
    px: alloc::vec::Vec<u8>,
    alive: bool,
}

impl Iso {
    pub fn new(prog: u8) -> Iso {
        Iso { prog, px: alloc::vec![0; W * H], alive: false }
    }
    fn info(&self) -> &'static Prog {
        &PROGS[self.prog as usize]
    }
}

impl Drop for Iso {
    fn drop(&mut self) {
        if let Some(h) = hooks() {
            (h.close)(self.prog);
        }
    }
}

impl App for Iso {
    fn kind(&self) -> AppKind {
        AppKind::Isolata
    }
    fn title(&self, _fs: &Fs) -> String {
        crate::lang::tr(self.info().title).into()
    }
    fn size(&self) -> (i32, i32) {
        let p = self.info();
        let k = (384 / p.w).clamp(1, 6) as i32;
        (p.w as i32 * k, p.h as i32 * k)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        if !self.alive {
            p.text(r.x + 12, r.y + 12, th.fs, crate::lang::tr("App isolata non disponibile"), th.text2);
            return;
        }
        let pal = [th.window, th.accent, th.sep, th.red];
        let (pw, ph) = (self.info().w as i32, self.info().h as i32);
        let k = (r.w / pw).min(r.h / ph).max(1);
        let (ox, oy) = (r.x + (r.w - k * pw) / 2, r.y + (r.h - k * ph) / 2);
        for y in 0..ph {
            for x in 0..pw {
                let c = self.px[y as usize * W + x as usize];
                p.fill(Rect::new(ox + x * k, oy + y * k, k, k), pal[c as usize & 3]);
            }
        }
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, _m: Mods) -> bool {
        let code = match k {
            Key::Up => KEY_UP,
            Key::Down => KEY_UP + 1,
            Key::Left => KEY_UP + 2,
            Key::Right => KEY_UP + 3,
            Key::Char(c) => c as u32,
            _ => return false,
        };
        if let Some(h) = hooks() {
            (h.key)(self.prog, code);
        }
        true
    }
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        let old = self.px.clone();
        self.alive = hooks().is_some_and(|h| (h.frame)(self.prog, &mut self.px));
        old != self.px
    }
}
