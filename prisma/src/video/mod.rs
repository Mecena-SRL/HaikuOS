//! Video: codec e fotogrammi YUV 4:2:0.
//!
//! - VP8 e VP9: il motore video di sistema (`hvideo`), identico bit per bit a libvpx.
//! - [`mjpeg`]: Motion-JPEG, ogni fotogramma è un JPEG (anche senza tabelle DHT).
//! - [`animation`]: GIF, APNG e WebP animati come sequenza di fotogrammi.
//! - HKV ([`hkv`]): il nostro formato di esportazione, codifica e decodifica.
//! - [`yuv`]: conversioni YUV ↔ RGB (BT.601/709, gamma limitata o piena).
//! - [`Decoder`]: il decoder giusto per una traccia di `container::demux`.
//! - [`Movie`]: un file video (qualunque contenitore) come fotogrammi per tempo.
//!
//! Dai decoder esce uno [`Shot`]: diventa pixel solo quando si guarda, e nella misura in cui si vede.

pub mod hkv;
pub mod yuv;

pub use hkv::{HkvDecoder, HkvEncoder};
pub use yuv::{Colors, Matrix};

use crate::container::{self, Codec, Demuxed, Packet, Track};
use crate::{image, Error, Image, Result};
use alloc::{sync::Arc, vec::Vec};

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
}

impl Frame {
    /// Fotogramma nero.
    pub fn new(w: u32, h: u32) -> Frame {
        let (n, c) = (w as usize * h as usize, w.div_ceil(2) as usize * h.div_ceil(2) as usize);
        Frame { w, h, y: alloc::vec![16; n], u: alloc::vec![128; c], v: alloc::vec![128; c], key: true, ..Default::default() }
    }

    /// Larghezza e altezza dei piani di crominanza.
    pub fn chroma(&self) -> (usize, usize) {
        (self.w.div_ceil(2) as usize, self.h.div_ceil(2) as usize)
    }

    pub fn to_image(&self) -> Image {
        paint(&self.view(), (self.w, self.h), [0, 0, self.w, self.h])
    }

    pub fn from_image(img: &Image, colors: Colors) -> Frame {
        yuv::from_image(img, colors)
    }

    fn view(&self) -> hvideo::color::Yuv<'_> {
        let (w, h) = (self.w as usize, self.h as usize);
        hvideo::color::Yuv { w, h, p: [&self.y, &self.u, &self.v], s: [w, w.div_ceil(2)], bt709: self.colors.matrix == Matrix::Bt709, full: self.colors.full }
    }
}

/// La parte `r` (x, y, w, h) di `y` portato a `size` pixel; nera se i piani sono più corti di quanto dicono.
fn paint(y: &hvideo::color::Yuv, size: (u32, u32), r: [u32; 4]) -> Image {
    let mut i = Image { w: r[2], h: r[3], px: alloc::vec![0xFF00_0000; r[2] as usize * r[3] as usize] };
    y.paint((size.0 as usize, size.1 as usize), r.map(|v| v as usize), &mut i.px, r[2] as usize, hvideo::team());
    i
}

/// Un fotogramma com'è uscito dal decoder.
#[derive(Debug, Clone, PartialEq)]
pub enum Shot {
    Film(Arc<hvideo::Frame>),
    Yuv(Frame),
    Rgb(Image),
}

impl Shot {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Shot::Film(f) => (f.w as u32, f.h as u32),
            Shot::Yuv(f) => (f.w, f.h),
            Shot::Rgb(i) => (i.w, i.h),
        }
    }

    /// Portato a `w`×`h` pixel: costa quanto quelli, non quanto il fotogramma.
    pub fn image(&self, w: u32, h: u32) -> Image {
        self.part((w, h), [0, 0, w, h])
    }

    /// Solo la parte `r` (x, y, w, h) del fotogramma portato a `size` pixel.
    pub fn part(&self, size: (u32, u32), r: [u32; 4]) -> Image {
        match self {
            Shot::Film(f) => paint(&f.yuv(), size, r),
            Shot::Yuv(f) => paint(&f.view(), size, r),
            Shot::Rgb(i) if (i.w, i.h) == size => image::ops::crop(i, r[0], r[1], r[2], r[3]),
            Shot::Rgb(i) => image::ops::crop(&image::ops::resize(i, size.0, size.1, image::ops::Filter::Bilinear), r[0], r[1], r[2], r[3]),
        }
    }

    /// Lo stesso a piani compatti, per ricodificarlo.
    pub fn frame(&self) -> Frame {
        match self {
            Shot::Film(f) => {
                let pl = |k: usize| (0..f.size(k).1).flat_map(|y| f.row(k, y)).copied().collect();
                let colors = Colors { matrix: if f.bt709 { Matrix::Bt709 } else { Matrix::Bt601 }, full: f.full };
                Frame { w: f.w as u32, h: f.h as u32, y: pl(0), u: pl(1), v: pl(2), colors, key: false }
            }
            Shot::Yuv(f) => f.clone(),
            Shot::Rgb(i) => Frame::from_image(i, Colors { matrix: Matrix::Bt601, full: true }),
        }
    }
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

/// Decoder di una traccia video: VP8 e VP9, HKV, MJPEG/PNG (un'immagine per pacchetto) e grezzo I420.
pub enum Decoder {
    Film(alloc::boxed::Box<hvideo::Decoder>),
    Hkv(alloc::boxed::Box<HkvDecoder>),
    Still,
    I420(u32, u32),
}

impl Decoder {
    pub fn new(t: &Track) -> Result<Decoder> {
        let film = |c| Decoder::Film(hvideo::Decoder::new(c, image::MAX_PX as usize).into());
        Ok(match t.codec {
            Codec::Vp8 => film(hvideo::Codec::Vp8),
            Codec::Vp9 => film(hvideo::Codec::Vp9),
            Codec::Hkv => Decoder::Hkv(HkvDecoder::new().into()),
            Codec::Mjpeg | Codec::Png => Decoder::Still,
            // 12 bit per pixel: 4:2:0 a 8 bit (p10/p12 hanno campioni da 2 byte)
            Codec::Raw if &t.tag == b"I420" && t.bits <= 12 => {
                image::check_dims(t.w, t.h)?;
                Decoder::I420(t.w, t.h)
            }
            _ => return Err(Error::Unsupported),
        })
    }

    /// Fotogramma del pacchetto; `None` se non va mostrato (altref di VP8 e VP9).
    pub fn decode(&mut self, p: &[u8]) -> Result<Option<Shot>> {
        Ok(match self {
            Decoder::Film(d) => d.decode(p, hvideo::team())?.map(Shot::Film),
            Decoder::Hkv(d) => Some(Shot::Yuv(d.decode(p)?.clone())),
            Decoder::Still => Some(Shot::Rgb(image::decode(p)?)),
            &mut Decoder::I420(w, h) => {
                let (n, c) = (w as usize * h as usize, w.div_ceil(2) as usize * h.div_ceil(2) as usize);
                let p = p.get(..n + 2 * c).ok_or(Error::Eof)?;
                Some(Shot::Yuv(Frame { w, h, y: p[..n].to_vec(), u: p[n..n + c].to_vec(), v: p[n + c..].to_vec(), colors: Colors::default(), key: true }))
            }
        })
    }

    /// Ogni pacchetto sta da sé: quelli che non si guardano si possono saltare.
    fn alone(&self) -> bool {
        matches!(self, Decoder::Still | Decoder::I420(..))
    }
}

/// Un file video come sequenza di immagini nel tempo: la prima traccia video che sappiamo
/// decodificare. Si va avanti dal punto giusto (dal fotogramma chiave precedente se si salta
/// indietro o lontano), così la riproduzione costa un pacchetto per fotogramma.
pub struct Movie {
    pub w: u32,
    pub h: u32,
    /// Durata in millisecondi.
    pub ms: u64,
    pub track: Track,
    /// Il fotogramma che si vede adesso.
    pub shot: Option<Arc<Shot>>,
    packets: Vec<Packet>,
    /// Indici dei fotogrammi chiave (il primo pacchetto conta come chiave).
    keys: Vec<usize>,
    dec: Decoder,
    /// Prossimo pacchetto da decodificare.
    next: usize,
    /// `shot` a grandezza naturale, se qualcuno l'ha chiesto.
    img: Option<Image>,
}

impl Movie {
    pub fn open(b: &[u8]) -> Result<Movie> {
        Movie::take(&mut container::demux(b)?)
    }

    /// Si prende i pacchetti del video; gli altri restano a chi suona.
    pub fn take(d: &mut Demuxed) -> Result<Movie> {
        let (track, dec) = d.tracks.iter().filter(|t| t.video).find_map(|t| Decoder::new(t).ok().map(|d| (t.clone(), d))).ok_or(Error::Unsupported)?;
        let (mut packets, rest): (Vec<Packet>, _) = core::mem::take(&mut d.packets).into_iter().partition(|p| p.track == track.id);
        d.packets = rest;
        packets.sort_by_key(|p| p.pts);
        let last = packets.last().ok_or(Error::Eof)?.pts;
        let ms = track.duration_ms.max(Movie::at(&track, last));
        let keys = (0..packets.len()).filter(|&i| i == 0 || packets[i].key).collect();
        Ok(Movie { w: track.w, h: track.h, ms, track, shot: None, packets, keys, dec, next: 0, img: None })
    }

    fn at(t: &Track, pts: i64) -> u64 {
        (pts.max(0) as u64).saturating_mul(1000) / t.timescale.max(1) as u64
    }

    /// Porta `shot` all'istante `ms`, o meno avanti se servono più di `most` pacchetti: il resto alla prossima chiamata.
    /// Vero se è cambiato.
    pub fn seek(&mut self, ms: u64, most: usize) -> bool {
        let t = &self.track;
        let want = self.packets.partition_point(|p| Movie::at(t, p.pts) <= ms).saturating_sub(1);
        let key = self.keys[self.keys.partition_point(|&k| k <= want).saturating_sub(1)];
        if want + 1 < self.next || key >= self.next {
            self.next = key;
        }
        let end = (want + 1).min(self.next.saturating_add(most));
        let mut new = false;
        while self.next < end {
            let p = &self.packets[self.next];
            self.next += 1;
            if self.next < end && self.dec.alone() {
                continue;
            }
            if let Ok(Some(s)) = self.dec.decode(&p.data) {
                (self.shot, self.img, new) = (Some(Arc::new(s)), None, true);
            }
        }
        new
    }

    /// Non ci sono altri fotogrammi da decodificare.
    pub fn done(&self) -> bool {
        self.next >= self.packets.len()
    }

    /// L'immagine all'istante `ms`, a grandezza naturale; `None` se nessun fotogramma si decodifica.
    pub fn frame(&mut self, ms: u64) -> Option<&Image> {
        self.seek(ms, usize::MAX);
        let s = self.shot.as_ref()?;
        let (w, h) = s.size();
        Some(self.img.get_or_insert_with(|| s.image(w, h)))
    }

    /// L'immagine all'istante `ms` portata a `w`×`h`: costa meno di `frame` e poi ridurla.
    pub fn sized(&mut self, ms: u64, w: u32, h: u32) -> Option<Image> {
        self.seek(ms, usize::MAX);
        Some(self.shot.as_ref()?.image(w, h))
    }
}

#[cfg(test)]
mod tests;
