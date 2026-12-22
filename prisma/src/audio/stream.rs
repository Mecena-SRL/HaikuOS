//! Lettura a pezzi: un brano suona senza decodificarlo tutto, a 16 bit (`next_frame`) o a piena
//! profondità (`next_q31`). MP3, Vorbis e Opus un pacchetto alla volta, FLAC un fotogramma, WAV e
//! AIFF direttamente dai byte del file. `track` fa lo stesso col suono di un filmato.
use super::{aiff, flac, mp3, opus, sniff, vorbis, wav, Format, Meta, Tags};
use crate::container::{demux, ogg, opus_samples, Codec, Demuxed, Packet, Track};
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

    /// Traccia di un contenitore con un decoder a pacchetti del registro (`codec`), come AAC.
    /// `packets` sono i pacchetti della traccia in ordine.
    pub fn from_track(t: &Track, packets: Vec<Packet>) -> Result<Stream<B>> {
        let dec = crate::codec::audio_decoder(t)?;
        let (rate, channels) = (dec.rate(), dec.channels());
        let frames = if t.duration_ms > 0 { t.duration_ms * rate as u64 / 1000 } else { (packets.len() * dec.frame_len()) as u64 };
        let src = Src::Packets(Box::new(Packets { dec, pk: packets, next: 0, drop: 0 }));
        Ok(Stream::of(rate, channels, frames, src))
    }

    /// Il suono di un filmato (MP4, MKV, AVI, TS…): vedi `track`.
    pub fn from_container(file: &[u8]) -> Result<Stream<B>> {
        let s = Stream::track(&mut demux(file)?).ok_or(Error::Unsupported)?;
        Ok(Stream::of(s.rate, s.channels, s.frames, Src::Inner(Box::new(s))))
    }

    /// Prossimi campioni interlacciati, a 16 bit; `None` alla fine.
    pub fn next_frame(&mut self) -> Option<&[i16]> {
        if self.pad > 0 || matches!(self.src, Src::Flac(..) | Src::Raw(..) | Src::Inner(..)) {
            self.next_q31()?;
            self.short.clear();
            self.short.extend(self.wide.iter().map(|x| (x.saturating_add(1 << 15) >> 16) as i16));
            return Some(&self.short);
        }
        narrow(&mut self.src, &mut self.short, self.channels)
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
            Src::Inner(s) => {
                self.wide.clear();
                s.next_q31().map(|x| self.wide.extend_from_slice(x)).is_some()
            }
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
        self.pad = self.lead.saturating_sub(t);
        let t = t.saturating_sub(self.lead);
        match &mut self.src {
            Src::Mp3(d) => d.seek(t),
            Src::Vorbis(d) => d.seek(t),
            Src::Packets(d) => d.seek(t),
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
        use Codec::{Flac, Mp2, Mp3, Opus, Pcm, PcmBe, PcmF32, Vorbis};
        let listed = |c| crate::codec::find(c).is_some_and(|e| matches!(e.make, crate::codec::Make::Audio(_)));
        let t = d.tracks.iter().find(|t| !t.video && (listed(t.codec) || matches!(t.codec, Vorbis | Mp3 | Mp2 | Flac | Pcm | PcmBe | PcmF32)))?;
        let (pk, rest) = core::mem::take(&mut d.packets).into_iter().partition::<Vec<_>, _>(|p| p.track == t.id);
        d.packets = rest;
        let [first, last] = [pk.first()?.pts, pk.last()?.pts].map(|x| x.max(0) as u64);
        let bytes = |head: &[u8]| pk.iter().fold(head.to_vec(), |mut v, p| (v.extend_from_slice(&p.data), v).1);
        let mut s = match t.codec {
            Mp3 | Mp2 => Stream::open(bytes(&[])).ok()?,
            Flac => Stream::open(bytes(&t.codec_private)).ok()?,
            Opus | Vorbis => {
                let p = Packs::new(t, pk).ok()?;
                Stream::of(p.rate, p.channels, p.frames(), Src::Packs(Box::new(p)))
            }
            c if listed(c) => Stream::from_track(t, pk).ok()?,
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
fn narrow<'a, B: AsRef<[u8]>>(src: &'a mut Src<B>, buf: &'a mut Vec<i16>, ch: u16) -> Option<&'a [i16]> {
    match src {
        Src::Mp3(d) => d.next_frame(),
        Src::Vorbis(d) => d.next_frame(),
        Src::Packets(d) => d.next(ch.max(1) as usize, buf).then_some(&buf[..]),
        Src::Packs(d) => d.next(buf).then_some(&buf[..]),
        Src::Pcm(d, i) => {
            let a = (*i).min(d.len());
            *i = (a + STEP * ch.max(1) as usize).min(d.len());
            (a < *i).then(|| &d[a..*i])
        }
        Src::Flac(..) | Src::Raw(..) | Src::Inner(..) => None,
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

enum Dec {
    Opus(Box<opus::OpusDecoder>),
    Vorbis(vorbis::VorbisPackets),
}

/// Opus o Vorbis un pacchetto alla volta, da qualsiasi contenitore.
struct Packs {
    pk: Vec<Packet>,
    codec: Codec,
    head: Vec<u8>,
    ticks: i64,
    dec: Dec,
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
        };
        Ok(Packs { pk, codec: t.codec, head: t.codec_private.clone(), ticks: t.timescale.max(1) as i64, dec, rate, channels, pre, i: 0, skip: pre })
    }

    fn dec(c: Codec, head: &[u8]) -> Result<Dec> {
        Ok(if c == Codec::Opus { Dec::Opus(Box::new(opus::OpusDecoder::new(head)?)) } else { Dec::Vorbis(vorbis::VorbisPackets::new(head)?) })
    }

    /// A che campione comincia un pacchetto; l'avvio sta prima dello zero.
    fn at(&self, p: &Packet) -> i64 {
        let zero = self.pk.first().map_or(0, |p| p.pts);
        // Tempi assurdi in un file rovinato: un tetto, così i conti dopo non traboccano.
        (p.pts.saturating_sub(zero) as i128 * self.rate as i128 / self.ticks as i128).clamp(-(1 << 50), 1 << 50) as i64 - self.pre as i64
    }

    fn frames(&self) -> u64 {
        let last = |p: &Packet| self.at(p) + if self.codec == Codec::Opus { opus_samples(&p.data) as i64 } else { 0 };
        self.pk.last().map_or(0, last).max(0) as u64
    }

    fn next(&mut self, out: &mut Vec<i16>) -> bool {
        let ch = self.channels.max(1) as usize;
        while let Some(p) = self.pk.get(self.i) {
            self.i += 1;
            out.clear();
            match &mut self.dec {
                Dec::Opus(d) => drop(d.decode(&p.data, out)),
                Dec::Vorbis(d) => out.extend_from_slice(d.decode(&p.data)),
            }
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

    /// Riparte dal campione `t`. Opus vuole 80 ms prima, per assestarsi; il primo pacchetto Vorbis dopo
    /// un salto serve solo alla sovrapposizione.
    fn seek(&mut self, t: u64) {
        let t = t.min(1 << 40) as i64;
        let (warm, back) = if self.codec == Codec::Opus { (3840, 0) } else { (0, 1) };
        let i = self.pk.partition_point(|p| self.at(p) <= t - warm).saturating_sub(1);
        self.skip = self.pk.get(i).map_or(0, |p| (t - self.at(p)).max(0) as usize);
        self.i = i.saturating_sub(back);
        if let Ok(d) = Packs::dec(self.codec, &self.head) {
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
            ("pcm.avi", include_bytes!("../../tests/data/ct_mjpeg_pcm.avi"), 0),
            ("pcm.mov", include_bytes!("../../tests/data/ct_mjpeg_pcm.mov"), 0),
            ("aac_51.m4a", include_bytes!("../../tests/data/aac_51.m4a"), 100),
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
