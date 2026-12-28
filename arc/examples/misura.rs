//! `cargo run --release --example misura -- CARTELLA`: Origami contro se stesso a varie misure di blocco
//! (dimensione, tempo per scrivere, per leggere un file a caso, per leggere tutto).
use haiku_arc::{ori, Archivio, File};
use std::path::Path;
use std::time::Instant;

fn scorri(d: &Path, base: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    for e in std::fs::read_dir(d).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() { scorri(&p, base, out) } else { out.push((p.strip_prefix(base).unwrap().to_string_lossy().into(), std::fs::read(&p).unwrap())) }
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("cartella");
    let mut f = Vec::new();
    scorri(Path::new(&dir), Path::new(&dir), &mut f);
    f.sort();
    let tot: usize = f.iter().map(|x| x.1.len()).sum();
    let file: Vec<File> = f.iter().map(|(n, d)| File { nome: n, cartella: false, dati: d, mtime: 0 }).collect();
    println!("{} file, {tot} byte", file.len());
    for (nome, mb4, svelto) in [("massimo 1 MB", 4, false), ("massimo 2 MB", 8, false), ("massimo 4 MB", 16, false), ("massimo 8 MB", 32, false), ("massimo 256 KB", 1, false), ("massimo 64 KB", 0, false), ("svelto 64 KB", 0, true), ("svelto 2 MB", 8, true)] {
        let o = ori::Opzioni { blocco: if mb4 == 0 { 64 << 10 } else { mb4 << 18 }, svelto, ..Default::default() };
        let t = Instant::now();
        let b = ori::crea(&file, None, &[0; 32], o).unwrap();
        let scrivi = t.elapsed();
        let n = b.len();
        let dati: haiku_arc::Dati = std::rc::Rc::new(b);
        // Venti file a caso, ognuno da un archivio appena aperto.
        let t = Instant::now();
        for k in 0..20 {
            let mut a = Archivio::apri(dati.clone(), "a.ori", None, 1 << 30).unwrap();
            let i = k * 997 % a.voci().len();
            std::hint::black_box(a.estrai(i, 1 << 30).unwrap());
        }
        let uno = t.elapsed() / 20;
        let mut a = Archivio::apri(dati, "a.ori", None, 1 << 30).unwrap();
        let t = Instant::now();
        for i in 0..a.voci().len() {
            std::hint::black_box(a.estrai(i, 1 << 30).unwrap());
        }
        println!("{nome:16} {n:>10} byte ({:.1}%)  scrivi {:.2} s  un file {:.1} ms  tutto {:.2} s", n as f64 * 100.0 / tot as f64, scrivi.as_secs_f64(), uno.as_secs_f64() * 1000.0, t.elapsed().as_secs_f64());
    }
}
