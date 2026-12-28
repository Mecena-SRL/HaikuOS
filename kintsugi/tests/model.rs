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
    p.set_cache(700 << 10, 8 << 15); // piccola: si riempie e si svuota di continuo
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
                    p.set_cache(700 << 10, 8 << 15); // piccola: si riempie e si svuota di continuo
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

/// Regole di accesso a caso, con cartelle e file che nascono, si spostano e spariscono: dopo ogni giro ogni
/// voce ha le sue regole proprie e, dopo, esattamente quelle che la sua cartella passa.
#[test]
fn random_access_rules_follow_the_folders() {
    use kintsugi::acl::*;
    type Own = BTreeMap<String, Vec<Ace>>;
    let disk = Shared::new(64 * 256);
    let mut p = Pool::format(vec![Box::new(disk.clone())], b"a").unwrap();
    p.set_cache(700 << 10, 8 << 15); // piccola: si riempie e si svuota di continuo
    let fs = p.find("root").unwrap();
    let mut r = Rnd(std::env::var("KINTSUGI_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0xACE5));
    // Percorso → regole proprie; le cartelle finiscono per «/».
    let mut m: Own = BTreeMap::from([("/".into(), vec![])]);
    let under = |k: &str, d: &str| d.ends_with('/') && k.starts_with(d);
    for step in 0..3000u32 {
        let dirs: Vec<String> = m.keys().filter(|k| k.ends_with('/')).cloned().collect();
        let all: Vec<String> = m.keys().cloned().collect();
        let dir = dirs[r.below(dirs.len() as u64) as usize].clone();
        let any = all[r.below(all.len() as u64) as usize].clone();
        let plain = |k: &str| if k == "/" { k.to_string() } else { k.trim_end_matches('/').to_string() };
        match r.below(10) {
            0..=3 if m.len() < 120 && dir.matches('/').count() < 7 => {
                let d = r.below(2) == 0;
                let n = format!("{dir}{}{step}", if d { "d" } else { "f" });
                if d { p.mkdir(fs, &n).unwrap() } else { p.write_file(fs, &n, b"x").unwrap() };
                m.insert(if d { n + "/" } else { n }, vec![]);
            }
            4..=5 => {
                let l: Vec<Ace> = (0..r.below(4))
                    .map(|_| Ace {
                        allow: r.below(2) == 0,
                        who: [Who::Everyone, Who::User(1000 + r.below(3) as u32), Who::Group(r.below(3) as u32)][r.below(3) as usize],
                        mask: r.next() as u32 & ALL,
                        inherit: r.below(3) > 0,
                        inherited: false,
                    })
                    .collect();
                p.set_acl(fs, &plain(&any), &l).unwrap();
                m.insert(any, l);
            }
            6..=7 if any != "/" && !under(&dir, &any) => {
                let to = format!("{dir}{}{step}", if any.ends_with('/') { "d" } else { "f" });
                p.rename(fs, &plain(&any), &to).unwrap();
                let to = if any.ends_with('/') { to + "/" } else { to };
                let old: Vec<String> = m.keys().filter(|k| **k == any || under(k, &any)).cloned().collect();
                for k in old {
                    let v = m.remove(&k).unwrap();
                    m.insert(format!("{to}{}", &k[any.len()..]), v);
                }
            }
            8 if any != "/" && !m.keys().any(|k| *k != any && under(k, &any)) => {
                if any.ends_with('/') { p.rmdir(fs, &plain(&any)).unwrap() } else { p.unlink(fs, &any).unwrap() };
                m.remove(&any);
            }
            9 if r.below(20) == 0 => {
                p.sync().unwrap();
                drop(p);
                p = Pool::mount(vec![Some(Box::new(disk.clone()))], b"a").unwrap();
                p.set_cache(700 << 10, 8 << 15); // piccola: si riempie e si svuota di continuo
            }
            _ => {}
        }
        if step % 300 == 299 {
            // In ordine di percorso la cartella viene sempre prima di ciò che contiene.
            let mut full: Own = BTreeMap::new();
            for (k, own) in &m {
                let mut want = own.clone();
                if k != "/" {
                    let up = &k[..k.trim_end_matches('/').rfind('/').unwrap() + 1];
                    want.extend(full[up].iter().filter(|a| a.inherit).map(|a| Ace { inherited: true, ..*a }));
                }
                assert_eq!(p.acl(fs, &plain(k)).unwrap(), want, "{k} al passo {step}");
                full.insert(k.clone(), want);
            }
            p.sync().unwrap();
            let v = p.verify().unwrap();
            assert!(v.errors.is_empty() && v.leaked == 0 && v.free_but_used == 0, "{v:?}");
        }
    }
}

/// Nomi scritti ogni volta in modo diverso (maiuscole, accenti staccati) contro una mappa sui nomi
/// ripiegati; ogni tanto il volume smette di distinguerli o ricomincia.
#[test]
fn random_names_that_ignore_case() {
    use kintsugi::fold::fold;
    let seed: u64 = std::env::var("KINTSUGI_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(44261);
    let disk = Shared::new(64 * 256);
    let mut p = Pool::format(vec![Box::new(disk.clone())], b"m").unwrap();
    p.set_cache(700 << 10, 8 << 15); // piccola: si riempie e si svuota di continuo
    let pass = (seed % 2 == 1).then_some(&b"pw"[..]);
    let kdf = Some(argon2::Params { t: 1, m: 64, p: 1 });
    let fs = p.create_fs("w", FsOpts { passphrase: pass, kdf, ..Default::default() }).unwrap();
    let mut r = Rnd(seed | 1);
    let base = ["perché", "Straße", "αβγς", "foto", "x1", "Å b", "한글"];
    let write = |r: &mut Rnd, i: u64| {
        let mut s = String::new();
        for c in format!("{}{}", base[i as usize % base.len()], i / 7).chars() {
            match (r.below(3), c) {
                (0, _) => s.extend(c.to_uppercase()),
                (1, 'é') => s.push_str("e\u{301}"),
                (1, 'Å') => s.push_str("A\u{30a}"),
                _ => s.push(c),
            }
        }
        s
    };
    let dirs = ["/", "/Uno", "/Uno/Due"];
    p.mkdir_all(fs, "/Uno/Due").unwrap();
    // Chiave: cartella e nome (ripiegato, se il volume non distingue). Valore: nome scritto e contenuto.
    let mut m: BTreeMap<(usize, String), (String, u8)> = BTreeMap::new();
    let mut on = false;
    let mut turned = 0;
    for step in 0..3000u64 {
        let (a, b) = (r.below(3) as usize, r.below(3) as usize);
        let (i, j) = (r.below(60), r.below(60));
        let (x, y) = (write(&mut r, i), write(&mut r, j));
        let key = |d: usize, n: &str| (d, if on { fold(n) } else { n.to_string() });
        let path = |r: &mut Rnd, d: usize, n: &str| {
            let dir = if on && r.below(2) == 0 { dirs[d].to_uppercase() } else { dirs[d].into() };
            format!("{}/{n}", dir.trim_end_matches('/'))
        };
        let (px, py) = (path(&mut r, a, &x), path(&mut r, b, &y));
        match r.below(12) {
            0..=4 => {
                p.write_file(fs, &px, &[step as u8]).unwrap();
                m.entry(key(a, &x)).or_insert((x, 0)).1 = step as u8;
            }
            5..=6 => assert_eq!(p.unlink(fs, &px).is_ok(), m.remove(&key(a, &x)).is_some()),
            7..=8 => match (p.rename(fs, &px, &py), m.remove(&key(a, &x))) {
                (Ok(()), Some((_, v))) => {
                    m.insert(key(b, &y), (y, v));
                }
                (e, None) => assert_eq!(e, Err(Error::NotFound)),
                (e, _) => panic!("{px} -> {py}: {e:?}"),
            },
            9 => assert_eq!(p.read_file(fs, &px).ok(), m.get(&key(a, &x)).map(|v| vec![v.1])),
            10 if r.below(8) == 0 => {
                let mut to = BTreeMap::new();
                let clash = m.iter().any(|((d, _), v)| to.insert((*d, if on { v.0.clone() } else { fold(&v.0) }), v.clone()).is_some());
                let c = p.set_nocase(fs, !on).unwrap();
                assert_eq!(c.is_some(), clash, "{c:?}");
                if clash {
                    // Si svuota, così la prossima volta può riuscire.
                    for ((d, _), v) in core::mem::take(&mut m) {
                        p.unlink(fs, &format!("{}/{}", dirs[d].trim_end_matches('/'), v.0)).unwrap();
                    }
                } else {
                    (on, m, turned) = (!on, to, turned + 1);
                }
            }
            11 if r.below(20) == 0 => {
                p.sync().unwrap();
                drop(p);
                p = Pool::mount(vec![Some(Box::new(disk.clone()))], b"m").unwrap();
                p.set_cache(700 << 10, 8 << 15); // piccola: si riempie e si svuota di continuo
                if let Some(k) = pass {
                    p.load_key(fs, k).unwrap();
                }
            }
            _ => {}
        }
        if step % 500 == 499 {
            let mut all = Vec::new();
            for (d, dir) in dirs.iter().enumerate() {
                all.extend(p.readdir(fs, dir).unwrap().into_iter().filter(|e| e.ftype == FileType::File).map(|e| (d, e.name)));
            }
            let mut want: Vec<_> = m.iter().map(|((d, _), v)| (*d, v.0.clone())).collect();
            (all.sort(), want.sort());
            assert_eq!(all, want);
            let rep = p.verify().unwrap();
            assert!(rep.errors.is_empty() && rep.leaked == 0 && rep.free_but_used == 0, "{rep:?}");
        }
    }
    assert!(turned > 0);
}
