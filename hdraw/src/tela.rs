//! Il pennello: i pixel di un disegno alla volta, dentro un ritaglio.
use crate::geom::{alpha, isqrt, mix, over, Color, Rect};
use crate::px::{vicini, Bitmap};
use crate::raster::Mask;
use alloc::{sync::Arc, vec, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Che cosa si disegna. Misure in pixel.
#[derive(Clone)]
pub enum Cosa {
    /// Rettangolo con gli angoli di raggio `rad`, da `c[0]` in alto a `c[1]` in basso.
    Piena { r: Rect, rad: i32, c: [Color; 2] },
    /// Solo il suo bordo, spesso `w`.
    Filo { r: Rect, rad: i32, w: i32, c: Color },
    /// L'ombra di `r`, larga `b`; dentro `buco` c'è chi la fa, e non si dipinge.
    Ombra { r: Rect, rad: i32, b: i32, buco: Rect, c: Color },
    /// Segmento con gli estremi tondi: da `a` di `d`, raggio `rag`, tutto in sedicesimi di pixel.
    Segmento { a: (i32, i32), d: (i32, i32), rag: i32, c: Color },
    /// Maschera d'alfa posata in (`x`, `y`).
    Maschera { m: Arc<Mask>, x: i32, y: i32, c: Color },
    /// Le lettere `da`..`da + n`, col bordo alto della riga in `y`. Corsivo: ogni riga si sposta di `obliquo` / 1000
    /// della sua distanza da `base`.
    Scritta { da: u32, n: u32, y: i32, base: i32, obliquo: i32, c: Color },
    /// Immagine dentro `r`, col velo `velo` sopra.
    Immagine { b: Bitmap, r: Rect, rad: i32, come: Come, velo: Color, opaca: bool },
    /// Ciò che c'è già sotto `r`, sfocato (celle di `f` pixel, `passate` volte) e tinto. `n` è il suo numero.
    Vetro { r: Rect, rad: i32, tinta: Color, f: i32, passate: u32, n: u32 },
    /// Mette via i pixel sotto i quattro angoli di lato `rad` di `r`…
    Prendi { r: Rect, rad: i32, da: u32 },
    /// …e li rimette fuori dal raggio: così il contenuto di un foglio può essere rettangolare.
    Rendi { r: Rect, rad: i32, da: u32 },
}

impl Cosa {
    /// I pixel che può toccare (di una scritta lo sa chi mette le lettere).
    pub(crate) fn area(&self) -> Rect {
        match *self {
            Cosa::Immagine { ref b, r, come: Come::Finestra, .. } => r.intersect(&Rect::new(0, 0, b.w, b.h)),
            Cosa::Immagine { ref b, .. } if b.w <= 0 || b.h <= 0 => Rect::default(),
            Cosa::Piena { r, .. } | Cosa::Filo { r, .. } | Cosa::Immagine { r, .. } | Cosa::Vetro { r, .. } | Cosa::Prendi { r, .. } | Cosa::Rendi { r, .. } => r,
            Cosa::Ombra { r, b, .. } => Rect::new(r.x - b, r.y - b, r.w + 2 * b, r.h + 2 * b),
            Cosa::Segmento { a, d, rag, .. } => Rect::new((a.0.min(a.0 + d.0) - rag) >> 4, (a.1.min(a.1 + d.1) - rag) >> 4, ((d.0.abs() + 2 * rag) >> 4) + 2, ((d.1.abs() + 2 * rag) >> 4) + 2),
            Cosa::Maschera { ref m, x, y, .. } => m.area(x, y),
            Cosa::Scritta { .. } => Rect::default(),
        }
    }
}

/// Come un'immagine riempie il suo rettangolo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Come {
    /// Stirata, bilineare.
    Stira,
    /// È grande come lo schermo: si vede la parte che cade nel rettangolo.
    Finestra,
    /// Larga quanto il rettangolo, dall'alto; quel che avanza sotto non si vede.
    Foto,
    /// Lo stesso, col pixel più vicino.
    Vicina,
}

/// Un disegno: dove può toccare i pixel (già ritagliato) e con quanta opacità (0..=255).
pub(crate) struct Disegno {
    pub area: Rect,
    pub op: u32,
    pub cosa: Cosa,
}

/// Quel che i disegni tengono fuori da sé.
#[derive(Default)]
pub struct Scorte {
    /// Le lettere delle scritte, ognuna con la sua x.
    pub(crate) lettere: Vec<(Arc<Mask>, i32)>,
    /// I pixel messi via da [`Cosa::Prendi`].
    pub(crate) angoli: Vec<AtomicU32>,
    /// Quel che sta sotto ogni vetro, sfocato, quando si sa.
    pub(crate) vetri: Vec<Option<Arc<Griglia>>>,
}

/// Copertura (0..=255) del pixel (`x`, `y`) per il rettangolo `r` con gli angoli di raggio `rad`.
#[inline]
pub(crate) fn copre(x: i32, y: i32, r: &Rect, rad: i32) -> u32 {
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

/// `c` (alfa per `cov` / 255) sopra il pixel `d`, che ha la sua alfa.
fn composto(d: u32, c: Color, cov: u32) -> u32 {
    let sa = (c >> 24) * cov / 255;
    if sa == 0 {
        return d;
    }
    // L'alfa finale resta moltiplicata per 255: arrotondata prima, un bianco su bianco passa 255.
    let (sotto, oa) = ((d >> 24) * (255 - sa), sa * 255 + (d >> 24) * (255 - sa));
    let ch = |k: u32| ((c >> k & 255) * sa * 255 + (d >> k & 255) * sotto) / oa << k;
    (oa + 127) / 255 << 24 | ch(16) | ch(8) | ch(0)
}

/// Pixel da dipingere: il primo di `buf` è (`x`, `y`), ogni riga ne occupa `passo`.
pub struct Tela<'a> {
    pub buf: &'a mut [u32],
    pub passo: usize,
    pub x: i32,
    pub y: i32,
    /// La destinazione ha la sua alfa (icone, puntatore): composizione completa.
    pub alfa: bool,
}

impl Tela<'_> {
    #[inline]
    fn riga(&mut self, x0: i32, x1: i32, y: i32) -> &mut [u32] {
        let o = (y - self.y) as usize * self.passo + (x0 - self.x) as usize;
        &mut self.buf[o..o + (x1 - x0).max(0) as usize]
    }

    /// Pixel in fila da `x0` a `x1`: di ognuno il colore e la copertura.
    #[inline(always)]
    fn fila(&mut self, x0: i32, x1: i32, y: i32, op: u32, v: impl Iterator<Item = (Color, u32)>) {
        let alfa = self.alfa;
        let r = self.riga(x0, x1, y).iter_mut().zip(v);
        if alfa {
            r.for_each(|(p, (c, k))| *p = composto(*p, c, k * op / 255));
        } else {
            r.for_each(|(p, (c, k))| *p = over(*p, c, k * op / 255));
        }
    }

    /// Lo stesso colore da `x0` a `x1`.
    #[inline]
    fn tratto(&mut self, x0: i32, x1: i32, y: i32, op: u32, c: Color) {
        if x0 >= x1 {
            return;
        }
        if self.alfa {
            return self.fila(x0, x1, y, op, core::iter::repeat((c, 255)));
        }
        let a = (alpha(c) * op + 127) / 255;
        if a > 0 {
            stendi(self.riga(x0, x1, y), c, a);
        }
    }

    /// La parte di `d` che cade in `cl` (dentro la sua area e dentro la tela).
    pub(crate) fn disegna(&mut self, d: &Disegno, cl: Rect, s: &Scorte) {
        let op = d.op;
        match d.cosa {
            Cosa::Piena { r, rad, c } => {
                for y in cl.y..cl.b() {
                    let c = if c[0] == c[1] { c[0] } else { mix(c[0], c[1], ((y - r.y) * 255 / r.h.max(1)) as u32) };
                    if rad == 0 || y >= r.y + rad && y < r.b() - rad {
                        self.tratto(cl.x, cl.r(), y, op, c);
                        continue;
                    }
                    let (i, f) = ((r.x + rad).clamp(cl.x, cl.r()), (r.r() - rad).clamp(cl.x, cl.r()));
                    self.fila(cl.x, i, y, op, (cl.x..).map(|x| (c, copre(x, y, &r, rad))));
                    self.tratto(i, f, y, op, c);
                    self.fila(f, cl.r(), y, op, (f..).map(|x| (c, copre(x, y, &r, rad))));
                }
            }
            Cosa::Filo { r, rad, w, c } => {
                let (dentro, irad, banda) = (r.inset(w), (rad - w).max(0), rad.max(w) + 1);
                for y in cl.y..cl.b() {
                    // Si guarda pixel per pixel solo negli angoli; tra l'uno e l'altro il filo è dritto.
                    let lato = if y < r.y + banda || y >= r.b() - banda { banda } else { w };
                    let s = r.x + lato;
                    let (i, f) = (s.clamp(cl.x, cl.r()), (r.r() - lato).max(s).clamp(cl.x, cl.r()));
                    let k = |x: i32| (c, copre(x, y, &r, rad).saturating_sub(copre(x, y, &dentro, irad)));
                    self.fila(cl.x, i, y, op, (cl.x..).map(k));
                    self.fila(f, cl.r(), y, op, (f..).map(k));
                    if y < dentro.y || y >= dentro.b() {
                        self.tratto(i, f, y, op, c);
                    }
                }
            }
            Cosa::Ombra { r, rad, b, buco, c } => self.ombra(r, rad, b, buco, c, op, cl),
            Cosa::Segmento { a: (ax, ay), d: (dx, dy), rag, c } => {
                let (ll, e) = ((dx as i64 * dx as i64 + dy as i64 * dy as i64).max(1), (rag + 8) as i64);
                for y in cl.y..cl.b() {
                    let k = |x: i32| {
                        let (px, py) = ((x * 16 + 8 - ax) as i64, (y * 16 + 8 - ay) as i64);
                        let t = (px * dx as i64 + py * dy as i64).clamp(0, ll);
                        let (qx, qy) = (px - dx as i64 * t / ll, py - dy as i64 * t / ll);
                        let q2 = qx * qx + qy * qy;
                        (c, if q2 < e * e { ((e - isqrt(q2 as u32) as i64).min(16) * 255 / 16) as u32 } else { 0 })
                    };
                    self.fila(cl.x, cl.r(), y, op, (cl.x..).map(k));
                }
            }
            Cosa::Maschera { ref m, x, y, c } => self.maschera(m, x, y, c, op, cl, |_| 0),
            Cosa::Scritta { da, n, y, base, obliquo, c } => {
                for (m, x) in &s.lettere[da as usize..(da + n) as usize] {
                    let cl = cl.intersect(&m.area(*x, y));
                    // Corsivo: la riga più alta si sposta a destra, quella di base resta ferma.
                    self.maschera(m, *x, y, c, op, cl, |r| (base - r) * obliquo / 1000);
                }
            }
            Cosa::Immagine { ref b, r, rad, come, velo, opaca } => self.immagine(b, r, rad, come, velo, opaca, op, cl),
            Cosa::Vetro { r, rad, tinta, n, .. } => {
                let Some(g) = &s.vetri[n as usize] else {
                    // Non si sa ancora che cosa c'è sotto: la tinta e basta.
                    return self.disegna(&Disegno { cosa: Cosa::Piena { r, rad, c: [tinta; 2] }, ..*d }, cl, s);
                };
                let (ta, piena) = (alpha(tinta), tinta | 0xFF00_0000);
                let colonne: Vec<_> = (cl.x..cl.r()).map(|x| vicini(((x - g.x) * 256 - 128 * g.f) / g.f, g.w)).collect();
                for y in cl.y..cl.b() {
                    let (y0, y1, ty) = vicini(((y - g.y) * 256 - 128 * g.f) / g.f, g.h);
                    let (a, b) = (&g.px[y0 * g.w as usize..], &g.px[y1 * g.w as usize..]);
                    let v = (cl.x..).zip(&colonne).map(|(x, &(x0, x1, tx))| (mix(mix(mix(a[x0], a[x1], tx), mix(b[x0], b[x1], tx), ty), piena, ta), copre(x, y, &r, rad)));
                    self.fila(cl.x, cl.r(), y, op, v);
                }
            }
            Cosa::Prendi { r, rad, da } => self.angoli(r, rad, cl, |_, i, riga| {
                riga.iter().zip(&s.angoli[da as usize + i..]).for_each(|(p, a)| a.store(*p, Relaxed));
            }),
            Cosa::Rendi { r, rad, da } => self.angoli(r, rad, cl, |(x, y), i, riga| {
                for ((p, a), x) in riga.iter_mut().zip(&s.angoli[da as usize + i..]).zip(x..) {
                    let k = 255 - copre(x, y, &r, rad);
                    if k > 0 {
                        *p = mix(*p, a.load(Relaxed), k);
                    }
                }
            }),
        }
    }

    /// I pezzi di riga dei quattro angoli di lato `k` di `r` dentro `cl`: dove iniziano, che posto ha il primo pixel fra
    /// tutti quelli degli angoli, e i pixel.
    fn angoli(&mut self, r: Rect, k: i32, cl: Rect, mut f: impl FnMut((i32, i32), usize, &mut [u32])) {
        for (n, (x, y)) in [(r.x, r.y), (r.r() - k, r.y), (r.x, r.b() - k), (r.r() - k, r.b() - k)].into_iter().enumerate() {
            let q = Rect::new(x, y, k, k).intersect(&cl);
            for v in q.y..if q.w > 0 { q.b() } else { q.y } {
                let i = (n as i32 * k + v - y) * k + q.x - x;
                f((q.x, v), i as usize, self.riga(q.x, q.r(), v));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ombra(&mut self, d: Rect, rad: i32, b: i32, buco: Rect, c: Color, op: u32, cl: Rect) {
        // Alfa a (`qx`, `qy`) sedicesimi di pixel dal centro dell'angolo: 255 dentro, 0 fuori, il centro
        // dell'ombra sul bordo.
        let alfa = |qx: i32, qy: i32| {
            let dist = ((qx * qx + qy * qy) as u32).isqrt() as i32 - rad * 16;
            let k = (b * 16 - (dist + b * 8).clamp(0, b * 16)) as u32 * 255 / (b * 16) as u32;
            alpha(c) * k * k / (255 * 255)
        };
        let (l, r, col) = (d.x + rad, d.r() - rad, c & 0xFF_FFFF);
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
                for (x0, x1) in buco.fuori(cl.x, cl.r(), y) {
                    let (a, b) = (x1.min(l), x0.max(r));
                    if x0 < a {
                        self.fila(x0, a, y, 255, lato[(l - a) as usize..(l - x0) as usize].iter().rev().map(|&c| (c, 255)));
                    }
                    if b < x1 {
                        self.fila(b, x1, y, 255, lato[(b - r) as usize..(x1 - r) as usize].iter().map(|&c| (c, 255)));
                    }
                    self.tratto(x0.max(l), x1.min(r), y, op, col | pieno << 24);
                }
            }
        }
    }

    /// Maschera con l'origine in (`x`, `y`); `sposta` dice di quanto va a destra ogni riga.
    #[allow(clippy::too_many_arguments)]
    fn maschera(&mut self, m: &Mask, x: i32, y: i32, c: Color, op: u32, cl: Rect, sposta: impl Fn(i32) -> i32) {
        for v in cl.y..cl.b() {
            let x = x + m.ox + sposta(v);
            let (a, b) = (cl.x.max(x), cl.r().min(x + m.w));
            if a < b {
                let k = ((v - y - m.oy) * m.w + a - x) as usize;
                self.fila(a, b, v, op, m.a[k..k + (b - a) as usize].iter().map(|&k| (c, k as u32)));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn immagine(&mut self, b: &Bitmap, r: Rect, rad: i32, come: Come, velo: Color, opaca: bool, op: u32, cl: Rect) {
        let (w, uno) = (b.w as usize, come == Come::Finestra || come == Come::Stira && (b.w, b.h) == (r.w, r.h));
        // Dove si legge il primo pixel, se si copia senza stirare.
        let da = if come == Come::Finestra { (0, 0) } else { (r.x, r.y) };
        let passo = b.w * 256 / r.w.max(1);
        let dove = |i: i32, n: i32, d: i32| match come {
            Come::Stira => ((i * 2 + 1) as i64 * n as i64 * 128 / d.max(1) as i64) as i32 - 128,
            Come::Vicina => i * passo + passo / 2 & !255,
            _ => i * passo + passo / 2 - 128,
        };
        let colonne: Vec<_> = if uno { Vec::new() } else { (cl.x..cl.r()).map(|x| vicini(dove(x - r.x, b.w, r.w), b.w)).collect() };
        for y in cl.y..cl.b() {
            let dritta = rad == 0 || y >= r.y + rad && y < r.b() - rad;
            let k = |x: i32| if dritta { 255 } else { copre(x, y, &r, rad) };
            if uno {
                let i = (y - da.1) as usize * w + (cl.x - da.0) as usize;
                let s = &b.px[i..i + cl.w as usize];
                if opaca && dritta && op == 255 && velo >> 24 == 0 && !self.alfa {
                    self.riga(cl.x, cl.r(), y).copy_from_slice(s);
                } else if dritta && velo >> 24 == 0 {
                    self.fila(cl.x, cl.r(), y, op, s.iter().map(|&p| (p, 255)));
                } else {
                    self.fila(cl.x, cl.r(), y, op, (cl.x..).zip(s).map(|(x, &p)| (over(p, velo, 255), k(x))));
                }
                continue;
            }
            let (y0, y1, ty) = vicini(dove(y - r.y, b.h, r.h), b.h);
            let (s, t) = (&b.px[y0 * w..][..w], &b.px[y1 * w..][..w]);
            let v = (cl.x..).zip(&colonne).map(|(x, &(x0, x1, tx))| {
                let p = if come == Come::Vicina { s[x0] } else { mix(mix(s[x0], s[x1], tx), mix(t[x0], t[x1], tx), ty) };
                (if velo >> 24 == 0 { p } else { over(p, velo, 255) }, k(x))
            });
            self.fila(cl.x, cl.r(), y, op, v);
        }
    }
}

/// Ciò che sta sotto un vetro, ridotto a celle di `f` pixel e sfocato: la prima inizia in (`x`, `y`).
pub(crate) struct Griglia {
    x: i32,
    y: i32,
    f: i32,
    w: i32,
    h: i32,
    px: Vec<u32>,
}

impl Griglia {
    /// I pixel che si guardano per il vetro che si vede in `cl`.
    pub fn guarda(cl: &Rect, f: i32) -> Rect {
        Rect::new(cl.x - f, cl.y - f, cl.w + 4 * f, cl.h + 4 * f)
    }

    /// Per il vetro che si vede in `cl`, dai pixel `buf` di uno schermo `lw`×`lh`.
    pub fn di(cl: Rect, f: i32, passate: u32, buf: &[u32], passo: usize, (lw, lh): (i32, i32)) -> Griglia {
        // Un margine di una cella.
        let (x, y, w, h) = (cl.x - f, cl.y - f, (cl.w + 2 * f) / f + 2, (cl.h + 2 * f) / f + 2);
        let mut px = Vec::with_capacity((w * h) as usize);
        for j in 0..h {
            for i in 0..w {
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                for yy in (y + j * f..y + (j + 1) * f).step_by(2) {
                    // Fuori dallo schermo vale il bordo: se no il vetro che lo tocca si fa nero.
                    let riga = yy.clamp(0, lh - 1) as usize * passo;
                    for xx in (x + i * f..x + (i + 1) * f).step_by(2) {
                        let p = buf[riga + xx.clamp(0, lw - 1) as usize];
                        r += p >> 16 & 255;
                        g += p >> 8 & 255;
                        b += p & 255;
                        n += 1;
                    }
                }
                px.push(0xFF00_0000 | (r / n) << 16 | (g / n) << 8 | b / n);
            }
        }
        // Passate di sfocatura 3×3.
        for _ in 0..passate {
            let s = px.clone();
            for j in 0..h {
                let righe = [j - 1, j, j + 1].map(|j| &s[(j.clamp(0, h - 1) * w) as usize..][..w as usize]);
                for i in 0..w as usize {
                    // Somme a 16 bit: rosso e blu insieme, il verde da solo.
                    let (mut rb, mut g) = (0u32, 0u32);
                    for riga in righe {
                        for i in [i.saturating_sub(1), i, (i + 1).min(w as usize - 1)] {
                            rb += riga[i] & 0xFF_00FF;
                            g += riga[i] >> 8 & 255;
                        }
                    }
                    px[j as usize * w as usize + i] = 0xFF00_0000 | (rb >> 16) / 9 << 16 | (g / 9) << 8 | (rb & 0xFFFF) / 9;
                }
            }
        }
        Griglia { x, y, f, w, h, px }
    }
}
