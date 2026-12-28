//! `cargo run --example leggi -- file…`: che cosa entra e che cosa no.
fn main() {
    for f in std::env::args().skip(1) {
        let byte = match std::fs::read(&f) {
            Ok(b) => b,
            Err(e) => {
                println!("{f}: {e}");
                continue;
            }
        };
        match haiku_scambio::leggi(&f, &byte, None) {
            Err(e) => println!("{f}: {e:?}"),
            Ok(l) => {
                println!("{f}: {:?}, {} pezzi", l.formato, l.resoconto.pezzi);
                for v in l.resoconto.voci {
                    println!("  {:?} ×{}: {} ({})", v.sorte, v.quante, v.cosa, v.dove);
                }
            }
        }
    }
}
