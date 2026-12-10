//! Finestra di un'app isolata: il suo codice gira fuori dal kernel (ring 3 / EL0) dietro la
//! sandbox; qui arrivano solo i suoi pixel (64x32, indici di colore) e partono i tasti.
//! Il kernel collega l'app con `set_hooks`; senza ganci la finestra lo dice e basta.
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;

pub const W: usize = 64;
pub const H: usize = 32;
/// Tasti speciali oltre Unicode, come `haiku_mk::sandbox::KEY_UP` e seguenti.
const KEY_UP: u32 = 0x11_0000;

#[derive(Clone, Copy)]
pub struct Hooks {
    /// Un turno all'app, poi copia i suoi pixel. Falso se l'app non c'è (più).
    pub frame: fn(&mut [u8; W * H]) -> bool,
    pub key: fn(u32),
    /// Finestra chiusa: l'app si chiude e le sue risorse tornano al sistema.
    pub close: fn(),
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
    px: [u8; W * H],
    alive: bool,
}

impl Iso {
    pub fn new() -> Iso {
        Iso { px: [0; W * H], alive: false }
    }
}

impl Drop for Iso {
    fn drop(&mut self) {
        if let Some(h) = hooks() {
            (h.close)();
        }
    }
}

impl App for Iso {
    fn kind(&self) -> AppKind {
        AppKind::Isolata
    }
    fn title(&self, _fs: &Fs) -> String {
        crate::lang::tr("Punto (app isolata)").into()
    }
    fn size(&self) -> (i32, i32) {
        (W as i32 * 6, H as i32 * 6)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        if !self.alive {
            p.text(r.x + 12, r.y + 12, th.fs, crate::lang::tr("App isolata non disponibile"), th.text2);
            return;
        }
        let pal = [th.window, th.accent, th.sep, th.red];
        let k = (r.w / W as i32).min(r.h / H as i32).max(1);
        let (ox, oy) = (r.x + (r.w - k * W as i32) / 2, r.y + (r.h - k * H as i32) / 2);
        for (i, &c) in self.px.iter().enumerate() {
            let (x, y) = ((i % W) as i32, (i / W) as i32);
            p.fill(Rect::new(ox + x * k, oy + y * k, k, k), pal[c as usize & 3]);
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
            (h.key)(code);
        }
        true
    }
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        let old = self.px;
        self.alive = hooks().is_some_and(|h| (h.frame)(&mut self.px));
        old != self.px
    }
}
