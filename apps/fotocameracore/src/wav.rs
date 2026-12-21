//! WAV: intestazione RIFF per PCM a 16 o 24 bit interi, o 32 a virgola mobile (`WAVE_FORMAT_IEEE_FLOAT`).
use alloc::vec::Vec;

/// Intestazione di 44 byte per `dati` byte di campioni.
pub fn intestazione(hz: u32, bit: u8, canali: u8, dati: u32) -> [u8; 44] {
    let blocco = canali as u32 * bit as u32 / 8;
    let mut h = [0u8; 44];
    let mut at = 0;
    let mut put = |b: &[u8]| {
        h[at..at + b.len()].copy_from_slice(b);
        at += b.len();
    };
    put(b"RIFF");
    put(&(36 + dati).to_le_bytes());
    put(b"WAVEfmt ");
    put(&16u32.to_le_bytes());
    put(&(if bit == 32 { 3u16 } else { 1 }).to_le_bytes());
    put(&(canali as u16).to_le_bytes());
    put(&hz.to_le_bytes());
    put(&(hz * blocco).to_le_bytes());
    put(&(blocco as u16).to_le_bytes());
    put(&(bit as u16).to_le_bytes());
    put(b"data");
    put(&dati.to_le_bytes());
    h
}

/// Campioni (−1..1 in 1/32768) nel formato scelto.
pub fn scrivi(o: &mut Vec<u8>, campioni: &[i16], bit: u8) {
    for &s in campioni {
        match bit {
            16 => o.extend_from_slice(&s.to_le_bytes()),
            24 => o.extend_from_slice(&((s as i32) << 8).to_le_bytes()[..3]),
            _ => o.extend_from_slice(&(s as f32 / 32768.0).to_le_bytes()),
        }
    }
}

/// Un file WAV intero.
pub fn file(hz: u32, bit: u8, canali: u8, campioni: &[i16]) -> Vec<u8> {
    let mut o = Vec::new();
    scrivi(&mut o, campioni, bit);
    let mut f = intestazione(hz, bit, canali, o.len() as u32).to_vec();
    f.extend_from_slice(&o);
    f
}
