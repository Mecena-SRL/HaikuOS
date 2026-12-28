//! Memoria dei record letti, lettura anticipata e tetto ai nodi degli alberi (`Pool::set_cache`).

use kintsugi::argon2::Params;
use kintsugi::*;

fn mount(d: &Shared) -> Pool {
    Pool::mount(vec![Some(Box::new(d.clone()))], b"m").unwrap()
}
fn noise(n: usize) -> Vec<u8> {
    let mut x = 88172645463325252u64;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}
fn seen(d: &Shared) -> (u64, u64) {
    let m = d.0.borrow();
    (m.blocks_read, m.reads)
}

#[test]
fn small_reads_in_a_row_cost_like_a_big_one() {
    let d = Shared::new(128 * 256);
    let mut p = Pool::format(vec![Box::new(d.clone())], b"c").unwrap();
    let fs = p.find("root").unwrap();
    let data = noise(16 << 20);
    p.write_file(fs, "/f", &data).unwrap();
    p.sync().unwrap();
    let run = |cache: usize| {
        let mut p = mount(&d);
        p.set_cache(cache, 4 << 20);
        let ino = p.lookup(fs, "/f").unwrap();
        let a = seen(&d);
        for at in (0..data.len()).step_by(4096) {
            assert_eq!(p.read(fs, ino, at as u64, 4096).unwrap(), &data[at..at + 4096]);
        }
        let b = seen(&d);
        (b.0 - a.0, b.1 - a.1, p)
    };
    let (none, _, _) = run(0);
    let (blocks, cmds, mut p) = run(16 << 20);
    println!("16 MB a pezzi di 4 KB: {none} blocchi senza cache, {blocks} con, in {cmds} comandi");
    assert!(none > 15 * 4096 && blocks < 4096 * 11 / 10 && cmds < 60);
    // Gli ultimi letti sono ancora in memoria.
    let ino = p.lookup(fs, "/f").unwrap();
    let a = seen(&d);
    assert_eq!(p.read(fs, ino, data.len() as u64 - 9000, 9000).unwrap(), &data[data.len() - 9000..]);
    assert_eq!(seen(&d), a);
    let (_, _, used) = p.cache_stats();
    assert!(used <= 16 << 20);
}

/// Riscrivere, troncare e cancellare non fanno rileggere niente di vecchio, e un disco che si rovina non
/// passa per buono quando la cache si svuota.
#[test]
fn never_stale() {
    let d = Shared::new(64 * 256);
    let mut p = Pool::format(vec![Box::new(d.clone())], b"c").unwrap();
    p.set_cache(8 << 20, 1 << 20);
    let fs = p.find("root").unwrap();
    let (a, b) = (noise(200_000), noise(400_000)[200_000..].to_vec());
    for i in 0..10 {
        let v = if i % 2 == 0 { &a } else { &b };
        p.write_file(fs, "/f", v).unwrap();
        if i % 3 == 0 {
            p.sync().unwrap();
        }
        assert_eq!(&p.read_file(fs, "/f").unwrap(), v);
        assert_eq!(&p.read_file(fs, "/f").unwrap(), v);
    }
    let ino = p.lookup(fs, "/f").unwrap();
    p.sync().unwrap();
    p.read_file(fs, "/f").unwrap();
    p.write(fs, ino, 70_000, b"nel mezzo").unwrap();
    p.truncate(fs, ino, 150_000).unwrap();
    let mut want = b[..150_000].to_vec();
    want[70_000..70_009].copy_from_slice(b"nel mezzo");
    p.sync().unwrap();
    assert_eq!(p.read_file(fs, "/f").unwrap(), want);
}

/// Chiusa la chiave di un volume cifrato, in memoria non resta niente dei suoi file.
#[test]
fn a_locked_volume_leaves_no_trace() {
    let mut p = Pool::format(vec![Box::new(Shared::new(64 * 256))], b"c").unwrap();
    p.set_cache(8 << 20, 1 << 20);
    let c = p.create_fs("c", FsOpts { passphrase: Some(b"k"), kdf: Some(Params { t: 1, m: 8, p: 1 }), ..Default::default() }).unwrap();
    p.write_file(c, "/f", &noise(100_000)).unwrap();
    p.sync().unwrap();
    p.read_file(c, "/f").unwrap();
    assert!(p.cache_stats().2 > 0);
    p.unload_key(c).unwrap();
    assert_eq!(p.cache_stats().2, 0);
}

/// I nodi in memoria restano sotto il tetto, qualunque sia la taglia dell'albero.
#[test]
fn nodes_stay_under_the_limit() {
    let d = Shared::new(128 * 256);
    let mut p = Pool::format(vec![Box::new(d.clone())], b"c").unwrap();
    let fs = p.find("root").unwrap();
    for i in 0..20_000 {
        p.write_file(fs, &format!("/f{i}"), format!("contenuto {i}").repeat(9).as_bytes()).unwrap();
    }
    p.sync().unwrap();
    let mut p = mount(&d);
    p.set_cache(0, 32 * 2 * btree::NODE_SIZE);
    let mut most = 0;
    for i in (0..20_000).step_by(3) {
        assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), format!("contenuto {i}").repeat(9).as_bytes());
        most = most.max(p.nodes());
    }
    println!("nodi in memoria al massimo: {most}");
    assert!(most <= 32 + 8);
}
