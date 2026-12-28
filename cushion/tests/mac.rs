//! Programmi del Mac nel layer: li mette in memoria il nostro `apps/hmac`, che dà loro anche la libreria di sistema.
mod host;
use haiku_cushion::files::{Files, Tree, What};
use host::{run, run_net, Real, Wire};

fn bin(n: &str) -> String {
    format!("{}/../apps/bin/mac-{n}-x86_64", env!("CARGO_MANIFEST_DIR"))
}
fn cartella(n: &str) -> String {
    let d = std::env::temp_dir().join(format!("hmac-{n}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.to_str().unwrap().into()
}

/// La libreria C, con le stesse prove di quella per Windows (`apps/win/libc.c`).
#[test]
fn libreria_c() {
    let d = cartella("libc");
    let r = run(&mut Real::new(), &d, &[&bin("libc"), "a b", ""], "", None, |_| {});
    std::fs::remove_dir_all(&d).unwrap();
    assert_eq!((r.out.as_str(), r.code), ("[a b][]\n0 errori\nfine\n", 0), "{}", r.err);
}

/// Le librerie di Apple senza finestre (`apps/mac/apple.c`): CoreFoundation, impronte, `libffi`.
#[test]
fn apple() {
    let d = cartella("apple");
    let r = run(&mut Real::new(), &d, &[&bin("apple")], "", None, |_| {});
    std::fs::remove_dir_all(&d).unwrap();
    assert_eq!((r.out.as_str(), r.code), ("0 errori\n", 0), "{}", r.err);
}

/// Un server sicuro che si firma da solo e ripete quello che riceve: la sua porta.
fn eco_sicuro() -> u16 {
    use haiku_servertls::{Identity, Session};
    use std::io::{Read, Write};
    #[derive(Debug)]
    struct Ora;
    impl rustls::time_provider::TimeProvider for Ora {
        fn current_time(&self) -> Option<rustls::pki_types::UnixTime> {
            Some(rustls::pki_types::UnixTime::now())
        }
    }
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let cfg = Identity::new([7; 32], "prova.test", 1, "200101000000Z", "491231235959Z").config(std::sync::Arc::new(Ora)).unwrap();
    std::thread::spawn(move || for c in l.incoming() {
        let (mut c, mut b, mut s) = (c.unwrap(), [0; 4096], Session::new(cfg.clone()).unwrap());
        while let Ok(n @ 1..) = c.read(&mut b) {
            s.feed(&b[..n]);
            let p = s.take_plain();
            s.send(&p);
            if c.write_all(&s.take_cipher()).is_err() || s.done() {
                break;
            }
        }
    });
    port
}

/// Security e SecureTransport: chi non si conosce si rifiuta, a meno che il programma dica che va bene.
#[test]
fn connessione_sicura() {
    let r = run_net(&mut Real::new(), "/tmp", &[&bin("apple"), "rete"], "", None, Some(&Wire::new(eco_sicuro())), |_, _| {});
    assert_eq!((r.out.as_str(), r.code), ("0 errori\n", 0), "{}", r.err);
}

/// Objective-C (`apps/mac/oggetti.m`): classi, messaggi, memoria, blocchi, eccezioni.
#[test]
fn oggetti() {
    let r = run(&mut Real::new(), "/tmp", &[&bin("oggetti")], "", None, |_| {});
    assert_eq!((r.out.as_str(), r.code), ("0 errori\n", 0), "{}", r.err);
}

/// Foundation (`apps/mac/foundation.m`): testi, numeri, raccolte, file, preferenze, avvisi, orologi, lavori in fila.
#[test]
fn foundation() {
    let d = cartella("foundation");
    let r = run(&mut Real::new(), &d, &[&bin("foundation")], "", None, |_| {});
    assert_eq!((r.out.as_str(), r.code), ("0 errori\n", 0), "{}", r.err);
}

/// Quello che il Mac ha di suo (`apps/mac/sistema.c`): thread, segnali, `kqueue`, processi, `sysctl`, librerie.
#[test]
fn sistema() {
    let d = cartella("sistema");
    let r = run(&mut Real::new(), &d, &[&bin("sistema")], "", None, |_| {});
    std::fs::remove_dir_all(&d).unwrap();
    assert_eq!((r.out.as_str(), r.code), ("0 errori\n", 0), "{}", r.err);
}

/// Il C++ (`apps/win/cpp.cpp` e `apps/mac/cpp.cpp`): eccezioni, tipi, `libc++`; e un'eccezione che nessuno prende.
#[test]
fn cpp() {
    let d = cartella("cpp");
    for (n, a, out, err, code) in [
        ("eccezioni", "", "eccezioni: 0 errori\n", "", 0),
        ("cpp", "", "420.5 0 errori\n", "", 0),
        ("cpp", "x", "420.5 0 errori\nfine\n", "", 3),
        ("cpp", "x y", "420.5 0 errori\n", "libc++abi: terminating due to uncaught exception of type Q\n", 134),
    ] {
        let p = bin(n);
        let v: Vec<&str> = [p.as_str()].into_iter().chain(a.split_whitespace()).collect();
        let r = run(&mut Real::new(), &d, &v, "", None, |_| {});
        assert_eq!((r.out.as_str(), r.err.as_str(), r.code), (out, err, code), "{n} {a}");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// Insieme a una shell Linux, nella stessa sessione; e un Mach-O rotto non fa danni.
#[test]
fn con_linux() {
    let d = cartella("linux");
    let sh = |c: &str| run(&mut Real::new(), &d, &["/bin/sh", "-c", c], "", None, |_| {});
    let r = sh(&format!("{0} figlio | tr a-z A-Z; {0} muto; echo $?", bin("sistema")));
    assert_eq!(r.out, "SONO\n5\n", "{}", r.err);
    let b = std::fs::read(bin("sistema")).unwrap();
    for n in [16, 40, 900, 5000] {
        std::fs::write(format!("{d}/rotto{n}"), &b[..n]).unwrap();
    }
    let r = sh("chmod +x rotto*; for i in rotto*; do ./$i 2>/dev/null; echo $?; done");
    std::fs::remove_dir_all(&d).unwrap();
    assert!(r.out.lines().count() == 4 && r.out.lines().all(|l| l != "0"), "{}", r.out);
}

/// Nel mondo tutto finto, come nel kernel: niente file di sistema, e alla fine non resta niente.
#[test]
fn da_solo() {
    let mut f = Tree::default();
    f.put("/x/libc", What::File, std::fs::read(bin("libc")).unwrap(), true).unwrap();
    let prima = f.used();
    let r = run(&mut f, "/x", &["/x/libc"], "", None, |_| {});
    assert_eq!((r.code, f.used()), (0, prima), "{}{}", r.out, r.err);
}
