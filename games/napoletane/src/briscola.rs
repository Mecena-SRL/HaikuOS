//! Briscola a 2 e a 4 giocatori (4 = coppie 0-2 contro 1-3). Regole in `docs/napoletane.md`.
//!
//! - Tre carte a testa; la carta successiva si scopre ed è la briscola: va in fondo al mazzo e si pesca per ultima.
//! - Nessun obbligo di rispondere al seme. Vince la presa la briscola più alta, altrimenti la carta più alta
//!   del seme di uscita. Ordine: A, 3, R, C, F, 7, 6, 5, 4, 2.
//! - Chi prende pesca per primo ed esce. Punti: A 11, 3 10, R 4, C 3, F 2 (120 in tutto); vince chi supera 60.

use crate::card::{Card, CardSet, Deck, Rng, Suit};
use crate::rules::{sides, side_of, Event, Move, MoveList, PlayError, Rules, MAX_PLAYERS};

/// Forza della carta nel seme (0 = 2, 9 = asso).
pub const fn strength(c: Card) -> u8 {
    match c.rank() {
        1 => 9,
        3 => 8,
        10 => 7,
        9 => 6,
        8 => 5,
        7 => 4,
        6 => 3,
        5 => 2,
        4 => 1,
        _ => 0,
    }
}

/// Punti della carta.
pub const fn points(c: Card) -> u8 {
    match c.rank() {
        1 => 11,
        3 => 10,
        10 => 4,
        9 => 3,
        8 => 2,
        _ => 0,
    }
}

pub fn set_points(s: CardSet) -> u32 {
    s.iter().map(|c| points(c) as u32).sum()
}

/// `b` batte `a` (già sul tavolo) con seme di uscita `lead` e briscola `trump`?
pub fn beats(b: Card, a: Card, lead: Suit, trump: Suit) -> bool {
    let rank = |c: Card| -> u8 {
        if c.suit() == trump {
            20 + strength(c)
        } else if c.suit() == lead {
            10 + strength(c)
        } else {
            0
        }
    };
    rank(b) > rank(a)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Briscola {
    pub n: u8,
    pub dealer: u8,
    pub deck: Deck,
    pub hands: [CardSet; MAX_PLAYERS],
    /// Carta scoperta di briscola (resta in fondo al mazzo finché non viene pescata).
    pub trump_card: Card,
    /// Presa in corso, in ordine di gioco a partire da `leader`.
    pub trick: [Card; MAX_PLAYERS],
    pub tlen: u8,
    pub leader: u8,
    pub cur: u8,
    pub taken: [CardSet; MAX_PLAYERS],
    pub deals: u8,
    pub played: CardSet,
    /// Ultima presa completata: (vincitore, carte).
    pub last_trick: Option<(u8, CardSet)>,
}

impl Briscola {
    pub fn new(n: usize, dealer: usize, rng: &mut Rng) -> Briscola {
        assert!(n == 2 || n == 4);
        let mut g = Briscola {
            n: n as u8,
            dealer: dealer as u8,
            deck: Deck::shuffled(rng),
            hands: [CardSet::EMPTY; MAX_PLAYERS],
            trump_card: Card(0),
            trick: [Card(0); MAX_PLAYERS],
            tlen: 0,
            leader: ((dealer + 1) % n) as u8,
            cur: ((dealer + 1) % n) as u8,
            taken: [CardSet::EMPTY; MAX_PLAYERS],
            deals: 0,
            played: CardSet::EMPTY,
            last_trick: None,
        };
        for _ in 0..3 {
            for i in 0..n {
                let p = (dealer + 1 + i) % n;
                let c = g.deck.draw().unwrap();
                g.hands[p].insert(c);
            }
        }
        // La carta successiva si scopre e va in fondo al mazzo.
        let t = g.deck.draw().unwrap();
        let len = g.deck.len as usize;
        g.deck.cards.copy_within(0..len, 1);
        g.deck.cards[0] = t;
        g.deck.len += 1;
        g.trump_card = t;
        g.deals = 1;
        g
    }

    pub fn trump(&self) -> Suit {
        self.trump_card.suit()
    }

    pub fn trick_cards(&self) -> &[Card] {
        &self.trick[..self.tlen as usize]
    }

    /// Indice (nell'ordine della presa) della carta che vince ora.
    pub fn trick_winner_idx(&self) -> usize {
        let t = self.trick_cards();
        let lead = t[0].suit();
        let mut w = 0;
        for i in 1..t.len() {
            if beats(t[i], t[w], lead, self.trump()) {
                w = i;
            }
        }
        w
    }

    /// Punti per squadra.
    pub fn points(&self) -> ([u32; MAX_PLAYERS], usize) {
        let ns = sides(self.n as usize);
        let mut p = [0; MAX_PLAYERS];
        for i in 0..ns {
            p[i] = set_points(self.taken[i]);
        }
        (p, ns)
    }

    /// Squadra vincitrice della mano, `None` se 60 pari o mano in corso.
    pub fn winner(&self) -> Option<usize> {
        if !self.over() {
            return None;
        }
        let (p, _) = self.points();
        if p[0] > p[1] {
            Some(0)
        } else if p[1] > p[0] {
            Some(1)
        } else {
            None
        }
    }
}

impl Rules for Briscola {
    fn players(&self) -> usize {
        self.n as usize
    }
    fn current(&self) -> usize {
        self.cur as usize
    }
    fn hand(&self, p: usize) -> CardSet {
        self.hands[p]
    }
    fn table(&self) -> CardSet {
        let mut s = CardSet::EMPTY;
        for &c in self.trick_cards() {
            s.insert(c);
        }
        s
    }
    fn stock(&self) -> usize {
        self.deck.remaining()
    }
    fn deals(&self) -> u8 {
        self.deals
    }
    fn public(&self) -> CardSet {
        let mut s = self.played;
        if self.deck.remaining() > 0 {
            s.insert(self.trump_card);
        }
        s
    }

    fn legal(&self, out: &mut MoveList) {
        out.clear();
        if self.over() {
            return;
        }
        for c in self.hands[self.cur as usize].iter() {
            out.push(Move::place(c));
        }
    }

    fn play(&mut self, m: Move) -> Result<Event, PlayError> {
        if self.over() {
            return Err(PlayError::Over);
        }
        let p = self.cur as usize;
        if !self.hands[p].contains(m.card) {
            return Err(PlayError::NotInHand);
        }
        if !m.take.is_empty() {
            return Err(PlayError::BadTake);
        }
        let n = self.n as usize;
        self.hands[p].remove(m.card);
        self.played.insert(m.card);
        self.trick[self.tlen as usize] = m.card;
        self.tlen += 1;
        if (self.tlen as usize) < n {
            self.cur = ((p + 1) % n) as u8;
            return Ok(Event::TrickCard { player: p as u8, card: m.card });
        }
        let wi = self.trick_winner_idx();
        let winner = (self.leader as usize + wi) % n;
        let cards = self.table();
        let pts = set_points(cards) as u8;
        let s = side_of(n, winner);
        self.taken[s] = self.taken[s].union(cards);
        self.tlen = 0;
        self.last_trick = Some((winner as u8, cards));
        if self.deck.remaining() > 0 {
            for i in 0..n {
                let q = (winner + i) % n;
                if let Some(c) = self.deck.draw() {
                    self.hands[q].insert(c);
                }
            }
            self.deals += 1;
        }
        self.leader = winner as u8;
        self.cur = winner as u8;
        Ok(Event::TrickWon { player: p as u8, card: m.card, winner: winner as u8, cards, points: pts })
    }

    fn over(&self) -> bool {
        self.tlen == 0 && self.deck.remaining() == 0 && self.hands[..self.n as usize].iter().all(|h| h.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::FULL;
    use Suit::*;

    fn c(s: Suit, r: u8) -> Card {
        Card::new(s, r)
    }

    #[test]
    fn deal_and_trump_is_last_card() {
        for n in [2, 4] {
            let mut g = Briscola::new(n, 0, &mut Rng::new(9));
            assert!(g.hands[..n].iter().all(|h| h.len() == 3));
            assert_eq!(g.deck.remaining(), 40 - 3 * n);
            assert_eq!(g.deck.bottom(), Some(g.trump_card));
            let t = g.trump_card;
            let mut last = None;
            while let Some(x) = g.deck.draw() {
                last = Some(x);
            }
            assert_eq!(last, Some(t));
        }
    }

    #[test]
    fn trick_order_and_points() {
        assert_eq!(set_points(FULL), 120);
        // Briscola a coppe. Esce l'asso di denari, il 2 di coppe (briscola) vince.
        assert!(beats(c(Coppe, 2), c(Denari, 1), Denari, Coppe));
        // Il 3 batte il re dello stesso seme; un altro seme non vince.
        assert!(beats(c(Denari, 3), c(Denari, 10), Denari, Coppe));
        assert!(!beats(c(Spade, 1), c(Denari, 2), Denari, Coppe));
        assert!(beats(c(Coppe, 1), c(Coppe, 3), Denari, Coppe));
    }

    #[test]
    fn winner_draws_first_and_leads() {
        let mut g = Briscola::new(2, 1, &mut Rng::new(4));
        // Prepara: briscola bastoni, mano 0 = asso di denari, mano 1 = 2 di denari.
        g.trump_card = c(Bastoni, 5);
        g.hands[0] = CardSet::one(c(Denari, 1));
        g.hands[1] = CardSet::one(c(Denari, 2));
        g.cur = 1;
        g.leader = 1;
        let top = g.deck.cards[g.deck.len as usize - 1];
        assert_eq!(g.play(Move::place(c(Denari, 2))), Ok(Event::TrickCard { player: 1, card: c(Denari, 2) }));
        let ev = g.play(Move::place(c(Denari, 1))).unwrap();
        assert!(matches!(ev, Event::TrickWon { winner: 0, points: 11, .. }));
        assert_eq!(g.cur, 0);
        assert!(g.hands[0].contains(top), "chi prende pesca per primo");
        assert_eq!(g.play(Move { card: g.hands[0].first().unwrap(), take: CardSet::one(c(Spade, 2)) }), Err(PlayError::BadTake));
    }

    #[test]
    fn full_random_hands_total_120() {
        for n in [2usize, 4] {
            for seed in 1..80u32 {
                let mut r = Rng::new(seed);
                let mut g = Briscola::new(n, seed as usize % n, &mut r);
                let mut l = MoveList::new();
                let mut steps = 0;
                while !g.over() {
                    g.legal(&mut l);
                    let m = l.as_slice()[r.below(l.len() as u32) as usize];
                    g.play(m).unwrap();
                    steps += 1;
                }
                assert_eq!(steps, 40);
                let (p, k) = g.points();
                assert_eq!(k, 2);
                assert_eq!(p[0] + p[1], 120);
                assert_eq!(g.taken[0].union(g.taken[1]), FULL);
            }
        }
    }
}
