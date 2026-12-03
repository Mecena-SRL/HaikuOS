//! Esportazione: ogni fotogramma di `render::frame` codificato in HKV, l'audio di
//! `render::audio` in FLAC o PCM, tutto in un MKV o MP4. A passi (`step`), così la
//! finestra mostra l'avanzamento senza bloccarsi.
use super::render::{self, Media};
use super::{gen, Project};
use alloc::{format, string::String, vec::Vec};
use prisma::container::{self, Codec, Meta, Packet, Track};
use prisma::video::{Colors, Frame, HkvEncoder};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    /// Qualità HKV 1..=100.
    pub quality: u8,
    /// MP4 invece di MKV.
    pub mp4: bool,
    /// FLAC invece di PCM.
    pub flac: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { w: 640, h: 360, fps: 25, quality: prisma::video::hkv::DEFAULT_QUALITY, mp4: false, flac: true }
    }
}

/// Risoluzioni proposte: (etichetta, larghezza, altezza).
pub const SIZES: [(&str, u32, u32); 4] = [("360p", 640, 360), ("480p", 854, 480), ("720p", 1280, 720), ("1080p", 1920, 1080)];

pub struct Exporter {
    pub opts: Options,
    /// Fotogrammi fatti e totali.
    pub done: u32,
    pub total: u32,
    enc: HkvEncoder,
    video: Vec<Packet>,
}

impl Exporter {
    pub fn new(p: &Project, o: Options) -> Exporter {
        let o = Options { w: o.w.clamp(16, 3840) & !1, h: o.h.clamp(16, 2160) & !1, fps: o.fps.clamp(1, 60), ..o };
        let total = ((p.ms() as u64 * o.fps as u64).div_ceil(1000) as u32).max(1);
        let mut enc = HkvEncoder::new(o.quality);
        enc.keyint = o.fps * 2;
        Exporter { opts: o, done: 0, total, enc, video: Vec::new() }
    }

    /// Codifica il prossimo fotogramma; vero quando sono finiti.
    pub fn step(&mut self, p: &Project, m: &mut dyn Media) -> Result<bool, String> {
        if self.done < self.total {
            let t = (self.done as u64 * 1000 / self.opts.fps as u64) as u32;
            let img = render::frame(p, t, self.opts.w, self.opts.h, m);
            let data = self.enc.encode(&Frame::from_image(&img, Colors::default())).map_err(|e| format!("HKV: {e:?}"))?;
            self.video.push(Packet { track: 1, pts: t as i64, dts: t as i64, key: data[0] & 1 == 0, data });
            self.done += 1;
        }
        Ok(self.done >= self.total)
    }

    /// Audio e contenitore: i byte del file.
    pub fn finish(mut self, p: &Project, m: &mut dyn Media) -> Result<Vec<u8>, String> {
        while !self.step(p, m)? {}
        let o = self.opts;
        let pcm = render::audio(p, m);
        let ms = p.ms() as u64;
        let video = Track { id: 1, codec: Codec::Hkv, video: true, w: o.w, h: o.h, timescale: 1000, duration_ms: ms, tag: *b"HKV1", ..Track::default() };
        let mut audio = Track { id: 2, codec: Codec::Pcm, rate: gen::RATE, channels: 2, bits: 16, timescale: gen::RATE, duration_ms: ms, tag: *b"sowt", ..Track::default() };
        let mut packets = Vec::new();
        if o.flac {
            let f = prisma::audio::flac::encode(&pcm).map_err(|e| format!("FLAC: {e:?}"))?;
            audio.codec = Codec::Flac;
            audio.tag = *b"fLaC";
            // intestazione (fLaC + STREAMINFO) nella traccia, un fotogramma FLAC per pacchetto
            audio.codec_private = f[..42].to_vec();
            let cuts = flac_frames(&f[42..]);
            for (k, w) in cuts.windows(2).enumerate() {
                packets.push(Packet { track: 2, pts: (k * 4096) as i64, dts: (k * 4096) as i64, key: true, data: f[42 + w[0]..42 + w[1]].to_vec() });
            }
        } else {
            for (k, c) in pcm.data.chunks(4096 * 2).enumerate() {
                let data = c.iter().flat_map(|s| s.to_le_bytes()).collect();
                packets.push(Packet { track: 2, pts: (k * 4096) as i64, dts: (k * 4096) as i64, key: true, data });
            }
        }
        // in ordine di tempo, video e audio mescolati
        let at = |q: &Packet| {
            if q.track == 1 {
                q.pts * 1000
            } else {
                q.pts * 1_000_000 / gen::RATE as i64
            }
        };
        packets.append(&mut self.video);
        packets.sort_by_key(|q| at(q));
        let meta = Meta { title: p.name.clone(), comment: "Moviola".into(), ..Meta::default() };
        let tracks = [video, audio];
        let out = if o.mp4 { container::mux_mp4(&tracks, &packets, &meta) } else { container::mux_mkv(&tracks, &packets, &meta) };
        out.map_err(|e| format!("contenitore / container: {e:?}"))
    }
}

/// Inizio di ogni fotogramma FLAC (blocchi da 4096, numerati da 0) e la fine.
fn flac_frames(b: &[u8]) -> Vec<usize> {
    let mut cuts = Vec::new();
    let mut k = 0u64;
    let mut i = 0;
    while i + 6 < b.len() {
        if b[i] == 0xFF && b[i + 1] == 0xF8 && b[i + 2] == 0x70 && b[i + 3] & 0x0F == 0x08 && utf8_num(&b[i + 4..]) == Some(k) {
            cuts.push(i);
            k += 1;
            i += 8;
        } else {
            i += 1;
        }
    }
    cuts.push(b.len());
    cuts
}

/// Numero in «UTF-8 esteso» dell'intestazione di un fotogramma FLAC.
fn utf8_num(b: &[u8]) -> Option<u64> {
    let n = b[0].leading_ones() as usize;
    if n == 0 {
        return Some(b[0] as u64);
    }
    let mut v = (b[0] & (0x7F >> n)) as u64;
    for c in b.get(1..n)? {
        v = v << 6 | (c & 0x3F) as u64;
    }
    Some(v)
}

/// Tutto in una volta.
pub fn export(p: &Project, m: &mut dyn Media, o: Options) -> Result<Vec<u8>, String> {
    Exporter::new(p, o).finish(p, m)
}

#[cfg(test)]
mod tests {
    use super::super::Clip;
    use super::*;
    use prisma::video::HkvDecoder;

    struct No;
    impl Media for No {
        fn frame(&mut self, _: &str, _: u32, _: u32, _: u32) -> Option<prisma::Image> {
            None
        }
        fn audio(&mut self, _: &str) -> Option<prisma::Pcm> {
            None
        }
        fn info(&mut self, _: &str) -> Option<u32> {
            None
        }
    }

    fn project() -> Project {
        let mut p = Project::new("Giro");
        p.push(Clip::new("gen:bars", 0, 600));
        p.push(Clip::new("gen:bg-sunset", 0, 600));
        p.clips[1].set("tr", "dissolve").unwrap();
        p.title(700, 400, 0, "Fine", "");
        p.music = "music:allegro".into();
        p
    }

    /// Esporta, rilegge il file e confronta video e audio con quello che si voleva.
    fn round_trip(mp4: bool, flac: bool) {
        let p = project();
        let o = Options { w: 160, h: 90, fps: 10, quality: 90, mp4, flac };
        let b = export(&p, &mut No, o).unwrap();
        let d = container::demux(&b).unwrap();
        assert_eq!(d.format, if mp4 { container::Format::Mp4 } else { container::Format::Mkv });
        let v = d.tracks.iter().find(|t| t.video).unwrap();
        assert_eq!((v.codec, v.w, v.h), (Codec::Hkv, 160, 90));
        let mut dec = HkvDecoder::new();
        let frames: Vec<_> = d.packets.iter().filter(|q| q.track == v.id).map(|q| dec.decode(&q.data).unwrap().to_image()).collect();
        assert_eq!(frames.len(), 12);
        for (i, f) in frames.iter().enumerate() {
            let want = render::frame(&p, i as u32 * 100, 160, 90, &mut No);
            let err = f.px.iter().zip(&want.px).map(|(a, b)| ((a >> 8) & 255).abs_diff((b >> 8) & 255) as u64).sum::<u64>() / f.px.len() as u64;
            assert!(err < 12, "fotogramma {i}: errore medio {err}");
        }
        let a = render::track_audio(&b).unwrap();
        let want = render::audio(&p, &mut No);
        assert_eq!((a.rate, a.channels), (48_000, 2));
        assert_eq!(a.data, want.data, "audio senza perdite");
        // anche il lettore di filmati di prisma lo apre
        let mut mv = prisma::video::Movie::open(&b).unwrap();
        assert!(mv.frame(1000).is_some() && mv.ms >= 1100);
    }

    #[test]
    fn mkv_flac() {
        round_trip(false, true);
    }
    #[test]
    fn mp4_pcm() {
        round_trip(true, false);
    }
    #[test]
    fn mp4_flac() {
        round_trip(true, true);
    }
}
