//! Test a modello: operazioni casuali deterministiche confrontate con una mappa in memoria.
//! Dopo ogni fase: verifica completa (allocazione = raggiungibilità, struttura logica).

use kintsugi::*;
use std::collections::BTreeMap;

struct Rnd(u64);
impl Rnd {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn data(r: &mut Rnd) -> Vec<u8> {
    let n = match r.below(10) {
        0..=5 => r.below(3000),
        6..=8 => r.below(150_000),
        _ => 400_000 + r.below(100_000),
    } as usize;
    let s = r.next();
    // Metà comprimibile, metà no.
    if s % 2 == 0 {
        (0..n).map(|i| (i / 7 % 26) as u8 + b'a').collect()
    } else {
        let mut x = s | 1;
        (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
    }
}

fn check(p: &mut Pool, fs: DsId, m: &BTreeMap<String, Vec<u8>>) {
    for (k, v) in m {
        assert_eq!(&p.read_file(fs, k).unwrap(), v, "{k}");
    }
    let r = p.verify().unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.free_but_used, 0);
    assert_eq!(r.leaked, 0, "{:?}", r);
}

#[test]
fn random_ops_against_model() {
    let disk = Shared::new(256 * 256);
    let mut p = Pool::format(vec![Box::new(disk.clone())], b"m").unwrap();
    // Metà delle esecuzioni con thread veri: il commit e le letture parallele devono dare
    // esattamente lo stesso risultato.
    if std::env::var("KINTSUGI_SERIAL").is_err() {
        p.set_executor(Box::new(kintsugi::par::Threads::new(4)));
    }
    let fs = p.create_fs("w", FsOpts { props: Props { compress: true, dedup: true, copies: 1, parity: 0 }, ..Default::default() }).unwrap();
    let mut r = Rnd(0xC0FFEE);
    let mut m: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let dirs = ["/", "/a", "/b", "/a/x", "/a/x/y"];
    for d in &dirs[1..] {
        p.mkdir(fs, d).unwrap();
    }
    let mut snaps: Vec<(DsId, BTreeMap<String, Vec<u8>>)> = Vec::new();
    let steps = std::env::var("KINTSUGI_MODEL_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(4000u64);
    for step in 0..steps {
        let dir = dirs[r.below(dirs.len() as u64) as usize];
        let name = format!("{}/n{}", dir.trim_end_matches('/'), r.below(400));
        match r.below(20) {
            0..=6 => {
                let d = data(&mut r);
                p.write_file(fs, &name, &d).unwrap();
                m.insert(name, d);
            }
            7..=8 => {
                if let Some(v) = m.get_mut(&name) {
                    let off = r.below(v.len() as u64 + 70_000) as usize;
                    let chunk: Vec<u8> = (0..r.below(90_000)).map(|i| (i * 13) as u8).collect();
                    let ino = p.lookup(fs, &name).unwrap();
                    p.write(fs, ino, off as u64, &chunk).unwrap();
                    if v.len() < off + chunk.len() {
                        v.resize(off + chunk.len(), 0);
                    }
                    v[off..off + chunk.len()].copy_from_slice(&chunk);
                }
            }
            9 => {
                if let Some(v) = m.get_mut(&name) {
                    let n = r.below(v.len() as u64 + 100_000);
                    let ino = p.lookup(fs, &name).unwrap();
                    p.truncate(fs, ino, n).unwrap();
                    v.resize(n as usize, 0);
                }
            }
            10..=13 => {
                let res = p.unlink(fs, &name);
                assert_eq!(res.is_ok(), m.remove(&name).is_some());
            }
            14..=15 => {
                let to = format!("{}/n{}", dirs[r.below(dirs.len() as u64) as usize].trim_end_matches('/'), r.below(400));
                let res = p.rename(fs, &name, &to);
                if let Some(v) = m.remove(&name) {
                    res.unwrap();
                    m.insert(to, v);
                } else {
                    assert_eq!(res, Err(Error::NotFound));
                }
            }
            16 => {
                if m.contains_key(&name) {
                    let to = format!("{name}.ref");
                    p.clone_file(fs, &name, &to).unwrap();
                    let v = m[&name].clone();
                    m.insert(to, v);
                }
            }
            17 => p.sync().unwrap(),
            18 => {
                if snaps.len() < 4 && r.below(4) == 0 {
                    let s = p.snapshot(fs, &format!("s{step}")).unwrap();
                    snaps.push((s, m.clone()));
                } else if !snaps.is_empty() && r.below(3) == 0 {
                    let (s, _) = snaps.remove(r.below(snaps.len() as u64) as usize);
                    p.destroy(s).unwrap();
                }
            }
            _ => {
                if r.below(25) == 0 {
                    p.sync().unwrap();
                    drop(p);
                    p = Pool::mount(vec![Some(Box::new(disk.clone()))], b"m").unwrap();
                    p.set_executor(Box::new(kintsugi::par::Threads::new(3)));
                }
            }
        }
        if step % 1000 == 999 {
            check(&mut p, fs, &m);
            for (s, sm) in &snaps {
                for (k, v) in sm.iter().take(30) {
                    assert_eq!(&p.read_file(*s, k).unwrap(), v);
                }
            }
        }
    }
    check(&mut p, fs, &m);
    // Rollback all'ultimo snapshot rimasto: torna esattamente il suo modello.
    if let Some((s, sm)) = snaps.last().cloned() {
        p.rollback(fs, s).unwrap();
        check(&mut p, fs, &sm);
    }
}
