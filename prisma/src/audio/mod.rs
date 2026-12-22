//! Codec audio: riconoscimento, decodifica in `Pcm` i16 e codifica.
//! WAV, AIFF/AIFC e FLAC in lettura e scrittura; MP1/MP2/MP3 e Ogg Vorbis in lettura,
//! con i tag (`tags`); pacchetti Opus (da WebM/Ogg) con `opus::OpusDecoder`.
//! Sopra i codec il motore per DAW e lettore: `math` (funzioni f32 senza libm),
//! `resample`, `dsp` (filtri ed effetti), `mix` (mixer in tempo reale) e
//! `synth` (strumenti virtuali), tutti a blocchi e senza allocare mentre suonano.
pub mod aac;
mod aac_tab;
pub mod aiff;
pub mod dsp;
pub mod flac;
pub mod math;
pub mod mix;
pub mod mp3;
pub mod opus;
pub mod phys;
pub mod resample;
pub mod sf2;
pub mod sfz;
pub mod synth;
pub mod tune;
pub mod vorbis;
pub mod wav;

use crate::{Error, Pcm, Result};
use alloc::{boxed::Box, string::String, vec::Vec};

/// Formati audio noti.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Wav,
    Aiff,
    Flac,
    Mp3,
    /// Ogg (Vorbis, Opus o FLAC dentro).
    Ogg,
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
        _ => return None,
    })
}

/// Decodifica tutto il file in PCM i16.
pub fn decode(b: &[u8]) -> Result<Pcm> {
    match sniff(b).ok_or(Error::Format)? {
        Format::Wav => wav::decode(b),
        Format::Aiff => aiff::decode(b),
        Format::Flac => flac::decode(b),
        Format::Mp3 => mp3::decode(b),
        Format::Ogg => vorbis::decode(b),
    }
}

/// Legge solo l'intestazione.
pub fn meta(b: &[u8]) -> Result<Meta> {
    match sniff(b).ok_or(Error::Format)? {
        Format::Wav => wav::meta(b),
        Format::Aiff => aiff::meta(b),
        Format::Flac => flac::meta(b),
        Format::Mp3 => mp3::meta(b),
        Format::Ogg => vorbis::meta(b),
    }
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
        Some(Format::Ogg) => vorbis::tags(b),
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
        Format::Mp3 | Format::Ogg => Err(Error::Unsupported),
    }
}

/// Lettura a pezzi per suonare senza decodificare tutto: MP3 e Vorbis un fotogramma
/// alla volta, gli altri formati decodificati all'apertura e dati a blocchi.
/// `B` tiene i byte del file (`&[u8]`, oppure `Vec<u8>` per un flusso indipendente).
pub struct Stream<B: AsRef<[u8]>> {
    pub rate: u32,
    pub channels: u16,
    /// Fotogrammi in tutto (0 se ignoti).
    pub frames: u64,
    src: Src<B>,
}

enum Src<B: AsRef<[u8]>> {
    Mp3(Box<mp3::Mp3Decoder<B>>),
    Vorbis(Box<vorbis::VorbisDecoder<B>>),
    /// PCM già decodificato e prossimo fotogramma.
    Pcm(Vec<i16>, usize),
    /// Pacchetti di una traccia, decodificati uno alla volta dal decoder del registro.
    Packets(Box<PacketSrc>),
}

/// Una traccia audio a pacchetti (AAC…) letta un pacchetto alla volta.
pub struct PacketSrc {
    dec: Box<dyn crate::codec::AudioDecoder>,
    pk: Vec<crate::container::Packet>,
    next: usize,
    buf: Vec<i16>,
    /// Fotogrammi da scartare all'inizio del prossimo pacchetto decodificato (dopo un salto).
    drop: usize,
}

impl<B: AsRef<[u8]>> Stream<B> {
    pub fn open(b: B) -> Result<Stream<B>> {
        let m = meta(b.as_ref())?;
        let src = match sniff(b.as_ref()) {
            Some(Format::Mp3) => Src::Mp3(Box::new(mp3::Mp3Decoder::new(b)?)),
            Some(Format::Ogg) => Src::Vorbis(Box::new(vorbis::VorbisDecoder::new(b)?)),
            _ => return Ok(Stream::pcm(decode(b.as_ref())?)),
        };
        Ok(Stream { rate: m.rate, channels: m.channels, frames: m.frames, src })
    }

    /// Traccia di un contenitore con un decoder a pacchetti del registro (`codec`), come AAC.
    /// `packets` sono i pacchetti della traccia in ordine.
    pub fn from_track(t: &crate::container::Track, packets: Vec<crate::container::Packet>) -> Result<Stream<B>> {
        let dec = crate::codec::audio_decoder(t)?;
        let (rate, channels) = (dec.rate(), dec.channels());
        let frames = if t.duration_ms > 0 { t.duration_ms * rate as u64 / 1000 } else { (packets.len() * dec.frame_len()) as u64 };
        let src = Src::Packets(Box::new(PacketSrc { dec, pk: packets, next: 0, buf: Vec::new(), drop: 0 }));
        Ok(Stream { rate, channels, frames, src })
    }

    /// La prima traccia audio di un filmato (MP4, MKV, AVI, TS…) con un decoder a pacchetti
    /// del registro (AAC…); gli altri codec li legge `open` o il chiamante.
    pub fn from_container(file: &[u8]) -> Result<Stream<B>> {
        let d = crate::container::demux(file)?;
        let t = d.tracks.iter().find(|t| !t.video && matches!(crate::codec::find(t.codec).map(|e| e.make), Some(crate::codec::Make::Audio(_)))).ok_or(Error::Unsupported)?;
        let mut pk: Vec<crate::container::Packet> = d.packets.iter().filter(|p| p.track == t.id).cloned().collect();
        pk.sort_by_key(|p| p.dts);
        Stream::from_track(t, pk)
    }

    /// Flusso da PCM già in memoria.
    pub fn pcm(p: Pcm) -> Stream<B> {
        Stream { rate: p.rate, channels: p.channels, frames: p.frames() as u64, src: Src::Pcm(p.data, 0) }
    }

    /// Prossimi campioni interlacciati; `None` alla fine.
    pub fn next_frame(&mut self) -> Option<&[i16]> {
        let ch = self.channels.max(1) as usize;
        match &mut self.src {
            Src::Mp3(d) => d.next_frame(),
            Src::Vorbis(d) => d.next_frame(),
            Src::Pcm(d, i) => {
                let a = (*i * ch).min(d.len());
                let b = (a + 4096 * ch).min(d.len());
                *i += 4096;
                (a < b).then(|| &d[a..b])
            }
            Src::Packets(s) => s.next_frame(ch),
        }
    }

    /// Riparte dal fotogramma `t`.
    pub fn seek(&mut self, t: u64) {
        match &mut self.src {
            Src::Mp3(d) => d.seek(t),
            Src::Vorbis(d) => d.seek(t),
            Src::Pcm(d, i) => *i = t.min((d.len() / self.channels.max(1) as usize) as u64) as usize,
            Src::Packets(s) => s.seek(t, self.channels.max(1) as usize),
        }
    }
}

impl PacketSrc {
    fn next_frame(&mut self, ch: usize) -> Option<&[i16]> {
        loop {
            let p = self.pk.get(self.next)?;
            self.next += 1;
            self.buf.clear();
            // un pacchetto rotto si salta: l'audio prosegue
            if self.dec.decode(&p.data, &mut self.buf).is_err() || self.buf.is_empty() {
                continue;
            }
            let d = self.drop.min(self.buf.len() / ch) * ch;
            self.drop -= d / ch;
            if d < self.buf.len() {
                self.buf.drain(..d);
                return Some(&self.buf);
            }
        }
    }

    /// Riparte dal fotogramma `t`, con un pacchetto d'innesco per la sovrapposizione.
    fn seek(&mut self, t: u64, _ch: usize) {
        let n = self.dec.frame_len().max(1) as u64;
        let at = (t / n) as usize;
        let start = at.saturating_sub(1).min(self.pk.len());
        self.dec.reset();
        self.next = start;
        self.drop = (t - start as u64 * n) as usize;
        // il pacchetto d'innesco si decodifica e si scarta: `drop` lo conta già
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
