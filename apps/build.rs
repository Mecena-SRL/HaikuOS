// Comune alle app (docs/app-sandbox.md): PIE a base 0 con `app.ld`; il kernel la carica a una
// base casuale e applica le rilocazioni. Flag CFI in `build.sh`.
fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg=-T{dir}/../app.ld");
    println!("cargo:rustc-link-arg=-pie");
    println!("cargo:rustc-link-arg=--no-dynamic-linker");
    println!("cargo:rustc-link-arg=-zmax-page-size=4096");
    println!("cargo:rerun-if-changed=../app.ld");
}
