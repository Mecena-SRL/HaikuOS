//! Esporta il montaggio. Tre strade:
//!
//! - **Originale**: taglia e unisce i pacchetti già compressi, senza ricodificare. È istantaneo e
//!   senza perdite, e funziona con *qualunque* codec che il contenitore sa descrivere (anche
//!   MPEG-4 parte 2 o AC-3, che non sappiamo decodificare). I tagli cadono sul fotogramma chiave
//!   precedente: l'inizio può arrivare fino a un GOP prima, come fa `ffmpeg -c copy`.
//!   Ruotare e capovolgere richiedono invece pixel veri, quindi una preimpostazione sotto.
//! - **Video** (1080p, 720p, 480p): ogni fotogramma si decodifica, si ruota, si scala e si
//!   codifica in HKV dentro un MKV, l'audio in FLAC. A passi (`step`), per la barra d'avanzamento.
//! - **Solo audio**: FLAC o WAV.
use super::edit::Edit;
use super::player::Player;
use crate::moviola::export::flac_frames;
use crate::musica::engine::Src;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use prisma::container::{self as ct, Codec, Format, Meta, Packet, Track};
use prisma::image::ops::{self, Filter};
use prisma::video::{Colors, Frame, HkvEncoder, Movie};
use prisma::{Image, Pcm};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Pacchetti così come sono.
    Same,
    /// Immagini ricodificate in HKV, audio FLAC.
    Movie,
    Flac,
    Wav,
}

pub struct Preset {
    pub key: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    /// Altezza massima (0 = quella del filmato).
    pub h: u32,
    pub quality: u8,
    pub kind: Kind,
}

pub const PRESETS: [Preset; 6] = [
    Preset { key: "originale", label: "Originale", desc: "Taglia e unisce senza ricodificare: subito e senza perdite, qualunque codec (ai fotogrammi chiave)", h: 0, quality: 0, kind: Kind::Same },
    Preset { key: "1080p", label: "1080p", desc: "MKV · HKV fino a 1920×1080 · audio FLAC", h: 1080, quality: 85, kind: Kind::Movie },
    Preset { key: "720p", label: "720p", desc: "MKV · HKV fino a 1280×720 · audio FLAC", h: 720, quality: 80, kind: Kind::Movie },
    Preset { key: "480p", label: "480p", desc: "MKV · HKV fino a 854×480 · leggero", h: 480, quality: 65, kind: Kind::Movie },
    Preset { key: "flac", label: "Solo audio (FLAC)", desc: "Il suono senza perdite", h: 0, quality: 0, kind: Kind::Flac },
    Preset { key: "wav", label: "Solo audio (WAV)", desc: "Il suono in WAV 16 bit", h: 0, quality: 0, kind: Kind::Wav },
];

pub fn preset(key: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.key == key || p.label.eq_ignore_ascii_case(key))
}

/// Nome del file esportato accanto all'originale: «Nome (montato).ext».
pub fn out_name(src: &str, ext: &str) -> String {
    let base = src.rsplit_once('.').map_or(src, |x| x.0);
    format!("{base} (montato).{ext}")
}

pub struct Exporter {
    pub preset: &'static Preset,
    pub done: u32,
    pub total: u32,
    edit: Edit,
    bytes: Vec<Rc<Vec<u8>>>,
    movies: Vec<Option<Movie>>,
    fps: u32,
    size: (u32, u32),
    enc: HkvEncoder,
    video: Vec<Packet>,
}

impl Exporter {
    pub fn new(p: &Player, preset: &'static Preset) -> Result<Exporter, String> {
        let edit = p.edit.clone();
        let bytes: Vec<Rc<Vec<u8>>> = (0..edit.sources.len()).map(|i| p.bytes_of(i).ok_or("sorgente mancante / missing source")).collect::<Result<_, _>>()?;
        let movies: Vec<Option<Movie>> = bytes.iter().enumerate().map(|(i, b)| p.info_of(i).filter(|n| n.video_ok()).and_then(|_| Movie::open(b).ok())).collect();
        let picture = movies.iter().any(Option::is_some);
        let kind = if preset.kind == Kind::Movie && !picture { Kind::Flac } else { preset.kind };
        let preset = if kind == preset.kind { preset } else { super::export::preset("flac").unwrap() };
        let fps = (movies.iter().flatten().map(|m| m.fps()).fold(0.0f32, f32::max) + 0.5) as u32;
        let fps = if fps == 0 { 25 } else { fps.min(60) };
        let (w, h) = p.picture_size();
        let (w, h) = if preset.h > 0 && h > preset.h { (w * preset.h / h.max(1), preset.h) } else { (w, h) };
        let size = ((w.max(16) & !1).min(3840), (h.max(16) & !1).min(2160));
        let total = if preset.kind == Kind::Movie { ((edit.ms() as u64 * fps as u64).div_ceil(1000) as u32).max(1) } else { 0 };
        let mut enc = HkvEncoder::new(preset.quality.max(1));
        enc.keyint = fps * 2;
        Ok(Exporter { preset, done: 0, total, edit, bytes, movies, fps, size, enc, video: Vec::new() })
    }

    /// Codifica il prossimo fotogramma; vero quando non ce n'è più da fare.
    pub fn step(&mut self) -> Result<bool, String> {
        if self.done < self.total {
            let t = (self.done as u64 * 1000 / self.fps as u64) as u32;
            let (w, h) = self.size;
            let mut img = Image::new(w, h);
            if let Some((ci, src_ms)) = self.edit.locate(t.min(self.edit.ms().saturating_sub(1))) {
                let s = self.edit.clips[ci].src;
                if let Some(f) = self.movies[s].as_mut().and_then(|m| m.frame(src_ms as u64)) {
                    let f = self.edit.apply(f);
                    img = if (f.w, f.h) == (w, h) { f } else { ops::resize(&f, w, h, Filter::Bilinear) };
                }
            }
            let data = self.enc.encode(&Frame::from_image(&img, Colors::default())).map_err(|e| format!("HKV: {e:?}"))?;
            self.video.push(Packet { track: 1, pts: t as i64, dts: t as i64, key: data[0] & 1 == 0, data });
            self.done += 1;
        }
        Ok(self.done >= self.total)
    }

    /// Finisce il lavoro: `(estensione, byte)`.
    pub fn finish(mut self) -> Result<(&'static str, Vec<u8>), String> {
        while !self.step()? {}
        match self.preset.kind {
            Kind::Same => self.same(),
            Kind::Wav => Ok(("wav", prisma::audio::wav::encode(&self.pcm()?.ok_or("nessun suono / no audio")?))),
            Kind::Flac => Ok(("flac", prisma::audio::flac::encode(&self.pcm()?.ok_or("nessun suono / no audio")?).map_err(|e| format!("FLAC: {e:?}"))?)),
            Kind::Movie => self.movie(),
        }
    }

    /// Il suono di tutte le clip in fila, stereo alla frequenza del primo file con suono; dove
    /// una clip non ha suono c'è silenzio, così il resto non si sposta.
    fn pcm(&self) -> Result<Option<Pcm>, String> {
        let mut rate = 0;
        let mut parts: Vec<Option<Pcm>> = Vec::new();
        for c in &self.edit.clips {
            let p = clip_pcm(&self.bytes[c.src], c.from, c.to);
            if rate == 0 {
                rate = p.as_ref().map_or(0, |p| p.rate);
            }
            parts.push(p);
        }
        if rate == 0 {
            return Ok(None);
        }
        let mut data = Vec::new();
        for (c, p) in self.edit.clips.iter().zip(parts) {
            let want = (c.ms() as u64 * rate as u64 / 1000) as usize * 2;
            let mut d = p.map(|p| convert(&p, rate)).unwrap_or_default();
            d.resize(want, 0);
            data.extend_from_slice(&d);
        }
        Ok(Some(Pcm { rate, channels: 2, data }))
    }

    fn movie(&self) -> Result<(&'static str, Vec<u8>), String> {
        let ms = self.edit.ms() as u64;
        let (w, h) = self.size;
        let video = Track { id: 1, codec: Codec::Hkv, video: true, w, h, timescale: 1000, duration_ms: ms, tag: *b"HKV1", ..Track::default() };
        let mut tracks = vec![video];
        let mut packets = self.video.clone();
        if let Some(pcm) = self.pcm()? {
            let f = prisma::audio::flac::encode(&pcm).map_err(|e| format!("FLAC: {e:?}"))?;
            let rate = pcm.rate;
            tracks.push(Track { id: 2, codec: Codec::Flac, rate, channels: 2, bits: 16, timescale: rate, duration_ms: ms, tag: *b"fLaC", codec_private: f[..42].to_vec(), ..Track::default() });
            for (k, w) in flac_frames(&f[42..]).windows(2).enumerate() {
                packets.push(Packet { track: 2, pts: (k * 4096) as i64, dts: (k * 4096) as i64, key: true, data: f[42 + w[0]..42 + w[1]].to_vec() });
            }
        }
        interleave(&tracks, &mut packets);
        let meta = Meta { title: title(&self.edit), comment: "Proiettore".into(), ..Meta::default() };
        Ok(("mkv", ct::mux_mkv(&tracks, &packets, &meta).map_err(|e| format!("contenitore / container: {e:?}"))?))
    }

    /// «Originale»: i pacchetti delle clip, ricuciti.
    fn same(&self) -> Result<(&'static str, Vec<u8>), String> {
        if self.edit.transformed() {
            return Err("ruotare o capovolgere richiede la ricodifica: scegli 720p o 1080p / rotating or flipping needs re-encoding".into());
        }
        let mut demuxed: Vec<Option<ct::Demuxed>> = (0..self.bytes.len()).map(|_| None).collect();
        for c in &self.edit.clips {
            if demuxed[c.src].is_none() {
                demuxed[c.src] = Some(ct::demux(&self.bytes[c.src]).map_err(|_| "file senza contenitore (audio semplice) o illeggibile: scegli una preimpostazione / not a container, pick a preset")?);
            }
        }
        let first = demuxed[self.edit.clips[0].src].as_ref().unwrap();
        let tracks = first.tracks.clone();
        let mut out: Vec<Packet> = Vec::new();
        // dove finisce l'ultima clip, per ogni traccia (nei suoi tick)
        let mut offset: Vec<i64> = vec![0; tracks.len()];
        for c in &self.edit.clips {
            let d = demuxed[c.src].as_ref().unwrap();
            if !same_tracks(&tracks, &d.tracks) {
                return Err("le clip hanno formati diversi: scegli una preimpostazione che ricodifica / clips differ in format, pick a re-encoding preset".into());
            }
            let ms_of = |t: &Track, pts: i64| (pts.max(0) as u64 * 1000 / t.timescale.max(1) as u64) as u32;
            // l'inizio effettivo: il fotogramma chiave prima di `from` (se c'è un video)
            let mut start = c.from;
            for t in d.tracks.iter().filter(|t| t.video) {
                let key = d.packets.iter().filter(|p| p.track == t.id && p.key && ms_of(t, p.pts) <= c.from).map(|p| ms_of(t, p.pts)).max();
                start = start.min(key.unwrap_or(0));
            }
            for (ti, t) in d.tracks.iter().enumerate() {
                let ts = t.timescale.max(1) as i64;
                let at = |ms: u32| ms as i64 * ts / 1000;
                for p in d.packets.iter().filter(|p| p.track == t.id) {
                    let m = ms_of(t, p.pts);
                    if m >= start && m < c.to {
                        let shift = offset[ti] - at(start);
                        out.push(Packet { track: p.track, pts: p.pts + shift, dts: p.dts + shift, key: p.key, data: p.data.clone() });
                    }
                }
                offset[ti] += at(c.to - start);
            }
        }
        if out.is_empty() {
            return Err("nessun pacchetto nell'intervallo / no packets in range".into());
        }
        interleave(&tracks, &mut out);
        let mut meta = first.meta.clone();
        if meta.comment.is_empty() {
            meta.comment = "Proiettore".into();
        }
        let (ext, r) = match first.format {
            Format::Mp4 => ("mp4", ct::mux_mp4(&tracks, &out, &meta)),
            Format::Avi => ("avi", ct::mux_avi(&tracks, &out, &meta)),
            Format::Ogg => ("ogg", ct::mux_ogg(&tracks, &out, &meta)),
            _ => ("mkv", ct::mux_mkv(&tracks, &out, &meta)),
        };
        Ok((ext, r.map_err(|e| format!("contenitore / container: {e:?}"))?))
    }
}

fn title(e: &Edit) -> String {
    let n = e.sources[0].0.rsplit('/').next().unwrap_or("");
    n.rsplit_once('.').map_or(n, |x| x.0).into()
}

/// Stesse tracce (codec, formato, dati privati): si possono cucire i pacchetti.
fn same_tracks(a: &[Track], b: &[Track]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.codec, x.video, x.w, x.h, x.rate, x.channels, x.timescale, &x.codec_private) == (y.codec, y.video, y.w, y.h, y.rate, y.channels, y.timescale, &y.codec_private))
}

/// Pacchetti in ordine di tempo (video e audio mescolati, come vuole l'interlacciamento).
fn interleave(tracks: &[Track], p: &mut [Packet]) {
    let ts = |id: u32| tracks.iter().find(|t| t.id == id).map_or(1000, |t| t.timescale.max(1)) as i64;
    p.sort_by_key(|q| q.dts * 1_000_000 / ts(q.track));
}

/// Il suono di `from..to` ms di un file, stereo i16 alla frequenza del file.
fn clip_pcm(bytes: &Rc<Vec<u8>>, from: u32, to: u32) -> Option<Pcm> {
    let Src::Stream(mut s) = Src::open((**bytes).clone())? else { return None };
    let (rate, ch) = (s.rate.max(1), s.channels.max(1) as usize);
    s.seek(from as u64 * rate as u64 / 1000);
    let want = ((to - from) as u64 * rate as u64 / 1000) as usize;
    let mut data = Vec::with_capacity(want * 2);
    while data.len() < want * 2 {
        let Some(f) = s.next_frame() else { break };
        for x in f.chunks_exact(ch) {
            data.extend_from_slice(&[x[0], x[1.min(ch - 1)]]);
        }
    }
    data.truncate(want * 2);
    Some(Pcm { rate, channels: 2, data })
}

/// Stereo alla frequenza `rate` (interpolazione lineare).
fn convert(p: &Pcm, rate: u32) -> Vec<i16> {
    if p.rate == rate || p.data.is_empty() {
        return p.data.clone();
    }
    let n = p.data.len() / 2;
    let out = (n as u64 * rate as u64 / p.rate as u64) as usize;
    let mut v = Vec::with_capacity(out * 2);
    for i in 0..out {
        let pos = i as u64 * p.rate as u64 * 256 / rate as u64;
        let (j, f) = ((pos >> 8) as usize, (pos & 255) as i32);
        let at = |k: usize, c: usize| p.data[k.min(n - 1) * 2 + c] as i32;
        for c in 0..2 {
            v.push((at(j, c) + (((at(j + 1, c) - at(j, c)) * f) >> 8)) as i16);
        }
    }
    v
}

/// Tutto in una volta.
pub fn export(p: &Player, key: &str) -> Result<(&'static str, Vec<u8>), String> {
    let pr = preset(key).ok_or_else(|| format!("preimpostazione sconosciuta / unknown preset: {key}"))?;
    Exporter::new(p, pr)?.finish()
}
