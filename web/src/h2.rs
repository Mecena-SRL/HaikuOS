//! HTTP/2 (RFC 9113) con HPACK (RFC 7541), lato client e senza I/O: i byte arrivati entrano da [`Conn::push`], quelli da mandare
//! escono da `out`, e sulla stessa connessione corrono tante richieste insieme, una per flusso.
//!
//! - Prefazione, SETTINGS (push spento, finestra iniziale [`WIN`]) e relativo ACK, PING, GOAWAY,
//!   RST_STREAM, PRIORITY ignorato, HEADERS+CONTINUATION, DATA con riempimento.
//! - Controllo di flusso: WINDOW_UPDATE per connessione e flusso a metà finestra consumata;
//!   in uscita il corpo rispetta le finestre del server.
//! - L'urgenza di ogni richiesta (`priority`, RFC 9218): il server manda prima quello che serve prima.
//! - HPACK: decodifica completa (tabella dinamica, Huffman), codifica con indici statici e
//!   letterali senza indicizzazione.
//!
//! Il risultato è un [`ResponseParser`] finito, come quello di HTTP/1.1: redirect, cookie, cache e
//! `decode_body` non sanno nulla di HTTP/2.

use crate::client::End;
use crate::http::{HttpError, Request, ResponseParser, MAX_HEADER_BYTES};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::mem::take;

const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
/// Finestra di ricezione annunciata (per connessione e per flusso).
pub const WIN: u32 = 1 << 20;
const MAX_FRAME: usize = 16384;
/// Byte da mandare tenuti pronti: il resto del corpo aspetta che partano.
const READY: usize = 64 << 10;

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

const CANCEL: u32 = 8;

fn bad(s: &str) -> HttpError {
    HttpError::Transport(alloc::format!("h2: {s}"))
}

/// Stato di una connessione.
pub struct Conn {
    dec: Decoder,
    next_id: u32,
    /// Byte arrivati, fino a una trama intera.
    inp: Vec<u8>,
    /// Byte da mandare.
    pub out: Vec<u8>,
    flows: BTreeMap<u32, Flow>,
    /// Le richieste finite.
    pub(crate) done: Vec<End>,
    /// Blocco HEADERS in arrivo (con CONTINUATION): di che flusso, e se lo chiude.
    block: Option<(u32, Vec<u8>, bool)>,
    /// Dal server: finestra di invio della connessione e iniziale dei flussi, trama più grande, flussi insieme.
    send: i64,
    peer_init: i64,
    peer_frame: usize,
    peer_most: usize,
    /// Byte ricevuti e non ancora restituiti con WINDOW_UPDATE sulla connessione.
    unacked: u32,
    /// Falso dopo GOAWAY: niente richieste nuove.
    pub alive: bool,
}

/// Una richiesta e la sua risposta.
struct Flow {
    /// Il numero che ha per il cliente.
    job: u32,
    req: Rc<Request>,
    /// Byte del corpo già partiti, e quanti altri ne accetta il server.
    up: usize,
    send: i64,
    unacked: u32,
    /// È arrivato qualcosa.
    got: bool,
    p: ResponseParser,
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

/// Una connessione appena aperta: prefazione e impostazioni sono già in `out`.
impl Default for Conn {
    fn default() -> Conn {
        let mut out = PREFACE.to_vec();
        let mut set = Vec::new();
        for (k, v) in [(2u16, 0u32), (4, WIN)] {
            set.extend_from_slice(&k.to_be_bytes());
            set.extend_from_slice(&v.to_be_bytes());
        }
        frame(&mut out, SETTINGS, 0, 0, &set);
        frame(&mut out, WINUP, 0, 0, &(WIN - 65535).to_be_bytes());
        Conn { dec: Decoder::new(), next_id: 1, inp: Vec::new(), out, flows: BTreeMap::new(), done: Vec::new(), block: None, send: 65535, peer_init: 65535, peer_frame: MAX_FRAME, peer_most: 100, unacked: 0, alive: true }
    }
}

impl Conn {
    pub fn idle(&self) -> bool {
        self.flows.is_empty()
    }
    /// C'è posto per un'altra richiesta?
    pub fn room(&self) -> bool {
        self.alive && self.flows.len() < self.peer_most && self.next_id < 0x7fff_ffff
    }

    /// Comincia una richiesta (`rank` 0 = la più urgente); la risposta si scrive in `p`.
    pub fn open(&mut self, job: u32, req: Rc<Request>, rank: u8, p: ResponseParser) {
        let id = self.next_id;
        self.next_id += 2;
        let mut block = encode_request(&req);
        encode_field(&mut block, "priority", ["u=0, i", "u=1", "u=1, i", "u=2", "u=4, i"][(rank as usize).min(4)]);
        // il blocco si spezza in HEADERS + CONTINUATION oltre la dimensione di trama del server
        let mut chunks = block.chunks(self.peer_frame).peekable();
        let mut t = HEADERS;
        while let Some(c) = chunks.next() {
            let end = if t == HEADERS && req.body.is_empty() { END_STREAM } else { 0 };
            frame(&mut self.out, t, end | if chunks.peek().is_none() { END_HEADERS } else { 0 }, id, c);
            t = CONT;
        }
        self.flows.insert(id, Flow { job, req, up: 0, send: self.peer_init, unacked: 0, got: false, p });
    }

    /// Prepara quello che le finestre del server lasciano partire dei corpi.
    pub fn pump(&mut self) {
        for (id, f) in &mut self.flows {
            while f.up < f.req.body.len() && self.out.len() < READY {
                let n = self.send.min(f.send).min(self.peer_frame as i64).min((f.req.body.len() - f.up) as i64);
                if n <= 0 {
                    break;
                }
                let to = f.up + n as usize;
                frame(&mut self.out, DATA, if to == f.req.body.len() { END_STREAM } else { 0 }, *id, &f.req.body[f.up..to]);
                (f.up, f.send, self.send) = (to, f.send - n, self.send - n);
            }
        }
    }

    /// Nessuno aspetta più questa risposta.
    pub fn reset(&mut self, job: u32) {
        if let Some(id) = self.flows.iter().find(|f| f.1.job == job).map(|f| *f.0) {
            self.flows.remove(&id);
            frame(&mut self.out, RST, 0, id, &CANCEL.to_be_bytes());
        }
    }

    /// Le richieste rimaste a metà, e se era già arrivato qualcosa.
    pub fn left(self) -> impl Iterator<Item = (u32, bool)> {
        self.flows.into_values().map(|f| (f.job, f.got))
    }

    /// Altri byte dal server. L'errore è di tutta la connessione.
    pub fn push(&mut self, data: &[u8]) -> Result<(), HttpError> {
        let mut inp = take(&mut self.inp);
        inp.extend_from_slice(data);
        let mut at = 0;
        while let Some(h) = inp.get(at..at + 9) {
            let n = (h[0] as usize) << 16 | (h[1] as usize) << 8 | h[2] as usize;
            if n > MAX_FRAME {
                return Err(bad("trama troppo grande"));
            }
            let Some(p) = inp.get(at + 9..at + 9 + n) else { break };
            self.frame(h[3], h[4], be32(&h[5..]) & 0x7fff_ffff, p)?;
            at += 9 + n;
        }
        inp.drain(..at);
        self.inp = inp;
        Ok(())
    }

    fn frame(&mut self, t: u8, flags: u8, id: u32, mut p: &[u8]) -> Result<(), HttpError> {
        if self.block.is_some() && t != CONT {
            return Err(bad("CONTINUATION attesa"));
        }
        let whole = p.len() as u32;
        // riempimento (DATA, HEADERS): primo byte = lunghezza, in coda
        if (t == DATA || t == HEADERS) && flags & PADDED != 0 {
            let pad = *p.first().ok_or_else(|| bad("riempimento"))? as usize;
            p = p.get(1..p.len() - pad.min(p.len())).ok_or_else(|| bad("riempimento"))?;
        }
        if let Some(f) = self.flows.get_mut(&id) {
            f.got = true;
        }
        match t {
            DATA => {
                // la finestra conta anche il riempimento, e quello che arriva per chi non c'è più
                self.unacked += whole;
                if self.unacked >= WIN / 2 {
                    frame(&mut self.out, WINUP, 0, 0, &take(&mut self.unacked).to_be_bytes());
                }
                let Some(f) = self.flows.get_mut(&id) else { return Ok(()) };
                if let Err(e) = f.p.add(p) {
                    let job = f.job;
                    self.reset(job);
                    self.done.push((job, Err((e, true))));
                    return Ok(());
                }
                f.unacked += whole;
                if flags & END_STREAM != 0 {
                    self.end(id);
                } else if f.unacked >= WIN / 2 {
                    frame(&mut self.out, WINUP, 0, id, &take(&mut f.unacked).to_be_bytes());
                }
            }
            HEADERS => {
                let p = p.get(if flags & PRIO != 0 { 5 } else { 0 }..).ok_or_else(|| bad("HEADERS corta"))?;
                self.block = Some((id, p.to_vec(), flags & END_STREAM != 0));
            }
            CONT => {
                let Some((_, b, _)) = self.block.as_mut().filter(|b| b.0 == id) else { return Err(bad("CONTINUATION inattesa")) };
                b.extend_from_slice(p);
                if b.len() > MAX_HEADER_BYTES {
                    return Err(HttpError::HeadersTooLarge);
                }
            }
            RST if p.len() >= 4 => {
                if let Some(f) = self.flows.remove(&id) {
                    // REFUSED_STREAM: il server non l'ha toccata, si può riprovare altrove
                    self.done.push((f.job, Err((bad(&alloc::format!("flusso annullato ({})", be32(p))), be32(p) != 7))));
                }
            }
            SETTINGS if flags & ACK == 0 => {
                if p.len() % 6 != 0 || id != 0 {
                    return Err(bad("SETTINGS"));
                }
                for c in p.chunks(6) {
                    let v = be32(&c[2..]);
                    match u16::from_be_bytes([c[0], c[1]]) {
                        3 => self.peer_most = v as usize,
                        4 if v > 0x7fff_ffff => return Err(bad("finestra")),
                        4 => {
                            self.flows.values_mut().for_each(|f| f.send += v as i64 - self.peer_init);
                            self.peer_init = v as i64;
                        }
                        5 => self.peer_frame = (v as usize).clamp(MAX_FRAME, (1 << 24) - 1),
                        _ => {}
                    }
                }
                frame(&mut self.out, SETTINGS, ACK, 0, &[]);
            }
            PING if flags & ACK == 0 && p.len() == 8 => frame(&mut self.out, PING, ACK, 0, p),
            GOAWAY if p.len() >= 8 => {
                self.alive = false;
                // quelle che il server non ha visto si possono riprovare altrove
                for f in self.flows.split_off(&((be32(p) & 0x7fff_ffff).saturating_add(1))).into_values() {
                    self.done.push((f.job, Err((bad(&alloc::format!("GOAWAY ({})", be32(&p[4..]))), false))));
                }
            }
            WINUP if p.len() == 4 => {
                let v = (be32(p) & 0x7fff_ffff) as i64;
                match self.flows.get_mut(&id) {
                    _ if id == 0 => self.send += v,
                    Some(f) => f.send += v,
                    None => {}
                }
            }
            PUSH => return Err(bad("PUSH_PROMISE con push spento")),
            _ => {}
        }
        if (t == HEADERS || t == CONT) && flags & END_HEADERS != 0 {
            self.headers()?;
        }
        Ok(())
    }

    /// Un blocco di intestazioni è completo.
    fn headers(&mut self) -> Result<(), HttpError> {
        let (id, block, end) = self.block.take().unwrap_or_default();
        // va decodificato comunque: la tabella dinamica è della connessione
        let list = self.dec.decode(&block).map_err(bad)?;
        let Some(f) = self.flows.get_mut(&id) else { return Ok(()) };
        // con lo stato già scritto sono i trailer: ignorati come in HTTP/1.1
        if f.p.status == 0 {
            for (n, v) in list {
                if n == ":status" {
                    f.p.status = v.parse().unwrap_or(0);
                } else if !n.starts_with(':') {
                    f.p.headers.0.push((n, v));
                }
            }
            if !(100..600).contains(&f.p.status) || end && f.p.status < 200 {
                return Err(HttpError::BadStatusLine);
            }
            if f.p.status < 200 {
                (f.p.status, f.p.headers) = (0, Default::default());
            }
        }
        if end {
            self.end(id);
        }
        Ok(())
    }

    /// Il server ha finito con questo flusso.
    fn end(&mut self, id: u32) {
        let Some(mut f) = self.flows.remove(&id) else { return };
        if f.up < f.req.body.len() {
            // ha risposto senza volere tutto il corpo
            frame(&mut self.out, RST, 0, id, &CANCEL.to_be_bytes());
        }
        let r = if f.p.status == 0 { Err((bad("flusso chiuso senza risposta"), true)) } else { Ok(()) };
        f.p.end();
        f.p.version = (2, 0);
        self.done.push((f.job, r.map(|_| f.p)));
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
