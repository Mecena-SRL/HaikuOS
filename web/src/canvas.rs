//! Il foglio di `<canvas>`: pixel premoltiplicati su cui gli script disegnano subito, con gli attrezzi dei disegni SVG.
//! La pagina mostra il foglio stesso, senza copie.

use crate::css::values::Color;
use crate::math::{ceil, floor};
use crate::mem::{Free, Meter};
use crate::raster::{blend, blur_px, lerp, over, scale, ID, M};
use crate::svg::draw::{moved, pour, Sheet};
use crate::svg::path::{Path, P};
use crate::svg::Paint;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

pub const BLACK: u32 = 0xff00_0000;

/// Un foglio: lo tengono la pagina che lo mostra e gli script che ci disegnano.
pub struct Canvas {
    size: Cell<(i32, i32)>,
    px: RefCell<Rc<Vec<u32>>>,
    /// Quello che c'è sotto non si vede mai (`alpha: false`).
    pub solid: Cell<bool>,
    /// Ci sono finiti i pixel di un altro sito: gli script non li possono leggere.
    pub taint: Cell<bool>,
    /// Cambia a ogni disegno.
    pub frame: Cell<u32>,
}

impl PartialEq for Canvas {
    fn eq(&self, o: &Canvas) -> bool {
        core::ptr::eq(self, o)
    }
}

impl core::fmt::Debug for Canvas {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "Canvas{:?}", self.size.get())
    }
}

impl Canvas {
    /// Vuoto; se la memoria non basta resta senza pixel, e chi ci disegna non vede niente.
    pub fn new(w: u32, h: u32, free: Free) -> Canvas {
        let c = Canvas { size: Cell::default(), px: RefCell::default(), solid: Cell::new(false), taint: Cell::new(false), frame: Cell::new(0) };
        c.reset(w, h, free);
        c
    }

    /// Da capo, con questa misura.
    pub fn reset(&self, w: u32, h: u32, free: Free) {
        let n = (w as u64 * h as u64).min(1 << 40) as usize;
        self.px.take();
        self.size.set((w.min(1 << 24) as i32, h.min(1 << 24) as i32));
        self.taint.set(false);
        if n <= 1 << 28 && free.room(n * 4) {
            *self.px.borrow_mut() = Rc::new(alloc::vec![if self.solid.get() { BLACK } else { 0 }; n]);
        }
        self.frame.set(self.frame.get().wrapping_add(1));
    }

    pub fn size(&self) -> (i32, i32) {
        self.size.get()
    }

    /// I pixel, senza copiarli; nessuno se il foglio non c'è stato in memoria.
    pub fn px(&self) -> Rc<Vec<u32>> {
        self.px.borrow().clone()
    }

    /// Quello che c'è passa a un altro foglio, che ne prende la misura; questo resta vuoto.
    pub fn hand(&self, to: &Canvas, free: Free) {
        let (w, h) = self.size();
        to.size.set((w, h));
        to.taint.set(self.taint.get());
        to.px.replace(self.px.take());
        to.frame.set(to.frame.get().wrapping_add(1));
        self.reset(w as u32, h as u32, free);
    }

    /// Ci disegna `f`.
    pub fn draw(&self, k: &Meter, f: impl FnOnce(&mut Sheet)) {
        let (w, h) = self.size();
        let mut px = self.px.take();
        // chi ha preso i pixel com'erano li tiene: si disegna su una copia
        if !px.is_empty() && (Rc::strong_count(&px) == 1 || k.limit.room(px.len() * 4)) {
            let own = Rc::make_mut(&mut px);
            let mut s = Sheet { px: core::mem::take(own), w, h, k, cut: [0, 0, w, h], veil: None, alpha: 255 };
            f(&mut s);
            *own = s.px;
            self.frame.set(self.frame.get().wrapping_add(1));
        }
        *self.px.borrow_mut() = px;
    }
}

/// `globalCompositeOperation`: prima quelle di Porter e Duff, poi le fusioni di `raster::blend`.
pub const OPS: &[&str] = &[
    "source-over", "source-in", "source-out", "source-atop", "destination-over", "destination-in", "destination-out", "destination-atop", "lighter", "copy", "xor",
    "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity",
];

/// `s` posato su `d` con l'operazione `op`.
fn mix(op: u8, d: u32, s: u32) -> u32 {
    let (sa, da) = (s >> 24, d >> 24);
    let (a, b) = match op {
        0 => return over(d, s),
        1 => (da, 0),
        2 => (255 - da, 0),
        3 => (da, 255 - sa),
        4 => (255 - da, 255),
        5 => (0, sa),
        6 => (0, 255 - sa),
        7 => (255 - da, sa),
        8 => return blend(16, d, s),
        9 => return s,
        10 => (255 - da, 255 - sa),
        _ => return blend(op - 10, d, s),
    };
    scale(s, a) + scale(d, b)
}

/// Come si posa quello che si disegna: operazione e ombra; e se sotto al foglio c'è il nero (`Canvas::solid`).
#[derive(Default)]
pub struct Way {
    pub op: u8,
    /// Colore premoltiplicato, sfocatura e spostamento.
    pub shade: u32,
    pub blur: f32,
    pub off: P,
    pub solid: bool,
}

impl Way {
    /// Posa quello che `f` disegna dentro `area`: a `f` si dà un foglio e dove ha l'angolo.
    pub fn lay(&self, s: &mut Sheet, area: [f32; 4], f: &mut dyn FnMut(&mut Sheet, i32, i32)) {
        let casts = self.shade >> 24 > 0 && (self.blur > 0.0 || self.off != (0.0, 0.0));
        if self.op == 0 && !casts {
            return f(s, 0, 0);
        }
        let (dx, dy, pad) = if casts { (floor(self.off.0.clamp(-1e6, 1e6) + 0.5), floor(self.off.1.clamp(-1e6, 1e6) + 0.5), ceil(self.blur.min(2048.0) * 1.5)) } else { (0.0, 0.0, 0.0) };
        // serve la parte che si vede, e quella che fa ombra dove si vede
        let c = s.cut.map(|v| v as f32);
        let b = [
            floor(area[0].max(c[0] - pad - dx.max(0.0))), floor(area[1].max(c[1] - pad - dy.max(0.0))),
            ceil(area[2].min(c[2] + pad - dx.min(0.0))), ceil(area[3].min(c[3] + pad - dy.min(0.0))),
        ].map(|v| v.clamp(-4e6, 4e6) as i32);
        let Some(mut t) = Sheet::new((b[2] - b[0]).max(0), (b[3] - b[1]).max(0), s.k) else { return };
        f(&mut t, b[0], b[1]);
        let p = pad as i32;
        let u = if casts { Sheet::new(t.w + 2 * p, t.h + 2 * p, s.k).filter(|u| s.k.spend(u.px.len() * 8)) } else { None };
        if let Some(mut u) = u {
            let w = u.w.max(1) as usize;
            for (row, o) in t.px.chunks(t.w.max(1) as usize).zip(u.px.chunks_mut(w).skip(p as usize)) {
                o[p as usize..].iter_mut().zip(row).for_each(|(o, c)| *o = scale(self.shade, c >> 24));
            }
            blur_px(&mut u.px, w, u.h as usize, (self.blur / 2.0, self.blur / 2.0));
            self.put(s, &u, b[0] - p + dx as i32, b[1] - p + dy as i32);
        }
        self.put(s, &t, b[0], b[1]);
    }

    /// Posa il foglio `t` con l'angolo in `(x0, y0)`.
    fn put(&self, s: &mut Sheet, t: &Sheet, x0: i32, y0: i32) {
        let c = s.cut;
        // alcune operazioni cambiano anche dove non si disegna
        let r = if matches!(self.op, 1 | 2 | 5 | 7 | 9) { c } else { [c[0].max(x0), c[1].max(y0), c[2].min(x0 + t.w), c[3].min(y0 + t.h)] };
        if r[0] >= r[2] || r[1] >= r[3] || !s.k.spend((r[2] - r[0]) as usize * (r[3] - r[1]) as usize * 2) {
            return;
        }
        let (veil, alpha) = (s.veil.clone(), s.alpha);
        for y in r[1]..r[3] {
            let from = (y - y0) as usize * t.w as usize;
            let row = if (0..t.h).contains(&(y - y0)) { &t.px[from..from + t.w as usize] } else { &[] };
            for (x, d) in (r[0]..).zip(&mut s.row(y)[r[0] as usize..r[2] as usize]) {
                let p = usize::try_from(x - x0).ok().and_then(|i| row.get(i)).map_or(0, |p| scale(*p, alpha));
                let v = mix(self.op, *d, p);
                let v = if self.solid { over(BLACK, v) } else { v };
                *d = match veil.as_ref().map_or(255, |k| k[((y - c[1]) * (c[2] - c[0]) + x - c[0]) as usize] as u32) {
                    255 => v,
                    k => lerp(*d, v, k + (k >> 7)),
                };
            }
        }
    }
}

/// Cancella quello che sta dentro `area` vista da `m`.
pub fn clear(s: &mut Sheet, m: &M, area: &Path, solid: bool) {
    // coi lati dritti contano i pixel interi, come negli altri browser
    let straight = area.as_rect(m).filter(|_| s.veil.is_none()).map(|r| r.map(|v| floor(v.clamp(-1e6, 1e6) + 0.5) as i32));
    if let Some(r) = straight {
        let c = s.cut;
        let (a, b) = (r[0].max(c[0]), r[2].min(c[2]));
        if a < b {
            (r[1].max(c[1])..r[3].min(c[3])).for_each(|y| s.row(y)[a as usize..b as usize].fill(if solid { BLACK } else { 0 }));
        }
    } else if let Some(b) = area.bounds(m) {
        s.alpha = 255;
        let way = Way { op: 6, solid, ..Way::default() };
        way.lay(s, b, &mut |s, x, y| pour(s, &moved(m, x, y), area, false, &Paint::Flat(Color::BLACK), &ID));
    }
}
