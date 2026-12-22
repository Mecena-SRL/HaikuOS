//! Pixel condivisi e immagini.
use crate::geom::mix;
use alloc::{sync::Arc, vec, vec::Vec};
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Pixel ARGB che più di uno può tenere senza copiarli: così un elenco tiene le immagini delle app. Chi li cambia mentre
/// altri li tengono ne fa prima una copia sua.
pub struct Px {
    v: Arc<Vec<u32>>,
    ver: AtomicU64,
}

impl Px {
    /// Un numero diverso per ogni contenuto: chi lo conosce sa già tutto dei pixel, senza rileggerli.
    pub fn ver(&self) -> u64 {
        static ULTIMO: AtomicU64 = AtomicU64::new(1);
        match self.ver.load(Relaxed) {
            0 => {
                let v = ULTIMO.fetch_add(1, Relaxed);
                self.ver.store(v, Relaxed);
                v
            }
            v => v,
        }
    }

    /// I pixel, senza copiarli se non li tiene nessun altro.
    pub fn into_vec(self) -> Vec<u32> {
        Arc::try_unwrap(self.v).unwrap_or_else(|v| (*v).clone())
    }
}

impl From<Vec<u32>> for Px {
    fn from(v: Vec<u32>) -> Px {
        Px { v: Arc::new(v), ver: AtomicU64::new(0) }
    }
}

impl Clone for Px {
    fn clone(&self) -> Px {
        Px { v: self.v.clone(), ver: AtomicU64::new(self.ver()) }
    }
}

impl Default for Px {
    fn default() -> Px {
        Vec::new().into()
    }
}

impl Deref for Px {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        &self.v
    }
}

impl DerefMut for Px {
    fn deref_mut(&mut self) -> &mut [u32] {
        *self.ver.get_mut() = 0;
        Arc::make_mut(&mut self.v).as_mut_slice()
    }
}

impl PartialEq for Px {
    fn eq(&self, o: &Px) -> bool {
        self[..] == o[..]
    }
}

impl core::fmt::Debug for Px {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{} pixel", self.len())
    }
}

/// Immagine ARGB (alfa non premoltiplicato).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bitmap {
    pub w: i32,
    pub h: i32,
    pub px: Px,
}

impl Bitmap {
    pub fn new(w: i32, h: i32, fill: u32) -> Bitmap {
        Bitmap { w, h, px: vec![fill; (w.max(0) * h.max(0)) as usize].into() }
    }

    /// Riduzione di qualità (media d'area) a `w`×`h`: per le miniature.
    pub fn downscale(&self, w: i32, h: i32) -> Bitmap {
        let (w, h) = (w.max(1), h.max(1));
        if w >= self.w || h >= self.h {
            return self.resample(w, h);
        }
        let mut out = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            let sy0 = y * self.h / h;
            let sy1 = ((y + 1) * self.h / h).max(sy0 + 1);
            for x in 0..w {
                let sx0 = x * self.w / w;
                let sx1 = ((x + 1) * self.w / w).max(sx0 + 1);
                let (mut a, mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
                for sy in sy0..sy1 {
                    for p in &self.px[(sy * self.w + sx0) as usize..(sy * self.w + sx1) as usize] {
                        a += p >> 24;
                        r += (p >> 16) & 255;
                        g += (p >> 8) & 255;
                        b += p & 255;
                        n += 1;
                    }
                }
                out.push(((a / n) << 24) | ((r / n) << 16) | ((g / n) << 8) | (b / n));
            }
        }
        Bitmap { w, h, px: out.into() }
    }

    /// Riempie `w`×`h` senza deformare: ritaglio al centro con quelle proporzioni, poi ridotto o ingrandito.
    pub fn cover(&self, w: i32, h: i32) -> Bitmap {
        let (w, h) = (w.max(1), h.max(1));
        let (cw, ch) = if self.w as i64 * h as i64 > self.h as i64 * w as i64 { (self.h * w / h, self.h) } else { (self.w, self.w * h / w) };
        let (x0, y0) = ((self.w - cw) / 2, (self.h - ch) / 2);
        let (cw, ch) = (cw.max(1), ch.max(1));
        let mut c = Vec::with_capacity((cw * ch) as usize);
        for y in 0..ch {
            c.extend_from_slice(&self.px[((y + y0) * self.w + x0) as usize..][..cw as usize]);
        }
        Bitmap { w: cw, h: ch, px: c.into() }.downscale(w, h)
    }

    /// Ricampionamento bilineare.
    pub fn resample(&self, w: i32, h: i32) -> Bitmap {
        let at = |i: i32, a: i32, b: i32| ((i * 2 + 1) as i64 * a as i64 * 128 / b as i64) as i32 - 128;
        let px: Vec<u32> = (0..h).flat_map(|y| (0..w).map(move |x| self.sample(at(x, self.w, w), at(y, self.h, h)))).collect();
        Bitmap { w, h, px: px.into() }
    }

    /// Campione bilineare in coordinate 24.8.
    pub fn sample(&self, fx: i32, fy: i32) -> u32 {
        let ((x0, x1, tx), (y0, y1, ty)) = (vicini(fx, self.w), vicini(fy, self.h));
        let p = |x: usize, y: usize| self.px[y * self.w as usize + x];
        mix(mix(p(x0, y0), p(x1, y0), tx), mix(p(x0, y1), p(x1, y1), tx), ty)
    }
}

/// I due pixel intorno a `f` (24.8) in una fila di `n`, e quanto si va verso il secondo (0..=255). Prima del centro del
/// primo pixel c'è solo lui.
pub(crate) fn vicini(f: i32, n: i32) -> (usize, usize, u32) {
    let f = f.max(0);
    let a = (f >> 8).clamp(0, n - 1);
    (a as usize, (a + 1).min(n - 1) as usize, (f & 255) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chi_tiene_i_pixel_non_li_vede_cambiare() {
        let mut a = Bitmap::new(4, 4, 7);
        let (b, v) = (a.clone(), a.px.ver());
        assert_eq!((b.px.ver(), b.px.as_ptr()), (v, a.px.as_ptr()), "stessi pixel, stesso numero");
        a.px[3] = 9;
        assert_eq!((a.px[3], b.px[3]), (9, 7));
        assert_ne!(a.px.ver(), v);
        // Da solo non copia.
        let p = a.px.as_ptr();
        a.px[4] = 1;
        assert_eq!(a.px.as_ptr(), p);
        assert_eq!(a.px.into_vec().as_ptr(), p);
    }
}
