//! Anteprima iMovie in finestra 480x272: `cargo run -p haiku-editor --example imovie_preview > out.ppm`
use haiku_editor::font::LINE;
use haiku_editor::font_aa;
use haiku_editor::gui::Canvas;
use haiku_editor::icons::Icon;
use haiku_editor::theme::{icon_button, rrect, window, CORAL, CREAM, GREY, NAVY, SAND};
use haiku_editor::video::{Clip, Timeline};
use std::io::Write;

fn main() {
    let (w, h) = (480usize, 272usize);
    let mut px = vec![NAVY; w * h];
    let mut t = Timeline::default();
    t.push(Clip { src: 0, in_f: 0, out_f: 120 });
    t.push(Clip { src: 1, in_f: 0, out_f: 80 });
    t.push(Clip { src: 2, in_f: 0, out_f: 200 });
    t.split(0, 50);
    let total = t.duration().max(1) as usize;
    let head = 130usize; // fotogramma della testina
    {
        let mut c = Canvas { px: &mut px, w, h };
        let (x, y, _, _) = window(&mut c, 0, 0, w, h, "IMOVIE");
        icon_button(&mut c, x + 6, y + 4, 40, LINE + 4, Icon::Cut, true);
        icon_button(&mut c, x + 52, y + 4, 40, LINE + 4, Icon::Trash, false);
        icon_button(&mut c, x + 98, y + 4, 40, LINE + 4, Icon::Play, false);
        font_aa::text(&mut c, x + 300, y + 6, "400 FOTOGRAMMI", NAVY, CREAM);
        // striscia della timeline
        let (sx, sy, sw, sh) = (12usize, 120usize, 456usize, 56usize);
        let colors = [CORAL, SAND, GREY, CORAL];
        let mut cur = sx;
        let labels = ["C1", "C2", "C3", "C4", "C5"];
        for i in 0..t.count() {
            let cl = t.clip(i).unwrap();
            let cw = cl.len() as usize * sw / total;
            rrect(&mut c, cur, sy, cw.saturating_sub(3).max(4), sh, 4, colors[i % colors.len()]);
            font_aa::text(&mut c, cur + 3, sy + sh + 6, labels[i], NAVY, CREAM);
            cur += cw;
        }
        // testina
        let hx = sx + head * sw / total;
        c.rect(hx, sy - 8, 2, sh + 16, NAVY);
    }
    let mut out = Vec::with_capacity(w * h * 3 + 32);
    write!(out, "P6\n{} {}\n255\n", w, h).unwrap();
    for q in &px {
        out.extend_from_slice(&[(q >> 16) as u8, (q >> 8) as u8, *q as u8]);
    }
    std::io::stdout().write_all(&out).unwrap();
}
