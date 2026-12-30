//! L'elenco dei disegni di un fotogramma.
//!
//! Scrivendolo si sa già che cosa cambia. Lo schermo è diviso in tessere da 64 pixel, e ogni disegno lascia la sua impronta
//! in quelle che tocca; chi ne copre una per intero la fa ricominciare da capo, perché di ciò che sta sotto non importa più.
//! Una tessera con l'impronta di prima ha i pixel di prima. Le altre si dipingono, ognuna dall'ultimo disegno che la copre, a
//! fasce di 64 righe che i processori si dividono.
//!
//! Il vetro guarda i pixel sotto di sé: se non si sa già com'è quello che ha sotto, prima si dipinge fin lì, poi si sfoca, poi
//! si va avanti.
use crate::geom::{alpha, luma, trita, Color, Rect};
use crate::px::Bitmap;
use crate::raster::{estremi, path_mask, Mask, Seg};
use crate::tela::{Angoli, Come, Cosa, Disegno, Griglia, Scorte, Tela};
use alloc::collections::BTreeMap;
use alloc::{sync::Arc, vec, vec::Vec};
use core::ops::Range;
use core::sync::atomic::AtomicU32;
use hvideo::{Solo, Team};

/// Lato di una tessera, in potenza di due.
pub(crate) const LATO: i32 = 6;

/// Una tessera: l'impronta di ciò che si vede lì, e il primo disegno che serve.
#[derive(Clone, Copy)]
struct Tessera {
    h: u64,
    da: u32,
}

/// Quel che si sa di un'immagine finché i suoi pixel non cambiano: un'impronta ogni 64×64.
struct Foto {
    w: i32,
    pezzi: Vec<u64>,
    opaca: bool,
    giro: u32,
}

/// Un vetro: l'impronta di sé e di ciò che ha sotto, il suo disegno, dove si vede, che cosa guarda, e per ogni tessera che
/// guarda il primo disegno che serve.
pub(crate) struct Vetro {
    pub h: u64,
    i: u32,
    pub vede: Rect,
    guarda: Rect,
    pub f: i32,
    pub passate: u32,
    da: Vec<u32>,
}

#[derive(Default)]
pub struct Lista {
    pub(crate) w: i32,
    pub(crate) h: i32,
    /// Tessere per riga.
    pub(crate) tw: i32,
    pub(crate) d: Vec<Disegno>,
    pub(crate) s: Scorte,
    /// Le lettere già in una scritta.
    scritte: usize,
    tessere: Vec<Tessera>,
    /// Le impronte di ciò che c'è sullo schermo.
    pub(crate) prima: Vec<u64>,
    /// La scheda video che ha anche lei questo schermo, e le tessere che le mancano: le ha dipinte il processore.
    pub(crate) scheda: u32,
    pub(crate) mancano: Vec<bool>,
    pub(crate) vetri: Vec<Vetro>,
    pub(crate) vetri_prima: Vec<(u64, Arc<Griglia>)>,
    luci: Vec<(u64, u32)>,
    luci_prima: Vec<(u64, u32)>,
    /// I fogli con gli angoli messi via, dal più vecchio.
    aperti: Vec<(Rect, i32, u32)>,
    tracciati: BTreeMap<u64, (Arc<Mask>, u32)>,
    forme: Angoli,
    foto: BTreeMap<u64, Foto>,
    giro: u32,
}

/// Le tessere che `r` tocca, `tw` per riga: posto e rettangolo.
pub(crate) fn tessere(tw: i32, r: Rect) -> impl Iterator<Item = (usize, Rect)> {
    let lato = (1 << LATO) - 1;
    let (x, y) = (r.x >> LATO..(r.r() + lato) >> LATO, r.y >> LATO..(r.b() + lato) >> LATO);
    y.flat_map(move |j| x.clone().map(move |i| ((j * tw + i) as usize, Rect::new(i << LATO, j << LATO, 1 << LATO, 1 << LATO))))
}

/// `c` tocca uno dei quattro angoli di lato `k` di `r`?
pub(crate) fn angolo(c: &Rect, r: &Rect, k: i32) -> bool {
    k > 0 && (c.x < r.x + k || c.r() > r.r() - k) && (c.y < r.y + k || c.b() > r.b() - k)
}

/// Aggiunge `r` alle zone `v`: chi si tocca diventa un rettangolo solo.
pub fn unisci(v: &mut Vec<Rect>, mut r: Rect) {
    while let Some(k) = v.iter().position(|q| !q.inset(-1).intersect(&r).is_empty()) {
        r = r.union(&v.swap_remove(k));
    }
    if !r.is_empty() {
        v.push(r);
    }
}

/// Quale parte della tessera `q` è `c`.
fn parte(c: &Rect, q: &Rect) -> i32 {
    c.x - q.x | (c.y - q.y) << 8 | c.w << 16 | c.h << 24
}

/// Impronta e «e» di tutti i pixel di `r` in `b`: quattro file di pixel insieme, un prodotto per ogni coppia.
fn trita_px(b: &Bitmap, r: Rect) -> (u64, u32) {
    let (mut s, mut h, mut e) = ([1u64, 2, 3, 4], r.w as u64, u32::MAX);
    for y in r.y..r.b() {
        let (otto, resto) = b.px[(y * b.w + r.x) as usize..][..r.w as usize].as_chunks::<8>();
        for &x in resto {
            (h, e) = (trita(h, &[x as i32]), e & x);
        }
        for b in otto {
            for (k, s) in s.iter_mut().enumerate() {
                *s = (s.rotate_left(23) ^ (b[2 * k] as u64 | (b[2 * k + 1] as u64) << 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                e &= b[2 * k] & b[2 * k + 1];
            }
        }
    }
    (s.iter().fold(h, |h, s| trita(h, &[*s as i32, (*s >> 32) as i32])), e)
}

fn trita_64(h: u64, v: u64) -> u64 {
    trita(h, &[v as i32, (v >> 32) as i32])
}

impl Foto {
    fn di(b: &Bitmap) -> Foto {
        let (w, mut e) = ((b.w + 63) >> LATO, u32::MAX);
        let tutta = Rect::new(0, 0, b.w, b.h);
        let pezzi = tessere(w, tutta).map(|(_, q)| {
            let (h, t) = trita_px(b, q.intersect(&tutta));
            e &= t;
            h
        });
        Foto { w, pezzi: pezzi.collect(), opaca: e >> 24 == 255, giro: 0 }
    }

    /// L'impronta dei pezzi che stanno in `r`.
    fn parte(&self, r: Rect) -> u64 {
        tessere(self.w, r).fold(9, |h, (i, _)| trita_64(h ^ i as u64, self.pezzi[i]))
    }
}

impl Cosa {
    fn invisibile(&self) -> bool {
        match self {
            Cosa::Piena { c, .. } => alpha(c[0] | c[1]) == 0,
            Cosa::Filo { c, .. } | Cosa::Ombra { c, .. } | Cosa::Segmento { c, .. } | Cosa::Maschera { c, .. } | Cosa::Scritta { c, .. } => alpha(*c) == 0,
            Cosa::Prendi { rad, .. } | Cosa::Rendi { rad, .. } => *rad <= 0,
            _ => false,
        }
    }

    /// Dove copre del tutto ciò che c'è sotto: il rettangolo e il raggio degli angoli.
    pub(crate) fn copre(&self) -> Option<(Rect, i32)> {
        match *self {
            Cosa::Piena { r, rad, c } if alpha(c[0] & c[1]) == 255 => Some((r, rad)),
            Cosa::Immagine { r, rad, opaca: true, .. } | Cosa::Film { r, rad, .. } | Cosa::Vetro { r, rad, .. } => Some((r, rad)),
            _ => None,
        }
    }

    /// Può cambiare qualche pixel di `c`, che sta nella sua area?
    pub(crate) fn tocca(&self, c: &Rect) -> bool {
        let dentro = |r: &Rect| c.x >= r.x && c.y >= r.y && c.r() <= r.r() && c.b() <= r.b();
        match *self {
            Cosa::Filo { r, rad, w, .. } => {
                let i = r.inset(w);
                !dentro(&i) || angolo(c, &i, rad - w)
            }
            Cosa::Ombra { buco, .. } => !dentro(&buco),
            Cosa::Rendi { r, rad, .. } => angolo(c, &r, rad),
            Cosa::Prendi { .. } => false,
            _ => true,
        }
    }

    /// Che cosa decide i suoi pixel, oltre all'opacità: vicino agli angoli, e altrove.
    fn impronta(&self) -> (u64, u64) {
        let q = |n: i32, r: &Rect, v: &[i32]| trita(trita(n as u64, &[r.x, r.y, r.w, r.h]), v);
        let una = |h| (h, h);
        match *self {
            // Un colore solo: lontano dagli angoli conta solo quale parte della tessera copre.
            Cosa::Piena { r, rad, c: [a, b] } if a == b => (q(1, &r, &[rad, a as i32]), trita(1, &[a as i32])),
            Cosa::Piena { r, rad, c: [a, b] } => una(q(2, &r, &[rad, a as i32, b as i32])),
            Cosa::Filo { r, rad, w, c } => una(q(3, &r, &[rad, w, c as i32])),
            Cosa::Ombra { r, rad, b, buco, c } => una(q(4, &r, &[rad, b, buco.x, buco.y, buco.w, buco.h, c as i32])),
            Cosa::Segmento { a, d, rag, c } => una(trita(5, &[a.0, a.1, d.0, d.1, rag, c as i32])),
            Cosa::Maschera { ref m, x, y, c } => una(trita_64(trita(6, &[x, y, c as i32]), m.id)),
            // Una finestra su un'immagine ferma: aprendosi non cambia ciò che già si vedeva.
            Cosa::Immagine { r, rad, come: Come::Da(x, y), .. } => (q(7, &r, &[rad, x, y]), trita(7, &[x, y])),
            // Anche il contenuto: un grafico ridisegnato sta dove stava, con le stesse misure.
            Cosa::Immagine { ref b, r, rad, .. } => una(trita_64(q(8, &r, &[rad, b.w, b.h]), b.px.ver())),
            // Ogni fotogramma ha un numero suo: guardarne i campioni per risparmiare qualche tessera costa di più.
            Cosa::Film { ref f, r, rad } => una(trita_64(q(11, &r, &[rad, f.w, f.h, f.passo, f.bt709 as i32, f.pieni as i32]), f.px.ver())),
            Cosa::Vetro { r, rad, tinta, f, passate, .. } => una(q(9, &r, &[rad, tinta as i32, f, passate as i32])),
            Cosa::Rendi { r, rad, .. } => una(q(10, &r, &[rad])),
            Cosa::Prendi { .. } | Cosa::Scritta { .. } => una(0),
        }
    }
}

impl Lista {
    /// Comincia un fotogramma di `w`×`h` pixel, che si dipingerà sopra quello di prima (con altre misure, da capo).
    pub fn comincia(&mut self, w: i32, h: i32) {
        if (w, h) != (self.w, self.h) {
            self.prima.clear();
        }
        (self.w, self.h, self.tw) = (w, h, (w + 63) >> LATO);
        self.vuota();
        self.tessere.clear();
        self.tessere.resize((self.tw * ((h + 63) >> LATO)) as usize, Tessera { h: 0, da: 0 });
        // Sotto a tutto c'è il nero: chi copre lo toglie.
        self.metti(Rect::new(0, 0, w, h), 255, Cosa::Piena { r: Rect::new(0, 0, w, h), rad: 0, c: [0xFF00_0000; 2] });
    }

    /// Larghezza e altezza del fotogramma.
    pub fn misure(&self) -> (i32, i32) {
        (self.w, self.h)
    }

    /// Chi tiene le immagini dell'elenco se le ritrova sue.
    fn vuota(&mut self) {
        self.d.clear();
        self.s.lettere.clear();
        self.s.angoli.clear();
        self.s.vetri.clear();
        self.vetri.clear();
        self.aperti.clear();
        self.scritte = 0;
    }

    /// Un disegno, la parte che cade in `clip` (dentro lo schermo), con opacità `op`.
    pub fn metti(&mut self, clip: Rect, op: u32, mut cosa: Cosa) {
        if let Cosa::Immagine { ref b, r, ref mut come, .. } = cosa {
            if *come == Come::Stira && (b.w, b.h) == (r.w, r.h) {
                *come = Come::Da(r.x, r.y);
            }
        }
        let area = cosa.area().intersect(&clip);
        if area.is_empty() || op == 0 || cosa.invisibile() {
            return;
        }
        let i = self.d.len() as u32;
        let (mut agli, mut altrove) = cosa.impronta();
        // Pixel per pixel, in ogni tessera contano solo i suoi: così un video in una pagina non fa ridipingere la pagina.
        let mut pezzi = None;
        match cosa {
            Cosa::Immagine { ref b, come, ref mut opaca, .. } => {
                let f = self.foto.entry(b.px.ver()).or_insert_with(|| Foto::di(b));
                (f.giro, *opaca) = (self.giro, f.opaca);
                match come {
                    Come::Da(x, y) => pezzi = Some((&*f, x, y)),
                    Come::Stira => (agli, altrove) = [agli; 2].map(|h| trita_64(h, f.parte(Rect::new(0, 0, b.w, b.h)))).into(),
                }
            }
            Cosa::Vetro { f, passate, ref mut n, .. } => {
                *n = self.vetri.len() as u32;
                let guarda = Griglia::guarda(&area, f).intersect(&Rect::new(0, 0, self.w, self.h));
                let sotto = || tessere(self.tw, guarda).map(|(k, _)| self.tessere[k]);
                let h = sotto().fold(trita(agli, &[area.x, area.y, area.w, area.h]), |h, t| trita_64(h, t.h));
                (agli, altrove) = (h, h);
                let g = self.vetri_prima.iter().find(|v| v.0 == h && !v.1.px.is_empty()).map(|v| v.1.clone());
                self.vetri.push(Vetro { h, i, vede: area, guarda, f, passate, da: if g.is_none() { sotto().map(|t| t.da).collect() } else { Vec::new() } });
                self.s.vetri.push(g);
            }
            _ => {}
        }
        let (schermo, copre) = (Rect::new(0, 0, self.w, self.h), cosa.copre().filter(|_| op == 255));
        for (k, q) in tessere(self.tw, area) {
            let c = area.intersect(&q);
            if !cosa.tocca(&c) {
                continue;
            }
            let bordo = match cosa {
                Cosa::Piena { r, rad, .. } | Cosa::Immagine { r, rad, .. } => angolo(&c, &r, rad),
                _ => true,
            };
            let mut h = trita(if bordo { agli } else { altrove }, &[op as i32]);
            if let Some((f, x, y)) = pezzi {
                h = trita_64(h, f.parte(c.offset(-x, -y)));
            }
            let t = &mut self.tessere[k];
            let sola = copre.is_some_and(|(r, rad)| c == q.intersect(&schermo) && !angolo(&c, &r, rad)) && !self.aperti.iter().any(|(r, rad, _)| angolo(&q, r, *rad));
            if sola {
                *t = Tessera { h, da: i };
            } else {
                t.h = trita_64(trita(t.h, &[parte(&c, &q)]), h);
            }
        }
        let q = self.forme.per(&mut cosa);
        self.d.push(Disegno { area, op, cosa, q });
    }

    /// In `r` c'è qualcosa che si dipinge altrove, con impronta `h`.
    pub fn segna(&mut self, r: Rect, h: u64) {
        let r = r.intersect(&Rect::new(0, 0, self.w, self.h));
        if !r.is_empty() {
            tessere(self.tw, r).for_each(|(k, q)| self.tessere[k].h = trita_64(trita(self.tessere[k].h, &[parte(&r.intersect(&q), &q)]), h));
        }
    }

    pub(crate) fn lettera(&mut self, m: Arc<Mask>, x: i32) {
        self.s.lettere.push((m, x));
    }

    /// Le lettere messe dopo l'ultima scritta, in una riga sola.
    pub(crate) fn scritta(&mut self, clip: Rect, op: u32, y: i32, base: i32, obliquo: i32, c: Color) {
        let da = core::mem::replace(&mut self.scritte, self.s.lettere.len());
        if op == 0 || alpha(c) == 0 {
            return;
        }
        // In ogni colonna di tessere contano solo le sue lettere.
        let seme = trita(op as u64, &[12, y, base, obliquo, c as i32]);
        let (mut area, mut col, mut h, mut alto) = (Rect::default(), 0..0, seme, Rect::default());
        let chiudi = |t: &mut [Tessera], tw: i32, col: &Range<i32>, alto: Rect, h: u64| {
            for j in alto.y >> LATO..(alto.b() + 63) >> LATO {
                t[(j * tw) as usize..][col.start as usize..col.end as usize].iter_mut().for_each(|t| t.h = trita_64(t.h, h));
            }
        };
        for (m, x) in &self.s.lettere[da..] {
            let intera = m.area(*x, y);
            let r = intera.intersect(&clip);
            if r.is_empty() {
                continue;
            }
            area = area.union(&r);
            let sua = r.x >> LATO..(r.r() + 63) >> LATO;
            if sua != col {
                chiudi(&mut self.tessere, self.tw, &col, alto, h);
                (col, h, alto) = (sua, seme, Rect::default());
            }
            (h, alto) = (trita_64(trita(h, &[*x]), m.id), alto.union(&r));
            if r != intera {
                h = trita(h, &[r.x, r.y, r.w, r.h]);
            }
        }
        if area.is_empty() {
            return;
        }
        chiudi(&mut self.tessere, self.tw, &col, alto, h);
        let n = (self.s.lettere.len() - da) as u32;
        self.d.push(Disegno { area, op, cosa: Cosa::Scritta { da: da as u32, n, y, base, obliquo, c }, q: None });
    }

    /// Un tracciato, trasformato in `x·sx + tx`, `y·sy + ty`. Le curve si fanno una volta e si tengono.
    pub fn tracciato(&mut self, clip: Rect, op: u32, segs: &[Seg], [sx, sy, tx, ty]: [f32; 4], c: Color) {
        let Some((x, y, w, h)) = estremi(segs, sx, sy, tx, ty) else { return };
        if Rect::new(x, y, w, h).intersect(&clip).is_empty() || op == 0 || alpha(c) == 0 {
            return;
        }
        let b = |v: f32| v.to_bits() as i32;
        let h = segs.iter().fold(trita(7, &[b(sx), b(sy), b(tx), b(ty)]), |h, s| match *s {
            Seg::M(x, y) => trita(h, &[1, b(x), b(y)]),
            Seg::L(x, y) => trita(h, &[2, b(x), b(y)]),
            Seg::Q(p, q, x, y) => trita(h, &[3, b(p), b(q), b(x), b(y)]),
            Seg::C(p, q, m, n, x, y) => trita(h, &[4, b(p), b(q), b(m), b(n), b(x), b(y)]),
            Seg::Z => trita(h, &[5]),
        });
        let t = self.tracciati.entry(h).or_insert_with(|| (Arc::new(path_mask(segs, sx, sy, tx, ty).unwrap_or_default()), 0));
        t.1 = self.giro;
        let m = t.0.clone();
        self.metti(clip, op, Cosa::Maschera { m, x: 0, y: 0, c });
    }

    /// Mette via i pixel sotto gli angoli di `r`: li rimette [`Lista::rendi`], che chiude l'ultimo aperto.
    pub(crate) fn prendi(&mut self, clip: Rect, r: Rect, rad: i32) {
        let da = self.s.angoli.len();
        self.s.angoli.resize_with(da + (4 * rad * rad) as usize, AtomicU32::default);
        self.metti(clip, 255, Cosa::Prendi { r, rad, da: da as u32 });
        self.aperti.push((r, rad, da as u32));
    }

    pub(crate) fn rendi(&mut self, clip: Rect) {
        if let Some((r, rad, da)) = self.aperti.pop() {
            self.metti(clip, 255, Cosa::Rendi { r, rad, da });
        }
    }

    /// La luce media (0..=255) di ciò che finora c'è in `r`, guardando un pixel ogni 4 per lato.
    pub(crate) fn luce(&mut self, r: Rect) -> Option<u32> {
        let r = r.intersect(&Rect::new(0, 0, self.w, self.h));
        if r.is_empty() {
            return None;
        }
        let sotto = || tessere(self.tw, r).map(|(k, _)| self.tessere[k]);
        let h = sotto().fold(trita(8, &[r.x, r.y, r.w, r.h]), |h, t| trita_64(h, t.h));
        let nota = self.luci.iter().chain(&self.luci_prima).find(|l| l.0 == h).map(|l| l.1);
        let l = nota.unwrap_or_else(|| {
            let da = sotto().map(|t| t.da).min().unwrap_or(0);
            let suoi: Vec<&Disegno> = self.d[da as usize..].iter().filter(|d| !d.area.intersect(&r).is_empty()).collect();
            let (mut riga, mut somma) = (vec![0; r.w as usize], 0);
            for y in (r.y..r.b()).step_by(4) {
                let mut t = Tela { buf: &mut riga, passo: r.w as usize, x: r.x, y, alfa: false };
                for d in &suoi {
                    let cl = d.area.intersect(&Rect::new(r.x, y, r.w, 1));
                    if !cl.is_empty() {
                        t.disegna(d, cl, &self.s);
                    }
                }
                somma += riga.iter().step_by(4).map(|&c| luma(c)).sum::<u32>();
            }
            somma / ((r.w + 3) / 4 * ((r.h + 3) / 4)) as u32
        });
        self.luci.push((h, l));
        Some(l)
    }

    /// Sullo schermo ha disegnato qualcun altro: la prossima volta si dipinge tutto.
    pub fn dimentica(&mut self) {
        self.prima.clear();
    }

    /// Le tessere diverse da ciò che c'è sullo schermo, e quelle che dice `anche`.
    pub(crate) fn sporche(&self, anche: impl Fn(usize) -> bool) -> Vec<bool> {
        let tutte = self.prima.len() != self.tessere.len();
        let mut v: Vec<bool> = self.tessere.iter().enumerate().map(|(k, t)| tutte || self.prima[k] != t.h || anche(k)).collect();
        // Per sfocare serve tutto ciò che un vetro guarda, dipinto da capo.
        while let Some(z) = self.vetri.iter().zip(&self.s.vetri).find(|(z, g)| {
            let mut guarda = tessere(self.tw, z.guarda);
            g.is_none() && tessere(self.tw, z.vede).any(|(k, _)| v[k]) && guarda.any(|(k, _)| !v[k])
        }) {
            tessere(self.tw, z.0.guarda).for_each(|(k, _)| v[k] = true);
        }
        v
    }

    /// I rettangoli da ridipingere, al massimo quattro, per chi dipinge da sé.
    pub fn zone(&mut self) -> Vec<Rect> {
        let z = self.unisci(&self.sporche(|_| false));
        self.fine();
        z
    }

    pub(crate) fn unisci(&self, sporche: &[bool]) -> Vec<Rect> {
        let mut v: Vec<Rect> = Vec::new();
        let tutto = Rect::new(0, 0, self.w, self.h);
        tessere(self.tw, tutto).filter(|(k, _)| sporche[*k]).for_each(|(_, q)| unisci(&mut v, q.intersect(&tutto)));
        while v.len() > 4 {
            let r = v.pop().unwrap_or_default();
            let cresce = |q: &Rect| (q.union(&r).w * q.union(&r).h) - q.w * q.h;
            if let Some(k) = (0..v.len()).min_by_key(|&k| cresce(&v[k])) {
                let r = r.union(&v.swap_remove(k));
                unisci(&mut v, r);
            }
        }
        v
    }

    /// I pezzi in cui si dipinge, in ordine: il vetro da sfocare prima (tranne che nel primo pezzo), quali disegni, e per ogni
    /// tessera il primo che le serve.
    pub(crate) fn pezzi(&self, sporche: &[bool]) -> Vec<(Option<usize>, Range<usize>, Vec<u32>)> {
        let mut serve: Vec<u32> = self.tessere.iter().zip(sporche).map(|(t, s)| if *s { t.da } else { u32::MAX }).collect();
        // Dall'ultimo al primo: ogni vetro da fare vuole pronte le sue tessere com'erano prima di lui.
        let (mut pezzi, mut fine) = (Vec::new(), self.d.len());
        for (n, v) in self.vetri.iter().enumerate().rev() {
            if self.s.vetri[n].is_none() && tessere(self.tw, v.vede).any(|(k, _)| sporche[k]) {
                pezzi.push((Some(n), v.i as usize..fine, serve.clone()));
                tessere(self.tw, v.guarda).zip(&v.da).for_each(|((k, _), da)| serve[k] = serve[k].min(*da));
                fine = v.i as usize;
            }
        }
        pezzi.push((None, 0..fine, serve));
        pezzi.reverse();
        pezzi
    }

    /// Porta `buf` (righe di `passo` pixel) dal fotogramma di prima a questo: ritorna le zone cambiate, al massimo quattro.
    pub fn dipingi(&mut self, buf: &mut [u32], passo: usize, team: &dyn Team) -> Vec<Rect> {
        let sporche = self.sporche(|_| false);
        self.mancano.iter_mut().zip(&sporche).for_each(|(m, s)| *m |= s);
        // Per poche tessere chiamare gli altri processori costa più che dipingerle.
        let team = if sporche.iter().filter(|s| **s).count() < 8 { &Solo } else { team };
        for (vetro, quali, serve) in self.pezzi(&sporche) {
            if let Some(n) = vetro {
                let v = &self.vetri[n];
                self.s.vetri[n] = Some(Arc::new(Griglia::di(v.vede, v.f, v.passate, buf, passo, (self.w, self.h))));
            }
            self.fasce(quali, &serve, buf, passo, team);
        }
        let zone = self.unisci(&sporche);
        self.fine();
        zone
    }

    /// I disegni `quali`, ognuno nelle tessere a cui serve.
    fn fasce(&self, quali: Range<usize>, serve: &[u32], buf: &mut [u32], passo: usize, team: &dyn Team) {
        struct Fette(*mut u32, usize);
        // SAFETY: ogni fascia ha righe sue.
        unsafe impl Sync for Fette {}
        let tw = self.tw as usize;
        assert!(passo >= self.w as usize && buf.len() >= (self.h as usize - 1) * passo + self.w as usize);
        let righe: Vec<usize> = (0..serve.len() / tw).filter(|j| serve[j * tw..][..tw].iter().any(|s| (*s as usize) < quali.end)).collect();
        let fette = Fette(buf.as_mut_ptr(), buf.len());
        team.each(righe.len(), &|n| {
            let (fette, j) = (&fette, righe[n]);
            let (y, serve) = ((j as i32) << LATO, &serve[j * tw..][..tw]);
            let (da, a) = (y as usize * passo, ((y as usize + 64) * passo).min(fette.1));
            // SAFETY: `da..a` sta in `buf` ed è solo di questa fascia.
            let buf = unsafe { core::slice::from_raw_parts_mut(fette.0.add(da), a - da) };
            let mut t = Tela { buf, passo, x: 0, y, alfa: false };
            let primo = serve.iter().min().map_or(0, |s| *s as usize).max(quali.start);
            for (i, d) in self.d[primo..quali.end].iter().enumerate() {
                if d.area.b() <= y || d.area.y >= y + 64 {
                    continue;
                }
                let (i, mut x, fine) = ((primo + i) as u32, d.area.x >> LATO, (d.area.r() + 63) >> LATO);
                // Le tessere vicine si dipingono insieme.
                while x < fine {
                    let da = x;
                    while x < fine && serve[x as usize] <= i {
                        x += 1;
                    }
                    if x > da {
                        t.disegna(d, d.area.intersect(&Rect::new(da << LATO, y, (x - da) << LATO, 64)), &self.s);
                    }
                    x += 1;
                }
            }
        });
    }

    /// Il fotogramma è sullo schermo: resta quel che serve al prossimo.
    pub(crate) fn fine(&mut self) {
        self.prima.clear();
        self.prima.extend(self.tessere.iter().map(|t| t.h));
        self.vetri_prima.clear();
        self.vetri_prima.extend(self.vetri.iter().zip(&mut self.s.vetri).filter_map(|(v, g)| Some((v.h, g.take()?))));
        self.luci_prima = core::mem::take(&mut self.luci);
        let giro = self.giro;
        self.foto.retain(|_, f| f.giro == giro);
        if self.tracciati.values().map(|t| t.0.a.len()).sum::<usize>() > 1 << 20 {
            self.tracciati.retain(|_, t| t.1 == giro);
        }
        self.giro = giro.wrapping_add(1);
        self.forme.fine();
        self.vuota();
    }
}
