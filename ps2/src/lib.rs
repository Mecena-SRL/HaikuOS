//! Decodifica PS/2 (i8042) senza I/O: set 1 per la tastiera, pacchetti da 3 byte per il mouse.
//! Il kernel legge le porte e passa qui i byte; il codice è puro e si testa sull'host.
#![cfg_attr(not(test), no_std)]

/// Tasti di navigazione e di sistema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    /// Tab: cambia finestra.
    Tab,
    /// F4: chiude la finestra attiva.
    F4,
    /// F3: apre o chiude Wilkanoid.
    F3,
    /// F5: apre o chiude le carte napoletane.
    F5,
    /// F6: apre o chiude Haiku Studio.
    F6,
    /// F7: apre o chiude Dischi.
    F7,
    Home,
    End,
    PgUp,
    PgDn,
    /// F10: menu dell'app attiva.
    F10,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ev {
    Nav(Nav),
    /// Carattere ASCII (lettere, cifre, Invio, Esc, Backspace, spazio...).
    Char(u8),
    /// Tasto Windows: apre o chiude il menu.
    Super,
    /// F2: tema successivo.
    Theme,
    Mouse { dx: i32, dy: i32, left: bool },
}

#[derive(Debug, Default)]
pub struct Decoder {
    pkt: [u8; 3],
    n: usize,
    e0: bool,
    shift: bool,
    ctrl: bool,
    alt: bool,
}

impl Decoder {
    pub const fn new() -> Self {
        Self { pkt: [0; 3], n: 0, e0: false, shift: false, ctrl: false, alt: false }
    }

    /// Un byte dalla tastiera (set 1). `None` se il byte non produce un evento.
    pub fn key(&mut self, b: u8) -> Option<Ev> {
        if b == 0xE0 {
            self.e0 = true;
            return None;
        }
        let ext = self.e0;
        self.e0 = false;
        // Shift sinistro/destro: serve per + e *.
        if !ext && (b == 0x2A || b == 0x36) {
            self.shift = true;
            return None;
        }
        if !ext && (b == 0xAA || b == 0xB6) {
            self.shift = false;
            return None;
        }
        // Ctrl (sinistro 1D, destro E0 1D) e Alt (38, AltGr E0 38): solo stato.
        match b & 0x7F {
            0x1D => {
                self.ctrl = b & 0x80 == 0;
                return None;
            }
            0x38 => {
                self.alt = b & 0x80 == 0;
                return None;
            }
            _ => {}
        }
        if b & 0x80 != 0 {
            return None; // rilascio
        }
        if !ext && b == 0x3C {
            return Some(Ev::Theme);
        }
        if ext {
            let nav = match b {
                0x5B => return Some(Ev::Super),
                0x48 => Nav::Up,
                0x50 => Nav::Down,
                0x4B => Nav::Left,
                0x4D => Nav::Right,
                0x47 => Nav::Home,
                0x4F => Nav::End,
                0x49 => Nav::PgUp,
                0x51 => Nav::PgDn,
                0x53 => return Some(Ev::Char(DEL)),
                _ => return None,
            };
            return Some(Ev::Nav(nav));
        }
        match b {
            // Alt+Tab cambia finestra; Tab da solo è un carattere (completamento, campi).
            0x0F if self.alt => return Some(Ev::Nav(Nav::Tab)),
            0x0F => return Some(Ev::Char(TAB)),
            0x3E => return Some(Ev::Nav(Nav::F4)),
            0x3D => return Some(Ev::Nav(Nav::F3)),
            0x3F => return Some(Ev::Nav(Nav::F5)),
            0x40 => return Some(Ev::Nav(Nav::F6)),
            0x41 => return Some(Ev::Nav(Nav::F7)),
            0x44 => return Some(Ev::Nav(Nav::F10)),
            _ => {}
        }
        match ascii(b, self.shift) {
            0 => None,
            // Ctrl+lettera: codice di controllo ASCII (Ctrl+C = 0x03, Ctrl+V = 0x16...).
            ch if self.ctrl && ch.is_ascii_alphabetic() => Some(Ev::Char(ch & 0x1F)),
            ch => Some(Ev::Char(ch)),
        }
    }

    /// Un byte dal mouse: pacchetti da 3 byte, risincronizzati sul bit 3 del primo.
    pub fn mouse(&mut self, b: u8) -> Option<Ev> {
        // Ignora ACK (0xFA), resto del self-test (0xAA) e byte senza il bit 3 all'inizio.
        if self.n == 0 && (b & 0x08 == 0 || b == 0xFA || b == 0xAA) {
            return None;
        }
        self.pkt[self.n] = b;
        self.n += 1;
        if self.n < 3 {
            return None;
        }
        self.n = 0;
        // Il byte è già con segno (i8): il bit di segno nel primo byte non va sommato di nuovo.
        let f = self.pkt[0];
        Some(Ev::Mouse {
            dx: self.pkt[1] as i8 as i32,
            dy: self.pkt[2] as i8 as i32,
            left: f & 1 != 0,
        })
    }
}

/// Tab e Canc come caratteri.
pub const TAB: u8 = 0x09;
pub const DEL: u8 = 0x7F;

/// Carattere di un tasto del set 1 (layout US); 0 se non è stampabile né di controllo utile.
fn ascii(sc: u8, shift: bool) -> u8 {
    const ROW1: &[u8; 13] = b"1234567890-=\0";
    const ROW1_S: &[u8; 12] = b"!@#$%^&*()_+";
    let _ = ROW1;
    let pick = |plain: u8, shifted: u8| if shift { shifted } else { plain };
    match sc {
        0x01 => 0x1B,                      // Esc
        0x02..=0x0B if shift => ROW1_S[(sc - 0x02) as usize],
        0x02..=0x0A => b'1' + (sc - 0x02), // 1..9
        0x0B => b'0',
        0x0C => pick(b'-', b'_'),
        0x0D => pick(b'=', b'+'),
        0x3F => 0x05,                      // F5: esegue lo script nell'editor
        0x0E => 0x08,                      // Backspace
        0x1C => 0x0D,                      // Invio
        0x10..=0x19 => letter(b"qwertyuiop"[(sc - 0x10) as usize], shift),
        0x1A => pick(b'[', b'{'),
        0x1B => pick(b']', b'}'),
        0x1E..=0x26 => letter(b"asdfghjkl"[(sc - 0x1E) as usize], shift),
        0x27 => pick(b';', b':'),
        0x28 => pick(b'\'', b'"'),
        0x29 => pick(b'`', b'~'),
        0x2B => pick(b'\\', b'|'),
        0x2C..=0x32 => letter(b"zxcvbnm"[(sc - 0x2C) as usize], shift),
        0x33 => pick(b',', b'<'),
        0x34 => pick(b'.', b'>'),
        0x35 => pick(b'/', b'?'),
        0x37 => b'*',                      // tastierino
        0x39 => b' ',
        _ => 0,
    }
}

fn letter(c: u8, shift: bool) -> u8 {
    if shift { c.to_ascii_uppercase() } else { c }
}

/// Sorgente di byte PS/2. Adattatori: porta 0x60 nel kernel, slice registrato nei test host.
pub trait ByteSource {
    fn next_byte(&mut self) -> Option<u8>;
}

/// Porta la sorgente fino a esaurirla; ogni evento va al `sink`. Non alloca.
/// `mouse` indica se i byte sono pacchetti mouse (3 byte) invece di tastiera.
pub fn pump<S: ByteSource, F: FnMut(Ev)>(dec: &mut Decoder, src: &mut S, mouse: bool, mut sink: F) {
    while let Some(b) = src.next_byte() {
        let ev = if mouse { dec.mouse(b) } else { dec.key(b) };
        if let Some(ev) = ev {
            sink(ev);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lettere_e_rilascio() {
        let mut d = Decoder::new();
        assert_eq!(d.key(0x1E), Some(Ev::Char(b'a')));
        assert_eq!(d.key(0x9E), None);
    }

    #[test]
    fn shift_per_piu_e_asterisco() {
        let mut d = Decoder::new();
        assert_eq!(d.key(0x2A), None);
        assert_eq!(d.key(0x0D), Some(Ev::Char(b'+')));
        assert_eq!(d.key(0xAA), None);
        assert_eq!(d.key(0x0D), Some(Ev::Char(b'=')));
    }

    #[test]
    fn tasti_estesi_e_di_sistema() {
        let mut d = Decoder::new();
        assert_eq!(d.key(0xE0), None);
        assert_eq!(d.key(0x48), Some(Ev::Nav(Nav::Up)));
        assert_eq!(d.key(0xE0), None);
        assert_eq!(d.key(0x5B), Some(Ev::Super));
        assert_eq!(d.key(0x3C), Some(Ev::Theme));
        assert_eq!(d.key(0x0F), Some(Ev::Char(TAB)));
        assert_eq!(d.key(0x3E), Some(Ev::Nav(Nav::F4)));
        assert_eq!(d.key(0x3D), Some(Ev::Nav(Nav::F3)));
        assert_eq!(d.key(0x3F), Some(Ev::Nav(Nav::F5)));
        assert_eq!(d.key(0x40), Some(Ev::Nav(Nav::F6)));
        assert_eq!(d.key(0x41), Some(Ev::Nav(Nav::F7)));
        assert_eq!(d.key(0x1C), Some(Ev::Char(0x0D)));
    }

    #[test]
    fn mouse_positivo_e_negativo() {
        let mut d = Decoder::new();
        assert_eq!(d.mouse(0xFA), None); // ACK ignorato
        assert_eq!(d.mouse(0x09), None);
        assert_eq!(d.mouse(0x05), None);
        assert_eq!(d.mouse(0x00), Some(Ev::Mouse { dx: 5, dy: 0, left: true }));
        // dx = -2 (0xFE), dy = -3 (0xFD), bit di segno X e Y, tasto destro: sinistro assente.
        assert_eq!(d.mouse(0x38), None);
        assert_eq!(d.mouse(0xFE), None);
        assert_eq!(d.mouse(0xFD), Some(Ev::Mouse { dx: -2, dy: -3, left: false }));
    }

    #[test]
    fn ctrl_alt_e_tasti_di_navigazione() {
        let mut d = Decoder::new();
        assert_eq!(d.key(0x1D), None); // Ctrl giù
        assert_eq!(d.key(0x2E), Some(Ev::Char(0x03))); // Ctrl+C
        assert_eq!(d.key(0x9D), None); // Ctrl su
        assert_eq!(d.key(0x2E), Some(Ev::Char(b'c')));
        assert_eq!(d.key(0x38), None); // Alt giù
        assert_eq!(d.key(0x0F), Some(Ev::Nav(Nav::Tab)));
        assert_eq!(d.key(0xB8), None);
        for (sc, nav) in [(0x47, Nav::Home), (0x4F, Nav::End), (0x49, Nav::PgUp), (0x51, Nav::PgDn)] {
            assert_eq!(d.key(0xE0), None);
            assert_eq!(d.key(sc), Some(Ev::Nav(nav)));
        }
        assert_eq!(d.key(0xE0), None);
        assert_eq!(d.key(0x53), Some(Ev::Char(DEL)));
        assert_eq!(d.key(0x44), Some(Ev::Nav(Nav::F10)));
    }

    #[test]
    fn simboli_con_e_senza_shift() {
        let mut d = Decoder::new();
        assert_eq!(d.key(0x34), Some(Ev::Char(b'.')));
        assert_eq!(d.key(0x35), Some(Ev::Char(b'/')));
        assert_eq!(d.key(0x0C), Some(Ev::Char(b'-')));
        d.key(0x2A);
        assert_eq!(d.key(0x0C), Some(Ev::Char(b'_')));
        assert_eq!(d.key(0x1E), Some(Ev::Char(b'A')));
        assert_eq!(d.key(0x02), Some(Ev::Char(b'!')));
        assert_eq!(d.key(0x09), Some(Ev::Char(b'*')));
    }
}
