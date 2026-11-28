//! Anteprima GarageBand 480x272: `cargo run -p haiku-editor --example garageband_preview > out.ppm`
use haiku_editor::font::{text, LINE};
use haiku_editor::gui::Canvas;
use haiku_editor::music::{Pattern, CHANNELS, STEPS};
use std::io::Write;

const COLORS: [u32; CHANNELS] = [0xFFE53E3E, 0xFF3A7D44, 0xFF2B6CB0, 0xFFE0B040];

fn main() {
    let (w, h) = (480usize, 272usize);
    let mut px = vec![0xFF101018u32; w * h];
    let mut p = Pattern::default();
    for s in 0..STEPS {
        if s % 4 == 0 { p.notes[s][0] = 1; }
        if s % 2 == 0 { p.notes[s][1] = 5 + (s as u8 % 8); }
        if s % 3 == 0 { p.notes[s][2] = 9; }
        if s % 8 == 4 { p.notes[s][3] = 13; }
    }
    let (x0, y0, cell) = (64usize, 60usize, 20usize);
    let current = 6usize;
    {
        let mut c = Canvas { px: &mut px, w, h };
        c.rect(0, 0, w, LINE + 4, 0xFF2B6CB0);
        text(&mut c, 6, 4, "GARAGEBAND  120 BPM", 0xFFFFFFFF);
        for s in 0..STEPS {
            for ch in 0..CHANNELS {
                let (gx, gy) = (x0 + s * (cell + 4), y0 + ch * (cell + 4));
                let on = p.notes[s][ch] != 0;
                c.rect(gx, gy, cell, cell, if on { COLORS[ch] } else { 0xFF2A2A3A });
                if s == current {
                    c.frame(gx, gy, cell, cell, 0xFFFFFFFF);
                }
            }
        }
        for (ch, name) in ["KICK", "BASS", "SNARE", "LEAD"].iter().enumerate() {
            text(&mut c, 6, y0 + ch * (cell + 4) + 6, name, 0xFFB0B0B0);
        }
        text(&mut c, 64, 200, "PASSO 7 DI 16", 0xFFE0B040);
    }
    let mut out = Vec::with_capacity(w * h * 3 + 32);
    write!(out, "P6\n{} {}\n255\n", w, h).unwrap();
    for q in &px {
        out.extend_from_slice(&[(q >> 16) as u8, (q >> 8) as u8, *q as u8]);
    }
    std::io::stdout().write_all(&out).unwrap();
}
