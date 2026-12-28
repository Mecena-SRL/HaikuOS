//! IMAP e SMTP contro `tools/posta-prova.py`, avviato qui in locale (niente esce dal computer).
use haiku_posta::imap::{Evento, Imap, Lavoro, Uso};
use haiku_posta::mime::{componi, Allegato, Nuovo};
use haiku_posta::smtp::{Esito, Smtp};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

struct Server(Child, u16, u16);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn server() -> Server {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/posta-prova.py");
    let mut c = Command::new("python3").arg("-I").arg(script).stdout(Stdio::piped()).spawn().unwrap();
    let mut riga = String::new();
    BufReader::new(c.stdout.take().unwrap()).read_line(&mut riga).unwrap();
    let mut p = riga.split_whitespace().map(|x| x.parse().unwrap());
    Server(c, p.next().unwrap(), p.next().unwrap())
}

struct Casella {
    s: TcpStream,
    i: Imap,
}

impl Casella {
    fn finche(&mut self, out: Vec<u8>) -> Vec<Evento> {
        self.s.write_all(&out).unwrap();
        let mut b = [0; 512];
        loop {
            if self.i.fermo() || self.i.morta() || self.i.eventi.iter().any(|e| matches!(e, Evento::Accesso(_))) {
                return std::mem::take(&mut self.i.eventi);
            }
            let n = self.s.read(&mut b).unwrap();
            assert!(n > 0, "connessione chiusa");
            let mut out = Vec::new();
            self.i.feed(&b[..n], &mut out);
            self.s.write_all(&out).unwrap();
        }
    }
    fn fai(&mut self, l: Lavoro) -> Evento {
        let mut out = Vec::new();
        self.i.chiedi(l, &mut out);
        let mut e = self.finche(out);
        // Il corpo porta anche il «fatto»: basta il primo.
        assert!(e.len() == 1 || matches!(e[..], [Evento::Corpo { .. }, Evento::Fatto]), "{e:?}");
        e.remove(0)
    }
    fn elenco(&mut self, c: &str) -> (u32, Vec<haiku_posta::imap::Testata>) {
        match self.fai(Lavoro::Elenco { cartella: c.into(), salta: 0, quante: 200 }) {
            Evento::Elenco { totale, testate, .. } => (totale, testate),
            e => panic!("{e:?}"),
        }
    }
}

fn casella(porta: u16, pw: &str) -> (Casella, Vec<Evento>) {
    let mut c = Casella { s: TcpStream::connect(("127.0.0.1", porta)).unwrap(), i: Imap::new("prova@haiku.test", pw, false, 60) };
    let e = c.finche(Vec::new());
    (c, e)
}

#[test]
fn riceve_e_manda() {
    let srv = server();
    let (_, e) = casella(srv.1, "sbagliata");
    assert!(matches!(e[..], [Evento::Accesso(_)]), "{e:?}");

    let (mut c, e) = casella(srv.1, "prova pw");
    let Evento::Cartelle(cart) = &e[0] else { panic!("{e:?}") };
    assert_eq!(cart.iter().find(|c| c.uso == Uso::Cestino).unwrap().server, "Trash");
    assert!(cart.iter().any(|c| c.nome == "Progetti/Perché"));

    let (tot, t) = c.elenco("INBOX");
    assert_eq!((tot, t.len()), (5, 5));
    assert_eq!(t[0].p.subj, "Il libro è arrivato");
    assert!(t[1].stella && t[1].letta && !t[4].letta);

    // Il corpo: HTML senza script né immagini, allegato intero.
    let corpo = |c: &mut Casella, uid| match c.fai(Lavoro::Corpo { cartella: "INBOX".into(), uid }) {
        Evento::Corpo { p, .. } => p,
        e => panic!("{e:?}"),
    };
    let html = corpo(&mut c, t[2].uid);
    assert_eq!(html.text, "Sconti del 30% è vero.\nGuarda (http://negozio.example/o)");
    let gita = corpo(&mut c, t[1].uid);
    assert_eq!((gita.att[0].nome.as_str(), gita.att[0].dati.len()), ("gita.txt", 450));

    // Invio con allegato: arriva di là com'era partito.
    let att = [Allegato { nome: "perché.txt".into(), tipo: "text/plain".into(), dati: b".\r\nciao".to_vec() }];
    let msg = componi(&Nuovo { from: "Prova <prova@haiku.test>", to: "Niccolò <n@haiku.test>", cc: "", subj: "Città più bella: è proprio così, davvero tanto lunga da spezzare", body: ".punto in testa\nfine", att: &att, quando: "14 Dec 2026 12:00:00 +0100", id: "1@haiku.test" });
    let mut s = TcpStream::connect(("127.0.0.1", srv.2)).unwrap();
    let mut m = Smtp::new("prova@haiku.test", "prova pw", false, false, "prova@haiku.test", &["Niccolò <n@haiku.test>"], msg.clone());
    let mut b = [0; 256];
    loop {
        let n = s.read(&mut b).unwrap();
        let mut out = Vec::new();
        let e = m.feed(&b[..n], &mut out);
        s.write_all(&out).unwrap();
        match e {
            Esito::Ancora => {}
            Esito::Inviato => break,
            e => panic!("{e:?}"),
        }
    }
    c.fai(Lavoro::Aggiungi { cartella: "Sent".into(), segni: "\\Seen", dati: msg });
    let (tot, t) = c.elenco("INBOX");
    assert_eq!(tot, 6);
    let p = corpo(&mut c, t[5].uid);
    assert_eq!(p.subj, "Città più bella: è proprio così, davvero tanto lunga da spezzare");
    assert_eq!((p.to.as_str(), p.text.trim_end(), p.att[0].nome.as_str(), &p.att[0].dati[..]), ("Niccolò <n@haiku.test>", ".punto in testa\nfine", "perché.txt", &b".\r\nciao"[..]));
    assert_eq!(c.elenco("Sent").0, 1);

    // Segni, cerca (con accenti), sposta, elimina.
    let uid = t[5].uid;
    c.fai(Lavoro::Segni { cartella: "INBOX".into(), uids: vec![uid], segno: "\\Seen", metti: true });
    assert!(c.elenco("INBOX").1[5].letta);
    let Evento::Trovati { uids, .. } = c.fai(Lavoro::Cerca { cartella: "INBOX".into(), parola: "città".into() }) else { panic!() };
    assert_eq!(uids, [uid]);
    c.fai(Lavoro::Sposta { cartella: "INBOX".into(), uids: vec![uid], in_: "Trash".into() });
    assert_eq!((c.elenco("INBOX").0, c.elenco("Trash").0), (5, 1));
    let u = c.elenco("Trash").1[0].uid;
    c.fai(Lavoro::Elimina { cartella: "Trash".into(), uids: vec![u] });
    assert_eq!(c.elenco("Trash").0, 0);
}
