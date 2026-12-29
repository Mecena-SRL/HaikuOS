//! Cassaforte: elenco di voci, cifrato tutto insieme con XChaCha20-Poly1305.
//! File: `HPW1` | nonce 24 | testo cifrato (con `HPW1` come dato associato).
//! Voce: tipo u8 | id 16 | quando u64 | n u8 | n × (campo u8, lunghezza u16, byte).
//! Sincronizzazione: `merge` tiene per ogni id la voce più recente; cancellare = voce `Gone` (lapide),
//! così un dispositivo spento da mesi non fa risorgere ciò che è stato tolto.
use crate::Rand;
use alloc::vec::Vec;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::XChaCha20Poly1305;
use zeroize::Zeroize;

const MAGIC: &[u8; 4] = b"HPW1";
/// Password di prima tenute per ogni voce.
const HISTORY: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Kind {
    Gone = 0,
    Login = 1,
    Wifi = 2,
    Passkey = 3,
    Note = 4,
    Card = 5,
    /// Cassetto condiviso: id = id del gruppo, `Title` nome, `Notes` indirizzi Trama dei membri (uno
    /// per riga, io escluso). Le voci del cassetto portano `Field::Group` = questo id.
    Group = 6,
}

/// Campi. `Secret` = password, chiave Wi-Fi, chiave privata della passkey o numero della carta.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Field {
    Title = 1,
    User = 2,
    Secret = 3,
    Site = 4,
    Totp = 5,
    Notes = 6,
    /// Passkey: id della credenziale e id del sito (rpId).
    CredId = 7,
    /// Vecchie password, per «Cronologia» (una per campo, la più recente prima).
    Old = 8,
    /// Gruppo condiviso via Trama (id del gruppo).
    Group = 9,
    /// Passkey: id dell'utente dato dal sito (user handle), torna al sito a ogni accesso.
    Handle = 10,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub id: [u8; 16],
    /// Millisecondi Unix dell'ultima modifica.
    pub when: u64,
    pub fields: Vec<(Field, Vec<u8>)>,
}

impl Drop for Item {
    fn drop(&mut self) {
        for (_, v) in self.fields.iter_mut() {
            v.zeroize();
        }
    }
}

impl Item {
    pub fn get(&self, f: Field) -> Option<&[u8]> {
        self.fields.iter().find(|(k, _)| *k == f).map(|(_, v)| v.as_slice())
    }
    /// Cambia un campo; se è il segreto, quello vecchio va in cronologia.
    pub fn set(&mut self, f: Field, v: &[u8], now: u64) {
        if f == Field::Secret {
            if let Some(old) = self.get(f).filter(|o| *o != v).map(Vec::from) {
                self.fields.insert(0, (Field::Old, old));
            }
        }
        // Cronologia corta: oltre i 255 campi la voce perderebbe proprio la password di adesso.
        let mut old = 0;
        self.fields.retain_mut(|(k, v)| {
            old += (*k == Field::Old) as usize;
            let keep = *k != f && (*k != Field::Old || old <= HISTORY);
            if !keep {
                v.zeroize();
            }
            keep
        });
        self.fields.push((f, v.into()));
        self.when = now;
    }
}

#[derive(Debug, PartialEq)]
pub enum Error {
    Format,
    /// Chiave sbagliata o file manomesso.
    Open,
}

fn kind(b: u8) -> Option<Kind> {
    [Kind::Gone, Kind::Login, Kind::Wifi, Kind::Passkey, Kind::Note, Kind::Card, Kind::Group].get(b as usize).copied()
}

fn field(b: u8) -> Option<Field> {
    use Field::*;
    [Title, User, Secret, Site, Totp, Notes, CredId, Old, Group, Handle].get((b as usize).wrapping_sub(1)).copied()
}

pub fn encode(items: &[Item]) -> Vec<u8> {
    let mut o = Vec::new();
    for it in items {
        o.push(it.kind as u8);
        o.extend(it.id);
        o.extend(it.when.to_le_bytes());
        o.push(it.fields.len().min(255) as u8);
        for (f, v) in it.fields.iter().take(255) {
            let n = v.len().min(u16::MAX as usize);
            o.push(*f as u8);
            o.extend((n as u16).to_le_bytes());
            o.extend(&v[..n]);
        }
    }
    o
}

pub fn decode(mut b: &[u8]) -> Result<Vec<Item>, Error> {
    fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8], Error> {
        let (h, t) = b.split_at_checked(n).ok_or(Error::Format)?;
        *b = t;
        Ok(h)
    }
    let mut out = Vec::new();
    while !b.is_empty() {
        let k = kind(take(&mut b, 1)?[0]).ok_or(Error::Format)?;
        let id = take(&mut b, 16)?.try_into().unwrap();
        let when = u64::from_le_bytes(take(&mut b, 8)?.try_into().unwrap());
        let n = take(&mut b, 1)?[0];
        let mut fields = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let f = field(take(&mut b, 1)?[0]).ok_or(Error::Format)?;
            let l = u16::from_le_bytes(take(&mut b, 2)?.try_into().unwrap());
            fields.push((f, take(&mut b, l as usize)?.into()));
        }
        out.push(Item { kind: k, id, when, fields });
    }
    Ok(out)
}

pub fn seal(key: &[u8; 32], items: &[Item], r: Rand) -> Vec<u8> {
    let mut pt = encode(items);
    let o = seal_bytes(key, MAGIC, &pt, r);
    pt.zeroize();
    o
}

pub fn open(key: &[u8; 32], file: &[u8]) -> Result<Vec<Item>, Error> {
    let mut pt = open_bytes(key, MAGIC, file)?;
    let r = decode(&pt);
    pt.zeroize();
    r
}

/// Byte qualsiasi (anche le note cifrate di Appunti): `magic` (4) | nonce 24 | cifrato, `magic` come dato associato.
pub fn seal_bytes(key: &[u8; 32], magic: &[u8; 4], pt: &[u8], r: Rand) -> Vec<u8> {
    let mut nonce = [0u8; 24];
    r(&mut nonce);
    let ct = XChaCha20Poly1305::new(key.into()).encrypt(&nonce.into(), Payload { msg: pt, aad: magic }).expect("cifratura");
    let mut o = Vec::with_capacity(28 + ct.len());
    o.extend(magic);
    o.extend(nonce);
    o.extend(ct);
    o
}

pub fn open_bytes(key: &[u8; 32], magic: &[u8; 4], file: &[u8]) -> Result<Vec<u8>, Error> {
    if file.len() < 28 + 16 || &file[..4] != magic {
        return Err(Error::Format);
    }
    let nonce: [u8; 24] = file[4..28].try_into().unwrap();
    XChaCha20Poly1305::new(key.into()).decrypt(&nonce.into(), Payload { msg: &file[28..], aad: magic }).map_err(|_| Error::Open)
}

pub fn merge(mine: &mut Vec<Item>, theirs: Vec<Item>) {
    for t in theirs {
        match mine.iter_mut().find(|m| m.id == t.id) {
            Some(m) if t.when > m.when || (t.when == m.when && t.kind == Kind::Gone) => *m = t,
            Some(_) => {}
            None => mine.push(t),
        }
    }
}

/// Toglie una voce lasciando la lapide per la sincronizzazione.
pub fn remove(items: &mut [Item], id: &[u8; 16], now: u64) {
    if let Some(it) = items.iter_mut().find(|i| &i.id == id) {
        // La lapide tiene solo il cassetto: chi la riceve sa che riguarda il cassetto condiviso.
        let fields = it.fields.iter().filter(|f| f.0 == Field::Group).cloned().collect();
        *it = Item { kind: Kind::Gone, id: *id, when: now, fields };
    }
}
