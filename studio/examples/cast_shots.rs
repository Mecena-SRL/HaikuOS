//! Screenshot di gioco con passi in più rispetto a `shot`: `until race|mon|sim|choice|walk`
//! (Ok finché la modalità non è quella), `find TESTO` (Ok finché il messaggio non contiene TESTO).
//! Uso: cargo run --release --example cast_shots -- GIOCO.hgame OUT.ppm "passi;..."
use haiku_studio::play::{Key, Mode, Play};
use haiku_studio::race::Phase;
use haiku_studio::{art::Px, bot, format, view};

fn is(m: &Mode, w: &str) -> bool {
    matches!((m, w), (Mode::Race(_), "race") | (Mode::Mon(_), "mon") | (Mode::Sim(_), "sim") | (Mode::Choice { .. }, "choice") | (Mode::Walk, "walk") | (Mode::Message { .. }, "msg"))
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let p = format::parse(&std::fs::read_to_string(&a[0]).unwrap()).unwrap();
    let (w, h) = (1280, 800);
    let mut g = Play::new(&p);
    g.encounters = false;
    for st in a.get(2).map(String::as_str).unwrap_or("").split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(m) = st.strip_prefix("until ") {
            for _ in 0..20000 {
                if is(&g.mode, m) {
                    break;
                }
                g.key(Key::Ok);
                g.tick();
            }
        } else if let Some(ph) = st.strip_prefix("phase ") {
            // Il bot guida finché la corsa non arriva a ordine d'arrivo o classifica.
            for _ in 0..40000 {
                if let Mode::Race(r) = &mut g.mode {
                    let ok = matches!((r.phase, ph), (Phase::Results, "results") | (Phase::Standings, "standings"));
                    if ok {
                        break;
                    }
                    r.auto = true;
                    if r.phase == Phase::Results {
                        g.key(Key::Ok);
                    }
                }
                g.tick();
            }
        } else if let Some(t) = st.strip_prefix("find ") {
            for _ in 0..20000 {
                if matches!(&g.mode, Mode::Message { text, .. } if text.contains(t)) {
                    break;
                }
                g.key(Key::Ok);
                g.tick();
            }
        } else {
            bot::step(&mut g, st).unwrap_or_else(|e| panic!("{st}: {e}"));
        }
    }
    let mut px = vec![0u32; (w * h) as usize];
    view::draw(&mut Px { px: &mut px, w, h }, &g, w, h);
    let mut data = format!("P6\n{w} {h}\n255\n").into_bytes();
    for c in px {
        data.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    }
    std::fs::write(&a[1], data).unwrap();
}
