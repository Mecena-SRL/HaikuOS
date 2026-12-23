//! Snapshot: cancellarne uno libera proprio ciò che teneva solo lui, senza guardare tutto il pool; quelli
//! bloccati non si toccano; il programma automatico li dirada.
//!
//! `KINTSUGI_SNAP_ROUNDS=200 KINTSUGI_SEED=5 cargo test --release -p kintsugi --test snapshot`

use kintsugi::plan::{Plan, Planned};
use kintsugi::*;
use std::collections::BTreeMap;

struct Rnd(u64);
impl Rnd {
    fn n(&mut self, m: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % m.max(1) as u64) as usize
    }
}
fn env(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}
fn clean(p: &mut Pool, what: &str) {
    let v = p.verify().unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert!(v.errors.is_empty() && v.free_but_used == 0 && v.leaked == 0, "{what}: {v:?}");
}

type Model = BTreeMap<String, Vec<u8>>;
fn same(p: &mut Pool, ds: DsId, m: &Model, what: &str) {
    let names: Vec<String> = p.readdir(ds, "/").unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, m.keys().cloned().collect::<Vec<_>>(), "{what}");
    for (k, v) in m {
        assert!(&p.read_file(ds, &format!("/{k}")).unwrap() == v, "{what}: {k}");
    }
}

/// Snapshot, ritorni indietro, copie condivise e cloni a caso: dopo ogni cancellazione gli altri si leggono
/// tutti e nessun blocco resta occupato per niente.
#[test]
fn dropping_one_frees_just_its_own() {
    for round in 0..env("KINTSUGI_SNAP_ROUNDS", 24) {
        let mut r = Rnd(env("KINTSUGI_SEED", 11) * 1_000_003 + round);
        let disk = Shared::new(96 * 256);
        let mut p = Pool::format(vec![Box::new(disk.clone())], b"s").unwrap();
        let props = Props { dedup: round % 2 == 1, ..Props::default() };
        let mut heads: Vec<(DsId, Model)> = vec![(p.create_fs("v", FsOpts { props, ..Default::default() }).unwrap(), Model::new())];
        let mut snaps: Vec<(DsId, DsId, Model)> = Vec::new();
        // Un volume su tre torna anche indietro: lì serve il giro completo.
        let back = round % 3 == 2;
        for step in 0..140 {
            let i = r.n(heads.len());
            let (ds, m) = &mut heads[i];
            for _ in 0..1 + r.n(6) {
                let name = format!("f{}", r.n(25));
                match r.n(5) {
                    0 | 1 => {
                        let (n, k) = (r.n(3) * r.n(50_000), r.n(4));
                        let b: Vec<u8> = (0..n).map(|j| (j * (k + 3) / 7) as u8).collect();
                        p.write_file(*ds, &format!("/{name}"), &b).unwrap();
                        m.insert(name, b);
                    }
                    2 if m.contains_key(&name) => {
                        p.unlink(*ds, &format!("/{name}")).unwrap();
                        m.remove(&name);
                    }
                    3 if m.contains_key(&name) && !m.contains_key("copia") => {
                        p.clone_file(*ds, &format!("/{name}"), "/copia").unwrap();
                        m.insert("copia".into(), m[&name].clone());
                    }
                    4 if m.remove("copia").is_some() => p.unlink(*ds, "/copia").unwrap(),
                    _ => {}
                }
            }
            let what = format!("giro {round}, passo {step}");
            match r.n(8) {
                0..=2 if snaps.len() < 9 => {
                    let s = p.snapshot(*ds, &format!("s{step}")).unwrap();
                    snaps.push((s, *ds, m.clone()));
                }
                3 | 4 if !snaps.is_empty() => {
                    let k = r.n(snaps.len());
                    match p.destroy(snaps[k].0) {
                        Ok(()) => drop(snaps.remove(k)),
                        Err(e) => assert_eq!(e, Error::Busy),
                    }
                    if p.may_leak() {
                        p.gc().unwrap();
                    }
                    clean(&mut p, &what);
                    for (s, _, m) in &snaps {
                        same(&mut p, *s, m, &what);
                    }
                    for (d, m) in &heads {
                        same(&mut p, *d, m, &what);
                    }
                }
                5 if back => {
                    if let Some((s, _, old)) = snaps.iter().filter(|s| s.1 == *ds).nth(r.n(3)) {
                        p.rollback(*ds, *s).unwrap();
                        *m = old.clone();
                    }
                }
                6 if heads.len() < 3 && !snaps.is_empty() => {
                    let (s, _, m) = &snaps[r.n(snaps.len())];
                    let c = p.clone_snapshot(*s, &format!("c{step}")).unwrap();
                    heads.push((c, m.clone()));
                }
                7 => {
                    p.sync().unwrap();
                    drop(p);
                    p = Pool::mount(vec![Some(Box::new(disk.clone()))], b"s").unwrap();
                }
                _ => {}
            }
        }
    }
}

/// Il costo dipende da ciò che è cambiato, non dalla taglia del pool.
#[test]
fn dropping_one_reads_only_what_changed() {
    let disk = Shared::new(256 * 256);
    let mut p = Pool::format(vec![Box::new(disk.clone())], b"s").unwrap();
    let fs = p.find("root").unwrap();
    for i in 0..30_000 {
        p.write_file(fs, &format!("/f{i}"), format!("{i}").repeat(60).as_bytes()).unwrap();
    }
    let a = p.snapshot(fs, "a").unwrap();
    p.write_file(fs, "/f7", b"nuovo").unwrap();
    p.sync().unwrap();
    drop(p);
    let mut p = Pool::mount(vec![Some(Box::new(disk.clone()))], b"s").unwrap();
    let before = disk.0.borrow().blocks_read;
    p.snapshot(fs, "b").unwrap();
    p.write_file(fs, "/f8", b"nuovo").unwrap();
    p.destroy(p.find("root@b").unwrap()).unwrap();
    let one = disk.0.borrow().blocks_read - before;
    let before = disk.0.borrow().blocks_read;
    p.gc().unwrap();
    let all = disk.0.borrow().blocks_read - before;
    println!("blocchi letti: {one} per cancellarne uno, {all} col giro completo");
    assert!(one * 10 < all);
    p.destroy(a).unwrap();
    clean(&mut p, "fine");
}

#[test]
fn a_held_snapshot_cannot_go() {
    let disk = Shared::new(16 * 256);
    let mut p = Pool::format(vec![Box::new(disk.clone())], b"s").unwrap();
    let fs = p.create_fs("v", FsOpts::default()).unwrap();
    p.write_file(fs, "/f", b"prima").unwrap();
    p.set_time(1000);
    let s = p.snapshot(fs, "s").unwrap();
    p.hold(s, 5000).unwrap();
    assert_eq!(p.hold(s, 4000), Err(Error::Held));
    p.write_file(fs, "/f", b"cifrato da un ricatto").unwrap();
    assert_eq!(p.destroy(s), Err(Error::Held));
    assert_eq!(p.destroy(fs), Err(Error::Busy));
    drop(p);
    let mut p = Pool::mount(vec![Some(Box::new(disk.clone()))], b"s").unwrap();
    p.set_time(4999);
    assert_eq!(p.destroy(s), Err(Error::Held));
    p.rollback(fs, s).unwrap();
    assert_eq!(p.read_file(fs, "/f").unwrap(), b"prima");
    assert_eq!(p.info(s).unwrap().hold, 5000);
    p.set_time(5000);
    p.destroy(s).unwrap();
    clean(&mut p, "sciolto");
}

/// Tre mesi, un'ora alla volta.
#[test]
fn the_plan_thins_them_out() {
    let mut p = Pool::format(vec![Box::new(Shared::new(32 * 256))], b"s").unwrap();
    let fs = p.create_fs("v", FsOpts::default()).unwrap();
    p.set_plan(fs, Some(Plan { hourly: 24, daily: 7, weekly: 4, monthly: 2, hold_days: 2 })).unwrap();
    let t0 = 1_700_000_000i64;
    let mut made = 0;
    for h in 0..24 * 90 {
        p.set_time(t0 + h * 3600);
        // La notte nessuno scrive: niente snapshot uguali.
        if h % 24 < 16 {
            p.write_file(fs, "/f", format!("ora {h}").as_bytes()).unwrap();
        }
        while let Some(x) = p.plan_step().unwrap() {
            made += matches!(x, Planned::Made(_)) as u32;
        }
    }
    assert_eq!(made, 16 * 90);
    let mut age: Vec<i64> = p.datasets().iter().filter(|i| i.kind == DsKind::Snapshot).map(|i| (t0 + 24 * 90 * 3600 - i.made) / 86_400).collect();
    age.sort();
    println!("età in giorni: {age:?}");
    // Due giorni bloccati (32), poi uno al giorno, alla settimana e al mese.
    assert!((34..=46).contains(&age.len()) && age.iter().any(|a| *a > 20));
    clean(&mut p, "dopo tre mesi");
}

/// Un pool quasi pieno sacrifica gli automatici più vecchi, mai quelli fatti a mano o bloccati.
#[test]
fn a_full_pool_drops_the_oldest() {
    let mut p = Pool::format(vec![Box::new(Shared::new(16 * 256))], b"s").unwrap();
    let fs = p.create_fs("v", FsOpts { props: Props { compress: false, ..Props::default() }, ..Default::default() }).unwrap();
    p.set_plan(fs, Some(Plan { hourly: 200, ..Plan::default() })).unwrap();
    let mine = p.snapshot(fs, "mio").unwrap();
    let mut r = Rnd(5);
    let mut dropped = 0;
    for h in 0..80 {
        p.set_time(1_700_000_000 + h * 3600);
        let b: Vec<u8> = (0..900_000).map(|_| r.n(256) as u8).collect();
        p.write_file(fs, "/f", &b).unwrap();
        while let Some(x) = p.plan_step().unwrap() {
            dropped += matches!(x, Planned::Dropped(_)) as u32;
        }
    }
    assert!(dropped > 20 && p.info(mine).is_ok(), "{dropped}");
    clean(&mut p, "pieno");
}
