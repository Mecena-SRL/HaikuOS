//! Pagina Colore: nodi di correzione in serie (ruote lift/gamma/gain, saturazione, curva,
//! qualificatore HSL, LUT 3D `.cube`) e gli strumenti di misura calcolati dai fotogrammi veri:
//! forma d'onda, parata RGB, vettorscopio, istogramma.
use super::num;
use alloc::{format, string::String, vec, vec::Vec};
use prisma::audio::math::{floor, pow, sqrt};
use prisma::image::ops;
use prisma::Image;

/// Qualificatore HSL: quali pixel (tinta, larghezza, saturazione minima, luce da–a, morbidezza,
/// in gradi e percento) e cosa farne (sposta la tinta, saturazione ed esposizione in percento).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Qual {
    pub hue: u16,
    pub width: u16,
    pub sat: u8,
    pub lo: u8,
    pub hi: u8,
    pub soft: u8,
    pub dhue: i16,
    pub dsat: i16,
    pub dexp: i16,
}
impl Default for Qual {
    fn default() -> Qual {
        Qual { hue: 30, width: 40, sat: 15, lo: 5, hi: 95, soft: 30, dhue: 0, dsat: 0, dexp: 0 }
    }
}

/// Un nodo: ruote (rosso, verde, blu, generale; -100..=100), saturazione, curva generale,
/// qualificatore, LUT (`builtin:<nome>` o nome di un file `.cube`), spento.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub lift: [i16; 4],
    pub gamma: [i16; 4],
    pub gain: [i16; 4],
    pub sat: i16,
    pub curve: Vec<(u8, u8)>,
    pub qual: Option<Qual>,
    pub lut: String,
    pub off: bool,
}

/// LUT incluse: nome, etichetta.
pub const BUILTIN: [(&str, &str); 5] = [("teal-orange", "Teal & Orange"), ("bleach", "Bleach bypass"), ("film", "Pellicola calda"), ("night", "Notte americana"), ("mono", "Argento")];

fn nums(k: &str, v: &str) -> Result<Vec<i64>, String> {
    v.split(',').map(|x| num(k, x)).collect()
}

impl Node {
    pub fn is_neutral(&self) -> bool {
        self.off || (*self == Node { off: self.off, ..Node::default() })
    }
    /// `lift:0,0,0,0;gamma:..;gain:..;sat:n;curve:x/y,..;qual:h,w,s,lo,hi,soft,dh,ds,de;lut:nome;off:1`
    pub fn text(&self) -> String {
        let mut v: Vec<String> = Vec::new();
        let w = |n: &str, a: &[i16; 4]| format!("{n}:{},{},{},{}", a[0], a[1], a[2], a[3]);
        for (n, a) in [("lift", &self.lift), ("gamma", &self.gamma), ("gain", &self.gain)] {
            if *a != [0; 4] {
                v.push(w(n, a));
            }
        }
        if self.sat != 0 {
            v.push(format!("sat:{}", self.sat));
        }
        if !self.curve.is_empty() {
            v.push(format!("curve:{}", self.curve.iter().map(|(x, y)| format!("{x}/{y}")).collect::<Vec<_>>().join(",")));
        }
        if let Some(q) = self.qual {
            v.push(format!("qual:{},{},{},{},{},{},{},{},{}", q.hue, q.width, q.sat, q.lo, q.hi, q.soft, q.dhue, q.dsat, q.dexp));
        }
        if !self.lut.is_empty() {
            v.push(format!("lut:{}", self.lut));
        }
        if self.off {
            v.push("off:1".into());
        }
        if v.is_empty() {
            "neutral".into()
        } else {
            v.join(";")
        }
    }
    pub fn parse(s: &str) -> Result<Node, String> {
        let mut n = Node::default();
        for part in s.split(';').filter(|p| !p.is_empty() && *p != "neutral") {
            let (k, v) = part.split_once(':').ok_or_else(|| format!("nodo rotto / bad node: {part}"))?;
            n.set(k, v)?;
        }
        Ok(n)
    }
    /// Una proprietà: `lift`, `gamma`, `gain` (4 numeri o `canale=v`), `sat`, `curve`, `qual`, `lut`, `off`.
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        let wheel = |a: &mut [i16; 4]| -> Result<(), String> {
            let x = nums(k, v)?;
            if x.len() != 4 {
                return Err(format!("{k}: 4 numeri (r,g,b,generale) / 4 numbers"));
            }
            *a = core::array::from_fn(|i| x[i].clamp(-100, 100) as i16);
            Ok(())
        };
        match k {
            "lift" => wheel(&mut self.lift)?,
            "gamma" => wheel(&mut self.gamma)?,
            "gain" => wheel(&mut self.gain)?,
            "sat" => self.sat = num(k, v)?.clamp(-100, 100) as i16,
            "curve" => {
                self.curve = Vec::new();
                for p in v.split(',').filter(|p| !p.is_empty() && *p != "none") {
                    let (x, y) = p.split_once('/').ok_or_else(|| format!("curve: x/y ({p})"))?;
                    self.curve.push((num(k, x)?.clamp(0, 255) as u8, num(k, y)?.clamp(0, 255) as u8));
                }
                self.curve.sort();
                self.curve.dedup_by_key(|p| p.0);
            }
            "qual" if v == "none" => self.qual = None,
            "qual" => {
                let x = nums(k, v)?;
                if x.len() != 9 {
                    return Err("qual: 9 numeri / 9 numbers".into());
                }
                self.qual = Some(Qual {
                    hue: x[0].rem_euclid(360) as u16,
                    width: x[1].clamp(1, 180) as u16,
                    sat: x[2].clamp(0, 100) as u8,
                    lo: x[3].clamp(0, 100) as u8,
                    hi: x[4].clamp(0, 100) as u8,
                    soft: x[5].clamp(0, 100) as u8,
                    dhue: x[6].clamp(-180, 180) as i16,
                    dsat: x[7].clamp(-100, 100) as i16,
                    dexp: x[8].clamp(-100, 100) as i16,
                });
            }
            "lut" => self.lut = if v == "none" { String::new() } else { crate::mcp::field(v, ";")?.into() },
            "off" => self.off = !matches!(v, "0" | "false" | "no"),
            _ => return Err(format!("proprietà del nodo sconosciuta / unknown node property: {k}")),
        }
        Ok(())
    }

    /// Le tre tabelle per canale delle ruote e della curva.
    pub fn tables(&self) -> [[u8; 256]; 3] {
        let cv = (!self.curve.is_empty()).then(|| {
            let mut p = vec![(0u8, 0u8)];
            p.extend_from_slice(&self.curve);
            p.push((255, 255));
            p.dedup_by_key(|q| q.0);
            ops::curve(&p)
        });
        core::array::from_fn(|c| {
            let l = (self.lift[c] + self.lift[3]) as f32 / 200.0;
            let g = 1.0 + (self.gain[c] + self.gain[3]) as f32 / 100.0;
            let e = pow(2.0, -((self.gamma[c] + self.gamma[3]) as f32) / 100.0);
            core::array::from_fn(|v| {
                let x = v as f32 / 255.0;
                let y = (x * g + l * (1.0 - x)).clamp(0.0, 1.0);
                let o = (pow(y, e) * 255.0 + 0.5) as usize;
                cv.map_or(o as u8, |t| t[o.min(255)])
            })
        })
    }

    /// Applica il nodo; `lut` dà la LUT per nome.
    pub fn apply(&self, img: &mut Image, lut: Option<&Lut>) {
        if self.off {
            return;
        }
        let t = self.tables();
        let ident = t.iter().all(|c| c.iter().enumerate().all(|(i, &v)| v as usize == i));
        let s = 1.0 + self.sat as f32 / 100.0;
        for p in img.px.iter_mut() {
            let mut c = [(*p >> 16) & 255, (*p >> 8) & 255, *p & 255];
            if !ident {
                c = core::array::from_fn(|k| t[k][c[k] as usize] as u32);
            }
            let mut f = c.map(|v| v as f32 / 255.0);
            if self.sat != 0 {
                let y = 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2];
                f = f.map(|v| (y + (v - y) * s).clamp(0.0, 1.0));
            }
            if let Some(q) = self.qual {
                let m = mask(&q, f);
                if m > 0.0 {
                    let (h, sa, v) = to_hsv(f);
                    let h = wrap(h + q.dhue as f32, 360.0);
                    let sa = (sa * (1.0 + q.dsat as f32 / 100.0)).clamp(0.0, 1.0);
                    let v = (v * pow(2.0, q.dexp as f32 / 50.0)).clamp(0.0, 1.0);
                    let o = from_hsv(h, sa, v);
                    f = core::array::from_fn(|k| f[k] + (o[k] - f[k]) * m);
                }
            }
            if let Some(l) = lut {
                f = l.sample(f);
            }
            *p = 0xFF00_0000 | f.iter().fold(0, |a, &v| a << 8 | (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
        }
    }
}

/// Quanto un colore (0..1) cade nel qualificatore: 0..1.
pub fn mask(q: &Qual, f: [f32; 3]) -> f32 {
    let (h, s, v) = to_hsv(f);
    let soft = q.soft as f32 / 100.0;
    let d = (h - q.hue as f32).abs();
    let d = d.min(360.0 - d);
    let half = q.width as f32 / 2.0;
    let edge = |x: f32, w: f32| if w <= 0.0 { (x <= 0.0) as u8 as f32 } else { (1.0 - x / w).clamp(0.0, 1.0) };
    let mh = edge(d - half, half * soft + 1.0);
    let ms = edge(q.sat as f32 / 100.0 - s, 0.1 * soft + 0.01);
    let y = v * 100.0;
    let ml = edge((q.lo as f32 - y).max(y - q.hi as f32), 10.0 * soft + 0.5);
    mh * ms * ml
}

/// Il mascherino del qualificatore (bianco = scelto), per vederlo nel visore.
pub fn matte(img: &Image, q: &Qual) -> Image {
    let px = img.px.iter().map(|&p| {
        let m = (mask(q, [(p >> 16) & 255, (p >> 8) & 255, p & 255].map(|v| v as f32 / 255.0)) * 255.0) as u32;
        0xFF00_0000 | m * 0x01_0101
    });
    Image { w: img.w, h: img.h, px: px.collect() }
}

/// Resto sempre positivo (in `no_std` non c'è `rem_euclid` sui float).
fn wrap(x: f32, m: f32) -> f32 {
    x - floor(x / m) * m
}

pub fn to_hsv(f: [f32; 3]) -> (f32, f32, f32) {
    let (mx, mn) = (f[0].max(f[1]).max(f[2]), f[0].min(f[1]).min(f[2]));
    let d = mx - mn;
    let h = if d <= 1e-6 {
        0.0
    } else if mx == f[0] {
        60.0 * wrap((f[1] - f[2]) / d, 6.0)
    } else if mx == f[1] {
        60.0 * ((f[2] - f[0]) / d + 2.0)
    } else {
        60.0 * ((f[0] - f[1]) / d + 4.0)
    };
    (h, if mx <= 0.0 { 0.0 } else { d / mx }, mx)
}
pub fn from_hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let c = v * s;
    let hp = h / 60.0;
    let x = c * (1.0 - (wrap(hp, 2.0) - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

/// Applica tutti i nodi di una clip; `lut(nome)` trova le LUT dei file.
pub fn apply_all(img: &mut Image, nodes: &[Node], mut lut: impl FnMut(&str) -> Option<alloc::rc::Rc<Lut>>) {
    for n in nodes.iter().filter(|n| !n.is_neutral()) {
        let l = if n.lut.is_empty() {
            None
        } else if let Some(b) = n.lut.strip_prefix("builtin:") {
            Lut::builtin(b).map(alloc::rc::Rc::new)
        } else {
            lut(&n.lut)
        };
        n.apply(img, l.as_deref());
    }
}

// ---------------------------------------------------------------- LUT 3D

/// LUT 3D: `n`³ colori, il rosso che corre più veloce (come nei file `.cube`).
#[derive(Debug, Clone, PartialEq)]
pub struct Lut {
    pub n: usize,
    pub data: Vec<[f32; 3]>,
    pub title: String,
}

impl Lut {
    pub fn identity(n: usize) -> Lut {
        Lut::from_fn(n, |c| c)
    }
    pub fn from_fn(n: usize, f: impl Fn([f32; 3]) -> [f32; 3]) -> Lut {
        let k = (n - 1) as f32;
        let mut data = Vec::with_capacity(n * n * n);
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    data.push(f([r as f32 / k, g as f32 / k, b as f32 / k]));
                }
            }
        }
        Lut { n, data, title: String::new() }
    }

    /// Legge un file `.cube` (Adobe/Resolve): `LUT_3D_SIZE`, `DOMAIN_MIN/MAX`, `TITLE`, righe r g b.
    pub fn parse(s: &str) -> Result<Lut, String> {
        let (mut n, mut lo, mut hi, mut title) = (0usize, [0f32; 3], [1f32; 3], String::new());
        let mut data = Vec::new();
        for l in s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let mut w = l.split_whitespace();
            let k = w.next().unwrap_or("");
            let f3 = |w: core::str::SplitWhitespace| -> Result<[f32; 3], String> {
                let v: Vec<f32> = w.map(|x| x.parse::<f32>().map_err(|_| format!("numero rotto / bad number: {l}"))).collect::<Result<_, _>>()?;
                v.get(..3).map(|v| [v[0], v[1], v[2]]).ok_or_else(|| format!("servono tre numeri / need three numbers: {l}"))
            };
            match k {
                "TITLE" => title = l[5..].trim().trim_matches('"').into(),
                "LUT_3D_SIZE" => n = w.next().and_then(|x| x.parse().ok()).filter(|&n| (2..=129).contains(&n)).ok_or("LUT_3D_SIZE non valido / invalid")?,
                "LUT_1D_SIZE" => return Err("LUT 1D non supportate / 1D LUTs not supported".into()),
                "DOMAIN_MIN" => lo = f3(w)?,
                "DOMAIN_MAX" => hi = f3(w)?,
                "LUT_3D_INPUT_RANGE" => {
                    let v = f3(l.split_whitespace())?;
                    (lo, hi) = ([v[1]; 3], [v[2]; 3]);
                }
                _ if k.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') => data.push(f3(l.split_whitespace())?),
                _ => {}
            }
        }
        if n == 0 {
            return Err("manca LUT_3D_SIZE / missing LUT_3D_SIZE".into());
        }
        if data.len() != n * n * n {
            return Err(format!("attesi {} colori, trovati {} / expected {} entries", n * n * n, data.len(), n * n * n));
        }
        // dominio diverso da 0..1: si riporta tutto a 0..1
        if lo != [0.0; 3] || hi != [1.0; 3] {
            for d in data.iter_mut() {
                *d = core::array::from_fn(|k| (d[k] - lo[k]) / (hi[k] - lo[k]).max(1e-6));
            }
        }
        Ok(Lut { n, data, title })
    }

    /// Scrive la LUT come `.cube`.
    pub fn to_cube(&self) -> String {
        let mut o = format!("TITLE \"{}\"\nLUT_3D_SIZE {}\n", self.title, self.n);
        for d in &self.data {
            o += &format!("{:.6} {:.6} {:.6}\n", d[0], d[1], d[2]);
        }
        o
    }

    /// Colore (0..1) attraverso la LUT, interpolazione trilineare.
    pub fn sample(&self, c: [f32; 3]) -> [f32; 3] {
        let k = (self.n - 1) as f32;
        let p = c.map(|v| v.clamp(0.0, 1.0) * k);
        let i0 = p.map(|v| (floor(v) as usize).min(self.n - 2));
        let t: [f32; 3] = core::array::from_fn(|j| p[j] - i0[j] as f32);
        let at = |r: usize, g: usize, b: usize| self.data[(b * self.n + g) * self.n + r];
        let mut o = [0f32; 3];
        for (dr, dg, db) in [(0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0), (0, 0, 1), (1, 0, 1), (0, 1, 1), (1, 1, 1)] {
            let w = (if dr == 1 { t[0] } else { 1.0 - t[0] }) * (if dg == 1 { t[1] } else { 1.0 - t[1] }) * (if db == 1 { t[2] } else { 1.0 - t[2] });
            let v = at(i0[0] + dr, i0[1] + dg, i0[2] + db);
            o = core::array::from_fn(|j| o[j] + v[j] * w);
        }
        o
    }

    pub fn apply(&self, img: &mut Image) {
        for p in img.px.iter_mut() {
            let f = self.sample([(*p >> 16) & 255, (*p >> 8) & 255, *p & 255].map(|v| v as f32 / 255.0));
            *p = 0xFF00_0000 | f.iter().fold(0, |a, &v| a << 8 | (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
        }
    }

    /// Le LUT creative incluse.
    pub fn builtin(name: &str) -> Option<Lut> {
        let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let s = |x: f32| x * x * (3.0 - 2.0 * x);
        let mut l = match name {
            // ombre verso il verde acqua, pelle e luci verso l'arancio
            "teal-orange" => Lut::from_fn(17, |c| {
                let y = luma(c);
                let w = s(y);
                let t = [c[0] * 0.85 + 0.0, c[1] * 0.95 + 0.04, c[2] * 0.95 + 0.08];
                let o = [c[0] * 1.08 + 0.04, c[1] * 1.0 + 0.01, c[2] * 0.82];
                core::array::from_fn(|k| (t[k] * (1.0 - w) + o[k] * w).clamp(0.0, 1.0))
            }),
            "bleach" => Lut::from_fn(17, |c| {
                let y = s(luma(c));
                c.map(|v| (0.55 * (y + (v - y) * 0.4) + 0.45 * s(v)).clamp(0.0, 1.0))
            }),
            "film" => Lut::from_fn(17, |c| [s(c[0]) * 0.9 + c[0] * 0.1 + 0.03, c[1] * 0.97 + 0.02, c[2] * 0.85 + 0.03].map(|v| v.clamp(0.0, 1.0))),
            // notte americana: scura, blu, poco satura
            "night" => Lut::from_fn(17, |c| {
                let y = luma(c);
                [y * 0.45 + c[0] * 0.05, y * 0.55 + c[1] * 0.05, y * 0.8 + c[2] * 0.1 + 0.03].map(|v| pow(v.clamp(0.0, 1.0), 1.3))
            }),
            "mono" => Lut::from_fn(17, |c| {
                let y = s(luma(c));
                [y * 0.98, y, y * 1.03].map(|v| v.clamp(0.0, 1.0))
            }),
            _ => return None,
        };
        l.title = BUILTIN.iter().find(|b| b.0 == name)?.1.into();
        Some(l)
    }
}

// ---------------------------------------------------------------- strumenti di misura

/// Quale strumento.
pub const SCOPES: [(&str, &str); 4] = [("waveform", "Forma d'onda"), ("parade", "Parata RGB"), ("vector", "Vettorscopio"), ("histogram", "Istogramma")];

/// Densità → luce: le zone affollate brillano, i pixel isolati si vedono appena.
fn glow(n: u32, peak: u32) -> u32 {
    if n == 0 {
        0
    } else {
        (40 + (sqrt(n as f32 / peak.max(1) as f32) * 215.0) as u32).min(255)
    }
}

fn blank(w: u32, h: u32) -> Image {
    Image { w, h, px: vec![0xFF0C0C0E; (w * h) as usize] }
}
fn hline(o: &mut Image, y: u32, c: u32) {
    if y < o.h {
        let w = o.w as usize;
        o.px[y as usize * w..(y as usize + 1) * w].iter_mut().for_each(|p| *p = c);
    }
}

/// Forma d'onda della luminanza (o parata R, G, B affiancate), `w`×`h`, con il reticolo 0–100.
pub fn waveform(img: &Image, w: u32, h: u32, parade: bool) -> Image {
    let (w, h) = (w.max(8), h.max(8));
    let mut o = blank(w, h);
    for k in 0..=4 {
        hline(&mut o, (h - 1) * k / 4, 0xFF26262A);
    }
    if img.px.is_empty() {
        return o;
    }
    let lanes = if parade { 3 } else { 1 };
    let lw = w / lanes;
    let mut cnt = vec![0u32; (w * h) as usize * lanes as usize];
    // al massimo ~200 000 campioni: il visore va bene anche a 4K
    let step = ((img.px.len() / 200_000) as u32).max(1);
    let mut i = 0;
    while (i as usize) < img.px.len() {
        let (x, p) = (i % img.w, img.px[i as usize]);
        let rgb = [(p >> 16) & 255, (p >> 8) & 255, p & 255];
        for l in 0..lanes {
            let v = if parade { rgb[l as usize] } else { (rgb[0] * 54 + rgb[1] * 183 + rgb[2] * 19) >> 8 };
            // una colonna della sorgente può coprire più colonne dello strumento
            let (c0, c1) = (x * lw / img.w.max(1), ((x + 1) * lw / img.w.max(1)).max(x * lw / img.w.max(1) + 1));
            let cy = (h - 1) - v * (h - 1) / 255;
            for cx in c0..c1.min(lw) {
                cnt[(l * w * h + cy * w + l * lw + cx) as usize] += 1;
            }
        }
        i += step;
    }
    let peak = (img.px.len() as u32 / step / (w / lanes).max(1)).max(1) / 4 + 1;
    let tint = [0xFF5A5A, 0x5AFF7A, 0x5A8CFF];
    for l in 0..lanes as usize {
        for (k, &n) in cnt[l * (w * h) as usize..(l + 1) * (w * h) as usize].iter().enumerate() {
            if n > 0 {
                let g = glow(n, peak);
                let c = if parade { tint[l] } else { 0x9CFFB4 };
                o.px[k] = 0xFF00_0000 | [16, 8, 0].iter().fold(0, |a, &s| a | (((c >> s) & 255) * g / 255) << s);
            }
        }
    }
    if parade {
        for l in 1..3 {
            for y in 0..h {
                o.px[(y * w + l * lw) as usize] = 0xFF3A3A40;
            }
        }
    }
    o
}

/// Coordinate del vettorscopio di un colore 0..255: (u, v) in -0.5..0.5.
pub fn uv(r: f32, g: f32, b: f32) -> (f32, f32) {
    ((-0.1687 * r - 0.3313 * g + 0.5 * b) / 255.0, (0.5 * r - 0.4187 * g - 0.0813 * b) / 255.0)
}

/// Vettorscopio `size`×`size`: cerchio, bersagli dei sei colori al 75% e linea dell'incarnato.
pub fn vectorscope(img: &Image, size: u32) -> Image {
    let s = size.max(16);
    let mut o = blank(s, s);
    let c = s as f32 / 2.0;
    let k = c * 0.92 / 0.5;
    let put = |o: &mut Image, x: f32, y: f32, col: u32| {
        if x >= 0.0 && y >= 0.0 && (x as u32) < s && (y as u32) < s {
            o.px[(y as u32 * s + x as u32) as usize] = col;
        }
    };
    // reticolo
    for i in 0..720 {
        let a = i as f32 * core::f32::consts::PI / 360.0;
        let (sn, cs) = prisma::audio::math::sincos(a);
        put(&mut o, c + cs * c * 0.92, c + sn * c * 0.92, 0xFF333338);
    }
    for i in 0..s {
        put(&mut o, i as f32, c, 0xFF222226);
        put(&mut o, c, i as f32, 0xFF222226);
    }
    // incarnato: circa 123° dal +U, verso alto-sinistra
    let (sn, cs) = prisma::audio::math::sincos(123.0f32.to_radians());
    for i in 0..(c * 0.9) as u32 {
        put(&mut o, c + cs * i as f32, c - sn * i as f32, 0xFF4A3A30);
    }
    let mut cnt = vec![0u32; (s * s) as usize];
    let step = ((img.px.len() / 200_000) as u32).max(1) as usize;
    for &p in img.px.iter().step_by(step) {
        let (u, v) = uv(((p >> 16) & 255) as f32, ((p >> 8) & 255) as f32, (p & 255) as f32);
        let (x, y) = (c + u * k, c - v * k);
        if x >= 0.0 && y >= 0.0 && (x as u32) < s && (y as u32) < s {
            cnt[(y as u32 * s + x as u32) as usize] += 1;
        }
    }
    let peak = (img.px.len() / step) as u32 / 300 + 1;
    for (i, &n) in cnt.iter().enumerate() {
        if n > 0 {
            let g = glow(n, peak);
            o.px[i] = 0xFF00_0000 | (g * 0xA0 / 255) << 16 | g << 8 | (g * 0xC0 / 255);
        }
    }
    // bersagli
    for (r, g, b) in [(191.0, 0.0, 0.0), (191.0, 0.0, 191.0), (0.0, 0.0, 191.0), (0.0, 191.0, 191.0), (0.0, 191.0, 0.0), (191.0, 191.0, 0.0)] {
        let (u, v) = uv(r, g, b);
        let (x, y) = (c + u * k, c - v * k);
        let d = (s / 40).max(2) as f32;
        for t in 0..=(2.0 * d) as u32 {
            let t = t as f32 - d;
            for (a, bb) in [(t, -d), (t, d), (-d, t), (d, t)] {
                put(&mut o, x + a, y + bb, 0xFFB08040);
            }
        }
    }
    o
}

/// Istogramma per canale.
pub fn histogram(img: &Image) -> [[u32; 256]; 3] {
    let mut h = [[0u32; 256]; 3];
    for &p in &img.px {
        h[0][((p >> 16) & 255) as usize] += 1;
        h[1][((p >> 8) & 255) as usize] += 1;
        h[2][(p & 255) as usize] += 1;
    }
    h
}

/// Istogramma disegnato: i tre canali sovrapposti, additivi.
pub fn histogram_image(img: &Image, w: u32, h: u32) -> Image {
    let (w, h) = (w.max(8), h.max(8));
    let mut o = blank(w, h);
    for k in 1..4 {
        for y in 0..h {
            o.px[(y * w + (w - 1) * k / 4) as usize] = 0xFF222226;
        }
    }
    let hs = histogram(img);
    let peak = hs.iter().flat_map(|c| c[2..254].iter()).copied().max().unwrap_or(1).max(1);
    for x in 0..w {
        let bin = (x * 256 / w) as usize;
        for (c, sh) in [(0, 16), (1, 8), (2, 0)] {
            let v = ((hs[c][bin] as u64 * (h as u64 - 2) / peak as u64) as u32).min(h - 1);
            for y in h - 1 - v..h {
                let p = &mut o.px[(y * w + x) as usize];
                let add = (*p >> sh & 255).max(0x30) + 0x90;
                *p = (*p & !(255 << sh)) | add.min(255) << sh;
            }
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(c: u32) -> Image {
        Image { w: 32, h: 18, px: vec![0xFF00_0000 | c; 32 * 18] }
    }

    #[test]
    fn cube_parse_and_apply() {
        let id = Lut::identity(5);
        let back = Lut::parse(&id.to_cube()).unwrap();
        assert_eq!(back.n, 5);
        let mut img = solid(0x336699);
        back.apply(&mut img);
        assert_eq!(img.px[0] & 0xFFFFFF, 0x336699);
        // inverte: r → 1-r
        let inv = Lut::from_fn(3, |c| c.map(|v| 1.0 - v));
        let mut img = solid(0x00FF80);
        Lut::parse(&inv.to_cube()).unwrap().apply(&mut img);
        assert_eq!(img.px[0] & 0xFFFFFF, 0xFF007F);
        // dominio, commenti, errori
        let t = "# c\nTITLE \"x\"\nLUT_3D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 2 2 2\n0 0 0\n2 0 0\n0 2 0\n2 2 0\n0 0 2\n2 0 2\n0 2 2\n2 2 2\n";
        let l = Lut::parse(t).unwrap();
        assert_eq!((l.title.as_str(), l.data[7]), ("x", [1.0, 1.0, 1.0]));
        assert!(Lut::parse("LUT_3D_SIZE 2\n0 0 0\n").is_err());
        assert!(Lut::parse("0 0 0").is_err());
        assert!(Lut::parse("LUT_1D_SIZE 4").is_err());
        for (b, _) in BUILTIN {
            let mut img = solid(0x8899AA);
            Lut::builtin(b).unwrap().apply(&mut img);
            assert_ne!(img.px[0] & 0xFFFFFF, 0x8899AA, "{b}");
        }
    }

    #[test]
    fn wheels_qualifier_and_text() {
        let mut n = Node::default();
        assert!(n.is_neutral());
        n.set("gain", "40,0,0,0").unwrap();
        let mut img = solid(0x606060);
        n.apply(&mut img, None);
        let p = img.px[0];
        assert!((p >> 16) & 255 > 0x80 && (p >> 8) & 255 == 0x60, "{p:x}");
        // il gamma alza i toni medi senza toccare nero e bianco
        let g = Node::parse("gamma:0,0,0,50").unwrap();
        let t = g.tables();
        assert!(t[0][128] > 150 && t[0][0] == 0 && t[0][255] == 255);
        // lift alza il nero
        assert!(Node::parse("lift:0,0,0,40").unwrap().tables()[1][0] > 40);
        // qualificatore: solo il rosso diventa grigio
        let q = Node::parse("qual:0,40,20,5,100,10,0,-100,0").unwrap();
        let mut img = Image { w: 2, h: 1, px: vec![0xFFE02020, 0xFF2040E0] };
        q.apply(&mut img, None);
        let (r, b) = (img.px[0], img.px[1]);
        assert!(((r >> 16) & 255).abs_diff(r & 255) < 8, "{r:x}");
        assert_eq!(b, 0xFF2040E0);
        let m = matte(&Image { w: 2, h: 1, px: vec![0xFFE02020, 0xFF2040E0] }, &q.qual.unwrap());
        assert_eq!((m.px[0] & 255, m.px[1] & 255), (255, 0));
        let full = Node::parse("lift:1,2,3,4;gamma:0,0,0,-5;gain:10,0,0,0;sat:-20;curve:64/50,192/210;qual:30,40,15,5,95,30,10,-10,5;lut:builtin:film;off:1").unwrap();
        assert_eq!(Node::parse(&full.text()).unwrap(), full);
        assert!(Node::parse("boh:1").is_err());
    }

    #[test]
    fn scopes_from_frames() {
        // bianco: tutta la forma d'onda in cima
        let w = waveform(&solid(0xFFFFFF), 64, 32, false);
        assert!(w.px[..64].iter().all(|&p| p & 0xFF00 > 0x8000));
        assert!(w.px[64 * 16..64 * 17].iter().all(|&p| p & 0xFF00 < 0x4000));
        // parata del rosso: in cima solo la prima terza parte
        let pr = waveform(&solid(0xFF0000), 63, 32, true);
        assert!((pr.px[5] >> 16) & 255 > 0x80 && pr.px[40] & 0xFF0000 < 0x400000);
        // vettorscopio: il grigio al centro, il rosso in alto a sinistra
        let v = vectorscope(&solid(0x808080), 64);
        assert!(v.px[32 * 64 + 32] & 0xFF00 > 0x8000);
        let (u, vv) = uv(255.0, 0.0, 0.0);
        assert!(u < 0.0 && vv > 0.4);
        let red = vectorscope(&solid(0xFF0000), 64);
        let lit = red.px.iter().enumerate().filter(|(_, &p)| p & 0xFF00 > 0xA000).map(|(i, _)| (i % 64, i / 64)).next().unwrap();
        assert!(lit.0 < 32 && lit.1 < 16, "{lit:?}");
        // istogramma
        let h = histogram(&solid(0x10_80_F0));
        assert_eq!((h[0][0x10], h[1][0x80], h[2][0xF0]), (576, 576, 576));
        let hi = histogram_image(&solid(0x808080), 64, 32);
        assert!(hi.px[31 * 64 + 32] & 0xFF > 0x80);
    }
}
