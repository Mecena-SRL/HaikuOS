//! Orologio isolato (ring 3 / EL0): ora grande, cronometro e timer, come l'Orologio della
//! scrivania. Ora con `Time`, tasti e clic con `Input`, pixel con `Draw`.
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use kit::*;

#[repr(C)]
struct Out {
    px: Px,
    reply: [u8; 16],
}
/// Manifest: schermo e tasti (`haiku-caps`). Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { px: [0; W * H], reply: [0; 16] };

/// Pulsanti: (x, y) dell'angolo, 48x32. 0-1 cronometro, 2-4 timer.
const BTN: [(usize, usize); 5] = [(4, 98), (56, 98), (4, 190), (56, 190), (108, 190)];

struct Clock {
    /// Cronometro: avvio (ms) se in corsa, tempo accumulato.
    sw_start: Option<u32>,
    sw_acc: u32,
    /// Timer: minuti impostati, scadenza (ms) se attivo.
    min: u32,
    end: Option<u32>,
}

impl Clock {
    fn sw(&self, now: u32) -> u32 {
        self.sw_acc + self.sw_start.map_or(0, |s| now.wrapping_sub(s))
    }
    fn left(&self, now: u32) -> u32 {
        self.end.map_or(self.min * 60_000, |e| (e.wrapping_sub(now) as i32).max(0) as u32)
    }
    fn press(&mut self, b: usize, now: u32) {
        match b {
            0 => match self.sw_start.take() {
                Some(s) => self.sw_acc += now.wrapping_sub(s),
                None => self.sw_start = Some(now),
            },
            1 => (self.sw_start, self.sw_acc) = (None, 0),
            2 => self.end = if self.end.is_some() { None } else { Some(now.wrapping_add(self.min * 60_000)) },
            3 if self.end.is_none() => self.min = self.min.saturating_sub(1).max(1),
            4 if self.end.is_none() => self.min = (self.min + 1).min(180),
            _ => {}
        }
    }
}

/// `n` in decimale con almeno `d` cifre, scritto in `b` da `i`; restituisce la fine.
fn num(b: &mut [u8], mut i: usize, n: u32, d: u32) -> usize {
    let mut p = 1;
    while p * 10 <= n || p < 10u32.pow(d - 1) {
        p *= 10;
    }
    while p > 0 {
        b[i] = b'0' + (n / p % 10) as u8;
        (i, p) = (i + 1, p / 10);
    }
    i
}

/// mm:ss, con i decimi se `tenth`.
fn mmss(b: &mut [u8; 12], ms: u32, tenth: bool) -> usize {
    let s = ms / 1000;
    let mut i = num(b, 0, s / 60, 2);
    b[i] = b':';
    i = num(b, i + 1, s % 60, 2);
    if tenth {
        b[i] = b',';
        i = num(b, i + 1, ms % 1000 / 100, 1);
    }
    i
}

/// Pulsante con simbolo: 0 avvia, 1 ferma (due barre), 2 azzera, 3 meno, 4 più, 5 annulla (quadrato).
fn button(px: &mut Px, (x, y): (usize, usize), sym: u8) {
    let main = sym <= 1 || sym == 5;
    rect(px, x, y, 48, 32, if main { ACC } else { KEY });
    let c = if main { BG } else { FG };
    let (cx, cy) = (x + 24, y + 16);
    match sym {
        0 => (0..14).for_each(|r| rect(px, cx - 4, cy - 7 + r, 1 + r.min(13 - r), 1, c)),
        1 => {
            rect(px, cx - 6, cy - 7, 4, 14, c);
            rect(px, cx + 2, cy - 7, 4, 14, c);
        }
        5 => rect(px, cx - 6, cy - 6, 12, 12, c),
        2 => glyph(px, b'C', cx - 4, cy - 7, 3, c),
        3 => glyph(px, b'-', cx - 4, cy - 7, 3, c),
        _ => glyph(px, b'+', cx - 4, cy - 7, 3, c),
    }
}

fn paint(px: &mut Px, c: &Clock, now: u32, day_s: u32) {
    px.fill(BG);
    let mut b = [0u8; 12];
    let mut i = num(&mut b, 0, day_s / 3600 % 24, 2);
    b[i] = b':';
    i = num(&mut b, i + 1, day_s / 60 % 60, 2);
    b[i] = b':';
    i = num(&mut b, i + 1, day_s % 60, 2);
    text_center(px, &b[..i], 14, 4, FG);
    // Cronometro.
    rect(px, 8, 52, W - 16, 1, KEY);
    let n = mmss(&mut b, c.sw(now), true);
    text_center(px, &b[..n], 64, 3, FG);
    button(px, BTN[0], if c.sw_start.is_some() { 1 } else { 0 });
    button(px, BTN[1], 2);
    // Timer: a tempo scaduto lampeggia nel colore d'accento.
    rect(px, 8, 144, W - 16, 1, KEY);
    let left = c.left(now);
    let rang = c.end.is_some() && left == 0;
    let n = mmss(&mut b, left, false);
    if !rang || now / 500 % 2 == 0 {
        text_center(px, &b[..n], 156, 3, if rang { ACC } else { FG });
    }
    button(px, BTN[2], if c.end.is_some() { 5 } else { 0 });
    button(px, BTN[3], 3);
    button(px, BTN[4], 4);
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut c = Clock { sw_start: None, sw_acc: 0, min: 5, end: None };
    let mut shown = u32::MAX;
    loop {
        call(&TIME, &mut out.reply);
        let (now, day_s) = (u32_at(&out.reply, 1), u32_at(&out.reply, 5));
        let mut dirty = false;
        loop {
            call(&INPUT, &mut out.reply);
            if out.reply[0] != 0x85 {
                break;
            }
            let k = u32_at(&out.reply, 1);
            let b = if k & CLICK != 0 {
                let (x, y) = ((k >> 12 & 0xFFF) as usize, (k & 0xFFF) as usize);
                BTN.iter().position(|&(bx, by)| (bx..bx + 48).contains(&x) && (by..by + 32).contains(&y))
            } else {
                match k {
                    0x20 => Some(0),
                    13 | 10 => Some(2),
                    0x2D => Some(3),
                    0x2B => Some(4),
                    _ => None,
                }
            };
            if let Some(b) = b {
                c.press(b, now);
                dirty = true;
            }
        }
        // Decimi se qualcosa corre, altrimenti secondi: si ridisegna solo quando cambia.
        let step = if c.sw_start.is_some() || c.end.is_some() { 100 } else { 1000 };
        let t = if step == 100 { now / 100 } else { day_s };
        if dirty || t != shown {
            shown = t;
            paint(&mut out.px, &c, now, day_s);
            call(&DRAW, &mut out.reply);
        }
        call(&IDLE, &mut out.reply);
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
