//! `cargo run --release --example conv -- ingresso uscita`: rilegge un foglio e lo riscrive.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let b = haiku_griglia::file::read(&a[1], &std::fs::read(&a[1]).unwrap()).expect("illeggibile");
    if a[2].ends_with(".txt") {
        for (i, s) in b.sheets.iter().enumerate() {
            println!("== {}", s.name);
            for (&(r, c), cell) in &s.cells {
                println!("{} {:?} -> {:?}", haiku_griglia::formula::cell_name(r, c), &*cell.input, b.shown(i, r, c, false));
            }
        }
    } else {
        std::fs::write(&a[2], haiku_griglia::file::write(&b, &a[2]).unwrap()).unwrap();
    }
}
