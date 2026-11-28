//! Eventi d'ingresso astratti: puntatore ed Esc, come li consegna l'OS (`input::GameEvent`).
//! Le coordinate dello schermo vengono convertite nello spazio logico 256x240 del gioco.

use crate::{VIEW_H, VIEW_W};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Clic in coordinate dello schermo `w`×`h`.
    Click { x: i32, y: i32, w: i32, h: i32 },
    Esc,
}

/// Altezza di una voce di menù nello spazio logico (come in `screen.rs`).
pub const MENU_ROW: i32 = 16;

/// Punto logico (256x240) da coordinate dello schermo, con la stessa scala e centratura di `render::Fb`.
pub fn to_view(x: i32, y: i32, w: i32, h: i32) -> Option<(i32, i32)> {
    let (w, h) = (w as i64, h as i64);
    let sc = (w * 65536 / VIEW_W as i64).min(h * 65536 / VIEW_H as i64);
    if sc <= 0 {
        return None;
    }
    let ox = (w - VIEW_W as i64 * sc / 65536) / 2;
    let oy = (h - VIEW_H as i64 * sc / 65536) / 2;
    let vx = (x as i64 - ox) * 65536 / sc;
    let vy = (y as i64 - oy) * 65536 / sc;
    if vx < 0 || vy < 0 || vx >= VIEW_W as i64 || vy >= VIEW_H as i64 {
        return None;
    }
    Some((vx as i32, vy as i32))
}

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
    fn clic_al_centro_colpisce_la_vista() {
        // 800x480: scala 2, vista centrata con bande laterali
        assert_eq!(to_view(400, 240, 800, 480), Some((128, 120)));
        assert_eq!(to_view(10, 240, 800, 480), None); // banda nera
    }

    #[test]
    fn riga_del_menu() {
        // prima voce: y logico = 60 + 22 = 82
        assert_eq!(menu_row_at(100, 85, 3), Some(0));
        assert_eq!(menu_row_at(100, 100, 3), Some(1));
        assert_eq!(menu_row_at(100, 130, 3), None); // fuori dalle tre voci
        assert_eq!(menu_row_at(5, 85, 3), None); // fuori a sinistra
    }
}
