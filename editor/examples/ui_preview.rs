//! Anteprima del testo su canvas 480x272: `cargo run -p haiku-editor --example ui_preview > out.ppm`
use haiku_editor::font::{text, LINE};
use haiku_editor::gui::Canvas;
use haiku_editor::ui::button;
use std::io::Write;

fn main() {
    let (w, h) = (480usize, 272usize);
    let mut px = vec![0xFF1A1A2Eu32; w * h];
    {
        let mut c = Canvas { px: &mut px, w, h };
        c.rect(0, 0, w, LINE + 4, 0xFF2B6CB0);
        text(&mut c, 6, 4, "HAIKUOS EDITOR", 0xFFFFFFFF);
        for (i, s) in ["TILE 3 PAINT", "SPRITE 1 AT 4 2", "UNDO 12", "SOLID 0.1"].iter().enumerate() {
            text(&mut c, 12, 40 + i * 2 * LINE, s, 0xFFE0B040);
        }
        button(&mut c, 12, 200, 120, 28, "PAINT", true);
        button(&mut c, 150, 200, 120, 28, "UNDO", false);
    }
    let mut out = Vec::with_capacity(w * h * 3 + 32);
    write!(out, "P6\n{} {}\n255\n", w, h).unwrap();
    for p in &px {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    std::io::stdout().write_all(&out).unwrap();
}
