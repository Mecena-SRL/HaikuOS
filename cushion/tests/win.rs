//! Programmi Windows nel layer: il programma di prova del kernel (`apps/win/ciao.c`), solo o con quelli Linux.
mod host;
use host::{run, Real};

const CIAO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/bin/win-ciao-x86_64.exe");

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
