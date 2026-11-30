//! Giochi di presa: Scopa, Scopone scientifico, Asso piglia tutto. Regole in `docs/napoletane.md`.
//!
//! - Si cala una carta. Se sul tavolo c'è una carta dello stesso valore bisogna prendere quella
//!   (una sola, a scelta). Altrimenti, se esiste, bisogna prendere una combinazione che somma al valore.
//!   Senza prese la carta resta sul tavolo.
//! - Svuotare il tavolo è una scopa (un punto), tranne con l'ultima carta della mano.
//! - Asso piglia tutto: l'asso calato prende tutto il tavolo e non vale scopa; su tavolo vuoto resta giù.
//!   Un asso sul tavolo si prende solo con un altro asso.
//! - A fine mano il tavolo va a chi ha preso per ultimo.

use crate::card::{Card, CardSet, Deck, Rng, Suit, SUITS};
use crate::rules::{sides, side_of, Event, Move, MoveList, PlayError, Rules, MAX_PLAYERS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// 2, 3 o 4 giocatori (4 = coppie). 3 carte a testa e 4 in tavola.
    Scopa,
    /// Scopone scientifico: 4 giocatori in coppia, 10 carte a testa, tavola vuota. Con la napola.
    Scopone,
    /// Scopa in cui l'asso prende tutto.
    AssoPigliaTutto,
}

/// Valori della primiera per grado 1..=10.
pub const PRIMIERA: [u8; 10] = [16, 12, 13, 14, 15, 18, 21, 10, 10, 10];

pub fn primiera_value(c: Card) -> u8 {
    PRIMIERA[c.rank() as usize - 1]
}

/// Primiera di un mucchio: miglior carta per seme. 0 se manca un seme (la primiera non vale).
pub fn primiera(cards: CardSet) -> u32 {
    let mut tot = 0;
    for s in SUITS {
        let best = cards.suit(s).iter().map(primiera_value).max();
        match best {
            Some(v) => tot += v as u32,
            None => return 0,
        }
    }
    tot
}

/// Napola: asso, due e tre di denari valgono 3 punti, più uno per ogni carta di denari consecutiva.
pub fn napola(cards: CardSet) -> u8 {
    let mut k = 0;
    while k < 10 && cards.contains(Card::new(Suit::Denari, k + 1)) {
        k += 1;
    }
    if k >= 3 {
        k
    } else {
        0
    }
}

/// Conteggio di fine mano per una squadra.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SideScore {
    pub cards: u8,
    pub denari: u8,
    pub settebello: bool,
    pub primiera: u32,
    pub scope: u8,
    pub napola: u8,
    /// Punti assegnati per voce.
    pub pt_cards: u8,
    pub pt_denari: u8,
    pub pt_settebello: u8,
    pub pt_primiera: u8,
    pub total: u8,
}

/// Indice dell'unico massimo, `None` se pari o tutto zero.
fn unique_max(v: &[u32]) -> Option<usize> {
    let m = *v.iter().max()?;
    if m == 0 || v.iter().filter(|&&x| x == m).count() != 1 {
        return None;
    }
    v.iter().position(|&x| x == m)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presa {
    pub variant: Variant,
    pub n: u8,
    pub dealer: u8,
    pub deck: Deck,
    pub hands: [CardSet; MAX_PLAYERS],
    pub table: CardSet,
    /// Carte prese per squadra.
    pub taken: [CardSet; MAX_PLAYERS],
    pub scope: [u8; MAX_PLAYERS],
    pub cur: u8,
    /// Ultimo giocatore che ha preso.
    pub last_taker: Option<u8>,
    pub deals: u8,
    /// Carte calate finora (pubbliche).
    pub played: CardSet,
    /// Le carte rimaste a fine mano sono già state assegnate.
    pub closed: bool,
}

impl Presa {
    /// Nuova mano. `n` deve essere valido per la variante (vedi `GameKind::players_ok`).
    pub fn new(variant: Variant, n: usize, dealer: usize, rng: &mut Rng) -> Presa {
        assert!((2..=4).contains(&n));
        // Rimescola finché la tavola iniziale è accettabile (al massimo qualche tentativo).
        loop {
            let mut g = Presa {
                variant,
                n: n as u8,
                dealer: dealer as u8,
                deck: Deck::shuffled(rng),
                hands: [CardSet::EMPTY; MAX_PLAYERS],
                table: CardSet::EMPTY,
                taken: [CardSet::EMPTY; MAX_PLAYERS],
                scope: [0; MAX_PLAYERS],
                cur: ((dealer + 1) % n) as u8,
                last_taker: None,
                deals: 0,
                played: CardSet::EMPTY,
                closed: false,
            };
            if variant == Variant::Scopone {
                g.deal(10);
            } else {
                g.deal(3);
                for _ in 0..4 {
                    let c = g.deck.draw().unwrap();
                    g.table.insert(c);
                }
            }
            let bad = match variant {
                // Tre o quattro re in tavola: si rimescola.
                Variant::Scopa => g.table.rank(10).len() >= 3,
                // Un asso in tavola: si rimescola.
                Variant::AssoPigliaTutto => !g.table.rank(1).is_empty(),
                Variant::Scopone => false,
            };
            if !bad {
                return g;
            }
        }
    }

    fn deal(&mut self, k: usize) {
        let n = self.n as usize;
        // Si distribuisce a partire da chi sta dopo il mazziere.
        for _ in 0..k {
            for i in 0..n {
                let p = (self.dealer as usize + 1 + i) % n;
                if let Some(c) = self.deck.draw() {
                    self.hands[p].insert(c);
                }
            }
        }
        self.deals += 1;
    }

    pub fn asso(&self) -> bool {
        self.variant == Variant::AssoPigliaTutto
    }

    /// Prese possibili con la carta `c` sul tavolo `table` (lista vuota: la carta si posa).
    pub fn captures_on(variant: Variant, table: CardSet, c: Card, out: &mut MoveList) {
        let r = c.rank();
        if variant == Variant::AssoPigliaTutto && c.is_ace() {
            out.push(Move { card: c, take: table });
            return;
        }
        // Nell'asso piglia tutto gli assi in tavola si prendono solo con un asso.
        let pool = if variant == Variant::AssoPigliaTutto { table.minus(table.rank(1)) } else { table };
        let same = pool.rank(r);
        if !same.is_empty() {
            for t in same.iter() {
                out.push(Move { card: c, take: CardSet::one(t) });
            }
            return;
        }
        // Combinazioni di due o più carte che sommano a r.
        let mut items = [Card(0); 40];
        let mut k = 0;
        for t in pool.iter() {
            if t.rank() < r {
                items[k] = t;
                k += 1;
            }
        }
        fn dfs(items: &[Card], i: usize, left: u8, cur: CardSet, c: Card, out: &mut MoveList) {
            if left == 0 {
                if cur.len() >= 2 {
                    out.push(Move { card: c, take: cur });
                }
                return;
            }
            for j in i..items.len() {
                let v = items[j].rank();
                if v <= left {
                    let mut nxt = cur;
                    nxt.insert(items[j]);
                    dfs(items, j + 1, left - v, nxt, c, out);
                }
            }
        }
        dfs(&items[..k], 0, r, CardSet::EMPTY, c, out);
    }

    /// Mosse legali per la carta `c` (sempre almeno una se `c` è in mano).
    pub fn moves_for(&self, c: Card, out: &mut MoveList) {
        let before = out.len();
        if !(self.asso() && c.is_ace() && self.table.is_empty()) {
            Self::captures_on(self.variant, self.table, c, out);
        }
        if out.len() == before {
            out.push(Move::place(c));
        }
    }

    fn hand_finished(&self) -> bool {
        self.deck.remaining() == 0 && self.hands[..self.n as usize].iter().all(|h| h.is_empty())
    }

    /// Conteggio di fine mano per squadra (valido anche a metà, sulle prese correnti).
    pub fn score(&self) -> ([SideScore; MAX_PLAYERS], usize) {
        let ns = sides(self.n as usize);
        let mut s = [SideScore::default(); MAX_PLAYERS];
        let mut cards = [0u32; MAX_PLAYERS];
        let mut den = [0u32; MAX_PLAYERS];
        let mut pri = [0u32; MAX_PLAYERS];
        for i in 0..ns {
            let t = self.taken[i];
            s[i].cards = t.len() as u8;
            s[i].denari = t.suit(Suit::Denari).len() as u8;
            s[i].settebello = t.contains(Card::new(Suit::Denari, 7));
            s[i].primiera = primiera(t);
            s[i].scope = self.scope[i];
            s[i].napola = if self.variant == Variant::Scopone { napola(t) } else { 0 };
            cards[i] = s[i].cards as u32;
            den[i] = s[i].denari as u32;
            pri[i] = s[i].primiera;
        }
        if let Some(i) = unique_max(&cards[..ns]) {
            s[i].pt_cards = 1;
        }
        if let Some(i) = unique_max(&den[..ns]) {
            s[i].pt_denari = 1;
        }
        if let Some(i) = unique_max(&pri[..ns]) {
            s[i].pt_primiera = 1;
        }
        for x in s[..ns].iter_mut() {
            x.pt_settebello = x.settebello as u8;
            x.total = x.pt_cards + x.pt_denari + x.pt_settebello + x.pt_primiera + x.scope + x.napola;
        }
        (s, ns)
    }
}

impl Rules for Presa {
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
        self.table
    }
    fn stock(&self) -> usize {
        self.deck.remaining()
    }
    fn deals(&self) -> u8 {
        self.deals
    }
    fn public(&self) -> CardSet {
        let mut s = self.table.union(self.played);
        for t in &self.taken {
            s = s.union(*t);
        }
        s
    }

    fn legal(&self, out: &mut MoveList) {
        out.clear();
        if self.over() {
            return;
        }
        for c in self.hands[self.cur as usize].iter() {
            self.moves_for(c, out);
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
        let mut ok = MoveList::new();
        self.moves_for(m.card, &mut ok);
        if !ok.contains(&m) {
            return Err(PlayError::BadTake);
        }
        self.hands[p].remove(m.card);
        self.played.insert(m.card);
        let side = side_of(self.n as usize, p);
        let ev = if m.take.is_empty() {
            self.table.insert(m.card);
            Event::Placed { player: p as u8, card: m.card }
        } else {
            self.table = self.table.minus(m.take);
            self.taken[side] = self.taken[side].union(m.take);
            self.taken[side].insert(m.card);
            self.last_taker = Some(p as u8);
            let all = self.asso() && m.card.is_ace();
            let scopa = self.table.is_empty() && !all && !self.hand_finished();
            if scopa {
                self.scope[side] += 1;
            }
            Event::Captured { player: p as u8, card: m.card, take: m.take, scopa, all }
        };
        let n = self.n as usize;
        if self.hands[..n].iter().all(|h| h.is_empty()) && self.deck.remaining() > 0 {
            self.deal(3);
        }
        if self.hand_finished() {
            // Il tavolo va a chi ha preso per ultimo (in mancanza, al mazziere).
            let who = self.last_taker.unwrap_or(self.dealer) as usize;
            let s = side_of(n, who);
            self.taken[s] = self.taken[s].union(self.table);
            self.table = CardSet::EMPTY;
            self.closed = true;
        } else {
            self.cur = ((p + 1) % n) as u8;
        }
        Ok(ev)
    }

    fn over(&self) -> bool {
        self.closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::FULL;
    use crate::rules::Rules;

    fn c(s: Suit, r: u8) -> Card {
        Card::new(s, r)
    }
    use Suit::*;

    fn set(cs: &[Card]) -> CardSet {
        let mut s = CardSet::EMPTY;
        for &x in cs {
            s.insert(x);
        }
        s
    }

    /// Mano preparata a mano: mazzo vuoto, carte indicate.
    fn fixed(v: Variant, n: usize, hands: &[&[Card]], table: &[Card], cur: usize) -> Presa {
        let mut g = Presa::new(v, n, n - 1, &mut Rng::new(1));
        g.deck.len = 0;
        for p in 0..MAX_PLAYERS {
            g.hands[p] = CardSet::EMPTY;
        }
        for (p, h) in hands.iter().enumerate() {
            g.hands[p] = set(h);
        }
        g.table = set(table);
        g.cur = cur as u8;
        g
    }

    fn legal(g: &Presa) -> MoveList {
        let mut l = MoveList::new();
        g.legal(&mut l);
        l
    }

    #[test]
    fn deals_follow_variant() {
        let mut r = Rng::new(3);
        for n in 2..=4 {
            let g = Presa::new(Variant::Scopa, n, 0, &mut r);
            assert_eq!(g.table.len(), 4);
            assert!(g.hands[..n].iter().all(|h| h.len() == 3));
            assert_eq!(g.deck.remaining(), 40 - 4 - 3 * n);
            assert!(g.table.rank(10).len() < 3);
        }
        let g = Presa::new(Variant::Scopone, 4, 0, &mut r);
        assert!(g.table.is_empty() && g.hands.iter().all(|h| h.len() == 10));
        for seed in 1..200 {
            let g = Presa::new(Variant::AssoPigliaTutto, 2, 0, &mut Rng::new(seed));
            assert!(g.table.rank(1).is_empty(), "nessun asso nella tavola iniziale");
        }
    }

    #[test]
    fn same_rank_has_priority_over_sum() {
        // Sul tavolo un 5 e 2+3: col 5 si deve prendere il 5.
        let g = fixed(Variant::Scopa, 2, &[&[c(Coppe, 5)], &[c(Spade, 1)]], &[c(Denari, 5), c(Spade, 2), c(Bastoni, 3)], 0);
        let l = legal(&g);
        assert_eq!(l.as_slice(), &[Move { card: c(Coppe, 5), take: CardSet::one(c(Denari, 5)) }]);
    }

    #[test]
    fn choice_between_equal_ranks_and_sums() {
        let g = fixed(Variant::Scopa, 2, &[&[c(Coppe, 7)], &[]], &[c(Denari, 7), c(Spade, 7)], 0);
        assert_eq!(legal(&g).len(), 2);
        // 7 su 1,2,4,3: combinazioni 3+4, 1+2+4.
        let g = fixed(Variant::Scopa, 2, &[&[c(Coppe, 7)], &[]], &[c(Denari, 1), c(Spade, 2), c(Bastoni, 4), c(Coppe, 3)], 0);
        let l = legal(&g);
        assert_eq!(l.len(), 2);
        assert!(l.as_slice().iter().all(|m| m.take.sum() == 7 && m.take.len() >= 2));
    }

    #[test]
    fn capture_is_mandatory() {
        let mut g = fixed(Variant::Scopa, 2, &[&[c(Coppe, 4), c(Coppe, 9)], &[c(Spade, 6)]], &[c(Denari, 4), c(Spade, 2)], 0);
        assert_eq!(g.play(Move::place(c(Coppe, 4))), Err(PlayError::BadTake));
        assert_eq!(g.play(Move { card: c(Coppe, 4), take: CardSet::one(c(Spade, 2)) }), Err(PlayError::BadTake));
        assert_eq!(g.play(Move::place(c(Denari, 9))), Err(PlayError::NotInHand));
        assert!(g.play(Move { card: c(Coppe, 4), take: CardSet::one(c(Denari, 4)) }).is_ok());
    }

    #[test]
    fn scopa_counts_but_not_on_last_card() {
        let mut g = fixed(Variant::Scopa, 2, &[&[c(Coppe, 4), c(Coppe, 9)], &[c(Spade, 6), c(Bastoni, 6)]], &[c(Denari, 4)], 0);
        let ev = g.play(Move { card: c(Coppe, 4), take: CardSet::one(c(Denari, 4)) }).unwrap();
        assert!(matches!(ev, Event::Captured { scopa: true, .. }));
        assert_eq!(g.scope[0], 1);
        g.play(Move::place(c(Spade, 6))).unwrap();
        g.play(Move::place(c(Coppe, 9))).unwrap();
        // Ultima carta della mano: prende ma non è scopa.
        let ev = g.play(Move { card: c(Bastoni, 6), take: CardSet::one(c(Spade, 6)) }).unwrap();
        assert!(matches!(ev, Event::Captured { scopa: false, .. }));
        assert!(g.over());
        // Il 9 rimasto va a chi ha preso per ultimo (giocatore 1).
        assert!(g.taken[1].contains(c(Coppe, 9)));
        assert_eq!(g.scope, [1, 0, 0, 0]);
    }

    #[test]
    fn asso_piglia_tutto_rules() {
        // L'asso prende tutto, senza scopa.
        let mut g = fixed(Variant::AssoPigliaTutto, 2, &[&[c(Coppe, 1), c(Coppe, 2)], &[c(Spade, 9)]], &[c(Denari, 5), c(Spade, 7)], 0);
        let l = legal(&g);
        let ace: Vec<_> = l.with_card(c(Coppe, 1)).collect();
        assert_eq!(ace.len(), 1);
        assert_eq!(ace[0].take.len(), 2);
        let ev = g.play(*ace[0]).unwrap();
        assert!(matches!(ev, Event::Captured { scopa: false, all: true, .. }));
        assert_eq!(g.scope[0], 0);
        // Asso su tavolo vuoto: resta giù.
        let mut g = fixed(Variant::AssoPigliaTutto, 2, &[&[c(Coppe, 1)], &[c(Spade, 1), c(Spade, 3)]], &[], 0);
        assert_eq!(g.play(Move::place(c(Coppe, 1))), Ok(Event::Placed { player: 0, card: c(Coppe, 1) }));
        // Un asso in tavola non entra nelle somme: il 3 non prende asso+2.
        g.table.insert(c(Denari, 2));
        let l = legal(&g);
        assert!(l.with_card(c(Spade, 3)).all(|m| m.take.is_empty()));
        // L'asso lo prende (con tutto il resto).
        assert!(l.with_card(c(Spade, 1)).all(|m| m.take == g.table));
    }

    #[test]
    fn primiera_and_napola() {
        let all7 = set(&[c(Denari, 7), c(Coppe, 7), c(Spade, 7), c(Bastoni, 7)]);
        assert_eq!(primiera(all7), 84);
        assert_eq!(primiera(set(&[c(Denari, 7), c(Coppe, 7)])), 0);
        assert_eq!(primiera(FULL), 84);
        assert_eq!(napola(set(&[c(Denari, 1), c(Denari, 2), c(Denari, 3), c(Denari, 4), c(Denari, 6)])), 4);
        assert_eq!(napola(set(&[c(Denari, 1), c(Denari, 2)])), 0);
    }

    #[test]
    fn score_awards_each_point_once() {
        let mut g = fixed(Variant::Scopa, 2, &[&[], &[]], &[], 0);
        let mut a = CardSet::EMPTY;
        // Squadra 0: tutti i denari e i sette, 22 carte; squadra 1 il resto.
        for x in FULL.iter() {
            if x.suit() == Denari || x.rank() == 7 || (x.rank() >= 8 && x.suit() == Coppe) {
                a.insert(x);
            }
        }
        g.taken[0] = a;
        g.taken[1] = FULL.minus(a);
        g.scope = [2, 1, 0, 0];
        let (s, k) = g.score();
        assert_eq!(k, 2);
        assert_eq!(s[0].cards, 16);
        assert_eq!((s[0].pt_cards, s[1].pt_cards), (0, 1));
        assert_eq!((s[0].pt_denari, s[0].pt_settebello, s[0].pt_primiera), (1, 1, 1));
        assert_eq!(s[0].total, 1 + 1 + 1 + 2);
        assert_eq!(s[1].total, 1 + 1);
        // Pari a 20 carte: nessuno prende il punto.
        let mut h = CardSet::EMPTY;
        for x in FULL.iter().take(20) {
            h.insert(x);
        }
        g.taken[0] = h;
        g.taken[1] = FULL.minus(h);
        let (s, _) = g.score();
        assert_eq!(s[0].pt_cards + s[1].pt_cards, 0);
    }

    #[test]
    fn full_random_hands_conserve_cards() {
        for (v, ns) in [(Variant::Scopa, &[2usize, 3, 4][..]), (Variant::Scopone, &[4][..]), (Variant::AssoPigliaTutto, &[2, 3, 4][..])] {
            for &n in ns {
                for seed in 1..60u32 {
                    let mut r = Rng::new(seed);
                    let mut g = Presa::new(v, n, seed as usize % n, &mut r);
                    let mut l = MoveList::new();
                    let mut steps = 0;
                    while !g.over() {
                        g.legal(&mut l);
                        assert!(!l.is_empty());
                        let m = l.as_slice()[r.below(l.len() as u32) as usize];
                        g.play(m).unwrap();
                        steps += 1;
                        // Ogni carta è in un solo posto.
                        let mut tot = g.table.union(g.deck.set());
                        let mut count = g.table.len() + g.deck.remaining() as u32;
                        for p in 0..n {
                            tot = tot.union(g.hands[p]);
                            count += g.hands[p].len();
                        }
                        for s in 0..sides(n) {
                            tot = tot.union(g.taken[s]);
                            count += g.taken[s].len();
                        }
                        assert_eq!(tot, FULL);
                        assert_eq!(count, 40);
                    }
                    assert_eq!(steps, 40 - if v == Variant::Scopone { 0 } else { 4 });
                    let (s, k) = g.score();
                    let cards: u32 = s[..k].iter().map(|x| x.cards as u32).sum();
                    assert_eq!(cards, 40);
                    assert_eq!(s[..k].iter().filter(|x| x.settebello).count(), 1);
                }
            }
        }
    }
}
