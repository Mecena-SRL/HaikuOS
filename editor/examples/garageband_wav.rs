//! Esporta un giro di pattern in WAV mono 16 bit 8 kHz: `cargo run -p haiku-editor --example garageband_wav > bar.wav`
use haiku_editor::music::{render, Seq, STEPS};
use std::io::Write;

fn main() {
    let rate = 8000u32;
    let step_len = 1000usize; // 16esimi a 120 BPM su 8 kHz
    let mut seq = Seq::default();
    for s in 0..STEPS {
        if s % 4 == 0 { seq.pat.notes[s][0] = 1; }
        if s % 2 == 0 { seq.pat.notes[s][1] = 5 + (s as u8 % 8); }
        if s % 3 == 0 { seq.pat.notes[s][2] = 9; }
        if s % 8 == 4 { seq.pat.notes[s][3] = 13; }
    }
    let mut pcm = vec![0i16; step_len * STEPS];
    render(&seq.pat, rate, step_len, &mut pcm);
    let data_len = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + pcm.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in &pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    std::io::stdout().write_all(&out).unwrap();
}
