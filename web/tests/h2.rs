//! HTTP/2 contro un server scritto qui, in memoria: HPACK con gli esempi dell'RFC 7541
//! (Appendice C, Huffman e tabella dinamica), redirect, corpo grande che passa solo con
//! WINDOW_UPDATE, `br`, PING, CONTINUATION, 103, trailer, GOAWAY e riuso della connessione.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use web::h2::{encode_field, huffman_decode, Decoder};
use web::http::{Client, Connector, HttpError, Request, Stream, With};
use web::url::Url;

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn pairs(v: &[(String, String)]) -> Vec<(&str, &str)> {
    v.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect()
}

/// RFC 7541 C.6.1: risposta 302 con Huffman, indicizzata.
const C61: &str = "4882 6402 5885 aec3 771a 4b61 96d0 7abe 9410 54d4 44a8 2005 9504 0b81 66e0 82a6 2d1b ff6e 919d 29ad 1718 63c7 8f0b 97c8 e9ae 82ae 43d3";

#[test]
fn hpack_rfc7541_c4_requests_with_huffman() {
    let mut d = Decoder::new();
    let a = d.decode(&hex("8286 8441 8cf1 e3c2 e5f2 3a6b a0ab 90f4 ff")).unwrap();
    assert_eq!(pairs(&a), [(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com")]);
    assert_eq!(d.table_size(), 57);
    let b = d.decode(&hex("8286 84be 5886 a8eb 1064 9cbf")).unwrap();
    assert_eq!(b[4], ("cache-control".into(), "no-cache".into()));
    assert_eq!(d.table_size(), 110);
    let c = d.decode(&hex("8287 85bf 4088 25a8 49e9 5ba9 7d7f 8925 a849 e95b b8e8 b4bf")).unwrap();
    assert_eq!(pairs(&c)[2..], [(":path", "/index.html"), (":authority", "www.example.com"), ("custom-key", "custom-value")]);
    assert_eq!(d.table_size(), 164);
}

#[test]
fn hpack_rfc7541_c6_responses_with_eviction() {
    let mut d = Decoder::new();
    // Come nell'RFC la tabella è di 256 byte: aggiornamento di dimensione in testa.
    let mut first = hex("3fe1 01");
    first.extend(hex(C61));
    let a = d.decode(&first).unwrap();
    assert_eq!(
        pairs(&a),
        [(":status", "302"), ("cache-control", "private"), ("date", "Mon, 21 Oct 2013 20:13:21 GMT"), ("location", "https://www.example.com")]
    );
    assert_eq!(d.table_size(), 222);
    let b = d.decode(&hex("4883 640e ffc1 c0bf")).unwrap();
    assert_eq!(b[0], (":status".into(), "307".into()));
    assert_eq!(b[3], ("location".into(), "https://www.example.com".into()));
    assert_eq!(d.table_size(), 222);
    let c = d
        .decode(&hex(
            "88c1 6196 d07a be94 1054 d444 a820 0595 040b 8166 e084 a62d 1bff c05a 839b d9ab 77ad 94e7 821d d7f2 e6c7 b335 dfdf cd5b 3960 d5af 2708 7f36 72c1 ab27 0fb5 291f 9587 3160 65c0 03ed 4ee5 b106 3d50 07",
        ))
        .unwrap();
    assert_eq!(c[2], ("date".into(), "Mon, 21 Oct 2013 20:13:22 GMT".into()));
    assert_eq!(c[4], ("content-encoding".into(), "gzip".into()));
    assert_eq!(c[5], ("set-cookie".into(), "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1".into()));
    assert_eq!(d.table_size(), 215);
}

#[test]
fn hpack_rejects_bad_input() {
    assert!(huffman_decode(&[0xff, 0xff, 0xff, 0xff]).is_err()); // EOS
    assert!(huffman_decode(&[0x00]).is_err()); // riempimento non a uno
    assert!(Decoder::new().decode(&[0xff, 0x00]).is_err()); // indice fuori tabella
    assert!(Decoder::new().decode(&hex("3fe2 1f")).is_err()); // tabella oltre 4096
    let mut out = Vec::new();
    encode_field(&mut out, "x-lungo", &"v".repeat(300));
    let h = Decoder::new().decode(&out).unwrap();
    assert_eq!(h[0].1.len(), 300);
}

// ---------------------------------------------------------------------------------------------
// Server di prova.

const BIG: usize = 2_500_000;

fn big_byte(i: usize) -> u8 {
    (i * 7 + i / 1000) as u8
}

#[derive(Default)]
struct Log {
    paths: Vec<String>,
    winups: usize,
    ping_acked: bool,
    settings_acked: bool,
    conns: usize,
}

struct Srv {
    host: String,
    log: Rc<RefCell<Log>>,
    inb: Vec<u8>,
    out: VecDeque<u8>,
    preface: bool,
    dec: Decoder,
    conn_win: i64,
    stream_win: i64,
    init_win: i64,
    /// Corpo grande in uscita: (flusso, inviati).
    pending: Option<(u32, usize)>,
    served: usize,
}

fn frame(out: &mut VecDeque<u8>, t: u8, f: u8, id: u32, p: &[u8]) {
    let n = p.len();
    out.extend([(n >> 16) as u8, (n >> 8) as u8, n as u8, t, f]);
    out.extend(id.to_be_bytes());
    out.extend(p);
}

fn block(fields: &[(&str, &str)]) -> Vec<u8> {
    let mut b = Vec::new();
    for (n, v) in fields {
        encode_field(&mut b, n, v);
    }
    b
}

impl Srv {
    fn feed(&mut self, d: &[u8]) {
        self.inb.extend_from_slice(d);
        if !self.preface {
            if self.inb.len() < 24 {
                return;
            }
            assert_eq!(&self.inb[..24], b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
            self.inb.drain(..24);
            self.preface = true;
            // Impostazioni, una PRIORITY, un tipo sconosciuto e un PING: il client deve ignorare
            // le prime due e rispondere al terzo.
            frame(&mut self.out, 4, 0, 0, &[0, 3, 0, 0, 0, 100]);
            frame(&mut self.out, 2, 0, 1, &[0, 0, 0, 0, 16]);
            frame(&mut self.out, 0xbb, 0, 0, b"?");
            frame(&mut self.out, 6, 0, 0, b"12345678");
        }
        while self.inb.len() >= 9 {
            let n = (self.inb[0] as usize) << 16 | (self.inb[1] as usize) << 8 | self.inb[2] as usize;
            if self.inb.len() < 9 + n {
                break;
            }
            let (t, f) = (self.inb[3], self.inb[4]);
            let id = u32::from_be_bytes(self.inb[5..9].try_into().unwrap());
            let p: Vec<u8> = self.inb[9..9 + n].to_vec();
            self.inb.drain(..9 + n);
            self.on_frame(t, f, id, &p);
        }
        self.pump();
    }

    fn on_frame(&mut self, t: u8, f: u8, id: u32, p: &[u8]) {
        let mut log = self.log.borrow_mut();
        match t {
            4 if f & 1 != 0 => log.settings_acked = true,
            4 => {
                for c in p.chunks(6) {
                    let v = u32::from_be_bytes(c[2..6].try_into().unwrap());
                    match u16::from_be_bytes([c[0], c[1]]) {
                        2 => assert_eq!(v, 0, "push deve essere spento"),
                        4 => self.init_win = v as i64,
                        _ => {}
                    }
                }
                frame(&mut self.out, 4, 1, 0, &[]);
            }
            6 => {
                assert_eq!(f & 1, 1);
                assert_eq!(p, b"12345678");
                log.ping_acked = true;
            }
            8 => {
                let v = u32::from_be_bytes(p.try_into().unwrap()) as i64;
                if id == 0 {
                    self.conn_win += v;
                } else {
                    self.stream_win += v;
                }
                log.winups += 1;
            }
            1 => {
                assert!(f & 4 != 0 && f & 1 != 0, "GET: un solo HEADERS con END_STREAM");
                let h = self.dec.decode(p).unwrap();
                let get = |k: &str| h.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap();
                assert_eq!(get(":method"), "GET");
                assert_eq!(get(":scheme"), "https");
                assert_eq!(get(":authority"), self.host);
                assert!(h.iter().all(|(n, _)| n != "connection" && n != "host" && n.to_lowercase() == *n));
                let path = get(":path");
                log.paths.push(format!("{}{} #{id}", self.host, path));
                drop(log);
                self.respond(id, &path);
            }
            _ => {}
        }
    }

    fn respond(&mut self, id: u32, path: &str) {
        self.served += 1;
        if self.served > 2 {
            // Terza richiesta sulla stessa connessione: il server se ne va senza averla vista.
            frame(&mut self.out, 7, 0, 0, &[0, 0, 0, 3, 0, 0, 0, 0]);
            return;
        }
        match (self.host.as_str(), path) {
            ("example.com", "/") => {
                // Blocco dell'RFC diviso in HEADERS + CONTINUATION.
                let b = hex(C61);
                frame(&mut self.out, 1, 1, id, &b[..10]);
                frame(&mut self.out, 9, 4, id, &b[10..]);
            }
            ("www.example.com", "/") => {
                frame(&mut self.out, 1, 4, id, &block(&[(":status", "200"), ("content-type", "text/plain")]));
                self.stream_win = self.init_win;
                self.pending = Some((id, 0));
            }
            (_, "/br") => {
                frame(&mut self.out, 1, 4, id, &block(&[(":status", "103"), ("link", "</x.css>")]));
                frame(&mut self.out, 1, 4, id, &block(&[(":status", "200"), ("content-encoding", "br"), ("set-cookie", "a=1; Secure")]));
                let br = include_bytes!("../testdata/brotli/small_q11.br");
                let (x, y) = br.split_at(br.len() / 2);
                // Prima metà con riempimento (PADDED).
                let mut padded = vec![3u8];
                padded.extend_from_slice(x);
                padded.extend_from_slice(&[0, 0, 0]);
                frame(&mut self.out, 0, 8, id, &padded);
                frame(&mut self.out, 0, 0, id, y);
                frame(&mut self.out, 1, 5, id, &block(&[("x-trailer", "fine")]));
            }
            _ => frame(&mut self.out, 1, 5, id, &block(&[(":status", "404")])),
        }
    }

    /// Manda il corpo grande finché le finestre lo permettono.
    fn pump(&mut self) {
        while let Some((id, sent)) = self.pending {
            let n = (BIG - sent).min(16384).min(self.conn_win.min(self.stream_win).max(0) as usize);
            if n == 0 {
                return;
            }
            let d: Vec<u8> = (sent..sent + n).map(big_byte).collect();
            let end = sent + n == BIG;
            frame(&mut self.out, 0, end as u8, id, &d);
            self.conn_win -= n as i64;
            self.stream_win -= n as i64;
            self.pending = (!end).then_some((id, sent + n));
        }
    }
}

struct Mem(Rc<RefCell<Srv>>);

impl Stream for Mem {
    fn write_all(&mut self, d: &[u8]) -> Result<(), HttpError> {
        self.0.borrow_mut().feed(d);
        Ok(())
    }
    fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
        // Niente in coda = il server aspetta: qui equivale a una chiusura (EOF).
        let mut s = self.0.borrow_mut();
        let n = b.len().min(s.out.len()).min(5000);
        for (x, y) in b.iter_mut().zip(s.out.drain(..n)) {
            *x = y;
        }
        Ok(n)
    }
    fn alpn(&self) -> Option<&[u8]> {
        Some(b"h2")
    }
}

struct Net(Rc<RefCell<Log>>);

impl Connector for Net {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        assert!(tls && port == 443);
        self.0.borrow_mut().conns += 1;
        let s = Srv {
            host: host.into(),
            log: self.0.clone(),
            inb: Vec::new(),
            out: VecDeque::new(),
            preface: false,
            dec: Decoder::new(),
            conn_win: 65535,
            stream_win: 65535,
            init_win: 65535,
            pending: None,
            served: 0,
        };
        Ok(Box::new(Mem(Rc::new(RefCell::new(s)))))
    }
}

#[test]
fn h2_redirect_big_body_window_updates_br_and_goaway() {
    let log = Rc::new(RefCell::new(Log::default()));
    let mut c = Client::new(Net(log.clone())).with_policies();

    let r = c.get(&Url::parse("https://example.com/").unwrap()).unwrap();
    assert_eq!((r.status, r.version, r.redirects), (200, (2, 0), 1));
    assert_eq!(r.url.as_string(), "https://www.example.com/");
    assert_eq!(r.body.len(), BIG);
    assert!(r.body.iter().enumerate().all(|(i, &b)| b == big_byte(i)));
    assert!(log.borrow().winups >= 5, "senza WINDOW_UPDATE il corpo non passa");

    let r = c.get(&Url::parse("https://www.example.com/br").unwrap()).unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(r.body, include_bytes!("../testdata/brotli/small.txt"));
    assert_eq!(r.headers.get("link"), None, "la 103 si scarta");
    assert_eq!(r.headers.get("x-trailer"), None);

    // GOAWAY sulla terza: si riprova su una connessione nuova, con cookie salvato.
    let r = c.get(&Url::parse("https://www.example.com/br").unwrap()).unwrap();
    assert_eq!(r.body, include_bytes!("../testdata/brotli/small.txt"));

    let l = log.borrow();
    assert_eq!(l.paths, ["example.com/ #1", "www.example.com/ #1", "www.example.com/br #3", "www.example.com/br #5", "www.example.com/br #1"]);
    assert_eq!(l.conns, 3);
    assert!(l.ping_acked && l.settings_acked);
}

// ---------------------------------------------------------------------------------------------
// Tante richieste insieme.

/// Risponde solo quando ha in mano `wait` richieste: a pezzi mescolati, dall'ultima alla prima. `/no` la rifiuta la prima volta,
/// `/su` è un corpo più grande delle finestre, `/mai` non ha risposta.
struct Mix {
    log: Rc<RefCell<Vec<String>>>,
    inb: Vec<u8>,
    out: VecDeque<u8>,
    dec: Decoder,
    wait: usize,
    asked: Vec<(u32, String)>,
    /// Corpi in arrivo.
    up: std::collections::BTreeMap<u32, usize>,
    win: (i64, i64),
    refuse: bool,
}
impl Mix {
    fn feed(&mut self, d: &[u8]) {
        self.inb.extend(d);
        if self.inb.starts_with(b"PRI") {
            self.inb.drain(..24);
            // al massimo tre flussi insieme, finestre piccole
            frame(&mut self.out, 4, 0, 0, &[0, 3, 0, 0, 0, 3, 0, 4, 0, 0, 0x40, 0]);
        }
        while self.inb.len() >= 9 {
            let n = (self.inb[0] as usize) << 16 | (self.inb[1] as usize) << 8 | self.inb[2] as usize;
            if self.inb.len() < 9 + n {
                break;
            }
            let f: Vec<u8> = self.inb.drain(..9 + n).collect();
            let (id, p) = (u32::from_be_bytes(f[5..9].try_into().unwrap()), &f[9..]);
            match f[3] {
                1 => {
                    let h = self.dec.decode(p).unwrap();
                    let get = |k: &str| h.iter().find(|h| h.0 == k).unwrap().1.clone();
                    self.log.borrow_mut().push(format!("{} {} {}", get(":method"), get(":path"), get("priority")));
                    match &*get(":path") {
                        "/no" if std::mem::take(&mut self.refuse) => frame(&mut self.out, 3, 0, id, &[0, 0, 0, 7]),
                        p if f[4] & 1 != 0 => self.asked.push((id, p.into())),
                        _ => drop(self.up.insert(id, 0)),
                    }
                }
                0 => {
                    self.win.0 -= n as i64;
                    self.win.1 -= n as i64;
                    assert!(self.win.0 >= 0 && self.win.1 >= 0, "oltre la finestra");
                    let got = self.up.get_mut(&id).unwrap();
                    assert!(p.iter().enumerate().all(|(i, b)| *b == big_byte(*got + i)));
                    *got += n;
                    if f[4] & 1 != 0 {
                        self.asked.push((id, format!("{} byte", *got)));
                    } else if self.win.1 == 0 {
                        (self.win.0, self.win.1) = (self.win.0 + 16384, 16384);
                        frame(&mut self.out, 8, 0, 0, &16384u32.to_be_bytes());
                        frame(&mut self.out, 8, 0, id, &16384u32.to_be_bytes());
                    }
                }
                3 => self.log.borrow_mut().push(format!("annullata {}", u32::from_be_bytes(p.try_into().unwrap()))),
                _ => {}
            }
        }
        if self.asked.len() >= self.wait {
            self.wait = 0;
            let all: Vec<_> = self.asked.drain(..).rev().filter(|a| a.1 != "/mai").collect();
            all.iter().for_each(|a| frame(&mut self.out, 1, 4, a.0, &block(&[(":status", "200")])));
            all.iter().for_each(|a| frame(&mut self.out, 0, 0, a.0, &a.1.as_bytes()[..2]));
            all.iter().for_each(|a| frame(&mut self.out, 0, 1, a.0, &a.1.as_bytes()[2..]));
        }
    }
}
struct MixLine(Rc<RefCell<Mix>>);
impl Stream for MixLine {
    fn write_all(&mut self, d: &[u8]) -> Result<(), HttpError> {
        self.0.borrow_mut().feed(d);
        Ok(())
    }
    fn read(&mut self, _: &mut [u8]) -> Result<usize, HttpError> {
        unreachable!()
    }
    fn recv(&mut self, b: &mut [u8]) -> Result<Option<usize>, HttpError> {
        let mut s = self.0.borrow_mut();
        let n = b.len().min(s.out.len()).min(700);
        b.iter_mut().zip(s.out.drain(..n)).for_each(|(x, y)| *x = y);
        Ok(Some(n).filter(|n| *n > 0))
    }
    fn alpn(&self) -> Option<&[u8]> {
        Some(b"h2")
    }
}
struct MixNet(Rc<RefCell<Vec<String>>>, usize);
impl Connector for MixNet {
    fn connect(&mut self, _: &str, _: u16, _: bool) -> Result<Box<dyn Stream>, HttpError> {
        Ok(Box::new(MixLine(Rc::new(RefCell::new(Mix { log: self.0.clone(), inb: vec![], out: VecDeque::new(), dec: Decoder::new(), wait: self.1, asked: vec![], up: Default::default(), win: (65535, 16384), refuse: true })))))
    }
}

#[test]
fn h2_tante_richieste_su_un_collegamento() {
    let log = Rc::new(RefCell::new(vec![]));
    let mut c = Client::new(MixNet(log.clone(), 3));
    let with = With { cookies: None, cache: None, context: web::net::Context::SameSite, route: 0 };
    let get = |p: &str| Request::get(Url::parse(&format!("https://a.test{p}")).unwrap());
    let ids: Vec<u32> = ["/no", "/uno", "/due", "/tre", "/quattro"].iter().zip([4, 1, 0, 4, 2]).map(|(p, rank)| c.start(get(p), rank, with.clone())).collect();
    let up = c.start(Request { method: "POST".into(), body: (0..50_000).map(big_byte).collect(), ..get("/su") }, 2, with.clone());
    let mut all = vec![];
    (0..50).for_each(|_| all.extend(c.poll()));
    let body = |id: u32| String::from_utf8(all.iter().find(|a| a.0 == id).unwrap().1.as_ref().unwrap().body.clone()).unwrap();
    assert_eq!(ids.iter().map(|id| body(*id)).collect::<Vec<_>>(), ["/no", "/uno", "/due", "/tre", "/quattro"]);
    assert_eq!(body(up), "50000 byte");
    assert_eq!((c.connections_opened, c.busy()), (1, 0));
    // il server non ha ancora detto quante ne accetta: partono tutte, prima le più urgenti; quella rifiutata si rimanda
    assert_eq!(*log.borrow(), ["GET /due u=0, i", "GET /uno u=1", "GET /quattro u=1, i", "POST /su u=1, i", "GET /no u=4, i", "GET /tre u=4, i", "GET /no u=4, i"]);
    // una risposta che nessuno aspetta più si annulla, e il collegamento resta buono
    log.borrow_mut().clear();
    let id = c.start(get("/mai"), 0, with.clone());
    c.poll();
    c.cancel(id);
    let id = c.start(get("/poi"), 0, with);
    let all: Vec<_> = (0..5).flat_map(|_| c.poll()).collect();
    assert!(all.len() == 1 && all[0].0 == id && all[0].1.is_ok() && c.connections_opened == 1);
    assert_eq!(*log.borrow(), ["GET /mai u=0, i", "annullata 8", "GET /poi u=0, i"]);
}
