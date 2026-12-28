//! Contro `tools/dav-prova.py` in locale: scoperta, etag, multiget, PUT e DELETE condizionati.
use haiku_dav::*;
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

fn aspetta(c: &mut Cliente, f: &mut Tcp) -> Result<Risposta, Errore> {
    loop {
        if let Some(r) = c.giro(f, 0) {
            return r;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn scoperta_e_scritture() {
    let mut srv = Command::new("python3").args(["-I", "../../tools/dav-prova.py"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut porta = String::new();
    BufReader::new(srv.stdout.take().unwrap()).read_line(&mut porta).unwrap();
    let base = Url::leggi(&format!("http://127.0.0.1:{}", porta.trim())).unwrap();
    let mut f = Tcp::default();
    for (tipo, file) in [(Tipo::Rubrica, "a1.vcf"), (Tipo::Calendario, "e1.ics")] {
        let mut c = Cliente::nuovo(base.clone(), "prova", "pw", 0);
        let mut s = Scoperta::avvia(&mut c, tipo);
        let raccolte = loop {
            if let Some(r) = s.giro(&mut c, &mut f, 0) {
                break r.unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!((raccolte.len(), raccolte[0].1.nome.as_str()), (1, "Prova & casa"));
        let dir = raccolte[0].0.clone();
        c.propfind(dir.clone(), "1", corpo_etag());
        let v = multistatus(std::str::from_utf8(&aspetta(&mut c, &mut f).unwrap().corpo).unwrap());
        let miei = [("/sparito".to_string(), "\"1\"".to_string())];
        let (nuovi, via) = confronta(&miei, &v);
        assert_eq!((nuovi.len(), via), (1, vec!["/sparito"]));
        c.report(dir.clone(), corpo_multiget(tipo, &nuovi));
        let dati = multistatus(std::str::from_utf8(&aspetta(&mut c, &mut f).unwrap().corpo).unwrap());
        assert!(dati[0].href.ends_with(file) && dati[0].dati.contains("\r\nEND:"));
        let uno = dir.segui(&dati[0].href).unwrap();
        c.put(uno.clone(), tipo, "\"vecchio\"", "x".into());
        assert!(matches!(aspetta(&mut c, &mut f), Err(Errore::Stato(412))));
        c.put(uno.clone(), tipo, &dati[0].etag, "y".into());
        let etag = aspetta(&mut c, &mut f).unwrap().etag;
        c.delete(uno, &etag);
        assert_eq!(aspetta(&mut c, &mut f).unwrap().stato, 204);
    }
    let mut c = Cliente::nuovo(base.clone(), "prova", "no", 0);
    c.propfind(base, "0", String::new());
    assert!(matches!(aspetta(&mut c, &mut f), Err(Errore::Password)));
    srv.kill().unwrap();
}

#[test]
fn risposte_e_indirizzi() {
    let r = http::leggi(b"HTTP/1.1 207 Multi\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n", false).unwrap();
    assert_eq!((r.stato, r.corpo), (207, b"abc".to_vec()));
    assert!(http::leggi(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nab", true).is_none());
    let u = Url::leggi("dav.esempio.it/x/").unwrap();
    assert_eq!((u.cifrato, u.porta, u.segui("a.vcf").unwrap().percorso.as_str()), (true, 443, "/x/a.vcf"));
    assert!(u.segui("http://dav.esempio.it/").is_none());
    assert_eq!(http::b64(b"prova:pw"), "cHJvdmE6cHc=");
}
