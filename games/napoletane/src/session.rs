//! Sessione di gioco al tavolo: chi siede dove (umano, IA, giocatore remoto), di chi è il turno,
//! quali carte si possono mostrare. Gestisce il gioco locale a turni ("passa il dispositivo"):
//! con due o più umani sullo stesso schermo, prima di ogni turno umano le carte restano coperte
//! finché il nuovo giocatore non conferma di avere il dispositivo.

use crate::ai::{self, Level};
use crate::card::{CardSet, Rng};
use crate::game::{Config, Match};
use crate::rules::{Event, Move, PlayError, Rules, MAX_PLAYERS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    /// Giocatore umano su questo dispositivo.
    Human,
    Ai(Level),
    /// Giocatore su un altro dispositivo (le sue mosse arrivano dalla rete).
    Remote,
}

/// Cosa aspetta la sessione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Schermata coperta: passare il dispositivo al giocatore indicato e confermare.
    Cover(u8),
    /// Turno di un umano su questo dispositivo.
    Human(u8),
    Ai(u8),
    Remote(u8),
    /// Mano finita: riepilogo, poi conferma per la mano successiva.
    Summary,
    /// Partita finita.
    Finished,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub m: Match,
    pub seats: [Seat; MAX_PLAYERS],
    /// Giocatore di cui si vedono le carte (`None`: tutte coperte).
    pub viewer: Option<u8>,
    /// Schermata coperta in attesa di conferma.
    covered: bool,
    pub rng: Rng,
    /// Ultimo evento (per animazioni e registro).
    pub last: Option<Event>,
}

impl Session {
    pub fn new(cfg: Config, seats: [Seat; MAX_PLAYERS]) -> Session {
        let m = Match::new(cfg);
        let mut s = Session { m, seats, viewer: None, covered: false, rng: Rng::new(cfg.seed ^ 0x5EED_0A11), last: None };
        s.viewer = s.single_human();
        s.update_cover();
        s
    }

    pub fn players(&self) -> usize {
        self.m.cfg.players as usize
    }

    /// Umani su questo dispositivo.
    pub fn humans(&self) -> usize {
        self.seats[..self.players()].iter().filter(|s| **s == Seat::Human).count()
    }

    fn single_human(&self) -> Option<u8> {
        if self.humans() == 1 {
            self.seats[..self.players()].iter().position(|s| *s == Seat::Human).map(|p| p as u8)
        } else {
            None
        }
    }

    /// Con più umani, il turno di un umano diverso da chi guarda richiede di coprire le carte.
    fn update_cover(&mut self) {
        if self.m.game.over() {
            self.covered = false;
            return;
        }
        let p = self.m.game.current();
        if self.humans() >= 2 && self.seats[p] == Seat::Human && self.viewer != Some(p as u8) {
            self.covered = true;
            self.viewer = None;
        }
    }

    pub fn need(&self) -> Need {
        if self.m.game.over() {
            return if self.m.finished() { Need::Finished } else { Need::Summary };
        }
        let p = self.m.game.current() as u8;
        if self.covered {
            return Need::Cover(p);
        }
        match self.seats[p as usize] {
            Seat::Human => Need::Human(p),
            Seat::Ai(_) => Need::Ai(p),
            Seat::Remote => Need::Remote(p),
        }
    }

    /// Mano visibile del giocatore `p` su questo schermo, `None` se coperta.
    pub fn visible_hand(&self, p: usize) -> Option<CardSet> {
        if self.covered {
            return None;
        }
        if self.viewer == Some(p as u8) {
            Some(self.m.game.hand(p))
        } else {
            None
        }
    }

    /// Conferma: scopre le carte dopo il passaggio del dispositivo, o passa alla mano successiva.
    pub fn confirm(&mut self) -> bool {
        match self.need() {
            Need::Cover(p) => {
                self.covered = false;
                self.viewer = Some(p);
                true
            }
            Need::Summary => {
                self.m.next_hand();
                self.last = None;
                if self.humans() >= 2 {
                    self.viewer = None;
                }
                self.update_cover();
                true
            }
            _ => false,
        }
    }

    fn apply(&mut self, m: Move) -> Result<Event, PlayError> {
        let ev = self.m.play(m)?;
        self.last = Some(ev);
        self.update_cover();
        Ok(ev)
    }

    /// Mossa dell'umano di turno.
    pub fn play_human(&mut self, m: Move) -> Result<Event, PlayError> {
        match self.need() {
            Need::Human(_) => self.apply(m),
            _ => Err(PlayError::NotInHand),
        }
    }

    /// Mossa dell'IA di turno, se tocca a lei.
    pub fn step_ai(&mut self) -> Option<(Move, Event)> {
        let Need::Ai(p) = self.need() else { return None };
        let Seat::Ai(level) = self.seats[p as usize] else { return None };
        let m = ai::choose(&self.m.game, level, &mut self.rng);
        let ev = self.apply(m).ok()?;
        Some((m, ev))
    }

    /// Mossa arrivata dalla rete per un giocatore remoto.
    pub fn play_remote(&mut self, m: Move) -> Result<Event, PlayError> {
        match self.need() {
            Need::Remote(_) => self.apply(m),
            _ => Err(PlayError::NotInHand),
        }
    }

    /// Fa giocare le IA finché non serve un umano, la rete o una conferma. Ritorna le mosse fatte.
    pub fn run_ai(&mut self) -> usize {
        let mut k = 0;
        while self.step_ai().is_some() {
            k += 1;
        }
        k
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameKind;
    use crate::rules::MoveList;

    fn first_legal(s: &Session) -> Move {
        let mut l = MoveList::new();
        s.m.game.legal(&mut l);
        l.as_slice()[0]
    }

    #[test]
    fn single_human_sees_only_own_hand() {
        let cfg = Config::new(GameKind::Scopa, 2, 3);
        let mut s = Session::new(cfg, [Seat::Human, Seat::Ai(Level::Medio), Seat::Human, Seat::Human]);
        assert_eq!(s.viewer, Some(0));
        assert!(s.visible_hand(0).is_some());
        assert!(s.visible_hand(1).is_none());
        // Il mazziere è il giocatore 1: tocca allo 0, nessuna copertura.
        assert_eq!(s.need(), Need::Human(0));
        s.play_human(first_legal(&s)).unwrap();
        assert_eq!(s.need(), Need::Ai(1));
        assert!(s.play_human(first_legal(&s)).is_err(), "non è il turno dell'umano");
        assert_eq!(s.run_ai(), 1);
        assert_eq!(s.need(), Need::Human(0));
    }

    #[test]
    fn pass_and_play_covers_between_humans() {
        let cfg = Config::new(GameKind::Briscola, 4, 5);
        let mut s = Session::new(cfg, [Seat::Human, Seat::Ai(Level::Facile), Seat::Human, Seat::Ai(Level::Facile)]);
        // Prima del primo turno umano: coperto, nessuna mano visibile.
        assert_eq!(s.need(), Need::Cover(0));
        assert!((0..4).all(|p| s.visible_hand(p).is_none()));
        assert!(s.play_human(first_legal(&s)).is_err());
        assert!(s.confirm());
        assert_eq!(s.need(), Need::Human(0));
        assert!(s.visible_hand(0).is_some() && s.visible_hand(2).is_none());
        s.play_human(first_legal(&s)).unwrap();
        s.run_ai();
        // Tocca al giocatore 2: di nuovo coperto, la mano dello 0 non si vede più.
        assert_eq!(s.need(), Need::Cover(2));
        assert!(s.visible_hand(0).is_none());
        s.confirm();
        assert!(s.visible_hand(2).is_some() && s.visible_hand(0).is_none());
    }

    #[test]
    fn whole_match_with_two_humans() {
        let cfg = Config::new(GameKind::Scopa, 2, 11);
        let mut s = Session::new(cfg, [Seat::Human, Seat::Human, Seat::Human, Seat::Human]);
        let mut covers = 0;
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 10_000);
            match s.need() {
                Need::Cover(p) => {
                    covers += 1;
                    assert!(s.visible_hand(p as usize).is_none());
                    s.confirm();
                }
                Need::Human(p) => {
                    assert!(s.visible_hand(p as usize).is_some());
                    assert!(s.visible_hand(1 - p as usize).is_none());
                    s.play_human(first_legal(&s)).unwrap();
                }
                Need::Summary => {
                    s.confirm();
                }
                Need::Finished => break,
                n => panic!("inatteso {n:?}"),
            }
        }
        assert!(covers > 30, "a ogni turno si passa il dispositivo");
        assert!(s.m.winner().is_some());
    }
}
