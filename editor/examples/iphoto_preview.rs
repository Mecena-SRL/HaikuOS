//! Anteprima iPhoto in finestra a schermo intero 480x272: `cargo run -p haiku-editor --example iphoto_preview > out.ppm`
use haiku_editor::font::{text, LINE};
use haiku_editor::gui::Canvas;
use haiku_editor::photo::{draw_grid, parse_ppm, Browser};
use haiku_editor::theme::{button, window, GREY, NAVY, SAND};
use std::io::Write;

fn main() {
    let (w, h) = (480usize, 272usize);
    let mut px = vec![NAVY; w * h];
    let mut b = Browser::new(12);
    b.move_sel(1, 1);
    b.brighter(40);
    {
        let mut c = Canvas { px: &mut px, w, h };
        let (x, y, _, _) = window(&mut c, 0, 0, w, h, "IPHOTO");
        // barra degli strumenti
        button(&mut c, x + 6, y + 4, 60, LINE + 2, "ROTATE", false);
        button(&mut c, x + 72, y + 4, 60, LINE + 2, "CROP", false);
        button(&mut c, x + 138, y + 4, 70, LINE + 2, "ENHANCE", true);
        text(&mut c, x + 300, y + 6, "12 FOTO", NAVY);
        // griglia di miniature
        let img = parse_ppm(include_bytes!("../assets/sample96.ppm"));
        draw_grid(&mut c, &b, img.as_ref(), 20, y + 26, 110, 68);
        // regolazione luminosità
        text(&mut c, 20, h - 18, "LUMINOSITA", NAVY);
        c.rect(120, h - 16, 240, 8, GREY);
        c.rect(120, h - 16, ((b.bright + 128) as usize * 240) / 256, 8, SAND);
    }
    let mut out = Vec::with_capacity(w * h * 3 + 32);
    write!(out, "P6\n{} {}\n255\n", w, h).unwrap();
    for q in &px {
        out.extend_from_slice(&[(q >> 16) as u8, (q >> 8) as u8, *q as u8]);
    }
    std::io::stdout().write_all(&out).unwrap();
}
