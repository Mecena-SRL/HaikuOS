//! Mappe a blocchi 2x2 (metatile), come in Pokémon Rosso/Blu: la mappa è una griglia di
//! blocchi, ogni blocco è 4 tile, e gli attributi (solido, warp, erba) stanno nella tabella del blocco.
//! Le collisioni usano lo stesso trait `Solid` della fisica a tile.

use crate::{Frame, Solid};

/// Attributi di un blocco (bit).
pub const SOLID: u8 = 1;
pub const WARP: u8 = 2;
pub const GRASS: u8 = 4;

/// Mappa a blocchi: `blocks` contiene l'indice del blocco per cella (w*h), `attrs[id]` gli attributi,
/// `tiles[id]` i quattro tile del blocco (in ordine: alto-sx, alto-dx, basso-sx, basso-dx).
pub struct BlockMap<'a> {
    pub w: usize,
    pub h: usize,
    /// Lato di un tile in pixel: un blocco misura `2 * tile`. Usato da disegno e collisione.
    pub tile: i32,
    pub blocks: &'a [u8],
    pub attrs: &'a [u8],
    pub tiles: &'a [[u8; 4]],
}

impl BlockMap<'_> {
    /// Blocco in (bx, by) in coordinate di blocco. Fuori mappa: solido.
    pub fn block_at(&self, bx: i32, by: i32) -> Option<usize> {
        if bx < 0 || by < 0 || bx as usize >= self.w || by as usize >= self.h {
            return None;
        }
        Some(self.blocks[by as usize * self.w + bx as usize] as usize)
    }

    /// Attributi del blocco in (bx, by); fuori mappa ritorna SOLID.
    pub fn attr_at(&self, bx: i32, by: i32) -> u8 {
        match self.block_at(bx, by) {
            Some(id) => self.attrs.get(id).copied().unwrap_or(SOLID),
            None => SOLID,
        }
    }

    /// Attributi del blocco che contiene il punto (x, y) in pixel.
    pub fn attr_px(&self, x: i32, y: i32) -> u8 {
        let size = 2 * self.tile;
        self.attr_at(x.div_euclid(size), y.div_euclid(size))
    }
}

impl Solid for BlockMap<'_> {
    fn hits(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let size = 2 * self.tile;
        for by in y.div_euclid(size)..=(y + h - 1).div_euclid(size) {
            for bx in x.div_euclid(size)..=(x + w - 1).div_euclid(size) {
                if self.attr_at(bx, by) & SOLID != 0 {
                    return true;
                }
            }
        }
        false
    }
}

impl Frame<'_> {
    /// Disegna una mappa a blocchi: ogni blocco è 2x2 tile di `tile` pixel; `pal[i]` è il colore del tile `i`.
    pub fn draw_blocks(&mut self, m: &BlockMap, pal: &[u32], cam_x: i32, cam_y: i32) {
        let tile = m.tile;
        for by in 0..m.h as i32 {
            for bx in 0..m.w as i32 {
                let Some(id) = m.block_at(bx, by) else { continue };
                let Some(t) = m.tiles.get(id) else { continue };
                for (k, &ti) in t.iter().enumerate() {
                    let (tx, ty) = ((k % 2) as i32, (k / 2) as i32);
                    let c = pal.get(ti as usize).copied().unwrap_or(0xFFFF_00FF);
                    let px = (bx * 2 + tx) * tile - cam_x;
                    let py = (by * 2 + ty) * tile - cam_y;
                    self.fill_rect(px, py, tile, tile, c);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{px, Body, step, to_px, ONE};

    #[test]
    fn solid_block_stops_body() {
        // 4x2 blocchi: id 0 libero, id 1 muro
        let blocks = [0u8, 1, 0, 0, 0, 1, 0, 0];
        let attrs = [0u8, SOLID];
        let tiles = [[0u8; 4], [1u8; 4]];
        let m = BlockMap { w: 4, h: 2, tile: 8, blocks: &blocks, attrs: &attrs, tiles: &tiles };
        let mut b = Body { x: px(2), y: px(2), vx: ONE, w: 8, h: 8, ..Default::default() };
        for _ in 0..40 {
            step(&mut b, &m);
        }
        assert!(to_px(b.x) + b.w <= 16); // fermo prima del blocco 1 (x = 16)
    }

    #[test]
    fn collision_matches_drawing_at_tile_16() {
        // blocco solido in colonna 1 con tile=16: il muro disegnato va da x=32 a x=63
        let blocks = [0u8, 1, 0, 0];
        let attrs = [0u8, SOLID];
        let tiles = [[0u8; 4], [1u8; 4]];
        let m = BlockMap { w: 2, h: 1, tile: 16, blocks: &blocks, attrs: &attrs, tiles: &tiles };
        let mut b = Body { x: px(2), y: px(2), vx: ONE, w: 8, h: 8, ..Default::default() };
        for _ in 0..80 {
            step(&mut b, &m);
        }
        assert_eq!(to_px(b.x) + b.w, 32);
    }

    #[test]
    fn attributes_and_out_of_map() {
        let blocks = [0u8, 2, 0, 0];
        let attrs = [0u8, SOLID, WARP];
        let tiles = [[0u8; 4]; 3];
        let m = BlockMap { w: 2, h: 2, tile: 8, blocks: &blocks, attrs: &attrs, tiles: &tiles };
        assert_eq!(m.attr_at(1, 0), WARP);
        assert_eq!(m.attr_at(5, 5), SOLID);
    }
}
