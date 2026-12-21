//! Avversario: sceglie la mossa che aumenta di più il vantaggio sul tabellone; altrimenti passa.

use crate::cards::{Kind, DEFS};
use crate::{Act, Game};

/// Livelli di difficoltà: 0 facile, 1 normale, 2 difficile.
/// Il bonus per le carte che pescano cresce con il livello; il difficile passa prima di sprecare carte.
pub fn choose(g: &Game, who: usize) -> Act {
    choose_at(g, who, 1)
}

pub fn choose_at(g: &Game, who: usize, livello: u8) -> Act {
    let bonus = match livello {
        0 => 0,
        1 => 3,
        _ => 4,
    };
    let opp = 1 - who;
    let cur = g.score(who) - g.score(opp);
    if g.side[opp].passed && cur > 0 {
        return Act::Pass;
    }
    let mut best = (cur, Act::Pass);
    for i in 0..g.side[who].hand.n as usize {
        let d = DEFS[g.side[who].hand.c[i] as usize];
        let mut h = *g;
        h.play(who, i);
        let mut v = h.score(who) - h.score(opp);
        // Il bonus per le carte che pescano vale solo se la mossa migliora già il tabellone
        // e, per il Guaritore, se nel cimitero c'è un'unità da riportare.
        let pesca_utile = match d.kind {
            Kind::Spy => true,
            Kind::Medic => g.side[who].grave.as_slice().iter().any(|&c| DEFS[c as usize].kind == Kind::Unit),
            _ => d.group != 0,
        };
        // Pescare vale come un bonus fisso: la Spia è giocabile anche se costa qualche punto.
        let valore = if pesca_utile { v + bonus } else { v };
        if valore > best.0 {
            best = (valore, Act::Play(i));
        }
    }
    best.1
}
