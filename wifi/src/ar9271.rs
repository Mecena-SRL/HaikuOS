//! Accensione della radio AR9271: identità del chip, reset all'accensione, EEPROM (MAC e
//! dominio regolatorio). Registri e sequenze da Linux ath9k (licenza ISC, Atheros): `hw.c`
//! (`ath9k_hw_read_revisions`, `ath9k_hw_set_reset_power_on`, `ath9k_hw_set_reset`), `reg.h`,
//! `eeprom.h`, `htc_drv_init.c` (`ath_usb_eeprom_read`). Sorgente: Ubuntu linux-source 6.8.0.
//! Sans-io: il driver dà l'accesso ai registri (`Regs`, via WMI) e i ritardi.
//!
//! Valori da ath9k: Copyright (c) 2008-2011 Atheros Communications Inc. Permission to use, copy,
//! modify, and/or distribute this software for any purpose with or without fee is hereby granted,
//! provided that the above copyright notice and this permission notice appear in all copies.
//! THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES (testo ISC completo
//! in docs/linux-sources.md).

const SREV: u32 = 0x4020;
const RC: u32 = 0x4000;
const RC_AHB: u32 = 0x1;
const RC_HOSTIF: u32 = 0x100;
const INTR_SYNC_CAUSE: u32 = 0x4028;
const INTR_SYNC_ENABLE: u32 = 0x402c;
/// `AR_INTR_SYNC_LOCAL_TIMEOUT | AR_INTR_SYNC_RADM_CPL_TIMEOUT`.
const SYNC_TIMEOUTS: u32 = 0x3000;
const RTC_RC: u32 = 0x7000;
const RTC_RESET: u32 = 0x7040;
const RTC_STATUS: u32 = 0x7044;
const RTC_STATUS_ON: u32 = 0x2;
/// `AR_RTC_FORCE_WAKE_EN | AR_RTC_FORCE_WAKE_ON_INT`.
const RTC_FORCE_WAKE: (u32, u32) = (0x704c, 0x3);
const EEPROM: u32 = 0x2000;
const EEPROM_STATUS: u32 = 0x407c;
/// `AR_EEPROM_STATUS_DATA_BUSY | AR_EEPROM_STATUS_DATA_PROT_ACCESS`.
const EEPROM_BUSY: u32 = 0x5_0000;
const EEPROM_MAGIC: u16 = 0xa55a;
/// Inizio dell'EEPROM "4k" in parole (`AR5416_EEP4K_START_LOC`).
const EEP4K: u32 = 64;
/// `AR_SREV_VERSION_9271`.
pub const VERSION_9271: u16 = 0x140;

/// Accesso ai registri del chip (sulla chiavetta: comandi WMI) e attesa. Ogni accesso si può sospendere: chi
/// guida il chip intanto fa altro.
#[allow(async_fn_in_trait)] // un thread solo: i futuri non passano da un core all'altro
pub trait Regs {
    async fn read(&mut self, reg: u32) -> Option<u32>;
    async fn write(&mut self, w: &[(u32, u32)]) -> Option<()>;
    async fn delay_us(&mut self, us: u32);
    /// Comando WMI al firmware (risposta attesa, non letta). Chi non ha firmware: `None`.
    async fn wmi(&mut self, _cmd: u16, _body: &[u8]) -> Option<()> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HwError {
    /// Il registro non risponde (comando WMI perso).
    Io,
    /// Chip diverso dall'AR9271: (versione, revisione).
    NotAr9271(u16, u8),
    /// Il registro non arriva al valore atteso entro il tempo (`AH_WAIT_TIMEOUT`, 100 ms).
    Timeout(u32),
    /// EEPROM senza la firma 0xa55a.
    Eeprom(u16),
}

/// Attende `reg & mask == val`, come `ath9k_hw_wait` (passi da 10 µs, 100 ms).
async fn wait<R: Regs>(r: &mut R, reg: u32, mask: u32, val: u32) -> Result<(), HwError> {
    for _ in 0..10_000 {
        if r.read(reg).await.ok_or(HwError::Io)? & mask == val {
            return Ok(());
        }
        r.delay_us(10).await;
    }
    Err(HwError::Timeout(reg))
}

/// Versione e revisione del MAC dal registro SREV (formato lungo quando i bit bassi sono 0xFF).
pub fn revision(srev: u32) -> (u16, u8) {
    if srev & 0xFF == 0xFF {
        // Linux sposta di 12 (`AR_SREV_TYPE2_S`), non di 18: AR9271 = 0x140 così.
        (((srev & 0xFFFC_0000) >> 12) as u16, ((srev & 0xF00) >> 8) as u8)
    } else {
        (((srev & 0xF0) >> 4) as u16, (srev & 0x7) as u8)
    }
}

/// Reset all'accensione e reset caldo del MAC (`ath9k_hw_set_reset_reg(POWER_ON)`).
pub async fn power_on<R: Regs>(r: &mut R) -> Result<(), HwError> {
    let io = HwError::Io;
    r.write(&[RTC_FORCE_WAKE, (RC, RC_AHB), (RTC_RESET, 0)]).await.ok_or(io)?;
    r.delay_us(2).await;
    r.write(&[(RC, 0), (RTC_RESET, 1)]).await.ok_or(io)?;
    wait(r, RTC_STATUS, 0xF, RTC_STATUS_ON).await?;
    set_reset(r, false).await
}

/// Reset del MAC, caldo o freddo (`ath9k_hw_set_reset`): se il bus ha segnalato un timeout, si
/// spengono prima i suoi interrupt.
async fn set_reset<R: Regs>(r: &mut R, cold: bool) -> Result<(), HwError> {
    let io = HwError::Io;
    r.write(&[RTC_FORCE_WAKE]).await.ok_or(io)?;
    if r.read(INTR_SYNC_CAUSE).await.ok_or(io)? & SYNC_TIMEOUTS != 0 {
        r.write(&[(INTR_SYNC_ENABLE, 0), (RC, RC_HOSTIF | RC_AHB)]).await.ok_or(io)?;
    } else {
        r.write(&[(RC, RC_AHB)]).await.ok_or(io)?;
    }
    r.write(&[(RTC_RC, if cold { 3 } else { 1 })]).await.ok_or(io)?;
    r.delay_us(100).await;
    r.write(&[(RTC_RC, 0)]).await.ok_or(io)?;
    wait(r, RTC_RC, 0x3, 0).await?;
    r.write(&[(RC, 0)]).await.ok_or(io)
}

/// Una parola dell'EEPROM: lettura che la avvia, attesa, valore nel registro di stato.
pub async fn eeprom<R: Regs>(r: &mut R, word: u32) -> Result<u16, HwError> {
    r.read(EEPROM + (word << 2)).await.ok_or(HwError::Io)?;
    wait(r, EEPROM_STATUS, EEPROM_BUSY, 0).await?;
    Ok(r.read(EEPROM_STATUS).await.ok_or(HwError::Io)? as u16)
}

/// Byte dell'EEPROM "4k" (`struct ar5416_eeprom_4k`, 376 byte, offset da `eeprom.h`).
pub const EEP4K_SIZE: usize = 376;

/// EEPROM letta: parole già nell'ordine giusto per i campi a byte; quelli a 16 e 32 bit si
/// rigirano se la firma era scambiata (`ath9k_hw_4k_check_eeprom`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eeprom {
    pub bytes: [u8; EEP4K_SIZE],
    pub swap: bool,
}

impl Eeprom {
    pub fn u8(&self, off: usize) -> u8 {
        self.bytes[off]
    }
    pub fn u16(&self, off: usize) -> u16 {
        let v = u16::from_le_bytes([self.bytes[off], self.bytes[off + 1]]);
        if self.swap { v.swap_bytes() } else { v }
    }
    pub fn u32(&self, off: usize) -> u32 {
        let v = u32::from_le_bytes(self.bytes[off..off + 4].try_into().unwrap());
        if self.swap { v.swap_bytes() } else { v }
    }
}

/// Chip ed EEPROM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub version: u16,
    pub revision: u8,
    pub mac: [u8; 6],
    pub reg_domain: u16,
    /// Amplificatore ad alta potenza (`txGainType` 1): sceglie la tabella del guadagno TX.
    pub tx_gain_high: bool,
    /// Catene di ricezione e trasmissione (l'AR9271 ne ha una: 1).
    pub rx_mask: u8,
    pub tx_mask: u8,
    pub eep: Eeprom,
}

/// Identità, accensione ed EEPROM, nell'ordine di `__ath9k_hw_init`.
pub async fn init<R: Regs>(r: &mut R) -> Result<Info, HwError> {
    let (version, revision) = revision(r.read(SREV).await.ok_or(HwError::Io)?);
    if version != VERSION_9271 {
        return Err(HwError::NotAr9271(version, revision));
    }
    power_on(r).await?;
    // Firma: in ordine o coi byte scambiati (EEPROM scritta da una macchina big endian).
    let swap = match eeprom(r, 0).await? {
        EEPROM_MAGIC => false,
        m if m.swap_bytes() == EEPROM_MAGIC => true,
        m => return Err(HwError::Eeprom(m)),
    };
    let mut e = Eeprom { bytes: [0; EEP4K_SIZE], swap };
    // Su USB il firmware risponde con la parola già letta (`ath9k_hw_usb_gen_fill_eeprom`).
    for w in 0..EEP4K_SIZE / 2 {
        let v = r.read(EEPROM + ((EEP4K + w as u32) << 2)).await.ok_or(HwError::Io)? as u16;
        e.bytes[2 * w..2 * w + 2].copy_from_slice(&(if swap { v.swap_bytes() } else { v }).to_le_bytes());
    }
    // Somma XOR delle prime `length` parole = 0xffff; versione maggiore 0xE, minore >= 1.
    let words = (e.u16(0) as usize / 2).min(EEP4K_SIZE / 2);
    let sum = (0..words).fold(0u16, |s, w| s ^ u16::from_le_bytes([e.bytes[2 * w], e.bytes[2 * w + 1]]));
    let ver = e.u16(4);
    if sum != 0xffff || ver >> 12 != 0xE || ver & 0xFFF < 1 {
        return Err(HwError::Eeprom(sum));
    }
    // Intestazione: regDmn[0] a 8, macAddr a 12, rxMask/txMask a 18/19, txGainType a 31.
    let mut mac = [0u8; 6];
    mac.copy_from_slice(&e.bytes[12..18]);
    // Il chip ha una catena sola (`fixup_chainmask`).
    let (rx_mask, tx_mask) = ((e.u8(18) & 1).max(1), (e.u8(19) & 1).max(1));
    Ok(Info { version, revision, mac, reg_domain: e.u16(8), tx_gain_high: e.u8(31) == 1, rx_mask, tx_mask, eep: e })
}

#[path = "ar9271_ini.rs"]
mod ini;
#[path = "ar9271_reset.rs"]
pub mod reset;
#[path = "ar9271_power.rs"]
pub mod power;
#[path = "ar9271_pcu.rs"]
pub mod pcu;
#[path = "ar9271_cal.rs"]
pub mod cal;
#[path = "ar9271_rx.rs"]
pub mod rx;
#[path = "ar9271_chan.rs"]
pub mod chan;
#[path = "ar9271_tx.rs"]
pub mod tx;

/// `AR_PHY_ADC_SERIAL_CTL`: convertitori interni o radio esterna.
const ADC_SERIAL_CTL: u32 = 0x9830;

/// Scritture delle tabelle iniziali per un canale a 2,4 GHz (`ar5008_hw_process_ini` per
/// l'AR9271 su USB): modo, guadagno TX, parte comune. Poi `ani_writes`.
pub fn ini_writes(ht40: bool, tx_gain_high: bool) -> impl Iterator<Item = (u32, u32)> {
    let col = move |&(r, h40, h20): &(u32, u32, u32)| (r, if ht40 { h40 } else { h20 });
    let gain = if tx_gain_high { &ini::TX_GAIN_HIGH } else { &ini::TX_GAIN_NORMAL };
    // Banda base verso i chip analogici; l'AR9271 non ha tabella ADDAC.
    [(0x9800, 7), (ADC_SERIAL_CTL, 1), (ADC_SERIAL_CTL, 0)]
        .into_iter()
        .chain(ini::MODES.iter().map(col))
        .chain(gain.iter().map(col))
        .chain(ini::COMMON.iter().copied())
}

/// Registri ANI dell'AR9271 (`ar9002_hw_load_ani_reg`). `AR_PHY_CCK_DETECT` (0xa208) va unito al
/// valore letto: si tiene solo la soglia del segnale debole CCK (bit 0-5) dalla tabella.
pub async fn ani_writes<R: Regs>(r: &mut R, ht40: bool) -> Result<(), HwError> {
    for &(reg, h40, h20) in &ini::ANI {
        let mut v = if ht40 { h40 } else { h20 };
        if reg == 0xa208 {
            v = (v & 0x3F) | (r.read(reg).await.ok_or(HwError::Io)? & !0x3F);
        }
        r.write(&[(reg, v)]).await.ok_or(HwError::Io)?;
    }
    Ok(())
}

/// Scrive `w` a blocchi da 32 (il massimo di un comando WMI qui).
pub async fn write_all<R: Regs>(r: &mut R, w: impl Iterator<Item = (u32, u32)>) -> Result<usize, HwError> {
    let (mut buf, mut n, mut total) = ([(0, 0); 32], 0, 0);
    for x in w {
        buf[n] = x;
        n += 1;
        if n == buf.len() {
            r.write(&buf).await.ok_or(HwError::Io)?;
            total += n;
            n = 0;
        }
    }
    if n > 0 {
        r.write(&buf[..n]).await.ok_or(HwError::Io)?;
    }
    Ok(total + n)
}
