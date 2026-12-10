//! Chip simulato: registri come li descrive ath9k (reg.h), EEPROM con firma e MAC.
use haiku_wifi::ar9271::*;
use std::collections::HashMap;

struct Chip {
    regs: HashMap<u32, u32>,
    eeprom: Vec<u16>,
    writes: Vec<(u32, u32)>,
}

impl Chip {
    fn new(srev: u32, swap: bool) -> Chip {
        let mut e = vec![0u16; 64 + 16];
        e[0] = 0xa55a;
        e[64 + 4] = 0x0037; // regDmn
        e[64 + 6..64 + 9].copy_from_slice(&[0x2200, 0x4433, 0x6655]); // 00:22:33:44:55:66
        if swap {
            e.iter_mut().for_each(|w| *w = w.swap_bytes());
        }
        Chip { regs: HashMap::from([(0x4020, srev)]), eeprom: e, writes: vec![] }
    }
}

impl Regs for Chip {
    fn read(&mut self, reg: u32) -> Option<u32> {
        if (0x2000..0x3000).contains(&reg) {
            let w = self.eeprom.get(((reg - 0x2000) >> 2) as usize).copied().unwrap_or(0xffff);
            self.regs.insert(0x407c, w as u32);
        }
        Some(*self.regs.get(&reg).unwrap_or(&0))
    }
    fn write(&mut self, w: &[(u32, u32)]) -> Option<()> {
        for &(r, v) in w {
            self.writes.push((r, v));
            self.regs.insert(r, v);
            // Uscita dal reset: l'RTC si accende.
            if r == 0x7040 && v == 1 {
                self.regs.insert(0x7044, 0x2);
            }
        }
        Some(())
    }
    fn delay_us(&mut self, _: u32) {}
}

// SREV di un AR9271 1.1: formato lungo, versione 0x140 << 12, revisione 1.
const SREV: u32 = 0x140 << 12 | 0x100 | 0xFF;

#[test]
fn identita_accensione_eeprom() {
    for swap in [false, true] {
        let mut c = Chip::new(SREV, swap);
        let i = init(&mut c).unwrap();
        assert_eq!(i, Info { version: 0x140, revision: 1, mac: [0, 0x22, 0x33, 0x44, 0x55, 0x66], reg_domain: 0x37, tx_gain_high: false, rx_mask: 1, tx_mask: 1 });
        // Reset: forza sveglia, RTC giù e su, reset caldo del MAC e uscita.
        assert_eq!(&c.writes[..5], &[(0x704c, 3), (0x4000, 1), (0x7040, 0), (0x4000, 0), (0x7040, 1)]);
        assert!(c.writes.ends_with(&[(0x7000, 1), (0x7000, 0), (0x4000, 0)]));
    }
}

#[test]
fn altro_chip_o_rtc_spento() {
    assert_eq!(init(&mut Chip::new(0x80 << 12 | 0xFF, false)), Err(HwError::NotAr9271(0x80, 0)));
    let mut c = Chip::new(SREV, false);
    c.eeprom[0] = 0x1234;
    assert_eq!(init(&mut c), Err(HwError::Eeprom(0x1234)));
    // RTC che non si accende: errore, non attesa infinita.
    struct Dead(Chip);
    impl Regs for Dead {
        fn read(&mut self, r: u32) -> Option<u32> {
            if r == 0x7044 { Some(0) } else { self.0.read(r) }
        }
        fn write(&mut self, w: &[(u32, u32)]) -> Option<()> {
            self.0.write(w)
        }
        fn delay_us(&mut self, _: u32) {}
    }
    assert_eq!(init(&mut Dead(Chip::new(SREV, false))), Err(HwError::Timeout(0x7044)));
}

#[test]
fn tabelle_iniziali() {
    let mut c = Chip::new(SREV, false);
    c.eeprom[64 + 15] = 0x0100; // txGainType = alta potenza
    assert!(init(&mut c).unwrap().tx_gain_high);
    let w: Vec<_> = ini_writes(false, false).collect();
    // 3 di preparazione + 303 modo + 33 guadagno + 325 comuni (righe delle tabelle di ath9k).
    assert_eq!(w.len(), 3 + 303 + 33 + 325);
    assert_eq!(w[3], (0x1030, 0x160)); // prima riga del modo, colonna 2G HT20
    assert_eq!(ini_writes(true, false).nth(3), Some((0x1030, 0x2c0)));
    c.writes.clear();
    assert_eq!(write_all(&mut c, w.into_iter()), Ok(664));
    assert_eq!(c.writes.len(), 664);
    // ANI: CCK_DETECT tiene i bit letti fuori dalla soglia.
    c.regs.insert(0xa208, 0xffff_ffc0);
    ani_writes(&mut c, false).unwrap();
    assert_eq!(c.regs[&0xa208] & !0x3F, 0xffff_ffc0);
}

#[test]
fn reset_sul_canale_6() {
    let mut c = Chip::new(SREV, false);
    let info = init(&mut c).unwrap();
    assert_eq!((info.rx_mask, info.tx_mask), (1, 1));
    c.regs.insert(0x7044, 0x2);
    c.writes.clear();
    let s = reset::start(&mut c, &info, reset::Chan { mhz: 2437, ht40: None }, true).unwrap();
    assert_eq!(s.def_antenna, 1);
    let w = &c.writes;
    let at = |x: (u32, u32)| w.iter().position(|&y| y == x).unwrap();
    // Reset della radio prima del reset del chip, PLL, porta del MAC, tabelle, modo RF in fondo.
    assert!(at((0x50044, 0x20)) < at((0x7000, 1)));
    assert!(at((0x7000, 1)) < at((0x7014, 0x142c)));
    assert!(at((0x7014, 0x142c)) < at((0x50044, 0x4000)));
    assert!(at((0x50044, 0x4000)) < at((0x1030, 0x160)));
    assert_eq!(*w.last().unwrap(), (0xa200, 4));
    assert_eq!(c.regs[&0x9804], 0x3c0);
    assert_eq!(c.regs[&0x8048] & 0x0200_0020, 0x0200_0020);
    // A 40 MHz col secondario sopra: banda dinamica e lato.
    reset::start(&mut c, &info, reset::Chan { mhz: 2437, ht40: Some(true) }, false).unwrap();
    assert_eq!(c.regs[&0x9804], 0x3c0 | 0x14);
}
