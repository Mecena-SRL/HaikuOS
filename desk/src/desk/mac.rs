//! Tastiera dei Mac come in macOS: ⌘ (che arriva come Super) fa ciò che altrove fa Ctrl. Qui e solo qui:
//! finestre, app e programmi degli altri sistemi ricevono già il tasto tradotto. Il Control vero resta.

use crate::input::{Key, Mods};

#[derive(Debug, PartialEq)]
pub(super) enum Mac {
    Tasto(Key, Mods),
    /// Voce di menu del sistema.
    Azione(u16),
    Cerca,
}

/// I modificatori tenuti: ⌘ si presenta come Ctrl (e da solo non apre l'Indice).
pub(super) fn mods(m: Mods) -> Mods {
    Mods { ctrl: m.ctrl || m.sup, sup: m.sup && m.ctrl, ..m }
}

pub(super) fn tasto(k: Key, m: Mods, terminale: bool) -> Mac {
    use Key::*;
    let tieni = Mac::Tasto(k, m);
    if !m.sup {
        // Opzione+frecce: una parola alla volta.
        return match k {
            // ⌃↑ tutte le finestre, ⌃←/→ i tavoli (ci arrivano anche i gesti a tre dita).
            Up if m.ctrl && !m.alt && !m.shift => Mac::Tasto(Tab, Mods::CMD),
            Left | Right if m.ctrl && !m.alt && !m.shift => Mac::Tasto(k, Mods { sup: true, ..m }),
            Left | Right if m.alt && !m.ctrl => Mac::Tasto(k, Mods { alt: false, ctrl: true, ..m }),
            _ => tieni,
        };
    }
    if m.ctrl {
        // ⌃⌘Q blocca; il resto con tutti e due (i tavoli con le frecce) è già del sistema.
        return if matches!(k, Char('q' | 'Q')) { Mac::Azione(3) } else { tieni };
    }
    let cmd = Mods { sup: false, ctrl: true, ..m };
    let liscio = Mods { sup: false, ..m };
    match k {
        // Passa da un'app all'altra, finché ⌘ resta giù.
        Tab => Mac::Tasto(Tab, Mods { alt: true, ..liscio }),
        Char(' ') => Mac::Cerca,
        Char('q' | 'Q') => Mac::Azione(950),
        Char('m' | 'M' | 'h' | 'H') if !m.shift && !m.alt => Mac::Azione(20),
        Char(',') => Mac::Azione(2),
        // Istantanee: ⇧⌘3 tutto lo schermo, ⇧⌘4 una zona, ⇧⌘5 la barra (anche coi segni del layout italiano).
        Char('3' | '£') if m.shift => Mac::Tasto(Print, Mods { shift: true, ..Mods::NONE }),
        Char('4' | '$') if m.shift => Mac::Azione(8),
        Char('5' | '%') if m.shift => Mac::Tasto(Print, Mods::NONE),
        Left => Mac::Tasto(Home, liscio),
        Right => Mac::Tasto(End, liscio),
        Up => Mac::Tasto(Home, cmd),
        Down => Mac::Tasto(End, cmd),
        // Indietro e avanti (Browser, File).
        Char('[') => Mac::Tasto(Left, Mods { alt: true, ..liscio }),
        Char(']') => Mac::Tasto(Right, Mods { alt: true, ..liscio }),
        // Nel Terminale Ctrl+C interrompe: le scorciatoie di ⌘ sono quelle con Maiusc.
        Char('c' | 'v' | 'a' | 't' | 'w' | 'n' | 'f' | 'k') if terminale => Mac::Tasto(k, Mods { shift: true, ..cmd }),
        _ => Mac::Tasto(k, cmd),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn come_su_macos() {
        let cmd = Mods::CMD;
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let ctrl_shift = Mods { shift: true, ..ctrl };
        assert_eq!(tasto(Key::Char('c'), cmd, false), Mac::Tasto(Key::Char('c'), ctrl));
        assert_eq!(tasto(Key::Char('c'), cmd, true), Mac::Tasto(Key::Char('c'), ctrl_shift));
        // Il Control vero nel Terminale resta l'interruzione.
        assert_eq!(tasto(Key::Char('c'), ctrl, true), Mac::Tasto(Key::Char('c'), ctrl));
        assert_eq!(tasto(Key::Tab, cmd, false), Mac::Tasto(Key::Tab, Mods { alt: true, ..Mods::NONE }));
        assert_eq!(tasto(Key::Up, ctrl, false), Mac::Tasto(Key::Tab, cmd));
        assert_eq!(tasto(Key::Left, cmd, false), Mac::Tasto(Key::Home, Mods::NONE));
        assert_eq!(tasto(Key::Char('q'), cmd, false), Mac::Azione(950));
        assert_eq!(mods(cmd), ctrl);
    }
}
