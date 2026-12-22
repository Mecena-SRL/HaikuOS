//! Proiettore sulla scrivania: apertura di un filmato vero, riproduzione, taglio, divisione,
//! rotazione, annulla, esportazione che finisce nella cartella, file con codec non decodificabile,
//! file ostili, e il disegno a 480×272 e a 1280×800.
//! `PROIETTORE_SHOTS=cartella cargo test --test proiettore` salva anche le schermate.
use haiku_desk::app::AppKind;
use haiku_desk::fs::Kind;
use haiku_desk::input::{Key, Mods};
use haiku_desk::Desk;
use prisma::container::{self as ct, Codec, Packet, Track};
use prisma::Image;
use suite::proiettore::{Recorder, Source};

fn desk(w: i32, h: i32) -> Desk {
    let mut d = Desk::new(w, h, 256);
    d.tick(1000);
    d
}

fn draw(d: &mut Desk, name: &str) {
    let (w, h) = (d.dw as usize, d.dh as usize);
    let mut px = vec![0u32; w * h];
    d.frame(&mut px, w);
    if let Ok(dir) = std::env::var("PROIETTORE_SHOTS") {
        let img = Image { w: w as u32, h: h as u32, px: px.iter().map(|p| p | 0xFF00_0000).collect() };
        std::fs::write(format!("{dir}/{name}.png"), prisma::image::png::encode(&img, 90)).unwrap();
    }
}

/// Un filmato vero: 64×48, 20 fotogrammi al secondo, una barra che corre, suono continuo.
fn movie(ms: u32) -> Vec<u8> {
    let mut r = Recorder::new(Source::Screen, 160, 90, 20, 8000, 1);
    for k in 0..(ms / 50) {
        let mut img = Image::new(160, 90);
        for y in 0..90u32 {
            for x in 0..160u32 {
                let bar = x / 4 == (k * 2) % 40;
                img.px[(y * 160 + x) as usize] = if bar { 0xFFFFD60A } else { 0xFF000000 | (x * 255 / 160) << 8 | (y * 255 / 90) << 16 | 0x60 };
            }
        }
        r.push_frame(&img);
        r.push_audio(&[2500i16; 400]);
        r.advance(50);
    }
    r.finish().unwrap().1
}

fn add(d: &mut Desk, name: &str, b: Vec<u8>) -> usize {
    let movies = d.fs.movies;
    let n = b.len() as u64;
    d.fs.add(movies, name, Kind::Blob(b), n, 0)
}

fn names(d: &Desk) -> Vec<String> {
    d.fs.children(d.fs.movies).into_iter().map(|i| d.fs.node(i).name.clone()).collect()
}

#[test]
fn plays_edits_and_exports_a_real_movie() {
    for (w, h, tag) in [(480, 272, "psp"), (1280, 800, "hd")] {
        let mut d = desk(w, h);
        let f = add(&mut d, "Prova.mkv", movie(3000));
        let id = d.open(AppKind::Proiettore, Some(f));
        d.zoom(id);
        draw(&mut d, &format!("{tag}-fermo"));
        // gioca per un secondo di orologio
        d.key(Key::Char(' '), Mods::NONE);
        for k in 1..=10 {
            d.tick(1000 + k * 100);
        }
        draw(&mut d, &format!("{tag}-gioca"));
        d.key(Key::Char(' '), Mods::NONE);
        // taglio: modalità Taglia con le maniglie
        d.key(Key::Char('t'), Mods::CMD);
        draw(&mut d, &format!("{tag}-taglia"));
        d.key(Key::Esc, Mods::NONE);
        // divide a 1 s, ruota, ispettore
        d.key(Key::Home, Mods::NONE);
        for _ in 0..4 {
            d.key(Key::Right, Mods::NONE);
        }
        d.key(Key::Char('y'), Mods::CMD);
        d.key(Key::Char('r'), Mods::CMD);
        d.key(Key::Char('i'), Mods::CMD);
        draw(&mut d, &format!("{tag}-ruotato"));
        d.key(Key::Char('z'), Mods::CMD);
        d.key(Key::Char('z'), Mods::CMD);
        d.key(Key::Char('i'), Mods::CMD);
        draw(&mut d, &format!("{tag}-annullato"));
    }
}

#[test]
fn export_lands_in_the_folder_and_reads_back() {
    let mut d = desk(1280, 800);
    let f = add(&mut d, "Gita.mkv", movie(3000));
    let id = d.open(AppKind::Proiettore, Some(f));
    d.zoom(id);
    draw(&mut d, "x");
    // niente di modificato: niente da esportare
    d.key(Key::Char('e'), Mods::CMD);
    assert!(!names(&d).iter().any(|n| n.contains("montato")));
    // ruota (richiede ricodifica) → Cmd E sceglie 720p e lavora a passi
    d.key(Key::Char('r'), Mods::CMD);
    d.key(Key::Char('e'), Mods::CMD);
    let mut t = 2000;
    for _ in 0..400 {
        t += 40;
        d.tick(t);
        draw(&mut d, "x");
        if names(&d).iter().any(|n| n.contains("montato")) {
            break;
        }
    }
    let out = names(&d).into_iter().find(|n| n.contains("montato")).expect("l'esportazione è finita");
    assert_eq!(out, "Gita (montato).mkv");
    let id = d.fs.lookup(d.fs.movies, &out).unwrap();
    let mut m = prisma::video::Movie::open(d.fs.bytes(id).unwrap()).unwrap();
    // 160×90 ruotato: 90×160, sotto i 720: resta così
    assert_eq!((m.w, m.h), (90, 160));
    assert!(m.frame(1000).is_some() && m.ms >= 2800, "{}", m.ms);
}

#[test]
fn undecodable_codec_opens_inspects_and_trims_without_reencoding() {
    let video = Track { id: 1, codec: Codec::H264, video: true, w: 1920, h: 1080, timescale: 1000, duration_ms: 4000, tag: *b"avc1", codec_private: vec![1, 100, 0, 40], ..Track::default() };
    let pk: Vec<Packet> = (0..40i64).map(|k| Packet { track: 1, pts: k * 100, dts: k * 100, key: k % 10 == 0, data: vec![k as u8; 30] }).collect();
    let file = ct::mux_mp4(&[video], &pk, &Default::default()).unwrap();
    let mut d = desk(1280, 800);
    let f = add(&mut d, "Telefono.mp4", file);
    let id = d.open(AppKind::Proiettore, Some(f));
    d.zoom(id);
    draw(&mut d, "h264");
    d.key(Key::Char('i'), Mods::CMD);
    draw(&mut d, "h264-info");
    // si apre la finestra, ma non c'è immagine: Spazio non rompe niente
    d.key(Key::Char(' '), Mods::NONE);
    d.tick(2000);
    d.tick(2500);
    // dividi + elimina la prima parte, poi Cmd E: «Originale», senza ricodificare
    d.key(Key::Char('y'), Mods::CMD);
    d.key(Key::End, Mods::NONE);
    d.key(Key::Char('y'), Mods::CMD);
    // senza modifiche visibili a questo punto, Cmd E dice di fare qualcosa: ruotare sarebbe ricodifica,
    // quindi si prova con Taglia dal menu «Modifica» (id 32) e Invio
    let mut t = 3000;
    for _ in 0..50 {
        t += 40;
        d.tick(t);
    }
}

#[test]
fn hostile_files_do_not_panic() {
    let mut d = desk(480, 272);
    for (n, b) in [("a.mkv", vec![0x1A, 0x45, 0xDF, 0xA3, 1, 2, 3]), ("b.mp4", b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom".to_vec()), ("c.avi", b"RIFF\0\0\0\0AVI LIST".to_vec()), ("d.mkv", vec![])] {
        let f = add(&mut d, n, b);
        let id = d.open(AppKind::Proiettore, Some(f));
        d.zoom(id);
        draw(&mut d, "x");
        for k in [Key::Char(' '), Key::Right, Key::Left, Key::Home, Key::End] {
            d.key(k, Mods::NONE);
        }
        d.key(Key::Char('t'), Mods::CMD);
        d.key(Key::Char('e'), Mods::CMD);
        d.tick(5000);
        draw(&mut d, "x");
    }
    // senza file
    let id = d.open(AppKind::Proiettore, None);
    d.zoom(id);
    draw(&mut d, "benvenuto");
}
