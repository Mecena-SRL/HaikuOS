//! Schede di rete su USB contro un dispositivo finto: scelta della configurazione, apertura, frame.
use haiku_usb::eth::{self, better, parse, Cursor, Proto, Session, TX_MAX};
use haiku_usb::pipe::{Pipes, XferError};
use haiku_usb::setup::Setup;

fn config(n: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body: Vec<u8> = parts.concat();
    let mut c = vec![9, 2, 0, 0, 2, n, 0, 0x80, 50];
    c.extend(body);
    let l = c.len() as u16;
    c[2..4].copy_from_slice(&l.to_le_bytes());
    c
}
const DATA1: &[u8] = &[9, 4, 1, 0, 0, 10, 0, 1, 0, 9, 4, 1, 1, 2, 10, 0, 1, 0, 7, 5, 0x82, 2, 0, 2, 0, 7, 5, 0x03, 2, 0, 2, 0];
const UNION: &[u8] = &[5, 0x24, 0, 0x10, 1, 5, 0x24, 6, 0, 1];
const ETHER: &[u8] = &[13, 0x24, 0x0F, 5, 0, 0, 0, 0, 0xEA, 5, 0, 0, 0];

fn ncm() -> Vec<u8> {
    config(2, &[&[9, 4, 0, 0, 1, 2, 13, 0, 0], UNION, ETHER, &[6, 0x24, 0x1A, 0, 1, 0], &[7, 5, 0x81, 3, 16, 0, 9], DATA1])
}
/// Come un telefono Android: RNDIS e poi ADB.
fn rndis() -> Vec<u8> {
    config(
        1,
        &[
            &[8, 11, 0, 2, 0xE0, 1, 3, 0],
            &[9, 4, 0, 0, 1, 0xE0, 1, 3, 0],
            UNION,
            &[7, 5, 0x81, 3, 8, 0, 9],
            &[9, 4, 1, 0, 2, 10, 0, 0, 0, 7, 5, 0x82, 2, 0, 2, 0, 7, 5, 0x01, 2, 0, 2, 0],
            &[9, 4, 2, 0, 2, 0xFF, 0x42, 1, 0, 7, 5, 0x83, 2, 0, 2, 0, 7, 5, 0x02, 2, 0, 2, 0],
        ],
    )
}

#[test]
fn sceglie_la_configurazione() {
    let vendor = config(1, &[&[9, 4, 0, 0, 2, 0xFF, 0xFF, 0, 0, 7, 5, 0x81, 2, 0, 2, 0, 7, 5, 2, 2, 0, 2, 0]]);
    let ecm = config(3, &[&[9, 4, 0, 0, 1, 2, 6, 0, 0], UNION, ETHER, DATA1]);
    assert_eq!(parse(&vendor), None);
    let n = parse(&ncm()).unwrap();
    assert_eq!((n.proto, n.config, n.data_iface, n.data_alt, n.mac_string, n.ep_in, n.ep_out, n.mps_out), (Proto::Ncm, 2, 1, 1, 5, 0x82, 3, 512));
    assert_eq!((n.notify, parse(&rndis()).unwrap().notify), ((0x81, 16, 9), (0, 0, 0)));
    let r = parse(&rndis()).unwrap();
    assert_eq!((r.proto, r.data_alt, r.ep_in, r.ep_out), (Proto::Rndis, 0, 0x82, 1));
    let e = parse(&ecm);
    assert_eq!(e.unwrap().proto, Proto::Ecm);
    // Realtek: privata, poi le standard. In qualunque ordine vince NCM.
    assert_eq!(better(better(parse(&vendor), e), Some(n)), Some(n));
    assert_eq!(better(Some(n), better(Some(r), e)), Some(n));
    // Tagliata in un punto qualsiasi: niente panico, e mai una scheda a metà.
    for c in [ncm(), rndis()] {
        for k in 0..c.len() {
            if let Some(e) = parse(&c[..k]) {
                assert!(e.ep_in != 0 && e.ep_out != 0);
            }
        }
    }
}

/// Il dispositivo: risponde alle richieste di controllo e se le segna.
#[derive(Default)]
struct Finto {
    log: Vec<(u8, u8, u16)>,
    ntb_in: u32,
    ntb_out: u32,
    reply: Vec<Vec<u8>>,
    mac: [u8; 6],
}

impl Pipes for Finto {
    fn control(&mut self, s: Setup, d: &mut [u8]) -> Result<usize, XferError> {
        self.log.push((s.request_type, s.request, s.value));
        let r: Vec<u8> = match (s.request_type, s.request) {
            (0x80, 6) => {
                let t: String = self.mac.iter().map(|b| format!("{b:02X}")).collect();
                [26, 3].into_iter().chain(t.bytes().flat_map(|c| [c, 0])).collect()
            }
            (0xA1, 0x80) => {
                let mut v = vec![28, 0, 1, 0];
                v.extend(self.ntb_in.to_le_bytes());
                v.extend([4, 0, 0, 0, 4, 0, 0, 0]);
                v.extend(self.ntb_out.to_le_bytes());
                v.extend([4, 0, 2, 0, 8, 0, 0, 0]); // divisore 4, resto 2, tabella a 8
                v
            }
            (0x21, 0x86) => {
                self.ntb_in = u32::from_le_bytes(d[..4].try_into().unwrap());
                vec![]
            }
            (0x21, 0) => {
                let w = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
                assert_eq!(w(4) as usize, d.len());
                let mut v: Vec<u32> = vec![w(0) | 1 << 31, 0, w(8), 0];
                match w(0) {
                    2 => v.extend([1, 0, 1, 0, 1, 1600, 0, 0, 0]),
                    4 => {
                        assert_eq!(w(12), 0x0101_0101);
                        // Come QEMU: la posizione dei dati sta dentro il messaggio.
                        assert!(w(20) as usize + 8 < d.len() && (w(20) + 8 + w(16)) as usize <= d.len());
                        v.extend([6, 16]);
                    }
                    5 => assert_eq!((w(12), w(28)), (0x0001_010E, 0x0D)),
                    k => panic!("{k}"),
                }
                let mut v: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
                if w(0) == 4 {
                    v.extend(self.mac);
                }
                let n = v.len() as u32;
                v[4..8].copy_from_slice(&n.to_le_bytes());
                // Prima un «non pronto», poi un avviso di stato, poi la risposta.
                self.reply = vec![v, [7u32, 20, 0x4001_000B, 0, 0].iter().flat_map(|x| x.to_le_bytes()).collect(), vec![0]];
                vec![]
            }
            (0xA1, 1) => self.reply.pop().ok_or(XferError::Stall)?,
            _ => vec![],
        };
        let n = r.len().min(d.len());
        d[..n].copy_from_slice(&r[..n]);
        Ok(n)
    }
    fn bulk_in(&mut self, _: u8, _: &mut [u8]) -> Result<usize, XferError> {
        unreachable!()
    }
    fn bulk_out(&mut self, _: u8, _: &[u8]) -> Result<usize, XferError> {
        unreachable!()
    }
    fn reset_endpoint(&mut self, _: u8) -> Result<(), XferError> {
        unreachable!()
    }
}

fn apri(cfg: &[u8], f: &mut Finto) -> Result<Session, XferError> {
    eth::open(f, &parse(cfg).unwrap(), &mut || {})
}
fn finto() -> Finto {
    Finto { ntb_in: 65536, ntb_out: 16384, mac: [2, 0, 0xAB, 1, 2, 3], ..Default::default() }
}
fn frames(s: &Session, b: &[u8]) -> Vec<Vec<u8>> {
    let mut c = Cursor::default();
    std::iter::from_fn(|| s.next(b, &mut c)).map(|(a, n)| b[a..a + n].to_vec()).collect()
}

#[test]
fn ncm_apre_e_imballa() {
    let mut f = finto();
    let mut s = apri(&ncm(), &mut f).unwrap();
    assert_eq!((s.mac, f.ntb_in), (f.mac, 16384));
    // Il formato si sceglie prima di accendere l'interfaccia dati.
    let at = |r| f.log.iter().position(|l| (l.0, l.1) == r).unwrap();
    assert!(at((0x21, 0x86)) < at((1, 11)) && at((1, 11)) < at((0x21, 0x43)));
    for n in 14..=1514usize {
        let (frame, mut out) = ((0..n).map(|i| i as u8).collect::<Vec<_>>(), [0xEE; TX_MAX]);
        let (len, zlp) = s.encode(&frame, &mut out).unwrap();
        assert_eq!(zlp, len % 512 == 0);
        let (t, d) = (u16::from_le_bytes([out[10], out[11]]) as usize, len - n);
        assert!(t % 8 == 0 && d % 4 == 2 && d >= t + 16, "{t} {d}");
        assert_eq!(frames(&s, &out[..len]), [frame]);
    }
    assert!(s.encode(&[0; 1515], &mut [0; TX_MAX]).is_none());
    // Uscita troppo piccola per un frame: rifiutata.
    assert!(apri(&ncm(), &mut Finto { ntb_out: 1024, ..finto() }).is_err());
    assert!(apri(&ncm(), &mut Finto { mac: [0; 6], ..finto() }).is_err());
}

#[test]
fn ncm_legge_blocchi_pieni_e_storti() {
    let s = apri(&ncm(), &mut finto()).unwrap();
    // Due tabelle, tre frame.
    let mut b = vec![0u8; 400];
    let put = |b: &mut Vec<u8>, i: usize, v: &[u16]| v.iter().enumerate().for_each(|(k, x)| b[i + 2 * k..i + 2 * k + 2].copy_from_slice(&x.to_le_bytes()));
    b[..4].copy_from_slice(b"NCMH");
    put(&mut b, 4, &[12, 7, 400, 12]);
    b[12..16].copy_from_slice(b"NCM0");
    put(&mut b, 16, &[20, 200, 100, 20, 130, 60, 0, 0]);
    b[200..204].copy_from_slice(b"NCM0");
    put(&mut b, 204, &[16, 0, 300, 14, 0, 0]);
    assert_eq!(frames(&s, &b).iter().map(Vec::len).collect::<Vec<_>>(), [20, 60, 14]);
    // Tabella che punta a sé stessa: finisce.
    put(&mut b, 206, &[200]);
    assert!(frames(&s, &b).len() < 20);
    // Frame oltre la fine: saltato, gli altri no.
    put(&mut b, 20, &[390, 60]);
    assert_eq!(frames(&s, &b)[0].len(), 60);
    rovina(&s, &b);
}

/// Come un RTL8152 o RTL8153: privata la prima configurazione, ECM la seconda.
fn ecm() -> Vec<u8> {
    config(2, &[&[9, 4, 0, 0, 1, 2, 6, 0, 0], UNION, ETHER, &[7, 5, 0x83, 3, 16, 0, 8], DATA1])
}

#[test]
fn ecm_apre_e_manda_frame_nudi() {
    let mut f = finto();
    let mut s = apri(&ecm(), &mut f).unwrap();
    assert_eq!((s.mac, s.rx_size(), parse(&ecm()).unwrap().notify), (f.mac, TX_MAX, (0x83, 16, 8)));
    assert_eq!(apri(&ncm(), &mut finto()).unwrap().rx_size(), eth::RX_MAX);
    for n in [14usize, 60, 512, 1024, 1514] {
        let (frame, mut out) = (vec![n as u8; n], [0xEE; TX_MAX]);
        // Un frame lungo un multiplo del pacchetto vuole quello vuoto dopo.
        assert_eq!(s.encode(&frame, &mut out), Some((n, n % 512 == 0)));
        assert_eq!(frames(&s, &out[..n]), [frame]);
    }
    assert!(frames(&s, &[0; 13]).is_empty() && frames(&s, &[0; 1515]).is_empty());
}

#[test]
fn avvisi_del_cavo() {
    use eth::{Cable::*, Notices};
    let (on, off) = ([0xA1, 0, 1, 0, 0, 0, 0, 0], [0xA1, 0, 0, 0, 0, 0, 0, 0]);
    let speed = [&[0xA1, 0x2A, 0, 0, 0, 0, 8, 0][..], &1_000_000_000u32.to_le_bytes(), &[0; 4]].concat();
    let all = [&off[..], &on, &speed, &off].concat();
    // Tutti insieme, o spezzati in pacchetti di qualunque misura.
    for k in 1..=all.len() {
        let (mut x, mut v) = (Notices::default(), vec![]);
        all.chunks(k).for_each(|c| x.feed(c, &mut |e| v.push(e)));
        assert_eq!(v, [Off, On, Speed(1_000_000_000), Off], "{k}");
    }
    // Avvisi d'altro e byte a caso: niente panico, e dopo la spazzatura si riprende.
    let (mut x, mut v, mut r) = (Notices::default(), vec![], 7u32);
    x.feed(&[0xA1, 1, 0, 0, 0, 0, 0, 0], &mut |e| v.push(e));
    x.feed(&[9; 11], &mut |e| v.push(e));
    x.feed(&on, &mut |e| v.push(e));
    assert_eq!(v, [On]);
    for _ in 0..50_000 {
        r = r.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        x.feed(&r.to_be_bytes()[..1 + (r >> 30) as usize], &mut |_| {});
        x.feed(&[0xA1, (r >> 9) as u8], &mut |_| {});
    }
}

#[test]
fn rndis_apre_e_imballa() {
    let mut f = finto();
    let mut s = apri(&rndis(), &mut f).unwrap();
    assert_eq!(s.mac, f.mac);
    let mut tutti = Vec::new();
    for n in [14usize, 60, 468, 980, 1514] {
        let mut out = [0xEE; TX_MAX];
        let (len, zlp) = s.encode(&vec![n as u8; n], &mut out).unwrap();
        // 468 + 44 = 512: un byte in più al posto del pacchetto vuoto.
        assert!(!zlp && len % 512 != 0 && len == 44 + n + ((n + 44) % 512 == 0) as usize);
        assert_eq!(frames(&s, &out[..len]), [vec![n as u8; n]]);
        tutti.extend_from_slice(&out[..44 + n]);
    }
    // Più messaggi nello stesso trasferimento.
    assert_eq!(frames(&s, &tutti).iter().map(Vec::len).collect::<Vec<_>>(), [14, 60, 468, 980, 1514]);
    rovina(&s, &tutti);
}

/// Byte a caso e tagli: niente panico, e i frame stanno sempre dentro il blocco.
fn rovina(s: &Session, b: &[u8]) {
    let mut x = 12345u32;
    let mut r = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as usize
    };
    for _ in 0..20_000 {
        let mut m = b[..1 + r() % b.len()].to_vec();
        for _ in 0..1 + r() % 4 {
            let (k, v) = (r() % m.len().min(260), r() as u8);
            m[k] = v;
        }
        assert!(frames(s, &m).len() < 1000);
    }
}
