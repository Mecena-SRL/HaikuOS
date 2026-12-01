//! Bitboard: una casa per bit (a1 = bit 0, h1 = bit 7, a8 = bit 56, h8 = bit 63).
//! Tabelle d'attacco calcolate a tempo di compilazione (`const fn`), nessuna memoria a runtime.
//! I pezzi lunghi usano i raggi classici: si trova il primo pezzo che blocca e si taglia il raggio.

pub type Bb = u64;

pub const FILE_A: Bb = 0x0101_0101_0101_0101;
pub const FILE_H: Bb = FILE_A << 7;
pub const RANK_1: Bb = 0xFF;
pub const RANK_2: Bb = RANK_1 << 8;
pub const RANK_4: Bb = RANK_1 << 24;
pub const RANK_5: Bb = RANK_1 << 32;
pub const RANK_7: Bb = RANK_1 << 48;
pub const RANK_8: Bb = RANK_1 << 56;

#[inline]
pub const fn bit(sq: u8) -> Bb {
    1u64 << sq
}

/// Estrae e rimuove il bit più basso. `b` non deve essere vuoto.
#[inline]
pub fn pop(b: &mut Bb) -> u8 {
    let s = b.trailing_zeros() as u8;
    *b &= *b - 1;
    s
}

/// Iteratore sulle case di un bitboard, dalla più bassa.
pub struct Squares(pub Bb);

impl Iterator for Squares {
    type Item = u8;
    #[inline]
    fn next(&mut self) -> Option<u8> {
        if self.0 == 0 {
            None
        } else {
            Some(pop(&mut self.0))
        }
    }
}

const fn leaper(deltas: &[(i8, i8)]) -> [Bb; 64] {
    let mut t = [0u64; 64];
    let mut sq = 0;
    while sq < 64 {
        let (f, r) = ((sq % 8) as i8, (sq / 8) as i8);
        let mut i = 0;
        while i < deltas.len() {
            let (nf, nr) = (f + deltas[i].0, r + deltas[i].1);
            if nf >= 0 && nf < 8 && nr >= 0 && nr < 8 {
                t[sq] |= 1u64 << (nr * 8 + nf);
            }
            i += 1;
        }
        sq += 1;
    }
    t
}

pub const KNIGHT: [Bb; 64] = leaper(&[(1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2)]);
pub const KING: [Bb; 64] = leaper(&[(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)]);
/// Case attaccate da un pedone del colore indicato (0 bianco, 1 nero).
pub const PAWN: [[Bb; 64]; 2] = [leaper(&[(-1, 1), (1, 1)]), leaper(&[(-1, -1), (1, -1)])];

/// Direzioni: le prime quattro crescono di indice (il primo blocco è il bit più basso).
const DIRS: [(i8, i8); 8] = [(0, 1), (1, 0), (1, 1), (-1, 1), (0, -1), (-1, 0), (-1, -1), (1, -1)];

const fn rays() -> [[Bb; 64]; 8] {
    let mut t = [[0u64; 64]; 8];
    let mut d = 0;
    while d < 8 {
        let mut sq = 0;
        while sq < 64 {
            let (mut f, mut r) = ((sq % 8) as i8, (sq / 8) as i8);
            loop {
                f += DIRS[d].0;
                r += DIRS[d].1;
                if f < 0 || f > 7 || r < 0 || r > 7 {
                    break;
                }
                t[d][sq] |= 1u64 << (r * 8 + f);
            }
            sq += 1;
        }
        d += 1;
    }
    t
}

pub const RAYS: [[Bb; 64]; 8] = rays();

#[inline]
fn ray(d: usize, sq: u8, occ: Bb) -> Bb {
    let r = RAYS[d][sq as usize];
    let blk = r & occ;
    if blk == 0 {
        return r;
    }
    let first = if d < 4 { blk.trailing_zeros() } else { 63 - blk.leading_zeros() };
    r ^ RAYS[d][first as usize]
}

#[inline]
pub fn rook(sq: u8, occ: Bb) -> Bb {
    ray(0, sq, occ) | ray(1, sq, occ) | ray(4, sq, occ) | ray(5, sq, occ)
}

#[inline]
pub fn bishop(sq: u8, occ: Bb) -> Bb {
    ray(2, sq, occ) | ray(3, sq, occ) | ray(6, sq, occ) | ray(7, sq, occ)
}

/// Case strettamente fra `a` e `b` se sono allineate (riga, colonna, diagonale), altrimenti 0.
pub fn between(a: u8, b: u8) -> Bb {
    for d in 0..8 {
        if RAYS[d][a as usize] & bit(b) != 0 {
            return RAYS[d][a as usize] & !RAYS[d][b as usize] & !bit(b);
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leapers() {
        assert_eq!(KNIGHT[0].count_ones(), 2);
        assert_eq!(KNIGHT[27].count_ones(), 8);
        assert_eq!(KING[0], bit(1) | bit(8) | bit(9));
        assert_eq!(PAWN[0][12], bit(19) | bit(21));
        assert_eq!(PAWN[1][8], bit(1));
    }

    #[test]
    fn sliders() {
        assert_eq!(rook(0, 0).count_ones(), 14);
        assert_eq!(bishop(27, 0).count_ones(), 13);
        // Torre in a1 bloccata in a3 e c1.
        let occ = bit(16) | bit(2);
        assert_eq!(rook(0, occ), bit(8) | bit(16) | bit(1) | bit(2));
        assert_eq!(between(0, 63).count_ones(), 6);
        assert_eq!(between(0, 10), 0);
    }
}
