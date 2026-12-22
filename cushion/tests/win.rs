//! Programmi Windows nel layer: il programma di prova del kernel (`apps/win/ciao.c`), solo o con quelli Linux.
mod host;
use host::{run, Real};

const CIAO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/bin/win-ciao-x86_64.exe");

fn bin(n: &str) -> String {
    format!("{}/../apps/bin/{n}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn ciao() {
    let r = run(&mut Real::new(), "/tmp", &[CIAO], "", None, |_| {});
    assert_eq!((r.out.as_str(), r.code), ("ciao da Windows\n", 3), "{}", r.err);
}

/// Una shell Linux lo avvia e legge quello che scrive: stessa sessione, due sistemi.
#[test]
fn con_linux() {
    let r = run(&mut Real::new(), "/tmp", &["/bin/sh", "-c", &format!("{CIAO} | tr a-z A-Z; {CIAO} >/dev/null; echo $?")], "", None, |_| {});
    assert_eq!(r.out, "CIAO DA WINDOWS\n3\n", "{}", r.err);
}

/// La nostra libreria C (`apps/hcrt`), provata da un programma compilato con MinGW: `apps/win/libc.c`.
#[test]
fn libreria_c() {
    let d = std::env::temp_dir().join(format!("hcrt-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let r = run(&mut Real::new(), d.to_str().unwrap(), &[&bin("win-libc-x86_64.exe"), "a b", "\"c\"", "x\\", ""], "", None, |_| {});
    std::fs::remove_dir_all(&d).unwrap();
    assert_eq!((r.out.as_str(), r.code), ("[a b][\"c\"][x\\][]\n0 errori\nfine\n", 0), "{}", r.err);
}

/// Un programma con la sua `.dll` accanto, e `pthread` (`apps/win/dll.c`).
#[test]
fn dll_e_thread() {
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-dll-x86_64.exe")], "", None, |_| {});
    assert_eq!((r.out.as_str(), r.code), ("dalla dll 40, 42 43\n4000 4000\n", 0), "{}", r.err);
}

/// Eccezioni (`apps/win/cpp.cpp`), nelle tre forme dei compilatori: MinGW, Visual C++ di prima del 2019 e di oggi.
/// Poi una che nessuno prende: il programma si chiude e dice perché.
#[test]
fn eccezioni() {
    for e in ["win-cpp-x86_64.exe", "win-cpp3-x86_64.exe", "win-cpp4-x86_64.exe"] {
        let r = run(&mut Real::new(), "/tmp", &[&bin(e)], "", None, |_| {});
        assert_eq!((r.out.as_str(), r.code), ("eccezioni: 0 errori\n", 0), "{e}: {}", r.err);
    }
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-cpp-x86_64.exe"), "x"], "", None, |_| {});
    assert!(r.code == 3 && r.err.contains("terminate called after throwing an instance of 'int'"), "{} {}", r.code, r.err);
}
