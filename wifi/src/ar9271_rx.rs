//! Avvio della ricezione e trame ricevute (`ath9k_htc_start`, `ath9k_host_rx_init`,
//! `ath9k_rx_prepare` di ath9k_htc, ISC, vedi l'intestazione di `ar9271.rs`). Ordine sul
//! firmware: `WMI_FLUSH_RECV` prima del reset; dopo, `SET_MODE` 11NG, `ATH_INIT`,
//! `START_RECV`, poi `start` sui registri e `TARGET_IC_UPDATE` con `CAP_TARGET`.
//! L'adattamento al rumore (ANI) non c'è ancora: restano i valori delle tabelle iniziali.

use super::reset::rmw;
use super::{HwError, Regs};

/// Comandi WMI (`enum wmi_cmd_id`).
pub const WMI_ATH_INIT: u16 = 0x0006;
pub const WMI_START_RECV: u16 = 0x000c;
pub const WMI_FLUSH_RECV: u16 = 0x000e;
pub const WMI_SET_MODE: u16 = 0x000f;
pub const WMI_TARGET_IC_UPDATE: u16 = 0x0018;
/// Corpo di `SET_MODE`: `HTC_MODE_11NG` big endian.
pub const MODE_11NG: [u8; 2] = [0, 1];
/// `struct ath9k_htc_cap_target`: limite A-MPDU 0xffff, 255 sottotrame, niente coesistenza
/// Bluetooth, catena TX 1.
pub const CAP_TARGET: [u8; 8] = [0, 0, 0xff, 0xff, 0xff, 0, 1, 0];

/// Filtro di ricezione mentre si cercano reti (`ath9k_htc_calcrxfilter` durante la scansione):
/// unicast, multicast, broadcast e tutti i beacon.
pub const FILTER_SCAN: u32 = 0x1 | 0x2 | 0x4 | 0x10;
/// Filtro da stazione associata: beacon solo della nostra rete.
pub const FILTER_STA: u32 = 0x1 | 0x2 | 0x4 | 0x200;

/// Registri della ricezione (`ath9k_hw_rxena`, `ath9k_htc_opmode_init`,
/// `ath9k_hw_startpcureceive` senza ANI): ricezione accesa, filtro, nessun errore PHY, ogni
/// multicast, contatori MIB, via il blocco della ricezione messo dal reset.
pub async fn start<R: Regs>(r: &mut R, filter: u32) -> Result<(), HwError> {
    r.write(&[
        (0x0008, 0x4),       // AR_CR: RXE
        (0x803c, filter),    // AR_RX_FILTER
        (0x810c, 0),         // AR_PHY_ERR
        (0x8040, !0),        // AR_MCAST_FIL0
        (0x8044, !0),        // AR_MCAST_FIL1
        (0x8124, 0),         // AR_FILT_OFDM
        (0x8128, 0),         // AR_FILT_CCK
        (0x0040, 0),         // AR_MIBC: contatori liberi
        (0x8130, 0x2_0000),  // AR_PHY_ERR_MASK_1: OFDM timing
        (0x8138, 0x200_0000), // AR_PHY_ERR_MASK_2: CCK timing
    ]).await
    .ok_or(HwError::Io)?;
    rmw(r, 0x0034, 0, 0x10).await?; // AR_RXCFG: niente DMA di lunghezza zero
    rmw(r, 0x8048, 0, 0x0200_0020).await // AR_DIAG_SW: via RX_DIS e RX_ABORT
}

/// Rumore di riferimento di ath9k per il segnale in dBm (`ATH_DEFAULT_NOISE_FLOOR`).
const NOISE: i16 = -95;

/// Trama ricevuta: stato del chip e trama 802.11 senza FCS.
#[derive(Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    /// Orologio TSF della ricezione in µs.
    pub tsf: u64,
    /// 0 = buona; bit 0 CRC, 1 PHY, 2 FIFO, 3 decifratura, 4 MIC, 5 chiave mancante.
    pub status: u8,
    /// Segnale in dBm.
    pub rssi: i8,
    /// Codice della velocità del chip (`rs_rate`).
    pub rate: u8,
    pub data: &'a [u8],
}

impl Frame<'_> {
    /// La trama è arrivata intera. Decifratura, MIC e chiave (bit 3-5) non contano: il chip non ha chiavi e
    /// può segnalarle a torto, la verifica è in software (`ath9k_cmn_rx_accept`).
    pub fn good(&self) -> bool {
        self.status & !0x38 == 0
    }

    /// Copia della trama in `out`, senza i 2 byte che il chip mette dopo un'intestazione di lunghezza non
    /// multipla di 4 (`ath9k_cmn_rx_skb_postprocess`). Ritorna la lunghezza.
    pub fn unpad(&self, out: &mut [u8]) -> Option<usize> {
        let d = self.data;
        let h = match crate::ccmp::mac_header_len(d) {
            Some(h) if h % 4 != 0 && d.len() >= h + 2 => h,
            _ => d.len(),
        };
        let rest = d.get(h + 2..).unwrap_or(&[]);
        out.get_mut(..h)?.copy_from_slice(&d[..h]);
        out.get_mut(h..h + rest.len())?.copy_from_slice(rest);
        Some(h + rest.len())
    }
}

/// Pacchetto della pipe RX (dopo `htc::rx_stream`): intestazione HTC, `struct
/// ath_htc_rx_status` (40 byte, big endian) e trama con FCS.
pub fn frame(pkt: &[u8]) -> Option<Frame<'_>> {
    let (_, b) = crate::htc::htc_parse(pkt)?;
    let s = b.get(..40)?;
    let len = u16::from_be_bytes([s[8], s[9]]) as usize;
    let data = b.get(40..)?;
    if data.len() != len || len < 4 {
        return None;
    }
    let rssi = if s[12] as i8 == -128 { -128 } else { (s[12] as i8 as i16 + NOISE).max(-128) as i8 };
    Some(Frame {
        tsf: u64::from_be_bytes(s[..8].try_into().ok()?),
        status: s[10],
        rssi,
        rate: s[20],
        data: &data[..len - 4],
    })
}
