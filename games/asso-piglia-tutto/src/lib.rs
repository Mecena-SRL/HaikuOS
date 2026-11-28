//! Asso piglia tutto: mazzo napoletano da 40 carte, 2-4 giocatori (il primo è l'umano, gli altri IA).
//! Regola: a ogni giro ogni giocatore cala una carta. Se cala un asso, prende tutte le carte sul tavolo.
//! Alla fine dei turni le carte rimaste sul tavolo vanno all'ultimo che ha giocato.
//! Vince chi ha più carte prese. `no_std`, senza allocazione.

#![cfg_attr(not(test), no_std)]

pub const DECK: usize = 40;
pub const MAX_PLAYERS: usize = 4;
pub const MAX_HAND: usize = DECK / 2;

/// Carta: seme `0..4` (Denari, Coppe, Spade, Bastoni), grado `1..=10` (1 asso, 8 fante, 9 cavallo, 10 re).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card(pub u8);

impl Card {
    pub fn suit(self) -> u8 {
        self.0 / 10
    }
    pub fn rank(self) -> u8 {
        self.0 % 10 + 1
    }
    pub fn is_ace(self) -> bool {
        self.rank() == 1
    }
}

/// Generatore xorshift32, seme 0 diventa 1.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u32);

impl Rng {
    pub const fn new(seed: u32) -> Self {
        Rng(if seed == 0 { 1 } else { seed })
    }
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Valore in `0..m` (m > 0).
    pub fn below(&mut self, m: u32) -> u32 {
        self.next_u32() % m
    }
}

/// Esito di una giocata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Carta lasciata sul tavolo.
    Played,
    /// Asso: preso il tavolo, con `n` carte (asso incluso).
    Took(u8),
}

#[derive(Clone, Debug)]
pub struct Game {
    pub n: usize,
    pub hands: [[Card; MAX_HAND]; MAX_PLAYERS],
    pub hlen: [u8; MAX_PLAYERS],
    pub table: [Card; DECK],
    pub tlen: u8,
    /// Carte prese da ciascun giocatore.
    pub won: [u8; MAX_PLAYERS],
    /// Giocatore di turno.
    pub cur: usize,
    /// Carte scartate in partenza (`DECK % n`).
    pub discarded: u8,
    pub rng: Rng,
}

impl Game {
    /// Nuova partita con `n` giocatori (2..=4). Mescola e distribuisce.
    pub fn new(n: usize, seed: u32) -> Option<Self> {
        if !(2..=MAX_PLAYERS).contains(&n) {
            return None;
        }
        let mut g = Game {
            n,
            hands: [[Card(0); MAX_HAND]; MAX_PLAYERS],
            hlen: [0; MAX_PLAYERS],
            table: [Card(0); DECK],
            tlen: 0,
            won: [0; MAX_PLAYERS],
            cur: 0,
            discarded: 0,
            rng: Rng::new(seed),
        };
        let mut deck = [Card(0); DECK];
        for (i, c) in deck.iter_mut().enumerate() {
            *c = Card(i as u8);
        }
        for i in (1..DECK).rev() {
            let j = g.rng.below(i as u32 + 1) as usize;
            deck.swap(i, j);
        }
        let per = DECK / n;
        for p in 0..n {
            for k in 0..per {
                g.hands[p][k] = deck[p * per + k];
            }
            g.hlen[p] = per as u8;
        }
        g.discarded = (DECK % n) as u8;
        Some(g)
    }

    pub fn over(&self) -> bool {
        self.hlen[..self.n].iter().all(|&l| l == 0)
    }

    pub fn hand(&self, p: usize) -> &[Card] {
        &self.hands[p][..self.hlen[p] as usize]
    }

    /// Il giocatore di turno cala la carta `idx` della sua mano.
    /// Restituisce `None` se la partita è finita o `idx` non è valido.
    pub fn play(&mut self, idx: usize) -> Option<Event> {
        let p = self.cur;
        if self.over() || idx >= self.hlen[p] as usize {
            return None;
        }
        let len = self.hlen[p] as usize;
        let card = self.hands[p][idx];
        self.hands[p][idx] = self.hands[p][len - 1];
        self.hlen[p] -= 1;

        let ev = if card.is_ace() {
            let t = self.tlen as usize;
            self.table[t] = card;
            let taken = t as u8 + 1;
            self.won[p] += taken;
            self.tlen = 0;
            Event::Took(taken)
        } else {
            self.table[self.tlen as usize] = card;
            self.tlen += 1;
            Event::Played
        };

        if self.over() {
            // Le carte rimaste sul tavolo vanno all'ultimo che ha giocato.
            self.won[p] += self.tlen;
            self.tlen = 0;
        } else {
            self.cur = (p + 1) % self.n;
        }
        Some(ev)
    }

    /// IA: sceglie l'indice della carta da calare.
    /// Asso se il tavolo non è vuoto (prende tutto); altrimenti la carta di grado più basso non asso.
    pub fn ai_choice(&self) -> usize {
        let p = self.cur;
        let hand = self.hand(p);
        let has_ace = hand.iter().position(|c| c.is_ace());
        if let Some(i) = has_ace {
            if self.tlen > 0 {
                return i;
            }
        }
        let low = hand
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.is_ace())
            .min_by_key(|(_, c)| c.rank())
            .map(|(i, _)| i);
        low.or(has_ace).unwrap_or(0)
    }

    /// Gioca un turno IA. `None` se la partita è finita.
    pub fn ai_turn(&mut self) -> Option<Event> {
        if self.over() {
            return None;
        }
        let i = self.ai_choice();
        self.play(i)
    }

    /// Totale carte in gioco: deve restare 40.
    pub fn total(&self) -> usize {
        let h: usize = self.hlen[..self.n].iter().map(|&l| l as usize).sum();
        let w: usize = self.won[..self.n].iter().map(|&l| l as usize).sum();
        h + self.tlen as usize + w + self.discarded as usize
    }

    /// Vincitori (indici) con più carte prese; più di uno se pari.
    pub fn winners(&self) -> ([usize; MAX_PLAYERS], usize) {
        let max = *self.won[..self.n].iter().max().unwrap_or(&0);
        let mut out = [0; MAX_PLAYERS];
        let mut k = 0;
        for p in 0..self.n {
            if self.won[p] == max {
                out[k] = p;
                k += 1;
            }
        }
        (out, k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(n: usize, hands: &[&[u8]], table: &[u8], cur: usize) -> Game {
        let mut g = Game::new(n, 1).unwrap();
        g.hlen = [0; MAX_PLAYERS];
        for (p, h) in hands.iter().enumerate() {
            for (k, &c) in h.iter().enumerate() {
                g.hands[p][k] = Card(c);
            }
            g.hlen[p] = h.len() as u8;
        }
        for (k, &c) in table.iter().enumerate() {
            g.table[k] = Card(c);
        }
        g.tlen = table.len() as u8;
        g.won = [0; MAX_PLAYERS];
        g.cur = cur;
        g.discarded = 0;
        g
    }

    #[test]
    fn deal_sizes_for_every_player_count() {
        for n in 2..=4 {
            let g = Game::new(n, 7).unwrap();
            assert_eq!(g.total(), DECK);
            assert!(g.hlen[..n].iter().all(|&l| l as usize == DECK / n));
            assert_eq!(g.discarded as usize, DECK % n);
        }
        assert!(Game::new(1, 7).is_none());
        assert!(Game::new(5, 7).is_none());
    }

    #[test]
    #[test]
    fn ace_takes_whole_table() {
        // Giocatore 0 ha asso di Coppe (10) e un 2; tavolo con 2 carte.
        let mut g = fixed(2, &[&[10, 1], &[33]], &[5, 17], 0);
        assert_eq!(g.play(0), Some(Event::Took(3)));
        assert_eq!(g.won[0], 3);
        assert_eq!(g.tlen, 0);
        assert_eq!(g.cur, 1);
        assert_eq!(g.total(), 5);
    }

    #[test]
    fn leftover_table_goes_to_last_player() {
        // Ultima carta del giocatore 1: il tavolo passa a lui.
        let mut g = fixed(2, &[&[], &[3]], &[5], 1);
        assert_eq!(g.play(0), Some(Event::Played));
        assert!(g.over());
        assert_eq!(g.won, [0, 2, 0, 0]);
        assert_eq!(g.total(), 2);
    }

    #[test]
    fn invalid_moves_are_rejected() {
        let mut g = fixed(2, &[&[2], &[3]], &[], 0);
        assert_eq!(g.play(5), None);
        assert_eq!(g.cur, 0);
    }

    #[test]
    fn ai_plays_ace_on_table_else_lowest() {
        let g = fixed(2, &[&[10, 8, 2], &[]], &[5], 0);
        assert_eq!(g.ai_choice(), 0); // asso con tavolo pieno
        let g = fixed(2, &[&[10, 8, 2], &[]], &[], 0);
        assert_eq!(g.ai_choice(), 2); // tavolo vuoto: grado più basso non asso
    }

    #[test]
    fn full_ai_games_finish_and_conserve_cards() {
        for n in 2..=4 {
            for seed in 1..300u32 {
                let mut g = Game::new(n, seed).unwrap();
                let mut steps = 0;
                while g.ai_turn().is_some() {
                    assert_eq!(g.total(), DECK);
                    steps += 1;
                    assert!(steps <= DECK * 2);
                }
                assert!(g.over());
                assert_eq!(g.total(), DECK);
                let sum: usize = g.won[..n].iter().map(|&w| w as usize).sum();
                assert_eq!(sum, DECK - g.discarded as usize);
            }
        }
    }
}
