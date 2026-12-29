//! IMAP e SMTP contro `tools/posta-prova.py`, avviato qui in locale (niente esce dal computer).
use haiku_posta::imap::{Evento, Imap, Lavoro, Uso};
use haiku_posta::mime::{componi, Allegato, Nuovo};
use haiku_posta::smtp::{Esito, Smtp};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

struct Server(Child, u16, u16, u16);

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
    Server(c, p.next().unwrap(), p.next().unwrap(), p.next().unwrap())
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
    let corpo = |c: &mut Casella, uid| match c.fai(Lavoro::Corpo { cartella: "INBOX".into(), uid, max: 1 << 20 }) {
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

/// La rete dell'app, qui in chiaro verso il server di prova.
#[derive(Default)]
struct Cavo {
    s: [Option<TcpStream>; 2],
    conto: String,
    giu: bool,
    /// Porta del finto Microsoft.
    ms: u16,
    salvati: Vec<(String, Vec<u8>)>,
}

impl haiku_posta::Rete for Cavo {
    fn apri(&mut self, k: usize, host: &str, porta: u16, _cifrato: bool) -> bool {
        if self.giu {
            return false;
        }
        let (host, porta) = if host == "login.microsoftonline.com" { ("127.0.0.1", self.ms) } else { (host, porta) };
        self.s[k] = TcpStream::connect((host, porta)).ok().inspect(|s| s.set_read_timeout(Some(std::time::Duration::from_millis(20))).unwrap());
        self.s[k].is_some()
    }
    fn cifra(&mut self, _: usize) -> bool {
        true
    }
    fn scrivi(&mut self, k: usize, d: &[u8]) -> bool {
        !self.giu && self.s[k].as_mut().is_some_and(|s| s.write_all(d).is_ok())
    }
    fn leggi(&mut self, k: usize, b: &mut [u8]) -> Option<usize> {
        if self.giu {
            return None;
        }
        match self.s[k].as_mut()?.read(b) {
            Ok(0) => None,
            Ok(n) => Some(n),
            Err(e) => matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut).then_some(0),
        }
    }
    fn chiudi(&mut self, k: usize) {
        self.s[k] = None;
    }
    fn conti(&mut self) -> String {
        self.conto.clone()
    }
    fn salva_file(&mut self, n: &str, d: &[u8]) -> bool {
        self.salvati.push((n.into(), d.to_vec()));
        true
    }
    fn salva_conto(&mut self, _: &str, d: &str) {
        self.conto = d.into();
    }
}

#[test]
fn la_casella_intera() {
    use haiku_posta::{Posta, ARRIVO, CESTINO, INVIATA, K_CTRL, K_DEL, K_DOWN, K_MENU};
    let srv = server();
    let mut cavo = Cavo::default();
    let mut p = Posta::new();
    let mut ora = 1u32;
    let mut gira = |p: &mut Posta, cavo: &mut Cavo| {
        for _ in 0..40 {
            ora += 1000;
            p.giro(cavo, ora);
        }
    };
    gira(&mut p, &mut cavo);
    assert!(p.conto.is_none());
    // Il modulo: ☰ «Aggiungi account», indirizzo, password, server.
    p.key(K_MENU | 17);
    let scrivi = |p: &mut Posta, s: &str| s.chars().for_each(|c| _ = p.key(c as u32));
    for v in ["prova@haiku.test", "prova pw", &format!("127.0.0.1:{}", srv.1), &format!("127.0.0.1:{}", srv.2)] {
        scrivi(&mut p, v);
        p.key(9);
    }
    p.key(13);
    gira(&mut p, &mut cavo);
    assert!(cavo.conto.contains("prova pw"), "l'account va nel cassetto");
    let in_ = |p: &Posta, f: u8| p.msgs.iter().filter(|m| m.folder == f).count();
    assert_eq!(in_(&p, ARRIVO), 5);
    assert!(!p.save().contains("prova pw"), "la password non va nel file delle cartelle");

    // Aprire il più recente scarica il testo e lo segna letto anche sul server.
    p.key(K_DOWN);
    gira(&mut p, &mut cavo);
    let i = p.open.unwrap();
    assert!(p.msgs[i].pronto && !p.msgs[i].body.is_empty());

    // Un messaggio mai scaricato: lo trova il server.
    let k = p.msgs.iter().position(|m| m.subj == "Il libro è arrivato").unwrap();
    let libro = p.msgs.remove(k);
    p.open = None;
    p.key(K_CTRL | 'f' as u32);
    scrivi(&mut p, "libro");
    p.key(13);
    gira(&mut p, &mut cavo);
    assert!(p.rows().iter().any(|r| p.msgs[r.0].subj == libro.subj && p.msgs[r.0].uid == libro.uid));
    p.key(27);
    let i = p.msgs.iter().position(|m| m.pronto && m.folder == ARRIVO).unwrap();

    // L'allegato si salva com'è.
    let foto = p.msgs.iter().position(|m| m.subj == "Foto della gita").unwrap();
    p.open = Some(foto);
    p.salva_allegato(0);
    gira(&mut p, &mut cavo);
    assert_eq!(cavo.salvati, [("gita.txt".into(), b"tre foto\n".repeat(50))]);
    p.open = Some(i);

    // Cestino e, dopo che il server l'ha saputo, Annulla.
    let oggetto = p.msgs[i].subj.clone();
    p.key(K_DEL);
    gira(&mut p, &mut cavo);
    assert_eq!((in_(&p, ARRIVO), in_(&p, CESTINO)), (4, 1));
    p.key(K_CTRL | 'z' as u32);
    gira(&mut p, &mut cavo);
    assert_eq!((in_(&p, ARRIVO), in_(&p, CESTINO)), (5, 0));

    // Senza rete: si legge, si elimina, si scrive; tutto parte al ritorno.
    cavo.giu = true;
    gira(&mut p, &mut cavo);
    p.key(27);
    p.key(K_CTRL | 'n' as u32);
    for v in ["amico@haiku.test", "Senza rete"] {
        scrivi(&mut p, v);
        p.key(9);
    }
    scrivi(&mut p, "a dopo");
    p.key(K_CTRL | 13);
    let k = p.msgs.iter().position(|m| m.subj == oggetto).unwrap();
    p.open = Some(k);
    p.key(K_DEL);
    let salvate = p.save();
    // Anche dopo aver chiuso l'app.
    let mut p = Posta::new();
    p.load(&salvate);
    gira(&mut p, &mut cavo);
    cavo.giu = false;
    ora_avanti(&mut p, &mut cavo);
    assert_eq!((in_(&p, CESTINO), in_(&p, INVIATA)), (1, 1));
    // Un allegato parte col messaggio, anche dopo aver chiuso l'app.
    p.key(K_CTRL | 'n' as u32);
    scrivi(&mut p, "amico@haiku.test");
    p.key(9);
    scrivi(&mut p, "Con allegato");
    p.allega("nota.txt", b"ciao".to_vec());
    p.key(K_CTRL | 13);
    let (salvate, uscite) = (p.save(), p.salva_uscite());
    let mut p = Posta::new();
    p.load(&salvate);
    p.carica_uscite(&uscite);
    ora_avanti(&mut p, &mut cavo);
    assert!(p.salva_uscite().is_empty(), "partito: non si tiene più");
    let k = p.msgs.iter().position(|m| m.folder == ARRIVO && m.subj == "Con allegato").unwrap();
    p.open = Some(k);
    p.salva_allegato(0);
    ora_avanti(&mut p, &mut cavo);
    assert_eq!(cavo.salvati.last().unwrap(), &("nota.txt".into(), b"ciao".to_vec()));
    assert!(p.msgs.iter().any(|m| m.folder == ARRIVO && m.subj == "Senza rete"), "il server di prova lo riconsegna in Arrivo");
    let mut nuovo = Posta::new();
    ora_avanti(&mut nuovo, &mut cavo);
    assert_eq!(in_(&nuovo, ARRIVO), 6, "sul server: sei in arrivo (uno nel cestino, due nuovi)");

    // La bozza sta anche sul server, una copia sola; partita, sparisce.
    let bozze = || casella(srv.1, "prova pw").0.elenco("Drafts").1.into_iter().map(|t| t.p.subj).collect::<Vec<_>>();
    p.key(27);
    p.key(K_CTRL | 'n' as u32);
    scrivi(&mut p, "amico@haiku.test");
    p.key(9);
    scrivi(&mut p, "Bozza");
    p.key(27);
    ora_avanti(&mut p, &mut cavo);
    assert_eq!(bozze(), ["Bozza"]);
    let k = p.msgs.iter().position(|m| m.subj == "Bozza").unwrap();
    (p.folder, p.open) = (haiku_posta::BOZZE, Some(k));
    p.key(13);
    scrivi(&mut p, " due");
    p.key(27);
    ora_avanti(&mut p, &mut cavo);
    assert_eq!(bozze().len(), 1, "rifatta, non doppia");
    p.open = p.msgs.iter().position(|m| m.folder == haiku_posta::BOZZE);
    p.key(13);
    p.key(K_CTRL | 13);
    ora_avanti(&mut p, &mut cavo);
    assert!(bozze().is_empty());
}

fn ora_avanti(p: &mut haiku_posta::Posta, c: &mut Cavo) {
    for k in 0..200u32 {
        p.giro(c, 1_000_000 + k * 1000);
    }
}

#[test]
fn accesso_microsoft() {
    use haiku_posta::{Posta, ARRIVO, K_CTRL, K_MENU};
    let srv = server();
    let mut cavo = Cavo { ms: srv.3, ..Cavo::default() };
    let mut p = Posta::new();
    p.client = "prova";
    ora_avanti(&mut p, &mut cavo);
    p.key(K_MENU | 17);
    let scrivi = |p: &mut Posta, s: &str| s.chars().for_each(|c| _ = p.key(c as u32));
    for v in ["prova@haiku.test", "", &format!("127.0.0.1:{}", srv.1), &format!("127.0.0.1:{}", srv.2)] {
        scrivi(&mut p, v);
        p.key(9);
    }
    p.key(K_MENU | 36);
    p.giro(&mut cavo, 2000);
    std::thread::sleep(std::time::Duration::from_millis(200));
    p.giro(&mut cavo, 3000);
    assert_eq!(p.accesso.as_ref().map(|a| a.codice.as_str()), Some("ABCD-EFGH"));
    ora_avanti(&mut p, &mut cavo);
    assert!(p.accesso.is_none());
    assert!(cavo.conto.contains("oauth:r1"), "nel cassetto va il gettone di rinnovo");
    assert_eq!(p.msgs.iter().filter(|m| m.folder == ARRIVO).count(), 5);
    // Invio con lo stesso gettone.
    p.key(K_CTRL | 'n' as u32);
    scrivi(&mut p, "amico@haiku.test");
    p.key(9);
    scrivi(&mut p, "Con Microsoft");
    p.key(K_CTRL | 13);
    ora_avanti(&mut p, &mut cavo);
    assert!(p.msgs.iter().any(|m| m.folder == ARRIVO && m.subj == "Con Microsoft"));
}

/// La posta nuova arriva senza aspettare il controllo del minuto (IDLE): il tempo qui non passa.
#[test]
fn posta_subito() {
    use haiku_posta::{Posta, ARRIVO};
    let srv = server();
    let mut cavo = Cavo::default();
    let mut p = Posta::new();
    let giri = |p: &mut Posta, c: &mut Cavo| (0..200).for_each(|_| _ = p.giro(c, 5000));
    ora_avanti(&mut p, &mut cavo);
    p.key(haiku_posta::K_MENU | 17);
    for v in ["prova@haiku.test", "prova pw", &format!("127.0.0.1:{}", srv.1), &format!("127.0.0.1:{}", srv.2)] {
        v.chars().for_each(|c| _ = p.key(c as u32));
        p.key(9);
    }
    p.key(haiku_posta::K_MENU | 18);
    ora_avanti(&mut p, &mut cavo);
    giri(&mut p, &mut cavo);
    let prima = p.msgs.iter().filter(|m| m.folder == ARRIVO).count();
    assert!(prima > 0);
    // Un altro programma consegna un messaggio.
    let mut s = TcpStream::connect(("127.0.0.1", srv.2)).unwrap();
    s.write_all(b"EHLO x\r\nAUTH PLAIN AHByb3ZhQGhhaWt1LnRlc3QAcHJvdmEgcHc=\r\nMAIL FROM:<a@b>\r\nRCPT TO:<c@d>\r\nDATA\r\nSubject: subito\r\nDate: 20 Dec 2026 10:00:00 +0100\r\n\r\nx\r\n.\r\n").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    giri(&mut p, &mut cavo);
    std::thread::sleep(std::time::Duration::from_millis(200));
    giri(&mut p, &mut cavo);
    assert_eq!(p.msgs.iter().filter(|m| m.folder == ARRIVO).count(), prima + 1);
}
