//! Misura su host del costo CPU del file system (disco in RAM, nessun I/O reale).
//! `cargo run --release -p kintsugi --example bench`
use kintsugi::*;
use std::time::Instant;

fn main() {
    for (label, props, pass) in [
        ("semplice", Props { compress: false, dedup: false, copies: 1, parity: 0 }, None),
        ("compresso", Props { compress: true, dedup: false, copies: 1, parity: 0 }, None),
        ("cifrato+compresso", Props { compress: true, dedup: false, copies: 1, parity: 0 }, Some(&b"pw"[..])),
        ("mirror 2 copie", Props { compress: false, dedup: false, copies: 2, parity: 0 }, None),
    ] {
        let mut p = Pool::format(vec![Box::new(MemDev::new(1024 * 256)), Box::new(MemDev::new(1024 * 256))], b"b").unwrap();
        let fs = p.create_fs("b", FsOpts { props, passphrase: pass, kdf_cost: 8 }).unwrap();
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
