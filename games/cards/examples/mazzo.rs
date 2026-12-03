//! Mazzo napoletano intero (40 carte: 4 semi x 10 valori) su canvas 1920x1080, in /root/mazzo.ppm.
use cards::draw::{Pic, CH, CW};
use cards::Card;

fn main() {
    let (w, h) = (1920usize, 1080usize);
    let mut px = vec![0u32; w * h];
    let mut p = Pic { px: &mut px, w: w as i32, h: h as i32 };
    p.clear(0xFF1B5E3B);
    for s in 0..4u8 {
        for r in 1..=10u8 {
            let x = 60 + (r as i32 - 1) * (CW + 20);
            let y = 60 + s as i32 * (CH + 24);
            p.card(x, y, Card { r, s }, true, true, false);
        }
    }
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for c in px.iter() {
        out.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, *c as u8]);
    }
    std::fs::write("/root/mazzo.ppm", out).unwrap();
}
