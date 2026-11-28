//! Anteprima iPhoto su 480x272: `cargo run -p haiku-editor --example iphoto_preview > out.ppm`
use haiku_editor::font::{text, LINE};
use haiku_editor::gui::Canvas;
use haiku_editor::photo::{draw_grid, Browser};
use std::io::Write;

fn main() {
    let (w, h) = (480usize, 272usize);
    let mut px = vec![0xFF101018u32; w * h];
    let mut b = Browser::new(12);
    b.move_sel(1, 1);
    b.brighter(40);
    {
        let mut c = Canvas { px: &mut px, w, h };
        c.rect(0, 0, w, LINE + 4, 0xFF2B6CB0);
        text(&mut c, 6, 4, "IPHOTO  12 FOTO", 0xFFFFFFFF);
        draw_grid(&mut c, &b, 20, 24, 110, 78);
        text(&mut c, 20, 258, "LUMINOSITA", 0xFFE0B040);
        c.rect(150, 258, 200, 8, 0xFF3A3A4E);
        c.rect(150, 258, ((b.bright + 128) as usize * 200) / 256, 8, 0xFFE0B040);
    }
    let mut out = Vec::with_capacity(w * h * 3 + 32);
    write!(out, "P6\n{} {}\n255\n", w, h).unwrap();
    for p in &px {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    std::io::stdout().write_all(&out).unwrap();
}
