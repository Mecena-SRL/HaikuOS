//! Screenshot dell'interfaccia in PPM (host). `chess shot OUT.ppm W H SCENA`.

use chess::raster::Surface;
use std::fs;

/// Immagine 0xRRGGBB con mescolanza reale (il backend a 32 bit di HaikuOS fa lo stesso).
pub struct Img {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Img {
    pub fn new(w: i32, h: i32, bg: u32) -> Img {
        Img { w, h, px: vec![bg; (w * h) as usize] }
    }
    pub fn save_ppm(&self, path: &str) {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        for &p in &self.px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        fs::write(path, out).expect("scrittura PPM");
    }
}

impl Surface for Img {
    fn width(&self) -> i32 {
        self.w
    }
    fn height(&self) -> i32 {
        self.h
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        let i = (y * self.w + x) as usize;
        self.px[i] = chess::raster::mix(self.px[i], rgb, a as u32);
    }
}

pub fn cmd_shot(a: &[String]) {
    let (out, w, h) = (&a[0], a[1].parse().unwrap(), a[2].parse().unwrap());
    let scene = a.get(3).map_or("pieces", String::as_str);
    let mut img = Img::new(w, h, chess::theme::BG);
    match scene {
        _ => pieces_sheet(&mut img),
    }
    img.save_ppm(out);
}

fn pieces_sheet(img: &mut Img) {
    use chess::theme::*;
    let s = (img.w / 6).min(img.h / 2) as f32;
    for c in 0..2u8 {
        for k in 0..6u8 {
            let (x, y) = (k as f32 * s, c as f32 * s);
            let sq = if (k + c) % 2 == 0 { SQ_LIGHT } else { SQ_DARK };
            img.fill_rect(x as i32, y as i32, s as i32, s as i32, sq);
            chess::pieces::draw_piece(img, k, chess::pieces::ink(c), x + s * 0.06, y + s * 0.04, s * 0.88, 255);
        }
    }
}
