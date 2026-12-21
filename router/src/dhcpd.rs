//! Server DHCP (RFC 2131) per la rete creata dall'hotspot. Indirizzi da un intervallo di una /24.
//! Non chiede né registra il nome dei dispositivi: solo MAC e indirizzo.
use alloc::vec::Vec;

const MAGIC: [u8; 4] = [99, 130, 83, 99];
const OFFER_MS: u64 = 30_000;
pub const SERVER_PORT: u16 = 67;
pub const CLIENT_PORT: u16 = 68;
/// Lunghezza minima di un messaggio BOOTP.
const MIN: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lease {
    pub mac: [u8; 6],
    pub ip: [u8; 4],
    pub expires: u64,
    pub bound: bool,
}

pub struct Dhcpd {
    pub server: [u8; 4],
    pub dns: [u8; 4],
    /// Ultimo byte del primo indirizzo e quanti indirizzi.
    pub first: u8,
    pub count: u8,
    pub lease_s: u32,
    pub leases: Vec<Lease>,
    /// Dispositivi già visti: chi non è qui fa scattare un avviso.
    pub known: Vec<[u8; 6]>,
}

/// Risposta da mandare in broadcast (porta 68), e l'eventuale avviso.
#[derive(Debug, PartialEq, Eq)]
pub struct Reply {
    pub len: usize,
    pub new_device: Option<[u8; 6]>,
}

fn opt(msg: &[u8], code: u8) -> Option<&[u8]> {
    let mut i = 240;
    while i < msg.len() {
        match msg[i] {
            0 => i += 1,
            255 => return None,
            c => {
                let l = *msg.get(i + 1)? as usize;
                let v = msg.get(i + 2..i + 2 + l)?;
                if c == code {
                    return Some(v);
                }
                i += 2 + l;
            }
        }
    }
    None
}

impl Dhcpd {
    pub fn new(server: [u8; 4], dns: [u8; 4]) -> Dhcpd {
        Dhcpd { server, dns, first: 100, count: 100, lease_s: 3600, leases: Vec::new(), known: Vec::new() }
    }

    fn ip(&self, host: u8) -> [u8; 4] {
        [self.server[0], self.server[1], self.server[2], host]
    }

    fn in_pool(&self, ip: [u8; 4]) -> bool {
        ip[..3] == self.server[..3] && ip[3] >= self.first && (ip[3] as u16) < self.first as u16 + self.count as u16
    }

    /// Indirizzo per `mac`: quello che ha già, altrimenti il primo libero o scaduto.
    fn pick(&mut self, mac: [u8; 6], now: u64) -> Option<usize> {
        if let Some(i) = self.leases.iter().position(|l| l.mac == mac) {
            return Some(i);
        }
        for h in self.first..self.first.saturating_add(self.count) {
            let ip = self.ip(h);
            match self.leases.iter().position(|l| l.ip == ip) {
                None => {
                    self.leases.push(Lease { mac, ip, expires: 0, bound: false });
                    return Some(self.leases.len() - 1);
                }
                Some(i) if self.leases[i].expires <= now => {
                    self.leases[i] = Lease { mac, ip, expires: 0, bound: false };
                    return Some(i);
                }
                _ => {}
            }
        }
        None
    }

    /// Elabora un messaggio del client (payload UDP verso la porta 67).
    pub fn handle(&mut self, msg: &[u8], now: u64, out: &mut [u8]) -> Option<Reply> {
        if msg.len() < 240 || msg[0] != 1 || msg[1] != 1 || msg[2] != 6 || msg[236..240] != MAGIC || out.len() < MIN {
            return None;
        }
        let mac: [u8; 6] = msg[28..34].try_into().unwrap();
        let kind = *opt(msg, 53)?.first()?;
        let server_id = opt(msg, 54);
        let (reply, ip) = match kind {
            1 => {
                let i = self.pick(mac, now)?;
                if !self.leases[i].bound {
                    self.leases[i].expires = now + OFFER_MS;
                }
                (2, self.leases[i].ip)
            }
            3 => {
                if server_id.is_some_and(|s| s != self.server) {
                    // Ha scelto un altro server: libera l'offerta.
                    self.leases.retain(|l| l.mac != mac || l.bound);
                    return None;
                }
                let want: [u8; 4] = match opt(msg, 50) {
                    Some(v) if v.len() == 4 => v.try_into().unwrap(),
                    _ => msg[12..16].try_into().unwrap(),
                };
                let ok = self.in_pool(want) && self.leases.iter().all(|l| l.ip != want || l.mac == mac || l.expires <= now);
                if ok {
                    self.leases.retain(|l| l.mac != mac && l.ip != want);
                    self.leases.push(Lease { mac, ip: want, expires: now + self.lease_s as u64 * 1000, bound: true });
                    (5, want)
                } else {
                    (6, [0; 4])
                }
            }
            4 | 7 => {
                // Rifiuto (indirizzo già in uso) o rilascio.
                self.leases.retain(|l| l.mac != mac);
                return None;
            }
            _ => return None,
        };
        let new_device = if reply == 5 && !self.known.contains(&mac) {
            self.known.push(mac);
            Some(mac)
        } else {
            None
        };
        out[..MIN].fill(0);
        out[0] = 2;
        out[1..3].copy_from_slice(&[1, 6]);
        out[4..8].copy_from_slice(&msg[4..8]); // xid
        out[10..12].copy_from_slice(&msg[10..12]); // flags
        out[16..20].copy_from_slice(&ip);
        out[28..34].copy_from_slice(&mac);
        out[236..240].copy_from_slice(&MAGIC);
        let mut o = 240;
        let mut put = |code: u8, v: &[u8]| {
            out[o] = code;
            out[o + 1] = v.len() as u8;
            out[o + 2..o + 2 + v.len()].copy_from_slice(v);
            o += 2 + v.len();
        };
        put(53, &[reply]);
        put(54, &self.server);
        if reply != 6 {
            put(51, &self.lease_s.to_be_bytes());
            put(1, &[255, 255, 255, 0]);
            put(3, &self.server);
            put(6, &self.dns);
        }
        out[o] = 255;
        Some(Reply { len: MIN.max(o + 1), new_device })
    }
}
