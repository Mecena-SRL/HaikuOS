//! Tutte le 40 carte e il dorso: `cargo run --release --example mazzo -- out.ppm [altezza carta]`.
mod raster;
use napoletane::art;
use napoletane::card::Card;
use napoletane::layout::R;
use haiku_gui::layout::Rect;
use haiku_gui::render::Canvas;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = a.get(1).cloned().unwrap_or("mazzo.ppm".into());
    let ch: i32 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(200);
    let cw = ch * 62 / 100;
    let g = ch / 12;
    let (w, h) = (11 * (cw + g) + g, 4 * (ch + g) + g);
    let mut r = raster::Raster::new(w, h);
    r.fill(Rect::new(0, 0, w, h), art::PANNO);
    for id in 0..40u8 {
        let c = Card(id);
        let (row, col) = ((id / 10) as i32, (id % 10) as i32);
        art::face(&mut r, c, R::new(g + col * (cw + g), g + row * (ch + g), cw, ch));
    }
    art::back(&mut r, R::new(g + 10 * (cw + g), g, cw, ch));
    r.save_ppm(&out);
}
