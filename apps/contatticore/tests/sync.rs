//! Due computer e un server (`tools/dav-prova.py`): quel che cambia da una parte arriva all'altra.
use haiku_contatti::{Contact, Filo, Rubrica};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};

#[derive(Default)]
struct Tcp(Option<TcpStream>);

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

fn allinea(r: &mut Rubrica) {
    let mut f = Tcp::default();
    r.sync.ora();
    let mut partita = false;
    for ms in 1..4000 {
        r.giro(&mut f, ms, 42 + r.book.len() as u64);
        partita |= r.sync.stato.starts_with("Sincronizzo");
        if partita && !r.sync.stato.starts_with("Sincronizzo") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(r.sync.stato.starts_with("Sincronizzato"), "{}", r.sync.stato);
}

/// Il server si spegne anche se la prova fallisce.
struct Spegni(std::process::Child);
impl Drop for Spegni {
    fn drop(&mut self) {
        _ = self.0.kill();
    }
}

fn nomi(r: &Rubrica) -> Vec<String> {
    let mut v: Vec<String> = r.book.all().iter().map(|c| c.name.clone()).collect();
    v.sort();
    v
}

fn chi(r: &Rubrica, n: &str) -> Contact {
    r.book.all().iter().find(|c| c.name == n).unwrap().clone()
}

#[test]
fn due_computer_e_un_server() {
    let mut srv = Spegni(Command::new("python3").args(["-I", "../../tools/dav-prova.py"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap());
    let mut porta = String::new();
    BufReader::new(srv.0.stdout.take().unwrap()).read_line(&mut porta).unwrap();
    let server = format!("http://127.0.0.1:{}", porta.trim());
    let nuovo = |seme: &str| {
        let mut r = Rubrica::new();
        r.load(seme);
        r.conti = "prova@esempio.it\x1dpw\x1da:1\x1db:1".into();
        r.sync.collega("prova@esempio.it", &server);
        r
    };
    // Il primo ha già una persona sua e una che c'è anche sul server: niente doppioni.
    let mut a = nuovo("BEGIN:VCARD\nFN:Bruno Prova\nTEL:3330000002\nEND:VCARD\nBEGIN:VCARD\nFN:Ada Prova\nEMAIL:ada@esempio.it\nEND:VCARD\n");
    allinea(&mut a);
    assert_eq!(nomi(&a), ["Ada Prova", "Bruno Prova"]);
    assert_eq!(chi(&a, "Ada Prova").emails, ["ada@esempio.it"]);
    let mut b = nuovo("");
    allinea(&mut b);
    assert_eq!(nomi(&b), ["Ada Prova", "Bruno Prova"]);
    assert_eq!(chi(&b, "Ada Prova").emails, ["ada@esempio.it"]);
    // Lo stato sopravvive al riavvio: un giro senza novità non cambia nulla.
    let salvata = b.save();
    let mut b = Rubrica::new();
    b.load(&salvata);
    b.conti = a.conti.clone();
    allinea(&mut b);
    assert_eq!(b.save(), salvata);
    // Modifica, nuova persona e cancellazione arrivano dall'altra parte.
    let mut c = chi(&b, "Bruno Prova");
    c.org = "Forno".into();
    b.book.put(c).unwrap();
    b.book.add("Carla Prova", &["3330000003"], &[]).unwrap();
    b.book.remove(chi(&b, "Ada Prova").id).unwrap();
    allinea(&mut b);
    allinea(&mut a);
    assert_eq!(nomi(&a), ["Bruno Prova", "Carla Prova"]);
    assert_eq!(chi(&a, "Bruno Prova").org, "Forno");
    // Cambiata da tutte e due: non si perde niente.
    for (r, v) in [(&mut a, "di qua"), (&mut b, "di là")] {
        let mut c = chi(r, "Carla Prova");
        c.note = v.into();
        r.book.put(c).unwrap();
    }
    allinea(&mut a);
    allinea(&mut b);
    allinea(&mut a);
    for r in [&a, &b] {
        let mut v: Vec<&str> = r.book.all().iter().filter(|c| c.name == "Carla Prova").map(|c| c.note.as_str()).collect();
        v.sort();
        assert_eq!(v, ["di là", "di qua"]);
    }
    // Password sbagliata: si dice, e non si tocca niente.
    a.conti = "prova@esempio.it\x1dno\x1da:1\x1db:1".into();
    let prima = a.save();
    let mut f = Tcp::default();
    a.sync.ora();
    for ms in 1..2000 {
        a.giro(&mut f, ms, 0);
        std::thread::sleep(std::time::Duration::from_millis(2));
        if a.sync.stato.contains("password") {
            break;
        }
    }
    assert!(a.sync.stato.contains("password"), "{}", a.sync.stato);
    assert_eq!(a.save(), prima);
}
