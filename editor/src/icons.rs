//! Icone monocromatiche 10x10 disegnate con rettangoli. Senza heap.

use crate::gui::{Canvas, Pixel};

pub const SIZE: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Stop,
    Cut,
    Trash,
    Note,
}

/// Disegna l'icona `ic` con l'angolo in alto a sinistra (x, y).
pub fn icon<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, ic: Icon, col: u32) {
    match ic {
        Icon::Play => {
            // triangolo verso destra: larghezza 1, 3, ..., 9, poi di nuovo giù
            for r in 0..9usize {
                let d = if r > 4 { r - 4 } else { 4 - r };
                let w = 1 + (4 - d) * 2;
                c.rect(x, y + r, w, 1, col);
            }
        }
        Icon::Stop => c.rect(x + 1, y + 1, 8, 8, col),
        Icon::Cut => {
            c.rect(x + 4, y, 2, SIZE, col);
            c.rect(x, y + 4, SIZE, 2, col);
        }
        Icon::Trash => {
            c.rect(x, y, SIZE, 2, col); // coperchio
            c.rect(x + 3, y - 0, 4, 1, col); // maniglia
            c.rect(x + 1, y + 3, 8, 7, col); // corpo
        }
        Icon::Note => {
            c.rect(x + 7, y, 2, 8, col); // gambo
            c.rect(x + 2, y + 6, 6, 4, col); // testa
        }
    }
}
