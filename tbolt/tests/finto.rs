//! Controller finto e severo: legge i descrittori dalla memoria come il vero, rifiuta CRC, lunghezze,
//! anelli spenti e indirizzi sbagliati; i router rispondono solo a ciò che esiste, e il collegamento
//! PCIe vale solo coi quattro passi scritti giusti prima di accendere le porte.
use haiku_tbolt::*;
use std::collections::HashMap;

const PHYS: u64 = 0x1234_5000;
const CAP: u32 = 0x30;

struct Sw {
    regs: [u32; 5],
    up: u8,
    ports: Vec<u32>,
    pcie_on: HashMap<u8, bool>,
    hops: HashMap<u8, (u32, u32)>,
}

#[repr(align(8))]
struct Mem([u8; 4096]);

struct Fake {
    mem: Box<Mem>,
    reg: HashMap<usize, u32>,
    sw: HashMap<u64, Sw>,
    tx: usize,
    rx: usize,
    t: u64,
    /// Uno per ogni pacchetto rifiutato.
    bad: u32,
}

fn sw(up: u8, ports: &[u32]) -> Sw {
    let max = ports.len() as u32;
    Sw { regs: [0x1547 << 16 | 0x8086, 5 | max << 14, 0, 0, 0], up, ports: ports.to_vec(), pcie_on: HashMap::new(), hops: HashMap::new() }
}

impl Fake {
    fn new(dev: bool) -> Fake {
        let mut s = HashMap::new();
        // Il Mac: due corsie (1, 2), il NHI (5) e due porte PCIe verso il basso (3, 4).
        s.insert(0, sw(5, &[LANE, LANE, PCIE_DOWN, PCIE_DOWN, 2]));
        if dev {
            s.insert(1, sw(1, &[LANE, LANE, PCIE_UP]));
        }
        Fake { mem: Box::new(Mem([0; 4096])), reg: HashMap::new(), sw: s, tx: 0, rx: 0, t: 0, bad: 0 }
    }

    fn r(&self, a: usize) -> u32 {
        *self.reg.get(&a).unwrap_or(&0)
    }

    fn at(&self, ring: usize, i: usize) -> (usize, usize) {
        let base = self.r(ring) as u64 | (self.r(ring + 4) as u64) << 32;
        let d = (base - PHYS) as usize + 16 * i;
        let buf = u64::from_le_bytes(self.mem.0[d..d + 8].try_into().unwrap());
        (d, (buf - PHYS) as usize)
    }

    fn info(&self, d: usize) -> u32 {
        u32::from_le_bytes(self.mem.0[d + 8..d + 12].try_into().unwrap())
    }

    fn run(&mut self) {
        if self.r(TX_OPTIONS) == 0 {
            // Ad anelli spenti l'indice si può solo azzerare.
            assert_eq!(self.r(TX_RING + 8), 0);
            self.tx = 0;
            return;
        }
        assert_eq!(self.r(TX_OPTIONS), RING_ENABLE | RING_RAW);
        assert_eq!(self.r(RX_OPTIONS), RING_ENABLE);
        while self.tx != (self.r(TX_RING + 8) >> 16) as usize {
            let (d, b) = self.at(TX_RING, self.tx);
            let info = self.info(d);
            let (len, eof, sof) = ((info & 0xFFF) as usize, info >> 12 & 0xF, info >> 16 & 0xF);
            assert!(info >> 20 & POSTED != 0 && eof == sof);
            self.tx = (self.tx + 1) % SLOTS;
            let m = self.mem.0[b..b + len].to_vec();
            if len < 16 || len % 4 != 0 || crc32c(&m[..len - 4]).to_be_bytes() != m[len - 4..] {
                self.bad += 1;
                continue;
            }
            let w: Vec<u32> = m[..len - 4].chunks(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect();
            self.answer(eof as u8, &w);
        }
    }

    fn answer(&mut self, kind: u8, w: &[u32]) {
        let route = (w[0] as u64) << 32 | w[1] as u64;
        let (off, n, port, space) = ((w[2] & 0x1FFF) as u16, (w[2] >> 13 & 0x3F) as usize, (w[2] >> 19 & 0x3F) as u8, (w[2] >> 25 & 3) as u8);
        if !self.sw.contains_key(&route) {
            return; // niente collegato: silenzio
        }
        let ok = match kind {
            READ => w.len() == 3,
            WRITE => w.len() == 3 + n,
            _ => false,
        };
        let s = self.sw.get_mut(&route).unwrap();
        let known = match (space, port) {
            (SWITCH, 0) => off as usize + n <= 5,
            (PORT, p) => p >= 1 && (p as usize) <= s.ports.len(),
            (HOPS, p) => p >= 1 && (p as usize) <= s.ports.len() && off == 16 && n == 2,
            _ => false,
        };
        if !ok || !known {
            self.bad += 1;
            return self.reply(ERROR, &[w[0] | 1 << 31, w[1], 2]);
        }
        let mut out = vec![w[0] | 1 << 31, w[1], w[2]];
        // La risposta allo switch dice da che porta è entrata la richiesta.
        if space == SWITCH {
            out[2] |= (s.up as u32) << 19;
        }
        for i in 0..n {
            let a = off as usize + i;
            if kind == WRITE {
                let v = w[3 + i];
                match space {
                    SWITCH => s.regs[a] = v,
                    PORT if a == CAP as usize => {
                        s.pcie_on.insert(port, v >> 31 != 0);
                    }
                    HOPS if i == 0 => {
                        s.hops.insert(port, (v, w[4]));
                    }
                    _ => {}
                }
            } else {
                out.push(match space {
                    SWITCH => s.regs[a],
                    _ => match a {
                        1 => 0x20,
                        2 => s.ports[port as usize - 1],
                        0x20 => 2 << 8 | CAP, // un'altra capacità prima
                        a if a == CAP as usize => 4 << 8 | (s.pcie_on.get(&port).copied().unwrap_or(false) as u32) << 31,
                        _ => 0,
                    },
                });
            }
        }
        self.reply(kind, &out);
    }

    fn reply(&mut self, kind: u8, w: &[u32]) {
        assert!(self.rx != self.r(RX_RING + 8) as usize, "anello di ricezione pieno");
        let (d, b) = self.at(RX_RING, self.rx);
        assert!(self.info(d) >> 20 & POSTED != 0);
        let mut m: Vec<u8> = w.iter().flat_map(|w| w.to_be_bytes()).collect();
        m.extend(crc32c(&m).to_be_bytes());
        self.mem.0[b..b + m.len()].copy_from_slice(&m);
        let info = m.len() as u32 | (kind as u32) << 12 | DONE << 20;
        self.mem.0[d + 8..d + 12].copy_from_slice(&info.to_le_bytes());
        self.rx = (self.rx + 1) % SLOTS;
    }
}

impl Bus for Fake {
    fn r32(&mut self, reg: usize) -> u32 {
        self.r(reg)
    }
    fn w32(&mut self, reg: usize, v: u32) {
        self.reg.insert(reg, v);
        if reg == TX_RING + 8 {
            self.run();
        }
    }
    fn mem(&mut self) -> &mut [u8] {
        &mut self.mem.0
    }
    fn phys(&self) -> u64 {
        PHYS
    }
    fn now_us(&mut self) -> u64 {
        self.t += 500;
        self.t
    }
}

#[test]
fn crc_castagnoli() {
    assert_eq!(crc32c(b"123456789"), 0xE306_9283);
}

#[test]
fn trova_il_dispositivo_e_apre_il_pcie() {
    let mut n = Nhi::new(Fake::new(true));
    let mut got = Vec::new();
    n.scan(|r, new| got.push((r.route, r.pcie, new))).unwrap();
    assert_eq!(got, [(1, 3, true)]);
    let f = &n.bus;
    assert_eq!(f.bad, 0);
    let (host, dev) = (&f.sw[&0], &f.sw[&1]);
    assert_eq!(dev.regs[2], 1);
    assert_eq!(dev.regs[3], 1 << 31);
    assert_eq!((dev.regs[1] >> 20 & 7, dev.regs[1] >> 8 & 0x3F), (1, 1));
    assert!(host.pcie_on[&3] && dev.pcie_on[&3]);
    // Giù: porta PCIe 3 → corsia 1, poi corsia del dispositivo → sua porta 3. Su: il contrario.
    let out = |s: &Sw, p| (s.hops[&p].0 & 0x7FF, s.hops[&p].0 >> 11 & 0x3F, s.hops[&p].0 >> 31);
    assert_eq!(out(host, 3), (8, 1, 1));
    assert_eq!(out(dev, 1), (8, 3, 1));
    assert_eq!(out(dev, 3), (8, 1, 1));
    assert_eq!(out(host, 1), (8, 3, 1));
    // Seconda passata: il collegamento c'è già, non si riscrive.
    let mut again = Vec::new();
    n.scan(|_, new| again.push(new)).unwrap();
    assert_eq!(again, [false]);
}

#[test]
fn niente_collegato() {
    let mut n = Nhi::new(Fake::new(false));
    let mut count = 0;
    n.scan(|_, _| count += 1).unwrap();
    assert_eq!((count, n.bus.bad), (0, 0));
}
