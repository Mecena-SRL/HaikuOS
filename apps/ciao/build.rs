// Spazio dell'app (docs/app-sandbox.md): codice a USER_BASE, dati alla pagina dopo.
fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let base = if std::env::var("TARGET").unwrap().starts_with("x86_64") { "0x8000000000" } else { "0x80000000" };
    println!("cargo:rustc-link-arg=-T{dir}/app.ld");
    println!("cargo:rustc-link-arg=--defsym=BASE={base}");
    println!("cargo:rustc-link-arg=--no-pie");
    println!("cargo:rustc-link-arg=-zmax-page-size=4096");
    println!("cargo:rerun-if-changed=app.ld");
}
