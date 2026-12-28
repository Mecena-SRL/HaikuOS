//! Gli effetti di una famiglia, `sigla|nome` per riga: `pacchi.sh` ne fa la carta d'identità di Audio Unit.
//! Con «nomi», come si chiamano dentro tutti quanti.
fn main() {
    let f = std::env::args().nth(1).unwrap_or_default();
    for i in prisma::audio::fx::EFFECTS {
        if f == "nomi" {
            println!("{}", i.id);
        } else if diapason::famiglia(i) == f {
            println!("{:o<4.4}|{}", i.id, i.name);
        }
    }
}
