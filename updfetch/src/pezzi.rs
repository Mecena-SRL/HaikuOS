//! Un file enorme (un modello linguistico) un pezzo alla volta: chi chiama fa un passo quando ha tempo, e
//! riprende da dove era rimasto anche dopo aver spento. Il server deve saper dare un tratto del file
//! (`Range`), e il file intero deve avere l'impronta attesa.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use sha2::{Digest, Sha256};
use web::http::{Connector, HttpError, Request, ResponseParser, Stream};
use web::url::Url;

/// Byte chiesti ogni volta: anche ciò che si rifà se la rete cade.
pub const PIECE: u64 = 4 << 20;
const REDIRECTS: usize = 5;
/// Tentativi di fila andati male prima di arrendersi.
const TRIES: u32 = 5;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Url,
    Http(HttpError),
    Status(u16),
    /// Il server non sa dare solo un pezzo del file.
    NoRange,
    /// Il file pubblicato è cambiato: grande `u64` byte.
    Size(u64),
    /// L'impronta non torna: va buttato.
    Digest,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Niente di nuovo dalla rete.
    Wait,
    /// Byte da scrivere in fondo al file.
    Data(Vec<u8>),
    /// Finito, e l'impronta è giusta.
    Done,
}

/// Uno scarico in corso.
pub struct Grab {
    /// Da dove si parte, e dove ha mandato il server: i collegamenti temporanei scadono.
    from: Url,
    now: Url,
    size: u64,
    /// Impronta attesa; senza, si dà quella che è venuta (`digest`).
    want: Option<[u8; 32]>,
    hash: Sha256,
    done: u64,
    stream: Option<Box<dyn Stream>>,
    host: String,
    ask: Option<ResponseParser>,
    hops: usize,
    bad: u32,
}

impl Grab {
    /// File di `size` byte (0: si scopre dal server) da `url`.
    pub fn new(url: &str, size: u64, want: Option<[u8; 32]>) -> Result<Grab, Error> {
        let from = Url::parse(url).map_err(|_| Error::Url)?;
        Ok(Grab { now: from.clone(), from, size, want, hash: Sha256::new(), done: 0, stream: None, host: String::new(), ask: None, hops: 0, bad: 0 })
    }

    /// Byte già scritti in un avvio di prima, nell'ordine: contano per l'impronta.
    pub fn had(&mut self, data: &[u8]) {
        self.hash.update(data);
        self.done += data.len() as u64;
    }

    /// Byte avuti, e quanti sono in tutto (0: non si sa ancora).
    pub fn progress(&self) -> (u64, u64) {
        (self.done, self.size)
    }

    /// C'è da fare subito: non si aspetta la rete.
    pub fn ready(&mut self) -> bool {
        self.ask.is_none() || self.stream.as_mut().is_none_or(|s| s.ready())
    }

    /// Un pezzo di lavoro. Aspetta solo mentre apre una connessione.
    pub fn step(&mut self, net: &mut dyn Connector) -> Result<Step, Error> {
        if self.size > 0 && self.done >= self.size {
            let got: [u8; 32] = self.hash.clone().finalize().into();
            return if self.done == self.size && self.want.is_none_or(|w| w == got) { Ok(Step::Done) } else { Err(Error::Digest) };
        }
        match self.go(net) {
            Err(Error::Http(e)) if self.bad < TRIES => {
                // Connessione persa o collegamento scaduto: si ricomincia dal primo indirizzo.
                let _ = e;
                self.bad += 1;
                self.reset();
                Ok(Step::Wait)
            }
            Err(Error::Status(403 | 404 | 408 | 410 | 429 | 500..=599)) if self.bad < TRIES && self.now != self.from => {
                self.bad += 1;
                self.reset();
                Ok(Step::Wait)
            }
            r => r,
        }
    }

    fn reset(&mut self) {
        (self.stream, self.ask, self.hops) = (None, None, 0);
        self.now = self.from.clone();
    }

    fn go(&mut self, net: &mut dyn Connector) -> Result<Step, Error> {
        if self.ask.is_none() {
            let key = self.now.origin();
            if self.stream.is_none() || self.host != key {
                self.stream = None;
                let tls = match self.now.scheme() {
                    "https" => true,
                    "http" => false,
                    _ => return Err(Error::Url),
                };
                let host = alloc::string::ToString::to_string(self.now.host().ok_or(Error::Url)?);
                self.stream = Some(net.connect(host.trim_matches(['[', ']']), self.now.port().unwrap_or(if tls { 443 } else { 80 }), tls).map_err(Error::Http)?);
                self.host = key;
            }
            let last = if self.size == 0 { self.done + PIECE } else { self.size.min(self.done + PIECE) } - 1;
            let mut r = Request::get(self.now.clone());
            r.headers.set("Range", &alloc::format!("bytes={}-{last}", self.done));
            r.headers.set("Accept", "*/*");
            r.headers.set("Accept-Encoding", "identity");
            self.stream.as_mut().expect("aperto sopra").write_all(&r.serialize()).map_err(Error::Http)?;
            self.ask = Some(ResponseParser::new(false));
            return Ok(Step::Wait);
        }
        let (Some(s), Some(a)) = (&mut self.stream, &mut self.ask) else { return Err(Error::Url) };
        if !s.ready() {
            return Ok(Step::Wait);
        }
        let mut buf = [0; 16384];
        let n = s.read(&mut buf).map_err(Error::Http)?;
        if n == 0 {
            a.finish().map_err(Error::Http)?;
        } else {
            a.push(&buf[..n]).map_err(|e| if e == HttpError::BodyTooLarge && a.status == 200 { Error::NoRange } else { Error::Http(e) })?;
        }
        if a.status == 200 && !a.is_done() && a.body.len() as u64 > PIECE {
            return Err(Error::NoRange);
        }
        if !a.is_done() {
            return Ok(Step::Wait);
        }
        let a = self.ask.take().expect("appena letta");
        if !a.keep_alive() || n == 0 {
            self.stream = None;
        }
        match a.status {
            206 => {
                let (at, all) = a.headers.get("content-range").and_then(range).ok_or(Error::NoRange)?;
                if self.size == 0 {
                    self.size = all;
                }
                if all != self.size {
                    return Err(Error::Size(all));
                }
                if at != self.done || a.body.is_empty() || a.body.len() as u64 > self.size - self.done {
                    return Err(Error::NoRange);
                }
                self.hash.update(&a.body);
                self.done += a.body.len() as u64;
                self.bad = 0;
                Ok(Step::Data(a.body))
            }
            200 => Err(Error::NoRange),
            301 | 302 | 303 | 307 | 308 if self.hops < REDIRECTS => {
                self.hops += 1;
                let to = a.headers.get("location").ok_or(Error::Status(a.status))?;
                let to = self.now.join(to).map_err(|_| Error::Url)?;
                // Mai da un collegamento sicuro a uno che non lo è.
                if self.now.scheme() == "https" && to.scheme() != "https" {
                    return Err(Error::Url);
                }
                self.now = to;
                Ok(Step::Wait)
            }
            s => Err(Error::Status(s)),
        }
    }
}

/// `bytes 0-99/1234`: da dove, e quanti in tutto.
fn range(s: &str) -> Option<(u64, u64)> {
    let (part, all) = s.trim().strip_prefix("bytes ")?.split_once('/')?;
    Some((part.split_once('-')?.0.trim().parse().ok()?, all.trim().parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::rc::Rc;
    use alloc::{format, vec};
    use core::cell::RefCell;

    /// Un sito con un file, che manda altrove con un collegamento che scade dopo `uses` richieste.
    struct Site {
        file: Vec<u8>,
        uses: usize,
        left: usize,
        ticket: usize,
        /// Chiude a metà la risposta numero `n`.
        cut: Option<usize>,
        asks: usize,
        range: bool,
    }
    struct Pipe(Rc<RefCell<Site>>, Vec<u8>, bool);
    struct Net(Rc<RefCell<Site>>);

    impl Connector for Net {
        fn connect(&mut self, host: &str, _: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
            assert!(tls && host.ends_with(".prova"));
            Ok(Box::new(Pipe(self.0.clone(), vec![], false)))
        }
    }
    impl Stream for Pipe {
        fn write_all(&mut self, d: &[u8]) -> Result<(), HttpError> {
            let (s, mut site) = (core::str::from_utf8(d).unwrap(), self.0.borrow_mut());
            site.asks += 1;
            let path = s.split(' ').nth(1).unwrap();
            let r = if path == "/modello" {
                site.ticket += 1;
                site.left = site.uses;
                format!("HTTP/1.1 302 Found\r\nLocation: https://altrove.prova/{}\r\nContent-Length: 0\r\n\r\n", site.ticket).into_bytes()
            } else if path != format!("/{}", site.ticket) || site.left == 0 {
                b"HTTP/1.1 403 Scaduto\r\nContent-Length: 0\r\n\r\n".to_vec()
            } else if !site.range {
                [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", site.file.len()).as_bytes(), &site.file].concat()
            } else {
                site.left -= 1;
                let r = s.lines().find_map(|l| l.strip_prefix("Range: bytes=")).unwrap();
                let (a, b) = r.split_once('-').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
                let b = b.min(site.file.len() - 1);
                let mut v = format!("HTTP/1.1 206 X\r\nContent-Range: bytes {a}-{b}/{}\r\nContent-Length: {}\r\n\r\n", site.file.len(), b - a + 1).into_bytes();
                v.extend_from_slice(&site.file[a..=b]);
                if site.cut == Some(site.asks) {
                    v.truncate(v.len() / 2);
                }
                v
            };
            self.1.extend(r);
            Ok(())
        }
        fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
            assert!(self.2);
            let n = b.len().min(self.1.len());
            b[..n].copy_from_slice(&self.1[..n]);
            self.1.drain(..n);
            Ok(n)
        }
        fn ready(&mut self) -> bool {
            self.2 = !self.2;
            self.2
        }
    }

    fn site(n: usize) -> Site {
        Site { file: (0..n).map(|i| (i * i >> 7) as u8).collect(), uses: 99, left: 0, ticket: 0, cut: None, asks: 0, range: true }
    }
    fn run(s: Site, g: &mut Grab, out: &mut Vec<u8>) -> Result<(), Error> {
        let mut net = Net(Rc::new(RefCell::new(s)));
        loop {
            match g.step(&mut net)? {
                Step::Data(d) => out.extend(d),
                Step::Done => return Ok(()),
                Step::Wait => {}
            }
        }
    }

    #[test]
    fn a_pezzi_con_collegamenti_che_scadono_e_rete_che_cade() {
        let n = 3 * PIECE as usize + 777;
        let s = Site { uses: 2, cut: Some(3), ..site(n) };
        let (file, sha) = (s.file.clone(), Sha256::digest(&s.file).into());
        let mut g = Grab::new("https://sito.prova/modello", 0, Some(sha)).unwrap();
        let mut out = vec![];
        run(s, &mut g, &mut out).unwrap();
        assert!(out == file);
        assert_eq!(g.progress(), (n as u64, n as u64));
    }

    #[test]
    fn riprende() {
        let s = site(2 * PIECE as usize + 5);
        let (file, sha) = (s.file.clone(), Sha256::digest(&s.file).into());
        let mut g = Grab::new("https://sito.prova/modello", file.len() as u64, Some(sha)).unwrap();
        let mut out = file[..1_000_000].to_vec();
        g.had(&out);
        run(s, &mut g, &mut out).unwrap();
        assert!(out == file);
    }

    #[test]
    fn rifiuti() {
        let go = |s, size, sha| run(s, &mut Grab::new("https://sito.prova/modello", size, sha).unwrap(), &mut vec![]);
        assert_eq!(go(site(100), 100, Some([0; 32])), Err(Error::Digest));
        assert_eq!(go(site(100), 99, None), Err(Error::Size(100)));
        assert_eq!(go(Site { range: false, ..site(100) }, 0, None), Err(Error::NoRange));
        assert_eq!(go(Site { range: false, ..site(70 << 20) }, 0, None), Err(Error::NoRange));
        // Un sito che non risponde mai non tiene occupati per sempre.
        assert_eq!(go(Site { uses: 0, ..site(100) }, 0, None), Err(Error::Status(403)));
    }
}
