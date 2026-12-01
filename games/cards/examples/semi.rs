//! Anteprima dei semi napoletani a grande formato (canvas 1920x1080, poi ritaglio).
use cards::draw::Pic;

fn main() {
    let (w, h) = (1920usize, 1080usize);
    let mut px = vec![0u32; w * h];
    let mut p = Pic { px: &mut px, w: w as i32, h: h as i32 };
    p.clear(0xFFF8F8F0);
    for s in 0..4u8 {
        p.suit_napoli(300 + s as i32 * 420, 540, 150, s);
    }
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for c in px.iter() {
        out.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, *c as u8]);
    }
    std::fs::write("/root/semi.ppm", out).unwrap();
}
