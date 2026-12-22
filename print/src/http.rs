//! HTTP/1.1 minimo per IPP (RFC 8010 §4 usa HTTP POST con `Content-Type: application/ipp`).
//! Serve sia su rete sia su IPP-over-USB, dove HTTP viaggia sugli endpoint bulk.

use crate::{Error, Out};

/// Intestazione di una POST IPP con lunghezza nota.
pub fn post_header(out: &mut Out, host: &str, path: &str, body_len: u32) -> Result<(), Error> {
    out.bytes(b"POST ")?;
    out.bytes(path.as_bytes())?;
    out.bytes(b" HTTP/1.1\r\nHost: ")?;
    out.bytes(host.as_bytes())?;
    out.bytes(b"\r\nContent-Type: application/ipp\r\nContent-Length: ")?;
    out.dec(body_len)?;
    out.bytes(b"\r\n\r\n")
}

/// Intestazione di una risposta HTTP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub status: u16,
    /// Byte occupati dall'intestazione (il corpo parte da qui).
    pub header_len: usize,
    pub content_length: Option<u32>,
    pub chunked: bool,
}

/// Legge l'intestazione. `Ok(None)` se non è ancora arrivata tutta.
pub fn parse_head(data: &[u8]) -> Result<Option<Head>, Error> {
    let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") else { return Ok(None) };
    let mut lines = data[..end].split(|&b| b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l));
    let first = lines.next().ok_or(Error::Malformed)?;
    if !first.starts_with(b"HTTP/1.") || first.len() < 12 {
        return Err(Error::Malformed);
    }
    let status = crate::ipp::parse_u32(&first[9..12]).ok_or(Error::Malformed)? as u16;
    let mut h = Head { status, header_len: end + 4, content_length: None, chunked: false };
    for l in lines {
        let Some(c) = l.iter().position(|&b| b == b':') else { continue };
        let (k, v) = (&l[..c], l[c + 1..].trim_ascii());
        if k.eq_ignore_ascii_case(b"content-length") {
            h.content_length = Some(crate::ipp::parse_u32(v).ok_or(Error::Malformed)?);
        } else if k.eq_ignore_ascii_case(b"transfer-encoding") && v.eq_ignore_ascii_case(b"chunked") {
            h.chunked = true;
        }
    }
    Ok(Some(h))
}

/// Toglie la codifica a pezzi (chunked) sul posto. Ritorna la lunghezza del corpo,
/// `Ok(None)` se manca ancora il pezzo finale.
pub fn dechunk(buf: &mut [u8]) -> Result<Option<usize>, Error> {
    let (mut r, mut w) = (0usize, 0usize);
    loop {
        let Some(eol) = buf[r..].windows(2).position(|x| x == b"\r\n") else { return Ok(None) };
        let line = &buf[r..r + eol];
        let hex = line.split(|&b| b == b';').next().unwrap_or(&[]).trim_ascii();
        if hex.is_empty() || hex.len() > 7 {
            return Err(Error::Malformed);
        }
        let mut n = 0usize;
        for &c in hex {
            n = n * 16 + (c as char).to_digit(16).ok_or(Error::Malformed)? as usize;
        }
        r += eol + 2;
        if n == 0 {
            return Ok(Some(w));
        }
        if r + n + 2 > buf.len() {
            return Ok(None);
        }
        buf.copy_within(r..r + n, w);
        w += n;
        r += n + 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post() {
        let mut buf = [0u8; 160];
        let mut out = Out::new(&mut buf);
        post_header(&mut out, "localhost", "/ipp/print", 1234).unwrap();
        let n = out.len();
        let s = core::str::from_utf8(&buf[..n]).unwrap();
        assert!(s.starts_with("POST /ipp/print HTTP/1.1\r\nHost: localhost\r\n"));
        assert!(s.ends_with("Content-Length: 1234\r\n\r\n"));
    }

    #[test]
    fn risposta_a_pezzi() {
        let mut r = b"HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r\n3;x=1\r\nefg\r\n0\r\n\r\n".to_vec();
        assert_eq!(parse_head(&r[..20]).unwrap(), None);
        let h = parse_head(&r).unwrap().unwrap();
        assert_eq!((h.status, h.chunked, h.content_length), (200, true, None));
        let body = &mut r[h.header_len..];
        let n = dechunk(body).unwrap().unwrap();
        assert_eq!(&body[..n], b"abcdefg");
    }

    #[test]
    fn pezzo_incompleto() {
        let mut b = b"10\r\nabc".to_vec();
        assert_eq!(dechunk(&mut b), Ok(None));
        let mut b = b"zz\r\n".to_vec();
        assert_eq!(dechunk(&mut b), Err(Error::Malformed));
        assert_eq!(parse_head(b"FTP 1\r\n\r\n"), Err(Error::Malformed));
    }
}
