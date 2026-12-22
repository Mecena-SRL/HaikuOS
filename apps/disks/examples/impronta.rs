//! Impronta (esadecimale) del volume sigillato del sistema fatto dai file di `<cartella>/boot`:
//! `x86/scripts/mkseal.sh` la fa firmare a `devtools seal`.
fn main() {
    let dir = std::env::args().nth(1).expect("uso: impronta <cartella che contiene boot/>");
    let own: Vec<_> = haiku_disks::system::FILES
        .iter()
        .filter_map(|(from, _)| match std::fs::read(format!("{dir}/{from}")) {
            Ok(b) => Some((*from, b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => panic!("{from}: {e}"),
        })
        .collect();
    assert!(own.iter().any(|f| f.0 == "boot/kernel.bin"), "manca {dir}/boot/kernel.bin");
    let files: Vec<(&str, &[u8])> = own.iter().map(|(n, b)| (*n, &b[..])).collect();
    let sum = haiku_disks::system::digest(&files).expect("impronta");
    println!("{}", sum.iter().map(|b| format!("{b:02x}")).collect::<String>());
}
