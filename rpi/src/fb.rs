//! Schermo del Raspberry Pi: framebuffer chiesto al firmware con la mailbox (canale 8, tag
//! delle proprietà). Disegno su una tela logica; la rotazione si applica nella copia allo schermo.

use core::ptr::{addr_of, addr_of_mut, read_volatile as rd, write_volatile as wr};
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;

#[path = "../../x86/kernel/src/font.rs"]
mod font;

pub const W: usize = 480;
pub const H: usize = 800;
const SCALA: i32 = 2;

#[repr(C, align(16))]
struct Msg([u32; 36]);
static mut MSG: Msg = Msg([0; 36]);
/// Tela logica: verticale W×H o, ruotata, H×W.
static mut TELA: [u32; W * H] = [0; W * H];

pub struct Schermo {
    fb: *mut u32,
    pitch: usize,
}

fn mailbox(base: usize, ch: u32, msg: *const u32) -> bool {
    let mb = base + 0xB880;
    let a = msg as u32 | ch;
    unsafe {
        while rd((mb + 0x38) as *const u32) & 0x8000_0000 != 0 {}
        wr((mb + 0x20) as *mut u32, a);
        loop {
            while rd((mb + 0x18) as *const u32) & 0x4000_0000 != 0 {}
            if rd(mb as *const u32) == a {
                return rd(msg.add(1)) == 0x8000_0000;
            }
        }
    }
}

impl Schermo {
    pub fn init(peri: usize) -> Option<Schermo> {
        let m: [u32; 36] = [
            36 * 4, 0,
            0x48003, 8, 8, W as u32, H as u32, // dimensione fisica
            0x48004, 8, 8, W as u32, H as u32, // virtuale
            0x48005, 4, 4, 32,                 // 32 bit
            0x48006, 4, 4, 0,                  // ordine BGR: in memoria 0x00RRGGBB
            0x40001, 8, 8, 4096, 0,            // alloca: indirizzo, dimensione
            0x40008, 4, 4, 0,                  // passo
            0, 0, 0, 0, 0, 0, 0,               // fine dei tag e riempimento
        ];
        unsafe {
            let p = addr_of_mut!(MSG.0) as *mut u32;
            for (i, v) in m.iter().enumerate() {
                wr(p.add(i), *v);
            }
            if !mailbox(peri, 8, p) {
                return None;
            }
            let fb = (rd(p.add(23)) & 0x3FFF_FFFF) as usize;
            let pitch = rd(p.add(28)) as usize;
            (fb != 0 && pitch >= W * 4).then_some(Schermo { fb: fb as *mut u32, pitch })
        }
    }

    /// Tela su cui disegnare, `w`×`h` logici (ruotata: H×W).
    pub fn tela(&mut self, ruotata: bool) -> Tela {
        let (w, h) = if ruotata { (H, W) } else { (W, H) };
        Tela { w, h }
    }

    /// Copia la tela sullo schermo; ruotata di 90° in senso orario se orizzontale.
    pub fn mostra(&mut self, ruotata: bool) {
        unsafe {
            let t = addr_of!(TELA) as *const u32;
            for y in 0..H {
                for x in 0..W {
                    // Logico ruotato (lx, ly) su H×W: lx = y, ly = W - 1 - x.
                    let v = if ruotata { rd(t.add((W - 1 - x) * H + y)) } else { rd(t.add(y * W + x)) };
                    wr(self.fb.add(y * self.pitch / 4 + x), v);
                }
            }
        }
    }
}

pub struct Tela {
    w: usize,
    h: usize,
}

impl Tela {
    fn px(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            unsafe { wr((addr_of_mut!(TELA) as *mut u32).add(y as usize * self.w + x as usize), c) }
        }
    }
}

impl Canvas for Tela {
    fn fill(&mut self, r: Rect, t: Tok) {
        let c = t.rgb();
        for y in r.y.max(0)..(r.y + r.h).min(self.h as i32) {
            for x in r.x.max(0)..(r.x + r.w).min(self.w as i32) {
                self.px(x, y, c);
            }
        }
    }
    fn text(&mut self, x: i32, y: i32, s: &str, t: Tok) {
        let c = t.rgb();
        let mut cx = x;
        for b in s.bytes() {
            let g = font::glyph(b);
            for (ry, riga) in g.iter().enumerate() {
                for col in 0..font::GLYPH_W {
                    if riga & (1 << (font::GLYPH_W - 1 - col)) != 0 {
                        let (px, py) = (cx + col as i32 * SCALA, y + ry as i32 * SCALA);
                        for d in 0..SCALA * SCALA {
                            self.px(px + d % SCALA, py + d / SCALA, c);
                        }
                    }
                }
            }
            cx += font::ADVANCE as i32 * SCALA;
        }
    }
}
