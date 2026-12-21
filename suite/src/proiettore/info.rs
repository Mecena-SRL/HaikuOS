//! Informazioni su un filmato (il pannello «Ispettore» di Proiettore) e tabella onesta dei
//! codec: cosa si suona, cosa si può solo tagliare senza ricodificare.
use alloc::string::String;
use alloc::vec::Vec;
use prisma::container::{self as c, Codec, Meta};
use prisma::probe::{self, Kind};

/// Come Proiettore tratta un codec.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// Lo decodifichiamo: si vede o si sente.
    Play,
    /// Non lo decodifichiamo, ma il contenitore si legge: si può tagliare e unire senza ricodificare.
    Remux,
}

/// Nome leggibile del codec.
pub fn codec_name(k: Codec) -> &'static str {
    match k {
        Codec::H264 => "H.264",
        Codec::H265 => "H.265 (HEVC)",
        Codec::Vp8 => "VP8",
        Codec::Vp9 => "VP9",
        Codec::Av1 => "AV1",
        Codec::Mpeg4 => "MPEG-4 Part 2",
        Codec::Mpeg2 => "MPEG-2",
        Codec::Mjpeg => "Motion-JPEG",
        Codec::Png => "PNG",
        Codec::Hkv => "HKV",
        Codec::Raw => "Grezzo",
        Codec::Theora => "Theora",
        Codec::Aac => "AAC",
        Codec::Mp3 => "MP3",
        Codec::Mp2 => "MP2",
        Codec::Vorbis => "Vorbis",
        Codec::Opus => "Opus",
        Codec::Flac => "FLAC",
        Codec::Ac3 => "AC-3",
        Codec::Pcm | Codec::PcmBe => "PCM",
        Codec::PcmF32 => "PCM float",
        Codec::Unknown => "sconosciuto",
    }
}

/// Un codec che sappiamo decodificare. Per il video `Raw` conta solo se è I420 (`tag`).
pub fn support(t: &c::Track) -> Support {
    let play = match t.codec {
        Codec::Vp8 | Codec::Hkv | Codec::Mjpeg | Codec::Png => true,
        Codec::Raw => &t.tag == b"I420",
        Codec::Mp3 | Codec::Mp2 | Codec::Vorbis | Codec::Flac | Codec::Pcm | Codec::PcmBe | Codec::PcmF32 => true,
        _ => false,
    };
    if play { Support::Play } else { Support::Remux }
}

/// Elenco dei codec con cosa se ne fa, per `proiettore_codecs` e il manuale:
/// nome, se è video, trattamento.
pub fn codecs() -> Vec<(&'static str, bool, Support)> {
    use Codec::*;
    [H264, H265, Vp8, Vp9, Av1, Mpeg4, Mpeg2, Mjpeg, Hkv, Theora, Aac, Mp3, Mp2, Vorbis, Opus, Flac, Ac3, Pcm]
        .into_iter()
        .map(|k| {
            let video = matches!(k, H264 | H265 | Vp8 | Vp9 | Av1 | Mpeg4 | Mpeg2 | Mjpeg | Hkv | Theora);
            let t = c::Track { codec: k, video, ..Default::default() };
            (codec_name(k), video, support(&t))
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackInfo {
    pub id: u32,
    pub video: bool,
    pub codec: &'static str,
    pub w: u32,
    pub h: u32,
    pub rate: u32,
    pub channels: u16,
    pub lang: String,
    /// Si decodifica (altrimenti solo taglio senza ricodifica).
    pub playable: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub format: &'static str,
    pub ms: u32,
    pub w: u32,
    pub h: u32,
    /// Fotogrammi al secondo ×100 (2997 = 29,97).
    pub fps100: u32,
    pub bytes: usize,
    pub tracks: Vec<TrackInfo>,
    pub meta: Meta,
}

impl Info {
    pub fn has_video(&self) -> bool {
        self.tracks.iter().any(|t| t.video)
    }
    /// C'è un video che si vede.
    pub fn video_ok(&self) -> bool {
        self.tracks.iter().any(|t| t.video && t.playable)
    }
    pub fn has_audio(&self) -> bool {
        self.tracks.iter().any(|t| !t.video)
    }
    pub fn audio_ok(&self) -> bool {
        self.tracks.iter().any(|t| !t.video && t.playable)
    }
    /// Qualcosa si può guardare o ascoltare.
    pub fn playable(&self) -> bool {
        self.video_ok() || self.audio_ok()
    }

    /// Una riga di riassunto: formato, durata, tracce.
    pub fn summary(&self) -> String {
        use alloc::format;
        let mut o = format!("{} · {}", self.format, super::clock(self.ms));
        for t in &self.tracks {
            let what = if t.video { format!("{}×{} {}", t.w, t.h, t.codec) } else { format!("{} {} Hz {} ch", t.codec, t.rate, t.channels) };
            o += &format!(" · {what}{}", if t.playable { "" } else { " (non decodificabile)" });
        }
        o
    }
}

/// Legge le intestazioni (e, per i video, i pacchetti per fotogrammi al secondo e durata).
/// `None` se non è un file multimediale.
pub fn inspect(b: &[u8]) -> Option<Info> {
    let p = probe::probe(b)?;
    if let Ok(d) = c::demux(b) {
        let mut tracks = Vec::new();
        let mut fps100 = 0;
        let (mut w, mut h) = (0, 0);
        let mut ms = p.ms;
        for t in &d.tracks {
            if t.video && w == 0 {
                (w, h) = (t.w, t.h);
                let mut pts: Vec<i64> = d.packets.iter().filter(|q| q.track == t.id).map(|q| q.pts).collect();
                pts.sort_unstable();
                if let (Some(&a), Some(&z)) = (pts.first(), pts.last()) {
                    let span = (z - a) as u64 * 1000 / t.timescale.max(1) as u64;
                    // l'ultimo fotogramma dura quanto gli altri: la fine non è il suo inizio
                    let last = if pts.len() > 1 && span > 0 { span / (pts.len() as u64 - 1) } else { 0 };
                    if pts.len() > 1 && span > 0 {
                        fps100 = ((pts.len() - 1) as u64 * 100_000 / span) as u32;
                    }
                    ms = ms.max(t.duration_ms).max(span + last);
                }
            }
            tracks.push(TrackInfo { id: t.id, video: t.video, codec: codec_name(t.codec), w: t.w, h: t.h, rate: t.rate, channels: t.channels, lang: t.lang.clone(), playable: support(t) == Support::Play });
        }
        return Some(Info { format: p.format, ms: ms as u32, w, h, fps100, bytes: b.len(), tracks, meta: d.meta });
    }
    // un file solo audio (WAV, MP3, FLAC...)
    (p.kind == Kind::Audio).then(|| Info {
        format: p.format,
        ms: p.ms as u32,
        bytes: b.len(),
        tracks: alloc::vec![TrackInfo { id: 1, video: false, codec: p.format, rate: p.rate, channels: p.channels, playable: true, ..Default::default() }],
        ..Default::default()
    })
}
