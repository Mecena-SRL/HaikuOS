//! Albero PCI finto: un dispositivo risponde solo se i ponti sopra instradano il suo bus, come il vero.
use haiku_tbolt::pci::{assign, root, Cfg};

struct Node {
    slot: u16,
    regs: [u32; 16],
    /// Bit scrivibili di ogni BAR (dimensione).
    mask: [u32; 6],
    kids: Vec<Node>,
}

fn node(slot: u16, bridge: bool, bars: &[u32], kids: Vec<Node>) -> Node {
    let mut n = Node { slot, regs: [0; 16], mask: [0; 6], kids };
    n.regs[0] = 0x1234_8086;
    n.regs[3] = (bridge as u32) << 16;
    for (i, &s) in bars.iter().enumerate() {
        n.mask[i] = if s == 0 { 0 } else { !(s - 1) };
    }
    n
}

struct Tree(Node);

impl Tree {
    fn find(n: &mut Node, bus: u8, slot: u16) -> Option<&mut Node> {
        let (sec, sub) = ((n.regs[6] >> 8) as u8, (n.regs[6] >> 16) as u8);
        if sec == 0 || bus < sec || bus > sub {
            return None;
        }
        if bus == sec {
            return n.kids.iter_mut().find(|k| k.slot == slot);
        }
        n.kids.iter_mut().find_map(|k| Self::find(k, bus, slot))
    }
    fn at(&mut self, bdf: u16) -> Option<&mut Node> {
        if bdf == 0x100 {
            return Some(&mut self.0);
        }
        Self::find(&mut self.0, (bdf >> 8) as u8, bdf & 0xFF)
    }
}

impl Node {
    fn put(&mut self, reg: u8, v: u32) {
        let i = reg as usize / 4;
        let bar = (4..10).contains(&i) && self.regs[3] >> 16 & 1 == 0;
        self.regs[i] = if bar { v & self.mask[i - 4] } else { v };
    }
}

impl Cfg for Tree {
    fn read(&mut self, bdf: u16, reg: u8) -> u32 {
        self.at(bdf).map_or(!0, |n| n.regs[reg as usize / 4])
    }
    fn write(&mut self, bdf: u16, reg: u8, v: u32) {
        self.at(bdf).into_iter().for_each(|n| n.put(reg, v));
    }
}

/// Un computer intero: le schede sul bus 0.
struct Pc(Vec<Node>);

impl Pc {
    fn at(&mut self, bdf: u16) -> Option<&mut Node> {
        match bdf >> 8 {
            0 => self.0.iter_mut().find(|n| n.slot == bdf),
            b => self.0.iter_mut().find_map(|n| Tree::find(n, b as u8, bdf & 0xFF)),
        }
    }
}

impl Cfg for Pc {
    fn read(&mut self, bdf: u16, reg: u8) -> u32 {
        self.at(bdf).map_or(!0, |n| n.regs[reg as usize / 4])
    }
    fn write(&mut self, bdf: u16, reg: u8, v: u32) {
        self.at(bdf).into_iter().for_each(|n| n.put(reg, v));
    }
}

fn top(kids: Vec<Node>) -> Tree {
    let mut t = node(0, true, &[], kids);
    t.regs[6] = 1 | 5 << 8 | 9 << 16;
    t.regs[8] = 0xC0F0_C000; // 0xC000_0000..0xC100_0000
    Tree(t)
}

#[test]
fn assegna_bus_e_indirizzi_dietro_il_ponte_del_dispositivo() {
    // Come un adattatore Ethernet: ponte d'ingresso, ponte interno, scheda con due BAR.
    let card = node(0, false, &[0x1_0000, 0, 0x4000], vec![]);
    let mut t = top(vec![node(0, true, &[], vec![node(0, true, &[], vec![card])])]);
    assert_eq!(assign(&mut t, 0x100), 1);
    // Il firmware ha dato i bus 5..9: il primo ponte sta su 5, i suoi sotto su 6 e 7.
    let up = t.at(0x500).unwrap();
    assert_eq!((up.regs[6], up.regs[8], up.regs[1] & 6), (5 | 6 << 8 | 7 << 16, 0xC000_C000, 6));
    let card = t.at(0x700).unwrap();
    assert_eq!((card.regs[4], card.regs[6], card.regs[1] & 6), (0xC000_0000, 0xC001_0000, 6));
    // Una seconda volta non tocca niente.
    assert_eq!(assign(&mut t, 0x100), 0);
}

#[test]
fn senza_spazio_o_senza_riserva_resta_spento() {
    let mut t = top(vec![node(0, false, &[0x200_0000], vec![])]);
    assert_eq!(assign(&mut t, 0x100), 0);
    assert_eq!(t.at(0x500).unwrap().regs[1], 0);
    t.0.regs[8] = 0;
    assert_eq!(assign(&mut t, 0x100), 0);
}

#[test]
fn senza_firmware_si_parte_dal_bus_zero() {
    let new = || Pc(vec![node(0, false, &[], vec![]), node(0x08, false, &[0x4000], vec![]), node(0x10, true, &[], vec![node(0, false, &[0x1000], vec![])])]);
    let mut pc = new();
    assert_eq!(root(&mut pc, (0x1000_0000, 0x2000_0000), 255), 2);
    assert_eq!((pc.at(0x08).unwrap().regs[4], pc.at(0x08).unwrap().regs[1] & 6), (0x1000_0000, 6));
    // Dietro il ponte: bus 1, e la sua finestra comincia al megabyte dopo.
    assert_eq!((pc.at(0x10).unwrap().regs[6], pc.at(0x100).unwrap().regs[4]), (1 << 8 | 1 << 16, 0x1010_0000));
    // Il firmware ha già dato un indirizzo: resta tutto com'è.
    let mut pc = new();
    pc.at(0x08).unwrap().regs[4] = 0x3000_0000;
    assert_eq!((root(&mut pc, (0x1000_0000, 0x2000_0000), 255), pc.at(0x10).unwrap().regs[6]), (0, 0));
}
