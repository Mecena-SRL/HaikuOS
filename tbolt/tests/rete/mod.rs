//! Una rete di router USB4 finta e severa. Controlla ciò che un router vero pretende: strada data prima di
//! tutto, porte aperte a chiave tolta, percorsi scritti solo da spenti, porte PCIe e USB 3 accese solo con
//! i due percorsi interi. Ogni infrazione è un errore in `bad`.
use haiku_tbolt::usb4::*;
use haiku_tbolt::*;
use std::collections::{HashMap, HashSet};

const PHYS: u64 = 0x1234_5000;
/// Posizioni delle capacità nelle porte finte.
pub const LANE_AT: u16 = 0x20;
pub const USB4_AT: u16 = 0x30;
pub const ADP_AT: u16 = 0x20;

pub struct Sw {
    pub regs: Vec<u32>,
    pub up: u8,
    pub kinds: Vec<u32>,
    pub port: HashMap<(u8, u16), u32>,
    pub hops: HashMap<(u8, u16), u32>,
    pub usb4: bool,
}

impl Sw {
    pub fn new(vendor: u16, device: u16, version: u32, up: u8, kinds: &[u32]) -> Sw {
        let mut regs = vec![0; 0x40];
        regs[0] = (device as u32) << 16 | vendor as u32;
        regs[1] = 0x28 | (kinds.len() as u32) << 14;
        regs[4] = version << 24;
        regs[0x28] = 5 << 8 | 1 << 16 | 4 << 24; // avvisi, nei Thunderbolt 3
        regs[0x29] = 0x7C;
        let mut s = Sw { regs, up, kinds: kinds.to_vec(), port: HashMap::new(), hops: HashMap::new(), usb4: version >= 0x20 };
        for (i, &k) in kinds.iter().enumerate() {
            let p = i as u8 + 1;
            s.port.insert((p, 1), 0x20);
            s.port.insert((p, 2), k);
            s.port.insert((p, 4), 100 << 20 | if s.usb4 { 1 << 31 } else { 0 });
            s.port.insert((p, 5), 12 | 1 << 31);
            if k == LANE {
                s.port.insert((p, LANE_AT), 1 << 8 | USB4_AT as u32 * s.usb4 as u32 | 3 << 20);
                s.port.insert((p, LANE_AT + 1), 7 << 26 | 1 << 20 | 4 << 16);
                s.port.insert((p, USB4_AT), 6 << 8);
                s.hops.insert((p, 0), 2 << 17 | 1 << 31);
            } else {
                s.port.insert((p, ADP_AT), 4 << 8);
            }
        }
        s
    }
    pub fn p(&self, p: u8, a: u16) -> u32 {
        *self.port.get(&(p, a)).unwrap_or(&0)
    }
    fn kind(&self, p: u8) -> u32 {
        self.kinds[p as usize - 1]
    }
}

#[repr(align(4096))]
struct Mem([u8; 4096]);

pub struct Rete {
    /// La pagina del driver: qui, o nella RAM di una macchina QEMU (`examples/rete.rs`).
    mem: &'static mut Mem,
    phys: u64,
    /// I registri veri, quando il driver sta in un'altra macchina.
    live: Option<*mut u32>,
    pub reg: HashMap<usize, u32>,
    pub sw: HashMap<u64, Sw>,
    tx: usize,
    rx: usize,
    pub t: u64,
    pub bad: Vec<String>,
    /// Avvisi mandati e non ancora confermati.
    pub waiting: HashSet<(u64, u32)>,
    /// Il controller USB 3 non risponde alla richiesta di banda.
    pub mute_band: bool,
    pub writes: u32,
}

pub fn host() -> Sw {
    // Due prese (1-2 e 3-4), la porta del controller, due PCIe, due USB 3, uno schermo.
    Sw::new(0x1022, 0x1668, 0x20, 5, &[LANE, LANE, LANE, LANE, 2, PCIE_DOWN, PCIE_DOWN, USB3_DOWN, USB3_DOWN, DP_IN])
}

pub fn dock() -> Sw {
    let mut s = Sw::new(0x8086, 0x0B26, 0x20, 1, &[LANE, LANE, LANE, LANE, PCIE_UP, PCIE_DOWN, USB3_UP, USB3_DOWN, DP_OUT]);
    s.regs[6] = 1 << 18;
    s
}

/// Un dispositivo Thunderbolt 3 (Alpine Ridge): niente USB4, niente operazioni.
pub fn old() -> Sw {
    Sw::new(0x8086, 0x15D3, 0x03, 1, &[LANE, LANE, LANE, LANE, PCIE_UP, PCIE_DOWN])
}

impl Rete {
    pub fn new() -> Rete {
        Rete { mem: Box::leak(Box::new(Mem([0; 4096]))), phys: PHYS, live: None, reg: HashMap::new(), sw: HashMap::from([(0, host())]), tx: 0, rx: 0, t: 0, bad: vec![], waiting: HashSet::new(), mute_band: false, writes: 0 }
    }

    fn above(route: u64) -> (u64, u8) {
        let at = (64 - route.leading_zeros()).div_ceil(8) * 8 - 8;
        (route & !(0xFF << at), (route >> at) as u8)
    }

    /// Attacca `s` in fondo a `route`; il cavo si accende.
    pub fn plug(&mut self, route: u64, s: Sw) {
        let (top, p) = Self::above(route);
        let old = !s.usb4;
        let up = s.up;
        self.sw.insert(route, s);
        for (r, p) in [(top, p), (route, up)] {
            for p in [p, p + 1] {
                let v = self.sw[&r].p(p, LANE_AT + 1) & !(0xF << 26 | 0x3F << 20 | 3 << 4 | 1 << 15) | 2 << 26 | 1 << 20;
                let s = self.sw.get_mut(&r).unwrap();
                s.port.insert((p, LANE_AT + 1), v);
                s.port.insert((p, USB4_AT + 0x12), (old as u32) << 9);
            }
        }
        self.event(top, p, false);
    }

    pub fn unplug(&mut self, route: u64) {
        let d = (64 - route.leading_zeros()).div_ceil(8) * 8;
        self.sw.retain(|r, _| r & ((1u64 << d) - 1) != route);
        let (top, p) = Self::above(route);
        for p in [p, p + 1] {
            self.sw.get_mut(&top).unwrap().port.insert((p, LANE_AT + 1), 7 << 26 | 1 << 20 | 4 << 16);
        }
        self.event(top, p, true);
    }

    pub fn event(&mut self, route: u64, p: u8, gone: bool) {
        let w = p as u32 | (gone as u32) << 31;
        self.waiting.insert((route, w));
        self.say(PLUG, &[(route >> 32) as u32, route as u32, w]);
    }

    /// Il driver sta in un'altra macchina: registri e pagina sono memoria condivisa.
    #[allow(dead_code)]
    pub unsafe fn live(&mut self, regs: *mut u32, page: *mut u8, phys: u64) {
        (self.live, self.phys) = (Some(regs), phys);
        self.mem = &mut *(page as *mut Mem);
        (self.tx, self.rx) = (0, 0);
    }

    /// Un giro: ciò che il driver ha mandato. Falso ad anelli spenti.
    #[allow(dead_code)]
    pub fn turn(&mut self) -> bool {
        let on = self.r(TX_OPTIONS) != 0;
        if on {
            self.run();
        } else {
            (self.tx, self.rx) = (0, 0);
        }
        on
    }

    fn r(&self, a: usize) -> u32 {
        if let Some(p) = self.live {
            return unsafe { p.add(a / 4).read_volatile() };
        }
        *self.reg.get(&a).unwrap_or(&0)
    }

    fn at(&self, ring: usize, i: usize) -> (usize, usize) {
        let base = self.r(ring) as u64 | (self.r(ring + 4) as u64) << 32;
        let d = (base - self.phys) as usize + 16 * i;
        (d, (u64::from_le_bytes(self.mem.0[d..d + 8].try_into().unwrap()) - self.phys) as usize)
    }

    fn info(&self, d: usize) -> u32 {
        u32::from_le_bytes(self.mem.0[d + 8..d + 12].try_into().unwrap())
    }

    fn run(&mut self) {
        while self.tx != (self.r(TX_RING + 8) >> 16) as usize {
            let (d, b) = self.at(TX_RING, self.tx);
            let info = self.info(d);
            let (len, kind) = ((info & 0xFFF) as usize, (info >> 12 & 0xF) as u8);
            self.tx = (self.tx + 1) % SLOTS;
            let m = self.mem.0[b..b + len].to_vec();
            assert_eq!(crc32c(&m[..len - 4]).to_be_bytes(), m[len - 4..]);
            let w: Vec<u32> = m[..len - 4].chunks(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect();
            self.hear(kind, &w);
        }
    }

    pub fn say(&mut self, kind: u8, w: &[u32]) {
        assert!(self.rx != self.r(RX_RING + 8) as usize, "anello di ricezione pieno");
        let (d, b) = self.at(RX_RING, self.rx);
        assert!(self.info(d) >> 20 & POSTED != 0);
        let mut m: Vec<u8> = w.iter().flat_map(|w| w.to_be_bytes()).collect();
        m.extend(crc32c(&m).to_be_bytes());
        self.mem.0[b..b + m.len()].copy_from_slice(&m);
        self.mem.0[d + 8..d + 12].copy_from_slice(&(m.len() as u32 | (kind as u32) << 12 | DONE << 20).to_le_bytes());
        self.rx = (self.rx + 1) % SLOTS;
    }

    fn hear(&mut self, kind: u8, w: &[u32]) {
        let route = (w[0] as u64) << 32 | w[1] as u64;
        if kind == ERROR {
            // Conferma di un avviso: stessa porta, 2 attaccato, 3 staccato.
            let key = (route, w[2] >> 8 & 0x3F | (w[2] >> 30 & 1) << 31);
            if w[2] & 0xFF != 7 || w[2] >> 31 != 1 || !self.waiting.remove(&key) {
                self.bad.push(format!("conferma sbagliata {w:x?}"));
            }
            return;
        }
        if kind == NOTICE_ACK {
            return;
        }
        let (off, n, port, space) = ((w[2] & 0x1FFF) as u16, (w[2] >> 13 & 0x3F) as usize, (w[2] >> 19 & 0x3F) as u8, (w[2] >> 25 & 3) as u8);
        // Un router si raggiunge solo se chi sta sopra è già in elenco e ha tolto la chiave alla porta.
        if route != 0 && self.sw.contains_key(&route) {
            let (top, p) = Self::above(route);
            let s = &self.sw[&top];
            if s.regs[3] >> 31 == 0 || s.p(p, 4) >> 31 != 0 {
                self.bad.push(format!("{route:x} dietro una porta chiusa"));
                return;
            }
        }
        let Some(s) = self.sw.get(&route) else { return };
        if space != SWITCH && (port == 0 || port as usize > s.kinds.len()) {
            return self.say(ERROR, &[w[0] | 1 << 31, w[1], 4]);
        }
        if (space != SWITCH || off > 4) && s.regs[3] >> 31 == 0 {
            self.bad.push(format!("{route:x} usato prima di avere la strada"));
        }
        let mut out = vec![w[0] | 1 << 31, w[1], w[2]];
        if space == SWITCH {
            out[2] |= (s.up as u32) << 19;
        }
        if kind == READ {
            for a in off..off + n as u16 {
                out.push(match space {
                    SWITCH => s.regs[a as usize],
                    PORT => s.p(port, a),
                    _ => *s.hops.get(&(port, a)).unwrap_or(&0),
                });
            }
        } else {
            self.writes += 1;
            for (i, &v) in w[3..].iter().enumerate() {
                self.set(route, space, port, off + i as u16, v, w);
            }
        }
        self.say(kind, &out);
    }

    fn set(&mut self, route: u64, space: u8, port: u8, a: u16, v: u32, w: &[u32]) {
        let mute = self.mute_band;
        let s = self.sw.get_mut(&route).unwrap();
        match space {
            SWITCH => {
                s.regs[a as usize] = v;
                match a {
                    5 if s.usb4 => {
                        // Pronto; e, se la configurazione è valida, avviato.
                        s.regs[6] |= 1 << 24 | (v >> 31) << 25;
                    }
                    0x1A if v == 1 << 31 | 0x33 && s.usb4 => {
                        for (i, (id, n)) in [(1, 32), (2, 2), (3, 14), (4, 40), (5, 14)].into_iter().enumerate() {
                            s.regs[9 + i] = id | n << 16;
                        }
                        s.regs[0x19] = 5;
                        s.regs[0x1A] = 0x33;
                    }
                    _ => {}
                }
            }
            PORT => {
                s.port.insert((port, a), v);
                let k = s.kind(port);
                if k == LANE && a == LANE_AT + 1 {
                    // Unione delle corsie: prima le larghezze ai due capi, poi il bit su quello sopra.
                    if v >> 15 & 1 != 0 && (v >> 4 & 3, s.p(port + 1, a) >> 4 & 3) == (3, 3) {
                        s.port.insert((port, a), v & !(0x3F << 20) | 2 << 20);
                    }
                } else if k == USB3_DOWN && a == ADP_AT + 2 && !mute {
                    let c = s.p(port, ADP_AT + 1);
                    s.port.insert((port, ADP_AT + 1), c & !(1 << 31) | v & 1 << 31);
                } else if matches!(k, PCIE_DOWN | PCIE_UP | USB3_DOWN | USB3_UP) && a == ADP_AT && v >> 31 != 0 && !self.whole(route, port) {
                    self.bad.push(format!("porta {route:x}:{port} accesa senza percorsi interi"));
                }
            }
            _ => {
                if a % 2 == 0 && v >> 31 != 0 && s.hops.get(&(port, a)).is_some_and(|o| o >> 31 != 0) {
                    self.bad.push(format!("percorso {route:x}:{port} riscritto da acceso: {w:x?}"));
                }
                s.hops.insert((port, a), v);
            }
        }
    }

    /// Dove arriva un pacchetto che entra da `route:port` con l'HopID 8, seguendo i passi accesi.
    pub fn follow(&self, route: u64, port: u8) -> Option<(u64, u8)> {
        let (mut route, mut port, mut hop) = (route, port, 8u16);
        for _ in 0..8 {
            let s = self.sw.get(&route)?;
            let v = *s.hops.get(&(port, 2 * hop))?;
            if v >> 31 == 0 {
                return None;
            }
            let (out, next) = ((v >> 11 & 0x3F) as u8, (v & 0x7FF) as u16);
            if s.kind(out) != LANE {
                return (next == 8).then_some((route, out));
            }
            if out == s.up {
                (route, port) = Self::above(route);
            } else {
                route |= (out as u64) << ((64 - route.leading_zeros()).div_ceil(8) * 8);
                port = self.sw.get(&route)?.up;
            }
            hop = next;
        }
        None
    }

    fn whole(&self, route: u64, port: u8) -> bool {
        self.follow(route, port).is_some_and(|(r, p)| self.follow(r, p) == Some((route, port)))
    }

    pub fn on(&self, route: u64, port: u8) -> bool {
        self.sw[&route].p(port, ADP_AT) >> 31 != 0
    }
}

impl Bus for Rete {
    fn r32(&mut self, reg: usize) -> u32 {
        self.r(reg)
    }
    fn w32(&mut self, reg: usize, v: u32) {
        self.reg.insert(reg, v);
        match reg {
            TX_OPTIONS if v == 0 => (self.tx, self.rx) = (0, 0),
            r if r == TX_RING + 8 && self.r(TX_OPTIONS) != 0 => self.run(),
            RESET if v == 1 => {
                // Tutto da capo, anelli compresi.
                self.reg.retain(|k, _| *k == CAPS);
                let (n, dp) = (host(), self.sw[&0].regs[4]);
                self.sw.insert(0, n);
                self.sw.get_mut(&0).unwrap().regs[4] = dp;
                (self.tx, self.rx) = (0, 0);
            }
            _ => {}
        }
    }
    fn mem(&mut self) -> &mut [u8] {
        &mut self.mem.0
    }
    fn phys(&self) -> u64 {
        self.phys
    }
    fn now_us(&mut self) -> u64 {
        self.t += 500;
        self.t
    }
}
