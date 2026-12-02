//! Galleria delle creature del preset `mostri` (di fronte e di schiena) in un PPM.
//! Uso: cargo run --release --example mon_gallery -- out.ppm
use haiku_studio::{art::Px, format, monview, presets};

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "galleria.ppm".into());
    let mut src = String::from(presets::MOSTRI);
    src.push_str("game \"G\" battle=mostri\n");
    let p = format::parse(&src).unwrap();
    let (cols, cell) = (6, 200);
    let rows = p.creatures.len().div_ceil(cols) as i32;
    let (w, h) = (cols as i32 * cell, rows * cell);
    let mut px = vec![0xE8F0E0u32; (w * h) as usize];
    let mut s = Px { px: &mut px, w, h };
    for (i, c) in p.creatures.iter().enumerate() {
        let (x, y) = ((i % cols) as i32 * cell, (i / cols) as i32 * cell);
        monview::creature(&mut s, &p, &c.id, x + cell / 3, y + cell - 40, 110, false, 0.0);
        monview::creature(&mut s, &p, &c.id, x + cell * 3 / 4, y + cell - 40, 70, true, 0.0);
        haiku_studio::art::text(&mut s, x + 8, y + cell - 30, 20, &c.name, 0x202028);
    }
    let mut data = format!("P6\n{w} {h}\n255\n").into_bytes();
    for c in px {
        data.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    }
    std::fs::write(&out, data).unwrap();
}
