//! Codec audio: riconoscimento, decodifica in `Pcm` i16 e codifica.
//! WAV, AIFF/AIFC e FLAC in lettura e scrittura; MP1/MP2/MP3 e Ogg Vorbis in lettura,
//! con i tag (`tags`); pacchetti Opus, AAC e ALAC da qualsiasi contenitore. `Stream` li suona tutti
//! a pezzi, a 16 bit o alla profondità del file.
//! Sopra i codec il motore per DAW e lettore: `math` (funzioni f32 senza libm),
//! `resample`, `dsp` (filtri ed effetti), `mix` (mixer in tempo reale) e
//! `synth` (strumenti virtuali), tutti a blocchi e senza allocare mentre suonano.
pub mod aac;
pub mod ac3;
pub mod aiff;
pub mod alac;
pub mod dsp;
pub mod flac;
pub mod fx;
pub mod math;
pub mod mix;
pub mod mp3;
pub mod opus;
pub mod phys;
pub mod resample;
pub mod sf2;
pub mod sfz;
pub(crate) mod stream;
pub mod synth;
pub mod tune;
pub mod vorbis;
pub mod wav;

pub use stream::Stream;

use crate::{Error, Pcm, Result};
use alloc::{string::String, vec::Vec};

/// Formati audio noti.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Wav,
    Aiff,
    Flac,
    Mp3,
    /// Ogg (Vorbis, Opus o FLAC dentro).
    Ogg,
    /// Solo suono in un altro contenitore: M4A (AAC, Apple Lossless), MKA, AAC con ADTS.
    Track,
}

/// Caratteristiche lette dall'intestazione, senza decodificare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Meta {
    pub rate: u32,
    pub channels: u16,
    /// Bit per campione nel file.
    pub bits: u16,
    /// Fotogrammi totali (0 se ignoti).
    pub frames: u64,
}

impl Meta {
    /// Durata in millisecondi (0 se ignota).
    pub fn ms(&self) -> u64 {
        if self.rate == 0 { 0 } else { self.frames.saturating_mul(1000) / self.rate as u64 }
    }
}

/// Riconosce il formato dai primi byte.
pub fn sniff(b: &[u8]) -> Option<Format> {
    Some(match b {
        [b'R', b'I', b'F', b'F' | b'6', _, _, _, _, b'W', b'A', b'V', b'E', ..] => Format::Wav,
        [b'F', b'O', b'R', b'M', _, _, _, _, b'A', b'I', b'F', b'F' | b'C', ..] => Format::Aiff,
        [b'f', b'L', b'a', b'C', ..] => Format::Flac,
        [b'O', b'g', b'g', b'S', ..] => Format::Ogg,
        [b'I', b'D', b'3', ..] => Format::Mp3,
        [0xFF, x, ..] if x & 0xE0 == 0xE0 && x & 0x06 != 0 => Format::Mp3,
        _ if stream::only_sound(b) => Format::Track,
        _ => return None,
    })
}

/// Decodifica tutto il file in PCM i16; di un filmato, il suono.
pub fn decode(b: &[u8]) -> Result<Pcm> {
    match sniff(b) {
        Some(Format::Wav) => wav::decode(b),
        Some(Format::Aiff) => aiff::decode(b),
        Some(Format::Flac) => flac::decode(b),
        Some(Format::Mp3) => mp3::decode(b),
        Some(Format::Ogg) if !stream::not_vorbis(b) => vorbis::decode(b),
        _ => stream::decode(b),
    }
}

/// Legge solo l'intestazione.
pub fn meta(b: &[u8]) -> Result<Meta> {
    match sniff(b).ok_or(Error::Format)? {
        Format::Wav => wav::meta(b),
        Format::Aiff => aiff::meta(b),
        Format::Flac => flac::meta(b),
        Format::Mp3 => mp3::meta(b),
        Format::Ogg if stream::not_vorbis(b) => stream::ogg_meta(b),
        Format::Ogg => vorbis::meta(b),
        Format::Track => stream::track_meta(b),
    }
}

/// La stessa cosa da un file di `size` byte di cui si ha solo l'inizio: la durata è quella che il file dichiara, o in
/// proporzione ai byte.
pub fn meta_testa(b: &[u8], size: u64) -> Result<Meta> {
    let mut m = meta(b)?;
    if (b.len() as u64) < size {
        let (dice, da) = if sniff(b) == Some(Format::Mp3) { mp3::dichiara(b) } else { (None, 0) };
        m.frames = dice.unwrap_or(m.frames.saturating_mul(size.saturating_sub(da)) / (b.len() as u64).saturating_sub(da).max(1));
    }
    Ok(m)
}

/// Tag del brano (ID3, commenti Vorbis); stringhe vuote e 0 dove mancano.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: u32,
    pub track: u32,
    /// Numero del disco (0 = non indicato).
    pub disc: u32,
    pub genre: String,
    /// Copertina così com'è nel file (JPEG o PNG).
    pub cover: Option<Vec<u8>>,
}

/// Tag del brano; vuoti per i formati che non ne hanno.
pub fn tags(b: &[u8]) -> Tags {
    match sniff(b) {
        Some(Format::Mp3) => mp3::tags(b),
        Some(Format::Ogg) if stream::not_vorbis(b) => stream::ogg_tags(b),
        Some(Format::Ogg) => vorbis::tags(b),
        Some(Format::Flac) => flac::tags(b),
        Some(Format::Track) => stream::track_tags(b),
        _ => Tags::default(),
    }
}

/// Codifica a 16 bit.
pub fn encode(p: &Pcm, f: Format) -> Result<Vec<u8>> {
    if p.channels == 0 || p.rate == 0 || !p.data.len().is_multiple_of(p.channels as usize) {
        return Err(Error::Corrupt);
    }
    match f {
        Format::Wav => Ok(wav::encode(p)),
        Format::Aiff => Ok(aiff::encode(p)),
        Format::Flac => flac::encode(p),
        Format::Mp3 | Format::Ogg | Format::Track => Err(Error::Unsupported),
    }
}

/// Campioni interi di `bits` bit (allineati a sinistra in byte interi) → i16.
/// `le`: little endian; `unsigned8`: gli 8 bit sono senza segno (WAV).
pub(crate) fn to_i16(d: &[u8], bits: u16, le: bool, unsigned8: bool) -> Result<Vec<i16>> {
    let n = bits.div_ceil(8) as usize;
    match n {
        1 => Ok(d.iter().map(|&x| if unsigned8 { (x as i16 - 128) << 8 } else { (x as i8 as i16) << 8 }).collect()),
        2..=4 => Ok(d
            .chunks_exact(n)
            .map(|s| if le { i16::from_le_bytes([s[n - 2], s[n - 1]]) } else { i16::from_be_bytes([s[0], s[1]]) })
            .collect()),
        _ => Err(Error::Unsupported),
    }
}

#[cfg(test)]
pub(crate) fn tone(rate: u32, channels: u16, frames: usize) -> Pcm {
    // Due sinusoidi approssimate (parabole) e un po' di rumore deterministico.
    let mut s = 1u32;
    let mut data = Vec::new();
    for i in 0..frames {
        for c in 0..channels as usize {
            let t = ((i * (3 + c) * 7) % 400) as i32 - 200;
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            data.push(((200 * 200 - t * t) / 2 - 10000 + (s >> 22) as i32 - 512) as i16);
        }
    }
    Pcm { rate, channels, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_all() {
        for ch in [1u16, 2, 3] {
            let p = tone(44100, ch, 10001);
            for f in [Format::Wav, Format::Aiff, Format::Flac] {
                let b = encode(&p, f).unwrap();
                assert_eq!(sniff(&b), Some(f));
                assert_eq!(decode(&b).unwrap(), p, "{f:?} {ch}");
                let m = meta(&b).unwrap();
                assert_eq!((m.rate, m.channels, m.frames), (44100, ch, 10001));
            }
        }
    }

    #[test]
    fn flac_compresses() {
        let p = tone(48000, 2, 48000);
        let b = encode(&p, Format::Flac).unwrap();
        assert!(b.len() < p.data.len() * 2 * 85 / 100, "{}", b.len());
    }

    #[test]
    fn bad_input() {
        let p = tone(22050, 2, 3000);
        for f in [Format::Wav, Format::Aiff, Format::Flac] {
            let b = encode(&p, f).unwrap();
            let mut s = 7u32;
            for k in 0..2000 {
                let mut x = b.clone();
                if k % 3 == 0 {
                    x.truncate(k * 7 % b.len());
                } else {
                    for _ in 0..4 {
                        s = s.wrapping_mul(1103515245).wrapping_add(12345);
                        let i = (s >> 8) as usize % x.len();
                        x[i] ^= (s >> 3) as u8;
                    }
                }
                let _ = decode(&x);
                let _ = meta(&x);
            }
        }
    }

    /// File prodotti da ffmpeg, confrontati con la sua decodifica in s16.
    #[test]
    fn ffmpeg_fixtures() {
        let raw = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone.s16"));
        let want: Vec<i16> = raw.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        let files: [&[u8]; 6] = [
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone16.wav")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone24.wav")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tonef32.wav")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone.aiff")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone16.flac")),
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone24.flac")),
        ];
        for (k, f) in files.iter().enumerate() {
            let p = decode(f).unwrap();
            assert_eq!((p.rate, p.channels), (44100, 2), "file {k}");
            assert_eq!(p.data.len(), want.len(), "file {k}");
            let bad = p.data.iter().zip(&want).filter(|(a, b)| (**a as i32 - **b as i32).abs() > 1).count();
            assert_eq!(bad, 0, "file {k}");
        }
    }

    /// Il flusso dà gli stessi campioni della decodifica intera, anche dopo `seek`
    /// (MP3: a meno di qualche unità, la riserva di bit riparte da zero).
    #[test]
    fn stream_and_seek() {
        extern crate std;
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
        for n in ["m3_cbr44.mp3", "m3_vbr48.mp3", "m3_lsf22m.mp3", "m2_48.mp2", "vo_lib44.ogg", "vo_lib51.ogg", "vo_lib8m.ogg"] {
            let b = std::fs::read(alloc::format!("{dir}{n}")).unwrap();
            let all = decode(&b).unwrap();
            let mut s = Stream::open(b.clone()).unwrap();
            assert_eq!((s.rate, s.channels, s.frames), (all.rate, all.channels, all.frames() as u64), "{n}");
            let mut got = Vec::new();
            while let Some(x) = s.next_frame() {
                got.extend_from_slice(x);
            }
            assert!(got == all.data, "{n}");
            let ch = all.channels as usize;
            for t in [0, 1, 1000, 5000, all.frames() as u64 * 2 / 3, all.frames() as u64 + 9] {
                s.seek(t);
                let mut got = Vec::new();
                while got.len() < 3000 * ch {
                    let Some(x) = s.next_frame() else { break };
                    got.extend_from_slice(x);
                }
                let want = &all.data[(t as usize * ch).min(all.data.len())..];
                let n2 = got.len().min(want.len());
                assert!(n2 >= want.len().min(3000 * ch), "{n} @{t}");
                let err = got[..n2].iter().zip(want).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap_or(0);
                assert!(err <= 2, "{n} @{t}: {err}");
            }
        }
    }
}
