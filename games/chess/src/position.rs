//! Posizione: bitboard per pezzo, scacchiera a caselle, diritti, chiave di Zobrist.
//! `make`/`unmake` incrementali; mosse legali = pseudo-legali che non lasciano il re in scacco.

use crate::bitboard::{self as bb, bit, Bb, Squares};
use crate::text::Text;
use crate::types::*;
use crate::zobrist::KEYS;
use core::fmt::Write;

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// Diritti d'arrocco.
pub const WK: u8 = 1;
pub const WQ: u8 = 2;
pub const BK: u8 = 4;
pub const BQ: u8 = 8;

/// Diritti che restano quando un pezzo parte da (o arriva su) una casa.
const fn castle_mask() -> [u8; 64] {
    let mut m = [15u8; 64];
    m[0] = 15 & !WQ;
    m[7] = 15 & !WK;
    m[4] = 15 & !(WK | WQ);
    m[56] = 15 & !BQ;
    m[63] = 15 & !BK;
    m[60] = 15 & !(BK | BQ);
    m
}
const CASTLE_MASK: [u8; 64] = castle_mask();

/// Stato da ripristinare in `unmake`.
#[derive(Clone, Copy, Debug)]
pub struct Undo {
    pub captured: Piece,
    pub castling: u8,
    pub ep: Square,
    pub halfmove: u16,
    pub hash: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FenError {
    Board,
    Side,
    Castling,
    EnPassant,
    Counters,
    Kings,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Position {
    pub pieces: [[Bb; 6]; 2],
    pub occ: [Bb; 2],
    pub board: [Piece; 64],
    pub side: Color,
    pub castling: u8,
    /// Casa di presa en passant, `NO_SQ` se non c'è (o se nessun pedone può prendere).
    pub ep: Square,
    pub halfmove: u16,
    pub fullmove: u16,
    pub hash: u64,
}

impl Default for Position {
    fn default() -> Self {
        Self::start()
    }
}

impl Position {
    pub fn empty() -> Position {
        Position {
            pieces: [[0; 6]; 2],
            occ: [0; 2],
            board: [NONE; 64],
            side: WHITE,
            castling: 0,
            ep: NO_SQ,
            halfmove: 0,
            fullmove: 1,
            hash: 0,
        }
    }

    pub fn start() -> Position {
        Position::from_fen(START_FEN).expect("FEN iniziale")
    }

    #[inline]
    pub fn all(&self) -> Bb {
        self.occ[0] | self.occ[1]
    }
    #[inline]
    pub fn bb(&self, c: Color, k: Kind) -> Bb {
        self.pieces[c as usize][k as usize]
    }
    #[inline]
    pub fn king(&self, c: Color) -> Square {
        self.bb(c, KING).trailing_zeros() as Square
    }

    fn put(&mut self, p: Piece, s: Square) {
        let (c, k) = (color_of(p) as usize, kind_of(p) as usize);
        self.pieces[c][k] |= bit(s);
        self.occ[c] |= bit(s);
        self.board[s as usize] = p;
        self.hash ^= KEYS.piece[p as usize][s as usize];
    }

    fn remove(&mut self, s: Square) -> Piece {
        let p = self.board[s as usize];
        let (c, k) = (color_of(p) as usize, kind_of(p) as usize);
        self.pieces[c][k] &= !bit(s);
        self.occ[c] &= !bit(s);
        self.board[s as usize] = NONE;
        self.hash ^= KEYS.piece[p as usize][s as usize];
        p
    }

    fn set_ep(&mut self, s: Square) {
        if self.ep != NO_SQ {
            self.hash ^= KEYS.ep[file_of(self.ep) as usize];
        }
        self.ep = s;
        if s != NO_SQ {
            self.hash ^= KEYS.ep[file_of(s) as usize];
        }
    }

    fn set_castling(&mut self, c: u8) {
        self.hash ^= KEYS.castle[self.castling as usize] ^ KEYS.castle[c as usize];
        self.castling = c;
    }

    /// Ricalcola la chiave da zero (per i test di coerenza).
    pub fn compute_hash(&self) -> u64 {
        let mut h = 0;
        for s in 0..64 {
            let p = self.board[s];
            if p != NONE {
                h ^= KEYS.piece[p as usize][s];
            }
        }
        if self.side == BLACK {
            h ^= KEYS.side;
        }
        h ^= KEYS.castle[self.castling as usize];
        if self.ep != NO_SQ {
            h ^= KEYS.ep[file_of(self.ep) as usize];
        }
        h
    }

    /// La presa en passant conta (per FEN, chiave e ripetizioni) solo se un pedone può davvero prenderla.
    fn ep_useful(&self, s: Square) -> bool {
        bb::PAWN[(self.side ^ 1) as usize][s as usize] & self.bb(self.side, PAWN) != 0
    }

    // ---------- FEN ----------

    pub fn from_fen(fen: &str) -> Result<Position, FenError> {
        let mut p = Position::empty();
        let mut it = fen.split_ascii_whitespace();
        let rows = it.next().ok_or(FenError::Board)?;
        let (mut f, mut r) = (0i32, 7i32);
        for c in rows.bytes() {
            match c {
                b'/' => {
                    if f != 8 {
                        return Err(FenError::Board);
                    }
                    f = 0;
                    r -= 1;
                    if r < 0 {
                        return Err(FenError::Board);
                    }
                }
                b'1'..=b'8' => f += (c - b'0') as i32,
                _ => {
                    let pc = piece_from_char(c).ok_or(FenError::Board)?;
                    if f > 7 {
                        return Err(FenError::Board);
                    }
                    p.put(pc, sq(f as u8, r as u8));
                    f += 1;
                }
            }
            if f > 8 {
                return Err(FenError::Board);
            }
        }
        if r != 0 || f != 8 {
            return Err(FenError::Board);
        }
        p.side = match it.next() {
            Some("w") | None => WHITE,
            Some("b") => BLACK,
            _ => return Err(FenError::Side),
        };
        let mut cr = 0;
        match it.next() {
            Some("-") | None => {}
            Some(s) => {
                for c in s.bytes() {
                    cr |= match c {
                        b'K' => WK,
                        b'Q' => WQ,
                        b'k' => BK,
                        b'q' => BQ,
                        _ => return Err(FenError::Castling),
                    };
                }
            }
        }
        // Si tengono solo i diritti coerenti con re e torri sulle case d'origine.
        let has = |p: &Position, s: Square, pc: Piece| p.board[s as usize] == pc;
        let wk = has(&p, 4, piece(WHITE, KING));
        let bk = has(&p, 60, piece(BLACK, KING));
        if !(wk && has(&p, 7, piece(WHITE, ROOK))) {
            cr &= !WK;
        }
        if !(wk && has(&p, 0, piece(WHITE, ROOK))) {
            cr &= !WQ;
        }
        if !(bk && has(&p, 63, piece(BLACK, ROOK))) {
            cr &= !BK;
        }
        if !(bk && has(&p, 56, piece(BLACK, ROOK))) {
            cr &= !BQ;
        }
        p.castling = cr;
        if let Some(s) = it.next() {
            if s != "-" {
                let e = parse_square(s.as_bytes()).ok_or(FenError::EnPassant)?;
                let ok_rank = if p.side == WHITE { 5 } else { 2 };
                if rank_of(e) != ok_rank {
                    return Err(FenError::EnPassant);
                }
                if p.ep_useful(e) {
                    p.ep = e;
                }
            }
        }
        if let Some(s) = it.next() {
            p.halfmove = s.parse().map_err(|_| FenError::Counters)?;
        }
        if let Some(s) = it.next() {
            p.fullmove = s.parse::<u16>().map_err(|_| FenError::Counters)?.max(1);
        }
        if p.bb(WHITE, KING).count_ones() != 1 || p.bb(BLACK, KING).count_ones() != 1 {
            return Err(FenError::Kings);
        }
        // Il giocatore che non ha il tratto non può essere sotto scacco.
        if p.attacked(p.king(p.side ^ 1), p.side) {
            return Err(FenError::Kings);
        }
        if (p.bb(WHITE, PAWN) | p.bb(BLACK, PAWN)) & (bb::RANK_1 | bb::RANK_8) != 0 {
            return Err(FenError::Board);
        }
        p.hash = p.compute_hash();
        Ok(p)
    }

    pub fn fen(&self) -> Text<96> {
        let mut t = Text::new();
        for r in (0..8).rev() {
            let mut empty = 0;
            for f in 0..8 {
                let p = self.board[sq(f, r) as usize];
                if p == NONE {
                    empty += 1;
                } else {
                    if empty > 0 {
                        t.push(b'0' + empty);
                        empty = 0;
                    }
                    t.push(piece_char(p));
                }
            }
            if empty > 0 {
                t.push(b'0' + empty);
            }
            if r > 0 {
                t.push(b'/');
            }
        }
        t.push_str(if self.side == WHITE { " w " } else { " b " });
        if self.castling == 0 {
            t.push(b'-');
        }
        for (m, c) in [(WK, b'K'), (WQ, b'Q'), (BK, b'k'), (BQ, b'q')] {
            if self.castling & m != 0 {
                t.push(c);
            }
        }
        t.push(b' ');
        if self.ep == NO_SQ {
            t.push(b'-');
        } else {
            t.push_bytes(&square_name(self.ep));
        }
        let _ = write!(t, " {} {}", self.halfmove, self.fullmove);
        t
    }

    // ---------- attacchi ----------

    /// La casa `s` è attaccata dal colore `by`?
    pub fn attacked(&self, s: Square, by: Color) -> bool {
        self.attackers(s, by, self.all()) != 0
    }

    /// Pezzi di `by` che attaccano `s` con occupazione `occ`.
    pub fn attackers(&self, s: Square, by: Color, occ: Bb) -> Bb {
        let su = s as usize;
        (bb::PAWN[(by ^ 1) as usize][su] & self.bb(by, PAWN))
            | (bb::KNIGHT[su] & self.bb(by, KNIGHT))
            | (bb::KING[su] & self.bb(by, KING))
            | (bb::bishop(s, occ) & (self.bb(by, BISHOP) | self.bb(by, QUEEN)))
            | (bb::rook(s, occ) & (self.bb(by, ROOK) | self.bb(by, QUEEN)))
    }

    pub fn in_check(&self) -> bool {
        self.attacked(self.king(self.side), self.side ^ 1)
    }

    /// Pezzi che danno scacco al giocatore di turno.
    pub fn checkers(&self) -> Bb {
        self.attackers(self.king(self.side), self.side ^ 1, self.all())
    }

    // ---------- fare e disfare ----------

    pub fn make(&mut self, m: Move) -> Undo {
        let undo = Undo { captured: NONE, castling: self.castling, ep: self.ep, halfmove: self.halfmove, hash: self.hash };
        let (from, to, fl) = (m.from(), m.to(), m.flags());
        let us = self.side;
        let mover = self.board[from as usize];
        let mut captured = NONE;
        self.set_ep(NO_SQ);
        self.halfmove += 1;
        if fl == EN_PASSANT {
            let cap = if us == WHITE { to - 8 } else { to + 8 };
            captured = self.remove(cap);
        } else if m.is_capture() {
            captured = self.remove(to);
        }
        self.remove(from);
        let placed = match m.promo() {
            Some(k) => piece(us, k),
            None => mover,
        };
        self.put(placed, to);
        if fl == CASTLE_K || fl == CASTLE_Q {
            let (rf, rt) = if fl == CASTLE_K { (to + 1, to - 1) } else { (to - 2, to + 1) };
            let r = self.remove(rf);
            self.put(r, rt);
        }
        if kind_of(mover) == PAWN || captured != NONE {
            self.halfmove = 0;
        }
        self.set_castling(self.castling & CASTLE_MASK[from as usize] & CASTLE_MASK[to as usize]);
        self.side ^= 1;
        self.hash ^= KEYS.side;
        if fl == DOUBLE_PUSH {
            let e = if us == WHITE { from + 8 } else { from - 8 };
            if self.ep_useful(e) {
                self.set_ep(e);
            }
        }
        if us == BLACK {
            self.fullmove += 1;
        }
        Undo { captured, ..undo }
    }

    pub fn unmake(&mut self, m: Move, u: &Undo) {
        self.side ^= 1;
        let us = self.side;
        let (from, to, fl) = (m.from(), m.to(), m.flags());
        if fl == CASTLE_K || fl == CASTLE_Q {
            let (rf, rt) = if fl == CASTLE_K { (to + 1, to - 1) } else { (to - 2, to + 1) };
            let r = self.remove(rt);
            self.put(r, rf);
        }
        let p = self.remove(to);
        self.put(if m.is_promo() { piece(us, PAWN) } else { p }, from);
        if u.captured != NONE {
            let cs = if fl == EN_PASSANT {
                if us == WHITE {
                    to - 8
                } else {
                    to + 8
                }
            } else {
                to
            };
            self.put(u.captured, cs);
        }
        if us == BLACK {
            self.fullmove -= 1;
        }
        self.castling = u.castling;
        self.ep = u.ep;
        self.halfmove = u.halfmove;
        self.hash = u.hash;
    }

    /// Mossa nulla (per la potatura nella ricerca): passa il tratto.
    pub fn make_null(&mut self) -> Undo {
        let u = Undo { captured: NONE, castling: self.castling, ep: self.ep, halfmove: self.halfmove, hash: self.hash };
        self.set_ep(NO_SQ);
        self.side ^= 1;
        self.hash ^= KEYS.side;
        self.halfmove += 1;
        u
    }

    pub fn unmake_null(&mut self, u: &Undo) {
        self.side ^= 1;
        self.ep = u.ep;
        self.halfmove = u.halfmove;
        self.hash = u.hash;
    }

    // ---------- generazione ----------

    /// Mosse pseudo-legali. Con `captures_only` solo prese e promozioni (per la quiescenza).
    pub fn pseudo_moves(&self, out: &mut MoveList, captures_only: bool) {
        let us = self.side;
        let them = us ^ 1;
        let own = self.occ[us as usize];
        let enemy = self.occ[them as usize];
        let occ = own | enemy;
        let targets = if captures_only { enemy } else { !own };

        // Pedoni.
        let pawns = self.bb(us, PAWN);
        let (up, last, start): (i8, Bb, Bb) = if us == WHITE { (8, bb::RANK_8, bb::RANK_2) } else { (-8, bb::RANK_1, bb::RANK_7) };
        for from in Squares(pawns) {
            let one = (from as i8 + up) as u8;
            if bit(one) & occ == 0 {
                if bit(one) & last != 0 {
                    push_promos(out, from, one, 0);
                } else if !captures_only {
                    out.push(Move::new(from, one, QUIET));
                    if bit(from) & start != 0 {
                        let two = (one as i8 + up) as u8;
                        if bit(two) & occ == 0 {
                            out.push(Move::new(from, two, DOUBLE_PUSH));
                        }
                    }
                }
            }
            for to in Squares(bb::PAWN[us as usize][from as usize] & enemy) {
                if bit(to) & last != 0 {
                    push_promos(out, from, to, CAPTURE);
                } else {
                    out.push(Move::new(from, to, CAPTURE));
                }
            }
            if self.ep != NO_SQ && bb::PAWN[us as usize][from as usize] & bit(self.ep) != 0 {
                out.push(Move::new(from, self.ep, EN_PASSANT));
            }
        }

        // Pezzi.
        for k in [KNIGHT, BISHOP, ROOK, QUEEN, KING] {
            for from in Squares(self.bb(us, k)) {
                let att = match k {
                    KNIGHT => bb::KNIGHT[from as usize],
                    BISHOP => bb::bishop(from, occ),
                    ROOK => bb::rook(from, occ),
                    QUEEN => bb::bishop(from, occ) | bb::rook(from, occ),
                    _ => bb::KING[from as usize],
                };
                for to in Squares(att & targets) {
                    out.push(Move::new(from, to, if bit(to) & enemy != 0 { CAPTURE } else { QUIET }));
                }
            }
        }

        // Arrocco: case libere, re non sotto scacco, case di passaggio non attaccate.
        if !captures_only {
            let (ks, qs, base) = if us == WHITE { (WK, WQ, 0u8) } else { (BK, BQ, 56u8) };
            let king = base + 4;
            if self.castling & (ks | qs) != 0 && !self.attacked(king, them) {
                if self.castling & ks != 0
                    && occ & (bit(base + 5) | bit(base + 6)) == 0
                    && !self.attacked(base + 5, them)
                    && !self.attacked(base + 6, them)
                {
                    out.push(Move::new(king, base + 6, CASTLE_K));
                }
                if self.castling & qs != 0
                    && occ & (bit(base + 1) | bit(base + 2) | bit(base + 3)) == 0
                    && !self.attacked(base + 3, them)
                    && !self.attacked(base + 2, them)
                {
                    out.push(Move::new(king, base + 2, CASTLE_Q));
                }
            }
        }
    }

    /// La mossa pseudo-legale lascia il proprio re al sicuro?
    pub fn is_legal(&mut self, m: Move) -> bool {
        let us = self.side;
        let u = self.make(m);
        let ok = !self.attacked(self.king(us), us ^ 1);
        self.unmake(m, &u);
        ok
    }

    pub fn legal_moves(&self) -> MoveList {
        let mut pseudo = MoveList::new();
        self.pseudo_moves(&mut pseudo, false);
        let mut out = MoveList::new();
        let mut p = self.clone();
        for m in pseudo.iter() {
            if p.is_legal(m) {
                out.push(m);
            }
        }
        out
    }

    pub fn has_legal_move(&self) -> bool {
        let mut pseudo = MoveList::new();
        self.pseudo_moves(&mut pseudo, false);
        let mut p = self.clone();
        let found = pseudo.iter().any(|m| p.is_legal(m));
        found
    }

    /// Mossa legale da casa a casa (con promozione scelta, se serve).
    pub fn find_move(&self, from: Square, to: Square, promo: Option<Kind>) -> Option<Move> {
        self.legal_moves().iter().find(|m| m.from() == from && m.to() == to && m.promo() == promo)
    }

    /// Mossa legale da notazione UCI ("e2e4", "e7e8q").
    pub fn parse_uci(&self, s: &str) -> Option<Move> {
        let b = s.as_bytes();
        if b.len() < 4 {
            return None;
        }
        let promo = match b.get(4) {
            None => None,
            Some(c) => Some(match c.to_ascii_lowercase() {
                b'n' => KNIGHT,
                b'b' => BISHOP,
                b'r' => ROOK,
                b'q' => QUEEN,
                _ => return None,
            }),
        };
        self.find_move(parse_square(&b[0..2])?, parse_square(&b[2..4])?, promo)
    }

    /// Materiale insufficiente per dare matto: K-K, K+minore-K, K+A-K+A con alfieri sullo stesso colore.
    pub fn insufficient_material(&self) -> bool {
        let heavy = |c: Color| self.bb(c, PAWN) | self.bb(c, ROOK) | self.bb(c, QUEEN);
        if heavy(WHITE) | heavy(BLACK) != 0 {
            return false;
        }
        let knights = self.bb(WHITE, KNIGHT) | self.bb(BLACK, KNIGHT);
        let bishops = self.bb(WHITE, BISHOP) | self.bb(BLACK, BISHOP);
        let minors = (knights | bishops).count_ones();
        if minors <= 1 {
            return true;
        }
        // Solo alfieri, tutti sullo stesso colore di casa.
        const LIGHT: Bb = 0x55AA_55AA_55AA_55AA;
        knights == 0 && (bishops & LIGHT == 0 || bishops & !LIGHT == 0)
    }
}

fn push_promos(out: &mut MoveList, from: Square, to: Square, cap: u16) {
    // Prima la donna: migliora l'ordinamento nella ricerca.
    for k in [QUEEN, KNIGHT, ROOK, BISHOP] {
        out.push(Move::new(from, to, PROMO | cap | (k as u16 - 1)));
    }
}

/// Conta le foglie a profondità `depth` (verifica del generatore).
pub fn perft(p: &mut Position, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let mut ml = MoveList::new();
    p.pseudo_moves(&mut ml, false);
    let us = p.side;
    let mut n = 0;
    for m in ml.iter() {
        let u = p.make(m);
        if !p.attacked(p.king(us), us ^ 1) {
            n += if depth == 1 { 1 } else { perft(p, depth - 1) };
        }
        p.unmake(m, &u);
    }
    n
}
