//! Anteprima GarageBand in finestra 480x272: `cargo run -p haiku-editor --example garageband_preview > out.ppm`
use haiku_editor::font::LINE;
use haiku_editor::font_aa;
use haiku_editor::gui::Canvas;
use haiku_editor::music::{Seq, STEPS};
use haiku_editor::icons::Icon;
use haiku_editor::theme::{icon_button, rrect, window, CORAL, CREAM, GREY, NAVY, PALE, SAND};
use std::io::Write;

fn main() {
    let (w, h) = (480usize, 272usize);
    let mut px = vec![NAVY; w * h];
    let mut seq = Seq::default();
    for s in 0..STEPS {
        if s % 4 == 0 { seq.pat.notes[s][0] = 1; }
        if s % 2 == 0 { seq.pat.notes[s][1] = 5 + (s as u8 % 8); }
        if s % 3 == 0 { seq.pat.notes[s][2] = 9; }
        if s % 8 == 4 { seq.pat.notes[s][3] = 13; }
    }
    seq.toggle_play();
    for _ in 0..7 { seq.advance(); }
    seq.move_cursor(2, 1);
    let p = seq.pat;
    let current = seq.head;
    let colors = [CORAL, SAND, GREY, NAVY];
    {
        let mut c = Canvas { px: &mut px, w, h };
        let (x, y, _, _) = window(&mut c, 0, 0, w, h, "GARAGEBAND");
        // trasporto
        icon_button(&mut c, x + 6, y + 4, 40, LINE + 4, Icon::Play, true);
        icon_button(&mut c, x + 52, y + 4, 40, LINE + 4, Icon::Stop, false);
        font_aa::text(&mut c, x + 140, y + 6, "120 BPM", NAVY, CREAM);
        font_aa::text(&mut c, x + 300, y + 6, "PASSO 7/16", NAVY, CREAM);
        // tracce
        let (x0, y0, cell, gap) = (72usize, y + 36, 21usize, 4usize);
        for (ch, name) in ["KICK", "BASS", "SNARE", "LEAD"].iter().enumerate() {
            let ry = y0 + ch * (cell + gap);
            font_aa::text(&mut c, 10, ry + 7, name, NAVY, CREAM);
            for s in 0..STEPS {
                let on = p.notes[s][ch] != 0;
                let cx = x0 + s * 25;
                rrect(&mut c, cx, ry, 21, cell, 4, if on { colors[ch] } else { PALE });
                if s == current {
                    c.frame(cx, ry, 21, cell, NAVY);
                }
                if s == seq.cur_step && ch == seq.cur_ch {
                    c.frame(cx - 2, ry - 2, 25, cell + 4, CORAL);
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
