//! r8169 contro un modello dei datasheet RTL8169/8111: revisioni (XID), sblocco della ricezione
//! da 8168g, descrittori con OWN/EOR, frame corti riempiti, corazza. QEMU non emula la scheda.
mod common;

use common::{frame, Machine, Mem, Model, Regs, BASE};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::r8169::{chip, DMA_LEN, EXCLUDED, MULTI, POLICY, POLICY_MULTI, R8169};
use haiku_nicdrv::{catalog, Error, Hw, Nic, W};

const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x11, 0x22, 0x33];
const OWN: u32 = 1 << 31;
const EOR: u32 = 1 << 30;

struct Dev {
    r: Regs,
    xid: u32,
    sent: Vec<Vec<u8>>,
    tx: u64,
    rx: u64,
    /// Riavvii dell'autonegoziazione: via PHYAR, via GPHY_OCP.
    phy: [u32; 2],
    stuck: bool,
    /// Registri interni dietro 0xB0.
    ocp: std::collections::HashMap<u32, u32>,
}

impl Dev {
    fn new(xid: u32) -> Self {
        let mut r = Regs(vec![0; 0x5000]);
        r.0[..6].copy_from_slice(&MAC);
        r.set(W::B32, 0x40, xid << 20);
        r.set(W::B8, 0x6C, 0x02);
        // Come le lascia il firmware: ricezione bloccata, scheda fuori banda, VLAN accesa.
        r.set(W::B32, 0xF0, 1 << 19 | 0x55);
        r.set(W::B8, 0xD3, 1 << 7 | 0x30);
        r.set(W::B16, 0xE0, 1 << 13 | 1 << 6 | 1 << 5);
        r.set(W::B8, 0xD8, 0x07);
        // FIFO in mano al firmware, formato nuovo dei descrittori, UPS acceso.
        let ocp = [(0xE8DE, 0x4001), (0xEB58, 0x0003), (0xD40A, 0x0011)].into();
        Dev { r, xid, sent: vec![], tx: 0, rx: 0, phy: [0; 2], stuck: false, ocp }
    }
    fn g(&self, w: W, off: u32) -> u32 {
        self.r.get(w, off)
    }
    /// Un frame dalla rete. Falso se la scheda non può riceverlo.
    fn inject(&mut self, mem: &mut Mem, data: &[u8], res: bool) -> bool {
        let g = matches!(self.xid, 0x4C0 | 0x541 | 0x600..);
        if self.g(W::B8, 0x37) & 8 == 0 || g && (self.g(W::B32, 0xF0) & 1 << 19 != 0 || self.g(W::B8, 0xD3) & 0x80 != 0) {
            return false;
        }
        let d = self.g(W::B32, 0xE4) as u64 | (self.g(W::B32, 0xE8) as u64) << 32;
        let d = d + 16 * self.rx;
        let o = mem.r32(d);
        if o & OWN == 0 {
            return false;
        }
        assert!((o & 0x3FFF) as usize >= data.len() + 4);
        let buf = mem.r64(d + 8);
        mem.at(buf, data.len()).copy_from_slice(data);
        mem.w32(d, o & EOR | 3 << 28 | (res as u32) << 21 | (data.len() + 4) as u32);
        self.rx = if o & EOR != 0 { 0 } else { self.rx + 1 };
        true
    }
}

impl Model for Dev {
    fn read(&mut self, _: &mut Mem, w: W, off: u32) -> u32 {
        self.r.get(w, off)
    }
    fn write(&mut self, mem: &mut Mem, w: W, off: u32, v: u32) {
        match off {
            0x37 if v & 0x10 != 0 => self.r.set(w, off, 0),
            0x38 if self.xid >= 0x600 => assert_eq!((w, v), (W::B32, 0), "maschera degli interrupt"),
            0xB0 => {
                let reg = v >> 15 & 0xFFFE;
                if v & OWN != 0 {
                    self.ocp.insert(reg, v & 0xFFFF);
                }
                self.r.set(w, off, self.ocp.get(&reg).copied().unwrap_or(0));
            }
            0x38 | 0x90 => {
                assert_eq!((off, w, v), if self.xid >= 0x600 { (0x90, W::B16, 1) } else { (0x38, W::B8, 0x40) });
                let base = self.g(W::B32, 0x20) as u64 | (self.g(W::B32, 0x24) as u64) << 32;
                while !self.stuck {
                    let d = base + 16 * self.tx;
                    let o = mem.r32(d);
                    if o & OWN == 0 {
                        break;
                    }
                    assert_eq!(o >> 28 & 3, 3, "FS e LS");
                    let buf = mem.r64(d + 8);
                    self.sent.push(mem.at(buf, (o & 0x3FFF) as usize).to_vec());
                    mem.w32(d, o & !OWN);
                    self.tx = if o & EOR != 0 { 0 } else { self.tx + 1 };
                }
            }
            0x40 => self.r.set(w, off, v | self.xid << 20),
            0x60 | 0xB8 => {
                let i = (off == 0xB8) as usize;
                assert_eq!(v, [0x8000_1200, 0xD200_1200][i]);
                self.phy[i] += 1;
                self.r.set(w, off, v & !OWN);
            }
            _ => self.r.set(w, off, v),
        }
    }
}

fn up(xid: u32) -> R8169<Cage<Machine<Dev>>> {
    let multi = xid >= 0x600;
    R8169::init(Cage::new(Machine::new(Dev::new(xid), DMA_LEN), if multi { POLICY_MULTI } else { POLICY }), multi).unwrap()
}

#[test]
fn revisioni() {
    // 8169s, 8168b, 8168c, 8168d, 8168e, 8168evl, 8168f, 8105e, 8168g, 8168h: RxConfig e TxConfig.
    for (xid, rx, tx, g) in [
        (0x008, 0xE70E, 0x700, false),
        (0x380, 0xE70E, 0x700, false),
        (0x3C0, 0xC70E, 0x700, false),
        (0x281, 0x870E, 0x700, false),
        (0x2C1, 0x870E, 0x700, false),
        (0x2C8, 0xC70E, 0x780, false),
        (0x480, 0xC70E, 0x780, false),
        (0x409, 0x870E, 0x700, false),
        (0x4C0, 0xCF0E, 0x780, true),
        (0x541, 0xCF0E, 0x780, true),
    ] {
        let mut n = up(xid);
        assert_eq!(n.mac(), MAC);
        assert!(n.link());
        let d = &n.hw().inner().dev;
        assert_eq!(d.g(W::B32, 0x44), rx, "{xid:#x}");
        assert_eq!(d.g(W::B32, 0x40) & 0xFFFF, tx, "{xid:#x}");
        assert_eq!(d.phy, if g { [0, 1] } else { [1, 0] });
        assert_eq!(d.g(W::B16, 0xE0), 1 << 13, "niente VLAN né checksum");
        assert_eq!(d.g(W::B8, 0x50), 0, "configurazione richiusa");
        if g {
            assert_eq!(d.g(W::B32, 0xF0), 0x55, "ricezione sbloccata, altri bit intatti");
            assert_eq!(d.g(W::B8, 0xD3), 0x30);
            assert_eq!(d.ocp[&0xE8DE], 0x8001, "FIFO al driver");
        }
    }
}

#[test]
fn rtl8125_e_8126() {
    for (xid, rx, d8) in [(0x609, 0x4000_070E, 7), (0x641, 0x4000_0F0E, 7), (0x688, 0x4000_0F0E, 7), (0x64A, 0x4000_0F0E, 5)] {
        let mut n = up(xid);
        assert_eq!((n.name(), n.mac()), ("r8125", MAC));
        let d = &n.hw().inner().dev;
        assert_eq!(d.g(W::B32, 0x44), rx, "{xid:#x}");
        assert_eq!(d.g(W::B32, 0x40) & 0xFFFF, 0x700);
        assert_eq!(d.phy, [0, 1]);
        assert_eq!(d.g(W::B32, 0xF0), 0x55, "ricezione sbloccata");
        assert_eq!(d.g(W::B8, 0xD8), d8);
        assert_eq!((d.ocp[&0xE8DE], d.ocp[&0xEB58], d.ocp[&0xD40A]), (1, 2, 1));
    }
}

#[test]
fn chip_sconosciuti_o_nella_corazza_sbagliata() {
    let avvio = |xid, multi| R8169::init(Machine::new(Dev::new(xid), DMA_LEN), multi).err();
    for xid in [0x6C9, 0x7C8] {
        assert_eq!(chip(xid << 20), None);
        assert_eq!(avvio(xid, true), Some(Error::Init));
    }
    // ID e chip in disaccordo: non si parte coi registri dell'altra famiglia.
    assert_eq!(avvio(0x609, false), Some(Error::Init));
    assert_eq!(avvio(0x541, true), Some(Error::Init));
    for &(v, d) in EXCLUDED.iter().chain(MULTI) {
        assert_eq!(catalog::pci(v, d).unwrap().linux, "ethernet/realtek/r8169");
    }
}

#[test]
fn molti_giri_nella_corazza() {
    for xid in [0x008, 0x281, 0x541, 0x609, 0x64A] {
        let mut n = up(xid);
        let mut out = [0u8; 1514];
        for i in 0..200usize {
            let f = frame(20 + (i * 41) % 1495, i as u8);
            assert!(n.send(&f));
            let m = n.hw().inner();
            let s = m.dev.sent.last().unwrap();
            assert_eq!(s.len(), f.len().max(60));
            assert_eq!(&s[..f.len()], &f[..]);
            assert!(s[f.len()..].iter().all(|&b| b == 0), "riempimento a zero");
            if i % 7 == 0 {
                assert!(m.dev.inject(&mut m.mem, &f, true));
            }
            assert!(m.dev.inject(&mut m.mem, &f, false), "frame {i}");
            assert_eq!(n.recv(&mut out), Some(f.len()));
            assert_eq!(&out[..f.len()], &f[..]);
            assert_eq!(n.recv(&mut out), None);
        }
        assert_eq!(n.hw().faults(), 0);
    }
}

#[test]
fn trasmissione_bloccata_se_la_scheda_non_finisce() {
    let mut n = up(0x541);
    n.hw().inner().dev.stuck = true;
    for i in 0..8u8 {
        assert!(n.send(&frame(100, i)));
    }
    assert!(!n.send(&frame(100, 9)));
}

#[test]
fn corazza_blocca_mac_phy_e_dma() {
    for (w, off, v) in [
        (W::B8, 0x00, 1),                    // MAC riscritto
        (W::B8, 0x52, 1),                    // Config1
        (W::B8, 0x50, 0x80),                 // 9346: programmazione della EEPROM
        (W::B32, 0x60, 0x8000_8000),         // reset della PHY
        (W::B32, 0x74, 0x8000_0000),         // ERI
        (W::B32, 0xE4, BASE as u32 - 0x100), // anello fuori dalla zona
        (W::B32, 0xF0, 1 << 19),             // ricezione bloccata di nuovo
    ] {
        let mut c = Cage::new(Machine::new(Dev::new(0x541), DMA_LEN), POLICY);
        c.write(w, off, v);
        assert!(c.stopped(), "{off:#x}");
    }
    // Registri interni: solo quelli dell'elenco, anche solo per leggerli.
    for (v, ferma) in [(0xE8DE << 15, false), (OWN | 0xE8DE << 15 | 1, false), (0xE098 << 15, true), (OWN | 0xC140 << 15 | 0xFFFF, true)] {
        let mut c = Cage::new(Machine::new(Dev::new(0x609), DMA_LEN), POLICY_MULTI);
        c.w32(0xB0, v);
        assert_eq!(c.stopped(), ferma, "{v:#x}");
    }
}
