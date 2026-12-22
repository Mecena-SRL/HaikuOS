//! Ricezione: registri di avvio e trame dalla pipe RX fino alle reti viste.
use haiku_wifi::attendi;
use haiku_wifi::ar9271::{rx, Regs};
use haiku_wifi::{htc, mac};
use std::collections::BTreeMap;

struct Mem(BTreeMap<u32, u32>);
impl Regs for Mem {
    async fn read(&mut self, r: u32) -> Option<u32> {
        Some(*self.0.get(&r).unwrap_or(&0))
    }
    async fn write(&mut self, w: &[(u32, u32)]) -> Option<()> {
        self.0.extend(w.iter().copied());
        Some(())
    }
    async fn delay_us(&mut self, _: u32) {}
}

#[test]
fn avvio() {
    // Dopo il reset: ricezione bloccata (DIAG_SW) e DMA di lunghezza zero acceso.
    let mut m = Mem(BTreeMap::from([(0x8048, 0x0200_0020 | 0x8), (0x0034, 0x15)]));
    attendi(rx::start(&mut m, rx::FILTER_SCAN)).unwrap();
    assert_eq!((m.0[&0x0008], m.0[&0x803c], m.0[&0x8048], m.0[&0x0034]), (4, 0x17, 0x8, 0x5));
}

/// Beacon di "Casa" con FCS, dietro lo stato RX del chip e l'intestazione HTC.
fn pacchetto(status: u8, rssi: i8) -> Vec<u8> {
    let mut f = vec![0x80, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    f.extend([2, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 1, 0, 0]); // SA, BSSID, sequenza
    f.extend([0; 8]); // TSF
    f.extend([100, 0, 0x01, 0x04]); // intervallo, capacità ESS + short slot
    f.extend([0, 4, b'C', b'a', b's', b'a', 3, 1, 6]); // SSID, canale 6
    f.extend([0xde, 0xad, 0xbe, 0xef]); // FCS
    let mut s = [0u8; 40];
    s[..8].copy_from_slice(&123456u64.to_be_bytes());
    s[8..10].copy_from_slice(&(f.len() as u16).to_be_bytes());
    s[10] = status;
    s[12] = rssi as u8;
    s[20] = 0x1b; // 1 Mb/s
    let body = [&s[..], &f].concat();
    let mut out = vec![0; 8 + body.len()];
    let n = htc::htc(&mut out, 6, &body).unwrap();
    out.truncate(n);
    out
}

#[test]
fn trama_e_rete() {
    let p = pacchetto(0, 40);
    let f = rx::frame(&p).unwrap();
    assert_eq!((f.tsf, f.status, f.rssi, f.rate, f.data.len()), (123456, 0, -55, 0x1b, p.len() - 8 - 40 - 4));
    let b = mac::parse_bss(f.data, f.rssi).unwrap();
    assert_eq!((b.ssid(), b.channel, b.rssi), (&b"Casa"[..], 6, -55));
    // Due pacchetti nello stesso trasferimento USB.
    let mut usb = vec![0; 4096];
    let a = htc::tx_stream(&mut usb, &p).unwrap();
    let mut s = usb[..a].to_vec();
    s[2..4].copy_from_slice(&0x4e00u16.to_le_bytes());
    s.resize((a + 3) & !3, 0);
    let s = [s.clone(), s].concat();
    assert_eq!(htc::rx_stream(&s).filter_map(rx::frame).count(), 2);
    // Lunghezza sbagliata: scartata.
    let mut q = pacchetto(1, 0);
    q.pop();
    assert_eq!(rx::frame(&q), None);
}
