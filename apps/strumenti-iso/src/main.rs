//! Strumenti isolati (ring 3 / EL0), come `desk/src/apps/tools.rs`: la vista è quella del cuore
//! (`haiku-strumenti`, `Strumenti::vista`), disegnata qui coi comandi della scrivania, che dà le
//! misure dell'area (record 6). Mostra solo gli strumenti che la macchina ha; senza nessuno lo
//! dice e offre dei dati di prova. I driver li collegheranno con chiamate apposite.
//! Il ☰ «Vai» con `Declare`.
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use haiku_strumenti::{Al, Col, Misure, Pen, Rect, Size, Strumenti};
use kit::*;

/// Misure dalla scrivania (record 6): `K_SYS | w << 12 | h` area; `K_SYS | SYS_FONT | .. | fs` carattere.
const K_SYS: u32 = 0x8000_0000;
const SYS_FONT: u32 = 1 << 24;
const SYS_WHEEL: u32 = 1 << 25;
const K_SHIFT: u32 = 1 << 26;
/// Voci del ☰: 1-4 gli strumenti che ci sono, 5 i dati di prova.
const PROVA: u16 = 5;

#[repr(C)]
struct Out {
    cmds: [u8; 4096],
    reply: [u8; 16],
}
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 4096], reply: [0; 16] };

/// La `Pen` della vista sui comandi: l'area parte in (0, 0) del contenuto, il testo in punti.
struct Cm<'a, 'b> {
    d: &'a mut Cmds<'b>,
    m: Misure,
}

fn u(v: i32) -> u16 {
    v.clamp(0, 0xFFFF) as u16
}

fn colore(c: Col) -> u8 {
    match c {
        Col::Text => T_TEXT,
        Col::Text2 => T_TEXT2,
        Col::Text3 => T_TEXT3,
        Col::Group => T_SIDEBAR,
        Col::Accent => T_ACCENT,
        Col::Red => T_RED,
        Col::Green => 7,
        Col::Window => T_WINDOW,
        Col::Sep => T_SEP,
    }
}

impl Pen for Cm<'_, '_> {
    fn rect(&mut self, r: Rect, rad: i32, c: Col) {
        self.d.rect(u(r.x), u(r.y), u(r.w), u(r.h), rad.clamp(0, 255) as u8, colore(c));
    }
    fn text(&mut self, r: Rect, al: Al, size: Size, c: Col, s: &str) {
        // Stile: bit 0 grassetto (i titoli), bit 1 a destra, bit 3 accorciato; il centro è w > 0.
        let st = match al {
            Al::Left => 8,
            Al::Center => 0,
            Al::Right => 2,
        } | (size == Size::Title) as u8;
        self.d.text_st(u(r.x), u(r.y), u(r.w), self.m.corpo(size).clamp(2, 255) as u8, colore(c), st, s.as_bytes());
    }
    fn circle(&mut self, x: i32, y: i32, rad: i32, c: Col) {
        self.d.circle(u(x), u(y), rad.clamp(0, 255) as u8, colore(c));
    }
    fn button(&mut self, r: Rect, label: &str, main: bool) {
        self.d.button_h(u(r.x), u(r.y), u(r.w), u(r.h), label.as_bytes(), main);
    }
}

fn declare(d: &mut Cmds, st: &Strumenti, reply: &mut [u8; 16]) {
    let (pag, n) = st.pagine();
    d.menu(b"Vai");
    for (i, p) in pag[..n].iter().enumerate() {
        d.item(i as u16 + 1, (*p == st.pagina) as u8 * 2, &[b'C', b't', b'r', b'l', b' ', b'1' + i as u8], p.nome().as_bytes());
    }
    // I dati di prova solo dove non c'è niente di vero: toglierebbero quello che c'è.
    if st.esempio || n == 0 {
        if n > 0 {
            d.sep();
        }
        d.item(PROVA, 0, b"", if st.esempio { b"Fine esempio" } else { b"Mostra un esempio" });
    }
    d.sys();
    d.declare(reply);
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut st = Strumenti::new();
    let mut m = Misure::new(460, 440, 13);
    let mut dirty = true;
    loop {
        if dirty {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            st.vista(&mut Cm { d: &mut d, m }, m);
            d.send(&mut out.reply);
            declare(&mut d, &st, &mut out.reply);
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            dirty = false;
            continue;
        };
        dirty = true;
        if k & K_SYS != 0 {
            let f = |s: u32, n: u32| (k >> s & n) as i32;
            if k & SYS_WHEEL != 0 {
                dirty = false;
            } else if k & SYS_FONT != 0 {
                m = Misure::new(m.w, m.h, f(0, 63).max(8));
            } else {
                (m.w, m.h) = (f(12, 0xFFF), f(0, 0xFFF));
            }
        } else if k & K_MENU != 0 {
            match (k & 0xFFFF) as u16 {
                PROVA if st.esempio => st.fine_esempio(),
                PROVA => st.esempio(),
                i => {
                    st.vai(i as usize - 1);
                }
            }
        } else if k & CLICK != 0 {
            dirty = st.tocco_vista(m, (k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
        } else if k & K_CTRL != 0 {
            dirty = (k & 0xFF).checked_sub('1' as u32).is_some_and(|i| st.vai(i as usize));
        } else {
            dirty = match k & !K_SHIFT {
                K_RIGHT => st.vicina(1),
                K_LEFT => st.vicina(-1),
                9 => st.vicina(if k & K_SHIFT != 0 { -1 } else { 1 }),
                _ => false,
            };
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
