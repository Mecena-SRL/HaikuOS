//! Screenshot dell'interfaccia in PPM (host). `chess shot OUT.ppm W H SCENA`.

use chess::app::App;
use chess::raster::Surface;
use std::fs;

/// Immagine 0xRRGGBB con mescolanza reale (il backend a 32 bit di HaikuOS fa lo stesso).
pub struct Img {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Img {
    pub fn new(w: i32, h: i32, bg: u32) -> Img {
        Img { w, h, px: vec![bg; (w * h) as usize] }
    }
    pub fn save_ppm(&self, path: &str) {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        for &p in &self.px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        fs::write(path, out).expect("scrittura PPM");
    }
}

impl Surface for Img {
    fn width(&self) -> i32 {
        self.w
    }
    fn height(&self) -> i32 {
        self.h
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        let i = (y * self.w + x) as usize;
        self.px[i] = chess::raster::mix(self.px[i], rgb, a as u32);
    }
}

pub fn cmd_shot(a: &[String]) {
    let (out, w, h) = (&a[0], a[1].parse().unwrap(), a[2].parse().unwrap());
    let scene = a.get(3).map_or("pieces", String::as_str);
    let mut img = Img::new(w, h, chess::theme::BG);
    if scene == "pieces" {
        pieces_sheet(&mut img);
    } else {
        let app = scene_app(scene, w, h);
        let t = std::time::Instant::now();
        chess::draw::draw(&mut img, &app);
        eprintln!("disegno {scene} {w}x{h}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    }
    img.save_ppm(out);
}

fn play(app: &mut App, sans: &str) {
    for m in sans.split_whitespace() {
        let mv = chess::san::parse_san(&app.game.pos, m).unwrap_or_else(|| panic!("{m}"));
        app.play(mv);
        app.now += 1000;
        app.tick(app.now);
    }
}

/// Scene dimostrative, tutte deterministiche.
pub fn scene_app(scene: &str, w: i32, h: i32) -> App {
    let mut a = App::new(w, h);
    let mut tt = vec![chess::search::TtEntry::default(); 1 << 16];
    match scene {
        "start" => {}
        "select" => {
            play(&mut a, "e4 e5 Nf3 Nc6 Bc4 Bc5 c3 Nf6 d4 exd4 cxd4 Bb4+");
            a.mode = 2;
            a.players = chess::app::MODES[2].0;
            a.update_message();
            a.select(chess::parse_square(b"c1").unwrap());
        }
        "check" => {
            play(&mut a, "e4 e5 Nf3 d6 Bc4 Bg4 Nc3 g6 Nxe5 Bxd1 Bxf7+");
        }
        "mate" => {
            play(&mut a, "e4 e5 Bc4 Nc6 Qh5 Nf6 Qxf7#");
        }
        "promo" => {
            a.mode = 2;
            a.players = chess::app::MODES[2].0;
            a.load("8/1P3k2/8/8/4K3/8/6p1/8 w - - 0 50");
            a.select(chess::parse_square(b"b7").unwrap());
            a.select(chess::parse_square(b"b8").unwrap());
        }
        "hint" => {
            play(&mut a, "d4 d5 c4 e6 Nc3 Nf6 Bg5 Be7 e3 O-O Nf3 Nbd7 Rc1 c6");
            a.hint(&mut tt, &chess::search::NoClock);
        }
        "flipped" | "clock" => {
            a.mode = 1;
            a.players = chess::app::MODES[1].0;
            a.flipped = true;
            if scene == "clock" {
                a.tc = 3;
                a.clock = chess::clock::Clock::new(3);
            }
            play(&mut a, "e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 a6 Be3 e5 Nb3 Be6 f3 Be7 Qd2 O-O O-O-O Nbd7 g4 b5 g5 b4 Ne2 Ne8 f4 a5 f5 a4 Nbd4 exd4 Nxd4 b3 Kb1 bxc2+ Nxc2");
            a.update_message();
            a.now += 7_400;
            a.tick(a.now);
        }
        "anim" => {
            play(&mut a, "e4 e5 Nf3 Nc6 Bb5 a6");
            let m = chess::san::parse_san(&a.game.pos, "Bxc6").unwrap();
            a.play(m);
            a.now += chess::app::ANIM_MS / 2;
            a.tick(a.now);
        }
        "draw" => {
            a.mode = 2;
            a.players = chess::app::MODES[2].0;
            play(&mut a, "Nf3 Nf6 Ng1 Ng8 Nf3 Nf6 Ng1 Ng8");
        }
        other => panic!("scena sconosciuta: {other}"),
    }
    a
}

fn pieces_sheet(img: &mut Img) {
    use chess::theme::*;
    let s = (img.w / 6).min(img.h / 2) as f32;
    for c in 0..2u8 {
        for k in 0..6u8 {
            let (x, y) = (k as f32 * s, c as f32 * s);
            let sq = if (k + c) % 2 == 0 { SQ_LIGHT } else { SQ_DARK };
            img.fill_rect(x as i32, y as i32, s as i32, s as i32, sq);
            chess::pieces::draw_piece(img, k, chess::pieces::ink(c), x + s * 0.06, y + s * 0.04, s * 0.88, 255);
        }
    }
}
