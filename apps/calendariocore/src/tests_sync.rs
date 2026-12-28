//! Contro `tools/dav-prova.py` in locale: il primo giro, una modifica qui, una sul server, un conflitto.
extern crate std;
use super::*;
use haiku_dav::Filo;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};

#[derive(Default)]
struct Tcp(Option<TcpStream>, String);

impl Filo for Tcp {
    fn apri(&mut self, _: usize, host: &str, porta: u16, _: bool) -> bool {
        self.0 = TcpStream::connect((host, porta)).ok();
        self.0.as_ref().is_some_and(|s| s.set_nonblocking(true).is_ok())
    }
    fn scrivi(&mut self, _: usize, d: &[u8]) -> bool {
        self.0.as_mut().is_some_and(|s| s.write_all(d).is_ok())
    }
    fn leggi(&mut self, _: usize, b: &mut [u8]) -> Option<usize> {
        match self.0.as_mut()?.read(b) {
            Ok(0) => None,
            Ok(n) => Some(n),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Some(0),
            Err(_) => None,
        }
    }
    fn chiudi(&mut self, _: usize) {
        self.0 = None;
    }
}

impl Rete for Tcp {
    fn conti(&mut self) -> std::string::String {
        self.1.clone()
    }
    fn salva_conto(&mut self, _: &str, d: &str) {
        self.1 = d.into();
    }
}

/// Un giro intero.
fn round(c: &mut Cal, net: &mut Tcp) {
    c.sync.wanted = true;
    c.sync.new_account.get_or_insert_default();
    for ms in 0..2000 {
        c.tick(net, ms);
        if !c.syncing() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("il giro non finisce: {}", c.sync.state);
}

#[test]
fn sincronizza() {
    let mut srv = Command::new("python3").args(["-I", "../../tools/dav-prova.py"]).stdout(Stdio::piped()).spawn().unwrap();
    let mut port = std::string::String::new();
    BufReader::new(srv.stdout.take().unwrap()).read_line(&mut port).unwrap();
    let url = format!("http://127.0.0.1:{}/", port.trim());
    // L'utente del server di prova si chiama «prova», senza chiocciola.
    let mut net = Tcp(None, "prova@\x1dpw\x1dx:993\x1dx:465".into());
    let mut c = Cal::new();
    c.set_now(days(2026, 1, 1), 0);
    c.sync.servers.push(("prova@".into(), url.clone()));
    let mut d = Cal::new();
    d.set_now(days(2026, 1, 1), 0);
    d.sync.servers = c.sync.servers.clone();
    // Primo giro: il calendario del server e il suo evento.
    round(&mut c, &mut net);
    round(&mut d, &mut net);
    let title = |c: &Cal| c.evs.iter().map(|e| e.title.clone()).collect::<Vec<_>>();
    assert_eq!((c.books.len(), c.books[3].name.as_str(), title(&c)), (4, "Prova & casa", alloc::vec!["Prova".into()]), "{}", c.sync.state);
    // Un evento nuovo qui arriva all'altro; una modifica torna indietro.
    c.new_ev(false);
    c.ed.as_mut().unwrap().e.title = "Cena".into();
    c.done();
    assert_eq!(c.evs[1].cal, 3);
    round(&mut c, &mut net);
    assert!(!c.evs[1].changed && !c.evs[1].etag.is_empty(), "{}", c.sync.state);
    round(&mut d, &mut net);
    assert_eq!(title(&d), ["Prova", "Cena"]);
    // Cambiato da tutte e due le parti: vince il server, la mia resta in copia.
    let cena = |c: &Cal| c.evs.iter().position(|e| e.title.starts_with("Cena")).unwrap();
    let i = cena(&d);
    (d.evs[i].title, d.evs[i].changed) = ("Cena da Ada".into(), true);
    round(&mut d, &mut net);
    let i = cena(&c);
    (c.evs[i].title, c.evs[i].changed) = ("Cena fuori".into(), true);
    round(&mut c, &mut net);
    let mut t = title(&c);
    t.sort();
    assert_eq!(t, ["Cena da Ada", "Cena fuori (copia di qui)", "Prova"], "{}", c.sync.state);
    // Eliminato qui, sparisce di là; salvato e riletto resta collegato.
    round(&mut d, &mut net);
    assert_eq!(d.evs.len(), 3);
    let i = d.evs.iter().position(|e| e.title == "Prova").unwrap();
    d.remove(&d.evs[i].uid.clone());
    round(&mut d, &mut net);
    round(&mut c, &mut net);
    assert_eq!(c.evs.len(), 2);
    let mut e = Cal::new();
    e.load(&c.save());
    assert_eq!((e.evs.len(), &e.books, &e.sync.servers), (2, &c.books, &c.sync.servers));
    srv.kill().unwrap();
}
