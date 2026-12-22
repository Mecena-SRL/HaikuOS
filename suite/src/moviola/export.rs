//! Esportazione: ogni fotogramma di `render::frame` codificato in HKV, l'audio di
//! `render::audio` in FLAC o PCM, tutto in un MKV o MP4; oppure una sequenza di PNG, o solo
//! l'audio in WAV o FLAC. A passi (`step`), così la finestra mostra l'avanzamento senza
//! bloccarsi. `PRESETS` sono le preimpostazioni della pagina Esporta.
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
    /// Cosa si scrive: filmato, sequenza di immagini, solo audio.
    pub out: Out,
    /// Solo da `from` a `to` ms (`to` = 0: tutto il progetto).
    pub from: u32,
    pub to: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out {
    Movie,
    Png,
    Wav,
    Flac,
}

impl Default for Options {
    fn default() -> Options {
        Options { w: 640, h: 360, fps: 25, quality: prisma::video::hkv::DEFAULT_QUALITY, mp4: false, flac: true, out: Out::Movie, from: 0, to: 0 }
    }
}

/// Una preimpostazione: nome, etichetta, descrizione onesta, opzioni.
pub struct Preset {
    pub key: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    pub w: u32,
    pub h: u32,
    pub quality: u8,
    pub mp4: bool,
    pub flac: bool,
    pub out: Out,
}

impl Preset {
    pub fn options(&self) -> Options {
        Options { w: self.w, h: self.h, quality: self.quality, mp4: self.mp4, flac: self.flac, out: self.out, ..Options::default() }
    }
    /// Estensione del file (per la sequenza: la cartella).
    pub fn ext(&self) -> &'static str {
        match (self.out, self.mp4) {
            (Out::Png, _) => "",
            (Out::Wav, _) => "wav",
            (Out::Flac, _) => "flac",
            (_, true) => "mp4",
            _ => "mkv",
        }
    }
}

const fn pre(key: &'static str, label: &'static str, desc: &'static str, w: u32, h: u32, quality: u8, mp4: bool, flac: bool, out: Out) -> Preset {
    Preset { key, label, desc, w, h, quality, mp4, flac, out }
}

/// Le preimpostazioni: niente ProRes o H.264 (non ci sono codificatori liberi da scrivere qui),
/// ma HKV a qualità alta con audio senza perdite.
pub const PRESETS: [Preset; 8] = [
    pre("web", "Web 720p", "MP4 · HKV 1280×720 · audio FLAC", 1280, 720, 80, true, true, Out::Movie),
    pre("hd", "Full HD 1080p", "MKV · HKV 1920×1080 · audio FLAC", 1920, 1080, 85, false, true, Out::Movie),
    pre("uhd", "4K UHD", "MKV · HKV 3840×2160 · audio FLAC · lento", 3840, 2160, 85, false, true, Out::Movie),
    pre("master", "Master", "MKV · HKV quasi senza perdite · audio PCM (al posto del ProRes)", 1920, 1080, 97, false, false, Out::Movie),
    pre("preview", "Anteprima 360p", "MP4 · HKV 640×360 · leggero, per rivedere", 640, 360, 60, true, true, Out::Movie),
    pre("png", "Sequenza PNG", "Un'immagine PNG 1920×1080 per fotogramma, in una cartella", 1920, 1080, 90, false, true, Out::Png),
    pre("wav", "Solo audio WAV", "Il mix in WAV 48 kHz 16 bit", 0, 0, 0, false, false, Out::Wav),
    pre("flac", "Solo audio FLAC", "Il mix in FLAC 48 kHz, senza perdite", 0, 0, 0, false, true, Out::Flac),
];

pub fn preset(key: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.key == key || p.label.eq_ignore_ascii_case(key))
}

/// Opzioni per un proxy: piccolo e leggero, solo per montare più in fretta.
pub fn proxy_options() -> Options {
    Options { w: 480, h: 270, quality: 60, ..Options::default() }
}
/// Progetto di una sola clip: la sorgente intera, da passare all'esportazione per farne il proxy.
pub fn proxy_project(src: &str, ms: u32) -> Project {
    let mut p = Project::new("proxy");
    p.push(super::Clip::new(src, 0, ms.max(1)));
    p
}
/// Nome del proxy di una sorgente.
pub fn proxy_name(src: &str) -> String {
    let base = src.rsplit_once('.').map_or(src, |x| x.0);
    format!("{base}.proxy.mkv")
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
    /// Le immagini della sequenza PNG.
    files: Vec<(String, Vec<u8>)>,
}

impl Exporter {
    pub fn new(p: &Project, o: Options) -> Exporter {
        let to = if o.to == 0 { p.ms() } else { o.to.min(p.ms()) };
        let from = o.from.min(to);
        let o = Options { w: o.w.clamp(16, 3840) & !1, h: o.h.clamp(16, 2160) & !1, fps: o.fps.clamp(1, 60), from, to, ..o };
        let total = if matches!(o.out, Out::Wav | Out::Flac) { 0 } else { (((to - from) as u64 * o.fps as u64).div_ceil(1000) as u32).max(1) };
        let mut enc = HkvEncoder::new(o.quality.max(1));
        enc.keyint = o.fps * 2;
        Exporter { opts: o, done: 0, total, enc, video: Vec::new(), files: Vec::new() }
    }

    /// L'audio dell'intervallo esportato.
    fn pcm(&self, p: &Project, m: &mut dyn Media) -> prisma::Pcm {
        let mut pcm = render::audio(p, m);
        let at = |ms: u32| (ms as u64 * gen::RATE as u64 / 1000) as usize * 2;
        if self.opts.from > 0 || self.opts.to < p.ms() {
            let (a, b) = (at(self.opts.from).min(pcm.data.len()), at(self.opts.to).min(pcm.data.len()));
            pcm.data = pcm.data[a..b].to_vec();
        }
        pcm
    }

    /// Codifica il prossimo fotogramma; vero quando sono finiti.
    pub fn step(&mut self, p: &Project, m: &mut dyn Media) -> Result<bool, String> {
        if self.done < self.total {
            let t = (self.done as u64 * 1000 / self.opts.fps as u64) as u32;
            let img = render::frame(p, self.opts.from + t, self.opts.w, self.opts.h, m);
            if self.opts.out == Out::Png {
                self.files.push((format!("{:05}.png", self.done + 1), prisma::image::png::encode(&img, 90)));
            } else {
                let data = self.enc.encode(&Frame::from_image(&img, Colors::default())).map_err(|e| format!("HKV: {e:?}"))?;
                self.video.push(Packet { track: 1, pts: t as i64, dts: t as i64, key: data[0] & 1 == 0, data });
            }
            self.done += 1;
        }
        Ok(self.done >= self.total)
    }

    /// Tutti i file: `(nome, byte)`. Il filmato o l'audio hanno per nome l'estensione, la
    /// sequenza PNG un file per fotogramma (`00001.png`...).
    pub fn output(mut self, p: &Project, m: &mut dyn Media) -> Result<Vec<(String, Vec<u8>)>, String> {
        while !self.step(p, m)? {}
        match self.opts.out {
            Out::Png => Ok(core::mem::take(&mut self.files)),
            Out::Wav => Ok(alloc::vec![("wav".into(), prisma::audio::wav::encode(&self.pcm(p, m)))]),
            Out::Flac => Ok(alloc::vec![("flac".into(), prisma::audio::flac::encode(&self.pcm(p, m)).map_err(|e| format!("FLAC: {e:?}"))?)]),
            Out::Movie => {
                let ext = if self.opts.mp4 { "mp4" } else { "mkv" };
                Ok(alloc::vec![(ext.into(), self.finish(p, m)?)])
            }
        }
    }

    /// Audio e contenitore: i byte del file.
    pub fn finish(mut self, p: &Project, m: &mut dyn Media) -> Result<Vec<u8>, String> {
        while !self.step(p, m)? {}
        let o = self.opts;
        let pcm = self.pcm(p, m);
        let ms = (o.to - o.from) as u64;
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
pub(crate) fn flac_frames(b: &[u8]) -> Vec<usize> {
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
        let o = Options { w: 160, h: 90, fps: 10, quality: 90, mp4, flac, ..Options::default() };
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
        let a = prisma::audio::decode(&b).unwrap();
        let want = render::audio(&p, &mut No);
        assert_eq!((a.rate, a.channels), (48_000, 2));
        assert_eq!(a.data, want.data, "audio senza perdite");
        // anche il lettore di filmati di prisma lo apre
        let mut mv = prisma::video::Movie::open(&b).unwrap();
        assert!(mv.frame(1000).is_some() && mv.ms >= 1100);
    }

    #[test]
    fn png_sequence_audio_only_and_range() {
        let p = project();
        let o = Options { w: 64, h: 36, fps: 10, out: Out::Png, ..Options::default() };
        let files = Exporter::new(&p, o).output(&p, &mut No).unwrap();
        assert_eq!((files.len(), files[0].0.as_str()), (12, "00001.png"));
        let img = prisma::image::decode(&files[5].1).unwrap();
        assert_eq!((img.w, img.h), (64, 36));
        // solo l'audio: lo stesso mix, in WAV e in FLAC
        let want = render::audio(&p, &mut No);
        let wav = Exporter::new(&p, PRESETS[6].options()).output(&p, &mut No).unwrap();
        assert_eq!(prisma::audio::decode(&wav[0].1).unwrap().data, want.data);
        let flac = Exporter::new(&p, preset("flac").unwrap().options()).output(&p, &mut No).unwrap();
        assert_eq!((flac[0].0.as_str(), prisma::audio::decode(&flac[0].1).unwrap().data == want.data), ("flac", true));
        // un intervallo: da 0,5 a 1 s
        let o = Options { w: 64, h: 36, fps: 10, from: 500, to: 1000, ..Options::default() };
        let b = export(&p, &mut No, o).unwrap();
        let d = container::demux(&b).unwrap();
        assert_eq!(d.packets.iter().filter(|q| q.track == 1).count(), 5);
        assert_eq!(prisma::audio::decode(&b).unwrap().data, want.data[500 * 96..1000 * 96]);
        assert!(PRESETS.iter().all(|p| preset(p.key).is_some()) && proxy_name("Gita.mp4") == "Gita.proxy.mkv");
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
