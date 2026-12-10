//! Reset della radio su un canale (`ath9k_hw_reset` di ath9k, `hw.c`, per l'AR9271 su USB):
//! sveglia, reset del chip e PLL, tabelle iniziali e registri del canale. Valori da `reg.h`,
//! `phy.h`, `ar5008_phy.c`, `ar9002_phy.c` (ISC, vedi l'intestazione di `ar9271.rs`).
//! Passi ancora da portare, in ordine: potenza TX, sintonia, valori della scheda, calibrazione.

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
pub(super) fn rmw<R: Regs>(r: &mut R, reg: u32, set: u32, clr: u32) -> Result<(), HwError> {
    let v = r.read(reg).ok_or(IO)?;
    r.write(&[(reg, (v & !clr) | set)]).ok_or(IO)
}

/// Chip sveglio (`ath9k_hw_set_power_awake`): forza la veglia finché l'RTC dice acceso.
fn awake<R: Regs>(r: &mut R) -> Result<(), HwError> {
    if r.read(RTC_STATUS).ok_or(IO)? & 0xF == 1 {
        super::power_on(r)?;
        pll(r)?;
    }
    rmw(r, RTC_FORCE_WAKE.0, 1, 0)?;
    r.delay_us(50);
    for _ in 0..200 {
        if r.read(RTC_STATUS).ok_or(IO)? & 0xF == RTC_STATUS_ON {
            return rmw(r, STA_ID1, 0, STA_ID1_PWR_SAV);
        }
        r.delay_us(50);
        rmw(r, RTC_FORCE_WAKE.0, 1, 0)?;
    }
    Err(HwError::Timeout(RTC_STATUS))
}

/// PLL a 2,4 GHz (`ar9002_hw_compute_pll_control`: refdiv 5, div 0x2c) e clock del core a
/// 117 MHz (`ath9k_hw_init_pll`).
fn pll<R: Regs>(r: &mut R) -> Result<(), HwError> {
    r.write(&[(RTC_PLL_CONTROL, 5 << 10 | 0x2c)]).ok_or(IO)?;
    r.delay_us(500);
    r.write(&[(0x50040, 0x304)]).ok_or(IO)?;
    r.delay_us(100);
    r.write(&[(RTC_SLEEP_CLK, 2)]).ok_or(IO)
}

/// Quel che il reset salva per i passi dopo (`ath9k_hw_reset_opmode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    pub def_antenna: u32,
    pub sta_id1_11b: u32,
}

/// Prima metà di `ath9k_hw_reset`: fino alle tabelle e al modo RF. `first` = primo reset dopo
/// l'avvio del firmware (`htc_reset_init`): la radio passa per il suo reset dedicato.
pub fn start<R: Regs>(r: &mut R, info: &Info, chan: Chan, first: bool) -> Result<Saved, HwError> {
    awake(r)?;
    let def_antenna = r.read(DEF_ANTENNA).ok_or(IO)?.max(1);
    let sta_id1_11b = r.read(STA_ID1).ok_or(IO)? & 0x0200_0000;
    r.write(&[(PHY_ACTIVE, 0)]).ok_or(IO)?;
    if first {
        r.write(&[(RESET_POWER_DOWN_CONTROL, RADIO_RF_RST)]).ok_or(IO)?;
        r.delay_us(50);
    }
    // Reset freddo se c'era traffico in corso (`ath9k_hw_chip_reset`).
    let busy = r.read(Q_TXE).ok_or(IO)? != 0 || r.read(CR).ok_or(IO)? & CR_RXE != 0;
    set_reset(r, busy)?;
    awake(r)?;
    pll(r)?;
    if first {
        r.write(&[(RESET_POWER_DOWN_CONTROL, GATE_MAC_CTL)]).ok_or(IO)?;
        r.delay_us(50);
    }
    rmw(r, GPIO_INPUT_EN_VAL, GPIO_JTAG_DISABLE, 0)?;
    // `ar5008_hw_process_ini`: tabelle, poi override, registri del canale, catene.
    let ht40 = chan.ht40.is_some();
    super::write_all(r, super::ini_writes(ht40, info.tx_gain_high))?;
    rmw(r, DIAG_SW, DIAG_RX_OFF, 0)?;
    // Ricerca multicast per chiave spenta (`AR_ADHOC_MCAST_KEYID_ENABLE`), CFP ignorato.
    rmw(r, PCU_MISC_MODE2, 0x80, 0x40)?;
    let dac_fifo = r.read(PHY_TURBO).ok_or(IO)? & 0x800;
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
        // `ar5008_hw_set_rfmode`: 2,4 GHz dinamico (CCK e OFDM).
        (PHY_MODE, 0x4),
    ])
    .ok_or(IO)?;
    Ok(Saved { def_antenna, sta_id1_11b })
}
