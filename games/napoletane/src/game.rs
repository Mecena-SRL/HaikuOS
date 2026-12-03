//! Gioco scelto, mano corrente e partita (più mani fino al punteggio obiettivo).

use crate::briscola::Briscola;
use crate::card::{CardSet, Rng};
use crate::presa::{Presa, SideScore, Variant};
use crate::rules::{sides, Event, Move, MoveList, PlayError, Rules, MAX_PLAYERS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameKind {
    Scopa = 0,
    Scopone = 1,
    Briscola = 2,
    AssoPigliaTutto = 3,
}

pub const KINDS: [GameKind; 4] = [GameKind::Scopa, GameKind::Scopone, GameKind::Briscola, GameKind::AssoPigliaTutto];

impl GameKind {
    pub const fn from_index(i: u8) -> Option<GameKind> {
        match i {
            0 => Some(GameKind::Scopa),
            1 => Some(GameKind::Scopone),
            2 => Some(GameKind::Briscola),
            3 => Some(GameKind::AssoPigliaTutto),
            _ => None,
        }
    }
    pub const fn name(self) -> &'static str {
        match self {
            GameKind::Scopa => "Scopa",
            GameKind::Scopone => "Scopone",
            GameKind::Briscola => "Briscola",
            GameKind::AssoPigliaTutto => "Asso piglia tutto",
        }
    }
    pub const fn players_ok(self, n: usize) -> bool {
        match self {
            GameKind::Scopa | GameKind::AssoPigliaTutto => n >= 2 && n <= 4,
            GameKind::Scopone => n == 4,
            GameKind::Briscola => n == 2 || n == 4,
        }
    }
    /// Numero di giocatori valido più vicino a `n`.
    pub fn fit_players(self, n: usize) -> usize {
        match self {
            GameKind::Scopone => 4,
            GameKind::Briscola if n <= 3 => 2,
            GameKind::Briscola => 4,
            _ => n.clamp(2, 4),
        }
    }
    /// Punti per vincere la partita. Briscola: mani vinte.
    pub const fn target(self) -> u16 {
        match self {
            GameKind::Scopa | GameKind::AssoPigliaTutto => 11,
            GameKind::Scopone => 21,
            GameKind::Briscola => 2,
        }
    }
    const fn variant(self) -> Variant {
        match self {
            GameKind::Scopone => Variant::Scopone,
            GameKind::AssoPigliaTutto => Variant::AssoPigliaTutto,
            _ => Variant::Scopa,
        }
    }
}

/// Una mano di qualunque gioco.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Game {
    Presa(Presa),
    Briscola(Briscola),
}

macro_rules! each {
    ($s:expr, $g:ident => $e:expr) => {
        match $s {
            Game::Presa($g) => $e,
            Game::Briscola($g) => $e,
        }
    };
}

impl Game {
    pub fn new(kind: GameKind, n: usize, dealer: usize, rng: &mut Rng) -> Game {
        match kind {
            GameKind::Briscola => Game::Briscola(Briscola::new(n, dealer, rng)),
            k => Game::Presa(Presa::new(k.variant(), n, dealer, rng)),
        }
    }
    pub fn kind(&self) -> GameKind {
        match self {
            Game::Briscola(_) => GameKind::Briscola,
            Game::Presa(p) => match p.variant {
                Variant::Scopa => GameKind::Scopa,
                Variant::Scopone => GameKind::Scopone,
                Variant::AssoPigliaTutto => GameKind::AssoPigliaTutto,
            },
        }
    }
    /// Punti di questa mano per squadra (Presa: conteggio; Briscola: 1 alla squadra vincente).
    pub fn hand_points(&self) -> ([u16; MAX_PLAYERS], usize) {
        let mut out = [0u16; MAX_PLAYERS];
        match self {
            Game::Presa(p) => {
                let (s, k) = p.score();
                for i in 0..k {
                    out[i] = s[i].total as u16;
                }
                (out, k)
            }
            Game::Briscola(b) => {
                if let Some(w) = b.winner() {
                    out[w] = 1;
                }
                (out, 2)
            }
        }
    }
    /// Riepilogo di fine mano per l'interfaccia.
    pub fn summary(&self) -> Summary {
        match self {
            Game::Presa(p) => {
                let (s, k) = p.score();
                Summary::Presa(s, k as u8)
            }
            Game::Briscola(b) => {
                let (p, _) = b.points();
                Summary::Briscola([p[0], p[1]])
            }
        }
    }
}

/// Riepilogo di una mano.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Summary {
    Presa([SideScore; MAX_PLAYERS], u8),
    Briscola([u32; 2]),
}

impl Rules for Game {
    fn players(&self) -> usize {
        each!(self, g => g.players())
    }
    fn current(&self) -> usize {
        each!(self, g => g.current())
    }
    fn hand(&self, p: usize) -> CardSet {
        each!(self, g => g.hand(p))
    }
    fn table(&self) -> CardSet {
        each!(self, g => g.table())
    }
    fn stock(&self) -> usize {
        each!(self, g => g.stock())
    }
    fn legal(&self, out: &mut MoveList) {
        each!(self, g => g.legal(out))
    }
    fn play(&mut self, m: Move) -> Result<Event, PlayError> {
        each!(self, g => g.play(m))
    }
    fn over(&self) -> bool {
        each!(self, g => g.over())
    }
    fn public(&self) -> CardSet {
        each!(self, g => g.public())
    }
    fn deals(&self) -> u8 {
        each!(self, g => g.deals())
    }
}

/// Configurazione di una partita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub kind: GameKind,
    pub players: u8,
    /// Punti (o mani, per la Briscola) per vincere.
    pub target: u16,
    pub seed: u32,
}

impl Config {
    pub fn new(kind: GameKind, players: usize, seed: u32) -> Config {
        Config { kind, players: kind.fit_players(players) as u8, target: kind.target(), seed }
    }
}

/// Partita: mani successive, mazziere a rotazione, punteggio cumulato per squadra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub cfg: Config,
    pub rng: Rng,
    pub scores: [u16; MAX_PLAYERS],
    /// Numero della mano corrente (da 1).
    pub hand_no: u16,
    pub dealer: u8,
    pub game: Game,
    /// I punti della mano corrente sono già stati sommati.
    pub counted: bool,
}

impl Match {
    pub fn new(cfg: Config) -> Match {
        assert!(cfg.kind.players_ok(cfg.players as usize));
        let mut rng = Rng::new(cfg.seed);
        let n = cfg.players as usize;
        let dealer = n - 1;
        let game = Game::new(cfg.kind, n, dealer, &mut rng);
        Match { cfg, rng, scores: [0; MAX_PLAYERS], hand_no: 1, dealer: dealer as u8, game, counted: false }
    }

    pub fn sides(&self) -> usize {
        sides(self.cfg.players as usize)
    }

    /// Somma i punti della mano finita (una volta sola). Ritorna `true` se l'ha fatto ora.
    pub fn close_hand(&mut self) -> bool {
        if !self.game.over() || self.counted {
            return false;
        }
        let (pts, k) = self.game.hand_points();
        for i in 0..k {
            self.scores[i] += pts[i];
        }
        self.counted = true;
        true
    }

    /// Squadra vincitrice: ha raggiunto l'obiettivo ed è l'unica in testa. Pari in testa: si gioca ancora.
    pub fn winner(&self) -> Option<usize> {
        if !self.counted {
            return None;
        }
        let k = self.sides();
        let s = &self.scores[..k];
        let max = *s.iter().max()?;
        if max < self.cfg.target || s.iter().filter(|&&x| x == max).count() > 1 {
            return None;
        }
        s.iter().position(|&x| x == max)
    }

    pub fn finished(&self) -> bool {
        self.winner().is_some()
    }

    /// Nuova mano (dopo `close_hand`, se la partita non è finita).
    pub fn next_hand(&mut self) -> bool {
        if !self.counted || self.finished() {
            return false;
        }
        let n = self.cfg.players as usize;
        self.dealer = ((self.dealer as usize + 1) % n) as u8;
        self.game = Game::new(self.cfg.kind, n, self.dealer as usize, &mut self.rng);
        self.hand_no += 1;
        self.counted = false;
        true
    }

    /// Gioca una mossa e, se la mano finisce, somma i punti.
    pub fn play(&mut self, m: Move) -> Result<Event, PlayError> {
        let ev = self.game.play(m)?;
        self.close_hand();
        Ok(ev)
    }

    /// Impronta dello stato (FNV-1a su mani, tavolo, prese, turno, punteggi): uguale su tutti i dispositivi
    /// se lo stato condiviso è allineato.
    pub fn digest(&self) -> u32 {
        let mut h: u32 = 0x811C_9DC5;
        let mut eat = |x: u64| {
            for b in x.to_le_bytes() {
                h ^= b as u32;
                h = h.wrapping_mul(0x0100_0193);
            }
        };
        let g = &self.game;
        for p in 0..g.players() {
            eat(g.hand(p).0);
        }
        eat(g.table().0);
        eat(g.public().0);
        eat(g.current() as u64 | (g.stock() as u64) << 8 | (self.hand_no as u64) << 16);
        for s in &self.scores {
            eat(*s as u64);
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random_match(cfg: Config) -> Match {
        let mut m = Match::new(cfg);
        let mut r = Rng::new(cfg.seed ^ 0xABCD);
        let mut l = MoveList::new();
        let mut hands = 0;
        while !m.finished() {
            while !m.game.over() {
                m.game.legal(&mut l);
                let mv = l.as_slice()[r.below(l.len() as u32) as usize];
                m.play(mv).unwrap();
            }
            hands += 1;
            assert!(hands < 200);
            if !m.finished() {
                assert!(m.next_hand());
            }
        }
        m
    }

    #[test]
    fn matches_reach_target() {
        for kind in KINDS {
            for n in 2..=4 {
                if !kind.players_ok(n) {
                    continue;
                }
                for seed in 1..6 {
                    let m = random_match(Config::new(kind, n, seed));
                    let w = m.winner().unwrap();
                    assert!(m.scores[w] >= m.cfg.target);
                }
            }
        }
    }

    #[test]
    fn same_seed_same_match() {
        let a = random_match(Config::new(GameKind::Scopa, 3, 42));
        let b = random_match(Config::new(GameKind::Scopa, 3, 42));
        assert_eq!(a, b);
        assert_eq!(a.digest(), b.digest());
    }

    #[test]
    fn fit_players() {
        assert_eq!(Config::new(GameKind::Briscola, 3, 1).players, 2);
        assert_eq!(Config::new(GameKind::Scopone, 2, 1).players, 4);
        assert_eq!(Config::new(GameKind::Scopa, 9, 1).players, 4);
    }
}
