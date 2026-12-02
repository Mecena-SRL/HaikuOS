use haiku_router::csum::{checksum, fold, sum};
use haiku_router::dhcpd::Dhcpd;
use haiku_router::eth::{self, Arp, ARP_LEN};
use haiku_router::nat::{Drop, Nat, ICMP, TCP, UDP};
use haiku_router::privacy::{mac_for, Known};

const WAN: [u8; 4] = [10, 0, 2, 15];
const LAN: [u8; 4] = [192, 168, 77, 1];
const PC: [u8; 4] = [192, 168, 77, 100];
const WEB: [u8; 4] = [1, 2, 3, 4];

fn l4_ok(p: &[u8]) -> bool {
    let h = ((p[0] & 15) * 4) as usize;
    let total = u16::from_be_bytes([p[2], p[3]]) as usize;
    if checksum(&p[..h]) != 0 {
        return false;
    }
    let seg = &p[h..total];
    match p[9] {
        ICMP => checksum(seg) == 0,
        UDP if seg[6..8] == [0, 0] => true,
        proto => !fold(sum(&p[12..20]) + proto as u32 + seg.len() as u32 + sum(seg)) == 0,
    }
}

/// Pacchetto IPv4 con checksum giusti. `l4`: intestazione L4 + dati (checksum a zero).
fn pkt(proto: u8, src: [u8; 4], dst: [u8; 4], ttl: u8, l4: &[u8]) -> Vec<u8> {
    let total = 20 + l4.len();
    let mut p = vec![0x45, 0, (total >> 8) as u8, total as u8, 0, 1, 0x40, 0, ttl, proto, 0, 0];
    p.extend_from_slice(&src);
    p.extend_from_slice(&dst);
    p.extend_from_slice(l4);
    let c = checksum(&p[..20]);
    p[10..12].copy_from_slice(&c.to_be_bytes());
    let at = match proto { TCP => 16, UDP => 6, _ => 2 };
    let c = if proto == ICMP { checksum(&p[20..]) } else { !fold(sum(&p[12..20]) + proto as u32 + l4.len() as u32 + sum(&p[20..])) };
    p[20 + at..22 + at].copy_from_slice(&c.to_be_bytes());
    assert!(l4_ok(&p));
    p
}

fn tcp(sport: u16, dport: u16, flags: u8) -> Vec<u8> {
    let mut t = vec![0u8; 20];
    t[0..2].copy_from_slice(&sport.to_be_bytes());
    t[2..4].copy_from_slice(&dport.to_be_bytes());
    t[12] = 5 << 4;
    t[13] = flags;
    t.extend_from_slice(b"GET / HTTP/1.1\r\n\r\n");
    t
}

fn ports(p: &[u8]) -> (u16, u16) {
    (u16::from_be_bytes([p[20], p[21]]), u16::from_be_bytes([p[22], p[23]]))
}

fn nat() -> Nat {
    Nat::new(WAN, LAN, 24, 42)
}

#[test]
fn tcp_andata_e_ritorno() {
    let mut n = nat();
    let mut p = pkt(TCP, PC, WEB, 64, &tcp(5000, 80, 0x02));
    n.outbound(&mut p, 0).unwrap();
    assert_eq!(p[12..16], WAN);
    assert_eq!(p[8], 63);
    let (ext, _) = ports(&p);
    assert!((32768..49152).contains(&ext));
    assert!(l4_ok(&p));
    let mut r = pkt(TCP, WEB, WAN, 60, &tcp(80, ext, 0x12));
    assert_eq!(n.inbound(&mut r, 10).unwrap().ip, PC);
    assert_eq!(r[16..20], PC);
    assert_eq!(ports(&r), (80, 5000));
    assert!(l4_ok(&r));
    // Stessa porta interna verso un'altra destinazione: stessa porta esterna (mappatura stabile).
    let mut q = pkt(TCP, PC, [8, 8, 8, 8], 64, &tcp(5000, 443, 0x02));
    n.outbound(&mut q, 20).unwrap();
    assert_eq!(ports(&q).0, ext);
}

#[test]
fn firewall_blocca_chi_non_e_stato_contattato() {
    let mut n = nat();
    let mut p = pkt(TCP, PC, WEB, 64, &tcp(5000, 80, 0x02));
    n.outbound(&mut p, 0).unwrap();
    let ext = ports(&p).0;
    // Nessun flusso: porta a caso.
    assert_eq!(n.inbound(&mut pkt(TCP, WEB, WAN, 60, &tcp(80, 40000, 0x02)), 0), Err(Drop::NoState));
    // Porta giusta ma da un altro host, o da un'altra porta dello stesso host.
    assert_eq!(n.inbound(&mut pkt(TCP, [6, 6, 6, 6], WAN, 60, &tcp(80, ext, 0x12)), 0), Err(Drop::NoState));
    assert_eq!(n.inbound(&mut pkt(TCP, WEB, WAN, 60, &tcp(81, ext, 0x12)), 0), Err(Drop::NoState));
    // Flusso scaduto (SYN senza risposta: 120 s).
    n.expire(121_000);
    assert_eq!(n.flows(), 0);
    assert_eq!(n.inbound(&mut pkt(TCP, WEB, WAN, 60, &tcp(80, ext, 0x12)), 121_000), Err(Drop::NoState));
}

#[test]
fn spoofing_ttl_e_frammenti() {
    let mut n = nat();
    assert_eq!(n.outbound(&mut pkt(TCP, [10, 9, 9, 9], WEB, 64, &tcp(1, 80, 2)), 0), Err(Drop::Policy));
    assert_eq!(n.outbound(&mut pkt(TCP, PC, WEB, 1, &tcp(1, 80, 2)), 0), Err(Drop::Ttl));
    let mut f = pkt(UDP, PC, WEB, 64, &[0, 1, 0, 53, 0, 8, 0, 0]);
    f[6] = 0x20; // altri frammenti
    let c = { f[10] = 0; f[11] = 0; checksum(&f[..20]) };
    f[10..12].copy_from_slice(&c.to_be_bytes());
    assert_eq!(n.outbound(&mut f, 0), Err(Drop::Fragment));
    let mut bad = pkt(TCP, PC, WEB, 64, &tcp(1, 80, 2));
    bad[10] ^= 1;
    assert_eq!(n.outbound(&mut bad, 0), Err(Drop::Malformed));
}

#[test]
fn udp_e_ping() {
    let mut n = nat();
    let mut u = vec![0x13, 0x88, 0, 53, 0, 12, 0, 0, 1, 2, 3, 4];
    let mut p = pkt(UDP, PC, WEB, 64, &u);
    n.outbound(&mut p, 0).unwrap();
    assert!(l4_ok(&p));
    let ext = ports(&p).0;
    u[0..2].copy_from_slice(&53u16.to_be_bytes());
    u[2..4].copy_from_slice(&ext.to_be_bytes());
    let mut r = pkt(UDP, WEB, WAN, 64, &u);
    n.inbound(&mut r, 1).unwrap();
    assert_eq!(ports(&r), (53, 5000));
    assert!(l4_ok(&r));
    // Ping: l'identificatore fa da porta.
    let mut e = pkt(ICMP, PC, WEB, 64, &[8, 0, 0, 0, 0x12, 0x34, 0, 1, b'h', b'i']);
    n.outbound(&mut e, 0).unwrap();
    assert!(l4_ok(&e));
    let id = u16::from_be_bytes([e[24], e[25]]);
    let mut er = pkt(ICMP, WEB, WAN, 64, &[0, 0, 0, 0, (id >> 8) as u8, id as u8, 0, 1, b'h', b'i']);
    n.inbound(&mut er, 1).unwrap();
    assert_eq!(er[24..26], [0x12, 0x34]);
    assert!(l4_ok(&er));
    // Altri ICMP in uscita (es. redirect) non passano.
    assert_eq!(n.outbound(&mut pkt(ICMP, PC, WEB, 64, &[5, 0, 0, 0, 0, 0, 0, 0]), 0), Err(Drop::Policy));
}

#[test]
fn icmp_errore_mtu_torna_al_dispositivo() {
    let mut n = nat();
    let mut p = pkt(TCP, PC, WEB, 64, &tcp(5000, 80, 0x10));
    n.outbound(&mut p, 0).unwrap();
    // "Frammentazione necessaria" dal router a metà strada, che cita il nostro pacchetto.
    let mut l4 = vec![3, 4, 0, 0, 0, 0, 0x05, 0x00];
    l4.extend_from_slice(&p[..28]);
    let mut e = pkt(ICMP, [9, 9, 9, 9], WAN, 64, &l4);
    assert_eq!(n.inbound(&mut e, 1).unwrap().ip, PC);
    assert_eq!(e[16..20], PC);
    assert_eq!(e[28 + 12..28 + 16], PC);
    assert_eq!(u16::from_be_bytes([e[48], e[49]]), 5000);
    assert!(l4_ok(&e));
    assert_eq!(checksum(&e[28..48]), 0);
}

#[test]
fn limite_per_dispositivo() {
    let mut n = nat();
    n.per_host = 3;
    for port in 0..3 {
        n.outbound(&mut pkt(UDP, PC, WEB, 64, &[0, port, 0, 53, 0, 8, 0, 0]), 0).unwrap();
    }
    assert_eq!(n.outbound(&mut pkt(UDP, PC, WEB, 64, &[0, 9, 0, 53, 0, 8, 0, 0]), 0), Err(Drop::Full));
    // Un altro dispositivo non ne risente.
    n.outbound(&mut pkt(UDP, [192, 168, 77, 101], WEB, 64, &[0, 9, 0, 53, 0, 8, 0, 0]), 0).unwrap();
}

fn dhcp(kind: u8, mac: [u8; 6], extra: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 240];
    m[0..3].copy_from_slice(&[1, 1, 6]);
    m[4..8].copy_from_slice(&[1, 2, 3, 4]);
    m[28..34].copy_from_slice(&mac);
    m[236..240].copy_from_slice(&[99, 130, 83, 99]);
    m.extend_from_slice(&[53, 1, kind]);
    m.extend_from_slice(extra);
    m.push(255);
    m
}

fn yiaddr(o: &[u8]) -> [u8; 4] {
    o[16..20].try_into().unwrap()
}

fn kind(o: &[u8]) -> u8 {
    o[242]
}

#[test]
fn dhcp_offerta_richiesta_e_avviso() {
    let mut d = Dhcpd::new(LAN, [10, 0, 2, 3]);
    let mut o = [0u8; 576];
    let a = [2, 0, 0, 0, 0, 0xa];
    let r = d.handle(&dhcp(1, a, &[]), 0, &mut o).unwrap();
    assert_eq!((kind(&o), yiaddr(&o)), (2, [192, 168, 77, 100]));
    assert_eq!(r.new_device, None);
    let r = d.handle(&dhcp(3, a, &[50, 4, 192, 168, 77, 100, 54, 4, 192, 168, 77, 1]), 1, &mut o).unwrap();
    assert_eq!((kind(&o), yiaddr(&o)), (5, [192, 168, 77, 100]));
    assert_eq!(r.new_device, Some(a));
    assert!(o[240..r.len].windows(6).any(|w| w == [6, 4, 10, 0, 2, 3]));
    // Rinnovo: nessun nuovo avviso.
    assert_eq!(d.handle(&dhcp(3, a, &[50, 4, 192, 168, 77, 100]), 2, &mut o).unwrap().new_device, None);
    // Secondo dispositivo: indirizzo diverso; se chiede quello occupato riceve NAK.
    let b = [2, 0, 0, 0, 0, 0xb];
    d.handle(&dhcp(1, b, &[]), 3, &mut o).unwrap();
    assert_eq!(yiaddr(&o), [192, 168, 77, 101]);
    d.handle(&dhcp(3, b, &[50, 4, 192, 168, 77, 100]), 4, &mut o).unwrap();
    assert_eq!(kind(&o), 6);
    // Fuori dall'intervallo: NAK.
    d.handle(&dhcp(3, b, &[50, 4, 192, 168, 77, 5]), 4, &mut o).unwrap();
    assert_eq!(kind(&o), 6);
    // Ha scelto un altro server: nessuna risposta.
    assert!(d.handle(&dhcp(3, b, &[54, 4, 9, 9, 9, 9]), 5, &mut o).is_none());
    // Rilascio: l'indirizzo torna libero.
    d.handle(&dhcp(7, a, &[]), 6, &mut o);
    d.handle(&dhcp(1, b, &[]), 7, &mut o).unwrap();
    assert_eq!(yiaddr(&o), [192, 168, 77, 100]);
}

#[test]
fn frame_udp_e_arp() {
    let mut f = [0u8; 600];
    f[42..46].copy_from_slice(b"ciao");
    let n = eth::udp_frame(&mut f, eth::BROADCAST, [2; 6], (LAN, 67), ([255; 4], 68), 4);
    assert_eq!(n, 46);
    assert_eq!(eth::ethertype(&f), eth::IPV4);
    assert!(l4_ok(&f[14..n]));
    let a = Arp::request([2; 6], WAN, [10, 0, 2, 2]);
    let mut b = [0u8; ARP_LEN];
    a.write(&mut b);
    assert_eq!(eth::dst(&b), eth::BROADCAST);
    assert_eq!(Arp::parse(&b), Some(a));
}

#[test]
fn mac_per_rete() {
    let s = [7u8; 32];
    let a = mac_for(&s, b"Casa");
    assert_eq!(a, mac_for(&s, b"Casa"));
    assert_ne!(a, mac_for(&s, b"Bar"));
    assert_ne!(a, mac_for(&[8u8; 32], b"Casa"));
    assert_eq!(a[0] & 3, 2);
    let mut k = Known::default();
    assert!(k.check([1; 6]));
    assert!(!k.check([1; 6]));
}
