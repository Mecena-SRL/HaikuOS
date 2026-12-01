//! Mazzo napoletano da 40 carte: carta, insieme di carte (bit), mescolata, generatore casuale.
//! `no_std`, senza allocazione.

/// Numero di carte del mazzo.
pub const DECK: usize = 40;

/// Seme, nell'ordine tradizionale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suit {
    Denari = 0,
    Coppe = 1,
    Spade = 2,
    Bastoni = 3,
}

pub const SUITS: [Suit; 4] = [Suit::Denari, Suit::Coppe, Suit::Spade, Suit::Bastoni];

impl Suit {
    pub const fn from_index(i: u8) -> Suit {
        match i & 3 {
            0 => Suit::Denari,
            1 => Suit::Coppe,
            2 => Suit::Spade,
            _ => Suit::Bastoni,
        }
    }
    pub const fn name(self) -> &'static str {
        match self {
            Suit::Denari => "denari",
            Suit::Coppe => "coppe",
            Suit::Spade => "spade",
            Suit::Bastoni => "bastoni",
        }
    }
}

/// Carta `0..40`: seme = `id / 10`, grado = `id % 10 + 1` (1 asso … 7, 8 fante, 9 cavallo, 10 re).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Card(pub u8);

impl Card {
    pub const fn new(suit: Suit, rank: u8) -> Card {
        Card(suit as u8 * 10 + (rank - 1))
    }
    pub const fn id(self) -> u8 {
        self.0
    }
    pub const fn suit(self) -> Suit {
        Suit::from_index(self.0 / 10)
    }
    /// Grado 1..=10, che nella Scopa è anche il valore di presa.
    pub const fn rank(self) -> u8 {
        self.0 % 10 + 1
    }
    pub const fn is_ace(self) -> bool {
        self.rank() == 1
    }
    /// Il settebello: sette di denari.
    pub const fn is_settebello(self) -> bool {
        self.0 == 6
    }
    pub const fn valid(self) -> bool {
        self.0 < DECK as u8
    }
    /// Nome breve del grado per l'interfaccia.
    pub const fn rank_name(self) -> &'static str {
        match self.rank() {
            1 => "Asso",
            2 => "Due",
            3 => "Tre",
            4 => "Quattro",
            5 => "Cinque",
            6 => "Sei",
            7 => "Sette",
            8 => "Fante",
            9 => "Cavallo",
            _ => "Re",
        }
    }
    /// Sigla del grado: A, 2..7, F, C, R.
    pub const fn rank_short(self) -> &'static str {
        match self.rank() {
            1 => "A",
            2 => "2",
            3 => "3",
            4 => "4",
            5 => "5",
            6 => "6",
            7 => "7",
            8 => "F",
            9 => "C",
            _ => "R",
        }
    }
}

/// Insieme di carte come maschera a 40 bit: copia, confronto e unione costano un'istruzione.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CardSet(pub u64);

pub const FULL: CardSet = CardSet((1u64 << DECK) - 1);

impl CardSet {
    pub const EMPTY: CardSet = CardSet(0);

    pub const fn one(c: Card) -> CardSet {
        CardSet(1u64 << c.0)
    }
    pub const fn contains(self, c: Card) -> bool {
        self.0 >> c.0 & 1 == 1
    }
    pub fn insert(&mut self, c: Card) {
        self.0 |= 1u64 << c.0;
    }
    pub fn remove(&mut self, c: Card) {
        self.0 &= !(1u64 << c.0);
    }
    pub const fn len(self) -> u32 {
        self.0.count_ones()
    }
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
    pub const fn union(self, o: CardSet) -> CardSet {
        CardSet(self.0 | o.0)
    }
    pub const fn minus(self, o: CardSet) -> CardSet {
        CardSet(self.0 & !o.0)
    }
    pub const fn inter(self, o: CardSet) -> CardSet {
        CardSet(self.0 & o.0)
    }
    pub const fn is_subset(self, o: CardSet) -> bool {
        self.0 & !o.0 == 0
    }
    /// Carte di un seme.
    pub const fn suit(self, s: Suit) -> CardSet {
        CardSet(self.0 & (0x3FF << (s as u64 * 10)))
    }
    /// Carte di un grado (tutti i semi).
    pub fn rank(self, r: u8) -> CardSet {
        let b = r as u64 - 1;
        let m = (1 << b) | (1 << (b + 10)) | (1 << (b + 20)) | (1 << (b + 30));
        CardSet(self.0 & m)
    }
    /// Somma dei gradi (valore di presa).
    pub fn sum(self) -> u32 {
        self.iter().map(|c| c.rank() as u32).sum()
    }
    /// Carte in ordine crescente di id (seme, poi grado).
    pub fn iter(self) -> SetIter {
        SetIter(self.0)
    }
    /// Prima carta (id più basso).
    pub fn first(self) -> Option<Card> {
        if self.0 == 0 {
            None
        } else {
            Some(Card(self.0.trailing_zeros() as u8))
        }
    }
    /// `i`-esima carta in ordine.
    pub fn nth(self, i: usize) -> Option<Card> {
        self.iter().nth(i)
    }
    /// Posizione della carta nell'ordine dell'insieme.
    pub fn index_of(self, c: Card) -> Option<usize> {
        if !self.contains(c) {
            return None;
        }
        Some((self.0 & ((1u64 << c.0) - 1)).count_ones() as usize)
    }
}

pub struct SetIter(u64);

impl Iterator for SetIter {
    type Item = Card;
    fn next(&mut self) -> Option<Card> {
        if self.0 == 0 {
            return None;
        }
        let b = self.0.trailing_zeros();
        self.0 &= self.0 - 1;
        Some(Card(b as u8))
    }
}

/// Generatore xorshift32 (come `haiku-game::rng`), seme 0 diventa 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rng(pub u32);

impl Rng {
    pub const fn new(seed: u32) -> Self {
        Rng(if seed == 0 { 0x9E37_79B9 } else { seed })
    }
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Valore in `0..m` (m > 0), senza distorsione apprezzabile per m piccoli.
    pub fn below(&mut self, m: u32) -> u32 {
        ((self.next_u32() as u64 * m as u64) >> 32) as u32
    }
}

/// Mazzo ordinato e mescolato (Fisher-Yates). Si pesca dalla cima (`draw`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deck {
    pub cards: [Card; DECK],
    /// Carte ancora nel mazzo: `cards[..len]`, la cima è `cards[len-1]`.
    pub len: u8,
}

impl Deck {
    pub fn shuffled(rng: &mut Rng) -> Deck {
        let mut cards = [Card(0); DECK];
        for (i, c) in cards.iter_mut().enumerate() {
            *c = Card(i as u8);
        }
        for i in (1..DECK).rev() {
            let j = rng.below(i as u32 + 1) as usize;
            cards.swap(i, j);
        }
        Deck { cards, len: DECK as u8 }
    }
    pub fn draw(&mut self) -> Option<Card> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(self.cards[self.len as usize])
    }
    /// Carta in fondo al mazzo (l'ultima che si pescherà).
    pub fn bottom(&self) -> Option<Card> {
        if self.len == 0 {
            None
        } else {
            Some(self.cards[0])
        }
    }
    pub fn remaining(&self) -> usize {
        self.len as usize
    }
    pub fn set(&self) -> CardSet {
        let mut s = CardSet::EMPTY;
        for &c in &self.cards[..self.len as usize] {
            s.insert(c);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_fields() {
        let c = Card::new(Suit::Denari, 7);
        assert!(c.is_settebello());
        assert_eq!(c.suit(), Suit::Denari);
        assert_eq!(Card::new(Suit::Bastoni, 10).0, 39);
        assert_eq!(Card(39).rank_short(), "R");
        assert!(Card(30).is_ace());
    }

    #[test]
    fn set_ops() {
        let mut s = CardSet::EMPTY;
        s.insert(Card(3));
        s.insert(Card(13));
        s.insert(Card(39));
        assert_eq!(s.len(), 3);
        assert_eq!(s.rank(4).len(), 2);
        assert_eq!(s.suit(Suit::Bastoni).len(), 1);
        assert_eq!(s.sum(), 4 + 4 + 10);
        assert_eq!(s.index_of(Card(13)), Some(1));
        assert_eq!(s.nth(2), Some(Card(39)));
        s.remove(Card(3));
        assert!(!s.contains(Card(3)));
        assert_eq!(FULL.len(), 40);
    }

    #[test]
    fn shuffle_is_permutation_and_deterministic() {
        let a = Deck::shuffled(&mut Rng::new(5));
        let b = Deck::shuffled(&mut Rng::new(5));
        assert_eq!(a, b);
        assert_eq!(a.set(), FULL);
        let c = Deck::shuffled(&mut Rng::new(6));
        assert_ne!(a.cards, c.cards);
    }

    #[test]
    fn rng_below_in_range() {
        let mut r = Rng::new(0);
        for m in 1..50 {
            assert!(r.below(m) < m);
        }
    }
}
