//! Anteprima: fante, cavallo e re per i quattro semi napoletani.
use cards::draw::{Pic, W, H};
use cards::Card;

fn main() {
    let (w, h) = (1920usize, 1080usize);
    let mut px = vec![0u32; w * h];
    let mut p = Pic { px: &mut px, w: w as i32, h: h as i32 };
    p.clear(0xFF1B5E3B);
    for s in 0..4u8 {
        for (k, r) in [8u8, 9, 10].iter().enumerate() {
            let x = 120 + k as i32 * 400;
            let y = 60 + s as i32 * 250;
            p.card(x, y, Card { r: *r, s }, true, true, false);
        }
    }
    let _ = (W, H);
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for c in px.iter() {
        out.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, *c as u8]);
    }
    std::fs::write("/root/figure_sheet.ppm", out).unwrap();
}
