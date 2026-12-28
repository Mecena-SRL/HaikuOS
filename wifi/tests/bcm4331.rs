//! Scheda finta severa: l'elenco dei blocchi si legge solo con la finestra sull'EROM, la SPROM solo con
//! gli amplificatori esterni staccati, e il chip va lasciato com'era.
use haiku_wifi::bcm4331::{probe, Card, Core, D11};

const EROM: u32 = 0x1810_9000;

struct Fake {
    window: u32,
    chipctl: u32,
    status: u32,
    id: u32,
    erom: Vec<u32>,
    sprom: Vec<u16>,
}

impl Card for Fake {
    fn cfg_w32(&mut self, reg: u8, v: u32) {
        assert_eq!(reg, 0x80);
        self.window = v;
    }
    fn cfg_r32(&mut self, _: u8) -> u32 {
        self.window
    }
    fn r16(&mut self, off: usize) -> u16 {
        if self.chipctl & (1 << 4 | 1 << 7 | 1 << 12) != 0 {
            return 0xFFFF; // i fili sono occupati
        }
        self.sprom.get((off - 0x3800) / 2).copied().unwrap_or(0xFFFF)
    }
    fn r32(&mut self, off: usize) -> u32 {
        match off {
            0x3000 => self.id,
            0x30FC => EROM,
            0x302C => self.status,
            0x3028 => self.chipctl,
            0x0..=0xFFF => {
                assert_eq!(self.window, EROM, "finestra non sull'EROM");
                *self.erom.get(off / 4).unwrap_or(&0)
            }
            _ => panic!("registro {off:#x}"),
        }
    }
    fn w32(&mut self, off: usize, v: u32) {
        assert_eq!(off, 0x3028);
        self.chipctl = v;
    }
}

fn crc8(data: &[u8]) -> u8 {
    !data.iter().fold(0xFFu8, |c, &b| (0..8).fold(c ^ b, |c, _| c >> 1 ^ 0xAB * (c & 1)))
}

fn fake() -> Fake {
    let id = |core: u32| core << 8 | 1;
    let rev = |r: u32| r << 24 | 1 << 9 | 1;
    let addr = |a: u32, kind: u32| a | kind << 6 | 5;
    let erom = vec![
        id(0x800), rev(37), addr(0x1800_0000, 0), addr(0x1810_0000, 2),
        // una porta master, da ignorare
        id(D11 as u32), rev(29), 3, addr(0x1800_1000, 0), addr(0x1810_1000, 3),
        id(0x820), rev(19), addr(0x1800_2000, 0),
        0xF,
    ];
    let mut sprom = vec![0u16; 220];
    sprom[0x46..0x49].copy_from_slice(&[0x3C07, 0x5412, 0xABCD]);
    sprom[219] = 9;
    let bytes: Vec<u8> = sprom.iter().flat_map(|w| w.to_le_bytes()).take(439).collect();
    sprom[219] |= (crc8(&bytes) as u16) << 8;
    Fake { window: 0x1800_1000, chipctl: 1 << 4 | 1 << 12 | 1, status: 2, id: 2 << 16 | 0x4331, erom, sprom }
}

#[test]
fn blocchi_e_indirizzo() {
    let mut f = fake();
    let i = probe(&mut f).unwrap();
    assert_eq!((i.chip, i.rev), (0x4331, 2));
    assert_eq!(i.cores[1], Core { id: D11, rev: 29, base: 0x1800_1000, wrap: 0x1810_1000 });
    assert_eq!((i.cores[0].id, i.cores[2].id, i.cores[3].id), (0x800, 0x820, 0));
    assert_eq!(i.mac, Some([0x3C, 0x07, 0x54, 0x12, 0xAB, 0xCD]));
    // Tutto com'era.
    assert_eq!((f.window, f.chipctl), (0x1800_1000, 1 << 4 | 1 << 12 | 1));
}

#[test]
fn sprom_rotta_o_altro_chip() {
    let mut f = fake();
    f.sprom[3] ^= 1;
    assert_eq!(probe(&mut f).unwrap().mac, None);
    f.id = 0x4360;
    assert_eq!(probe(&mut f), None);
}
