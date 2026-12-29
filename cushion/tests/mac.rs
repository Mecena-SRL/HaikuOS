//! Programmi del Mac nel layer: li mette in memoria il nostro `apps/hmac`, che dà loro anche la libreria di sistema.
//! Ogni prova si fa due volte, per Intel e per Apple Silicon (tradotto da `apps/a64`).
mod host;
use haiku_cushion::files::{Files, Tree, What};
use host::{run, run_net, Real, Wire};

const QUALI: [&str; 2] = ["x86_64", "arm64"];
fn bin(n: &str, a: &str) -> String {
    format!("{}/../apps/bin/mac-{n}-{a}", env!("CARGO_MANIFEST_DIR"))
}
fn cartella(n: &str) -> String {
    let d = std::env::temp_dir().join(format!("hmac-{n}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.to_str().unwrap().into()
}

/// Un programma di prova, in una cartella sua: quello che scrive.
fn prova(n: &str, arg: &[&str], out: &str) {
    for a in QUALI {
        let (d, p) = (cartella(&format!("{n}-{a}")), bin(n, a));
        let v: Vec<&str> = [p.as_str()].into_iter().chain(arg.iter().copied()).collect();
        let r = run(&mut Real::new(), &d, &v, "", None, |_| {});
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!((r.out.as_str(), r.code), (out, 0), "{a}: {}", r.err);
    }
}

/// La libreria C, con le stesse prove di quella per Windows (`apps/win/libc.c`).
#[test]
fn libreria_c() {
    prova("libc", &["a b", ""], "[a b][]\n0 errori\nfine\n");
}

/// Le librerie di Apple senza finestre (`apps/mac/apple.c`): CoreFoundation, impronte, `libffi`.
#[test]
fn apple() {
    prova("apple", &[], "0 errori\n");
}

/// Objective-C (`apps/mac/oggetti.m`): classi, messaggi, memoria, blocchi, eccezioni.
#[test]
fn oggetti() {
    prova("oggetti", &[], "0 errori\n");
}

/// Foundation (`apps/mac/foundation.m`): testi, numeri, raccolte, file, preferenze, avvisi, orologi, lavori in fila.
#[test]
fn foundation() {
    prova("foundation", &[], "0 errori\n");
}

/// Quello che il Mac ha di suo (`apps/mac/sistema.c`): thread, segnali, `kqueue`, processi, `sysctl`, librerie.
#[test]
fn sistema() {
    prova("sistema", &[], "0 errori\n");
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
    let porta = eco_sicuro();
    for a in QUALI {
        let r = run_net(&mut Real::new(), "/tmp", &[&bin("apple", a), "rete"], "", None, Some(&Wire::new(porta)), |_, _| {});
        assert_eq!((r.out.as_str(), r.code), ("0 errori\n", 0), "{a}: {}", r.err);
    }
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
        for q in QUALI {
            let p = bin(n, q);
            let v: Vec<&str> = [p.as_str()].into_iter().chain(a.split_whitespace()).collect();
            let r = run(&mut Real::new(), &d, &v, "", None, |_| {});
            assert_eq!((r.out.as_str(), r.err.as_str(), r.code), (out, err, code), "{n} {a} {q}");
        }
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// Insieme a una shell Linux, nella stessa sessione; e un Mach-O rotto non fa danni.
#[test]
fn con_linux() {
    let d = cartella("linux");
    let sh = |c: &str| run(&mut Real::new(), &d, &["/bin/sh", "-c", c], "", None, |_| {});
    for a in QUALI {
        let r = sh(&format!("{0} figlio | tr a-z A-Z; {0} muto; echo $?", bin("sistema", a)));
        assert_eq!(r.out, "SONO\n5\n", "{a}: {}", r.err);
        let b = std::fs::read(bin("sistema", a)).unwrap();
        for n in [16, 40, 900, 5000] {
            std::fs::write(format!("{d}/rotto{n}{a}"), &b[..n]).unwrap();
        }
    }
    let r = sh("chmod +x rotto*; for i in rotto*; do ./$i 2>/dev/null; echo $?; done");
    std::fs::remove_dir_all(&d).unwrap();
    assert!(r.out.lines().count() == 8 && r.out.lines().all(|l| l != "0"), "{}", r.out);
}

/// Nel mondo tutto finto, come nel kernel: niente file di sistema, e alla fine non resta niente.
#[test]
fn da_solo() {
    for a in QUALI {
        let mut f = Tree::default();
        f.put("/x/libc", What::File, std::fs::read(bin("libc", a)).unwrap(), true).unwrap();
        let prima = f.used();
        let r = run(&mut f, "/x", &["/x/libc"], "", None, |_| {});
        assert_eq!((r.code, f.used()), (0, prima), "{a}: {}{}", r.out, r.err);
    }
}
