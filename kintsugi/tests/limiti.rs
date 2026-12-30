//! Limiti di cartelle e utenti: i conti restano giusti qualunque cosa succeda ai file (`verify` li rifà da
//! zero e li confronta), e chi li supera si ferma senza perdere niente.
//!
//! `KINTSUGI_LIMIT_ROUNDS=300 KINTSUGI_SEED=5 cargo test --release -p kintsugi --test limiti`

use kintsugi::*;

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
fn pool() -> (Shared, Pool, DsId) {
    let d = Shared::new(64 * 256);
    let p = Pool::format(vec![Box::new(d.clone())], b"s").unwrap();
    let fs = p.find("root").unwrap();
    (d, p, fs)
}
fn used(p: &mut Pool, fs: DsId, path: &str) -> (u64, u64) {
    let i = p.lookup(fs, path).unwrap();
    p.limits(fs).unwrap().iter().find(|l| l.of == LimitOf::Dir(i)).map(|l| (l.used, l.max)).unwrap()
}

#[test]
fn a_folder_stops_at_its_limit() {
    let (d, mut p, fs) = pool();
    p.mkdir_all(fs, "/casa/foto/estate").unwrap();
    p.write_file(fs, "/casa/a", &[1; 5000]).unwrap();
    p.write_file(fs, "/casa/foto/estate/b", &[2; 7000]).unwrap();
    p.write_file(fs, "/fuori", &[3; 9000]).unwrap();
    p.set_dir_limit(fs, "/casa", 20_000).unwrap();
    p.set_dir_limit(fs, "/casa/foto", 10_000).unwrap();
    assert_eq!((used(&mut p, fs, "/casa"), used(&mut p, fs, "/casa/foto")), ((12_000, 20_000), (7000, 10_000)));
    // Quella dentro si ferma prima, e il file di prima resta.
    assert_eq!(p.write_file(fs, "/casa/foto/estate/b", &[4; 10_001]), Err(Error::Quota));
    assert_eq!(p.read_file(fs, "/casa/foto/estate/b").unwrap(), [2; 7000]);
    assert_eq!(p.write_file(fs, "/casa/foto/c", &[4; 3001]), Err(Error::Quota));
    assert_eq!(p.lookup(fs, "/casa/foto/c"), Err(Error::NotFound));
    p.write_file(fs, "/casa/foto/c", &[4; 3000]).unwrap();
    assert_eq!(p.write_file(fs, "/casa/d", &[4; 5001]), Err(Error::Quota));
    p.write_file(fs, "/casa/d", &[4; 5000]).unwrap();
    let i = p.lookup(fs, "/casa/d").unwrap();
    assert_eq!((p.write(fs, i, 4999, &[1, 2]), p.truncate(fs, i, 5001)), (Err(Error::Quota), Err(Error::Quota)));
    assert_eq!(p.symlink(fs, "/casa/l", "/fuori"), Err(Error::Quota));
    assert_eq!(p.lookup(fs, "/casa/l"), Err(Error::NotFound));
    p.write(fs, i, 100, &[9; 50]).unwrap(); // non cresce
    assert_eq!(p.clone_file(fs, "/fuori", "/casa/copia"), Err(Error::Quota));
    // Spostare qualcosa dentro è come scriverlo; un nome in più a cavallo di due conti non si può.
    assert_eq!(p.rename(fs, "/fuori", "/casa/fuori"), Err(Error::Quota));
    assert_eq!(p.link(fs, "/fuori", "/casa/fuori"), Err(Error::Invalid));
    assert_eq!(p.read_file(fs, "/fuori").unwrap(), [3; 9000]);
    clean(&mut p, "pieno");
    // Il resto del volume scrive quanto vuole; ciò che si toglie libera posto a tutti e due.
    p.write_file(fs, "/altro", &[5; 100_000]).unwrap();
    p.rename(fs, "/casa/foto/estate", "/estate").unwrap();
    assert_eq!((used(&mut p, fs, "/casa").0, used(&mut p, fs, "/casa/foto").0), (13_000, 3000));
    p.rename(fs, "/casa/foto", "/foto").unwrap();
    assert_eq!((used(&mut p, fs, "/casa").0, used(&mut p, fs, "/foto").0), (10_000, 3000));
    // Un limite più basso di ciò che c'è: si può solo calare.
    p.set_dir_limit(fs, "/casa", 100).unwrap();
    p.truncate(fs, i, 4000).unwrap();
    assert_eq!(p.truncate(fs, i, 4001), Err(Error::Quota));
    p.save().unwrap();
    drop(p);
    // Tolta la corrente, il registro riporta anche i conti.
    let mut p = Pool::mount(vec![Some(Box::new(d))], b"s").unwrap();
    let fs = p.find("root").unwrap();
    assert_eq!(used(&mut p, fs, "/casa"), (9000, 100));
    clean(&mut p, "riavviato");
    p.set_dir_limit(fs, "/casa", 0).unwrap();
    p.unlink(fs, "/foto/c").unwrap();
    p.rmdir(fs, "/foto").unwrap(); // con lei va via il suo limite
    assert_eq!(p.limits(fs).unwrap(), []);
    assert_eq!(p.stat(fs, i).unwrap().zone, 0);
    clean(&mut p, "senza limiti");
}

#[test]
fn a_user_stops_at_their_limit() {
    let (_, mut p, fs) = pool();
    p.set_owner(7);
    p.write_file(fs, "/a", &[1; 6000]).unwrap();
    p.set_owner(8);
    p.write_file(fs, "/b", &[1; 6000]).unwrap();
    p.set_user_limit(fs, 7, 8000).unwrap();
    // Conta di chi è il file, non chi ci scrive.
    p.write_file(fs, "/b", &[1; 60_000]).unwrap();
    assert_eq!(p.write_file(fs, "/a", &[1; 8001]), Err(Error::Quota));
    p.set_owner(7);
    assert_eq!(p.write_file(fs, "/c", &[1; 2001]), Err(Error::Quota));
    p.write_file(fs, "/c", &[1; 2000]).unwrap();
    // Un file passa a un altro.
    p.chmod(fs, "/a", 0o644, 8, 0).unwrap();
    assert_eq!(p.limits(fs).unwrap(), [Limit { of: LimitOf::User(7), max: 8000, used: 2000, up: 0 }]);
    clean(&mut p, "utenti");
    p.set_user_limit(fs, 7, 0).unwrap();
    p.write_file(fs, "/c", &[1; 20_000]).unwrap();
    assert!(p.limits(fs).unwrap().is_empty());
}

/// Un file con un nome dentro e uno fuori: il limite non saprebbe se contarlo.
#[test]
fn names_across_a_limit_are_refused() {
    let (_, mut p, fs) = pool();
    p.mkdir(fs, "/d").unwrap();
    p.write_file(fs, "/d/a", &[1; 100]).unwrap();
    p.link(fs, "/d/a", "/fuori").unwrap();
    assert_eq!(p.set_dir_limit(fs, "/d", 1000), Err(Error::Invalid));
    p.unlink(fs, "/fuori").unwrap();
    p.link(fs, "/d/a", "/d/b").unwrap();
    p.set_dir_limit(fs, "/d", 1000).unwrap();
    assert_eq!(used(&mut p, fs, "/d").0, 100);
    assert_eq!(p.rename(fs, "/d/b", "/b"), Err(Error::Invalid));
    p.rename(fs, "/d", "/e").unwrap();
    p.unlink(fs, "/e/b").unwrap();
    assert_eq!(used(&mut p, fs, "/e").0, 100);
    clean(&mut p, "nomi");
}

/// I limiti viaggiano con la replica e tornano com'erano con uno snapshot.
#[test]
fn limits_follow_the_volume() {
    let (_, mut p, fs) = pool();
    p.mkdir(fs, "/d").unwrap();
    p.set_dir_limit(fs, "/d", 10_000).unwrap();
    p.write_file(fs, "/d/a", &[1; 3000]).unwrap();
    let s1 = p.snapshot(fs, "uno").unwrap();
    p.write_file(fs, "/d/b", &[1; 4000]).unwrap();
    let s2 = p.snapshot(fs, "due").unwrap();
    let (_, mut q, _) = pool();
    for (from, to, n) in [(None, s1, 3000), (Some(s1), s2, 7000)] {
        let b = send::send(&mut p, from, to).unwrap();
        send::receive(&mut q, "copia", &b).unwrap();
        let c = q.find("copia").unwrap();
        assert_eq!(used(&mut q, c, "/d"), (n, 10_000));
        clean(&mut q, "copia");
    }
    p.rollback(fs, s1).unwrap();
    assert_eq!(used(&mut p, fs, "/d"), (3000, 10_000));
    assert_eq!(p.write_file(fs, "/d/b", &[1; 7001]), Err(Error::Quota));
    clean(&mut p, "indietro");
}

/// Tante operazioni a caso: a ogni giro `verify` rifà i conti; ogni tanto si toglie la corrente.
#[test]
fn counts_survive_anything() {
    let mut r = Rnd(env("KINTSUGI_SEED", 1));
    for round in 0..env("KINTSUGI_LIMIT_ROUNDS", 6) {
        let (d, mut p, fs) = pool();
        let dirs = ["", "/a", "/a/b", "/a/b/c", "/d", "/d/e"];
        for x in &dirs[1..] {
            p.mkdir(fs, x).unwrap();
        }
        let (mut done, mut full) = (0, 0);
        for step in 0..500 {
            // Le cartelle si spostano: si sceglie fra quelle che ci sono.
            let mut all = vec![String::new()];
            let mut i = 0;
            while i < all.len() {
                let here = all[i].clone();
                all.extend(p.readdir(fs, if here.is_empty() { "/" } else { &here }).unwrap().iter().filter(|e| e.ftype == FileType::Dir).map(|e| format!("{here}/{}", e.name)));
                i += 1;
            }
            let dir = |r: &mut Rnd| all[r.n(all.len())].clone();
            let file = |r: &mut Rnd| format!("{}/f{}", dir(r), r.n(4));
            p.set_owner(r.n(3) as u32);
            let len = r.n(30_000);
            let res = match r.n(14) {
                0..=3 => p.write_file(fs, &file(&mut r), &vec![step as u8; len]).map(|_| ()),
                4 => p.lookup(fs, &file(&mut r)).and_then(|i| p.write(fs, i, r.n(40_000) as u64, &vec![1; len])).map(|_| ()),
                5 => p.lookup(fs, &file(&mut r)).and_then(|i| p.truncate(fs, i, r.n(200_000) as u64)),
                6 => p.unlink(fs, &file(&mut r)),
                7 => p.rename(fs, &file(&mut r), &file(&mut r)),
                8 => p.rename(fs, &dir(&mut r), &format!("{}/{}", dir(&mut r), ["a", "b", "c", "d", "e"][r.n(5)])),
                9 => p.link(fs, &file(&mut r), &file(&mut r)),
                10 => p.clone_file(fs, &file(&mut r), &file(&mut r)).map(|_| ()),
                11 => p.set_dir_limit(fs, &dir(&mut r), [0, 30_000, 100_000, 400_000][r.n(4)]),
                12 => p.set_user_limit(fs, r.n(3) as u32, [0, 60_000, 200_000][r.n(3)]),
                _ => p.chmod(fs, &file(&mut r), 0o600, r.n(3) as u32, 0),
            };
            done += res.is_ok() as u32;
            full += (res == Err(Error::Quota)) as u32;
            assert!(!matches!(res, Err(Error::Corrupt | Error::Io | Error::NoSpace)), "giro {round} passo {step}: {res:?}");
            if r.n(60) == 0 {
                clean(&mut p, &format!("giro {round} passo {step}"));
            }
            if r.n(100) == 0 {
                p.save().unwrap();
                p = Pool::mount(vec![Some(Box::new(d.clone()))], b"s").unwrap();
            }
        }
        assert!(done > 100 && full > 5, "{done} {full}");
        assert_eq!(p.recount_limits(fs), Ok(false));
        clean(&mut p, "fine");
    }
}

/// Chi scrive dal computer non dice chi è: i file sono di chi è la cartella. Una casa di prima si dà al suo
/// utente in una volta, e da lì il limite vale anche per lui.
#[test]
fn a_home_belongs_to_its_user() {
    let (d, mut p, fs) = pool();
    p.mkdir_all(fs, "/Users/anna/Documents").unwrap();
    p.write_file(fs, "/Users/anna/Documents/a", &[1; 5000]).unwrap();
    p.set_owner(8);
    p.write_file(fs, "/Users/anna/di-bruno", &[1; 100]).unwrap();
    p.set_owner(0);
    p.write_file(fs, "/fuori", &[1; 100]).unwrap();
    p.set_user_limit(fs, 7, 10_000).unwrap();
    p.give(fs, "/Users/anna", 7).unwrap();
    let of = |p: &mut Pool, path: &str| {
        let i = p.lookup(fs, path).unwrap();
        p.stat(fs, i).unwrap().uid
    };
    assert_eq!(["/Users", "/Users/anna", "/Users/anna/Documents/a", "/Users/anna/di-bruno", "/fuori"].map(|f| of(&mut p, f)), [0, 7, 7, 8, 0]);
    p.mkdir(fs, "/Users/anna/Musica").unwrap();
    assert_eq!(p.write_file(fs, "/Users/anna/Musica/b", &[2; 5001]), Err(Error::Quota));
    p.write_file(fs, "/Users/anna/Musica/b", &[2; 5000]).unwrap();
    assert_eq!(p.clone_file(fs, "/fuori", "/Users/anna/c"), Err(Error::Quota));
    p.write_file(fs, "/fuori", &[1; 50_000]).unwrap();
    p.give(fs, "/Users/anna", 7).unwrap();
    clean(&mut p, "casa");
    drop(p);
    let mut p = Pool::mount(vec![Some(Box::new(d))], b"s").unwrap();
    assert_eq!(p.write_file(fs, "/Users/anna/Musica/b", &[2; 5001]), Err(Error::Quota));
}
