//! Albero PCI finto: un dispositivo risponde solo se i ponti sopra instradano il suo bus, come il vero.
use haiku_tbolt::pci::{assign, assign_dock, root, Cfg};

struct Node {
    slot: u16,
    regs: [u32; 64],
    /// Bit scrivibili di ogni BAR (dimensione).
    mask: [u32; 6],
    kids: Vec<Node>,
}

fn node(slot: u16, bridge: bool, bars: &[u32], kids: Vec<Node>) -> Node {
    let mut n = Node { slot, regs: [0; 64], mask: [0; 6], kids };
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
        // Lo stato, sopra il comando, non si scrive.
        self.regs[i] = if bar { v & self.mask[i - 4] } else if i == 1 { v & 0xFFFF | self.regs[1] & 0xFFFF_0000 } else { v };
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

/// Porta di uno switch con uno slot: capacità PCIe a 0x40, slot presente e hotplug.
fn port(slot: u16, kids: Vec<Node>) -> Node {
    let mut n = node(slot, true, &[], kids);
    n.regs[1] = 1 << 20;
    n.regs[13] = 0x40;
    n.regs[16] = 0x0162_0010;
    n.regs[21] = 1 << 6;
    n
}

/// Bus secondario e subordinato, e finestra in megabyte dalla base (inizio, fine).
fn given(t: &mut Tree, bdf: u16) -> (u8, u8, u32, u32) {
    let r = t.at(bdf).unwrap().regs;
    ((r[6] >> 8) as u8, (r[6] >> 16) as u8, ((r[8] & 0xFFF0) << 16).wrapping_sub(0xC000_0000) >> 20, ((r[8] & 0xFFF0_0000).wrapping_sub(0xC000_0000) >> 20).wrapping_add(1))
}

#[test]
fn le_porte_vuote_del_dock_hanno_una_scorta() {
    // Ingresso, poi due porte: un SSD nella prima, niente nella seconda. Bus 5..9 e 16 MB in tutto.
    let ssd = || node(0, false, &[0x4000], vec![]);
    let dock = || top(vec![node(0, true, &[], vec![port(0, vec![ssd()]), port(8, vec![])])]);
    let mut t = dock();
    assert_eq!(assign(&mut t, 0x100), 1);
    assert_eq!((given(&mut t, 0x600), given(&mut t, 0x608).0), ((7, 7, 0, 1), 8), "senza scorta: niente memoria per la porta vuota");
    assert!(t.at(0x608).unwrap().regs[8] & 0xFFF0 > t.at(0x608).unwrap().regs[8] >> 16);
    let mut t = dock();
    assert_eq!(assign_dock(&mut t, 0x100), 1);
    // Avanza un bus (non basta per due) e 15 MB: 7 a porta.
    assert_eq!((given(&mut t, 0x600), given(&mut t, 0x608)), ((7, 7, 0, 8), (8, 8, 8, 15)));
    assert_eq!((given(&mut t, 0x500).0, given(&mut t, 0x500).3), (6, 15), "l'ingresso comprende le due porte");
    assert_eq!((t.at(0x700).unwrap().regs[4], t.at(0x700).unwrap().regs[1] & 6), (0xC000_0000, 6));
    // Nella porta vuota arriva un dispositivo: il suo spazio c'è.
    t.at(0x608).unwrap().kids.push(ssd());
    assert_eq!(assign(&mut t, 0x608), 1);
    assert_eq!(t.at(0x800).unwrap().regs[4], 0xC080_0000);
}

#[test]
fn la_scorta_non_spegne_chi_c_e() {
    // 8 MB allineati a 8: con la scorta della prima porta non ci starebbero più.
    let big = node(0, false, &[0x80_0000], vec![]);
    let mut t = top(vec![node(0, true, &[], vec![port(0, vec![]), port(8, vec![big])])]);
    assert_eq!(assign_dock(&mut t, 0x100), 1);
    assert_eq!(t.at(0x800).unwrap().regs[1] & 6, 6);
    // Dock vuoto: la scorta va tutta alla sua porta.
    let mut t = top(vec![node(0, true, &[], vec![port(0, vec![])])]);
    assert_eq!(assign_dock(&mut t, 0x100), 0);
    assert_eq!(given(&mut t, 0x600), (7, 9, 0, 16));
}

/// Un dock: l'ingresso, una porta con una scheda da 128 KB, e `free` porte vuote.
fn dock(free: u16) -> Node {
    let card = node(0, false, &[0x2_0000], vec![]);
    node(0, true, &[], [port(0, vec![card])].into_iter().chain((1..=free).map(|i| port(i * 8, vec![]))).collect())
}

#[test]
fn un_dock_collegato_a_un_altro_trova_posto_nella_scorta() {
    let mut t = top(vec![dock(1)]);
    t.0.regs[6] = 1 | 5 << 8 | 45 << 16;
    t.0.regs[8] = 0xC7F0_C000; // 128 MB
    assert_eq!(assign_dock(&mut t, 0x100), 1);
    let card = t.at(0x700).unwrap().regs;
    let mut at = 0x608;
    let mut outer = given(&mut t, at);
    // Uno alla volta, ognuno nella porta vuota di quello prima.
    for n in 1..=3 {
        t.at(at).unwrap().kids.push(dock(1));
        assert_eq!(assign_dock(&mut t, at), 1, "dock {n}");
        let up = (outer.0 as u16) << 8;
        let (ports, now) = (given(&mut t, up), given(&mut t, at));
        assert_eq!(now, outer, "lo spazio della porta non cambia");
        assert!(ports.0 > outer.0 && ports.1 <= outer.1 && ports.2 >= outer.2 && ports.3 <= outer.3, "{ports:?} in {outer:?}");
        at = (ports.0 as u16) << 8 | 8;
        outer = given(&mut t, at);
    }
    assert_eq!(t.at(0x700).unwrap().regs, card, "chi c'era già non si sposta");
    // Sei in fila già accesi, il massimo di Thunderbolt: partono tutti.
    let mut one = dock(1);
    for _ in 0..5 {
        let mut next = dock(1);
        next.kids[1].kids.push(one);
        one = next;
    }
    let mut t = top(vec![one]);
    t.0.regs[6] = 1 | 5 << 8 | 45 << 16;
    t.0.regs[8] = 0xC7F0_C000;
    assert_eq!(assign_dock(&mut t, 0x100), 6);
}
