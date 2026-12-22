//! Il pittore: primitive con antialiasing su un buffer 32 bit. Tutte le coordinate sono in
//! punti logici; `s` (1/256) li porta in pixel del dispositivo. Le miniature di Mission Control
//! sono lo stesso disegno con `s` più piccolo: nessun codice duplicato per scalare.
use crate::celle::{CH, CW};
use crate::geom::*;
use crate::impronte::{trita, trita_px, Impronte};
use crate::raster::{estremi, path_mask, Mask, Seg};
use crate::text::{Face, Fonts, Weight};
use alloc::vec;
use alloc::vec::Vec;

/// Immagine ARGB (alfa non premoltiplicato).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bitmap {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Bitmap {
    pub fn new(w: i32, h: i32, fill: u32) -> Bitmap {
        Bitmap { w, h, px: vec![fill; (w.max(0) * h.max(0)) as usize] }
    }

    /// Riduzione di qualità (media d'area) a `w`×`h`: per le miniature.
    pub fn downscale(&self, w: i32, h: i32) -> Bitmap {
        let (w, h) = (w.max(1), h.max(1));
        if w >= self.w || h >= self.h {
            return self.resample(w, h);
        }
        let mut out = Bitmap::new(w, h, 0);
        for y in 0..h {
            let sy0 = y * self.h / h;
            let sy1 = ((y + 1) * self.h / h).max(sy0 + 1);
            for x in 0..w {
                let sx0 = x * self.w / w;
                let sx1 = ((x + 1) * self.w / w).max(sx0 + 1);
                let (mut a, mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
                for sy in sy0..sy1 {
                    for sx in sx0..sx1 {
                        let p = self.px[(sy * self.w + sx) as usize];
                        a += p >> 24;
                        r += (p >> 16) & 255;
                        g += (p >> 8) & 255;
                        b += p & 255;
                        n += 1;
                    }
                }
                out.px[(y * w + x) as usize] = ((a / n) << 24) | ((r / n) << 16) | ((g / n) << 8) | (b / n);
            }
        }
        out
    }

    /// Riempie `w`×`h` senza deformare: ritaglio al centro con quelle proporzioni, poi ridotto o ingrandito.
    pub fn cover(&self, w: i32, h: i32) -> Bitmap {
        let (w, h) = (w.max(1), h.max(1));
        let (cw, ch) = if self.w as i64 * h as i64 > self.h as i64 * w as i64 { (self.h * w / h, self.h) } else { (self.w, self.w * h / w) };
        let (x0, y0) = ((self.w - cw) / 2, (self.h - ch) / 2);
        let mut c = Bitmap::new(cw.max(1), ch.max(1), 0);
        for y in 0..c.h {
            let s = ((y + y0) * self.w + x0) as usize;
            c.px[(y * c.w) as usize..][..c.w as usize].copy_from_slice(&self.px[s..s + c.w as usize]);
        }
        c.downscale(w, h)
    }

    /// Ricampionamento bilineare.
    pub fn resample(&self, w: i32, h: i32) -> Bitmap {
        let mut out = Bitmap::new(w, h, 0);
        for y in 0..h {
            for x in 0..w {
                out.px[(y * w + x) as usize] = self.sample(((x * 2 + 1) * self.w * 128) / w - 128, ((y * 2 + 1) * self.h * 128) / h - 128);
            }
        }
        out
    }

    /// Campione bilineare in coordinate 24.8.
    pub fn sample(&self, fx: i32, fy: i32) -> u32 {
        let (fx, fy) = (fx.max(0), fy.max(0)); // Prima del centro del primo pixel c'è solo lui.
        let x0 = (fx >> 8).clamp(0, self.w - 1);
        let y0 = (fy >> 8).clamp(0, self.h - 1);
        let x1 = (x0 + 1).min(self.w - 1);
        let y1 = (y0 + 1).min(self.h - 1);
        let tx = (fx & 255) as u32;
        let ty = (fy & 255) as u32;
        let p = |x: i32, y: i32| self.px[(y * self.w + x) as usize];
        let top = mix(p(x0, y0), p(x1, y0), tx);
        let bot = mix(p(x0, y1), p(x1, y1), tx);
        mix(top, bot, ty)
    }
}

/// Il puntatore e, se è premuto, dove lo è stato.
pub type Mano = Option<((i32, i32), Option<(i32, i32)>)>;

pub struct Painter<'a> {
    pub buf: &'a mut [u32],
    pub stride: usize,
    /// Dimensioni del dispositivo in pixel.
    pub w: i32,
    pub h: i32,
    clip: Rect,
    /// Scala in 1/256: 256 = un punto per pixel, 512 = HiDPI.
    pub s: i32,
    pub ox: i32,
    pub oy: i32,
    /// Opacità globale 0..=255 (dissolvenze).
    pub opacity: u32,
    /// Il foglio che si disegna sta dietro: le righe scelte sono morbide (`ui::riga`).
    pub dietro: bool,
    /// Il puntatore in pixel, e dove è stato premuto: solo mentre si disegna ciò che gli sta sotto.
    pub mano: Mano,
    /// I controlli disegnati dentro il foglio `strato`: il sistema ridisegna quando il puntatore ci passa.
    pub caldi: Vec<(u32, Rect, bool)>,
    /// Il nome dei tasti a solo segno, per il cartellino.
    pub nomi: Vec<(u32, Rect, alloc::string::String)>,
    pub strato: u32,
    /// I bordi che si trascinano (`ui::bordo`): foglio, quale posto (0 barra laterale, 1 ispettore, 2 sotto,
    /// 3 la testa di quello sotto), dove, quanto è largo o alto.
    pub bordi: Vec<(u32, u8, Rect, i32)>,
    /// Le misure dei posti scelte dalla persona per l'app che disegna (0 = di partenza), e il bordo che tira ora.
    pub posti: [i32; 3],
    pub tira: Option<u8>,
    /// Destinazione con alfa (cache di icone): composizione completa.
    pub alpha_dst: bool,
    /// Inclinazione del testo (corsivo sintetico) in 1/1000: 0 = dritto, 200 = circa 11°.
    pub slant: i32,
    pub fonts: Option<&'a mut Fonts>,
    /// Se c'è non si scrivono pixel: si conta che cosa cambierebbe (`impronte.rs`).
    pub impronte: Option<Impronte>,
    /// Pixel che un foglio davanti coprirà di sicuro: le righe piene li saltano.
    pub coperto: Rect,
}

/// `c` con alfa `a` (1..=255) su una riga: i conti di `over`, due pixel per moltiplicazione.
fn stendi(riga: &mut [u32], c: Color, a: u32) {
    if a >= 255 {
        let (otto, resto) = riga.as_chunks_mut::<8>();
        otto.fill([c | 0xFF00_0000; 8]);
        return resto.fill(c | 0xFF00_0000);
    }
    const M: u64 = 0x00FF_00FF_00FF_00FF;
    let (u, due) = ((255 - a) as u64, |v: u32| v as u64 * 0x1_0000_0001);
    let (rb, g) = (due((c & 0xFF00FF) * a + 0x80_0080), due((c >> 8 & 0xFF) * a + 0x80));
    let sopra = |v: u64| 0xFF00_0000_FF00_0000 | ((v & M) * u + rb) >> 8 & M | ((v >> 8 & M) * u + g) & 0xFF00_0000_FF00;
    let (coppie, resto) = riga.as_chunks_mut::<2>();
    for p in coppie {
        let v = sopra(p[0] as u64 | (p[1] as u64) << 32);
        *p = [v as u32, (v >> 32) as u32];
    }
    resto.iter_mut().for_each(|p| *p = sopra(*p as u64) as u32);
}

impl<'a> Painter<'a> {
    pub fn new(buf: &'a mut [u32], w: i32, h: i32, stride: usize, s: i32, fonts: Option<&'a mut Fonts>) -> Painter<'a> {
        Painter { buf, stride, w, h, clip: Rect::new(0, 0, w, h), s, ox: 0, oy: 0, opacity: 255, dietro: false, mano: None, caldi: Vec::new(), nomi: Vec::new(), strato: 0, bordi: Vec::new(), posti: [0; 3], tira: None, alpha_dst: false, slant: 0, fonts, impronte: None, coperto: Rect::default() }
    }

    /// Mentre si contano le impronte: `r` (pixel) sarà coperto da un disegno deciso da `v` e basta.
    #[inline]
    fn nota(&mut self, r: Rect, v: &[i32]) -> bool {
        let Some(g) = self.impronte.as_mut() else { return false };
        g.nota(r.intersect(&self.clip), trita(self.opacity as u64, v));
        true
    }

    /// Chi sceglie guardando i pixel già disegnati in `r` lo dice prima. Falso = adesso non ci sono.
    pub fn guarda(&mut self, r: Rect) -> bool {
        self.impronte.as_mut().map(|g| g.guarda(r)).is_none()
    }

    /// Un controllo in `r`: 0 a riposo, 1 sotto il puntatore, 2 premuto. L'app non sa e non dice nulla.
    pub fn tocco(&mut self, r: Rect) -> u8 {
        let d = self.dev(r);
        if self.strato != 0 {
            self.caldi.push((self.strato, d, false));
        }
        match self.mano {
            Some((m, giu)) if d.contains(m.0, m.1) => giu.map_or(1, |g| if d.contains(g.0, g.1) { 2 } else { 0 }),
            _ => 0,
        }
    }

    /// In `r` c'è un tasto a solo segno: come si chiama, per il cartellino.
    pub fn nome(&mut self, r: Rect, s: &str) {
        if self.strato != 0 {
            self.nomi.push((self.strato, self.dev(r), s.into()));
        }
    }

    /// In `r` si scrive: il puntatore diventa la barra a I.
    pub fn scrivibile(&mut self, r: Rect) {
        if self.strato != 0 {
            self.caldi.push((self.strato, self.dev(r), true));
        }
    }

    // ---- trasformazione ----
    #[inline]
    pub fn d(&self, v: i32) -> i32 {
        (v * self.s) >> 8
    }
    #[inline]
    pub fn dx(&self, x: i32) -> i32 {
        self.ox + ((x * self.s) >> 8)
    }
    #[inline]
    pub fn dy(&self, y: i32) -> i32 {
        self.oy + ((y * self.s) >> 8)
    }
    pub fn dev(&self, r: Rect) -> Rect {
        let x0 = self.dx(r.x);
        let y0 = self.dy(r.y);
        Rect::new(x0, y0, self.dx(r.r()) - x0, self.dy(r.b()) - y0)
    }
    /// Da pixel del dispositivo a punti logici.
    pub fn logical(&self, px: i32) -> i32 {
        px * 256 / self.s.max(1)
    }

    /// Imposta il ritaglio (logico, intersecato con quello corrente). Ritorna il precedente.
    pub fn clip_to(&mut self, r: Rect) -> Rect {
        let old = self.clip;
        self.clip = self.clip.intersect(&self.dev(r));
        old
    }
    pub fn restore(&mut self, old: Rect) {
        self.clip = old;
    }
    pub fn clip_dev(&self) -> Rect {
        self.clip
    }
    pub fn set_clip_dev(&mut self, r: Rect) {
        self.clip = r.intersect(&Rect::new(0, 0, self.w, self.h));
    }

    #[inline]
    fn put(&mut self, i: usize, c: Color, cov: u32) {
        let cov = if self.opacity < 255 { cov * self.opacity / 255 } else { cov };
        if self.alpha_dst {
            let d = self.buf[i];
            let sa = (c >> 24) * cov / 255;
            if sa == 0 {
                return;
            }
            // L'alfa finale resta moltiplicata per 255: arrotondata prima, un bianco su bianco passa 255.
            let (sotto, oa) = ((d >> 24) * (255 - sa), sa * 255 + (d >> 24) * (255 - sa));
            let ch = |k: u32| ((c >> k & 255) * sa * 255 + (d >> k & 255) * sotto) / oa << k;
            self.buf[i] = (oa + 127) / 255 << 24 | ch(16) | ch(8) | ch(0);
        } else {
            self.buf[i] = over(self.buf[i], c, cov);
        }
    }

    /// Pixel in fila dall'indice `i`, ognuno col suo colore e la sua alfa (opacità già compresa).
    fn colori<'c>(&mut self, i: usize, v: impl Iterator<Item = &'c Color>) {
        if self.alpha_dst {
            v.enumerate().for_each(|(k, &c)| self.put(i + k, c, 255));
        } else {
            self.buf[i..].iter_mut().zip(v).for_each(|(p, &c)| *p = over(*p, c, 255));
        }
    }

    /// Riga piena (dispositivo, già ritagliata).
    fn span(&mut self, x0: i32, x1: i32, y: i32, c: Color) {
        let o = y as usize * self.stride;
        let a = (alpha(c) * self.opacity + 127) / 255;
        for (x0, x1) in self.coperto.fuori(x0, x1, y) {
            let riga = o + x0 as usize..o + x1 as usize;
            if self.alpha_dst {
                riga.for_each(|i| self.put(i, c, 255));
            } else if a > 0 {
                stendi(&mut self.buf[riga], c, a);
            }
        }
    }

    // ---- primitive ----
    pub fn fill(&mut self, r: Rect, c: Color) {
        self.pieno(self.dev(r), c);
    }

    /// Riempie tutto il ritaglio corrente.
    pub fn clear(&mut self, c: Color) {
        self.pieno(self.clip, c);
    }

    /// Rettangolo pieno, in pixel.
    fn pieno(&mut self, d: Rect, c: Color) {
        if self.nota(d, &[1, c as i32]) {
            return;
        }
        let d = d.intersect(&self.clip);
        for y in d.y..d.b() {
            self.span(d.x, d.r(), y, c);
        }
    }

    /// Copertura 0..=255 del pixel (x, y) per il rettangolo arrotondato `r` (dispositivo) di raggio `rad`.
    #[inline]
    pub(crate) fn rr_cov(x: i32, y: i32, r: &Rect, rad: i32) -> u32 {
        if x < r.x || y < r.y || x >= r.r() || y >= r.b() {
            return 0;
        }
        if rad <= 0 {
            return 255;
        }
        let cx = if x < r.x + rad {
            r.x + rad
        } else if x >= r.r() - rad {
            r.r() - rad
        } else {
            return 255;
        };
        let cy = if y < r.y + rad {
            r.y + rad
        } else if y >= r.b() - rad {
            r.b() - rad
        } else {
            return 255;
        };
        let dx = cx * 16 - (x * 16 + 8);
        let dy = cy * 16 - (y * 16 + 8);
        let (q, r) = ((dx * dx + dy * dy) as u32, rad as u32 * 16);
        // La radice serve solo sul filo del bordo.
        if q >= (r + 8) * (r + 8) {
            0
        } else if q < (r - 7) * (r - 7) {
            255
        } else {
            (r + 8 - q.isqrt()).min(16) * 255 / 16
        }
    }

    pub fn rrect(&mut self, r: Rect, rad: i32, c: Color) {
        self.rrect_grad(r, rad, c, c);
    }

    /// Rettangolo arrotondato con gradiente verticale da `c0` (alto) a `c1` (basso).
    pub fn rrect_grad(&mut self, r: Rect, rad: i32, c0: Color, c1: Color) {
        let d = self.dev(r);
        let rad = self.d(rad).min(d.w / 2).min(d.h / 2).max(0);
        if rad == 0 && c0 == c1 {
            return self.pieno(d, c0);
        }
        if self.nota(d, &[2, d.x, d.y, d.w, d.h, rad, c0 as i32, c1 as i32]) {
            return;
        }
        let cl = d.intersect(&self.clip);
        for y in cl.y..cl.b() {
            let c = if c0 == c1 { c0 } else { mix(c0, c1, ((y - d.y) * 255 / d.h.max(1)) as u32) };
            let corner = y < d.y + rad || y >= d.b() - rad;
            if !corner {
                self.span(cl.x, cl.r(), y, c);
                continue;
            }
            let o = y as usize * self.stride;
            let x_in0 = (d.x + rad).max(cl.x);
            let x_in1 = (d.r() - rad).min(cl.r());
            for x in cl.x..x_in0.min(cl.r()) {
                let cov = Self::rr_cov(x, y, &d, rad);
                if cov > 0 {
                    self.put(o + x as usize, c, cov);
                }
            }
            self.span(x_in0, x_in1, y, c);
            for x in x_in1.max(cl.x)..cl.r() {
                let cov = Self::rr_cov(x, y, &d, rad);
                if cov > 0 {
                    self.put(o + x as usize, c, cov);
                }
            }
        }
    }

    /// Bordo di spessore `w` (logico, minimo un pixel) di un rettangolo arrotondato.
    pub fn stroke(&mut self, r: Rect, rad: i32, w: i32, c: Color) {
        let d = self.dev(r);
        let rad = self.d(rad).min(d.w / 2).min(d.h / 2).max(0);
        let wd = self.d(w).max(1);
        if self.nota(d, &[3, d.x, d.y, d.w, d.h, rad, wd, c as i32]) {
            return;
        }
        let inner = d.inset(wd);
        let irad = (rad - wd).max(0);
        let cl = d.intersect(&self.clip);
        let band = rad.max(wd) + 1;
        for y in cl.y..cl.b() {
            let o = y as usize * self.stride;
            // Si guarda pixel per pixel solo negli angoli; tra l'uno e l'altro il filo è dritto.
            let lato = if y < d.y + band || y >= d.b() - band { band } else { wd };
            let (l, r) = (d.x + lato, (d.r() - lato).max(d.x + lato));
            for x in (cl.x..l.min(cl.r())).chain(r.max(cl.x)..cl.r()) {
                let a = Self::rr_cov(x, y, &d, rad);
                let b = Self::rr_cov(x, y, &inner, irad);
                if a > b {
                    self.put(o + x as usize, c, a - b);
                }
            }
            if y < inner.y || y >= inner.b() {
                self.span(l.max(cl.x), r.min(cl.r()), y, c);
            }
        }
    }

    pub fn circle(&mut self, cx: i32, cy: i32, rad: i32, c: Color) {
        self.rrect(Rect::new(cx - rad, cy - rad, rad * 2, rad * 2), rad, c);
    }

    pub fn ring(&mut self, cx: i32, cy: i32, rad: i32, w: i32, c: Color) {
        self.stroke(Rect::new(cx - rad, cy - rad, rad * 2, rad * 2), rad, w, c);
    }

    /// Ombra morbida di un rettangolo arrotondato: sfocatura `blur`, spostata di `dy` in basso.
    /// L'interno del rettangolo (coperto dalla finestra) è saltato.
    pub fn shadow(&mut self, r: Rect, rad: i32, blur: i32, dy: i32, c: Color) {
        let d = self.dev(r.offset(0, dy));
        let skip = self.dev(r).inset(self.d(rad) + 1);
        let rad = self.d(rad).min(d.w / 2).min(d.h / 2).max(0);
        let b = self.d(blur).max(1);
        let area = Rect::new(d.x - b, d.y - b, d.w + 2 * b, d.h + 2 * b);
        if self.nota(area, &[4, d.x, d.y, d.w, d.h, rad, b, skip.y, c as i32]) {
            return;
        }
        let cl = area.intersect(&self.clip);
        // Alfa a (`qx`, `qy`) sedicesimi di pixel dal centro dell'angolo: 255 dentro, 0 fuori, il centro
        // dell'ombra sul bordo.
        let alfa = |qx: i32, qy: i32| {
            let dist = ((qx * qx + qy * qy) as u32).isqrt() as i32 - rad * 16;
            let k = (b * 16 - (dist + b * 8).clamp(0, b * 16)) as u32 * 255 / (b * 16) as u32;
            alpha(c) * k * k / (255 * 255)
        };
        let (l, r, col, op) = (d.x + rad, d.r() - rad, c & 0xFF_FFFF, if self.alpha_dst { 255 } else { self.opacity });
        let mut lato = vec![0u32; (rad + b) as usize];
        // Le righe tra gli angoli sono tutte uguali; le altre sopra e sotto a coppie, e la destra è la
        // sinistra girata: si calcola un angolo solo.
        for j in -1..rad + b {
            let (qy, passo) = if j < 0 { (0, 1) } else { (j * 16 + 8, (d.h - 2 * rad + 2 * j + 1).max(1)) };
            let mut righe = (d.y + rad - 1 - j..d.b() - rad + j + 1).step_by(passo as usize).filter(|y| (cl.y..cl.b()).contains(y)).peekable();
            let pieno = alfa(0, qy);
            if pieno == 0 || righe.peek().is_none() {
                continue;
            }
            lato.iter_mut().enumerate().for_each(|(i, a)| *a = col | (alfa(i as i32 * 16 + 8, qy) * op + 127) / 255 << 24);
            for y in righe {
                let o = y as usize * self.stride;
                for (x0, x1) in skip.fuori(cl.x, cl.r(), y) {
                    let (a, b) = (x1.min(l), x0.max(r));
                    if x0 < a {
                        self.colori(o + x0 as usize, lato[(l - a) as usize..(l - x0) as usize].iter().rev());
                    }
                    if b < x1 {
                        self.colori(o + b as usize, lato[(b - r) as usize..(x1 - r) as usize].iter());
                    }
                    self.span(x0.max(l), x1.min(r), y, col | pieno << 24);
                }
            }
        }
    }

    /// Materiale sfocato: sfoca ciò che c'è sotto `r` e lo tinge con `tint` (alfa = forza).
    pub fn frost(&mut self, r: Rect, rad: i32, tint: Color) {
        self.sfoca(r, rad, tint, 2);
    }

    /// Come `frost`, con quante passate di sfocatura servono.
    pub fn sfoca(&mut self, r: Rect, rad: i32, tint: Color, passate: usize) {
        let d = self.dev(r);
        let rad = self.d(rad).min(d.w / 2).min(d.h / 2).max(0);
        let cl = d.intersect(&self.clip);
        if cl.is_empty() || self.alpha_dst {
            self.rrect(r, rad, tint);
            return;
        }
        let f = (8 * self.s / 256).clamp(3, 16);
        if !self.guarda(Rect::new(cl.x - f, cl.y - f, cl.w + 4 * f, cl.h + 4 * f)) {
            self.nota(d, &[5, d.x, d.y, d.w, d.h, rad, tint as i32, passate as i32]);
            return;
        }
        // Griglia ridotta con un margine di una cella.
        let gx0 = cl.x - f;
        let gy0 = cl.y - f;
        let gw = (cl.w + 2 * f) / f + 2;
        let gh = (cl.h + 2 * f) / f + 2;
        let mut g = vec![0u32; (gw * gh) as usize];
        for j in 0..gh {
            for i in 0..gw {
                let (mut r_, mut g_, mut b_, mut n) = (0u32, 0u32, 0u32, 0u32);
                let mut yy = gy0 + j * f;
                while yy < gy0 + (j + 1) * f {
                    let mut xx = gx0 + i * f;
                    // Fuori dallo schermo vale il bordo: se no il vetro che lo tocca si fa nero.
                    let riga = yy.clamp(0, self.h - 1) as usize * self.stride;
                    while xx < gx0 + (i + 1) * f {
                        let p = self.buf[riga + xx.clamp(0, self.w - 1) as usize];
                        r_ += (p >> 16) & 255;
                        g_ += (p >> 8) & 255;
                        b_ += p & 255;
                        n += 1;
                        xx += 2;
                    }
                    yy += 2;
                }
                g[(j * gw + i) as usize] = 0xFF00_0000 | ((r_ / n) << 16) | ((g_ / n) << 8) | (b_ / n);
            }
        }
        // Passate di sfocatura 3×3 sulla griglia.
        for _ in 0..passate {
            let src = g.clone();
            for j in 0..gh {
                for i in 0..gw {
                    let (mut r_, mut g_, mut b_) = (0u32, 0u32, 0u32);
                    for (dj, di) in [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 0), (0, 1), (1, -1), (1, 0), (1, 1)] {
                        let p = src[((j + dj).clamp(0, gh - 1) * gw + (i + di).clamp(0, gw - 1)) as usize];
                        r_ += (p >> 16) & 255;
                        g_ += (p >> 8) & 255;
                        b_ += p & 255;
                    }
                    g[(j * gw + i) as usize] = 0xFF00_0000 | ((r_ / 9) << 16) | ((g_ / 9) << 8) | (b_ / 9);
                }
            }
        }
        let bmp = Bitmap { w: gw, h: gh, px: g };
        let ta = alpha(tint);
        for y in cl.y..cl.b() {
            let o = y as usize * self.stride;
            let fy = ((y - gy0) * 256 - 128 * f) / f;
            for x in cl.x..cl.r() {
                let cov = Self::rr_cov(x, y, &d, rad);
                if cov == 0 {
                    continue;
                }
                let fx = ((x - gx0) * 256 - 128 * f) / f;
                let blurred = bmp.sample(fx, fy);
                let tinted = mix(blurred, tint | 0xFF00_0000, ta);
                self.put(o + x as usize, tinted, cov);
            }
        }
    }

    /// Maschera alfa in pixel del dispositivo, colore `c`.
    pub fn mask_dev(&mut self, m: &Mask, x: i32, y: i32, c: Color) {
        let r = Rect::new(x + m.ox, y + m.oy, m.w, m.h);
        if self.impronte.is_some() {
            let h = m.a.chunks(4).fold(6, |h, b| trita(h, &[b.iter().fold(0, |v, &x| v << 8 | x as i32)]));
            self.nota(r, &[6, h as i32, (h >> 32) as i32, r.x, r.y, c as i32]);
            return;
        }
        let r = r.intersect(&self.clip);
        for yy in r.y..r.b() {
            let my = (yy - y - m.oy) as usize;
            let o = yy as usize * self.stride;
            for xx in r.x..r.r() {
                let a = m.a[my * m.w as usize + (xx - x - m.ox) as usize] as u32;
                if a > 0 {
                    self.put(o + xx as usize, c, a);
                }
            }
        }
    }

    /// Tracciato in un riquadro unitario `unit`×`unit`, disegnato dentro `r` (logico).
    pub fn path(&mut self, r: Rect, unit: f32, segs: &[Seg], c: Color) {
        let d = self.dev(r);
        let sx = d.w as f32 / unit;
        let sy = d.h as f32 / unit;
        self.tracciato(segs, sx, sy, d.x as f32, d.y as f32, c);
    }

    fn tracciato(&mut self, segs: &[Seg], sx: f32, sy: f32, tx: f32, ty: f32, c: Color) {
        if self.impronte.is_some() {
            let b = |v: f32| v.to_bits() as i32;
            let h = segs.iter().fold(7, |h, s| match *s {
                Seg::M(x, y) => trita(h, &[1, b(x), b(y)]),
                Seg::L(x, y) => trita(h, &[2, b(x), b(y)]),
                Seg::Q(p, q, x, y) => trita(h, &[3, b(p), b(q), b(x), b(y)]),
                Seg::C(p, q, m, n, x, y) => trita(h, &[4, b(p), b(q), b(m), b(n), b(x), b(y)]),
                Seg::Z => trita(h, &[5]),
            });
            if let Some((x, y, w, a)) = estremi(segs, sx, sy, tx, ty) {
                self.nota(Rect::new(x, y, w, a), &[7, h as i32, (h >> 32) as i32, b(sx), b(sy), b(tx), b(ty), c as i32]);
            }
        } else if let Some(m) = path_mask(segs, sx, sy, tx, ty) {
            self.mask_dev(&m, 0, 0, c);
        }
    }

    /// Segmento con estremi arrotondati, spessore `w` (logico, frazioni con `w16` in 1/16).
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, w16: i32, c: Color) {
        let s = self.s as f32 / 256.0;
        let (ax, ay) = (self.ox as f32 + x0 as f32 * s, self.oy as f32 + y0 as f32 * s);
        let (bx, by) = (self.ox as f32 + x1 as f32 * s, self.oy as f32 + y1 as f32 * s);
        self.line_dev(ax, ay, bx, by, (w16 as f32 / 16.0 * s).max(1.0), c);
    }

    /// Segmento con estremi tondi, solo interi (`line` usa la virgola mobile):
    /// estremi e spessore in 1/16 di punto logico; copertura dalla distanza col pixel in 16.
    pub fn seg(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, w16: i32, c: Color) {
        let s = self.s;
        let (ax, ay) = (self.ox * 16 + x0 * s / 256, self.oy * 16 + y0 * s / 256);
        let (dx, dy) = ((x1 - x0) * s / 256, (y1 - y0) * s / 256);
        let r = (w16 * s / 256).max(16) / 2;
        let (ll, e) = ((dx as i64 * dx as i64 + dy as i64 * dy as i64).max(1), (r + 8) as i64);
        let b = Rect::new((ax.min(ax + dx) - r) >> 4, (ay.min(ay + dy) - r) >> 4, ((dx.abs() + 2 * r) >> 4) + 2, ((dy.abs() + 2 * r) >> 4) + 2);
        if self.nota(b, &[8, ax, ay, dx, dy, r, c as i32]) {
            return;
        }
        let b = b.intersect(&self.clip);
        for y in b.y..b.b() {
            let o = y as usize * self.stride;
            for x in b.x..b.r() {
                let (px, py) = ((x * 16 + 8 - ax) as i64, (y * 16 + 8 - ay) as i64);
                let t = (px * dx as i64 + py * dy as i64).clamp(0, ll);
                let (qx, qy) = (px - dx as i64 * t / ll, py - dy as i64 * t / ll);
                let q2 = qx * qx + qy * qy;
                if q2 < e * e {
                    self.put(o + x as usize, c, ((e - isqrt(q2 as u32) as i64).min(16) * 255 / 16) as u32);
                }
            }
        }
    }

    pub fn line_dev(&mut self, ax: f32, ay: f32, bx: f32, by: f32, w: f32, c: Color) {
        let (dx, dy) = (bx - ax, by - ay);
        let len = sqrtf(dx * dx + dy * dy).max(0.001);
        let (nx, ny) = (-dy / len * w / 2.0, dx / len * w / 2.0);
        let (ex, ey) = (dx / len * w / 2.0, dy / len * w / 2.0);
        let segs = [
            Seg::M(ax + nx - ex, ay + ny - ey),
            Seg::L(bx + nx + ex, by + ny + ey),
            Seg::L(bx - nx + ex, by - ny + ey),
            Seg::L(ax - nx - ex, ay - ny - ey),
            Seg::Z,
        ];
        self.tracciato(&segs, 1.0, 1.0, 0.0, 0.0, c);
    }

    fn nota_px(&mut self, come: i32, d: Rect, rad: i32, b: &Bitmap, c: Color) -> bool {
        if self.impronte.is_none() {
            return false;
        }
        if !d.intersect(&self.clip).is_empty() {
            let h = trita_px(core::iter::once(&b.px[..]));
            self.nota(d, &[come, d.x, d.y, d.w, d.h, rad, b.w, b.h, h as i32, (h >> 32) as i32, c as i32]);
        }
        true
    }

    /// Immagine scalata nel rettangolo `r` (bilineare), con raggio degli angoli `rad`.
    pub fn image(&mut self, b: &Bitmap, r: Rect, rad: i32) {
        if b.w <= 0 || b.h <= 0 {
            return;
        }
        let d = self.dev(r);
        let rad = self.d(rad).min(d.w / 2).min(d.h / 2).max(0);
        let cl = d.intersect(&self.clip);
        let one_to_one = d.w == b.w && d.h == b.h;
        if let (true, 0, Some(g)) = (one_to_one, rad, self.impronte.as_mut()) {
            return g.nota_px(self.clip, d, &b.px, self.opacity as u64);
        }
        if self.nota_px(9, d, rad, b, 0) || cl.is_empty() {
            return;
        }
        if one_to_one && rad == 0 && self.opacity == 255 {
            for y in cl.y..cl.b() {
                let a = ((y - d.y) * b.w + cl.x - d.x) as usize;
                self.colori(y as usize * self.stride + cl.x as usize, b.px[a..a + cl.w as usize].iter());
            }
            return;
        }
        for y in cl.y..cl.b() {
            let o = y as usize * self.stride;
            let fy = ((y - d.y) * 2 + 1) * b.h * 128 / d.h.max(1) - 128;
            for x in cl.x..cl.r() {
                let p = if one_to_one {
                    b.px[((y - d.y) * b.w + (x - d.x)) as usize]
                } else {
                    let fx = ((x - d.x) * 2 + 1) * b.w * 128 / d.w.max(1) - 128;
                    b.sample(fx, fy)
                };
                let cov = if rad > 0 { Self::rr_cov(x, y, &d, rad) } else { 255 };
                if cov > 0 {
                    self.put(o + x as usize, p, cov);
                }
            }
        }
    }

    /// La parte di `b`, grande come lo schermo, che cade in `r`: un vetro si apre senza spostarsi.
    pub fn finestra(&mut self, b: &Bitmap, r: Rect, rad: i32) {
        let d = self.dev(r);
        let rad = self.d(rad).min(d.w / 2).min(d.h / 2).max(0);
        if self.nota_px(10, d, rad, b, 0) {
            return;
        }
        let cl = d.intersect(&self.clip).intersect(&Rect::new(0, 0, b.w, b.h));
        for y in cl.y..cl.b() {
            let (o, da) = (y as usize * self.stride, (y * b.w) as usize);
            let (x0, x1) = (cl.x as usize, cl.r() as usize);
            if self.opacity == 255 && y >= d.y + rad && y < d.b() - rad {
                self.buf[o + x0..o + x1].copy_from_slice(&b.px[da + x0..da + x1]);
                continue;
            }
            for x in x0..x1 {
                let cov = Self::rr_cov(x as i32, y, &d, rad);
                if cov > 0 {
                    self.put(o + x, b.px[da + x], cov);
                }
            }
        }
    }

    /// Foto di un foglio che si fa piccolo: larga quanto `r`, dall'alto, e quel che avanza sotto non si
    /// vede; sopra, il velo `velo`. In HiDPI prende il pixel più vicino: in moto non si nota e costa poco.
    pub fn foto(&mut self, b: &Bitmap, r: Rect, rad: i32, velo: Color) {
        let d = self.dev(r);
        let rad = self.d(rad).min(d.w / 2).min(d.h / 2).max(0);
        let cl = d.intersect(&self.clip);
        if cl.is_empty() || b.px.is_empty() || self.nota_px(11, d, rad, b, velo) {
            return;
        }
        let passo = b.w * 256 / d.w.max(1);
        for y in cl.y..cl.b() {
            let o = y as usize * self.stride;
            let fy = (y - d.y) * passo + passo / 2 - 128;
            let bordo = y < d.y + rad || y >= d.b() - rad;
            for x in cl.x..cl.r() {
                let cov = if bordo { Self::rr_cov(x, y, &d, rad) } else { 255 };
                if cov > 0 {
                    let fx = (x - d.x) * passo + passo / 2 - 128;
                    let c = if self.s > 256 { b.px[(((fy + 128) >> 8).clamp(0, b.h - 1) * b.w + ((fx + 128) >> 8).clamp(0, b.w - 1)) as usize] } else { b.sample(fx, fy) };
                    self.put(o + x as usize, over(c, velo, 255), cov);
                }
            }
        }
    }

    // ---- testo ----
    /// Dimensione del testo in pixel del dispositivo.
    fn tpx(&self, size: i32) -> i32 {
        ((size * self.s) >> 8).max(4)
    }

    pub fn text(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color) -> i32 {
        self.text_ex(x, y, size, s, c, Face::Ui, Weight::Regular)
    }
    pub fn text_b(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color) -> i32 {
        self.text_ex(x, y, size, s, c, Face::Ui, Weight::Bold)
    }

    /// Testo con il bordo alto della riga in `y`. Ritorna la larghezza in punti logici.
    /// Il testo dell'interfaccia (`Face::Ui`) passa da `lang::tr`: basta la voce nella tabella.
    pub fn text_ex(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, face: Face, wt: Weight) -> i32 {
        let s = if matches!(face, Face::Ui | Face::Title) { crate::lang::tr(s) } else { s };
        self.text_raw(x, y, size, s, c, face, wt)
    }

    /// Come `text_ex`, senza traduzione: testo scritto dall'utente.
    pub fn text_raw(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, face: Face, wt: Weight) -> i32 {
        let px = self.tpx(size);
        let x0 = self.dx(x);
        let y0 = self.dy(y) + (px / 10).max(0);
        let clip = self.clip;
        let mut pen = x0 * 64;
        let Some(fonts) = self.fonts.take() else { return 0 };
        // Terminale: una lettera per cella, niente pixel (`celle.rs`).
        if fonts.celle.is_some() {
            self.fonts = Some(fonts);
            let n = self.lettere(x0, self.dy(y) + px * 5 / 8, s, c);
            return self.logical(n * CW);
        }
        for ch in s.chars() {
            if pen / 64 > clip.r() {
                // Il resto non si vede: conta solo l'avanzo.
                if let Some(g) = fonts.glyph(face, ch, px, wt) {
                    pen += g.adv64;
                }
                continue;
            }
            if let Some(g) = fonts.glyph(face, ch, px, wt) {
                let adv = g.adv64;
                if !g.mask.a.is_empty() {
                    let gx = (pen + 32) / 64;
                    // Disegno diretto (evita di prendere in prestito `self` due volte).
                    let m = &g.mask;
                    let r = Rect::new(gx + m.ox, y0 + m.oy, m.w, m.h).intersect(&clip);
                    if let Some(i) = self.impronte.as_mut() {
                        i.nota(r, trita(self.opacity as u64, &[12, gx, y0, px, ch as i32, face as i32 | (wt as i32) << 8, self.slant, c as i32]));
                        pen += adv;
                        continue;
                    }
                    for yy in r.y..r.b() {
                        let my = (yy - y0 - m.oy) as usize;
                        let o = yy as usize * self.stride;
                        for xx in r.x..r.r() {
                            // Corsivo: la riga più alta si sposta a destra, quella di base resta ferma.
                            let shift = (y0 + px - yy) * self.slant / 1000;
                            let sx = xx - gx - m.ox - shift;
                            if sx < 0 || sx >= m.w {
                                continue;
                            }
                            let a = m.a[my * m.w as usize + sx as usize] as u32;
                            if a > 0 {
                                let cov = if self.opacity < 255 { a * self.opacity / 255 } else { a };
                                if self.alpha_dst {
                                    let d = self.buf[o + xx as usize];
                                    let sa = (c >> 24) * cov / 255;
                                    let na = sa + (d >> 24) * (255 - sa) / 255;
                                    self.buf[o + xx as usize] = (na << 24) | (c & 0xFF_FFFF);
                                } else {
                                    self.buf[o + xx as usize] = over(self.buf[o + xx as usize], c, cov);
                                }
                            }
                        }
                    }
                }
                pen += adv;
            }
        }
        self.fonts = Some(fonts);
        self.logical((pen - x0 * 64 + 32) / 64)
    }

    /// Terminale: `ch` nella cella al centro di `r` (logico) al posto di un segno disegnato.
    /// Falso fuori dal terminale.
    pub fn cell(&mut self, r: Rect, ch: char, c: Color) -> bool {
        let d = self.dev(r);
        self.fonts.as_ref().is_some_and(|f| f.celle.is_some()) && self.lettere(d.cx() - d.cx().rem_euclid(CW), d.cy(), ch.encode_utf8(&mut [0; 4]), c) > 0
    }

    /// `s` nelle celle del terminale da `x`, sulla riga che contiene `cy`: quante ne occupa.
    fn lettere(&mut self, x: i32, cy: i32, s: &str, c: Color) -> i32 {
        if self.impronte.is_some() {
            let n = s.chars().count() as i32;
            let h = s.chars().fold(c as u64, |h, ch| trita(h, &[ch as i32]));
            let r = Rect::new((x + CW / 2).div_euclid(CW) * CW, cy.div_euclid(CH) * CH, n * CW, CH);
            self.nota(r, &[13, h as i32, (h >> 32) as i32, r.x]);
            return n;
        }
        self.fonts.as_mut().and_then(|f| f.celle.as_mut()).map_or(0, |g| g.text(x, cy, s, c, self.clip, self.buf, self.stride))
    }

    /// Larghezza del testo in punti logici.
    pub fn text_w(&mut self, size: i32, s: &str) -> i32 {
        self.text_w_ex(size, s, Face::Ui, Weight::Regular)
    }
    pub fn text_w_ex(&mut self, size: i32, s: &str, face: Face, wt: Weight) -> i32 {
        let s = if matches!(face, Face::Ui | Face::Title) { crate::lang::tr(s) } else { s };
        self.width_raw(size, s, face, wt)
    }
    /// Come `text_w_ex`, senza traduzione: testo scritto dall'utente.
    pub fn width_raw(&mut self, size: i32, s: &str, face: Face, wt: Weight) -> i32 {
        let px = self.tpx(size);
        let w = match self.fonts.as_mut() {
            Some(f) => f.width(face, px, wt, s),
            None => 0,
        };
        self.logical(w)
    }

    /// Bordi delle lettere di `s` in punti logici dall'inizio (uno in più delle lettere), come li
    /// mette `text_raw`: cursore, selezione e clic nel testo scritto dall'utente.
    pub fn stops(&mut self, size: i32, s: &str, face: Face, wt: Weight) -> Vec<i32> {
        let (px, sc) = (self.tpx(size), self.s.max(1));
        let mut v = alloc::vec![0];
        let mut pen = 0;
        for ch in s.chars() {
            pen += match self.fonts.as_mut() {
                Some(f) if f.celle.is_some() => CW * 64,
                Some(f) => f.glyph(face, ch, px, wt).map_or(0, |g| g.adv64),
                None => 0,
            };
            v.push((pen + 32) / 64 * 256 / sc);
        }
        v
    }

    /// Testo troncato con "…" se più largo di `maxw`.
    pub fn text_fit(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, maxw: i32, wt: Weight) -> i32 {
        self.fit_ex(x, y, size, s, c, maxw, Face::Ui, wt)
    }

    /// Titolo (Carta e luce, 2ª ed.: Inter semigrassetto), troncato a `maxw`.
    pub fn title_fit(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, maxw: i32) -> i32 {
        self.fit_ex(x, y, size, s, c, maxw, Face::Ui, Weight::Bold)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fit_ex(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, maxw: i32, face: Face, wt: Weight) -> i32 {
        self.fit_raw(x, y, size, crate::lang::tr(s), c, maxw, face, wt)
    }

    /// Come `fit_ex`, senza traduzione: testo scritto dall'utente.
    #[allow(clippy::too_many_arguments)]
    pub fn fit_raw(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, maxw: i32, face: Face, wt: Weight) -> i32 {
        if self.width_raw(size, s, face, wt) <= maxw {
            return self.text_raw(x, y, size, s, c, face, wt);
        }
        let mut buf = alloc::string::String::new();
        for ch in s.chars() {
            buf.push(ch);
            buf.push('…');
            if self.width_raw(size, &buf, face, wt) > maxw {
                buf.pop();
                buf.pop();
                break;
            }
            buf.pop();
        }
        buf.push('…');
        self.text_raw(x, y, size, &buf, c, face, wt)
    }

    /// Testo centrato orizzontalmente nel rettangolo `r` (verticalmente sulla riga).
    pub fn text_center(&mut self, r: Rect, size: i32, s: &str, c: Color, wt: Weight) {
        self.center_ex(r, size, s, c, Face::Ui, wt);
    }

    pub fn center_ex(&mut self, r: Rect, size: i32, s: &str, c: Color, face: Face, wt: Weight) {
        let w = self.text_w_ex(size, s, face, wt).min(r.w);
        let y = r.y + (r.h - size * 5 / 4) / 2;
        self.fit_ex(r.x + (r.w - w) / 2, y, size, s, c, r.w, face, wt);
    }
}

