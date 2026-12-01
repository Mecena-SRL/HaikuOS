//! Notazione algebrica standard (SAN): scrittura e lettura.
//! La lettura è tollerante: accetta "0-0", "e8Q", "exd6e.p.", "Nbd2" anche se non serve, suffissi "+#!?".

use crate::position::Position;
use crate::text::Text;
use crate::types::*;

/// SAN della mossa `m` (legale) nella posizione `p`, con "+" o "#".
pub fn to_san(p: &Position, m: Move) -> Text<8> {
    let mut t = Text::new();
    let mover = p.board[m.from() as usize];
    let k = kind_of(mover);
    if m.flags() == CASTLE_K {
        t.push_str("O-O");
    } else if m.flags() == CASTLE_Q {
        t.push_str("O-O-O");
    } else {
        if k == PAWN {
            if m.is_capture() {
                t.push(b'a' + file_of(m.from()));
            }
        } else {
            t.push(b"PNBRQK"[k as usize]);
            // Disambiguazione: prima la colonna, poi la traversa, altrimenti entrambe.
            let (mut same, mut same_file, mut same_rank) = (false, false, false);
            for o in p.legal_moves().iter() {
                if o != m && o.to() == m.to() && p.board[o.from() as usize] == mover {
                    same = true;
                    same_file |= file_of(o.from()) == file_of(m.from());
                    same_rank |= rank_of(o.from()) == rank_of(m.from());
                }
            }
            if same {
                if !same_file {
                    t.push(b'a' + file_of(m.from()));
                } else if !same_rank {
                    t.push(b'1' + rank_of(m.from()));
                } else {
                    t.push_bytes(&square_name(m.from()));
                }
            }
        }
        if m.is_capture() {
            t.push(b'x');
        }
        t.push_bytes(&square_name(m.to()));
        if let Some(pk) = m.promo() {
            t.push(b'=');
            t.push(b"PNBRQK"[pk as usize]);
        }
    }
    let mut after = p.clone();
    after.make(m);
    if after.in_check() {
        t.push(if after.has_legal_move() { b'+' } else { b'#' });
    }
    t
}

fn kind_letter(c: u8) -> Option<Kind> {
    Some(match c {
        b'N' => KNIGHT,
        b'B' => BISHOP,
        b'R' => ROOK,
        b'Q' => QUEEN,
        b'K' => KING,
        _ => return None,
    })
}

/// Legge una mossa SAN; `None` se non è legale o è ambigua.
pub fn parse_san(p: &Position, s: &str) -> Option<Move> {
    let mut b: Text<16> = Text::new();
    for &c in s.trim().as_bytes() {
        if !matches!(c, b'+' | b'#' | b'!' | b'?') {
            b.push(c);
        }
    }
    let mut s = b.as_bytes();
    if s.ends_with(b"e.p.") {
        s = &s[..s.len() - 4];
    }
    let legal = p.legal_moves();
    let castle = match s {
        b"O-O" | b"0-0" => Some(CASTLE_K),
        b"O-O-O" | b"0-0-0" => Some(CASTLE_Q),
        _ => None,
    };
    if let Some(f) = castle {
        return legal.iter().find(|m| m.flags() == f);
    }
    if s.len() < 2 {
        return None;
    }
    let (kind, mut rest) = match kind_letter(s[0]) {
        Some(k) => (k, &s[1..]),
        None => (PAWN, s),
    };
    // Promozione in coda: "=Q", "Q", "(Q)", "/Q".
    let mut promo = None;
    if let Some(&last) = rest.last() {
        if let Some(k) = kind_letter(last.to_ascii_uppercase()).filter(|_| kind == PAWN && last != b'b') {
            promo = Some(k);
            rest = &rest[..rest.len() - 1];
            while let Some(&c) = rest.last() {
                if c == b'=' || c == b'(' || c == b'/' {
                    rest = &rest[..rest.len() - 1];
                } else {
                    break;
                }
            }
        } else if last == b')' && rest.len() >= 3 {
            let k = kind_letter(rest[rest.len() - 2].to_ascii_uppercase())?;
            promo = Some(k);
            rest = &rest[..rest.len() - 3];
        }
    }
    if rest.len() < 2 {
        return None;
    }
    let to = parse_square(&rest[rest.len() - 2..])?;
    let mut hint = &rest[..rest.len() - 2];
    if let Some((&b'x', h)) = hint.split_last() {
        hint = h;
    } else if let Some((&b'-', h)) = hint.split_last() {
        hint = h;
    }
    let (mut ff, mut fr) = (None, None);
    for &c in hint {
        match c {
            b'a'..=b'h' => ff = Some(c - b'a'),
            b'1'..=b'8' => fr = Some(c - b'1'),
            _ => return None,
        }
    }
    let mut found = None;
    for m in legal.iter() {
        let pc = p.board[m.from() as usize];
        if kind_of(pc) != kind || m.to() != to || m.promo() != promo || m.is_castle() {
            continue;
        }
        if ff.is_some_and(|f| f != file_of(m.from())) || fr.is_some_and(|r| r != rank_of(m.from())) {
            continue;
        }
        if found.is_some() {
            return None;
        }
        found = Some(m);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn san(fen: &str, uci: &str) -> Text<8> {
        let p = Position::from_fen(fen).unwrap();
        to_san(&p, p.parse_uci(uci).unwrap())
    }

    #[test]
    fn writes_san() {
        let s = crate::START_FEN;
        assert_eq!(san(s, "e2e4"), "e4");
        assert_eq!(san(s, "g1f3"), "Nf3");
        let kiwi = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
        assert_eq!(san(kiwi, "e1g1"), "O-O");
        assert_eq!(san(kiwi, "e1c1"), "O-O-O");
        assert_eq!(san(kiwi, "d5e6"), "dxe6");
        assert_eq!(san(kiwi, "e5f7"), "Nxf7");
        assert_eq!(san(kiwi, "e2a6"), "Bxa6");
        // Due cavalli sulla stessa traversa: colonna.
        assert_eq!(san("4k3/8/8/8/8/8/8/1N2KN2 w - - 0 1", "b1d2"), "Nbd2");
        // Stessa colonna: traversa.
        assert_eq!(san("4k3/8/8/R7/8/8/8/R3K3 w - - 0 1", "a1a3"), "R1a3");
        // Tre donne: casa intera.
        assert_eq!(san("7k/8/8/8/Q1Q5/8/Q7/4K3 w - - 0 1", "a4b3"), "Qa4b3");
        assert_eq!(san("8/P7/8/8/8/8/7k/4K3 w - - 0 1", "a7a8q"), "a8=Q");
        assert_eq!(san("8/P7/8/8/8/8/8/k3K3 w - - 0 1", "a7a8r"), "a8=R+");
        assert_eq!(san("rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2", "d8h4"), "Qh4#");
        assert_eq!(san("rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3", "e5f6"), "exf6");
    }

    #[test]
    fn reads_san() {
        let p = Position::start();
        assert_eq!(parse_san(&p, "e4"), p.parse_uci("e2e4"));
        assert_eq!(parse_san(&p, "Nf3!?"), p.parse_uci("g1f3"));
        assert_eq!(parse_san(&p, "Ng1f3"), p.parse_uci("g1f3"));
        assert_eq!(parse_san(&p, "e5"), None);
        assert_eq!(parse_san(&p, "Nd2"), None);
        let kiwi = Position::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1").unwrap();
        assert_eq!(parse_san(&kiwi, "0-0-0"), kiwi.parse_uci("e1c1"));
        assert_eq!(parse_san(&kiwi, "O-O+"), kiwi.parse_uci("e1g1"));
        let pr = Position::from_fen("1n6/P7/8/8/8/8/8/k3K3 w - - 0 1").unwrap();
        assert_eq!(parse_san(&pr, "a8=N"), pr.parse_uci("a7a8n"));
        assert_eq!(parse_san(&pr, "a8Q"), pr.parse_uci("a7a8q"));
        assert_eq!(parse_san(&pr, "axb8=B"), pr.parse_uci("a7b8b"));
        assert_eq!(parse_san(&pr, "a8"), None);
        let ep = Position::from_fen("rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3").unwrap();
        assert_eq!(parse_san(&ep, "exf6e.p."), ep.parse_uci("e5f6"));
        // Un pedone in b può prendere in "b": non è un alfiere.
        let bx = Position::from_fen("4k3/8/8/8/8/2p5/1P6/4K3 w - - 0 1").unwrap();
        assert_eq!(parse_san(&bx, "bxc3"), bx.parse_uci("b2c3"));
    }

    #[test]
    fn roundtrip_all_moves() {
        let kiwi = Position::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1").unwrap();
        for m in kiwi.legal_moves().iter() {
            assert_eq!(parse_san(&kiwi, to_san(&kiwi, m).as_str()), Some(m));
        }
    }
}
