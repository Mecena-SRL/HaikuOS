//! Tavola del logo: `logo <file.png>`. Icona a più dimensioni, chiaro e scuro, avvio.
#[path = "common/png.rs"]
mod png;
use haiku_desk::geom::*;
use haiku_desk::icons::draw_logo;
use haiku_desk::paint::Painter;
use haiku_desk::text::{Fonts, Weight};

fn main() {
    let out = std::env::args().nth(1).unwrap_or("/tmp/logo.png".into());
    let (w, h) = (1200, 640);
    let mut buf = vec![0xFFF4F4F6u32; w * h];
    let mut fonts = Fonts::new();
    {
        let mut p = Painter::new(&mut buf, w as i32, h as i32, w, 256, Some(&mut fonts));
        p.fill(Rect::new(600, 0, 600, 640), rgb(0x0E1424));
        let big = Rect::new(80, 80, 300, 300);
        p.shadow(big, 69, 40, 14, rgba(0, 90));
        draw_logo(&mut p, big, true);
        let mut x = 420;
        for s in [128, 64, 32, 16] {
            let r = Rect::new(x, 230 - s / 2, s, s);
            draw_logo(&mut p, r, true);
            x += s + 16;
        }
        p.text_b(80, 430, 56, "HaikuOS", rgb(0x1D1D1F));
        p.text(84, 505, 18, "Tre righe, cinque-sette-cinque. E il sigillo.", rgb(0x6E6E73));
        let dark = Rect::new(760, 120, 280, 280);
        p.shadow(dark, 64, 40, 14, rgba(0, 160));
        draw_logo(&mut p, dark, true);
        p.text_b(780, 450, 56, "HaikuOS", rgb(0xF4EFE6));
        // Variante senza fondo, sul chiaro.
        let k = Rect::new(80, 545, 70, 70);
        let mut q = |p: &mut Painter, r: Rect| draw_logo(p, r, false);
        p.rrect(k, 16, rgb(0x1B2A4A));
        q(&mut p, k);
        p.text_m(170, 565, 18, "Anche monocromatico: logo-mono.svg", rgb(0x6E6E73));
        let _ = Weight::Regular;
    }
    png::write(&out, w, h, &buf);
}
