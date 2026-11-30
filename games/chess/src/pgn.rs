//! PGN: scrittura (formato di esportazione, righe ≤ 80 colonne) e lettura tollerante
//! (commenti `{}` e `;`, varianti `()`, NAG `$n`, numeri di mossa, tag `FEN`). Solo la prima partita.

use crate::game::{Game, Outcome, Reason};
use crate::position::{Position, START_FEN};
use crate::types::*;
use core::fmt::{self, Write};

/// Tag dei sette obbligatori (il risultato viene dalla partita). Stringhe prese in prestito.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tags<'a> {
    pub event: &'a str,
    pub site: &'a str,
    pub date: &'a str,
    pub round: &'a str,
    pub white: &'a str,
    pub black: &'a str,
    /// Risultato letto dal tag `Result` (solo lettura).
    pub result: &'a str,
}

impl Default for Tags<'_> {
    fn default() -> Self {
        Tags { event: "Partita", site: "HaikuOS", date: "????.??.??", round: "-", white: "Bianco", black: "Nero", result: "*" }
    }
}

/// Scrive un valore di tag con le virgolette e le barre protette.
fn tag<W: Write>(w: &mut W, name: &str, value: &str) -> fmt::Result {
    write!(w, "[{name} \"")?;
    for c in value.chars() {
        if c == '"' || c == '\\' {
            w.write_char('\\')?;
        }
        w.write_char(c)?;
    }
    w.write_str("\"]\n")
}

/// Scrive la partita in PGN.
pub fn write_pgn<W: Write>(g: &Game, t: &Tags, w: &mut W) -> fmt::Result {
    let result = g.outcome().map_or("*", Outcome::pgn);
    tag(w, "Event", t.event)?;
    tag(w, "Site", t.site)?;
    tag(w, "Date", t.date)?;
    tag(w, "Round", t.round)?;
    tag(w, "White", t.white)?;
    tag(w, "Black", t.black)?;
    tag(w, "Result", result)?;
    let start = g.start.fen();
    if start.as_str() != START_FEN {
        tag(w, "SetUp", "1")?;
        tag(w, "FEN", start.as_str())?;
    }
    if let Some(o) = g.outcome() {
        let why = match o.reason {
            Reason::Checkmate | Reason::Stalemate | Reason::Repetition | Reason::FiftyMoves | Reason::Insufficient => "normal",
            Reason::Resignation => "normal",
            Reason::Timeout | Reason::TimeoutInsufficient => "time forfeit",
            Reason::Agreement | Reason::Adjudicated => "normal",
        };
        tag(w, "Termination", why)?;
    }
    w.write_char('\n')?;

    let mut col = 0;
    let mut word = |w: &mut W, s: &str, col: &mut usize| -> fmt::Result {
        if *col > 0 && *col + 1 + s.len() > 79 {
            w.write_char('\n')?;
            *col = 0;
        } else if *col > 0 {
            w.write_char(' ')?;
            *col += 1;
        }
        w.write_str(s)?;
        *col += s.len();
        Ok(())
    };
    for i in 0..g.ply() {
        let (n, black) = g.move_number(i);
        if !black || i == 0 {
            let mut num: crate::text::Text<12> = crate::text::Text::new();
            let _ = write!(num, "{n}{}", if black { "..." } else { "." });
            word(w, num.as_str(), &mut col)?;
        }
        word(w, g.san(i), &mut col)?;
    }
    word(w, result, &mut col)?;
    w.write_char('\n')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PgnError {
    /// FEN del tag non valida.
    Fen,
    /// Mossa illegale o non leggibile alla semimossa indicata (0 = prima).
    Move(usize),
    /// Tag o commento non chiuso.
    Syntax,
}

/// Legge la prima partita di un testo PGN.
pub fn parse_pgn(src: &str) -> Result<(Game, Tags<'_>), PgnError> {
    let b = src.as_bytes();
    let mut tags = Tags { event: "", site: "", date: "", round: "", white: "", black: "", result: "*" };
    let mut fen: Option<&str> = None;
    let mut game: Option<Game> = None;
    let mut result: Option<&str> = None;
    let mut i = 0;
    while i < b.len() && result.is_none() {
        let c = b[i];
        match c {
            _ if c.is_ascii_whitespace() => i += 1,
            b'[' if game.is_none() => {
                let end = find(b, i, b']').ok_or(PgnError::Syntax)?;
                let inner = src[i + 1..end].trim();
                let (name, rest) = inner.split_once(char::is_whitespace).unwrap_or((inner, ""));
                let v = rest.trim().trim_start_matches('"').trim_end_matches('"');
                match name {
                    "Event" => tags.event = v,
                    "Site" => tags.site = v,
                    "Date" => tags.date = v,
                    "Round" => tags.round = v,
                    "White" => tags.white = v,
                    "Black" => tags.black = v,
                    "Result" => tags.result = v,
                    "FEN" => fen = Some(v),
                    _ => {}
                }
                i = end + 1;
            }
            b'{' => i = find(b, i, b'}').ok_or(PgnError::Syntax)? + 1,
            b';' => i = find(b, i, b'\n').unwrap_or(b.len()),
            b'%' if i == 0 || b[i - 1] == b'\n' => i = find(b, i, b'\n').unwrap_or(b.len()),
            b'(' => {
                // Variante: si salta, anche annidata e con commenti dentro.
                let mut depth = 0;
                while i < b.len() {
                    match b[i] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        b'{' => i = find(b, i, b'}').ok_or(PgnError::Syntax)?,
                        _ => {}
                    }
                    i += 1;
                }
                if depth != 0 {
                    return Err(PgnError::Syntax);
                }
                i += 1;
            }
            _ => {
                let s = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'{' | b'(' | b';' | b')') {
                    i += 1;
                }
                let tok = &src[s..i];
                if matches!(tok, "1-0" | "0-1" | "1/2-1/2" | "*") {
                    result = Some(tok);
                    continue;
                }
                if tok.starts_with('$') {
                    continue;
                }
                // Numero di mossa, anche attaccato: "12.", "12...", "12.e4".
                let tok = tok.trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches('.');
                if tok.is_empty() {
                    continue;
                }
                let g = match game.as_mut() {
                    Some(g) => g,
                    None => {
                        let p = match fen {
                            Some(f) => Position::from_fen(f).map_err(|_| PgnError::Fen)?,
                            None => Position::start(),
                        };
                        game.insert(Game::from_position(p))
                    }
                };
                if !g.play_san(tok) {
                    return Err(PgnError::Move(g.ply()));
                }
            }
        }
    }
    let mut g = match game {
        Some(g) => g,
        None => Game::from_position(match fen {
            Some(f) => Position::from_fen(f).map_err(|_| PgnError::Fen)?,
            None => Position::start(),
        }),
    };
    // Risultato dichiarato ma non deducibile dalla posizione (abbandono, tempo, accordo).
    let declared = result.unwrap_or(tags.result);
    if g.outcome().is_none() {
        let winner = match declared {
            "1-0" => Some(Some(WHITE)),
            "0-1" => Some(Some(BLACK)),
            "1/2-1/2" => Some(None),
            _ => None,
        };
        if let Some(w) = winner {
            g.end(Outcome { winner: w, reason: Reason::Adjudicated });
        }
    }
    Ok((g, tags))
}

fn find(b: &[u8], from: usize, c: u8) -> Option<usize> {
    b[from..].iter().position(|&x| x == c).map(|k| from + k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pgn(g: &Game, t: &Tags) -> String {
        let mut s = String::new();
        write_pgn(g, t, &mut s).unwrap();
        s
    }

    #[test]
    fn write_and_read_back() {
        let mut g = Game::new();
        for m in "e4 e5 Nf3 Nc6 Bb5 a6 Ba4 Nf6 O-O Be7 Re1 b5 Bb3 d6 c3 O-O h3 Nb8 d4 Nbd7".split(' ') {
            assert!(g.play_san(m));
        }
        let t = Tags { white: "Ivan \"il terribile\"", ..Tags::default() };
        let s = pgn(&g, &t);
        assert!(s.contains("[White \"Ivan \\\"il terribile\\\"\"]"));
        assert!(s.contains("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6"));
        assert!(s.contains("10. d4 Nbd7 *"));
        assert!(s.lines().all(|l| l.len() <= 80));
        let (h, tags) = parse_pgn(&s).unwrap();
        assert_eq!(h.moves(), g.moves());
        assert_eq!(tags.event, "Partita");
    }

    #[test]
    fn reads_comments_variations_and_nags() {
        let src = "[Event \"Test\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"0-1\"]\n\n\
            1. e4 {apertura del re} e5 2. Nf3 $1 (2. f4 exf4 (2... d5) 3. Nf3) 2... Nc6 ; commento\n\
            3.Bc4 Nd4?! 4. Nxe5 Qg5 5. Nxf7 Qxg2 6. Rf1 Qxe4+ 7. Be2 Nf3# 0-1\n";
        let (g, t) = parse_pgn(src).unwrap();
        assert_eq!(t.white, "A");
        assert_eq!(g.ply(), 14);
        assert_eq!(g.outcome().unwrap().reason, Reason::Checkmate);
        assert_eq!(g.outcome().unwrap().winner, Some(BLACK));
    }

    #[test]
    fn fen_tag_and_black_to_move() {
        let mut g = Game::from_fen("4k3/8/8/8/8/8/4P3/4K3 b - - 0 30").unwrap();
        assert!(g.play_san("Kd7") && g.play_san("e4"));
        let s = pgn(&g, &Tags::default());
        assert!(s.contains("[FEN \"4k3/8/8/8/8/8/4P3/4K3 b - - 0 30\"]"));
        assert!(s.contains("30... Kd7 31. e4 *"));
        let (h, _) = parse_pgn(&s).unwrap();
        assert_eq!(h.pos, g.pos);
    }

    #[test]
    fn declared_result_and_errors() {
        let (g, _) = parse_pgn("1. e4 e5 1-0").unwrap();
        assert_eq!(g.outcome(), Some(Outcome { winner: Some(WHITE), reason: Reason::Adjudicated }));
        assert_eq!(parse_pgn("1. e4 e4").err(), Some(PgnError::Move(1)));
        assert_eq!(parse_pgn("[FEN \"x\"] 1. e4").err(), Some(PgnError::Fen));
        assert_eq!(parse_pgn("1. e4 {senza fine").err(), Some(PgnError::Syntax));
        let (g, _) = parse_pgn("").unwrap();
        assert_eq!(g.ply(), 0);
    }

    #[test]
    fn long_game_wraps() {
        let mut g = Game::new();
        for _ in 0..12 {
            for m in ["Nf3", "Nf6", "Ng1", "Ng8"] {
                if g.outcome().is_none() {
                    g.play_san(m);
                }
            }
        }
        let s = pgn(&g, &Tags::default());
        assert!(s.ends_with("1/2-1/2\n"));
        assert!(s.lines().all(|l| l.len() <= 80));
    }
}
