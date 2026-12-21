//! Anteprime della tastiera virtuale (PC, tablet, telefono): `keyboard <cartella>`.
#[path = "common/png.rs"]
mod png;
use haiku_desk::geom::Rect;
use haiku_desk::keyboard::{Action, Form, Keyboard, Layer, Placed, MAX_KEYS};
use haiku_desk::paint::Painter;
use haiku_desk::text::{Fonts, Weight};

fn shot(dir: &str, name: &str, kb: Keyboard, w: i32, h: i32) {
    let mut buf = vec![0xFF1B1F2Au32; (w * h) as usize];
    let mut fonts = Fonts::new();
    let mut p = Painter::new(&mut buf, w, h, w as usize, 256, Some(&mut fonts));
    let area = Rect::new(0, 0, w, h);
    let mut out = [Placed { r: Rect::default(), a: Action::Blank }; MAX_KEYS];
    let n = kb.place(area, &mut out);
    for pl in &out[..n] {
        if pl.a == Action::Blank {
            continue;
        }
        let special = !matches!(pl.a, Action::Char(_) | Action::Space);
        let bg = if special { 0xFF3A4A66 } else { 0xFF2E3545 };
        p.rrect(pl.r, 6, bg);
        let mut b = [0u8; 4];
        let cap = kb.caption(pl.a, &mut b);
        let size = if special { 20 } else { 26 };
        p.text_center(pl.r, size, cap, 0xFFF2F2F2, Weight::Regular);
    }
    png::write(&format!("{dir}/tastiera_{name}.png"), w as usize, h as usize, &buf);
    println!("{name}: {n} tasti");
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or(".".into());
    shot(&dir, "pc_1280x300", Keyboard::new(Form::Desk), 1280, 300);
    shot(&dir, "tablet_1024x400", Keyboard::new(Form::Tablet), 1024, 400);
    shot(&dir, "telefono_480x340", Keyboard::new(Form::Phone), 480, 340);
    let mut s = Keyboard::new(Form::Phone);
    s.layer = Layer::Symbols;
    shot(&dir, "telefono_simboli_480x340", s, 480, 340);
}
