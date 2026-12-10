//! Calcolatrice isolata (ring 3 / EL0): finestra 160x240, tasti e clic dal monolite (`Input`),
//! pixel con `Draw`. Numeri in virgola fissa (4 decimali), niente virgola mobile.
#![no_std]
#![no_main]

use core::arch::asm;

const W: usize = 160;
const H: usize = 240;
const WANT: [u8; 12] = [1, 1, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0];
const DRAW: [u8; 12] = [4, 0, 0, 0, 0, W as u8, 0, H as u8, 0, 0, 0, 0];
const INPUT: [u8; 12] = [8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const IDLE: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Clic nella finestra: `CLICK | x << 12 | y` (come `haiku_mk::sandbox::KEY_CLICK`).
const CLICK: u32 = 0x2000_0000;
/// Colori della scrivania: 0 sfondo, 1 testo, 2 tasto, 3 accento.
const BG: u8 = 0;
const FG: u8 = 1;
const KEY: u8 = 2;
const ACC: u8 = 3;
const ONE: i64 = 10_000;
/// Tastierino, riga per riga.
const PAD: &[u8; 16] = b"789/456*123-0.=+";
const TOP: usize = 64;
/// Font 3x5: 15 bit per carattere, riga per riga dall'alto, bit più alto = in alto a sinistra.
const GLYPHS: &[u8; 18] = b"0123456789.+-*/=CE";
const FONT: [u16; 18] = [
    0x7B6F, 0x2C97, 0x73E7, 0x73CF, 0x5BC9, 0x79CF, 0x79EF, 0x7292, 0x7BEF, 0x7BCF,
    0x0002, 0x05D0, 0x01C0, 0x0AA8, 0x12A4, 0x0E38, 0x7927, 0x79E7,
];

#[repr(C)]
struct Out {
    px: [u8; W * H],
    reply: [u8; 16],
}
/// Manifest: permessi chiesti (schermo e tasti), bit di `haiku-caps`. Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { px: [0; W * H], reply: [0; 16] };

fn call(msg: &[u8; 12], reply: &mut [u8; 16]) {
    let (m, r) = (msg.as_ptr(), reply.as_mut_ptr());
    // SAFETY: unica porta verso il monolite; il kernel controlla i puntatori.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!("int 0x80", inlateout("rax") 0u64 => _, in("rdi") m, in("rsi") r, options(nostack))
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!("svc #0", inlateout("x0") m => _, in("x1") r, in("x8") 0u64, options(nostack))
    };
}

fn rect(px: &mut [u8; W * H], x: usize, y: usize, w: usize, h: usize, c: u8) {
    for row in px[y * W..(y + h) * W].chunks_mut(W) {
        row[x..x + w].fill(c);
    }
}

/// Carattere `ch` a grandezza `k` (3k x 5k) con l'angolo in (x, y).
fn glyph(px: &mut [u8; W * H], ch: u8, x: usize, y: usize, k: usize, c: u8) {
    let Some(i) = GLYPHS.iter().position(|&g| g == ch) else { return };
    for b in 0..15 {
        if FONT[i] >> (14 - b) & 1 != 0 {
            rect(px, x + b % 3 * k, y + b / 3 * k, k, k, c);
        }
    }
}

/// Stato: accumulatore, numero in scrittura, operazione in sospeso, decimali scritti.
struct Calc {
    acc: i64,
    cur: i64,
    op: u8,
    dec: u32,
    fresh: bool,
    err: bool,
}

impl Calc {
    fn apply(&mut self) {
        let (a, b) = (self.acc, self.cur);
        let r = match self.op {
            b'+' => a.checked_add(b),
            b'-' => a.checked_sub(b),
            b'*' => a.checked_mul(b).map(|v| v / ONE),
            b'/' => (b != 0).then(|| a.saturating_mul(ONE) / b),
            _ => Some(b),
        };
        match r {
            Some(v) if v.abs() < 1_000_000_000 * ONE => self.cur = v,
            _ => self.err = true,
        }
        self.acc = self.cur;
    }

    fn key(&mut self, k: u8) {
        if self.err && k != b'C' {
            return;
        }
        match k {
            b'0'..=b'9' => {
                if self.fresh {
                    (self.cur, self.dec, self.fresh) = (0, 0, false);
                }
                let d = (k - b'0') as i64;
                if self.dec == 0 && self.cur.abs() < 100_000_000 * ONE {
                    self.cur = self.cur * 10 + d * ONE;
                } else if (1..5).contains(&self.dec) {
                    self.cur += d * ONE / 10i64.pow(self.dec);
                    self.dec += 1;
                }
            }
            b'.' if self.dec == 0 => {
                if self.fresh {
                    (self.cur, self.fresh) = (0, false);
                }
                self.dec = 1;
            }
            b'+' | b'-' | b'*' | b'/' | b'=' => {
                self.apply();
                self.op = if k == b'=' { 0 } else { k };
                self.fresh = true;
                self.dec = 0;
            }
            8 if !self.fresh => {
                self.cur = self.cur / (10 * ONE) * ONE;
                self.dec = 0;
            }
            b'C' => *self = Calc::new(),
            _ => {}
        }
    }

    fn new() -> Calc {
        Calc { acc: 0, cur: 0, op: 0, dec: 0, fresh: true, err: false }
    }

    /// Testo del display, allineato a destra in `buf`; restituisce l'inizio.
    fn text(&self, buf: &mut [u8; 16]) -> usize {
        let mut i = buf.len();
        let mut put = |c: u8| {
            i -= 1;
            buf[i] = c;
        };
        if self.err {
            put(b'E');
            return i;
        }
        let v = self.cur.unsigned_abs();
        let (mut int, mut frac) = (v / ONE as u64, v % ONE as u64);
        let mut n = 4;
        while n > 0 && frac % 10 == 0 && (self.dec == 0 || n >= self.dec) {
            frac /= 10;
            n -= 1;
        }
        for _ in 0..n {
            put(b'0' + (frac % 10) as u8);
            frac /= 10;
        }
        if n > 0 || self.dec == 1 {
            put(b'.');
        }
        loop {
            put(b'0' + (int % 10) as u8);
            int /= 10;
            if int == 0 {
                break;
            }
        }
        if self.cur < 0 {
            put(b'-');
        }
        i
    }
}

fn paint(px: &mut [u8; W * H], c: &Calc) {
    px.fill(BG);
    let mut buf = [0u8; 16];
    let s = c.text(&mut buf);
    let k = if buf.len() - s > 9 { 2 } else { 3 };
    let mut x = W - 6;
    for &ch in buf[s..].iter().rev() {
        x = x.saturating_sub(4 * k);
        glyph(px, ch, x, TOP - 8 - 5 * k, k, FG);
    }
    for (i, &ch) in PAD.iter().enumerate() {
        let (bx, by) = (2 + i % 4 * 39, TOP + 2 + i / 4 * 44);
        let op = i % 4 == 3 || ch == b'=';
        rect(px, bx, by, 37, 42, if op { ACC } else { KEY });
        glyph(px, ch, bx + 13, by + 14, 3, if op { BG } else { FG });
    }
}

/// Tasto premuto da un clic nella finestra.
fn hit(x: usize, y: usize) -> Option<u8> {
    let (cx, cy) = (x.checked_sub(2)? / 39, y.checked_sub(TOP + 2)? / 44);
    (cx < 4 && cy < 4).then(|| PAD[cy * 4 + cx])
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut c = Calc::new();
    let mut dirty = true;
    loop {
        if dirty {
            paint(&mut out.px, &c);
            call(&DRAW, &mut out.reply);
        }
        call(&INPUT, &mut out.reply);
        if out.reply[0] != 0x85 {
            call(&IDLE, &mut out.reply);
            dirty = false;
            continue;
        }
        let k = u32::from_le_bytes([out.reply[1], out.reply[2], out.reply[3], out.reply[4]]);
        let key = if k & CLICK != 0 {
            hit((k >> 12 & 0xFFF) as usize, (k & 0xFFF) as usize)
        } else {
            match k {
                13 | 10 => Some(b'='),
                27 | 0x63 | 0x43 => Some(b'C'),
                0x78 => Some(b'*'),
                8 => Some(8),
                0x20..=0x7E => Some(k as u8),
                _ => None,
            }
        };
        if let Some(key) = key {
            c.key(key);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
