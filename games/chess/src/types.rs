//! Tipi di base: colore, pezzo, casa, mossa, lista di mosse. Nessuna allocazione.

/// Colore: `WHITE` = 0, `BLACK` = 1 (indice diretto delle tabelle).
pub type Color = u8;
pub const WHITE: Color = 0;
pub const BLACK: Color = 1;

/// Tipo di pezzo, indice delle tabelle.
pub type Kind = u8;
pub const PAWN: Kind = 0;
pub const KNIGHT: Kind = 1;
pub const BISHOP: Kind = 2;
pub const ROOK: Kind = 3;
pub const QUEEN: Kind = 4;
pub const KING: Kind = 5;

/// Pezzo nella casella: `colore * 6 + tipo`, `NONE` = casa vuota.
pub type Piece = u8;
pub const NONE: Piece = 12;

#[inline]
pub const fn piece(c: Color, k: Kind) -> Piece {
    c * 6 + k
}
#[inline]
pub const fn color_of(p: Piece) -> Color {
    p / 6
}
#[inline]
pub const fn kind_of(p: Piece) -> Kind {
    p % 6
}

/// Lettera FEN del pezzo (maiuscola = bianco).
pub const fn piece_char(p: Piece) -> u8 {
    let c = b"PNBRQK"[kind_of(p) as usize];
    if color_of(p) == BLACK {
        c + 32
    } else {
        c
    }
}

pub fn piece_from_char(c: u8) -> Option<Piece> {
    let k = match c.to_ascii_uppercase() {
        b'P' => PAWN,
        b'N' => KNIGHT,
        b'B' => BISHOP,
        b'R' => ROOK,
        b'Q' => QUEEN,
        b'K' => KING,
        _ => return None,
    };
    Some(piece(if c.is_ascii_lowercase() { BLACK } else { WHITE }, k))
}

/// Casa 0..64: a1 = 0, h1 = 7, a8 = 56, h8 = 63.
pub type Square = u8;
pub const NO_SQ: Square = 64;

#[inline]
pub const fn file_of(s: Square) -> u8 {
    s & 7
}
#[inline]
pub const fn rank_of(s: Square) -> u8 {
    s >> 3
}
#[inline]
pub const fn sq(file: u8, rank: u8) -> Square {
    rank * 8 + file
}

/// Legge "e4" → 28.
pub fn parse_square(s: &[u8]) -> Option<Square> {
    if s.len() < 2 {
        return None;
    }
    let (f, r) = (s[0].wrapping_sub(b'a'), s[1].wrapping_sub(b'1'));
    (f < 8 && r < 8).then(|| sq(f, r))
}

pub fn square_name(s: Square) -> [u8; 2] {
    [b'a' + file_of(s), b'1' + rank_of(s)]
}

/// Mossa in 16 bit: `from` (6), `to` (6), `flags` (4).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Move(pub u16);

pub const QUIET: u16 = 0;
pub const DOUBLE_PUSH: u16 = 1;
pub const CASTLE_K: u16 = 2;
pub const CASTLE_Q: u16 = 3;
pub const CAPTURE: u16 = 4;
pub const EN_PASSANT: u16 = 5;
/// Promozione: `PROMO | (tipo - 1)`, con cattura anche `| CAPTURE`.
pub const PROMO: u16 = 8;

impl Move {
    pub const NULL: Move = Move(0);

    #[inline]
    pub const fn new(from: Square, to: Square, flags: u16) -> Move {
        Move(from as u16 | (to as u16) << 6 | flags << 12)
    }
    #[inline]
    pub const fn from(self) -> Square {
        (self.0 & 63) as u8
    }
    #[inline]
    pub const fn to(self) -> Square {
        ((self.0 >> 6) & 63) as u8
    }
    #[inline]
    pub const fn flags(self) -> u16 {
        self.0 >> 12
    }
    #[inline]
    pub const fn is_capture(self) -> bool {
        self.flags() & CAPTURE != 0
    }
    #[inline]
    pub const fn is_promo(self) -> bool {
        self.flags() & PROMO != 0
    }
    #[inline]
    pub const fn is_castle(self) -> bool {
        self.flags() == CASTLE_K || self.flags() == CASTLE_Q
    }
    /// Tipo del pezzo promosso (`KNIGHT..=QUEEN`), se è una promozione.
    #[inline]
    pub const fn promo(self) -> Option<Kind> {
        if self.is_promo() {
            Some((self.flags() & 3) as u8 + 1)
        } else {
            None
        }
    }
    pub const fn is_null(self) -> bool {
        self.0 == 0
    }

    /// Notazione UCI: "e2e4", "e7e8q".
    pub fn uci(self) -> crate::text::Text<6> {
        let mut t = crate::text::Text::new();
        t.push_bytes(&square_name(self.from()));
        t.push_bytes(&square_name(self.to()));
        if let Some(k) = self.promo() {
            t.push(b"pnbrqk"[k as usize]);
        }
        t
    }
}

/// Lista di mosse a dimensione fissa (al massimo 218 mosse legali in una posizione).
#[derive(Clone)]
pub struct MoveList {
    pub moves: [Move; 256],
    pub len: usize,
}

impl Default for MoveList {
    fn default() -> Self {
        Self::new()
    }
}

impl MoveList {
    pub const fn new() -> Self {
        MoveList { moves: [Move::NULL; 256], len: 0 }
    }
    #[inline]
    pub fn push(&mut self, m: Move) {
        if self.len < 256 {
            self.moves[self.len] = m;
            self.len += 1;
        }
    }
    pub fn as_slice(&self) -> &[Move] {
        &self.moves[..self.len]
    }
    pub fn as_mut_slice(&mut self) -> &mut [Move] {
        &mut self.moves[..self.len]
    }
    pub fn iter(&self) -> impl Iterator<Item = Move> + '_ {
        self.as_slice().iter().copied()
    }
    pub fn contains(&self, m: Move) -> bool {
        self.as_slice().contains(&m)
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn len(&self) -> usize {
        self.len
    }
}
