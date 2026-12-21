//! Interoperabilità PPP con un server PPP reale e indipendente: `slirp ppp` (userspace).
//! Il nostro client negozia LCP e IPCP, poi il nostro stack TCP (smoltcp) scarica una pagina HTTP
//! da un server sull'host attraverso slirp. Richiede `slirp`, `socat` e `cc`: `cargo test -- --ignored`.

use haiku_net::block;
use haiku_net::ppp::{Phase, PppNic, Serial};
use haiku_net::{Lease, Link};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Slirp 1.0.17 (Debian) passa a select() un timeout con tv_usec = -1 e muore con EINVAL:
/// questa correzione, caricata con LD_PRELOAD, riporta il timeout a un valore valido.
const SHIM: &str = r#"#define _GNU_SOURCE
#include <sys/select.h>
#include <dlfcn.h>
int select(int n, fd_set *r, fd_set *w, fd_set *e, struct timeval *t) {
    static int (*real)(int, fd_set *, fd_set *, fd_set *, struct timeval *);
    if (!real) real = dlsym(RTLD_NEXT, "select");
    if (t && (t->tv_sec < 0 || t->tv_usec < 0 || t->tv_usec >= 1000000)) { t->tv_sec = 0; t->tv_usec = 0; }
    return real(n, r, w, e, t);
}
"#;

/// Porta seriale collegata a `slirp ppp`. Slirp vuole un terminale vero su 0, 1 e 2 e rifiuta
/// root: socat gli dà una pty, e da root si scende all'utente nobody.
struct Slirp {
    child: Child,
    tx: ChildStdin,
    rx: Arc<Mutex<Vec<u8>>>,
}

impl Slirp {
    fn start() -> Slirp {
        let dir = std::env::temp_dir();
        let (src, so) = (dir.join("haiku-slirpfix.c"), dir.join("haiku-slirpfix.so"));
        std::fs::write(&src, SHIM).unwrap();
        let ok = Command::new("cc")
            .args(["-shared", "-fPIC", "-o"])
            .arg(&so)
            .arg(&src)
            .arg("-ldl")
            .status();
        assert!(
            ok.map(|s| s.success()).unwrap_or(false),
            "cc non disponibile"
        );
        let exec = format!(
            "EXEC:env LD_PRELOAD={} HOME=/tmp slirp ppp,pty,raw,echo=0,stderr",
            so.display()
        );
        let root = Command::new("id")
            .arg("-u")
            .output()
            .map(|o| o.stdout == b"0\n")
            .unwrap_or(false);
        let mut cmd = if root {
            let mut c = Command::new("setpriv");
            c.args(["--reuid=65534", "--regid=65534", "--clear-groups", "socat"]);
            c
        } else {
            Command::new("socat")
        };
        let mut child = cmd
            .args(["-", &exec])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("socat e slirp richiesti (apt-get install socat slirp)");
        let tx = child.stdin.take().unwrap();
        let mut out = child.stdout.take().unwrap();
        let rx = Arc::new(Mutex::new(Vec::new()));
        let r2 = rx.clone();
        std::thread::spawn(move || {
            let mut b = [0u8; 2048];
            while let Ok(n) = out.read(&mut b) {
                if n == 0 {
                    break;
                }
                r2.lock().unwrap().extend_from_slice(&b[..n]);
            }
        });
        Slirp { child, tx, rx }
    }
}

impl Serial for Slirp {
    fn write(&mut self, bytes: &[u8]) {
        let _ = self.tx.write_all(bytes);
        let _ = self.tx.flush();
    }
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let mut q = self.rx.lock().unwrap();
        let n = buf.len().min(q.len());
        buf[..n].copy_from_slice(&q[..n]);
        q.drain(..n);
        n
    }
}

impl Drop for Slirp {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[test]
#[ignore]
fn ppp_con_slirp_e_http_con_il_nostro_stack() {
    // Server HTTP sull'host: slirp lo raggiunge come 10.0.2.2 (alias dell'host).
    let srv = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = srv.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut c, _)) = srv.accept() {
            let mut b = [0u8; 1024];
            let _ = c.read(&mut b);
            let _ = c.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 12\r\n\r\nHaikuOS-PPP!");
        }
    });

    let t0 = Instant::now();
    let clock = move || t0.elapsed().as_millis() as i64;
    let mut nic = PppNic::new(Slirp::start());
    nic.start(clock() as u64);
    while nic.ppp.phase() != Phase::Open {
        assert!(
            clock() < 15_000,
            "PPP non aperto: fase {:?}",
            nic.ppp.phase()
        );
        nic.pump(clock() as u64);
        std::thread::sleep(Duration::from_millis(10));
    }
    let ip = nic.ppp.local_ip().unwrap();
    let peer = nic.ppp.peer_ip();
    let dns = nic.ppp.dns();
    eprintln!("PPP aperto: ip {:?}, peer {:?}, dns {:?}", ip, peer, dns);

    let mut link = Link::new(nic, clock(), 0x5eed);
    link.set_static(Lease {
        ip,
        prefix: 32,
        router: Some(peer.unwrap_or([10, 0, 2, 2])),
        dns,
    });
    let h = link.tcp_connect([10, 0, 2, 2], port, 40001).unwrap();
    block::established(&mut link, h, &clock, 10_000).expect("TCP non stabilita");
    block::write_all(&mut link, h, b"GET / HTTP/1.0\r\n\r\n", &clock, 5_000).unwrap();
    let mut got = Vec::new();
    let mut b = [0u8; 512];
    loop {
        match block::read(&mut link, h, &mut b, &clock, 10_000) {
            Ok(0) => break,
            Ok(n) => got.extend_from_slice(&b[..n]),
            Err(e) => panic!("lettura: {e:?}, finora {:?}", String::from_utf8_lossy(&got)),
        }
    }
    let txt = String::from_utf8_lossy(&got);
    assert!(
        txt.contains("200 OK") && txt.ends_with("HaikuOS-PPP!"),
        "risposta: {txt}"
    );
    link.nic.close();
}
