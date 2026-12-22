//! Nomi dei codec e delle schede audio di tutte le famiglie (docs/audio-famiglie.md).
use crate::catalog_gen::{CARDS, CODECS, FAMILIES};

/// Nome di un codec Intel HDA dal suo numero (parametro 0).
pub fn codec(id: u32) -> Option<&'static str> {
    CODECS.binary_search_by_key(&id, |c| c.0).ok().map(|i| CODECS[i].1)
}

/// Famiglia di una scheda PCI, anche se il driver non c'è ancora.
pub fn card(vendor: u16, device: u16) -> Option<&'static str> {
    CARDS.binary_search_by_key(&(vendor, device), |c| (c.0, c.1)).ok().map(|i| FAMILIES[CARDS[i].2 as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordine_e_nomi() {
        assert!(CODECS.windows(2).all(|w| w[0].0 < w[1].0) && CARDS.windows(2).all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1)));
        assert!(CARDS.iter().all(|c| (c.2 as usize) < FAMILIES.len()));
        assert_eq!(codec(0x8086_280B), Some("Kabylake HDMI"));
        assert!(card(0x1102, 0x0005).unwrap().contains("X-Fi") && card(0x8086, 0xA170).unwrap().contains("HDA"));
        assert_eq!((codec(1), card(1, 1)), (None, None));
    }
}
