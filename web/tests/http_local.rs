//! Client HTTP/1.1 su socket TCP reali contro un server locale scritto qui.
//! Prova keep-alive (una sola connessione per tre richieste), chunked, gzip e redirect.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use web::http::{Client, Connector, HttpError, Stream};
use web::url::Url;

struct Tcp(TcpStream);

impl Stream for Tcp {
    fn write_all(&mut self, d: &[u8]) -> Result<(), HttpError> {
        Write::write_all(&mut self.0, d).map_err(|e| HttpError::Transport(e.to_string()))
    }
    fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
        Read::read(&mut self.0, b).map_err(|e| HttpError::Transport(e.to_string()))
    }
}

struct Net;

impl Connector for Net {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        assert!(!tls);
        let s = TcpStream::connect((host, port)).map_err(|e| HttpError::Transport(e.to_string()))?;
        Ok(Box::new(Tcp(s)))
    }
}

fn serve(listener: TcpListener, accepted: Arc<AtomicUsize>) {
    let gz = include_bytes!("../testdata/dyn.gz");
    for conn in listener.incoming() {
        let conn = conn.unwrap();
        accepted.fetch_add(1, Ordering::SeqCst);
        let mut w = conn.try_clone().unwrap();
        let mut r = BufReader::new(conn);
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            let path = line.split(' ').nth(1).unwrap_or("/").to_string();
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if h == "\r\n" {
                    break;
                }
            }
            match path.as_str() {
                "/old" => {
                    w.write_all(b"HTTP/1.1 301 Moved\r\nLocation: /chunked\r\nContent-Length: 0\r\n\r\n").unwrap();
                }
                "/chunked" => {
                    w.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: text/html; charset=utf-8\r\n\r\n").unwrap();
                    for part in ["<p>", "ciao ", "mondo</p>"] {
                        write!(w, "{:x}\r\n{}\r\n", part.len(), part).unwrap();
                        w.flush().unwrap();
                    }
                    w.write_all(b"0\r\n\r\n").unwrap();
                }
                "/gz" => {
                    write!(w, "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n", gz.len()).unwrap();
                    w.write_all(gz).unwrap();
                }
                _ => {
                    w.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    break;
                }
            }
        }
    }
}

#[test]
fn real_sockets_keep_alive_chunked_gzip_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepted = Arc::new(AtomicUsize::new(0));
    let acc = accepted.clone();
    std::thread::spawn(move || serve(listener, acc));

    let base = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let mut c = Client::new(Net);

    let r = c.get(&base.join("old").unwrap()).unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(r.body, b"<p>ciao mondo</p>");
    assert_eq!(r.redirects, 1);
    assert_eq!(r.charset().as_deref(), Some("utf-8"));
    assert!(!r.secure);

    let r = c.get(&base.join("gz").unwrap()).unwrap();
    assert!(r.body.starts_with(b"riga 0: il browser"));
    assert_eq!(r.body.len(), (0..200).map(|i: i32| format!("riga {i}: il browser di HaikuOS impara a decomprimere\n").len()).sum::<usize>());

    assert_eq!(c.connections_opened, 1, "keep-alive: una sola connessione");
    let r = c.get(&base.join("missing").unwrap()).unwrap();
    assert_eq!(r.status, 404);
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
}
