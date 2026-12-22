//! Registratore di Proiettore: «Nuova registrazione dello schermo», «…video» (fotocamera) e
//! «…audio», come in QuickTime. Non conosce le sorgenti: chi le ha (la scrivania per lo schermo,
//! il driver della fotocamera, il microfono) gli passa fotogrammi e campioni con il loro tempo.
//!
//! - I fotogrammi si codificano subito in HKV (chiave ogni 2 s), niente pila di bitmap in memoria.
//! - Pausa e ripresa: il tempo in pausa non conta, il filmato non ha buchi.
//! - Un tetto di memoria (`limit`) ferma la registrazione prima di esaurire la RAM: `full()`.
//! - Il suono arriva interlacciato i16 e si salva in FLAC; il livello (`level`) pilota il
//!   misuratore. Un filmato senza suono (schermo) non ha traccia audio.
use super::clock;
use crate::moviola::export::flac_frames;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use prisma::container::{self as ct, Codec, Meta, Packet, Track};
use prisma::video::{Colors, Frame, HkvEncoder};
use prisma::Image;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Screen,
    Camera,
    Audio,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Screen => "Registrazione schermo",
            Source::Camera => "Registrazione video",
            Source::Audio => "Registrazione audio",
        }
    }
}

/// Quanto può pesare una registrazione in memoria prima di fermarsi.
pub const LIMIT: usize = 256 << 20;

pub struct Recorder {
    pub source: Source,
    pub w: u32,
    pub h: u32,
    /// Massimo di fotogrammi al secondo.
    pub fps: u32,
    /// Registrazione in pausa.
    pub paused: bool,
    pub limit: usize,
    /// Fotogrammi codificati e scartati perché troppo vicini al precedente.
    pub frames: u32,
    pub skipped: u32,
    enc: HkvEncoder,
    video: Vec<Packet>,
    bytes: usize,
    pcm: Vec<i16>,
    rate: u32,
    channels: u16,
    /// Millisecondi registrati (senza le pause) e istante dell'ultimo fotogramma tenuto.
    elapsed: u32,
    last_pts: Option<u32>,
    peak: i16,
    title: String,
}

impl Recorder {
    /// `w`×`h` solo per le sorgenti con immagini (sarà reso pari). `rate` e `channels` sono
    /// quelli del microfono; 0 = senza suono.
    pub fn new(source: Source, w: u32, h: u32, fps: u32, rate: u32, channels: u16) -> Recorder {
        let fps = fps.clamp(1, 60);
        let mut enc = HkvEncoder::new(75);
        enc.keyint = fps * 2;
        let (w, h) = if source == Source::Audio { (0, 0) } else { (w.clamp(16, 3840) & !1, h.clamp(16, 2160) & !1) };
        Recorder { source, w, h, fps, paused: false, limit: LIMIT, frames: 0, skipped: 0, enc, video: Vec::new(), bytes: 0, pcm: Vec::new(), rate, channels: channels.clamp(0, 2), elapsed: 0, last_pts: None, peak: 0, title: String::new() }
    }

    pub fn set_title(&mut self, t: &str) {
        self.title = t.into();
    }

    /// Passa il tempo: `dt` ms dall'ultima chiamata (in pausa non conta).
    pub fn advance(&mut self, dt: u32) {
        if !self.paused {
            self.elapsed += dt.min(1000);
        }
    }

    pub fn elapsed(&self) -> u32 {
        self.elapsed
    }
    pub fn clock(&self) -> String {
        clock(self.elapsed)
    }
    pub fn pause(&mut self) {
        self.paused = true;
    }
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// Memoria usata finora.
    pub fn bytes(&self) -> usize {
        self.bytes + self.pcm.len() * 2
    }
    /// Il tetto è raggiunto: chi registra deve fermarsi.
    pub fn full(&self) -> bool {
        self.bytes() >= self.limit
    }

    /// Un'immagine della sorgente (schermo o fotocamera) al tempo corrente. La porta alla
    /// misura della registrazione, se serve. Falso se è stata scartata (pausa, troppo presto,
    /// memoria piena, sorgente solo audio).
    pub fn push_frame(&mut self, img: &Image) -> bool {
        if self.paused || self.source == Source::Audio || self.full() {
            return false;
        }
        let gap = 1000 / self.fps;
        if self.last_pts.is_some_and(|l| self.elapsed < l + gap) {
            self.skipped += 1;
            return false;
        }
        let img = if (img.w, img.h) == (self.w, self.h) { img.clone() } else { fit(img, self.w, self.h) };
        let Ok(data) = self.enc.encode(&Frame::from_image(&img, Colors::default())) else { return false };
        self.bytes += data.len();
        let t = self.elapsed;
        self.video.push(Packet { track: 1, pts: t as i64, dts: t as i64, key: data[0] & 1 == 0, data });
        (self.last_pts, self.frames) = (Some(t), self.frames + 1);
        true
    }

    /// Campioni del microfono (interlacciati i16). Il tempo lo dà il numero dei campioni.
    pub fn push_audio(&mut self, s: &[i16]) {
        if self.paused || self.channels == 0 || self.full() {
            return;
        }
        self.peak = s.iter().map(|x| x.saturating_abs()).max().unwrap_or(0).max(self.peak / 2);
        self.pcm.extend_from_slice(s);
    }

    /// Livello del suono 0..=1 (picco recente), per il misuratore.
    pub fn level(&self) -> f32 {
        self.peak as f32 / 32768.0
    }

    /// Disegna un cerchio nel punto di un clic: «Mostra i clic del mouse nella registrazione».
    pub fn mark_click(img: &mut Image, x: i32, y: i32, r: i32) {
        for dy in -r..=r {
            for dx in -r..=r {
                let d2 = dx * dx + dy * dy;
                let (px, py) = (x + dx, y + dy);
                if d2 > r * r || d2 < (r - 3) * (r - 3) || px < 0 || py < 0 || px >= img.w as i32 || py >= img.h as i32 {
                    continue;
                }
                let p = &mut img.px[(py as u32 * img.w + px as u32) as usize];
                // un anello arancio a metà trasparenza
                let (a, b) = (*p, 0xFFFF9500u32);
                let mix = |s: u32| ((a >> s & 255) + (b >> s & 255)) / 2;
                *p = 0xFF00_0000 | mix(16) << 16 | mix(8) << 8 | mix(0);
            }
        }
    }

    /// Ferma e scrive il file: `(estensione, byte)`: MKV (HKV + FLAC) o, per il solo suono, FLAC.
    pub fn finish(self) -> Result<(&'static str, Vec<u8>), String> {
        let ms = self.elapsed as u64;
        let sound = self.channels > 0 && !self.pcm.is_empty();
        let pcm = || prisma::Pcm { rate: self.rate.max(8000), channels: self.channels.max(1), data: self.pcm.clone() };
        if self.source == Source::Audio {
            if !sound {
                return Err("nessun suono registrato / nothing recorded".into());
            }
            return Ok(("flac", prisma::audio::flac::encode(&pcm()).map_err(|e| format!("FLAC: {e:?}"))?));
        }
        if self.video.is_empty() {
            return Err("nessun fotogramma registrato / nothing recorded".into());
        }
        let video = Track { id: 1, codec: Codec::Hkv, video: true, w: self.w, h: self.h, timescale: 1000, duration_ms: ms, tag: *b"HKV1", ..Track::default() };
        let mut tracks = vec![video];
        let mut packets = self.video.clone();
        if sound {
            let f = prisma::audio::flac::encode(&pcm()).map_err(|e| format!("FLAC: {e:?}"))?;
            let rate = self.rate.max(8000);
            tracks.push(Track { id: 2, codec: Codec::Flac, rate, channels: self.channels.max(1), bits: 16, timescale: rate, duration_ms: ms, tag: *b"fLaC", codec_private: f[..42].to_vec(), ..Track::default() });
            for (k, w) in flac_frames(&f[42..]).windows(2).enumerate() {
                packets.push(Packet { track: 2, pts: (k * 4096) as i64, dts: (k * 4096) as i64, key: true, data: f[42 + w[0]..42 + w[1]].to_vec() });
            }
            packets.sort_by_key(|q| q.dts * 1_000_000 / if q.track == 1 { 1000 } else { rate as i64 });
        }
        let meta = Meta { title: if self.title.is_empty() { self.source.label().into() } else { self.title }, comment: "Proiettore".into(), ..Meta::default() };
        Ok(("mkv", ct::mux_mkv(&tracks, &packets, &meta).map_err(|e| format!("contenitore / container: {e:?}"))?))
    }
}

/// Immagine ridotta a stare in `w`×`h` mantenendo le proporzioni, su fondo nero.
fn fit(img: &Image, w: u32, h: u32) -> Image {
    use prisma::image::ops::{resize, Filter};
    let (iw, ih) = (img.w.max(1), img.h.max(1));
    let (nw, nh) = if iw * h > ih * w { (w, (ih * w / iw).max(1)) } else { ((iw * h / ih).max(1), h) };
    let small = resize(img, nw, nh, Filter::Bilinear);
    let mut out = Image::new(w, h);
    let (ox, oy) = ((w - nw) / 2, (h - nh) / 2);
    for y in 0..nh {
        let (a, b) = (((oy + y) * w + ox) as usize, (y * nw) as usize);
        out.px[a..a + nw as usize].copy_from_slice(&small.px[b..b + nw as usize]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use prisma::video::Movie;

    fn gradient(w: u32, h: u32, k: u32) -> Image {
        let mut i = Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                i.px[(y * w + x) as usize] = 0xFF000000 | ((x * 4 + k * 8) & 255) << 16 | (y * 4 & 255) << 8 | 90;
            }
        }
        i
    }

    #[test]
    fn screen_recording_with_pause_roundtrips() {
        let mut r = Recorder::new(Source::Screen, 64, 48, 10, 8000, 1);
        for k in 0..12u32 {
            r.advance(50);
            r.push_audio(&[1000i16; 400]);
            // a 10 fps un fotogramma ogni 100 ms: metà si scarta
            r.push_frame(&gradient(64, 48, k));
        }
        r.pause();
        r.advance(5000);
        assert!(!r.push_frame(&gradient(64, 48, 99)), "in pausa niente");
        r.resume();
        assert_eq!(r.elapsed(), 600);
        for k in 0..4u32 {
            r.advance(100);
            r.push_frame(&gradient(64, 48, k));
        }
        assert!(r.frames >= 6 && r.skipped >= 5, "{} {}", r.frames, r.skipped);
        assert!(r.level() > 0.02 && r.bytes() > 0);
        let (ext, b) = r.finish().unwrap();
        assert_eq!(ext, "mkv");
        // si rilegge: durata di 1 s (600 + 400 ms), un video HKV e un FLAC
        let d = ct::demux(&b).unwrap();
        assert_eq!(d.meta.title, "Registrazione schermo");
        assert!(d.tracks.iter().any(|t| t.video && t.codec == Codec::Hkv) && d.tracks.iter().any(|t| t.codec == Codec::Flac));
        let mut m = Movie::open(&b).unwrap();
        assert_eq!((m.w, m.h), (64, 48));
        assert!(m.frame(500).is_some());
        let last = m.frame(950).unwrap().clone();
        assert_eq!(last.w, 64);
        assert!(m.ms >= 900 && m.ms <= 1100, "{}", m.ms);
    }

    #[test]
    fn audio_only_and_limits() {
        let r = Recorder::new(Source::Audio, 0, 0, 30, 16000, 1);
        assert!(r.finish().is_err());
        let mut r = Recorder::new(Source::Audio, 0, 0, 30, 16000, 1);
        r.advance(100);
        r.push_audio(&(0..1600).map(|i| (i * 20) as i16).collect::<Vec<_>>());
        assert!(!r.push_frame(&Image::new(8, 8)), "l'audio non ha immagini");
        let (ext, b) = r.finish().unwrap();
        assert_eq!(ext, "flac");
        assert_eq!(prisma::audio::decode(&b).unwrap().data.len(), 1600);
        // il tetto di memoria
        let mut r = Recorder::new(Source::Screen, 64, 48, 60, 0, 0);
        r.limit = 100;
        r.advance(100);
        assert!(r.push_frame(&gradient(64, 48, 0)));
        assert!(r.full());
        r.advance(100);
        assert!(!r.push_frame(&gradient(64, 48, 1)));
        // senza suono: niente traccia audio
        let (_, b) = r.finish().unwrap();
        assert_eq!(ct::demux(&b).unwrap().tracks.len(), 1);
    }

    #[test]
    fn resizes_with_bars_and_marks_clicks() {
        // una sorgente più larga: si riduce con le barre nere sopra e sotto
        let mut r = Recorder::new(Source::Camera, 64, 64, 30, 0, 0);
        r.advance(40);
        let wide = gradient(128, 32, 0);
        assert!(r.push_frame(&wide));
        let f = fit(&wide, 64, 64);
        assert_eq!((f.w, f.h), (64, 64));
        assert_eq!(f.px[0], 0xFF000000, "barra nera in alto");
        assert_ne!(f.px[32 * 64 + 32], 0xFF000000);
        let mut img = Image::new(40, 40);
        Recorder::mark_click(&mut img, 20, 20, 8);
        assert_ne!(img.px[20 * 40 + 28], 0xFF000000, "l'anello c'è");
        assert_eq!(img.px[20 * 40 + 20], 0xFF000000, "il centro no");
        Recorder::mark_click(&mut img, -50, 3, 8); // fuori: non panico
    }
}
