//! Un controller e una scheda finti, coi registri della specifica.
use std::cell::RefCell;

use haiku_sdhci::{Card, Error, Host, Hw, Media, MAX_REQ};

#[derive(Default)]
struct Sim {
    r: Vec<u8>,
    now: u64,
    table: [[u32; 2]; 32],
    /// Memoria fisica finta.
    ram: Vec<u8>,
    disk: Vec<u8>,
    emmc: bool,
    v1: bool,
    /// Porta dei dati: byte pronti (lettura) o da ricevere (scrittura).
    port: Vec<u8>,
    at: usize,
    write_to: Option<usize>,
    app: bool,
    powering: u32,
    wires: u8,
    hs: bool,
    ext: Vec<u8>,
    log: Vec<(u8, u32)>,
    /// Comandi coi dati che non finiscono mai.
    mute: u32,
    /// Errore CRC al prossimo trasferimento.
    crc: bool,
    max_hz: u32,
}

struct Fake(RefCell<Sim>);

const CAPS: usize = 0x40;

impl Sim {
    fn new(emmc: bool, sectors: usize) -> Sim {
        let mut s = Sim { r: vec![0; 0x100], ram: vec![0; 3 << 20], disk: (0..sectors * 512).map(|i| (i / 512 * 7 + i) as u8).collect(), emmc, wires: 1, ..Default::default() };
        // 200 MHz, 8 fili, ADMA2, veloce, 3,3 V; v3.
        s.set(CAPS, 200 << 8 | 1 << 18 | 1 << 19 | 1 << 21 | 1 << 24 | (emmc as u32) << 30);
        s.set(0xFC, 2 << 16);
        s.set(0x24, 0b1011 << 16);
        s.ext = vec![0; 512];
        s.ext[196] = 3;
        s.ext[212..216].copy_from_slice(&(sectors as u32).to_le_bytes());
        s
    }
    fn get(&self, o: usize) -> u32 {
        u32::from_le_bytes(self.r[o..o + 4].try_into().unwrap())
    }
    fn set(&mut self, o: usize, v: u32) {
        self.r[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn int(&mut self, b: u32) {
        self.set(0x30, self.get(0x30) | b);
    }
    /// Registro da 128 bit: campi (primo bit, bit, valore), consegnato senza gli 8 bassi.
    fn r2(&mut self, f: &[(usize, usize, u128)]) {
        let v = f.iter().fold(0u128, |a, &(at, n, v)| a | (v & ((1 << n) - 1)) << at) >> 8;
        for i in 0..4 {
            self.set(0x10 + 4 * i, (v >> (32 * i)) as u32);
        }
    }
    fn hz(&self) -> u32 {
        let c = self.get(0x2C);
        let n = (c >> 8 & 0xFF) | (c >> 6 & 3) << 8;
        200_000_000 / (2 * n).max(1)
    }
    fn command(&mut self, w: u32) {
        let (i, arg, app) = ((w >> 24 & 63) as u8, self.get(8), std::mem::take(&mut self.app));
        assert!(self.get(0x2C) & 4 != 0, "orologio spento");
        assert!(self.get(0x28) >> 8 & 1 != 0, "scheda senza corrente");
        self.max_hz = self.max_hz.max(self.hz());
        self.log.push((i, arg));
        // Gli errori degli interrupt si vedono solo se accesi.
        assert_eq!(self.get(0x34) >> 16 & 0xFF, 0xFF);
        let silent = match (i, app) {
            (8, _) => !self.emmc && self.v1 || self.emmc && self.powering < 3,
            (55, _) => self.emmc,
            (1, _) => !self.emmc,
            _ => false,
        };
        if silent {
            return self.int(1 << 15 | 1 << 16);
        }
        let sd = !self.emmc;
        let bytes = self.disk.len();
        let big = !self.v1;
        let ready = 1 << 8 | 4 << 9;
        let mut data: Option<Vec<u8>> = None;
        let mut resp = ready;
        match (i, app) {
            (0, _) => (self.wires, self.hs, self.powering) = (1, false, 0),
            (8, _) if sd => resp = arg,
            (8, _) => data = Some(self.ext.clone()),
            (55, _) => self.app = true,
            (41, true) | (1, _) => {
                self.powering += 1;
                assert!(!sd || (arg >> 30 & 1 == 1) == big);
                resp = 0xFF_8000 | if self.powering >= 3 { 1 << 31 | (big as u32) << 30 } else { 0 };
            }
            (2, _) => {
                self.int(1);
                return if sd {
                    self.r2(&[(64, 40, 0x51_454d_5521), (24, 32, 0xDEAD_BEEF)])
                } else {
                    self.r2(&[(56, 48, 0x4d4d_4351_4531), (16, 32, 0x1234_5678)])
                };
            }
            // R6: l'indirizzo ha bit che in una R1 sarebbero errori.
            (3, _) if sd => resp = 0xB368 << 16 | 0x500,
            (9, _) => {
                self.int(1);
                let v2 = sd && big;
                return if v2 {
                    self.r2(&[(126, 2, 1), (48, 22, (bytes as u128 >> 19) - 1)])
                } else {
                    // 512 byte per blocco, moltiplicatore 512.
                    self.r2(&[(80, 4, 9), (47, 3, 7), (62, 12, if big { 0xFFF } else { (bytes as u128 >> 18) - 1 })])
                };
            }
            (6, true) => self.wires = [1, 0, 4][arg as usize],
            (6, _) if sd => {
                let mut s = vec![0u8; 64];
                s[13] = 2;
                s[16] = 1;
                self.hs |= arg >> 31 != 0;
                data = Some(s);
            }
            (6, _) => {
                assert_eq!(arg >> 24, 3);
                match arg >> 16 & 0xFF {
                    185 => self.hs = arg >> 8 & 0xFF == 1,
                    183 => self.wires = [1, 4, 8][(arg >> 8 & 0xFF) as usize],
                    _ => panic!(),
                }
            }
            (51, true) => data = Some(vec![2, 5, 0, 0, 0, 0, 0, 0]),
            (17 | 18 | 24 | 25, _) => {
                let (block, n) = (self.get(4) & 0xFFF, self.get(4) >> 16);
                assert_eq!(block, 512);
                let host = self.r[0x28];
                assert_eq!(match self.wires { 8 => 0x20, 4 => 2, _ => 0 }, host & 0x22, "fili diversi tra scheda e controller");
                assert_eq!(self.hs, host & 4 != 0);
                assert_eq!(n > 1, i == 18 || i == 25);
                assert_eq!(w >> 2 & 3, (n > 1) as u32, "CMD12 automatico");
                let from = if big { arg as usize * 512 } else { arg as usize };
                let len = n as usize * 512;
                self.set(0x10, ready);
                self.int(1);
                if self.mute > 0 {
                    self.mute -= 1;
                    return;
                }
                if std::mem::take(&mut self.crc) {
                    return self.int(1 << 15 | 1 << 21);
                }
                if w & 1 != 0 {
                    assert_eq!(self.r[0x28] >> 3 & 3, 2);
                    let mut o = from;
                    for e in self.table {
                        assert_eq!(e[0] & 0x3D, 0x21);
                        let (l, a) = ((e[0] >> 16) as usize, e[1] as usize);
                        assert!(l > 0);
                        if i < 24 { self.ram[a..a + l].copy_from_slice(&self.disk[o..o + l]) } else { self.disk[o..o + l].copy_from_slice(&self.ram[a..a + l]) }
                        o += l;
                        if e[0] & 2 != 0 {
                            break;
                        }
                    }
                    assert_eq!(o - from, len);
                    return self.int(2);
                }
                self.at = 0;
                if i < 24 {
                    self.port = self.disk[from..from + len].to_vec();
                    self.int(1 << 5);
                } else {
                    (self.port, self.write_to) = (vec![0; len], Some(from));
                    self.int(1 << 4);
                }
                return;
            }
            (3 | 7 | 13 | 16, _) => {}
            x => panic!("comando {x:?}"),
        }
        self.set(0x10, resp);
        self.int(1);
        if let Some(d) = data {
            assert_eq!(self.get(4) & 0xFFF, d.len() as u32);
            assert_eq!(w & 0x10, 0x10);
            (self.port, self.at) = (d, 0);
            self.int(1 << 5);
        } else if w >> 16 & 3 == 3 {
            self.int(2);
        }
    }
    fn moved(&mut self) {
        self.at += 4;
        if self.at == self.port.len() {
            if let Some(o) = self.write_to.take() {
                let d = std::mem::take(&mut self.port);
                self.disk[o..o + d.len()].copy_from_slice(&d);
            }
            self.int(2);
        } else if self.at % 512 == 0 {
            self.int(if self.write_to.is_some() { 1 << 4 } else { 1 << 5 });
        }
    }
}

impl Hw for Fake {
    fn r8(&self, o: usize) -> u8 {
        self.0.borrow().r[o]
    }
    fn r16(&self, o: usize) -> u16 {
        let s = self.0.borrow();
        u16::from_le_bytes([s.r[o], s.r[o + 1]])
    }
    fn r32(&self, o: usize) -> u32 {
        let mut s = self.0.borrow_mut();
        if o == 0x20 {
            let v = u32::from_le_bytes(s.port[s.at..s.at + 4].try_into().unwrap());
            s.moved();
            return v;
        }
        s.get(o)
    }
    fn w8(&mut self, o: usize, v: u8) {
        let s = self.0.get_mut();
        if o == 0x2F {
            if v & 1 != 0 {
                let keep = (s.get(CAPS), s.get(0xFC), s.get(0x24));
                s.r.fill(0);
                s.set(CAPS, keep.0);
                s.set(0xFC, keep.1);
                s.set(0x24, keep.2);
            }
            return;
        }
        s.r[o] = v;
    }
    fn w16(&mut self, o: usize, v: u16) {
        let s = self.0.get_mut();
        s.r[o..o + 2].copy_from_slice(&(if o == 0x2C && v & 1 != 0 { v | 2 } else { v }).to_le_bytes());
    }
    fn w32(&mut self, o: usize, v: u32) {
        let s = self.0.get_mut();
        match o {
            0x30 => s.set(0x30, s.get(0x30) & !v & !(((s.get(0x30) & !v) >> 16 == 0) as u32 * (1 << 15))),
            0x20 => {
                let a = s.at;
                s.port[a..a + 4].copy_from_slice(&v.to_le_bytes());
                s.moved();
            }
            _ => {
                s.set(o, v);
                if o == 0x0C {
                    s.command(v);
                }
            }
        }
    }
    fn now_us(&self) -> u64 {
        let mut s = self.0.borrow_mut();
        s.now += 50;
        s.now
    }
    fn table(&self) -> u32 {
        0x1000
    }
    fn entry(&mut self, n: usize, v: [u32; 2]) {
        self.0.get_mut().table[n] = v;
    }
}

fn open(s: Sim) -> Result<Card<Fake>, Error> {
    let mut h = Host::new(Fake(RefCell::new(s))).unwrap();
    assert!(h.present());
    Card::open(h).map_err(|e| e.1)
}

fn sim(c: &mut Card<Fake>) -> &mut Sim {
    c.host.hw.0.get_mut()
}

fn round_trip(c: &mut Card<Fake>) {
    for (lba, len) in [(0u64, 512u32), (3, 4096), (100, 100 << 10), (0, MAX_REQ)] {
        let l = len as usize;
        let mut b = vec![0u8; l];
        unsafe { c.transfer(lba, b.as_mut_ptr(), 0x4000, len, false) }.unwrap();
        let o = lba as usize * 512;
        let s = sim(c);
        let pio = s.ram[0x4000..0x4000 + l].iter().all(|&x| x == 0);
        assert!(if pio { b[..] == s.disk[o..o + l] } else { s.ram[0x4000..0x4000 + l] == s.disk[o..o + l] });
        let mut new: Vec<u8> = (0..l).map(|i| (i * 13 + 5) as u8).collect();
        s.ram[0x4000..0x4000 + l].copy_from_slice(&new);
        unsafe { c.transfer(lba, new.as_mut_ptr(), 0x4000, len, true) }.unwrap();
        assert!(sim(c).disk[o..o + l] == new[..]);
        sim(c).ram.fill(0);
        assert!(!c.in_flight());
    }
}

#[test]
fn sd_hc() {
    let mut c = open(Sim::new(false, 8 << 11)).unwrap();
    assert_eq!((c.media, c.sectors, c.wires, c.mhz), (Media::Sd, 8 << 11, 4, 50));
    assert_eq!((c.name.as_str(), c.serial.as_str()), ("QEMU!", "deadbeef"));
    round_trip(&mut c);
    assert_eq!(sim(&mut c).max_hz, 50_000_000);
}

#[test]
fn sd_vecchia_a_byte() {
    let mut s = Sim::new(false, 4 << 11);
    s.v1 = true;
    let mut c = open(s).unwrap();
    assert_eq!(c.sectors, 4 << 11);
    round_trip(&mut c);
}

#[test]
fn emmc_a_otto_fili() {
    let mut c = open(Sim::new(true, 8 << 11)).unwrap();
    assert_eq!((c.media, c.sectors, c.wires, c.mhz), (Media::Emmc, 8 << 11, 8, 52));
    assert_eq!((c.name.as_str(), c.serial.as_str()), ("MMCQE1", "12345678"));
    round_trip(&mut c);
    assert_eq!(sim(&mut c).max_hz, 50_000_000, "200 MHz diviso 4: il più vicino sotto 52");
}

#[test]
fn senza_adma_e_disallineato() {
    let mut s = Sim::new(false, 8 << 11);
    s.set(CAPS, s.get(CAPS) & !(1 << 19));
    round_trip(&mut open(s).unwrap());
    // Con l'ADMA2 un indirizzo dispari passa dalla porta.
    let mut c = open(Sim::new(false, 8 << 11)).unwrap();
    let mut b = [0u8; 1024];
    unsafe { c.transfer(5, b.as_mut_ptr(), 0x4001, 1024, false) }.unwrap();
    assert!(sim(&mut c).disk[2560..3584] == b);
}

#[test]
fn limiti_e_linguetta() {
    let mut c = open(Sim::new(false, 8 << 11)).unwrap();
    let mut b = [0u8; 1024];
    let mut go = |c: &mut Card<Fake>, lba, len, w| unsafe { c.transfer(lba, b.as_mut_ptr(), 0x4000, len, w) };
    assert_eq!(go(&mut c, (8 << 11) - 1, 1024, false), Err(Error::OutOfRange));
    assert_eq!(go(&mut c, u64::MAX, 512, false), Err(Error::OutOfRange));
    assert_eq!(go(&mut c, 0, 100, false), Err(Error::Misaligned));
    let s = sim(&mut c);
    s.set(0x24, s.get(0x24) & !(1 << 19));
    let before = s.log.len();
    assert_eq!(go(&mut c, 0, 512, true), Err(Error::Device(0x200)));
    assert_eq!(sim(&mut c).log.len(), before, "chiusa in scrittura: nessun comando");
    go(&mut c, 0, 512, false).unwrap();
}

#[test]
fn errori_e_ripresa() {
    let mut c = open(Sim::new(false, 8 << 11)).unwrap();
    let mut b = [0u8; 512];
    sim(&mut c).crc = true;
    assert_eq!(unsafe { c.transfer(0, b.as_mut_ptr(), 0x4000, 512, false) }, Err(Error::Device(1 << 5)));
    assert!(!c.in_flight());
    unsafe { c.transfer(0, b.as_mut_ptr(), 0x4000, 512, false) }.unwrap();
    // Muta: il trasferimento resta in volo finché non si azzera.
    sim(&mut c).mute = 1;
    assert_eq!(unsafe { c.transfer(0, b.as_mut_ptr(), 0x4000, 512, false) }, Err(Error::Timeout));
    assert!(c.in_flight());
    assert!(c.restart() && !c.in_flight());
    round_trip(&mut c);
    // Un'altra scheda nello stesso posto non prende il posto della prima.
    sim(&mut c).disk.truncate(4 << 20);
    assert!(!c.restart());
}
