//! Partita: storia delle mosse con annulla/ripeti, SAN di ogni mossa, fine partita
//! (matto, stallo, tripla ripetizione, 50 mosse, materiale insufficiente, abbandono, tempo, accordo).

use crate::position::Position;
use crate::san;
use crate::text::Text;
use crate::types::*;

/// Semimosse massime in una partita (oltre, `play` rifiuta: la regola delle 75 mosse chiude prima quasi sempre).
pub const MAX_PLIES: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    Checkmate,
    Stalemate,
    Repetition,
    FiftyMoves,
    Insufficient,
    Resignation,
    Timeout,
    /// Tempo scaduto, ma l'avversario non ha materiale per dare matto: patta.
    TimeoutInsufficient,
    Agreement,
    /// Risultato letto da un PGN senza motivo deducibile dalla posizione.
    Adjudicated,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Outcome {
    /// `None` = patta.
    pub winner: Option<Color>,
    pub reason: Reason,
}

impl Outcome {
    /// Risultato PGN: "1-0", "0-1", "1/2-1/2".
    pub fn pgn(self) -> &'static str {
        match self.winner {
            Some(WHITE) => "1-0",
            Some(_) => "0-1",
            None => "1/2-1/2",
        }
    }
}

#[derive(Clone)]
pub struct Game {
    /// Posizione iniziale (diversa dalla standard se caricata da FEN).
    pub start: Position,
    /// Posizione corrente.
    pub pos: Position,
    moves: [Move; MAX_PLIES],
    sans: [Text<8>; MAX_PLIES],
    hashes: [u64; MAX_PLIES + 1],
    /// Semimosse giocate (posizione corrente).
    len: usize,
    /// Semimosse disponibili per "ripeti" (`top >= len`).
    top: usize,
    /// Fine imposta dall'esterno (abbandono, tempo, accordo, PGN).
    forced: Option<Outcome>,
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Game {
    pub fn new() -> Game {
        Game::from_position(Position::start())
    }

    pub fn from_position(p: Position) -> Game {
        let mut hashes = [0; MAX_PLIES + 1];
        hashes[0] = p.hash;
        Game {
            start: p.clone(),
            pos: p,
            moves: [Move::NULL; MAX_PLIES],
            sans: [Text::new(); MAX_PLIES],
            hashes,
            len: 0,
            top: 0,
            forced: None,
        }
    }

    pub fn from_fen(fen: &str) -> Result<Game, crate::position::FenError> {
        Ok(Game::from_position(Position::from_fen(fen)?))
    }

    pub fn ply(&self) -> usize {
        self.len
    }
    pub fn moves(&self) -> &[Move] {
        &self.moves[..self.len]
    }
    pub fn san(&self, i: usize) -> &str {
        self.sans[i].as_str()
    }
    pub fn last_move(&self) -> Option<Move> {
        self.len.checked_sub(1).map(|i| self.moves[i])
    }
    pub fn can_undo(&self) -> bool {
        self.len > 0
    }
    pub fn can_redo(&self) -> bool {
        self.top > self.len && self.forced.is_none()
    }
    /// Numero della mossa (1, 2, ...) della semimossa `i`, e se è del nero.
    pub fn move_number(&self, i: usize) -> (u32, bool) {
        let black_first = self.start.side == BLACK;
        let k = i + black_first as usize;
        (self.start.fullmove as u32 + (k / 2) as u32, k % 2 == 1)
    }

    pub fn legal_moves(&self) -> MoveList {
        if self.outcome().is_some() {
            MoveList::new()
        } else {
            self.pos.legal_moves()
        }
    }

    /// Gioca una mossa legale. Cancella il "ripeti" se diverge dalla storia.
    pub fn play(&mut self, m: Move) -> bool {
        if self.len >= MAX_PLIES || self.outcome().is_some() || !self.pos.legal_moves().contains(m) {
            return false;
        }
        if !(self.top > self.len && self.moves[self.len] == m) {
            self.top = self.len + 1;
        }
        self.sans[self.len] = san::to_san(&self.pos, m);
        self.moves[self.len] = m;
        self.pos.make(m);
        self.len += 1;
        self.hashes[self.len] = self.pos.hash;
        true
    }

    pub fn play_san(&mut self, s: &str) -> bool {
        match san::parse_san(&self.pos, s) {
            Some(m) => self.play(m),
            None => false,
        }
    }

    /// Torna indietro di una semimossa. Se la partita era chiusa da abbandono, tempo o accordo,
    /// il primo "annulla" toglie solo quella chiusura.
    pub fn undo(&mut self) -> bool {
        if self.forced.take().is_some() {
            return true;
        }
        if self.len == 0 {
            return false;
        }
        self.len -= 1;
        self.rebuild();
        true
    }

    pub fn redo(&mut self) -> bool {
        if !self.can_redo() {
            return false;
        }
        let m = self.moves[self.len];
        let top = self.top;
        let ok = self.play(m);
        self.top = top;
        ok
    }

    /// Ricostruisce la posizione rigiocando dalla posizione iniziale.
    fn rebuild(&mut self) {
        self.pos = self.start.clone();
        for i in 0..self.len {
            self.pos.make(self.moves[i]);
        }
    }

    /// Termina la partita dall'esterno (abbandono, tempo, accordo).
    pub fn end(&mut self, o: Outcome) {
        if self.outcome().is_none() {
            self.forced = Some(o);
        }
    }

    pub fn resign(&mut self, loser: Color) {
        self.end(Outcome { winner: Some(loser ^ 1), reason: Reason::Resignation });
    }

    /// Bandierina caduta per `loser`: perde, salvo che l'avversario non possa dare matto.
    pub fn timeout(&mut self, loser: Color) {
        let o = if self.cannot_mate(loser ^ 1) {
            Outcome { winner: None, reason: Reason::TimeoutInsufficient }
        } else {
            Outcome { winner: Some(loser ^ 1), reason: Reason::Timeout }
        };
        self.end(o);
    }

    /// `c` ha solo il re, o re e un pezzo minore: non può dare matto.
    fn cannot_mate(&self, c: Color) -> bool {
        let p = &self.pos;
        let heavy = p.bb(c, PAWN) | p.bb(c, ROOK) | p.bb(c, QUEEN);
        heavy == 0 && (p.bb(c, KNIGHT) | p.bb(c, BISHOP)).count_ones() <= 1
    }

    /// Quante volte la posizione corrente è già comparsa (stesso tratto, arrocchi, en passant).
    pub fn repetitions(&self) -> usize {
        let h = self.hashes[self.len];
        let window = (self.pos.halfmove as usize).min(self.len);
        (0..=window).step_by(2).filter(|&k| self.hashes[self.len - k] == h).count()
    }

    /// Esito della partita, `None` se è in corso.
    pub fn outcome(&self) -> Option<Outcome> {
        if self.forced.is_some() {
            return self.forced;
        }
        let p = &self.pos;
        let draw = |reason| Some(Outcome { winner: None, reason });
        if !p.has_legal_move() {
            return if p.in_check() {
                Some(Outcome { winner: Some(p.side ^ 1), reason: Reason::Checkmate })
            } else {
                draw(Reason::Stalemate)
            };
        }
        if p.insufficient_material() {
            return draw(Reason::Insufficient);
        }
        if self.repetitions() >= 3 {
            return draw(Reason::Repetition);
        }
        if p.halfmove >= 100 {
            return draw(Reason::FiftyMoves);
        }
        None
    }

    /// Posizione prima della semimossa `i` (per l'analisi o la SAN).
    pub fn position_at(&self, i: usize) -> Position {
        let mut p = self.start.clone();
        for m in &self.moves[..i.min(self.len)] {
            p.make(*m);
        }
        p
    }

    /// Hash delle posizioni giocate fino a quella corrente (per il motore: ripetizioni).
    pub fn history(&self) -> &[u64] {
        &self.hashes[..=self.len]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(g: &mut Game, s: &str) {
        for m in s.split_whitespace() {
            assert!(g.play_san(m), "{m} in {}", g.pos.fen());
        }
    }

    #[test]
    fn fools_mate() {
        let mut g = Game::new();
        play(&mut g, "f3 e5 g4 Qh4#");
        assert_eq!(g.outcome(), Some(Outcome { winner: Some(BLACK), reason: Reason::Checkmate }));
        assert_eq!(g.san(3), "Qh4#");
        assert!(!g.play_san("a3"));
        assert!(g.legal_moves().is_empty());
    }

    #[test]
    fn stalemate() {
        let mut g = Game::from_fen("k7/8/1Q6/8/8/8/8/4K3 w - - 0 1").unwrap();
        assert!(g.outcome().is_none());
        play(&mut g, "Qc7");
        assert_eq!(g.outcome().unwrap().reason, Reason::Stalemate);
    }

    #[test]
    fn threefold_repetition() {
        let mut g = Game::new();
        play(&mut g, "Nf3 Nf6 Ng1 Ng8 Nf3 Nf6 Ng1");
        assert!(g.outcome().is_none());
        assert_eq!(g.repetitions(), 2);
        play(&mut g, "Ng8");
        assert_eq!(g.outcome().unwrap().reason, Reason::Repetition);
    }

    #[test]
    fn repetition_needs_same_castling_rights() {
        let mut g = Game::new();
        // Il re si muove: i diritti cambiano, la posizione iniziale col re in e1 non si ripete più uguale.
        play(&mut g, "e4 e5 Ke2 Ke7 Ke1 Ke8 Ke2 Ke7 Ke1 Ke8");
        assert_eq!(g.repetitions(), 2);
        assert!(g.outcome().is_none());
        play(&mut g, "Ke2 Ke7");
        assert_eq!(g.outcome().unwrap().reason, Reason::Repetition);
    }

    #[test]
    fn fifty_moves() {
        let mut g = Game::from_fen("4k3/8/8/8/8/8/8/R3K3 w - - 98 80").unwrap();
        play(&mut g, "Ra2 Kd8");
        assert_eq!(g.outcome().unwrap().reason, Reason::FiftyMoves);
        // Una presa o una mossa di pedone azzera il contatore.
        let mut g = Game::from_fen("4k3/8/8/8/8/8/P7/R3K3 w - - 99 80").unwrap();
        play(&mut g, "a3");
        assert!(g.outcome().is_none());
    }

    #[test]
    fn insufficient_material() {
        for (fen, draw) in [
            ("4k3/8/8/8/8/8/8/4K3 w - - 0 1", true),
            ("4k3/8/8/8/8/8/8/2N1K3 w - - 0 1", true),
            ("4k3/8/8/8/8/8/8/2B1K3 b - - 0 1", true),
            ("2b1k3/8/8/8/8/8/8/2B1K3 w - - 0 1", false), // alfieri su colori diversi
            ("3bk3/8/8/8/8/8/8/2B1K3 w - - 0 1", true),   // stesso colore
            ("4k3/8/8/8/8/8/8/1NN1K3 w - - 0 1", false),
            ("4k3/8/8/8/8/8/3P4/4K3 w - - 0 1", false),
        ] {
            let g = Game::from_fen(fen).unwrap();
            assert_eq!(g.outcome().map(|o| o.reason) == Some(Reason::Insufficient), draw, "{fen}");
        }
        // Presa che lascia re contro re.
        let mut g = Game::from_fen("4k3/8/8/8/8/8/8/3rK3 w - - 0 1").unwrap();
        play(&mut g, "Kxd1");
        assert_eq!(g.outcome().unwrap().reason, Reason::Insufficient);
    }

    #[test]
    fn undo_redo() {
        let mut g = Game::new();
        play(&mut g, "e4 e5 Nf3");
        let fen = g.pos.fen();
        assert!(g.undo() && g.undo());
        assert_eq!(g.ply(), 1);
        assert_eq!(g.pos.side, BLACK);
        assert!(g.redo() && g.redo());
        assert!(!g.redo());
        assert_eq!(g.pos.fen().as_str(), fen.as_str());
        // Una mossa diversa cancella il futuro.
        g.undo();
        play(&mut g, "Nc3");
        assert!(!g.can_redo());
        assert_eq!(g.san(2), "Nc3");
        // Rifare la stessa mossa tiene il futuro.
        g.undo();
        g.undo();
        play(&mut g, "e5");
        assert!(g.can_redo());
        while g.undo() {}
        assert_eq!(g.pos, Position::start());
    }

    #[test]
    fn timeout_and_resign() {
        let mut g = Game::new();
        g.timeout(WHITE);
        assert_eq!(g.outcome(), Some(Outcome { winner: Some(BLACK), reason: Reason::Timeout }));
        assert_eq!(g.outcome().unwrap().pgn(), "0-1");
        let mut g = Game::from_fen("4k3/8/8/8/8/8/PPP5/4K3 b - - 0 1").unwrap();
        g.timeout(WHITE);
        assert_eq!(g.outcome().unwrap().reason, Reason::TimeoutInsufficient);
        let mut g = Game::new();
        g.resign(BLACK);
        assert_eq!(g.outcome().unwrap().pgn(), "1-0");
        assert!(!g.play_san("e4"));
        g.undo();
        assert!(g.outcome().is_none());
    }

    #[test]
    fn move_numbers_from_black() {
        let g = Game::from_fen("4k3/8/8/8/8/8/8/R3K3 b - - 0 12").unwrap();
        assert_eq!(g.move_number(0), (12, true));
        assert_eq!(g.move_number(1), (13, false));
    }
}
