//! Il target è quello Linux senza libc: chi la nomina (getrandom) trova librerie vuote, e i pochi simboli in `libc.rs`.
fn main() {
    let out = std::env::var("OUT_DIR").unwrap();
    for l in ["c", "m", "rt", "pthread"] {
        std::fs::write(format!("{out}/lib{l}.a"), "!<arch>\n").unwrap();
    }
    println!("cargo:rustc-link-search=native={out}");
    println!("cargo:rerun-if-changed=build.rs");
}
