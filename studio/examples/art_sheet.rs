//! Tavole di prova del disegno vettoriale: `cargo run --example art_sheet --release [cartella]`.
//! Scrive in `cartella` (predefinita /tmp) dei PPM: tile, personaggi, interfaccia, mappa piatta,
//! Mode 7, fondali.

use haiku_studio::art::{self, Cam7, Px};
use haiku_studio::model::{Dir, Project, ThingKind};
use haiku_studio::{format, presets};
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
    art::text(s, x, y, size, t, 0xE8ECF6);
}

fn tiles(p: &Project, dir: &str) {
    let mut img = Img::new(940, 470, 0x20232E);
    let mut s = img.s();
    label(&mut s, 10, 6, 16, "Tile 16 px");
    for (i, t) in presets::TILES.iter().enumerate() {
        art::tile(&mut s, p, t.ch, 10 + i as i32 * 20, 30, 16, 0);
    }
    label(&mut s, 10, 56, 16, "Tile 32 px");
    for (i, t) in presets::TILES.iter().enumerate() {
        art::tile(&mut s, p, t.ch, 10 + i as i32 * 38, 80, 32, 0);
    }
    label(&mut s, 10, 124, 16, "Tile 64 px");
    for (i, t) in presets::TILES.iter().enumerate() {
        let (x, y) = (10 + (i % 12) as i32 * 76, 150 + (i / 12) as i32 * 96);
        art::tile(&mut s, p, t.ch, x, y, 64, 0);
        label(&mut s, x, y + 67, 12, t.art);
    }
    // Blocco 4×4 per vedere come si ripetono.
    label(&mut s, 10, 345, 14, "Ripetizione 4x4 a 24 px");
    for (k, ch) in [b'.', b',', b'~', b'#', b'=', b'w', b'r', b'g', b's', b'c', b'p', b'n'].iter().enumerate() {
        for j in 0..16 {
            art::tile(&mut s, p, *ch, 10 + k as i32 * 76 + (j % 3) * 24, 370 + (j / 3) * 24, 24, 0);
        }
    }
    img.save(dir, "tiles");
}

fn chars(p: &Project, dir: &str) {
    let mut img = Img::new(1180, 760, 0x3D7A3A);
    let mut s = img.s();
    let dirs = [Dir::Down, Dir::Left, Dir::Right, Dir::Up];
    for (i, l) in presets::LOOKS.iter().enumerate() {
        let (x, y) = (10 + (i % 6) as i32 * 196, 10 + (i / 6) as i32 * 92);
        for (k, d) in dirs.iter().enumerate() {
            art::figure(&mut s, p, l.id, *d, false, x + 22 + k as i32 * 44, y + 62, 56);
        }
        art::figure(&mut s, p, l.id, Dir::Down, true, x + 22 + 4 * 44 - 8, y + 62, 28);
        label(&mut s, x, y + 68, 12, l.id);
    }
    // Mostri grandi su un fondale.
    let mut bd = Img::new(1180, 380, 0);
    let mut b = bd.s();
    art::backdrop(&mut b, 1180, 380, "prato", 0);
    let big = ["slime", "slime_blu", "pipistrello", "lupo", "fantasma", "golem", "drago", "goblin", "scheletro", "gatto"];
    for (i, m) in big.iter().enumerate() {
        let (x, y) = (70 + (i % 5) as i32 * 230, 170 + (i / 5) as i32 * 190);
        let size = if *m == "drago" { 150 } else { 120 };
        art::monster(&mut b, p, m, x, y, size, i as u32 * 9);
    }
    for (row, src) in bd.px.chunks(1180).enumerate() {
        img.px[(380 + row) * 1180..(381 + row) * 1180].copy_from_slice(src);
    }
    img.save(dir, "chars");
}

fn ui(p: &Project, dir: &str) {
    let mut img = Img::new(800, 480, 0);
    let mut s = img.s();
    art::backdrop(&mut s, 800, 480, "castello", 40);
    for (i, m) in ["drago", "golem"].iter().enumerate() {
        art::monster(&mut s, p, m, 180 + i as i32 * 170, 300, 150 - i as i32 * 30, 10);
    }
    for (i, l) in ["eroe", "mago", "chierico"].iter().enumerate() {
        art::figure(&mut s, p, l, Dir::Left, i == 1, 610 + i as i32 * 40, 220 + i as i32 * 38, 64);
    }
    // Finestra di battaglia con barre.
    art::panel(&mut s, 430, 330, 360, 140);
    for (i, (n, hp, mp, atb)) in [("Eroe", 30, 4, 40), ("Mago", 8, 20, 25), ("Chierico", 22, 14, 10)].iter().enumerate() {
        let y = 346 + i as i32 * 40;
        art::text(&mut s, 470, y, 16, n, if *hp < 10 { art::DANGER } else { art::PAPER });
        art::bar(&mut s, 560, y + 4, 80, 10, *hp, 34, if *hp < 10 { art::DANGER } else { art::HP });
        art::bar(&mut s, 650, y + 4, 60, 10, *mp, 24, art::MP);
        art::bar(&mut s, 720, y + 4, 56, 10, *atb, 40, art::ATB);
    }
    art::cursor(&mut s, 440, 346, 22);
    // Comandi.
    art::panel(&mut s, 10, 330, 180, 140);
    for (i, c) in ["Attacca", "Magia", "Oggetti", "Fuggi"].iter().enumerate() {
        art::text(&mut s, 48, 344 + i as i32 * 30, 18, c, if i == 1 { art::GOLD } else { art::PAPER });
    }
    art::cursor(&mut s, 18, 374, 24);
    // Dialogo con ritratto.
    art::panel(&mut s, 10, 10, 560, 110);
    art::portrait(&mut s, p, "mago", 22, 22, 86);
    art::text_shadow(&mut s, 122, 24, 18, "Mago", art::GOLD);
    art::text_shadow(&mut s, 122, 52, 18, "Il drago dorme sotto il faro.", art::PAPER);
    art::text_shadow(&mut s, 122, 78, 18, "Svegliarlo ora sarebbe follia.", art::PAPER);
    // Ritratti e oggetti.
    for (i, l) in ["eroe", "eroina", "re", "vecchio", "slime", "fantasma"].iter().enumerate() {
        art::portrait(&mut s, p, l, 590 + (i % 3) as i32 * 68, 10 + (i / 3) as i32 * 68, 62);
    }
    art::chest(&mut s, 20, 150, 48, false);
    art::chest(&mut s, 74, 150, 48, true);
    art::sign(&mut s, 128, 150, 48);
    art::door_marker(&mut s, 182, 150, 48, 0);
    img.save(dir, "ui");
}

fn flat(p: &Project, dir: &str) {
    let m = p.map("villaggio").unwrap();
    let ts = 32;
    let mut img = Img::new(m.w as i32 * ts, m.h as i32 * ts, 0);
    let mut s = img.s();
    let t = Instant::now();
    for _ in 0..10 {
        art::map_tiles(&mut s, p, m, 0, 0, ts, 12);
    }
    let dt = t.elapsed() / 10;
    for th in &m.things {
        let (x, y) = (th.x as i32 * ts, th.y as i32 * ts);
        match &th.kind {
            ThingKind::Npc { look, .. } => art::figure(&mut s, p, look, Dir::Down, false, x + ts / 2, y + ts - 2, ts),
            ThingKind::Chest { .. } => art::chest(&mut s, x, y, ts, false),
            ThingKind::Sign { .. } => art::sign(&mut s, x, y, ts),
            _ => art::door_marker(&mut s, x, y, ts, 0),
        }
    }
    let actors = [
        ("eroe", 7, 6, Dir::Down),
        ("eroina", 8, 6, Dir::Left),
        ("vecchio", 12, 7, Dir::Right),
        ("bambino", 5, 8, Dir::Up),
        ("gatto", 10, 8, Dir::Right),
        ("mercante", 13, 5, Dir::Down),
    ];
    for (l, x, y, d) in actors {
        art::figure(&mut s, p, l, d, false, x * ts + ts / 2, y * ts + ts - 2, ts);
    }
    art::chest(&mut s, 16 * ts, 8 * ts, ts, false);
    art::sign(&mut s, 6 * ts, 10 * ts, ts);
    println!("map_tiles {}x{} a {} px: {:?}", m.w, m.h, ts, dt);
    img.save(dir, "map");
    // La stessa mappa a 16 px: leggibilità minima.
    let mut img = Img::new(m.w as i32 * 16, m.h as i32 * 16, 0);
    let mut s = img.s();
    art::map_tiles(&mut s, p, m, 0, 0, 16, 0);
    for (l, x, y, d) in actors {
        art::figure(&mut s, p, l, d, false, x * 16 + 8, y * 16 + 15, 16);
    }
    art::chest(&mut s, 16 * 16, 8 * 16, 16, false);
    img.save(dir, "map16");
    let m = p.map("casa").unwrap();
    let mut img = Img::new(m.w as i32 * 48, m.h as i32 * 48, 0);
    let mut s = img.s();
    art::map_tiles(&mut s, p, m, 0, 0, 48, 0);
    art::figure(&mut s, p, "eroe", Dir::Up, false, 4 * 48 + 24, 5 * 48 + 46, 48);
    art::figure(&mut s, p, "vecchio", Dir::Down, false, 6 * 48 + 24, 3 * 48 + 46, 48);
    img.save(dir, "house");
}

fn mode7(p: &Project, dir: &str) {
    let m = p.map("isola").unwrap();
    for (name, cam) in [("mode7", Cam7::follow(11.5, 9.0)), ("mode7_est", Cam7 { angle: 0.9, ..Cam7::follow(9.5, 5.5) })] {
        let (w, h) = (640, 360);
        let mut img = Img::new(w, h, 0);
        let mut s = img.s();
        let t = Instant::now();
        art::mode7(&mut s, p, m, &cam, 20);
        let t1 = t.elapsed();
        art::mode7_billboards(&mut s, p, m, &cam, 20);
        let t2 = t.elapsed();
        // Il gruppo: proiettato e disegnato come sprite.
        for (i, l) in ["mago", "eroina", "eroe"].iter().enumerate() {
            let (wx, wy) = (cam.x - 0.6 + i as f32 * 0.6, cam.y + 1.0 - i as f32 * 0.5);
            if let Some((x, y, sc)) = art::project(&cam, w, h, wx, wy) {
                art::figure(&mut s, p, l, Dir::Up, i == 1, x, y, sc as i32);
            }
        }
        println!("{name}: suolo {:?}, con billboard {:?}", t1, t2);
        img.save(dir, name);
    }
}

fn backdrops(dir: &str) {
    let (w, h) = (320, 180);
    let mut img = Img::new(w * 3, h * 2, 0);
    let names: Vec<&str> = art::backdrops().collect();
    for (i, k) in names.iter().enumerate() {
        let mut one = Img::new(w, h, 0);
        let mut s = one.s();
        art::backdrop(&mut s, w, h, k, 30);
        art::text_shadow(&mut s, 8, 6, 16, k, art::PAPER);
        let (ox, oy) = ((i % 3) as i32 * w, (i / 3) as i32 * h);
        for y in 0..h {
            let d = ((oy + y) * w * 3 + ox) as usize;
            img.px[d..d + w as usize].copy_from_slice(&one.px[(y * w) as usize..((y + 1) * w) as usize]);
        }
    }
    img.save(dir, "backdrops");
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "/tmp".into());
    let mut p = format::parse(&presets::starter("x")).unwrap();
    format::merge(&mut p, &presets::map_template("isola", "isola").unwrap()).unwrap();
    if std::env::args().any(|a| a == "--bench") {
        let mut img = Img::new(64, 64, 0);
        let mut s = img.s();
        for t in presets::TILES {
            let t0 = Instant::now();
            for i in 0..200 {
                art::tile(&mut s, &p, t.ch, 0, 0, 32, i);
            }
            println!("{:10} {:?}", t.art, t0.elapsed() / 200);
        }
        return;
    }
    tiles(&p, &dir);
    chars(&p, &dir);
    ui(&p, &dir);
    flat(&p, &dir);
    mode7(&p, &dir);
    backdrops(&dir);
}
