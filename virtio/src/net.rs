//! virtio-net (virtio 1.x §5.1): intestazione di 12 byte e framing dei pacchetti Ethernet.
//! Puro, senza heap: il kernel passa i buffer della coda, qui solo i byte.

/// ID PCI del dispositivo virtio-net (moderno).
pub const DEV_NET: u16 = 0x1041;
/// Feature: il dispositivo espone il MAC in configurazione.
pub const F_MAC: u64 = 1 << 5;
/// `virtio_net_hdr` con VERSION_1: 12 byte, `num_buffers` incluso.
pub const HDR_LEN: usize = 12;
/// Frame Ethernet massimo senza VLAN (MTU 1500 + intestazione).
pub const FRAME_MAX: usize = 1514;

/// MAC dalla configurazione del dispositivo (primi 6 byte).
pub fn mac_from_cfg(cfg: &[u8]) -> Option<[u8; 6]> {
    cfg.get(..6)?.try_into().ok()
}

/// Scrive intestazione (tutta a zero: nessun offload) e frame in `out`. `None` se non ci sta.
pub fn encode_tx(frame: &[u8], out: &mut [u8]) -> Option<usize> {
    let n = HDR_LEN + frame.len();
    if frame.is_empty() || frame.len() > FRAME_MAX || out.len() < n {
        return None;
    }
    out[..HDR_LEN].fill(0);
    out[HDR_LEN..n].copy_from_slice(frame);
    Some(n)
}

/// Frame ricevuto: scarta l'intestazione. `None` se il buffer è troppo corto.
pub fn decode_rx(raw: &[u8]) -> Option<&[u8]> {
    let f = raw.get(HDR_LEN..)?;
    (!f.is_empty() && f.len() <= FRAME_MAX).then_some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn andata_e_ritorno() {
        let frame = [1u8, 2, 3, 4];
        let mut buf = [0xFFu8; 32];
        let n = encode_tx(&frame, &mut buf).unwrap();
        assert_eq!(n, HDR_LEN + 4);
        assert!(buf[..HDR_LEN].iter().all(|&b| b == 0));
        assert_eq!(decode_rx(&buf[..n]), Some(&frame[..]));
    }

    #[test]
    fn limiti() {
        let mut small = [0u8; 8];
        assert!(encode_tx(&[1, 2, 3], &mut small).is_none(), "buffer corto");
        assert!(encode_tx(&[], &mut [0u8; 64]).is_none(), "frame vuoto");
        assert!(encode_tx(&[0u8; FRAME_MAX + 1], &mut [0u8; 2048]).is_none(), "frame troppo grande");
        assert!(decode_rx(&[0u8; HDR_LEN]).is_none(), "niente dati dopo l'intestazione");
    }

    #[test]
    fn mac() {
        assert_eq!(mac_from_cfg(&[0x52, 0x54, 0, 0x12, 0x34, 0x56, 9]), Some([0x52, 0x54, 0, 0x12, 0x34, 0x56]));
        assert_eq!(mac_from_cfg(&[1, 2]), None);
    }
}
