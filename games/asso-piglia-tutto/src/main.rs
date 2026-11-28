//! Host: `asso-piglia-tutto [n] [seme]` gioca una partita di sole IA e stampa il risultato.

use asso_piglia_tutto::{Event, Game};
use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4);
    let seed: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(7);
    let Some(mut g) = Game::new(n, seed) else {
        eprintln!("uso: asso-piglia-tutto [2-4] [seme]");
        return;
    };
    while !g.over() {
        let p = g.cur;
        if let Some(Event::Took(k)) = g.ai_turn() {
            println!("giocatore {p} prende {k} carte");
        }
    }
    for p in 0..n {
        println!("giocatore {p}: {} carte", g.won[p]);
    }
    let (w, k) = g.winners();
    let names: Vec<String> = w[..k].iter().map(|p| p.to_string()).collect();
    println!("vincitori: {}", names.join(", "));
}
