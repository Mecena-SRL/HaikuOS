//! Stili grafici d'epoca (`Game.style`). Il gioco si disegna sempre in vettoriale, ma nei
//! retro lo fa in un buffer piccolo (risoluzione interna della console) a colori di 15 bit,
//! con antialiasing spento o a pochi livelli; poi la tavolozza dello stile (tabella) e
//! l'ingrandimento a pixel interi, centrato con le bande nere. Ispirato alle epoche, a nessun
//! gioco preciso. Qui anche i temi dell'interfaccia (finestre, testo, cursore, barre).

use crate::art;
use crate::model::{Dir, Project, Style};
use alloc::vec;
use alloc::vec::Vec;
use haiku_engine::raster::{mix, Path, Surface};

// ---------------------------------------------------------------- risoluzione

/// Risoluzione interna dello stile per uno schermo `w`×`h`; `None` = piena (vettoriale).
pub fn res(st: Style, w: i32, h: i32) -> Option<(i32, i32)> {
    let (lw, lh) = match st {
        Style::Vettoriale => return None,
        Style::Bit8 => (256, 240),
        Style::Gb | Style::Gbc => (160, 144),
        Style::Bit16 => (256, 224),
        Style::Gba => (240, 160),
        Style::Bit32 => (320, 240),
        // PC anni '90: pixel doppi (o tripli) fino a 640×480, riempie lo schermo.
        Style::Crpg => {
            let k = ((h + 479) / 480).max(1);
            ((w / k).min(640), (h / k).min(480))
        }
    };
    Some((lw.min(w).max(1), lh.min(h).max(1)))
}

/// Matrice di Bayer 4×4 (soglie 0..15).
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Come lo stile trasforma i colori a 15 bit del buffer in quelli dello schermo.
#[derive(Clone, Copy, PartialEq)]
enum Out {
    /// I 15 bit così come sono.
    Direct,
    /// Tabella 15 bit → 15 bit (tavolozza o ritocco).
    Lut,
    /// Tabella 15 bit → uno dei 4 verdi.
    Greens,
}

/// Regole di uno stile retro: antialiasing (soglie), retinatura in scrittura, uscita, scanline.
struct Rules {
    /// Copertura sotto `lo` = niente, da `hi` in su = piena, in mezzo = metà.
    lo: u8,
    hi: u8,
    dither: bool,
    out: Out,
    scan: bool,
    snap: bool,
}

fn rules(st: Style) -> Rules {
    let r = |lo, hi, dither, out, scan, snap| Rules { lo, hi, dither, out, scan, snap };
    match st {
        Style::Bit8 => r(110, 110, false, Out::Lut, true, false),
        Style::Gb => r(100, 100, false, Out::Greens, false, false),
        Style::Gbc => r(90, 170, false, Out::Lut, false, false),
        Style::Bit16 => r(64, 192, false, Out::Direct, true, false),
        Style::Gba => r(64, 192, false, Out::Lut, false, false),
        Style::Bit32 => r(100, 100, true, Out::Direct, false, true),
        Style::Crpg | Style::Vettoriale => r(48, 200, false, Out::Lut, false, false),
    }
}

// ---------------------------------------------------------------- colori

/// 15 bit (5-5-5) → 0xRRGGBB.
#[inline]
fn expand(c: u16) -> u32 {
    let c = c as u32;
    let (r, g, b) = ((c >> 10) & 31, (c >> 5) & 31, c & 31);
    (((r << 3) | (r >> 2)) << 16) | (((g << 3) | (g >> 2)) << 8) | ((b << 3) | (b >> 2))
}

/// 0xRRGGBB → 15 bit, con arrotondamento.
#[inline]
fn pack(c: u32) -> u16 {
    let ch = |s: u32| (((c >> s) & 255) + 4).min(255) >> 3;
    ((ch(16) << 10) | (ch(8) << 5) | ch(0)) as u16
}

/// 0xRRGGBB → 15 bit con la soglia di retinatura `d` (0..7) aggiunta a ogni canale.
#[inline]
fn pack_d(c: u32, d: u32) -> u16 {
    let ch = |s: u32| (((c >> s) & 255) + d).min(255) >> 3;
    ((ch(16) << 10) | (ch(8) << 5) | ch(0)) as u16
}

fn rgb(c: u32) -> (i32, i32, i32) {
    (((c >> 16) & 255) as i32, ((c >> 8) & 255) as i32, (c & 255) as i32)
}

fn join(r: i32, g: i32, b: i32) -> u32 {
    ((r.clamp(0, 255) as u32) << 16) | ((g.clamp(0, 255) as u32) << 8) | b.clamp(0, 255) as u32
}

/// Luminosità 0..255 (pesi interi, niente divisioni).
fn luma(r: i32, g: i32, b: i32) -> i32 {
    (r * 77 + g * 150 + b * 29) >> 8
}

/// Quattro verdi del portatile monocromo, dal più scuro.
pub const GREENS: [u32; 4] = [0x16301C, 0x3E6A34, 0x8CAA48, 0xD2E29A];

/// Colore da tinta (0..359), saturazione e valore (0..255): solo per costruire le tavolozze.
fn hsv(h: i32, s: i32, v: i32) -> u32 {
    let (i, f) = (h / 60 % 6, (h % 60) * 255 / 60);
    let (p, q, t) = (v * (255 - s) / 255, v * (255 - s * f / 255) / 255, v * (255 - s * (255 - f) / 255) / 255);
    match i {
        0 => join(v, t, p),
        1 => join(q, v, p),
        2 => join(p, v, t),
        3 => join(p, q, v),
        4 => join(t, p, v),
        _ => join(v, p, q),
    }
}

/// Tavolozza fissa da 8 bit: 12 tinte × 4 luminosità più 6 grigi (54 colori).
fn pal8() -> Vec<u32> {
    let mut v = vec![0x000000, 0x0C0C0C, 0x585858, 0x989898, 0xD0D0D0, 0xFCFCFC];
    for k in 0..12 {
        let h = k * 30;
        v.push(hsv(h, 240, 110));
        v.push(hsv(h, 220, 190));
        v.push(hsv(h, 150, 250));
        v.push(hsv(h, 70, 252));
    }
    v
}

/// Tavolozza terrosa del CRPG: 9 rampe da 8 passi, dal quasi nero al chiaro caldo.
fn pal_crpg() -> Vec<u32> {
    const BASE: [u32; 9] = [0x7A4E2C, 0xB08A3A, 0x6A7038, 0x3E5A30, 0x4A5C70, 0x8A3A2A, 0x7A746A, 0x2E5A5A, 0x6A88A8];
    let mut v = Vec::with_capacity(72);
    for b in BASE {
        for k in 0..8u32 {
            v.push(if k < 4 { mix(0x0A0806, b, 70 + k * 60) } else { mix(b, 0xF0E2C2, (k - 3) * 44) });
        }
    }
    v
}

fn nearest(pal: &[u32], c: u32) -> u32 {
    let (r, g, b) = rgb(c);
    let mut best = (i32::MAX, 0);
    for &p in pal {
        let (pr, pg, pb) = rgb(p);
        let d = 2 * (r - pr) * (r - pr) + 4 * (g - pg) * (g - pg) + 3 * (b - pb) * (b - pb);
        if d < best.0 {
            best = (d, p);
        }
    }
    best.1
}

/// Tabella 15 bit → uscita dello stile (vuota se lo stile non la usa). Si costruisce una volta.
fn build_lut(st: Style) -> Vec<u16> {
    let out = rules(st).out;
    if out == Out::Direct {
        return Vec::new();
    }
    let pal = match st {
        Style::Bit8 => pal8(),
        Style::Crpg => pal_crpg(),
        _ => Vec::new(),
    };
    let mut lut = vec![0u16; 32768];
    for (i, e) in lut.iter_mut().enumerate() {
        let c = expand(i as u16);
        let (r, g, b) = rgb(c);
        *e = match st {
            // Quattro livelli con soglie spostate verso il chiaro: fondi chiari, contorni scuri.
            // I toni caldi un po' più chiari dei verdi e dei blu: sentieri chiari su prati medi.
            Style::Gb => match luma(r, g, b) + ((r - g) >> 1) + 20 {
                i32::MIN..=60 => 0,
                61..=110 => 1,
                111..=150 => 2,
                _ => 3,
            },
            // Pastello: un po' meno saturo, toni medi sollevati, 8 livelli per canale; il nero resta nero.
            Style::Gbc => {
                let l = luma(r, g, b);
                let f = |v: i32| {
                    let p = (v * 3 + l) >> 2;
                    let p = p + (((255 - p) * p) >> 9);
                    ((p >> 5) * 73) >> 1
                };
                pack(join(f(r), f(g), f(b)))
            }
            // Vivace: più saturazione e un po' di contrasto.
            Style::Gba => {
                let l = luma(r, g, b);
                let f = |v: i32| l + (((v - l) * 3) >> 1) + ((l - 128) >> 3);
                pack(join(f(r), f(g), f(b)))
            }
            // Ombre forti: i toni medi scendono, poi la tavolozza terrosa.
            Style::Crpg => {
                let f = |v: i32| (v * v / 255 + v * 2) / 3;
                pack(nearest(&pal, join(f(r), f(g), f(b))))
            }
            _ => pack(nearest(&pal, c)),
        };
    }
    lut
}

// ---------------------------------------------------------------- buffer

/// Schermo a bassa risoluzione di uno stile: pixel e tabella, allocati una volta e riusati
/// finché stile e risoluzione non cambiano.
#[derive(Default)]
pub struct Screen {
    st: Option<Style>,
    w: i32,
    h: i32,
    px: Vec<u16>,
    lut: Vec<u16>,
}

impl Screen {
    /// Prepara il buffer `w`×`h` per lo stile e ritorna la superficie su cui disegnare.
    pub fn begin(&mut self, st: Style, w: i32, h: i32) -> Low<'_> {
        if self.st != Some(st) {
            self.lut = build_lut(st);
            self.st = Some(st);
        }
        if (self.w, self.h) != (w, h) {
            self.px = vec![0u16; (w * h) as usize];
            (self.w, self.h) = (w, h);
        }
        let r = rules(st);
        Low { px: &mut self.px, w, h, lo: r.lo, hi: r.hi, dither: r.dither, snap: r.snap }
    }

    /// Ingrandisce il buffer a pixel interi, centrato su `s` (`w`×`h`) con bande nere.
    /// Righe di colore uguale = un solo rettangolo; scanline leggere se lo stile le vuole.
    pub fn present<S: Surface + ?Sized>(&self, s: &mut S, w: i32, h: i32) {
        let Some(st) = self.st else { return };
        let r = rules(st);
        let (lw, lh) = (self.w, self.h);
        let k = (w / lw).min(h / lh).max(1);
        let (ox, oy) = ((w - lw * k) / 2, (h - lh * k) / 2);
        if ox > 0 {
            s.fill_rect(0, 0, ox, h, 0);
            s.fill_rect(ox + lw * k, 0, w - ox - lw * k, h, 0);
        }
        if oy > 0 {
            s.fill_rect(ox, 0, lw * k, oy, 0);
            s.fill_rect(ox, oy + lh * k, lw * k, h - oy - lh * k, 0);
        }
        let scan = r.scan && k >= 3;
        let rh = if scan { k - 1 } else { k };
        for y in 0..lh {
            let row = &self.px[(y * lw) as usize..((y + 1) * lw) as usize];
            let sy = oy + y * k;
            let mut x0 = 0;
            let mut cur = 0u32;
            for x in 0..=lw {
                let c = if x == lw {
                    u32::MAX
                } else {
                    let p = row[x as usize];
                    match r.out {
                        Out::Direct => expand(p),
                        Out::Lut => expand(self.lut[p as usize]),
                        Out::Greens => GREENS[self.lut[p as usize] as usize],
                    }
                };
                if x > 0 && c != cur {
                    s.fill_rect(ox + x0 * k, sy, (x - x0) * k, rh, cur);
                    if scan {
                        s.fill_rect(ox + x0 * k, sy + rh, (x - x0) * k, 1, cur - ((cur >> 2) & 0x3F3F3F));
                    }
                    x0 = x;
                }
                cur = c;
            }
        }
    }
}

/// Superficie del buffer retro: antialiasing a soglie, colori a 15 bit, retinatura ordinata.
pub struct Low<'a> {
    px: &'a mut [u16],
    w: i32,
    h: i32,
    lo: u8,
    hi: u8,
    dither: bool,
    snap: bool,
}

impl Low<'_> {
    #[inline]
    fn put(&mut self, x: i32, y: i32, c: u32) {
        let i = (y * self.w + x) as usize;
        self.px[i] = if self.dither { pack_d(c, BAYER[(y & 3) as usize][(x & 3) as usize] as u32 / 2) } else { pack(c) };
    }
}

impl Surface for Low<'_> {
    fn width(&self) -> i32 {
        self.w
    }
    fn height(&self) -> i32 {
        self.h
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a < self.lo {
            return;
        }
        let c = if a >= self.hi { rgb } else { mix(expand(self.px[(y * self.w + x) as usize]), rgb, 128) };
        self.put(x, y, c);
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        if x1 <= x0 {
            return;
        }
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            if self.dither {
                for xx in x0..x1 {
                    self.put(xx, yy, rgb);
                }
            } else {
                self.px[row + x0 as usize..row + x1 as usize].fill(pack(rgb));
            }
        }
    }
    fn snap(&self) -> bool {
        self.snap
    }
}

// ---------------------------------------------------------------- temi dell'interfaccia

/// Cornice delle finestre.
#[derive(Clone, Copy, PartialEq)]
pub enum Frame {
    /// Quella vettoriale di sempre (`art::panel`).
    Vector,
    /// Bordo pieno di spessore `bw`.
    Line,
    /// Bordo pieno più un filo interno (`edge2`).
    Double,
    /// Pietra: rilievo chiaro in alto a sinistra, scuro in basso a destra.
    Bevel,
}

/// Tema dell'interfaccia di gioco per uno stile.
pub struct Theme {
    pub frame: Frame,
    /// Sfumatura del fondo (alto, basso) e opacità.
    pub top: u32,
    pub bot: u32,
    pub alpha: u8,
    pub edge: u32,
    pub edge2: u32,
    /// Spessore del bordo e raggio degli angoli, in pixel interni.
    pub bw: i32,
    pub round: i32,
    pub shadow: bool,
    pub ink: u32,
    pub dim: u32,
    pub title: u32,
    pub sel: u32,
    /// Ombra dura del testo (`None` = nessuna).
    pub shade: Option<u32>,
    /// Corpo del testo in pixel interni (0 = dall'altezza dello schermo).
    pub font: i32,
    /// Lato della tile in pixel interni (0 = dall'altezza dello schermo).
    pub tile: i32,
    /// Cursore a mano (vettoriale) o a triangolo (retro).
    pub hand: bool,
}

const fn th(frame: Frame, top: u32, bot: u32, alpha: u8, edge: u32, edge2: u32, bw: i32, round: i32, ink: u32, dim: u32, title: u32, sel: u32, shade: Option<u32>, font: i32, tile: i32) -> Theme {
    Theme { frame, top, bot, alpha, edge, edge2, bw, round, shadow: false, ink, dim, title, sel, shade, font, tile, hand: false }
}

/// Un tema per stile, nell'ordine di `Style`.
pub static THEMES: [Theme; 8] = [
    // Vettoriale: finestre blu arrotondate di sempre.
    Theme { shadow: true, hand: true, ..th(Frame::Vector, 0, 0, 255, 0, 0, 2, 10, 0xF2F4F8, 0x9AA6BC, 0xF2C230, 0x7FC8FF, None, 0, 0) },
    // 8 bit: riquadro nero, doppio bordo bianco, testo bianco.
    th(Frame::Double, 0x000000, 0x000000, 255, 0xFCFCFC, 0x000000, 2, 2, 0xFCFCFC, 0x989898, 0xF8B800, 0x58D8FC, None, 13, 16),
    // Portatile monocromo: fondo chiaro, bordo nero spesso, testo scuro.
    th(Frame::Double, 0xFFFFFF, 0xFFFFFF, 255, 0x000000, 0x000000, 2, 0, 0x000000, 0x505050, 0x000000, 0x000000, None, 11, 16),
    // Portatile a colori: crema, bordo scuro spesso, testo blu notte.
    th(Frame::Double, 0xFFF4DC, 0xFFF4DC, 255, 0x202850, 0x8890C8, 2, 1, 0x202850, 0x6870A0, 0xC03040, 0xD03040, None, 11, 16),
    // 16 bit: finestre blu sfumate a bordo bianco, testo con ombra.
    th(Frame::Line, 0x3050C8, 0x101860, 255, 0xF0F0F0, 0x000000, 2, 3, 0xFFFFFF, 0xA8B0D8, 0xFFE070, 0x80E0FF, Some(0x101030), 13, 16),
    // Portatile 32 bit: blu vivo, bordo chiaro arrotondato.
    th(Frame::Double, 0x3878F0, 0x1838A8, 240, 0xF8F8FF, 0x90B8FF, 1, 4, 0xFFFFFF, 0xC0D0F8, 0xFFE860, 0xFFE860, Some(0x102060), 12, 16),
    // 32 bit: grigio-blu traslucido retinato, filo chiaro sottile.
    th(Frame::Double, 0x50607C, 0x182030, 210, 0xD8DCE8, 0x404860, 1, 1, 0xF0F0F0, 0x98A0B0, 0xF0C860, 0x90D0FF, Some(0x000000), 13, 16),
    // CRPG: pannelli di pietra in rilievo, testo color pergamena.
    th(Frame::Bevel, 0x6E6A62, 0x6E6A62, 255, 0xC8BC9C, 0x141008, 3, 0, 0xEADCB4, 0xA89878, 0xE0B050, 0xF8E8A0, Some(0x000000), 0, 0),
];

pub fn theme(st: Style) -> &'static Theme {
    &THEMES[st as usize]
}

/// Finestra di gioco nel tema.
pub fn window<S: Surface + ?Sized>(s: &mut S, t: &Theme, x: i32, y: i32, w: i32, h: i32) {
    if t.frame == Frame::Vector {
        art::panel(s, x, y, w, h);
        return;
    }
    let r = t.round.min(w / 4).min(h / 4);
    if t.shadow {
        art::round_rect(s, x + 2, y + 2, w, h, r, 0, 120);
    }
    let b = t.bw;
    if t.frame == Frame::Bevel {
        // Lastra scura, poi rilievo: chiaro su e a sinistra, scuro giù e a destra.
        s.fill_rect(x, y, w, h, t.edge2);
        s.fill_rect(x + 1, y + 1, w - 2, h - 2, t.top);
        // Grana della pietra: puntini chiari e scuri, sempre uguali per la stessa finestra.
        let mut seed = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ (w * h) as u32;
        let (dark, light) = (mix(t.top, t.edge2, 110), mix(t.top, t.edge, 90));
        for i in 0..(w * h / 24).min(4000) {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let (px, py) = (x + b + (seed % (w - 2 * b).max(1) as u32) as i32, y + b + ((seed >> 16) % (h - 2 * b).max(1) as u32) as i32);
            s.fill_rect(px, py, 1 + (i & 1), 1, if i % 3 == 0 { light } else { dark });
        }
        s.fill_rect(x + 1, y + 1, w - 2, b - 1, t.edge);
        s.fill_rect(x + 1, y + 1, b - 1, h - 2, t.edge);
        s.fill_rect(x + 1, y + h - b, w - 2, b - 1, mix(t.edge2, t.bot, 90));
        s.fill_rect(x + w - b, y + 1, b - 1, h - 2, mix(t.edge2, t.bot, 90));
        // Fessura interna e chiodi agli angoli.
        let i = b + 1;
        ring(s, x + i, y + i, w - 2 * i, h - 2 * i, 0, 1, t.edge2);
        for (cx, cy) in [(x + 1, y + 1), (x + w - b, y + 1), (x + 1, y + h - b), (x + w - b, y + h - b)] {
            s.fill_rect(cx, cy, b - 1, b - 1, mix(t.edge, 0xFFF0C0, 120));
        }
        return;
    }
    art::gradient_rect(s, x, y, w, h, r, t.top, t.bot, t.alpha);
    ring(s, x, y, w, h, r, b, t.edge);
    if t.frame == Frame::Double {
        ring(s, x + b + 1, y + b + 1, w - 2 * b - 2, h - 2 * b - 2, (r - b).max(0), 1, t.edge2);
    }
}

/// Anello pieno spesso `b` lungo il bordo del rettangolo (arrotondato se `r` > 0).
fn ring<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, w: i32, h: i32, r: i32, b: i32, rgb: u32) {
    if w <= 2 * b || h <= 2 * b {
        return;
    }
    if r == 0 {
        s.fill_rect(x, y, w, b, rgb);
        s.fill_rect(x, y + h - b, w, b, rgb);
        s.fill_rect(x, y + b, b, h - 2 * b, rgb);
        s.fill_rect(x + w - b, y + b, b, h - 2 * b, rgb);
        return;
    }
    let mut p = Path::new();
    let (xf, yf, wf, hf, bf) = (x as f32, y as f32, w as f32, h as f32, b as f32);
    p.round_rect(xf, yf, wf, hf, r as f32, false);
    p.round_rect(xf + bf, yf + bf, wf - 2.0 * bf, hf - 2.0 * bf, (r - b).max(0) as f32, true);
    p.fill(s, rgb, 255);
}

/// Testo nel tema (con l'ombra dura se c'è). Ritorna la larghezza.
pub fn text<S: Surface + ?Sized>(s: &mut S, t: &Theme, x: i32, y: i32, size: i32, txt: &str, rgb: u32) -> i32 {
    if let Some(sh) = t.shade {
        let d = (size / 12).max(1);
        art::text(s, x + d, y + d, size, txt, sh);
    }
    art::text(s, x, y, size, txt, rgb)
}

/// Cursore nel riquadro (x, y) di lato `size`: mano vettoriale o triangolo pieno.
pub fn cursor<S: Surface + ?Sized>(s: &mut S, t: &Theme, x: i32, y: i32, size: i32) {
    if t.hand {
        art::cursor(s, x, y, size);
        return;
    }
    let (x, y, k) = (x as f32, y as f32, size as f32);
    let mut p = Path::new();
    p.polygon(&[(x + k * 0.2, y + k * 0.1), (x + k * 0.85, y + k * 0.5), (x + k * 0.2, y + k * 0.9)], false);
    if let Some(sh) = t.shade {
        let mut q = Path::new();
        q.polygon(&[(x + k * 0.2 + 1.0, y + k * 0.1 + 1.0), (x + k * 0.85 + 1.0, y + k * 0.5 + 1.0), (x + k * 0.2 + 1.0, y + k * 0.9 + 1.0)], false);
        q.fill(s, sh, 255);
    }
    p.fill(s, t.sel, 255);
}

/// Barra (PV, PM, tempo): quella vettoriale o un binario piatto con il filo del tema.
pub fn bar<S: Surface + ?Sized>(s: &mut S, t: &Theme, x: i32, y: i32, w: i32, h: i32, val: i32, max: i32, rgb: u32) {
    if t.frame == Frame::Vector {
        art::bar(s, x, y, w, h, val, max, rgb);
        return;
    }
    let h = h.max(3);
    s.fill_rect(x, y, w, h, t.edge2);
    let f = if max > 0 { ((w - 2) as i64 * val.clamp(0, max) as i64 / max as i64) as i32 } else { 0 };
    s.fill_rect(x + 1, y + 1, w - 2, h - 2, mix(t.bot, 0, 120));
    s.fill_rect(x + 1, y + 1, f, h - 2, rgb);
}

// ---------------------------------------------------------------- anteprima per l'editor

/// Superficie spostata e ritagliata dentro un'altra.
struct Sub<'a, S: Surface + ?Sized> {
    s: &'a mut S,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl<S: Surface + ?Sized> Surface for Sub<'_, S> {
    fn width(&self) -> i32 {
        self.w
    }
    fn height(&self) -> i32 {
        self.h
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.s.blend(self.x + x, self.y + y, rgb, a);
        }
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        if x1 > x0 && y1 > y0 {
            self.s.fill_rect(self.x + x0, self.y + y0, x1 - x0, y1 - y0, rgb);
        }
    }
    fn snap(&self) -> bool {
        self.s.snap()
    }
}

/// Anteprima dello stile del gioco nel riquadro (x, y, w, h): la partenza con l'eroe e una
/// finestra di dialogo. `cache` tiene buffer e tabella fra un disegno e l'altro.
pub fn preview<S: Surface + ?Sized>(s: &mut S, p: &Project, cache: &mut Screen, x: i32, y: i32, w: i32, h: i32) {
    let st = p.game.style;
    let mut sub = Sub { s, x, y, w, h };
    // Pixel almeno doppi, anche se il riquadro è più piccolo dello schermo della console.
    let low = res(st, w, h).map(|(lw, lh)| {
        let k = (w / lw).min(h / lh).max(2);
        (lw.min(w / k).max(1), lh.min(h / k).max(1))
    });
    match low {
        Some((lw, lh)) => {
            scene(&mut cache.begin(st, lw, lh), p, st, lw, lh);
            cache.present(&mut sub, w, h);
        }
        None => scene(&mut sub, p, st, w, h),
    }
}

fn scene<S: Surface + ?Sized>(s: &mut S, p: &Project, st: Style, w: i32, h: i32) {
    let t = theme(st);
    let ts = if t.tile > 0 { t.tile } else { (h / 7).max(16) };
    s.fill_rect(0, 0, w, h, 0x0B0D14);
    let start = &p.game.start;
    if let Some(m) = p.maps.iter().find(|m| m.id == start.map).or(p.maps.first()) {
        let (cx, cy) = (start.x as i32 * ts + ts / 2, start.y as i32 * ts + ts / 2);
        art::map_tiles(s, p, m, w / 2 - cx, h * 2 / 5 - cy, ts, 0);
        let look = p.game.party.first().and_then(|a| p.actor(a)).map(|a| a.look.as_str()).filter(|l| !l.is_empty()).unwrap_or("eroe");
        art::figure(s, p, look, Dir::Down, false, w / 2, h * 2 / 5 + ts / 2, ts);
    }
    let size = if t.font > 0 { t.font } else { (h / 14).max(8) };
    let u = (size * 3 / 5).max(3);
    let lh = size + size / 4 + 1;
    let bh = lh * 2 + 2 * u;
    window(s, t, u / 2, h - bh - u / 2, w - u, bh);
    let name = NAMES.get(st as usize).map_or("", |n| n.1);
    text(s, t, u / 2 + u, h - bh - u / 2 + u, size, name, t.title);
    text(s, t, u / 2 + u, h - bh - u / 2 + u + lh, size, "Si parte!", t.ink);
}

// ---------------------------------------------------------------- nomi ed editor

/// Stili con nome nel file e descrizione per l'editor.
pub const NAMES: &[(&str, &str)] = &[
    ("vettoriale", "Vettoriale"),
    ("8bit", "8 bit"),
    ("gb", "Portatile b/n"),
    ("gbc", "Portatile a colori"),
    ("16bit", "16 bit"),
    ("gba", "Portatile 32 bit"),
    ("32bit", "32 bit (poligoni)"),
    ("crpg", "CRPG PC anni '90"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::STYLES;

    #[test]
    fn nomi_e_temi_allineati() {
        for (i, (n, st)) in STYLES.iter().enumerate() {
            assert_eq!(*st as usize, i);
            assert_eq!(NAMES[i].0, *n);
        }
    }

    #[test]
    fn colori_15_bit() {
        for c in [0u32, 0xFFFFFF, 0x123456, 0x80FF01] {
            let e = expand(pack(c));
            for s in [0, 8, 16] {
                assert!((((e >> s) & 255) as i32 - ((c >> s) & 255) as i32).abs() <= 6);
            }
        }
    }

    #[test]
    fn buffer_riusato_e_ingrandito() {
        let mut scr = Screen::default();
        for st in [Style::Gb, Style::Bit8, Style::Bit16, Style::Gba, Style::Bit32, Style::Gbc, Style::Crpg] {
            let (lw, lh) = res(st, 1280, 800).unwrap();
            {
                let mut low = scr.begin(st, lw, lh);
                low.fill_rect(0, 0, lw, lh, 0x204080);
                low.fill_rect(10, 10, 20, 20, 0xFFFFFF);
            }
            let p0 = scr.px.as_ptr();
            let _ = scr.begin(st, lw, lh);
            assert_eq!(p0, scr.px.as_ptr(), "nessuna nuova allocazione");
            let mut px = vec![0u32; 1280 * 800];
            let mut s = art::Px { px: &mut px, w: 1280, h: 800 };
            scr.present(&mut s, 1280, 800);
            let k = (1280 / lw).min(800 / lh);
            let (ox, oy) = ((1280 - lw * k) / 2, (800 - lh * k) / 2);
            // Centro del quadrato bianco: chiaro; angolo dello schermo: banda nera o immagine.
            let c = px[((oy + 20 * k) * 1280 + ox + 20 * k) as usize];
            assert!((c >> 8 & 255) > 150, "{st:?}: {c:06x}");
            if st == Style::Gb {
                assert!(GREENS.contains(&c));
            }
        }
    }

    #[test]
    fn crpg_riempie_lo_schermo() {
        assert_eq!(res(Style::Crpg, 1280, 800), Some((640, 400)));
        assert_eq!(res(Style::Vettoriale, 1280, 800), None);
        assert_eq!(res(Style::Gb, 100, 100), Some((100, 100)));
    }
}
