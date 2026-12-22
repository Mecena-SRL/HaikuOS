//! CCMP-128 (IEEE 802.11 §12.5.3): cifra e verifica i frame dati 802.11 sul posto.
//! Il frame è: intestazione MAC, intestazione CCMP (8 byte), dati, MIC (8 byte).
use aes::Aes128;
use ccm::aead::generic_array::GenericArray;
use ccm::aead::{AeadInPlace, KeyInit};
use ccm::consts::{U13, U8};
use ccm::Ccm;

type Cipher = Ccm<Aes128, U8, U13>;

pub const HDR: usize = 8;
pub const MIC: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CcmpError {
    Malformed,
    /// MIC sbagliato: frame alterato o chiave diversa.
    Mic,
    /// Numero di pacchetto non crescente (replay).
    Replay,
}

/// Lunghezza dell'intestazione MAC di un frame dati (con indirizzo 4 e QoS se presenti) o di
/// gestione (protetto con WPA3).
pub fn mac_header_len(f: &[u8]) -> Option<usize> {
    if f.len() < 24 {
        return None;
    }
    let (fc0, fc1) = (f[0], f[1]);
    match fc0 >> 2 & 3 {
        0 => return Some(24),
        2 => {}
        _ => return None, // frame di controllo: mai cifrato
    }
    let mut n = 24;
    if fc1 & 3 == 3 {
        n += 6;
    }
    if fc0 & 0x80 != 0 {
        n += 2; // QoS
    }
    (f.len() >= n).then_some(n)
}

/// Dati autenticati (AAD) e nonce dall'intestazione MAC e dal numero di pacchetto.
fn aad_nonce(h: &[u8], pn: u64) -> ([u8; 32], usize, [u8; 13]) {
    let mut a = [0u8; 32];
    // Campi che cambiano in transito azzerati: sottotipo, ritrasmissione, risparmio energetico, altri dati.
    let mgmt = h[0] & 0x0c == 0;
    a[0] = if mgmt { h[0] } else { h[0] & 0x8f };
    a[1] = (h[1] & 0xc7) | 0x40;
    a[2..20].copy_from_slice(&h[4..22]);
    // Controllo di sequenza: solo il numero di frammento.
    a[20] = h[22] & 0x0f;
    a[21] = 0;
    let mut n = 22;
    let four = !mgmt && h[1] & 3 == 3;
    if four {
        a[n..n + 6].copy_from_slice(&h[24..30]);
        n += 6;
    }
    let mut prio = if mgmt { 0x10 } else { 0 };
    if !mgmt && h[0] & 0x80 != 0 {
        let q = if four { 30 } else { 24 };
        prio = h[q] & 0x0f;
        a[n] = prio;
        a[n + 1] = 0;
        n += 2;
    }
    let mut nonce = [0u8; 13];
    nonce[0] = prio;
    nonce[1..7].copy_from_slice(&h[10..16]); // A2: mittente
    nonce[7..].copy_from_slice(&pn.to_be_bytes()[2..]);
    (a, n, nonce)
}

/// Cifra sul posto. `frame[..len]` contiene intestazione MAC, 8 byte liberi, dati; servono 8 byte
/// in più per il MIC. Imposta il bit "protetto". Ritorna la nuova lunghezza.
pub fn encrypt(tk: &[u8; 16], key_id: u8, pn: u64, frame: &mut [u8], len: usize) -> Result<usize, CcmpError> {
    let h = mac_header_len(&frame[..len]).ok_or(CcmpError::Malformed)?;
    if len < h + HDR || frame.len() < len + MIC || pn >> 48 != 0 {
        return Err(CcmpError::Malformed);
    }
    frame[1] |= 0x40;
    let p = pn.to_le_bytes();
    frame[h..h + HDR].copy_from_slice(&[p[0], p[1], 0, 0x20 | key_id << 6, p[2], p[3], p[4], p[5]]);
    let (aad, an, nonce) = aad_nonce(&frame[..h], pn);
    let (_, rest) = frame.split_at_mut(h + HDR);
    let body = len - h - HDR;
    let tag = Cipher::new(GenericArray::from_slice(tk))
        .encrypt_in_place_detached(GenericArray::from_slice(&nonce), &aad[..an], &mut rest[..body])
        .map_err(|_| CcmpError::Malformed)?;
    rest[body..body + MIC].copy_from_slice(&tag);
    Ok(len + MIC)
}

/// Numero di pacchetto di un frame cifrato.
pub fn packet_number(frame: &[u8]) -> Option<u64> {
    let h = mac_header_len(frame)?;
    let c = frame.get(h..h + HDR)?;
    if c[3] & 0x20 == 0 {
        return None;
    }
    Some(u64::from_le_bytes([c[0], c[1], c[4], c[5], c[6], c[7], 0, 0]))
}

/// Verifica e decifra sul posto; `last_pn`: il più alto già accettato per questa chiave
/// e priorità. Ritorna (inizio, fine) dei dati in chiaro e il nuovo numero di pacchetto.
pub fn decrypt(tk: &[u8; 16], last_pn: Option<u64>, frame: &mut [u8]) -> Result<((usize, usize), u64), CcmpError> {
    let h = mac_header_len(frame).ok_or(CcmpError::Malformed)?;
    if frame.len() < h + HDR + MIC || frame[1] & 0x40 == 0 {
        return Err(CcmpError::Malformed);
    }
    let pn = packet_number(frame).ok_or(CcmpError::Malformed)?;
    if last_pn.is_some_and(|l| pn <= l) {
        return Err(CcmpError::Replay);
    }
    let (aad, an, nonce) = aad_nonce(&frame[..h], pn);
    let end = frame.len() - MIC;
    let (body, tag) = frame[h + HDR..].split_at_mut(end - h - HDR);
    Cipher::new(GenericArray::from_slice(tk))
        .decrypt_in_place_detached(GenericArray::from_slice(&nonce), &aad[..an], body, GenericArray::from_slice(tag))
        .map_err(|_| CcmpError::Mic)?;
    Ok(((h + HDR, end), pn))
}
