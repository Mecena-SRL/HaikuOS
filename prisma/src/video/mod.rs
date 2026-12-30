//! Video: codec e fotogrammi YUV 4:2:0.
//!
//! - VP8 e VP9: il motore video di sistema (`hvideo`), identico bit per bit a libvpx.
//! - [`h264`], [`h265`], [`av1`]: decoder dietro il registro di sistema ([`crate::codec`]).
//! - [`mjpeg`]: Motion-JPEG, ogni fotogramma è un JPEG (anche senza tabelle DHT).
//! - [`animation`]: GIF, APNG e WebP animati come sequenza di fotogrammi.
//! - HKV ([`hkv`]): il nostro formato di esportazione, codifica e decodifica.
//! - [`yuv`]: conversioni YUV ↔ RGB (BT.601/709, gamma limitata o piena).
//! - [`Decoder`]: il decoder giusto per una traccia di `container::demux`.
//! - [`Movie`]: un file video (qualunque contenitore) come fotogrammi per tempo.
//!
//! Dai decoder esce uno [`Shot`]: diventa pixel solo quando si guarda, e nella misura in cui si vede.

pub mod av1;
pub mod dnx;
mod dnx_tab;
pub mod prores;
pub mod h264;
pub mod h265;
pub mod hkv;
pub mod yuv;

pub use hkv::{HkvDecoder, HkvEncoder};
pub use yuv::{Colors, Matrix};

use crate::container::{self, Codec, Demuxed, Packet, Track};
use crate::mem::Free;
use crate::{image, Error, Image, Result};
use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};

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

    /// I piani com'escono dal decoder, se ne ha.
    pub fn yuv(&self) -> Option<hvideo::color::Yuv<'_>> {
        match self {
            Shot::Film(f) => Some(f.yuv()),
            Shot::Yuv(f) => Some(f.view()),
            Shot::Rgb(_) => None,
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

    /// Dipinge il fotogramma portato a `w`×`h` in `out`, righe da `w` pixel: niente memoria in più.
    pub fn paint(&self, w: u32, h: u32, out: &mut [u32]) {
        let (size, r) = ((w as usize, h as usize), [0, 0, w as usize, h as usize]);
        match self {
            Shot::Film(f) => f.yuv().paint(size, r, out, w as usize, hvideo::team()),
            Shot::Yuv(f) => f.view().paint(size, r, out, w as usize, hvideo::team()),
            Shot::Rgb(_) => {
                let i = self.image(w, h);
                let n = i.px.len().min(out.len());
                out[..n].copy_from_slice(&i.px[..n]);
            }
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
    image::jpeg::decode(b, image::Room::WHOLE)
}

/// GIF, APNG o WebP animati come video: fotogrammi interi della tela con durata.
pub fn animation(b: &[u8]) -> Result<Vec<image::Frame>> {
    match image::sniff(b) {
        Some(image::Format::Gif | image::Format::Png | image::Format::WebP) => image::decode_frames(b),
        _ => Err(Error::Format),
    }
}

/// Pixel che un pacchetto solo può far decodificare: di solito è un fotogramma, qui ce ne stanno quattro dei più grandi. Un file
/// fatto apposta ne mette migliaia.
pub(crate) const WORK: usize = 4 * image::MAX_PX as usize;

/// Conta un fotogramma da `px` pixel; quelli piccoli costano comunque qualcosa.
pub(crate) fn toll(left: &mut usize, px: usize) -> Result<()> {
    *left = left.checked_sub(px + (1 << 16)).ok_or(Error::Unsupported)?;
    Ok(())
}

/// Decoder di una traccia video: VP8 e VP9, HKV, MJPEG/PNG (un'immagine per pacchetto) e grezzo I420.
pub enum Decoder {
    Film(alloc::boxed::Box<hvideo::Decoder>, Free),
    Hkv(alloc::boxed::Box<HkvDecoder>),
    Still(Free),
    I420(u32, u32, Free),
    /// Decoder del registro di sistema ([`crate::codec`]): H.264, H.265, AV1 e quelli che verranno.
    Ext(alloc::boxed::Box<dyn crate::codec::VideoDecoder>),
}

impl Decoder {
    pub fn new(t: &Track) -> Result<Decoder> {
        let film = |c| Decoder::Film(hvideo::Decoder::new(c, image::MAX_PX as usize).into(), t.free);
        Ok(match t.codec {
            Codec::Vp8 => film(hvideo::Codec::Vp8),
            Codec::Vp9 => film(hvideo::Codec::Vp9),
            Codec::Hkv => Decoder::Hkv(HkvDecoder::new().into()),
            Codec::Mjpeg | Codec::Png => Decoder::Still(t.free),
            // 12 bit per pixel: 4:2:0 a 8 bit (p10/p12 hanno campioni da 2 byte)
            Codec::Raw if &t.tag == b"I420" && t.bits <= 12 => {
                image::check_dims(t.w, t.h)?;
                Decoder::I420(t.w, t.h, t.free)
            }
            _ => Decoder::Ext(crate::codec::video_decoder(t)?),
        })
    }

    /// Fotogramma del pacchetto; `None` se non va mostrato (altref di VP8 e VP9).
    pub fn decode(&mut self, p: &[u8]) -> Result<Option<Shot>> {
        Ok(match self {
            Decoder::Film(d, free) => {
                d.room(free.share(1));
                d.decode(p, hvideo::team())?.map(Shot::Film)
            }
            Decoder::Hkv(d) => Some(Shot::Yuv(d.decode(p)?.clone())),
            Decoder::Ext(d) => d.decode(p)?.map(Shot::Yuv),
            Decoder::Still(free) => Some(Shot::Rgb(image::decode_within(p, image::Room { bytes: free.share(1) as u64, ..image::Room::WHOLE })?)),
            &mut Decoder::I420(w, h, free) => {
                let (n, c) = (w as usize * h as usize, w.div_ceil(2) as usize * h.div_ceil(2) as usize);
                let p = p.get(..n + 2 * c).ok_or(Error::Eof)?;
                free.need(p.len())?;
                Some(Shot::Yuv(Frame { w, h, y: p[..n].to_vec(), u: p[n..n + c].to_vec(), v: p[n + c..].to_vec(), colors: Colors::default(), key: true }))
            }
        })
    }

    /// Un pacchetto che nessuno guarda: vero se basta così (sta da sé, o il decoder ha aggiornato i riferimenti senza
    /// produrre l'immagine), falso se va decodificato come gli altri.
    pub fn skip(&mut self, p: &[u8]) -> bool {
        match self {
            Decoder::Still(_) | Decoder::I420(..) => {}
            Decoder::Ext(d) => d.skip(p),
            _ => return false,
        }
        true
    }

    /// Dopo un salto: si riparte da un fotogramma chiave.
    pub fn reset(&mut self) {
        if let Decoder::Ext(d) = self {
            d.reset();
        }
    }
}

/// Un file video come sequenza di immagini nel tempo: la prima traccia video che sappiamo
/// decodificare. Si va avanti dal punto giusto (dal fotogramma chiave precedente se si salta
/// indietro o lontano), così la riproduzione costa un pacchetto per fotogramma. Con i B-frame i
/// pacchetti si decodificano nell'ordine del file e si mostrano in ordine di tempo: i fotogrammi
/// già decodificati ma non ancora mostrati restano in una piccola memoria.
pub struct Movie {
    pub w: u32,
    pub h: u32,
    /// Durata in millisecondi.
    pub ms: u64,
    pub track: Track,
    /// Il fotogramma che si vede adesso.
    pub shot: Option<Arc<Shot>>,
    /// Pacchetti in ordine di visualizzazione (per tempo).
    packets: Vec<Packet>,
    /// Posizione di decodifica di ogni pacchetto, e il contrario; vuoti se i due ordini coincidono.
    dpos: Vec<usize>,
    by_dpos: Vec<usize>,
    /// Indici dei fotogrammi chiave in ordine di visualizzazione (il primo conta come chiave).
    keys: Vec<usize>,
    dec: Decoder,
    /// Prossima posizione di decodifica.
    next: usize,
    /// Fotogrammi decodificati, per indice di visualizzazione (solo con riordino).
    held: BTreeMap<usize, Arc<Shot>>,
    /// Indice del fotogramma in `shot` (solo con riordino).
    at: Option<usize>,
    /// Ultimo indice chiesto e raggiunto, anche se il suo fotogramma è rovinato (solo con riordino).
    met: Option<usize>,
    /// Misura del primo fotogramma, per i flussi che la cambiano a metà.
    size: Option<(u32, u32)>,
    /// `shot` a grandezza naturale, se qualcuno l'ha chiesto.
    img: Option<Image>,
}

/// Fotogrammi decodificati tenuti in memoria quando i B-frame cambiano l'ordine, e quanti almeno se ne resta poca.
const HELD: [usize; 2] = [10, 4];

impl Movie {
    pub fn open(b: &[u8]) -> Result<Movie> {
        Movie::take(&mut container::demux(b)?)
    }

    /// Si prende i pacchetti del video; gli altri restano a chi suona.
    pub fn take(d: &mut Demuxed) -> Result<Movie> {
        let (track, dec) = d.tracks.iter().filter(|t| t.video).find_map(|t| Decoder::new(t).ok().map(|d| (t.clone(), d))).ok_or(Error::Unsupported)?;
        let mut packets = container::take(&mut d.packets, &track)?;
        // per ordinarli e per gli indici qui sotto
        track.free.need(4 * packets.len() * size_of::<Packet>())?;
        // ordine di decodifica: quello del file, ma per dts se il contenitore li ha mescolati
        if packets.windows(2).any(|w| w[1].dts < w[0].dts) {
            packets.sort_by_key(|p| p.dts);
        }
        // dal flusso, non dal contenitore: in un file rovinato quella può essere qualunque cosa
        let first = &packets.first().ok_or(Error::Eof)?.data;
        let size = match track.codec {
            Codec::Vp9 => vp9_size(first),
            Codec::Av1 => av1::key_size(first),
            _ => None,
        };
        let (mut dpos, mut by_dpos) = (Vec::new(), Vec::new());
        if packets.windows(2).any(|w| w[1].pts < w[0].pts) {
            dpos = (0..packets.len()).collect();
            dpos.sort_by_key(|&i| packets[i].pts);
            by_dpos.resize(packets.len(), 0);
            dpos.iter().enumerate().for_each(|(i, &p)| by_dpos[p] = i);
            packets.sort_by_key(|p| p.pts);
        }
        let ms = track.duration_ms.max(Movie::at(&track, packets.last().ok_or(Error::Eof)?.pts));
        let keys = (0..packets.len()).filter(|&i| i == 0 || packets[i].key).collect();
        Ok(Movie { w: track.w, h: track.h, ms, track, shot: None, packets, dpos, by_dpos, keys, dec, next: 0, held: BTreeMap::new(), at: None, met: None, size, img: None })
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

    /// Porta `shot` all'istante `ms`, o meno avanti se servono più di `most` pacchetti: il resto alla prossima chiamata.
    /// Vero se è cambiato.
    pub fn seek(&mut self, ms: u64, most: usize) -> bool {
        let want = self.index_at(ms);
        let key = self.key_before(ms);
        if !self.dpos.is_empty() {
            return self.reorder(want, key, most);
        }
        if want + 1 < self.next || key >= self.next {
            if key != self.next {
                self.dec.reset();
            }
            self.next = key;
        }
        let end = (want + 1).min(self.next.saturating_add(most));
        let mut new = false;
        while self.next < end {
            let p = &self.packets[self.next].data;
            self.next += 1;
            if self.next < end && self.dec.skip(p) {
                continue;
            }
            if let Ok(Some(s)) = self.dec.decode(p) {
                self.shot = Some(Arc::new(s));
                new = true;
            }
        }
        if new {
            self.img = None;
        }
        new
    }

    /// `seek` quando l'ordine di decodifica non è quello del tempo.
    fn reorder(&mut self, want: usize, key: usize, most: usize) -> bool {
        if self.met == Some(want) {
            return false;
        }
        let (target, start) = (self.dpos[want], self.dpos[key]);
        if !self.held.contains_key(&want) {
            if target < self.next || start > self.next {
                self.next = start;
                self.held.clear();
                self.dec.reset();
            }
            let end = (target + 1).min(self.next.saturating_add(most));
            while self.next < end {
                let i = self.by_dpos[self.next];
                self.next += 1;
                if let Ok(Some(s)) = self.dec.decode(&self.packets[i].data) {
                    let (w, h) = s.size();
                    self.held.insert(i, Arc::new(s));
                    // via il più vecchio nel tempo, mai quello che si cerca
                    while self.held.len() > HELD[!self.track.free.room(16 * w as usize * h as usize) as usize] {
                        let old = *self.held.keys().find(|&&k| k != want).unwrap_or(&i);
                        self.held.remove(&old);
                    }
                }
            }
        }
        self.met = (self.next > target).then_some(want);
        // il fotogramma giusto; a metà strada, o se è rovinato, l'ultimo prima di lui
        let Some((&i, s)) = self.held.range(key..=want).next_back() else { return false };
        if self.at == Some(i) {
            return false;
        }
        (self.shot, self.img, self.at) = (Some(s.clone()), None, Some(i));
        true
    }

    /// Libera la memoria del decoder e tiene file e `shot`: il prossimo `seek` riparte dal fotogramma chiave.
    pub fn rest(&mut self) {
        if let Ok(d) = Decoder::new(&self.track) {
            (self.dec, self.next, self.met, self.at, self.img) = (d, 0, None, None, None);
            self.held.clear();
        }
    }

    /// L'ultimo `seek` è arrivato fino all'istante `ms`, senza lasciare pacchetti per dopo.
    pub fn ready(&self, ms: u64) -> bool {
        let want = self.index_at(ms);
        if self.dpos.is_empty() { self.next > want } else { self.met == Some(want) }
    }

    /// Non ci sono altri fotogrammi da decodificare o da mostrare.
    pub fn done(&self) -> bool {
        if self.dpos.is_empty() {
            self.next >= self.packets.len()
        } else {
            self.met == Some(self.packets.len() - 1)
        }
    }

    /// L'immagine all'istante `ms`, a grandezza naturale (quella d'inizio, se il flusso la cambia); `None` se nessun
    /// fotogramma si decodifica, o non c'è posto per l'immagine.
    pub fn frame(&mut self, ms: u64) -> Option<&Image> {
        self.seek(ms, usize::MAX);
        let s = self.shot.as_ref()?;
        let (w, h) = self.size.unwrap_or(s.size());
        if self.img.is_none() {
            self.track.free.need(4 * w as usize * h as usize).ok()?;
        }
        Some(self.img.get_or_insert_with(|| s.image(w, h)))
    }

    /// L'immagine all'istante `ms` portata a `w`×`h`: costa meno di `frame` e poi ridurla.
    pub fn sized(&mut self, ms: u64, w: u32, h: u32) -> Option<Image> {
        self.seek(ms, usize::MAX);
        self.track.free.need(4 * w as usize * h as usize).ok()?;
        Some(self.shot.as_ref()?.image(w, h))
    }
}

/// Misura scritta in un fotogramma chiave VP9 di profilo 0.
fn vp9_size(p: &[u8]) -> Option<(u32, u32)> {
    let v = p.get(..10)?.iter().fold(0u128, |v, &b| v << 8 | b as u128);
    let bits = |at: usize, n: usize| (v >> (80 - at - n)) as u32 & ((1 << n) - 1);
    // marca 2, profilo 0, non ripetuto, chiave; poi la sincronia, tre bit di colore e la gamma
    let ok = bits(0, 6) == 0b10_0000 && bits(8, 24) == 0x49_83_42 && bits(32, 3) != 7;
    let (w, h) = (bits(36, 16) + 1, bits(52, 16) + 1);
    (ok && image::check_dims(w, h).is_ok()).then_some((w, h))
}

#[cfg(test)]
mod tests;
