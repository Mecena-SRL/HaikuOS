//! Cambio di canale e scansione (`ath9k_htc_set_channel` di `htc_drv_main.c`, ISC, vedi
//! l'intestazione di `ar9271.rs`): firmware fermo, reset completo sul nuovo canale, ricezione
//! riaccesa. Reset sempre completo (niente cambio veloce) e niente ANI.

use super::reset::{self, Chan};
use super::{pcu, rx, HwError, Info, Regs};

pub const WMI_DISABLE_INTR: u16 = 0x0004;
pub const WMI_ENABLE_INTR: u16 = 0x0005;
pub const WMI_DRAIN_TXQ_ALL: u16 = 0x000b;
pub const WMI_STOP_RECV: u16 = 0x000d;

/// Canali a 2,4 GHz ammessi in Europa (ETSI).
pub const CHANNELS: core::ops::RangeInclusive<u8> = 1..=13;

/// Frequenza del canale in MHz (`ieee80211_channel_to_frequency`, banda 2,4 GHz).
pub fn mhz(ch: u8) -> u16 {
    if ch == 14 { 2484 } else { 2407 + 5 * ch as u16 }
}

/// Canale `ch` a 20 MHz.
pub fn chan(ch: u8) -> Chan {
    Chan { mhz: mhz(ch), ht40: None }
}

/// Porta la radio sul canale `c` e riapre la ricezione con `filter`; `bss` = rete associata
/// (BSSID, AID) da riscrivere dopo il reset.
pub async fn set<R: Regs>(r: &mut R, info: &Info, c: Chan, filter: u32, bss: Option<([u8; 6], u16)>) -> Result<(), HwError> {
    cmd(r, WMI_DISABLE_INTR, &[]).await?;
    cmd(r, WMI_DRAIN_TXQ_ALL, &[]).await?;
    cmd(r, WMI_STOP_RECV, &[]).await?;
    let s = reset::start(r, info, c, false).await?;
    reset::tune(r, info, c, s).await?;
    if let Some((b, aid)) = bss {
        pcu::associd(r, b, aid).await?;
    }
    cmd(r, rx::WMI_START_RECV, &[]).await?;
    rx::start(r, filter).await?;
    cmd(r, rx::WMI_SET_MODE, &rx::MODE_11NG).await?;
    cmd(r, WMI_ENABLE_INTR, &[]).await
}

/// Associati: BSSID e AID nel MAC (`ath9k_htc_set_bssid`), filtro da stazione con i soli
/// beacon della nostra rete (`ath9k_hw_setrxfilter` senza errori PHY).
pub async fn join<R: Regs>(r: &mut R, bssid: [u8; 6], aid: u16) -> Result<(), HwError> {
    pcu::associd(r, bssid, aid).await?;
    r.write(&[(0x803c, rx::FILTER_STA), (0x810c, 0)]).await.ok_or(HwError::Io)?;
    reset::rmw(r, 0x0034, 0, 0x10).await // AR_RXCFG_ZLFDMA spento
}

async fn cmd<R: Regs>(r: &mut R, id: u16, body: &[u8]) -> Result<(), HwError> {
    r.wmi(id, body).await.ok_or(HwError::Io)
}
