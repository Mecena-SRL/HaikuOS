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

/// Intestazione di una POST IPP di lunghezza non nota: il corpo va a pezzi ([`chunk_head`]).
/// Ogni server IPP deve accettarla (RFC 8010 §4, RFC 9112 §7.1).
pub fn post_chunked(out: &mut Out, host: &str, path: &str) -> Result<(), Error> {
    out.bytes(b"POST ")?;
    out.bytes(path.as_bytes())?;
    out.bytes(b" HTTP/1.1\r\nHost: ")?;
    out.bytes(host.as_bytes())?;
    out.bytes(b"\r\nContent-Type: application/ipp\r\nTransfer-Encoding: chunked\r\n\r\n")
}

/// Inizio di un pezzo da `n` byte: dopo vanno i byte e [`CHUNK_END`]. `n` = 0 non si può: chiuderebbe
/// il corpo, che si chiude con [`LAST_CHUNK`].
pub fn chunk_head(out: &mut Out, n: usize) -> Result<(), Error> {
    if n == 0 || n > 0xFFF_FFFF {
        return Err(Error::Range);
    }
    let digits = (n.ilog2() / 4 + 1) as usize;
    for k in (0..digits).rev() {
        out.u8(b"0123456789abcdef"[n >> (4 * k) & 15])?;
    }
    out.bytes(b"\r\n")
}

pub const CHUNK_END: &[u8] = b"\r\n";
pub const LAST_CHUNK: &[u8] = b"0\r\n\r\n";

/// Una risposta intera all'inizio di `buf`, che arriva a pezzi qualunque: `Ok(None)` se ne manca
/// ancora. Altrimenti lo stato HTTP, dove sta il corpo (già senza la codifica a pezzi) e quanti
/// byte di `buf` erano suoi. Le risposte 1xx («Continue») si saltano.
pub fn take_reply(buf: &mut [u8]) -> Result<Option<Reply>, Error> {
    let mut from = 0;
    let h = loop {
        let Some(h) = parse_head(&buf[from..])? else { return Ok(None) };
        if h.status >= 200 {
            break h;
        }
        from += h.header_len;
    };
    let start = from + h.header_len;
    if h.chunked {
        // `dechunk` lavora sul posto: solo quando c'è tutto.
        let Some(len) = chunked_len(&buf[start..])? else { return Ok(None) };
        let n = dechunk(&mut buf[start..start + len])?.ok_or(Error::Malformed)?;
        return Ok(Some(Reply { status: h.status, body: (start, start + n), used: start + len }));
    }
    let n = h.content_length.unwrap_or(0) as usize;
    Ok((buf.len() - start >= n).then_some(Reply { status: h.status, body: (start, start + n), used: start + n }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: (usize, usize),
    pub used: usize,
}

/// Byte del corpo a pezzi, chiusura e righe finali comprese. `Ok(None)` se è incompleto.
fn chunked_len(b: &[u8]) -> Result<Option<usize>, Error> {
    let mut r = 0;
    loop {
        let Some(eol) = b[r..].windows(2).position(|x| x == b"\r\n") else {
            return if b.len() - r > 1024 { Err(Error::Malformed) } else { Ok(None) };
        };
        let n = chunk_size(&b[r..r + eol])?;
        r += eol + 2;
        if n == 0 {
            // Dopo l'ultimo pezzo: eventuali righe di coda, poi una riga vuota.
            loop {
                let Some(eol) = b[r..].windows(2).position(|x| x == b"\r\n") else { return Ok(None) };
                r += eol + 2;
                if eol == 0 {
                    return Ok(Some(r));
                }
            }
        }
        if b.len() < r + n + 2 {
            return Ok(None);
        }
        r += n + 2;
    }
}

fn chunk_size(line: &[u8]) -> Result<usize, Error> {
    let hex = line.split(|&b| b == b';').next().unwrap_or(&[]).trim_ascii();
    if hex.is_empty() || hex.len() > 7 {
        return Err(Error::Malformed);
    }
    hex.iter().try_fold(0, |n, &c| Some(n * 16 + (c as char).to_digit(16)? as usize)).ok_or(Error::Malformed)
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
        let n = chunk_size(&buf[r..r + eol])?;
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
    fn risposta_byte_per_byte() {
        // Due risposte di fila, la prima preceduta da «Continue», divise in ogni punto possibile.
        let a: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nab\r\n\r\n3\r\nefg\r\n0\r\nX: y\r\n\r\n";
        let b: &[u8] = b"HTTP/1.1 401 No\r\nContent-Length: 2\r\n\r\nno";
        let all = [a, b].concat();
        for n in 0..=all.len() {
            let mut v = all[..n].to_vec();
            let r = take_reply(&mut v).unwrap();
            assert_eq!(r.is_some(), n >= a.len(), "{n}");
            if let Some(r) = r {
                assert_eq!((r.status, &v[r.body.0..r.body.1], r.used), (200, &b"ab\r\nefg"[..], a.len()));
            } else {
                assert_eq!(v, all[..n], "una risposta a metà non si tocca");
            }
        }
        let r = take_reply(&mut b.to_vec()).unwrap().unwrap();
        assert_eq!((r.status, r.used), (401, b.len()));
        assert!(take_reply(&mut b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n".to_vec()).is_err());
    }

    #[test]
    fn invio_a_pezzi() {
        let mut buf = [0u8; 200];
        let mut o = Out::new(&mut buf);
        post_chunked(&mut o, "localhost", "/ipp/print").unwrap();
        let from = o.len();
        for n in [1usize, 15, 16, 26] {
            chunk_head(&mut o, n).unwrap();
            o.bytes(&[b'x'; 26][..n]).unwrap();
            o.bytes(CHUNK_END).unwrap();
        }
        o.bytes(LAST_CHUNK).unwrap();
        assert_eq!(chunk_head(&mut o, 0), Err(Error::Range));
        let n = o.len();
        assert!(buf[from..].starts_with(b"1\r\nx\r\nf\r\n"));
        assert_eq!(dechunk(&mut buf[from..n]), Ok(Some(58)));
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
