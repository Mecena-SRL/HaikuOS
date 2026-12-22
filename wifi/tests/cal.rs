//! Calibrazione iniziale: scritture confrontate con l'originale C di ath9k partendo dalle
//! tabelle iniziali. Chip finto: calibrazione e rumore finiti subito, comparatore del PA che
//! risponde 1,0,1,1,0,1.
use haiku_wifi::attendi;
use haiku_wifi::ar9271::{cal, ini_writes, reset::Chan, Regs};
use std::collections::BTreeMap;

#[derive(Default)]
struct Mem {
    regs: BTreeMap<u32, u32>,
    written: BTreeMap<u32, u32>,
    n9: u32,
}
impl Regs for Mem {
    async fn read(&mut self, r: u32) -> Option<u32> {
        if r == 0x7840 {
            self.n9 += 1;
            return Some(!1 | 0x2d >> ((self.n9 - 1) % 6) & 1);
        }
        Some(*self.regs.get(&r).unwrap_or(&0))
    }
    async fn write(&mut self, w: &[(u32, u32)]) -> Option<()> {
        for &(r, v) in w {
            let v = if r == 0x9860 { v & !3 } else { v };
            self.regs.insert(r, v);
            self.written.insert(r, v);
        }
        Some(())
    }
    async fn delay_us(&mut self, _: u32) {}
}

/// Uscita dell'originale C: registri scritti e valore finale, a 20 e a 40 MHz.
const EXPECTED: [&[(u32, u32)]; 2] = [
    &[
        (0x14, 0xa), (0x1f04, 0x67b), (0x7820, 0xc04), (0x7824, 0xd8abff),
        (0x7828, 0x66964300), (0x7834, 0x65a0008b), (0x7838, 0x29), (0x783c, 0x72ee0a72),
        (0x7854, 0x40000), (0x7868, 0xc2034080), (0x786c, 0x48609eb4), (0x9804, 0x300),
        (0x9808, 0x0), (0x981c, 0x1), (0x982c, 0xa000), (0x9860, 0x48d18),
        (0x9864, 0x1cf9c), (0x9920, 0x491a000), (0x99f0, 0x0), (0xa258, 0xccb5380),
        (0xa358, 0x7999aa0c),
    ],
    &[
        (0x14, 0xa), (0x1f04, 0x67b), (0x7820, 0xc04), (0x7824, 0xd8abff),
        (0x7828, 0x66964300), (0x7834, 0x65a0008b), (0x7838, 0x29), (0x783c, 0x72ee0a72),
        (0x7854, 0x40000), (0x7868, 0xc2034080), (0x786c, 0x48609eb4), (0x9808, 0x0),
        (0x981c, 0x1), (0x982c, 0xa000), (0x9860, 0x48d18), (0x9864, 0x1cf9c),
        (0x9920, 0x491a000), (0x99bc, 0xd9c), (0x99f0, 0x1), (0xa258, 0xccb5380),
        (0xa358, 0x7999aa0c),
    ],
];

#[test]
fn come_ath9k() {
    for (ht40, want) in [(None, EXPECTED[0]), (Some(true), EXPECTED[1])] {
        let mut m = Mem::default();
        m.regs.extend(ini_writes(ht40.is_some(), false));
        let led = 0x1234_5678 & 0xff8;
        attendi(cal::init(&mut m, Chan { mhz: 2437, ht40 }, led)).unwrap();
        assert_eq!(m.written.into_iter().collect::<Vec<_>>(), want, "{ht40:?}");
    }
}
