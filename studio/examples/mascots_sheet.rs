//! Foglio delle mascotte: `cargo run --example mascots_sheet --release [cartella]`.
//! Scrive in `cartella` (predefinita /tmp) dei PPM: tutte le pose in 4 direzioni, i ritratti con
//! le 4 espressioni, le misure piccole (16-24 px) e un primo piano grande per mascotte.

use haiku_studio::art::{self, Px};
use haiku_studio::editor::{Editor, Tab};
use haiku_studio::mascots::{self, Posa, MASCOTTE, POSE, UMORI};
use haiku_studio::model::{Dir, Project};
use haiku_studio::play::Play;
use haiku_studio::{bot, format, presets, ui, view};
use std::time::Instant;

struct Img {
    px: Vec<u32>,
    w: i32,
    h: i32,
}

impl Img {
    fn new(w: i32, h: i32, bg: u32) -> Img {
        Img { px: vec![bg; (w * h) as usize], w, h }
    }
    fn s(&mut self) -> Px<'_> {
        Px { px: &mut self.px, w: self.w, h: self.h }
    }
    fn save(&self, dir: &str, name: &str) {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        for &c in &self.px {
            out.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
        }
        let path = format!("{dir}/{name}.ppm");
        std::fs::write(&path, out).unwrap();
        println!("{path}");
    }
}

fn label(s: &mut Px, x: i32, y: i32, size: i32, t: &str) {
    art::text(s, x, y, size, t, 0x3A3550);
}

const BG: u32 = 0xEFE9DC;

/// Una riga per mascotte: le 15 pose (cammina e corre in 4 direzioni a parte).
fn poses(p: &Project, dir: &str) {
    let (cw, rh) = (78, 92);
    let mut img = Img::new(110 + cw * 15, 40 + rh * MASCOTTE.len() as i32, BG);
    let mut s = img.s();
    for (j, (n, _)) in POSE.iter().enumerate() {
        label(&mut s, 110 + j as i32 * cw, 10, 11, n);
    }
    for (i, m) in MASCOTTE.iter().enumerate() {
        let y = 40 + i as i32 * rh;
        label(&mut s, 8, y + 30, 14, m.nome);
        label(&mut s, 8, y + 48, 11, m.id);
        for (j, (_, posa)) in POSE.iter().enumerate() {
            let d = if matches!(posa, Posa::Cammina(_) | Posa::Corre(_)) { Dir::Right } else { Dir::Down };
            mascots::draw(&mut s, p, m.id, *posa, d, 110 + j as i32 * cw + cw / 2, y + rh - 14, 64, j as f32 * 0.7);
        }
    }
    img.save(dir, "pose");
}

/// Cammina e corre nelle 4 direzioni, 4 fotogrammi.
fn walk(p: &Project, dir: &str) {
    let (cw, rh) = (52, 70);
    let mut img = Img::new(110 + cw * 32, 40 + rh * MASCOTTE.len() as i32, BG);
    let mut s = img.s();
    for (k, d) in ["giù", "su", "sinistra", "destra"].iter().enumerate() {
        label(&mut s, 110 + k as i32 * cw * 4, 10, 11, &format!("cammina {d}"));
        label(&mut s, 110 + (16 + k as i32 * 4) * cw, 10, 11, &format!("corre {d}"));
    }
    for (i, m) in MASCOTTE.iter().enumerate() {
        let y = 40 + i as i32 * rh;
        label(&mut s, 8, y + 26, 14, m.nome);
        for (k, d) in [Dir::Down, Dir::Up, Dir::Left, Dir::Right].iter().enumerate() {
            for f in 0..4u8 {
                let x = 110 + (k as i32 * 4 + f as i32) * cw + cw / 2;
                mascots::draw(&mut s, p, m.id, Posa::Cammina(f), *d, x, y + rh - 10, 48, f as f32);
                let x = 110 + (16 + k as i32 * 4 + f as i32) * cw + cw / 2;
                mascots::draw(&mut s, p, m.id, Posa::Corre(f), *d, x, y + rh - 10, 48, f as f32);
            }
        }
    }
    img.save(dir, "cammina");
}

/// Ritratti con le 4 espressioni.
fn portraits(p: &Project, dir: &str) {
    let sz = 120;
    let mut img = Img::new(20 + (sz + 12) * 8, 40 + (sz + 30) * 5, BG);
    let mut s = img.s();
    for (i, m) in MASCOTTE.iter().enumerate() {
        let (col, row) = (i % 2, i / 2);
        for (j, (u, mood)) in UMORI.iter().enumerate() {
            let x = 10 + (col * 4 + j) as i32 * (sz + 12);
            let y = 30 + row as i32 * (sz + 30);
            mascots::portrait(&mut s, p, m.id, *mood, x, y, sz);
            label(&mut s, x, y + sz + 4, 11, &format!("{} {u}", m.nome));
        }
    }
    img.save(dir, "ritratti");
}

/// Misure piccole: 16, 20, 24, 32 px su erba e su pietra, più i ritratti a 24 e 48.
fn small(p: &Project, dir: &str) {
    let mut img = Img::new(1040, 330, 0x20232E);
    let mut s = img.s();
    let sizes = [16, 20, 24, 32];
    for (r, size) in sizes.iter().enumerate() {
        let y = 20 + r as i32 * 50;
        for (i, m) in MASCOTTE.iter().enumerate() {
            let x = 20 + i as i32 * 100;
            for k in 0..3 {
                art::tile(&mut s, p, if r % 2 == 0 { b'.' } else { b'g' }, x + k * size, y + 40 - size, *size, 0);
            }
            let d = [Dir::Down, Dir::Right, Dir::Up][i % 3];
            mascots::draw(&mut s, p, m.id, Posa::Fermo, Dir::Down, x + size / 2, y + 40, *size, 0.0);
            mascots::draw(&mut s, p, m.id, Posa::Cammina(0), d, x + size * 2, y + 40, *size, 0.0);
        }
    }
    for (i, m) in MASCOTTE.iter().enumerate() {
        let x = 20 + i as i32 * 100;
        mascots::portrait(&mut s, p, m.id, mascots::Umore::Normale, x, 230, 24);
        mascots::portrait(&mut s, p, m.id, mascots::Umore::Felice, x + 26, 230, 48);
    }
    img.save(dir, "piccoli");
}

/// Primo piano: tutto il cast insieme, grande.
fn cast(p: &Project, dir: &str) {
    let mut img = Img::new(1600, 560, BG);
    let mut s = img.s();
    art::backdrop(&mut s, 1600, 560, "prato", 0);
    let t0 = Instant::now();
    let order = ["kaki", "furu", "ginka", "tsubi", "fudino", "lumi", "bento", "origa", "tanpo", "sgorbio"];
    for (i, id) in order.iter().enumerate() {
        let posa = if *id == "fudino" { Posa::Esulta } else { Posa::Fermo };
        mascots::draw(&mut s, p, id, posa, Dir::Down, 90 + i as i32 * 156, 500, 240, 0.6);
    }
    println!("cast 10 × 240 px: {:?}", t0.elapsed());
    img.save(dir, "cast");
}

/// Kart: da dietro e di 3/4 a 3 misure.
fn karts(p: &Project, dir: &str) {
    let mut img = Img::new(1240, 420, 0x6E7480);
    let mut s = img.s();
    for (i, m) in MASCOTTE.iter().enumerate() {
        let x = 70 + i as i32 * 118;
        mascots::draw(&mut s, p, m.id, Posa::Kart(mascots::Kart::Sinistra), Dir::Up, x - 30, 130, 80, 0.0);
        mascots::draw(&mut s, p, m.id, Posa::Kart(mascots::Kart::Retro), Dir::Up, x + 15, 130, 80, 0.0);
        mascots::draw(&mut s, p, m.id, Posa::Kart(mascots::Kart::Destra), Dir::Up, x, 260, 80, 0.5);
        mascots::draw(&mut s, p, m.id, Posa::Kart(mascots::Kart::Retro), Dir::Up, x - 25, 380, 24, 0.0);
        mascots::draw(&mut s, p, m.id, Posa::Kart(mascots::Kart::Destra), Dir::Up, x + 15, 380, 24, 0.0);
    }
    img.save(dir, "kart");
}

/// Le mascotte in gioco: Fudino nel gruppo, Lumi, Nonna Kaki, Tanpo e Origa come png, dialogo
/// con espressione; e la Bibbia dell'editor con il ritratto grande.
fn scenes(dir: &str) {
    let mut p = format::parse(&presets::starter("Fudino")).unwrap();
    format::merge(&mut p, presets::MASCOTS).unwrap();
    let extra = r#"
event lumi
  say "Lumi:felice" "Fudino! Re Sgorbio ha macchiato il faro. Ci penso io: faccio luce!"
end
"#;
    format::merge(&mut p, extra).unwrap();
    p.actors.iter_mut().find(|a| a.id == "fudino").unwrap().class = "guerriero".into();
    p.game.party = vec!["fudino".into()];
    let vil = format::entry(&p, "map", "villaggio").unwrap();
    let vil = vil.replace("\nend", "\n  npc 9 6 look=lumi name=Lumi event=lumi\n  npc 12 8 look=kaki name=\"Nonna Kaki\"\n  npc 5 8 look=tanpo name=Tanpo\n  npc 15 5 look=origa name=Origa\nend");
    format::merge(&mut p, &vil).unwrap();
    for (w, h, name) in [(1280, 800, "gioco"), (640, 400, "gioco_piccolo")] {
        let mut g = Play::new(&p);
        g.encounters = false;
        for st in ["settle", "goto 8 6", "key right", "wait 4", "key ok", "wait 30"] {
            bot::step(&mut g, st).unwrap();
        }
        let mut img = Img::new(w, h, 0);
        view::draw(&mut img.s(), &g, w, h);
        img.save(dir, name);
    }
    let mut ed = Editor::new(p);
    ed.resize(1280, 800);
    ed.set_tab(Tab::Bibbia);
    let a = ed.proj.actors.iter().position(|a| a.id == "fudino").unwrap();
    ed.set_side(a);
    let mut img = Img::new(1280, 800, 0);
    ui::draw(&mut img.s(), &ed, 1280, 800);
    img.save(dir, "bibbia");
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "/tmp".into());
    std::fs::create_dir_all(&dir).unwrap();
    let p = Project::default();
    poses(&p, &dir);
    walk(&p, &dir);
    portraits(&p, &dir);
    small(&p, &dir);
    cast(&p, &dir);
    karts(&p, &dir);
    scenes(&dir);
    // Costo: un fotogramma con 40 mascotte a 32 px.
    let mut img = Img::new(1280, 800, 0);
    let mut s = img.s();
    let t0 = Instant::now();
    for i in 0..40 {
        mascots::draw(&mut s, &p, MASCOTTE[i % 10].id, Posa::Cammina((i % 4) as u8), Dir::Right, 20 + i as i32 * 30, 100, 32, 0.0);
    }
    println!("40 mascotte a 32 px: {:?}", t0.elapsed());
}
