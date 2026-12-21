// Script del linker per scheda: QEMU virt (linker.ld) o Nexus 7 (flo.ld).
fn main() {
    let ld = if std::env::var_os("CARGO_FEATURE_FLO").is_some() { "flo.ld" } else { "linker.ld" };
    println!("cargo:rustc-link-arg=-T{ld}");
    println!("cargo:rerun-if-changed={ld}");
}
