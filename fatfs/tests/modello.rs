//! Ogni formato che si sa scrivere (FAT16, FAT32, exFAT, NTFS, ext4, HFS+), con la stessa
//! prova: operazioni a caso contro un modello, riapertura, e alla fine il giudizio degli strumenti
//! originali (se mancano, quel giudizio si salta).
use haiku_vol::test::Mem;
use haiku_vol::{Error, Fs};
use std::collections::BTreeMap;
use std::process::Command;

/// Percorso → contenuto (`None` = cartella).
type Tree = BTreeMap<String, Option<Vec<u8>>>;

#[derive(Clone, Copy, PartialEq, Debug)]
enum F {
    Fat16,
    Fat32,
    ExFat,
    Ntfs,
    Ext4,
    Hfs,
}

fn temp(n: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("modello-{}-{n}.img", std::process::id()))
}

fn nuovo(f: F) -> Vec<u8> {
    let mb = if matches!(f, F::Fat32 | F::Hfs) { 48 } else { 24 };
    let mut m = Mem::new(vec![0; mb << 20]);
    match f {
        // La nostra formattazione fa solo FAT32: questo lo prepara mkfs.vfat.
        F::Fat16 => {
            let p = temp("fat16");
            std::fs::write(&p, &m.data).unwrap();
            let ok = Command::new("mkfs.vfat").args(["-F", "16", "-n", "PROVA"]).arg(&p).output().is_ok_and(|o| o.status.success());
            m.data = std::fs::read(&p).unwrap();
            std::fs::remove_file(&p).unwrap();
            return if ok { m.data } else { Vec::new() };
        }
        F::Fat32 => haiku_fatfs::fat::format(&mut m, "PROVA", 1234).unwrap(),
        F::ExFat => haiku_fatfs::exfat::format(&mut m, "PROVA", 1234).unwrap(),
        F::Ntfs => haiku_ntfs::format(&mut m, "PROVA", 1234).unwrap(),
        F::Ext4 => haiku_ext::format(&mut m, "PROVA", 1234).unwrap(),
        F::Hfs => haiku_macfs::format(&mut m, "PROVA", 1234).unwrap(),
    }
    m.data
}

fn apri(f: F, m: &mut Mem) -> Box<dyn Fs + '_> {
    match f {
        F::Fat16 | F::Fat32 | F::ExFat => Box::new(haiku_fatfs::Vol::open(m).unwrap()),
        F::Ntfs => Box::new(haiku_ntfs::Ntfs::open(m).unwrap()),
        F::Ext4 => Box::new(haiku_ext::Ext::open(m).unwrap()),
        F::Hfs => Box::new(haiku_macfs::Hfs::open(m).unwrap()),
    }
}

fn tree(v: &mut dyn Fs) -> Tree {
    let mut out = Tree::new();
    let mut todo = vec![String::new()];
    while let Some(p) = todo.pop() {
        for x in v.list(if p.is_empty() { "/" } else { &p }).unwrap() {
            // File di servizio, che non sono di nessuno.
            if x.name.starts_with('$') || x.name == "lost+found" {
                continue;
            }
            let q = format!("{p}/{}", x.name);
            let body = (!x.is_dir).then(|| {
                let mut b = vec![0; x.size as usize];
                assert_eq!(v.read(&q, 0, &mut b), Ok(b.len()), "{q}");
                b
            });
            assert!(out.insert(q.clone(), body).is_none(), "due volte {q}");
            if x.is_dir {
                todo.push(q);
            }
        }
    }
    out
}

struct Rng(u32);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % n
    }
}

fn name(f: F, r: &mut Rng) -> String {
    let k = r.next(40);
    match r.next(5) {
        0 => format!("CORTO{k}.TXT"),
        1 => format!("un nome abbastanza lungo da occupare più voci di cartella, numero {k}.testo"),
        2 => format!("Perché no {k}.md"),
        // HFS+ non scrive ancora kana ed emoji.
        3 if f != F::Hfs => format!("日本語 かな {k} 🎉.txt"),
        _ => format!("senza estensione {k}"),
    }
}

fn body(r: &mut Rng) -> Vec<u8> {
    let n = [0, 1, 511, 512, 700, 5000, 40_000][r.next(7)] + r.next(3);
    let k = r.next(256);
    (0..n).map(|i| (i * 7 + i / 512 + k) as u8).collect()
}

/// Quello che NTFS dice di non saper fare in modo sicuro (record troppo pieno): vale come rifiuto, e il
/// confronto con il modello controlla che non abbia toccato niente.
fn rifiuto<T>(f: F, r: &Result<T, Error>) -> bool {
    f == F::Ntfs && matches!(r, Err(Error::Unsupported(_)))
}

/// Un'operazione a caso sul volume e sul modello; devono dare lo stesso esito. Vero se il volume rifiuta.
fn step(f: F, v: &mut dyn Fs, t: &mut Tree, r: &mut Rng) -> bool {
    let piega = |s: &str| if f == F::Ext4 { s.to_string() } else { s.to_lowercase() };
    let taken = |t: &Tree, p: &str| t.keys().find(|k| piega(k) == piega(p)).cloned();
    let dirs: Vec<&String> = t.iter().filter(|x| x.1.is_none()).map(|x| x.0).collect();
    let dir = if dirs.is_empty() || r.next(3) == 0 { String::new() } else { dirs[r.next(dirs.len())].clone() };
    let p = format!("{dir}/{}", name(f, r));
    let there = taken(t, &p);
    let any: Vec<String> = t.keys().cloned().collect();
    match r.next(10) {
        0..=4 => {
            let b = body(r);
            let e = v.write(&p, &b);
            if rifiuto(f, &e) {
                return true;
            }
            match e {
                Ok(()) => _ = t.insert(there.unwrap_or(p), Some(b)),
                Err(Error::Full) => {}
                Err(Error::IsDir | Error::Exists) => assert!(there.is_some_and(|k| t[&k].is_none()), "{p} è un file"),
                e => panic!("scrivi {p}: {e:?}"),
            }
        }
        5 => {
            let p = format!("{dir}/Cartella {}", r.next(12));
            let e = v.mkdir(&p);
            if rifiuto(f, &e) {
                return true;
            }
            match (taken(t, &p), e) {
                (Some(_), e) => assert!(matches!(e, Err(Error::Exists | Error::Full)), "{e:?}"),
                (None, Ok(())) => _ = t.insert(p, None),
                (None, e) => assert_eq!(e, Err(Error::Full)),
            }
        }
        6 | 7 if !any.is_empty() => {
            let p = &any[r.next(any.len())];
            let full = t.keys().any(|k| k.starts_with(&format!("{p}/")));
            let e = v.remove(p);
            if rifiuto(f, &e) {
                return true;
            }
            match e {
                Ok(()) => assert!(!full && t.remove(p).is_some()),
                e => assert!(full && e == Err(Error::NotEmpty), "togli {p}: {e:?}"),
            }
        }
        _ if !any.is_empty() => {
            let old = any[r.next(any.len())].clone();
            let inside = format!("{}/", piega(&p)).starts_with(&format!("{}/", piega(&old))) && p != old;
            let e = v.rename(&old, &p);
            if rifiuto(f, &e) {
                return true;
            }
            match e {
                Ok(()) => {
                    // NTFS ed ext4 sostituiscono, come Unix: chi chiama controlla prima se il nome è preso.
                    if let Some(c) = there.filter(|c| *c != old) {
                        assert!(matches!(f, F::Ntfs | F::Ext4), "{old} -> {p} copre {c}");
                        assert!(!t.keys().any(|k| k.starts_with(&format!("{c}/"))), "{old} -> {p} copre una cartella piena");
                        t.remove(&c);
                    }
                    let moved: Vec<String> = t.keys().filter(|k| **k == old || k.starts_with(&format!("{old}/"))).cloned().collect();
                    for k in moved {
                        let b = t.remove(&k).unwrap();
                        t.insert(format!("{p}{}", &k[old.len()..]), b);
                    }
                }
                Err(Error::Exists) => assert!(there.is_some(), "{old} -> {p}"),
                Err(Error::Full) => {}
                Err(Error::NotEmpty | Error::IsDir | Error::NotDir) => assert!(there.is_some(), "{old} -> {p}"),
                e => assert!(inside, "{old} -> {p}: {e:?}"),
            }
        }
        _ => {}
    }
    false
}

/// Lo strumento originale trova il volume in ordine.
fn giudica(f: F, data: &[u8], seed: u32) {
    let (cmd, args): (&str, &[&str]) = match f {
        F::Fat16 | F::Fat32 => ("fsck.vfat", &["-n"]),
        F::ExFat => ("fsck.exfat", &["-n"]),
        F::Ntfs => ("ntfsfix", &["-n"]),
        F::Ext4 => ("e2fsck", &["-fn"]),
        F::Hfs => ("fsck.hfsplus", &["-fn"]),
    };
    let p = temp(&format!("{f:?}-{seed}"));
    std::fs::write(&p, data).unwrap();
    let out = Command::new(cmd).args(args).arg(&p).output();
    let _ = std::fs::remove_file(&p);
    match out {
        Ok(o) => assert!(o.status.success(), "{f:?} {seed}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
        Err(_) => println!("manca {cmd}: saltato"),
    }
}

fn prova(f: F) {
    for seed in 1..=3u32 {
        let mut m = Mem::new(nuovo(f));
        if m.data.is_empty() {
            return println!("manca mkfs.vfat: saltato");
        }
        let mut t = Tree::new();
        let mut r = Rng(seed * 7919);
        let mut rifiuti = 0;
        for giro in 0..8 {
            // Riaperto da capo dice le stesse cose.
            let mut v = apri(f, &mut m);
            assert!(tree(&mut *v) == t, "{f:?} {seed}: riaperto al giro {giro}");
            for _ in 0..60 {
                rifiuti += step(f, &mut *v, &mut t, &mut r) as u32;
                // NTFS: a volte non riesce nemmeno ad annullare, e il volume resta sporco. Per questo la
                // scrivania lo apre solo per leggere. Può restare una voce doppia, ma non manca niente.
                if f == F::Ntfs && v.info().unwrap().read_only.is_some() {
                    let ora = tree(&mut *v);
                    assert!(t.iter().all(|(k, b)| ora.get(k) == Some(b)), "{f:?} {seed}: sporco al giro {giro}, e manca qualcosa");
                    return println!("{f:?} {seed}: sporco dopo {rifiuti} rifiuti, al giro {giro}");
                }
            }
            assert!(tree(&mut *v) == t, "{f:?} {seed}: giro {giro}");
        }
        println!("{f:?} {seed}: {rifiuti} rifiuti su 480");
        assert!(rifiuti < 48, "{f:?} {seed}: rifiuta troppo ({rifiuti})");
        giudica(f, &m.data, seed);
    }
}

#[test]
fn fat16() {
    prova(F::Fat16);
}
#[test]
fn fat32() {
    prova(F::Fat32);
}
#[test]
fn exfat() {
    prova(F::ExFat);
}
#[test]
fn ntfs() {
    prova(F::Ntfs);
}
#[test]
fn ext4() {
    prova(F::Ext4);
}
#[test]
fn hfs() {
    prova(F::Hfs);
}

/// La scrivania legge i FAT con `Disk` e li scrive con `Vol`: dopo `changed` il lettore vede il nuovo.
#[test]
fn il_lettore_vede_le_scritture() {
    use haiku_fatfs::{volumes, Blocks, Disk};
    struct Vista(std::rc::Rc<std::cell::RefCell<Mem>>);
    impl Blocks for Vista {
        fn sector_size(&self) -> u32 {
            512
        }
        fn sectors(&self) -> u64 {
            self.0.borrow().data.len() as u64 / 512
        }
        fn read(&mut self, lba: u64, b: &mut [u8]) -> Result<(), haiku_fatfs::Error> {
            b.copy_from_slice(&self.0.borrow().data[lba as usize * 512..][..b.len()]);
            Ok(())
        }
    }
    for f in [F::Fat32, F::ExFat] {
        let m = std::rc::Rc::new(std::cell::RefCell::new(Mem::new(nuovo(f))));
        let mut d = Disk::new(Vista(m.clone())).unwrap();
        let v = volumes(&mut d).unwrap().remove(0).unwrap();
        assert!(v.list(&mut d, &v.root()).unwrap().is_empty());
        apri(f, &mut m.borrow_mut()).write("/nuovo.txt", b"ecco").unwrap();
        d.changed();
        let l = v.list(&mut d, &v.root()).unwrap();
        assert_eq!((l.len(), v.read(&mut d, &l[0], 99).unwrap()), (1, b"ecco".to_vec()));
    }
}
