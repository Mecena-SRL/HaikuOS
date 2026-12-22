//! Trasmissione: strutture per il firmware uguali a quelle che riempie ath9k_htc (byte presi
//! eseguendo il C con le strutture di `htc.h`) e trame pronte per la pipe TX.
use haiku_wifi::attendi;
use haiku_wifi::ar9271::{tx, Regs};
use haiku_wifi::{htc, mac};

const OWN: [u8; 6] = [0, 0x22, 0x33, 0x44, 0x55, 0x66];
const AP: [u8; 6] = [2, 0x11, 0x22, 0x33, 0x44, 0x55];

#[test]
fn strutture_come_ath9k() {
    assert_eq!(tx::vap(OWN), [0, 1, 0, 34, 51, 68, 85, 102, 0, 9, 0, 0]);
    assert_eq!(tx::node(0, OWN, None), [0, 34, 51, 68, 85, 102, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 255, 255, 0]);
    assert_eq!(tx::node(1, AP, Some(AP)), [2, 17, 34, 51, 68, 85, 2, 17, 34, 51, 68, 85, 1, 0, 0, 0, 0, 0, 0, 32, 0, 0]);
    let r = tx::rates(1, &tx::RATES_BG);
    assert_eq!(r[..21], [1, 1, 0, 0, 0, 0, 0, 0, 12, 2, 4, 11, 22, 12, 18, 24, 36, 48, 72, 96, 108]);
    assert!(r[21..].iter().all(|&b| b == 0));
}

#[derive(Default)]
struct Fw(Vec<(u16, Vec<u8>)>);
impl Regs for Fw {
    async fn read(&mut self, _: u32) -> Option<u32> {
        Some(0)
    }
    async fn write(&mut self, _: &[(u32, u32)]) -> Option<()> {
        Some(())
    }
    async fn delay_us(&mut self, _: u32) {}
    async fn wmi(&mut self, cmd: u16, body: &[u8]) -> Option<()> {
        self.0.push((cmd, body.to_vec()));
        Some(())
    }
}

#[test]
fn interfaccia_e_nodi() {
    let mut f = Fw::default();
    attendi(tx::attach(&mut f, OWN)).unwrap();
    attendi(tx::add_ap(&mut f, AP)).unwrap();
    let ids: Vec<u16> = f.0.iter().map(|x| x.0).collect();
    assert_eq!(ids, [0x13, 0x10, 0x10, 0x17]);
    assert_eq!((f.0[0].1.len(), f.0[1].1.len(), f.0[3].1.len()), (12, 22, 72));
}

#[test]
fn trama_per_la_pipe_tx() {
    // Sonda: gestione, canale HTC 5, `tx_mgmt_hdr` col nodo nostro.
    let mut p = [0u8; 64];
    let n = mac::probe_request(&mut p, OWN, b"", 1).unwrap();
    let mut out = [0u8; 256];
    let k = tx::frame(&mut out, 5, 6, tx::NODE_OWN, &p[..n]).unwrap();
    assert_eq!(k, 4 + 8 + 8 + n);
    assert_eq!(u16::from_le_bytes([out[0], out[1]]) as usize, k - 4);
    assert_eq!(u16::from_le_bytes([out[2], out[3]]), 0x697e);
    let (ep, body) = htc::htc_parse(&out[4..k]).unwrap();
    assert_eq!((ep, &body[..8], &body[8..]), (5, &[0, 0, 0, 0, 0, 0xff, 0, 0][..], &p[..n]));
    // Dati verso l'AP: canale dei dati, `tx_frame_hdr` normale col nodo dell'AP.
    let d = [0x08, 0x01, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 0, 0, 0xaa];
    let k = tx::frame(&mut out, 5, 6, tx::NODE_AP, &d).unwrap();
    let (ep, body) = htc::htc_parse(&out[4..k]).unwrap();
    assert_eq!((ep, &body[..12], &body[12..]), (6, &[2, 1, 0, 0, 0, 0, 0, 0, 0, 0xff, 0, 0][..], &d[..]));
    assert_eq!(tx::frame(&mut [0u8; 16], 5, 6, 0, &d), None);
}

/// Trama 802.11 dell'AP come arriva dalla pipe RX: HTC, stato RX del chip (40 byte), FCS.
fn dal_chip(f: &[u8]) -> Vec<u8> {
    let mut s = [0u8; 40];
    s[8..10].copy_from_slice(&((f.len() + 4) as u16).to_be_bytes());
    s[12] = 50;
    let body = [&s[..], f, &[0; 4]].concat();
    let mut out = vec![0; 8 + body.len()];
    let n = htc::htc(&mut out, 6, &body).unwrap();
    out.truncate(n);
    out
}

/// Rete aperta dal driver: trame del collegamento attraverso le intestazioni del firmware e
/// lo stato RX del chip, fino a BSSID e AID nel MAC.
#[test]
fn collegamento_attraverso_il_chip() {
    use haiku_wifi::ar9271::{chan, rx};
    let mut beacon = vec![0x80, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    beacon.extend(AP.iter().chain(&AP).chain(&[0, 0]).chain(&[0; 8]).chain(&[100, 0, 1, 0]));
    beacon.extend([0, 4, b'C', b'a', b's', b'a', 3, 1, 11]);
    let p = dal_chip(&beacon);
    let f = rx::frame(&p).unwrap();
    let bss = mac::parse_bss(f.data, f.rssi).unwrap();
    assert_eq!((bss.channel, bss.rssi), (11, -45));
    let (mut out, mut usb) = ([0u8; 512], [0u8; 1024]);
    let (mut l, s) = mac::Link::start(bss, OWN, b"", [1; 96], &mut out).unwrap();
    let mac::Step::Send(n) = s else { panic!() };
    // Al firmware: gestione verso il nodo dell'AP, autenticazione aperta.
    let k = tx::frame(&mut usb, 5, 6, tx::NODE_AP, &out[..n]).unwrap();
    let (_, b) = htc::htc_parse(&usb[4..k]).unwrap();
    assert_eq!((b[0], b[8]), (tx::NODE_AP, 0xb0));
    // Risposte dell'AP dal chip: autenticazione, poi associazione con AID 5.
    let da = |sub: u8, body: &[u8]| {
        let mut f = vec![sub << 4, 0, 0, 0];
        f.extend(OWN.iter().chain(&AP).chain(&AP).chain(&[0, 0]).chain(body));
        dal_chip(&f)
    };
    let a = da(11, &[0, 0, 2, 0, 0, 0]);
    assert!(matches!(l.receive(rx::frame(&a).unwrap().data, &mut out), mac::Step::Send(_)));
    let a = da(1, &[1, 0, 0, 0, 5, 0xc0]);
    assert!(matches!(l.receive(rx::frame(&a).unwrap().data, &mut out), mac::Step::Up { .. }));
    let (b, aid) = l.bss();
    let mut fw = Fw::default();
    attendi(tx::add_ap(&mut fw, b.bssid)).unwrap();
    attendi(chan::join(&mut fw, b.bssid, aid)).unwrap();
    assert_eq!((aid, fw.0.len()), (5, 2));
}
