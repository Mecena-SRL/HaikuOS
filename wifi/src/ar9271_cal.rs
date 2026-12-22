//! Calibrazione iniziale della radio (in `ath9k_hw_reset`: `ar5008_hw_init_bb`,
//! `ar9002_hw_init_cal` per l'AR9271 con `ar9285_hw_cl_cal`, `ar9271_hw_pa_cal`,
//! `ath9k_hw_loadnf`, `ath9k_hw_start_nfcal`; `ar9002_calib.c`, `calib.c`, ISC, vedi
//! l'intestazione di `ar9271.rs`), poi LED e ordine dei byte dei descrittori su USB.
//! Le calibrazioni periodiche (IQ, ADC, rumore) partono qui e si leggono più tardi.

use super::reset::{rmw, Chan};
use super::{wait, HwError, Regs};

const IO: HwError = HwError::Io;
/// `AR_PHY_AGC_CONTROL` e i suoi bit.
const AGC: u32 = 0x9860;
const AGC_CAL: u32 = 0x1;
const AGC_NF: u32 = 0x2;
const AGC_ENABLE_NF: u32 = 0x8000;
const AGC_FLTR_CAL: u32 = 0x1_0000;
const AGC_NO_UPDATE_NF: u32 = 0x2_0000;
const CL_CAL_CTL: u32 = 0xa358;
const TPCRG1_PD_CAL: (u32, u32) = (0xa258, 0x40_0000);
const ADC_OFF_PWDADC: (u32, u32) = (0x982c, 0x8000);
/// Registri analogici (`AR9285_AN_*`).
const RF2G6: u32 = 0x7834;
const RF2G9: u32 = 0x7840;
/// Salvati e poi rimessi dalla calibrazione dell'amplificatore: TOP3, RXTXBB1, RF2G1, RF2G2,
/// TOP2, RF2G8, RF2G7, RF2G3.
const PA_SAVED: [u32; 8] = [0x786c, 0x7854, 0x7820, 0x7824, 0x7868, 0x783c, 0x7838, 0x7828];

async fn set<R: Regs>(r: &mut R, (reg, bit): (u32, u32)) -> Result<(), HwError> {
    rmw(r, reg, bit, 0).await
}
async fn clr<R: Regs>(r: &mut R, (reg, bit): (u32, u32)) -> Result<(), HwError> {
    rmw(r, reg, 0, bit).await
}

/// Calibrazione iniziale sul canale `c`; `led` = stato dei LED salvato da `reset::start`.
pub async fn init<R: Regs>(r: &mut R, c: Chan, led: u32) -> Result<(), HwError> {
    // Banda base attiva, poi l'attesa del sintetizzatore (`ath9k_hw_synth_delay`).
    let delay = r.read(0x9914).await.ok_or(IO)? & 0x3FFF;
    r.write(&[(0x981c, 1)]).await.ok_or(IO)?;
    r.delay_us(delay / 10 + 100).await;
    carrier_leak(r, c).await?;
    pa(r).await?;
    noise_floor(r, c.ht40.is_some()).await?;
    // `ath9k_hw_start_nfcal`: misura del rumore con aggiornamento.
    rmw(r, AGC, AGC_ENABLE_NF, AGC_NO_UPDATE_NF).await?;
    set(r, (AGC, AGC_NF)).await?;
    // Prima calibrazione periodica: guadagno ADC a 40 MHz, altrimenti IQ; un campione, 2^10.
    rmw(r, 0x9920, 10 << 12, 0xF000).await?;
    r.write(&[(0x99f0, c.ht40.is_some() as u32)]).await.ok_or(IO)?;
    set(r, (0x9920, 0x1_0000)).await?;
    // LED come prima del reset con clock a 32 kHz; su USB i descrittori in ordine di byte
    // scambiato (`ath9k_hw_init_desc`, `AR_CFG_SWRB | AR_CFG_SWTB`).
    r.write(&[(0x1f04, led | 3), (0x0014, 0xa)]).await.ok_or(IO)
}

/// `ar9285_hw_cl_cal`: dispersione della portante e offset, prima in parallelo a 20 MHz.
async fn carrier_leak<R: Regs>(r: &mut R, c: Chan) -> Result<(), HwError> {
    set(r, (CL_CAL_CTL, 0x2)).await?;
    if c.ht40.is_none() {
        set(r, (CL_CAL_CTL, 0x1)).await?;
        set(r, (0x9804, 0x4)).await?; // `AR_PHY_FC_DYN2040_EN`
        clr(r, (AGC, AGC_FLTR_CAL)).await?;
        clr(r, TPCRG1_PD_CAL).await?;
        set(r, (AGC, AGC_CAL)).await?;
        wait(r, AGC, AGC_CAL, 0).await?;
        clr(r, (0x9804, 0x4)).await?;
        clr(r, (CL_CAL_CTL, 0x1)).await?;
        clr(r, (CL_CAL_CTL, 0x2)).await?;
    }
    clr(r, ADC_OFF_PWDADC).await?;
    set(r, (AGC, AGC_FLTR_CAL)).await?;
    set(r, TPCRG1_PD_CAL).await?;
    set(r, (AGC, AGC_CAL)).await?;
    wait(r, AGC, AGC_CAL, 0).await?;
    set(r, ADC_OFF_PWDADC).await?;
    clr(r, (CL_CAL_CTL, 0x2)).await?;
    clr(r, (AGC, AGC_FLTR_CAL)).await
}

/// `ar9271_hw_pa_cal`: offset dell'amplificatore cercato bit per bit (6..1) col comparatore
/// in `RF2G9`, a radio spenta in trasmissione; i registri toccati tornano come prima.
async fn pa<R: Regs>(r: &mut R) -> Result<(), HwError> {
    let mut saved = [(0, 0); 8];
    for (s, &reg) in saved.iter_mut().zip(&PA_SAVED) {
        *s = (reg, r.read(reg).await.ok_or(IO)?);
    }
    clr(r, (RF2G6, 1)).await?;
    set(r, (0x9808, 1 << 27)).await?;
    set(r, (0x786c, 0x80_0000)).await?; // PWDDAC
    set(r, (0x7854, 0x20 | 0x80 | 0x100)).await?; // PDRXTXBB1, PDV2I, PDDACIF
    clr(r, (0x7824, 0x1000)).await?; // OFFCAL
    clr(r, (0x7838, 0x2)).await?; // PWDDB
    clr(r, (0x7820, 0x800 | 0x200_0000 | 0x100_0000 | 0x80_0000)).await?; // ENPACAL, PDPADRV1/2, PDPAOUT
    rmw(r, 0x783c, 7 << 14, 0x1_C000).await?; // PADRVGN2TAB0 = 7
    rmw(r, 0x7838, 0, 0xE000_0000).await?;
    rmw(r, 0x7828, 0xFFF, 0xFFF).await?; // CCOMP
    // localmode, bmode, bmoderxtx, synthon, txon, paon, oscon, synthon_force.
    r.write(&[(0x7868, 0xca03_58a0)]).await.ok_or(IO)?;
    r.delay_us(30).await;
    rmw(r, RF2G6, 0, 0x7F0_0000).await?;
    for i in (1..=6).rev() {
        let v = r.read(RF2G6).await.ok_or(IO)? | 1 << (20 + i);
        r.write(&[(RF2G6, v)]).await.ok_or(IO)?;
        r.delay_us(1).await;
        let bit = r.read(RF2G9).await.ok_or(IO)? & 1;
        r.write(&[(RF2G6, v & !(1 << (20 + i)) | bit << (20 + i))]).await.ok_or(IO)?;
    }
    set(r, (RF2G6, 1)).await?;
    clr(r, (0x9808, 1 << 27)).await?;
    r.write(&saved).await.ok_or(IO)
}

/// `ath9k_hw_loadnf`: rumore nominale (-118 dBm) caricato nella banda base, poi -50 come
/// tetto della prossima misura. Catena 0 e, a 40 MHz, la sua estensione.
async fn noise_floor<R: Regs>(r: &mut R, ht40: bool) -> Result<(), HwError> {
    let regs: &[u32] = if ht40 { &[0x9864, 0x99bc] } else { &[0x9864] };
    let agc = r.read(AGC).await.ok_or(IO)?;
    for &reg in regs {
        rmw(r, reg, (-118i32 << 1) as u32 & 0x1ff, 0x1ff).await?;
    }
    if agc & AGC_NF != 0 {
        clr(r, (AGC, AGC_NF)).await?;
    }
    rmw(r, AGC, AGC_NF, AGC_ENABLE_NF | AGC_NO_UPDATE_NF).await?;
    // Fino a 100 ms (ath9k: 222, la trama 11n più lunga); scaduto il tempo si lascia stare.
    if wait(r, AGC, AGC_NF, 0).await.is_err() {
        return Ok(());
    }
    if agc & AGC_NF != 0 {
        set(r, (AGC, agc & (AGC_ENABLE_NF | AGC_NO_UPDATE_NF) | AGC_NF)).await?;
    }
    for &reg in regs {
        rmw(r, reg, (-50i32 << 1) as u32 & 0x1ff, 0x1ff).await?;
    }
    Ok(())
}
