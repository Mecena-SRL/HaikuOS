//! NAT44 con firewall a stato, sui pacchetti IPv4 (senza intestazione Ethernet).
//! Mappatura indipendente dalla destinazione (RFC 4787, utile a giochi e chiamate),
//! filtro dipendente da indirizzo e porta: dall'esterno entra solo chi è stato contattato.
//! Porte esterne casuali (RFC 6056). Limiti per dispositivo contro l'esaurimento della tabella.
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::csum;

pub const ICMP: u8 = 1;
pub const TCP: u8 = 6;
pub const UDP: u8 = 17;

/// Porte esterne del NAT; quelle sopra restano al kernel.
const PORT_LO: u16 = 32768;
const PORT_N: u16 = 16384;

const TCP_OPEN_MS: u64 = 7_440_000;
const TCP_NEW_MS: u64 = 120_000;
const TCP_END_MS: u64 = 10_000;
const UDP_MS: u64 = 120_000;
const ICMP_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    Malformed,
    /// TTL esaurito (il chiamante può rispondere ICMP "time exceeded").
    Ttl,
    /// Frammento: non ancora gestito.
    Fragment,
    /// Mittente fuori dalla rete locale (anti-spoofing) o protocollo non ammesso.
    Policy,
    /// In ingresso senza un flusso uscito corrispondente: il firewall lo blocca.
    NoState,
    /// Tabella piena o limite per dispositivo raggiunto.
    Full,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Inside {
    proto: u8,
    ip: [u8; 4],
    port: u16,
}

#[derive(Clone, Copy)]
struct Remote {
    ip: [u8; 4],
    port: u16,
    expires: u64,
    replied: bool,
}

struct Map {
    ext: u16,
    remotes: Vec<Remote>,
}

pub struct Nat {
    pub wan: [u8; 4],
    pub lan: [u8; 4],
    pub prefix: u8,
    /// Flussi massimi in tutto e per dispositivo.
    pub max: usize,
    pub per_host: usize,
    out: BTreeMap<Inside, Map>,
    back: BTreeMap<(u8, u16), Inside>,
    rng: u64,
}

/// Esito di un pacchetto in ingresso accettato: a chi consegnarlo nella rete locale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deliver {
    pub ip: [u8; 4],
}

fn ihl(p: &[u8]) -> Result<usize, Drop> {
    if p.len() < 20 || p[0] >> 4 != 4 {
        return Err(Drop::Malformed);
    }
    let h = ((p[0] & 15) as usize) * 4;
    let total = u16::from_be_bytes([p[2], p[3]]) as usize;
    if h < 20 || total < h || total > p.len() || csum::checksum(&p[..h]) != 0 {
        return Err(Drop::Malformed);
    }
    if u16::from_be_bytes([p[6], p[7]]) & 0x3fff != 0 {
        return Err(Drop::Fragment);
    }
    Ok(h)
}

fn ip_at(p: &[u8], at: usize) -> [u8; 4] {
    [p[at], p[at + 1], p[at + 2], p[at + 3]]
}

fn be16(p: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([p[at], p[at + 1]])
}

/// Offset del campo checksum L4 che include lo pseudo-header (None per ICMP).
fn l4_csum(proto: u8) -> Option<usize> {
    match proto {
        TCP => Some(16),
        UDP => Some(6),
        _ => None,
    }
}

fn l4_min(proto: u8) -> usize {
    match proto {
        TCP => 20,
        _ => 8,
    }
}

/// Riscrive un indirizzo IP (a `at`) e una porta/id (a `h + port_at`), aggiornando i checksum.
fn rewrite(p: &mut [u8], h: usize, proto: u8, at: usize, ip: [u8; 4], port_at: usize, port: u16) {
    let old_ip = ip_at(p, at);
    let old_port = [p[h + port_at], p[h + port_at + 1]];
    let new_port = port.to_be_bytes();
    p[at..at + 4].copy_from_slice(&ip);
    p[h + port_at..h + port_at + 2].copy_from_slice(&new_port);
    let mut f = [p[10], p[11]];
    csum::update(&mut f, &old_ip, &ip);
    p[10..12].copy_from_slice(&f);
    match l4_csum(proto) {
        Some(c) => {
            let f = &mut p[h + c..h + c + 2];
            if proto == UDP && f == [0, 0] {
                return; // UDP senza checksum
            }
            let mut old = [0u8; 6];
            let mut new = [0u8; 6];
            old[..4].copy_from_slice(&old_ip);
            old[4..].copy_from_slice(&old_port);
            new[..4].copy_from_slice(&ip);
            new[4..].copy_from_slice(&new_port);
            csum::update(f, &old, &new);
            if proto == UDP && f == [0, 0] {
                f.copy_from_slice(&[0xff, 0xff]);
            }
        }
        None => csum::update(&mut p[h + 2..h + 4], &old_port, &new_port),
    }
}

/// Decrementa il TTL. Errore se arriverebbe a zero.
fn ttl(p: &mut [u8]) -> Result<(), Drop> {
    if p[8] <= 1 {
        return Err(Drop::Ttl);
    }
    let old = [p[8], p[9]];
    p[8] -= 1;
    let mut f = [p[10], p[11]];
    csum::update(&mut f, &old, &[p[8], p[9]]);
    p[10..12].copy_from_slice(&f);
    Ok(())
}

impl Nat {
    pub fn new(wan: [u8; 4], lan: [u8; 4], prefix: u8, seed: u64) -> Nat {
        Nat { wan, lan, prefix, max: 8192, per_host: 1024, out: BTreeMap::new(), back: BTreeMap::new(), rng: seed | 1 }
    }

    fn in_lan(&self, ip: [u8; 4]) -> bool {
        let m = if self.prefix == 0 { 0 } else { u32::MAX << (32 - self.prefix as u32) };
        u32::from_be_bytes(ip) & m == u32::from_be_bytes(self.lan) & m
    }

    fn rand(&mut self) -> u64 {
        // xorshift64*: basta per scegliere porte; il seme viene dal generatore del sistema.
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Flussi attivi (per statistiche e test).
    pub fn flows(&self) -> usize {
        self.out.values().map(|m| m.remotes.len()).sum()
    }

    /// Dalla rete locale verso l'esterno: riscrive il mittente e registra il flusso.
    pub fn outbound(&mut self, p: &mut [u8], now: u64) -> Result<(), Drop> {
        let h = ihl(p)?;
        let proto = p[9];
        let src = ip_at(p, 12);
        let dst = ip_at(p, 16);
        if !self.in_lan(src) || self.in_lan(dst) || src == self.lan {
            return Err(Drop::Policy);
        }
        if p.len() < h + l4_min(proto) {
            return Err(Drop::Malformed);
        }
        // Porte (TCP/UDP) o identificatore dell'eco (ICMP 8).
        let (port_at, sport, dport) = match proto {
            TCP | UDP => (0, be16(p, h), be16(p, h + 2)),
            ICMP if p[h] == 8 => (4, be16(p, h + 4), 0),
            _ => return Err(Drop::Policy),
        };
        ttl(p)?;
        let flags = if proto == TCP { p[h + 13] } else { 0 };
        let key = Inside { proto, ip: src, port: sport };
        if !self.out.contains_key(&key) {
            let host = self.out.keys().filter(|k| k.ip == src).count();
            if self.flows() >= self.max || host >= self.per_host {
                return Err(Drop::Full);
            }
            let ext = self.free_port(proto).ok_or(Drop::Full)?;
            self.back.insert((proto, ext), key);
            self.out.insert(key, Map { ext, remotes: Vec::new() });
        }
        let per_host = self.per_host;
        let m = self.out.get_mut(&key).unwrap();
        let ext = m.ext;
        let r = match m.remotes.iter().position(|r| r.ip == dst && r.port == dport) {
            Some(i) => &mut m.remotes[i],
            None => {
                if m.remotes.len() >= per_host {
                    return Err(Drop::Full);
                }
                m.remotes.push(Remote { ip: dst, port: dport, expires: 0, replied: false });
                m.remotes.last_mut().unwrap()
            }
        };
        r.expires = now
            + match proto {
                TCP if flags & 0x05 != 0 => TCP_END_MS, // FIN o RST
                TCP if r.replied => TCP_OPEN_MS,
                TCP => TCP_NEW_MS,
                UDP => UDP_MS,
                _ => ICMP_MS,
            };
        let wan = self.wan;
        rewrite(p, h, proto, 12, wan, port_at, ext);
        Ok(())
    }

    fn free_port(&mut self, proto: u8) -> Option<u16> {
        for _ in 0..64 {
            let p = PORT_LO + (self.rand() % PORT_N as u64) as u16;
            if !self.back.contains_key(&(proto, p)) {
                return Some(p);
            }
        }
        None
    }

    /// Dall'esterno verso la rete locale: passa solo se risponde a un flusso uscito.
    pub fn inbound(&mut self, p: &mut [u8], now: u64) -> Result<Deliver, Drop> {
        let h = ihl(p)?;
        let proto = p[9];
        if ip_at(p, 16) != self.wan {
            return Err(Drop::Policy);
        }
        if p.len() < h + l4_min(proto) {
            return Err(Drop::Malformed);
        }
        let src = ip_at(p, 12);
        let (port_at, ext, sport) = match proto {
            TCP | UDP => (2, be16(p, h + 2), be16(p, h)),
            ICMP if p[h] == 0 => (4, be16(p, h + 4), 0),
            ICMP if p[h] == 3 || p[h] == 11 => return self.icmp_error(p, h, now),
            _ => return Err(Drop::NoState),
        };
        let key = *self.back.get(&(proto, ext)).ok_or(Drop::NoState)?;
        let m = self.out.get_mut(&key).ok_or(Drop::NoState)?;
        let r = m.remotes.iter_mut().find(|r| r.ip == src && r.port == sport && r.expires > now).ok_or(Drop::NoState)?;
        ttl(p)?;
        if proto == TCP {
            let f = p[h + 13];
            r.expires = now + if f & 0x05 != 0 { TCP_END_MS } else { TCP_OPEN_MS };
        } else if proto == UDP {
            r.expires = now + UDP_MS;
        }
        r.replied = true;
        rewrite(p, h, proto, 16, key.ip, port_at, key.port);
        Ok(Deliver { ip: key.ip })
    }

    /// ICMP "irraggiungibile" o "tempo scaduto" su un nostro flusso: serve a scoprire l'MTU.
    /// Riscrive la destinazione esterna e il pacchetto citato all'interno.
    fn icmp_error(&mut self, p: &mut [u8], h: usize, now: u64) -> Result<Deliver, Drop> {
        let inner = h + 8;
        if p.len() < inner + 20 + 8 || p[inner] >> 4 != 4 {
            return Err(Drop::Malformed);
        }
        let ih = ((p[inner] & 15) as usize) * 4;
        let proto = p[inner + 9];
        if p.len() < inner + ih + 8 || ip_at(p, inner + 12) != self.wan {
            return Err(Drop::Malformed);
        }
        let (port_at, ext) = match proto {
            TCP | UDP => (0, be16(p, inner + ih)),
            ICMP => (4, be16(p, inner + ih + 4)),
            _ => return Err(Drop::NoState),
        };
        let key = *self.back.get(&(proto, ext)).ok_or(Drop::NoState)?;
        let m = self.out.get(&key).ok_or(Drop::NoState)?;
        let dst = ip_at(p, inner + 16);
        if !m.remotes.iter().any(|r| r.ip == dst && r.expires > now) {
            return Err(Drop::NoState);
        }
        ttl(p)?;
        // Pacchetto citato: mittente originale e checksum IP interno.
        let old = ip_at(p, inner + 12);
        p[inner + 12..inner + 16].copy_from_slice(&key.ip);
        p[inner + ih + port_at..inner + ih + port_at + 2].copy_from_slice(&key.port.to_be_bytes());
        let mut f = [p[inner + 10], p[inner + 11]];
        csum::update(&mut f, &old, &key.ip);
        p[inner + 10..inner + 12].copy_from_slice(&f);
        // Destinazione esterna e checksum ICMP ricalcolato per intero.
        let wan = self.wan;
        let mut f = [p[10], p[11]];
        p[16..20].copy_from_slice(&key.ip);
        csum::update(&mut f, &wan, &key.ip);
        p[10..12].copy_from_slice(&f);
        let total = be16(p, 2) as usize;
        p[h + 2..h + 4].copy_from_slice(&[0, 0]);
        let c = csum::checksum(&p[h..total]);
        p[h + 2..h + 4].copy_from_slice(&c.to_be_bytes());
        Ok(Deliver { ip: key.ip })
    }

    /// Toglie i flussi scaduti. Da chiamare ogni tanto (es. ogni secondo).
    pub fn expire(&mut self, now: u64) {
        let back = &mut self.back;
        self.out.retain(|k, m| {
            m.remotes.retain(|r| r.expires > now);
            let keep = !m.remotes.is_empty();
            if !keep {
                back.remove(&(k.proto, m.ext));
            }
            keep
        });
    }
}
