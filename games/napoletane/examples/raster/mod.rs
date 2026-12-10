//! Canvas a 32 bit per gli screenshot sull'host: disegno a doppia risoluzione e media 2×2
//! (antialiasing semplice per poligoni e dischi), testo vettoriale con copertura reale.
#![allow(dead_code)]
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;
use std::io::Write;

pub const SS: i32 = 2;

pub struct Raster {
    pub w: i32,
    pub h: i32,
    buf: Vec<u32>,
}

impl Raster {
    pub fn new(w: i32, h: i32) -> Raster {
        Raster { w, h, buf: vec![0; (w * SS * h * SS) as usize] }
    }
    fn px(&mut self, x: i32, y: i32) -> Option<&mut u32> {
        if x < 0 || y < 0 || x >= self.w * SS || y >= self.h * SS {
            return None;
        }
        Some(&mut self.buf[(y * self.w * SS + x) as usize])
    }
    /// Immagine finale `w`×`h` (media dei 4 sottopixel).
    pub fn rgb(&self) -> Vec<[u8; 3]> {
        let mut out = Vec::with_capacity((self.w * self.h) as usize);
        let sw = self.w * SS;
        for y in 0..self.h {
            for x in 0..self.w {
                let mut acc = [0u32; 3];
                for dy in 0..SS {
                    for dx in 0..SS {
                        let p = self.buf[((y * SS + dy) * sw + x * SS + dx) as usize];
                        acc[0] += p >> 16 & 255;
                        acc[1] += p >> 8 & 255;
                        acc[2] += p & 255;
                    }
                }
                let n = (SS * SS) as u32;
                out.push([(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8]);
            }
        }
        out
    }
    pub fn save_ppm(&self, path: &str) {
        let mut f = std::fs::File::create(path).expect("file");
        write!(f, "P6\n{} {}\n255\n", self.w, self.h).unwrap();
        for p in self.rgb() {
            f.write_all(&p).unwrap();
        }
    }
}

/// Vista logica: coordinate in pixel finali, scalate di `SS` sul buffer.
impl Canvas for Raster {
    fn fill(&mut self, r: Rect, t: Tok) {
        let c = t.rgb();
        for y in (r.y * SS).max(0)..((r.y + r.h) * SS).min(self.h * SS) {
            for x in (r.x * SS).max(0)..((r.x + r.w) * SS).min(self.w * SS) {
                self.buf[(y * self.w * SS + x) as usize] = c;
            }
        }
    }
    fn text(&mut self, _: i32, _: i32, _: &str, _: Tok) {}
    fn rounded(&self) -> bool {
        true
    }
    fn rich(&self) -> bool {
        true
    }
    fn smooth(&self) -> bool {
        true
    }
    fn rect_rounded(&mut self, r: Rect, radius: i32, t: Tok) {
        let c = t.rgb();
        let (x0, y0, x1, y1) = (r.x * SS, r.y * SS, (r.x + r.w) * SS, (r.y + r.h) * SS);
        let rr = (radius * SS).min((x1 - x0) / 2).min((y1 - y0) / 2).max(0);
        for y in y0.max(0)..y1.min(self.h * SS) {
            for x in x0.max(0)..x1.min(self.w * SS) {
                let dx = if x < x0 + rr { x0 + rr - x } else if x >= x1 - rr { x - (x1 - rr - 1) } else { 0 };
                let dy = if y < y0 + rr { y0 + rr - y } else if y >= y1 - rr { y - (y1 - rr - 1) } else { 0 };
                if dx * dx + dy * dy <= rr * rr {
                    *self.px(x, y).unwrap() = c;
                }
            }
        }
    }
    /// Poligono pieno a regola pari, campionato a doppia risoluzione.
    fn poly(&mut self, pts: &[(i32, i32)], t: Tok) {
        let c = t.rgb();
        let Some(y0) = pts.iter().map(|p| p.1).min() else { return };
        let y1 = pts.iter().map(|p| p.1).max().unwrap_or(y0);
        for sy in y0 * SS..y1 * SS {
            let fy = sy as f32 + 0.5;
            let mut xs = [0f32; 32];
            let mut n = 0;
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                let (ay, by) = ((a.1 * SS) as f32, (b.1 * SS) as f32);
                if (ay > fy) != (by > fy) && n < 32 {
                    let (ax, bx) = ((a.0 * SS) as f32, (b.0 * SS) as f32);
                    xs[n] = ax + (fy - ay) * (bx - ax) / (by - ay);
                    n += 1;
                }
            }
            xs[..n].sort_by(|a, b| a.partial_cmp(b).unwrap());
            for k in (0..n / 2 * 2).step_by(2) {
                for x in (xs[k].round() as i32)..(xs[k + 1].round() as i32) {
                    if let Some(p) = self.px(x, sy) {
                        *p = c;
                    }
                }
            }
        }
    }
    /// Copertura del testo: le coordinate arrivano in pixel finali, si riempie il blocco SS×SS.
    fn blend(&mut self, x: i32, y: i32, a: u8, t: Tok) {
        let c = t.rgb();
        let k = a as u32;
        for dy in 0..SS {
            for dx in 0..SS {
                if let Some(p) = self.px(x * SS + dx, y * SS + dy) {
                    let old = *p;
                    let ch = |sh: u32| ((old >> sh & 255) * (255 - k) + (c >> sh & 255) * k + 127) / 255;
                    *p = ch(16) << 16 | ch(8) << 8 | ch(0);
                }
            }
        }
    }
}
