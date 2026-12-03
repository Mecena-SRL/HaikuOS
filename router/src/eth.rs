//! Ethernet e ARP minimi, e costruzione di frame IPv4/UDP (per il server DHCP).
use crate::csum;

pub const HDR: usize = 14;
pub const IPV4: u16 = 0x0800;
pub const ARP: u16 = 0x0806;
pub const BROADCAST: [u8; 6] = [0xff; 6];

pub fn ethertype(f: &[u8]) -> u16 {
    if f.len() < HDR {
        0
    } else {
        u16::from_be_bytes([f[12], f[13]])
    }
}

pub fn dst(f: &[u8]) -> [u8; 6] {
    f[0..6].try_into().unwrap()
}

pub fn src(f: &[u8]) -> [u8; 6] {
    f[6..12].try_into().unwrap()
}

/// Scrive l'intestazione Ethernet.
pub fn header(f: &mut [u8], dst: [u8; 6], src: [u8; 6], ty: u16) {
    f[0..6].copy_from_slice(&dst);
    f[6..12].copy_from_slice(&src);
    f[12..14].copy_from_slice(&ty.to_be_bytes());
}

/// Un messaggio ARP IPv4 su Ethernet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arp {
    pub op: u16,
    pub sender_mac: [u8; 6],
    pub sender_ip: [u8; 4],
    pub target_mac: [u8; 6],
    pub target_ip: [u8; 4],
}

pub const ARP_LEN: usize = HDR + 28;

impl Arp {
    pub fn parse(f: &[u8]) -> Option<Arp> {
        if ethertype(f) != ARP || f.len() < ARP_LEN || f[14..20] != [0, 1, 8, 0, 6, 4] {
            return None;
        }
        let a = &f[HDR..];
        Some(Arp {
            op: u16::from_be_bytes([a[6], a[7]]),
            sender_mac: a[8..14].try_into().unwrap(),
            sender_ip: a[14..18].try_into().unwrap(),
            target_mac: a[18..24].try_into().unwrap(),
            target_ip: a[24..28].try_into().unwrap(),
        })
    }

    /// Richiesta "chi ha `target_ip`?" in broadcast.
    pub fn request(mac: [u8; 6], ip: [u8; 4], target_ip: [u8; 4]) -> Arp {
        Arp { op: 1, sender_mac: mac, sender_ip: ip, target_mac: [0; 6], target_ip }
    }

    pub fn write(&self, f: &mut [u8; ARP_LEN]) {
        let dst = if self.op == 1 { BROADCAST } else { self.target_mac };
        header(f, dst, self.sender_mac, ARP);
        let a = &mut f[HDR..];
        a[0..6].copy_from_slice(&[0, 1, 8, 0, 6, 4]);
        a[6..8].copy_from_slice(&self.op.to_be_bytes());
        a[8..14].copy_from_slice(&self.sender_mac);
        a[14..18].copy_from_slice(&self.sender_ip);
        a[18..24].copy_from_slice(&self.target_mac);
        a[24..28].copy_from_slice(&self.target_ip);
    }
}

/// Scrive in `f` un frame Ethernet + IPv4 + UDP con `payload` già messo a `HDR + 28`.
/// Ritorna la lunghezza del frame.
pub fn udp_frame(f: &mut [u8], dst_mac: [u8; 6], src_mac: [u8; 6], src: ([u8; 4], u16), dst: ([u8; 4], u16), payload_len: usize) -> usize {
    header(f, dst_mac, src_mac, IPV4);
    let total = 28 + payload_len;
    let ip = &mut f[HDR..HDR + 20];
    ip.copy_from_slice(&[0x45, 0, 0, 0, 0, 0, 0x40, 0, 64, 17, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    ip[2..4].copy_from_slice(&(total as u16).to_be_bytes());
    ip[12..16].copy_from_slice(&src.0);
    ip[16..20].copy_from_slice(&dst.0);
    let c = csum::checksum(ip);
    ip[10..12].copy_from_slice(&c.to_be_bytes());
    let u = &mut f[HDR + 20..HDR + total];
    u[0..2].copy_from_slice(&src.1.to_be_bytes());
    u[2..4].copy_from_slice(&dst.1.to_be_bytes());
    u[4..6].copy_from_slice(&((8 + payload_len) as u16).to_be_bytes());
    u[6..8].copy_from_slice(&[0, 0]);
    // Pseudo-header + segmento.
    let mut s = csum::sum(&src.0) + csum::sum(&dst.0) + 17 + (8 + payload_len) as u32;
    s += csum::sum(u);
    let c = !csum::fold(s);
    u[6..8].copy_from_slice(&(if c == 0 { 0xffff } else { c }).to_be_bytes());
    HDR + total
}
