//! Telefono a tasti (docs/tastierino.md, forma Tastierino): i tasti di un telefono tipo Nokia 3310
//! diventano gli eventi della scrivania, così le app non sanno che c'è un tastierino.
//!
//! Croce = frecce, OK = Invio, tasto funzione destro = Esc (Indietro), sinistro = Alt da solo (☰ del
//! foglio), Fine = Super da solo (Indice), Chiama = Ctrl+Invio (il verbo «Chiama»), C = Backspace.
//! Le cifre sono cifre; dove si scrive (`testo`) funzionano a tocchi ripetuti (2 = a b c 2) e # cambia
//! tra abc, Abc e 123 (modo mostrato nella riga in fondo).
use alloc::vec::Vec;

use crate::input::{Event, Key, Mods};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tasto {
    Cifra(u8),
    Stella,
    Cancelletto,
    Su,
    Giu,
    Sinistra,
    Destra,
    Ok,
    /// Tasto funzione sinistro (Menu, Opzioni).
    Sx,
    /// Tasto funzione destro (Indietro, Nome).
    Dx,
    Chiama,
    Fine,
    /// C: cancella.
    Cancella,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Modo {
    Minuscole,
    /// Prima lettera maiuscola, poi minuscole (come Nokia dopo un punto).
    Iniziale,
    Cifre,
}

impl Modo {
    pub fn nome(self) -> &'static str {
        ["abc", "Abc", "123"][self as usize]
    }
}

/// Lettere di ogni cifra (layout italiano, ITU E.161).
const LETTERE: [&str; 10] = [" 0", ".,?!'-1", "abc2àç", "def3èé", "ghi4ì", "jkl5", "mno6òö", "pqrs7ß", "tuv8ù", "wxyz9"];
/// Un tocco più lento di così è un'altra lettera.
const ATTESA: u32 = 1000;

pub struct Tastierino {
    pub modo: Modo,
    /// Dove si scrive (la scrivania lo sa da `App::writes`): le cifre diventano lettere.
    pub testo: bool,
    /// Ultima cifra a tocchi ripetuti: cifra, posizione, istante.
    ultima: Option<(u8, usize, u32)>,
    /// Prossima lettera: la prima del testo; la lettera in corso va maiuscola; l'ultimo carattere scritto.
    prima: bool,
    maiusc: bool,
    ultimo: Option<char>,
}

impl Default for Tastierino {
    fn default() -> Self {
        Tastierino { modo: Modo::Iniziale, testo: false, ultima: None, prima: true, maiusc: false, ultimo: None }
    }
}

fn tap(v: &mut Vec<Event>, m: Mods) {
    v.extend([Event::ModsDown(m), Event::ModsUp(Mods::NONE)]);
}

impl Tastierino {
    /// Un tasto premuto all'istante `now` (ms) → eventi della scrivania.
    pub fn tasto(&mut self, t: Tasto, now: u32) -> Vec<Event> {
        let mut v = Vec::new();
        let k = |v: &mut Vec<Event>, k: Key, m: Mods| v.push(Event::Key(k, m));
        if !matches!(t, Tasto::Cifra(_)) {
            self.ultima = None;
        }
        match t {
            Tasto::Su => k(&mut v, Key::Up, Mods::NONE),
            Tasto::Giu => k(&mut v, Key::Down, Mods::NONE),
            Tasto::Sinistra => k(&mut v, Key::Left, Mods::NONE),
            Tasto::Destra => k(&mut v, Key::Right, Mods::NONE),
            Tasto::Ok => k(&mut v, Key::Enter, Mods::NONE),
            Tasto::Dx => k(&mut v, Key::Esc, Mods::NONE),
            Tasto::Sx => tap(&mut v, Mods { alt: true, ..Mods::NONE }),
            Tasto::Fine => tap(&mut v, Mods::CMD),
            Tasto::Chiama => k(&mut v, Key::Enter, Mods { ctrl: true, ..Mods::NONE }),
            Tasto::Cancella => k(&mut v, Key::Backspace, Mods::NONE),
            Tasto::Stella => k(&mut v, Key::Char('*'), Mods::NONE),
            Tasto::Cancelletto if self.testo => {
                self.modo = match self.modo {
                    Modo::Minuscole => {
                        self.prima = true;
                        Modo::Iniziale
                    }
                    Modo::Iniziale => Modo::Cifre,
                    Modo::Cifre => Modo::Minuscole,
                };
            }
            Tasto::Cancelletto => k(&mut v, Key::Char('#'), Mods::NONE),
            Tasto::Cifra(c) => {
                let c = c.min(9);
                if !self.testo || self.modo == Modo::Cifre {
                    k(&mut v, Key::Char((b'0' + c) as char), Mods::NONE);
                    return v;
                }
                let set: Vec<char> = LETTERE[c as usize].chars().collect();
                let (n, nuova) = match self.ultima {
                    Some((u, i, t0)) if u == c && now.wrapping_sub(t0) < ATTESA => {
                        k(&mut v, Key::Backspace, Mods::NONE);
                        ((i + 1) % set.len(), false)
                    }
                    _ => (0, true),
                };
                if nuova {
                    // Una lettera nuova: maiuscola se è la prima o dopo . ? !
                    self.maiusc = self.modo == Modo::Iniziale && (self.prima || matches!(self.ultimo, Some('.' | '?' | '!')));
                    self.prima = false;
                }
                let ch = if self.maiusc { set[n].to_uppercase().next().unwrap_or(set[n]) } else { set[n] };
                self.ultimo = Some(ch);
                k(&mut v, Key::Char(ch), Mods::NONE);
                self.ultima = Some((c, n, now));
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lettere(t: &mut Tastierino, tasti: &[(u8, u32)]) -> alloc::string::String {
        let mut s = alloc::string::String::new();
        for &(c, now) in tasti {
            for e in t.tasto(Tasto::Cifra(c), now) {
                match e {
                    Event::Key(Key::Char(ch), _) => s.push(ch),
                    Event::Key(Key::Backspace, _) => {
                        s.pop();
                    }
                    _ => {}
                }
            }
        }
        s
    }

    #[test]
    fn a_tocchi_ripetuti_come_il_nokia() {
        let mut t = Tastierino { testo: true, ..Default::default() };
        // 4 4 (h i), pausa, 4 4 4 (i)... «Ciao»: 2 2 2 (c) 4 4 4 (i) 2 (a) 6 6 6 (o)
        let c = [(2, 0), (2, 100), (2, 200), (4, 300), (4, 400), (4, 500), (2, 1600), (6, 1700), (6, 1800), (6, 1900)];
        assert_eq!(lettere(&mut t, &c), "Ciao");
    }

    #[test]
    fn senza_testo_le_cifre_sono_cifre_e_fine_apre_l_indice() {
        let mut t = Tastierino::default();
        assert_eq!(t.tasto(Tasto::Cifra(5), 0), [Event::Key(Key::Char('5'), Mods::NONE)]);
        assert_eq!(t.tasto(Tasto::Cancelletto, 0), [Event::Key(Key::Char('#'), Mods::NONE)]);
        assert_eq!(t.tasto(Tasto::Fine, 0), [Event::ModsDown(Mods::CMD), Event::ModsUp(Mods::NONE)]);
        assert_eq!(t.tasto(Tasto::Dx, 0), [Event::Key(Key::Esc, Mods::NONE)]);
    }

    #[test]
    fn cancelletto_cambia_modo_e_123_scrive_cifre() {
        let mut t = Tastierino { testo: true, ..Default::default() };
        t.tasto(Tasto::Cancelletto, 0);
        assert_eq!(t.modo, Modo::Cifre);
        assert_eq!(lettere(&mut t, &[(7, 0), (3, 10)]), "73");
        t.tasto(Tasto::Cancelletto, 0);
        assert_eq!(t.modo, Modo::Minuscole);
        assert_eq!(lettere(&mut t, &[(7, 0), (7, 5000)]), "pp");
    }
}
