//! Orologio isolato (ring 3 / EL0): ora grande, cronometro e timer, come l'Orologio della
//! scrivania. Ora con `Time`, tasti e clic con `Input`, disegno con `Paint` (testo e
//! rettangoli resi dalla scrivania col suo tema).
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use kit::*;

/// Finestra in punti (come `haiku_desk::apps::iso::PROGS`).
const WW: u16 = 360;

#[repr(C)]
struct Out {
    cmds: [u8; 2048],
    reply: [u8; 16],
}
/// Manifest: schermo e tasti (`haiku-caps`). Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 2048], reply: [0; 16] };

/// Pulsanti (x, y, w), alti 32: 0-1 cronometro, 2-4 timer.
const BTN: [(u16, u16, u16); 5] = [(176, 150, 80), (264, 150, 72), (176, 262, 80), (264, 262, 32), (304, 262, 32)];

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

fn paint(d: &mut Cmds, c: &Clock, now: u32, day_s: u32) {
    let mut b = [0u8; 12];
    let mut i = num(&mut b, 0, day_s / 3600 % 24, 2);
    b[i] = b':';
    i = num(&mut b, i + 1, day_s / 60 % 60, 2);
    b[i] = b':';
    i = num(&mut b, i + 1, day_s % 60, 2);
    d.text(0, 20, WW, 64, T_TEXT, true, &b[..i]);
    // Cronometro.
    d.rect(20, 108, WW - 40, 1, 0, T_SEP);
    d.text(24, 120, 0, 0, T_TEXT2, true, b"Cronometro");
    let n = mmss(&mut b, c.sw(now), true);
    d.text(24, 150, 0, 28, T_TEXT, false, &b[..n]);
    let run = c.sw_start.is_some();
    let (x, y, w) = BTN[0];
    d.button(x, y, w, if run { b"Ferma" } else { b"Avvia" }, !run);
    let (x, y, w) = BTN[1];
    d.button(x, y, w, b"Azzera", false);
    // Timer: a tempo scaduto in rosso, lampeggiante.
    d.rect(20, 220, WW - 40, 1, 0, T_SEP);
    d.text(24, 232, 0, 0, T_TEXT2, true, b"Timer");
    let left = c.left(now);
    let rang = c.end.is_some() && left == 0;
    let n = mmss(&mut b, left, false);
    if !rang || now / 500 % 2 == 0 {
        d.text(24, 262, 0, 28, if rang { T_RED } else { T_TEXT }, false, &b[..n]);
    }
    let on = c.end.is_some();
    let (x, y, w) = BTN[2];
    d.button(x, y, w, if on { b"Annulla" } else { b"Avvia" }, !on);
    let (x, y, w) = BTN[3];
    d.button(x, y, w, "−".as_bytes(), false);
    let (x, y, w) = BTN[4];
    d.button(x, y, w, b"+", false);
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
                let (x, y) = ((k >> 12 & 0xFFF) as u16, (k & 0xFFF) as u16);
                BTN.iter().position(|&(bx, by, bw)| (bx..bx + bw).contains(&x) && (by..by + 32).contains(&y))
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
        let t = if c.sw_start.is_some() || c.end.is_some() { now / 100 } else { day_s };
        if dirty || t != shown {
            shown = t;
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            paint(&mut d, &c, now, day_s);
            d.send(&mut out.reply);
        }
        call(&IDLE, &mut out.reply);
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
