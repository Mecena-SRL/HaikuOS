//! Modalità retro: limite di sprite per riga, come l'NES (8 per riga, in ordine di OAM).
//! Gli sprite oltre il limite non si disegnano su quella riga: lo sfarfallio è il comportamento voluto.

/// Rettangolo di uno sprite, in pixel dello schermo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteBox {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Segna in `visible` gli sprite che si disegnano. Per ogni riga, al massimo `max_per_line` sprite
/// (i primi in ordine di lista) che la toccano. Ritorna quante coppie (riga, sprite) sono state scartate.
/// `visible` deve avere la stessa lunghezza di `sprites`.
pub fn budget(sprites: &[SpriteBox], max_per_line: usize, screen_h: i32, visible: &mut [bool]) -> usize {
    let mut dropped = 0;
    for v in visible.iter_mut() {
        *v = false;
    }
    for line in 0..screen_h.min(256) {
        let mut count = 0;
        for (i, s) in sprites.iter().enumerate() {
            if line < s.y || line >= s.y + s.h {
                continue;
            }
            if count < max_per_line {
                count += 1;
                visible[i] = true;
            } else {
                dropped += 1; // conteggio di coppie (riga, sprite) scartate
            }
        }
    }
    dropped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ninth_sprite_on_a_line_is_dropped() {
        let sprites: [SpriteBox; 9] = core::array::from_fn(|i| SpriteBox { x: i as i32 * 2, y: 0, w: 8, h: 8 });
        let mut vis = [false; 9];
        let dropped = budget(&sprites, 8, 8, &mut vis);
        assert!(vis[..8].iter().all(|&v| v));
        assert!(!vis[8]);
        assert_eq!(dropped, 8); // una scartata per ognuna delle 8 righe
    }

    #[test]
    fn sprites_on_other_lines_are_not_affected() {
        let sprites = [SpriteBox { x: 0, y: 0, w: 8, h: 8 }, SpriteBox { x: 0, y: 20, w: 8, h: 8 }];
        let mut vis = [false; 2];
        assert_eq!(budget(&sprites, 1, 32, &mut vis), 0);
        assert!(vis.iter().all(|&v| v));
    }
}
