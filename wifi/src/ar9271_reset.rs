//! Reset della radio su un canale (`ath9k_hw_reset` di ath9k, `hw.c`, per l'AR9271 su USB):
//! sveglia, reset del chip e PLL, tabelle iniziali e registri del canale. Valori da `reg.h`,
//! `phy.h`, `ar5008_phy.c`, `ar9002_phy.c` (ISC, vedi l'intestazione di `ar9271.rs`).
//! Passi ancora da portare, in ordine: calibrazione, ricezione.

use super::{set_reset, HwError, Info, Regs, RTC_FORCE_WAKE, RTC_STATUS, RTC_STATUS_ON};

const IO: HwError = HwError::Io;

/// Registri usati qui (nomi di ath9k).
const STA_ID1: u32 = 0x8004;
const STA_ID1_PWR_SAV: u32 = 0x4_0000;
const DEF_ANTENNA: u32 = 0x8058;
const Q_TXE: u32 = 0x0840;
const CR: u32 = 0x0008;
const CR_RXE: u32 = 0x4;
const PHY_ACTIVE: u32 = 0x981c;
const RESET_POWER_DOWN_CONTROL: u32 = 0x50044;
const RADIO_RF_RST: u32 = 0x20;
const GATE_MAC_CTL: u32 = 0x4000;
const RTC_PLL_CONTROL: u32 = 0x7014;
const RTC_SLEEP_CLK: u32 = 0x7048;
const GPIO_INPUT_EN_VAL: u32 = 0x4054;
const GPIO_JTAG_DISABLE: u32 = 0x2_0000;
const DIAG_SW: u32 = 0x8048;
/// `AR_DIAG_RX_DIS | AR_DIAG_RX_ABORT`: ricezione ferma finché il MAC non la riapre.
const DIAG_RX_OFF: u32 = 0x0200_0020;
const PCU_MISC_MODE2: u32 = 0x8344;
const PHY_TURBO: u32 = 0x9804;
const PHY_MODE: u32 = 0xa200;

/// Canale: frequenza del primario in MHz (2412..2484); a 40 MHz `Some(true)` = secondario sopra (HT40+).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chan {
    pub mhz: u16,
    pub ht40: Option<bool>,
}

/// Lettura, modifica, scrittura: bit `set` accesi e `clr` spenti.
pub(super) async fn rmw<R: Regs>(r: &mut R, reg: u32, set: u32, clr: u32) -> Result<(), HwError> {
    let v = r.read(reg).await.ok_or(IO)?;
    r.write(&[(reg, (v & !clr) | set)]).await.ok_or(IO)
}

/// Chip sveglio (`ath9k_hw_set_power_awake`): forza la veglia finché l'RTC dice acceso.
async fn awake<R: Regs>(r: &mut R) -> Result<(), HwError> {
    if r.read(RTC_STATUS).await.ok_or(IO)? & 0xF == 1 {
        super::power_on(r).await?;
        pll(r).await?;
    }
    rmw(r, RTC_FORCE_WAKE.0, 1, 0).await?;
    r.delay_us(50).await;
    for _ in 0..200 {
        if r.read(RTC_STATUS).await.ok_or(IO)? & 0xF == RTC_STATUS_ON {
            return rmw(r, STA_ID1, 0, STA_ID1_PWR_SAV).await;
        }
        r.delay_us(50).await;
        rmw(r, RTC_FORCE_WAKE.0, 1, 0).await?;
    }
    Err(HwError::Timeout(RTC_STATUS))
}

/// PLL a 2,4 GHz (`ar9002_hw_compute_pll_control`: refdiv 5, div 0x2c) e clock del core a
/// 117 MHz (`ath9k_hw_init_pll`).
async fn pll<R: Regs>(r: &mut R) -> Result<(), HwError> {
    r.write(&[(RTC_PLL_CONTROL, 5 << 10 | 0x2c)]).await.ok_or(IO)?;
    r.delay_us(500).await;
    r.write(&[(0x50040, 0x304)]).await.ok_or(IO)?;
    r.delay_us(100).await;
    r.write(&[(RTC_SLEEP_CLK, 2)]).await.ok_or(IO)
}

/// Quel che il reset salva per i passi dopo (`ath9k_hw_reset_opmode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    pub def_antenna: u32,
    pub sta_id1_11b: u32,
    /// LED: modo, associazione, lampeggio (`AR_CFG_LED`).
    pub led: u32,
}

/// Prima metà di `ath9k_hw_reset`: fino alle tabelle e al modo RF. `first` = primo reset dopo
/// l'avvio del firmware (`htc_reset_init`): la radio passa per il suo reset dedicato.
pub async fn start<R: Regs>(r: &mut R, info: &Info, chan: Chan, first: bool) -> Result<Saved, HwError> {
    awake(r).await?;
    let def_antenna = r.read(DEF_ANTENNA).await.ok_or(IO)?.max(1);
    let sta_id1_11b = r.read(STA_ID1).await.ok_or(IO)? & 0x0200_0000;
    let led = r.read(0x1f04).await.ok_or(IO)? & 0xff8;
    r.write(&[(PHY_ACTIVE, 0)]).await.ok_or(IO)?;
    if first {
        r.write(&[(RESET_POWER_DOWN_CONTROL, RADIO_RF_RST)]).await.ok_or(IO)?;
        r.delay_us(50).await;
    }
    // Reset freddo se c'era traffico in corso (`ath9k_hw_chip_reset`).
    let busy = r.read(Q_TXE).await.ok_or(IO)? != 0 || r.read(CR).await.ok_or(IO)? & CR_RXE != 0;
    set_reset(r, busy).await?;
    awake(r).await?;
    pll(r).await?;
    if first {
        r.write(&[(RESET_POWER_DOWN_CONTROL, GATE_MAC_CTL)]).await.ok_or(IO)?;
        r.delay_us(50).await;
    }
    rmw(r, GPIO_INPUT_EN_VAL, GPIO_JTAG_DISABLE, 0).await?;
    // `ar5008_hw_process_ini`: tabelle, poi override, registri del canale, catene.
    let ht40 = chan.ht40.is_some();
    super::write_all(r, super::ini_writes(ht40, info.tx_gain_high)).await?;
    rmw(r, DIAG_SW, DIAG_RX_OFF, 0).await?;
    // Ricerca multicast per chiave spenta (`AR_ADHOC_MCAST_KEYID_ENABLE`), CFP ignorato.
    rmw(r, PCU_MISC_MODE2, 0x80, 0x40).await?;
    let dac_fifo = r.read(PHY_TURBO).await.ok_or(IO)? & 0x800;
    // HT, GI corto a 40, LTF singolo, Walsh; a 40 MHz banda dinamica e lato del primario.
    let mut phy = 0x40 | 0x80 | 0x200 | 0x100 | dac_fifo;
    if let Some(above) = chan.ht40 {
        phy |= 0x4 | if above { 0x10 } else { 0 };
    }
    r.write(&[
        (PHY_TURBO, phy),
        (0x8318, ht40 as u32), // AR_2040_MODE: RX clear unito a 40 MHz
        (0x0064, 25 << 16),    // AR_GTXTO
        (0x006c, 0xF << 16),   // AR_CST
        (0x99a4, info.rx_mask as u32),
        (0xa39c, info.rx_mask as u32),
        (0x832c, info.tx_mask as u32),
    ]).await
    .ok_or(IO)?;
    super::power::set(r, &info.eep, chan).await?;
    // `ar5008_hw_set_rfmode`: 2,4 GHz dinamico (CCK e OFDM).
    r.write(&[(PHY_MODE, 0x4)]).await.ok_or(IO)?;
    Ok(Saved { def_antenna, sta_id1_11b, led })
}

/// Centro del sintetizzatore: il primario, o a metà tra primario e secondario a 40 MHz
/// (`ath9k_hw_get_channel_centers`, spostamento di 10 MHz).
pub fn synth_center(c: Chan) -> u32 {
    match c.ht40 {
        None => c.mhz as u32,
        Some(true) => c.mhz as u32 + 10,
        Some(false) => c.mhz as u32 - 10,
    }
}

/// Mantissa ed esponente della pendenza (`ath9k_hw_get_delta_slope_vals`, aritmetica a 32 bit
/// senza segno come in C).
fn slope(coef: u32) -> (u32, u32) {
    let top = (1..32u32).rev().find(|&e| (coef >> e) & 1 != 0).unwrap_or(0);
    let exp = 14u32.wrapping_sub(top.wrapping_sub(24));
    let man = coef.wrapping_add(1u32.wrapping_shl(24u32.wrapping_sub(exp).wrapping_sub(1)));
    (man.wrapping_shr(24u32.wrapping_sub(exp)), exp.wrapping_sub(16))
}

/// Campo `mask` (spostamento `s`) di `reg` a `v` (`REG_RMW_FIELD`).
async fn field<R: Regs>(r: &mut R, reg: u32, mask: u32, s: u32, v: u32) -> Result<(), HwError> {
    rmw(r, reg, (v << s) & mask, mask).await
}

/// Pendenza per l'OFDM (`ar5008_hw_set_delta_slope`), anche per il GI corto (coefficiente × 0,9).
async fn delta_slope<R: Regs>(r: &mut R, c: Chan) -> Result<(), HwError> {
    let coef = 0x6400_0000 / synth_center(c);
    let (m, e) = slope(coef);
    field(r, 0x9814, 0xFFFE_0000, 17, m).await?;
    field(r, 0x9814, 0x0001_E000, 13, e).await?;
    let (m, e) = slope(9 * coef / 10);
    field(r, 0x99d0, 0x0007_FFF0, 4, m).await?;
    field(r, 0x99d0, 0xF, 0, e).await
}

/// Spurie della scheda (`ar9002_hw_spur_mitigate`): la prima frequenza spuria dell'EEPROM
/// vicina al canale accende i filtri; nessuna = solo il mux CCK spento.
async fn spur<R: Regs>(r: &mut R, info: &Info, c: Chan) -> Result<(), HwError> {
    let freq = synth_center(c) as i32;
    let bound = if c.ht40.is_some() { 19 } else { 10 };
    // `spurChans` a 100 nell'EEPROM: 5 voci da 4 byte (frequenza ×10 da 2300 MHz, poi limiti).
    let bb = (0..5)
        .map(|i| info.eep.u16(100 + 4 * i))
        .take_while(|&f| f != 0x8000)
        .map(|f| f as i32 / 10 + 2300 - freq)
        .find(|d| -bound < *d && *d < bound);
    rmw(r, 0xa22c, 0, 0x40).await?;
    let Some(bb) = bb else { return Ok(()) };
    let bin = bb * 320;
    rmw(r, 0x9920, 0xF000_0000, 0).await?;
    r.write(&[(0x994c, 0xFF << 18 | 0x2_0000 | 0xFF << 9 | 0x100 | 40)]).await.ok_or(IO)?;
    let (sd, off) = match c.ht40 {
        Some(_) if bb < 0 => (1, bb + 10),
        Some(_) => (0, bb - 10),
        None => (0, bb),
    };
    let phase = (bb * if c.ht40.is_some() { 262144 } else { 524288 } / 10) as u32 & 0xF_FFFF;
    let freq_sd = ((off * 2048) / 44) as u32 & 0x3ff;
    r.write(&[(0x99a0, 0x4000_0000 | (freq_sd << 20) & 0x3FF0_0000 | phase), (0x99c0, sd << 28)]).await.ok_or(IO)?;
    cmn_spur(r, bin).await
}

/// Maschere di pilota, canale e Viterbi intorno alla spuria (`ar5008_hw_cmn_spur_mitigate`,
/// indici compresi quelli ripetuti dell'originale).
async fn cmn_spur<R: Regs>(r: &mut R, bin: i32) -> Result<(), HwError> {
    let (mut w, mut n) = ([(0u32, 0u32); 24], 0);
    let mut push = |x: (u32, u32)| {
        w[n] = x;
        n += 1;
    };
    let (pilot, chans) = ([0x9980, 0x9984, 0xa3b0, 0xa3b4], [0x9998, 0x999c, 0x99d4, 0x99d8]);
    let (mut cur, upper, lower) = (-6000, bin + 100, bin - 100);
    for i in 0..4 {
        let mut mask = 0u32;
        for bp in 0..30 {
            if cur > lower && cur < upper {
                mask |= 1 << bp;
            }
            cur += 100;
        }
        cur += [0, 100, 0, 0][i];
        push((pilot[i], mask));
        push((chans[i], mask));
    }
    let (mut m, mut p) = ([0u32; 123], [0u32; 123]);
    let (mut vit, upper, lower) = (6100, bin + 120, bin - 120);
    for _ in 0..123 {
        if vit > lower && vit < upper {
            let amt = ((vit - bin).abs() < 75) as u32;
            if vit < 0 { m[(vit / 100).unsigned_abs() as usize] = amt } else { p[(vit / 100) as usize] = amt }
        }
        vit -= 100;
    }
    // Ogni maschera: (indice, spostamento) come nell'originale.
    let pack = |a: &[u32; 123], idx: &[(usize, u32)]| idx.iter().fold(0, |t, &(i, s)| t | a[i].checked_shl(s).unwrap_or(0));
    let seq = |from: usize, to: usize, top: u32| -> [(usize, u32); 16] {
        core::array::from_fn(|k| if from + k <= to { (from + k, top - 2 * k as u32) } else { (0, 32) })
    };
    let m1 = pack(&m, &seq(46, 61, 30));
    let m2 = pack(&m, &[(31, 28), (32, 26), (33, 24), (34, 22), (35, 20), (36, 18), (37, 16), (48, 14), (39, 12), (40, 10), (41, 8), (42, 6), (43, 4), (44, 2), (45, 0)]);
    let m3 = pack(&m, &[(16, 30), (16, 28), (18, 26), (18, 24), (20, 22), (20, 20), (22, 18), (22, 16), (24, 14), (24, 12), (25, 10), (26, 8), (27, 6), (28, 4), (29, 2), (30, 0)]);
    let m4 = pack(&m, &seq(0, 15, 30));
    let rev = |hi: usize, n: usize, top: u32| -> [(usize, u32); 16] {
        core::array::from_fn(|k| if k < n { (hi - k, top - 2 * k as u32) } else { (0, 32) })
    };
    let p1 = pack(&p, &rev(15, 15, 28));
    let p2 = pack(&p, &rev(30, 15, 28));
    let p3 = pack(&p, &rev(45, 15, 28));
    let p4 = pack(&p, &rev(61, 16, 30));
    for (a, b, v) in [(0x9900, 0xa3a0, m1), (0x9904, 0xa3a4, m2), (0x9908, 0xa3a8, m3), (0x990c, 0xa3ac, m4), (0x9988, 0xa3b8, p1), (0x998c, 0xa3bc, p2), (0x9990, 0xa3c0, p3), (0x9994, 0xa3c4, p4)] {
        push((a, v));
        push((b, v));
    }
    r.write(&w).await.ok_or(IO)
}

/// Sintonia, dopo `start` (in `ath9k_hw_reset`: MFP, pendenza, spurie, valori della scheda,
/// modo stazione, sintetizzatore, poi i registri del MAC in `pcu` e la calibrazione in
/// `cal`). Modo stazione senza BSSID: indirizzo nostro, maschera piena, AID 0.
pub async fn tune<R: Regs>(r: &mut R, info: &Info, c: Chan, s: Saved) -> Result<(), HwError> {
    // `ath9k_hw_init_mfp`: Retry, PwrMgt e MoreData a 0 nell'AAD CCMP dei frame di gestione.
    field(r, 0x8060, 0xFFFF_0000, 16, 0xc7ff).await?;
    delta_slope(r, c).await?;
    spur(r, info, c).await?;
    board(r, info, c).await?;
    // `ath9k_hw_reset_opmode`: RTS di base, MIC, ricerca chiavi multicast; i 16 bit bassi sono
    // la parte alta del MAC.
    rmw(r, STA_ID1, s.sta_id1_11b | 0x0080_0000 | 0x0800_0000 | 0x8000_0000, !0xFFFF).await?;
    let m = info.mac;
    let hi = r.read(STA_ID1).await.ok_or(IO)? & !0xFFFF;
    r.write(&[
        (0x8000, u32::from_le_bytes([m[0], m[1], m[2], m[3]])),
        (STA_ID1, hi | u16::from_le_bytes([m[4], m[5]]) as u32),
        (0x80e0, 0xFFFF_FFFF), // AR_BSSMSKL
        (0x80e4, 0xFFFF),      // AR_BSSMSKU
        (DEF_ANTENNA, s.def_antenna),
        (0x8008, 0), // AR_BSS_ID0
        (0x800c, 0), // AR_BSS_ID1 con AID 0
        (0x0080, !0), // AR_ISR: tutto pulito
        (0x8018, 0x700), // AR_RSSI_THR
    ]).await
    .ok_or(IO)?;
    // Stazione: niente indicazione AP/ad hoc, ricerca chiavi attiva.
    rmw(r, 0x0014, 0, 0x20).await?;
    rmw(r, STA_ID1, 0x1000_0000, 0x3_0000).await?;
    synth(r, c).await?;
    super::pcu::setup(r, c).await?;
    super::cal::init(r, c, s.led).await
}

/// Sintetizzatore a 2,4 GHz in modo frazionario (`ar9002_hw_set_channel`): canale =
/// freq × 2^16 / 15; canale 14 (2484) con lo spettro giapponese del CCK.
async fn synth<R: Regs>(r: &mut R, c: Chan) -> Result<(), HwError> {
    let f = synth_center(c);
    let keep = r.read(0x9874).await.ok_or(IO)? & 0xC000_0000;
    let txctl = r.read(0xa204).await.ok_or(IO)?;
    r.write(&[(0xa204, if f == 2484 { txctl | 0x10 } else { txctl & !0x10 })]).await.ok_or(IO)?;
    r.write(&[(0x9874, keep | 1 << 29 | 1 << 28 | f * 0x10000 / 15)]).await.ok_or(IO)
}

/// Valori della scheda dall'EEPROM (`ath9k_hw_4k_set_board_values` per l'AR9271): antenne,
/// guadagni e attenuazioni, polarizzazione dell'amplificatore (OB/DB), tempi di commutazione,
/// soglie CCA, scala della banda base.
pub async fn board<R: Regs>(r: &mut R, info: &Info, c: Chan) -> Result<(), HwError> {
    let e = &info.eep;
    let b = |o: usize| e.u8(o) as u32;
    let minor = e.u16(4) & 0xFFF;
    r.write(&[(0x9964, e.u32(56))]).await.ok_or(IO)?; // AR_PHY_SWITCH_COM
    // `ath9k_hw_4k_set_gain`, catena unica.
    rmw(r, 0x9960, e.u32(52), 0).await?;
    rmw(r, 0x9920, (b(74) << 5) & 0x7E0 | b(75) & 0x1F, 0x7FF).await?;
    let mut atten = 23;
    if minor >= 3 {
        atten = b(62);
        for g in [0xa20c, 0xa20c + 0x1000] {
            field(r, g, 0x0001_F000, 12, b(84)).await?;
            field(r, g, 0x3F, 0, b(83)).await?;
            field(r, g, 0x003E_0000, 17, b(87)).await?;
            field(r, g, 0xFC0, 6, b(86)).await?;
        }
    }
    for g in [0x9848, 0x9848 + 0x1000] {
        field(r, g, 0x3F80, 7, atten).await?;
        field(r, g, 0x001F_C000, 14, b(63)).await?;
    }
    // Diversità d'antenna (modale versione >= 3).
    let modal = b(89);
    if modal >= 3 {
        let (c1, c2) = (b(91) >> 4, b(93) >> 4);
        let v = r.read(0x99ac).await.ok_or(IO)? & !0x7F00_0000;
        let v = v | (c1 << 24) & 0x0100_0000 | (c2 << 25) & 0x0600_0000 | (c2 >> 2 << 27) & 0x1800_0000;
        let v = v | (c1 >> 1 << 29) & 0x2000_0000 | (c1 >> 2 << 30) & 0x4000_0000;
        r.write(&[(0x99ac, v)]).await.ok_or(IO)?;
        field(r, 0xa208, 0x2000, 13, c1 >> 3).await?;
    }
    // OB e DB: nibble bassi e alti dei byte 77/78/88/90/92.
    let lo = |o: usize| b(o) & 0xF;
    let (ob, db1, db2) = match modal {
        0 => ([lo(77); 3], lo(78), lo(78)),
        1 => ([lo(77), b(77) >> 4, b(77) >> 4], lo(78), lo(88)),
        _ => ([lo(77), b(77) >> 4, lo(90)], lo(78), lo(88)),
    };
    field(r, 0x7828, 0x001C_0000, 18, ob[0]).await?;
    field(r, 0x7828, 0x0003_8000, 15, ob[1]).await?;
    field(r, 0x7828, 0x7000, 12, ob[2]).await?;
    field(r, 0x7828, 0x00E0_0000, 21, db1).await?;
    field(r, 0x782c, 0xE000_0000, 29, db2).await?;
    // Tempi: commutazione, ADC, amplificatore esterno, RX dopo TX, soglia CCA.
    field(r, 0x9844, 0x3F80, 7, b(61)).await?;
    field(r, 0x9850, 0xFF, 0, b(64)).await?;
    rmw(r, 0x9834, b(67) << 16 | b(67) << 24 | b(69) | b(69) << 8, 0).await?;
    field(r, 0x9828, 0x00FF_0000, 16, b(68)).await?;
    field(r, 0x9864, 0x000F_F000, 12, b(70)).await?;
    field(r, 0x99b8, 0xFF, 0, b(70)).await?;
    if minor >= 2 {
        field(r, 0x9824, 0xFF, 0, b(80)).await?;
        field(r, 0x9824, 0xFF00, 8, b(81)).await?;
    }
    if minor >= 3 && c.ht40.is_some() {
        field(r, 0x9844, 0x3F80, 7, b(85)).await?;
    }
    // Scala della banda base (solo guadagno TX normale).
    let scale = b(98) & 0x1F;
    if b(31) == 0 && scale != 0 {
        let six = 1 | 1 << 5 | 1 << 10 | 1 << 15 | 1 << 20 | 1 << 25;
        for reg in [0xa278, 0xa394, 0xa3dc] {
            rmw(r, reg, six * scale, six * 0x1F).await?;
        }
        let m = 1 | 1 << 5 | 1 << 15;
        rmw(r, 0xa27c, m * scale, m * 0x1F).await?;
        let m = 1 | 1 << 5;
        for reg in [0xa398, 0xa3e0] {
            rmw(r, reg, m * scale, m * 0x1F).await?;
        }
    }
    Ok(())
}
