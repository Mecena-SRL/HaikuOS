//! Compattazione dello spazio libero, e memoria dei giri lunghi.
//!
//! `KINTSUGI_COMPACT_ROUNDS=40 KINTSUGI_SEED=5 cargo test --release -p kintsugi --test compact`

use kintsugi::*;
use std::collections::BTreeMap;

fn env(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}
struct Rnd(u64);
impl Rnd {
    fn n(&mut self, m: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % m.max(1)
    }
}
/// Byte che non si comprimono.
fn pat(n: usize, seed: u64) -> Vec<u8> {
    let mut r = Rnd(seed * 7919 + 1);
    (0..n).map(|_| r.n(256) as u8).collect()
}
fn clean(p: &mut Pool, what: &str) {
    let v = p.verify().unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert!(v.errors.is_empty() && v.free_but_used == 0 && v.leaked == 0, "{what}: {v:?}");
}
fn disks(n: usize, mb: usize) -> Vec<Shared> {
    (0..n).map(|_| Shared::new(mb as u64 * 256)).collect()
}
fn pool(d: &[Shared], copies: u8) -> (Pool, DsId) {
    let mut p = Pool::format(d.iter().map(|d| Box::new(d.clone()) as Box<dyn BlockDevice>).collect(), b"s").unwrap();
    let ds = p.create_fs("dati", FsOpts { props: Props { copies, ..Props::default() }, ..FsOpts::default() }).unwrap();
    (p, ds)
}
fn mount(d: &[Shared]) -> Pool {
    Pool::mount(d.iter().map(|d| Some(Box::new(d.clone()) as Box<dyn BlockDevice>)).collect(), b"s").unwrap()
}
/// Riempie il pool di file da 40 KB e ne cancella uno sì e uno no: restano buchi troppo stretti per un record.
fn crumble(p: &mut Pool, ds: DsId) -> Vec<u64> {
    p.sync().unwrap();
    let mut n = 0;
    while p.write_file(ds, &format!("/f{n}"), &pat(40_000, n)).is_ok() {
        n += 1;
        if n % 100 == 0 {
            p.sync().unwrap();
        }
    }
    let _ = p.unlink(ds, &format!("/f{n}"));
    for i in (0..n).step_by(2) {
        p.unlink(ds, &format!("/f{i}")).unwrap();
    }
    for _ in 0..4 {
        p.sync().unwrap();
    }
    (0..n).skip(1).step_by(2).collect()
}

#[test]
fn crumbs_become_whole_places() {
    for copies in [1, 2] {
        let d = disks(copies as usize, 96);
        let (mut p, ds) = pool(&d, copies);
        let left = crumble(&mut p, ds);
        let snap = p.snapshot(ds, "prima").unwrap();
        assert!(p.needs_compact(), "{copies}");
        // A passi, mentre si legge, si scrive e si cancella.
        let (mut k, mut rounds) = (0, 0);
        while p.start_compact().unwrap() {
            assert!(p.progress().unwrap().tidy);
            while p.pass_step(8).unwrap().is_none() {
                if k % 7 == 0 && k < 300 {
                    p.write_file(ds, &format!("/n{}", k % 5), &pat(3000, k)).unwrap();
                    assert!(p.read_file(ds, &format!("/f{}", left[k as usize % left.len()])).is_ok());
                }
                k += 1;
            }
            for _ in 0..4 {
                p.sync().unwrap();
            }
            rounds += 1;
            assert!(rounds < 20, "non finisce mai");
        }
        assert!(p.compacted() > 0 && !p.needs_compact());
        clean(&mut p, "dopo");
        // Lo spazio libero si può usare per un file solo.
        let free = p.space().0 as usize / copies as usize;
        let big = pat(free * 7 / 10, 999);
        p.write_file(ds, "/grande", &big).unwrap();
        p.sync().unwrap();
        drop(p);
        let mut p = mount(&d);
        for i in left {
            assert_eq!(p.read_file(ds, &format!("/f{i}")).unwrap(), pat(40_000, i));
            assert_eq!(p.read_file(snap, &format!("/f{i}")).unwrap(), pat(40_000, i));
        }
        assert_eq!(p.read_file(ds, "/grande").unwrap(), big);
        let r = p.scrub().unwrap();
        assert!(r.lost == 0 && r.repaired == 0, "{r:?}");
        clean(&mut p, "rimontato");
    }
}

/// Chi scrive quando non c'è più un posto intero non riceve «spazio finito»: si compatta sul momento.
#[test]
fn a_write_that_needs_room_makes_it() {
    let d = disks(1, 64);
    let (mut p, ds) = pool(&d, 1);
    crumble(&mut p, ds);
    let big = pat(12 << 20, 5);
    p.write_file(ds, "/grande", &big).unwrap();
    p.sync().unwrap();
    assert!(p.compacted() > 0);
    assert_eq!(p.read_file(ds, "/grande").unwrap(), big);
    clean(&mut p, "sul momento");
}

/// Compattare, spostare fra SSD e HDD e verificare a caso, con la coda cortissima, non perde niente.
#[test]
fn anything_goes_while_blocks_move() {
    for round in 0..env("KINTSUGI_COMPACT_ROUNDS", 6) {
        let seed = env("KINTSUGI_SEED", 1) + round;
        let mut r = Rnd(seed + 1);
        let n = 1 + r.n(3);
        let d = disks(n, 40);
        let (mut p, ds) = pool(&d, 1 + r.n(n.min(2)) as u8);
        if n > 1 && r.n(2) == 0 {
            p.set_tier(n - 1, Tier::Slow).unwrap();
        }
        p.set_queue(1 + r.n(20));
        let mut m: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut snaps: Vec<(DsId, BTreeMap<String, Vec<u8>>)> = Vec::new();
        for step in 0..500 {
            let name = format!("/{}", r.n(400));
            match r.n(40) {
                0 => {
                    let _ = p.start_compact().unwrap();
                }
                1 => p.start_pass().unwrap(),
                2 => {
                    p.start_maintain(1 + r.n(3000) as u64).unwrap();
                }
                3 => {
                    let (s, was) = (p.snapshot(ds, &format!("s{step}")).unwrap(), m.clone());
                    snaps.push((s, was));
                }
                4 if !snaps.is_empty() => p.destroy(snaps.remove(r.n(snaps.len())).0).unwrap(),
                5 => p.gc().unwrap(),
                6 => {
                    p.compact().unwrap();
                }
                7 => p.sync().unwrap(),
                8..=16 => {
                    if let Some(rep) = p.pass_step(1 + r.n(30)).unwrap() {
                        assert_eq!((rep.lost, rep.repaired), (0, 0), "seme {seed}, passo {step}");
                    }
                }
                17..=24 => assert_eq!(p.unlink(ds, &name).is_ok(), m.remove(&name).is_some()),
                25..=28 => {
                    if let Some(x) = m.get(&name) {
                        assert_eq!(&p.read_file(ds, &name).unwrap(), x);
                    }
                }
                _ => {
                    let x = pat([900, 9000, 30_000, 45_000, 200_000][r.n(5)], step);
                    match p.write_file(ds, &name, &x) {
                        Ok(_) => drop(m.insert(name, x)),
                        Err(Error::NoSpace) => {
                            // Può restare a metà: si toglie.
                            let _ = p.unlink(ds, &name);
                            m.remove(&name);
                        }
                        Err(e) => panic!("seme {seed}, passo {step}: {e:?}"),
                    }
                }
            }
        }
        while p.progress().is_some() {
            p.pass_step(50).unwrap();
        }
        clean(&mut p, &format!("seme {seed}"));
        drop(p);
        let mut p = mount(&d);
        for (ds, m) in snaps.into_iter().chain([(ds, m)]) {
            for (n, x) in m {
                assert_eq!(p.read_file(ds, &n).unwrap(), x, "seme {seed}: {n}");
            }
        }
        clean(&mut p, &format!("seme {seed}, rimontato"));
    }
}

/// Con tre SSD o più quello già più consumato riceve più scritture; lo spazio utile non cambia.
#[test]
fn ssds_do_not_wear_out_together() {
    let d = disks(4, 48);
    let (mut p, ds) = pool(&d, 2);
    p.set_wear(2, 10);
    for r in 0..60 {
        for i in 0..80 {
            p.write_file(ds, &format!("/f{i}"), &pat(260_000, r * 1000 + i)).unwrap();
            if i % 8 == 0 {
                p.sync().unwrap();
            }
        }
    }
    let w: Vec<u64> = d.iter().map(|d| d.0.borrow().blocks_written).collect();
    let (most, least) = ([w[0], w[1], w[3]].into_iter().max().unwrap(), [w[0], w[1], w[3]].into_iter().min().unwrap());
    assert!(w[2] * 100 > most * 110 && most * 100 < least * 105, "{w:?}");
    // A pool quasi vuoto non finisce tutto lì.
    let e = disks(4, 48);
    let (mut q, qs) = pool(&e, 1);
    for i in 0..40 {
        q.write_file(qs, &format!("/f{i}"), &pat(60_000, i)).unwrap();
    }
    q.sync().unwrap();
    let w: Vec<u64> = e.iter().map(|d| d.0.borrow().blocks_written).collect();
    assert!(w.iter().max().unwrap() < &(w.iter().min().unwrap() * 2), "{w:?}");
    // Fino in fondo: i quattro dischi si riempiono tutti.
    let mut n = 0;
    while p.write_file(ds, &format!("/g{n}"), &pat(260_000, 90_000 + n)).is_ok() {
        n += 1;
        p.sync().unwrap();
    }
    assert!(p.devices().iter().all(|(free, total, _)| free * 100 < total * 6), "{:?}", p.devices());
    clean(&mut p, "consumo");
}
