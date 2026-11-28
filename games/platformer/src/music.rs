//! Musichette originali: onde quadre (melodia) e triangolari (basso) generate al volo.
//! Una canzone per ambientazione, in loop di 32 passi da un'ottavo. Solo interi, niente allocazioni.

/// Frequenza di campionamento in Hz.
pub const SR: u32 = 22050;
/// Passi per canzone (ogni passo è un ottavo).
pub const STEPS: usize = 32;

pub struct Song {
    pub bpm: u32,
    /// Nota MIDI della tonica (60 = C4).
    pub root: i32,
    /// Melodia: semitoni sopra la tonica, -99 = pausa.
    pub lead: [i8; STEPS],
    /// Basso: semitoni sopra la tonica, una nota ogni 4 passi (8 valori).
    pub bass: [i8; 8],
}

const REST: i8 = -99;

/// Una canzone per ambientazione (prato, grotta, deserto, neve, cielo).
pub const SONGS: [Song; 5] = [
    Song { bpm: 120, root: 60,
        lead: [0, 4, 7, 4, 0, 4, 7, 9, 7, 4, 2, 4, 0, REST, REST, REST, 0, 4, 7, 12, 14, 12, 7, 4, 0, 2, 4, 7, 9, 7, 4, 2],
        bass: [0, 0, -5, -5, -3, -3, -5, -5] },
    Song { bpm: 92, root: 57,
        lead: [0, REST, 3, REST, 7, REST, 5, 3, 0, REST, 3, REST, 7, 8, 7, 5, 3, REST, 0, REST, -2, REST, 0, 3, 5, REST, 7, REST, 5, 3, 0, REST],
        bass: [0, 0, -4, -4, -2, -2, 0, 0] },
    Song { bpm: 100, root: 62,
        lead: [0, 1, 3, 1, 0, REST, 1, 3, 5, 3, 1, 0, 1, REST, 0, REST, 0, 1, 3, 1, 0, 1, 3, 5, 6, 5, 3, 1, 0, REST, 1, 0],
        bass: [0, 0, 0, 0, -2, -2, -4, -4] },
    Song { bpm: 84, root: 64,
        lead: [0, REST, REST, 4, 7, REST, REST, 9, 7, REST, REST, 4, 2, REST, REST, REST, 0, REST, REST, 4, 7, REST, 11, 9, 7, REST, 4, REST, 2, REST, REST, REST],
        bass: [0, 0, -3, -3, -5, -5, -7, -7] },
    Song { bpm: 140, root: 67,
        lead: [0, 2, 4, 7, 9, 7, 4, 2, 0, 2, 4, 9, 12, 9, 7, 4, 0, 2, 4, 7, 9, 12, 9, 7, 4, 2, 0, REST, 0, 2, 4, 2],
        bass: [0, 0, 4, 4, 5, 5, 2, 2] },
];

/// Frequenza in millihertz per le 12 note di una sola ottava (C4..B4).
const FREQ_MHZ: [u64; 12] = [261_626, 277_183, 293_665, 311_127, 329_628, 349_228, 369_994, 391_995, 415_305, 440_000, 466_164, 493_883];

fn note_inc(midi: i32) -> u64 {
    let oct = midi.div_euclid(12) - 5;
    let f = FREQ_MHZ[midi.rem_euclid(12) as usize];
    let f = if oct >= 0 { f << oct } else { f >> -oct };
    // incremento di fase su 2^32, per campione
    f * (1u64 << 32) / (SR as u64 * 1000)
}

/// Campioni per un passo (ottavo) della canzone.
pub fn samples_per_step(bpm: u32) -> u64 {
    SR as u64 * 60 / (bpm as u64 * 2)
}

/// Campioni totali di un giro completo della canzone.
pub fn loop_len(s: &Song) -> u64 {
    samples_per_step(s.bpm) * STEPS as u64
}

/// Campione `n` (mono, 16 bit) della canzone `s`, con inviluppo corto per passo.
pub fn sample(s: &Song, n: u64) -> i16 {
    let sps = samples_per_step(s.bpm);
    let idx = ((n / sps) % STEPS as u64) as usize;
    let pos = n % sps;
    // fase che riparte a ogni passo: il giro di 32 passi si ripete esattamente
    let t = pos;
    let env = 4096 - (pos * 3000 / sps) as i32;
    let mut out = 0i32;
    let lead = s.lead[idx];
    if lead != REST {
        let inc = note_inc(s.root + lead as i32);
        let ph = (t.wrapping_mul(inc) >> 16) as u32 & 0xFFFF;
        let sq = if ph < 0x8000 { 1 } else { -1 };
        out += sq * env * 6 / 10;
    }
    let bass = s.bass[(idx / 4) % 8];
    let inc = note_inc(s.root - 12 + bass as i32);
    let ph = (t.wrapping_mul(inc) >> 16) as u32 & 0xFFFF;
    let tri = if ph < 0x8000 { ph as i32 * 2 - 0x8000 } else { 0xFFFF - ph as i32 * 2 };
    out += (tri >> 4) * 3 / 10;
    (out * 6).clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ogni_canzone_suona_e_si_ripete() {
        for s in SONGS.iter() {
            let len = loop_len(s);
            let mut udibile = 0usize;
            for n in 0..len {
                if sample(s, n) != 0 {
                    udibile += 1;
                }
            }
            assert!(udibile > len as usize / 2, "canzone quasi muta");
            // stessa forma d'onda dopo un giro (il loop non ha salti grossolani nei passi)
            assert_eq!(sample(s, 0), sample(s, len));
        }
    }

    #[test]
    fn ottava_raddoppia_la_frequenza() {
        let (a, b) = (note_inc(69), note_inc(81));
        assert!((b as i64 - 2 * a as i64).abs() * 100 < 2 * a as i64);
    }
}
