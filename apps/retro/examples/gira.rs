//! Fa girare una cartuccia senza finestra e salva l'immagine:
//! `cargo run --release --example gira -- GIOCO FOTOGRAMMI USCITA.ppm [fotogramma:tasti ...]` (tasti in esadecimale).
use std::{env, fs, io::Write};

fn main() {
    let a: Vec<String> = env::args().collect();
    let mut c = retro::open(&a[1], fs::read(&a[1]).unwrap()).unwrap();
    let n: u32 = a[2].parse().unwrap();
    let mosse: Vec<(u32, u16)> = a[4..].iter().map(|m| {
        let (f, k) = m.split_once(':').unwrap();
        (f.parse().unwrap(), u16::from_str_radix(k, 16).unwrap())
    }).collect();
    let (mut tasti, mut suono, mut forte) = (0, 0usize, 0i16);
    let t = std::time::Instant::now();
    for i in 0..n {
        if let Some(m) = mosse.iter().find(|m| m.0 == i) { tasti = m.1; }
        c.frame(tasti);
        let s = c.audio();
        suono += s.len();
        forte = s.iter().fold(forte, |m, v| m.max(v.saturating_abs()));
        s.clear();
    }
    let ms = t.elapsed().as_millis();
    let (w, h, px) = c.video();
    let mut f = fs::File::create(&a[3]).unwrap();
    write!(f, "P6 {w} {h} 255\n").unwrap();
    for p in px { f.write_all(&p.to_be_bytes()[1..]).unwrap(); }
    println!("{}: {n} fotogrammi in {ms} ms, {suono} campioni (picco {forte}), salvataggio {:?}", c.name(), c.save().map(<[u8]>::len));
}
