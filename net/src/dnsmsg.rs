//! Messaggi DNS per il DNS cifrato (DNS su TLS, RFC 7858): domanda A con riempimento EDNS(0) a
//! blocchi di 128 byte (RFC 7830/8467, la lunghezza non rivela il nome) e lettura della risposta.
//! Sans-io: il trasporto (TLS sulla porta 853) è altrove.

/// Porta del DNS su TLS.
pub const DOT_PORT: u16 = 853;
const BLOCK: usize = 128;

/// Scrive una domanda A per `name` con identificativo `id`. Ritorna la lunghezza (multipla di 128).
pub fn query(id: u16, name: &str, out: &mut [u8]) -> Option<usize> {
    let name = name.trim_end_matches('.');
    if name.is_empty() || name.len() > 253 {
        return None;
    }
    let mut b = [0u8; 512];
    b[..2].copy_from_slice(&id.to_be_bytes());
    b[2] = 0x01; // RD: ricorsione
    b[5] = 1; // una domanda
    b[11] = 1; // un record aggiuntivo: OPT
    let mut n = 12;
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        b[n] = label.len() as u8;
        b[n + 1..n + 1 + label.len()].copy_from_slice(label.as_bytes());
        n += 1 + label.len();
    }
    b[n] = 0;
    b[n + 1..n + 5].copy_from_slice(&[0, 1, 0, 1]); // tipo A, classe IN
    n += 5;
    // OPT: nome radice, tipo 41, carico UDP 1232, nessun flag, poi l'opzione 12 (riempimento).
    b[n..n + 11].copy_from_slice(&[0, 0, 41, 0x04, 0xd0, 0, 0, 0, 0, 0, 0]);
    let rdlen_at = n + 9;
    n += 11;
    // Riempimento: intestazione dell'opzione (4 byte) più zeri fino al blocco successivo.
    let pad = (BLOCK - (n + 4) % BLOCK) % BLOCK;
    b[n..n + 4].copy_from_slice(&[0, 12, (pad >> 8) as u8, pad as u8]);
    n += 4 + pad;
    b[rdlen_at..rdlen_at + 2].copy_from_slice(&((4 + pad) as u16).to_be_bytes());
    out.get_mut(..n)?.copy_from_slice(&b[..n]);
    Some(n)
}

/// Salta un nome (etichette o puntatore di compressione) a partire da `i`.
fn skip_name(m: &[u8], mut i: usize) -> Option<usize> {
    loop {
        let l = *m.get(i)? as usize;
        if l == 0 {
            return Some(i + 1);
        }
        if l & 0xc0 == 0xc0 {
            m.get(i + 1)?;
            return Some(i + 2);
        }
        if l > 63 {
            return None;
        }
        i += 1 + l;
    }
}

/// Risposta a una domanda: primo indirizzo A e TTL in secondi. `None` se l'identificativo non
/// torna, se non è una risposta, se il nome non esiste o se non c'è un record A.
pub fn answer_a(m: &[u8], id: u16) -> Option<([u8; 4], u32)> {
    if m.len() < 12 || m[..2] != id.to_be_bytes() || m[2] & 0x80 == 0 || m[3] & 0x0f != 0 {
        return None;
    }
    let qd = u16::from_be_bytes([m[4], m[5]]) as usize;
    let an = u16::from_be_bytes([m[6], m[7]]) as usize;
    let mut i = 12;
    for _ in 0..qd {
        i = skip_name(m, i)? + 4;
    }
    for _ in 0..an {
        i = skip_name(m, i)?;
        let h = m.get(i..i + 10)?;
        let (t, class) = (u16::from_be_bytes([h[0], h[1]]), u16::from_be_bytes([h[2], h[3]]));
        let ttl = u32::from_be_bytes([h[4], h[5], h[6], h[7]]);
        let len = u16::from_be_bytes([h[8], h[9]]) as usize;
        let data = m.get(i + 10..i + 10 + len)?;
        // I CNAME si saltano: il server ricorsivo mette anche il record A finale.
        if t == 1 && class == 1 && len == 4 {
            return Some(([data[0], data[1], data[2], data[3]], ttl));
        }
        i += 10 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domanda_riempita_a_128() {
        let mut b = [0u8; 512];
        let n = query(0x1234, "esempio.it", &mut b).unwrap();
        assert_eq!(n % 128, 0);
        let m = query(0x1234, "un-nome-molto-piu-lungo.sottodominio.esempio.it", &mut b).unwrap();
        assert_eq!(n, m, "stessa lunghezza per nomi diversi");
        assert!(query(1, "a..b", &mut b).is_none());
    }

    #[test]
    fn risposta_con_cname_e_compressione() {
        let mut q = [0u8; 512];
        let n = query(7, "www.esempio.it", &mut q).unwrap();
        // Risposta: intestazione, domanda copiata (senza OPT), CNAME e poi A, nomi compressi.
        let qend = 12 + skip_name(&q[..n], 12).unwrap() - 12 + 4;
        let mut r = q[..qend].to_vec();
        r[2] = 0x81;
        r[3] = 0x80;
        r[7] = 2;
        r[11] = 0;
        r.extend_from_slice(&[0xc0, 12, 0, 5, 0, 1, 0, 0, 0, 30, 0, 2, 0xc0, 16]);
        r.extend_from_slice(&[0xc0, 16, 0, 1, 0, 1, 0, 0, 1, 0x2c, 0, 4, 93, 184, 216, 34]);
        assert_eq!(answer_a(&r, 7), Some(([93, 184, 216, 34], 300)));
        assert_eq!(answer_a(&r, 8), None);
        r[3] = 0x83; // NXDOMAIN
        assert_eq!(answer_a(&r, 7), None);
        assert_eq!(answer_a(&r[..20], 7), None);
    }
}
