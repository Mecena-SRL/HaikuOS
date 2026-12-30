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
        // Uno su due riprende file dagli snapshot, coi loro blocchi.
        let again = round / 3 % 2 == 1;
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
                5 if again && step % 2 == 0 => {
                    let Some((s, _, old)) = snaps.iter().filter(|s| s.1 == *ds).nth(r.n(4)) else { continue };
                    for (name, b) in old {
                        if !m.contains_key(name) && r.n(3) > 0 {
                            assert_eq!(p.bring_back(*ds, *s, &format!("/{name}")), Ok(1), "{what}");
                            m.insert(name.clone(), b.clone());
                        }
                    }
                    same(&mut p, *ds, m, &what);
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

/// Le versioni di un file si ritrovano nelle copie, anche in una cartella cifrata: solo se è aperta.
#[test]
fn old_versions_of_a_file_are_found() {
    let disk = Shared::new(32 * 256);
    let mut p = Pool::format(vec![Box::new(disk.clone())], b"s").unwrap();
    let fs = p.find("root").unwrap();
    p.mkdir(fs, "/casa").unwrap();
    p.seal(fs, "/casa", b"x", Some(argon2::Params { t: 1, m: 8, p: 1 })).unwrap();
    let f = "/casa/lettera";
    assert!(p.versions(fs, f, 9).unwrap().is_empty());
    for i in 0..6i64 {
        p.set_time(1000 + i);
        // Alla 3 è uguale alla 2; alla 4 non c'è.
        match i {
            3 => {}
            4 => p.unlink(fs, f).unwrap(),
            _ => drop(p.write_file(fs, f, format!("versione {i}").as_bytes()).unwrap()),
        }
        p.snapshot(fs, &format!("s{i}")).unwrap();
    }
    let v = p.versions(fs, f, 9).unwrap();
    assert_eq!(v.iter().map(|v| v.mtime).collect::<Vec<_>>(), [1002, 1001, 1000]);
    assert_eq!(p.versions(fs, f, 2).unwrap().len(), 2);
    assert_eq!(p.read_version(fs, v[2].snap, f).unwrap(), b"versione 0");
    // Finita la lettura, nella copia la cartella torna chiusa.
    assert_eq!(p.read_file(v[2].snap, f), Err(Error::Locked));
    // Il file cancellato si ritrova lo stesso; a cartella chiusa niente.
    p.unlink(fs, f).unwrap();
    assert_eq!(p.versions(fs, f, 9).unwrap()[0].mtime, 1005);
    p.lock(fs, "/casa").unwrap();
    assert!(p.versions(fs, f, 9).is_err() && p.read_version(fs, v[0].snap, f).is_err());
}

/// Un file cancellato si cerca nelle copie per nome, e torna dov'era.
#[test]
fn a_deleted_file_is_found_and_comes_back() {
    let disk = Shared::new(64 * 256);
    let mut p = Pool::format(vec![Box::new(disk.clone())], b"s").unwrap();
    let fs = p.find("root").unwrap();
    p.set_time(1000);
    p.mkdir_all(fs, "/casa/viaggio/foto").unwrap();
    p.write_file(fs, "/casa/viaggio/foto/Mare.jpg", &vec![7; 3_000_000]).unwrap();
    p.write_file(fs, "/casa/viaggio/piano.txt", b"treno").unwrap();
    p.symlink(fs, "/casa/viaggio/link", "/casa").unwrap();
    p.write_file(fs, "/casa/lettera.txt", b"uno").unwrap();
    p.write_file(fs, "/casa/resta.txt", b"resta").unwrap();
    p.chmod(fs, "/casa/lettera.txt", 0o600, 5, 6).unwrap();
    p.snapshot(fs, "a").unwrap();
    let paths = |p: &mut Pool, dir: &str, t: &str| -> Vec<String> { p.deleted(fs, dir, t, 99).unwrap().into_iter().map(|d| d.path).collect() };
    assert!(paths(&mut p, "/", "").is_empty());
    p.set_time(2000);
    p.write_file(fs, "/casa/lettera.txt", b"due").unwrap();
    let b = p.snapshot(fs, "b").unwrap();
    p.unlink(fs, "/casa/lettera.txt").unwrap();
    for f in ["foto/Mare.jpg", "piano.txt", "link"] {
        p.unlink(fs, &format!("/casa/viaggio/{f}")).unwrap();
    }
    p.rmdir(fs, "/casa/viaggio/foto").unwrap();
    p.rmdir(fs, "/casa/viaggio").unwrap();
    p.snapshot(fs, "c").unwrap();
    // Spostato, o salvato con un file nuovo: non è cancellato.
    p.rename(fs, "/casa/resta.txt", "/resta.txt").unwrap();
    p.write_file(fs, "/casa/x", b"nuovo").unwrap();
    p.rename(fs, "/casa/x", "/casa/resta.txt").unwrap();
    // Di una cartella cancellata, senza cercare niente, si vede solo lei; il file ha la versione più recente.
    assert_eq!(paths(&mut p, "/", ""), ["/casa/lettera.txt", "/casa/viaggio"]);
    assert_eq!(paths(&mut p, "/", "MARE"), ["/casa/viaggio/foto/Mare.jpg"]);
    assert_eq!(paths(&mut p, "/casa/viaggio", "i"), ["/casa/viaggio/link", "/casa/viaggio/piano.txt"]);
    assert_eq!(paths(&mut p, "/cas", "mare"), [""; 0]);
    let l = p.deleted(fs, "/casa", "lettera", 9).unwrap();
    assert_eq!((l[0].snap, l[0].mtime, l[0].size), (b, 2000, 3));
    assert_eq!(p.bring_back(fs, b, "/casa/lettera.txt"), Ok(1));
    assert_eq!(p.read_file(fs, "/casa/lettera.txt").unwrap(), b"due");
    let i = p.lookup(fs, "/casa/lettera.txt").unwrap();
    let s = p.stat(fs, i).unwrap();
    assert_eq!((s.mode, s.uid, s.gid, s.mtime), (0o600, 5, 6, 2000));
    assert_eq!(p.bring_back(fs, b, "/casa/lettera.txt"), Err(Error::Exists));
    assert_eq!(p.bring_back(fs, b, "/casa/viaggio"), Ok(2));
    assert_eq!(p.read_file(fs, "/casa/viaggio/foto/Mare.jpg").unwrap(), vec![7; 3_000_000]);
    assert_eq!(p.readlink(fs, "/casa/viaggio/link").unwrap(), "/casa");
    assert!(paths(&mut p, "/", "").is_empty());
    // Se non ci sta, non resta a metà.
    p.unlink(fs, "/casa/viaggio/foto/Mare.jpg").unwrap();
    p.set_dir_limit(fs, "/casa", 1_000_000).unwrap();
    assert_eq!(p.bring_back(fs, b, "/casa/viaggio/foto/Mare.jpg"), Err(Error::Quota));
    assert_eq!(paths(&mut p, "/", ""), ["/casa/viaggio/foto/Mare.jpg"]);
    clean(&mut p, "ritrovati");
}

/// In una cassaforte chiusa i nomi non si vedono; aperta sì. Tanti file: si legge solo ciò che è cambiato.
#[test]
fn searching_deleted_files_reads_little_and_tells_nothing() {
    let disk = Shared::new(128 * 256);
    let mut p = Pool::format(vec![Box::new(disk.clone())], b"s").unwrap();
    let fs = p.find("root").unwrap();
    p.mkdir(fs, "/segreta").unwrap();
    p.seal(fs, "/segreta", b"x", Some(argon2::Params { t: 1, m: 8, p: 1 })).unwrap();
    p.write_file(fs, "/segreta/diario", b"caro").unwrap();
    for i in 0..20_000 {
        p.create(fs, &format!("/f{i}")).unwrap();
    }
    let s = p.snapshot(fs, "a").unwrap();
    p.unlink(fs, "/segreta/diario").unwrap();
    p.unlink(fs, "/f77").unwrap();
    p.sync().unwrap();
    drop(p);
    let mut p = Pool::mount(vec![Some(Box::new(disk.clone()))], b"s").unwrap();
    let before = disk.0.borrow().blocks_read;
    let l = p.deleted(fs, "/", "", 99).unwrap();
    assert_eq!(l.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(), ["/f77"]);
    let read = disk.0.borrow().blocks_read - before;
    assert!(read < 600, "{read} blocchi letti");
    p.unlock(fs, "/segreta", b"x").unwrap();
    assert_eq!(p.deleted(fs, "/segreta", "", 99).unwrap()[0].path, "/segreta/diario");
    assert_eq!(p.bring_back(fs, s, "/segreta/diario"), Ok(1));
    assert_eq!(p.read_file(fs, "/segreta/diario").unwrap(), b"caro");
    // Cancellata la cassaforte, il suo contenuto non torna in chiaro.
    p.unlink(fs, "/segreta/diario").unwrap();
    p.rmdir(fs, "/segreta").unwrap();
    assert_eq!((p.bring_back(fs, s, "/segreta"), p.bring_back(fs, s, "/segreta/diario")), (Err(Error::Invalid), Err(Error::Invalid)));
    clean(&mut p, "cassaforte");
}

/// Un file rimesso torna coi blocchi che la copia ha già: subito, senza riscriverlo e senza occupare altro spazio.
/// Resta anche quando la copia se ne va, e cancellato di nuovo rende tutto.
#[test]
fn bringing_back_a_big_file_copies_nothing() {
    for (crypt, gone_first) in [(false, true), (false, false), (true, true)] {
        let what = format!("cifrato {crypt}, copia tolta prima {gone_first}");
        let disk = Shared::new(64 * 256);
        let mut p = Pool::format(vec![Box::new(disk.clone())], b"s").unwrap();
        let fs = p.create_fs("v", FsOpts { passphrase: crypt.then_some(&b"x"[..]), kdf: Some(argon2::Params { t: 1, m: 8, p: 1 }), ..Default::default() }).unwrap();
        let mut r = Rnd(5);
        // Oltre metà del disco: due volte non ci sta.
        let b: Vec<u8> = (0..36 << 20).map(|_| r.n(256) as u8).collect();
        p.sync().unwrap();
        let empty = p.space().0;
        p.write_file(fs, "/film", &b).unwrap();
        let a = p.snapshot(fs, "a").unwrap();
        p.unlink(fs, "/film").unwrap();
        p.write_file(fs, "/altro", b"x").unwrap();
        let c = p.snapshot(fs, "c").unwrap();
        let (w, free) = (disk.0.borrow().writes, p.space().0);
        assert_eq!(p.bring_back(fs, a, "/film"), Ok(1), "{what}");
        p.sync().unwrap();
        assert_eq!((p.is_locked(a), p.is_locked(fs)), (crypt, false));
        let w = disk.0.borrow().writes - w;
        assert!(w < 60 && p.space().0 + (1 << 20) > free, "{what}: {w} scritture, da {free} a {} liberi", p.space().0);
        // Un'altra volta, con un altro nome in giro: quei blocchi sono già di un file.
        p.rename(fs, "/film", "/mio").unwrap();
        assert_eq!(p.bring_back(fs, a, "/film"), Err(Error::NoSpace), "{what}");
        if gone_first {
            p.destroy(a).unwrap();
            assert!(p.read_file(fs, "/mio").unwrap() == b, "{what}");
        }
        clean(&mut p, &what);
        p.unlink(fs, "/mio").unwrap();
        if !gone_first {
            p.destroy(a).unwrap();
        }
        p.destroy(c).unwrap();
        if p.may_leak() {
            p.gc().unwrap();
        }
        assert!(!p.may_leak(), "{what}");
        clean(&mut p, &what);
        for _ in 0..4 {
            p.set_time(1);
            p.write_file(fs, "/t", b"t").unwrap();
            p.sync().unwrap();
        }
        assert!(p.space().0 + (1 << 20) > empty, "{what}: {} liberi, erano {empty}", p.space().0);
    }
}

/// Lo spazio che nessuno tiene più si ritrova prima di dire che il disco è pieno.
#[test]
fn a_full_disk_looks_for_forgotten_space() {
    let disk = Shared::new(64 * 256);
    let mut p = Pool::format(vec![Box::new(disk.clone())], b"s").unwrap();
    let fs = p.find("root").unwrap();
    let mut r = Rnd(6);
    let b: Vec<u8> = (0..36 << 20).map(|_| r.n(256) as u8).collect();
    p.write_file(fs, "/film", &b).unwrap();
    let a = p.snapshot(fs, "a").unwrap();
    p.unlink(fs, "/film").unwrap();
    p.snapshot(fs, "c").unwrap();
    p.bring_back(fs, a, "/film").unwrap();
    p.destroy(a).unwrap();
    // Lo snapshot «c» è più nuovo di questi blocchi: il volume non sa che non li ha.
    p.unlink(fs, "/film").unwrap();
    p.write_file(fs, "/nuovo", &b).unwrap();
    assert!(p.read_file(fs, "/nuovo").unwrap() == b);
    clean(&mut p, "ritrovato");
}
