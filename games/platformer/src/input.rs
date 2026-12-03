//! Comandi d'ingresso astratti: clic ed Esc, come li passa il backend dell'OS.
//! Il backend converte le coordinate dello schermo nello spazio logico 256x240 del gioco.

use crate::VIEW_W;
use crate::VIEW_H;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Clic in coordinate logiche (256x240).
    Click(i32, i32),
    Esc,
}

/// Altezza di una voce di menù nello spazio logico (come in `screen.rs`).
pub const MENU_ROW: i32 = 16;

/// Indice della voce di menù (0..rows) sotto il punto logico, come disegnate in `screen.rs`.
pub fn menu_row_at(vx: i32, vy: i32, rows: usize) -> Option<usize> {
    let (x0, x1) = (VIEW_W / 8 + 4, VIEW_W / 8 + VIEW_W * 3 / 4 - 4);
    let top = VIEW_H / 4 + 22;
    if vx < x0 || vx >= x1 || vy < top {
        return None;
    }
    let i = ((vy - top) / MENU_ROW) as usize;
    if i < rows { Some(i) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riga_del_menu() {
        // prima voce: y logico = 60 + 22 = 82
        assert_eq!(menu_row_at(100, 85, 3), Some(0));
        assert_eq!(menu_row_at(100, 100, 3), Some(1));
        assert_eq!(menu_row_at(100, 130, 3), None); // fuori dalle tre voci
        assert_eq!(menu_row_at(5, 85, 3), None); // fuori a sinistra
    }

    #[test]
    fn comandi_sono_confrontabili() {
        assert_eq!(Cmd::Click(3, 4), Cmd::Click(3, 4));
        assert_ne!(Cmd::Esc, Cmd::Click(0, 0));
    }
}
