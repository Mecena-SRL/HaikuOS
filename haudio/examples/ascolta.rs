//! Un file MIDI suonato dal sintetizzatore di sistema, in un WAV: per sentirlo senza avviare la macchina.
//!     cargo run --release --features gm --example ascolta -- brano.mid brano.wav

use std::sync::Arc;

use haudio::engine::Play;
use haudio::smf::{Player, Song};
use haudio::{gm, synth::RATE};

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(from), Some(to)) = (args.next(), args.next()) else { panic!("ascolta brano.mid brano.wav") };
    let song = Song::parse(&std::fs::read(from)?).expect("non è un file MIDI");
    let sounds = song.sounds();
    let mut p = Player::new(song);
    for k in sounds {
        p.synth.add(k, (0..gm::count(gm::base(k))).map(|n| Arc::new(gm::bake(gm::base(k), n))));
    }
    p.run(true);
    let mut pcm: Vec<u8> = Vec::new();
    let mut out = [0i32; 256];
    // Fino all'ultima nota, più la coda del riverbero.
    let mut tail = 2 * RATE as usize;
    while tail > 0 {
        p.play(&mut out, 2);
        pcm.extend(out.iter().flat_map(|v| ((v >> 16) as i16).to_le_bytes()));
        tail -= if p.done() { tail.min(128) } else { 0 };
    }
    let n = pcm.len() as u32;
    let mut wav = [&b"RIFF"[..], &(n + 36).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 2, 0]].concat();
    wav.extend([RATE.to_le_bytes(), (RATE * 4).to_le_bytes()].concat());
    wav.extend([&[4, 0, 16, 0][..], b"data", &n.to_le_bytes(), &pcm].concat());
    std::fs::write(to, wav)
}
