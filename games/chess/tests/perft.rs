//! Perft su posizioni note (valori da chessprogramming.org, "Perft Results").

use chess::{perft, Position};

fn run(fen: &str, expected: &[u64]) {
    let mut p = Position::from_fen(fen).expect(fen);
    for (d, &n) in expected.iter().enumerate() {
        assert_eq!(perft(&mut p, d as u32 + 1), n, "{fen} profondità {}", d + 1);
    }
    assert_eq!(p, Position::from_fen(fen).unwrap(), "make/unmake non simmetrici");
}

#[test]
fn startpos_depth_5() {
    run(chess::START_FEN, &[20, 400, 8_902, 197_281, 4_865_609]);
}

#[test]
fn kiwipete() {
    run("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1", &[48, 2_039, 97_862, 4_085_603]);
}

#[test]
fn position_3_endgame() {
    run("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", &[14, 191, 2_812, 43_238, 674_624]);
}

#[test]
fn position_4_promotions() {
    run("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1", &[6, 264, 9_467, 422_333]);
}

#[test]
fn position_4_mirrored() {
    run("r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1", &[6, 264, 9_467, 422_333]);
}

#[test]
fn position_5() {
    run("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8", &[44, 1_486, 62_379, 2_103_487]);
}

#[test]
fn position_6() {
    run("r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10", &[46, 2_079, 89_890, 3_894_594]);
}

/// Perft a una sola profondità (per le posizioni di cui si conosce solo il totale finale).
fn at(fen: &str, depth: u32, expected: u64) {
    let mut p = Position::from_fen(fen).expect(fen);
    assert_eq!(perft(&mut p, depth), expected, "{fen} profondità {depth}");
}

#[test]
fn edge_cases() {
    // Suite di casi limite di Martin Sedlak: en passant illegali, arrocchi che danno scacco,
    // promozioni, scacchi doppi e scoperti, stallo.
    at("3k4/3p4/8/K1P4r/8/8/8/8 b - - 0 1", 6, 1_134_888);
    at("8/8/4k3/8/2p5/8/B2P2K1/8 w - - 0 1", 6, 1_015_133);
    at("8/8/1k6/2b5/2pP4/8/5K2/8 b - d3 0 1", 6, 1_440_467);
    at("5k2/8/8/8/8/8/8/4K2R w K - 0 1", 6, 661_072);
    at("3k4/8/8/8/8/8/8/R3K3 w Q - 0 1", 6, 803_711);
    at("r3k2r/1b4bq/8/8/8/8/7B/R3K2R w KQkq - 0 1", 4, 1_274_206);
    at("r3k2r/8/3Q4/8/8/5q2/8/R3K2R b KQkq - 0 1", 4, 1_720_476);
    at("2K2r2/4P3/8/8/8/8/8/3k4 w - - 0 1", 6, 3_821_001);
    at("8/8/1P2K3/8/2n5/1q6/8/5k2 b - - 0 1", 5, 1_004_658);
    at("4k3/1P6/8/8/8/8/K7/8 w - - 0 1", 6, 217_342);
    at("8/P1k5/K7/8/8/8/8/8 w - - 0 1", 6, 92_683);
    at("K1k5/8/P7/8/8/8/8/8 w - - 0 1", 6, 2_217);
    at("8/k1P5/8/1K6/8/8/8/8 w - - 0 1", 7, 567_584);
    at("8/8/2k5/5q2/5n2/8/5K2/8 b - - 0 1", 4, 23_527);
}

#[test]
fn hash_is_incremental() {
    use chess::MoveList;
    let mut p = Position::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1").unwrap();
    fn walk(p: &mut Position, d: u32) {
        assert_eq!(p.hash, p.compute_hash(), "{}", p.fen());
        if d == 0 {
            return;
        }
        let mut ml = MoveList::new();
        p.pseudo_moves(&mut ml, false);
        for m in ml.iter() {
            if p.is_legal(m) {
                let u = p.make(m);
                walk(p, d - 1);
                p.unmake(m, &u);
            }
        }
    }
    walk(&mut p, 3);
}

#[test]
fn fen_roundtrip() {
    for f in [
        chess::START_FEN,
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
        "rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3",
    ] {
        assert_eq!(Position::from_fen(f).unwrap().fen(), f);
    }
    // En passant inutile: viene scartato.
    let p = Position::from_fen("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1").unwrap();
    assert_eq!(p.fen(), "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1");
    for bad in ["", "8/8/8/8/8/8/8/8 w - - 0 1", "rnbqkbnr/pppppppp/9/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1", "k7/8/8/8/8/8/8/K6P w - - 0 1", "k7/8/8/8/8/8/8/R6K w - - 0 1"] {
        assert!(Position::from_fen(bad).is_err(), "{bad}");
    }
}
