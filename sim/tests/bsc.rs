//! Controller I2C del Raspberry Pi (BSC) contro un modello dei suoi registri, con un ICM-20948
//! finto sul bus: lo stesso driver dei sensori passa dal controller vero.

use haiku_alloc_sim::bsc::{Bsc, Mmio};
use haiku_alloc_sim::i2c::{I2c, I2cError};
use haiku_alloc_sim::imu::{Icm20948, ADDR};
use std::collections::{HashMap, VecDeque};

/// BSC finto: al bit ST esegue il trasferimento verso i chip (mappe di registri) e alza DONE.
#[derive(Default)]
struct Modello {
    c: u32,
    s: u32,
    dlen: u32,
    a: u32,
    div: u32,
    tx: Vec<u8>,
    rx: VecDeque<u8>,
    chip: HashMap<u8, HashMap<u8, u8>>,
    puntatore: HashMap<u8, u8>,
}

impl Modello {
    fn esegui(&mut self) {
        let addr = self.a as u8;
        let Some(regs) = self.chip.get_mut(&addr) else {
            self.s |= 1 << 8 | 1 << 1; // ERR (NACK) e DONE
            return;
        };
        if self.c & 1 != 0 {
            let p = self.puntatore.entry(addr).or_insert(0);
            for _ in 0..self.dlen {
                self.rx.push_back(*regs.get(p).unwrap_or(&0));
                *p = p.wrapping_add(1);
            }
        } else {
            let d = std::mem::take(&mut self.tx);
            if let Some((&r, val)) = d.split_first() {
                self.puntatore.insert(addr, r);
                for (i, v) in val.iter().enumerate() {
                    regs.insert(r + i as u8, *v);
                }
            }
        }
        self.s |= 1 << 1;
    }
}

impl Mmio for Modello {
    fn rd(&mut self, off: usize) -> u32 {
        match off {
            0x04 => self.s | if self.rx.is_empty() { 0 } else { 1 << 5 } | 1 << 4,
            0x10 => self.rx.pop_front().unwrap_or(0) as u32,
            _ => 0,
        }
    }
    fn wr(&mut self, off: usize, v: u32) {
        match off {
            0x00 => {
                self.c = v;
                if v & 1 << 4 != 0 {
                    self.rx.clear();
                    self.tx.clear();
                }
                if v & 1 << 7 != 0 && v & 1 == 1 {
                    self.esegui();
                }
            }
            0x04 => self.s &= !(v & (1 << 9 | 1 << 8 | 1 << 1)),
            0x08 => self.dlen = v,
            0x0C => self.a = v,
            0x10 => {
                self.tx.push(v as u8);
                if self.tx.len() as u32 == self.dlen && self.c & 1 << 7 != 0 {
                    self.esegui();
                }
            }
            0x14 => self.div = v,
            _ => {}
        }
    }
}

#[test]
fn bsc_parla_con_l_imu() {
    let mut m = Modello::default();
    let mut regs = HashMap::from([(0x00, 0xEA), (0x2F, 0x40), (0x30, 0x00)]);
    regs.insert(0x06, 0x41);
    m.chip.insert(ADDR, regs);
    let mut bus = Bsc::new(m, 250_000_000);
    assert_eq!(bus.m.div, 2500, "100 kHz da 250 MHz");
    let mut imu = Icm20948::init(&mut bus, ADDR).unwrap();
    assert_eq!(bus.m.chip[&ADDR][&0x06], 0x01);
    assert_eq!(imu.leggi(&mut bus).unwrap().acc_mg, [0, 1000, 0]);
}

#[test]
fn bsc_segnala_nack() {
    let mut bus = Bsc::new(Modello::default(), 250_000_000);
    assert_eq!(bus.write(0x11, &[1, 2]), Err(I2cError::Nack));
    let mut r = [0u8; 2];
    assert_eq!(bus.read(0x11, &mut r), Err(I2cError::Nack));
    assert_eq!(bus.write(0x80, &[1]), Err(I2cError::Bus));
}
