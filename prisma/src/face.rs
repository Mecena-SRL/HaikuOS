//! Rilevamento dei volti sul dispositivo: cascata di Haar (Viola-Jones) a monconi, addestrata da
//! Rainer Lienhart (OpenCV, `haarcascade_frontalface_default`, licenza Intel/BSD: vedi `data/NOTICE-face.txt`),
//! in un formato compatto proprio (`data/face.bin`, 70 KB). Niente rete, niente cloud: un'immagine
//! di grigi entra, escono i quadrati dei volti frontali. `no_std` + `alloc`.
use crate::Image;
use alloc::vec::Vec;

static CASCADE: &[u8] = include_bytes!("../data/face.bin");

/// Un volto trovato: quadrato (angolo in alto a sinistra e lato) nell'immagine data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face {
    pub x: u32,
    pub y: u32,
    pub size: u32,
}

struct Weak {
    rects: [(u8, u8, u8, u8, i8); 3],
    n: u8,
    thr: f32,
    left: f32,
    right: f32,
}

struct Stage {
    thr: f32,
    weak: Vec<Weak>,
}

fn f32le(b: &[u8], i: usize) -> f32 {
    f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn load() -> Vec<Stage> {
    let b = CASCADE;
    let ns = u16::from_le_bytes([b[6], b[7]]) as usize;
    let (mut i, mut v) = (8, Vec::with_capacity(ns));
    for _ in 0..ns {
        let (thr, nw) = (f32le(b, i), u16::from_le_bytes([b[i + 4], b[i + 5]]) as usize);
        i += 6;
        let mut weak = Vec::with_capacity(nw);
        for _ in 0..nw {
            let n = b[i];
            i += 1;
            let mut rects = [(0u8, 0u8, 0u8, 0u8, 0i8); 3];
            for r in rects.iter_mut().take(n as usize) {
                *r = (b[i], b[i + 1], b[i + 2], b[i + 3], b[i + 4] as i8);
                i += 5;
            }
            weak.push(Weak { rects, n, thr: f32le(b, i), left: f32le(b, i + 4), right: f32le(b, i + 8) });
            i += 12;
        }
        v.push(Stage { thr, weak });
    }
    v
}

/// Grigi di un'immagine (Rec. 601, interi).
fn gray(img: &Image) -> Vec<u8> {
    img.px.iter().map(|&p| (((p >> 16 & 255) * 299 + (p >> 8 & 255) * 587 + (p & 255) * 114) / 1000) as u8).collect()
}

/// Cerca i volti frontali in `img` (almeno 24 px di lato, in genere conviene ridurla a ~400 px).
/// `min_hits`: quante finestre vicine devono concordare (3 è il valore consueto).
pub fn detect(img: &Image, min_hits: u32) -> Vec<Face> {
    let (w, h) = (img.w as usize, img.h as usize);
    if w < 24 || h < 24 {
        return Vec::new();
    }
    let g = gray(img);
    // Immagini integrali con un bordo di zeri: somme e somme dei quadrati.
    let iw = w + 1;
    let (mut sum, mut sq) = (alloc::vec![0u32; iw * (h + 1)], alloc::vec![0u64; iw * (h + 1)]);
    for y in 0..h {
        let (mut rs, mut rq) = (0u32, 0u64);
        for x in 0..w {
            let v = g[y * w + x] as u32;
            rs += v;
            rq += (v * v) as u64;
            sum[(y + 1) * iw + x + 1] = sum[y * iw + x + 1] + rs;
            sq[(y + 1) * iw + x + 1] = sq[y * iw + x + 1] + rq;
        }
    }
    let rect = |x: usize, y: usize, rw: usize, rh: usize| -> i64 {
        let (rw, rh) = (rw.min(w.saturating_sub(x)), rh.min(h.saturating_sub(y)));
        (sum[(y + rh) * iw + x + rw] + sum[y * iw + x]) as i64 - (sum[y * iw + x + rw] + sum[(y + rh) * iw + x]) as i64
    };
    let stages = load();
    let mut hits: Vec<(u32, u32, u32)> = Vec::new();
    // Scala in millesimi: 1,0 → 1,2 → … (×1,2 ogni volta).
    let mut scale = 1000u32;
    while 24 * scale as usize / 1000 <= w.min(h) {
        let s = scale as f32 / 1000.0;
        let win = (24.0 * s + 0.5) as usize;
        let step = ((s + 0.5) as usize).max(2);
        // Il riquadro «interno» su cui si misurano media e varianza (22×22 della finestra da 24).
        let (off, inner) = ((s + 0.5) as usize, ((22.0 * s) + 0.5) as usize);
        let area = (inner * inner) as f32;
        let rs = |v: u8| (v as f32 * s + 0.5) as usize;
        let mut y = 0;
        while y + win <= h {
            let mut x = 0;
            while x + win <= w {
                let (ix, iy) = (x + off, y + off);
                let a = |t: &[u64]| (t[(iy + inner) * iw + ix + inner] + t[iy * iw + ix]) - (t[iy * iw + ix + inner] + t[(iy + inner) * iw + ix]);
                let sm = rect(ix, iy, inner, inner) as f32;
                let var = a(&sq) as f32 / area - (sm / area) * (sm / area);
                let norm = if var > 1.0 { libm_sqrt(var) } else { 1.0 };
                let mut pass = true;
                for st in &stages {
                    let mut acc = 0f32;
                    for wk in &st.weak {
                        let mut f = 0f32;
                        for &(rx, ry, rw, rh, wt) in wk.rects.iter().take(wk.n as usize) {
                            f += rect(x + rs(rx), y + rs(ry), rs(rw), rs(rh)) as f32 * wt as f32;
                        }
                        acc += if f / area < wk.thr * norm { wk.left } else { wk.right };
                    }
                    if acc < st.thr {
                        pass = false;
                        break;
                    }
                }
                if pass {
                    hits.push((x as u32, y as u32, win as u32));
                }
                x += step;
            }
            y += step;
        }
        scale = scale * 12 / 10;
    }
    group(&hits, min_hits)
}

/// Radice quadrata per `no_std` (Newton su f32; basta la precisione del rilevatore).
fn libm_sqrt(v: f32) -> f32 {
    let mut x = v;
    for _ in 0..12 {
        x = 0.5 * (x + v / x);
    }
    x
}

/// Unisce le finestre vicine e di misura simile; tiene i gruppi con almeno `min_hits` finestre.
fn group(hits: &[(u32, u32, u32)], min_hits: u32) -> Vec<Face> {
    let mut groups: Vec<(u64, u64, u64, u32)> = Vec::new(); // somma di x, y, lato, conteggio
    let mut centers: Vec<(i64, i64, i64)> = Vec::new();
    for &(x, y, s) in hits {
        let (cx, cy) = (x as i64 + s as i64 / 2, y as i64 + s as i64 / 2);
        let near = centers.iter().position(|&(gx, gy, gs)| (cx - gx).abs() * 10 <= gs * 4 && (cy - gy).abs() * 10 <= gs * 4 && (s as i64 * 10 <= gs * 13) && (gs * 10 <= s as i64 * 13));
        match near {
            Some(i) => {
                let g = &mut groups[i];
                *g = (g.0 + x as u64, g.1 + y as u64, g.2 + s as u64, g.3 + 1);
                centers[i] = ((g.0 as i64 / g.3 as i64) + (g.2 as i64 / g.3 as i64) / 2, (g.1 as i64 / g.3 as i64) + (g.2 as i64 / g.3 as i64) / 2, g.2 as i64 / g.3 as i64);
            }
            None => {
                groups.push((x as u64, y as u64, s as u64, 1));
                centers.push((cx, cy, s as i64));
            }
        }
    }
    let mut faces: Vec<(Face, u32)> = groups.iter().filter(|g| g.3 >= min_hits).map(|g| (Face { x: (g.0 / g.3 as u64) as u32, y: (g.1 / g.3 as u64) as u32, size: (g.2 / g.3 as u64) as u32 }, g.3)).collect();
    // Un volto dentro un altro volto più sostenuto è lo stesso volto.
    faces.sort_by_key(|f| core::cmp::Reverse(f.1));
    let mut out: Vec<(Face, u32)> = Vec::new();
    for f in faces {
        let (cx, cy) = (f.0.x + f.0.size / 2, f.0.y + f.0.size / 2);
        if !out.iter().any(|o| cx > o.0.x && cx < o.0.x + o.0.size && cy > o.0.y && cy < o.0.y + o.0.size) {
            out.push(f);
        }
    }
    out.into_iter().map(|f| f.0).collect()
}
