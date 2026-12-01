//! Mascotte di HaikuOS: dieci personaggi originali disegnati con forme parametriche.
//! Ogni mascotte è un aspetto (`look`) preset: `actor ... look=fudino` e `npc ... look=lumi`
//! le usano subito in gioco, nei dialoghi, in battaglia e nell'editor.
//!
//! Stile comune: corpo tondo da "chibi", contorno a inchiostro (come un haiku scritto a pennello),
//! tre o quattro colori piatti, una sagoma che si riconosce anche a 16 px. Pose: fermo (respiro),
//! cammina e corre in 4 direzioni (4 fotogrammi), salta, esulta, ferito, guida un kart (da dietro
//! e di 3/4) e ritratto con 4 espressioni. Spazio di disegno come `art`: 32 unità di altezza,
//! piedi in (0, 0), y verso l'alto negativa; la vista di lato guarda a destra (sinistra = specchio).
//! Costo: una ventina di riempimenti per il contorno e altrettanti per il colore.

#![allow(clippy::too_many_arguments)]

use crate::art::{dk, lt};
use crate::model::{Dir, Project};
use core::f32::consts::PI;
use haiku_engine::raster::{cos, mix, sin, sqrt, Path, Surface};

const WHITE: u32 = 0xFFFFFF;

// ---------------------------------------------------------------- cast

/// Una mascotte: id del look, nome, ruolo, quattro colori (i primi tre si cambiano con `look`),
/// colore del contorno, scala, testa (centro y e raggio, per il ritratto), colore del kart.
#[derive(Clone, Copy, Debug)]
pub struct Mascotte {
    pub id: &'static str,
    pub nome: &'static str,
    pub ruolo: &'static str,
    pub colori: [u32; 4],
    pub ink: u32,
    pub scala: f32,
    pub testa: (f32, f32),
    pub kart: usize,
}

const fn m(id: &'static str, nome: &'static str, ruolo: &'static str, colori: [u32; 4], ink: u32, scala: f32, testa: (f32, f32), kart: usize) -> Mascotte {
    Mascotte { id, nome, ruolo, colori, ink, scala, testa, kart }
}

/// Il cast. Gli id sono stabili: le demo li usano come `look`.
pub const MASCOTTE: &[Mascotte] = &[
    m("fudino", "Fudino", "mascotte", [0xF7F0E1, 0x2A2533, 0xE2452F, 0x86B04A], 0x221E2C, 1.0, (-13.0, 12.5), 2),
    m("lumi", "Lumi", "spalla", [0xFFD84A, 0x2D3A6E, 0xD6EBFF, 0xFF8FA3], 0x1B2147, 0.9, (-17.0, 11.0), 0),
    m("origa", "Origa", "rivale", [0x4A4FB0, 0xF6EEDC, 0xF2A13A, 0x2C2F6E], 0x1C1D45, 1.0, (-19.0, 10.0), 0),
    m("sgorbio", "Re Sgorbio", "cattivo", [0x2E2045, 0xD23C8C, 0xF5D547, 0x6A4E9A], 0x0E0818, 1.25, (-16.0, 13.0), 1),
    m("tsubi", "Tsubi", "eroe veloce", [0x1D8A94, 0xFBF3E4, 0xFF6A4D, 0xF5B83D], 0x123A48, 1.0, (-13.0, 10.5), 2),
    m("bento", "Bento", "robottino", [0xC8323C, 0x2A2A33, 0xEDB84A, 0x5FE0F0], 0x1C1C24, 1.0, (-15.0, 11.0), 0),
    m("ginka", "Ginka", "cavaliera", [0x2E6B57, 0xEBB92A, 0xF3CBA5, 0x4B2C55], 0x1E1A28, 1.0, (-21.0, 9.5), 0),
    m("furu", "Furu", "saggio", [0x67B957, 0xE0902F, 0xF2EBC4, 0x6B3E26], 0x1E2A1C, 1.0, (-17.0, 10.5), 1),
    m("kaki", "Nonna Kaki", "bottegaia", [0xF07C2C, 0x4F8B3A, 0x8A6BB4, 0xE8C15A], 0x2A1A14, 0.95, (-12.0, 11.5), 2),
    m("tanpo", "Tanpo", "creatura", [0xFBFBF4, 0x7CC453, 0xF6CF3A, 0xD9DEEA], 0x23302A, 0.8, (-16.0, 10.5), 1),
];

/// Mascotte con id `id` (solo il preset).
pub fn get(id: &str) -> Option<&'static Mascotte> {
    MASCOTTE.iter().find(|m| m.id == id)
}

/// Mascotte dell'aspetto `look` (preset o aspetto del progetto basato su una mascotte) e i suoi
/// colori, con quelli dell'aspetto del progetto al posto dei primi tre se diversi da 0.
pub fn find(p: &Project, look: &str) -> Option<(&'static Mascotte, [u32; 4])> {
    let (base, over) = match crate::model::get(&p.looks, look) {
        Some(l) => (l.base.as_str(), l.colors),
        None => (look, [0; 3]),
    };
    let m = get(base)?;
    let mut c = m.colori;
    for i in 0..3 {
        if over[i] != 0 {
            c[i] = over[i];
        }
    }
    Some((m, c))
}

// ---------------------------------------------------------------- pose

/// Vista del kart: da dietro, o di 3/4 mentre curva.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kart {
    Retro,
    Sinistra,
    Destra,
}

/// Posa. `Cammina` e `Corre` hanno 4 fotogrammi (0..4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Posa {
    Fermo,
    Cammina(u8),
    Corre(u8),
    Salta,
    Esulta,
    Ferito,
    Kart(Kart),
}

/// Espressione del ritratto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Umore {
    Normale,
    Felice,
    Triste,
    Arrabbiato,
}

pub const UMORI: [(&str, Umore); 4] = [("normale", Umore::Normale), ("felice", Umore::Felice), ("triste", Umore::Triste), ("arrabbiato", Umore::Arrabbiato)];

/// Separa `"Nome:umore"` (usato da `say`) in nome ed espressione.
pub fn split_mood(who: &str) -> (&str, Umore) {
    if let Some((n, u)) = who.rsplit_once(':') {
        if let Some((_, m)) = UMORI.iter().find(|x| x.0 == u) {
            return (n, *m);
        }
    }
    (who, Umore::Normale)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum V {
    Front,
    Back,
    Side,
}

/// Fotogramma calcolato dalla posa: spostamenti in unità, condivisi da tutte le mascotte.
#[derive(Clone, Copy, Debug)]
struct Fr {
    v: V,
    /// Sollevamento di tutto il corpo (salto, < 0).
    lift: f32,
    /// Respiro e rimbalzo del busto (i piedi restano).
    bob: f32,
    /// Busto in avanti (corsa) o indietro (colpo).
    lean: f32,
    sx: f32,
    sy: f32,
    /// Piedi e mani: spostamenti dalla posizione di riposo. Di lato: 0 = lontano, 1 = vicino.
    f: [(f32, f32); 2],
    h: [(f32, f32); 2],
    mood: Umore,
    hurt: bool,
    t: f32,
    /// 0 fermo, 1 cammina, 2 corre: sciarpe, code e ciuffi.
    speed: f32,
    kart: Option<Kart>,
}

fn rig(posa: Posa, dir: Dir, t: f32) -> Fr {
    let v = match dir {
        Dir::Down => V::Front,
        Dir::Up => V::Back,
        _ => V::Side,
    };
    let mut f = Fr { v, lift: 0.0, bob: 0.0, lean: 0.0, sx: 1.0, sy: 1.0, f: [(0.0, 0.0); 2], h: [(0.0, 0.0); 2], mood: Umore::Normale, hurt: false, t, speed: 0.0, kart: None };
    let side = v == V::Side;
    match posa {
        Posa::Fermo => {
            let b = sin(t);
            f.bob = b * 0.35;
            f.sy = 1.0 - b * 0.012;
            f.sx = 1.0 + b * 0.01;
            f.h = [(0.0, b * 0.3), (0.0, b * 0.3)];
        }
        Posa::Cammina(n) | Posa::Corre(n) => {
            let run = matches!(posa, Posa::Corre(_));
            let a = (n % 4) as f32 * PI / 2.0;
            let (s, u) = (cos(a), sin(a));
            let (st, up, sw) = if run { (5.0, 3.2, 3.6) } else { (3.0, 1.6, 2.0) };
            f.speed = if run { 2.0 } else { 1.0 };
            f.bob = -(u.abs()) * if run { 1.6 } else { 0.8 };
            if side {
                f.f = [(st * s, -up * u.max(0.0)), (-st * s, -up * (-u).max(0.0))];
                f.h = [(-sw * s, if run { -1.2 } else { 0.0 }), (sw * s, if run { -1.2 } else { 0.0 })];
                if run {
                    f.lean = 1.6;
                    f.sx = 1.04;
                    f.sy = 0.97;
                }
            } else {
                f.f = [(0.0, -up * s.max(0.0)), (0.0, -up * (-s).max(0.0))];
                f.h = [(if run { -0.8 } else { 0.0 }, sw * 0.5 * s - if run { 1.0 } else { 0.0 }), (if run { 0.8 } else { 0.0 }, -sw * 0.5 * s - if run { 1.0 } else { 0.0 })];
                f.bob = -s.abs() * if run { 1.4 } else { 0.7 };
            }
        }
        Posa::Salta => {
            f.lift = -7.0;
            f.f = [(-1.0, -2.6), (1.0, -2.0)];
            f.h = if side { [(-3.0, -7.0), (2.0, -9.0)] } else { [(-1.0, -9.0), (1.5, -4.0)] };
            f.sx = 0.93;
            f.sy = 1.08;
            f.speed = 1.0;
        }
        Posa::Esulta => {
            let j = sin(t * 2.0).abs();
            f.lift = -3.2 * j;
            f.sy = 1.0 + 0.05 * j;
            f.sx = 1.0 - 0.04 * j;
            let w = sin(t * 4.0) * 0.8;
            f.h = [(-2.5 + w, -10.5), (2.5 - w, -10.5)];
            f.f = [(0.0, -1.2 * j), (0.0, -1.2 * j)];
            f.mood = Umore::Felice;
        }
        Posa::Ferito => {
            f.hurt = true;
            f.lean = -1.6 + sin(t * 9.0) * 0.4;
            f.sx = 1.09;
            f.sy = 0.91;
            f.bob = 0.6;
            f.h = [(-3.0, -3.5), (3.0, -2.5)];
            f.f = [(-0.6, 0.0), (0.6, -0.8)];
        }
        Posa::Kart(k) => {
            f.v = if k == Kart::Retro { V::Back } else { V::Side };
            f.lift = -4.5;
            f.kart = Some(k);
            f.speed = 2.0;
            f.bob = sin(t * 3.0) * 0.25;
            f.h = if k == Kart::Retro { [(1.5, 0.5), (-1.5, 0.5)] } else { [(2.5, 1.0), (2.5, 1.0)] };
        }
    }
    f
}

// ---------------------------------------------------------------- penna

/// Superficie ritagliata a [x0, x1) × [y0, y1).
struct Clip<'a, S: Surface + ?Sized> {
    s: &'a mut S,
    r: [i32; 4],
}

impl<S: Surface + ?Sized> Surface for Clip<'_, S> {
    fn width(&self) -> i32 {
        self.r[2]
    }
    fn height(&self) -> i32 {
        self.r[3]
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        if x >= self.r[0] && y >= self.r[1] && x < self.r[2] && y < self.r[3] {
            self.s.blend(x, y, rgb, a);
        }
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(self.r[0]), y.max(self.r[1]));
        let (x1, y1) = ((x + w).min(self.r[2]), (y + h).min(self.r[3]));
        if x1 > x0 && y1 > y0 {
            self.s.fill_rect(x0, y0, x1 - x0, y1 - y0, rgb);
        }
    }
}

/// Penna in unità: origine, scala per asse (x negativa = specchio), contorno. Nel passo del
/// contorno (`sil`) ogni forma piena si allarga di `o` unità e si riempie col colore `ink`;
/// nel passo del colore si riempie col suo colore. Le forme semitrasparenti e i dettagli si
/// disegnano solo nel passo del colore (`det`).
struct Pen<'a, S: Surface + ?Sized> {
    s: &'a mut S,
    p: Path,
    ox: f32,
    oy: f32,
    kx: f32,
    ky: f32,
    sil: bool,
    o: f32,
    ink: u32,
    clip: [i32; 4],
    /// Piccolo (< 28 px): occhi più grandi, niente dettagli fini.
    small: bool,
    /// Colore di archi e sopracciglia degli occhi (0 = quello della pupilla).
    eline: u32,
}

impl<'a, S: Surface + ?Sized> Pen<'a, S> {
    fn new(s: &'a mut S) -> Self {
        let clip = [0, 0, s.width(), s.height()];
        Pen { s, p: Path::new(), ox: 0.0, oy: 0.0, kx: 1.0, ky: 1.0, sil: false, o: 0.0, ink: 0, clip, small: false, eline: 0 }
    }
    fn k(&self) -> f32 {
        self.kx.abs().min(self.ky.abs())
    }
    fn x(&self, x: f32) -> f32 {
        self.ox + x * self.kx
    }
    fn y(&self, y: f32) -> f32 {
        self.oy + y * self.ky
    }
    fn grow(&self) -> f32 {
        if self.sil {
            self.o
        } else {
            0.0
        }
    }
    /// Dettagli (solo nel passo del colore).
    fn det(&self) -> bool {
        !self.sil
    }
    /// Dettagli fini (non a misure piccole).
    fn fine(&self) -> bool {
        !self.sil && !self.small
    }
    /// Segmenti per curva, secondo la scala.
    fn seg(&self) -> usize {
        (2.0 + self.k() * 1.2).clamp(3.0, 14.0) as usize
    }
    fn e(&mut self, cx: f32, cy: f32, rx: f32, ry: f32) {
        let o = self.grow();
        let (x, y, rx, ry) = (self.x(cx), self.y(cy), (rx + o) * self.kx.abs(), (ry + o) * self.ky.abs());
        self.p.ellipse(x, y, rx, ry, false);
    }
    fn r(&mut self, x: f32, y: f32, w: f32, h: f32, rad: f32) {
        let o = self.grow();
        let (a, b) = (self.x(x - o), self.x(x + w + o));
        let (c, d) = (self.y(y - o), self.y(y + h + o));
        let k = self.k();
        self.p.round_rect(a.min(b), c.min(d), (b - a).abs(), (d - c).abs(), (rad + o) * k, false);
    }
    fn sg(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32) {
        let o = self.grow();
        let k = self.k();
        let (a, b, c, d) = (self.x(x0), self.y(y0), self.x(x1), self.y(y1));
        self.p.segment(a, b, c, d, (w + 2.0 * o) * k);
    }
    fn pl(&mut self, pts: &[(f32, f32)], w: f32) {
        for i in 1..pts.len() {
            self.sg(pts[i - 1].0, pts[i - 1].1, pts[i].0, pts[i].1, w);
        }
    }
    /// Poligono; nel contorno i vertici si spostano in fuori lungo le normali.
    fn pg(&mut self, pts: &[(f32, f32)]) {
        let n = pts.len().min(64);
        if n < 3 {
            return;
        }
        let mut b = [(0f32, 0f32); 64];
        for i in 0..n {
            b[i] = (self.x(pts[i].0), self.y(pts[i].1));
        }
        if self.sil {
            let d = self.o * self.k();
            let mut a = 0.0;
            for i in 0..n {
                let (p, q) = (b[i], b[(i + 1) % n]);
                a += p.0 * q.1 - q.0 * p.1;
            }
            let sgn = if a > 0.0 { 1.0 } else { -1.0 };
            let src = b;
            let nrm = |p: (f32, f32), q: (f32, f32)| {
                let (dx, dy) = (q.0 - p.0, q.1 - p.1);
                let l = sqrt(dx * dx + dy * dy).max(1e-4);
                (dy / l * sgn, -dx / l * sgn)
            };
            for i in 0..n {
                let (p0, p1, p2) = (src[(i + n - 1) % n], src[i], src[(i + 1) % n]);
                let (n1, n2) = (nrm(p0, p1), nrm(p1, p2));
                let (mx, my) = (n1.0 + n2.0, n1.1 + n2.1);
                let l = sqrt(mx * mx + my * my).max(1e-4);
                let (mx, my) = (mx / l, my / l);
                let c = (mx * n1.0 + my * n1.1).max(0.4);
                b[i] = (p1.0 + mx * d / c, p1.1 + my * d / c);
            }
        }
        self.p.polygon(&b[..n], false);
    }
    fn fill(&mut self, rgb: u32, a: u8) {
        let mut c = Clip { s: &mut *self.s, r: self.clip };
        self.p.fill(&mut c, rgb, a);
        self.p.clear();
    }
    /// Riempie le forme accumulate: col colore, o col contorno nel passo `sil`.
    fn go(&mut self, rgb: u32) {
        let c = if self.sil { self.ink } else { rgb };
        self.fill(c, 255);
    }
    /// Riempimento semitrasparente: solo nel passo del colore.
    fn ga(&mut self, rgb: u32, a: u8) {
        if self.sil {
            self.p.clear();
        } else {
            self.fill(rgb, a);
        }
    }
    /// Busto: rimbalzo, inclinazione e schiacciamento (dopo i piedi).
    fn up(&mut self, f: &Fr) {
        self.oy += f.bob * self.ky;
        self.ox += f.lean * self.kx;
        self.kx *= f.sx;
        self.ky *= f.sy;
    }
}

/// Curve di Bézier appiattite in una spezzata (per `pg`).
struct Bz {
    p: [(f32, f32); 64],
    n: usize,
    seg: usize,
}

impl Bz {
    fn new(seg: usize, x: f32, y: f32) -> Bz {
        let mut b = Bz { p: [(0.0, 0.0); 64], n: 1, seg };
        b.p[0] = (x, y);
        b
    }
    fn ln(&mut self, x: f32, y: f32) {
        if self.n < 64 {
            self.p[self.n] = (x, y);
            self.n += 1;
        }
    }
    fn qu(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let p0 = self.p[self.n - 1];
        for i in 1..=self.seg {
            let t = i as f32 / self.seg as f32;
            let u = 1.0 - t;
            self.ln(u * u * p0.0 + 2.0 * u * t * cx + t * t * x, u * u * p0.1 + 2.0 * u * t * cy + t * t * y);
        }
    }
    fn cu(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let p0 = self.p[self.n - 1];
        for i in 1..=self.seg {
            let t = i as f32 / self.seg as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.ln(a * p0.0 + b * ax + c * bx + d * x, a * p0.1 + b * ay + c * by + d * y);
        }
    }
    fn pts(&self) -> &[(f32, f32)] {
        &self.p[..self.n]
    }
}

// ---------------------------------------------------------------- parti comuni

/// Piedi: di fronte e da dietro a ±`fx`, di lato uno dietro l'altro (il lontano più scuro).
fn feet<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, fx: f32, rx: f32, ry: f32, col: u32) {
    if f.v == V::Side {
        g.e(f.f[0].0 - 0.8, -ry + f.f[0].1, rx, ry);
        g.go(dk(col, 45));
        g.e(f.f[1].0 + 0.6, -ry + f.f[1].1, rx, ry);
        g.go(col);
    } else {
        g.e(-fx + f.f[0].0, -ry + f.f[0].1, rx, ry);
        g.e(fx + f.f[1].0, -ry + f.f[1].1, rx, ry);
        g.go(col);
    }
}

/// Braccio `i` dalla spalla alla mano (riposo + spostamento della posa).
fn arm<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, i: usize, sh: (f32, f32), rest: (f32, f32), w: f32, col: u32, hr: f32, hand: u32) {
    let (hx, hy) = (rest.0 + f.h[i].0, rest.1 + f.h[i].1);
    g.sg(sh.0, sh.1, hx, hy, w);
    if hand == col {
        g.e(hx, hy, hr, hr);
        g.go(col);
    } else {
        g.go(col);
        g.e(hx, hy, hr, hr);
        g.go(hand);
    }
}

/// Le due braccia secondo la vista: di fronte e da dietro a ±x, di lato lontano (più scuro) e vicino.
/// `near` = false disegna il braccio lontano (prima del corpo), true quelli davanti.
fn arms<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, near: bool, sh: (f32, f32), rest: (f32, f32), w: f32, col: u32, hr: f32, hand: u32) {
    match (f.v, near) {
        (V::Side, false) => arm(g, f, 0, (sh.0 * 0.15 - 1.0, sh.1), (rest.0 * 0.15 - 2.0, rest.1), w, dk(col, 40), hr, dk(hand, 40)),
        (V::Side, true) => arm(g, f, 1, (sh.0 * 0.15, sh.1), (rest.0 * 0.15 + 1.0, rest.1), w, col, hr, hand),
        (_, true) => {
            arm(g, f, 0, (-sh.0, sh.1), (-rest.0, rest.1), w, col, hr, hand);
            arm(g, f, 1, sh, rest, w, col, hr, hand);
        }
        _ => {}
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Eye {
    /// Tondo nero con riflesso.
    Tondo,
    /// A mandorla (volpe).
    Furbo,
    /// Luce a schermo (robot).
    Led,
}

/// Occhi in `pts` con espressione; `sclera` ≠ 0 disegna il bianco dietro. Le sopracciglia
/// compaiono per triste e arrabbiato.
fn eyes<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, pts: &[(f32, f32)], r: f32, col: u32, st: Eye, sclera: u32, mood: Umore) {
    if f.v == V::Back || !g.det() {
        return;
    }
    let r = if g.small { r * 1.25 } else { r };
    let lc = if g.eline != 0 { g.eline } else { col };
    let mid = pts.iter().map(|p| p.0).sum::<f32>() / pts.len() as f32;
    for (i, &(x, y)) in pts.iter().enumerate() {
        // Verso il naso: +1 se il naso è a destra dell'occhio.
        let inn = if pts.len() == 1 || x < mid { 1.0 } else { -1.0 };
        if f.hurt {
            let s = if pts.len() == 1 {
                -1.0
            } else if i == 0 {
                1.0
            } else {
                -1.0
            };
            g.pl(&[(x - s * r, y - r), (x + s * r * 0.8, y), (x - s * r, y + r)], r * 0.7);
            g.go(lc);
            continue;
        }
        if mood == Umore::Felice {
            g.pl(&[(x - r * 1.05, y + r * 0.45), (x, y - r * 0.75), (x + r * 1.05, y + r * 0.45)], r * 0.7);
            g.go(lc);
            continue;
        }
        if sclera != 0 {
            g.e(x, y, r * 1.45, r * 1.55);
            g.go(sclera);
        }
        match st {
            Eye::Tondo => {
                let px = if pts.len() == 1 { 0.3 * r } else { 0.0 };
                g.e(x + px, y + if sclera != 0 { 0.2 * r } else { 0.0 }, r * 0.85, r * 1.15);
                g.go(col);
                if !g.small {
                    g.e(x + px - r * 0.3, y - r * 0.4, r * 0.32, r * 0.32);
                    g.go(WHITE);
                }
            }
            Eye::Furbo => {
                g.pg(&[(x - r * 1.2 * inn, y - r * 0.1), (x - r * 0.1 * inn, y - r * 0.95), (x + r * 1.15 * inn, y - r * 0.25), (x + r * 0.1 * inn, y + r * 0.7)]);
                g.go(col);
                if !g.small {
                    g.e(x + r * 0.15 * inn, y - r * 0.35, r * 0.28, r * 0.28);
                    g.go(WHITE);
                }
            }
            Eye::Led => {
                match mood {
                    Umore::Triste => g.r(x - r, y - r * 0.2, r * 2.0, r * 0.7, r * 0.3),
                    Umore::Arrabbiato => g.pg(&[(x - r * inn, y - r * 0.9), (x + r * inn, y - r * 0.1), (x + r * inn, y + r * 0.7), (x - r * inn, y + r * 0.7)]),
                    _ => g.r(x - r * 0.8, y - r, r * 1.6, r * 2.0, r * 0.7),
                }
                g.go(col);
            }
        }
        if st != Eye::Led && matches!(mood, Umore::Triste | Umore::Arrabbiato) {
            let (o, n) = if mood == Umore::Triste { (r * 0.4, -r * 0.6) } else { (-r * 0.5, r * 0.55) };
            let by = y - r * 1.9;
            g.sg(x - inn * r * 1.2, by + o, x + inn * r * 1.0, by + n, r * 0.55);
            g.go(lc);
            if mood == Umore::Triste && !g.small {
                g.e(x - inn * r * 0.9, y + r * 1.8, r * 0.38, r * 0.55);
                g.go(0x7CC8F5);
            }
        }
    }
}

/// Bocca larga `w` in (x, y): sorriso, aperta (felice), giù (triste), digrignata (arrabbiato).
fn mouth<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, x: f32, y: f32, w: f32, col: u32, mood: Umore) {
    if f.v == V::Back || !g.det() {
        return;
    }
    let w = if f.v == V::Side { w * 0.6 } else { w };
    if f.hurt {
        g.e(x, y + w * 0.15, w * 0.32, w * 0.4);
        g.go(col);
        return;
    }
    match mood {
        Umore::Felice => {
            let mut b = Bz::new(g.seg(), x - w * 0.55, y - w * 0.1);
            b.qu(x, y + w * 0.95, x + w * 0.55, y - w * 0.1);
            g.pg(b.pts());
            g.go(col);
            if !g.small {
                g.e(x, y + w * 0.35, w * 0.25, w * 0.13);
                g.go(0xF07A8A);
            }
        }
        Umore::Triste => {
            g.pl(&[(x - w * 0.45, y + w * 0.3), (x, y), (x + w * 0.45, y + w * 0.3)], w * 0.22);
            g.go(col);
        }
        Umore::Arrabbiato => {
            g.r(x - w * 0.45, y - w * 0.05, w * 0.9, w * 0.38, w * 0.12);
            g.go(col);
            if !g.small {
                g.r(x - w * 0.35, y + w * 0.04, w * 0.7, w * 0.12, 0.0);
                g.go(WHITE);
            }
        }
        Umore::Normale => {
            g.pl(&[(x - w * 0.45, y), (x, y + w * 0.32), (x + w * 0.45, y)], w * 0.22);
            g.go(col);
        }
    }
}

/// Punti degli occhi secondo la vista: di fronte (cx ± dx, y), di lato uno solo in avanti.
fn eye_pts(f: &Fr, dx: f32, y: f32, side_x: f32) -> ([(f32, f32); 2], usize) {
    match f.v {
        V::Side => ([(side_x, y), (0.0, 0.0)], 1),
        _ => ([(-dx, y), (dx, y)], 2),
    }
}

/// Guance: due ovali (di lato uno).
fn cheeks<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, dx: f32, y: f32, side_x: f32, r: f32, col: u32, a: u8) {
    if f.v == V::Back || !g.det() {
        return;
    }
    if f.v == V::Side {
        g.e(side_x, y, r * 0.8, r * 0.6);
    } else {
        g.e(-dx, y, r, r * 0.62);
        g.e(dx, y, r, r * 0.62);
    }
    g.ga(col, a);
}

// ---------------------------------------------------------------- kart

/// Kart: `layer` 0 dietro al pilota, 1 davanti. Di 3/4 il muso guarda a destra.
fn kart<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, col: u32, layer: u8) {
    let tyre = 0x24232C;
    let hub = 0xB8BCC8;
    let roll = f.t * 12.0;
    let spin = |g: &mut Pen<S>, x: f32, y: f32, rx: f32, ry: f32| {
        g.e(x, y, rx, ry);
        g.go(tyre);
        if g.det() {
            g.e(x, y, rx * 0.45, ry * 0.45);
            g.go(hub);
            if !g.small {
                let a = roll;
                g.sg(x + cos(a) * rx * 0.75, y + sin(a) * ry * 0.75, x - cos(a) * rx * 0.75, y - sin(a) * ry * 0.75, rx * 0.18);
                g.ga(0x5A5A66, 200);
            }
        }
    };
    match (f.kart, layer) {
        (Some(Kart::Retro), 0) => {
            spin(g, -8.6, -6.0, 2.2, 2.5);
            spin(g, 8.6, -6.0, 2.2, 2.5);
            g.r(-7.5, -9.0, 15.0, 4.0, 1.5);
            g.go(dk(col, 50));
        }
        (Some(Kart::Retro), _) => {
            // Alettone, pannello posteriore, ruote grandi, scarichi.
            g.sg(-5.0, -11.5, -5.0, -8.0, 1.0);
            g.sg(5.0, -11.5, 5.0, -8.0, 1.0);
            g.go(dk(col, 90));
            g.r(-9.0, -13.2, 18.0, 2.4, 1.0);
            g.go(dk(col, 20));
            g.pg(&[(-9.5, -8.8), (9.5, -8.8), (10.5, -2.4), (-10.5, -2.4)]);
            g.go(col);
            g.r(-10.6, -3.4, 21.2, 2.4, 1.0);
            g.go(dk(col, 70));
            spin(g, -11.4, -3.6, 2.9, 3.6);
            spin(g, 11.4, -3.6, 2.9, 3.6);
            if g.det() {
                g.r(-8.4, -8.2, 16.8, 1.4, 0.6);
                g.ga(lt(col, 70), 160);
                for x in [-3.2f32, 3.2] {
                    g.e(x, -3.6, 1.3, 1.1);
                }
                g.go(0x6A6E7A);
                for x in [-3.2f32, 3.2] {
                    g.e(x, -3.6, 0.7, 0.55);
                }
                g.go(0x1A1A22);
                if !g.small {
                    // Sbuffi dello scarico.
                    let ph = (f.t * 4.0) % 1.0;
                    for (i, x) in [-3.6f32, 3.8].iter().enumerate() {
                        let q = (ph + i as f32 * 0.5) % 1.0;
                        g.e(x + (i as f32 - 0.5) * q * 3.0, -2.0 + q * 2.0, 1.0 + q * 1.6, 0.8 + q * 1.2);
                        g.ga(0xE8ECF2, (150.0 * (1.0 - q)) as u8);
                    }
                }
            }
        }
        (Some(_), 0) => {
            // 3/4: ruote lontane, fianco e retro.
            spin(g, 7.6, -5.2, 1.8, 2.4);
            spin(g, -6.0, -5.6, 2.0, 2.8);
            g.pg(&[(-11.0, -9.4), (-4.0, -10.2), (9.0, -8.4), (13.0, -5.6), (12.0, -2.8), (-11.0, -2.2)]);
            g.go(dk(col, 40));
        }
        (Some(_), _) => {
            g.pg(&[(-11.4, -8.8), (-4.6, -7.0), (11.0, -6.4), (13.4, -4.4), (12.6, -2.2), (-11.4, -1.6)]);
            g.go(col);
            g.pg(&[(-11.6, -9.4), (-6.0, -9.0), (-6.0, -2.0), (-11.6, -1.6)]);
            g.go(dk(col, 30));
            g.r(-12.6, -12.4, 6.4, 1.8, 0.8);
            g.go(dk(col, 20));
            g.sg(-9.4, -11.0, -9.4, -9.0, 0.9);
            g.go(dk(col, 90));
            spin(g, -5.0, -3.2, 2.6, 3.4);
            spin(g, 9.2, -2.8, 2.2, 2.9);
            if g.det() {
                g.pg(&[(-4.0, -6.6), (10.6, -6.0), (11.0, -5.2), (-4.0, -5.6)]);
                g.ga(lt(col, 70), 170);
                g.e(-11.0, -4.0, 1.1, 1.0);
                g.go(0x6A6E7A);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- personaggi

/// Fudino: creaturina di carta di riso con un ciuffo-pennello d'inchiostro, fascetta di bambù e
/// guance-timbro rosse. Scrive haiku dove passa.
fn fudino<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (paper, ink, red, bamboo) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    feet(g, f, 3.6, 2.7, 1.6, ink);
    g.up(f);
    arms(g, f, false, (7.0, -10.0), (10.2, -6.8), 3.0, paper, 1.8, paper);
    // Ciuffo-pennello: di lato e in corsa piega all'indietro.
    let sway = sin(f.t * 1.3) * 0.8;
    let tip = if side { -4.0 - f.speed * 1.5 + sway } else { 2.6 + sway } - if f.hurt { 2.0 } else { 0.0 };
    let tipy = -32.0 + f.speed * 0.8;
    let mut b = Bz::new(g.seg(), -5.4, -18.0);
    b.cu(-7.0, -23.5, tip - 3.4, tipy + 3.6, tip, tipy);
    b.cu(tip + 1.4, tipy + 4.6, 6.6, -23.0, 5.4, -18.0);
    g.pg(b.pts());
    g.go(ink);
    g.e(0.0, -10.4, 9.7, 9.1);
    g.go(paper);
    g.r(-5.8, -20.6, 11.6, 3.0, 1.3);
    g.go(bamboo);
    arms(g, f, true, (7.0, -10.0), (10.2, -6.8), 3.0, paper, 1.8, paper);
    if !g.det() {
        return;
    }
    if g.fine() {
        g.e(-4.0, -14.6, 3.0, 2.0);
        g.ga(WHITE, 120);
        g.r(-5.8, -19.4, 11.6, 0.7, 0.3);
        g.ga(dk(bamboo, 60), 200);
        let mut s = Bz::new(g.seg(), -2.6, -21.0);
        s.qu(-3.4, -25.0, tip * 0.7 - 0.6, tipy + 4.0);
        s.qu(-2.0, -25.0, -1.4, -21.0);
        g.pg(s.pts());
        g.ga(lt(ink, 60), 150);
    }
    match f.v {
        V::Back => {
            // Timbro rosso sulla schiena: la firma dell'autore.
            g.r(-2.2, -11.0, 4.4, 4.4, 0.6);
            g.go(red);
            if g.fine() {
                g.r(-1.2, -10.0, 2.4, 0.6, 0.2);
                g.r(-0.3, -10.0, 0.6, 2.4, 0.2);
                g.go(paper);
            }
        }
        _ => {
            let (e, n) = eye_pts(f, 3.3, -11.2, 5.4);
            eyes(g, f, &e[..n], 1.35, ink, Eye::Tondo, 0, f.mood);
            // Guance a timbro (quadratini rossi).
            let sq = |g: &mut Pen<S>, x: f32| g.r(x - 1.1, -9.2, 2.2, 1.8, 0.45);
            if side {
                sq(g, 6.6);
            } else {
                sq(g, -6.3);
                sq(g, 6.3);
            }
            g.go(red);
            mouth(g, f, if side { 8.2 } else { 0.0 }, -8.4, 2.4, ink, f.mood);
        }
    }
}

/// Lumi: lucciola-lanterna di carta, la pancia è un lampioncino acceso. Vola sempre.
fn lumi<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (glow, navy, wing, pink) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    let hov = if f.kart.is_some() { 0.0 } else { -4.0 + sin(f.t * 1.7) * 1.0 };
    g.oy += hov * g.ky;
    g.up(f);
    let flap = sin(f.t * 9.0 + 1.0);
    if g.det() && !g.small {
        g.e(0.0, -8.0, 10.5, 10.0);
        g.ga(glow, 40);
    }
    // Ali (dietro).
    let wy = -18.0 - flap * 1.2;
    if side {
        g.pg(&[(-1.0, -17.0), (-9.0, wy - 5.0), (-11.0, wy - 1.0), (-3.0, -14.5)]);
        g.go(dk(wing, 25));
    } else {
        for s in [-1.0f32, 1.0] {
            g.pg(&[(s * 2.0, -17.5), (s * 9.5, wy - 4.5), (s * 12.0, wy + 0.5), (s * 4.0, -14.0)]);
        }
        g.go(wing);
    }
    // Antenne.
    let ay = -27.0 + sin(f.t * 2.0) * 0.6;
    let (a0, a1) = if side { ((3.5, ay), (0.5, ay - 0.5)) } else { ((-4.4, ay), (4.4, ay)) };
    g.pl(&[(-1.6 + if side { 1.5 } else { 0.0 }, -21.5), (a0.0 * 0.6, -24.5), a0], 0.9);
    g.pl(&[(1.6 + if side { 1.5 } else { 0.0 }, -21.5), (a1.0 * 0.6, -24.5), a1], 0.9);
    g.go(navy);
    g.e(a0.0, a0.1, 1.5, 1.5);
    g.e(a1.0, a1.1, 1.5, 1.5);
    g.go(glow);
    // Lanterna (pancia) e testa.
    let (bx, hx) = if side { (-2.6, 1.8) } else { (0.0, 0.0) };
    g.e(bx, -7.4, 6.8, 6.4);
    g.go(glow);
    arms(g, f, false, (4.5, -13.0), (7.0, -10.0), 1.8, navy, 1.3, navy);
    g.e(hx, -15.6, 6.2, 5.6);
    g.go(navy);
    if side {
        g.pg(&[(-1.0, -18.0), (-9.0, wy - 3.5), (-10.0, wy + 1.5), (-2.0, -15.0)]);
        g.go(wing);
    }
    arms(g, f, true, (4.5, -13.0), (7.0, -10.0), 1.8, navy, 1.3, navy);
    if !g.det() {
        return;
    }
    if g.fine() {
        for y in [-9.6f32, -6.0] {
            g.r(bx - 5.6, y, 11.2, 0.7, 0.3);
        }
        g.ga(dk(glow, 60), 120);
        g.e(bx - 2.6, -10.2, 2.0, 1.4);
        g.ga(WHITE, 150);
        g.e(hx - 2.6, -18.0, 1.8, 1.1);
        g.ga(lt(navy, 60), 150);
    }
    if f.v != V::Back {
        let (e, n) = eye_pts(f, 2.6, -16.0, hx + 3.4);
        g.eline = wing;
        eyes(g, f, &e[..n], 1.2, navy, Eye::Tondo, WHITE, f.mood);
        g.eline = 0;
        cheeks(g, f, 4.2, -13.4, hx + 4.6, 1.2, pink, 220);
        mouth(g, f, if side { hx + 5.0 } else { 0.0 }, -13.4, 1.8, 0x141A3A, f.mood);
    }
}

/// Origa: volpe di origami in carta indaco, tutta angoli; coda piegata con la punta ambra.
fn origa<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (indigo, cream, amber, fold) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    feet(g, f, 2.8, 2.2, 1.4, fold);
    g.up(f);
    let wag = sin(f.t * 2.2) * 1.2 - f.speed * 1.0;
    // Coda: dietro, tranne da dietro dove è davanti.
    let tail = |g: &mut Pen<S>| {
        let (s, by) = if side { (-1.0, -6.0) } else { (1.0, -5.5) };
        let tx = if side { -13.0 - f.speed } else { 11.5 };
        g.pg(&[(s * 1.0, by), (tx * 0.6, by - 5.0 + wag * 0.3), (tx, -17.0 + wag), (tx * 0.55, -12.5)]);
        g.go(indigo);
        g.pg(&[(tx * 0.82, -13.6 + wag * 0.8), (tx, -17.0 + wag), (tx * 0.92, -12.0 + wag * 0.5)]);
        g.go(amber);
    };
    if f.v != V::Back {
        tail(g);
    }
    arms(g, f, false, (4.6, -11.6), (6.6, -6.4), 2.2, indigo, 1.4, cream);
    // Gambe corte e busto a trapezio.
    g.pg(&[(-5.0, -13.2), (5.0, -13.2), (4.0, -3.4), (-4.0, -3.4)]);
    g.go(indigo);
    if f.v == V::Front {
        g.pg(&[(-3.0, -13.2), (3.0, -13.2), (0.0, -6.0)]);
        g.go(cream);
    }
    // Testa: esagono con mento a punta; di lato muso in avanti.
    let ears = sin(f.t * 0.9) * 0.4;
    if side {
        g.pg(&[(-3.0, -21.0), (-2.2, -30.5 + ears), (1.4, -21.5)]);
        g.go(fold);
        g.pg(&[(-0.6, -21.0), (1.4, -31.0 + ears), (4.0, -21.5)]);
        g.pg(&[(-4.8, -22.2), (3.6, -22.8), (9.6, -17.0), (3.0, -14.4), (-4.4, -15.6)]);
        g.go(indigo);
        g.pg(&[(1.0, -17.6), (9.6, -17.0), (3.0, -14.4)]);
        g.go(cream);
    } else {
        g.pg(&[(-7.6, -22.2), (-7.0, -31.0 + ears), (-2.2, -23.0)]);
        g.pg(&[(7.6, -22.2), (7.0, -31.0 - ears), (2.2, -23.0)]);
        g.pg(&[(-7.8, -22.4), (7.8, -22.4), (5.4, -16.6), (0.0, -13.6), (-5.4, -16.6)]);
        g.go(indigo);
        if f.v == V::Front {
            g.pg(&[(-5.8, -18.4), (5.8, -18.4), (0.0, -13.6)]);
            g.go(cream);
        }
    }
    // Fazzoletto al collo.
    if f.v != V::Back {
        let x = if side { 1.0 } else { 0.0 };
        g.pg(&[(x - 3.4, -14.2), (x + 3.4, -14.2), (x + if side { 2.0 } else { 0.0 }, -10.6)]);
        g.go(amber);
    }
    if f.v == V::Back {
        tail(g);
    }
    arms(g, f, true, (4.6, -11.6), (6.6, -6.4), 2.2, indigo, 1.4, cream);
    if !g.det() {
        return;
    }
    if g.fine() {
        // Pieghe della carta.
        if side {
            g.pg(&[(-2.0, -22.0), (-1.0, -22.0), (-0.4, -15.0), (-1.4, -15.0)]);
        } else {
            g.pg(&[(-0.3, -22.4), (0.3, -22.4), (0.3, -18.4), (-0.3, -18.4)]);
            g.pg(&[(-0.3, -13.2), (0.3, -13.2), (0.3, -3.6), (-0.3, -3.6)]);
            g.pg(&[(-6.4, -26.0), (-5.8, -26.0), (-3.6, -23.0), (-4.2, -23.0)]);
            g.pg(&[(6.4, -26.0), (5.8, -26.0), (3.6, -23.0), (4.2, -23.0)]);
        }
        g.ga(fold, 150);
    }
    if f.v != V::Back && !side && g.fine() {
        g.pg(&[(-6.6, -23.4), (-6.2, -28.0 + ears), (-3.6, -23.4)]);
        g.pg(&[(6.6, -23.4), (6.2, -28.0 - ears), (3.6, -23.4)]);
        g.go(amber);
    }
    if f.v != V::Back {
        let (e, n) = eye_pts(f, 3.1, -19.4, 3.6);
        eyes(g, f, &e[..n], 1.3, fold, Eye::Furbo, 0, f.mood);
        let nx = if side { 9.4 } else { 0.0 };
        g.e(nx, if side { -17.0 } else { -14.4 }, 1.0, 0.8);
        g.go(fold);
        if f.mood != Umore::Normale || f.hurt {
            mouth(g, f, if side { 6.0 } else { 0.0 }, -15.9, 1.8, fold, f.mood);
        } else if !g.small {
            // Ghigno di sfida.
            let x = if side { 5.6 } else { 0.0 };
            g.pl(&[(x - 1.2, -15.9), (x + 0.4, -15.4), (x + 1.4, -16.4)], 0.5);
            g.go(fold);
        }
    }
}

/// Re Sgorbio: macchia d'inchiostro rovesciata e superba, corona di schizzi magenta. Vuole
/// cancellare ogni poesia.
fn sgorbio<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (ink, mag, yel, sheen) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    g.up(f);
    let w = sin(f.t * 1.6);
    // Corona di schizzi.
    let cx = if side { -1.0 } else { 0.0 };
    g.pg(&[(cx - 7.4, -22.0), (cx - 9.0, -30.0 + w * 0.4), (cx - 3.6, -24.4)]);
    g.pg(&[(cx - 2.6, -24.6), (cx, -33.4 - w * 0.4), (cx + 2.6, -24.6)]);
    g.pg(&[(cx + 3.6, -24.4), (cx + 9.0, -30.0 + w * 0.4), (cx + 7.4, -22.0)]);
    g.go(mag);
    if g.det() {
        for (x, y) in [(cx - 9.0, -30.0 + w * 0.4), (cx, -33.4 - w * 0.4), (cx + 9.0, -30.0 + w * 0.4)] {
            g.e(x, y, 1.4, 1.4);
        }
        g.go(yel);
    }
    // Braccia-colatura (dietro).
    arms(g, f, false, (9.0, -14.0), (13.5, -8.5), 3.6, ink, 2.6, ink);
    // Corpo: macchia con bozzi e colature che si allungano.
    g.e(0.0, -12.8, 11.4, 11.6);
    g.e(-8.6, -6.0, 4.8, 4.4);
    g.e(8.8, -7.0, 4.4, 4.6);
    g.e(-6.0, -19.6, 4.4, 4.0);
    g.e(6.6, -18.4, 4.2, 4.4);
    g.e(0.0, -1.8, 10.6, 2.6);
    for (i, x) in [-5.4f32, 1.2, 6.4].iter().enumerate() {
        let l = 2.2 + (sin(f.t * 1.1 + i as f32 * 2.0) + 1.0) * 0.9;
        g.e(*x, -1.2 + l * 0.3, 1.5, l * 0.6 + 0.8);
    }
    g.go(ink);
    arms(g, f, true, (9.0, -14.0), (13.5, -8.5), 3.6, ink, 2.6, ink);
    if !g.det() {
        return;
    }
    if g.fine() {
        g.e(-5.0, -17.0, 3.6, 2.6);
        g.e(-8.6, -8.0, 1.6, 1.2);
        g.ga(sheen, 200);
        g.e(-6.0, -18.0, 1.4, 0.9);
        g.ga(lt(sheen, 60), 220);
    }
    if f.v == V::Back {
        return;
    }
    // Occhi gialli con pupilla a fessura: arrabbiati anche quando è calmo.
    let mood = if f.mood == Umore::Normale { Umore::Arrabbiato } else { f.mood };
    let (e, n) = eye_pts(f, 4.0, -13.8, 5.8);
    if f.hurt || mood == Umore::Felice {
        eyes(g, f, &e[..n], 1.6, yel, Eye::Tondo, 0, mood);
    } else {
        for &(x, y) in &e[..n] {
            g.e(x, y, 2.6, 2.4);
        }
        g.go(yel);
        for &(x, y) in &e[..n] {
            g.e(x + if side { 0.6 } else { 0.0 }, y + 0.2, 0.75, 1.9);
        }
        g.go(0x120A1E);
        let mid = if n == 2 { 0.0 } else { -10.0 };
        for &(x, y) in &e[..n] {
            let inn = if x < mid { 1.0 } else { -1.0 };
            let (o, i) = if mood == Umore::Triste { (0.0, -1.4) } else { (-1.0, 0.8) };
            g.sg(x - inn * 3.0, y - 3.0 + o, x + inn * 2.0, y - 3.0 + i, 1.3);
        }
        g.go(mag);
    }
    // Bocca larga con denti.
    let mx = if side { 6.4 } else { 0.0 };
    let mw = if side { 4.0 } else { 7.0 };
    match mood {
        Umore::Triste => {
            g.pl(&[(mx - mw * 0.5, -6.6), (mx, -8.0), (mx + mw * 0.5, -6.6)], 1.0);
            g.go(mag);
        }
        _ => {
            let open = if mood == Umore::Felice || f.hurt { 3.4 } else { 2.2 };
            let mut b = Bz::new(g.seg(), mx - mw * 0.6, -8.8);
            b.ln(mx + mw * 0.6, -8.8);
            b.qu(mx, -8.8 + open * 2.0, mx - mw * 0.6, -8.8);
            g.pg(b.pts());
            g.go(dk(mag, 70));
            if !g.small {
                let n = if side { 2 } else { 4 };
                for i in 0..n {
                    let x = mx - mw * 0.45 + i as f32 * mw * 0.9 / (n - 1) as f32;
                    g.pg(&[(x - 0.8, -8.8), (x + 0.8, -8.8), (x, -7.2)]);
                }
                g.go(WHITE);
            }
        }
    }
}

/// Tsubi: rondine velocissima con sciarpa corallo che sventola, coda a forbice.
fn tsubi<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (teal, cream, coral, gold) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    feet(g, f, 2.6, 1.9, 1.2, dk(gold, 40));
    g.up(f);
    let flow = f.speed * 2.6;
    let wv = sin(f.t * 6.0) * (0.6 + f.speed * 0.5);
    // Coda a forbice (dietro).
    if side {
        g.pg(&[(-5.0, -10.0), (-15.0 - flow * 0.3, -5.0 + wv * 0.3), (-7.0, -7.0), (-14.0 - flow * 0.3, -1.4), (-4.0, -5.0)]);
    } else {
        g.pg(&[(-2.4, -6.0), (-7.4, 0.2), (-0.8, -3.6), (0.8, -3.6), (7.4, 0.2), (2.4, -6.0)]);
    }
    g.go(dk(teal, 30));
    // Sciarpa: la coda vola dietro.
    let tail_scarf = |g: &mut Pen<S>, x0: f32| {
        let l = 7.0 + flow * 1.6;
        let dir = if side { -1.0 } else { 1.0 };
        let (x1, y1) = (x0 + dir * l * 0.5, -9.0 + wv);
        let (x2, y2) = (x0 + dir * l, -8.0 - wv + if side { -f.speed * 0.8 } else { 3.0 });
        g.pg(&[(x0, -10.0), (x1, y1 - 1.3), (x2, y2 - 0.8), (x2 + dir * 0.6, y2 + 1.4), (x1, y1 + 1.3), (x0, -7.6)]);
        g.go(dk(coral, 25));
    };
    if f.v != V::Back {
        tail_scarf(g, if side { -3.0 } else { 3.0 });
    }
    arms(g, f, false, (6.0, -11.0), (9.0, -6.0), 2.6, teal, 1.6, teal);
    // Corpo-testa, ciuffo, muso.
    let hx: f32 = if side { 0.6 } else { 0.0 };
    let back = if side { -2.0 - f.speed } else { 0.0 };
    g.pg(&[(hx - 2.0, -20.6), (hx - 5.6 + back, -25.2), (hx + 0.6, -21.6), (hx + 1.0 + back * 0.5, -24.4), (hx + 3.0, -20.6)]);
    g.go(teal);
    g.e(hx, -12.6, 8.4, 9.2);
    g.go(teal);
    if f.v != V::Back {
        if side {
            g.e(3.6, -10.2, 4.6, 6.4);
        } else {
            g.e(0.0, -10.4, 6.0, 7.2);
        }
        g.go(cream);
    }
    // Sciarpa al collo.
    g.r(hx - 7.4, -8.6, 14.8, 2.8, 1.3);
    g.go(coral);
    if f.v == V::Back {
        tail_scarf(g, 1.0);
    }
    if f.v != V::Back {
        let (bx, by) = if side { (8.4, -13.0) } else { (0.0, -12.0) };
        if side {
            g.pg(&[(bx - 0.8, by - 1.1), (bx + 2.6, by), (bx - 0.8, by + 1.1)]);
        } else {
            g.pg(&[(bx - 1.3, by - 0.6), (bx + 1.3, by - 0.6), (bx, by + 1.6)]);
        }
        g.go(gold);
    }
    arms(g, f, true, (6.0, -11.0), (9.0, -6.0), 2.6, teal, 1.6, teal);
    if !g.det() {
        return;
    }
    if g.fine() {
        g.e(hx - 3.6, -17.4, 2.6, 1.6);
        g.ga(WHITE, 90);
        g.r(hx - 7.0, -6.6, 14.0, 0.6, 0.3);
        g.ga(dk(coral, 70), 180);
    }
    let (e, n) = eye_pts(f, 2.8, -14.4, 5.4);
    eyes(g, f, &e[..n], 1.25, 0x1B2A33, Eye::Tondo, 0, f.mood);
    if f.mood != Umore::Normale || f.hurt {
        mouth(g, f, if side { 7.0 } else { 0.0 }, -9.6, 2.0, 0x8A2E22, f.mood);
    }
}

/// Bento: robottino-scatola laccata, avvolto in un furoshiki dorato che fa da orecchie;
/// un bastoncino per antenna, occhi a schermo.
fn bento<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (red, ink, gold, led) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    // Gambe e piedi.
    if side {
        for (i, x) in [-0.6f32, 0.8].iter().enumerate() {
            let (dx, dy) = f.f[i];
            g.sg(*x, -6.0, x + dx * 0.7, -1.6 + dy, 2.2);
            g.r(x + dx * 0.7 - 1.8, -1.9 + dy, 4.2, 1.9, 0.8);
            g.go(if i == 0 { dk(ink, 30) } else { ink });
        }
    } else {
        for (i, x) in [-3.4f32, 3.4].iter().enumerate() {
            let (dx, dy) = f.f[i];
            g.sg(*x, -6.0, x + dx, -1.6 + dy, 2.2);
            g.r(x + dx - 2.2, -1.9 + dy, 4.4, 1.9, 0.8);
        }
        g.go(ink);
    }
    g.up(f);
    let wig = sin(f.t * 2.0) * 0.5 + f.speed * 0.4;
    // Antenna a bastoncino.
    let ax = if side { -3.5 } else { 3.0 };
    g.sg(0.6, -21.0, ax + 2.0, -30.0 + wig * 0.4, 1.0);
    g.go(dk(gold, 75));
    g.e(ax + 2.0, -30.0 + wig * 0.4, 1.4, 1.4);
    g.go(led);
    arms(g, f, false, (8.0, -13.0), (10.6, -8.0), 1.6, ink, 1.6, gold);
    // Nodo del furoshiki: due orecchie di stoffa.
    let (l, r) = if side { ((-2.6, -24.0), (0.2, -24.6)) } else { ((-3.4, -24.0), (3.4, -24.0)) };
    g.e(l.0 - wig * 0.3, l.1, 2.8, 3.4);
    g.e(r.0 + wig * 0.3, r.1, 2.8, 3.4);
    g.e(if side { -1.2 } else { 0.0 }, -21.4, 2.0, 1.6);
    g.go(gold);
    // Scatola.
    let (x0, w) = if side { (-6.2, 12.4) } else { (-8.0, 16.0) };
    g.r(x0, -21.0, w, 15.4, 2.6);
    g.go(red);
    g.r(x0, -21.0, w, 4.0, 2.0);
    g.go(ink);
    arms(g, f, true, (8.0, -13.0), (10.6, -8.0), 1.6, ink, 1.6, gold);
    if !g.det() {
        return;
    }
    if g.fine() {
        g.r(x0 + 1.0, -16.0, 2.0, 8.6, 1.0);
        g.ga(WHITE, 60);
        g.r(x0, -17.2, w, 0.6, 0.2);
        g.ga(gold, 230);
    }
    match f.v {
        V::Back => {
            // Stoffa incrociata sulla schiena.
            g.pg(&[(-6.4, -17.0), (-4.6, -17.0), (6.4, -6.4), (4.6, -6.4)]);
            g.pg(&[(6.4, -17.0), (4.6, -17.0), (-6.4, -6.4), (-4.6, -6.4)]);
            g.go(gold);
        }
        _ => {
            let (sx, sw) = if side { (2.2, 3.8) } else { (-6.0, 12.0) };
            g.r(sx, -15.4, sw, 8.0, 1.8);
            g.go(0x1C2540);
            let (e, n) = eye_pts(f, 2.8, -11.8, 4.4);
            eyes(g, f, &e[..n], 1.3, led, Eye::Led, 0, f.mood);
            if !side && g.fine() && f.mood != Umore::Normale {
                mouth(g, f, 0.0, -9.0, 2.0, led, f.mood);
            }
        }
    }
}

/// Ginka: cavaliera dell'armatura di foglie di ginkgo; la lancia è un ombrello di carta chiuso.
fn ginka<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (green, gold, skin, hair) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    let boot = 0x4A3226;
    // Gambe e stivali.
    if side {
        for i in 0..2 {
            let (dx, dy) = f.f[i];
            let col = if i == 0 { dk(green, 45) } else { dk(green, 20) };
            g.sg(0.0, -7.0, dx * 0.8, -1.8 + dy, 2.6);
            g.go(col);
            g.e(dx * 0.8 + 0.7, -1.2 + dy, 2.1, 1.3);
            g.go(boot);
        }
    } else {
        for i in 0..2 {
            let (s, (dx, dy)) = (if i == 0 { -1.0 } else { 1.0 }, f.f[i]);
            g.sg(s * 2.2, -7.0, s * 2.4 + dx, -1.8 + dy, 2.6);
            g.go(dk(green, 20));
            g.e(s * 2.5 + dx, -1.2 + dy, 2.0, 1.3);
            g.go(boot);
        }
    }
    g.up(f);
    // Lancia-ombrello nella mano destra (vicina).
    let lance = |g: &mut Pen<S>, i: usize| {
        let (hx, hy) = (8.0 + f.h[i].0, -8.0 + f.h[i].1);
        g.sg(hx, hy + 3.4, hx + 0.6, hy - 19.0, 0.9);
        g.go(dk(gold, 80));
        g.pg(&[(hx + 0.2, hy - 4.0), (hx + 1.9, hy - 9.0), (hx + 0.6, hy - 19.5), (hx - 0.9, hy - 9.0)]);
        g.go(gold);
        if g.fine() {
            g.sg(hx + 0.3, hy - 5.0, hx + 0.6, hy - 17.0, 0.4);
            g.ga(dk(green, 10), 220);
        }
    };
    if f.v == V::Back {
        lance(g, 0);
    }
    arms(g, f, false, (5.2, -12.4), (7.6, -8.0), 2.4, green, 1.5, skin);
    // Capelli dietro.
    let hy = -20.4;
    if f.v == V::Back {
        g.e(0.0, hy - 0.6, 7.8, 7.4);
    } else if side {
        g.e(-1.6, hy - 0.4, 7.4, 7.0);
    } else {
        g.r(-8.0, hy - 6.0, 16.0, 11.4, 5.0);
    }
    g.go(hair);
    // Busto corazzato.
    g.r(if side { -4.2 } else { -5.4 }, -14.6, if side { 8.4 } else { 10.8 }, 8.6, 2.6);
    g.go(green);
    // Spallacci a foglia di ginkgo.
    let leaf = |g: &mut Pen<S>, x: f32, y: f32, r: f32| {
        let mut pts = [(x, y + r * 0.35); 8];
        for i in 0..7 {
            let a = PI * (1.15 + i as f32 * 0.7 / 6.0);
            let rr = if i == 3 { r * 0.72 } else { r };
            pts[i + 1] = (x + cos(a) * rr, y + sin(a) * rr);
        }
        g.pg(&pts);
    };
    if f.v != V::Back {
        // Testa.
        g.e(if side { 0.6 } else { 0.0 }, hy, 6.8, 6.4);
        g.go(skin);
        // Frangia.
        if side {
            g.pg(&[(-6.4, hy - 1.0), (-5.0, hy - 6.0), (1.0, hy - 7.2), (6.2, hy - 4.0), (5.0, hy - 3.0), (1.0, hy - 3.6), (-2.0, hy + 1.0)]);
        } else {
            g.pg(&[(-6.8, hy + 1.0), (-6.6, hy - 4.6), (-2.0, hy - 7.4), (3.0, hy - 7.2), (6.8, hy - 4.6), (6.8, hy + 1.0), (4.6, hy - 2.6), (0.6, hy - 3.6), (-3.4, hy - 2.4)]);
        }
        g.go(hair);
    }
    // Cerchietto ed elmo a ventaglio di ginkgo.
    g.r(-6.0, hy - 6.4, 12.0, 1.8, 0.9);
    g.go(dk(green, 20));
    leaf(g, if side { -0.6 } else { 0.0 }, hy - 6.6, 6.0);
    g.go(gold);
    if side {
        leaf(g, 0.4, -12.8, 3.4);
    } else {
        leaf(g, -5.6, -12.6, 3.4);
        leaf(g, 5.6, -12.6, 3.4);
    }
    g.go(gold);
    if side {
        arm(g, f, 1, (0.8, -12.4), (7.4, -8.0), 2.4, green, 1.5, skin);
    } else {
        arms(g, f, true, (5.2, -12.4), (7.6, -8.0), 2.4, green, 1.5, skin);
    }
    if f.v != V::Back {
        lance(g, 1);
    }
    if !g.det() {
        return;
    }
    if g.fine() {
        g.r(if side { -4.0 } else { -5.2 }, -8.6, if side { 8.0 } else { 10.4 }, 1.3, 0.5);
        g.go(dk(gold, 30));
        g.e(-1.6, hy - 9.0, 1.6, 1.2);
        g.ga(WHITE, 110);
    }
    if f.v != V::Back {
        let (e, n) = eye_pts(f, 2.7, hy + 0.6, 4.0);
        eyes(g, f, &e[..n], 1.2, 0x2A1E30, Eye::Tondo, 0, f.mood);
        cheeks(g, f, 4.4, hy + 3.2, 4.6, 1.1, 0xF08A80, 120);
        mouth(g, f, if side { 5.4 } else { 0.0 }, hy + 3.4, 1.8, 0x7A3A3A, f.mood);
    }
}

/// Furu: rana monaco, poeta dello stagno antico; tunica zafferano e grani di legno.
fn furu<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (green, robe, cream, bead) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    feet(g, f, 4.0, 3.0, 1.4, dk(green, 15));
    g.up(f);
    arms(g, f, false, (6.6, -10.0), (9.2, -6.0), 3.0, robe, 1.7, green);
    // Tunica.
    g.pg(&[(-5.6, -11.8), (5.6, -11.8), (8.6, -1.6), (-8.6, -1.6)]);
    g.go(robe);
    // Testa larga con le due cupole degli occhi.
    let hx = if side { 1.0 } else { 0.0 };
    let (e0, e1) = if side { ((-0.6, -22.4), (3.6, -22.6)) } else { ((-4.8, -22.0), (4.8, -22.0)) };
    g.e(e0.0, e0.1, 3.4, 3.2);
    g.e(e1.0, e1.1, 3.4, 3.2);
    g.e(hx, -16.6, 9.6, 6.6);
    g.go(green);
    if f.v != V::Back {
        g.e(hx + if side { 3.0 } else { 0.0 }, -12.8, if side { 5.0 } else { 6.6 }, 2.6);
        g.go(cream);
    }
    // Rosario.
    if f.v != V::Back && g.det() {
        for i in 0..5 {
            let a = PI * (0.15 + i as f32 * 0.175);
            g.e(hx + cos(a) * 5.0 * if side { 0.5 } else { 1.0 }, -11.8 + sin(a) * 3.0, 0.9, 0.9);
        }
        g.go(bead);
    }
    arms(g, f, true, (6.6, -10.0), (9.2, -6.0), 3.0, robe, 1.7, green);
    if !g.det() {
        return;
    }
    if g.fine() {
        g.e(hx - 4.0, -19.2, 2.6, 1.4);
        g.ga(WHITE, 90);
        g.pg(&[(-0.4, -11.6), (0.4, -11.6), (1.0, -1.8), (-1.0, -1.8)]);
        g.ga(dk(robe, 50), 160);
    }
    if f.v == V::Back {
        return;
    }
    let pts = if side { [(e1.0 + 0.6, e1.1), (0.0, 0.0)] } else { [e0, e1] };
    eyes(g, f, &pts[..if side { 1 } else { 2 }], 1.4, 0x1E2A1C, Eye::Tondo, WHITE, f.mood);
    // Bocca da rana: un sorriso largo da guancia a guancia.
    let mx = if side { 6.0 } else { 0.0 };
    match f.mood {
        Umore::Normale if !f.hurt => {
            let w = if side { 3.0 } else { 6.6 };
            g.pl(&[(mx - w, -16.0), (mx - w * 0.4, -14.6), (mx + w * 0.4, -14.6), (mx + w, -16.0)], 0.7);
            g.go(dk(green, 70));
        }
        _ => mouth(g, f, mx, -15.2, 3.0, dk(green, 80), f.mood),
    }
    cheeks(g, f, 6.2, -14.4, 7.0, 1.3, 0xF59A80, 110);
}

/// Nonna Kaki: un caco maturo con scialle viola, occhialini d'oro e bastone. Tiene bottega.
fn kaki<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (orange, leaf, shawl, gold) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    let wood = 0x7A5234;
    feet(g, f, 3.4, 2.4, 1.4, wood);
    g.up(f);
    // Bastone (mano vicina / destra).
    let cane = |g: &mut Pen<S>, i: usize| {
        let (hx, hy) = if side { (3.2 + f.h[i].0, -5.6 + f.h[i].1) } else { (9.6 + f.h[i].0, -4.8 + f.h[i].1) };
        g.sg(hx + 0.6, hy, hx + 1.2, -0.6 - f.bob - f.lift.min(0.0), 1.2);
        g.pl(&[(hx + 0.6, hy), (hx - 0.4, hy - 1.6), (hx - 1.8, hy - 1.2)], 1.2);
        g.go(wood);
    };
    if f.v == V::Back {
        cane(g, 0);
    }
    arms(g, f, false, (7.4, -7.6), (9.6, -4.8), 2.6, shawl, 1.6, orange);
    g.e(0.0, -11.0, 9.7, 9.0);
    g.go(orange);
    // Calice: quattro foglie e il picciolo.
    let cx = if side { -1.0 } else { 0.0 };
    for (dx, dy, rx, ry) in [(-4.2, -19.6, 3.6, 1.6), (4.2, -19.6, 3.6, 1.6), (-1.6, -20.8, 2.4, 1.8), (1.6, -20.8, 2.4, 1.8)] {
        g.e(cx + dx, dy, rx, ry);
    }
    g.sg(cx, -20.8, cx + 0.8, -23.4, 1.2);
    g.go(leaf);
    // Scialle.
    if f.v == V::Back {
        g.pg(&[(-9.6, -9.2), (9.6, -9.2), (7.0, -4.0), (0.0, -2.0), (-7.0, -4.0)]);
    } else if side {
        g.pg(&[(-9.6, -8.8), (2.6, -8.4), (4.4, -5.0), (-7.0, -2.6)]);
    } else {
        g.pg(&[(-9.6, -7.8), (-4.0, -8.6), (4.0, -8.6), (9.6, -7.8), (8.4, -4.4), (0.0, -2.6), (-8.4, -4.4)]);
    }
    g.go(shawl);
    if f.v == V::Front {
        g.e(0.0, -4.6, 1.6, 1.4);
        g.go(dk(shawl, 40));
    }
    arms(g, f, true, (7.4, -7.6), (9.6, -4.8), 2.6, shawl, 1.6, orange);
    if f.v != V::Back {
        cane(g, 1);
    }
    if !g.det() {
        return;
    }
    if g.fine() {
        g.e(-5.0, -16.0, 2.4, 1.5);
        g.ga(WHITE, 100);
        // Riccioli bianchi ai lati.
        if f.v != V::Side {
            g.e(-8.8, -14.6, 1.7, 1.7);
            g.e(8.8, -14.6, 1.7, 1.7);
            g.go(0xF4F1EA);
        }
    }
    if f.v == V::Back {
        return;
    }
    let (e, n) = eye_pts(f, 3.1, -13.8, 5.4);
    eyes(g, f, &e[..n], 1.05, 0x3A2418, Eye::Tondo, 0, f.mood);
    // Occhialini.
    if !g.small {
        for &(x, y) in &e[..n] {
            g.p.ellipse(g.x(x), g.y(y), 2.3 * g.kx.abs(), 2.3 * g.ky.abs(), false);
            g.p.ellipse(g.x(x), g.y(y), 1.7 * g.kx.abs(), 1.7 * g.ky.abs(), true);
        }
        g.go(gold);
        if n == 2 {
            g.sg(-0.9, -14.2, 0.9, -14.2, 0.5);
            g.go(gold);
        }
    }
    cheeks(g, f, 5.6, -10.8, 7.0, 1.2, 0xE0505A, 130);
    mouth(g, f, if side { 8.0 } else { 0.0 }, -10.4, 2.0, 0x5A2A1A, f.mood);
}

/// Tanpo: soffione di tarassaco che cammina su radichette; quando si emoziona perde semi.
fn tanpo<S: Surface + ?Sized>(g: &mut Pen<S>, f: &Fr, c: [u32; 4]) {
    let (puff, green, yel, shade) = (c[0], c[1], c[2], c[3]);
    let side = f.v == V::Side;
    feet(g, f, 2.4, 2.0, 1.2, dk(green, 30));
    g.up(f);
    // Stelo e foglie-braccia.
    g.r(-2.0, -9.4, 4.0, 8.4, 1.8);
    g.go(green);
    let lf = |g: &mut Pen<S>, i: usize, s: f32, col: u32| {
        let (hx, hy) = (s * 7.0 + f.h[i].0, -6.4 + f.h[i].1);
        g.pg(&[(s * 1.4, -6.0), ((s * 1.4 + hx) * 0.5, hy - 2.6), (hx, hy), ((s * 1.4 + hx) * 0.5, hy + 1.2)]);
        g.go(col);
    };
    if side {
        lf(g, 0, -0.6, dk(green, 30));
    }
    // Soffione: tanti pallini attorno a un cerchio (a misure piccole solo il cerchio).
    let (hx, hy, r) = (0.0, -16.0, 7.6);
    let sway = sin(f.t * 1.5) * 0.4;
    g.e(hx + sway, hy, r, r);
    if !g.small {
        for i in 0..12 {
            let a = i as f32 * PI / 6.0 + 0.2;
            g.e(hx + sway + cos(a) * r, hy + sin(a) * r, 2.0, 2.0);
        }
    } else {
        g.e(hx + sway, hy, r + 1.2, r + 1.2);
    }
    g.go(puff);
    if side {
        lf(g, 1, 0.8, green);
    } else {
        lf(g, 0, -1.0, green);
        lf(g, 1, 1.0, green);
    }
    if !g.det() {
        return;
    }
    if g.fine() {
        g.e(hx + sway + 2.0, hy + 2.4, 5.4, 4.4);
        g.ga(shade, 160);
        g.e(hx + sway - 2.8, hy - 3.0, 2.6, 1.8);
        g.ga(WHITE, 220);
    }
    // Fiorellino giallo sul capo.
    let fx = if side { -3.0 } else { 4.8 };
    g.e(hx + sway + fx, hy - 6.6, 2.0, 2.0);
    g.go(yel);
    if g.fine() {
        g.e(hx + sway + fx, hy - 6.6, 0.8, 0.8);
        g.go(dk(yel, 60));
        // Semi che volano via.
        if f.hurt || f.speed >= 2.0 || f.mood == Umore::Felice {
            for i in 0..3 {
                let q = (f.t * 0.4 + i as f32 * 0.33) % 1.0;
                let (x, y) = (-6.0 - q * 10.0 + i as f32 * 4.0, hy - 4.0 - q * 10.0 + i as f32 * 3.0);
                g.sg(x, y, x + 0.4, y + 2.4, 0.3);
                g.ga(shade, 220);
                g.e(x, y, 1.2, 0.8);
                g.ga(puff, 230);
            }
        }
    }
    if f.v == V::Back {
        return;
    }
    let (e, n) = eye_pts(f, 2.5, -16.0, 3.8);
    let e: [(f32, f32); 2] = [(e[0].0 + sway, e[0].1), (e[1].0 + sway, e[1].1)];
    eyes(g, f, &e[..n], 1.2, 0x23302A, Eye::Tondo, 0, f.mood);
    cheeks(g, f, 4.4, -13.6, 5.4, 1.1, 0xF4A0B0, 170);
    mouth(g, f, sway + if side { 5.6 } else { 0.0 }, -13.4, 1.8, 0x3A4A3A, f.mood);
}

fn character<S: Surface + ?Sized>(g: &mut Pen<S>, m: &Mascotte, f: &Fr, c: [u32; 4]) {
    match m.id {
        "fudino" => fudino(g, f, c),
        "lumi" => lumi(g, f, c),
        "origa" => origa(g, f, c),
        "sgorbio" => sgorbio(g, f, c),
        "tsubi" => tsubi(g, f, c),
        "bento" => bento(g, f, c),
        "ginka" => ginka(g, f, c),
        "furu" => furu(g, f, c),
        "kaki" => kaki(g, f, c),
        _ => tanpo(g, f, c),
    }
}

// ---------------------------------------------------------------- API

/// Disegna mascotte, kart compreso, con i due passi (contorno e colore).
fn render<S: Surface + ?Sized>(g: &mut Pen<S>, m: &Mascotte, c: [u32; 4], f: &Fr, cx: f32, base: f32, k: f32, mirror: bool, shadow: bool) {
    let kx = if mirror { -k } else { k };
    let jit = if f.hurt { sin(f.t * 23.0) * 0.5 } else { 0.0 };
    if shadow {
        g.sil = false;
        g.ox = cx;
        g.oy = base;
        g.kx = kx;
        g.ky = k;
        let rx = if f.kart.is_some() { 13.0 } else { 7.5 * (1.0 + f.lift * 0.05) };
        g.e(0.0, -0.3, rx, rx * 0.26);
        g.ga(0x000000, 60);
    }
    let kc = c[m.kart.min(3)];
    for sil in [true, false] {
        g.sil = sil;
        (g.ox, g.oy, g.kx, g.ky) = (cx + jit * k, base, kx, k);
        if f.kart.is_some() {
            kart(g, f, kc, 0);
        }
        g.oy += f.lift * k;
        character(g, m, f, c);
        if f.kart.is_some() {
            (g.ox, g.oy, g.kx, g.ky) = (cx, base, kx, k);
            kart(g, f, kc, 1);
        }
    }
}

fn pen_for<'a, S: Surface + ?Sized>(s: &'a mut S, m: &Mascotte, size: f32) -> (Pen<'a, S>, f32) {
    let mut g = Pen::new(s);
    let k = size / 32.0 * m.scala;
    g.small = size * m.scala < 28.0;
    g.ink = m.ink;
    g.o = (size * 0.03).clamp(0.9, 24.0) / k;
    (g, k)
}

/// Disegna la mascotte `look` nella posa `posa`, centrata in basso su (cx, base), alta circa
/// `size` px (scalata dalla mascotte), rivolta verso `dir`; `t` anima respiro, ali e code.
/// Ritorna false se `look` non è una mascotte.
pub fn draw<S: Surface + ?Sized>(s: &mut S, p: &Project, look: &str, posa: Posa, dir: Dir, cx: i32, base: i32, size: i32, t: f32) -> bool {
    let Some((m, c)) = find(p, look) else { return false };
    let f = rig(posa, dir, t);
    let mirror = match posa {
        Posa::Kart(k) => k == Kart::Sinistra,
        _ => dir == Dir::Left,
    };
    let (mut g, k) = pen_for(s, m, size as f32);
    render(&mut g, m, c, &f, cx as f32, base as f32, k, mirror, true);
    true
}

/// Aggancio per `art::figure`: fermo o al passo.
pub fn figure<S: Surface + ?Sized>(s: &mut S, p: &Project, look: &str, dir: Dir, step: bool, cx: i32, base: i32, size: i32) -> bool {
    let posa = if step { Posa::Cammina(0) } else { Posa::Fermo };
    draw(s, p, look, posa, dir, cx, base, size, 0.0)
}

/// Aggancio per `art::monster`: respiro animato, di fronte.
pub fn monster<S: Surface + ?Sized>(s: &mut S, p: &Project, look: &str, cx: i32, base: i32, size: i32, frame: u32) -> bool {
    draw(s, p, look, Posa::Fermo, Dir::Down, cx, base, size, frame as f32 * 0.12)
}

/// Ritratto per i dialoghi nel riquadro (x, y) di lato `size`, con espressione.
/// Ritorna false se `look` non è una mascotte.
pub fn portrait<S: Surface + ?Sized>(s: &mut S, p: &Project, look: &str, mood: Umore, x: i32, y: i32, size: i32) -> bool {
    let Some((m, c)) = find(p, look) else { return false };
    let r = (size / 8).max(2);
    let tone = c[m.kart.min(3)];
    crate::art::gradient_rect(s, x, y, size, size, r, mix(tone, 0xFFF8EC, 150), mix(tone, 0x1A1C2C, 90), 255);
    let sz = size as f32;
    {
        let mut g = Pen::new(s);
        g.clip = [(x + 2).max(0), (y + 2).max(0), (x + size - 2).min(g.clip[2]), (y + size - 2).min(g.clip[3])];
        g.p.ellipse(x as f32 + sz * 0.5, y as f32 + sz * 0.46, sz * 0.4, sz * 0.38, false);
        g.fill(WHITE, 40);
        let k = sz * 0.4 / m.testa.1;
        g.small = sz < 40.0;
        g.ink = m.ink;
        g.o = (sz * 0.022).clamp(1.0, 20.0) / k;
        let mut f = rig(Posa::Fermo, Dir::Down, 0.0);
        f.mood = mood;
        let base = y as f32 + sz * 0.5 - m.testa.0 * k;
        render(&mut g, m, c, &f, x as f32 + sz * 0.5, base, k, false, false);
    }
    let mut ring = Path::new();
    let (xf, yf, rf) = (x as f32, y as f32, r as f32);
    ring.round_rect(xf, yf, sz, sz, rf, false);
    ring.round_rect(xf + 2.0, yf + 2.0, sz - 4.0, sz - 4.0, (rf - 2.0).max(0.0), true);
    ring.fill(s, 0xFFF8EC, 235);
    true
}

/// Pose del foglio e dei test, con nome.
pub const POSE: [(&str, Posa); 15] = [
    ("fermo", Posa::Fermo),
    ("cammina 0", Posa::Cammina(0)),
    ("cammina 1", Posa::Cammina(1)),
    ("cammina 2", Posa::Cammina(2)),
    ("cammina 3", Posa::Cammina(3)),
    ("corre 0", Posa::Corre(0)),
    ("corre 1", Posa::Corre(1)),
    ("corre 2", Posa::Corre(2)),
    ("corre 3", Posa::Corre(3)),
    ("salta", Posa::Salta),
    ("esulta", Posa::Esulta),
    ("ferito", Posa::Ferito),
    ("kart retro", Posa::Kart(Kart::Retro)),
    ("kart sinistra", Posa::Kart(Kart::Sinistra)),
    ("kart destra", Posa::Kart(Kart::Destra)),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::Px;

    #[test]
    fn every_mascot_every_pose() {
        let p = Project::default();
        let mut buf = alloc::vec![0u32; 200 * 160];
        let mut s = Px { px: &mut buf, w: 200, h: 160 };
        for m in MASCOTTE {
            assert!(crate::presets::look(m.id).is_some(), "{}", m.id);
            for (_, posa) in POSE {
                for d in [Dir::Down, Dir::Up, Dir::Left, Dir::Right] {
                    for (size, t) in [(16, 0.0), (32, 1.3), (300, 2.7), (4000, 0.4)] {
                        assert!(draw(&mut s, &p, m.id, posa, d, 100, 150, size, t));
                    }
                }
            }
            for (_, u) in UMORI {
                for size in [24, 96, 2000] {
                    assert!(portrait(&mut s, &p, m.id, u, -10, 5, size));
                }
            }
        }
        assert!(!draw(&mut s, &p, "eroe", Posa::Fermo, Dir::Down, 0, 0, 32, 0.0));
        assert!(buf.iter().any(|&c| c != 0));
    }

    #[test]
    fn moods_from_speaker() {
        assert_eq!(split_mood("Fudino:felice"), ("Fudino", Umore::Felice));
        assert_eq!(split_mood("Re: il ritorno"), ("Re: il ritorno", Umore::Normale));
    }

    #[test]
    fn project_look_recolors() {
        let p = crate::format::parse("look fudi_blu base=fudino color=3050C0\n").unwrap();
        let (m, c) = find(&p, "fudi_blu").unwrap();
        assert_eq!(m.id, "fudino");
        assert_eq!(c[0], 0x3050C0);
    }
}
