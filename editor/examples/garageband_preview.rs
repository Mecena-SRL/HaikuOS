//! Anteprima GarageBand in finestra 480x272: `cargo run -p haiku-editor --example garageband_preview > out.ppm`
use haiku_editor::font::{text, LINE};
use haiku_editor::gui::Canvas;
use haiku_editor::music::{Pattern, STEPS};
use haiku_editor::theme::{button, window, CORAL, GREY, MINT, NAVY, SAND};
use std::io::Write;

fn main() {
    let (w, h) = (480usize, 272usize);
    let mut px = vec![NAVY; w * h];
    let mut p = Pattern::default();
    for s in 0..STEPS {
        if s % 4 == 0 { p.notes[s][0] = 1; }
        if s % 2 == 0 { p.notes[s][1] = 5 + (s as u8 % 8); }
        if s % 3 == 0 { p.notes[s][2] = 9; }
        if s % 8 == 4 { p.notes[s][3] = 13; }
    }
    let current = 6usize;
    let colors = [CORAL, MINT, SAND, GREY];
    {
        let mut c = Canvas { px: &mut px, w, h };
        let (x, y, _, _) = window(&mut c, 0, 0, w, h, "GARAGEBAND");
        // trasporto
        button(&mut c, x + 6, y + 4, 56, LINE + 2, "PLAY", true);
        button(&mut c, x + 68, y + 4, 56, LINE + 2, "STOP", false);
        text(&mut c, x + 140, y + 6, "120 BPM", NAVY);
        text(&mut c, x + 300, y + 6, "PASSO 7/16", NAVY);
        // tracce
        let (x0, y0, cell, gap) = (72usize, y + 36, 21usize, 4usize);
        for (ch, name) in ["KICK", "BASS", "SNARE", "LEAD"].iter().enumerate() {
            let ry = y0 + ch * (cell + gap);
            text(&mut c, 10, ry + 7, name, NAVY);
            for s in 0..STEPS {
                let on = p.notes[s][ch] != 0;
                let cx = x0 + s * 25;
                c.rect(cx, ry, 21, cell, if on { colors[ch] } else { 0xFFDCD5C8 });
                if s == current {
                    c.frame(cx, ry, 21, cell, NAVY);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(w * h * 3 + 32);
    write!(out, "P6\n{} {}\n255\n", w, h).unwrap();
    for q in &px {
        out.extend_from_slice(&[(q >> 16) as u8, (q >> 8) as u8, *q as u8]);
    }
    std::io::stdout().write_all(&out).unwrap();
}
