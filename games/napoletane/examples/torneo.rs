//! Torneo fra livelli di IA: `cargo run --release --example torneo [mani]`.
use napoletane::ai::{duel, LEVELS};
use napoletane::game::GameKind;

fn main() {
    let hands: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(200);
    for (kind, n) in [(GameKind::Scopa, 2), (GameKind::Scopa, 3), (GameKind::Scopa, 4), (GameKind::Scopone, 4), (GameKind::AssoPigliaTutto, 2), (GameKind::Briscola, 2), (GameKind::Briscola, 4)] {
        for (i, &a) in LEVELS.iter().enumerate() {
            for &b in &LEVELS[..i] {
                let (wa, wb) = duel(kind, n, a, b, hands);
                println!("{:<18} {}g  {:<9} {:>4}  -  {:>4} {}", kind.name(), n, a.name(), wa, wb, b.name());
            }
        }
    }
}
