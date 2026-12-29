//! I programmi x86 con l'interprete al posto del processore (`apps/x86lin`): è la strada per un computer che non è x86.
mod host;

use host::{mono, Real};
use std::time::Instant;

fn run(path: &str) -> (String, String, i32) {
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 - mono();
    let mut random = || 4;
    let mut files = Real::new();
    let mut w = haiku_cushion::World { files: &mut files, mono: &mono, real, random: &mut random, cores: 1, ram_mb: 512, net: None, audio: None };
    let mut m = x86lin::Interp::default();
    let mut s = haiku_cushion::Session::start(&mut m, &mut w, path, vec![path.into()], vec![], 0, None).expect("non parte");
    let t = Instant::now();
    while s.code.is_none() {
        s.step(&mut m, &mut w, 20_000_000);
        assert!(t.elapsed().as_secs() < 60, "troppo lento: {}", s.state());
    }
    (String::from_utf8_lossy(&s.term.out).into(), format!("{}{}", String::from_utf8_lossy(&s.err), s.missing()), s.code.unwrap())
}

/// Lo stesso programma della prova col processore vero: i primi tre passi vanno, al quarto salta nei 64 bit e l'interprete non lo segue.
#[test]
fn programma_a_32_bit_interpretato() {
    let (_, err, code) = run(concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/bin/linux-vecchio-i386.elf"));
    assert_eq!(code, 4, "{err}");
}

/// Pagine a richiesta, istruzioni ripetute interrotte, le istruzioni aggiunte per i compilatori di oggi e una `fork`.
#[test]
fn pagine_istruzioni_e_figli() {
    let out = concat!(env!("CARGO_TARGET_TMPDIR"), "/interprete-i386");
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/interprete.c");
    let gcc = std::process::Command::new("gcc").args(["-m32", "-nostdlib", "-static", "-O2", "-march=i686", "-mno-sse", "-fno-stack-protector", "-fno-pie", "-no-pie", "-o", out, src]).status().expect("gcc");
    assert!(gcc.success());
    let (testo, err, code) = run(out);
    assert_eq!((testo.as_str(), code), ("interprete ok\n", 0), "{err}");
}

/// x86-64 con la libreria C, thread, segnali, `fork`, SSE2 e x87, confrontato col processore vero.
#[test]
fn programma_a_64_bit_come_sul_processore() {
    let out = concat!(env!("CARGO_TARGET_TMPDIR"), "/interprete-x86_64");
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/interprete64.c");
    let gcc = std::process::Command::new("gcc").args(["-static", "-O2", "-o", out, src, "-lm", "-lpthread"]).status().expect("gcc");
    assert!(gcc.success());
    let vero = std::process::Command::new(out).output().unwrap();
    let (testo, err, code) = run(out);
    assert_eq!((testo, code), (String::from_utf8(vero.stdout).unwrap(), 0), "{err}");
}

/// `PROVA=/percorso cargo test --release --test interprete prova -- --ignored --nocapture`.
#[test]
#[ignore]
fn prova() {
    let (out, err, code) = run(&std::env::var("PROVA").unwrap());
    println!("{out}\n--- {err}\n--- stato {code}");
}
