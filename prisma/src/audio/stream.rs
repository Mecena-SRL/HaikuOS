//! Lettura a pezzi: un brano suona senza decodificarlo tutto, a 16 bit (`next_frame`) o a piena
//! profondità (`next_q31`). MP3, Vorbis, Opus, AAC e ALAC un pacchetto alla volta, FLAC un fotogramma, WAV e
//! AIFF direttamente dai byte del file. `track` fa lo stesso col suono di un filmato.
use super::{aac, aiff, alac, flac, mp3, opus, sniff, vorbis, wav, Format, Meta, Tags};
use crate::container::{self, demux, mp4, ogg, opus_samples, Codec, Demuxed, Packet, Track};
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
    /// Fotogrammi di silenzio prima della traccia (in un filmato può partire dopo le immagini), e quanti ne restano.
    lead: u64,
    pad: u64,
}

enum Src<B: AsRef<[u8]>> {
    Mp3(Box<mp3::Mp3Decoder<B>>),
    Vorbis(Box<vorbis::VorbisDecoder<B>>),
    Packs(Box<Packs>),
    /// Traccia presa da un contenitore, coi suoi byte.
    Inner(Box<Stream<Vec<u8>>>),
    Flac(B, flac::Reader),
    Raw(B, Raw),
    /// PCM già decodificato e prossimo campione.
    Pcm(Vec<i16>, usize),
}

/// Campioni dati per volta dai formati che non hanno pacchetti.
const STEP: usize = 4096;

impl<B: AsRef<[u8]>> Stream<B> {
    pub fn open(b: B) -> Result<Stream<B>> {
        let d = b.as_ref();
        if sniff(d) == Some(Format::Track) {
            let mut s = Stream::track(&mut demux(d)?).ok_or(Error::Unsupported)?;
            // Senza immagini da aspettare un brano comincia subito.
            s.frames -= s.lead;
            (s.lead, s.pad) = (0, 0);
            return Ok(Stream::of(s.rate, s.channels, s.frames, Src::Inner(Box::new(s))));
        }
        let m = super::meta(d)?;
        let src = match sniff(d).ok_or(Error::Format)? {
            Format::Track => return Err(Error::Format),
            Format::Mp3 => Src::Mp3(Box::new(mp3::Mp3Decoder::new(b)?)),
            Format::Ogg if not_vorbis(d) => Src::Inner(Box::new(Stream::track(&mut demux(d)?).ok_or(Error::Unsupported)?)),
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
        Ok(Stream::of(m.rate, m.channels, m.frames, src))
    }

    fn of(rate: u32, channels: u16, frames: u64, src: Src<B>) -> Stream<B> {
        Stream { rate, channels, frames, src, wide: Vec::new(), short: Vec::new(), lead: 0, pad: 0 }
    }

    /// Flusso da PCM già in memoria.
    pub fn pcm(p: Pcm) -> Stream<B> {
        Stream::of(p.rate, p.channels, p.frames() as u64, Src::Pcm(p.data, 0))
    }

    /// Prossimi campioni interlacciati, a 16 bit; `None` alla fine.
    pub fn next_frame(&mut self) -> Option<&[i16]> {
        if self.pad > 0 || matches!(self.src, Src::Flac(..) | Src::Raw(..) | Src::Packs(..) | Src::Inner(..)) {
            self.next_q31()?;
            self.short.clear();
            self.short.extend(self.wide.iter().map(|x| (x.saturating_add(1 << 15) >> 16) as i16));
            return Some(&self.short);
        }
        narrow(&mut self.src, self.channels)
    }

    /// Prossimi campioni interlacciati, Q31, con tutti i bit del file; `None` alla fine.
    pub fn next_q31(&mut self) -> Option<&[i32]> {
        if self.pad > 0 {
            let n = self.pad.min(STEP as u64);
            self.pad -= n;
            self.wide.clear();
            self.wide.resize(n as usize * self.channels as usize, 0);
            return Some(&self.wide);
        }
        let ok = match &mut self.src {
            Src::Flac(b, r) => r.next(b.as_ref(), &mut self.wide),
            Src::Raw(b, r) => r.next(b.as_ref(), STEP * self.channels.max(1) as usize, &mut self.wide),
            Src::Packs(d) => d.next(&mut self.wide),
            Src::Inner(s) => {
                self.wide.clear();
                s.next_q31().map(|x| self.wide.extend_from_slice(x)).is_some()
            }
            _ => {
                self.wide.clear();
                let got = narrow(&mut self.src, self.channels);
                got.map(|s| self.wide.extend(s.iter().map(|&x| (x as i32) << 16))).is_some()
            }
        };
        ok.then_some(&self.wide[..])
    }

    /// Riparte dal fotogramma `t`.
    pub fn seek(&mut self, t: u64) {
        let ch = self.channels.max(1) as usize;
        self.pad = self.lead.saturating_sub(t);
        let t = t.saturating_sub(self.lead);
        match &mut self.src {
            Src::Mp3(d) => d.seek(t),
            Src::Vorbis(d) => d.seek(t),
            Src::Packs(d) => d.seek(t),
            Src::Inner(d) => d.seek(t),
            Src::Flac(b, r) => r.seek(b.as_ref(), t),
            Src::Raw(_, r) => r.i = (t as usize).saturating_mul(ch),
            Src::Pcm(d, i) => *i = (t as usize).saturating_mul(ch).min(d.len() / ch * ch),
        }
    }
}

impl Stream<Vec<u8>> {
    /// Il suono di un filmato o di un altro contenitore: la prima traccia che si sa leggere, coi suoi
    /// pacchetti tolti da `d`.
    pub fn track(d: &mut Demuxed) -> Option<Stream<Vec<u8>>> {
        use Codec::{Aac, Alac, Flac, Mp2, Mp3, Opus, Pcm, PcmBe, PcmF32, Vorbis};
        let t = d.tracks.iter().find(|t| heard(t))?;
        let (pk, rest) = core::mem::take(&mut d.packets).into_iter().partition::<Vec<_>, _>(|p| p.track == t.id);
        d.packets = rest;
        let [first, last] = [pk.first()?.pts, pk.last()?.pts].map(|x| x.max(0) as u64);
        let bytes = |head: &[u8]| pk.iter().fold(head.to_vec(), |mut v, p| (v.extend_from_slice(&p.data), v).1);
        let mut s = match t.codec {
            Mp3 | Mp2 => Stream::open(bytes(&[])).ok()?,
            Flac => Stream::open(bytes(&t.codec_private)).ok()?,
            Aac | Alac | Opus | Vorbis => {
                let p = Packs::new(t, pk).ok()?;
                Stream::of(p.rate, p.channels, p.frames(), Src::Packs(Box::new(p)))
            }
            c => {
                let num = match (c, t.bits) {
                    (Pcm, 1..=8) => Num::U8,
                    (Pcm, 9..=32) => Num::Le,
                    (PcmBe, 9..=32) => Num::Be,
                    (PcmF32, _) => Num::F32,
                    _ => return None,
                };
                let (b, ch) = (bytes(&[]), t.channels.max(1));
                let r = Raw::new(&b, &b, num, if c == PcmF32 { 4 } else { t.bits.div_ceil(8) as usize });
                Stream::of(t.rate, ch, (r.n / ch as usize) as u64, Src::Raw(b, r))
            }
        };
        if s.rate == 0 || s.channels == 0 {
            return None;
        }
        let at = |pts: u64| pts.saturating_mul(s.rate as u64) / t.timescale.max(1) as u64;
        s.lead = at(first);
        if s.frames == 0 {
            s.frames = at(last);
        }
        s.pad = s.lead;
        s.frames = s.frames.saturating_add(s.lead);
        Some(s)
    }
}

/// I prossimi campioni di chi dà 16 bit.
fn narrow<B: AsRef<[u8]>>(src: &mut Src<B>, ch: u16) -> Option<&[i16]> {
    match src {
        Src::Mp3(d) => d.next_frame(),
        Src::Vorbis(d) => d.next_frame(),
        Src::Pcm(d, i) => {
            let a = (*i).min(d.len());
            *i = (a + STEP * ch.max(1) as usize).min(d.len());
            (a < *i).then(|| &d[a..*i])
        }
        Src::Flac(..) | Src::Raw(..) | Src::Packs(..) | Src::Inner(..) => None,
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

// ------------------------------------------------------------ Ogg e tracce a pacchetti

/// Nella prima pagina Ogg c'è Opus o FLAC, e non Vorbis?
pub(super) fn not_vorbis(b: &[u8]) -> bool {
    b.get(26).and_then(|&n| b.get(27 + n as usize..)).is_some_and(|p| p.starts_with(b"OpusHead") || p.starts_with(b"\x7fFLAC"))
}

/// Dati e titoli di un Ogg che non è Vorbis.
pub(super) fn ogg_meta(b: &[u8]) -> Result<Meta> {
    let (rate, channels, ms) = ogg::info(b).ok_or(Error::Corrupt)?;
    Ok(Meta { rate, channels, bits: 16, frames: ms * rate as u64 / 1000 })
}

pub(super) fn ogg_tags(b: &[u8]) -> Tags {
    let Ok(crate::container::Meta { title, artist, album, genre, .. }) = demux(b).map(|d| d.meta) else { return Tags::default() };
    Tags { title, artist, album, genre, ..Tags::default() }
}

/// È una traccia che sappiamo suonare?
fn heard(t: &Track) -> bool {
    use Codec::*;
    !t.video && matches!(t.codec, Aac | Alac | Opus | Vorbis | Mp3 | Mp2 | Flac | Pcm | PcmBe | PcmF32)
}

fn head(b: &[u8]) -> Option<container::Reader> {
    container::Reader::open(b.len() as u64, &mut container::from_slice(b)).ok()
}

/// Un contenitore con suono e senza immagini in movimento (una copertina può esserci).
pub(super) fn only_sound(b: &[u8]) -> bool {
    match container::sniff(b) {
        Some(container::Format::Adts) => true,
        Some(container::Format::Mp4 | container::Format::Mkv) => {
            head(b).is_some_and(|r| r.tracks.iter().any(heard) && !r.tracks.iter().any(|t| t.video && !matches!(t.codec, Codec::Mjpeg | Codec::Png)))
        }
        _ => false,
    }
}

/// Dati di una traccia sola, dalle intestazioni: i pacchetti non si leggono.
pub(super) fn track_meta(b: &[u8]) -> Result<Meta> {
    let Some(r) = head(b) else {
        let s = Stream::open(b)?;
        return Ok(Meta { rate: s.rate, channels: s.channels, bits: 16, frames: s.frames });
    };
    let t = r.tracks.iter().find(|t| heard(t)).ok_or(Error::Unsupported)?;
    let (rate, channels, bits) = match t.codec {
        Codec::Aac => aac::Config::read(&t.codec_private).map(|c| (c.rate, c.channels as u16, 16))?,
        Codec::Alac => alac::AlacDecoder::new(&t.codec_private).map(|d| (d.rate, d.channels, d.bits as u16))?,
        _ => (t.rate, t.channels, t.bits.max(16)),
    };
    Ok(Meta { rate, channels, bits, frames: t.duration_ms.saturating_mul(rate as u64) / 1000 })
}

pub(super) fn track_tags(b: &[u8]) -> Tags {
    let m = head(b).map(|r| r.meta).unwrap_or_default();
    let (track, disc, cover) = mp4::album(b);
    Tags { title: m.title, artist: m.artist, album: m.album, genre: m.genre, year: mp3::num(&m.date), track, disc, cover }
}

enum Dec {
    Opus(Box<opus::OpusDecoder>),
    Vorbis(vorbis::VorbisPackets),
    Aac(Box<aac::AacDecoder>),
    Alac(alac::AlacDecoder),
}

/// Opus, Vorbis, AAC o ALAC un pacchetto alla volta, da qualsiasi contenitore.
struct Packs {
    pk: Vec<Packet>,
    codec: Codec,
    head: Vec<u8>,
    ticks: i64,
    dec: Dec,
    /// I 16 bit di chi ne dà 16.
    short: Vec<i16>,
    rate: u32,
    channels: u16,
    /// Campioni di avvio del decodificatore, prima dell'inizio vero.
    pre: usize,
    i: usize,
    /// Campioni da scartare: l'avvio, o ciò che precede il punto cercato.
    skip: usize,
}

impl Packs {
    fn new(t: &Track, pk: Vec<Packet>) -> Result<Packs> {
        let dec = Packs::dec(t.codec, &t.codec_private)?;
        let (rate, channels, pre) = match &dec {
            Dec::Opus(d) => (48_000, d.channels, d.pre_skip as usize),
            Dec::Vorbis(d) => (d.rate, d.channels, 0),
            // L'avvio che il codificatore ha messo davanti, detto dai tempi prima dello zero.
            Dec::Aac(d) => (d.rate, d.channels, (pk.first().map_or(0, |p| -p.pts.clamp(-1 << 40, 0)) as u64 * d.rate as u64 / t.timescale.max(1) as u64) as usize),
            Dec::Alac(d) => (d.rate, d.channels, 0),
        };
        Ok(Packs { pk, codec: t.codec, head: t.codec_private.clone(), ticks: t.timescale.max(1) as i64, dec, short: Vec::new(), rate, channels, pre, i: 0, skip: pre })
    }

    fn dec(c: Codec, head: &[u8]) -> Result<Dec> {
        Ok(match c {
            Codec::Opus => Dec::Opus(Box::new(opus::OpusDecoder::new(head)?)),
            Codec::Aac => Dec::Aac(Box::new(aac::AacDecoder::new(head)?)),
            Codec::Alac => Dec::Alac(alac::AlacDecoder::new(head)?),
            _ => Dec::Vorbis(vorbis::VorbisPackets::new(head)?),
        })
    }

    /// A che campione comincia un pacchetto; l'avvio sta prima dello zero.
    fn at(&self, p: &Packet) -> i64 {
        let zero = self.pk.first().map_or(0, |p| p.pts);
        // Tempi assurdi in un file rovinato: un tetto, così i conti dopo non traboccano.
        (p.pts.saturating_sub(zero) as i128 * self.rate as i128 / self.ticks as i128).clamp(-(1 << 50), 1 << 50) as i64 - self.pre as i64
    }

    fn frames(&self) -> u64 {
        let last = |p: &Packet| {
            self.at(p)
                + match &self.dec {
                    Dec::Opus(_) => opus_samples(&p.data) as i64,
                    Dec::Aac(_) => 1024,
                    Dec::Alac(d) => d.samples(&p.data) as i64,
                    Dec::Vorbis(_) => 0,
                }
        };
        self.pk.last().map_or(0, last).max(0) as u64
    }

    fn next(&mut self, out: &mut Vec<i32>) -> bool {
        let ch = self.channels.max(1) as usize;
        while let Some(p) = self.pk.get(self.i) {
            self.i += 1;
            out.clear();
            self.short.clear();
            // Un pacchetto rotto tace, ma il tempo passa lo stesso.
            let mute = match &mut self.dec {
                Dec::Opus(d) => (d.decode(&p.data, &mut self.short), 0).1,
                Dec::Vorbis(d) => (self.short.extend_from_slice(d.decode(&p.data)), 0).1,
                Dec::Aac(d) => d.decode(&p.data, out).map_or(1024, |_| 0),
                Dec::Alac(d) => d.decode(&p.data, out).map_or(d.samples(&p.data), |_| 0),
            };
            if mute > 0 {
                out.clear();
                out.resize(mute * ch, 0);
            }
            out.extend(self.short.iter().map(|&x| (x as i32) << 16));
            let cut = self.skip.min(out.len() / ch);
            self.skip -= cut;
            out.drain(..cut * ch);
            if !out.is_empty() {
                return true;
            }
        }
        out.clear();
        false
    }

    /// Riparte dal campione `t`. Opus vuole 80 ms prima, per assestarsi, e AAC un pacchetto; il primo
    /// pacchetto Vorbis dopo un salto serve solo alla sovrapposizione.
    fn seek(&mut self, t: u64) {
        let t = t.min(1 << 40) as i64;
        let (warm, back) = match self.codec {
            Codec::Opus => (3840, 0),
            Codec::Aac => (1024, 0),
            Codec::Alac => (0, 0),
            _ => (0, 1),
        };
        let i = self.pk.partition_point(|p| self.at(p) <= t - warm).saturating_sub(1);
        self.skip = self.pk.get(i).map_or(0, |p| (t - self.at(p)).max(0) as usize);
        self.i = i.saturating_sub(back);
        if let Dec::Aac(d) = &mut self.dec {
            d.reset();
        } else if let Ok(d) = Packs::dec(self.codec, &self.head) {
            self.dec = d;
        }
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

    /// La traccia di ogni contenitore dura quanto dice, e un salto porta dove si sarebbe arrivati suonando.
    #[test]
    fn tracce_dei_contenitori() {
        for (nome, b, tol) in [
            // Una nota ferma in Opus si assesta piano, come in libopus: le tolleranze sono larghe.
            ("opus.ogg", &include_bytes!("../../tests/data/ct_opus.ogg")[..], 2000),
            ("flac.ogg", include_bytes!("../../tests/data/ct_flac.ogg"), 0),
            ("switch.webm", include_bytes!("../../tests/data/opus_switch.webm"), 100),
            ("celt.webm", include_bytes!("../../tests/data/opus_celt_st.webm"), 1500),
            ("vorbis.webm", include_bytes!("../../../web/testdata/video/suono_vorbis.webm"), 400),
            ("png_flac.mkv", include_bytes!("../../tests/data/ct_png_flac.mkv"), 0),
            ("aac51.m4a", include_bytes!("../../tests/data/aac51.m4a"), 0),
            ("alac51.m4a", include_bytes!("../../tests/data/alac51.m4a"), 0),
            // Il rumore percettivo è a sorte: dopo un salto è un altro.
            ("aac.ts", include_bytes!("../../tests/data/ct_h264_aac.ts"), 100),
            ("pcm.avi", include_bytes!("../../tests/data/ct_mjpeg_pcm.avi"), 0),
            ("pcm.mov", include_bytes!("../../tests/data/ct_mjpeg_pcm.mov"), 0),
        ] {
            let mut s = Stream::track(&mut demux(b).unwrap()).unwrap();
            let ch = s.channels as usize;
            let mut v = Vec::new();
            while let Some(x) = s.next_q31() {
                v.extend_from_slice(x);
            }
            let (n, len) = (s.frames as usize, v.len() / ch);
            assert!(len.abs_diff(n) <= s.rate as usize / 7, "{nome}: dura {len}, dice {n}");
            s.seek(n as u64 / 2);
            let half: Vec<i32> = core::iter::from_fn(|| s.next_q31().map(|x| x.to_vec())).flatten().collect();
            // I tempi di WebM sono in millesimi: il salto può sbagliare di uno.
            let ms = s.rate as usize / 1000 * (tol > 0) as usize;
            let err = |k: usize| half.iter().zip(&v[k * ch..]).skip(200).take(4000).map(|(a, b)| a.abs_diff(*b) >> 16).max().unwrap_or(9999);
            let best = (n / 2 - ms..=n / 2 + ms).map(err).min().unwrap();
            assert!(best <= tol, "{nome}: salto diverso di {best}");
        }
    }

    /// `alac51.m4a` (5.1, 24 bit) è `aac51.m4a` decodificato da ffmpeg: i nostri due lettori devono
    /// incontrarsi. Ci sono blocchi lunghi e corti, le due finestre, TNS, M/S e intensità.
    #[test]
    fn aac_e_apple_lossless() {
        let (aac, alac) = (&include_bytes!("../../tests/data/aac51.m4a")[..], &include_bytes!("../../tests/data/alac51.m4a")[..]);
        let (a, b) = (all(&mut Stream::open(aac).unwrap()), all(&mut Stream::open(alac).unwrap()));
        assert_eq!((a.len(), b.len()), (8192 * 6, 8192 * 6));
        // Meno di un cinquantesimo di gradino a 16 bit.
        assert!(a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) < 1300));
        let m = crate::audio::meta(alac).unwrap();
        assert_eq!((m.rate, m.channels, m.bits, m.ms()), (24_000, 6, 24, 341));
        let t = crate::audio::tags(aac);
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str(), t.genre.as_str()), ("Titolo", "Uno", "Due", "Jazz"));
        assert_eq!((t.year, t.track, t.disc), (2019, 3, 2));
        assert!(t.cover.unwrap().starts_with(b"\x89PNG"));
        // Gli stessi pacchetti in un file .aac: con ADTS, e quindi coi 1024 campioni d'avvio.
        let mut f = Vec::new();
        let d = demux(aac).unwrap();
        let id = d.tracks.iter().find(|t| heard(t)).unwrap().id;
        for p in d.packets.iter().filter(|p| p.track == id) {
            let n = p.data.len() + 7;
            f.extend([0xFF, 0xF1, 1 << 6 | 6 << 2 | 6 >> 2, (6 & 3) << 6 | (n >> 11) as u8, (n >> 3) as u8, (n << 5) as u8 | 0x1F, 0xFC]);
            f.extend(&p.data);
        }
        assert!(all(&mut Stream::open(&f[..]).unwrap())[1024 * 6..] == a);
        assert!(crate::audio::sniff(include_bytes!("../../tests/data/ct_h264_aac.mp4")).is_none(), "un filmato non è un brano");
        // HE-AAC: si legge la base, a metà frequenza.
        let c = aac::Config::read(&[0x2B, 0x92, 0x08, 0]).unwrap();
        assert_eq!((c.rate, c.channels), (22_050, 2));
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
