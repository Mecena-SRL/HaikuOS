//! Lumen: sviluppo fotografico non distruttivo (alla Aperture/Lightroom). L'originale non
//! si tocca mai: ogni foto ha accanto un documento nascosto (`.<nome>.lumen`) con le sue
//! versioni (copie virtuali); ogni versione ha la ricetta, la cronologia dei passi
//! (annulla/ripeti) e le istantanee. La ricetta è testo, una riga `chiave valore` per
//! ogni regolazione diversa dal neutro; si sviluppa con `prisma::image::ops`.
//! Strumenti MCP in `tools` (`lumen_*`).
mod tools;
pub use tools::tools;

use alloc::{format, string::String, vec::Vec};
use prisma::image::ops::{self, Adjust, Filter, Histogram};
use prisma::image::{self, Format};
use prisma::Image;

/// Regolazione: chiave nel testo, etichetta, minimo, massimo, neutro.
pub struct Param {
    pub key: &'static str,
    pub label: &'static str,
    pub min: i32,
    pub max: i32,
    pub def: i32,
}

const fn p(key: &'static str, label: &'static str, min: i32, max: i32, def: i32) -> Param {
    Param { key, label, min, max, def }
}

/// Le regolazioni, nell'ordine di `Recipe::v` (vedi le costanti qui sotto). Valori interi:
/// l'esposizione in centesimi di stop, il raddrizzamento in decimi di grado, il ritaglio
/// in decimillesimi della foto, le tinte in gradi, il resto in centesimi.
pub const PARAMS: [Param; N] = [
    p("esposizione", "Esposizione", -500, 500, 0),
    p("contrasto", "Contrasto", -100, 100, 0),
    p("luci", "Luci", -100, 100, 0),
    p("ombre", "Ombre", -100, 100, 0),
    p("bianchi", "Bianchi", -100, 100, 0),
    p("neri", "Neri", -100, 100, 0),
    p("brillantezza", "Brillantezza", -100, 100, 0),
    p("chiarezza", "Chiarezza", -100, 100, 0),
    p("vividezza", "Vividezza", -100, 100, 0),
    p("saturazione", "Saturazione", -100, 100, 0),
    p("temperatura", "Temperatura", -100, 100, 0),
    p("tinta", "Tinta", -100, 100, 0),
    p("viraggio-luci", "Tinta delle luci", 0, 359, 40),
    p("viraggio-luci-forza", "Luci", 0, 100, 0),
    p("viraggio-ombre", "Tinta delle ombre", 0, 359, 210),
    p("viraggio-ombre-forza", "Ombre", 0, 100, 0),
    p("viraggio-bilanciamento", "Bilanciamento", -100, 100, 0),
    p("nitidezza", "Nitidezza", 0, 150, 0),
    p("nitidezza-raggio", "Raggio", 5, 30, 10),
    p("rumore", "Rumore luminanza", 0, 100, 0),
    p("rumore-colore", "Rumore colore", 0, 100, 0),
    p("vignetta", "Vignettatura", -100, 100, 0),
    p("vignetta-centro", "Punto medio", 0, 100, 50),
    p("grana", "Grana", 0, 100, 0),
    p("grana-dimensione", "Dimensione grana", 10, 100, 25),
    p("bianconero", "Bianco e nero", 0, 4, 0),
    p("raddrizza", "Raddrizza", -450, 450, 0),
    p("rotazione", "Rotazione", 0, 3, 0),
    p("rifletti", "Rifletti", 0, 1, 0),
    p("capovolgi", "Capovolgi", 0, 1, 0),
    p("ritaglio-x", "Ritaglio X", 0, 10000, 0),
    p("ritaglio-y", "Ritaglio Y", 0, 10000, 0),
    p("ritaglio-l", "Larghezza", 1, 10000, 10000),
    p("ritaglio-a", "Altezza", 1, 10000, 10000),
    p("proporzione", "Proporzioni", 0, 7, 0),
    p("obiettivo-distorsione", "Distorsione", -100, 100, 0),
    p("obiettivo-vignetta", "Vignettatura dell'obiettivo", 0, 100, 0),
];
pub const N: usize = 37;

pub const EXPOSURE: usize = 0;
pub const CONTRAST: usize = 1;
pub const HIGHLIGHTS: usize = 2;
pub const SHADOWS: usize = 3;
pub const WHITES: usize = 4;
pub const BLACKS: usize = 5;
pub const BRILLIANCE: usize = 6;
pub const CLARITY: usize = 7;
pub const VIBRANCE: usize = 8;
pub const SATURATION: usize = 9;
pub const TEMP: usize = 10;
pub const TINT: usize = 11;
pub const SPLIT: usize = 12;
pub const SHARPEN: usize = 17;
pub const NOISE: usize = 19;
pub const NOISE_COLOR: usize = 20;
pub const VIGNETTE: usize = 21;
pub const GRAIN: usize = 23;
pub const MONO: usize = 25;
/// Da qui in poi la geometria e l'obiettivo: restano quando si applica un preset.
pub const STRAIGHTEN: usize = 26;
pub const ROTATE: usize = 27;
pub const FLIP_H: usize = 28;
pub const FLIP_V: usize = 29;
pub const CROP: usize = 30;
pub const ASPECT: usize = 34;
pub const LENS: usize = 35;

/// Sezioni dell'ispettore: chiave (per `lumen_reset`), titolo, regolazioni.
/// «curva» e «colore» non hanno regolazioni in `v` (curve e miscelatore a parte).
pub const SECTIONS: [(&str, &str, core::ops::Range<usize>); 11] = [
    ("base", "Base", 0..7),
    ("presenza", "Presenza", 7..10),
    ("bianco", "Bilanciamento del bianco", 10..12),
    ("curva", "Curva tonale", 0..0),
    ("colore", "Colore", 0..0),
    ("viraggio", "Viraggio diviso", 12..17),
    ("dettaglio", "Dettaglio", 17..21),
    ("effetti", "Effetti", 21..25),
    ("bianconero", "Bianco e nero", 25..26),
    ("obiettivo", "Correzioni obiettivo", 35..37),
    ("ritaglio", "Ritaglio", 26..35),
];

/// Tinte del miscelatore (righe `colore <tinta> t s l`).
pub const HUES: [&str; 8] = ["rossi", "arancioni", "gialli", "verdi", "acqua", "blu", "viola", "magenta"];
/// Canali delle curve: generale, rosso, verde, blu.
pub const CURVES: [&str; 4] = ["curva", "curva-rosso", "curva-verde", "curva-blu"];
/// Filtri del bianco e nero (1..=4).
pub const MONO_NAMES: [&str; 5] = ["Spento", "Neutro", "Filtro rosso", "Filtro verde", "Filtro blu"];
/// Proporzioni del ritaglio: nome, larghezza, altezza (0 = libera, 1:0 = originale).
pub const ASPECTS: [(&str, u32, u32); 8] = [("Libera", 0, 0), ("Originale", 1, 0), ("1:1", 1, 1), ("4:3", 4, 3), ("3:2", 3, 2), ("16:9", 16, 9), ("5:4", 5, 4), ("4:5", 4, 5)];

/// Tipi di maschera per le regolazioni locali.
pub const MASK_KINDS: [&str; 3] = ["radiale", "lineare", "pennello"];
/// Regolazioni di una maschera (indici in `PARAMS`).
pub const MASK_ADJ: [usize; 6] = [EXPOSURE, CONTRAST, SHADOWS, SATURATION, TEMP, CLARITY];

/// Regolazione locale: dove (forma in decimillesimi della foto sviluppata) e cosa.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mask {
    /// 0 radiale, 1 lineare (sfuma da `g[0..2]` a `g[2..4]`), 2 pennello.
    pub kind: u8,
    /// Radiale: centro x, y e raggi x, y; lineare: punto pieno e punto nullo.
    pub g: [i32; 4],
    /// Sfumatura del bordo 0..=100 (radiale e pennello).
    pub feather: i32,
    pub invert: bool,
    /// Pennello: raggio in decimillesimi del lato lungo e i punti delle pennellate.
    pub size: i32,
    pub brush: Vec<(i32, i32)>,
    /// Valori delle regolazioni `MASK_ADJ`.
    pub adj: [i32; 6],
}

impl Mask {
    pub fn new(kind: u8) -> Mask {
        let g = match kind {
            0 => [5000, 5000, 2500, 2500],
            1 => [5000, 0, 5000, 5000],
            _ => [0; 4],
        };
        Mask { kind: kind.min(2), g, feather: 50, size: 600, ..Default::default() }
    }

    /// Peso 0..=1 della maschera su ogni pixel di un'immagine w×h.
    pub fn weights(&self, w: u32, h: u32) -> Vec<f32> {
        let (fw, fh) = (w as f32, h as f32);
        let px = |v: i32, n: f32| v as f32 * n / 10000.0;
        let f = (self.feather as f32 / 100.0).clamp(0.02, 1.0);
        let ss = |a: f32, b: f32, x: f32| {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let mut o = alloc::vec![0.0f32; (w * h) as usize];
        match self.kind {
            0 => {
                let (cx, cy, rx, ry) = (px(self.g[0], fw), px(self.g[1], fh), px(self.g[2], fw).max(1.0), px(self.g[3], fh).max(1.0));
                for (i, v) in o.iter_mut().enumerate() {
                    let (x, y) = ((i as u32 % w) as f32 + 0.5, (i as u32 / w) as f32 + 0.5);
                    let d = ops::m::sqrt(((x - cx) / rx) * ((x - cx) / rx) + ((y - cy) / ry) * ((y - cy) / ry));
                    *v = 1.0 - ss(1.0 - f, 1.0, d);
                }
            }
            1 => {
                let (ax, ay, bx, by) = (px(self.g[0], fw), px(self.g[1], fh), px(self.g[2], fw), px(self.g[3], fh));
                let (dx, dy) = (bx - ax, by - ay);
                let l2 = (dx * dx + dy * dy).max(1.0);
                for (i, v) in o.iter_mut().enumerate() {
                    let (x, y) = ((i as u32 % w) as f32 + 0.5, (i as u32 / w) as f32 + 0.5);
                    *v = 1.0 - ss(0.0, 1.0, ((x - ax) * dx + (y - ay) * dy) / l2);
                }
            }
            _ => {
                let r = (self.size as f32 * fw.max(fh) / 10000.0).max(1.0);
                for &(bx, by) in &self.brush {
                    let (cx, cy) = (px(bx, fw), px(by, fh));
                    let (x0, x1) = (((cx - r).max(0.0)) as u32, ((cx + r + 1.0) as u32).min(w));
                    let (y0, y1) = (((cy - r).max(0.0)) as u32, ((cy + r + 1.0) as u32).min(h));
                    for y in y0..y1 {
                        for x in x0..x1 {
                            let (ddx, ddy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                            let k = 1.0 - ss(1.0 - f, 1.0, ops::m::sqrt(ddx * ddx + ddy * ddy) / r);
                            let v = &mut o[(y * w + x) as usize];
                            *v = v.max(k);
                        }
                    }
                }
            }
        }
        if self.invert {
            o.iter_mut().for_each(|v| *v = 1.0 - *v);
        }
        o
    }

    /// Riga del testo della ricetta.
    fn text(&self) -> String {
        let mut s = format!("maschera {} {} {} {} {} {} {} {}", MASK_KINDS[self.kind as usize], self.g[0], self.g[1], self.g[2], self.g[3], self.feather, self.invert as u8, self.size);
        for a in self.adj {
            s += &format!(" {a}");
        }
        s += "\n";
        if !self.brush.is_empty() {
            s += &format!("pennellata {}\n", self.brush.iter().map(|(x, y)| format!("{x},{y}")).collect::<Vec<_>>().join(" "));
        }
        s
    }
}

/// Correttivo: copia (o ripara, adattando il colore) il disco di centro `x, y` e raggio `r`
/// prendendolo da `sx, sy`. Decimillesimi della foto sviluppata (`r` del lato lungo).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: i32,
    pub y: i32,
    pub r: i32,
    pub sx: i32,
    pub sy: i32,
    pub clone: bool,
}

/// Ricetta di sviluppo.
#[derive(Debug, Clone, PartialEq)]
pub struct Recipe {
    pub v: [i32; N],
    /// Miscelatore: per tinta [tinta, saturazione, luminanza], -100..=100.
    pub hsl: [[i32; 3]; 8],
    /// Punti delle curve (ingresso, uscita); vuota = identità.
    pub curves: [Vec<(u8, u8)>; 4],
    /// Regolazioni locali e correttivi (della foto: restano con i preset).
    pub masks: Vec<Mask>,
    pub spots: Vec<Spot>,
}

impl Default for Recipe {
    fn default() -> Recipe {
        Recipe { v: PARAMS.map(|p| p.def), hsl: [[0; 3]; 8], curves: Default::default(), masks: Vec::new(), spots: Vec::new() }
    }
}

fn parse_points(s: &str) -> Option<Vec<(u8, u8)>> {
    let mut v: Vec<(u8, u8)> = s.split_whitespace().map(|p| p.split_once(',').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).collect::<Option<_>>()?;
    v.sort_by_key(|p| p.0);
    v.dedup_by_key(|p| p.0);
    (v.len() >= 2).then_some(v)
}

pub fn points_text(v: &[(u8, u8)]) -> String {
    v.iter().map(|(a, b)| format!("{a},{b}")).collect::<Vec<_>>().join(" ")
}

impl Recipe {
    pub fn get(&self, key: &str) -> Option<i32> {
        PARAMS.iter().position(|p| p.key == key).map(|i| self.v[i])
    }
    /// Imposta una regolazione (limitata al suo intervallo).
    pub fn set(&mut self, i: usize, v: i32) {
        self.v[i] = v.clamp(PARAMS[i].min, PARAMS[i].max);
    }
    pub fn is_default(&self) -> bool {
        *self == Recipe::default()
    }
    /// Regolazioni spostate dal neutro (il ritaglio conta una volta), per «N modifiche».
    pub fn changes(&self) -> usize {
        let moved = |i: usize| self.v[i] != PARAMS[i].def;
        let v = (0..N).filter(|&i| !(CROP..CROP + 4).contains(&i) && moved(i)).count() + (CROP..CROP + 4).any(moved) as usize;
        v + self.hsl.iter().filter(|h| **h != [0; 3]).count() + self.curves.iter().filter(|c| !c.is_empty()).count() + self.masks.len() + self.spots.len()
    }
    /// Regolazioni di una sezione ancora al neutro.
    pub fn section_default(&self, s: usize) -> bool {
        let d = Recipe::default();
        match SECTIONS[s].0 {
            "curva" => self.curves.iter().all(|c| c.is_empty()),
            "colore" => self.hsl == d.hsl,
            _ => SECTIONS[s].2.clone().all(|i| self.v[i] == d.v[i]),
        }
    }
    /// Riporta al neutro una sezione (per chiave) o tutto (`"tutto"`).
    pub fn reset(&mut self, key: &str) -> Result<(), String> {
        let d = Recipe::default();
        if key == "tutto" {
            *self = d;
            return Ok(());
        }
        if self.reset_local(key) {
            return Ok(());
        }
        let s = SECTIONS.iter().find(|s| s.0 == key).ok_or_else(|| format!("sezione sconosciuta / unknown section: {key}"))?;
        match key {
            "curva" => self.curves = d.curves,
            "colore" => self.hsl = d.hsl,
            _ => s.2.clone().for_each(|i| self.v[i] = d.v[i]),
        }
        Ok(())
    }
    /// Toglie tutte le maschere (`"maschere"`) o tutti i correttivi (`"correttivo"`).
    pub fn reset_local(&mut self, key: &str) -> bool {
        match key {
            "maschere" => self.masks.clear(),
            "correttivo" => self.spots.clear(),
            _ => return false,
        }
        true
    }
    /// L'aspetto (tutto tranne la geometria): per copiare/incollare e per i preset.
    pub fn look(&self, from: &Recipe) -> Recipe {
        let mut o = from.clone();
        o.v[STRAIGHTEN..].copy_from_slice(&self.v[STRAIGHTEN..]);
        (o.masks, o.spots) = (self.masks.clone(), self.spots.clone());
        o
    }
    /// Applica un preset: l'aspetto torna neutro, poi le righe del preset; la geometria resta.
    pub fn apply_preset(&mut self, text: &str) {
        *self = self.look(&Recipe::from_text(text).unwrap_or_default());
    }

    /// Una riga per ogni regolazione diversa dal neutro.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        for (p, v) in PARAMS.iter().zip(self.v) {
            if v != p.def {
                s += &format!("{} {v}\n", p.key);
            }
        }
        for (h, a) in HUES.iter().zip(self.hsl) {
            if a != [0; 3] {
                s += &format!("colore {h} {} {} {}\n", a[0], a[1], a[2]);
            }
        }
        for (k, c) in CURVES.iter().zip(&self.curves) {
            if !c.is_empty() {
                s += &format!("{k} {}\n", points_text(c));
            }
        }
        for m in &self.masks {
            s += &m.text();
        }
        for p in &self.spots {
            s += &format!("toppa {} {} {} {} {} {}\n", p.x, p.y, p.r, p.sx, p.sy, p.clone as u8);
        }
        s
    }
    pub fn from_text(s: &str) -> Result<Recipe, String> {
        let mut r = Recipe::default();
        for line in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
            r.line(line).ok_or_else(|| format!("riga rotta / bad line: {line}"))?;
        }
        Ok(r)
    }
    /// Legge una riga `chiave valore`.
    pub fn line(&mut self, line: &str) -> Option<()> {
        let (k, v) = line.split_once(' ')?;
        if let Some(i) = PARAMS.iter().position(|p| p.key == k) {
            self.set(i, v.trim().parse().ok()?);
        } else if let Some(i) = CURVES.iter().position(|c| *c == k) {
            self.curves[i] = parse_points(v)?;
        } else if k == "maschera" {
            let mut f = v.split_whitespace();
            let name = f.next()?;
            let kind = MASK_KINDS.iter().position(|m| *m == name)? as u8;
            let mut n: Vec<i32> = f.map(|x| x.parse().ok()).collect::<Option<_>>()?;
            n.resize(13, 0);
            let c = |v: i32| v.clamp(-20000, 30000);
            self.masks.push(Mask { kind, g: [c(n[0]), c(n[1]), c(n[2]), c(n[3])], feather: n[4].clamp(0, 100), invert: n[5] != 0, size: n[6].clamp(10, 5000), brush: Vec::new(), adj: core::array::from_fn(|i| n[7 + i].clamp(PARAMS[MASK_ADJ[i]].min, PARAMS[MASK_ADJ[i]].max)) });
        } else if k == "pennellata" {
            let m = self.masks.last_mut()?;
            for p in v.split_whitespace() {
                let (x, y) = p.split_once(',')?;
                m.brush.push((x.parse().ok()?, y.parse().ok()?));
            }
        } else if k == "toppa" {
            let n: Vec<i32> = v.split_whitespace().map(|x| x.parse().ok()).collect::<Option<_>>()?;
            let [x, y, r, sx, sy, c] = n[..] else { return None };
            self.spots.push(Spot { x, y, r: r.clamp(10, 3000), sx, sy, clone: c != 0 });
        } else if k == "colore" {
            let mut f = v.split_whitespace();
            let name = f.next()?;
            let h = HUES.iter().position(|h| *h == name)?;
            for a in self.hsl[h].iter_mut() {
                *a = f.next()?.parse::<i32>().ok()?.clamp(-100, 100);
            }
        } else {
            return None;
        }
        Some(())
    }

    /// Rettangolo di ritaglio in pixel su un'immagine w×h (già orientata).
    pub fn crop_px(&self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let c = |i: usize, n: u32| (self.v[CROP + i] as u64 * n as u64 / 10000) as u32;
        let (x, y) = (c(0, w).min(w - 1), c(1, h).min(h - 1));
        (x, y, c(2, w).clamp(1, w - x), c(3, h).clamp(1, h - y))
    }
    pub fn cropped(&self) -> bool {
        self.v[CROP..CROP + 4] != [0, 0, 10000, 10000]
    }
    /// Dimensioni dopo rotazione a quarti.
    pub fn oriented(&self, w: u32, h: u32) -> (u32, u32) {
        if self.v[ROTATE] % 2 == 1 { (h, w) } else { (w, h) }
    }
    /// Ruota di un quarto (`d` = 1 orario, -1 antiorario), ritaglio compreso.
    pub fn turn(&mut self, d: i32) {
        self.v[ROTATE] = (self.v[ROTATE] + d).rem_euclid(4);
        let c = &mut self.v[CROP..CROP + 4];
        let n = if d > 0 { [10000 - c[1] - c[3], c[0], c[3], c[2]] } else { [c[1], 10000 - c[0] - c[2], c[3], c[2]] };
        c.copy_from_slice(&n);
    }
    /// Rifletti (orizzontale) o capovolgi, ritaglio compreso.
    pub fn flip(&mut self, horizontal: bool) {
        let (f, i) = if horizontal { (FLIP_H, 0) } else { (FLIP_V, 1) };
        self.v[f] ^= 1;
        self.v[CROP + i] = 10000 - self.v[CROP + i] - self.v[CROP + i + 2];
    }
    /// Proporzioni bloccate (larghezza, altezza) su una foto orientata w×h; `None` = libere.
    /// Sulle foto verticali i formati orizzontali si girano.
    pub fn aspect_ratio(&self, w: u32, h: u32) -> Option<(u32, u32)> {
        match ASPECTS[self.v[ASPECT].clamp(0, 7) as usize] {
            (_, 0, _) => None,
            (_, _, 0) => Some((w, h)),
            (_, x, y) if w < h && x > y => Some((y, x)),
            (_, x, y) => Some((x, y)),
        }
    }
    /// Imposta le proporzioni `a` (indice in `ASPECTS`) sul ritaglio centrato più grande,
    /// per una foto orientata w×h.
    pub fn set_aspect(&mut self, a: usize, w: u32, h: u32) {
        self.v[ASPECT] = a.min(7) as i32;
        let Some((aw, ah)) = self.aspect_ratio(w, h) else { return };
        // in decimillesimi: l/a = (aw/ah) * (h/w)
        let k = aw as u64 * h as u64 * 10000 / (ah as u64 * w as u64).max(1);
        let (cw, ch) = if k <= 10000 { (k as i32, 10000) } else { (10000, (10000 * 10000 / k) as i32) };
        self.v[CROP..CROP + 4].copy_from_slice(&[(10000 - cw) / 2, (10000 - ch) / 2, cw, ch]);
    }

    /// Valore leggibile di una regolazione ("+0,30", "12°", "−8").
    pub fn show(&self, i: usize) -> String {
        show(i, self.v[i])
    }
}

/// Valore leggibile della regolazione `i`.
pub fn show(i: usize, v: i32) -> String {
    let sign = if v > 0 { "+" } else if v < 0 { "−" } else { "" };
    let a = v.abs();
    match i {
        EXPOSURE => format!("{sign}{},{:02}", a / 100, a % 100),
        STRAIGHTEN => format!("{sign}{},{}°", a / 10, a % 10),
        12 | 14 => format!("{v}°"),
        18 => format!("{},{} px", v / 10, v % 10),
        MONO => MONO_NAMES[v.clamp(0, 4) as usize].into(),
        _ if PARAMS[i].min < 0 => format!("{sign}{a}"),
        _ => format!("{v}"),
    }
}

// ---------------------------------------------------------------- sviluppo

/// Geometria: rotazione a quarti, riflessi, raddrizzamento e ritaglio.
pub fn geometry(img: &Image, r: &Recipe) -> Image {
    let v = &r.v;
    let lensed;
    let img = if v[LENS] != 0 || v[LENS + 1] != 0 {
        lensed = ops::lens(img, v[LENS] as f32 / 100.0, v[LENS + 1] as f32 / 100.0);
        &lensed
    } else {
        img
    };
    let mut o = match v[ROTATE] {
        1 => ops::rotate90(img),
        3 => ops::rotate270(img),
        _ => img.clone(),
    };
    if v[ROTATE] == 2 {
        ops::rotate180(&mut o);
    }
    if v[FLIP_H] != 0 {
        ops::flip_h(&mut o);
    }
    if v[FLIP_V] != 0 {
        ops::flip_v(&mut o);
    }
    if v[STRAIGHTEN] != 0 {
        o = ops::straighten(&o, v[STRAIGHTEN] as f32 / 10.0);
    }
    if r.cropped() && o.w > 0 && o.h > 0 {
        let (x, y, w, h) = r.crop_px(o.w, o.h);
        o = ops::crop(&o, x, y, w, h);
    }
    o
}

/// Toni, colore, dettaglio ed effetti. `scale`: pixel di quest'immagine per pixel
/// dell'originale (le anteprime sono più piccole: i raggi si riducono con loro).
pub fn tone(img: &mut Image, r: &Recipe, scale: f32) {
    heal(img, &r.spots);
    let f = |i: usize| r.v[i] as f32 / 100.0;
    let b = f(BRILLIANCE);
    let a = Adjust {
        exposure: f(EXPOSURE),
        contrast: f(CONTRAST) * 0.5 - b * 0.1,
        highlights: f(HIGHLIGHTS) - b * 0.35,
        shadows: f(SHADOWS) + b * 0.45,
        saturation: f(SATURATION),
        vibrance: f(VIBRANCE),
        temperature: f(TEMP),
        tint: f(TINT),
    };
    if a != Adjust::default() {
        ops::adjust(img, &a);
    }
    if r.v[WHITES] != 0 || r.v[BLACKS] != 0 || r.curves.iter().any(|c| !c.is_empty()) {
        let lut = |i: usize| if r.curves[i].is_empty() { core::array::from_fn(|k| k as u8) } else { ops::curve(&r.curves[i]) };
        let m = ops::compose(&ops::whites_blacks(f(WHITES), f(BLACKS)), &lut(0));
        ops::apply_luts(img, &ops::compose(&m, &lut(1)), &ops::compose(&m, &lut(2)), &ops::compose(&m, &lut(3)));
    }
    let side = img.w.max(img.h) as f32;
    for m in r.masks.iter().filter(|m| m.adj != [0; 6]) {
        local(img, m, side);
    }
    ops::clarity(img, f(CLARITY) + b * 0.25, side * 0.012);
    ops::hsl(img, &r.hsl.map(|a| a.map(|v| v as f32 / 100.0)));
    ops::split_tone(img, (r.v[SPLIT] as f32, f(SPLIT + 1)), (r.v[SPLIT + 2] as f32, f(SPLIT + 3)), f(SPLIT + 4));
    if r.v[MONO] > 0 {
        ops::black_white(img, [ops::BW_NEUTRAL, ops::BW_RED, ops::BW_GREEN, ops::BW_BLUE][r.v[MONO] as usize - 1]);
    }
    ops::denoise_ycc(img, f(NOISE), f(NOISE_COLOR), (1.5 * scale).max(0.5));
    if r.v[SHARPEN] > 0 {
        ops::sharpen(img, f(SHARPEN), (r.v[SHARPEN + 1] as f32 / 10.0 * scale).max(0.5), 2);
    }
    if r.v[VIGNETTE] != 0 {
        ops::vignette(img, f(VIGNETTE), f(VIGNETTE + 1), 0.7);
    }
    // nelle riduzioni la grana resta della sua misura e si attenua come farebbe la media
    let gs = r.v[GRAIN + 1] as f32 / 10.0 * scale;
    ops::grain(img, f(GRAIN) * gs.min(1.0), gs.max(1.0), 0x1F35);
}

/// Una regolazione locale: la copia regolata si mescola all'immagine col peso della maschera.
fn local(img: &mut Image, m: &Mask, side: f32) {
    let a = |k: usize| m.adj[k] as f32 / 100.0;
    let mut o = img.clone();
    ops::adjust(&mut o, &Adjust { exposure: a(0), contrast: a(1) * 0.5, shadows: a(2), saturation: a(3), temperature: a(4), ..Default::default() });
    ops::clarity(&mut o, a(5), side * 0.012);
    for ((p, q), w) in img.px.iter_mut().zip(&o.px).zip(m.weights(img.w, img.h)) {
        if w > 0.002 {
            let mix = |s: u32| {
                let (x, y) = (((*p >> s) & 255) as f32, ((q >> s) & 255) as f32);
                ((x + (y - x) * w + 0.5) as u32).min(255) << s
            };
            *p = *p & 0xFF00_0000 | mix(16) | mix(8) | mix(0);
        }
    }
}

/// Media del colore sull'anello tra `r0` e `r1` pixel attorno a (cx, cy).
fn ring_mean(img: &Image, cx: f32, cy: f32, r0: f32, r1: f32) -> [f32; 3] {
    let (mut s, mut n) = ([0.0f32; 3], 0.0f32);
    let (x0, x1) = ((cx - r1).max(0.0) as u32, ((cx + r1 + 1.0) as u32).min(img.w));
    let (y0, y1) = ((cy - r1).max(0.0) as u32, ((cy + r1 + 1.0) as u32).min(img.h));
    for y in y0..y1 {
        for x in x0..x1 {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d2 = dx * dx + dy * dy;
            if d2 >= r0 * r0 && d2 <= r1 * r1 {
                let p = img.px[(y * img.w + x) as usize];
                for (k, sh) in [16, 8, 0].into_iter().enumerate() {
                    s[k] += ((p >> sh) & 255) as f32;
                }
                n += 1.0;
            }
        }
    }
    s.map(|v| v / n.max(1.0))
}

/// Correttivi: ogni disco prende i pixel dalla sua sorgente, con il bordo sfumato; in
/// «ripara» il colore si adatta a quello attorno al punto.
pub fn heal(img: &mut Image, spots: &[Spot]) {
    if spots.is_empty() || img.px.is_empty() {
        return;
    }
    let (fw, fh) = (img.w as f32, img.h as f32);
    let side = fw.max(fh);
    for sp in spots {
        let src = img.clone();
        let (cx, cy, r) = (sp.x as f32 * fw / 10000.0, sp.y as f32 * fh / 10000.0, (sp.r as f32 * side / 10000.0).max(1.0));
        let (ox, oy) = (sp.sx as f32 * fw / 10000.0 - cx, sp.sy as f32 * fh / 10000.0 - cy);
        let off = if sp.clone {
            [0.0; 3]
        } else {
            let (a, b) = (ring_mean(&src, cx, cy, r, r * 1.35), ring_mean(&src, cx + ox, cy + oy, r, r * 1.35));
            [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
        };
        let (x0, x1) = ((cx - r).max(0.0) as u32, ((cx + r + 1.0) as u32).min(img.w));
        let (y0, y1) = ((cy - r).max(0.0) as u32, ((cy + r + 1.0) as u32).min(img.h));
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = ops::m::sqrt(dx * dx + dy * dy) / r;
                if d >= 1.0 {
                    continue;
                }
                let t = ((d - 0.55) / 0.45).clamp(0.0, 1.0);
                let w = 1.0 - t * t * (3.0 - 2.0 * t);
                let (sx, sy) = (((x as f32 + ox) as i32).clamp(0, img.w as i32 - 1), ((y as f32 + oy) as i32).clamp(0, img.h as i32 - 1));
                let q = src.px[(sy as u32 * img.w + sx as u32) as usize];
                let p = &mut img.px[(y * img.w + x) as usize];
                let mut o = *p & 0xFF00_0000;
                for (k, sh) in [16, 8, 0].into_iter().enumerate() {
                    let (a, b) = (((*p >> sh) & 255) as f32, ((q >> sh) & 255) as f32 + off[k]);
                    o |= ((a + (b - a) * w).clamp(0.0, 255.0) as u32) << sh;
                }
                *p = o;
            }
        }
    }
}

/// Sorgente automatica per un correttivo in (x, y) di raggio r (decimillesimi): tra otto
/// direzioni, il disco vicino dentro la foto col colore più simile all'intorno del punto.
pub fn auto_source(img: &Image, x: i32, y: i32, r: i32) -> (i32, i32) {
    let (fw, fh) = (img.w.max(1) as f32, img.h.max(1) as f32);
    let rp = (r as f32 * fw.max(fh) / 10000.0).max(1.0);
    let (cx, cy) = (x as f32 * fw / 10000.0, y as f32 * fh / 10000.0);
    let want = ring_mean(img, cx, cy, rp, rp * 1.35);
    let mut best = (f32::MAX, (x, y));
    for k in 0..8 {
        let a = k as f32 * core::f32::consts::FRAC_PI_4;
        let (sx, sy) = (cx + ops::m::cos(a) * rp * 2.4, cy + ops::m::sin(a) * rp * 2.4);
        if sx - rp < 0.0 || sy - rp < 0.0 || sx + rp > fw || sy + rp > fh {
            continue;
        }
        let m = ring_mean(img, sx, sy, 0.0, rp);
        let d = (0..3).map(|i| (m[i] - want[i]).abs()).sum::<f32>();
        if d < best.0 {
            best = (d, ((sx * 10000.0 / fw) as i32, (sy * 10000.0 / fh) as i32));
        }
    }
    if best.0 == f32::MAX {
        // punto vicino al bordo: verso il centro
        let dx = if x > 5000 { -1 } else { 1 };
        best.1 = (x + dx * (r * 24 / 10) * (fw.max(fh) / fw) as i32, y);
    }
    best.1
}

/// Sviluppo completo di `img` (originale o sua riduzione, `scale` come in `tone`).
pub fn develop(img: &Image, r: &Recipe, scale: f32) -> Image {
    let mut o = geometry(img, r);
    tone(&mut o, r, scale);
    o
}

/// «Auto»: esposizione, bianchi, neri e un po' di vividezza dall'istogramma.
pub fn auto(img: &Image, r: &mut Recipe) {
    let h = ops::histogram(img);
    let n: u64 = h.luma.iter().map(|&v| v as u64).sum::<u64>().max(1);
    let mean = h.luma.iter().enumerate().map(|(i, &v)| i as u64 * v as u64).sum::<u64>() as f32 / n as f32 / 255.0;
    let (lo, hi) = (Histogram::percentile(&h.luma, 0.005) as i32, Histogram::percentile(&h.luma, 0.995) as i32);
    let ev = ops::m::ln(0.46 / mean.max(0.02)) / core::f32::consts::LN_2;
    r.set(EXPOSURE, (ev * 70.0) as i32);
    r.set(WHITES, (250 - hi) * 2);
    r.set(BLACKS, -lo * 2);
    r.set(CONTRAST, if hi - lo < 180 { 15 } else { 5 });
    r.set(VIBRANCE, 15);
}

/// Contagocce del bilanciamento del bianco: temperatura e tinta che rendono neutro
/// il colore `px` dell'originale.
pub fn white_balance(px: u32) -> (i32, i32) {
    let lin = |s: u32| ops::m::pow(((px >> s) & 255).max(1) as f32 / 255.0, 2.2);
    let (r, g, b) = (lin(16), lin(8), lin(0));
    // stesso modello di `ops::adjust`: guadagni 1 ± 0.3 t sugli estremi, 1 − 0.2 n sul verde
    let t = ((b - r) / (0.3 * (r + b))).clamp(-1.0, 1.0);
    let n = ((1.0 - r * (1.0 + 0.3 * t) / g) / 0.2).clamp(-1.0, 1.0);
    ((t * 100.0) as i32, (n * 100.0) as i32)
}

/// Preset: gruppo, nome, ricetta. Il nome si usa anche con `lumen_preset`.
pub const PRESETS: [(&str, &str, &str); 14] = [
    ("Colore", "Naturale", "contrasto 8\nvividezza 18\nchiarezza 8\n"),
    ("Colore", "Vivido", "contrasto 20\nvividezza 40\nsaturazione 12\nchiarezza 15\nneri -10\n"),
    ("Colore", "Teal & Orange", "contrasto 15\nviraggio-luci 32\nviraggio-luci-forza 45\nviraggio-ombre 195\nviraggio-ombre-forza 55\ncolore verdi -40 -30 0\ncolore blu -20 10 -10\nvividezza 10\n"),
    ("Colore", "Caldo", "temperatura 30\ntinta 6\nvividezza 10\n"),
    ("Colore", "Freddo", "temperatura -30\nchiarezza 10\n"),
    ("Pellicola", "Portra", "temperatura 12\nsaturazione -12\nluci -25\nombre 18\ncurva 0,10 128,132 255,248\ngrana 18\n"),
    ("Pellicola", "Kodachrome", "contrasto 30\nsaturazione 18\ncolore rossi 0 20 -10\ncolore blu -10 25 -15\nneri -15\ngrana 12\n"),
    ("Pellicola", "Sbiadito", "contrasto -20\nsaturazione -25\ncurva 0,40 128,130 255,238\n"),
    ("Pellicola", "Vintage", "temperatura 25\nsaturazione -30\ncurva-blu 0,40 255,215\ncurva 0,22 255,242\nvignetta -35\ngrana 30\n"),
    ("Pellicola", "Cromo", "contrasto 25\nsaturazione 15\nchiarezza 20\nluci -15\nvignetta -20\n"),
    ("Bianco e nero", "B&N Neutro", "bianconero 1\ncontrasto 15\nchiarezza 10\n"),
    ("Bianco e nero", "B&N Noir", "bianconero 2\ncontrasto 45\nneri -30\nvignetta -45\ngrana 20\n"),
    ("Bianco e nero", "B&N Morbido", "bianconero 3\ncontrasto -15\ncurva 0,28 255,240\n"),
    ("Bianco e nero", "Seppia", "bianconero 1\nviraggio-luci 38\nviraggio-luci-forza 55\nviraggio-ombre 28\nviraggio-ombre-forza 45\ncurva 0,14 255,246\n"),
];

pub fn preset(name: &str) -> Option<&'static str> {
    PRESETS.iter().find(|p| p.1.eq_ignore_ascii_case(name)).map(|p| p.2)
}

// ---------------------------------------------------------------- esportazione

/// Impostazioni di esportazione.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Export {
    pub jpeg: bool,
    /// Qualità JPEG 1..=100.
    pub quality: u8,
    /// Lato lungo in pixel; 0 = dimensioni originali.
    pub long_edge: u32,
    /// Nitidezza per lo schermo: 0 nessuna, 1 normale, 2 alta.
    pub sharpen: u8,
}

impl Default for Export {
    fn default() -> Export {
        Export { jpeg: true, quality: 90, long_edge: 0, sharpen: 0 }
    }
}

/// Lati lunghi proposti: nome e pixel (0 = originale).
pub const SIZES: [(&str, u32); 4] = [("Originale", 0), ("Grande · 2048", 2048), ("Schermo · 1080", 1080), ("Piccola · 640", 640)];

/// Nome del file esportato: il nome della foto senza estensione, `suffix`, l'estensione.
pub fn export_name(photo: &str, suffix: &str, jpeg: bool) -> String {
    let n = photo.rsplit('/').next().unwrap_or(photo);
    format!("{}{suffix}.{}", n.rsplit_once('.').map_or(n, |x| x.0), if jpeg { "jpg" } else { "png" })
}

/// Sviluppa l'originale e lo codifica: geometria a piena risoluzione, poi la riduzione
/// (Lanczos), poi toni ed effetti alla misura finale.
pub fn export(img: &Image, r: &Recipe, e: &Export) -> Result<(Image, Vec<u8>), String> {
    let mut o = geometry(img, r);
    let mut scale = 1.0;
    let side = o.w.max(o.h);
    if e.long_edge > 0 && e.long_edge < side {
        scale = e.long_edge as f32 / side as f32;
        let (w, h) = (((o.w as f32 * scale) as u32).max(1), ((o.h as f32 * scale) as u32).max(1));
        o = ops::resize(&o, w, h, Filter::Lanczos3);
    }
    tone(&mut o, r, scale);
    if e.sharpen > 0 {
        ops::sharpen(&mut o, 0.35 * e.sharpen as f32, 0.7, 1);
    }
    let b = image::encode(&o, if e.jpeg { Format::Jpeg } else { Format::Png }, e.quality.clamp(1, 100)).map_err(|e| format!("codifica / encode: {e:?}"))?;
    Ok((o, b))
}

// ---------------------------------------------------------------- documento

/// Passi tenuti in cronologia per versione.
pub const HISTORY: usize = 60;

/// Una versione (copia virtuale): cronologia dei passi, posizione, istantanee.
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    pub name: String,
    /// (descrizione, ricetta dopo il passo); il primo è «Importazione».
    pub steps: Vec<(String, Recipe)>,
    pub at: usize,
    pub snaps: Vec<(String, Recipe)>,
}

impl Version {
    pub fn new(name: &str, r: Recipe) -> Version {
        Version { name: name.into(), steps: alloc::vec![("Importazione".into(), r)], at: 0, snaps: Vec::new() }
    }
    pub fn recipe(&self) -> &Recipe {
        &self.steps[self.at].1
    }
    /// Nuovo passo (se cambia qualcosa): i passi annullati si perdono.
    pub fn commit(&mut self, label: &str, r: Recipe) -> bool {
        if *self.recipe() == r {
            return false;
        }
        self.steps.truncate(self.at + 1);
        self.steps.push((label.into(), r));
        if self.steps.len() > HISTORY {
            self.steps.remove(1);
        }
        self.at = self.steps.len() - 1;
        true
    }
    pub fn undo(&mut self) -> bool {
        let ok = self.at > 0;
        self.at -= ok as usize;
        ok
    }
    pub fn redo(&mut self) -> bool {
        let ok = self.at + 1 < self.steps.len();
        self.at += ok as usize;
        ok
    }
}

/// Documento di una foto: il percorso dell'originale e le sue versioni.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    pub photo: String,
    pub versions: Vec<Version>,
    pub cur: usize,
}

/// Nome del documento accanto alla foto: `cartella/.nome.lumen` (nascosto).
pub fn sidecar(photo: &str) -> String {
    match photo.rsplit_once('/') {
        Some((d, n)) => format!("{d}/.{n}.lumen"),
        None => format!(".{photo}.lumen"),
    }
}

impl Doc {
    pub fn new(photo: &str) -> Doc {
        Doc { photo: photo.into(), versions: alloc::vec![Version::new("Originale", Recipe::default())], cur: 0 }
    }
    pub fn version(&self) -> &Version {
        &self.versions[self.cur]
    }
    pub fn version_mut(&mut self) -> &mut Version {
        &mut self.versions[self.cur]
    }
    pub fn recipe(&self) -> &Recipe {
        self.version().recipe()
    }
    /// Copia virtuale della versione attiva (stessa ricetta, cronologia nuova).
    pub fn duplicate(&mut self, name: &str) {
        let v = Version::new(name, self.recipe().clone());
        self.versions.insert(self.cur + 1, v);
        self.cur += 1;
    }
    /// Nome libero per una nuova copia: «Copia 1», «Copia 2»…
    pub fn free_name(&self) -> String {
        (1..).map(|i| format!("Copia {i}")).find(|n| self.versions.iter().all(|v| v.name != *n)).unwrap()
    }
    /// Toglie una versione (ne resta sempre una).
    pub fn remove(&mut self, i: usize) -> bool {
        if self.versions.len() < 2 || i >= self.versions.len() {
            return false;
        }
        self.versions.remove(i);
        self.cur = self.cur.min(self.versions.len() - 1);
        true
    }

    pub fn to_text(&self) -> String {
        let mut s = format!("lumen 1\nfoto {}\n", self.photo);
        for v in &self.versions {
            s += &format!("versione {}\n", v.name);
            for (l, r) in &v.steps {
                s += &format!("passo {l}\n{}", r.to_text());
            }
            for (l, r) in &v.snaps {
                s += &format!("istantanea {l}\n{}", r.to_text());
            }
            s += &format!("punto {}\n", v.at);
        }
        s + &format!("attiva {}\n", self.cur)
    }
    pub fn from_text(s: &str) -> Result<Doc, String> {
        let mut d = Doc { photo: String::new(), versions: Vec::new(), cur: 0 };
        // blocco in corso: true = istantanea, false = passo
        let mut snap = false;
        for line in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let bad = || format!("riga rotta / bad line: {line}");
            let (k, v) = line.split_once(' ').unwrap_or((line, ""));
            let ver = d.versions.last_mut();
            match (k, ver) {
                ("lumen", _) => {}
                ("foto", _) => d.photo = v.into(),
                ("versione", _) => d.versions.push(Version { name: v.into(), steps: Vec::new(), at: 0, snaps: Vec::new() }),
                ("passo", Some(x)) => {
                    x.steps.push((v.into(), Recipe::default()));
                    snap = false;
                }
                ("istantanea", Some(x)) => {
                    x.snaps.push((v.into(), Recipe::default()));
                    snap = true;
                }
                ("punto", Some(x)) => x.at = v.parse().map_err(|_| bad())?,
                ("attiva", _) => d.cur = v.parse().map_err(|_| bad())?,
                (_, Some(x)) => {
                    let block = if snap { x.snaps.last_mut() } else { x.steps.last_mut() };
                    block.and_then(|b| b.1.line(line)).ok_or_else(bad)?;
                }
                _ => return Err(bad()),
            }
        }
        for v in d.versions.iter_mut() {
            if v.steps.is_empty() {
                v.steps.push(("Importazione".into(), Recipe::default()));
            }
            v.at = v.at.min(v.steps.len() - 1);
        }
        if d.versions.is_empty() {
            d.versions.push(Version::new("Originale", Recipe::default()));
        }
        d.cur = d.cur.min(d.versions.len() - 1);
        Ok(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo() -> Image {
        let mut img = Image::new(40, 30);
        for (i, p) in img.px.iter_mut().enumerate() {
            let (x, y) = (i as u32 % 40, i as u32 / 40);
            *p = 0xFF00_0000 | (x * 6) << 16 | (y * 8) << 8 | 0x60;
        }
        img
    }

    #[test]
    fn recipe_text_roundtrip() {
        let mut r = Recipe::default();
        assert_eq!(r.to_text(), "");
        r.set(EXPOSURE, 30);
        r.set(TEMP, -20);
        r.set(CONTRAST, 900);
        r.hsl[5] = [10, -20, 5];
        r.curves[0] = alloc::vec![(0, 10), (128, 140), (255, 255)];
        let t = r.to_text();
        assert_eq!(t, "esposizione 30\ncontrasto 100\ntemperatura -20\ncolore blu 10 -20 5\ncurva 0,10 128,140 255,255\n");
        assert_eq!(Recipe::from_text(&t).unwrap(), r);
        assert!(Recipe::from_text("boh 3").is_err());
        assert!(Recipe::from_text("curva 3,3").is_err());
        assert_eq!(show(EXPOSURE, -125), "−1,25");
        assert_eq!(show(STRAIGHTEN, 15), "+1,5°");
        r.reset("base").unwrap();
        assert_eq!(r.v[EXPOSURE], 0);
        assert!(!r.section_default(4) && r.section_default(0));
        assert!(r.reset("boh").is_err());
    }

    #[test]
    fn develop_and_geometry() {
        let img = photo();
        let mut r = Recipe::default();
        assert_eq!(develop(&img, &r, 1.0), img);
        r.set_aspect(4, 40, 30);
        r.turn(1);
        assert_eq!(r.v[ROTATE..ROTATE + 1].iter().chain(&r.v[CROP..CROP + 4]).copied().collect::<alloc::vec::Vec<_>>(), [1, 556, 0, 8888, 10000]);
        r.turn(-1);
        r.flip(true);
        r.flip(true);
        assert_eq!(r.v[CROP..CROP + 4], [0, 556, 10000, 8888]);
        r.reset("ritaglio").unwrap();
        r.set(ROTATE, 1);
        r.set_aspect(2, 30, 40);
        let o = develop(&img, &r, 1.0);
        assert_eq!((o.w, o.h), (30, 30));
        r.set(EXPOSURE, 100);
        r.set(MONO, 1);
        r.set(VIGNETTE, -50);
        r.set(GRAIN, 30);
        r.set(SHARPEN, 60);
        r.set(NOISE, 40);
        r.set(CLARITY, 30);
        r.set(SPLIT + 1, 40);
        r.hsl[0] = [20, 20, 20];
        r.curves[2] = alloc::vec![(0, 0), (128, 100), (255, 255)];
        let o = develop(&img, &r, 0.5);
        let c = o.px[15 * 30 + 15];
        assert!((c >> 16) & 255 > 0x50, "più chiara: {c:08X}");
        // anteprima del preset: geometria salvata
        let mut q = r.clone();
        q.apply_preset(preset("vivido").unwrap());
        assert_eq!((q.v[ROTATE], q.v[MONO], q.v[CONTRAST]), (1, 0, 20));
        assert_eq!(r.look(&q).v[EXPOSURE], 0);
        for p in PRESETS {
            Recipe::from_text(p.2).unwrap();
        }
    }

    #[test]
    fn auto_wb_export() {
        let mut dark = photo();
        dark.px.iter_mut().for_each(|p| *p = 0xFF00_0000 | (*p & 0xFF_FFFF) >> 2 & 0x3F3F3F);
        let mut r = Recipe::default();
        auto(&dark, &mut r);
        assert!(r.v[EXPOSURE] > 50, "{}", r.v[EXPOSURE]);
        let (t, n) = white_balance(0xFFA0_9078);
        assert!(t < -20 && n.abs() < 100, "{t} {n}");
        let mut img = photo();
        img.px.iter_mut().for_each(|p| *p = 0xFFA0_9078);
        r = Recipe::default();
        (r.v[TEMP], r.v[TINT]) = (t, n);
        let o = develop(&img, &r, 1.0).px[0];
        let (cr, cb) = ((o >> 16) & 255, o & 255);
        assert!(cr.abs_diff(cb) < 24, "neutro: {o:08X}");
        let (o, b) = export(&photo(), &r, &Export { long_edge: 20, sharpen: 1, ..Default::default() }).unwrap();
        assert_eq!((o.w, o.h), (20, 15));
        assert_eq!(image::sniff(&b), Some(Format::Jpeg));
    }

    #[test]
    fn masks_spots_lens() {
        let img = photo();
        let mut r = Recipe::default();
        let mut m = Mask::new(0);
        m.adj[0] = 100;
        r.masks.push(m.clone());
        let mut l = Mask::new(1);
        (l.adj[3], l.invert) = (-100, true);
        r.masks.push(l);
        let mut b = Mask::new(2);
        b.brush = alloc::vec![(1000, 1000), (1500, 1200)];
        b.adj[4] = 50;
        r.masks.push(b);
        r.spots.push(Spot { x: 5000, y: 5000, r: 800, sx: 2000, sy: 5000, clone: false });
        r.set(LENS, 30);
        r.set(NOISE_COLOR, 40);
        let t = r.to_text();
        assert!(t.contains("maschera radiale 5000 5000 2500 2500 50 0 600 100 0 0 0 0 0\n") && t.contains("pennellata 1000,1000 1500,1200\n") && t.contains("toppa 5000 5000 800 2000 5000 0\n"), "{t}");
        assert_eq!(Recipe::from_text(&t).unwrap(), r);
        assert_eq!(r.changes(), 6);
        // il centro della maschera radiale si schiarisce, gli angoli no
        let w = m.weights(40, 30);
        assert!(w[15 * 40 + 20] > 0.99 && w[0] < 0.01);
        let mut only = Recipe::default();
        only.masks.push(m);
        let o = develop(&img, &only, 1.0);
        let lum = |p: u32| (p >> 16 & 255) + (p >> 8 & 255) + (p & 255);
        assert!(lum(o.px[15 * 40 + 20]) > lum(img.px[15 * 40 + 20]) + 30 && o.px[0] == img.px[0]);
        // i preset e le impostazioni incollate tengono maschere e correttivi
        let mut q = r.clone();
        q.apply_preset(preset("Vivido").unwrap());
        assert_eq!((q.masks.len(), q.spots.len(), q.v[LENS]), (3, 1, 30));
        assert!(q.reset_local("maschere") && q.masks.is_empty());
        // correttivo: una macchia scura sparisce
        let mut sp = Image::new(40, 40);
        sp.px.iter_mut().for_each(|p| *p = 0xFF80_9070);
        sp.px[20 * 40 + 20] = 0xFF00_0000;
        let src = auto_source(&sp, 5000, 5000, 600);
        assert_ne!(src, (5000, 5000));
        heal(&mut sp, &[Spot { x: 5000, y: 5000, r: 600, sx: src.0, sy: src.1, clone: false }]);
        assert!(sp.px[20 * 40 + 20] & 0xFF_FFFF == 0x80_9070, "{:08X}", sp.px[20 * 40 + 20]);
        develop(&img, &r, 0.5);
    }

    #[test]
    fn doc_versions_history() {
        let mut d = Doc::new("Immagini/mare.png");
        let mut r = d.recipe().clone();
        r.set(EXPOSURE, 40);
        assert!(d.version_mut().commit("Esposizione", r.clone()));
        assert!(!d.version_mut().commit("Esposizione", r.clone()));
        r.set(CONTRAST, 10);
        d.version_mut().commit("Contrasto", r.clone());
        d.version_mut().snaps.push(("Prova".into(), r.clone()));
        assert!(d.version_mut().undo());
        assert_eq!(d.recipe().v[CONTRAST], 0);
        d.duplicate("Copia 1");
        assert_eq!((d.cur, d.versions.len(), d.recipe().v[EXPOSURE]), (1, 2, 40));
        assert_eq!(d.free_name(), "Copia 2");
        let t = d.to_text();
        assert_eq!(Doc::from_text(&t).unwrap(), d);
        assert!(t.starts_with("lumen 1\nfoto Immagini/mare.png\nversione Originale\npasso Importazione\npasso Esposizione\nesposizione 40\n"));
        assert_eq!(sidecar("Immagini/mare.png"), "Immagini/.mare.png.lumen");
        assert!(d.remove(0) && !d.remove(0));
        for _ in 0..HISTORY + 5 {
            r.v[EXPOSURE] += 1;
            d.version_mut().commit("x", r.clone());
        }
        assert_eq!(d.version().steps.len(), HISTORY);
        assert_eq!(d.version().steps[0].0, "Importazione");
    }
}
