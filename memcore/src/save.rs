//! Formato del salvataggio su disco: un settore di intestazione (magic, lunghezza,
//! checksum FNV-1a 32 bit), poi i settori dati. L'intestazione è scritta per ultima: è il commit.

pub const MAGIC: &[u8; 8] = b"HSAVE001";

/// Checksum FNV-1a a 32 bit.
pub fn checksum(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in data {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Intestazione di 512 byte per `len` byte di dati con checksum `sum`.
pub fn header(len: usize, sum: u32) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..8].copy_from_slice(MAGIC);
    h[8..12].copy_from_slice(&(len as u32).to_le_bytes());
    h[12..16].copy_from_slice(&sum.to_le_bytes());
    h
}

/// Legge `(lunghezza, checksum)` dall'intestazione; `None` se il magic non c'è.
pub fn parse(h: &[u8]) -> Option<(usize, u32)> {
    if h.len() < 16 || &h[..8] != MAGIC {
        return None;
    }
    let len = u32::from_le_bytes([h[8], h[9], h[10], h[11]]) as usize;
    let sum = u32::from_le_bytes([h[12], h[13], h[14], h[15]]);
    Some((len, sum))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trip() {
        let data = b"progresso";
        let h = header(data.len(), checksum(data));
        assert_eq!(parse(&h), Some((data.len(), checksum(data))));
    }

    #[test]
    fn bad_magic_is_rejected() {
        assert_eq!(parse(&[0u8; 512]), None);
    }

    #[test]
    fn checksum_detects_change() {
        assert_eq!(checksum(b""), 0x811c_9dc5);
        assert_ne!(checksum(b"abc"), checksum(b"abd"));
    }
}
