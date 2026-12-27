//! Tempo di chiusura di una transazione con molti nomi e file piccoli su 1 e 8 volumi, con 1 e più thread
//! (docs/kintsugi.md, paragrafo 6). Uso: `cargo run --release --example commit [giri]`.
use kintsugi::par::Threads;
use kintsugi::*;
use std::time::Instant;

/// 300 byte per file, diversi per ognuno e poco comprimibili: stanno nell'albero, non in blocchi loro.
fn pat(i: usize) -> Vec<u8> {
    let mut x = (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (0..300).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; b"abcdefghijklmnopqrstuvwxyz 0123456789.,;:-_()[]"[(x % 47) as usize] }).collect()
}

fn main() {
    let rounds = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(5);
    for enc in [false, true] {
        for vols in [1usize, 8] {
            for threads in [1, 0] {
                let mut best = f64::MAX;
                for _ in 0..rounds {
                    let mut p = Pool::format(vec![Box::new(Shared::new(512 * 256))], b"commit").unwrap();
                    p.set_executor(Box::new(Threads::new(threads)));
                    let pass = enc.then_some(&b"frase"[..]);
                    let fs: Vec<DsId> = (0..vols).map(|v| p.create_fs(&format!("v{v}"), FsOpts { passphrase: pass, ..Default::default() }).unwrap()).collect();
                    for i in 0..16_000 {
                        p.write_file(fs[i % vols], &format!("/f{i}"), &pat(i)).unwrap();
                    }
                    let t = Instant::now();
                    p.sync().unwrap();
                    best = best.min(t.elapsed().as_secs_f64() * 1000.0);
                }
                println!("{:8} {vols} volumi, {}: {best:6.1} ms", if enc { "cifrati" } else { "in chiaro" }, if threads == 1 { "1 thread" } else { "tutti i core" });
            }
        }
    }
}
