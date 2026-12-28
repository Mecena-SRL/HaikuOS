//! Albero PCI finto: un dispositivo risponde solo se i ponti sopra instradano il suo bus, come il vero.
use haiku_tbolt::pci::{assign, Cfg};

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

impl Cfg for Tree {
    fn read(&mut self, bdf: u16, reg: u8) -> u32 {
        self.at(bdf).map_or(!0, |n| n.regs[reg as usize / 4])
    }
    fn write(&mut self, bdf: u16, reg: u8, v: u32) {
        let Some(n) = self.at(bdf) else { return };
        let i = reg as usize / 4;
        let bar = (4..10).contains(&i) && n.regs[3] >> 16 & 1 == 0;
        n.regs[i] = if bar { v & n.mask[i - 4] } else { v };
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
