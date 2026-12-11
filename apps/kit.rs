//! Parte comune delle app isolate 160x240: chiamata al monolite, rettangoli, cifre 3x5.
//! Si include con `#[path = "../../kit.rs"] mod kit;`.
use core::arch::asm;

pub const W: usize = 160;
pub const H: usize = 240;
pub const WANT: [u8; 12] = [1, 1, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0];
pub const IDLE: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub const DRAW: [u8; 12] = [4, 0, 0, 0, 0, W as u8, 0, H as u8, 0, 0, 0, 0];
pub const INPUT: [u8; 12] = [8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub const TIME: [u8; 12] = [9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Clic nella finestra: `CLICK | x << 12 | y` (come `haiku_mk::sandbox::KEY_CLICK`).
pub const CLICK: u32 = 0x2000_0000;
/// Colori della scrivania: 0 sfondo, 1 testo, 2 tasto, 3 accento.
pub const BG: u8 = 0;
pub const FG: u8 = 1;
pub const KEY: u8 = 2;
pub const ACC: u8 = 3;

pub type Px = [u8; W * H];

pub fn call(msg: &[u8; 12], reply: &mut [u8; 16]) {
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

/// u32 little-endian a partire dal byte `i` della risposta.
pub fn u32_at(r: &[u8; 16], i: usize) -> u32 {
    u32::from_le_bytes([r[i], r[i + 1], r[i + 2], r[i + 3]])
}

pub fn rect(px: &mut Px, x: usize, y: usize, w: usize, h: usize, c: u8) {
    for row in px[y * W..(y + h) * W].chunks_mut(W) {
        row[x..x + w].fill(c);
    }
}

/// Font 3x5: 15 bit per carattere, riga per riga dall'alto, bit più alto = in alto a sinistra.
const GLYPHS: &[u8; 20] = b"0123456789.+-*/=CE:,";
const FONT: [u16; 20] = [
    0x7B6F, 0x2C97, 0x73E7, 0x73CF, 0x5BC9, 0x79CF, 0x79EF, 0x7292, 0x7BEF, 0x7BCF,
    0x0002, 0x05D0, 0x01C0, 0x0AA8, 0x12A4, 0x0E38, 0x7927, 0x79E7, 0x0410, 0x0014,
];

/// Carattere `ch` a grandezza `k` (3k x 5k) con l'angolo in (x, y).
pub fn glyph(px: &mut Px, ch: u8, x: usize, y: usize, k: usize, c: u8) {
    let Some(i) = GLYPHS.iter().position(|&g| g == ch) else { return };
    for b in 0..15 {
        if FONT[i] >> (14 - b) & 1 != 0 {
            rect(px, x + b % 3 * k, y + b / 3 * k, k, k, c);
        }
    }
}

/// Testo centrato in orizzontale (passo 4k per carattere).
pub fn text_center(px: &mut Px, s: &[u8], y: usize, k: usize, c: u8) {
    let w = s.len() * 4 * k - k;
    for (i, &ch) in s.iter().enumerate() {
        glyph(px, ch, (W - w) / 2 + i * 4 * k, y, k, c);
    }
}
