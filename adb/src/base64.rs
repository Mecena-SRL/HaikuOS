//! Base64 standard (RFC 4648 §4) con riempimento `=`.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Lunghezza della codifica di `n` byte.
pub const fn encoded_len(n: usize) -> usize {
    n.div_ceil(3) * 4
}

/// Scrive la codifica in `out`. Ritorna i byte scritti, None se `out` è piccolo.
pub fn encode(data: &[u8], out: &mut [u8]) -> Option<usize> {
    let n = encoded_len(data.len());
    if out.len() < n {
        return None;
    }
    for (i, c) in data.chunks(3).enumerate() {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        let o = &mut out[i * 4..i * 4 + 4];
        o[0] = ALPHABET[(v >> 18) as usize & 63];
        o[1] = ALPHABET[(v >> 12) as usize & 63];
        o[2] = if c.len() > 1 { ALPHABET[(v >> 6) as usize & 63] } else { b'=' };
        o[3] = if c.len() > 2 { ALPHABET[v as usize & 63] } else { b'=' };
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vettori_rfc4648() {
        for (i, o) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            let mut b = [0u8; 16];
            let n = encode(i.as_bytes(), &mut b).unwrap();
            assert_eq!(&b[..n], o.as_bytes());
        }
        assert_eq!(encode(b"foo", &mut [0u8; 3]), None);
    }
}
