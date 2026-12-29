//! I due controller finti, scritti dalle stesse fonti: porte e memoria.
use haiku_applehw::gmux::{Gmux, Way};
use haiku_applehw::smc::{place, Fan, Key, Place, Smc};
use haiku_applehw::Regs;

/// SMC finto. Sulle porte una macchina a stati; dopo ogni scrittura è occupato per qualche lettura.
struct FakeSmc {
    now: u64,
    keys: Vec<(Key, Key, Vec<u8>)>,
    mem: Vec<u8>,
    memory: bool,
    /// Comando in corso, lettere e byte arrivati, risposta.
    cmd: Option<u8>,
    got: Vec<u8>,
    out: Vec<u8>,
    lag: u32,
    dead: bool,
    /// Dal 2012: manda sempre il valore intero.
    long: bool,
}

impl FakeSmc {
    fn new(memory: bool) -> FakeSmc {
        let mut keys: Vec<(Key, Key, Vec<u8>)> = vec![
            (*b"FNum", *b"ui8 ", vec![2]),
            (*b"LDKN", *b"ui8 ", vec![2]),
            (*b"LKSB", *b"{lkb", vec![0, 0]),
            (*b"REV ", *b"{rev", vec![1, 0x13, 0xf, 0, 0, 3]),
            (*b"Rozz", *b"ui32", vec![0; 4]),
            (*b"TB0T", *b"sp78", vec![30, 0x80]),
            (*b"TC0P", *b"sp78", vec![61, 0]),
            // Sensore non montato, e uno di tipo sconosciuto.
            (*b"TG0D", *b"sp78", vec![0x81, 0]),
            (*b"TGxx", *b"{ab ", vec![1, 2]),
            (*b"TG0P", *b"flt ", 55.5f32.to_le_bytes().to_vec()),
            (*b"VP0R", *b"sp78", vec![12, 0]),
        ];
        for i in b'0'..b'2' {
            for (a, v) in [(b"Ac", 2161u32), (b"Mn", 2000), (b"Mx", 6200)] {
                let v = v + (i - b'0') as u32;
                let k = [b'F', i, a[0], a[1]];
                keys.push(if memory { (k, *b"flt ", (v as f32).to_le_bytes().to_vec()) } else { (k, *b"fpe2", ((v << 2) as u16).to_be_bytes().to_vec()) });
            }
        }
        let n = keys.len() as u32 + 1;
        keys.push((*b"#KEY", *b"ui32", n.to_be_bytes().to_vec()));
        keys.sort();
        FakeSmc { now: 0, keys, mem: vec![0; 0x5000], memory, cmd: None, got: vec![], out: vec![], lag: 0, dead: false, long: false }
    }
    fn find(&self, k: &[u8]) -> Option<&(Key, Key, Vec<u8>)> {
        self.keys.iter().find(|x| x.0 == k)
    }
    /// Risposta a un comando completo.
    fn answer(&self, c: u8, k: &[u8]) -> Option<Vec<u8>> {
        Some(match c {
            0x10 => self.find(k)?.2.clone(),
            0x12 => self.keys.get(u32::from_be_bytes(k.try_into().unwrap()) as usize)?.0.to_vec(),
            0x13 => {
                let (_, t, v) = self.find(k)?;
                let n = v.len() as u8;
                if self.memory { [&t[..], &[0, n, 0x80]].concat() } else { [&[n], &t[..], &[0x80]].concat() }
            }
            _ => panic!("comando {c:#x}"),
        })
    }
    fn store(&mut self, k: &[u8], v: &[u8]) {
        let x = self.keys.iter_mut().find(|x| x.0 == k).expect("chiave scritta");
        assert_eq!(x.2.len(), v.len());
        x.2 = v.to_vec();
    }
}

impl Regs for &mut FakeSmc {
    fn r8(&mut self, at: u32) -> u8 {
        if self.dead {
            return 0xff;
        }
        if self.memory {
            return self.mem[at as usize];
        }
        match at {
            0 => self.out.remove(0),
            4 => {
                if self.lag > 0 {
                    self.lag -= 1;
                    return 2 | (self.cmd.is_some() as u8) << 2;
                }
                if !self.out.is_empty() {
                    return 5;
                }
                if self.cmd.is_some() && self.got.len() < 5 { 4 } else if self.cmd == Some(0x11) { 4 } else { 0 }
            }
            _ => panic!("porta {at:#x}"),
        }
    }
    fn w8(&mut self, at: u32, v: u8) {
        if self.memory {
            self.mem[at as usize] = v;
            if at == 0x7f {
                let k: Key = self.mem[0x78..0x7c].try_into().unwrap();
                let r = if v == 0x11 {
                    let n = self.mem[0x7d] as usize;
                    let b = self.mem[..n].to_vec();
                    self.store(&k, &b);
                    Some(vec![])
                } else {
                    self.answer(v, &k)
                };
                self.mem[0x7f] = if r.is_some() { 0 } else { 0x84 };
                if let Some(r) = r {
                    self.mem[..r.len()].copy_from_slice(&r);
                }
                self.mem[0x4005] = 0x20;
            }
            return;
        }
        assert_eq!(self.lag, 0, "scrive mentre l'ingresso è pieno");
        self.lag = 3;
        if at == 4 {
            // A metà di un altro: lascia cadere tutti e due.
            let clean = self.cmd.is_none();
            (self.cmd, self.got, self.out) = (clean.then_some(v), vec![], vec![]);
            return;
        }
        self.got.push(v);
        let (c, n) = (self.cmd.expect("dato senza comando"), self.got.len());
        if n >= 5 && c != 0x11 {
            let (k, len) = (self.got[..4].to_vec(), self.got[4] as usize);
            self.cmd = None;
            if let Some(mut r) = self.answer(c, &k) {
                if !self.long {
                    r.truncate(len);
                }
                self.out = r;
            }
        } else if n >= 5 && n == 5 + self.got[4] as usize {
            let g = self.got.clone();
            self.store(&g[..4], &g[5..]);
            self.cmd = None;
        }
    }
    fn r32(&mut self, _: u32) -> u32 {
        panic!()
    }
    fn w32(&mut self, at: u32, v: u32) {
        assert_eq!(at, 0x78);
        self.mem[0x78..0x7c].copy_from_slice(&v.to_le_bytes());
    }
    fn now_us(&mut self) -> u64 {
        self.now += 10;
        self.now
    }
}

#[test]
fn smc() {
    for (memory, long) in [(false, false), (false, true), (true, false)] {
        let mut f = FakeSmc::new(memory);
        f.long = long;
        let mut s = if memory { Smc::memory(&mut f) } else { Smc::ports(&mut f) }.expect("risponde");
        assert_eq!(s.fans(), 2);
        assert_eq!(s.fan(0), Some(Fan { now: 2161, min: 2000, max: 6200 }));
        assert_eq!(s.fan(1).unwrap().now, 2162);
        assert_eq!(s.fan(2), None);
        let mut k = [[0; 4]; 8];
        let n = s.sensors(&mut k);
        assert_eq!(k[..n], [*b"TB0T", *b"TC0P", *b"TG0P"]);
        assert_eq!(k[..n].iter().map(|k| (place(k), s.degrees(k).unwrap())).collect::<Vec<_>>(), [(Place::Battery, 30), (Place::Cpu, 61), (Place::Gpu, 55)]);
        assert_eq!(s.sensors(&mut k[..1]), 1);
        assert!(s.has_keys() && s.keys(80));
        assert_eq!(f.find(b"LKSB").unwrap().2, [80, 0]);
    }
}

#[test]
fn smc_guasto() {
    // Comando rimasto a metà: se ne esce.
    let mut f = FakeSmc::new(false);
    (f.cmd, f.got) = (Some(0x11), vec![b'L']);
    let mut s = Smc::ports(&mut f).unwrap();
    assert_eq!(s.fans(), 2);
    // Smette di rispondere: dopo qualche tentativo non si aspetta più.
    let mut f = FakeSmc::new(true);
    assert!({ f.dead = true; Smc::memory(&mut f).is_none() });
    let mut f = FakeSmc::new(true);
    f.keys.retain(|k| &k.0 != b"LDKN");
    assert!(Smc::memory(&mut f).is_none());
    let mut f = FakeSmc::new(false);
    f.dead = true;
    assert!(Smc::ports(&mut f).is_none());
    assert!(f.now < 2_000_000, "{}", f.now);
    // Una chiave che manca si scopre subito, e non conta come guasto.
    let mut f = FakeSmc::new(false);
    let mut s = Smc::ports(&mut f).unwrap();
    for _ in 0..8 {
        assert_eq!(s.info(b"ZZZZ"), None);
    }
    assert_eq!(s.fans(), 2);
    assert!(f.now < 100_000, "{}", f.now);
    // Si blocca con la rete accesa: qualche attesa, poi più niente.
    let mut f = FakeSmc::new(false);
    let p = &raw mut f;
    let mut s = Smc::ports(&mut f).unwrap();
    // SAFETY: test a un filo solo; `s` non sta usando il finto adesso.
    unsafe { (*p).dead = true };
    for _ in 0..20 {
        assert_eq!(s.fan(0), None);
    }
    drop(s);
    assert!(f.now < 3_000_000, "{}", f.now);
}

struct FakeGmux {
    now: u64,
    way: Way,
    reg: [u8; 0x100],
    /// Finestra: dato e registri di comando.
    win: [u8; 0x100],
    lag: u32,
}

impl FakeGmux {
    fn new(way: Way) -> FakeGmux {
        let mut reg = [0; 0x100];
        reg[4..7].copy_from_slice(&[4, 0, 29]);
        reg[0x10] = 3;
        reg[0x70..0x74].copy_from_slice(&0x5000u32.to_le_bytes());
        reg[0x74..0x78].copy_from_slice(&0x1234u32.to_le_bytes());
        if way == Way::Memory {
            reg[4..8].copy_from_slice(&[0, 14, 0, 5]);
        }
        FakeGmux { now: 0, way, reg, win: [if way == Way::Index { 0xff } else { 0 }; 0x100], lag: 0 }
    }
}
impl Regs for &mut FakeGmux {
    fn r8(&mut self, at: u32) -> u8 {
        let a = at as usize;
        match (self.way, at) {
            (Way::Ports, _) => self.reg[a],
            (Way::Index, 0xd4) => {
                if self.lag > 0 {
                    self.lag -= 1;
                    return self.win[0xd4] & !1;
                }
                self.win[0xd4]
            }
            (Way::Index, 0xd0) => {
                self.win[0xd4] = 0;
                0
            }
            (Way::Memory, 0xf) => {
                self.lag = self.lag.saturating_sub(1);
                if self.lag > 0 { 1 } else { 0 }
            }
            _ => self.win[a],
        }
    }
    fn w8(&mut self, at: u32, v: u8) {
        let a = at as usize;
        match (self.way, at) {
            (Way::Ports, _) => self.reg[a] = v,
            (Way::Index, 0xd0 | 0xd4) => {
                assert_eq!(self.win[0xd4] & 1, 0, "comando prima della fine di quello di prima");
                let p = v as usize;
                if at == 0xd0 {
                    self.win[0xc2..0xc6].copy_from_slice(&self.reg[p..p + 4]);
                } else {
                    self.reg[p..p + 4].copy_from_slice(&self.win[0xc2..0xc6]);
                }
                (self.win[0xd4], self.lag) = (1, 3);
            }
            (Way::Memory, 0xf) => {
                assert_eq!(self.lag, 0);
                let (p, n) = (self.win[0xe] as usize, (v & 0xf) as usize);
                for i in 0..n {
                    if v & 0x40 != 0 { self.reg[p + i] = self.win[n - 1 - i] } else { self.win[i] = self.reg[p + n - 1 - i] }
                }
                self.lag = 3;
            }
            _ => self.win[a] = v,
        }
    }
    fn r32(&mut self, at: u32) -> u32 {
        let m = if self.way == Way::Ports { &self.reg } else { &self.win };
        u32::from_le_bytes(m[at as usize..at as usize + 4].try_into().unwrap())
    }
    fn w32(&mut self, at: u32, v: u32) {
        assert_eq!((self.way, at), (Way::Memory, 0));
        self.win[..4].copy_from_slice(&v.to_le_bytes());
    }
    fn now_us(&mut self) -> u64 {
        self.now += 10;
        self.now
    }
}

#[test]
fn gmux() {
    for way in [Way::Ports, Way::Index, Way::Memory] {
        let mut f = FakeGmux::new(way);
        if way == Way::Index {
            // I registri diretti non ci sono: si leggono a vuoto.
            f.win[4..7].fill(0xff);
        }
        let mut g = Gmux::new(&mut f, way == Way::Memory).expect("risponde");
        let t2 = way == Way::Memory;
        assert_eq!((g.way(), g.max()), (way, if t2 { 0xffff } else { 0x5000 }));
        assert_eq!(g.version, if t2 { [5, 0, 14] } else { [4, 0, 29] });
        assert_eq!(g.light(), Some(0x1234));
        assert_eq!(g.discrete(), Some(true));
        assert!(g.set_light(0x2345));
        assert_eq!(g.light(), Some(0x2345));
        // Mai oltre il massimo.
        assert!(g.set_light(0xff_ffff));
        assert_eq!(g.light(), Some(g.max()));
        f.reg[0x10] = 2;
        assert_eq!(Gmux::new(&mut f, t2).unwrap().discrete(), Some(false));
    }
}

/// Dichiarato dalle tabelle ma assente: le letture danno tutti uno.
#[test]
fn gmux_assente() {
    struct Vuoto(u64);
    impl Regs for Vuoto {
        fn r8(&mut self, _: u32) -> u8 {
            0xff
        }
        fn w8(&mut self, _: u32, _: u8) {}
        fn r32(&mut self, _: u32) -> u32 {
            !0
        }
        fn w32(&mut self, _: u32, _: u32) {}
        fn now_us(&mut self) -> u64 {
            self.0 += 10;
            self.0
        }
    }
    assert!(Gmux::new(Vuoto(0), false).is_none());
    assert!(Gmux::new(Vuoto(0), true).is_none());
    // Alle prime porte risponde un altro dispositivo, più su nessuno.
    struct Vicino(u64);
    impl Regs for Vicino {
        fn r8(&mut self, at: u32) -> u8 {
            if at < 0x10 { 0 } else { 0xff }
        }
        fn w8(&mut self, _: u32, _: u8) {}
        fn r32(&mut self, at: u32) -> u32 {
            if at < 0x10 { 0 } else { u32::MAX }
        }
        fn w32(&mut self, _: u32, _: u32) {}
        fn now_us(&mut self) -> u64 {
            self.0 += 100;
            self.0
        }
    }
    assert!(Gmux::new(Vicino(0), false).is_none());
    assert!(Smc::ports(Vuoto(0)).is_none());
}
