//! Client DHCP minimo (RFC 2131): DISCOVER e REQUEST come frame Ethernet/IPv4/UDP completi,
//! lettura di OFFER e ACK. Nessun heap: i frame si scrivono in un buffer del chiamante.
//! Non verifica il checksum IPv4 in ricezione (le risposte arrivano da una rete locale fidata).
#![no_std]

/// Lunghezza fissa dell'intestazione BOOTP prima delle opzioni.
const BOOTP: usize = 236;
const MAGIC: [u8; 4] = [99, 130, 83, 99];
const ETH: usize = 14;
const IP: usize = 20;
const UDP: usize = 8;
/// Inizio della parte DHCP nel frame.
const DHCP_AT: usize = ETH + IP + UDP;
/// Frame massimo costruito qui (DISCOVER/REQUEST).
pub const FRAME_LEN: usize = DHCP_AT + BOOTP + 4 + 32;

const T_DISCOVER: u8 = 1;
const T_REQUEST: u8 = 3;
const T_OFFER: u8 = 2;
const T_ACK: u8 = 5;
const T_NAK: u8 = 6;

/// Esito utile di una risposta del server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lease {
    pub ip: [u8; 4],
    pub mask: [u8; 4],
    pub router: [u8; 4],
    pub dns: [u8; 4],
    pub server: [u8; 4],
    pub secs: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Offer,
    Ack,
    Nak,
}

/// Checksum Internet (RFC 1071).
fn csum(parts: &[&[u8]]) -> u16 {
    let mut s: u32 = 0;
    for p in parts {
        for c in p.chunks(2) {
            s += u32::from(if c.len() == 2 { u16::from_be_bytes([c[0], c[1]]) } else { u16::from(c[0]) << 8 });
        }
    }
    while s >> 16 != 0 {
        s = (s & 0xFFFF) + (s >> 16);
    }
    !(s as u16)
}

/// Scrive un frame DHCP con le opzioni `opts` (già codificate, senza `END`). Restituisce la lunghezza.
fn build(mac: &[u8; 6], xid: u32, opts: &[u8], out: &mut [u8]) -> Option<usize> {
    let dhcp_len = BOOTP + MAGIC.len() + opts.len() + 1;
    let udp_len = (UDP + dhcp_len) as u16;
    let ip_len = (IP as u16) + udp_len;
    let flen = ETH + IP + UDP + dhcp_len;
    if out.len() < flen {
        return None;
    }
    let f = &mut out[..flen];
    f.fill(0);
    // Ethernet: broadcast, mittente, IPv4.
    f[..6].fill(0xFF);
    f[6..12].copy_from_slice(mac);
    f[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
    // IPv4: 0.0.0.0 -> 255.255.255.255, UDP.
    let ip = &mut f[ETH..ETH + IP];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&ip_len.to_be_bytes());
    ip[8] = 64;
    ip[9] = 17;
    ip[16..20].fill(0xFF);
    let c = csum(&[&f[ETH..ETH + IP]]);
    f[ETH + 10..ETH + 12].copy_from_slice(&c.to_be_bytes());
    // UDP 68 -> 67, checksum 0 (facoltativo su IPv4).
    let u = ETH + IP;
    f[u..u + 2].copy_from_slice(&68u16.to_be_bytes());
    f[u + 2..u + 4].copy_from_slice(&67u16.to_be_bytes());
    f[u + 4..u + 6].copy_from_slice(&udp_len.to_be_bytes());
    // BOOTP: richiesta (op 1), Ethernet, broadcast.
    let d = DHCP_AT;
    f[d] = 1;
    f[d + 1] = 1;
    f[d + 2] = 6;
    f[d + 4..d + 8].copy_from_slice(&xid.to_be_bytes());
    f[d + 10] = 0x80;
    f[d + 28..d + 34].copy_from_slice(mac);
    f[d + BOOTP..d + BOOTP + 4].copy_from_slice(&MAGIC);
    let o = d + BOOTP + 4;
    f[o..o + opts.len()].copy_from_slice(opts);
    f[o + opts.len()] = 255;
    Some(flen)
}

/// Frame DHCPDISCOVER.
pub fn discover(mac: &[u8; 6], xid: u32, out: &mut [u8]) -> Option<usize> {
    build(mac, xid, &[53, 1, T_DISCOVER, 55, 3, 1, 3, 6], out)
}

/// Frame DHCPREQUEST per l'offerta `l`.
pub fn request(mac: &[u8; 6], xid: u32, l: &Lease, out: &mut [u8]) -> Option<usize> {
    let mut o = [0u8; 15];
    o[..3].copy_from_slice(&[53, 1, T_REQUEST]);
    o[3..9].copy_from_slice(&[50, 4, l.ip[0], l.ip[1], l.ip[2], l.ip[3]]);
    o[9..15].copy_from_slice(&[54, 4, l.server[0], l.server[1], l.server[2], l.server[3]]);
    build(mac, xid, &o, out)
}

/// Legge OFFER o ACK/NAK per `xid` da un frame Ethernet ricevuto. `None` se non è per noi.
pub fn parse(frame: &[u8], xid: u32) -> Option<(Kind, Lease)> {
    if frame.len() < DHCP_AT + BOOTP + 4 || frame[12..14] != [0x08, 0x00] || frame[ETH + 9] != 17 {
        return None;
    }
    if frame[ETH + IP + 2..ETH + IP + 4] != 68u16.to_be_bytes() {
        return None;
    }
    let d = DHCP_AT;
    if frame[d] != 2 || frame[d + 4..d + 8] != xid.to_be_bytes() || frame[d + BOOTP..d + BOOTP + 4] != MAGIC {
        return None;
    }
    let mut l = Lease { ip: [0; 4], mask: [0; 4], router: [0; 4], dns: [0; 4], server: [0; 4], secs: 0 };
    l.ip.copy_from_slice(&frame[d + 16..d + 20]);
    let mut kind = None;
    let mut i = d + BOOTP + 4;
    while i < frame.len() {
        let code = frame[i];
        if code == 255 {
            break;
        }
        if code == 0 {
            i += 1;
            continue;
        }
        let len = *frame.get(i + 1)? as usize;
        let v = frame.get(i + 2..i + 2 + len)?;
        match code {
            53 => kind = v.first().copied(),
            1 if len == 4 => l.mask.copy_from_slice(v),
            3 if len >= 4 => l.router.copy_from_slice(&v[..4]),
            6 if len >= 4 => l.dns.copy_from_slice(&v[..4]),
            51 if len == 4 => l.secs = u32::from_be_bytes([v[0], v[1], v[2], v[3]]),
            54 if len == 4 => l.server.copy_from_slice(v),
            _ => {}
        }
        i += 2 + len;
    }
    let k = match kind? {
        T_OFFER => Kind::Offer,
        T_ACK => Kind::Ack,
        T_NAK => Kind::Nak,
        _ => return None,
    };
    Some((k, l))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: [u8; 6] = [0x52, 0x54, 0, 0x12, 0x34, 0x56];

    /// Risposta del server come la metterebbe un DHCP vero (op 2, yiaddr, opzioni).
    fn reply(kind: u8, xid: u32, opts_extra: &[u8]) -> ([u8; 400], usize) {
        let mut f = [0u8; 400];
        let opts = [53u8, 1, kind, 1, 4, 255, 255, 255, 0, 3, 4, 10, 0, 2, 1, 6, 4, 10, 0, 2, 3, 51, 4, 0, 0, 0x0E, 0x10, 54, 4, 10, 0, 2, 1];
        let n = opts.len();
        let mut all = [0u8; 80];
        all[..n].copy_from_slice(&opts);
        all[n..n + opts_extra.len()].copy_from_slice(opts_extra);
        let total = n + opts_extra.len();
        let flen = DHCP_AT + BOOTP + 4 + total + 1;
        f[12..14].copy_from_slice(&[0x08, 0x00]);
        f[ETH + 9] = 17;
        f[ETH + IP + 2..ETH + IP + 4].copy_from_slice(&68u16.to_be_bytes());
        let d = DHCP_AT;
        f[d] = 2;
        f[d + 4..d + 8].copy_from_slice(&xid.to_be_bytes());
        f[d + 16..d + 20].copy_from_slice(&[10, 0, 2, 15]);
        f[d + BOOTP..d + BOOTP + 4].copy_from_slice(&MAGIC);
        f[d + BOOTP + 4..d + BOOTP + 4 + total].copy_from_slice(&all[..total]);
        f[flen - 1] = 255;
        (f, flen)
    }

    #[test]
    fn discover_e_request_sono_frame_validi() {
        let mut buf = [0u8; FRAME_LEN];
        let n = discover(&MAC, 0xABCD, &mut buf).unwrap();
        assert_eq!(&buf[..6], &[0xFF; 6]);
        assert_eq!(&buf[6..12], &MAC);
        assert_eq!(buf[DHCP_AT], 1, "BOOTREQUEST");
        assert_eq!(&buf[DHCP_AT + 4..DHCP_AT + 8], &0xABCDu32.to_be_bytes());
        assert_eq!(buf[n - 1], 255, "END");
        // Checksum IPv4 ricalcolato sull'intestazione: deve dare 0.
        assert_eq!(csum(&[&buf[ETH..ETH + IP]]), 0);

        let l = Lease { ip: [10, 0, 2, 15], mask: [0; 4], router: [0; 4], dns: [0; 4], server: [10, 0, 2, 1], secs: 0 };
        let n2 = request(&MAC, 1, &l, &mut buf).unwrap();
        assert!(n2 > n - 2);
        assert!(buf[..n2].windows(2).any(|w| w == [50, 4]), "opzione requested IP");
    }

    #[test]
    fn offer_e_ack_si_leggono() {
        let (f, n) = reply(T_OFFER, 77, &[]);
        let (k, l) = parse(&f[..n], 77).unwrap();
        assert_eq!(k, Kind::Offer);
        assert_eq!(l.ip, [10, 0, 2, 15]);
        assert_eq!(l.mask, [255, 255, 255, 0]);
        assert_eq!(l.router, [10, 0, 2, 1]);
        assert_eq!(l.dns, [10, 0, 2, 3]);
        assert_eq!(l.server, [10, 0, 2, 1]);
        assert_eq!(l.secs, 3600);
        let (f2, n2) = reply(T_ACK, 77, &[]);
        assert_eq!(parse(&f2[..n2], 77).unwrap().0, Kind::Ack);
    }

    #[test]
    fn scarta_risposte_altrui() {
        let (f, n) = reply(T_OFFER, 77, &[]);
        assert!(parse(&f[..n], 78).is_none(), "altro xid");
        assert!(parse(&f[..10], 77).is_none(), "troppo corto");
        let (mut g, m) = reply(T_OFFER, 77, &[]);
        g[ETH + IP + 2..ETH + IP + 4].copy_from_slice(&80u16.to_be_bytes());
        assert!(parse(&g[..m], 77).is_none(), "porta sbagliata");
    }
}
