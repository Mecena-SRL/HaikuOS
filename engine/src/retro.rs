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

/// Segna in `out` (stessa lunghezza di `sprites`) quali sprite si disegnano sulla riga `line`:
/// al massimo `max_per_line` tra quelli che la toccano, nell'ordine di lista. Ritorna quanti sono scartati.
/// Chi disegna chiama questa funzione per ogni riga: così uno sprite scartato su alcune righe
/// non compare su quelle.
pub fn draw_on_line(sprites: &[SpriteBox], line: i32, max_per_line: usize, out: &mut [bool]) -> usize {
    let mut count = 0;
    let mut dropped = 0;
    for (i, s) in sprites.iter().enumerate() {
        let touches = line >= s.y && line < s.y + s.h;
        out[i] = touches && count < max_per_line;
        if touches {
            if out[i] {
                count += 1;
            } else {
                dropped += 1;
            }
        }
    }
    dropped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ninth_sprite_is_dropped_only_where_it_overlaps() {
        let mut sprites = [SpriteBox { x: 0, y: 0, w: 8, h: 8 }; 9];
        for (i, s) in sprites.iter_mut().enumerate() {
            s.x = i as i32 * 2;
        }
        sprites[8].y = 4; // nono sprite, più basso: tocca le righe 4..11
        let mut vis = [false; 9];
        assert_eq!(draw_on_line(&sprites, 2, 8, &mut vis), 0); // riga 2: solo gli otto
        assert_eq!(draw_on_line(&sprites, 5, 8, &mut vis), 1); // riga 5: il nono scartato
        assert!(!vis[8]);
        assert_eq!(draw_on_line(&sprites, 9, 8, &mut vis), 0); // riga 9: il nono è da solo
        assert!(vis[8]);
    }

    #[test]
    fn works_below_row_256() {
        let sprites = [SpriteBox { x: 0, y: 260, w: 8, h: 8 }];
        let mut vis = [false; 1];
        draw_on_line(&sprites, 262, 8, &mut vis);
        assert!(vis[0]);
    }
}
