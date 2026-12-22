//! PCnet contro un modello del datasheet: reset leggendo RESET, stile 2, blocco di
//! inizializzazione, anelli con OWN, TDMD, giro degli anelli, corazza.
mod common;

use common::{frame, Machine, Mem, Model, BASE};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::pcnet::{Pcnet, DMA_LEN, POLICY};
use haiku_nicdrv::{Error, Nic, W};

const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0xAB, 0xCD, 0xEF];
const OWN: u32 = 1 << 31;

#[derive(Default)]
struct Dev {
    rap: u16,
    csr: Vec<u16>,
    bcr: [u16; 32],
    rdra: u64,
    tdra: u64,
    rn: usize,
    tn: usize,
    ri: usize,
    ti: usize,
    sent: Vec<Vec<u8>>,
    resets: u32,
    started: bool,
}

impl Dev {
    fn new() -> Self {
        let mut d = Dev { csr: vec![0; 128], ..Dev::default() };
        d.bcr[4] = 0x00C0;
        d
    }
    fn inject(&mut self, mem: &mut Mem, data: &[u8]) -> bool {
        let d = self.rdra + 16 * self.ri as u64;
        let st = mem.r32(d + 4);
        if st & OWN == 0 {
            return false;
        }
        let cap = (st & 0xFFF).wrapping_neg() as usize & 0xFFF;
        assert!(cap >= data.len() + 4);
        let buf = mem.r32(d) as u64;
        mem.at(buf, data.len()).copy_from_slice(data);
        mem.at(buf + data.len() as u64, 4).copy_from_slice(&[1, 2, 3, 4]);
        mem.w32(d + 8, (data.len() + 4) as u32);
        mem.w32(d + 4, st & !OWN | 1 << 25 | 1 << 24);
        self.ri = (self.ri + 1) % self.rn;
        true
    }
    fn csr0_write(&mut self, mem: &mut Mem, v: u16) {
        let c = &mut self.csr[0];
        *c &= !(v & 0x7F00); // IDON, TINT, RINT... si azzerano scrivendo 1
        if v & 1 != 0 {
            let ib = (self.csr[1] as u64) | (self.csr[2] as u64) << 16;
            assert_eq!(self.bcr[20] & 0xFF, 2, "stile software 2");
            let b = mem.at(ib, 28).to_vec();
            assert_eq!(&b[4..10], &MAC);
            self.rn = 1 << (b[2] >> 4);
            self.tn = 1 << (b[3] >> 4);
            self.rdra = u32::from_le_bytes(b[20..24].try_into().unwrap()) as u64;
            self.tdra = u32::from_le_bytes(b[24..28].try_into().unwrap()) as u64;
            self.csr[0] |= 1 << 8;
        }
        if v & 2 != 0 {
            self.started = true;
            self.csr[0] |= 2;
        }
        if v & 8 != 0 && self.started {
            loop {
                let d = self.tdra + 16 * self.ti as u64;
                let st = mem.r32(d + 4);
                if st & OWN == 0 {
                    break;
                }
                assert_eq!(st & (3 << 24), 3 << 24, "STP e ENP");
                let len = (st & 0xFFF).wrapping_neg() as usize & 0xFFF;
                let buf = mem.r32(d) as u64;
                self.sent.push(mem.at(buf, len).to_vec());
                mem.w32(d + 4, st & !OWN);
                self.ti = (self.ti + 1) % self.tn;
            }
        }
    }
}

impl Model for Dev {
    fn read(&mut self, _: &mut Mem, w: W, off: u32) -> u32 {
        match off {
            0x00..=0x0F => {
                assert_eq!(w, W::B8);
                if off < 6 {
                    MAC[off as usize] as u32
                } else {
                    0x57
                }
            }
            0x10 => self.csr[self.rap as usize] as u32,
            0x12 => self.rap as u32,
            0x14 => {
                *self = Dev { resets: self.resets + 1, sent: core::mem::take(&mut self.sent), ..Dev::new() };
                0
            }
            0x16 if self.rap == 4 => (self.bcr[4] | 0x8000) as u32,
            0x16 => self.bcr[self.rap as usize] as u32,
            _ => panic!("lettura fuori mappa {off:#x}"),
        }
    }
    fn write(&mut self, mem: &mut Mem, w: W, off: u32, v: u32) {
        assert_eq!(w, W::B16, "solo accessi a 16 bit (WIO)");
        match off {
            0x10 if self.rap == 0 => self.csr0_write(mem, v as u16),
            0x10 => self.csr[self.rap as usize] = v as u16,
            0x12 => self.rap = v as u16 & 0x7F,
            0x16 => self.bcr[self.rap as usize] = v as u16,
            _ => panic!("scrittura fuori mappa {off:#x}"),
        }
    }
}

fn up() -> Pcnet<Machine<Dev>> {
    Pcnet::init(Machine::new(Dev::new(), DMA_LEN)).unwrap()
}

#[test]
fn avvio() {
    let mut n = up();
    assert_eq!(n.mac(), MAC);
    assert!(n.link());
    let d = &n.hw().dev;
    assert_eq!(d.resets, 1);
    assert!(d.started);
    assert_eq!((d.rn, d.tn), (16, 8));
    assert_eq!(d.rdra, BASE + 0x100);
    assert_eq!(d.csr[4] & 1 << 11, 1 << 11, "APAD_XMT");
    assert_eq!(d.csr[0] & 1 << 8, 0, "IDON azzerato");
}

#[test]
fn zona_dma_insufficiente() {
    assert_eq!(Pcnet::init(Machine::new(Dev::new(), DMA_LEN - 16)).err(), Some(Error::Dma));
}

#[test]
fn trasmissione_e_ricezione_con_giro_degli_anelli() {
    let mut n = up();
    let mut out = [0u8; 1514];
    for i in 0..100usize {
        let f = frame(42 + (i * 53) % 1473, i as u8);
        assert!(n.send(&f));
        assert_eq!(n.hw().dev.sent.last().unwrap(), &f);
        let m = n.hw();
        assert!(m.dev.inject(&mut m.mem, &f));
        assert_eq!(n.recv(&mut out), Some(f.len()), "frame {i}");
        assert_eq!(&out[..f.len()], &f[..]);
        assert_eq!(n.recv(&mut out), None);
    }
    assert_eq!(n.hw().dev.sent.len(), 100);
}

#[test]
fn anello_pieno_poi_svuotato() {
    let mut n = up();
    let mut out = [0u8; 1514];
    let m = n.hw();
    for i in 0..16u8 {
        assert!(m.dev.inject(&mut m.mem, &frame(100, i)));
    }
    // Tutti i 16 descrittori sono della scheda... cioè nostri: il 17° non entra.
    assert!(!m.dev.inject(&mut m.mem, &frame(100, 16)));
    for i in 0..16u8 {
        assert_eq!(n.recv(&mut out), Some(100));
        assert_eq!(&out[..100], &frame(100, i)[..]);
    }
    let m = n.hw();
    assert!(m.dev.inject(&mut m.mem, &frame(100, 17)));
}

#[test]
fn errore_scartato() {
    let mut n = up();
    let mut out = [0u8; 1514];
    let m = n.hw();
    m.dev.inject(&mut m.mem, &frame(100, 1));
    let d = BASE + 0x100;
    let st = m.mem.r32(d + 4);
    m.mem.w32(d + 4, st | 1 << 30);
    m.dev.inject(&mut m.mem, &frame(120, 2));
    assert_eq!(n.recv(&mut out), Some(120));
}

#[test]
fn dentro_la_corazza_nessun_guasto() {
    let mut n = Pcnet::init(Cage::new(Machine::new(Dev::new(), DMA_LEN), POLICY)).unwrap();
    let mut out = [0u8; 1514];
    for i in 0..40u8 {
        assert!(n.send(&frame(200, i)));
        let m = n.hw().inner();
        m.dev.inject(&mut m.mem, &frame(300, i));
        assert_eq!(n.recv(&mut out), Some(300));
    }
    assert!(n.link());
    assert_eq!(n.hw().faults(), 0);
}
