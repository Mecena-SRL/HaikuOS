//! HTTP/1.1 sui byte che arrivano dal socket: legge una richiesta alla volta (anche a pezzi)
//! e scrive la risposta. Una richiesta per connessione (`Connection: close`): più semplice e
//! sicuro, abbastanza per WebDAV. Puro: niente rete qui dentro.
use crate::webdav::{Request, Response};
use alloc::string::String;
use alloc::vec::Vec;

/// Intestazioni oltre questa misura: richiesta rifiutata.
const MAX_HEAD: usize = 16 * 1024;
/// Corpo massimo di una richiesta (il kernel tiene tutto in memoria).
pub const MAX_BODY: usize = 16 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Bad {
    /// 400
    Malformed,
    /// 413
    TooBig,
    /// 501 (es. corpo a pezzi `chunked`)
    Unsupported,
}

impl Bad {
    pub fn status(&self) -> u16 {
        match self {
            Bad::Malformed => 400,
            Bad::TooBig => 413,
            Bad::Unsupported => 501,
        }
    }
}

#[derive(Debug, Default)]
pub struct Parsed {
    pub method: String,
    pub path: String,
    pub authorization: Option<String>,
    pub depth: Option<String>,
    pub destination: Option<String>,
    pub body: Vec<u8>,
}

impl Parsed {
    pub fn request(&self) -> Request<'_> {
        Request {
            method: &self.method,
            path: &self.path,
            authorization: self.authorization.as_deref(),
            depth: self.depth.as_deref(),
            destination: self.destination.as_deref(),
            body: &self.body,
        }
    }
}

#[derive(Default)]
pub struct Parser {
    buf: Vec<u8>,
}

impl Parser {
    pub fn new() -> Parser {
        Parser::default()
    }

    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// `Ok(None)`: servono altri byte.
    pub fn next(&mut self) -> Result<Option<Parsed>, Bad> {
        let Some(end) = self.buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            return if self.buf.len() > MAX_HEAD { Err(Bad::TooBig) } else { Ok(None) };
        };
        if end > MAX_HEAD {
            return Err(Bad::TooBig);
        }
        let head = core::str::from_utf8(&self.buf[..end]).map_err(|_| Bad::Malformed)?;
        let mut lines = head.split("\r\n");
        let first = lines.next().ok_or(Bad::Malformed)?;
        let mut parts = first.split(' ');
        let (Some(method), Some(path), Some(ver), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return Err(Bad::Malformed) };
        if !ver.starts_with("HTTP/1.") || method.is_empty() || !path.starts_with('/') && path != "*" {
            return Err(Bad::Malformed);
        }
        let mut p = Parsed { method: method.into(), path: path.into(), ..Default::default() };
        let mut len = 0usize;
        for l in lines {
            let (k, v) = l.split_once(':').ok_or(Bad::Malformed)?;
            let v = v.trim();
            match k.to_ascii_lowercase().as_str() {
                "authorization" => p.authorization = Some(v.into()),
                "depth" => p.depth = Some(v.into()),
                "destination" => p.destination = Some(v.into()),
                "content-length" => len = v.parse().map_err(|_| Bad::Malformed)?,
                "transfer-encoding" => return Err(Bad::Unsupported),
                _ => {}
            }
        }
        if len > MAX_BODY {
            return Err(Bad::TooBig);
        }
        let start = end + 4;
        if self.buf.len() < start + len {
            return Ok(None);
        }
        p.body = self.buf[start..start + len].to_vec();
        self.buf.drain(..start + len);
        Ok(Some(p))
    }
}

fn reason(s: u16) -> &'static str {
    match s {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        207 => "Multi-Status",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        501 => "Not Implemented",
        _ => "Error",
    }
}

/// Risposta pronta da spedire. `head_only`: per HEAD il corpo non si manda.
pub fn serialize(r: &Response, head_only: bool) -> Vec<u8> {
    let mut o = Vec::new();
    o.extend_from_slice(alloc::format!("HTTP/1.1 {} {}\r\n", r.status, reason(r.status)).as_bytes());
    let has = |n: &str| r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    for (k, v) in &r.headers {
        // Mai a capo dentro un valore: niente iniezione di intestazioni.
        let v: String = v.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        o.extend_from_slice(alloc::format!("{k}: {v}\r\n").as_bytes());
    }
    if !has("content-length") {
        o.extend_from_slice(alloc::format!("Content-Length: {}\r\n", r.body.len()).as_bytes());
    }
    o.extend_from_slice(b"Connection: close\r\n\r\n");
    if !head_only {
        o.extend_from_slice(&r.body);
    }
    o
}

/// Risposta a una richiesta che non si può nemmeno leggere.
pub fn bad_response(b: &Bad) -> Vec<u8> {
    serialize(&Response { status: b.status(), headers: Vec::new(), body: Vec::new() }, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_in_pieces_with_body() {
        let raw = b"PUT /Foto/a.txt HTTP/1.1\r\nHost: x\r\nAuthorization: Basic YTpi\r\nContent-Length: 5\r\n\r\nciao!";
        let mut p = Parser::new();
        for ch in raw.chunks(7) {
            assert!(p.next().unwrap().is_none() || ch.len() < 7);
            p.push(ch);
        }
        let r = p.next().unwrap().expect("richiesta completa");
        assert_eq!((r.method.as_str(), r.path.as_str()), ("PUT", "/Foto/a.txt"));
        assert_eq!(r.body, b"ciao!");
        assert_eq!(r.request().authorization, Some("Basic YTpi"));
        assert!(p.next().unwrap().is_none());
    }

    #[test]
    fn waits_for_the_whole_body() {
        let mut p = Parser::new();
        p.push(b"PUT /a HTTP/1.1\r\nContent-Length: 4\r\n\r\nab");
        assert!(p.next().unwrap().is_none());
        p.push(b"cd");
        assert_eq!(p.next().unwrap().unwrap().body, b"abcd");
    }

    #[test]
    fn refuses_bad_requests() {
        let mut p = Parser::new();
        p.push(b"GET\r\n\r\n");
        assert_eq!(p.next().unwrap_err(), Bad::Malformed);
        let mut p = Parser::new();
        p.push(b"PUT /a HTTP/1.1\r\nContent-Length: 999999999\r\n\r\n");
        assert_eq!(p.next().unwrap_err(), Bad::TooBig);
        let mut p = Parser::new();
        p.push(b"PUT /a HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n");
        assert_eq!(p.next().unwrap_err(), Bad::Unsupported);
        let mut p = Parser::new();
        p.push(&[b'a'; 20_000]);
        assert_eq!(p.next().unwrap_err(), Bad::TooBig);
    }

    #[test]
    fn serialize_adds_length_and_strips_newlines() {
        let r = Response { status: 401, headers: alloc::vec![("WWW-Authenticate".into(), "Basic\r\nX: y".into())], body: b"no".to_vec() };
        let s = String::from_utf8(serialize(&r, false)).unwrap();
        assert!(s.starts_with("HTTP/1.1 401 Unauthorized\r\n") && s.contains("Content-Length: 2\r\n") && !s.contains("\r\nX: y"));
        assert!(s.ends_with("\r\n\r\nno"));
        assert!(!String::from_utf8(serialize(&r, true)).unwrap().ends_with("no"));
    }
}
