//! `cargo run --release --example parla modello.gguf parole [-c] "domanda"...`: risposte sempre uguali, e i
//! tempi. `INTRO`: le istruzioni date al modello. `-c`: con le istruzioni per conversare che il modello si porta dietro.
#[path = "../tests/banco/mod.rs"]
mod banco;

use banco::*;
use haiku_llm::{gguf::File, sample::Sample, talk::{Event, Talk}, tok::Tok, Host};

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let chat = a.iter().position(|a| a == "-c").map(|i| a.remove(i)).is_some();
    let data = std::fs::read(&a[0]).unwrap();
    let mut h = Banco::new();
    h.cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut f = File::open(&mut &data[..]).unwrap();
    let tok = Tok::new(&mut f).unwrap();
    let t0 = h.now_us();
    let m = load(&mut h, &f, &data, 4096).unwrap();
    eprintln!("{:?}: {} MB in {} ms", m.shape, m.bytes() >> 20, (h.now_us() - t0) / 1000);
    let mut t = Talk::new(&f, tok, m, 1);
    t.sample = Sample::sure();
    eprintln!("{:?}", t.way());
    if chat {
        t.reset(&std::env::var("INTRO").unwrap_or_default());
    }
    for q in &a[2..] {
        if !chat {
            t.reset("");
        }
        t.ask(q).unwrap();
        let (t0, mut first, mut out) = (h.now_us(), 0, String::new());
        while t.counts().0 < a[1].parse().unwrap() {
            match t.step(&mut h) {
                Event::Text(s) => out += &s,
                Event::Busy => {}
                Event::End => break,
            }
            if first == 0 && t.counts().0 == 1 {
                first = h.now_us();
            }
        }
        println!("{q:?} {out:?}");
        eprintln!("  prima parola in {} ms, poi {:.1} al secondo", (first - t0) / 1000, (t.counts().0 as f64 - 1.0) * 1e6 / (h.now_us() - first) as f64);
    }
    t.close(&mut h);
}
