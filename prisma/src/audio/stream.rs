//! Lettura a pezzi: un brano suona senza decodificarlo tutto, a 16 bit (`next_frame`) o a piena
//! profondità (`next_q31`). MP3, Vorbis e Opus un pacchetto alla volta, FLAC un fotogramma, WAV e
//! AIFF direttamente dai byte del file.
use super::{aiff, flac, mp3, opus, sniff, vorbis, wav, Format, Meta, Tags};
use crate::container::{demux, ogg, Codec, Packet, Track};
use crate::{Error, Pcm, Result};
use alloc::{boxed::Box, vec::Vec};

/// `B` tiene i byte del file (`&[u8]`, oppure `Vec<u8>` o `Arc<[u8]>` per un flusso indipendente).
pub struct Stream<B: AsRef<[u8]>> {
    pub rate: u32,
    pub channels: u16,
    /// Fotogrammi in tutto (0 se ignoti).
    pub frames: u64,
    src: Src<B>,
    wide: Vec<i32>,
    short: Vec<i16>,
}

enum Src<B: AsRef<[u8]>> {
    Mp3(Box<mp3::Mp3Decoder<B>>),
    Vorbis(Box<vorbis::VorbisDecoder<B>>),
    Opus(Box<Opus>),
    Flac(B, flac::Reader),
    Raw(B, Raw),
    /// Pacchetti di una traccia, dal decoder del registro (`codec`).
    Packets(Box<Packets>),
    /// PCM già decodificato e prossimo campione.
    Pcm(Vec<i16>, usize),
}

/// Campioni dati per volta dai formati che non hanno pacchetti.
const STEP: usize = 4096;

impl<B: AsRef<[u8]>> Stream<B> {
    pub fn open(b: B) -> Result<Stream<B>> {
        let d = b.as_ref();
        let m = super::meta(d)?;
        let src = match sniff(d).ok_or(Error::Format)? {
            Format::Mp3 => Src::Mp3(Box::new(mp3::Mp3Decoder::new(b)?)),
            Format::Ogg if is_opus(d) => Src::Opus(Box::new(Opus::open(d)?)),
            Format::Ogg => Src::Vorbis(Box::new(vorbis::VorbisDecoder::new(b)?)),
            Format::Flac => {
                let r = flac::Reader::new(d)?;
                Src::Flac(b, r)
            }
            Format::Wav => {
                let r = wav::raw(d)?.1;
                Src::Raw(b, r)
            }
            Format::Aiff => {
                let r = aiff::raw(d)?.1;
                Src::Raw(b, r)
            }
        };
        Ok(Stream { rate: m.rate, channels: m.channels, frames: m.frames, src, wide: Vec::new(), short: Vec::new() })
    }

    /// Flusso da PCM già in memoria.
    pub fn pcm(p: Pcm) -> Stream<B> {
        Stream { rate: p.rate, channels: p.channels, frames: p.frames() as u64, src: Src::Pcm(p.data, 0), wide: Vec::new(), short: Vec::new() }
    }

    /// Traccia di un contenitore con un decoder a pacchetti del registro (`codec`), come AAC.
    /// `packets` sono i pacchetti della traccia in ordine.
    pub fn from_track(t: &Track, packets: Vec<Packet>) -> Result<Stream<B>> {
        let dec = crate::codec::audio_decoder(t)?;
        let (rate, channels) = (dec.rate(), dec.channels());
        let frames = if t.duration_ms > 0 { t.duration_ms * rate as u64 / 1000 } else { (packets.len() * dec.frame_len()) as u64 };
        let src = Src::Packets(Box::new(Packets { dec, pk: packets, next: 0, drop: 0 }));
        Ok(Stream { rate, channels, frames, src, wide: Vec::new(), short: Vec::new() })
    }

    /// La prima traccia audio di un filmato (MP4, MKV, AVI, TS…) con un decoder a pacchetti
    /// del registro (AAC…); gli altri codec li legge `open` o il chiamante.
    pub fn from_container(file: &[u8]) -> Result<Stream<B>> {
        let d = demux(file)?;
        let t = d.tracks.iter().find(|t| !t.video && matches!(crate::codec::find(t.codec).map(|e| e.make), Some(crate::codec::Make::Audio(_)))).ok_or(Error::Unsupported)?;
        let mut pk: Vec<Packet> = d.packets.iter().filter(|p| p.track == t.id).cloned().collect();
        pk.sort_by_key(|p| p.dts);
        Stream::from_track(t, pk)
    }

    /// Prossimi campioni interlacciati, a 16 bit; `None` alla fine.
    pub fn next_frame(&mut self) -> Option<&[i16]> {
        if matches!(self.src, Src::Flac(..) | Src::Raw(..)) {
            self.next_q31()?;
            self.short.clear();
            self.short.extend(self.wide.iter().map(|x| (x.saturating_add(1 << 15) >> 16) as i16));
            return Some(&self.short);
        }
        narrow(&mut self.src, &mut self.short, self.channels)
    }

    /// Prossimi campioni interlacciati, Q31, con tutti i bit del file; `None` alla fine.
    pub fn next_q31(&mut self) -> Option<&[i32]> {
        let ok = match &mut self.src {
            Src::Flac(b, r) => r.next(b.as_ref(), &mut self.wide),
            Src::Raw(b, r) => r.next(b.as_ref(), STEP * self.channels.max(1) as usize, &mut self.wide),
            _ => {
                self.wide.clear();
                let got = narrow(&mut self.src, &mut self.short, self.channels);
                got.map(|s| self.wide.extend(s.iter().map(|&x| (x as i32) << 16))).is_some()
            }
        };
        ok.then_some(&self.wide[..])
    }

    /// Riparte dal fotogramma `t`.
    pub fn seek(&mut self, t: u64) {
        let ch = self.channels.max(1) as usize;
        match &mut self.src {
            Src::Mp3(d) => d.seek(t),
            Src::Vorbis(d) => d.seek(t),
            Src::Opus(d) => d.seek(t),
            Src::Packets(d) => d.seek(t),
            Src::Flac(b, r) => r.seek(b.as_ref(), t),
            Src::Raw(_, r) => r.i = (t as usize).saturating_mul(ch),
            Src::Pcm(d, i) => *i = (t as usize).saturating_mul(ch).min(d.len() / ch * ch),
        }
    }
}

/// I prossimi campioni di chi dà 16 bit.
fn narrow<'a, B: AsRef<[u8]>>(src: &'a mut Src<B>, buf: &'a mut Vec<i16>, ch: u16) -> Option<&'a [i16]> {
    match src {
        Src::Mp3(d) => d.next_frame(),
        Src::Vorbis(d) => d.next_frame(),
        Src::Opus(d) => d.next(buf).then_some(&buf[..]),
        Src::Packets(d) => d.next(ch.max(1) as usize, buf).then_some(&buf[..]),
        Src::Pcm(d, i) => {
            let a = (*i).min(d.len());
            *i = (a + STEP * ch.max(1) as usize).min(d.len());
            (a < *i).then(|| &d[a..*i])
        }
        Src::Flac(..) | Src::Raw(..) => None,
    }
}

/// Tutto il file in PCM a 16 bit, con `Stream`.
pub(super) fn decode(b: &[u8]) -> Result<Pcm> {
    let mut s = Stream::open(b)?;
    let mut data = Vec::new();
    while let Some(f) = s.next_frame() {
        data.extend_from_slice(f);
    }
    Ok(Pcm { rate: s.rate, channels: s.channels, data })
}

// ------------------------------------------------------------ WAV e AIFF

/// Come è scritto un campione.
#[derive(Clone, Copy)]
pub(super) enum Num {
    /// Fino a 8 bit senza segno.
    U8,
    /// Interi col segno, allineati a sinistra in byte interi.
    Le,
    Be,
    F32,
    F64,
}

/// I campioni di un file non compresso: dove stanno e il prossimo da leggere.
pub(super) struct Raw {
    num: Num,
    size: usize,
    at: usize,
    n: usize,
    i: usize,
}

impl Raw {
    /// `d` è un pezzo di `b`, lungo un numero intero di campioni.
    pub fn new(b: &[u8], d: &[u8], num: Num, size: usize) -> Raw {
        Raw { num, size, at: (d.as_ptr() as usize).saturating_sub(b.as_ptr() as usize), n: d.len() / size, i: 0 }
    }

    fn next(&mut self, b: &[u8], step: usize, out: &mut Vec<i32>) -> bool {
        let (a, z) = (self.i.min(self.n), (self.i.saturating_add(step)).min(self.n));
        self.i = z;
        out.clear();
        let d = b.get(self.at + a * self.size..self.at + z * self.size).unwrap_or(&[]);
        let int = |it: &mut dyn Iterator<Item = &u8>| it.fold(0u32, |v, &x| v >> 8 | (x as u32) << 24) as i32;
        out.extend(d.chunks_exact(self.size).map(|s| match self.num {
            Num::U8 => (s[0] as i32 - 128) << 24,
            Num::Le => int(&mut s.iter()),
            Num::Be => int(&mut s.iter().rev()),
            Num::F32 => q31(f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64),
            Num::F64 => q31(f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])),
        }));
        !out.is_empty()
    }
}

fn q31(x: f64) -> i32 {
    (x * 2_147_483_648.0) as i32 // la conversione satura
}

// ------------------------------------------------------------ pacchetti del registro

/// Una traccia audio a pacchetti (AAC…) letta un pacchetto alla volta.
struct Packets {
    dec: Box<dyn crate::codec::AudioDecoder>,
    pk: Vec<Packet>,
    next: usize,
    /// Fotogrammi da scartare all'inizio dei prossimi pacchetti (dopo un salto).
    drop: usize,
}

impl Packets {
    fn next(&mut self, ch: usize, out: &mut Vec<i16>) -> bool {
        while let Some(p) = self.pk.get(self.next) {
            self.next += 1;
            out.clear();
            // un pacchetto rotto si salta: l'audio prosegue
            if self.dec.decode(&p.data, out).is_err() {
                continue;
            }
            let d = self.drop.min(out.len() / ch);
            self.drop -= d;
            out.drain(..d * ch);
            if !out.is_empty() {
                return true;
            }
        }
        out.clear();
        false
    }

    /// Riparte dal fotogramma `t`, con un pacchetto d'innesco per la sovrapposizione: `drop` lo conta già.
    fn seek(&mut self, t: u64) {
        let n = self.dec.frame_len().max(1) as u64;
        self.next = ((t / n) as usize).saturating_sub(1).min(self.pk.len());
        self.dec.reset();
        self.drop = (t - self.next as u64 * n) as usize;
    }
}

// ------------------------------------------------------------ Opus in Ogg

/// È Opus, e non Vorbis, dentro la prima pagina Ogg?
pub(super) fn is_opus(b: &[u8]) -> bool {
    b.get(26).and_then(|&n| b.get(27 + n as usize..)).is_some_and(|p| p.starts_with(b"OpusHead"))
}

pub(super) struct Opus {
    pk: Vec<Packet>,
    head: Vec<u8>,
    dec: opus::OpusDecoder,
    i: usize,
    /// Campioni da scartare: l'avvio del decodificatore, o ciò che precede il punto cercato.
    skip: usize,
    frames: u64,
    pub tags: Tags,
}

impl Opus {
    pub fn open(b: &[u8]) -> Result<Opus> {
        let d = demux(b)?;
        let t = d.tracks.into_iter().find(|t| t.codec == Codec::Opus).ok_or(Error::Unsupported)?;
        let dec = opus::OpusDecoder::new(&t.codec_private)?;
        let pk = d.packets.into_iter().filter(|p| p.track == t.id).collect();
        let tags = Tags { title: d.meta.title, artist: d.meta.artist, album: d.meta.album, genre: d.meta.genre, ..Tags::default() };
        let frames = ogg::info(b).map_or(0, |i| i.2 * 48);
        Ok(Opus { pk, head: t.codec_private, skip: dec.pre_skip as usize, dec, i: 0, frames, tags })
    }

    pub fn meta(&self) -> Meta {
        Meta { rate: 48_000, channels: self.dec.channels, bits: 16, frames: self.frames }
    }

    fn next(&mut self, out: &mut Vec<i16>) -> bool {
        let ch = self.dec.channels as usize;
        while let Some(p) = self.pk.get(self.i) {
            self.i += 1;
            out.clear();
            let n = self.dec.decode(&p.data, out).unwrap_or(0);
            let cut = self.skip.min(n);
            self.skip -= cut;
            out.drain(..(cut * ch).min(out.len()));
            if !out.is_empty() {
                return true;
            }
        }
        out.clear();
        false
    }

    /// Riparte 80 ms prima di `t`, come chiede il formato: il decodificatore si assesta.
    fn seek(&mut self, t: u64) {
        let t = t.min(1 << 40) as i64;
        if let Ok(d) = opus::OpusDecoder::new(&self.head) {
            self.dec = d;
        }
        self.i = self.pk.partition_point(|p| p.pts <= t - 3840).saturating_sub(1);
        // I tempi partono da -`pre_skip`.
        self.skip = self.pk.get(self.i).map_or(0, |p| (t - p.pts).max(0) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{encode, tone};
    use alloc::vec;

    fn all(s: &mut Stream<&[u8]>) -> Vec<i32> {
        let mut v = Vec::new();
        while let Some(x) = s.next_q31() {
            v.extend_from_slice(x);
        }
        v
    }

    /// Un WAV con questi byte come campioni.
    fn wav(tag: u16, ch: u16, bits: u16, d: &[u8]) -> Vec<u8> {
        let mut o = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        o.extend([tag.to_le_bytes(), ch.to_le_bytes()].concat());
        o.extend([96_000u32.to_le_bytes(), 0u32.to_le_bytes()].concat());
        o.extend([0u16.to_le_bytes(), bits.to_le_bytes()].concat());
        o.extend(b"data");
        o.extend((d.len() as u32).to_le_bytes());
        o.extend(d);
        o
    }

    #[test]
    fn ogni_profondita_intera() {
        let q = [i32::MIN, -1_234_567_890, 0, 1 << 24, 987_654_321, i32::MAX];
        for bits in [8u16, 16, 24, 32] {
            let n = bits as usize / 8;
            let d: Vec<u8> = q.iter().flat_map(|x| x.to_le_bytes()[4 - n..].to_vec()).map(|b| if n == 1 { b ^ 0x80 } else { b }).collect();
            let f = wav(1, 2, bits, &d);
            let want: Vec<i32> = q.iter().map(|x| x >> (32 - bits) << (32 - bits)).collect();
            assert_eq!(all(&mut Stream::open(&f[..]).unwrap()), want, "{bits} bit");
        }
        let v = [-1.0f64, -0.25, 0.5, 2.0];
        let want = vec![i32::MIN, -(1 << 29), 1 << 30, i32::MAX];
        let d: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        assert_eq!(all(&mut Stream::open(&wav(3, 1, 64, &d)[..]).unwrap()), want);
        let d: Vec<u8> = v.iter().flat_map(|x| (*x as f32).to_le_bytes()).collect();
        assert_eq!(all(&mut Stream::open(&wav(3, 1, 32, &d)[..]).unwrap()), want);
    }

    /// Opus in Ogg: la durata dichiarata è quella che suona (al più una coda di un pacchetto).
    #[test]
    fn opus_dura_quanto_dice() {
        let b = include_bytes!("../../tests/data/ct_opus.ogg");
        let mut s = Stream::open(&b[..]).unwrap();
        let (n, ch) = (s.frames as usize, s.channels as usize);
        assert!(n.abs_diff(24_000) < 100, "{n}");
        assert!((n..n + 960).contains(&(all(&mut s).len() / ch)));
    }

    #[test]
    fn salti_esatti() {
        let p = tone(44_100, 2, 200_000);
        let want: Vec<i32> = p.data.iter().map(|&x| (x as i32) << 16).collect();
        for f in [Format::Wav, Format::Aiff, Format::Flac] {
            let b = encode(&p, f).unwrap();
            let mut s = Stream::open(&b[..]).unwrap();
            assert_eq!((s.rate, s.frames), (44_100, 200_000));
            assert!(all(&mut s) == want, "{f:?}");
            for t in [0u64, 1, 4095, 4096, 77_777, 199_999] {
                s.seek(t);
                assert!(all(&mut s) == want[t as usize * 2..], "{f:?} da {t}");
            }
            s.seek(200_000);
            assert!(s.next_q31().is_none());
        }
    }
}
