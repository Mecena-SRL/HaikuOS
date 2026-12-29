//! `IA_OCR=cartella cargo test --release --test ocr`: la cartella ha i tre file di `scarica.sh` e `prova.ppm`
//! (P6). Senza la variabile non fa niente.
use haiku_ia::ocr::{Immagine, Ocr};
use haiku_ia::Team;

struct Fili;
impl Team for Fili {
    fn cores(&self) -> usize {
        4
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    f(i);
                });
            }
        });
    }
}

#[test]
fn legge_la_pagina_di_prova() {
    let Ok(dir) = std::env::var("IA_OCR") else { return };
    let read = |n: &str| std::fs::read(format!("{dir}/{n}")).unwrap();
    let (det, rec, yml) = (read("ocr-trova-v6.onnx"), read("ocr-leggi-v6.onnx"), read("ocr-caratteri-v6.yml"));
    let ocr = Ocr::new(&det, &rec, core::str::from_utf8(&yml).unwrap()).expect("modelli");
    let ppm = read("prova.ppm");
    let mut head = ppm.splitn(4, |&b| b == b'\n');
    let _ = head.next();
    let size = core::str::from_utf8(head.next().unwrap()).unwrap();
    let larga: usize = size.split(' ').next().unwrap().parse().unwrap();
    let _ = head.next();
    let px: Vec<u32> = head.next().unwrap().chunks_exact(3).map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
    let img = Immagine { px: &px, larga };
    let t = std::time::Instant::now();
    let riquadri = ocr.trova(img, &Fili).expect("rilevatore");
    eprintln!("{} riquadri in {:?}", riquadri.len(), t.elapsed());
    let testo: Vec<String> = riquadri.iter().map(|&r| ocr.riga(img, r, &Fili).expect("lettura")).collect();
    eprintln!("{:?}\n{}", t.elapsed(), testo.join("\n"));
    for atteso in ["HaikuOS legge il testo", "Fattura n. 2026/118", "perché", "1.234,56"] {
        assert!(testo.iter().any(|r| r.contains(atteso)), "manca «{atteso}»");
    }
}
