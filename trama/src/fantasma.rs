//! Modo Fantasma: la busta viaggia in tre salti a cipolla, in celle tutte della stessa lunghezza.
//! Ogni salto apre solo il suo strato e vede da chi gli è arrivata e a chi la passa; l'ultimo
//! consegna. Ogni strato è una busta sigillata (`seal_for`) con una chiave effimera nuova. Lo
//! strato che resta dopo l'apertura è più corto: chi lo passa lo riempie con byte casuali fino
//! alla lunghezza di cella (il salto dopo sa quanto è lungo il suo strato: la rotta è sempre di
//! tre salti). Fuori dai salti tutte le celle sembrano uguali e di uguale lunghezza.
use crate::{mac, seal_for, Error, Identity};
use alloc::vec::Vec;

/// Quanto può portare una cella (un datagramma `P` del relay, 1037 byte, e il suo indirizzo ci stanno).
pub const PAYLOAD: usize = 1056;
/// Costo di una busta sigillata: marcatore, chiave effimera, etichetta.
const SEAL: usize = 1 + 32 + 16;
/// Lunghezza dello strato dell'ultimo salto, del secondo e del primo.
const L2: usize = 3 + PAYLOAD + SEAL;
const L1: usize = 7 + L2 + SEAL;
const L0: usize = 7 + L1 + SEAL;
const LAYERS: [usize; 3] = [L0, L1, L2];
/// Lunghezza di ogni cella che viaggia.
pub const CELL: usize = L0;

/// Un salto: la sua chiave di accordo e dove manda ciò che esce da lui (IPv4 + porta).
#[derive(Clone, Copy)]
pub struct Hop {
    pub agree: [u8; 32],
    pub next: ([u8; 4], u16),
}

pub enum Peeled {
    /// Passa la cella (già lunga `CELL`) a `next`.
    Forward { next: ([u8; 4], u16), cell: Vec<u8> },
    /// È arrivata: il contenuto è per me.
    Deliver(Vec<u8>),
}

/// Riempimento: byte che sembrano casuali, derivati da 32 byte freschi.
fn fill(rnd: &[u8; 32], n: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(n + 32);
    let mut i = 0u32;
    while v.len() < n {
        v.extend_from_slice(&mac(rnd, &[b"trama-fantasma-pad", &i.to_le_bytes()]));
        i += 1;
    }
    v.truncate(n);
    v
}

/// Incarta `payload` (al massimo `PAYLOAD` byte) per tre salti, il primo è quello a cui si manda.
/// `seeds`: una chiave effimera fresca per salto; `rnd`: casualità per il riempimento.
pub fn wrap(hops: &[Hop; 3], seeds: &[[u8; 32]; 3], rnd: &[u8; 32], payload: &[u8]) -> Result<Vec<u8>, Error> {
    if payload.len() > PAYLOAD {
        return Err(Error::Message);
    }
    let mut pt = [&[1u8][..], &(payload.len() as u16).to_le_bytes(), payload, &fill(rnd, PAYLOAD - payload.len())].concat();
    let mut blob = seal_for(&hops[2].agree, &seeds[2], &pt)?;
    for i in (0..2).rev() {
        pt = [&[0u8][..], &hops[i].next.0, &hops[i].next.1.to_le_bytes(), &blob].concat();
        blob = seal_for(&hops[i].agree, &seeds[i], &pt)?;
    }
    debug_assert_eq!(blob.len(), CELL);
    Ok(blob)
}

/// Apre il mio strato (non so quale sia: provo i tre). `rnd` serve a rifare la cella lunga.
pub fn peel(me: &Identity, cell: &[u8], rnd: &[u8; 32]) -> Result<Peeled, Error> {
    if cell.len() != CELL {
        return Err(Error::Message);
    }
    for &l in &LAYERS {
        let Ok(pt) = me.open_sealed(&cell[..l]) else { continue };
        return match pt.first() {
            Some(1) if pt.len() >= 3 => {
                let n = u16::from_le_bytes([pt[1], pt[2]]) as usize;
                pt.get(3..3 + n).map(|p| Peeled::Deliver(p.to_vec())).ok_or(Error::Message)
            }
            Some(0) if pt.len() > 7 => {
                let ip = [pt[1], pt[2], pt[3], pt[4]];
                let inner = &pt[7..];
                let cell = [inner, &fill(rnd, CELL - inner.len())].concat();
                Ok(Peeled::Forward { next: (ip, u16::from_le_bytes([pt[5], pt[6]])), cell })
            }
            _ => Err(Error::Message),
        };
    }
    Err(Error::Message)
}

/// Lunghezza del segnaposto di ritorno che si aggiunge a ogni cella che viaggia.
pub const TOKEN: usize = 8;

/// Cella pronta da spedire a un nodo: la cella e il segnaposto con cui il nodo ci risponde.
pub fn with_token(cell: &[u8], token: [u8; TOKEN]) -> Vec<u8> {
    [cell, &token].concat()
}

/// Un datagramma di ritorno («r» + segnaposto + contenuto): il segnaposto e ciò che ha detto il relay.
pub fn parse_reply(dg: &[u8]) -> Option<([u8; TOKEN], &[u8])> {
    (dg.first() == Some(&b'r')).then_some(())?;
    Some((dg.get(1..1 + TOKEN)?.try_into().ok()?, dg.get(1 + TOKEN..)?))
}

/// Cosa fa un nodo con un datagramma.
pub enum NodeOut {
    /// Passa questo datagramma (cella + segnaposto) al nodo dopo.
    Forward { to: ([u8; 4], u16), dg: Vec<u8> },
    /// Ultimo salto: manda `dg` al relay `to`; le risposte tornano con `Node::back(&route, …)`.
    Exit { to: ([u8; 4], u16), dg: Vec<u8>, route: ([u8; 4], u16, [u8; TOKEN]) },
    Drop,
}

/// Lo stato di un nodo: per ogni cella inoltrata si ricorda da chi è arrivata e con quale segnaposto,
/// per poche decine di secondi, così le risposte tornano indietro lungo la stessa strada.
#[derive(Default)]
pub struct Node {
    table: Vec<([u8; TOKEN], ([u8; 4], u16, [u8; TOKEN], u64))>,
}

/// Quanto un nodo ricorda una strada (secondi) e quante ne tiene.
const REMEMBER_S: u64 = 60;
const MAX_ROUTES: usize = 512;

impl Node {
    /// Un datagramma di cella (cella + segnaposto) arrivato da `from`.
    pub fn on_cell(&mut self, me: &Identity, from: ([u8; 4], u16), dg: &[u8], now_s: u64, rnd: &[u8; 32]) -> NodeOut {
        if dg.len() != CELL + TOKEN {
            return NodeOut::Drop;
        }
        let (cell, tok) = dg.split_at(CELL);
        let tok: [u8; TOKEN] = tok.try_into().expect("8");
        match peel(me, cell, &mac(rnd, &[b"pad"])) {
            Ok(Peeled::Forward { next, cell }) => {
                let mine: [u8; TOKEN] = mac(rnd, &[b"token"])[..TOKEN].try_into().expect("8");
                self.table.retain(|r| r.1 .3 > now_s);
                if self.table.len() >= MAX_ROUTES {
                    self.table.remove(0);
                }
                self.table.push((mine, (from.0, from.1, tok, now_s + REMEMBER_S)));
                NodeOut::Forward { to: next, dg: with_token(&cell, mine) }
            }
            Ok(Peeled::Deliver(p)) if p.len() > 6 => NodeOut::Exit { to: ([p[0], p[1], p[2], p[3]], u16::from_le_bytes([p[4], p[5]])), dg: p[6..].to_vec(), route: (from.0, from.1, tok) },
            _ => NodeOut::Drop,
        }
    }

    /// Una risposta («r» + mio segnaposto + contenuto) dal nodo dopo: dove mandarla e cosa.
    pub fn on_reply(&mut self, dg: &[u8], now_s: u64) -> Option<(([u8; 4], u16), Vec<u8>)> {
        let (tok, payload) = parse_reply(dg)?;
        let i = self.table.iter().position(|r| r.0 == tok && r.1 .3 > now_s)?;
        let (ip, port, prev, _) = self.table[i].1;
        Some(((ip, port), [&[b'r'][..], &prev, payload].concat()))
    }

    /// L'ultimo salto rimanda una risposta del relay lungo la strada da cui è venuta la richiesta.
    pub fn back(route: &([u8; 4], u16, [u8; TOKEN]), payload: &[u8]) -> (([u8; 4], u16), Vec<u8>) {
        ((route.0, route.1), [&[b'r'][..], &route.2, payload].concat())
    }
}
