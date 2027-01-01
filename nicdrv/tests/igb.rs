//! igb contro un modello del datasheet 82576: reset, MAC da RAL/RAH o EEPROM, code abilitate,
//! descrittori avanzati in ricezione (riscrittura) e trasmissione (DD), corazza.
mod common;

use std::collections::HashMap;

use common::{frame, Machine, Mem, Model, BASE};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::igb::{Igb, DMA_LEN, IDS_IGC, POLICY, POLICY_IGC};
use haiku_nicdrv::{catalog, Error, Hw, Nic, W};

const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x11, 0x22, 0x33];

struct Dev {
    r: HashMap<u32, u32>,
    sent: Vec<Vec<u8>>,
    /// MAC solo nella EEPROM (RAH senza AV), come su alcune schede dopo il reset.
    eeprom_only: bool,
}

impl Dev {
    fn new(eeprom_only: bool) -> Self {
        let mut d = Dev { r: HashMap::new(), sent: vec![], eeprom_only };
        d.reset();
        d
    }
    fn reset(&mut self) {
        self.r.clear();
        self.r.insert(0x0008, 1 << 1);
        if !self.eeprom_only {
            self.r.insert(0x5400, u32::from_le_bytes([MAC[0], MAC[1], MAC[2], MAC[3]]));
            self.r.insert(0x5404, u32::from_le_bytes([MAC[4], MAC[5], 0, 0]) | 1 << 31);
        }
    }
    fn g(&self, off: u32) -> u32 {
        self.r.get(&off).copied().unwrap_or(0)
    }
    fn inject(&mut self, mem: &mut Mem, data: &[u8]) -> bool {
        let (h, t, n) = (self.g(0xC010), self.g(0xC018), self.g(0xC008) / 16);
        if h == t || self.g(0x100) & 2 == 0 {
            return false;
        }
        let d = (self.g(0xC000) as u64 | (self.g(0xC004) as u64) << 32) + 16 * h as u64;
        let buf = mem.r64(d);
        mem.at(buf, data.len()).copy_from_slice(data);
        // Riscrittura avanzata: stato (DD, EOP) a +8, lunghezza a +12.
        mem.at(d, 8).fill(0xAA);
        mem.w32(d + 8, 1 | 1 << 1);
        mem.w32(d + 12, data.len() as u32);
        self.r.insert(0xC010, (h + 1) % n);
        true
    }
}

impl Model for Dev {
    fn read(&mut self, _: &mut Mem, _: W, off: u32) -> u32 {
        self.g(off)
    }
    fn write(&mut self, mem: &mut Mem, w: W, off: u32, v: u32) {
        assert_eq!(w, W::B32);
        match off {
            0x0000 if v & 1 << 26 != 0 => self.reset(),
            0x0020 => {
                assert_eq!(v, 0x0420_1200, "BMCR: autonegoziazione riavviata");
                self.r.insert(off, v | 1 << 28);
            }
            0x0014 => {
                let word = (v >> 2) & 0x3FFF;
                let data = u16::from_le_bytes([MAC[2 * word as usize], MAC[2 * word as usize + 1]]) as u32;
                self.r.insert(off, data << 16 | 2);
            }
            0xE018 => {
                self.r.insert(off, v);
                if v == self.g(0xE010) {
                    return;
                }
                assert_ne!(self.g(0xE028) & 1 << 25, 0, "coda TX abilitata");
                let n = self.g(0xE008) / 16;
                let base = self.g(0xE000) as u64 | (self.g(0xE004) as u64) << 32;
                let mut h = self.g(0xE010);
                while h != v {
                    let d = base + 16 * h as u64;
                    let cmd = mem.r32(d + 8);
                    assert_eq!(cmd >> 20 & 0xF, 3, "descrittore di dati avanzato");
                    assert_ne!(cmd & 1 << 29, 0, "DEXT");
                    let len = (cmd & 0xFFFF) as usize;
                    assert_eq!(mem.r32(d + 12) >> 14, len as u32, "PAYLEN");
                    let buf = mem.r64(d);
                    self.sent.push(mem.at(buf, len).to_vec());
                    mem.w32(d + 12, 1);
                    h = (h + 1) % n;
                }
                self.r.insert(0xE010, h);
            }
            _ => {
                self.r.insert(off, v);
            }
        }
    }
}

fn up(eeprom_only: bool) -> Igb<Machine<Dev>> {
    Igb::init(Machine::new(Dev::new(eeprom_only), DMA_LEN)).unwrap()
}

#[test]
fn avvio_mac_dai_registri_e_dalla_eeprom() {
    for e in [false, true] {
        let mut n = up(e);
        assert_eq!(n.mac(), MAC);
        assert!(n.link());
        let d = &n.hw().dev;
        assert_eq!(d.g(0xC000) as u64, BASE);
        assert_eq!(d.g(0x5404) >> 31, 1);
        assert_ne!(d.g(0x0018) & 1 << 28, 0, "DRV_LOAD");
        assert_ne!(d.g(0x0000) & 1 << 6, 0, "SLU");
        assert_eq!(d.g(0xC018), 31);
        assert_ne!(d.g(0x0020) & 1 << 28, 0, "MDIC");
    }
}

#[test]
fn trasmissione_e_ricezione_molti_giri() {
    let mut n = up(false);
    let mut out = [0u8; 1514];
    for i in 0..200usize {
        let f = frame(60 + (i * 41) % 1455, i as u8);
        assert!(n.send(&f));
        assert_eq!(n.hw().dev.sent.last().unwrap(), &f);
        let m = n.hw();
        assert!(m.dev.inject(&mut m.mem, &f), "frame {i}");
        assert_eq!(n.recv(&mut out), Some(f.len()));
        assert_eq!(&out[..f.len()], &f[..]);
        assert_eq!(n.recv(&mut out), None);
    }
}

#[test]
fn trasmissione_bloccata_se_la_scheda_non_finisce() {
    let mut n = up(false);
    for i in 0..8u8 {
        assert!(n.send(&frame(100, i)));
    }
    // La scheda «si ferma»: nessun DD sul prossimo descrittore da riusare.
    let m = n.hw();
    m.mem.w32(BASE + 0x200 + 12, 0);
    assert!(!n.send(&frame(100, 9)));
}

#[test]
fn dentro_la_corazza_nessun_guasto() {
    let mut n = Igb::init(Cage::new(Machine::new(Dev::new(true), DMA_LEN), POLICY)).unwrap();
    let mut out = [0u8; 1514];
    for i in 0..40u8 {
        assert!(n.send(&frame(150, i)));
        let m = n.hw().inner();
        m.dev.inject(&mut m.mem, &frame(250, i));
        assert_eq!(n.recv(&mut out), Some(250));
    }
    assert_eq!(n.hw().faults(), 0);
}

#[test]
fn corazza_blocca_flash_phy_e_code_estranee() {
    let mut c = Cage::new(Machine::new(Dev::new(false), DMA_LEN), POLICY);
    c.w32(0x0010, 0x0000_0041); // EECD: accesso diretto alla EEPROM
    assert!(c.stopped());
    let mut c = Cage::new(Machine::new(Dev::new(false), DMA_LEN), POLICY);
    c.w32(0x0000, 1 << 31); // reset della PHY
    assert!(c.stopped());
    let mut c = Cage::new(Machine::new(Dev::new(false), DMA_LEN), POLICY);
    c.w32(0x0020, 1 << 26 | 1 << 21 | 0x8000); // reset della PHY via MDIC
    assert!(c.stopped());
    let mut c = Cage::new(Machine::new(Dev::new(false), DMA_LEN), POLICY);
    c.w32(0xC004, 0x1234); // anello sopra la zona (metà alta diversa)
    assert!(c.stopped());
    assert_eq!(c.inner().dev.g(0xC004), 0);
}

#[test]
fn igc_avvio_e_giri_nella_corazza() {
    let mut d = Dev::new(false);
    d.r.insert(0x0010, 1 << 9);
    let mut n = Igb::init_igc(Cage::new(Machine::new(d, DMA_LEN), POLICY_IGC)).unwrap();
    assert_eq!((n.name(), n.mac()), ("igc", MAC));
    assert_eq!(n.hw().inner().dev.g(0x0020), 0, "PHY non toccata");
    assert_eq!(n.hw().inner().dev.g(0x0000) & (1 << 2 | 1 << 6), 1 << 6, "bus master libero, SLU");
    let mut out = [0u8; 1514];
    for i in 0..100u8 {
        let f = frame(60 + i as usize * 14, i);
        assert!(n.send(&f));
        let m = n.hw().inner();
        assert_eq!(m.dev.sent.last().unwrap(), &f);
        assert!(m.dev.inject(&mut m.mem, &f));
        assert_eq!(n.recv(&mut out), Some(f.len()));
        assert_eq!(&out[..f.len()], &f[..]);
    }
    assert_eq!(n.hw().faults(), 0);
}

#[test]
fn igc_senza_mac_non_parte_e_corazza() {
    assert_eq!(Igb::init_igc(Machine::new(Dev::new(true), DMA_LEN)).err(), Some(Error::Mac));
    for &(v, d) in IDS_IGC {
        assert_eq!(catalog::pci(v, d).unwrap().ours, Some("igc"));
    }
    // EEPROM, PHY, MAC, reset della PHY.
    for (off, v) in [(0x0010, 1), (0x0020, 0x0420_1200), (0x5400, 1), (0x0000, 1 << 31)] {
        let mut c = Cage::new(Machine::new(Dev::new(false), DMA_LEN), POLICY_IGC);
        c.w32(off, v);
        assert!(c.stopped(), "{off:#x}");
    }
}

#[test]
fn frame_rotti_senza_fine_non_tengono_il_core() {
    // La scheda rimette «fatto» con un errore appena il driver ridà il posto.
    struct Bad(Dev);
    impl Model for Bad {
        fn read(&mut self, m: &mut Mem, w: W, off: u32) -> u32 {
            self.0.read(m, w, off)
        }
        fn write(&mut self, m: &mut Mem, w: W, off: u32, v: u32) {
            self.0.write(m, w, off, v);
            if off == 0xC018 {
                for i in 0..32 {
                    m.w32(BASE + 16 * i + 8, 1 | 1 << 31);
                }
            }
        }
    }
    let mut n = Igb::init(Machine::new(Bad(Dev::new(false)), DMA_LEN)).unwrap();
    assert_eq!(n.recv(&mut [0u8; 1514]), None);
}
