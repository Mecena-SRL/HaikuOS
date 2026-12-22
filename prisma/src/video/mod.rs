//! Video: codec e fotogrammi YUV 4:2:0.
//!
//! - `Vp8Decoder` ([`vp8`]): VP8 completo (RFC 6386), identico bit per bit a libvpx.
//! - [`vp9`]: VP9 profilo 0 (8 bit 4:2:0).
//! - [`ivf`]: contenitore IVF (VP8 grezzo, come lo scrivono vpxenc e ffmpeg).
//! - [`mjpeg`]: Motion-JPEG, ogni fotogramma è un JPEG (anche senza tabelle DHT).
//! - [`animation`]: GIF, APNG e WebP animati come sequenza di fotogrammi.
//! - HKV ([`hkv`]): il nostro formato di esportazione, codifica e decodifica.
//! - [`yuv`]: conversioni YUV ↔ RGB (BT.601/709, gamma limitata o piena).
//! - [`Decoder`]: il decoder giusto per una traccia di `container::demux`.
//! - [`Movie`]: un file video (qualunque contenitore) come fotogrammi per tempo.
//!
//! Tutti i decoder restituiscono [`Frame`]; `to_image` lo porta in ARGB.

pub mod h264;
pub mod h265;
pub mod hkv;
pub mod vp8;
mod vp8tab;
pub mod av1;
pub mod vp9;
pub mod yuv;

pub use hkv::{HkvDecoder, HkvEncoder};
pub use vp8::Vp8Decoder;
pub use yuv::{Colors, Matrix};

use crate::container::{self, Codec, Packet, Track};
use crate::{image, Error, Image, Result};
use alloc::vec::Vec;

/// Fotogramma YUV 4:2:0 a piani compatti: `y` è w×h, `u` e `v` sono
/// ⌈w/2⌉×⌈h/2⌉.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub colors: Colors,
    /// Fotogramma chiave (decodificabile da solo).
    pub key: bool,
    /// Da mostrare (falso per gli altref nascosti di VP8).
    pub shown: bool,
}

impl Frame {
    /// Fotogramma nero.
    pub fn new(w: u32, h: u32) -> Frame {
        let (n, c) = (w as usize * h as usize, w.div_ceil(2) as usize * h.div_ceil(2) as usize);
        Frame { w, h, y: alloc::vec![16; n], u: alloc::vec![128; c], v: alloc::vec![128; c], key: true, shown: true, ..Default::default() }
    }

    /// Larghezza e altezza dei piani di crominanza.
    pub fn chroma(&self) -> (usize, usize) {
        (self.w.div_ceil(2) as usize, self.h.div_ceil(2) as usize)
    }

    pub fn to_image(&self) -> Image {
        yuv::to_image(self)
    }

    pub fn from_image(img: &Image, colors: Colors) -> Frame {
        yuv::from_image(img, colors)
    }
}

/// File IVF: codec (fourcc), dimensioni, base dei tempi (rate/scale fotogrammi
/// al secondo) e i pacchetti in ordine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ivf<'a> {
    pub fourcc: [u8; 4],
    pub w: u16,
    pub h: u16,
    pub rate: u32,
    pub scale: u32,
    pub frames: Vec<&'a [u8]>,
}

/// Legge un file IVF ("DKIF"). Un ultimo pacchetto troncato viene scartato.
pub fn ivf(b: &[u8]) -> Result<Ivf<'_>> {
    if b.get(..4) != Some(b"DKIF") {
        return Err(Error::Format);
    }
    let hl = image::u16le(b, 6)? as usize;
    let mut i = hl.max(32);
    let mut frames = Vec::new();
    while let Ok(n) = image::u32le(b, i) {
        let Some(f) = b.get(i + 12..).and_then(|r| r.get(..n as usize)) else { break };
        frames.push(f);
        i += 12 + f.len();
    }
    Ok(Ivf {
        fourcc: b.get(8..12).ok_or(Error::Eof)?.try_into().map_err(|_| Error::Eof)?,
        w: image::u16le(b, 12)?,
        h: image::u16le(b, 14)?,
        rate: image::u32le(b, 16)?,
        scale: image::u32le(b, 20)?,
        frames,
    })
}

/// Un fotogramma Motion-JPEG (AVI "MJPG", QuickTime "jpeg"): un JPEG intero,
/// spesso senza tabelle Huffman (si usano quelle standard).
pub fn mjpeg(b: &[u8]) -> Result<Image> {
    image::jpeg::decode(b)
}

/// GIF, APNG o WebP animati come video: fotogrammi interi della tela con durata.
pub fn animation(b: &[u8]) -> Result<Vec<image::Frame>> {
    match image::sniff(b) {
        Some(image::Format::Gif | image::Format::Png | image::Format::WebP) => image::decode_frames(b),
        _ => Err(Error::Format),
    }
}

/// Decoder di una traccia video: VP8, HKV, MJPEG/PNG (un'immagine per pacchetto)
/// e grezzo I420.
pub enum Decoder {
    Vp8(alloc::boxed::Box<Vp8Decoder>),
    Hkv(alloc::boxed::Box<HkvDecoder>),
    Still,
    I420(u32, u32),
    /// Decoder del registro di sistema ([`crate::codec`]): H.264 e quelli che verranno.
    Ext(alloc::boxed::Box<dyn crate::codec::VideoDecoder>),
}

impl Decoder {
    pub fn new(t: &Track) -> Result<Decoder> {
        Ok(match t.codec {
            Codec::Vp8 => Decoder::Vp8(Default::default()),
            Codec::Hkv => Decoder::Hkv(alloc::boxed::Box::new(HkvDecoder::new())),
            Codec::Mjpeg | Codec::Png => Decoder::Still,
            // 12 bit per pixel: 4:2:0 a 8 bit (p10/p12 hanno campioni da 2 byte)
            Codec::Raw if &t.tag == b"I420" && t.bits <= 12 => {
                image::check_dims(t.w, t.h)?;
                Decoder::I420(t.w, t.h)
            }
            _ => Decoder::Ext(crate::codec::video_decoder(t)?),
        })
    }

    /// Fotogramma YUV del pacchetto; `None` se non va mostrato (altref di VP8).
    pub fn frame(&mut self, p: &[u8]) -> Result<Option<Frame>> {
        Ok(match self {
            Decoder::Vp8(d) => Some(d.decode(p)?).filter(|f| f.shown).cloned(),
            Decoder::Hkv(d) => Some(d.decode(p)?.clone()),
            Decoder::Ext(d) => d.decode(p)?,
            Decoder::Still => Some(Frame::from_image(&image::decode(p)?, Colors { matrix: Matrix::Bt601, full: true })),
            &mut Decoder::I420(w, h) => {
                let (n, c) = (w as usize * h as usize, w.div_ceil(2) as usize * h.div_ceil(2) as usize);
                let p = p.get(..n + 2 * c).ok_or(Error::Eof)?;
                Some(Frame { w, h, y: p[..n].to_vec(), u: p[n..n + c].to_vec(), v: p[n + c..].to_vec(), colors: Colors::default(), key: true, shown: true })
            }
        })
    }

    /// Decodifica un pacchetto solo per aggiornare i riferimenti (VP8, HKV); le immagini
    /// isolate non servono finché non si mostrano.
    pub fn skip(&mut self, p: &[u8]) {
        match self {
            Decoder::Vp8(d) => _ = d.decode(p),
            Decoder::Hkv(d) => _ = d.decode(p),
            Decoder::Ext(d) => d.skip(p),
            _ => {}
        }
    }

    /// Lo stesso in ARGB, senza passare per YUV quando il pacchetto è già un'immagine.
    pub fn image(&mut self, p: &[u8]) -> Result<Option<Image>> {
        match self {
            Decoder::Still => image::decode(p).map(Some),
            Decoder::Vp8(d) => d.decode(p).map(|f| f.shown.then(|| f.to_image())),
            _ => Ok(self.frame(p)?.map(|f| f.to_image())),
        }
    }
}

/// Un file video come sequenza di immagini nel tempo: la prima traccia video che sappiamo
/// decodificare. `frame(ms)` decodifica in avanti dal punto giusto (dal fotogramma chiave
/// precedente se si salta indietro o lontano), così la riproduzione costa un pacchetto
/// per fotogramma. Con i B-frame i pacchetti si decodificano nell'ordine del file e si
/// mostrano in ordine di tempo: i fotogrammi già decodificati ma non ancora mostrati restano
/// in una piccola memoria.
pub struct Movie {
    pub w: u32,
    pub h: u32,
    /// Durata in millisecondi.
    pub ms: u64,
    pub track: Track,
    /// Pacchetti in ordine di visualizzazione (per tempo).
    packets: Vec<Packet>,
    /// Per ogni indice di visualizzazione, la posizione del pacchetto nell'ordine di decodifica.
    dpos: Vec<usize>,
    /// Per ogni posizione di decodifica, l'indice di visualizzazione.
    by_dpos: Vec<usize>,
    /// Ordine di decodifica e di visualizzazione coincidono: si può saltare la memoria.
    in_order: bool,
    /// Indici dei fotogrammi chiave in ordine di visualizzazione (il primo conta come chiave).
    keys: Vec<usize>,
    dec: Decoder,
    /// Prossima posizione di decodifica e ultima immagine uscita.
    next: usize,
    img: Option<Image>,
    img_at: Option<usize>,
    /// Fotogrammi decodificati per posizione di decodifica (solo con riordino).
    held: alloc::collections::BTreeMap<usize, Frame>,
    /// Misura a cui riportare i fotogrammi, per i flussi che la cambiano.
    size: Option<(u32, u32)>,
}

/// Fotogrammi decodificati tenuti in memoria quando i B-frame cambiano l'ordine.
const HELD: usize = 10;

impl Movie {
    pub fn open(b: &[u8]) -> Result<Movie> {
        let d = container::demux(b)?;
        let (track, dec) = d.tracks.into_iter().filter(|t| t.video).find_map(|t| Decoder::new(&t).ok().map(|d| (t, d))).ok_or(Error::Unsupported)?;
        let mut file: Vec<Packet> = d.packets.into_iter().filter(|p| p.track == track.id).collect();
        if file.is_empty() {
            return Err(Error::Eof);
        }
        // ordine di decodifica: quello del file, ma per dts se i dts sono coerenti
        if file.windows(2).any(|w| w[1].dts < w[0].dts) {
            file.sort_by_key(|p| p.dts);
        }
        let mut disp: Vec<usize> = (0..file.len()).collect();
        disp.sort_by_key(|&i| file[i].pts);
        let mut dpos = alloc::vec![0; file.len()];
        for (di, &fi) in disp.iter().enumerate() {
            dpos[di] = fi;
        }
        let mut by_dpos = alloc::vec![0; file.len()];
        for (di, &fi) in dpos.iter().enumerate() {
            by_dpos[fi] = di;
        }
        let in_order = dpos.iter().enumerate().all(|(i, &p)| i == p);
        let packets: Vec<Packet> = disp.iter().map(|&i| file[i].clone()).collect();
        let last = packets.iter().map(|p| p.pts).max().unwrap_or(0);
        let ms = track.duration_ms.max(Movie::at(&track, last));
        let keys = (0..packets.len()).filter(|&i| i == 0 || packets[i].key).collect();
        // dal flusso, non dal contenitore: in un file rovinato quella può essere qualunque cosa
        let size = match track.codec {
            Codec::Vp9 => vp9::key_size(&file[0].data),
            Codec::Av1 => av1::key_size(&file[0].data),
            _ => None,
        };
        Ok(Movie { size, w: track.w, h: track.h, ms, track, packets, dpos, by_dpos, in_order, keys, dec, next: 0, img: None, img_at: None, held: Default::default() })
    }

    fn at(t: &Track, pts: i64) -> u64 {
        (pts.max(0) as u64).saturating_mul(1000) / t.timescale.max(1) as u64
    }

    /// Numero di fotogrammi (pacchetti video, anche quelli che non si mostrano).
    pub fn frames(&self) -> usize {
        self.packets.len()
    }

    /// Istante in ms del fotogramma `i` (l'ultimo se `i` è oltre la fine).
    pub fn frame_ms(&self, i: usize) -> u64 {
        self.packets.get(i).or(self.packets.last()).map_or(0, |p| Movie::at(&self.track, p.pts))
    }

    /// Indice del fotogramma mostrato all'istante `ms`.
    pub fn index_at(&self, ms: u64) -> usize {
        self.packets.partition_point(|p| Movie::at(&self.track, p.pts) <= ms).saturating_sub(1)
    }

    /// Fotogrammi al secondo medi (0 se c'è un solo fotogramma).
    pub fn fps(&self) -> f32 {
        let n = self.packets.len();
        let span = self.frame_ms(n.saturating_sub(1)).saturating_sub(self.frame_ms(0));
        if n < 2 || span == 0 { 0.0 } else { (n - 1) as f32 * 1000.0 / span as f32 }
    }

    /// Indice del fotogramma chiave a cui si riparte per arrivare a `ms`.
    pub fn key_before(&self, ms: u64) -> usize {
        let want = self.index_at(ms);
        self.keys[self.keys.partition_point(|&k| k <= want).saturating_sub(1)]
    }

    /// Immagine da mostrare all'istante `ms`; `None` se nessun fotogramma si decodifica.
    /// I pacchetti intermedi si decodificano senza convertirli in ARGB.
    pub fn frame(&mut self, ms: u64) -> Option<&Image> {
        let want = self.index_at(ms);
        let key = self.keys[self.keys.partition_point(|&k| k <= want).saturating_sub(1)];
        if self.in_order {
            if want + 1 < self.next || key >= self.next {
                self.next = key;
                if let Decoder::Ext(d) = &mut self.dec {
                    d.reset();
                }
            }
            while self.next <= want && self.next < self.packets.len() {
                let d = &self.packets[self.next].data;
                if self.next == want {
                    if let Ok(Some(i)) = self.dec.image(d) {
                        self.img = Some(fit(self.size, i));
                    }
                } else {
                    self.dec.skip(d);
                }
                self.next += 1;
            }
            return self.img.as_ref();
        }
        // con riordino: si decodifica in ordine di file e si tengono i fotogrammi
        if self.img_at == Some(want) {
            return self.img.as_ref();
        }
        let target = self.dpos[want];
        let start = self.dpos[key];
        if !self.held.contains_key(&target) {
            if target < self.next || start > self.next {
                self.next = start;
                self.held.clear();
                if let Decoder::Ext(d) = &mut self.dec {
                    d.reset();
                }
            }
            while self.next <= target && self.next < self.packets.len() {
                let d = &self.packets[self.by_dpos[self.next]].data;
                if let Ok(Some(f)) = self.dec.frame(d) {
                    self.held.insert(self.next, f);
                    while self.held.len() > HELD {
                        let first = *self.held.keys().next().unwrap();
                        self.held.remove(&first);
                    }
                }
                self.next += 1;
            }
        }
        if let Some(f) = self.held.get(&target) {
            self.img = Some(fit(self.size, f.to_image()));
            self.img_at = Some(want);
        }
        self.img.as_ref()
    }
}

/// VP9 può cambiare misura a metà flusso: chi guarda riceve sempre quella iniziale.
fn fit(size: Option<(u32, u32)>, i: Image) -> Image {
    match size {
        Some((w, h)) if (i.w, i.h) != (w, h) => image::ops::resize(&i, w, h, image::ops::Filter::Bilinear),
        _ => i,
    }
}

#[cfg(test)]
mod tests;
