//! Dove vanno i disegni: in un elenco, da dipingere dopo, o subito nei pixel.
use crate::geom::{alpha, luma, Color, Rect};
use crate::lista::Lista;
use crate::raster::{path_mask, Mask, Seg};
use crate::tela::{Angoli, Cosa, Disegno, Griglia, Scorte, Tela};
use alloc::{sync::Arc, vec, vec::Vec};
use core::sync::atomic::AtomicU32;

pub enum Dove<'a> {
    Elenco(&'a mut Lista),
    /// Pixel larghi e alti così; gli angoli messi via, con rettangolo e raggio; le forme già calcolate.
    Pixel(Tela<'a>, (i32, i32), Vec<(Rect, i32, Vec<AtomicU32>)>, Angoli),
}

impl<'a> Dove<'a> {
    /// Subito in `buf`, `w`×`h` pixel a righe di `passo`.
    pub fn pixel(buf: &'a mut [u32], w: i32, h: i32, passo: usize) -> Dove<'a> {
        Dove::Pixel(Tela { buf, passo, x: 0, y: 0, alfa: false }, (w, h), Vec::new(), Angoli::default())
    }

    /// Un disegno, la parte che cade in `clip` (dentro i pixel che ci sono), con opacità `op`.
    pub fn metti(&mut self, clip: Rect, op: u32, mut cosa: Cosa) {
        match self {
            Dove::Elenco(l) => l.metti(clip, op, cosa),
            Dove::Pixel(t, misura, _, forme) => {
                let (area, mut s) = (cosa.area().intersect(&clip), Scorte::default());
                if area.is_empty() {
                    return;
                }
                if let Cosa::Vetro { f, passate, .. } = cosa {
                    s.vetri = vec![Some(Arc::new(Griglia::di(area, f, passate, t.buf, t.passo, *misura)))];
                }
                let q = forme.per(&mut cosa);
                t.disegna(&Disegno { area, op, cosa, q }, area, &s);
            }
        }
    }

    /// Una riga di lettere `v` col bordo alto in `y`; corsivo: ogni riga di pixel si sposta di `obliquo` / 1000 della sua
    /// distanza da `base`.
    #[allow(clippy::too_many_arguments)]
    pub fn scritta(&mut self, clip: Rect, op: u32, v: impl Iterator<Item = (Arc<Mask>, i32)>, y: i32, base: i32, obliquo: i32, c: Color) {
        match self {
            Dove::Elenco(l) => {
                v.for_each(|(m, x)| l.lettera(m, x));
                l.scritta(clip, op, y, base, obliquo, c);
            }
            Dove::Pixel(t, ..) => {
                let s = Scorte { lettere: v.collect(), ..Scorte::default() };
                let n = s.lettere.len() as u32;
                t.disegna(&Disegno { area: clip, op, cosa: Cosa::Scritta { da: 0, n, y, base, obliquo, c }, q: None }, clip, &s);
            }
        }
    }

    /// Un tracciato, trasformato in `x·sx + tx`, `y·sy + ty`.
    pub fn tracciato(&mut self, clip: Rect, op: u32, segs: &[Seg], t: [f32; 4], c: Color) {
        if let Dove::Elenco(l) = self {
            return l.tracciato(clip, op, segs, t, c);
        }
        if let Some(m) = path_mask(segs, t[0], t[1], t[2], t[3]).filter(|_| alpha(c) > 0) {
            self.metti(clip, op, Cosa::Maschera { m: Arc::new(m), x: 0, y: 0, c });
        }
    }

    /// Mette via i pixel sotto gli angoli di raggio `rad` di `r`: li rimette [`Dove::rendi`], che chiude l'ultimo aperto.
    pub fn prendi(&mut self, clip: Rect, r: Rect, rad: i32) {
        match self {
            Dove::Elenco(l) => l.prendi(clip, r, rad),
            Dove::Pixel(t, _, v, _) => {
                let mut s = Scorte::default();
                s.angoli.resize_with((4 * rad * rad) as usize, AtomicU32::default);
                let area = r.intersect(&clip);
                t.disegna(&Disegno { area, op: 255, cosa: Cosa::Prendi { r, rad, da: 0 }, q: None }, area, &s);
                v.push((r, rad, s.angoli));
            }
        }
    }

    pub fn rendi(&mut self, clip: Rect) {
        match self {
            Dove::Elenco(l) => l.rendi(clip),
            Dove::Pixel(t, _, v, forme) => {
                if let Some((r, rad, angoli)) = v.pop() {
                    let area = r.intersect(&clip);
                    let cosa = Cosa::Rendi { r, rad, da: 0 };
                    t.disegna(&Disegno { area, op: 255, q: forme.di(&cosa), cosa }, area, &Scorte { angoli, ..Scorte::default() });
                }
            }
        }
    }

    /// La luce media (0..=255) di ciò che finora c'è in `r`, guardando un pixel ogni 4 per lato.
    pub fn luce(&mut self, r: Rect) -> Option<u32> {
        match self {
            Dove::Elenco(l) => l.luce(r),
            Dove::Pixel(t, (w, h), ..) => {
                let r = r.intersect(&Rect::new(0, 0, *w, *h));
                let (mut s, mut n) = (0, 0);
                for y in (r.y..r.b()).step_by(4) {
                    for x in (r.x..r.r()).step_by(4) {
                        (s, n) = (s + luma(t.buf[y as usize * t.passo + x as usize]), n + 1);
                    }
                }
                (n > 0).then(|| s / n)
            }
        }
    }
}
