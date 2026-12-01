//! Host: partita da terminale contro l'IA, o simulazione di sole IA.
//!
//!   napoletane [gioco] [giocatori] [livello] [seme]      gioca (tu sei il giocatore 1)
//!   napoletane sim [gioco] [giocatori] [livello] [seme]  sole IA
//!
//! gioco: scopa | scopone | briscola | asso; livello: facile | medio | difficile.

use napoletane::ai::Level;
use napoletane::game::{Config, GameKind};
use napoletane::session::{Need, Seat, Session};
use napoletane::{Card, CardSet, Event, MoveList, Rules};
use std::io::{self, BufRead, Write};

fn card(c: Card) -> String {
    format!("{} di {}", c.rank_name(), c.suit().name())
}

fn set(s: CardSet) -> String {
    s.iter().map(card).collect::<Vec<_>>().join(", ")
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let sim = args.first().is_some_and(|a| a == "sim");
    if sim {
        args.remove(0);
    }
    let kind = match args.first().map(String::as_str) {
        Some("scopone") => GameKind::Scopone,
        Some("briscola") => GameKind::Briscola,
        Some("asso") => GameKind::AssoPigliaTutto,
        _ => GameKind::Scopa,
    };
    let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(2);
    let level = match args.get(2).map(String::as_str) {
        Some("facile") => Level::Facile,
        Some("medio") => Level::Medio,
        _ => Level::Difficile,
    };
    let seed: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(7);
    let cfg = Config::new(kind, n, seed);
    let mut seats = [Seat::Ai(level); 4];
    if !sim {
        seats[0] = Seat::Human;
    }
    let mut s = Session::new(cfg, seats);
    println!("{} a {} giocatori, IA {}, seme {}", kind.name(), cfg.players, level.name(), seed);
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        match s.need() {
            Need::Ai(p) => {
                let (m, ev) = s.step_ai().unwrap();
                describe(p as usize, m.card, ev);
            }
            Need::Human(p) => {
                let g = &s.m.game;
                println!("\nTavolo: {}", if g.table().is_empty() { "vuoto".into() } else { set(g.table()) });
                let mut l = MoveList::new();
                g.legal(&mut l);
                for (i, m) in l.as_slice().iter().enumerate() {
                    let take = if m.take.is_empty() { String::new() } else { format!(" prende {}", set(m.take)) };
                    println!("  {}) {}{}", i + 1, card(m.card), take);
                }
                print!("La tua mossa: ");
                io::stdout().flush().ok();
                let Some(Ok(line)) = lines.next() else { return };
                let Some(m) = line.trim().parse::<usize>().ok().and_then(|i| l.as_slice().get(i.wrapping_sub(1)).copied()) else {
                    println!("numero non valido");
                    continue;
                };
                let ev = s.play_human(m).unwrap();
                describe(p as usize, m.card, ev);
            }
            Need::Summary | Need::Finished => {
                let (pts, k) = s.m.game.hand_points();
                println!("\nFine mano {}: punti {:?}, partita {:?}", s.m.hand_no, &pts[..k], &s.m.scores[..k]);
                if s.need() == Need::Finished {
                    println!("Vince la squadra {}", s.m.winner().unwrap() + 1);
                    return;
                }
                s.confirm();
            }
            Need::Cover(_) | Need::Remote(_) => unreachable!("un solo umano, nessuna rete"),
        }
    }
}

fn describe(p: usize, c: Card, ev: Event) {
    match ev {
        Event::Placed { .. } | Event::TrickCard { .. } => println!("G{} cala {}", p + 1, card(c)),
        Event::Captured { take, scopa, all, .. } => {
            let extra = if scopa { "  SCOPA!" } else if all { "  (asso piglia tutto)" } else { "" };
            println!("G{} con {} prende {}{}", p + 1, card(c), set(take), extra)
        }
        Event::TrickWon { winner, points, .. } => println!("G{} cala {}: presa a G{} ({} punti)", p + 1, card(c), winner + 1, points),
    }
}
