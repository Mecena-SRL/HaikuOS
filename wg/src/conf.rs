//! File di configurazione di WireGuard (`wg-quick`, quello che danno i servizi VPN e i router).
//! Si legge quanto serve a un client con un peer solo, su IPv4. `PostUp`, `Table` e gli altri
//! comandi di `wg-quick` si ignorano: qui niente viene eseguito.
use alloc::string::String;
use alloc::vec::Vec;

/// Una rete IPv4: indirizzo e lunghezza del prefisso.
pub type Rete = ([u8; 4], u8);

#[derive(Clone, PartialEq, Eq)]
pub struct Conf {
    pub private: [u8; 32],
    pub public: [u8; 32],
    pub psk: Option<[u8; 32]>,
    /// Il nostro indirizzo nel tunnel.
    pub ip: [u8; 4],
    pub dns: Option<[u8; 4]>,
    /// Nome o IPv4 del server, e porta UDP.
    pub endpoint: (String, u16),
    /// Reti raggiungibili dal tunnel; `0.0.0.0/0` = tutto.
    pub allowed: Vec<Rete>,
    /// Secondi tra i keepalive, 0 = nessuno.
    pub keepalive: u16,
}

/// `ip` sta nella rete `r`?
pub fn dentro(ip: [u8; 4], r: Rete) -> bool {
    let m = u32::MAX.checked_shl(32 - r.1 as u32).unwrap_or(0);
    u32::from_be_bytes(ip) & m == u32::from_be_bytes(r.0) & m
}

impl Conf {
    /// Il tunnel porta a `ip`?
    pub fn allows(&self, ip: [u8; 4]) -> bool {
        self.allowed.iter().any(|&r| dentro(ip, r))
    }

    /// `ip` sta in una rete precisa del tunnel (casa, ufficio), non in un «tutto internet» scritto
    /// come `0.0.0.0/0` o a pezzi.
    pub fn precisa(&self, ip: [u8; 4]) -> bool {
        self.allowed.iter().any(|&r| r.1 >= 8 && dentro(ip, r))
    }

    /// Il tunnel porta a tutta internet? (anche `0.0.0.0/1` con `128.0.0.0/1`)
    pub fn intera(&self) -> bool {
        self.allowed.iter().any(|r| r.1 == 0) || [[0; 4], [128, 0, 0, 0]].iter().all(|m| self.allowed.contains(&(*m, 1)))
    }
}

fn ipv4(s: &str) -> Option<[u8; 4]> {
    s.parse::<core::net::Ipv4Addr>().ok().map(|a| a.octets())
}

fn rete(s: &str) -> Option<Rete> {
    let (a, n) = s.split_once('/').unwrap_or((s, "32"));
    Some((ipv4(a.trim())?, n.trim().parse().ok().filter(|&n| n <= 32)?))
}

/// Chiave in base64: 32 byte, 44 caratteri con un `=` in fondo.
pub fn chiave(s: &str) -> Option<[u8; 32]> {
    let b = s.as_bytes();
    if b.len() != 44 || b[43] != b'=' {
        return None;
    }
    let mut out = [0u8; 32];
    let (mut acc, mut bits, mut n) = (0u32, 0, 0);
    for &c in &b[..43] {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out[n] = (acc >> bits) as u8;
            n += 1;
        }
    }
    // I due bit che avanzano devono essere zero.
    (acc & 3 == 0).then_some(out)
}

/// Legge il testo di un file `.conf`; l'errore dice cosa non va.
pub fn parse(testo: &str) -> Result<Conf, &'static str> {
    let (mut private, mut public, mut psk, mut ip, mut dns, mut endpoint) = (None, None, None, None, None, None);
    let (mut allowed, mut keepalive, mut peer, mut v6) = (Vec::new(), 0, 0, false);
    let mut sezione = "";
    for l in testo.lines() {
        let l = l.split('#').next().unwrap_or("").trim();
        if l.eq_ignore_ascii_case("[interface]") {
            sezione = "i";
        } else if l.eq_ignore_ascii_case("[peer]") {
            sezione = "p";
            peer += 1;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        let e = |n: &str| k.eq_ignore_ascii_case(n);
        let voci = || v.split(',').map(str::trim).filter(|s| !s.is_empty());
        match sezione {
            "i" if e("PrivateKey") => private = Some(chiave(v).ok_or("la chiave privata non è valida")?),
            "i" if e("Address") => ip = ip.or(voci().find_map(rete).map(|r| r.0)),
            "i" if e("DNS") => dns = dns.or(voci().find_map(ipv4)),
            "p" if e("PublicKey") => public = Some(chiave(v).ok_or("la chiave pubblica del server non è valida")?),
            "p" if e("PresharedKey") => psk = Some(chiave(v).ok_or("la chiave condivisa non è valida")?),
            "p" if e("AllowedIPs") => {
                for r in voci() {
                    match rete(r) {
                        Some(r) => allowed.push(r),
                        None if r.contains(':') => v6 = true,
                        None => return Err("una rete in AllowedIPs non è valida"),
                    }
                }
            }
            "p" if e("Endpoint") => {
                let (h, p) = v.rsplit_once(':').ok_or("l'indirizzo del server non ha la porta")?;
                if h.starts_with('[') {
                    return Err("il server ha solo un indirizzo IPv6: non ancora supportato");
                }
                let p = p.parse().ok().filter(|&p: &u16| p != 0).ok_or("la porta del server non è valida")?;
                endpoint = Some((String::from(h), p)).filter(|e| !e.0.is_empty());
            }
            "p" if e("PersistentKeepalive") => keepalive = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    if private.is_none() && public.is_none() {
        return Err("non è una configurazione WireGuard");
    }
    if peer > 1 {
        return Err("ha più di un server: ne serve uno solo");
    }
    if allowed.is_empty() {
        return Err(if v6 { "porta solo a reti IPv6: non ancora supportato" } else { "non dice a quali reti porta (AllowedIPs)" });
    }
    Ok(Conf {
        private: private.ok_or("manca la chiave privata")?,
        public: public.ok_or("manca la chiave pubblica del server")?,
        psk,
        ip: ip.ok_or("manca l'indirizzo IPv4 (Address)")?,
        dns,
        endpoint: endpoint.ok_or("manca l'indirizzo del server (Endpoint)")?,
        allowed,
        keepalive,
    })
}
