//! Valutazione statica in centipedoni, dal punto di vista di chi muove.
//! Tabelle pezzo-casa a due fasi (apertura/finale, valori di PeSTO di R. Friederich, pubblici su
//! chessprogramming.org), interpolate con la fase di gioco; coppia degli alfieri, torri su colonne
//! aperte, pedoni passati e, nei finali senza pedoni, spinta del re perdente verso il bordo.

use crate::bitboard::{bit, Bb, Squares, FILE_A};
use crate::position::Position;
use crate::types::*;

pub const MG_VALUE: [i32; 6] = [82, 337, 365, 477, 1025, 0];
pub const EG_VALUE: [i32; 6] = [94, 281, 297, 512, 936, 0];
const PHASE_INC: [i32; 6] = [0, 1, 1, 2, 4, 0];

// Tabelle con a8 in alto a sinistra (come si legge una scacchiera): per il bianco l'indice è `sq ^ 56`.
#[rustfmt::skip]
const MG_PST: [[i32; 64]; 6] = [
    [ // pedone
          0,   0,   0,   0,   0,   0,  0,   0,
         98, 134,  61,  95,  68, 126, 34, -11,
         -6,   7,  26,  31,  65,  56, 25, -20,
        -14,  13,   6,  21,  23,  12, 17, -23,
        -27,  -2,  -5,  12,  17,   6, 10, -25,
        -26,  -4,  -4, -10,   3,   3, 33, -12,
        -35,  -1, -20, -23, -15,  24, 38, -22,
          0,   0,   0,   0,   0,   0,  0,   0,
    ],
    [ // cavallo
        -167, -89, -34, -49,  61, -97, -15, -107,
         -73, -41,  72,  36,  23,  62,   7,  -17,
         -47,  60,  37,  65,  84, 129,  73,   44,
          -9,  17,  19,  53,  37,  69,  18,   22,
         -13,   4,  16,  13,  28,  19,  21,   -8,
         -23,  -9,  12,  10,  19,  17,  25,  -16,
         -29, -53, -12,  -3,  -1,  18, -14,  -19,
        -105, -21, -58, -33, -17, -28, -19,  -23,
    ],
    [ // alfiere
        -29,   4, -82, -37, -25, -42,   7,  -8,
        -26,  16, -18, -13,  30,  59,  18, -47,
        -16,  37,  43,  40,  35,  50,  37,  -2,
         -4,   5,  19,  50,  37,  37,   7,  -2,
         -6,  13,  13,  26,  34,  12,  10,   4,
          0,  15,  15,  15,  14,  27,  18,  10,
          4,  15,  16,   0,   7,  21,  33,   1,
        -33,  -3, -14, -21, -13, -12, -39, -21,
    ],
    [ // torre
         32,  42,  32,  51, 63,  9,  31,  43,
         27,  32,  58,  62, 80, 67,  26,  44,
         -5,  19,  26,  36, 17, 45,  61,  16,
        -24, -11,   7,  26, 24, 35,  -8, -20,
        -36, -26, -12,  -1,  9, -7,   6, -23,
        -45, -25, -16, -17,  3,  0,  -5, -33,
        -44, -16, -20,  -9, -1, 11,  -6, -71,
        -19, -13,   1,  17, 16,  7, -37, -26,
    ],
    [ // donna
        -28,   0,  29,  12,  59,  44,  43,  45,
        -24, -39,  -5,   1, -16,  57,  28,  54,
        -13, -17,   7,   8,  29,  56,  47,  57,
        -27, -27, -16, -16,  -1,  17,  -2,   1,
         -9, -26,  -9, -10,  -2,  -4,   3,  -3,
        -14,   2, -11,  -2,  -5,   2,  14,   5,
        -35,  -8,  11,   2,   8,  15,  -3,   1,
         -1, -18,  -9,  10, -15, -25, -31, -50,
    ],
    [ // re
        -65,  23,  16, -15, -56, -34,   2,  13,
         29,  -1, -20,  -7,  -8,  -4, -38, -29,
         -9,  24,   2, -16, -20,   6,  22, -22,
        -17, -20, -12, -27, -30, -25, -14, -36,
        -49,  -1, -27, -39, -46, -44, -33, -51,
        -14, -14, -22, -46, -44, -30, -15, -27,
          1,   7,  -8, -64, -43, -16,   9,   8,
        -15,  36,  12, -54,   8, -28,  24,  14,
    ],
];

#[rustfmt::skip]
const EG_PST: [[i32; 64]; 6] = [
    [
          0,   0,   0,   0,   0,   0,   0,   0,
        178, 173, 158, 134, 147, 132, 165, 187,
         94, 100,  85,  67,  56,  53,  82,  84,
         32,  24,  13,   5,  -2,   4,  17,  17,
         13,   9,  -3,  -7,  -7,  -8,   3,  -1,
          4,   7,  -6,   1,   0,  -5,  -1,  -8,
         13,   8,   8,  10,  13,   0,   2,  -7,
          0,   0,   0,   0,   0,   0,   0,   0,
    ],
    [
        -58, -38, -13, -28, -31, -27, -63, -99,
        -25,  -8, -25,  -2,  -9, -25, -24, -52,
        -24, -20,  10,   9,  -1,  -9, -19, -41,
        -17,   3,  22,  22,  22,  11,   8, -18,
        -18,  -6,  16,  25,  16,  17,   4, -18,
        -23,  -3,  -1,  15,  10,  -3, -20, -22,
        -42, -20, -10,  -5,  -2, -20, -23, -44,
        -29, -51, -23, -15, -22, -18, -50, -64,
    ],
    [
        -14, -21, -11,  -8, -7,  -9, -17, -24,
         -8,  -4,   7, -12, -3, -13,  -4, -14,
          2,  -8,   0,  -1, -2,   6,   0,   4,
         -3,   9,  12,   9, 14,  10,   3,   2,
         -6,   3,  13,  19,  7,  10,  -3,  -9,
        -12,  -3,   8,  10, 13,   3,  -7, -15,
        -14, -18,  -7,  -1,  4,  -9, -15, -27,
        -23,  -9, -23,  -5, -9, -16,  -5, -17,
    ],
    [
        13, 10, 18, 15, 12,  12,   8,   5,
        11, 13, 13, 11, -3,   3,   8,   3,
         7,  7,  7,  5,  4,  -3,  -5,  -3,
         4,  3, 13,  1,  2,   1,  -1,   2,
         3,  5,  8,  4, -5,  -6,  -8, -11,
        -4,  0, -5, -1, -7, -12,  -8, -16,
        -6, -6,  0,  2, -9,  -9, -11,  -3,
        -9,  2,  3, -1, -5, -13,   4, -20,
    ],
    [
         -9,  22,  22,  27,  27,  19,  10,  20,
        -17,  20,  32,  41,  58,  25,  30,   0,
        -20,   6,   9,  49,  47,  35,  19,   9,
          3,  22,  24,  45,  57,  40,  57,  36,
        -18,  28,  19,  47,  31,  34,  39,  23,
        -16, -27,  15,   6,   9,  17,  10,   5,
        -22, -23, -30, -16, -16, -23, -36, -32,
        -33, -28, -22, -43,  -5, -32, -20, -41,
    ],
    [
        -74, -35, -18, -18, -11,  15,   4, -17,
        -12,  17,  14,  17,  17,  38,  23,  11,
         10,  17,  23,  15,  20,  45,  44,  13,
         -8,  22,  24,  27,  26,  33,  26,   3,
        -18,  -4,  21,  24,  27,  23,   9, -11,
        -19,  -3,  11,  21,  23,  16,   7,  -9,
        -27, -11,   4,  13,  14,   4,  -5, -17,
        -53, -34, -21, -11, -28, -14, -24, -43,
    ],
];

/// Bonus del pedone passato per traversa relativa (2..7), apertura e finale.
const PASSED_MG: [i32; 8] = [0, 0, 5, 10, 20, 35, 60, 0];
const PASSED_EG: [i32; 8] = [0, 0, 10, 20, 40, 70, 120, 0];

/// Colonne adiacenti (per i pedoni passati).
const fn file_mask(f: u8) -> Bb {
    FILE_A << f
}

/// Case davanti al pedone (sua colonna e adiacenti) fino alla promozione.
fn front_span(c: Color, s: Square) -> Bb {
    let f = file_of(s);
    let mut files = file_mask(f);
    if f > 0 {
        files |= file_mask(f - 1);
    }
    if f < 7 {
        files |= file_mask(f + 1);
    }
    let r = rank_of(s);
    let ahead: Bb = if c == WHITE {
        if r >= 7 {
            0
        } else {
            !0u64 << ((r + 1) * 8)
        }
    } else if r == 0 {
        0
    } else {
        !0u64 >> ((8 - r) * 8)
    };
    files & ahead
}

/// Fase di gioco 0 (finale) .. 24 (apertura).
pub fn phase(p: &Position) -> i32 {
    let mut ph = 0;
    for c in [WHITE, BLACK] {
        for k in KNIGHT..=QUEEN {
            ph += p.bb(c, k).count_ones() as i32 * PHASE_INC[k as usize];
        }
    }
    ph.min(24)
}

/// Valutazione dal punto di vista del bianco.
pub fn evaluate_white(p: &Position) -> i32 {
    let mut mg = [0i32; 2];
    let mut eg = [0i32; 2];
    for c in [WHITE, BLACK] {
        let flip = if c == WHITE { 56 } else { 0 };
        for k in PAWN..=KING {
            for s in Squares(p.bb(c, k)) {
                let i = (s ^ flip) as usize;
                mg[c as usize] += MG_VALUE[k as usize] + MG_PST[k as usize][i];
                eg[c as usize] += EG_VALUE[k as usize] + EG_PST[k as usize][i];
            }
        }
        if p.bb(c, BISHOP).count_ones() >= 2 {
            mg[c as usize] += 25;
            eg[c as usize] += 45;
        }
        let own_pawns = p.bb(c, PAWN);
        let their_pawns = p.bb(c ^ 1, PAWN);
        for s in Squares(p.bb(c, ROOK)) {
            let f = file_mask(file_of(s));
            if f & own_pawns == 0 {
                let open = f & their_pawns == 0;
                mg[c as usize] += if open { 25 } else { 12 };
                eg[c as usize] += if open { 10 } else { 5 };
            }
        }
        for s in Squares(own_pawns) {
            if front_span(c, s) & their_pawns == 0 {
                let rr = if c == WHITE { rank_of(s) } else { 7 - rank_of(s) } as usize;
                mg[c as usize] += PASSED_MG[rr];
                eg[c as usize] += PASSED_EG[rr];
            }
            // Pedone doppiato.
            if file_mask(file_of(s)) & own_pawns & !bit(s) != 0 {
                mg[c as usize] -= 5;
                eg[c as usize] -= 10;
            }
        }
    }
    let ph = phase(p);
    let mut score = ((mg[0] - mg[1]) * ph + (eg[0] - eg[1]) * (24 - ph)) / 24;
    score += mop_up(p, eg[0] - eg[1]);
    score
}

/// Nei finali senza pedoni con vantaggio netto: re perdente verso il bordo, re vincente vicino.
fn mop_up(p: &Position, eg_diff: i32) -> i32 {
    if p.bb(WHITE, PAWN) | p.bb(BLACK, PAWN) != 0 || eg_diff.abs() < 400 {
        return 0;
    }
    let (win, lose) = if eg_diff > 0 { (WHITE, BLACK) } else { (BLACK, WHITE) };
    let (wk, lk) = (p.king(win), p.king(lose));
    let center = |s: Square| {
        let (f, r) = (file_of(s) as i32, rank_of(s) as i32);
        (3 - f).max(f - 4) + (3 - r).max(r - 4)
    };
    let dist = (file_of(wk) as i32 - file_of(lk) as i32).abs() + (rank_of(wk) as i32 - rank_of(lk) as i32).abs();
    let bonus = 10 * center(lk) + 4 * (14 - dist);
    if win == WHITE {
        bonus
    } else {
        -bonus
    }
}

/// Valutazione dal punto di vista di chi muove (più un piccolo bonus per il tratto).
pub fn evaluate(p: &Position) -> i32 {
    let s = evaluate_white(p);
    (if p.side == WHITE { s } else { -s }) + 10
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mirror(fen: &str) -> Position {
        // Specchia verticalmente e scambia i colori.
        let p = Position::from_fen(fen).unwrap();
        let mut rows: Vec<String> = Vec::new();
        for r in 0..8 {
            let mut row = String::new();
            let mut e = 0;
            for f in 0..8 {
                let pc = p.board[sq(f, r) as usize];
                if pc == NONE {
                    e += 1;
                } else {
                    if e > 0 {
                        row.push((b'0' + e) as char);
                        e = 0;
                    }
                    let ch = piece_char(pc) as char;
                    row.push(if ch.is_ascii_uppercase() { ch.to_ascii_lowercase() } else { ch.to_ascii_uppercase() });
                }
            }
            if e > 0 {
                row.push((b'0' + e) as char);
            }
            rows.push(row);
        }
        let side = if p.side == WHITE { "b" } else { "w" };
        Position::from_fen(&format!("{} {side} - - 0 1", rows.join("/"))).unwrap()
    }

    #[test]
    fn start_is_balanced() {
        assert_eq!(evaluate_white(&Position::start()), 0);
        assert_eq!(phase(&Position::start()), 24);
    }

    #[test]
    fn symmetric() {
        for f in [
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w - - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "6k1/8/8/8/8/8/8/KQ6 w - - 0 1",
        ] {
            let p = Position::from_fen(f).unwrap();
            assert_eq!(evaluate(&p), evaluate(&mirror(f)), "{f}");
        }
    }

    #[test]
    fn material_counts() {
        let up_queen = Position::from_fen("rnb1kbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").unwrap();
        assert!(evaluate(&up_queen) > 800);
        let passed = Position::from_fen("4k3/P7/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        let blocked = Position::from_fen("4k3/p7/P7/8/8/8/8/4K3 w - - 0 1").unwrap();
        assert!(evaluate(&passed) > evaluate(&blocked));
    }
}
