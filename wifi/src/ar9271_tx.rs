//! Trasmissione (`ath9k_htc_add_interface`, `ath9k_htc_add_station`, `ath9k_htc_setup_rate`,
//! `ath9k_htc_tx_start` di ath9k_htc, ISC, vedi l'intestazione di `ar9271.rs`). Una sola
//! interfaccia in modo stazione. Cifratura in software (`ccmp`): al chip tutto va in chiaro
//! (`ATH9K_KEY_TYPE_CLEAR`, chiave `ATH9K_TXKEYIX_INVALID`).

use super::{HwError, Regs};
use crate::htc::HTC_HDR;

pub const WMI_NODE_CREATE: u16 = 0x0010;
pub const WMI_NODE_REMOVE: u16 = 0x0011;
pub const WMI_VAP_CREATE: u16 = 0x0013;
pub const WMI_RC_RATE_UPDATE: u16 = 0x0017;

/// Indici sul firmware: interfaccia 0, nodo nostro 0, nodo dell'AP 1.
pub const VIF: u8 = 0;
pub const NODE_OWN: u8 = 0;
pub const NODE_AP: u8 = 1;

/// Velocità 802.11b/g in unità da 500 kbit/s (1..54 Mbit/s).
pub const RATES_BG: [u8; 12] = [2, 4, 11, 22, 12, 18, 24, 36, 48, 72, 96, 108];

/// `struct ath9k_htc_target_vif` (packed): stazione (`HTC_M_STA` = 1), soglia RTS 2304.
pub fn vap(mac: [u8; 6]) -> [u8; 12] {
    let mut b = [0u8; 12];
    b[1] = 1;
    b[2..8].copy_from_slice(&mac);
    b[9..11].copy_from_slice(&2304u16.to_be_bytes());
    b
}

/// `struct ath9k_htc_target_sta` (packed): `bssid` `None` = il nodo della nostra interfaccia
/// (A-MPDU 0xffff), altrimenti l'AP senza HT (A-MPDU 1 << 13).
pub fn node(idx: u8, mac: [u8; 6], bssid: Option<[u8; 6]>) -> [u8; 22] {
    let mut b = [0u8; 22];
    b[..6].copy_from_slice(&mac);
    b[6..12].copy_from_slice(&bssid.unwrap_or([0; 6]));
    b[12] = idx;
    b[13] = VIF;
    b[14] = bssid.is_none() as u8;
    b[19..21].copy_from_slice(&if bssid.is_some() { 0x2000u16 } else { 0xffff }.to_be_bytes());
    b
}

/// `struct ath9k_htc_target_rate` (72 byte, `capflags` allineato a 4): nodo nuovo, velocità
/// `legacy` (al più 30), niente HT.
pub fn rates(idx: u8, legacy: &[u8]) -> [u8; 72] {
    let mut b = [0u8; 72];
    let n = legacy.len().min(30);
    b[0] = idx;
    b[1] = 1;
    b[8] = n as u8;
    b[9..9 + n].copy_from_slice(&legacy[..n]);
    b
}

/// Interfaccia e nodo nostro sul firmware: servono prima di ogni trasmissione.
pub async fn attach<R: Regs>(r: &mut R, mac: [u8; 6]) -> Result<(), HwError> {
    r.wmi(WMI_VAP_CREATE, &vap(mac)).await.ok_or(HwError::Io)?;
    r.wmi(WMI_NODE_CREATE, &node(NODE_OWN, mac, None)).await.ok_or(HwError::Io)
}

/// Nodo dell'AP con le sue velocità (`add_station`, poi `RC_RATE_UPDATE` all'associazione).
pub async fn add_ap<R: Regs>(r: &mut R, bssid: [u8; 6]) -> Result<(), HwError> {
    r.wmi(WMI_NODE_CREATE, &node(NODE_AP, bssid, Some(bssid))).await.ok_or(HwError::Io)?;
    r.wmi(WMI_RC_RATE_UPDATE, &rates(NODE_AP, &RATES_BG)).await.ok_or(HwError::Io)
}

/// Via il nodo dell'AP: va tolto prima di darne un altro.
pub async fn remove_ap<R: Regs>(r: &mut R) -> Result<(), HwError> {
    r.wmi(WMI_NODE_REMOVE, &[NODE_AP]).await.ok_or(HwError::Io)
}

/// Trama 802.11 `f` (senza FCS) per la pipe TX verso il nodo `node`: flusso USB (lunghezza,
/// marca 0x697e), HTC, intestazione del firmware. Gestione sul canale `mgmt_ep` con
/// `tx_mgmt_hdr`, dati su `data_ep` con `tx_frame_hdr` (`ATH9K_HTC_NORMAL`).
pub fn frame(out: &mut [u8], mgmt_ep: u8, data_ep: u8, node: u8, f: &[u8]) -> Option<usize> {
    let data = f.first()? & 0x0c == 0x08;
    let (h, hl): ([u8; 12], usize) = if data {
        ([2, node, VIF, 0, 0, 0, 0, 0, 0, 0xff, 0, 0], 12)
    } else {
        ([node, VIF, 0, 0, 0, 0xff, 0, 0, 0, 0, 0, 0], 8)
    };
    let body = hl + f.len();
    let o = out.get_mut(..4 + HTC_HDR + body)?;
    o.fill(0);
    o[..2].copy_from_slice(&((HTC_HDR + body) as u16).to_le_bytes());
    o[2..4].copy_from_slice(&0x697eu16.to_le_bytes());
    o[4] = if data { data_ep } else { mgmt_ep };
    o[6..8].copy_from_slice(&(body as u16).to_be_bytes());
    o[12..12 + hl].copy_from_slice(&h[..hl]);
    o[12 + hl..].copy_from_slice(f);
    Some(o.len())
}
