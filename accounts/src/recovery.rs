//! Chiave di recupero della casa cifrata: 120 bit casuali in 6 gruppi da 4 caratteri, base32 di
//! Crockford (niente I, L, O, U, che si confondono). Si può riscrivere minuscola e senza trattini.
use alloc::string::String;

const ABC: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Chiave da mostrare (`XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`), da 15 byte casuali.
pub fn format(b: &[u8; 15]) -> String {
    let mut s = String::new();
    let (mut acc, mut bits) = (0u32, 0);
    for &x in b {
        acc = (acc << 8 | x as u32) & 0xFFFF;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            if s.len() % 5 == 4 {
                s.push('-');
            }
            s.push(ABC[(acc >> bits & 31) as usize] as char);
        }
    }
    s
}

/// Forma con cui si chiude la casa: maiuscole, senza trattini né spazi, O→0, I e L→1.
/// `None` se non è una chiave di recupero.
pub fn normalize(s: &str) -> Option<String> {
    let k: String = s
        .chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    (k.len() == 24 && k.bytes().all(|b| ABC.contains(&b))).then_some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formato_e_forma_normale() {
        let k = format(&[0xA5; 15]);
        assert_eq!(k.len(), 29);
        assert_eq!(k.split('-').count(), 6);
        let n = normalize(&k).unwrap();
        assert_eq!(normalize(&k.to_lowercase().replace('-', " ")).as_deref(), Some(n.as_str()));
        assert_eq!(format(&[0; 15]), "0000-0000-0000-0000-0000-0000");
        assert_eq!(normalize("oooo-iiii-llll-0000-0000-0000").as_deref(), Some("000011111111000000000000"));
        assert_eq!(format(&[0xFF; 15]), "ZZZZ-ZZZZ-ZZZZ-ZZZZ-ZZZZ-ZZZZ");
        for bad in ["", "ABCD", "UUUU-UUUU-UUUU-UUUU-UUUU-UUUU", "segreta1"] {
            assert!(normalize(bad).is_none(), "{bad}");
        }
    }
}
