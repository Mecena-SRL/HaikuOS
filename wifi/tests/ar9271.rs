//! Chip simulato: registri come li descrive ath9k (reg.h), EEPROM con firma e MAC.
use haiku_wifi::attendi;
use haiku_wifi::ar9271::*;
use std::collections::HashMap;

struct Chip {
    regs: HashMap<u32, u32>,
    eeprom: Vec<u16>,
    writes: Vec<(u32, u32)>,
    /// Comandi WMI ricevuti, con la posizione nelle scritture.
    cmds: Vec<(u16, Vec<u8>, usize)>,
}

impl Chip {
    fn new(srev: u32, swap: bool) -> Chip {
        let mut e = vec![0u16; 64 + 188];
        e[0] = 0xa55a;
        let h = &mut e[64..];
        h[0] = 376; // lunghezza
        h[2] = 0xE00D; // versione 14.13
        h[4] = 0x0037; // regDmn
        h[6..9].copy_from_slice(&[0x2200, 0x4433, 0x6655]); // 00:22:33:44:55:66
        h[9] = 0x0101; // rxMask, txMask
        Chip { regs: HashMap::from([(0x4020, srev)]), eeprom: seal(e, swap), writes: vec![], cmds: vec![] }
    }
}

/// EEPROM scritta big endian (`ath9k_hw_4k_check_eeprom`): byte scambiati in ogni parola, ma i
/// campi a 16 bit (lunghezza, somma, versione, regDmn) letti giusti. Poi la somma di controllo:
/// XOR delle parole = 0xffff.
fn seal(mut e: Vec<u16>, swap: bool) -> Vec<u16> {
    if swap {
        for (i, w) in e.iter_mut().enumerate() {
            if ![64, 65, 66, 68, 69].contains(&i) {
                *w = w.swap_bytes();
            }
        }
    }
    e[65] = 0;
    e[65] = !e[64..].iter().fold(0, |s, w| s ^ w);
    e
}

impl Regs for Chip {
    async fn read(&mut self, reg: u32) -> Option<u32> {
        if (0x2000..0x3000).contains(&reg) {
            // Come il firmware: la parola subito, e anche nel registro di stato.
            let w = self.eeprom.get(((reg - 0x2000) >> 2) as usize).copied().unwrap_or(0xffff);
            self.regs.insert(0x407c, w as u32);
            return Some(w as u32);
        }
        Some(*self.regs.get(&reg).unwrap_or(&0))
    }
    async fn write(&mut self, w: &[(u32, u32)]) -> Option<()> {
        for &(r, v) in w {
            self.writes.push((r, v));
            self.regs.insert(r, v);
            // Uscita dal reset: l'RTC si accende.
            if r == 0x7040 && v == 1 {
                self.regs.insert(0x7044, 0x2);
            }
            // Calibrazione e misura del rumore finite subito.
            if r == 0x9860 {
                self.regs.insert(r, v & !3);
            }
        }
        Some(())
    }
    async fn delay_us(&mut self, _: u32) {}
    async fn wmi(&mut self, cmd: u16, body: &[u8]) -> Option<()> {
        self.cmds.push((cmd, body.to_vec(), self.writes.len()));
        Some(())
    }
}

// SREV di un AR9271 1.1: formato lungo, versione 0x140 << 12, revisione 1.
const SREV: u32 = 0x140 << 12 | 0x100 | 0xFF;

#[test]
fn identita_accensione_eeprom() {
    for swap in [false, true] {
        let mut c = Chip::new(SREV, swap);
        let i = attendi(init(&mut c)).unwrap();
        assert_eq!((i.version, i.revision, i.mac, i.reg_domain, i.tx_gain_high, i.rx_mask), (0x140, 1, [0, 0x22, 0x33, 0x44, 0x55, 0x66], 0x37, false, 1));
        // Reset: forza sveglia, RTC giù e su, reset caldo del MAC e uscita.
        assert_eq!(&c.writes[..5], &[(0x704c, 3), (0x4000, 1), (0x7040, 0), (0x4000, 0), (0x7040, 1)]);
        assert!(c.writes.ends_with(&[(0x7000, 1), (0x7000, 0), (0x4000, 0)]));
    }
}

#[test]
fn altro_chip_o_rtc_spento() {
    assert_eq!(attendi(init(&mut Chip::new(0x80 << 12 | 0xFF, false))), Err(HwError::NotAr9271(0x80, 0)));
    let mut c = Chip::new(SREV, false);
    c.eeprom[0] = 0x1234;
    assert_eq!(attendi(init(&mut c)), Err(HwError::Eeprom(0x1234)));
    // Somma di controllo sbagliata: rifiutata.
    let mut c = Chip::new(SREV, false);
    c.eeprom[64 + 20] ^= 1;
    assert!(matches!(attendi(init(&mut c)), Err(HwError::Eeprom(_))));
    // RTC che non si accende: errore, non attesa infinita.
    struct Dead(Chip);
    impl Regs for Dead {
        async fn read(&mut self, r: u32) -> Option<u32> {
            if r == 0x7044 { Some(0) } else { self.0.read(r).await }
        }
        async fn write(&mut self, w: &[(u32, u32)]) -> Option<()> {
            self.0.write(w).await
        }
        async fn delay_us(&mut self, _: u32) {}
    }
    assert_eq!(attendi(init(&mut Dead(Chip::new(SREV, false)))), Err(HwError::Timeout(0x7044)));
}

#[test]
fn tabelle_iniziali() {
    let mut c = Chip::new(SREV, false);
    c.eeprom[64 + 15] = 0x0100; // txGainType = alta potenza
    c.eeprom = seal(c.eeprom.clone(), false);
    assert!(attendi(init(&mut c)).unwrap().tx_gain_high);
    let w: Vec<_> = ini_writes(false, false).collect();
    // 3 di preparazione + 303 modo + 33 guadagno + 325 comuni (righe delle tabelle di ath9k).
    assert_eq!(w.len(), 3 + 303 + 33 + 325);
    assert_eq!(w[3], (0x1030, 0x160)); // prima riga del modo, colonna 2G HT20
    assert_eq!(ini_writes(true, false).nth(3), Some((0x1030, 0x2c0)));
    c.writes.clear();
    assert_eq!(attendi(write_all(&mut c, w.into_iter())), Ok(664));
    assert_eq!(c.writes.len(), 664);
    // ANI: CCK_DETECT tiene i bit letti fuori dalla soglia.
    c.regs.insert(0xa208, 0xffff_ffc0);
    attendi(ani_writes(&mut c, false)).unwrap();
    assert_eq!(c.regs[&0xa208] & !0x3F, 0xffff_ffc0);
}

#[test]
fn reset_sul_canale_6() {
    let mut c = Chip::new(SREV, false);
    let info = attendi(init(&mut c)).unwrap();
    assert_eq!((info.rx_mask, info.tx_mask), (1, 1));
    c.regs.insert(0x7044, 0x2);
    c.writes.clear();
    let s = attendi(reset::start(&mut c, &info, reset::Chan { mhz: 2437, ht40: None }, true)).unwrap();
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
    attendi(reset::start(&mut c, &info, reset::Chan { mhz: 2437, ht40: Some(true) }, false)).unwrap();
    assert_eq!(c.regs[&0x9804], 0x3c0 | 0x14);
}

/// Valori attesi presi eseguendo le funzioni C originali di ath9k (`ar5008_hw_cmn_spur_mitigate`,
/// `ath9k_hw_get_delta_slope_vals`) con registri finti.
#[test]
fn sintonia_pendenza_spurie() {
    let mut c = Chip::new(SREV, false);
    let mut info = attendi(init(&mut c)).unwrap();
    let ch6 = reset::Chan { mhz: 2437, ht40: None };
    let s = attendi(reset::start(&mut c, &info, ch6, true)).unwrap();
    // Spuria a +3 MHz dal canale 6: (2440 - 2300) × 10.
    info.eep.bytes[100..102].copy_from_slice(&1400u16.to_le_bytes());
    info.eep.bytes[104..106].copy_from_slice(&0x8000u16.to_le_bytes());
    attendi(reset::tune(&mut c, &info, ch6, s)).unwrap();
    assert_eq!(c.regs[&0x9814] >> 13, 0x540a << 4 | 3);
    assert_eq!(c.regs[&0x99d0] & 0x7_FFFF, 0x4ba2 << 4 | 3);
    for (r, v) in [(0x9980, 0), (0xa3b0, 0x300), (0x99d4, 0x300), (0x9988, 0x50000), (0xa3b8, 0x50000), (0x9908, 0)] {
        assert_eq!(c.regs[&r], v, "registro {:x}", r);
    }
    // Spuria a -5 MHz.
    info.eep.bytes[100..102].copy_from_slice(&1320u16.to_le_bytes());
    attendi(reset::tune(&mut c, &info, ch6, s)).unwrap();
    for (r, v) in [(0x9984, 0x4000), (0x999c, 0x4000), (0x9908, 0x5000_0000), (0xa3a8, 0x5000_0000), (0x9988, 0), (0xa3b0, 0)] {
        assert_eq!(c.regs[&r], v, "registro {:x}", r);
    }
    // Sintetizzatore: modo 2,4 GHz frazionario, 2437 × 2^16 / 15; MAC nell'indirizzo della stazione.
    assert_eq!(c.regs[&0x9874], 1 << 29 | 1 << 28 | 2437 * 0x10000 / 15);
    assert_eq!((c.regs[&0x8000], c.regs[&0x8004] & 0xFFFF), (0x4433_2200, 0x6655));
    // HT40+ sul canale 6: centro a 2447.
    let ht40 = reset::Chan { mhz: 2437, ht40: Some(true) };
    attendi(reset::tune(&mut c, &info, ht40, s)).unwrap();
    assert_eq!(c.regs[&0x9814] >> 13, 0x53b2 << 4 | 3);
    assert_eq!(c.regs[&0x99d0] & 0x7_FFFF, 0x4b53 << 4 | 3);
}

#[test]
fn valori_della_scheda() {
    let mut c = Chip::new(SREV, false);
    // Modale versione 2, OB 5/3/2, DB1 4, DB2 6, attenuazione 20, soglia CCA 28, antenne.
    let h = 64 + 52 / 2;
    c.eeprom[h + 2] = 0x0110; // antCtrlCommon (offset 56)
    c.eeprom[h + 4] = 0x2c << 8; // switchSettling 61 (byte alto della parola a 60)
    c.eeprom[h + 5] = 13 << 8 | 20; // txRxAttenCh 62, rxTxMarginCh 63
    c.eeprom[h + 9] = 28; // thresh62 70
    c.eeprom[h + 12] = 0x35 << 8 | 0x40; // pdGainOverlap 76, ob_0/ob_1 77
    c.eeprom[h + 13] = 0x04; // db1 78
    c.eeprom[h + 18] = 2 << 8 | 0x06; // db2 88, versione modale 89
    c.eeprom[h + 19] = 0x02; // ob_2 90
    c.eeprom = seal(c.eeprom.clone(), false);
    let info = attendi(init(&mut c)).unwrap();
    attendi(reset::board(&mut c, &info, reset::Chan { mhz: 2412, ht40: None })).unwrap();
    assert_eq!(c.regs[&0x9964], 0x0110);
    assert_eq!(c.regs[&0x9844] >> 7 & 0x7F, 0x2c);
    assert_eq!((c.regs[&0x9848] >> 7 & 0x7F, c.regs[&0x9848] >> 14 & 0x7F), (20, 13));
    assert_eq!(c.regs[&0x9864] >> 12 & 0xFF, 28);
    let rf3 = c.regs[&0x7828];
    assert_eq!((rf3 >> 18 & 7, rf3 >> 15 & 7, rf3 >> 12 & 7, rf3 >> 21 & 7), (5, 3, 2, 4));
    assert_eq!(c.regs[&0x782c] >> 29, 6);
}

/// Frequenze e AID come `ieee80211_channel_to_freq_khz` e `ath9k_hw_write_associd` (C eseguito).
#[test]
fn cambio_di_canale() {
    let f: Vec<u16> = (1..=14).map(chan::mhz).collect();
    assert_eq!(f, [2412, 2417, 2422, 2427, 2432, 2437, 2442, 2447, 2452, 2457, 2462, 2467, 2472, 2484]);
    let mut c = Chip::new(SREV, false);
    let info = attendi(init(&mut c)).unwrap();
    c.regs.insert(0x7044, 0x2);
    c.writes.clear();
    let bss = Some(([0x02, 0x11, 0x22, 0x33, 0x44, 0x55], 0xc123));
    attendi(chan::set(&mut c, &info, chan::chan(11), rx::FILTER_STA, bss)).unwrap();
    // Come `ath9k_htc_set_channel`: firmware fermo, reset, ricezione, modo, interruzioni.
    let ids: Vec<u16> = c.cmds.iter().map(|x| x.0).collect();
    assert_eq!(ids, [4, 0xb, 0xd, 0xc, 0xf, 5]);
    assert_eq!(c.cmds[4].1, [0, 1]);
    assert!(c.cmds[2].2 == 0 && c.cmds[3].2 > 600, "reset tra STOP e START_RECV");
    assert_eq!(c.regs[&0x9874] & 0xFFFFF, 2462 * 0x10000 / 15 & 0xFFFFF);
    assert_eq!((c.regs[&0x8008], c.regs[&0x800c]), (0x33221102, 0x1235544));
    assert_eq!(c.regs[&0x803c], rx::FILTER_STA);
    // Senza firmware il cambio si ferma subito.
    struct NoFw(Chip);
    impl Regs for NoFw {
        async fn read(&mut self, r: u32) -> Option<u32> { self.0.read(r).await }
        async fn write(&mut self, w: &[(u32, u32)]) -> Option<()> { self.0.write(w).await }
        async fn delay_us(&mut self, _: u32) {}
    }
    assert_eq!(attendi(chan::set(&mut NoFw(c), &info, chan::chan(1), 0, None)), Err(HwError::Io));
}

/// Associati: registri come `ath9k_hw_write_associd` e `ath9k_hw_setrxfilter` (C eseguito).
#[test]
fn associazione_nel_mac() {
    let mut c = Chip::new(SREV, false);
    c.regs.insert(0x0034, 0x15);
    attendi(chan::join(&mut c, [0x02, 0x11, 0x22, 0x33, 0x44, 0x55], 0xc123)).unwrap();
    let r = |a| c.regs[&a];
    assert_eq!((r(0x8008), r(0x800c), r(0x803c), r(0x810c), r(0x0034)), (0x33221102, 0x1235544, 0x207, 0, 5));
}
