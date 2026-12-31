//! Velocità dello strato cifrato: `cargo run --release --example velo`.
use kintsugi::argon2::Params;
use kintsugi::velo::SlotKind;
use kintsugi::*;
use std::time::Instant;

fn main() {
    for on in [false, true] {
        let mut p = Pool::format(vec![Box::new(Shared::new(1024 * 256))], b"b").unwrap();
        let fs = p.create_fs("v", FsOpts { props: Props { compress: false, dedup: false, copies: 1, parity: 0 }, ..Default::default() }).unwrap();
        if on {
            let t = Instant::now();
            p.encrypt(&[(SlotKind::Password, b"x")], Params { t: 3, m: 64 << 10, p: 1 }, b"caso", b"").unwrap();
            let k = t.elapsed();
            let t = Instant::now();
            while p.cover_step(1024).unwrap().is_some() {}
            println!("password {} ms, 1 GB coperto in {} ms", k.as_millis(), t.elapsed().as_millis());
        }
        let data: Vec<u8> = (0..8usize << 20).map(|i| (i * 2654435761) as u8).collect();
        let t = Instant::now();
        for i in 0..32 {
            p.write_file(fs, &format!("/{i}"), &data).unwrap();
        }
        p.sync().unwrap();
        let w = 256_000 / t.elapsed().as_millis().max(1);
        let t = Instant::now();
        for i in 0..32 {
            p.read_file(fs, &format!("/{i}")).unwrap();
        }
        println!("cifrato {on}: scrive {w} MB/s, legge {} MB/s", 256_000 / t.elapsed().as_millis().max(1));
    }
}
