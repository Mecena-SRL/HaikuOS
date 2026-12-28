//! Fa girare un programma vero e salva le immagini (PPM) e il suono.
//! `cargo run --release --example gira -- CARTELLA PROGRAMMA USCITA PASSO...`
//! Passi: un numero = millisecondi da far passare (poi una foto); `k:SCAN:ASCII` un tasto premuto e lasciato;
//! `g:SCAN` / `s:SCAN` tasto giù / su. Scansioni in esadecimale.
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut pc = dos::Pc::new();
    if let Ok(v) = std::env::var("VELOCITA") { pc.speed = v.parse().unwrap(); }
    for f in std::fs::read_dir(&a[0]).unwrap().flatten().filter(|f| f.path().is_file()) {
        pc.add(&f.file_name().to_string_lossy(), std::fs::read(f.path()).unwrap());
    }
    pc.start(&a[1], "").unwrap();
    let (mut shot, mut sound) = (0, Vec::new());
    let hex = |s: &str| u8::from_str_radix(s, 16).unwrap();
    for step in &a[3..] {
        match step.split(':').collect::<Vec<_>>()[..] {
            ["k", scan, ascii] => {
                pc.key(hex(scan), hex(ascii), true);
                pc.run(80_000);
                pc.key(hex(scan), 0, false);
                pc.run(80_000);
            }
            ["g", scan] => pc.key(hex(scan), 0, true),
            ["s", scan] => pc.key(hex(scan), 0, false),
            _ => {
                let state = pc.run(step.parse::<u64>().unwrap() * 1000);
                sound.extend(pc.audio());
                let (w, h, px) = pc.frame();
                shot += 1;
                let mut f = std::fs::File::create(format!("{}{shot}.ppm", a[2])).unwrap();
                write!(f, "P6 {w} {h} 255\n").unwrap();
                f.write_all(&px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect::<Vec<_>>()).unwrap();
                println!("{shot}: {state:?} {w}x{h} modo {:02x}", pc.hw.vga.mode);
            }
        }
    }
    println!("suono: {} campioni, picco {}", sound.len(), sound.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0));
}
