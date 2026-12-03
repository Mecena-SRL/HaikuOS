//! Checksum Internet (RFC 1071) e aggiornamento incrementale (RFC 1624).

pub fn sum(data: &[u8]) -> u32 {
    let mut s = 0u32;
    let mut c = data.chunks_exact(2);
    for w in &mut c {
        s += u16::from_be_bytes([w[0], w[1]]) as u32;
    }
    if let [b] = c.remainder() {
        s += (*b as u32) << 8;
    }
    s
}

pub fn fold(mut s: u32) -> u16 {
    while s >> 16 != 0 {
        s = (s & 0xffff) + (s >> 16);
    }
    s as u16
}

/// Checksum completo di `data` (da scrivere così com'è nel campo).
pub fn checksum(data: &[u8]) -> u16 {
    !fold(sum(data))
}

/// Aggiorna il checksum in `field` (2 byte) quando le parole `old` diventano `new` (lunghezza pari).
pub fn update(field: &mut [u8], old: &[u8], new: &[u8]) {
    let hc = u16::from_be_bytes([field[0], field[1]]);
    let mut s = !hc as u32;
    for w in old.chunks_exact(2) {
        s += !u16::from_be_bytes([w[0], w[1]]) as u32;
    }
    for w in new.chunks_exact(2) {
        s += u16::from_be_bytes([w[0], w[1]]) as u32;
    }
    field.copy_from_slice(&(!fold(s)).to_be_bytes());
}
