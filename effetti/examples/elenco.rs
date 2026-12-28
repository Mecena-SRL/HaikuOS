//! Gli effetti di una famiglia, `sigla|nome` per riga: `pacchi.sh` ne fa la carta d'identità di Audio Unit.
fn main() {
    let f = std::env::args().nth(1).unwrap_or_default();
    for i in prisma::audio::fx::EFFECTS.iter().filter(|i| diapason::famiglia(i) == f) {
        println!("{:o<4.4}|{}", i.id, i.name);
    }
}
