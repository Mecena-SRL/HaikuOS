//! Registro dei salvataggi (`Pool::save`): dopo una caduta di corrente c'è tutto ciò che era salvato, e i
//! conti dei blocchi tornano come se la transazione si fosse chiusa.
//!
//! `KINTSUGI_LOG_ROUNDS=400 KINTSUGI_SEED=5 cargo test --release -p kintsugi --test registro`

use kintsugi::argon2::Params;
use kintsugi::*;
use std::collections::{BTreeMap, BTreeSet};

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

fn boxed(d: &[Shared]) -> Vec<Box<dyn BlockDevice>> {
    d.iter().map(|d| Box::new(d.clone()) as Box<dyn BlockDevice>).collect()
}
fn mount(d: &[Shared]) -> Pool {
    let mut p = Pool::mount(boxed(d).into_iter().map(Some).collect(), b"m").expect("il pool si monta sempre");
    p.set_cache(300 << 10, 8 << 15);
    p
}
/// Il disco com'è dopo la caduta: delle scritture senza barriera ne resta un sottoinsieme a caso.
fn crash(d: &[Shared], seed: u64) -> Vec<Shared> {
    d.iter().enumerate().map(|(i, d)| Shared::from(d.0.borrow().crash_image(seed * 8 + i as u64 + 1))).collect()
}
fn clean(p: &mut Pool, what: &str) {
    let v = p.verify().unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert!(v.errors.is_empty() && v.free_but_used == 0 && v.leaked == 0, "{what}: {v:?}");
}

/// File → contenuto; le cartelle finiscono per «/».
type Model = BTreeMap<String, Vec<u8>>;

fn read_all(p: &mut Pool, fs: DsId) -> Model {
    fn go(p: &mut Pool, fs: DsId, dir: &str, m: &mut Model) {
        for e in p.readdir(fs, if dir.is_empty() { "/" } else { dir }).unwrap() {
            let k = format!("{dir}/{}", e.name);
            if e.ftype == FileType::Dir {
                m.insert(format!("{k}/"), vec![]);
                go(p, fs, &k, m);
            } else {
                m.insert(k.clone(), p.read_file(fs, &k).unwrap());
            }
        }
    }
    let mut m = Model::new();
    go(p, fs, "", &mut m);
    m
}

fn data(r: &mut Rnd) -> Vec<u8> {
    let n = [r.n(200), r.n(3000), r.n(9000), 60_000 + r.n(20_000)][[0, 0, 1, 1, 2, 2, 2, 3][r.n(8)]];
    let k = r.n(1000);
    (0..n).map(|i| if r.0 & 1 == 0 { (i / 50 + k) as u8 } else { (i.wrapping_mul(2_654_435_761) >> 9) as u8 ^ k as u8 }).collect()
}

/// Un'operazione a caso su file e modello.
fn step(p: &mut Pool, fs: DsId, m: &mut Model, r: &mut Rnd) {
    let dirs: Vec<String> = [String::from("/")].into_iter().chain(m.keys().filter(|k| k.ends_with('/')).cloned()).collect();
    let files: Vec<String> = m.keys().filter(|k| !k.ends_with('/')).cloned().collect();
    let name = format!("{}f{}", dirs[r.n(dirs.len())], r.n(12));
    let any = files.get(r.n(files.len())).cloned();
    match (r.n(16), any) {
        (0..=5, _) => {
            let d = data(r);
            p.write_file(fs, &name, &d).unwrap();
            m.insert(name, d);
        }
        (6..=8, Some(f)) => {
            let ino = p.lookup(fs, &f).unwrap();
            let v = m.get_mut(&f).unwrap();
            let (at, d) = (r.n(v.len() + 5000), data(r));
            p.write(fs, ino, at as u64, &d).unwrap();
            if !d.is_empty() {
                v.resize(v.len().max(at + d.len()), 0);
                v[at..at + d.len()].copy_from_slice(&d);
            }
        }
        (9, Some(f)) => {
            let ino = p.lookup(fs, &f).unwrap();
            let v = m.get_mut(&f).unwrap();
            let n = r.n(v.len() * 5 / 4 + 1);
            p.truncate(fs, ino, n as u64).unwrap();
            v.resize(n, 0);
        }
        (10..=11, Some(f)) => {
            p.unlink(fs, &f).unwrap();
            m.remove(&f);
        }
        (12, Some(f)) => {
            if f != name {
                p.rename(fs, &f, &name).unwrap();
                let v = m.remove(&f).unwrap();
                m.insert(name, v);
            }
        }
        (13, Some(f)) => {
            // Blocchi condivisi: i contatori devono tornare anche se la copia si cambia dopo.
            if f != name && p.clone_file(fs, &f, &name).is_ok() {
                let v = m[&f].clone();
                m.insert(name, v);
            }
        }
        (14, _) if dirs.len() < 6 => {
            let d = format!("{}d{}", dirs[r.n(dirs.len())], r.n(9));
            if !m.contains_key(&format!("{d}/")) {
                p.mkdir(fs, &d).unwrap();
                m.insert(format!("{d}/"), vec![]);
            }
        }
        (15, _) => {
            let d = dirs[r.n(dirs.len())].clone();
            if d != "/" && !m.keys().any(|k| *k != d && k.starts_with(&d)) {
                p.rmdir(fs, d.trim_end_matches('/')).unwrap();
                m.remove(&d);
            }
        }
        _ => {}
    }
}

#[test]
fn a_save_survives_a_crash() {
    let (mut logged, mut replayed) = (0, 0);
    for round in 0..env("KINTSUGI_LOG_ROUNDS", 40) {
        let mut r = Rnd(env("KINTSUGI_SEED", 3) * 100_003 + round);
        let kind = round as usize % 5;
        let props = [
            Props::default(),
            Props { copies: 2, ..Props::default() },
            Props { parity: 1, ..Props::default() },
            Props { dedup: true, ..Props::default() },
            Props { compress: false, ..Props::default() },
        ][kind];
        let mut disks: Vec<Shared> = (0..[1, 2, 3, 1, 1][kind]).map(|_| Shared::new(64 * 256)).collect();
        let mut p = Pool::format(boxed(&disks), b"r").unwrap();
        // Uno su cinque è cifrato: il registro non si usa, ma i salvataggi valgono lo stesso.
        let kdf = Some(Params { t: 1, m: 8, p: 1 });
        let enc = r.n(5) == 0;
        let mut fs = p.create_fs("v", FsOpts { props, passphrase: enc.then_some(&b"pw"[..]), kdf, ..Default::default() }).unwrap();
        p.sync().unwrap();
        let empty = p.info(fs).unwrap().used();
        let (mut m, mut saved) = (Model::new(), Model::new());
        for turn in 0..6 {
            // Una transazione può chiudersi da sola in ogni momento: vale anche ogni stato dopo il salvataggio.
            let mut since = vec![m.clone()];
            for _ in 0..r.n(60) {
                step(&mut p, fs, &mut m, &mut r);
                since.push(m.clone());
                match r.n(12) {
                    0..=5 => {
                        logged += p.save().unwrap() as u32;
                        saved = m.clone();
                    }
                    6 => {
                        p.sync().unwrap();
                        saved = m.clone();
                    }
                    7 if r.n(6) == 0 => {
                        let n = format!("s{}", r.0);
                        p.snapshot(fs, &n).unwrap();
                        p.save().unwrap();
                        saved = m.clone();
                    }
                    _ => {}
                }
                if saved == m {
                    since = vec![m.clone()];
                }
            }
            let before = p.txg();
            drop(p);
            disks = crash(&disks, r.n(1 << 40) as u64);
            p = mount(&disks);
            assert!(!p.log_lost);
            replayed += p.replayed;
            if enc {
                p.load_key(fs, b"pw").unwrap();
            }
            let now = read_all(&mut p, fs);
            if !since.contains(&now) {
                let d = |a: &Model, b: &Model| a.iter().filter(|(k, v)| b.get(*k) != Some(v)).map(|(k, v)| format!("{k}:{}", v.len())).collect::<Vec<_>>();
                eprintln!("montata {} aperta {before}, in più {:?}, in meno {:?}", p.mounted_txg, d(&now, &saved), d(&saved, &now));
            }
            assert!(since.contains(&now), "seme {round}, giro {turn}: né il salvataggio né dopo");
            (m, saved) = (now.clone(), now);
            clean(&mut p, &format!("seme {round}, giro {turn}"));
            // Il posto occupato dichiarato è quello vero.
            let used = p.info(fs).unwrap().used();
            let i = p.info(fs).unwrap().clone();
            if p.snapshots_of(fs).is_empty() {
                p.set_limits(fs, 1 << 40, 0).unwrap();
                assert_eq!(p.info(fs).unwrap().used(), used, "{i:?}");
            }
        }
        // Cancellato tutto non deve restare niente: nemmeno un contatore di blocchi condivisi.
        for s in p.snapshots_of(fs) {
            p.destroy(s).unwrap();
        }
        let mut names: Vec<String> = m.keys().cloned().collect();
        names.reverse();
        for n in names {
            if n.ends_with('/') { p.rmdir(fs, n.trim_end_matches('/')).unwrap() } else { p.unlink(fs, &n).unwrap() }
        }
        p.sync().unwrap();
        p.gc().unwrap();
        clean(&mut p, "vuoto");
        fs = p.find("v").unwrap();
        assert_eq!(p.info(fs).unwrap().used(), empty, "round {round}: resta qualcosa");
    }
    println!("{logged} salvataggi nel registro, {replayed} voci riapplicate");
    assert!(logged > 100 && replayed > 20);
}

/// Nelle cassaforti il registro non porta niente in chiaro, e si riapplica senza la password.
#[test]
fn vault_files_are_logged_sealed() {
    let d = vec![Shared::new(64 * 256)];
    let mut p = Pool::format(boxed(&d), b"v").unwrap();
    let fs = p.find("root").unwrap();
    p.mkdir(fs, "/cassa").unwrap();
    p.seal(fs, "/cassa", b"chiave", Some(Params { t: 1, m: 8, p: 1 })).unwrap();
    p.save().unwrap();
    let (small, big) = (b"SEGRETO-CORTO".to_vec(), b"SEGRETO-LUNGO-".repeat(700));
    p.write_file(fs, "/cassa/corto", &small).unwrap();
    p.write_file(fs, "/cassa/lungo", &big).unwrap();
    assert!(p.save().unwrap(), "doveva bastare il registro");
    drop(p);
    let d = crash(&d, 9);
    let mut raw = vec![0; 64 << 20];
    d[0].clone().read(0, &mut raw).unwrap();
    for s in [&b"SEGRETO"[..], b"corto", b"lungo"] {
        assert!(!raw.windows(s.len()).any(|w| w == s));
    }
    let mut p = mount(&d);
    assert_eq!(p.replayed, 1);
    p.unlock(fs, "/cassa", b"chiave").unwrap();
    assert_eq!(p.read_file(fs, "/cassa/corto").unwrap(), small);
    assert_eq!(p.read_file(fs, "/cassa/lungo").unwrap(), big);
    clean(&mut p, "cassaforte");
}

/// Una voce rovinata ferma la lettura lì: restano le precedenti, mai le successive da sole. Con due copie
/// non si perde niente.
#[test]
fn a_damaged_entry_cuts_the_log() {
    for copies in 1..=2 {
        let d: Vec<Shared> = (0..copies).map(|_| Shared::new(64 * 256)).collect();
        let mut p = Pool::format(boxed(&d), b"g").unwrap();
        let fs = p.create_fs("v", FsOpts { props: Props { copies: copies as u8, ..Props::default() }, ..Default::default() }).unwrap();
        p.write_file(fs, "/base", b"0").unwrap();
        p.save().unwrap();
        for i in 1..=5 {
            p.write_file(fs, &format!("/f{i}"), format!("voce {i}").as_bytes()).unwrap();
            assert!(p.save().unwrap());
        }
        drop(p);
        // La voce del terzo file: il blocco del primo disco che ha il marchio e il testo.
        let mut raw = vec![0; 64 << 20];
        d[0].clone().read(0, &mut raw).unwrap();
        let hit: BTreeSet<usize> = raw.chunks(4096).enumerate().filter(|(_, b)| b.starts_with(b"KTSULOG1") && b.windows(6).any(|w| w == b"voce 3")).map(|x| x.0).collect();
        assert_eq!(hit.len(), 1);
        d[0].clone().write(*hit.first().unwrap() as u64, &[7; 4096]).unwrap();
        let mut p = mount(&d);
        let n = if copies == 1 { 2 } else { 5 };
        assert_eq!(p.replayed, n);
        for i in 1..=5 {
            assert_eq!(p.lookup(fs, &format!("/f{i}")).is_ok(), i <= n, "{copies} copie, file {i}");
        }
        clean(&mut p, "taglio");
        // Il registro vecchio non torna: dopo la chiusura si riparte da lì.
        p.write_file(fs, "/dopo", b"x").unwrap();
        p.save().unwrap();
        drop(p);
        let mut p = mount(&d);
        assert!(p.lookup(fs, "/dopo").is_ok() && p.lookup(fs, "/f3").is_ok() == (copies == 2));
    }
}

/// Quanto costa: una scrittura e una barriera invece di una decina e due.
#[test]
fn small_saves_are_one_write() {
    let d = vec![Shared::new(256 * 256)];
    let mut p = Pool::format(boxed(&d), b"q").unwrap();
    let fs = p.find("root").unwrap();
    for i in 0..500 {
        p.write_file(fs, &format!("/f{i}"), &[i as u8; 900]).unwrap();
    }
    p.save().unwrap();
    let w0 = d[0].0.borrow().writes;
    for i in 0..50 {
        p.write_file(fs, &format!("/f{i}"), &[1; 700]).unwrap();
        assert!(p.save().unwrap());
    }
    let log = d[0].0.borrow().writes - w0;
    for i in 0..50 {
        p.write_file(fs, &format!("/f{i}"), &[2; 700]).unwrap();
        p.sync().unwrap();
    }
    let full = d[0].0.borrow().writes - w0 - log;
    println!("50 salvataggi: {log} scritture col registro, {full} con le transazioni");
    assert!(log == 50 && full > 300);
    assert_eq!(p.save().unwrap(), true);
    clean(&mut p, "costo");
}

/// Il posto del registro segue i cambi di disco.
#[test]
fn log_follows_the_disks() {
    let d: Vec<Shared> = (0..3).map(|_| Shared::new(64 * 256)).collect();
    let mut p = Pool::format(boxed(&d[..2]), b"d").unwrap();
    let fs = p.create_fs("v", FsOpts { props: Props { copies: 2, ..Props::default() }, ..Default::default() }).unwrap();
    let mut n = 0;
    let mut put = |p: &mut Pool, times: usize| {
        for _ in 0..times {
            n += 1;
            p.write_file(fs, &format!("/f{n}"), format!("{n}").repeat(500).as_bytes()).unwrap();
            p.save().unwrap();
        }
        n
    };
    let all = |p: &mut Pool, n: usize| (1..=n).all(|i| p.read_file(fs, &format!("/f{i}")).unwrap() == format!("{i}").repeat(500).as_bytes());
    put(&mut p, 10);
    p.add_device(Box::new(d[2].clone())).unwrap();
    put(&mut p, 10);
    p.remove_device(0).unwrap();
    put(&mut p, 35);
    clean(&mut p, "tolto un disco");
    let k = put(&mut p, 5);
    drop(p);
    let live = crash(&d[1..], 4);
    let mut p = mount(&live);
    let r = p.replayed;
    assert!(r > 0 && all(&mut p, k), "voci {r}, persa {}, txg {}", p.log_lost, p.txg());
    p.resize_device(1, 40 * 256).unwrap();
    put(&mut p, 20);
    // Un disco muore: i salvataggi vanno avanti sull'altro, e quello nuovo entra col registro in uso.
    live[0].0.borrow_mut().failed = true;
    put(&mut p, 10);
    let new = Shared::new(64 * 256);
    p.replace_device(1, Box::new(new.clone())).unwrap();
    clean(&mut p, "sostituito");
    let k = put(&mut p, 10);
    drop(p);
    let mut p = Pool::mount(crash(&[new, live[1].clone()], 5).iter().map(|d| Some(Box::new(d.clone()) as Box<dyn BlockDevice>)).collect(), b"z").unwrap();
    let r = p.replayed;
    assert!(r > 0 && all(&mut p, k), "voci {r}, persa {}, txg {}", p.log_lost, p.txg());
    clean(&mut p, "dopo la caduta");
}

/// La corrente va via di nuovo mentre si riapplica il registro: al montaggio dopo non manca niente.
#[test]
fn a_crash_while_replaying() {
    let mut cut = 0;
    for seed in 0..60 {
        let d = vec![Shared::new(32 * 256)];
        let mut p = Pool::format(boxed(&d), b"q").unwrap();
        let fs = p.find("root").unwrap();
        let mut r = Rnd(seed);
        let mut m = Model::new();
        for _ in 0..40 {
            step(&mut p, fs, &mut m, &mut r);
        }
        p.sync().unwrap();
        for _ in 0..6 {
            step(&mut p, fs, &mut m, &mut r);
            p.save().unwrap();
        }
        drop(p);
        let mut d = crash(&d, seed);
        for left in [seed % 9, seed % 5 + 3] {
            d[0].0.borrow_mut().fail_after = Some(left);
            if let Err(e) = Pool::mount(vec![Some(Box::new(d[0].clone()))], b"m") {
                assert_eq!(e, Error::Io);
                cut += 1;
            }
            d = crash(&d, seed + left);
        }
        let mut p = mount(&d);
        let now = read_all(&mut p, fs);
        let diff: Vec<_> = m.iter().filter(|(k, v)| now.get(*k) != Some(v)).map(|x| x.0).chain(now.keys().filter(|k| !m.contains_key(*k))).collect();
        assert!(!p.log_lost && diff.is_empty(), "seme {seed}: persa {}, voci {}, montata {}, diverse {diff:?}", p.log_lost, p.replayed, p.mounted_txg);
        clean(&mut p, "dopo due cadute");
    }
    assert!(cut > 40, "{cut}");
}

/// Zero byte oltre la fine non allungano il file.
#[test]
fn an_empty_write_changes_nothing() {
    let mut p = Pool::format(boxed(&[Shared::new(16 * 256)]), b"z").unwrap();
    let fs = p.find("root").unwrap();
    let i = p.write_file(fs, "/f", b"abc").unwrap();
    assert_eq!(p.write(fs, i, 5000, b"").unwrap(), 0);
    assert_eq!(p.read_file(fs, "/f").unwrap(), b"abc");
}

/// Guardare un disco non lo cambia, e fa vedere anche gli ultimi salvataggi.
#[test]
fn peeking_writes_nothing() {
    let d = vec![Shared::new(16 * 256), Shared::new(16 * 256)];
    let mut p = Pool::format(boxed(&d), b"k").unwrap();
    let fs = p.create_fs("v", FsOpts { props: Props { copies: 2, ..Props::default() }, ..Default::default() }).unwrap();
    p.save().unwrap();
    p.write_file(fs, "/f", b"nel registro").unwrap();
    assert!(p.save().unwrap() && p.logged());
    drop(p);
    let before = d[1].0.borrow().writes;
    // Un disco solo dei due: riapplicare il registro lì farebbe andare i dischi ognuno per conto suo.
    let mut q = Pool::peek(vec![Some(Box::new(d[1].clone()))], b"g").unwrap();
    assert_eq!(q.read_file(fs, "/f").unwrap(), b"nel registro");
    let _ = q.verify().unwrap();
    q.write_file(fs, "/g", b"solo qui").unwrap();
    q.sync().unwrap();
    drop(q);
    assert_eq!(d[1].0.borrow().writes, before);
    let mut p = mount(&d);
    assert!(p.replayed == 1 && p.lookup(fs, "/g").is_err());
}

/// Spento, ogni salvataggio è una transazione: anche un sistema che non conosce il registro trova tutto.
#[test]
fn without_the_log_every_save_is_a_transaction() {
    let d = [Shared::new(64 * 256)];
    let mut p = Pool::format(boxed(&d), b"f").unwrap();
    let fs = p.find("root").unwrap();
    p.write_file(fs, "/a", b"uno").unwrap();
    p.save().unwrap(); // riserva il posto
    p.write_file(fs, "/a", b"due").unwrap();
    assert!(p.save().unwrap() && p.logged());
    let t = p.txg();
    p.set_log(false).unwrap();
    assert!(p.txg() > t && !p.logged());
    p.write_file(fs, "/a", b"tre").unwrap();
    assert!(!p.save().unwrap() && !p.logged());
    let c = crash(&d, 3);
    // Nessun superblocco nuovo parla del registro.
    let sb = kintsugi::io::Io::scan_sbs(&mut c[0].clone()).into_iter().map(|s| s.0).max_by_key(|s| s.txg).unwrap();
    assert!(sb.log.is_none());
    let mut p = mount(&c);
    assert_eq!(read_all(&mut p, fs)["/a"], b"tre");
    clean(&mut p, "spento");
    p.set_log(false).unwrap();
    p.set_log(true).unwrap();
    p.write_file(fs, "/b", b"b").unwrap();
    p.save().unwrap();
    p.write_file(fs, "/b", b"bb").unwrap();
    assert!(p.save().unwrap());
}
