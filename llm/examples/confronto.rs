//! Confronto con un altro motore: `cargo run --release --example confronto file.gguf...`. Accanto a ogni
//! `x.gguf` serve `x.ref`: quanti token, quanti voti, i token, poi i voti dopo il 1º, il 18º e l'ultimo
//! (parole di 32 bit).
#[path = "../tests/banco/mod.rs"]
mod banco;

use banco::*;
use haiku_llm::gguf::File;

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).unwrap();
        let r: Vec<u32> = std::fs::read(path.replace(".gguf", ".ref")).unwrap().chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        let (n, vocab) = (r[0] as usize, r[1] as usize);
        let (toks, votes) = r[2..].split_at(n);
        let f = File::open(&mut &data[..]).unwrap();
        let mut h = Banco::new();
        let mut m = load(&mut h, &f, &data, 128).unwrap();
        let (mut from, mut line) = (0, format!("{:40}", path.rsplit('/').next().unwrap()));
        for (k, to) in [1, 18, n].into_iter().enumerate() {
            let got = read(&mut h, &mut m, &toks[from..to]);
            from = to;
            let want: Vec<f32> = votes[k * vocab..][..vocab].iter().map(|b| f32::from_bits(*b)).collect();
            let d = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a * b) as f64).sum::<f64>();
            let cos = d(&got, &want) / (d(&got, &got) * d(&want, &want)).sqrt();
            let far = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            line += &format!("  {cos:.5} (max {far:.3})");
        }
        println!("{line}");
        m.close(&mut h);
    }
}
