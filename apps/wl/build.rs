// PIE a base 0 con `scrivania.ld`; il kernel applica le rilocazioni.
fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg=-T{dir}/../scrivania/scrivania.ld");
    println!("cargo:rustc-link-arg=-pie");
    println!("cargo:rustc-link-arg=--no-dynamic-linker");
    println!("cargo:rerun-if-changed=../scrivania/scrivania.ld");
}
