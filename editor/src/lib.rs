//! Motore dati dell'editor di giochi di HaikuOS.
//! `no_std`, nessuna allocazione: tutto ha dimensione fissa, adatto a GBA.

#![cfg_attr(not(test), no_std)]

pub mod dirty;
pub mod font;
pub mod font_aa;
pub mod gui;
pub mod icons;
pub mod input;
pub mod music;
pub mod photo;
pub mod platform;
pub mod theme;
pub mod ui;
pub mod video;

/// Griglia di tile, `cells[y][x]`. Valore 0 = vuoto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Grid<const W: usize, const H: usize> {
    pub cells: [[u8; W]; H],
}

impl<const W: usize, const H: usize> Default for Grid<W, H> {
    fn default() -> Self {
        Self { cells: [[0; W]; H] }
    }
}

impl<const W: usize, const H: usize> Grid<W, H> {
    pub fn get(&self, x: usize, y: usize) -> Option<u8> {
        self.cells.get(y)?.get(x).copied()
    }

    /// Imposta una cella e restituisce il valore precedente.
    pub fn set(&mut self, x: usize, y: usize, v: u8) -> Option<u8> {
        let c = self.cells.get_mut(y)?.get_mut(x)?;
        Some(core::mem::replace(c, v))
    }

    /// Riempie il rettangolo [x0..=x1] x [y0..=y1], ritagliato ai bordi.
    pub fn fill_rect(&mut self, x0: usize, y0: usize, x1: usize, y1: usize, v: u8) {
        for row in self.cells.iter_mut().take(y1 + 1).skip(y0) {
            for c in row.iter_mut().take(x1 + 1).skip(x0) {
                *c = v;
            }
        }
    }
}

/// Oggetto posizionato (nemico, giocatore, pedina...). `kind` lo interpreta il gioco.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sprite {
    pub kind: u8,
    pub x: u16,
    pub y: u16,
}

/// Una scena: sfondo a tile, livello "solido" (collisioni) e al massimo `N` sprite.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scene<const W: usize, const H: usize, const N: usize> {
    pub tiles: Grid<W, H>,
    /// 1 = la tile blocca il passaggio, 0 = libera.
    pub solid: Grid<W, H>,
    pub sprites: [Option<Sprite>; N],
}

impl<const W: usize, const H: usize, const N: usize> Default for Scene<W, H, N> {
    fn default() -> Self {
        Self { tiles: Grid::default(), solid: Grid::default(), sprites: [None; N] }
    }
}

/// Livello di una scena: sfondo o collisioni.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Tiles,
    Solid,
}

/// Modifica di una tile in un livello, per annullare e ripetere (undo/redo).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Edit {
    pub layer: Layer,
    pub x: u16,
    pub y: u16,
    pub old: u8,
    pub new: u8,
}

/// Un'operazione annullabile: modifica di tile o spostamento di uno sprite.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Tile(Edit),
    Sprite { i: usize, from: (u16, u16), to: (u16, u16) },
    /// Sprite inserito nello slot `i` (annullare lo toglie).
    Put { i: usize, sprite: Sprite },
    /// Sprite tolto dallo slot `i` (annullare lo rimette).
    Take { i: usize, sprite: Sprite },
    /// Più modifiche di tile annullate in un solo passo (un tratto di pennello a blocchi).
    Group { len: u8, edits: [Edit; 4] },
}

/// Tipo di sprite speciale: punto di partenza del giocatore. Unico per scena.
pub const SPAWN_KIND: u8 = 255;

/// Pile di undo e redo a dimensione fissa: oltre `N` modifiche perde la più vecchia.
/// Una nuova modifica svuota la pila di redo.
pub struct History<const N: usize> {
    ops: [Option<Op>; N],
    len: usize,
    redo: [Option<Op>; N],
    rlen: usize,
}

impl<const N: usize> Default for History<N> {
    fn default() -> Self {
        Self { ops: [None; N], len: 0, redo: [None; N], rlen: 0 }
    }
}

fn push_bounded<T: Copy, const N: usize>(ops: &mut [Option<T>; N], len: &mut usize, e: T) {
    if N == 0 {
        return;
    }
    if *len == N {
        ops.copy_within(1.., 0);
        *len -= 1;
    }
    ops[*len] = Some(e);
    *len += 1;
}

impl<const N: usize> History<N> {
    fn push(&mut self, e: Op) {
        push_bounded(&mut self.ops, &mut self.len, e);
        self.rlen = 0;
    }

    /// Ultima operazione annullabile, senza rimuoverla (serve a ridisegnare solo ciò che cambia).
    pub fn peek(&self) -> Option<Op> {
        self.len.checked_sub(1).and_then(|i| self.ops[i])
    }

    /// Ultima operazione ripetibile, senza rimuoverla.
    pub fn peek_redo(&self) -> Option<Op> {
        self.rlen.checked_sub(1).and_then(|i| self.redo[i])
    }

    fn pop(&mut self) -> Option<Op> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        self.ops[self.len].take()
    }

    fn pop_redo(&mut self) -> Option<Op> {
        if self.rlen == 0 {
            return None;
        }
        self.rlen -= 1;
        self.redo[self.rlen].take()
    }
}

impl<const W: usize, const H: usize, const N: usize> Scene<W, H, N> {
    fn grid_mut(&mut self, l: Layer) -> &mut Grid<W, H> {
        match l {
            Layer::Tiles => &mut self.tiles,
            Layer::Solid => &mut self.solid,
        }
    }

    /// Dipinge una tile di un livello. Registra l'undo solo se il valore cambia.
    pub fn paint_layer<const M: usize>(
        &mut self,
        hist: &mut History<M>,
        layer: Layer,
        x: usize,
        y: usize,
        v: u8,
    ) -> bool {
        let grid = match layer {
            Layer::Tiles => &self.tiles,
            Layer::Solid => &self.solid,
        };
        match grid.get(x, y) {
            Some(old) if old != v => {
                self.grid_mut(layer).set(x, y, v);
                hist.push(Op::Tile(Edit { layer, x: x as u16, y: y as u16, old, new: v }));
                true
            }
            _ => false,
        }
    }

    /// Dipinge un blocco 2x2 (coordinate di blocco) in un livello. Un solo passo di undo.
    pub fn paint_block<const M: usize>(
        &mut self,
        hist: &mut History<M>,
        layer: Layer,
        bx: usize,
        by: usize,
        v: u8,
    ) -> bool {
        let mut edits = [Edit { layer, x: 0, y: 0, old: 0, new: v }; 4];
        let mut len = 0usize;
        for dy in 0..2 {
            for dx in 0..2 {
                let (x, y) = (bx * 2 + dx, by * 2 + dy);
                let grid = match layer {
                    Layer::Tiles => &self.tiles,
                    Layer::Solid => &self.solid,
                };
                if let Some(old) = grid.get(x, y).filter(|&o| o != v) {
                    edits[len] = Edit { layer, x: x as u16, y: y as u16, old, new: v };
                    len += 1;
                }
            }
        }
        if len == 0 {
            return false;
        }
        for e in &edits[..len] {
            self.grid_mut(layer).set(e.x as usize, e.y as usize, e.new);
        }
        hist.push(Op::Group { len: len as u8, edits });
        true
    }

    /// Dipinge una tile dello sfondo.
    pub fn paint<const M: usize>(&mut self, hist: &mut History<M>, x: usize, y: usize, v: u8) -> bool {
        self.paint_layer(hist, Layer::Tiles, x, y, v)
    }

    /// Indice dello sprite nella cella (x, y), se c'è.
    pub fn sprite_at(&self, x: u16, y: u16) -> Option<usize> {
        self.sprites.iter().position(|s| matches!(s, Some(s) if s.x == x && s.y == y))
    }

    /// Posizione del punto di partenza, se c'è.
    pub fn spawn(&self) -> Option<(u16, u16)> {
        self.sprites.iter().flatten().find(|s| s.kind == SPAWN_KIND).map(|s| (s.x, s.y))
    }

    /// Mette il punto di partenza in (x, y), spostando quello esistente. Annullabile.
    pub fn set_spawn<const M: usize>(&mut self, hist: &mut History<M>, x: u16, y: u16) -> bool {
        match self.sprites.iter().position(|s| matches!(s, Some(s) if s.kind == SPAWN_KIND)) {
            Some(i) => self.move_sprite(hist, i, x, y),
            None => {
                let sprite = Sprite { kind: SPAWN_KIND, x, y };
                match self.add_sprite_op(sprite) {
                    Some(i) => {
                        hist.push(Op::Put { i, sprite });
                        true
                    }
                    None => false,
                }
            }
        }
    }

    /// Toglie lo sprite `i`. Annullabile.
    pub fn remove_sprite_op<const M: usize>(&mut self, hist: &mut History<M>, i: usize) -> bool {
        match self.sprites.get_mut(i).and_then(|s| s.take()) {
            Some(sprite) => {
                hist.push(Op::Take { i, sprite });
                true
            }
            None => false,
        }
    }

    fn add_sprite_op(&mut self, sprite: Sprite) -> Option<usize> {
        let i = self.sprites.iter().position(|s| s.is_none())?;
        self.sprites[i] = Some(sprite);
        Some(i)
    }

    /// Sposta lo sprite `i` in (x, y), se la cella è libera. Annullabile.
    pub fn move_sprite<const M: usize>(&mut self, hist: &mut History<M>, i: usize, x: u16, y: u16) -> bool {
        let Some(from) = self.sprites.get(i).copied().flatten().map(|s| (s.x, s.y)) else { return false };
        if from == (x, y) || (x as usize) >= W || (y as usize) >= H || self.sprite_at(x, y).is_some() {
            return false;
        }
        if let Some(Some(sp)) = self.sprites.get_mut(i) {
            sp.x = x;
            sp.y = y;
        }
        hist.push(Op::Sprite { i, from, to: (x, y) });
        true
    }

    fn apply(&mut self, op: Op, to_new: bool) {
        match op {
            Op::Tile(e) => {
                let v = if to_new { e.new } else { e.old };
                self.grid_mut(e.layer).set(e.x as usize, e.y as usize, v);
            }
            Op::Sprite { i, from, to } => {
                let (x, y) = if to_new { to } else { from };
                if let Some(Some(sp)) = self.sprites.get_mut(i) {
                    sp.x = x;
                    sp.y = y;
                }
            }
            Op::Group { len, edits } => {
                for e in &edits[..len as usize] {
                    let v = if to_new { e.new } else { e.old };
                    self.grid_mut(e.layer).set(e.x as usize, e.y as usize, v);
                }
            }
            Op::Put { i, sprite } => {
                if let Some(slot) = self.sprites.get_mut(i) {
                    *slot = if to_new { Some(sprite) } else { None };
                }
            }
            Op::Take { i, sprite } => {
                if let Some(slot) = self.sprites.get_mut(i) {
                    *slot = if to_new { None } else { Some(sprite) };
                }
            }
        }
    }

    /// Annulla l'ultima operazione (tile o sprite) e la mette in redo.
    pub fn undo<const M: usize>(&mut self, hist: &mut History<M>) -> bool {
        let Some(op) = hist.pop() else { return false };
        self.apply(op, false);
        push_bounded(&mut hist.redo, &mut hist.rlen, op);
        true
    }

    /// Ripete l'ultima operazione annullata.
    pub fn redo<const M: usize>(&mut self, hist: &mut History<M>) -> bool {
        let Some(op) = hist.pop_redo() else { return false };
        self.apply(op, true);
        push_bounded(&mut hist.ops, &mut hist.len, op);
        true
    }

    /// Inserisce uno sprite nel primo slot libero.
    pub fn add_sprite(&mut self, s: Sprite) -> Option<usize> {
        let i = self.sprites.iter().position(|slot| slot.is_none())?;
        self.sprites[i] = Some(s);
        Some(i)
    }

    pub fn remove_sprite(&mut self, i: usize) -> Option<Sprite> {
        self.sprites.get_mut(i)?.take()
    }

    /// Dimensione del formato di salvataggio.
    pub const fn encoded_len() -> usize {
        4 + 2 * W * H + N * 6
    }

    /// Salva in `out`: magic, tile, livello solido (righe), sprite a 6 byte ciascuno.
    pub fn encode(&self, out: &mut [u8]) -> Option<usize> {
        let out = out.get_mut(..Self::encoded_len())?;
        out[..4].copy_from_slice(&MAGIC);
        let mut p = 4;
        for grid in [&self.tiles, &self.solid] {
            for row in grid.cells.iter() {
                out[p..p + W].copy_from_slice(row);
                p += W;
            }
        }
        for slot in self.sprites.iter() {
            let rec = match slot {
                Some(s) => {
                    let [xl, xh] = s.x.to_le_bytes();
                    let [yl, yh] = s.y.to_le_bytes();
                    [1, s.kind, xl, xh, yl, yh]
                }
                None => [0; 6],
            };
            out[p..p + 6].copy_from_slice(&rec);
            p += 6;
        }
        Some(Self::encoded_len())
    }

    /// Carica da un buffer salvato con `encode`. `None` se non valido.
    pub fn decode(buf: &[u8]) -> Option<Self> {
        if buf.len() != Self::encoded_len() || buf[..4] != MAGIC {
            return None;
        }
        let mut s = Self::default();
        let mut p = 4;
        for grid in [&mut s.tiles, &mut s.solid] {
            for row in grid.cells.iter_mut() {
                row.copy_from_slice(&buf[p..p + W]);
                p += W;
            }
        }
        for slot in s.sprites.iter_mut() {
            let r = &buf[p..p + 6];
            p += 6;
            if r[0] == 1 {
                *slot = Some(Sprite {
                    kind: r[1],
                    x: u16::from_le_bytes([r[2], r[3]]),
                    y: u16::from_le_bytes([r[4], r[5]]),
                });
            }
        }
        Some(s)
    }
}

pub const MAGIC: [u8; 4] = *b"HGS2";

#[cfg(test)]
mod tests {
    use super::*;

    type S = Scene<8, 6, 4>;

    #[test]
    fn paint_and_undo() {
        let mut s = S::default();
        let mut h = History::<8>::default();
        assert!(s.paint(&mut h, 2, 3, 7));
        assert!(!s.paint(&mut h, 2, 3, 7)); // stesso valore: nessun undo
        assert_eq!(s.tiles.get(2, 3), Some(7));
        assert!(s.undo(&mut h));
        assert_eq!(s.tiles.get(2, 3), Some(0));
        assert!(!s.undo(&mut h));
    }

    #[test]
    fn history_drops_oldest() {
        let mut s = S::default();
        let mut h = History::<2>::default();
        s.paint(&mut h, 0, 0, 1);
        s.paint(&mut h, 1, 0, 1);
        s.paint(&mut h, 2, 0, 1);
        assert!(s.undo(&mut h));
        assert!(s.undo(&mut h));
        assert!(!s.undo(&mut h)); // il primo è stato scartato
        assert_eq!(s.tiles.get(0, 0), Some(1));
    }

    #[test]
    fn save_load_roundtrip() {
        let mut s = S::default();
        let mut h = History::<1>::default();
        s.paint(&mut h, 5, 4, 9);
        s.add_sprite(Sprite { kind: 3, x: 300, y: 2 });
        let mut buf = [0u8; 256];
        let n = s.encode(&mut buf).unwrap();
        assert_eq!(n, S::encoded_len());
        assert_eq!(S::decode(&buf[..n]), Some(s));
        assert_eq!(S::decode(&buf[..n - 1]), None);
    }

    #[test]
    fn solid_layer_roundtrip() {
        let mut s = S::default();
        s.solid.set(1, 1, 1);
        let mut buf = [0u8; 256];
        let n = s.encode(&mut buf).unwrap();
        let back = S::decode(&buf[..n]).unwrap();
        assert_eq!(back.solid.get(1, 1), Some(1));
        assert_eq!(back, s);
    }

    #[test]
    fn fill_rect_clips_bounds() {
        let mut g = Grid::<4, 4>::default();
        g.fill_rect(2, 2, 9, 9, 5);
        assert_eq!(g.get(3, 3), Some(5));
        assert_eq!(g.get(1, 1), Some(0));
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn undo_redo_covers_solid_layer() {
        let mut sc: Scene<4, 4, 2> = Scene::default();
        let mut h: History<8> = History::default();
        assert!(sc.paint_layer(&mut h, Layer::Solid, 1, 1, 1));
        assert_eq!(sc.solid.get(1, 1), Some(1));
        assert!(sc.undo(&mut h));
        assert_eq!(sc.solid.get(1, 1), Some(0));
        assert!(sc.redo(&mut h));
        assert_eq!(sc.solid.get(1, 1), Some(1));
    }

    #[test]
    fn sprite_move_undo_redo() {
        let mut sc: Scene<4, 4, 2> = Scene::default();
        let mut h: History<8> = History::default();
        sc.add_sprite(Sprite { kind: 1, x: 0, y: 0 });
        assert!(sc.move_sprite(&mut h, 0, 2, 3));
        assert_eq!(sc.sprite_at(2, 3), Some(0));
        assert!(!sc.move_sprite(&mut h, 0, 2, 3)); // stessa cella
        assert!(sc.undo(&mut h));
        assert_eq!(sc.sprites[0].map(|s| (s.x, s.y)), Some((0, 0)));
        assert!(sc.redo(&mut h));
        assert_eq!(sc.sprites[0].map(|s| (s.x, s.y)), Some((2, 3)));
    }

    #[test]
    fn spawn_put_move_and_undo() {
        let mut sc: Scene<4, 4, 2> = Scene::default();
        let mut h: History<8> = History::default();
        assert!(sc.set_spawn(&mut h, 1, 1));
        assert_eq!(sc.spawn(), Some((1, 1)));
        assert!(sc.set_spawn(&mut h, 2, 2)); // sposta, non duplica
        assert_eq!(sc.spawn(), Some((2, 2)));
        assert!(sc.undo(&mut h)); // torna a (1,1)
        assert_eq!(sc.spawn(), Some((1, 1)));
        assert!(sc.undo(&mut h)); // torna senza spawn
        assert_eq!(sc.spawn(), None);
        assert!(sc.redo(&mut h) && sc.redo(&mut h));
        assert!(sc.remove_sprite_op(&mut h, 0));
        assert_eq!(sc.spawn(), None);
        assert!(sc.undo(&mut h));
        assert_eq!(sc.spawn(), Some((2, 2)));
    }

    #[test]
    fn block_stroke_is_one_undo_step() {
        let mut sc: Scene<4, 4, 2> = Scene::default();
        let mut h: History<8> = History::default();
        assert!(sc.paint_block(&mut h, Layer::Tiles, 1, 1, 3));
        assert_eq!(sc.tiles.get(2, 2), Some(3));
        assert_eq!(sc.tiles.get(3, 3), Some(3));
        assert!(sc.undo(&mut h)); // un solo passo annulla tutti e quattro i tile
        assert_eq!(sc.tiles.get(2, 2), Some(0));
        assert_eq!(sc.tiles.get(3, 3), Some(0));
        assert!(!sc.undo(&mut h));
        assert!(sc.redo(&mut h));
        assert_eq!(sc.tiles.get(3, 2), Some(3));
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut sc: Scene<4, 4, 2> = Scene::default();
        let mut h: History<8> = History::default();
        sc.paint(&mut h, 0, 0, 3);
        sc.undo(&mut h);
        sc.paint(&mut h, 2, 2, 5);
        assert!(!sc.redo(&mut h));
    }
}
