//! Il pennello: i pixel di un disegno alla volta, dentro un ritaglio.
use crate::film::{Film, Piegati};
use crate::geom::{isqrt, mix, parti, su255, verso, Color, Rect};
use crate::px::Bitmap;
use crate::raster::{Casella, Mask};
use crate::riga::{fondi, posa, stendi, tingi, tingi_tutte, vela, vicini, Passi};
use alloc::{collections::BTreeMap, sync::Arc, vec, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use hvideo::color::Riga;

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
    /// Immagine dentro `r`.
    Immagine { b: Bitmap, r: Rect, rad: i32, come: Come, opaca: bool },
    /// Il fotogramma di un filmato, steso su `r`.
    Film { f: Film, r: Rect, rad: i32 },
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
            Cosa::Immagine { ref b, r, come: Come::Da(x, y), .. } => r.intersect(&Rect::new(x, y, b.w, b.h)),
            Cosa::Immagine { ref b, .. } if b.w <= 0 || b.h <= 0 => Rect::default(),
            Cosa::Film { ref f, .. } if !f.intero() => Rect::default(),
            Cosa::Film { r, .. } | Cosa::Piena { r, .. } | Cosa::Filo { r, .. } | Cosa::Immagine { r, .. } | Cosa::Vetro { r, .. } | Cosa::Prendi { r, .. } | Cosa::Rendi { r, .. } => r,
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
    /// Com'è, col primo pixel in questo punto: si vede la parte che cade nel rettangolo.
    Da(i32, i32),
}

/// Un disegno: dove può toccare i pixel (già ritagliato), con quanta opacità (0..=255), e quanto copre la sua forma.
pub(crate) struct Disegno {
    pub area: Rect,
    pub op: u32,
    pub cosa: Cosa,
    pub q: Option<Arc<Angolo>>,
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

/// Quanto copre una forma dagli angoli tondi: un angolo di `n`×`n` pixel, che si gira negli altri tre, e i lati dritti. Una riga
/// di `a` è il lato sinistro, il tratto dritto (un numero solo) e il lato destro; l'ultima vale per tutte quelle fra gli angoli.
pub(crate) struct Angolo {
    pub n: i32,
    pub a: Vec<u8>,
    pub casella: Casella,
    /// Fra gli angoli copre dappertutto lo stesso.
    piatto: bool,
}

impl Angolo {
    /// `f`: la copertura a `i` pixel dal lato e `j` dall'alto; `n` vuol dire oltre l'angolo.
    fn di(n: i32, f: impl Fn(i32, i32) -> u32) -> Angolo {
        let a: Vec<u8> = (0..=n).flat_map(|j| (0..=n).chain((0..n).rev()).map(move |i| (i, j))).map(|(i, j)| f(i, j) as u8).collect();
        let piatto = a.iter().rev().take(2 * n as usize + 1).all(|k| *k == a[a.len() - 1]);
        Angolo { n, a, casella: Casella::default(), piatto }
    }

    /// Le righe a `j` pixel dall'alto o dal basso.
    fn riga(&self, j: i32) -> &[u8] {
        &self.a[(j.min(self.n) * (2 * self.n + 1)) as usize..][..2 * self.n as usize + 1]
    }
}

/// Le forme già calcolate, per genere, raggio e spessore: dipendono solo da questi.
#[derive(Default)]
pub struct Angoli {
    v: BTreeMap<(u8, i32, i32), (Arc<Angolo>, u32)>,
    piegati: Piegati,
    giro: u32,
}

impl Angoli {
    /// Quel che serve a dipingere `cosa`: la sua forma, e per un filmato come va nel suo rettangolo.
    pub(crate) fn per(&mut self, cosa: &mut Cosa) -> Option<Arc<Angolo>> {
        if let Cosa::Film { f, r, .. } = cosa {
            self.piegati.mette(f, r);
        }
        self.di(cosa)
    }

    pub(crate) fn di(&mut self, cosa: &Cosa) -> Option<Arc<Angolo>> {
        const GRANDE: Rect = Rect::new(0, 0, 1 << 15, 1 << 15);
        let k = match *cosa {
            Cosa::Piena { rad, .. } | Cosa::Immagine { rad, .. } | Cosa::Film { rad, .. } | Cosa::Vetro { rad, .. } | Cosa::Rendi { rad, .. } => (0, rad.max(0), 0),
            Cosa::Filo { rad, w, .. } => (1, rad.max(0), w),
            Cosa::Ombra { rad, b, .. } => (2, rad.max(0), b),
            _ => return None,
        };
        let v = self.v.entry(k).or_insert_with(|| {
            let (genere, rad, w) = k;
            let tondo = move |i, j| copre(i, j, &GRANDE, rad);
            let q = match genere {
                0 => Angolo::di(rad, tondo),
                1 => Angolo::di(rad.max(w), |i, j| tondo(i, j) - copre(i, j, &GRANDE.inset(w), (rad - w).max(0))),
                _ => {
                    // In sedicesimi di pixel dal centro dell'angolo: tutta dentro, niente a `w` fuori, metà sul bordo.
                    let n = rad + w;
                    let d = |i: i32| if i < n { (n - i) * 16 - 8 } else { 0 };
                    Angolo::di(n, |i, j| {
                        let dist = ((d(i) * d(i) + d(j) * d(j)) as u32).isqrt() as i32 - rad * 16;
                        let k = (w * 16 - (dist + w * 8).clamp(0, w * 16)) as u32 * 255 / (w * 16) as u32;
                        su255(k * k)
                    })
                }
            };
            (Arc::new(q), 0)
        });
        v.1 = self.giro;
        Some(v.0.clone())
    }

    /// Finito un fotogramma, se sono tante restano solo quelle che gli servivano.
    pub(crate) fn fine(&mut self) {
        if self.v.values().map(|q| q.0.a.len()).sum::<usize>() > 1 << 20 {
            self.v.retain(|_, q| q.1 == self.giro);
        }
        self.giro = self.giro.wrapping_add(1);
    }
}

/// Copertura (0..=255) del pixel (`x`, `y`) per il rettangolo `r` con gli angoli di raggio `rad`.
fn copre(x: i32, y: i32, r: &Rect, rad: i32) -> u32 {
    if !r.contains(x, y) {
        return 0;
    }
    // Quanto manca al centro dell'angolo, in sedicesimi di pixel.
    let (dx, dy) = ((r.x + rad - x) * 16 - 8, (r.y + rad - y) * 16 - 8);
    if dx < 0 || dy < 0 {
        return 255;
    }
    (rad as u32 * 16 + 8).saturating_sub(((dx * dx + dy * dy) as u32).isqrt()).min(16) * 255 / 16
}

/// Un segmento con gli estremi tondi, dal suo inizio, in sedicesimi di pixel. Solo somme e prodotti: gli stessi bit anche su una
/// scheda video.
pub(crate) struct Asta {
    pub dx: f32,
    pub dy: f32,
    /// L'inverso del quadrato della lunghezza.
    pub inv: f32,
    /// Oltre questa distanza non copre niente.
    pub e: u32,
}

impl Asta {
    pub fn di((dx, dy): (i32, i32), rag: i32) -> Asta {
        let (dx, dy) = (dx as f32, dy as f32);
        Asta { dx, dy, inv: 1.0 / (dx * dx + dy * dy).max(1.0), e: (rag + 8) as u32 }
    }

    /// Copertura (0..=255) in un punto.
    fn copre(&self, x: i32, y: i32) -> u32 {
        let (x, y) = (x as f32, y as f32);
        let t = ((x * self.dx + y * self.dy) * self.inv).clamp(0.0, 1.0);
        let (x, y) = (x - self.dx * t, y - self.dy * t);
        self.e.saturating_sub(isqrt((x * x + y * y) as u32)).min(16) * 255 / 16
    }
}

/// Quanto è coperto un pezzo di riga: tutto uguale, o ogni pixel per sé.
#[derive(Clone, Copy)]
enum Copre<'a> {
    Tutto(u32),
    Uno(&'a [u8]),
}

/// `c` con l'alfa per `k` / 255.
pub(crate) fn velata(c: Color, k: u32) -> Color {
    c & 0xFF_FFFF | su255((c >> 24) * k) << 24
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

/// `c` su ogni pixel della riga per quanto dice `k`, con [`composto`].
fn componi(riga: &mut [u32], c: Color, k: &[u8]) {
    riga.iter_mut().zip(k).for_each(|(p, &k)| *p = composto(*p, c, k as u32));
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

    /// `c` su un rettangolo dalle righe coperte tutte allo stesso modo.
    #[inline]
    fn tinta(&mut self, z: Rect, c: Color, k: Copre) {
        let (alfa, w) = (self.alfa, z.w as usize);
        let o = (z.y - self.y) as usize * self.passo + (z.x - self.x) as usize;
        let mut righe = self.buf[o..].chunks_mut(self.passo).take(z.h as usize).map(|r| &mut r[..w]);
        match k {
            Copre::Tutto(k) if alfa => righe.flatten().for_each(|p| *p = composto(*p, c, k)),
            Copre::Uno(k) if alfa => righe.for_each(|r| componi(r, c, k)),
            Copre::Tutto(k) => {
                let c = velata(c, k);
                righe.for_each(|r| stendi(r, c));
            }
            Copre::Uno(k) if z.h > 1 => tingi_tutte(righe, c, k),
            Copre::Uno(k) => righe.next().into_iter().for_each(|r| tingi(r, c, k)),
        }
    }

    /// I pixel `s` su un pezzo di riga, con opacità `k`.
    fn pixel(&mut self, (x, y): (i32, i32), s: &[u32], opaca: bool, k: u32) {
        let alfa = self.alfa;
        let riga = self.riga(x, x + s.len() as i32, y);
        if alfa {
            riga.iter_mut().zip(s).for_each(|(p, &s)| *p = composto(*p, s, k));
        } else if opaca {
            fondi(riga, s, parti(k));
        } else {
            posa(riga, s, k);
        }
    }

    /// Lo stesso con pixel da fare: `f` riempie 64 posti al massimo, dal numero `i` di questo pezzo.
    fn fatti(&mut self, (x, y): (i32, i32), n: i32, opaca: bool, op: u32, k: Copre, mut f: impl FnMut(&mut [u32], usize)) {
        for i in (0..n as usize).step_by(64) {
            let mut t = [0; 64];
            let t = &mut t[..(n as usize - i).min(64)];
            f(t, i);
            let at = (x + i as i32, y);
            match k {
                Copre::Tutto(k) => self.pixel(at, t, opaca, su255(k * op)),
                Copre::Uno(k) => {
                    vela(t, &k[i..]);
                    self.pixel(at, t, false, op);
                }
            }
        }
    }

    /// La forma `q` posata in `r`, la parte `cl`: `f` riceve ogni pezzo (una riga, o tutte quelle fra gli angoli) e quanto è coperto.
    #[inline(always)]
    fn forma(&mut self, q: &Angolo, r: &Rect, cl: &Rect, mut f: impl FnMut(&mut Self, Rect, Copre)) {
        // I due lati di una forma stretta si incontrano a metà.
        let n = q.n;
        let m = r.x + n.min((r.w + 1) / 2);
        let d = m.max(r.r() - n);
        // Da dove a dove, e da che numero della riga di `q`.
        let pezzi = [(r.x, m, -r.x), (m, d, 0), (d, r.r(), 2 * n + 1 - r.r())].map(|(a, b, dx)| (a.max(cl.x), b.min(cl.r()), dx));
        let mut y = cl.y;
        while y < cl.b() {
            let j = (y - r.y).min(r.b() - 1 - y);
            let h = if j < n { 1 } else { cl.b().min(r.b() - n) - y };
            let v = q.riga(j);
            if j >= n && q.piatto {
                f(self, Rect { y, h, ..*cl }, Copre::Tutto(v[0] as u32));
            } else {
                for (i, &(a, b, dx)) in pezzi.iter().enumerate() {
                    if a < b {
                        let k = if i == 1 { Copre::Tutto(v[n as usize] as u32) } else { Copre::Uno(&v[(a + dx) as usize..(b + dx) as usize]) };
                        f(self, Rect::new(a, y, b - a, h), k);
                    }
                }
            }
            y += h;
        }
    }

    /// La parte di `d` che cade in `cl` (dentro la sua area e dentro la tela).
    pub(crate) fn disegna(&mut self, d: &Disegno, cl: Rect, s: &Scorte) {
        let op = d.op;
        match (&d.cosa, d.q.as_deref()) {
            (&Cosa::Piena { r, c, .. }, Some(q)) if c[0] != c[1] => self.forma(q, &r, &cl, |t, z, k| {
                (z.y..z.b()).for_each(|y| t.tinta(Rect { y, h: 1, ..z }, velata(mix(c[0], c[1], ((y - r.y) * 255 / r.h) as u32), op), k));
            }),
            (&Cosa::Piena { r, c: [c, _], .. } | &Cosa::Filo { r, c, .. }, Some(q)) => {
                let c = velata(c, op);
                self.forma(q, &r, &cl, |t, z, k| t.tinta(z, c, k));
            }
            (&Cosa::Ombra { r, b, buco, c, .. }, Some(q)) => {
                let c = velata(c, op);
                for cl in cl.meno(&buco) {
                    self.forma(q, &r.inset(-b), &cl, |t, z, k| t.tinta(z, c, k));
                }
            }
            (&Cosa::Segmento { a: (ax, ay), d, rag, c }, _) => {
                let (c, asta, dx, dy, e) = (velata(c, op), Asta::di(d, rag), d.0 as i64, d.1 as i64, (rag + 8) as i64);
                for y in cl.y..cl.b() {
                    let py = y * 16 + 8 - ay;
                    // In questa riga si vede solo il tratto che le passa a meno di `e`.
                    let at = |v: i64| (dx * v).checked_div(dy).unwrap_or(if v < py as i64 { 0 } else { dx }).clamp(dx.min(0), dx.max(0));
                    let (a, b) = (at(py as i64 - e), at(py as i64 + e));
                    let x0 = ((ax as i64 + a.min(b) - e - 9) >> 4) as i32;
                    let x1 = ((ax as i64 + a.max(b) + e + 9) >> 4) as i32;
                    let (x0, x1) = (x0.max(cl.x), x1.min(cl.r()));
                    for x in (x0..x1).step_by(64) {
                        let (mut k, n) = ([0; 64], (x1 - x).min(64));
                        k[..n as usize].iter_mut().zip(x..).for_each(|(k, x)| *k = asta.copre(x * 16 + 8 - ax, py) as u8);
                        self.tinta(Rect::new(x, y, n, 1), c, Copre::Uno(&k[..n as usize]));
                    }
                }
            }
            (&Cosa::Maschera { ref m, x, y, c }, _) => self.maschera(m, x, y, velata(c, op), &cl, |_| 0),
            (&Cosa::Scritta { da, n, y, base, obliquo, c }, _) => {
                let c = velata(c, op);
                for (m, x) in &s.lettere[da as usize..(da + n) as usize] {
                    let cl = cl.intersect(&m.area(*x, y));
                    // Corsivo: la riga più alta si sposta a destra, quella di base resta ferma.
                    self.maschera(m, *x, y, c, &cl, |r| (base - r) * obliquo / 1000);
                }
            }
            (&Cosa::Immagine { ref b, r, come, opaca, .. }, Some(q)) => self.immagine(q, b, r, come, opaca, op, &cl),
            (&Cosa::Film { ref f, r, .. }, Some(q)) => {
                let Some(p) = &f.pieghe else { return };
                // Una riga intera per volta, dalla prima colonna di un gruppo di otto.
                let (da, yuv, mut spazio) = ((cl.x - r.x) & !7, f.yuv(), Riga::default());
                let (mut fila, mut di) = (vec![0; (cl.r() - r.x - da) as usize], cl.y - 1);
                self.forma(q, &r, &cl, |t, z, k| for y in z.y..z.b() {
                    if di != y {
                        di = y;
                        yuv.riga(&p.k, &mut spazio, (da as usize, (y - r.y) as usize), &mut fila);
                    }
                    let s = &fila[(z.x - r.x - da) as usize..][..z.w as usize];
                    match k {
                        Copre::Tutto(k) => t.pixel((z.x, y), s, true, su255(k * op)),
                        _ => t.fatti((z.x, y), z.w, true, op, k, |o, i| o.copy_from_slice(&s[i..i + o.len()])),
                    }
                });
            }
            (&Cosa::Vetro { r, rad, tinta, n, .. }, Some(q)) => {
                let Some(g) = s.vetri[n as usize].as_ref().filter(|g| !g.px.is_empty()) else {
                    // Non si sa ancora che cosa c'è sotto: la tinta e basta.
                    return self.disegna(&Disegno { cosa: Cosa::Piena { r, rad, c: [tinta; 2] }, q: d.q.clone(), ..*d }, cl, s);
                };
                let passi = Passi::di(g.w, (cl.x..cl.r()).map(|x| ((x - g.x) * 256 - 128 * g.f) / g.f));
                // La tinta si dà alle celle, che sono meno dei pixel.
                let (celle, mut fila, mut di) = (passi.tratto(), vec![0; g.w as usize], cl.y - 1);
                self.forma(q, &r, &cl, |t, z, k| for y in z.y..z.b() {
                    if di != y {
                        di = y;
                        let (j, ty) = vicini(((y - g.y) * 256 - 128 * g.f) / g.f, g.h);
                        let sue = |j: usize| &g.px[j * g.w as usize..][celle.clone()];
                        let fila = &mut fila[celle.clone()];
                        fila.copy_from_slice(sue(j));
                        fondi(fila, sue(j + 1), ty);
                        stendi(fila, tinta);
                    }
                    t.fatti((z.x, y), z.w, true, op, k, |o, i| passi.tira(o, (z.x - cl.x) as usize + i, &fila, &fila, 0));
                });
            }
            (&Cosa::Prendi { r, rad, da }, _) => self.angoli(r, rad, cl, |_, i, riga| {
                riga.iter().zip(&s.angoli[da as usize + i..]).for_each(|(p, a)| a.store(*p, Relaxed));
            }),
            (&Cosa::Rendi { r, rad, da }, Some(q)) => self.angoli(r, rad, cl, |(x, y), i, riga| {
                let v = q.riga((y - r.y).min(r.b() - 1 - y));
                for ((p, a), x) in riga.iter_mut().zip(&s.angoli[da as usize + i..]).zip(x..) {
                    let k = 255 - v[(x - r.x).min(r.r() - 1 - x) as usize] as u32;
                    if k > 0 {
                        *p = verso(*p, a.load(Relaxed), parti(k));
                    }
                }
            }),
            _ => {}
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

    /// Maschera con l'origine in (`x`, `y`); `sposta` dice di quanto va a destra ogni riga.
    #[inline(always)]
    fn maschera(&mut self, m: &Mask, x: i32, y: i32, c: Color, cl: &Rect, sposta: impl Fn(i32) -> i32) {
        for v in cl.y..cl.b() {
            let x = x + m.ox + sposta(v);
            let (a, b) = (cl.x.max(x), cl.r().min(x + m.w));
            if a < b {
                let k = ((v - y - m.oy) * m.w + a - x) as usize;
                let (k, alfa) = (&m.a[k..k + (b - a) as usize], self.alfa);
                let riga = self.riga(a, b, v);
                if alfa { componi(riga, c, k) } else { tingi(riga, c, k) }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn immagine(&mut self, q: &Angolo, b: &Bitmap, r: Rect, come: Come, opaca: bool, op: u32, cl: &Rect) {
        let fila = |b: &Bitmap, y: i32| (y * b.w) as usize..((y + 1) * b.w) as usize;
        let come = if (b.w, b.h) == (r.w, r.h) { Come::Da(r.x, r.y) } else { come };
        if let Come::Da(x0, y0) = come {
            return self.forma(q, &r, cl, |t, z, k| for y in z.y..z.b() {
                let s = &b.px[fila(b, y - y0)][(z.x - x0) as usize..][..z.w as usize];
                match k {
                    Copre::Tutto(k) => t.pixel((z.x, y), s, opaca, su255(k * op)),
                    _ => t.fatti((z.x, y), z.w, opaca, op, k, |o, i| o.copy_from_slice(&s[i..i + o.len()])),
                }
            });
        }
        if b.w == 1 {
            // Per stirare servono due pixel vicini.
            let b = Bitmap { w: 2, h: b.h, px: b.px.iter().flat_map(|p| [*p; 2]).collect::<Vec<_>>().into() };
            return self.immagine(q, &b, r, come, opaca, op, cl);
        }
        let dove = |i: i32, n: i32, d: i32| ((i * 2 + 1) as i64 * n as i64 * 128 / d.max(1) as i64) as i32 - 128;
        let passi = Passi::di(b.w, (cl.x..cl.r()).map(|x| dove(x - r.x, b.w, r.w)));
        self.forma(q, &r, cl, |t, z, k| for y in z.y..z.b() {
            let (j, ty) = vicini(dove(y - r.y, b.h, r.h), b.h.max(2));
            let (s, u) = (&b.px[fila(b, j as i32)], &b.px[fila(b, (j as i32 + 1).min(b.h - 1))]);
            t.fatti((z.x, y), z.w, opaca, op, k, |o, i| passi.tira(o, (z.x - cl.x) as usize + i, s, u, ty));
        });
    }
}

/// Ciò che sta sotto un vetro, ridotto a celle di `f` pixel e sfocato: la prima inizia in (`x`, `y`).
#[derive(Clone, Default)]
pub(crate) struct Griglia {
    pub x: i32,
    pub y: i32,
    pub f: i32,
    pub w: i32,
    pub h: i32,
    /// Vuoto finché non li ridà la scheda video che le ha fatte.
    pub px: Vec<u32>,
}

impl Griglia {
    /// I pixel che si guardano per il vetro che si vede in `cl`.
    pub fn guarda(cl: &Rect, f: i32) -> Rect {
        Rect::new(cl.x - f, cl.y - f, cl.w + 4 * f, cl.h + 4 * f)
    }

    /// Le celle per il vetro che si vede in `cl`, con un margine di una; i pixel dopo.
    pub fn vuota(cl: Rect, f: i32) -> Griglia {
        Griglia { x: cl.x - f, y: cl.y - f, f, w: (cl.w + 2 * f) / f + 2, h: (cl.h + 2 * f) / f + 2, ..Griglia::default() }
    }

    /// Per il vetro che si vede in `cl`, dai pixel `buf` di uno schermo `lw`×`lh`.
    pub fn di(cl: Rect, f: i32, passate: u32, buf: &[u32], passo: usize, (lw, lh): (i32, i32)) -> Griglia {
        let g = Griglia::vuota(cl, f);
        let Griglia { x, y, w, h, .. } = g;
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
        Griglia { px, ..g }
    }
}
