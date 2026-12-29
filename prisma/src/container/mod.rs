//! Contenitori: separazione (demux) e unione (mux) dei flussi, senza decodificarli.
//! Lettura: Ogg, AVI (anche OpenDML), MP4/MOV/M4A, Matroska/WebM, IVF, Y4M, MPEG-TS.
//! Scrittura: Matroska/WebM, MP4 (faststart), AVI, Ogg, IVF, Y4M.
//!
//! Convenzioni comuni a tutti i formati, così che un remux sia una copia:
//! - `pts`/`dts` sono nell'unità della traccia (`Track::timescale` tick al secondo);
//! - i dati dei pacchetti restano come li vuole il codec nei contenitori moderni:
//!   H.264/H.265 con lunghezze a 4 byte (il TS viene convertito da Annex B), AAC senza ADTS;
//! - `codec_private`: avcC/hvcC/av1C/vpcC per il video, AudioSpecificConfig per AAC,
//!   OpusHead per Opus, "fLaC"+blocchi per FLAC, i tre header Vorbis/Theora in lacing Xiph;
//! - PCM: `Pcm` è little endian con segno (a 8 bit senza segno, come in WAV), `PcmBe` big endian.
//!
//! Per i file grandi `Reader` scorre MP4 e Matroska un pacchetto alla volta leggendo
//! solo i byte che servono, tramite una funzione `read(offset, buf) -> byte letti`.
pub mod avi;
pub mod ivf;
pub mod mkv;
pub mod mp4;
pub mod mxf;
pub(crate) mod nal;
pub mod ogg;
pub mod ts;
pub mod y4m;
#[cfg(test)]
mod tests;

use crate::mem::Free;
use crate::timecode::Timecode;
use crate::{Error, Result};
use alloc::{string::String, vec, vec::Vec};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Codec {
    H264,
    H265,
    Vp8,
    Vp9,
    Av1,
    Mpeg4,
    Mpeg2,
    Mjpeg,
    Png,
    /// Codec video di HaikuOS (fourcc "HKV1").
    Hkv,
    /// Video non compresso: il formato dei pixel sta in `Track::tag` (es. "I420", "BGR\x18").
    Raw,
    Theora,
    /// DNxHD/DNxHR (VC-3): per ora si scrive soltanto.
    Dnx,
    /// Apple ProRes (RDD 36): si legge soltanto.
    Prores,
    Aac,
    Mp3,
    Mp2,
    Vorbis,
    Opus,
    Flac,
    Alac,
    Ac3,
    Eac3,
    Pcm,
    PcmBe,
    PcmF32,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Ogg,
    Avi,
    Mp4,
    Mkv,
    Ivf,
    Y4m,
    Ts,
    /// AAC da solo, un'intestazione ADTS davanti a ogni pacchetto.
    Adts,
    /// Dolby Digital (Plus) da solo.
    Ac3,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Track {
    /// Identificativo usato da `Packet::track` (numero di traccia, PID, serial Ogg...).
    pub id: u32,
    pub codec: Codec,
    pub video: bool,
    pub w: u32,
    pub h: u32,
    /// Campioni al secondo (audio).
    pub rate: u32,
    pub channels: u16,
    /// Bit per campione (PCM) o per pixel (video grezzo); 0 se non serve.
    pub bits: u16,
    /// Tick al secondo di `pts`/`dts`.
    pub timescale: u32,
    pub codec_private: Vec<u8>,
    pub duration_ms: u64,
    /// Dove finisce davvero il suono, nei tick di `pts`: oltre c'è solo ciò che il codificatore aggiunge per riempire
    /// l'ultimo pacchetto. `None`: il file non lo dice.
    pub end: Option<i64>,
    /// Lingua ISO 639-2 ("ita", "eng"); vuota se ignota.
    pub lang: String,
    /// Fourcc originale (AVI, IVF, MP4) o formato dei pixel per `Raw`.
    pub tag: [u8; 4],
    /// Quarti di giro in senso orario per vederla dritta: i telefoni girano il filmato e lo scrivono qui.
    pub turns: u8,
    /// La memoria che resta a chi la decodifica.
    pub free: Free,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Packet {
    pub track: u32,
    pub pts: i64,
    pub dts: i64,
    pub key: bool,
    pub data: Vec<u8>,
}

/// Dove sta un pacchetto nel file, senza i suoi byte: per chi salta da un punto all'altro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Place {
    pub track: u32,
    pub pts: i64,
    pub dts: i64,
    pub key: bool,
    pub off: u64,
    pub len: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Meta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub date: String,
    pub comment: String,
    pub genre: String,
}

impl Meta {
    /// Chiavi in stile Vorbis/Matroska (TITLE, ARTIST...) con il campo corrispondente.
    pub fn fields(&self) -> [(&'static str, &String); 6] {
        [("TITLE", &self.title), ("ARTIST", &self.artist), ("ALBUM", &self.album), ("DATE", &self.date), ("COMMENT", &self.comment), ("GENRE", &self.genre)]
    }
    /// Imposta il campo della chiave (maiuscole o minuscole); le chiavi ignote non contano.
    pub fn set(&mut self, key: &str, v: &str) {
        let f = match key.to_ascii_uppercase().as_str() {
            "TITLE" => &mut self.title,
            "ARTIST" | "AUTHOR" => &mut self.artist,
            "ALBUM" => &mut self.album,
            "DATE" | "YEAR" | "DATE_RELEASED" => &mut self.date,
            "COMMENT" | "DESCRIPTION" => &mut self.comment,
            "GENRE" => &mut self.genre,
            _ => return,
        };
        if f.is_empty() {
            *f = v.into();
        }
    }
    pub fn is_empty(&self) -> bool {
        self.fields().iter().all(|(_, v)| v.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Demuxed {
    pub format: Format,
    pub tracks: Vec<Track>,
    /// In ordine di file (interlacciati).
    pub packets: Vec<Packet>,
    pub meta: Meta,
}

/// Riconosce il contenitore dai primi byte.
pub fn sniff(b: &[u8]) -> Option<Format> {
    Some(match b {
        [b'O', b'g', b'g', b'S', ..] => Format::Ogg,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'A', b'V', b'I', b' ', ..] => Format::Avi,
        [_, _, _, _, a, b, c, d, ..] if [b"ftyp", b"moov", b"mdat", b"free", b"wide", b"skip"].contains(&&[*a, *b, *c, *d]) => Format::Mp4,
        [0x1A, 0x45, 0xDF, 0xA3, ..] => Format::Mkv,
        [b'D', b'K', b'I', b'F', ..] => Format::Ivf,
        [b'Y', b'U', b'V', b'4', b'M', b'P', b'E', b'G', b'2', ..] => Format::Y4m,
        _ if ts::sync(b).is_some() => Format::Ts,
        _ if ts::adts(b).and_then(|(_, n)| ts::adts(b.get(n..)?)).is_some() => Format::Adts,
        [0x0B, 0x77, ..] if crate::audio::ac3::unit(b).is_some_and(|u| b.len() == u.0 || crate::audio::ac3::unit(&b[u.0..]).is_some()) => Format::Ac3,
        _ => return None,
    })
}

/// Separa tutto il file in tracce e pacchetti.
pub fn demux(b: &[u8]) -> Result<Demuxed> {
    demux_within(b, Free::default())
}

/// `demux` con la memoria che resta: `Unsupported` se non basta. Ne tengono conto anche i decoder delle sue tracce.
pub fn demux_within(b: &[u8], free: Free) -> Result<Demuxed> {
    let f = sniff(b).ok_or(Error::Format)?;
    let (mut tracks, packets, meta) = match f {
        Format::Mp4 | Format::Mkv => {
            let mut read = from_slice(b);
            let mut r = Reader::within(b.len() as u64, free, &mut read)?;
            let (mut ps, mut total) = (Vec::new(), 0);
            while let Some(p) = r.next(&mut read)? {
                // tabelle ostili possono rileggere gli stessi byte all'infinito
                total += p.data.len();
                if total > 8 * b.len() + (1 << 20) {
                    return Err(Error::Corrupt);
                }
                free.push(&mut ps, p)?;
            }
            (r.tracks, ps, r.meta)
        }
        Format::Ogg => ogg::demux(b, free)?,
        Format::Avi => avi::demux(b, free)?,
        Format::Ivf => ivf::demux(b, free)?,
        Format::Y4m => y4m::demux(b, free)?,
        Format::Ts => ts::demux(b, free)?,
        Format::Adts => ts::demux_adts(b, free)?,
        Format::Ac3 => ts::demux_ac3(b, free)?,
    };
    tracks.iter_mut().for_each(|t| t.free = free);
    Ok(Demuxed { format: f, tracks, packets, meta })
}

/// Toglie da `ps` i pacchetti di una traccia, in ordine di file.
pub(crate) fn take(ps: &mut Vec<Packet>, t: &Track) -> Result<Vec<Packet>> {
    let n = ps.iter().filter(|p| p.track == t.id).count();
    t.free.need(n * size_of::<Packet>())?;
    let mut v = Vec::with_capacity(n);
    v.extend(ps.extract_if(.., |p| p.track == t.id));
    Ok(v)
}

/// Tracce al più: le altre non si leggono.
const MOST: usize = 64;

/// Un pacchetto in fondo all'elenco, coi byte `d`.
fn add(ps: &mut Vec<Packet>, free: Free, p: Packet, d: &[u8]) -> Result<()> {
    free.need(d.len())?;
    free.push(ps, Packet { data: d.to_vec(), ..p })
}

pub use avi::mux as mux_avi;
pub use ivf::mux as mux_ivf;
pub use mkv::mux as mux_mkv;
pub use mp4::mux as mux_mp4;
pub use ogg::mux as mux_ogg;
pub use y4m::mux as mux_y4m;

// ---------------------------------------------------------------- lettura a pezzi

/// Lettura casuale dal file: riempie `buf` da `offset`, ritorna i byte letti.
pub type ReadAt<'a> = dyn FnMut(u64, &mut [u8]) -> usize + 'a;

/// Lettore a flusso per MP4 e Matroska: le intestazioni all'apertura, poi un pacchetto
/// per chiamata senza tenere in memoria i dati già letti.
pub struct Reader {
    pub format: Format,
    pub tracks: Vec<Track>,
    pub meta: Meta,
    /// Il timecode del primo fotogramma, se il file lo porta.
    pub time: Option<Timecode>,
    f: File,
    st: State,
}

/// Il file che si legge: quanto è lungo, e la memoria che resta.
#[derive(Clone, Copy)]
struct File {
    len: u64,
    free: Free,
}

enum State {
    Mp4(mp4::Cursor),
    Mkv(mkv::Cursor),
}

impl Reader {
    /// `len`: lunghezza del file.
    pub fn open(len: u64, read: &mut ReadAt) -> Result<Reader> {
        Reader::within(len, Free::default(), read)
    }

    /// `open` con la memoria che resta: `Unsupported` se non basta, anche per un pacchetto.
    pub fn within(len: u64, free: Free, read: &mut ReadAt) -> Result<Reader> {
        let f = File { len, free };
        let head = fetch(read, f, 0, len.min(64) as usize)?;
        let (format, tracks, meta, time, st) = match sniff(&head) {
            Some(Format::Mp4) => {
                let (t, m, h, c) = mp4::open(f, read)?;
                (Format::Mp4, t, m, h, State::Mp4(c))
            }
            Some(Format::Mkv) => {
                let (t, m, c) = mkv::open(f, read)?;
                (Format::Mkv, t, m, None, State::Mkv(c))
            }
            _ => return Err(Error::Format),
        };
        Ok(Reader { format, tracks, meta, time, f, st })
    }

    /// D'ora in poi solo i pacchetti della traccia `id`.
    pub fn only(&mut self, id: u32) {
        match &mut self.st {
            State::Mp4(c) => c.only(id),
            State::Mkv(c) => c.only(id),
        }
    }

    /// Salta: i prossimi pacchetti della traccia `id` partono da un fotogramma chiave (o da un po' prima) che si vede entro
    /// `ms`, o dal primo.
    pub fn seek(&mut self, id: u32, ms: u64, read: &mut ReadAt) -> Result<()> {
        let scale = |id| self.tracks.iter().find(|t| t.id == id).map_or(1, |t| t.timescale);
        match &mut self.st {
            State::Mp4(c) => c.seek(scale, ms),
            State::Mkv(c) => c.seek(self.f, read, id as u64, (ms as i128 * scale(id) as i128 / 1000).min(1 << 60) as i64)?,
        }
        Ok(())
    }

    /// Il prossimo pacchetto in ordine di file; `None` alla fine.
    pub fn next(&mut self, read: &mut ReadAt) -> Result<Option<Packet>> {
        match &mut self.st {
            State::Mp4(c) => c.next(self.f, read),
            State::Mkv(c) => c.next(self.f, read),
        }
    }

    /// Dove stanno tutti i pacchetti che restano, in ordine di file. `None`: questo contenitore non lo dice in testa, e
    /// bisogna scorrerlo.
    pub fn places(&mut self) -> Option<Vec<Place>> {
        let State::Mp4(c) = &mut self.st else { return None };
        let mut v = Vec::new();
        while let Some(p) = c.place().filter(|p| p.off.checked_add(p.len as u64).is_some_and(|e| e <= self.f.len)) {
            self.f.free.push(&mut v, p).ok()?;
        }
        Some(v)
    }
}

/// Lettura da un file già in memoria.
pub fn from_slice(b: &[u8]) -> impl FnMut(u64, &mut [u8]) -> usize + '_ {
    |o, d| {
        let s = b.get(o as usize..).unwrap_or(&[]);
        let n = s.len().min(d.len());
        d[..n].copy_from_slice(&s[..n]);
        n
    }
}

/// `n` byte da `off`; oltre la fine del file è `Eof` (e niente allocazioni enormi).
fn fetch(read: &mut ReadAt, f: File, off: u64, n: usize) -> Result<Vec<u8>> {
    if off.checked_add(n as u64).is_none_or(|e| e > f.len) {
        return Err(Error::Eof);
    }
    f.free.need(n)?;
    let mut v = vec![0; n];
    if read(off, &mut v) < n {
        return Err(Error::Eof);
    }
    Ok(v)
}

// ---------------------------------------------------------------- byte

/// Intero big endian di `n` byte da `o`; 0 se fuori dai limiti.
pub(crate) fn be(b: &[u8], o: usize, n: usize) -> u64 {
    b.get(o..o.saturating_add(n)).map_or(0, |s| s.iter().fold(0, |v, &x| v << 8 | x as u64))
}

pub(crate) fn le(b: &[u8], o: usize, n: usize) -> u64 {
    b.get(o..o.saturating_add(n)).map_or(0, |s| s.iter().rev().fold(0, |v, &x| v << 8 | x as u64))
}

pub(crate) fn tag4(b: &[u8], o: usize) -> [u8; 4] {
    b.get(o..o + 4).map_or([0; 4], |s| [s[0], s[1], s[2], s[3]])
}

/// Un testo del file: finisce allo zero, o a 64 KB.
pub(crate) fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b[..b.len().min(1 << 16)].split(|&c| c == 0).next().unwrap_or(&[])).into()
}

/// Indice della traccia con quell'`id`.
pub(crate) fn find(tracks: &[Track], id: u32) -> Result<usize> {
    tracks.iter().position(|t| t.id == id).ok_or(Error::Corrupt)
}

/// Ordine di scrittura: fusione delle tracce per tempo di decodifica; dentro ogni
/// traccia resta l'ordine dato (che è quello di decodifica).
pub(crate) fn interleave(tracks: &[Track], ps: &[Packet]) -> Result<Vec<usize>> {
    let mut q: Vec<Vec<usize>> = vec![Vec::new(); tracks.len()];
    for (i, p) in ps.iter().enumerate() {
        // tempi assurdi (oltre 2^48 tick) sono dati rotti: meglio un errore che un overflow
        if p.pts.unsigned_abs().max(p.dts.unsigned_abs()) > 1 << 48 {
            return Err(Error::Corrupt);
        }
        q[find(tracks, p.track)?].push(i);
    }
    let mut at = vec![0; tracks.len()];
    let mut o = Vec::with_capacity(ps.len());
    // il dts in secondi, confrontato senza arrotondare: a/ta < b/tb ⇔ a·tb < b·ta
    let time = |k: usize, i: usize| (ps[i].dts as i128, tracks[k].timescale.max(1) as i128);
    while let Some(k) = (0..q.len()).filter(|&k| at[k] < q[k].len()).min_by(|&a, &b| {
        let ((x, tx), (y, ty)) = (time(a, q[a][at[a]]), time(b, q[b][at[b]]));
        (x * ty).cmp(&(y * tx))
    }) {
        o.push(q[k][at[k]]);
        at[k] += 1;
    }
    Ok(o)
}

/// `v` da `from` tick/s a `to` tick/s, arrotondato.
pub(crate) fn rescale(v: i64, from: u32, to: u32) -> i64 {
    let f = from.max(1) as i128;
    ((v as i128 * to as i128 + f.div_euclid(2)).div_euclid(f)) as i64
}

// ---------------------------------------------------------------- codici dei codec

/// Fourcc AVI/VfW → codec video (maiuscole o minuscole).
pub(crate) fn from_fourcc(f: [u8; 4]) -> Codec {
    use Codec::*;
    match &f.map(|c| c.to_ascii_uppercase()) {
        b"H264" | b"X264" | b"AVC1" | b"DAVC" => H264,
        b"HEVC" | b"H265" | b"HVC1" => H265,
        b"VP80" => Vp8,
        b"VP90" => Vp9,
        b"AV01" => Av1,
        b"MJPG" | b"AVRN" | b"LJPG" => Mjpeg,
        b"MPNG" | b"PNG " => Png,
        b"FMP4" | b"XVID" | b"DIVX" | b"DX50" | b"MP4V" => Mpeg4,
        b"MPG2" | b"MPEG" => Mpeg2,
        b"HKV1" => Hkv,
        [0, 0, 0, 0] | b"DIB " | b"RAW " | b"I420" | b"IYUV" | b"YV12" | b"Y42B" | b"Y444" | b"Y41B" | b"Y800" | b"YUY2" | b"UYVY" | b"NV12" => Raw,
        _ => Unknown,
    }
}

pub(crate) fn fourcc(c: Codec) -> Option<[u8; 4]> {
    use Codec::*;
    Some(*match c {
        H264 => b"H264",
        H265 => b"HEVC",
        Vp8 => b"VP80",
        Vp9 => b"VP90",
        Av1 => b"AV01",
        Mjpeg => b"MJPG",
        Png => b"MPNG",
        Mpeg4 => b"FMP4",
        Mpeg2 => b"MPG2",
        Hkv => b"HKV1",
        Raw => &[0; 4],
        _ => return None,
    })
}

/// Fourcc per AVI/VfW: per il video grezzo YUV quello del formato dei pixel ("I420"...).
pub(crate) fn vfw_fourcc(t: &Track) -> Option<[u8; 4]> {
    match t.codec {
        Codec::Raw if t.tag[..3] != *b"BGR" && t.tag != [0; 4] => Some(t.tag),
        c => fourcc(c),
    }
}

/// WAVEFORMATEX → (codec, canali, frequenza, bit). Con WAVE_FORMAT_EXTENSIBLE legge il sottotipo.
pub(crate) fn wave_format(b: &[u8]) -> (Codec, u16, u32, u16) {
    let mut tag = le(b, 0, 2);
    if tag == 0xFFFE && le(b, 16, 2) >= 22 {
        tag = le(b, 24, 2);
    }
    let c = match tag {
        1 => Codec::Pcm,
        3 => Codec::PcmF32,
        0x50 => Codec::Mp2,
        0x55 => Codec::Mp3,
        0xFF | 0x1610 | 0x706D => Codec::Aac,
        0xF1AC => Codec::Flac,
        0x2000 => Codec::Ac3,
        0x704F => Codec::Opus,
        0x674F..=0x6751 | 0x676F..=0x6771 => Codec::Vorbis,
        _ => Codec::Unknown,
    };
    (c, le(b, 2, 2) as u16, le(b, 4, 4) as u32, le(b, 14, 2) as u16)
}

pub(crate) fn wave_tag(c: Codec) -> Option<u16> {
    use Codec::*;
    Some(match c {
        Pcm => 1,
        PcmF32 => 3,
        Mp2 => 0x50,
        Mp3 => 0x55,
        Aac => 0xFF,
        Flac => 0xF1AC,
        Ac3 => 0x2000,
        _ => return None,
    })
}

/// BITMAPINFOHEADER (40 byte) per il video in AVI e in Matroska VfW.
pub(crate) fn bitmap_info(t: &Track, fcc: [u8; 4]) -> Vec<u8> {
    let bits = if t.codec == Codec::Raw && t.bits > 0 { t.bits } else { 24 };
    let mut v = Vec::with_capacity(40);
    for x in [40, t.w, t.h] {
        v.extend(x.to_le_bytes());
    }
    v.extend(1u16.to_le_bytes());
    v.extend(bits.to_le_bytes());
    v.extend(fcc);
    v.extend(((t.w as u64 * t.h as u64).saturating_mul(bits as u64 / 8).min(u32::MAX as u64) as u32).to_le_bytes());
    v.extend([0; 16]);
    v
}

/// Lato video da un BITMAPINFOHEADER.
pub(crate) fn read_bitmap_info(b: &[u8], t: &mut Track) {
    t.video = true;
    t.w = le(b, 4, 4) as u32;
    t.h = (le(b, 8, 4) as i32).unsigned_abs();
    t.bits = le(b, 14, 2) as u16;
    t.tag = tag4(b, 16);
    t.codec = from_fourcc(t.tag);
    if t.codec == Codec::Raw && t.tag == [0; 4] {
        t.tag = [b'B', b'G', b'R', t.bits as u8];
    }
}

// ---------------------------------------------------------------- Xiph

/// Lacing Xiph dei codec_private Vorbis/Theora: n-1, misure in blocchi da 255, dati.
pub(crate) fn xiph_split(b: &[u8]) -> Option<Vec<&[u8]>> {
    let n = *b.first()? as usize + 1;
    let (mut p, mut sizes) = (1, Vec::new());
    for _ in 1..n {
        let mut s = 0;
        loop {
            let x = *b.get(p)?;
            p += 1;
            s += x as usize;
            if x < 255 {
                break;
            }
        }
        sizes.push(s);
    }
    let mut out = Vec::new();
    for s in sizes {
        out.push(b.get(p..p.checked_add(s)?)?);
        p += s;
    }
    out.push(&b[p..]);
    Some(out)
}

pub(crate) fn xiph_join(parts: &[&[u8]]) -> Vec<u8> {
    let mut v = vec![parts.len().saturating_sub(1) as u8];
    for p in &parts[..parts.len().saturating_sub(1)] {
        v.extend(core::iter::repeat_n(255, p.len() / 255));
        v.push((p.len() % 255) as u8);
    }
    parts.iter().for_each(|p| v.extend_from_slice(p));
    v
}

/// Commenti Vorbis (Ogg, OpusTags, blocco FLAC): fornitore, poi "CHIAVE=valore".
pub(crate) fn read_comments(b: &[u8], m: &mut Meta) {
    let mut p = 4 + le(b, 0, 4) as usize;
    let n = le(b, p, 4);
    p += 4;
    for _ in 0..n.min(1000) {
        let l = le(b, p, 4) as usize;
        let Some(s) = b.get(p + 4..(p + 4).saturating_add(l)) else { return };
        if let Some(e) = s.iter().position(|&c| c == b'=') {
            m.set(&text(&s[..e]), &text(&s[e + 1..]));
        }
        p += 4 + l;
    }
}

pub(crate) fn write_comments(m: &Meta) -> Vec<u8> {
    let mut v = Vec::new();
    let vendor = b"prisma";
    v.extend((vendor.len() as u32).to_le_bytes());
    v.extend(vendor);
    let fs: Vec<_> = m.fields().into_iter().filter(|f| !f.1.is_empty()).collect();
    v.extend((fs.len() as u32).to_le_bytes());
    for (k, s) in fs {
        v.extend(((k.len() + 1 + s.len()) as u32).to_le_bytes());
        v.extend(k.as_bytes());
        v.push(b'=');
        v.extend(s.as_bytes());
    }
    v
}

// ---------------------------------------------------------------- durate dei pacchetti audio

/// Campioni (a 48 kHz) di un pacchetto Opus, dalla TOC.
pub(crate) fn opus_samples(p: &[u8]) -> u32 {
    let Some(&toc) = p.first() else { return 0 };
    let c = toc >> 3;
    let f = match c {
        0..12 => [480, 960, 1920, 2880][c as usize & 3],
        12..16 => [480, 960][c as usize & 1],
        _ => [120, 240, 480, 960][c as usize & 3],
    };
    f * match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => p.get(1).map_or(0, |&n| n as u32 & 0x3F),
    }
}

/// Campioni di un fotogramma FLAC, dalla sua intestazione.
pub(crate) fn flac_samples(f: &[u8]) -> u32 {
    if f.len() < 5 || f[0] != 0xFF || f[1] & 0xFE != 0xF8 {
        return 0;
    }
    let code = f[2] >> 4;
    // il numero del fotogramma è in UTF-8 esteso: la sua lunghezza dagli 1 in testa
    let at = 4 + (f[4].leading_ones() as usize).max(1);
    match code {
        1 => 192,
        2..=5 => 576 << (code - 2),
        6 => be(f, at, 1) as u32 + 1,
        7 => be(f, at, 2) as u32 + 1,
        8.. => 256 << (code - 8),
        _ => 0,
    }
}

/// Quel che serve per la durata dei pacchetti Vorbis: le due misure di blocco e,
/// per ogni modo, se usa quello lungo. I modi stanno in fondo all'header di setup:
/// si leggono a ritroso dal bit di framing (come fa ffmpeg).
#[derive(Debug, Clone, Default)]
pub(crate) struct Vorbis {
    bs: [u32; 2],
    long: Vec<bool>,
    prev: u32,
}

impl Vorbis {
    pub fn new(id: &[u8], setup: &[u8]) -> Option<Vorbis> {
        let x = *id.get(28)?;
        let bs = [1 << (x & 15), 1 << (x >> 4)];
        let bit = |i: usize| setup[i / 8] >> (i % 8) & 1;
        let field = |p: usize, n: usize| (0..n).fold(0, |v, j| v | (bit(p + j) as u32) << j);
        let top = (0..setup.len() * 8).rev().find(|&i| bit(i) == 1)?;
        let mut count = 0;
        for m in 1..=64 {
            let Some(p) = top.checked_sub(41 * m) else { break };
            // modo: blockflag(1) windowtype(16) transformtype(16) mapping(8)
            if field(p + 1, 32) != 0 || field(p + 33, 8) > 63 {
                break;
            }
            if p >= 6 && field(p - 6, 6) as usize + 1 == m {
                count = m;
            }
        }
        let long = (0..count).map(|i| bit(top - 41 * (count - i)) == 1).collect();
        (count > 0).then_some(Vorbis { bs, long, prev: 0 })
    }

    /// Campioni prodotti dal pacchetto (0 per il primo).
    pub fn samples(&mut self, p: &[u8]) -> u32 {
        let Some(&b) = p.first() else { return 0 };
        let bits = usize::BITS - (self.long.len() - 1).leading_zeros();
        let mode = (b as usize >> 1) & ((1 << bits) - 1);
        let cur = self.bs[*self.long.get(mode).unwrap_or(&false) as usize];
        let d = if self.prev == 0 { 0 } else { (self.prev + cur) / 4 };
        self.prev = cur;
        d
    }
}
