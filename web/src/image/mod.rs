//! Immagini delle pagine. Le foto restano compresse come sono arrivate: i pixel li ricava `prisma` quando si disegna, alla
//! misura che serve. Le animazioni che si vedono vanno avanti un fotogramma per volta, su una tela sola.

use crate::canvas::Canvas;
use crate::layout::TextMeasure;
use crate::mem::{Free, Limit};
use crate::raster::{resize, scale};
use crate::svg::{self, Sprite, Svg};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use prisma::image::{self, ops, Format, Reel, Room};
use prisma::video::Shot;

/// Una foto o un'animazione (JPEG, PNG, GIF, WebP, BMP, ICO).
pub struct Photo {
    /// Misura naturale, già girata come dice chi l'ha scattata.
    pub width: u32,
    pub height: u32,
    file: Vec<u8>,
    /// Orientamento dell'EXIF, da 1 a 8.
    turn: u8,
    live: Option<RefCell<Live>>,
    /// Cambia a ogni fotogramma: le copie dei pixel valgono finché è lo stesso.
    pub frame: Cell<u32>,
    /// Si vede nell'ultimo disegno della pagina: le altre animazioni stanno ferme.
    pub seen: Cell<bool>,
}

struct Live {
    reel: Reel,
    /// Millisecondi che mancano al prossimo fotogramma.
    left: i64,
    /// Giri finiti.
    turns: u32,
    over: bool,
}

impl PartialEq for Photo {
    fn eq(&self, o: &Photo) -> bool {
        core::ptr::eq(self, o) || self.file == o.file
    }
}

impl core::fmt::Debug for Photo {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "Photo({}×{})", self.width, self.height)
    }
}

impl Photo {
    /// Legge solo la testa di `file`; lo restituisce se non è una foto, o se è troppo grande.
    pub fn read(file: Vec<u8>) -> Result<Photo, Vec<u8>> {
        let kind = image::sniff(&file);
        // un JPEG si legge già ridotto: può essere più grande
        let most = match kind {
            Some(Format::Jpeg) => 1 << 27,
            Some(Format::Png | Format::Gif | Format::WebP | Format::Bmp | Format::Ico) => 1 << 25,
            _ => return Err(file),
        };
        let Some((w, h)) = image::size(&file).filter(|s| s.0 as u64 * s.1 as u64 <= most) else { return Err(file) };
        let turn = if kind == Some(Format::Jpeg) { image::jpeg::orientation(&file) } else { 1 };
        let live = Reel::open(&file).ok().filter(|r| !r.still).map(|reel| RefCell::new(Live { reel, left: 0, turns: 0, over: false }));
        let (width, height) = if turn > 4 { (h, w) } else { (w, h) };
        Ok(Photo { width, height, file, turn, live, frame: Cell::new(0), seen: Cell::new(false) })
    }

    /// Va ancora avanti?
    pub fn moves(&self) -> bool {
        self.live.as_ref().is_some_and(|l| !l.borrow().over)
    }

    /// I pixel, premoltiplicati, alla misura `w`×`h`: nessuno se il file è rovinato, `None` se la memoria non basta.
    pub fn at(&self, w: u32, h: u32, free: Free) -> Option<Vec<u32>> {
        // nel file è ancora da girare
        let (w, h) = if self.turn > 4 { (h, w) } else { (w, h) };
        let mut img = match self.live.as_ref().map(RefCell::borrow).filter(|l| !l.reel.img.px.is_empty()) {
            Some(l) if free.room(8 * l.reel.img.px.len()) => l.reel.img.clone(),
            Some(_) => return None,
            None => {
                let (fw, fh) = image::size(&self.file)?;
                let k = (fw / w.max(1)).min(fh / h.max(1)).max(1).ilog2().min(Room::HALVES);
                match image::decode_within(&self.file, Room { half: (k, Room::HALVES), px: 1 << 25, bytes: free.share(2) as u64 }) {
                    Ok(img) => img,
                    Err(prisma::Error::Unsupported) => return None,
                    Err(_) => return Some(Vec::new()),
                }
            }
        };
        img.px.iter_mut().for_each(|p| *p = scale(*p | 0xff00_0000, *p >> 24));
        if (img.w, img.h) != (w, h) {
            if !free.room(4 * w as usize * (img.h + h) as usize) {
                return None;
            }
            img = prisma::Image { px: resize(&img.px, img.w as usize, w as usize, h as usize), w, h };
        }
        if matches!(self.turn, 2 | 5 | 7) {
            ops::flip_h(&mut img);
        }
        Some(match self.turn {
            3 => {
                ops::rotate180(&mut img);
                img
            }
            4 => {
                ops::flip_v(&mut img);
                img
            }
            5 | 8 => ops::rotate270(&img),
            6 | 7 => ops::rotate90(&img),
            _ => img,
        }.px)
    }

    /// Passano `dt` millisecondi: vero se c'è un fotogramma nuovo.
    fn advance(&self, dt: u32, free: Free) -> bool {
        let Some(l) = self.live.as_ref().filter(|_| self.seen.get()) else { return false };
        let l = &mut *l.borrow_mut();
        let r = &mut l.reel;
        if l.over || r.img.px.is_empty() && !free.room(2 * Reel::cost(r.img.w, r.img.h) as usize) {
            return false;
        }
        l.left -= dt as i64;
        let mut new = false;
        // chi è rimasto indietro salta qualche fotogramma, non tutti
        for _ in 0..4 {
            if l.left > 0 {
                break;
            }
            match r.next(&self.file) {
                Ok(Some(ms)) => {
                    // le attese quasi nulle valgono un decimo di secondo, come negli altri browser
                    l.left += if ms <= 10 { 100 } else { ms as i64 };
                    new = true;
                }
                Ok(None) if !r.img.px.is_empty() && (r.turns == 0 || l.turns + 1 < r.turns) => {
                    l.turns += 1;
                    r.rewind();
                }
                _ => {
                    l.over = true;
                    break;
                }
            }
        }
        l.left = l.left.max(0);
        self.frame.set(self.frame.get() + new as u32);
        new
    }
}

/// Immagine di una pagina: una foto, un disegno che vale a ogni misura, il fotogramma di un video, o il foglio degli script.
#[derive(Debug, Clone, PartialEq)]
pub enum Pic {
    Photo(Rc<Photo>),
    Vector(Rc<Svg>),
    Film(Arc<Shot>),
    Canvas(Rc<Canvas>),
}

impl Pic {
    /// `measure`: i caratteri di sistema, per i testi dei disegni.
    pub fn load(file: Vec<u8>, measure: &dyn TextMeasure, limit: Limit) -> Option<Pic> {
        Pic::within(file, measure, limit, &Cell::new(svg::WORK))
    }

    /// Come `load`, coi passi `left` di un altro disegno che la contiene.
    pub(crate) fn within(file: Vec<u8>, measure: &dyn TextMeasure, limit: Limit, left: &Cell<usize>) -> Option<Pic> {
        Some(match Photo::read(file) {
            Ok(p) => Pic::Photo(Rc::new(p)),
            Err(file) => Pic::Vector(Rc::new(Svg::within(&file, measure, limit, left)?)),
        })
    }

    /// Larghezza, altezza e proporzioni, per quel che l'immagine dichiara.
    pub fn size(&self) -> (Option<f32>, Option<f32>, Option<f32>) {
        let px = |w: u32, h: u32| (Some(w as f32), Some(h as f32), (w > 0 && h > 0).then(|| w as f32 / h as f32));
        match self {
            Pic::Photo(p) => px(p.width, p.height),
            Pic::Film(f) => px(f.size().0, f.size().1),
            Pic::Canvas(c) => px(c.size().0 as u32, c.size().1 as u32),
            Pic::Vector(v) => (v.size.0, v.size.1, Some(match v.size {
                (Some(w), Some(h)) if w > 0.0 && h > 0.0 => w / h,
                _ => v.view.b[2] / v.view.b[3],
            })),
        }
    }

    /// Misura intera, con `w`×`h` da riempire per i disegni che non ne hanno una.
    pub fn natural(&self, w: f32, h: f32) -> (f32, f32) {
        match self.size() {
            (Some(w), Some(h), _) => (w, h),
            (Some(w), _, Some(r)) => (w, w / r),
            (_, Some(h), Some(r)) => (h * r, h),
            (_, _, Some(r)) => if w / h > r { (h * r, h) } else { (w, w / r) },
            _ => (w, h),
        }
    }
}

impl From<Arc<Shot>> for Pic {
    fn from(f: Arc<Shot>) -> Pic {
        Pic::Film(f)
    }
}

/// Immagini di un documento, per URL risolto.
#[derive(Debug, Clone, Default)]
pub struct ImageCache {
    pics: BTreeMap<String, Pic>,
    /// File di cui la pagina disegna dei pezzi (`<use href="icone.svg#nome">`).
    pub sprites: Vec<(String, Rc<Sprite>)>,
    /// Caratteri web (`@font-face`) della pagina.
    pub fonts: crate::font::FontSet,
    /// La memoria che resta, per chi disegna.
    pub free: Free,
}

impl ImageCache {
    pub fn find(&self, url: &str) -> Option<&Pic> {
        self.pics.get(url)
    }

    pub fn insert(&mut self, url: String, pic: impl Into<Pic>) {
        self.pics.entry(url).or_insert_with(|| pic.into());
    }

    pub fn remove(&mut self, url: &str) {
        self.pics.remove(url);
    }

    /// Mette `pic` al posto di quella con la stessa chiave (fotogrammi dei video).
    pub fn replace(&mut self, url: &str, pic: impl Into<Pic>) {
        match self.pics.get_mut(url) {
            Some(p) => *p = pic.into(),
            None => self.insert(url.into(), pic),
        }
    }

    fn photos(&self) -> impl Iterator<Item = &Photo> {
        self.pics.values().filter_map(|p| if let Pic::Photo(p) = p { Some(&**p) } else { None })
    }

    /// La pagina si ridisegna tutta: chi si vede lo dice di nuovo.
    pub fn unsee(&self) {
        self.photos().for_each(|p| p.seen.set(false));
    }

    /// Passano `dt` millisecondi per le animazioni che si vedono: vero se c'è un fotogramma nuovo.
    pub fn advance(&self, dt: u32) -> bool {
        self.photos().fold(false, |new, p| p.advance(dt, self.free) || new)
    }
}
