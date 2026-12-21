//! `wav "testo" uscita.wav`: prova d'ascolto della voce.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let pcm = haiku_voce::di(&a[1]);
    let mut w = Vec::new();
    let n = (pcm.len() * 2) as u32;
    for (t, v) in [(b"RIFF", 36 + n), (b"WAVE", 0), (b"fmt ", 16)] {
        w.extend_from_slice(t);
        if t != b"WAVE" { w.extend_from_slice(&v.to_le_bytes()); }
    }
    w.extend_from_slice(&[1, 0, 1, 0]);
    w.extend_from_slice(&haiku_voce::RATE.to_le_bytes());
    w.extend_from_slice(&(haiku_voce::RATE * 2).to_le_bytes());
    w.extend_from_slice(&[2, 0, 16, 0]);
    w.extend_from_slice(b"data");
    w.extend_from_slice(&n.to_le_bytes());
    for s in pcm { w.extend_from_slice(&s.to_le_bytes()); }
    std::fs::write(&a[2], w).unwrap();
}
