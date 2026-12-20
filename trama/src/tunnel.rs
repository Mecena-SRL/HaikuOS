//! Tunnel diretto fra due telefoni, uno per conversazione: WireGuard (`haiku-wg`) con le chiavi
//! d'identità dei due e una chiave condivisa dedicata (quella dell'incontro Trama). Senza server:
//! si apre dentro la finestra (`finestre`), si scambiano le buste, si chiude. Sans-io: il chiamante
//! porta i datagrammi UDP, l'ora e la casualità.
use crate::{Identity, Public};
use alloc::vec;
use alloc::vec::Vec;
use haiku_wg::{tai64n, Peer, Recv};

/// Una busta più grande si spezza in pezzi da `CHUNK` byte (testa di 4 byte: numero della busta,
/// pezzo, pezzi); oltre `MAX_PAYLOAD` non si manda (come il relay).
pub const MAX_PAYLOAD: usize = 16 * 1024;
pub const CHUNK: usize = 1000;

pub enum Out {
    /// Datagramma da mandare all'altro telefono.
    Send(Vec<u8>),
    /// Busta arrivata (si apre con `Identity::open_sealed`).
    Deliver(Vec<u8>),
}

pub struct Tunnel {
    p: Peer,
    /// Buste in attesa che il tunnel sia stabilito.
    queue: Vec<Vec<u8>>,
    next_id: u16,
    /// Buste in arrivo a pezzi: (numero, pezzi attesi, pezzi arrivati).
    parts: Vec<(u16, Vec<Option<Vec<u8>>>)>,
}

fn wrap(payload: &[u8]) -> Vec<u8> {
    // Pacchetto IPv4 minimo (protocollo 253, sperimentale): WireGuard porta pacchetti IP.
    let len = 20 + payload.len();
    let mut p = vec![0x45, 0, (len >> 8) as u8, len as u8, 0, 0, 0, 0, 64, 253, 0, 0, 10, 0, 0, 1, 10, 0, 0, 2];
    p.extend_from_slice(payload);
    p
}

impl Tunnel {
    /// `shared`: segreto dell'incontro dei due (uguale da entrambe le parti), da cui esce la chiave
    /// d'accesso dedicata della conversazione; `index`: casuale.
    pub fn new(me: &Identity, peer: &Public, shared: [u8; 32], index: u32) -> Tunnel {
        let psk = crate::mac(&shared, &[b"trama-tunnel"]);
        Tunnel { p: Peer::new(me.agree_secret(), peer.agree, Some(psk), index), queue: Vec::new(), next_id: 0, parts: Vec::new() }
    }

    pub fn established(&self, now_ms: u64) -> bool {
        self.p.established(now_ms)
    }

    /// Apre la porta: il primo datagramma (stretta di mano) da mandare all'altro.
    pub fn hello(&mut self, rand: [u8; 32], unix_s: u64) -> Option<Vec<u8>> {
        let mut m = [0u8; 256];
        let n = self.p.initiate(rand, tai64n(unix_s, 0), &mut m).ok()?;
        Some(m[..n].to_vec())
    }

    /// Mette una busta in coda; se il tunnel c'è parte subito. Falso se è troppo grande.
    pub fn send(&mut self, now_ms: u64, blob: &[u8]) -> Option<Vec<Out>> {
        if blob.len() > MAX_PAYLOAD {
            return None;
        }
        self.queue.push(blob.to_vec());
        Some(self.flush(now_ms))
    }

    fn flush(&mut self, now_ms: u64) -> Vec<Out> {
        let mut out = Vec::new();
        if self.p.established(now_ms) {
            for b in core::mem::take(&mut self.queue) {
                self.next_id = self.next_id.wrapping_add(1);
                let total = b.len().div_ceil(CHUNK).max(1);
                for (k, piece) in b.chunks(CHUNK).enumerate() {
                    let mut body = [&self.next_id.to_le_bytes()[..], &[k as u8, total as u8]].concat();
                    body.extend(piece);
                    let mut buf = vec![0u8; body.len() + 20 + 64];
                    if let Ok(n) = self.p.encrypt(now_ms, &wrap(&body), &mut buf) {
                        out.push(Out::Send(buf[..n].to_vec()));
                    }
                }
            }
        }
        out
    }

    /// Un datagramma dell'altro: risposte da mandare, buste arrivate, buste in coda ora spedibili.
    pub fn on_datagram(&mut self, rand: [u8; 32], now_ms: u64, dg: &[u8]) -> Vec<Out> {
        let mut buf = vec![0u8; dg.len().max(256) + 64];
        let mut out = Vec::new();
        match self.p.receive(rand, now_ms, dg, &mut buf) {
            Ok(Recv::Reply(r)) => out.push(Out::Send(r.to_vec())),
            Ok(Recv::Packet(p)) if p.len() > 24 => {
                if let Some(b) = self.piece(&p[20..]) {
                    out.push(Out::Deliver(b));
                }
            }
            _ => {}
        }
        out.extend(self.flush(now_ms));
        out
    }

    /// Un pezzo arrivato: la busta intera quando ci sono tutti.
    fn piece(&mut self, b: &[u8]) -> Option<Vec<u8>> {
        let (id, k, total) = (u16::from_le_bytes([b[0], b[1]]), b[2] as usize, b[3] as usize);
        if total == 0 || k >= total || total > MAX_PAYLOAD / CHUNK + 1 {
            return None;
        }
        let at = match self.parts.iter().position(|p| p.0 == id) {
            Some(a) => a,
            None => {
                if self.parts.len() >= 8 {
                    self.parts.remove(0);
                }
                self.parts.push((id, vec![None; total]));
                self.parts.len() - 1
            }
        };
        let slot = self.parts[at].1.get_mut(k)?;
        *slot = Some(b[4..].to_vec());
        if self.parts[at].1.iter().all(|p| p.is_some()) {
            let (_, v) = self.parts.remove(at);
            return Some(v.into_iter().flatten().flatten().collect());
        }
        None
    }

    /// Buste ancora in attesa (la finestra si è chiusa prima che il tunnel si aprisse).
    pub fn waiting(&self) -> usize {
        self.queue.len()
    }
}
