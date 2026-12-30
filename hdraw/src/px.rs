//! Pixel condivisi e immagini.
use crate::geom::Rect;
use crate::riga::somma;
use crate::tela::{Angoli, Come, Cosa, Disegno, Scorte, Tela};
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

impl Px {
    /// La memoria, per scriverci altro; vuota se i pixel li tiene ancora qualcuno.
    pub fn riusa(self) -> Vec<u32> {
        Arc::try_unwrap(self.v).unwrap_or_default()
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
        if w > self.w || h > self.h {
            return self.resample(w, h);
        }
        if self.h > h * 256 {
            // Oltre 256 righe le somme non stanno in sedici bit.
            return self.downscale(w, h * 128).downscale(w, h);
        }
        const DUE: u64 = 0xFFFF_0000_FFFF;
        let (stretta, mut o) = (self.w / w, Vec::with_capacity((w * h) as usize));
        let mut somme = vec![0; (self.w as usize).next_multiple_of(4)];
        for y in 0..h {
            let righe = y * self.h / h..(y + 1) * self.h / h;
            // Metà e inverso di quanti pixel si sommano, nelle colonne strette e in quelle larghe uno in più.
            let quanti = [stretta, stretta + 1].map(|c| (righe.len() as u64 * c as u64 / 2, (1 << 32) / (righe.len() as u64 * c as u64) + 1));
            somme.fill(0);
            righe.for_each(|r| somma(&mut somme, &self.px[(r * self.w) as usize..][..self.w as usize]));
            for x in 0..w {
                let (a, b) = (x * self.w / w, (x + 1) * self.w / w);
                let (br, ga) = somme[a as usize..b as usize].iter().fold((0, 0), |(br, ga), s| (br + (s & DUE), ga + (s >> 16 & DUE)));
                let (m, k) = quanti[(b - a - stretta) as usize];
                let media = |v: u64| ((v + m) * k >> 32) as u32;
                o.push(media(ga >> 32) << 24 | media(br >> 32) << 16 | media(ga & 0xFFFF_FFFF) << 8 | media(br & 0xFFFF_FFFF));
            }
        }
        Bitmap { w, h, px: o.into() }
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
        let (mut o, r) = (Bitmap::new(w, h, 0), Rect::new(0, 0, w, h));
        if self.px.is_empty() || o.px.is_empty() {
            return o;
        }
        // Copia i pixel come sono, anche con la loro alfa.
        let cosa = Cosa::Immagine { b: self.clone(), r, rad: 0, come: Come::Stira, opaca: true };
        let q = Angoli::default().di(&cosa);
        Tela { buf: &mut o.px, passo: w as usize, x: 0, y: 0, alfa: false }.disegna(&Disegno { area: r, op: 255, cosa, q }, r, &Scorte::default());
        o
    }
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
        let v = a.px.into_vec();
        assert_eq!(v.as_ptr(), p);
    }

    /// Ridurre fa la media dei pixel, ingrandire va da un pixel all'altro: contro i conti fatti in virgola mobile.
    #[test]
    fn le_misure_nuove_sono_medie() {
        let mut h = 5u64;
        let mut caso = |n: i32| {
            h = crate::geom::trita(h, &[7]);
            ((h >> 32) as i32 & i32::MAX) % n
        };
        for giro in 0..300 {
            let alta = if giro % 50 == 0 { 1500 } else { 60 };
            let mut b = Bitmap::new(caso(60) + 1, caso(alta) + 1, 0);
            b.px.iter_mut().for_each(|p| *p = caso(i32::MAX) as u32 ^ (caso(4) as u32) << 30);
            let (w, h) = (caso(80) + 1, caso(80) + 1);
            let o = b.downscale(w, h);
            assert_eq!((o.w, o.h, o.px.len()), (w, h, (w * h) as usize));
            for (i, p) in o.px.iter().enumerate() {
                let (x, y) = (i as i32 % w, i as i32 / w);
                let vero = |k: u32| -> f64 {
                    let ch = |x: i32, y: i32| (b.px[(y.clamp(0, b.h - 1) * b.w + x.clamp(0, b.w - 1)) as usize] >> k & 255) as f64;
                    if w > b.w || h > b.h {
                        let f = |i: i32, n: i32, d: i32| ((i as f64 + 0.5) * n as f64 / d as f64 - 0.5).clamp(0.0, (n - 1) as f64);
                        let (fx, fy) = (f(x, b.w, w), f(y, b.h, h));
                        let (x, y) = (fx.floor(), fy.floor());
                        let riga = |y: i32| ch(x as i32, y) * (1.0 - fx + x) + ch(x as i32 + 1, y) * (fx - x);
                        return riga(y as i32) * (1.0 - fy + y) + riga(y as i32 + 1) * (fy - y);
                    }
                    let (xs, ys) = (x * b.w / w..(x + 1) * b.w / w, y * b.h / h..(y + 1) * b.h / h);
                    let n = (xs.len() * ys.len()) as f64;
                    ys.flat_map(|y| xs.clone().map(move |x| (x, y))).map(|(x, y)| ch(x, y)).sum::<f64>() / n
                };
                for k in [0, 8, 16, 24] {
                    let d = (vero(k) - (p >> k & 255) as f64).abs();
                    assert!(d <= if b.h > h * 256 { 3.0 } else if w > b.w || h > b.h { 2.6 } else { 0.51 }, "giro {giro}, {}x{} -> {w}x{h}, pixel {x},{y}: {d}", b.w, b.h);
                }
            }
        }
        assert_eq!(Bitmap::default().downscale(3, 2).px.len(), 6);
    }
}
