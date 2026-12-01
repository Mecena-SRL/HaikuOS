//! Motore regole comune: ogni gioco è "cala una carta e, se previsto, scegli la presa".
//! La stessa `Move` serve per Scopa, Scopone, Asso piglia tutto e Briscola (dove `take` è vuoto),
//! quindi IA, rete e interfaccia non dipendono dal gioco.

use crate::card::{Card, CardSet};

/// Al massimo 4 giocatori.
pub const MAX_PLAYERS: usize = 4;
/// Capacità della lista di mosse. Le prese per somma oltre questo numero sono scartate (mai visto in pratica).
pub const MAX_MOVES: usize = 128;

/// Una mossa: la carta calata e le carte prese dal tavolo (vuoto se non prende).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct Move {
    pub card: Card,
    pub take: CardSet,
}

impl Move {
    pub const fn place(card: Card) -> Move {
        Move { card, take: CardSet::EMPTY }
    }
}

/// Lista di mosse a capacità fissa.
#[derive(Clone)]
pub struct MoveList {
    buf: [Move; MAX_MOVES],
    len: usize,
}

impl Default for MoveList {
    fn default() -> Self {
        Self::new()
    }
}

impl MoveList {
    pub const fn new() -> MoveList {
        MoveList { buf: [Move { card: Card(0), take: CardSet::EMPTY }; MAX_MOVES], len: 0 }
    }
    pub fn clear(&mut self) {
        self.len = 0;
    }
    pub fn push(&mut self, m: Move) -> bool {
        if self.len == MAX_MOVES {
            return false;
        }
        self.buf[self.len] = m;
        self.len += 1;
        true
    }
    pub fn as_slice(&self) -> &[Move] {
        &self.buf[..self.len]
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn contains(&self, m: &Move) -> bool {
        self.as_slice().contains(m)
    }
    /// Mosse che calano la carta `c`.
    pub fn with_card(&self, c: Card) -> impl Iterator<Item = &Move> {
        self.as_slice().iter().filter(move |m| m.card == c)
    }
}

/// Mossa rifiutata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayError {
    /// La mano è finita.
    Over,
    /// La carta non è nella mano del giocatore di turno.
    NotInHand,
    /// La presa indicata non è consentita dalle regole.
    BadTake,
}

/// Cosa è successo dopo una mossa valida (per animazioni, rete e registro).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Carta lasciata sul tavolo, senza presa.
    Placed { player: u8, card: Card },
    /// Presa dal tavolo. `scopa`: il tavolo è stato svuotato e vale un punto. `all`: presa dell'asso piglia tutto.
    Captured { player: u8, card: Card, take: CardSet, scopa: bool, all: bool },
    /// Briscola: carta posata nella presa in corso.
    TrickCard { player: u8, card: Card },
    /// Briscola: presa completata. `cards` va a `winner`, che vale `points`.
    TrickWon { player: u8, card: Card, winner: u8, cards: CardSet, points: u8 },
}

impl Event {
    pub fn player(&self) -> u8 {
        match *self {
            Event::Placed { player, .. }
            | Event::Captured { player, .. }
            | Event::TrickCard { player, .. }
            | Event::TrickWon { player, .. } => player,
        }
    }
    pub fn card(&self) -> Card {
        match *self {
            Event::Placed { card, .. }
            | Event::Captured { card, .. }
            | Event::TrickCard { card, .. }
            | Event::TrickWon { card, .. } => card,
        }
    }
}

/// Squadre: con 4 giocatori si gioca in coppia (0 e 2 contro 1 e 3), altrimenti ognuno per sé.
pub const fn sides(n: usize) -> usize {
    if n == 4 {
        2
    } else {
        n
    }
}

pub const fn side_of(n: usize, p: usize) -> usize {
    if n == 4 {
        p % 2
    } else {
        p
    }
}

/// Interfaccia comune di una mano (smazzata) di qualunque gioco.
pub trait Rules {
    fn players(&self) -> usize;
    /// Giocatore di turno.
    fn current(&self) -> usize;
    fn hand(&self, p: usize) -> CardSet;
    /// Carte scoperte in mezzo: il tavolo (giochi di presa) o la presa in corso (Briscola).
    fn table(&self) -> CardSet;
    /// Carte ancora nel mazzo.
    fn stock(&self) -> usize;
    /// Mosse consentite al giocatore di turno.
    fn legal(&self, out: &mut MoveList);
    fn play(&mut self, m: Move) -> Result<Event, PlayError>;
    fn over(&self) -> bool;
    /// Tutte le carte già viste da tutti: prese, tavolo, carte giocate, briscola scoperta.
    fn public(&self) -> CardSet;
    /// Contatore delle distribuzioni (cresce a ogni nuova distribuzione: l'interfaccia la anima).
    fn deals(&self) -> u8;
    fn sides(&self) -> usize {
        sides(self.players())
    }
    fn side_of(&self, p: usize) -> usize {
        side_of(self.players(), p)
    }
}
