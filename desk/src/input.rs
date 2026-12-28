//! Eventi di input della scrivania e decodifica PS/2 completa (set 1, modificatori, rotella).
//! Il kernel passa i byte grezzi: qui si tengono Maiusc, Ctrl, Alt e Super (Cmd).

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Tasto Super (Windows) usato come Comando.
    pub sup: bool,
}

impl Mods {
    /// Comando: Super o Ctrl (sulle tastiere PC Ctrl+C resta la scorciatoia attesa).
    pub fn cmd(&self) -> bool {
        self.sup || self.ctrl
    }
    pub const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, sup: false };
    pub const CMD: Mods = Mods { shift: false, ctrl: false, alt: false, sup: true };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PgUp,
    PgDn,
    F(u8),
    /// Stamp (Print Screen): verbo Cattura.
    Print,
    /// Tasto Menu: la lista del tasto destro per l'oggetto scelto (come Maiusc+F10).
    Menu,
    /// Tasti multimediali: li usa il sistema, mai le app.
    Suono(Tono),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tono {
    Suona,
    Ferma,
    Succ,
    Prec,
    Muto,
    Su,
    Giu,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Key(Key, Mods),
    /// Quel tasto è tornato su: serve ai giochi (`App::su`).
    KeyUp(Key),
    /// Pressione di un modificatore (il tasto Super da solo apre le Attività).
    ModsDown(Mods),
    /// Rilascio di un modificatore (chiude il selettore Cmd+Tab).
    ModsUp(Mods),
    /// Movimento relativo del mouse in pixel del dispositivo (y verso il basso).
    Motion(i32, i32),
    Button { left: bool, right: bool, middle: bool },
    /// Rotella: positivo in su.
    Wheel(i32),
}

/// Un dito, o un puntatore che dice dov'è (tavolette, macchine virtuali). Le coordinate vanno da 0 a
/// 65535 sullo schermo intero.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dito {
    Giu(u8, u16, u16),
    Muovi(u8, u16, u16),
    Su(u8),
    /// Lo schermo a tocco se n'è andato: le dita non fanno più niente.
    Via,
    Punta { x: u16, y: u16, sinistro: bool, destro: bool, ruota: i32 },
}

/// Decodificatore PS/2 con stato dei modificatori.
pub struct Ps2 {
    e0: bool,
    pub mods: Mods,
    caps: bool,
    /// Alt Gr (E0 38) tenuto: terzo livello del layout italiano (@ # [ ] €).
    altgr: bool,
    pkt: [u8; 4],
    n: usize,
    /// Pacchetti del mouse a 4 byte (IntelliMouse con rotella).
    pub wheel: bool,
    buttons: u8,
    /// I tasti tenuti giù: quello che valevano premendoli, qualunque cosa sia cambiata nel frattempo.
    giu: [Option<(bool, u8, Key)>; 8],
}

impl Default for Ps2 {
    fn default() -> Self {
        Self::new()
    }
}

const US: [(u8, char, char); 47] = [
    (0x02, '1', '!'), (0x03, '2', '"'), (0x04, '3', '£'), (0x05, '4', '$'), (0x06, '5', '%'), (0x07, '6', '&'),
    (0x08, '7', '/'), (0x09, '8', '('), (0x0A, '9', ')'), (0x0B, '0', '='), (0x0C, '\'', '?'), (0x0D, 'ì', '^'),
    (0x10, 'q', 'Q'), (0x11, 'w', 'W'), (0x12, 'e', 'E'), (0x13, 'r', 'R'), (0x14, 't', 'T'), (0x15, 'y', 'Y'),
    (0x16, 'u', 'U'), (0x17, 'i', 'I'), (0x18, 'o', 'O'), (0x19, 'p', 'P'), (0x1A, 'è', 'é'), (0x1B, '+', '*'),
    (0x1E, 'a', 'A'), (0x1F, 's', 'S'), (0x20, 'd', 'D'), (0x21, 'f', 'F'), (0x22, 'g', 'G'), (0x23, 'h', 'H'),
    (0x24, 'j', 'J'), (0x25, 'k', 'K'), (0x26, 'l', 'L'), (0x27, 'ò', 'ç'), (0x28, 'à', '°'), (0x29, '\\', '|'),
    (0x2B, 'ù', '§'), (0x2C, 'z', 'Z'), (0x2D, 'x', 'X'), (0x2E, 'c', 'C'), (0x2F, 'v', 'V'), (0x30, 'b', 'B'),
    (0x31, 'n', 'N'), (0x32, 'm', 'M'), (0x33, ',', ';'), (0x34, '.', ':'), (0x35, '-', '_'),
];

impl Ps2 {
    pub const fn new() -> Ps2 {
        Ps2 { e0: false, mods: Mods::NONE, caps: false, altgr: false, pkt: [0; 4], n: 0, wheel: false, buttons: 0, giu: [None; 8] }
    }

    /// Bloc Maiusc è acceso (la luce sulla tastiera).
    pub fn maiusc_fisse(&self) -> bool {
        self.caps
    }

    /// Byte dalla tastiera (set 1, layout italiano).
    pub fn key(&mut self, b: u8) -> Option<Event> {
        if b == 0xE0 {
            self.e0 = true;
            return None;
        }
        let e0 = core::mem::replace(&mut self.e0, false);
        let up = b & 0x80 != 0;
        let code = b & 0x7F;
        // Modificatori.
        let m = match (e0, code) {
            (false, 0x2A) | (false, 0x36) => Some(0),
            (_, 0x1D) => Some(1),
            (_, 0x38) => Some(2),
            (true, 0x5B) | (true, 0x5C) => Some(3),
            _ => None,
        };
        if let Some(k) = m {
            let v = !up;
            if (e0, code) == (true, 0x38) {
                self.altgr = v;
                return None;
            }
            match k {
                0 => self.mods.shift = v,
                1 => self.mods.ctrl = v,
                2 => self.mods.alt = v,
                _ => self.mods.sup = v,
            }
            return Some(if up { Event::ModsUp(self.mods) } else { Event::ModsDown(self.mods) });
        }
        if up {
            return self.giu.iter_mut().find_map(|g| g.take_if(|g| (g.0, g.1) == (e0, code))).map(|g| Event::KeyUp(g.2));
        }
        if code == 0x3A {
            self.caps = !self.caps;
            return None;
        }
        let k = if e0 {
            match code {
                0x48 => Key::Up,
                0x50 => Key::Down,
                0x4B => Key::Left,
                0x4D => Key::Right,
                0x47 => Key::Home,
                0x4F => Key::End,
                0x49 => Key::PgUp,
                0x51 => Key::PgDn,
                0x53 => Key::Delete,
                0x1C => Key::Enter,
                0x35 => Key::Char('/'),
                // Stamp: E0 2A E0 37 (il finto Maiusc E0 2A si ignora).
                0x37 => Key::Print,
                0x5D => Key::Menu,
                0x22 => Key::Suono(Tono::Suona),
                0x24 => Key::Suono(Tono::Ferma),
                0x19 => Key::Suono(Tono::Succ),
                0x10 => Key::Suono(Tono::Prec),
                0x20 => Key::Suono(Tono::Muto),
                0x30 => Key::Suono(Tono::Su),
                0x2E => Key::Suono(Tono::Giu),
                _ => return None,
            }
        } else {
            match code {
                0x01 => Key::Esc,
                0x0E => Key::Backspace,
                0x0F => Key::Tab,
                0x1C => Key::Enter,
                0x39 => Key::Char(' '),
                0x3B..=0x44 => Key::F(code - 0x3A),
                0x57 => Key::F(11),
                0x58 => Key::F(12),
                0x56 => Key::Char(if self.mods.shift { '>' } else { '<' }),
                // Tastierino numerico (Bloc Num acceso).
                0x37 => Key::Char('*'),
                0x47..=0x53 => Key::Char(b"789-456+1230."[code as usize - 0x47] as char),
                0x27 | 0x28 | 0x1A | 0x1B | 0x12 if self.altgr => Key::Char(match code {
                    0x27 => '@',
                    0x28 => '#',
                    0x1A => '[',
                    0x1B => ']',
                    _ => '€',
                }),
                _ => {
                    let (_, lo, hi) = *US.iter().find(|(c, _, _)| *c == code)?;
                    let shift = self.mods.shift ^ (self.caps && lo.is_ascii_alphabetic());
                    Key::Char(if shift { hi } else { lo })
                }
            }
        };
        if !self.giu.iter().flatten().any(|g| (g.0, g.1) == (e0, code)) {
            if let Some(g) = self.giu.iter_mut().find(|g| g.is_none()) {
                *g = Some((e0, code, k));
            }
        }
        Some(Event::Key(k, self.mods))
    }

    /// Byte dal mouse. Ritorna fino a tre eventi (movimento, pulsanti, rotella).
    pub fn mouse(&mut self, b: u8, out: &mut [Option<Event>; 3]) {
        *out = [None; 3];
        if self.n == 0 && b & 0x08 == 0 {
            return; // fuori sincronia: il primo byte ha sempre il bit 3
        }
        self.pkt[self.n] = b;
        self.n += 1;
        let need = if self.wheel { 4 } else { 3 };
        if self.n < need {
            return;
        }
        self.n = 0;
        let f = self.pkt[0];
        if f & 0xC0 != 0 {
            return; // overflow
        }
        let dx = self.pkt[1] as i32 - if f & 0x10 != 0 { 256 } else { 0 };
        let dy = self.pkt[2] as i32 - if f & 0x20 != 0 { 256 } else { 0 };
        if dx != 0 || dy != 0 {
            out[0] = Some(Event::Motion(dx, -dy));
        }
        let bt = f & 7;
        if bt != self.buttons {
            self.buttons = bt;
            out[1] = Some(Event::Button { left: bt & 1 != 0, right: bt & 2 != 0, middle: bt & 4 != 0 });
        }
        if self.wheel {
            let z = (self.pkt[3] & 0x0F) as i32;
            let z = if z >= 8 { z - 16 } else { z };
            if z != 0 {
                // Nel pacchetto (PS/2, e USB portato a quello) su è negativo; per il sistema su è positivo.
                out[2] = Some(Event::Wheel(-z));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasti_multimediali() {
        let mut p = Ps2::new();
        for (code, t) in [(0x22, Tono::Suona), (0x19, Tono::Succ), (0x10, Tono::Prec), (0x30, Tono::Su), (0x2E, Tono::Giu), (0x20, Tono::Muto)] {
            assert_eq!(p.key(0xE0), None);
            assert_eq!(p.key(code), Some(Event::Key(Key::Suono(t), Mods::NONE)));
            p.key(0xE0);
            p.key(code | 0x80);
        }
    }
}
