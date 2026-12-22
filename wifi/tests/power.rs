//! Potenza di trasmissione: registri confrontati con l'originale C di ath9k
//! (`ath9k_hw_4k_set_txpower` compilato a parte su questa EEPROM, registri iniziali a zero).
use haiku_wifi::attendi;
use haiku_wifi::ar9271::{power, reset::Chan, Eeprom, Regs, EEP4K_SIZE};
use std::collections::BTreeMap;

struct Mem(BTreeMap<u32, u32>);
impl Regs for Mem {
    async fn read(&mut self, r: u32) -> Option<u32> {
        Some(*self.0.get(&r).unwrap_or(&0))
    }
    async fn write(&mut self, w: &[(u32, u32)]) -> Option<()> {
        self.0.extend(w.iter().copied());
        Some(())
    }
    async fn delay_us(&mut self, _: u32) {}
}

/// EEPROM 4k verosimile: (offset, byte).
const PATCH: &[(usize, &[u8])] = &[
    (4, &[0x0B, 0xE0]), // versione 14.11
    (19, &[1]),         // txMask
    (60, &[2]),         // guadagno d'antenna
    (72, &[6]),         // guadagni del rilevatore 2 e 1
    (76, &[10]),        // sovrapposizione
    (82, &[3]),         // HT40 in più
    (120, &[112, 137, 172]),
    (123, &[14, 28, 44, 60, 80, 40, 56, 72, 88, 110, 2, 40, 80, 120, 180, 10, 60, 110, 160, 220]),
    (143, &[16, 30, 46, 62, 82, 38, 54, 70, 86, 108, 3, 42, 83, 122, 182, 12, 63, 112, 161, 222]),
    (163, &[18, 32, 48, 64, 84, 36, 52, 68, 84, 106, 4, 44, 86, 124, 184, 14, 66, 114, 162, 224]),
    (183, &[112, 36, 36, 36, 34, 137, 36, 36, 35, 34, 172, 34, 34, 34, 32]),
    (198, &[112, 34, 34, 32, 30, 137, 34, 33, 32, 28, 172, 32, 32, 30, 28]),
    (213, &[112, 32, 32, 32, 30, 28, 26, 24, 22, 137, 33, 32, 31, 30, 29, 27, 25, 23, 172, 30, 30, 30, 28, 26, 24, 22, 20]),
    (240, &[112, 30, 30, 29, 28, 26, 24, 22, 20, 137, 31, 30, 29, 28, 27, 25, 23, 21, 172, 28, 28, 27, 26, 24, 22, 20, 18]),
    (267, &[0x11, 0x12, 0x15, 0x17, 0x31, 0x32, 0x35, 0x37]),
    (279, &[112, 0x40 | 34, 122, 0x40 | 35, 162, 0x40 | 35, 172, 0x40 | 33]),
    (287, &[112, 0x40 | 31, 117, 0x40 | 33, 167, 0x40 | 33, 172, 30]),
    (295, &[112, 30, 117, 0x40 | 32, 167, 0x40 | 32, 172, 29]),
    (303, &[122, 0x40 | 27, 127, 0x40 | 29, 157, 0x40 | 29, 162, 26]),
    (311, &[112, 0x40 | 36, 172, 0x40 | 36, 0xFF, 0, 0xFF, 0]),
    (319, &[112, 0x40 | 32, 132, 28, 172, 0x40 | 30, 0xFF, 0]),
    (327, &[112, 0x40 | 31, 172, 0x40 | 31, 0xFF, 0, 0xFF, 0]),
    (335, &[122, 0x40 | 30, 162, 0x40 | 30, 0xFF, 0, 0xFF, 0]),
];

fn eeprom() -> Eeprom {
    let mut bytes = [0; EEP4K_SIZE];
    for (o, b) in PATCH {
        bytes[*o..o + b.len()].copy_from_slice(b);
    }
    Eeprom { bytes, swap: false }
}

fn regs(mhz: u16, ht40: Option<bool>) -> Vec<(u32, u32)> {
    let mut m = Mem(BTreeMap::new());
    attendi(power::set(&mut m, &eeprom(), Chan { mhz, ht40 })).unwrap();
    m.0.into_iter().filter(|&(_, v)| v != 0).collect()
}

/// Valori attesi: uscita dell'originale C sulla stessa EEPROM.
const EXPECTED: &[((u16, Option<bool>), &[(u32, u32)])] = &[
    // canale 6 a 20 MHz: piloti esatti
    (
        (2437, None),
        &[
            (0x9934, 0x2b2b2b2b), (0x9938, 0x262a2b2b), (0x993c, 0x3f), (0xa234, 0x2d2d2b2d),
            (0xa238, 0x2c2c2d2d), (0xa258, 0x64000), (0xa26c, 0xebad9ea), (0xa288, 0x130e0803),
            (0xa28c, 0x2a241e19), (0xa290, 0x3e39342f), (0xa294, 0x534d4843), (0xa298, 0x66615c57),
            (0xa29c, 0x7a75706b), (0xa2a0, 0x928c8680), (0xa2a4, 0xaaa49e98), (0xa2a8, 0x251f18bc),
            (0xa2ac, 0x3f38322b), (0xa2b0, 0x57514b45), (0xa2b4, 0x7069635d), (0xa2b8, 0x88827c76),
            (0xa2bc, 0xa19a948e), (0xa2c0, 0xb7b1aca6), (0xa2c4, 0xcdc7c2bc), (0xa2c8, 0xe4ded8d2),
            (0xa2cc, 0xfcf6f0ea), (0xa2d0, 0xffffffff), (0xa2d4, 0xffffffff), (0xa2d8, 0xffffffff),
            (0xa2dc, 0xffffffff), (0xa2e0, 0xffffffff), (0xa2e4, 0xffffffff), (0xa2e8, 0xffffffff),
            (0xa2ec, 0xffffffff), (0xa2f0, 0xffffffff), (0xa2f4, 0xffffffff), (0xa2f8, 0xffffffff),
            (0xa2fc, 0xffffffff), (0xa38c, 0x28292929), (0xa390, 0x21232527),
        ],
    ),
    // canale 3: interpolazione tra i piloti
    (
        (2422, None),
        &[
            (0x9934, 0x2a2a2a2a), (0x9938, 0x272a2a2a), (0x993c, 0x3f), (0xa234, 0x2d2d2a2d),
            (0xa238, 0x2c2c2d2d), (0xa258, 0x64000), (0xa26c, 0xebad9ea), (0xa288, 0x15100a05),
            (0xa28c, 0x2b26201b), (0xa290, 0x3f3a3530), (0xa294, 0x544e4944), (0xa298, 0x67625d58),
            (0xa29c, 0x7c76716c), (0xa2a0, 0x948e8882), (0xa2a4, 0xaca6a09a), (0xa2a8, 0x1f1913b8),
            (0xa2ac, 0x39322c26), (0xa2b0, 0x514b453f), (0xa2b4, 0x6a645e58), (0xa2b8, 0x837d7771),
            (0xa2bc, 0x9c958f89), (0xa2c0, 0xb2aca7a2), (0xa2c4, 0xc8c2bdb7), (0xa2c8, 0xdfd9d3cd),
            (0xa2cc, 0xf7f1ebe5), (0xa2d0, 0xfffffffd), (0xa2d4, 0xffffffff), (0xa2d8, 0xffffffff),
            (0xa2dc, 0xffffffff), (0xa2e0, 0xffffffff), (0xa2e4, 0xffffffff), (0xa2e8, 0xffffffff),
            (0xa2ec, 0xffffffff), (0xa2f0, 0xffffffff), (0xa2f4, 0xffffffff), (0xa2f8, 0xffffffff),
            (0xa2fc, 0xffffffff), (0xa38c, 0x28292929), (0xa390, 0x20222426),
        ],
    ),
    // canale 7 HT40+
    (
        (2442, Some(true)),
        &[
            (0x9934, 0x2b2b2b2b), (0x9938, 0x26292a2b), (0x993c, 0x3f), (0xa234, 0x2d2d2b2d),
            (0xa238, 0x2b2b2c2c), (0xa258, 0x64000), (0xa26c, 0xebad5ea), (0xa288, 0x110b0601),
            (0xa28c, 0x28221c17), (0xa290, 0x3c37322d), (0xa294, 0x514c4742), (0xa298, 0x65605b56),
            (0xa29c, 0x78736e6a), (0xa2a0, 0x908a847e), (0xa2a4, 0xa8a29c96), (0xa2a8, 0x28221bba),
            (0xa2ac, 0x423c352f), (0xa2b0, 0x5a544e48), (0xa2b4, 0x736c6660), (0xa2b8, 0x8b857f79),
            (0xa2bc, 0xa39d9791), (0xa2c0, 0xbab4aea9), (0xa2c4, 0xd0cac5bf), (0xa2c8, 0xe7e1dbd5),
            (0xa2cc, 0xfff9f3ed), (0xa2d0, 0xffffffff), (0xa2d4, 0xffffffff), (0xa2d8, 0xffffffff),
            (0xa2dc, 0xffffffff), (0xa2e0, 0xffffffff), (0xa2e4, 0xffffffff), (0xa2e8, 0xffffffff),
            (0xa2ec, 0xffffffff), (0xa2f0, 0xffffffff), (0xa2f4, 0xffffffff), (0xa2f8, 0xffffffff),
            (0xa2fc, 0xffffffff), (0xa38c, 0x27282929), (0xa390, 0x20222426), (0xa3cc, 0x28292a2a),
            (0xa3d0, 0x20222426), (0xa3d4, 0x2a2c2727),
        ],
    ),
    // canale 11 HT40-
    (
        (2462, Some(false)),
        &[
            (0x9934, 0x2a2a2a2a), (0x9938, 0x26282a2a), (0x993c, 0x3f), (0xa234, 0x2c2c2a2c),
            (0xa238, 0x2a2a2c2c), (0xa258, 0x64000), (0xa26c, 0xebad5ea), (0xa288, 0x110b0601),
            (0xa28c, 0x28221c17), (0xa290, 0x3c37322d), (0xa294, 0x514c4742), (0xa298, 0x65605b56),
            (0xa29c, 0x78736e6a), (0xa2a0, 0x908a847e), (0xa2a4, 0xa8a29c96), (0xa2a8, 0x28221bba),
            (0xa2ac, 0x423c352f), (0xa2b0, 0x5a544e48), (0xa2b4, 0x736c6660), (0xa2b8, 0x8b857f79),
            (0xa2bc, 0xa39d9791), (0xa2c0, 0xbab4aea9), (0xa2c4, 0xd0cac5bf), (0xa2c8, 0xe7e1dbd5),
            (0xa2cc, 0xfff9f3ed), (0xa2d0, 0xffffffff), (0xa2d4, 0xffffffff), (0xa2d8, 0xffffffff),
            (0xa2dc, 0xffffffff), (0xa2e0, 0xffffffff), (0xa2e4, 0xffffffff), (0xa2e8, 0xffffffff),
            (0xa2ec, 0xffffffff), (0xa2f0, 0xffffffff), (0xa2f4, 0xffffffff), (0xa2f8, 0xffffffff),
            (0xa2fc, 0xffffffff), (0xa38c, 0x26282828), (0xa390, 0x1e202224), (0xa3cc, 0x28292a2a),
            (0xa3d0, 0x20222426), (0xa3d4, 0x2b2d2727),
        ],
    ),
];

#[test]
fn come_ath9k() {
    for &((mhz, ht40), want) in EXPECTED {
        assert_eq!(regs(mhz, ht40), want, "{mhz} {ht40:?}");
    }
}
