//! Lettura a pezzi: un brano suona senza decodificarlo tutto, a 16 bit (`next_frame`) o a piena
//! profondità (`next_q31`). MP3, Vorbis, Opus, AAC e ALAC un pacchetto alla volta, FLAC un fotogramma, WAV e
//! AIFF direttamente dai byte del file. `track` fa lo stesso col suono di un filmato.
use super::{aac, aiff, alac, flac, mp3, sniff, vorbis, wav, Format, Meta, Tags};
use crate::codec::{self, AudioDecoder, Kind, Make};
use crate::container::{self, demux, demux_within, mp4, ogg, Codec, Demuxed, Packet, Track};
use crate::mem::Free;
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
    /// La memoria che resta: quando manca, il suono finisce.
    free: Free,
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

/// Fotogrammi dati per volta dai formati che non hanno pacchetti: con centinaia di canali, meno.
fn step(ch: u16) -> usize {
    ((1 << 18) / ch.max(1) as usize).clamp(1, 4096)
}

/// Pacchetti di fila che possono non dare suono: poi si torna a mani vuote, e si continua alla prossima chiamata.
const IDLE: usize = 100;

impl<B: AsRef<[u8]>> Stream<B> {
    /// Un brano, o il suono di un filmato.
    pub fn open(b: B) -> Result<Stream<B>> {
        Stream::within(b, Free::default())
    }

    /// `open` con la memoria che resta: `Unsupported` se non basta.
    pub fn within(b: B, free: Free) -> Result<Stream<B>> {
        let d = b.as_ref();
        match sniff(d) {
            Some(f) if f != Format::Track && !(f == Format::Ogg && not_vorbis(d)) => Stream::plain(b, f, free),
            f => {
                let mut s = Stream::track(&mut demux_within(d, free)?).ok_or(Error::Unsupported)?;
                if f == Some(Format::Track) {
                    // Senza immagini da aspettare un brano comincia subito.
                    s.frames -= s.lead;
                    (s.lead, s.pad) = (0, 0);
                }
                Ok(Stream::of(s.rate, s.channels, s.frames, Src::Inner(Box::new(s)), free))
            }
        }
    }

    /// Un file in un formato solo sonoro.
    fn plain(b: B, f: Format, free: Free) -> Result<Stream<B>> {
        let d = b.as_ref();
        let (m, src) = match f {
            Format::Track => return Err(Error::Format),
            Format::Mp3 => (mp3::meta(d)?, Src::Mp3(Box::new(mp3::Mp3Decoder::new(b)?))),
            Format::Ogg => (vorbis::meta(d)?, Src::Vorbis(Box::new(vorbis::VorbisDecoder::new(b)?))),
            Format::Flac => {
                let r = flac::Reader::new(d)?;
                (r.m, Src::Flac(b, r))
            }
            Format::Wav => {
                let (m, r) = wav::raw(d)?;
                (m, Src::Raw(b, r))
            }
            Format::Aiff => {
                let (m, r) = aiff::raw(d)?;
                (m, Src::Raw(b, r))
            }
        };
        Ok(Stream::of(m.rate, m.channels, m.frames, src, free))
    }

    fn of(rate: u32, channels: u16, frames: u64, src: Src<B>, free: Free) -> Stream<B> {
        Stream { rate, channels, frames, src, wide: Vec::new(), short: Vec::new(), lead: 0, pad: 0, free }
    }

    /// Flusso da PCM già in memoria.
    pub fn pcm(p: Pcm) -> Stream<B> {
        Stream::of(p.rate, p.channels, p.frames() as u64, Src::Pcm(p.data, 0), Free::default())
    }

    /// Prossimi campioni interlacciati, a 16 bit; `None` alla fine. Può non dirne nessuno, e riprendere dopo.
    pub fn next_frame(&mut self) -> Option<&[i16]> {
        if self.pad > 0 || matches!(self.src, Src::Flac(..) | Src::Raw(..) | Src::Packs(..) | Src::Inner(..)) {
            self.next_q31()?;
            self.short.clear();
            self.short.extend(self.wide.iter().map(|x| (x.saturating_add(1 << 15) >> 16) as i16));
            return Some(&self.short);
        }
        narrow(&mut self.src, self.channels)
    }

    /// Prossimi campioni interlacciati, Q31, con tutti i bit del file; `None` alla fine. Può non dirne nessuno, e riprendere dopo.
    pub fn next_q31(&mut self) -> Option<&[i32]> {
        if !self.free.room(0) {
            return None;
        }
        if self.pad > 0 {
            let n = self.pad.min(step(self.channels) as u64);
            self.pad -= n;
            self.wide.clear();
            self.wide.resize(n as usize * self.channels as usize, 0);
            return Some(&self.wide);
        }
        let ok = match &mut self.src {
            Src::Flac(b, r) => r.next(b.as_ref(), &mut self.wide),
            Src::Raw(b, r) => r.next(b.as_ref(), step(self.channels) * self.channels.max(1) as usize, &mut self.wide),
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
        use Codec::{Flac, Mp2, Mp3, Pcm, PcmBe, PcmF32};
        let t = d.tracks.iter().find(|t| heard(t))?;
        let pk = container::take(&mut d.packets, t).ok()?;
        let [first, last] = [pk.first()?.pts, pk.last()?.pts].map(|x| x.max(0) as u64);
        let bytes = |head: &[u8]| {
            let n = head.len() + pk.iter().map(|p| p.data.len()).sum::<usize>();
            t.free.need(n).ok()?;
            let mut v = Vec::with_capacity(n);
            v.extend_from_slice(head);
            pk.iter().for_each(|p| v.extend_from_slice(&p.data));
            Some(v)
        };
        let mut s = match t.codec {
            Mp3 | Mp2 => Stream::plain(bytes(&[])?, Format::Mp3, t.free).ok()?,
            Flac => Stream::plain(bytes(&t.codec_private)?, Format::Flac, t.free).ok()?,
            c if matches!(codec::find(c)?.make, Make::Audio(_)) => {
                let p = Packs::new(t, pk).ok()?;
                Stream::of(p.dec.rate(), p.dec.channels(), p.frames, Src::Packs(Box::new(p)), t.free)
            }
            c => {
                let num = match (c, t.bits) {
                    (Pcm, 1..=8) => Num::U8,
                    (Pcm, 9..=32) => Num::Le,
                    (PcmBe, 9..=32) => Num::Be,
                    (PcmF32, _) => Num::F32,
                    _ => return None,
                };
                let (b, ch) = (bytes(&[])?, t.channels.max(1));
                let r = Raw::new(&b, &b, num, if c == PcmF32 { 4 } else { t.bits.div_ceil(8) as usize });
                Stream::of(t.rate, ch, (r.n / ch as usize) as u64, Src::Raw(b, r), t.free)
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
            *i = (a + step(ch) * ch.max(1) as usize).min(d.len());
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
    /// G.711 μ-law, un byte per campione (i vocali di Messaggi).
    Mu,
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
            Num::Mu => {
                let u = !s[0];
                let v = ((((u & 15) as i32) << 3) + 132 << ((u >> 4) & 7)) - 132;
                (if u & 0x80 != 0 { -v } else { v }) << 16
            }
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
pub(crate) fn heard(t: &Track) -> bool {
    codec::find(t.codec).is_some_and(|e| e.kind == Kind::Audio) && !t.video
}

fn head(b: &[u8]) -> Option<container::Reader> {
    container::Reader::open(b.len() as u64, &mut container::from_slice(b)).ok()
}

/// Un contenitore con suono e senza immagini in movimento (una copertina può esserci).
pub(super) fn only_sound(b: &[u8]) -> bool {
    match container::sniff(b) {
        Some(container::Format::Adts | container::Format::Ac3) => true,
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

/// Il decodificatore a pacchetti di una traccia, qualunque codec abbia; `first` è il suo primo pacchetto.
pub(crate) fn packets(t: &Track, first: &[u8]) -> Result<Box<dyn AudioDecoder>> {
    let num = match (t.codec, t.bits) {
        (Codec::Mp3 | Codec::Mp2, _) => return Ok(Box::new(mp3::Mp3Packets::new(first)?)),
        (Codec::Flac, _) => return Ok(Box::new(flac::FlacPackets::new(&t.codec_private)?)),
        // Dolby Digital si descrive da sé: canali e frequenza stanno in ogni pacchetto.
        (Codec::Ac3 | Codec::Eac3, _) => return codec::audio_decoder(&Track { codec_private: first.to_vec(), ..t.clone() }),
        (Codec::Pcm, 1..=8) => Num::U8,
        (Codec::Pcm, 9..=32) => Num::Le,
        (Codec::PcmBe, 9..=32) => Num::Be,
        (Codec::PcmF32, _) => Num::F32,
        _ => return codec::audio_decoder(t),
    };
    if t.rate == 0 || t.channels == 0 {
        return Err(Error::Corrupt);
    }
    let size = if t.codec == Codec::PcmF32 { 4 } else { t.bits.div_ceil(8) as usize };
    Ok(Box::new(PcmPackets { rate: t.rate, channels: t.channels, num, size }))
}

/// Campioni non compressi, a pacchetti.
struct PcmPackets {
    rate: u32,
    channels: u16,
    num: Num,
    size: usize,
}

impl AudioDecoder for PcmPackets {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn samples(&self, p: &[u8]) -> usize {
        p.len() / self.size / self.channels as usize
    }
    fn decode(&mut self, p: &[u8], out: &mut Vec<i32>) -> Result<()> {
        let n = self.samples(p) * self.channels as usize;
        let mut v = Vec::new();
        Raw::new(p, &p[..n * self.size], self.num, self.size).next(p, n, &mut v);
        out.append(&mut v);
        Ok(())
    }
}

/// Una traccia coi decodificatori a pacchetti del registro (`codec`), un pacchetto alla volta.
struct Packs {
    pk: Vec<Packet>,
    ticks: i64,
    dec: Box<dyn AudioDecoder>,
    /// Campioni di avvio, prima dell'inizio vero: li dice il decodificatore, o i tempi prima dello zero.
    pre: usize,
    i: usize,
    /// Campioni da scartare: l'avvio, o ciò che precede il punto cercato.
    skip: usize,
    /// Fotogrammi da ascoltare in tutto, e quanti ne restano: la coda dell'ultimo pacchetto può non essere suono.
    frames: u64,
    left: u64,
}

impl Packs {
    fn new(t: &Track, pk: Vec<Packet>) -> Result<Packs> {
        // Dolby Digital si descrive da sé: canali e frequenza stanno in ogni pacchetto.
        let own = matches!(t.codec, Codec::Ac3 | Codec::Eac3).then(|| pk.first().map(|p| Track { codec_private: p.data.clone(), ..t.clone() })).flatten();
        let dec = codec::audio_decoder(own.as_ref().unwrap_or(t))?;
        let ticks = t.timescale.max(1) as i64;
        let pre = match dec.delay() {
            0 => (pk.first().map_or(0, |p| -p.pts.clamp(-1 << 40, 0)) as u64 * dec.rate() as u64 / ticks as u64) as usize,
            n => n,
        };
        let mut p = Packs { pk, ticks, dec, pre, i: 0, skip: pre, frames: 0, left: 0 };
        let all = p.pk.last().map_or(0, |l| p.at(l.pts) + p.dec.samples(&l.data) as i64).max(0);
        // Una fine che toglie più di un secondo è scritta male.
        let end = t.end.map_or(all, |e| p.at(e)).min(all);
        p.frames = if all - end < p.dec.rate() as i64 { end.max(0) } else { all } as u64;
        p.left = p.frames;
        Ok(p)
    }

    /// A che campione corrisponde un tempo; l'avvio sta prima dello zero.
    fn at(&self, pts: i64) -> i64 {
        let zero = self.pk.first().map_or(0, |p| p.pts);
        // Tempi assurdi in un file rovinato: un tetto, così i conti dopo non traboccano.
        (pts.saturating_sub(zero) as i128 * self.dec.rate() as i128 / self.ticks as i128).clamp(-(1 << 50), 1 << 50) as i64 - self.pre as i64
    }

    fn next(&mut self, out: &mut Vec<i32>) -> bool {
        let ch = self.dec.channels().max(1) as usize;
        for _ in 0..IDLE {
            out.clear();
            let Some(p) = self.pk.get(self.i).filter(|_| self.left > 0) else { return false };
            self.i += 1;
            if self.dec.decode(&p.data, out).is_err() {
                // Un pacchetto rotto tace, ma il tempo passa lo stesso.
                out.clear();
                out.resize(self.dec.samples(&p.data) * ch, 0);
            }
            let cut = self.skip.min(out.len() / ch);
            self.skip -= cut;
            out.drain(..cut * ch);
            out.truncate(self.left.saturating_mul(ch as u64).min(out.len() as u64) as usize);
            self.left -= (out.len() / ch) as u64;
            if !out.is_empty() {
                break;
            }
        }
        true
    }

    /// Riparte dal campione `t`.
    fn seek(&mut self, t: u64) {
        let t = t.min(1 << 40) as i64;
        let (warm, back) = self.dec.warm();
        let i = self.pk.partition_point(|p| self.at(p.pts) <= t - warm as i64).saturating_sub(1);
        self.skip = self.pk.get(i).map_or(0, |p| (t - self.at(p.pts)).max(0) as usize);
        self.left = self.frames.saturating_sub(t as u64);
        self.i = i.saturating_sub(back);
        self.dec.reset();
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
            ("aac_51.m4a", include_bytes!("../../tests/data/aac_51.m4a"), 100),
            ("dd_51.ts", include_bytes!("../../tests/data/dd_51.ts"), 2),
            ("dd_71.eac3", include_bytes!("../../tests/data/dd_71.eac3"), 2),
            ("dd_uno.mkv", include_bytes!("../../tests/data/dd_uno.mkv"), 30),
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
        // Il suono è di 0,3 secondi giusti; ffmpeg ha tenuto anche la coda dell'ultimo pacchetto.
        assert_eq!((a.len(), b.len()), (7200 * 6, 8192 * 6));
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
        assert!(all(&mut Stream::open(&f[..]).unwrap())[1024 * 6..][..a.len()] == a);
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

    /// Un AAC comincia e finisce al campione giusto: lo dicono i tempi del file, oppure la voce di iTunes.
    #[test]
    fn aac_edges() {
        let b = include_bytes!("../../tests/data/bordi.m4a").to_vec();
        // Un seno a 441 Hz, che comincia da zero: 8820 campioni.
        let check = |b: &[u8]| {
            let mut s = Stream::open(b).unwrap();
            let v = all(&mut s);
            assert_eq!((s.frames, v.len()), (8820, 8820));
            for i in (0..200).chain(4000..4200).chain(8600..8800) {
                let x = 0.5 * (i as f64 * 441.0 / 44_100.0 * 2.0 * core::f64::consts::PI).sin();
                assert!((v[i] as f64 / 2_147_483_648.0 - x).abs() < 0.03, "campione {i}");
            }
        };
        check(&b);
        // Lo stesso file come lo scrive iTunes: niente punto di partenza nei tempi, un pacchetto intero in fondo.
        let at = |b: &[u8], id: &[u8]| b.windows(4).position(|w| w == id).unwrap() - 4;
        let mut b = b;
        let e = at(&b, b"edts") + 4;
        b[e..e + 4].copy_from_slice(b"free");
        let i = at(&b, b"stts") + 12;
        let n = u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as usize;
        let mut pk = 0;
        for k in 0..n {
            pk += u32::from_be_bytes(b[i + 4 + 8 * k..][..4].try_into().unwrap());
            b[i + 8 + 8 * k..i + 12 + 8 * k].copy_from_slice(&1024u32.to_be_bytes());
        }
        let bx = |id: &[u8], d: &[u8]| [&(d.len() as u32 + 8).to_be_bytes()[..], id, d].concat();
        let data = alloc::format!(" 00000000 00000400 {:08X} {:016X} 00000000", pk * 1024 - 1024 - 8820, 8820);
        let item = bx(b"----", &[bx(b"mean", b"\0\0\0\0com.apple.iTunes"), bx(b"name", b"\0\0\0\0iTunSMPB"), bx(b"data", &[b"\0\0\0\x01\0\0\0\0", data.as_bytes()].concat())].concat());
        // La voce va in `ilst`; le scatole attorno si allungano. I dati stanno prima, e non si spostano.
        let end = at(&b, b"ilst") + u32::from_be_bytes(b[at(&b, b"ilst")..][..4].try_into().unwrap()) as usize;
        for id in [&b"moov"[..], b"udta", b"meta", b"ilst"] {
            let a = at(&b, id);
            let n = u32::from_be_bytes(b[a..a + 4].try_into().unwrap()) + item.len() as u32;
            b[a..a + 4].copy_from_slice(&n.to_be_bytes());
        }
        assert!(at(&b, b"mdat") < at(&b, b"moov"));
        b.splice(end..end, item);
        check(&b);
    }
}
