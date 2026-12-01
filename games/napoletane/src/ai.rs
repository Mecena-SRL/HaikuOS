//! IA a livelli. Vede solo ciò che vedrebbe un giocatore: la propria mano, il tavolo,
//! le carte già uscite (`Rules::public`) e quante carte hanno gli altri.
//!
//! - `Facile`: mossa legale a caso.
//! - `Medio`: presa più ricca subito; senza prese scarta la carta meno preziosa.
//! - `Difficile`: conta le carte uscite e stima cosa possono avere gli avversari.
//!   Scopa: valuta primiera, settebello, denari e il rischio di lasciare scope o carte di valore.
//!   Briscola: gestisce le briscole e i carichi (assi e tre); nel finale a 2, a mazzo finito,
//!   le carte avversarie sono note e cerca la mossa esatta.

use crate::briscola::{self, Briscola};
use crate::card::{Card, CardSet, Rng, Suit, FULL};
use crate::game::{Config, Game, GameKind, Match};
use crate::presa::{Presa, Variant};
use crate::rules::{side_of, Move, MoveList, Rules};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Facile = 0,
    Medio = 1,
    Difficile = 2,
}

pub const LEVELS: [Level; 3] = [Level::Facile, Level::Medio, Level::Difficile];

impl Level {
    pub const fn name(self) -> &'static str {
        match self {
            Level::Facile => "Facile",
            Level::Medio => "Medio",
            Level::Difficile => "Difficile",
        }
    }
    pub const fn from_index(i: u8) -> Level {
        match i {
            0 => Level::Facile,
            1 => Level::Medio,
            _ => Level::Difficile,
        }
    }
}

/// Sceglie la mossa del giocatore di turno.
pub fn choose(g: &Game, level: Level, rng: &mut Rng) -> Move {
    let mut l = MoveList::new();
    g.legal(&mut l);
    let moves = l.as_slice();
    assert!(!moves.is_empty(), "nessuna mossa: mano finita");
    if moves.len() == 1 {
        return moves[0];
    }
    match level {
        Level::Facile => moves[rng.below(moves.len() as u32) as usize],
        Level::Medio => match g {
            Game::Presa(p) => best(moves, |m| presa_greedy(p, m)),
            Game::Briscola(b) => briscola_medio(b, moves),
        },
        Level::Difficile => match g {
            Game::Presa(p) => presa_hard(p, moves),
            Game::Briscola(b) => briscola_hard(b, moves),
        },
    }
}

/// Mossa col punteggio più alto (la prima a parità: deterministico).
fn best(moves: &[Move], mut f: impl FnMut(&Move) -> i32) -> Move {
    let mut bm = moves[0];
    let mut bv = i32::MIN;
    for m in moves {
        let v = f(m);
        if v > bv {
            bv = v;
            bm = *m;
        }
    }
    bm
}

/// Probabilità (‰) che chi ha `h` carte, pescate da `u` sconosciute, ne abbia almeno una fra `k`.
pub fn p_any(u: u32, k: u32, h: u32) -> u32 {
    if k == 0 || h == 0 || u == 0 {
        return 0;
    }
    if k + h > u {
        return 1000;
    }
    let mut none: u64 = 1_000_000;
    for i in 0..h {
        none = none * (u - k - i) as u64 / (u - i) as u64;
    }
    (1000 - none / 1000) as u32
}

// ---------------------------------------------------------------- Scopa, Scopone, Asso piglia tutto

/// Valore di una carta presa (decimi di punto, circa).
fn card_value(v: Variant, c: Card) -> i32 {
    let mut x = 10;
    if c.suit() == Suit::Denari {
        x += 7;
        if v == Variant::Scopone && c.rank() <= 3 {
            x += 8; // napola
        }
    }
    if c.is_settebello() {
        x += 90;
    }
    x += match c.rank() {
        7 => 30,
        6 => 14,
        1 => 8,
        _ => 0,
    };
    x
}

fn set_value(v: Variant, s: CardSet) -> i32 {
    s.iter().map(|c| card_value(v, c)).sum()
}

const SCOPA: i32 = 130;

/// Medio: guadagno immediato; se non prende, perde il valore della carta lasciata.
fn presa_greedy(p: &Presa, m: &Move) -> i32 {
    if m.take.is_empty() {
        return -card_value(p.variant, m.card);
    }
    let mut v = set_value(p.variant, m.take) + card_value(p.variant, m.card);
    if p.table == m.take && !(p.asso() && m.card.is_ace()) {
        v += SCOPA;
    }
    v
}

/// Difficile: guadagno immediato meno il rischio per la mossa dell'avversario successivo.
fn presa_hard(p: &Presa, moves: &[Move]) -> Move {
    let me = p.cur as usize;
    let n = p.n as usize;
    // Finale a due: carte avversarie note. Ricerca esatta.
    if n == 2 && p.deck.remaining() == 0 {
        return presa_endgame(p, moves);
    }
    let unseen = FULL.minus(p.hands[me]).minus(p.public());
    let next = (me + 1) % n;
    let h = p.hands[next].len();
    // Se tutti hanno finito le carte e il mazzo è vuoto dopo di me, nessun rischio: lo gestisce `play`.
    best(moves, |m| {
        let gain = presa_greedy(p, m).max(0);
        let after = p.table.minus(m.take).union(if m.take.is_empty() { CardSet::one(m.card) } else { CardSet::EMPTY });
        let pool = unseen;
        let risk = exposure(p.variant, after, pool, h);
        // Carta tenuta in mano: i sette e il settebello valgono di più se giocati tardi (sicuri).
        let keep = if m.take.is_empty() { card_value(p.variant, m.card) / 3 } else { 0 };
        gain * 10 - risk / 2 - keep * 10
    })
}

/// Perdita attesa (centesimi) se l'avversario con `h` carte su `pool` gioca sul tavolo `t`.
fn exposure(v: Variant, t: CardSet, pool: CardSet, h: u32) -> i32 {
    let u = pool.len();
    if t.is_empty() || h == 0 {
        return 0;
    }
    let tv = set_value(v, t);
    let mut loss = 0i32;
    // Scopa: una carta del valore della somma (se il tavolo ha una sola carta, quella dello stesso grado).
    let s = t.sum();
    if s <= 10 {
        let k = pool.rank(s as u8).len();
        let pr = p_any(u, k, h) as i32;
        if !(v == Variant::AssoPigliaTutto && s == 1) {
            loss = loss.max(pr * (SCOPA + tv) / 100);
        }
    }
    // Asso piglia tutto: un asso avversario prende tutto il tavolo.
    if v == Variant::AssoPigliaTutto {
        let pr = p_any(u, pool.rank(1).len(), h) as i32;
        loss = loss.max(pr * tv / 100);
    }
    // Carte di valore prendibili con una carta dello stesso grado.
    let mut single = 0;
    for c in t.iter() {
        let cv = card_value(v, c);
        if cv > 12 {
            let pr = p_any(u, pool.rank(c.rank()).len(), h) as i32;
            single += pr * cv / 100;
        }
    }
    loss.max(single)
}

/// Valutazione esatta del finale a 2 (mazzo vuoto): differenza di punteggio della mano,
/// con il numero di carte come spareggio.
fn presa_endgame(p: &Presa, moves: &[Move]) -> Move {
    let me = p.cur as usize;
    let mut root = p.clone();
    // Le carte non viste sono esattamente la mano avversaria.
    let opp = 1 - me;
    root.hands[opp] = FULL.minus(p.hands[me]).minus(p.public());
    best(moves, |m| {
        let mut g = root.clone();
        g.play(*m).unwrap();
        minimax_presa(&g, me, 6)
    })
}

fn presa_eval(g: &Presa, me: usize) -> i32 {
    let (s, _) = g.score();
    let (a, b) = (me, 1 - me);
    let pts = s[a].total as i32 - s[b].total as i32;
    let cards = s[a].cards as i32 - s[b].cards as i32;
    pts * 100 + cards
}

/// Valore per `me`: massimo sulle mie mosse, minimo su quelle dell'avversario.
fn minimax_presa(g: &Presa, me: usize, depth: u32) -> i32 {
    if g.over() || depth == 0 {
        return presa_eval(g, me);
    }
    let mut l = MoveList::new();
    g.legal(&mut l);
    let mine = g.cur as usize == me;
    let mut bv = if mine { i32::MIN } else { i32::MAX };
    for m in l.as_slice() {
        let mut c = g.clone();
        c.play(*m).unwrap();
        let v = minimax_presa(&c, me, depth - 1);
        bv = if mine { bv.max(v) } else { bv.min(v) };
    }
    bv
}

/// Torneo su `hands` mani × 2 (si scambiano i posti, stesso seme): mani vinte da `a` e da `b`.
/// La squadra 0 gioca a `a`, l'altra (o le altre) a `b`; poi al contrario.
pub fn duel(kind: GameKind, n: usize, a: Level, b: Level, hands: u32) -> (u32, u32) {
    let (mut wa, mut wb) = (0, 0);
    for seed in 0..hands {
        for swap in [false, true] {
            let mut m = Match::new(Config::new(kind, n, 1000 + seed));
            let mut r = Rng::new(seed * 7 + 1);
            while !m.game.over() {
                let p = m.game.current();
                let side0 = side_of(n, p) == 0;
                let lvl = if side0 != swap { a } else { b };
                let mv = choose(&m.game, lvl, &mut r);
                m.play(mv).unwrap();
            }
            let (pts, k) = m.game.hand_points();
            // Lato `a`: squadra 0 (o, scambiando, tutte le altre contro la 0).
            let p0 = pts[0];
            let rest = pts[1..k].iter().copied().max().unwrap_or(0);
            let (sa, sb) = if swap { (rest, p0) } else { (p0, rest) };
            if sa > sb {
                wa += 1;
            } else if sb > sa {
                wb += 1;
            }
        }
    }
    (wa, wb)
}

// ---------------------------------------------------------------- Briscola

/// Costo di giocare una carta (si preferisce tenere briscole e carichi).
fn spend_cost(b: &Briscola, c: Card) -> i32 {
    let mut x = briscola::points(c) as i32 * 10;
    if c.suit() == b.trump() {
        x += 40 + briscola::strength(c) as i32 * 8;
    }
    x + briscola::strength(c) as i32
}

/// Difficile: i punti della carta sono già nel valore atteso; qui conta solo il valore di tenerla
/// (briscole alte per le prese future, carichi da non buttare quando si esce).
fn hold_cost(b: &Briscola, c: Card) -> i32 {
    // Pesi tarati col torneo (`examples/torneo.rs`): in 4 conviene risparmiare di più le briscole.
    let (s, t, ts) = if b.n == 4 { (8, 80, 12) } else { (5, 60, 10) };
    let mut x = briscola::strength(c) as i32 * s;
    if c.suit() == b.trump() {
        x += t + briscola::strength(c) as i32 * ts;
    }
    x
}

fn briscola_medio(b: &Briscola, moves: &[Move]) -> Move {
    let t = b.trick_cards();
    if t.is_empty() {
        return best(moves, |m| -spend_cost(b, m.card));
    }
    let lead = t[0].suit();
    let cur_best = t[b.trick_winner_idx()];
    let at_stake: i32 = t.iter().map(|&c| briscola::points(c) as i32).sum();
    best(moves, |m| {
        let wins = briscola::beats(m.card, cur_best, lead, b.trump());
        let pts = at_stake + briscola::points(m.card) as i32;
        if wins && (pts > 0 || m.card.suit() != b.trump()) {
            pts * 10 - spend_cost(b, m.card) / 2
        } else {
            -pts * 10 - spend_cost(b, m.card)
        }
    })
}

fn briscola_hard(b: &Briscola, moves: &[Move]) -> Move {
    let n = b.n as usize;
    let me = b.cur as usize;
    if n == 2 && b.deck.remaining() == 0 {
        return briscola_endgame(b, moves);
    }
    let unseen = FULL.minus(b.hands[me]).minus(b.public());
    let t = b.trick_cards();
    let my_side = side_of(n, me);
    let at_stake: i32 = t.iter().map(|&c| briscola::points(c) as i32).sum();
    let lead_of = |c: Card| if t.is_empty() { c.suit() } else { t[0].suit() };
    best(moves, |m| {
        let lead = lead_of(m.card);
        // Chi vince la presa dopo la mia carta.
        let (mut wcard, mut wside) = (m.card, my_side);
        if !t.is_empty() {
            let wi = b.trick_winner_idx();
            let wc = t[wi];
            let wp = (b.leader as usize + wi) % n;
            if !briscola::beats(m.card, wc, lead, b.trump()) {
                wcard = wc;
                wside = side_of(n, wp);
            }
        }
        // Giocatori che devono ancora rispondere.
        let left = n - t.len() - 1;
        let pts = at_stake + briscola::points(m.card) as i32;
        let u = unseen.len();
        // Probabilità che la presa finisca alla mia squadra (stima: ogni avversario che segue
        // la prende se ha una carta che batte la vincente; il compagno non la rovina).
        let mut p_mine: i32 = if wside == my_side { 1000 } else { 0 };
        for k in 1..=left {
            let q = (me + k) % n;
            let h = b.hands[q].len();
            let beaters = unseen.iter().filter(|&c| briscola::beats(c, wcard, lead, b.trump())).count() as u32;
            let pb = p_any(u, beaters, h) as i32;
            if side_of(n, q) == my_side {
                // Il compagno può salvare una presa persa.
                if wside != my_side {
                    p_mine = p_mine + (1000 - p_mine) * pb / 2000;
                }
            } else {
                p_mine = p_mine * (1000 - pb) / 1000;
            }
        }
        // Punti attesi che gli altri aggiungono: un avversario che vince può caricare; stima piccola.
        let extra = if left > 0 { 4 } else { 0 };
        let ev = (p_mine * (pts + extra) - (1000 - p_mine) * (pts + extra)) / 100;
        ev - hold_cost(b, m.card)
    })
}

fn briscola_endgame(b: &Briscola, moves: &[Move]) -> Move {
    let me = b.cur as usize;
    let mut root = b.clone();
    let opp = 1 - me;
    root.hands[opp] = FULL.minus(b.hands[me]).minus(b.public());
    if root.tlen > 0 {
        root.hands[opp] = root.hands[opp].minus(root.table());
    }
    best(moves, |m| {
        let mut g = root.clone();
        g.play(*m).unwrap();
        minimax_briscola(&g, me)
    })
}

/// Differenza di punti (mia squadra meno l'altra), con gioco perfetto di entrambi.
fn minimax_briscola(g: &Briscola, me: usize) -> i32 {
    if g.over() {
        let (p, _) = g.points();
        return p[me] as i32 - p[1 - me] as i32;
    }
    let turn = g.cur as usize;
    let mine = turn == me;
    let mut bv = if mine { i32::MIN } else { i32::MAX };
    for c in g.hands[turn].iter() {
        let mut x = g.clone();
        x.play(Move::place(c)).unwrap();
        let v = minimax_briscola(&x, me);
        bv = if mine { bv.max(v) } else { bv.min(v) };
    }
    bv
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameKind;

    #[test]
    fn probability_helper() {
        assert_eq!(p_any(10, 0, 3), 0);
        assert_eq!(p_any(10, 10, 1), 1000);
        // Una carta su 10, mano di 1: 10%.
        assert_eq!(p_any(10, 1, 1), 100);
        assert!(p_any(30, 4, 3) > 300 && p_any(30, 4, 3) < 400);
    }

    #[test]
    fn hard_takes_settebello_and_scopa() {
        use crate::card::Suit::*;
        let mut r = Rng::new(1);
        let mut p = Presa::new(Variant::Scopa, 2, 1, &mut r);
        // Mano: 7 di coppe e 5 di spade; tavolo: settebello e 2+3 di bastoni.
        p.hands[0] = CardSet::one(Card::new(Coppe, 7)).union(CardSet::one(Card::new(Spade, 5)));
        p.table = CardSet::one(Card::new(Denari, 7)).union(CardSet::one(Card::new(Bastoni, 2))).union(CardSet::one(Card::new(Bastoni, 3)));
        p.cur = 0;
        let g = Game::Presa(p.clone());
        let m = choose(&g, Level::Difficile, &mut r);
        assert_eq!(m.card, Card::new(Coppe, 7));
        assert!(m.take.contains(Card::new(Denari, 7)));
        // Con un 5 sul tavolo da solo: il 5 fa scopa.
        p.table = CardSet::one(Card::new(Denari, 5));
        let m = choose(&Game::Presa(p), Level::Difficile, &mut r);
        assert_eq!(m.card, Card::new(Spade, 5));
    }

    #[test]
    fn hard_avoids_leaving_easy_scopa() {
        use crate::card::Suit::*;
        let mut r = Rng::new(2);
        let mut p = Presa::new(Variant::Scopa, 2, 1, &mut r);
        p.cur = 0;
        // Tavolo: un 3. Mano: un re (lascerebbe 3+10=13, nessuna scopa) e un 4 (lascerebbe 7: scopa facile).
        p.hands[0] = CardSet::one(Card::new(Coppe, 10)).union(CardSet::one(Card::new(Spade, 4)));
        p.table = CardSet::one(Card::new(Bastoni, 3));
        let m = choose(&Game::Presa(p), Level::Difficile, &mut r);
        assert_eq!(m.card, Card::new(Coppe, 10));
    }

    #[test]
    fn briscola_hard_takes_carico_cheaply() {
        use crate::card::Suit::*;
        let mut r = Rng::new(3);
        let mut b = Briscola::new(2, 0, &mut r);
        b.trump_card = Card::new(Bastoni, 6);
        // L'avversario esce con l'asso di coppe: lo prendo con la briscola più bassa, non con l'asso di briscola.
        b.leader = 1;
        b.cur = 1;
        b.hands[1] = CardSet::one(Card::new(Coppe, 1)).union(b.hands[1].minus(b.hands[1]).union(CardSet::one(Card::new(Spade, 2))));
        b.hands[0] = CardSet::one(Card::new(Bastoni, 2)).union(CardSet::one(Card::new(Bastoni, 1))).union(CardSet::one(Card::new(Denari, 4)));
        b.play(Move::place(Card::new(Coppe, 1))).unwrap();
        let m = choose(&Game::Briscola(b), Level::Difficile, &mut r);
        assert_eq!(m.card, Card::new(Bastoni, 2));
    }

    /// Su molte mani con seme fisso il livello alto vince più del basso, in ogni gioco.
    #[test]
    fn higher_level_wins_more() {
        let cases = [
            (GameKind::Scopa, 2, 120),
            (GameKind::Scopa, 3, 80),
            (GameKind::Scopa, 4, 80),
            (GameKind::Scopone, 4, 60),
            (GameKind::AssoPigliaTutto, 2, 120),
            (GameKind::Briscola, 2, 120),
            (GameKind::Briscola, 4, 80),
        ];
        for (kind, n, hands) in cases {
            let (h, e) = duel(kind, n, Level::Difficile, Level::Facile, hands);
            assert!(h > e * 2, "{} a {n}: difficile {h} contro facile {e}", kind.name());
            let (m, e) = duel(kind, n, Level::Medio, Level::Facile, hands);
            assert!(m > e * 2, "{} a {n}: medio {m} contro facile {e}", kind.name());
        }
    }

    #[test]
    fn hard_beats_medium() {
        for (kind, n) in [(GameKind::Scopa, 2), (GameKind::Scopone, 4), (GameKind::AssoPigliaTutto, 2), (GameKind::Briscola, 2), (GameKind::Briscola, 4)] {
            let (h, m) = duel(kind, n, Level::Difficile, Level::Medio, 250);
            assert!(h * 10 > m * 11, "{} a {n}: difficile {h} contro medio {m}", kind.name());
        }
    }
}
