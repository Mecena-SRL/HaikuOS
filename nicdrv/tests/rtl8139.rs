//! RTL8139 contro un modello del datasheet: avvio, trasmissione a turno sui 4 descrittori,
//! anello di ricezione con giro oltre la fine (WRAP), errore che riavvia la ricezione, corazza.
mod common;

use common::{frame, Machine, Mem, Model, Regs, BASE};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::rtl8139::{Rtl8139, DMA_LEN, POLICY};
use haiku_nicdrv::{Error, Hw, Nic, W};

const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
const RING: usize = 8192;

struct Dev {
    r: Regs,
    sent: Vec<Vec<u8>>,
    /// Posizione di scrittura nell'anello (CBR).
    cbr: usize,
    link: bool,
}

impl Dev {
    fn new() -> Self {
        let mut r = Regs(vec![0; 256]);
        r.0[..6].copy_from_slice(&MAC);
        Dev { r, sent: vec![], cbr: 0, link: true }
    }
    fn capr(&self) -> usize {
        (self.r.get(W::B16, 0x38) as u16).wrapping_add(16) as usize % RING
    }
    /// La scheda riceve un frame dalla rete (con 4 byte di FCS dopo i dati).
    fn inject(&mut self, mem: &mut Mem, data: &[u8], status: u16) {
        let rb = self.r.get(W::B32, 0x30) as u64;
        let len = data.len() + 4;
        let mut pkt = Vec::new();
        pkt.extend_from_slice(&status.to_le_bytes());
        pkt.extend_from_slice(&(len as u16).to_le_bytes());
        pkt.extend_from_slice(data);
        pkt.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        // WRAP: si scrive di seguito anche oltre la fine dell'anello.
        mem.at(rb + self.cbr as u64, pkt.len()).copy_from_slice(&pkt);
        self.cbr = (self.cbr + pkt.len() + 3) & !3;
        self.cbr %= RING;
    }
}

impl Model for Dev {
    fn read(&mut self, _: &mut Mem, w: W, off: u32) -> u32 {
        match off {
            // BUFE: l'anello è vuoto quando la lettura ha raggiunto la scrittura.
            0x37 => self.r.get(w, off) & !1 | (self.capr() == self.cbr) as u32,
            0x64 => 0x7829 | if self.link { 4 } else { 0 },
            _ => self.r.get(w, off),
        }
    }
    fn write(&mut self, mem: &mut Mem, w: W, off: u32, v: u32) {
        match off {
            0x37 if v & 0x10 != 0 => {
                // Reset: descrittori di trasmissione all'host, anello da capo.
                for i in 0..4 {
                    self.r.set(W::B32, 0x10 + 4 * i, 1 << 13);
                }
                self.cbr = 0;
            }
            0x37 => self.r.set(w, off, v),
            0x10..=0x1F => {
                let i = (off - 0x10) / 4;
                let len = (v & 0x1FFF) as usize;
                let addr = self.r.get(W::B32, 0x20 + 4 * i) as u64;
                self.sent.push(mem.at(addr, len).to_vec());
                self.r.set(W::B32, off, v | 1 << 13 | 1 << 15);
            }
            _ => self.r.set(w, off, v),
        }
    }
}

fn up() -> Rtl8139<Machine<Dev>> {
    Rtl8139::init(Machine::new(Dev::new(), DMA_LEN)).unwrap()
}

#[test]
fn avvio_e_mac() {
    let mut n = up();
    assert_eq!(n.mac(), MAC);
    assert!(n.link());
    let m = n.hw();
    assert_eq!(m.dev.r.get(W::B32, 0x30) as u64, BASE);
    assert_eq!(m.dev.r.get(W::B8, 0x37), 0x0C);
    // Anello vuoto all'avvio.
    let mut out = [0u8; 1514];
    assert_eq!(n.recv(&mut out), None);
    n.hw().dev.link = false;
    assert!(!n.link());
}

#[test]
fn zona_dma_sopra_4_gb_rifiutata() {
    let mut m = Machine::new(Dev::new(), DMA_LEN);
    m.mem.base = 0xFFFF_F000;
    assert_eq!(Rtl8139::init(m).err(), Some(Error::Dma));
    assert_eq!(Rtl8139::init(Machine::new(Dev::new(), DMA_LEN - 1)).err(), Some(Error::Dma));
}

#[test]
fn trasmissione_a_turno_e_riempimento() {
    let mut n = up();
    for i in 0..10u8 {
        assert!(n.send(&frame(100 + i as usize, i)));
    }
    assert!(n.send(&frame(20, 99)));
    assert!(!n.send(&[]));
    assert!(!n.send(&[0; 1515]));
    let sent = &n.hw().dev.sent;
    assert_eq!(sent.len(), 11);
    for i in 0..10u8 {
        assert_eq!(sent[i as usize], frame(100 + i as usize, i));
    }
    // Frame corto: 60 byte, il resto a zero.
    assert_eq!(sent[10].len(), 60);
    assert_eq!(&sent[10][..20], &frame(20, 99)[..]);
    assert!(sent[10][20..].iter().all(|&b| b == 0));
}

#[test]
fn ricezione_con_giro_dell_anello() {
    let mut n = up();
    let mut out = [0u8; 1514];
    // 400 frame di misure diverse: l'anello da 8 KB gira molte volte, anche a metà pacchetto.
    for i in 0..400usize {
        let f = frame(60 + (i * 37) % 1455, i as u8);
        let m = n.hw();
        m.dev.inject(&mut m.mem, &f, 1);
        assert_eq!(n.recv(&mut out), Some(f.len()), "frame {i}");
        assert_eq!(&out[..f.len()], &f[..], "frame {i}");
        assert_eq!(n.recv(&mut out), None);
    }
}

#[test]
fn pacchetto_rovinato_riavvia_la_ricezione() {
    let mut n = up();
    let mut out = [0u8; 1514];
    let m = n.hw();
    m.dev.inject(&mut m.mem, &frame(80, 1), 0);
    assert_eq!(n.recv(&mut out), None);
    // Dopo il riavvio l'anello riparte da 0.
    let m = n.hw();
    m.dev.cbr = 0;
    m.dev.inject(&mut m.mem, &frame(90, 2), 1);
    assert_eq!(n.recv(&mut out), Some(90));
}

#[test]
fn dentro_la_corazza_nessun_guasto() {
    let cage = Cage::new(Machine::new(Dev::new(), DMA_LEN), POLICY);
    let mut n = Rtl8139::init(cage).unwrap();
    let mut out = [0u8; 1514];
    for i in 0..50u8 {
        assert!(n.send(&frame(64 + i as usize, i)));
        let m = n.hw().inner();
        m.dev.inject(&mut m.mem, &frame(70 + i as usize, i), 1);
        assert_eq!(n.recv(&mut out), Some(70 + i as usize));
    }
    assert!(n.link());
    assert_eq!(n.hw().faults(), 0);
}

#[test]
fn corazza_blocca_eeprom_e_dma_fuori_zona() {
    let mut c = Cage::new(Machine::new(Dev::new(), DMA_LEN), POLICY);
    // Programmazione della EEPROM (9346CR = 0x80): non arriva alla scheda e chiude la corazza.
    c.w8(0x50, 0x80);
    assert_eq!(c.inner().dev.r.get(W::B8, 0x50), 0);
    assert!(c.stopped());
    assert_eq!(c.r8(0x00), 0xFF);

    let mut c = Cage::new(Machine::new(Dev::new(), DMA_LEN), POLICY);
    // Anello di ricezione puntato fuori dalla zona concessa.
    c.w32(0x30, (BASE + DMA_LEN as u64) as u32);
    assert_eq!(c.inner().dev.r.get(W::B32, 0x30), 0);
    let f = c.last_fault().unwrap();
    assert!(f.write && f.off == 0x30);
    assert!(c.stopped());
}
