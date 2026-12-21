//! I NAS abbinati: nome e chiave pubblica. Si salvano su disco (testo, nessun segreto).
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub name: String,
    pub key: [u8; 32],
}

#[derive(Default)]
pub struct Peers {
    list: Vec<Peer>,
}

fn hex(b: &[u8]) -> String {
    let mut s = String::new();
    for x in b {
        s.push(char::from_digit((x >> 4) as u32, 16).unwrap());
        s.push(char::from_digit((x & 15) as u32, 16).unwrap());
    }
    s
}

fn unhex(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut o = [0u8; 32];
    for (i, c) in s.as_bytes().chunks(2).enumerate() {
        o[i] = (char::from(c[0]).to_digit(16)? * 16 + char::from(c[1]).to_digit(16)?) as u8;
    }
    Some(o)
}

impl Peers {
    pub fn list(&self) -> &[Peer] {
        &self.list
    }

    /// Chi ha questa chiave, se è abbinato. Solo chi è nell'elenco entra.
    pub fn by_key(&self, key: &[u8; 32]) -> Option<&Peer> {
        self.list.iter().find(|p| &p.key == key)
    }

    /// Aggiunge un NAS abbinato (dopo il confronto del codice). Falso se il nome è vuoto o
    /// contiene `:` o a capo, o se nome o chiave ci sono già.
    pub fn add(&mut self, name: &str, key: [u8; 32]) -> bool {
        let name = name.trim();
        if name.is_empty() || name.contains([':', '\n']) || self.list.iter().any(|p| p.name == name || p.key == key) {
            return false;
        }
        self.list.push(Peer { name: name.into(), key });
        true
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let n = self.list.len();
        self.list.retain(|p| p.name != name);
        self.list.len() != n
    }

    pub fn encode(&self) -> String {
        self.list.iter().map(|p| alloc::format!("{}:{}\n", hex(&p.key), p.name)).collect()
    }

    pub fn decode(text: &str) -> Option<Peers> {
        let mut p = Peers::default();
        for l in text.lines().filter(|l| !l.is_empty()) {
            let (k, n) = l.split_once(':')?;
            if !p.add(n, unhex(k)?) {
                return None;
            }
        }
        Some(p)
    }
}
