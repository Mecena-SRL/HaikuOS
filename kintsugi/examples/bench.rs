//! Misura su host del costo CPU del file system (disco in RAM, nessun I/O reale).
//! `cargo run --release -p kintsugi --features std --example bench`
use kintsugi::*;
use std::time::Instant;

fn main() {
    let cores = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(1);
    // Le primitive da sole, senza e con le vie veloci (`simd`).
    let mut buf = vec![7u8; 1 << 16];
    for fast in [false, true] {
        simd::set_fast(fast);
        let mut speed = |f: &mut dyn FnMut(&mut [u8])| {
            let t = Instant::now();
            for _ in 0..4000 {
                f(&mut buf);
            }
            4000.0 / 16.0 / 1024.0 / t.elapsed().as_secs_f64()
        };
        let b = speed(&mut |b| { std::hint::black_box(blake3::hash(b)); });
        let n = speed(&mut |b| { b.chunks(4096).for_each(|c| { std::hint::black_box(blake3::hash(c)); }) });
        let x = speed(&mut |b| chacha::xchacha20_xor(&[1; 32], &[2; 24], b));
        let r = speed(&mut |b| {
            let c: Vec<&[u8]> = b.chunks(1 << 14).collect();
            std::hint::black_box(rs::encode(&c, 2));
        });
        println!("{:10} BLAKE3 {b:.2} GB/s (a 4 KB {n:.2})  XChaCha20 {x:.2} GB/s  parità doppia (4+2) {r:.2} GB/s", if simd::avx2() { "AVX2" } else { "base" });
    }
    for threads in [1, cores] {
        println!("--- {threads} thread ---");
        for (label, props, pass) in [
            ("semplice", Props { compress: false, dedup: false, copies: 1, parity: 0 }, None),
            ("compresso", Props { compress: true, dedup: false, copies: 1, parity: 0 }, None),
            ("cifrato+compresso", Props { compress: true, dedup: false, copies: 1, parity: 0 }, Some(&b"pw"[..])),
            ("mirror 2 copie", Props { compress: false, dedup: false, copies: 2, parity: 0 }, None),
            ("RAID6 (4+2)", Props { compress: false, dedup: false, copies: 1, parity: 2 }, None),
        ] {
            let devs: Vec<Box<dyn BlockDevice>> = (0..6).map(|_| Box::new(MemDev::new(512 * 256)) as Box<dyn BlockDevice>).collect();
            let mut p = Pool::format(devs, b"b").unwrap();
            p.set_executor(Box::new(par::Threads::new(threads)));
            let fs = p.create_fs("b", FsOpts { props, passphrase: pass, kdf: Some(argon2::Params { t: 1, m: 64, p: 1 }), ..Default::default() }).unwrap();
            let mut x = 7u64;
            let big: Vec<u8> = (0..256 << 20).map(|i: usize| if i % 4096 < 2048 { (i / 64) as u8 } else { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect();
            let t = Instant::now();
            p.write_file(fs, "/big", &big).unwrap();
            p.sync().unwrap();
            let w = t.elapsed().as_secs_f64();
            let t = Instant::now();
            let back = p.read_file(fs, "/big").unwrap();
            let r = t.elapsed().as_secs_f64();
            assert_eq!(back.len(), big.len());
            p.mkdir(fs, "/small").unwrap();
            let t = Instant::now();
            for i in 0..20_000 {
                p.write_file(fs, &format!("/small/f{i}"), b"contenuto piccolo").unwrap();
            }
            p.sync().unwrap();
            let c = t.elapsed().as_secs_f64();
            println!("{label:20} scrittura {:7.0} MB/s  lettura {:7.0} MB/s  file piccoli {:8.0}/s", 256.0 / w, 256.0 / r, 20_000.0 / c);
        }
    }
    let t = Instant::now();
    let mut k = [0u8; 32];
    argon2::argon2id(&mut k, b"passphrase", &[1; 16], b"", b"", argon2::Params::DEFAULT);
    println!("Argon2id predefinito (19 MiB, t=2): {:.0} ms per tentativo", t.elapsed().as_secs_f64() * 1000.0);
}
