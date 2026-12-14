//! Terminale a caratteri (docs/forme.md, forma Terminale): la scrivania disegna come sempre, ma il
//! testo va in una griglia di celle 8×16 invece che nei pixel, una lettera per cella; lo sfondo di
//! una cella è il pixel al suo centro. `ansi` manda al terminale solo le celle cambiate (colori a
//! 24 bit), `tasti` legge i tasti del terminale: Ctrl+Spazio fa da Super (Indice), F10 da Alt (☰).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Write;

use crate::geom::{over, Rect};
use crate::input::{Event, Key, Mods};

/// Cella in pixel.
pub const CW: i32 = 8;
pub const CH: i32 = 16;

#[derive(Clone, PartialEq, Debug)]
pub struct Celle {
    pub w: i32,
    pub h: i32,
    pub ch: Vec<char>,
    pub fg: Vec<u32>,
    pub bg: Vec<u32>,
    /// Pixel al centro della cella col segno della lettera (bit basso del blu girato): se alla fine
    /// è cambiato, qualcosa di disegnato dopo ha coperto la lettera.
    under: Vec<u32>,
}

/// Righe (o colonne) di lato `c` col centro tra `a` e `b`, dentro `0..n`.
fn span(a: i32, b: i32, c: i32, n: i32) -> core::ops::Range<i32> {
    let f = |v: i32| (v - c / 2 + c - 1).div_euclid(c).clamp(0, n);
    f(a)..f(b)
}

/// Celle di una griglia `w`×`h` col centro dentro `clip`: (indice, pixel del centro nel buffer di
/// passo `stride`).
fn cells(w: i32, h: i32, clip: Rect, stride: usize) -> impl Iterator<Item = (usize, usize)> {
    let cols = span(clip.x, clip.r(), CW, w);
    span(clip.y, clip.b(), CH, h).flat_map(move |r| cols.clone().map(move |c| ((r * w + c) as usize, (r * CH + CH / 2) as usize * stride + (c * CW + CW / 2) as usize)))
}

impl Celle {
    pub fn new(w: i32, h: i32) -> Celle {
        let n = (w * h).max(0) as usize;
        Celle { w, h, ch: vec![' '; n], fg: vec![0; n], bg: vec![0; n], under: vec![0; n] }
    }

    /// Testo da `x` (pixel) sulla riga che contiene `cy`, solo nelle celle dentro `clip`.
    /// Ritorna le celle occupate (la larghezza in lettere).
    pub(crate) fn text(&mut self, x: i32, cy: i32, s: &str, c: u32, clip: Rect, buf: &mut [u32], stride: usize) -> i32 {
        let (row, col) = (cy.div_euclid(CH), (x + CW / 2).div_euclid(CW));
        let mut n = 0;
        for ch in s.chars() {
            let cx = col + n;
            n += 1;
            let (px, py) = (cx * CW + CW / 2, row * CH + CH / 2);
            if ch == ' ' || ch.is_control() || cx < 0 || cx >= self.w || row < 0 || row >= self.h || !clip.contains(px, py) {
                continue;
            }
            let (k, o) = ((row * self.w + cx) as usize, py as usize * stride + px as usize);
            if self.ch[k] == ' ' || buf[o] != self.under[k] {
                buf[o] ^= 1;
                self.under[k] = buf[o];
            }
            self.ch[k] = ch;
            self.fg[k] = c;
        }
        n
    }

    /// Prima di ridisegnare `clip`: via le lettere che ci stavano.
    pub(crate) fn clear(&mut self, clip: Rect) {
        for (k, _) in cells(self.w, self.h, clip, 0) {
            self.ch[k] = ' ';
        }
    }

    /// Dopo: sfondo dal pixel al centro; la lettera coperta da quel che è venuto dopo sparisce.
    pub(crate) fn settle(&mut self, clip: Rect, buf: &[u32], stride: usize) {
        for (k, o) in cells(self.w, self.h, clip, stride) {
            let p = buf[o];
            if self.ch[k] != ' ' && p == self.under[k] {
                self.bg[k] = p ^ 1;
                self.fg[k] = over(self.bg[k], self.fg[k], 255);
            } else {
                self.ch[k] = ' ';
                self.bg[k] = p;
            }
        }
    }

    /// Sequenze ANSI per passare da `prev` a questa griglia; senza `prev` (o d'altra misura) tutta.
    pub fn ansi(&self, prev: Option<&Celle>) -> String {
        let prev = prev.filter(|p| p.w == self.w && p.h == self.h);
        let mut s = String::new();
        if prev.is_none() {
            s.push_str("\x1b[?25l\x1b[2J");
        }
        let (w, rgb) = (self.w as usize, |c: u32| (c >> 16 & 255, c >> 8 & 255, c & 255));
        let (mut fg, mut bg, mut at) = (u32::MAX, u32::MAX, usize::MAX);
        for k in 0..self.ch.len() {
            let (c, f, b) = (self.ch[k], self.fg[k] & 0xFF_FFFF, self.bg[k] & 0xFF_FFFF);
            if prev.is_some_and(|p| p.ch[k] == c && p.bg[k] & 0xFF_FFFF == b && (c == ' ' || p.fg[k] & 0xFF_FFFF == f)) {
                continue;
            }
            if at != k {
                let _ = write!(s, "\x1b[{};{}H", k / w + 1, k % w + 1);
            }
            if b != bg {
                let (r, g, bl) = rgb(b);
                let _ = write!(s, "\x1b[48;2;{r};{g};{bl}m");
                bg = b;
            }
            if c != ' ' && f != fg {
                let (r, g, bl) = rgb(f);
                let _ = write!(s, "\x1b[38;2;{r};{g};{bl}m");
                fg = f;
            }
            s.push(c);
            // In fondo alla riga il cursore non va a capo da solo su ogni terminale: si riposiziona.
            at = if (k + 1) % w == 0 { usize::MAX } else { k + 1 };
        }
        if !s.is_empty() {
            s.push_str("\x1b[0m");
        }
        s
    }
}

/// Tasti di un terminale (VT100/xterm) → eventi della scrivania. Ctrl+Spazio (NUL) = Super da solo
/// (Indice), F10 = Alt da solo (☰); Maiusc+F10 resta il menu dell'oggetto. Esc in fondo ai byte
/// letti è Esc, seguito da una lettera è Alt+lettera.
pub fn tasti(b: &[u8]) -> Vec<Event> {
    let mut v = Vec::new();
    let tap = |v: &mut Vec<Event>, m: Mods| v.extend([Event::ModsDown(m), Event::ModsUp(Mods::NONE)]);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        i += 1;
        let (k, m) = match c {
            0 => {
                tap(&mut v, Mods::CMD);
                continue;
            }
            b'\n' if i > 1 && b[i - 2] == b'\r' => continue,
            b'\r' | b'\n' => (Key::Enter, Mods::NONE),
            b'\t' => (Key::Tab, Mods::NONE),
            8 | 127 => (Key::Backspace, Mods::NONE),
            1..=26 => (Key::Char((b'a' + c - 1) as char), ctrl),
            27 if matches!(b.get(i), Some(b'[' | b'O')) => {
                // CSI o SS3: numeri separati da ';' e una lettera finale; il secondo numero dice i
                // modificatori (xterm: 1 + Maiusc 1, Alt 2, Ctrl 4).
                i += 1;
                let (mut p, mut n, mut fin) = ([0u32; 2], 0, 0u8);
                while let Some(&d) = b.get(i) {
                    i += 1;
                    match d {
                        b'0'..=b'9' => p[n] = p[n] * 10 + (d - b'0') as u32,
                        b';' => n = 1,
                        _ => {
                            fin = d;
                            break;
                        }
                    }
                }
                let q = p[1].saturating_sub(1);
                let m = Mods { shift: q & 1 != 0 || fin == b'Z', alt: q & 2 != 0, ctrl: q & 4 != 0, sup: false };
                let k = match (fin, p[0]) {
                    (b'A', _) => Key::Up,
                    (b'B', _) => Key::Down,
                    (b'C', _) => Key::Right,
                    (b'D', _) => Key::Left,
                    (b'H', _) | (b'~', 1 | 7) => Key::Home,
                    (b'F', _) | (b'~', 4 | 8) => Key::End,
                    (b'Z', _) => Key::Tab,
                    (b'P'..=b'S', _) => Key::F(1 + fin - b'P'),
                    (b'~', 3) => Key::Delete,
                    (b'~', 5) => Key::PgUp,
                    (b'~', 6) => Key::PgDn,
                    (b'~', f @ 11..=15) => Key::F(f as u8 - 10),
                    (b'~', f @ 17..=21) => Key::F(f as u8 - 11),
                    (b'~', f @ 23..=24) => Key::F(f as u8 - 12),
                    _ => continue,
                };
                if k == Key::F(10) && m == Mods::NONE {
                    tap(&mut v, Mods { alt: true, ..Mods::NONE });
                    continue;
                }
                (k, m)
            }
            27 => match b.get(i) {
                Some(&n @ 0x20..=0x7E) => {
                    i += 1;
                    (Key::Char(n as char), Mods { alt: true, ..Mods::NONE })
                }
                _ => (Key::Esc, Mods::NONE),
            },
            0x20..=0x7E => (Key::Char(c as char), Mods::NONE),
            0xC0..=0xFF => {
                // UTF-8: la lunghezza dal primo byte.
                let n = if c >= 0xF0 { 4 } else if c >= 0xE0 { 3 } else { 2 };
                let ch = b.get(i - 1..i - 1 + n).and_then(|s| core::str::from_utf8(s).ok()).and_then(|s| s.chars().next());
                i += n - 1;
                match ch {
                    Some(ch) => (Key::Char(ch), Mods::NONE),
                    None => continue,
                }
            }
            _ => continue,
        };
        v.push(Event::Key(k, m));
    }
    v
}
