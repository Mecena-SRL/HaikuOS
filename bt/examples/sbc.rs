//! Comprime in SBC il PCM (16 bit, stereo, 44,1 kHz) da stdin a stdout: per confrontarlo con altri decodificatori.
use std::io::{Read, Write};

fn main() {
    let mut b = Vec::new();
    std::io::stdin().read_to_end(&mut b).unwrap();
    let pcm: Vec<i16> = b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]])).collect();
    let (mut e, mut out) = (haiku_bt::sbc::Encoder::new(53), Vec::new());
    pcm.chunks_exact(256).for_each(|f| e.frame(f, &mut out));
    std::io::stdout().write_all(&out).unwrap();
}
