//! e1000e contro un modello del datasheet 82574/I219: tre gruppi di schede, MAC, descrittori
//! legacy, LANPHYPC solo senza firmware di gestione, corazza.
mod common;

use std::collections::HashMap;

use common::{frame, Machine, Mem, Model, BASE};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::e1000e::{variant, E1000e, Variant, DMA_LEN, POLICY};
use haiku_nicdrv::{catalog, Error, Hw, Nic, W};

const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x11, 0x22, 0x33];

#[derive(Default)]
struct Dev {
    r: HashMap<u32, u32>,
    sent: Vec<Vec<u8>>,
    /// RAH senza AV dopo il reset.
    no_ral: bool,
    /// Bit alzati in STATUS dal reset.
    status: u32,
    /// Accensioni del collegamento MAC-PHY viste.
    lanphypc: u32,
}

impl Dev {
    fn g(&self, off: u32) -> u32 {
        self.r.get(&off).copied().unwrap_or(0)
    }
    fn inject(&mut self, mem: &mut Mem, data: &[u8], err: u8) {
        let (h, t, n) = (self.g(0x2810), self.g(0x2818), self.g(0x2808) / 16);
        assert_ne!(h, t, "anello pieno");
        let d = (self.g(0x2800) as u64 | (self.g(0x2804) as u64) << 32) + 16 * h as u64;
        let buf = mem.r64(d);
        mem.at(buf, data.len()).copy_from_slice(data);
        mem.w32(d + 8, data.len() as u32 | 0xBEEF << 16);
        mem.w32(d + 12, 3 | (err as u32) << 8);
        self.r.insert(0x2810, (h + 1) % n);
    }
}

impl Model for Dev {
    fn read(&mut self, _: &mut Mem, w: W, off: u32) -> u32 {
        assert_eq!(w, W::B32);
        self.g(off)
    }
    fn write(&mut self, mem: &mut Mem, w: W, off: u32, v: u32) {
        assert_eq!(w, W::B32);
        match off {
            0x0000 if v & 1 << 26 != 0 => {
                let fwsm = self.g(0x5B54);
                self.r.clear();
                self.r.insert(0x5B54, fwsm);
                self.r.insert(0x0008, self.status);
                if !self.no_ral {
                    self.r.insert(0x5400, u32::from_le_bytes([MAC[0], MAC[1], MAC[2], MAC[3]]));
                    self.r.insert(0x5404, u32::from_le_bytes([MAC[4], MAC[5], 0, 0]) | 1 << 31);
                }
            }
            0x0000 => {
                if v & 1 << 16 != 0 {
                    assert_eq!(v & 1 << 17, 0, "si spegne");
                    self.lanphypc += 1;
                    self.r.insert(0x0018, 1 << 2);
                }
                self.r.insert(off, v);
            }
            0x0014 => {
                let i = 2 * ((v >> 2) as usize & 0x3FFF);
                self.r.insert(off, (u16::from_le_bytes([MAC[i], MAC[i + 1]]) as u32) << 16 | 2);
            }
            0x0020 => {
                self.r.insert(off, v | 1 << 28);
            }
            0x3818 => {
                self.r.insert(off, v);
                let n = self.g(0x3808) / 16;
                let mut h = self.g(0x3810);
                while h != v {
                    assert_ne!(self.g(0x0400) & 2, 0, "trasmissione accesa");
                    let d = (self.g(0x3800) as u64 | (self.g(0x3804) as u64) << 32) + 16 * h as u64;
                    let cmd = mem.r32(d + 8);
                    assert_eq!(cmd >> 24, 0x0B, "EOP, IFCS, RS");
                    let buf = mem.r64(d);
                    self.sent.push(mem.at(buf, (cmd & 0xFFFF) as usize).to_vec());
                    mem.w32(d + 12, 1);
                    h = (h + 1) % n;
                }
                self.r.insert(0x3810, h);
            }
            _ => {
                self.r.insert(off, v);
            }
        }
    }
}

fn dev() -> Dev {
    Dev { status: 1 << 1, ..Dev::default() }
}

#[test]
fn gruppi_delle_schede() {
    assert_eq!(variant(0x10D3), Variant::Classic);
    assert_eq!(variant(0x1502), Variant::Ich); // 82579LM
    assert_eq!(variant(0x1525), Variant::Ich); // ICH10
    assert_eq!(variant(0x153A), Variant::Lpt); // I217
    assert_eq!(variant(0x15BB), Variant::Lpt); // I219-LM7
    assert_eq!(catalog::pci(0x8086, 0x15BB).unwrap().ours, Some("e1000e"));
}

#[test]
fn mac_dai_registri_e_dalla_eeprom() {
    for no_ral in [false, true] {
        let mut n = E1000e::init(Machine::new(Dev { no_ral, ..dev() }, DMA_LEN), Variant::Classic).unwrap();
        assert_eq!(n.mac(), MAC);
        assert!(n.link());
        let d = &n.hw().dev;
        assert_eq!(d.g(0x2800) as u64, BASE);
        assert_eq!(d.g(0x5404) >> 31, 1);
        assert_eq!(d.lanphypc, 0);
    }
    // Nei chipset non c'è EEPROM: senza MAC nei registri non si parte.
    let e = E1000e::init(Machine::new(Dev { no_ral: true, ..dev() }, DMA_LEN), Variant::Ich).err();
    assert_eq!(e, Some(Error::Mac));
}

#[test]
fn chipset_con_e_senza_lan_init_done() {
    for v in [Variant::Ich, Variant::Lpt] {
        for bit in [0, 1 << 9] {
            let mut n = E1000e::init(Machine::new(Dev { status: 1 << 1 | bit, ..dev() }, DMA_LEN), v).unwrap();
            assert_eq!(n.hw().dev.g(0x0008), 1 << 1, "LAN_INIT_DONE azzerato");
            assert_eq!(n.hw().dev.g(0x0020), 0, "PHY non toccata");
        }
    }
}

#[test]
fn lanphypc_solo_senza_firmware_di_gestione() {
    for (fwsm, volte) in [(0, 1), (1 << 15, 0)] {
        let mut d = dev();
        d.r.insert(0x5B54, fwsm);
        let mut n = E1000e::init(Machine::new(d, DMA_LEN), Variant::Lpt).unwrap();
        assert_eq!(n.hw().dev.lanphypc, volte);
        assert_eq!(n.hw().dev.g(0) & 3 << 16, 0, "comando restituito alla scheda");
    }
}

#[test]
fn giri_nella_corazza_senza_guasti() {
    for v in [Variant::Classic, Variant::Ich, Variant::Lpt] {
        let mut n = E1000e::init(Cage::new(Machine::new(dev(), DMA_LEN), POLICY), v).unwrap();
        let mut out = [0u8; 1514];
        for i in 0..200usize {
            let f = frame(60 + (i * 41) % 1455, i as u8);
            assert!(n.send(&f));
            let m = n.hw().inner();
            assert_eq!(m.dev.sent.last().unwrap(), &f);
            // Ogni tanto un frame con errore: si scarta e si passa al prossimo.
            if i % 7 == 0 {
                m.dev.inject(&mut m.mem, &f, 1);
            }
            m.dev.inject(&mut m.mem, &f, 0);
            assert_eq!(n.recv(&mut out), Some(f.len()));
            assert_eq!(&out[..f.len()], &f[..]);
            assert_eq!(n.recv(&mut out), None);
        }
        assert_eq!(n.hw().faults(), 0);
    }
}

#[test]
fn trasmissione_bloccata_se_la_scheda_non_finisce() {
    let mut n = E1000e::init(Machine::new(dev(), DMA_LEN), Variant::Classic).unwrap();
    for i in 0..8u8 {
        assert!(n.send(&frame(100, i)));
    }
    n.hw().mem.w32(BASE + 0x200 + 12, 0);
    assert!(!n.send(&frame(100, 9)));
}

#[test]
fn corazza_blocca_flash_phy_e_firmware() {
    for (off, v) in [
        (0x0010, 0x41),                        // EECD: EEPROM diretta
        (0x0000, 1 << 31),                     // reset della PHY
        (0x0020, 1 << 26 | 1 << 21 | 0x8000),  // reset della PHY via MDIC
        (0x5B54, 0),                           // registro del firmware ME
        (0x2800, 0x10),                        // anello fuori dalla zona
    ] {
        let mut c = Cage::new(Machine::new(dev(), DMA_LEN), POLICY);
        c.w32(off, v);
        assert!(c.stopped(), "{off:#x}");
    }
}
