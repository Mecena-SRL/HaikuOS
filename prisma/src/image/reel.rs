//! Immagini animate (GIF, APNG, WebP): un fotogramma per volta su una tela sola, così la memoria non cresce
//! con la durata.
use super::{check_dims, gif, png, shrink, sniff, webp, Format, Room};
use crate::{Error, Image, Result};
use alloc::{vec, vec::Vec};

pub struct Reel {
    /// La tela col fotogramma che si vede adesso (senza pixel prima del primo).
    pub img: Image,
    /// Quante volte si guarda (0 = per sempre).
    pub turns: u32,
    /// Ha un fotogramma solo.
    pub still: bool,
    film: Film,
    /// Il prossimo fotogramma e il primo: dove cominciano nel file, o quali sono (APNG).
    at: usize,
    start: usize,
    /// Riquadro da ripulire prima del prossimo fotogramma, coi pixel da rimettere (vuoto = trasparente).
    back: Option<([usize; 4], Vec<u32>)>,
}

pub(crate) enum Film {
    /// Coi colori comuni a tutti i fotogrammi.
    Gif(Vec<u32>),
    Png(png::Png),
    WebP,
}

/// Quello che un formato dice di una sua animazione.
pub(crate) struct Head {
    pub w: u32,
    pub h: u32,
    pub turns: u32,
    pub film: Film,
    pub start: usize,
    pub still: bool,
}

/// Un fotogramma da posare sulla tela.
pub(crate) struct Step {
    pub img: Image,
    pub x: u32,
    pub y: u32,
    /// Si sovrappone a quello che c'è, invece di prenderne il posto.
    pub blend: bool,
    pub ms: u32,
    pub then: Then,
}

/// Il riquadro di un fotogramma, quando arriva il prossimo: resta, si svuota o torna com'era.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Then {
    Stay,
    Clear,
    Back,
}

impl Reel {
    /// Errore se `b` non è un'animazione (una GIF lo è sempre).
    pub fn open(b: &[u8]) -> Result<Reel> {
        let i = match sniff(b) {
            Some(Format::Gif) => gif::open(b)?,
            Some(Format::Png) => png::open(b)?,
            Some(Format::WebP) => webp::open(b)?,
            _ => return Err(Error::Format),
        };
        check_dims(i.w, i.h)?;
        let img = Image { w: i.w, h: i.h, px: Vec::new() };
        Ok(Reel { img, turns: i.turns, still: i.still, film: i.film, at: i.start, start: i.start, back: None })
    }

    /// Il primo fotogramma di `b`, dimezzato per stare in `room`.
    pub(crate) fn first(b: &[u8], room: Room) -> Result<Image> {
        let mut r = Reel::open(b)?;
        let k = room.fit(r.img.w, r.img.h, |k, px| Reel::cost(r.img.w, r.img.h) + if k > 0 { 4 * px } else { 0 })?;
        r.next(b)?.ok_or(Error::Eof)?;
        Ok(shrink(r.img, k))
    }

    /// Byte che servono, nel momento peggiore, per un'animazione `w`×`h`.
    pub fn cost(w: u32, h: u32) -> u64 {
        16 * w as u64 * h as u64
    }

    /// Posa il prossimo fotogramma di `b` (sempre lo stesso file) e dice per quanti millisecondi si guarda;
    /// niente se erano finiti. Dopo un errore resta quello di prima.
    pub fn next(&mut self, b: &[u8]) -> Result<Option<u32>> {
        let (w, h) = (self.img.w as usize, self.img.h as usize);
        let s = match &self.film {
            Film::Gif(pal) => gif::step(b, &mut self.at, pal, w * h),
            Film::Png(p) => p.step(b, &mut self.at),
            Film::WebP => webp::step(b, &mut self.at, (self.img.w, self.img.h)),
        }?;
        let Some(s) = s else { return Ok(None) };
        if let Some(([x, y, bw, bh], old)) = self.back.take() {
            for r in 0..bh {
                let to = &mut self.img.px[(y + r) * w + x..][..bw];
                match old.get(r * bw..(r + 1) * bw) {
                    Some(o) => to.copy_from_slice(o),
                    None => to.fill(0),
                }
            }
        }
        let (x, y, sw) = ((s.x as usize).min(w), (s.y as usize).min(h), s.img.w as usize);
        let (fw, fh) = (sw.min(w - x), (s.img.h as usize).min(h - y));
        let rect = [x, y, fw, fh];
        let fresh = self.img.px.is_empty();
        if s.then != Then::Stay {
            let keep = if s.then == Then::Back && !fresh { fh } else { 0 };
            self.back = Some((rect, (0..keep).flat_map(|r| &self.img.px[(y + r) * w + x..][..fw]).copied().collect()));
        }
        if fresh && (s.img.w, s.img.h, x, y) == (self.img.w, self.img.h, 0, 0) {
            self.img = s.img;
            return Ok(Some(s.ms));
        }
        if fresh {
            self.img.px = vec![0; w * h];
        }
        for r in 0..fh {
            let (from, to) = (&s.img.px[r * sw..][..fw], &mut self.img.px[(y + r) * w + x..][..fw]);
            if s.blend {
                to.iter_mut().zip(from).for_each(|(d, &s)| *d = png::over(s, *d));
            } else {
                to.copy_from_slice(from);
            }
        }
        Ok(Some(s.ms))
    }

    /// Daccapo: la tela si svuota all'arrivo del primo fotogramma.
    pub fn rewind(&mut self) {
        self.at = self.start;
        if !self.img.px.is_empty() {
            self.back = Some(([0, 0, self.img.w as usize, self.img.h as usize], Vec::new()));
        }
    }
}
