//! I nomi delle funzioni di Windows che `src/win.rs` sa fare, letti dai rami del suo `match`: li usa
//! `GetProcAddress`, che deve dire di no a quelle che mancano.
fn main() {
    println!("cargo:rerun-if-changed=src/win.rs");
    let src = std::fs::read_to_string("src/win.rs").expect("src/win.rs");
    let body = src.split_once("match name.as_str() {").expect("match delle funzioni").1;
    let arms = body.lines().filter(|l| l.starts_with("            \"") && l.contains("=>"));
    let mut names: Vec<&str> = arms.flat_map(|l| l.split("=>").next().unwrap_or("").split('"').skip(1).step_by(2)).collect();
    names.sort_unstable();
    std::fs::write(format!("{}/win_names.rs", std::env::var("OUT_DIR").expect("OUT_DIR")), format!("&{names:?}")).expect("win_names.rs");
}
