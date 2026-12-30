//! Fa girare un programma vero e salva le immagini (PPM) e il suono.
//! `cargo run --release --example gira -- CARTELLA PROGRAMMA USCITA PASSO...`
//! Passi: un numero = millisecondi da far passare (poi una foto); `k:SCAN:ASCII` un tasto premuto e lasciato;
//! `m:X:Y` un clic in un programma di Windows;
//! `g:SCAN` / `s:SCAN` tasto giù / su. Scansioni in esadecimale.
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut pc = dos::Pc::new();
    if let Ok(v) = std::env::var("VELOCITA") { pc.speed = v.parse().unwrap(); }
    carica(&mut pc, std::path::Path::new(&a[0]), "");
    pc.extended(std::env::var("ESTESA").map_or(4, |v| v.parse().unwrap()) << 20);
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
            ["m", x, y] => {
                let (x, y) = (x.parse().unwrap(), y.parse().unwrap());
                pc.pointer(x, y, true);
                pc.run(80_000);
                pc.pointer(x, y, false);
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
    let at = pc.cpu.seg[x86cpu::CS].base + pc.cpu.ip;
    let code: Vec<u8> = pc.hw.ram.get(at as usize..at as usize + 8).map_or(Vec::new(), |c| c.to_vec());
    println!("{}\ncodice a {at:x}: {code:02x?} {:x?}", pc.text().trim_end(), pc.state);
    for s in &pc.shortcuts { println!("icona: {s:?}"); }
    let saved = pc.saved();
    let mut i = 0;
    while i < saved.len() {
        let n = saved[i] as usize;
        let len = u32::from_le_bytes(saved[i + 1 + n..i + 5 + n].try_into().unwrap()) as usize;
        println!("scritto: {} ({len} byte)", String::from_utf8_lossy(&saved[i + 1..i + 1 + n]));
        i += 5 + n + len;
    }
    println!("suono: {} campioni, picco {}", sound.len(), sound.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0));
}

fn carica(pc: &mut dos::Pc, dir: &std::path::Path, prefisso: &str) {
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let nome = format!("{prefisso}{}", f.file_name().to_string_lossy());
        if f.path().is_dir() { carica(pc, &f.path(), &format!("{nome}/")) } else { pc.add(&nome, std::fs::read(f.path()).unwrap()) }
    }
}
