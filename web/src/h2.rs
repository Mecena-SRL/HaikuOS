//! HTTP/2 (RFC 9113) con HPACK (RFC 7541), lato client, una richiesta alla volta per connessione.
//!
//! - Prefazione, SETTINGS (push spento, finestra iniziale [`WIN`]) e relativo ACK, PING, GOAWAY,
//!   RST_STREAM, PRIORITY ignorato, HEADERS+CONTINUATION, DATA con riempimento.
//! - Controllo di flusso: WINDOW_UPDATE per connessione e flusso a metà finestra consumata;
//!   in uscita il corpo rispetta le finestre del server.
//! - HPACK: decodifica completa (tabella dinamica, Huffman), codifica con indici statici e
//!   letterali senza indicizzazione.
//!
//! Il risultato entra nella [`crate::http::Response`] di sempre: redirect, cookie, cache e
//! `decode_body` non sanno nulla di HTTP/2.

use crate::http::{Headers, HttpError, Request, Stream, MAX_HEADER_BYTES};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
/// Finestra di ricezione annunciata (per connessione e per flusso).
pub const WIN: u32 = 1 << 20;
const MAX_FRAME: usize = 16384;

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const RST: u8 = 3;
const SETTINGS: u8 = 4;
const PUSH: u8 = 5;
const PING: u8 = 6;
const GOAWAY: u8 = 7;
const WINUP: u8 = 8;
const CONT: u8 = 9;

const END_STREAM: u8 = 1;
const ACK: u8 = 1;
const END_HEADERS: u8 = 4;
const PADDED: u8 = 8;
const PRIO: u8 = 0x20;

fn bad(s: &str) -> HttpError {
    HttpError::Transport(alloc::format!("h2: {s}"))
}

/// Stato di una connessione HTTP/2 (resta nel pool del client con il suo flusso di byte).
pub struct Conn {
    dec: Decoder,
    next_id: u32,
    buf: Vec<u8>,
    /// Finestre di invio: connessione e valore iniziale dei flussi (dal server).
    send_conn: i64,
    peer_init: i64,
    peer_frame: usize,
    /// Byte ricevuti e non ancora restituiti con WINDOW_UPDATE sulla connessione.
    unacked: u32,
    /// Falso dopo GOAWAY o errori: non si riusa.
    pub alive: bool,
}

/// Il flusso della richiesta in corso.
struct St {
    id: u32,
    status: u16,
    headers: Headers,
    body: Vec<u8>,
    done: bool,
    /// Blocco HEADERS in arrivo (con CONTINUATION) e se chiude il flusso.
    block: Option<(u32, Vec<u8>, bool)>,
    send: i64,
    unacked: u32,
    got: bool,
    /// Byte che il corpo può avere.
    most: usize,
}

fn frame(out: &mut Vec<u8>, t: u8, flags: u8, id: u32, payload: &[u8]) {
    let n = payload.len() as u32;
    out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8, t, flags]);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(payload);
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

impl Conn {
    /// Manda prefazione e impostazioni su un flusso TLS che ha negoziato `h2`.
    pub fn start(s: &mut dyn Stream) -> Result<Conn, HttpError> {
        let mut out = PREFACE.to_vec();
        let mut set = Vec::new();
        for (k, v) in [(2u16, 0u32), (4, WIN)] {
            set.extend_from_slice(&k.to_be_bytes());
            set.extend_from_slice(&v.to_be_bytes());
        }
        frame(&mut out, SETTINGS, 0, 0, &set);
        frame(&mut out, WINUP, 0, 0, &(WIN - 65535).to_be_bytes());
        s.write_all(&out)?;
        Ok(Conn { dec: Decoder::new(), next_id: 1, buf: Vec::new(), send_conn: 65535, peer_init: 65535, peer_frame: MAX_FRAME, unacked: 0, alive: true })
    }

    /// Una richiesta completa: (stato, intestazioni, corpo ancora codificato). Errore con `true`
    /// se il server aveva già risposto qualcosa su questo flusso (non si può riprovare).
    pub fn request(&mut self, s: &mut dyn Stream, req: &Request, head: bool, most: usize) -> Result<(u16, Headers, Vec<u8>), (HttpError, bool)> {
        let id = self.next_id;
        self.next_id += 2;
        if self.next_id > 0x7fff_ffff {
            self.alive = false;
        }
        let r = self.exchange(s, req, head, id, most);
        if r.is_err() {
            self.alive = false;
        }
        r
    }

    fn exchange(&mut self, s: &mut dyn Stream, req: &Request, head: bool, id: u32, most: usize) -> Result<(u16, Headers, Vec<u8>), (HttpError, bool)> {
        let mut st = St { id, status: 0, headers: Headers::default(), body: Vec::new(), done: false, block: None, send: self.peer_init, unacked: 0, got: false, most };
        let block = encode_request(req);
        let body = &req.body;
        let mut out = Vec::new();
        // Il blocco si spezza in HEADERS + CONTINUATION oltre la dimensione di trama del server.
        let mut chunks = block.chunks(self.peer_frame).peekable();
        let mut first = true;
        while let Some(c) = chunks.next() {
            let last = chunks.peek().is_none();
            let (t, mut f) = if first { (HEADERS, if body.is_empty() { END_STREAM } else { 0 }) } else { (CONT, 0) };
            if last {
                f |= END_HEADERS;
            }
            frame(&mut out, t, f, id, c);
            first = false;
        }
        s.write_all(&out).map_err(|e| (e, false))?;
        let mut sent = 0;
        while sent < body.len() {
            let room = self.send_conn.min(st.send).min(self.peer_frame as i64);
            if room <= 0 {
                self.step(s, &mut st)?;
                continue;
            }
            let n = (room as usize).min(body.len() - sent);
            let mut out = Vec::new();
            frame(&mut out, DATA, if sent + n == body.len() { END_STREAM } else { 0 }, id, &body[sent..sent + n]);
            s.write_all(&out).map_err(|e| (e, st.got))?;
            sent += n;
            self.send_conn -= n as i64;
            st.send -= n as i64;
        }
        while !st.done {
            self.step(s, &mut st)?;
        }
        if head {
            st.body.clear();
        }
        Ok((st.status, st.headers, st.body))
    }

    /// Legge una trama intera. `None` = connessione chiusa.
    fn read_frame(&mut self, s: &mut dyn Stream) -> Result<Option<(u8, u8, u32, Vec<u8>)>, HttpError> {
        let mut tmp = [0u8; 8192];
        loop {
            if self.buf.len() >= 9 {
                let n = (self.buf[0] as usize) << 16 | (self.buf[1] as usize) << 8 | self.buf[2] as usize;
                if n > MAX_FRAME {
                    return Err(bad("trama troppo grande"));
                }
                if self.buf.len() >= 9 + n {
                    let (t, f, id) = (self.buf[3], self.buf[4], be32(&self.buf[5..9]) & 0x7fff_ffff);
                    let p = self.buf[9..9 + n].to_vec();
                    self.buf.drain(..9 + n);
                    return Ok(Some((t, f, id, p)));
                }
            }
            let got = s.read(&mut tmp)?;
            if got == 0 {
                return Ok(None);
            }
            self.buf.extend_from_slice(&tmp[..got]);
        }
    }

    /// Elabora la prossima trama.
    fn step(&mut self, s: &mut dyn Stream, st: &mut St) -> Result<(), (HttpError, bool)> {
        let got = st.got;
        let (t, f, id, mut p) = match self.read_frame(s).map_err(|e| (e, got))? {
            Some(x) => x,
            None => return Err((HttpError::UnexpectedEof, got)),
        };
        if id == st.id {
            st.got = true;
        }
        let e = |m: &str| (bad(m), true);
        if st.block.is_some() && t != CONT {
            return Err(e("CONTINUATION attesa"));
        }
        // Riempimento (DATA, HEADERS): primo byte = lunghezza, in coda.
        if (t == DATA || t == HEADERS) && f & PADDED != 0 {
            let pad = *p.first().ok_or_else(|| e("riempimento"))? as usize;
            if pad + 1 > p.len() {
                return Err(e("riempimento"));
            }
            p.truncate(p.len() - pad);
            p.remove(0);
        }
        let mut out = Vec::new();
        match t {
            DATA => {
                let n = p.len() as u32;
                self.unacked += n;
                if id == st.id && !st.done {
                    if st.body.len() + p.len() > st.most {
                        return Err((HttpError::BodyTooLarge, true));
                    }
                    st.body.extend_from_slice(&p);
                    st.unacked += n;
                    st.done = f & END_STREAM != 0;
                    if !st.done && st.unacked >= WIN / 2 {
                        frame(&mut out, WINUP, 0, id, &st.unacked.to_be_bytes());
                        st.unacked = 0;
                    }
                }
                if self.unacked >= WIN / 2 {
                    frame(&mut out, WINUP, 0, 0, &self.unacked.to_be_bytes());
                    self.unacked = 0;
                }
            }
            HEADERS => {
                let skip = if f & PRIO != 0 { 5 } else { 0 };
                if p.len() < skip {
                    return Err(e("HEADERS corta"));
                }
                st.block = Some((id, p[skip..].to_vec(), f & END_STREAM != 0));
                if f & END_HEADERS != 0 {
                    self.headers_done(st)?;
                }
            }
            CONT => {
                let Some((bid, b, _)) = st.block.as_mut() else { return Err(e("CONTINUATION inattesa")) };
                if *bid != id {
                    return Err(e("CONTINUATION di un altro flusso"));
                }
                b.extend_from_slice(&p);
                if b.len() > MAX_HEADER_BYTES {
                    return Err((HttpError::HeadersTooLarge, true));
                }
                if f & END_HEADERS != 0 {
                    self.headers_done(st)?;
                }
            }
            RST if id == st.id && p.len() >= 4 => {
                let code = be32(&p);
                // REFUSED_STREAM: il server non l'ha toccato, si può riprovare altrove.
                return Err((bad(&alloc::format!("flusso annullato ({code})")), code != 7));
            }
            SETTINGS if f & ACK == 0 => {
                if p.len() % 6 != 0 || id != 0 {
                    return Err(e("SETTINGS"));
                }
                for c in p.chunks(6) {
                    let v = be32(&c[2..]);
                    match u16::from_be_bytes([c[0], c[1]]) {
                        4 => {
                            if v > 0x7fff_ffff {
                                return Err(e("finestra"));
                            }
                            st.send += v as i64 - self.peer_init;
                            self.peer_init = v as i64;
                        }
                        5 => self.peer_frame = (v as usize).clamp(MAX_FRAME, (1 << 24) - 1),
                        _ => {}
                    }
                }
                frame(&mut out, SETTINGS, ACK, 0, &[]);
            }
            PING if f & ACK == 0 && p.len() == 8 => frame(&mut out, PING, ACK, 0, &p),
            GOAWAY if p.len() >= 8 => {
                self.alive = false;
                if be32(&p) & 0x7fff_ffff < st.id {
                    return Err((bad(&alloc::format!("GOAWAY ({})", be32(&p[4..]))), false));
                }
            }
            WINUP if p.len() == 4 => {
                let v = (be32(&p) & 0x7fff_ffff) as i64;
                if id == 0 {
                    self.send_conn += v;
                } else if id == st.id {
                    st.send += v;
                }
            }
            PUSH => return Err(e("PUSH_PROMISE con push spento")),
            _ => {}
        }
        if !out.is_empty() {
            s.write_all(&out).map_err(|x| (x, st.got))?;
        }
        Ok(())
    }

    fn headers_done(&mut self, st: &mut St) -> Result<(), (HttpError, bool)> {
        let (id, block, end) = st.block.take().unwrap_or_default();
        // Va decodificato comunque: la tabella dinamica è della connessione.
        let list = self.dec.decode(&block).map_err(|m| (bad(m), true))?;
        if id != st.id || st.done {
            return Ok(());
        }
        if st.status != 0 {
            // Trailer: ignorati come in HTTP/1.1.
            st.done = end;
            return Ok(());
        }
        let mut h = Headers::default();
        let mut status = 0;
        for (n, v) in list {
            if n == ":status" {
                status = v.parse().map_err(|_| (HttpError::BadStatusLine, true))?;
            } else if !n.starts_with(':') {
                h.0.push((n, v));
            }
        }
        if !(100..600).contains(&status) {
            return Err((HttpError::BadStatusLine, true));
        }
        if status >= 200 {
            st.status = status;
            st.headers = h;
        }
        st.done = end;
        if st.done && st.status == 0 {
            return Err((bad("flusso chiuso senza risposta"), true));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// HPACK.

const STATIC: [(&str, &str); 61] = [
    (":authority", ""), (":method", "GET"), (":method", "POST"), (":path", "/"), (":path", "/index.html"),
    (":scheme", "http"), (":scheme", "https"), (":status", "200"), (":status", "204"), (":status", "206"),
    (":status", "304"), (":status", "400"), (":status", "404"), (":status", "500"), ("accept-charset", ""),
    ("accept-encoding", "gzip, deflate"), ("accept-language", ""), ("accept-ranges", ""), ("accept", ""),
    ("access-control-allow-origin", ""), ("age", ""), ("allow", ""), ("authorization", ""), ("cache-control", ""),
    ("content-disposition", ""), ("content-encoding", ""), ("content-language", ""), ("content-length", ""),
    ("content-location", ""), ("content-range", ""), ("content-type", ""), ("cookie", ""), ("date", ""), ("etag", ""),
    ("expect", ""), ("expires", ""), ("from", ""), ("host", ""), ("if-match", ""), ("if-modified-since", ""),
    ("if-none-match", ""), ("if-range", ""), ("if-unmodified-since", ""), ("last-modified", ""), ("link", ""),
    ("location", ""), ("max-forwards", ""), ("proxy-authenticate", ""), ("proxy-authorization", ""), ("range", ""),
    ("referer", ""), ("refresh", ""), ("retry-after", ""), ("server", ""), ("set-cookie", ""),
    ("strict-transport-security", ""), ("transfer-encoding", ""), ("user-agent", ""), ("vary", ""), ("via", ""),
    ("www-authenticate", ""),
];

/// Lunghezze dei codici Huffman (RFC 7541 App. B), simboli 0..=256: il codice è canonico,
/// quindi basta la lunghezza per ricostruirlo.
const HLEN: [u8; 257] = [
    13, 23, 28, 28, 28, 28, 28, 28, 28, 24, 30, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 28,
    6, 10, 10, 12, 13, 6, 8, 11, 10, 10, 8, 11, 8, 6, 6, 6, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 7, 8, 15, 6, 12, 10, 13, 6, 7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 7, 8, 13, 19, 13, 14, 6, 15, 5, 6, 5, 6, 5, 6, 6, 6, 5, 7, 7, 6, 6, 6, 5, 6, 7, 6, 5, 5, 6,
    7, 7, 7, 7, 7, 15, 11, 14, 13, 28, 20, 22, 20, 20, 22, 22, 22, 23, 22, 23, 23, 23, 23, 23, 24, 23, 24, 24, 22, 23, 24, 23, 23, 23, 23,
    21, 22, 23, 22, 23, 23, 24, 22, 21, 20, 22, 22, 23, 23, 21, 23, 22, 22, 24, 21, 22, 23, 23, 21, 21, 22, 21, 23, 22, 23, 23, 20, 22, 22,
    22, 23, 22, 22, 23, 26, 26, 20, 19, 22, 23, 22, 25, 26, 26, 26, 27, 27, 26, 24, 25, 19, 21, 26, 27, 27, 26, 27, 24, 21, 21, 26, 26, 28,
    27, 27, 27, 20, 24, 20, 21, 22, 21, 21, 23, 22, 22, 25, 25, 24, 24, 26, 23, 26, 27, 26, 26, 27, 27, 27, 27, 27, 28, 27, 27, 27, 27, 27,
    26, 30,
];

/// Tabelle canoniche: simboli ordinati per (lunghezza, simbolo), primo codice e posizione per lunghezza.
struct Canon {
    sym: [u16; 257],
    first: [u32; 31],
    off: [u16; 31],
    count: [u16; 31],
}

const CANON: Canon = {
    let mut c = Canon { sym: [0; 257], first: [0; 31], off: [0; 31], count: [0; 31] };
    let mut i = 0;
    while i < 257 {
        c.count[HLEN[i] as usize] += 1;
        i += 1;
    }
    let (mut code, mut pos, mut l) = (0u32, 0u16, 1);
    while l <= 30 {
        c.first[l] = code;
        c.off[l] = pos;
        let mut s = 0;
        while s < 257 {
            if HLEN[s] as usize == l {
                c.sym[pos as usize] = s as u16;
                pos += 1;
            }
            s += 1;
        }
        code = (code + c.count[l] as u32) << 1;
        l += 1;
    }
    c
};

pub fn huffman_decode(data: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut out = Vec::with_capacity(data.len() * 8 / 5);
    let (mut code, mut len) = (0u32, 0usize);
    for &b in data {
        for k in (0..8).rev() {
            code = code << 1 | (b >> k & 1) as u32;
            len += 1;
            let i = code.wrapping_sub(CANON.first[len]);
            if i < CANON.count[len] as u32 {
                match CANON.sym[(CANON.off[len] as u32 + i) as usize] {
                    256 => return Err("EOS nella stringa"),
                    s => out.push(s as u8),
                }
                code = 0;
                len = 0;
            } else if len == 30 {
                return Err("codice Huffman");
            }
        }
    }
    // Coda: al più 7 bit, tutti a uno (prefisso di EOS).
    if len > 7 || code != (1 << len) - 1 {
        return Err("riempimento Huffman");
    }
    Ok(out)
}

fn int(b: &[u8], pos: &mut usize, prefix: u8) -> Result<usize, &'static str> {
    let mask = (1usize << prefix) - 1;
    let first = *b.get(*pos).ok_or("intero troncato")?;
    *pos += 1;
    let mut v = first as usize & mask;
    if v < mask {
        return Ok(v);
    }
    let mut m = 0;
    loop {
        let c = *b.get(*pos).ok_or("intero troncato")?;
        *pos += 1;
        v += ((c & 127) as usize) << m;
        m += 7;
        if c & 128 == 0 {
            return Ok(v);
        }
        if m > 28 {
            return Err("intero troppo grande");
        }
    }
}

fn string(b: &[u8], pos: &mut usize) -> Result<String, &'static str> {
    let huff = b.get(*pos).ok_or("stringa troncata")? & 128 != 0;
    let n = int(b, pos, 7)?;
    let raw = b.get(*pos..*pos + n).ok_or("stringa troncata")?;
    *pos += n;
    let v = if huff { huffman_decode(raw)? } else { raw.to_vec() };
    Ok(String::from_utf8_lossy(&v).into_owned())
}

/// Decodificatore con tabella dinamica (la più recente in testa).
pub struct Decoder {
    table: Vec<(String, String)>,
    size: usize,
    max: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Decoder { table: Vec::new(), size: 0, max: 4096 }
    }

    pub fn table_size(&self) -> usize {
        self.size
    }

    fn entry(&self, i: usize) -> Result<(String, String), &'static str> {
        match i {
            1..=61 => Ok((STATIC[i - 1].0.to_string(), STATIC[i - 1].1.to_string())),
            _ => self.table.get(i.wrapping_sub(62)).cloned().ok_or("indice HPACK"),
        }
    }

    fn evict(&mut self) {
        while self.size > self.max {
            let (n, v) = self.table.pop().unwrap_or_default();
            self.size -= n.len() + v.len() + 32;
        }
    }

    pub fn decode(&mut self, b: &[u8]) -> Result<Vec<(String, String)>, &'static str> {
        let mut out = Vec::new();
        let (mut pos, mut total) = (0, 0);
        while pos < b.len() {
            let c = b[pos];
            let (n, v) = if c & 0x80 != 0 {
                let i = int(b, &mut pos, 7)?;
                self.entry(i)?
            } else if c & 0xe0 == 0x20 {
                let m = int(b, &mut pos, 5)?;
                if m > 4096 {
                    return Err("tabella HPACK troppo grande");
                }
                self.max = m;
                self.evict();
                continue;
            } else {
                // 01: con indicizzazione (6 bit); 0000 / 0001: senza (4 bit).
                let idx = c & 0xc0 == 0x40;
                let i = int(b, &mut pos, if idx { 6 } else { 4 })?;
                let n = if i == 0 { string(b, &mut pos)? } else { self.entry(i)?.0 };
                let v = string(b, &mut pos)?;
                if idx {
                    self.size += n.len() + v.len() + 32;
                    self.table.insert(0, (n.clone(), v.clone()));
                    self.evict();
                }
                (n, v)
            };
            total += n.len() + v.len() + 32;
            if total > MAX_HEADER_BYTES {
                return Err("intestazioni troppo grandi");
            }
            out.push((n, v));
        }
        Ok(out)
    }
}

fn put_int(out: &mut Vec<u8>, flags: u8, prefix: u8, mut v: usize) {
    let mask = (1usize << prefix) - 1;
    if v < mask {
        out.push(flags | v as u8);
        return;
    }
    out.push(flags | mask as u8);
    v -= mask;
    while v >= 128 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Un campo: indice statico se c'è uguale, altrimenti letterale senza indicizzazione.
pub fn encode_field(out: &mut Vec<u8>, name: &str, value: &str) {
    if let Some(i) = STATIC.iter().position(|&(n, v)| n == name && v == value && !v.is_empty()) {
        return put_int(out, 0x80, 7, i + 1);
    }
    match STATIC.iter().position(|&(n, _)| n == name) {
        Some(i) => put_int(out, 0, 4, i + 1),
        None => {
            out.push(0);
            put_int(out, 0, 7, name.len());
            out.extend_from_slice(name.as_bytes());
        }
    }
    put_int(out, 0, 7, value.len());
    out.extend_from_slice(value.as_bytes());
}

/// Blocco di intestazioni di una richiesta: pseudo-campi, poi i campi in minuscolo senza
/// quelli propri della connessione (RFC 9113 §8.2.2).
pub fn encode_request(req: &Request) -> Vec<u8> {
    let h = req.full_headers();
    let mut out = Vec::new();
    encode_field(&mut out, ":method", &req.method);
    encode_field(&mut out, ":scheme", req.url.scheme());
    encode_field(&mut out, ":authority", h.get("host").unwrap_or(""));
    encode_field(&mut out, ":path", &req.url.request_target());
    for (n, v) in &h.0 {
        let n = n.to_ascii_lowercase();
        if !matches!(n.as_str(), "host" | "connection" | "keep-alive" | "proxy-connection" | "transfer-encoding" | "upgrade" | "te") {
            encode_field(&mut out, &n, v);
        }
    }
    out
}
