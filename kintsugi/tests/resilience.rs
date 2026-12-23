//! Resistenza: bit rot, scritture mal indirizzate, disco guasto, mirror su dischi di taglie
//! diverse, sostituzione con ricostruzione, crash in punti casuali, riavvolgimento.

use kintsugi::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

fn boxed(d: &Shared) -> Box<dyn BlockDevice> {
    Box::new(d.clone())
}

fn pat(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn mount(devs: &[Option<&Shared>]) -> Result<Pool, Error> {
    Pool::mount(devs.iter().map(|d| d.map(boxed)).collect(), b"t")
}

/// Blocchi occupati su un disco (per corromperli a caso).
fn used_lbas(d: &Shared) -> Vec<u64> {
    let mut v = Vec::new();
    let n = d.0.borrow().blocks();
    let mut buf = vec![0u8; 4096];
    for lba in 16..n - 16 {
        d.0.borrow_mut().read(lba, &mut buf).unwrap();
        if buf.iter().any(|&b| b != 0) {
            v.push(lba);
        }
    }
    v
}

#[test]
fn bitrot_on_mirror_is_healed() {
    let a = Shared::new(64 * 256);
    let b = Shared::new(64 * 256);
    let mut p = Pool::format(vec![boxed(&a), boxed(&b)], b"s").unwrap();
    let fs = p.create_fs("dati", FsOpts { props: Props { copies: 2, ..Default::default() }, ..Default::default() }).unwrap();
    let mut files = BTreeMap::new();
    for i in 0..60 {
        let d = pat(1000 + i * 3000, i as u64);
        p.write_file(fs, &format!("/f{i}"), &d).unwrap();
        files.insert(i, d);
    }
    p.sync().unwrap();
    drop(p);
    // Danneggia un blocco su tre del disco A.
    for (k, lba) in used_lbas(&a).into_iter().enumerate() {
        if k % 3 == 0 {
            a.0.borrow_mut().corrupt(lba, (k * 97) % 4096);
        }
    }
    let mut p = mount(&[Some(&a), Some(&b)]).unwrap();
    for (i, d) in &files {
        assert_eq!(&p.read_file(fs, &format!("/f{i}")).unwrap(), d);
    }
    let r = p.scrub().unwrap();
    assert_eq!(r.lost, 0);
    assert!(r.repaired > 0);
    let r2 = p.scrub().unwrap();
    assert_eq!(r2.repaired, 0, "dopo lo scrub tutto è sano");
    assert!(p.verify().unwrap().errors.is_empty());
}

#[test]
fn single_disk_metadata_survives_and_data_rot_is_detected() {
    let a = Shared::new(64 * 256);
    let mut p = Pool::format(vec![boxed(&a)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    for i in 0..30 {
        p.write_file(fs, &format!("/f{i}"), &pat(70_000, i)).unwrap();
    }
    p.sync().unwrap();
    drop(p);
    // Corrompe tutto: metadati (2 copie "ditto" sullo stesso disco) e dati (1 copia).
    let lbas = used_lbas(&a);
    for (k, lba) in lbas.iter().enumerate() {
        if k % 40 == 0 {
            a.0.borrow_mut().corrupt(*lba, 7);
        }
    }
    let mut p = mount(&[Some(&a)]).unwrap();
    let mut ok = 0;
    let mut detected = 0;
    for i in 0..30 {
        match p.read_file(fs, &format!("/f{i}")) {
            Ok(d) => {
                // Mai dati sbagliati restituiti come buoni.
                assert_eq!(d, pat(70_000, i));
                ok += 1;
            }
            Err(Error::Corrupt) => detected += 1,
            Err(e) => panic!("{:?}", e),
        }
    }
    assert_eq!(ok + detected, 30);
    assert!(ok > 0);
}

#[test]
fn misdirected_write_detected() {
    let a = Shared::new(32 * 256);
    let mut p = Pool::format(vec![boxed(&a)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    p.write_file(fs, "/x", &pat(200_000, 1)).unwrap();
    p.write_file(fs, "/y", &pat(200_000, 2)).unwrap();
    p.sync().unwrap();
    drop(p);
    // Copia un blocco valido sopra un altro: checksum interno corretto, posto sbagliato.
    let l = used_lbas(&a);
    let mut buf = vec![0u8; 4096];
    let (src, dst) = (l[l.len() / 3], l[l.len() / 2]);
    a.0.borrow_mut().read(src, &mut buf).unwrap();
    a.0.borrow_mut().scribble(dst, &buf);
    let mut p = mount(&[Some(&a)]).unwrap();
    for (f, s) in [("/x", 1), ("/y", 2)] {
        match p.read_file(fs, f) {
            Ok(d) => assert_eq!(d, pat(200_000, s)),
            Err(e) => assert_eq!(e, Error::Corrupt),
        }
    }
}

#[test]
fn mixed_sizes_failed_disk_degraded_and_resilver() {
    // Un disco grande e due piccoli che insieme lo pareggiano: due copie di tutto.
    let big = Shared::new(96 * 256);
    let s1 = Shared::new(48 * 256);
    let s2 = Shared::new(48 * 256);
    let mut p = Pool::format(vec![boxed(&big), boxed(&s1), boxed(&s2)], b"s").unwrap();
    let fs = p.create_fs("m", FsOpts { props: Props { copies: 2, compress: false, dedup: false, parity: 0 }, ..Default::default() }).unwrap();
    // ~80 MB logici da 96+48+48 grezzi con 2 copie: entra solo se le taglie si combinano.
    let mut n = 0;
    while n < 80 {
        p.write_file(fs, &format!("/blob{n}"), &pat(1 << 20, n)).unwrap();
        n += 1;
        if n % 8 == 0 {
            p.sync().unwrap();
        }
    }
    p.sync().unwrap();
    drop(p);
    // Il disco grande muore: si monta in modo degradato e si legge tutto dagli altri due.
    let mut p = mount(&[None, Some(&s1), Some(&s2)]).unwrap();
    for i in (0..80).step_by(9) {
        assert_eq!(p.read_file(fs, &format!("/blob{i}")).unwrap(), pat(1 << 20, i));
    }
    // Disco nuovo al suo posto: ricostruzione delle copie.
    let fresh = Shared::new(96 * 256);
    let r = p.replace_device(0, boxed(&fresh)).unwrap();
    assert_eq!(r.lost, 0);
    assert!(r.repaired > 0);
    p.sync().unwrap();
    drop(p);
    // Ora muore un disco piccolo: il nuovo disco grande ha tutte le copie che servono.
    let mut p = mount(&[Some(&fresh), None, Some(&s2)]).unwrap();
    for i in (0..80).step_by(7) {
        assert_eq!(p.read_file(fs, &format!("/blob{i}")).unwrap(), pat(1 << 20, i));
    }
}

#[test]
fn add_device_online() {
    let a = Shared::new(24 * 256);
    let mut p = Pool::format(vec![boxed(&a)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    let mut i = 0;
    let err = loop {
        match p.write_file(fs, &format!("/f{i}"), &pat(1 << 20, i)).and_then(|_| p.sync()) {
            Ok(_) => i += 1,
            Err(e) => break e,
        }
    };
    assert_eq!(err, Error::NoSpace);
    let b = Shared::new(64 * 256);
    p.add_device(boxed(&b)).unwrap();
    for j in 0..30 {
        p.write_file(fs, &format!("/g{j}"), &pat(1 << 20, 100 + j)).unwrap();
    }
    p.sync().unwrap();
    drop(p);
    let mut p = mount(&[Some(&a), Some(&b)]).unwrap();
    assert_eq!(p.read_file(fs, "/g29").unwrap(), pat(1 << 20, 129));
    assert_eq!(p.read_file(fs, "/f0").unwrap(), pat(1 << 20, 0));
}

/// Dispositivo che smette di scrivere dopo un certo numero di scritture (caduta di corrente).
struct Dying {
    inner: Shared,
    budget: Rc<Cell<i64>>,
}

impl BlockDevice for Dying {
    fn blocks(&self) -> u64 {
        self.inner.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), dev::DevError> {
        self.inner.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), dev::DevError> {
        if self.budget.get() <= 0 {
            return Err(dev::DevError);
        }
        self.budget.set(self.budget.get() - 1);
        self.inner.write(lba, buf)
    }
    fn flush(&mut self) -> Result<(), dev::DevError> {
        if self.budget.get() <= 0 {
            return Err(dev::DevError);
        }
        self.inner.flush()
    }
}

type Model = BTreeMap<String, Vec<u8>>;

fn check(p: &mut Pool, fs: DsId, m: &Model) -> bool {
    let names: Vec<String> = match p.readdir(fs, "/") {
        Ok(v) => v.into_iter().map(|e| e.name).collect(),
        Err(_) => return false,
    };
    if names != m.keys().cloned().collect::<Vec<_>>() {
        return false;
    }
    m.iter().all(|(k, v)| p.read_file(fs, &format!("/{k}")).ok().as_ref() == Some(v))
}

#[test]
fn crash_anywhere_is_atomic() {
    let mut trials = 0;
    let rounds: u64 = std::env::var("KINTSUGI_CRASH_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(36);
    for round in 0..rounds {
        let disk = Shared::new(32 * 256);
        let budget = Rc::new(Cell::new(i64::MAX));
        let mut p = Pool::format(vec![Box::new(Dying { inner: disk.clone(), budget: budget.clone() })], b"c").unwrap();
        let fs = p.find("root").unwrap();
        let mut committed: Model = BTreeMap::new();
        let mut cur: Model = BTreeMap::new();
        // Il disco "muore" dopo un numero casuale di scritture.
        budget.set(20 + ((round * 37) % 400 + (round / 400) * 13) as i64);
        let mut step = 0u64;
        let mut crashed = false;
        while !crashed && step < 400 {
            step += 1;
            let r = pat(8, round * 1000 + step);
            let name = format!("f{}", r[0] % 12);
            let res = match r[1] % 4 {
                0 | 1 => {
                    let d = pat((r[2] as usize) * 700 + (r[3] as usize % 3) * 70_000, step);
                    p.write_file(fs, &format!("/{name}"), &d).map(|_| {
                        cur.insert(name.clone(), d);
                    })
                }
                2 => match p.unlink(fs, &format!("/{name}")) {
                    Ok(_) | Err(Error::NotFound) => {
                        cur.remove(&name);
                        Ok(())
                    }
                    Err(e) => Err(e),
                },
                _ => {
                    let to = format!("f{}", r[4] % 12);
                    match p.rename(fs, &format!("/{name}"), &format!("/{to}")) {
                        Ok(_) => {
                            if let Some(v) = cur.remove(&name) {
                                cur.insert(to, v);
                            }
                            Ok(())
                        }
                        Err(Error::NotFound) => Ok(()),
                        Err(e) => Err(e),
                    }
                }
            };
            let res = res.and_then(|_| if step % 3 == 0 { p.sync() } else { Ok(()) });
            match res {
                Ok(_) => {
                    if step % 3 == 0 {
                        committed = cur.clone();
                    }
                }
                Err(_) => crashed = true,
            }
        }
        drop(p);
        for seed in 0..3u64 {
            let img = Shared::from(disk.0.borrow().crash_image(round * 7 + seed + 1));
            let mut p = mount(&[Some(&img)]).expect("il pool deve sempre montare dopo un crash");
            let ok_old = check(&mut p, fs, &committed);
            let ok_new = check(&mut p, fs, &cur);
            assert!(ok_old || ok_new, "round {round} seed {seed}: stato intermedio dopo il crash");
            let v = p.verify().unwrap();
            assert!(v.errors.is_empty() && v.free_but_used == 0, "{:?}", v);
            trials += 1;
        }
    }
    assert_eq!(trials, rounds * 3);
}

#[test]
fn rewind_to_previous_transaction() {
    let a = Shared::new(32 * 256);
    let mut p = Pool::format(vec![boxed(&a)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    p.write_file(fs, "/stabile", b"buono").unwrap();
    p.sync().unwrap();
    let good_txg = p.txg() - 1;
    // Una transazione successiva scrive blocchi nuovi (radici nuove in tutti gli alberi).
    p.write_file(fs, "/nuovo", &pat(100_000, 9)).unwrap();
    p.sync().unwrap();
    let before: Vec<u64> = used_lbas(&a);
    drop(p);
    // Simula il danno: tutti i blocchi scritti per ultimi (indirizzi più alti) diventano rumore.
    let newest: Vec<u64> = before.iter().rev().take(12).copied().collect();
    for l in newest {
        a.0.borrow_mut().scribble(l, &pat(4096, l));
    }
    let mut p = mount(&[Some(&a)]).unwrap();
    assert!(p.mounted_txg <= good_txg + 1);
    assert_eq!(p.read_file(fs, "/stabile").unwrap(), b"buono");
    let v = p.verify().unwrap();
    assert!(v.errors.is_empty() && v.free_but_used == 0, "{:?}", v);
}

#[test]
fn crash_during_raid_tiering_and_resize() {
    let rounds: u64 = std::env::var("KINTSUGI_CRASH_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(24);
    for round in 0..rounds {
        let disks: Vec<Shared> = vec![Shared::new(24 * 256), Shared::new(48 * 256), Shared::new(40 * 256), Shared::new(48 * 256)];
        disks[2].0.borrow_mut().slow = true;
        disks[3].0.borrow_mut().slow = true;
        let budget = Rc::new(Cell::new(i64::MAX));
        let mut p = Pool::format(disks.iter().map(|d| Box::new(Dying { inner: d.clone(), budget: budget.clone() }) as Box<dyn BlockDevice>).collect(), b"c").unwrap();
        let fs = p.create_fs("r", FsOpts { props: Props { compress: false, dedup: false, copies: 1, parity: 1 }, ..Default::default() }).unwrap();
        let mut committed: Model = BTreeMap::new();
        let mut cur: Model = BTreeMap::new();
        budget.set(200 + ((round * 211) % 3000) as i64);
        let mut step = 0u64;
        let mut crashed = false;
        while !crashed && step < 300 {
            step += 1;
            let r = pat(8, round * 1000 + step);
            let name = format!("f{}", r[0] % 10);
            let res = match r[1] % 6 {
                0..=2 => {
                    let d = pat((r[2] as usize) * 900 + 1, step);
                    p.write_file(fs, &format!("/{name}"), &d).map(|_| {
                        cur.insert(name.clone(), d);
                    })
                }
                3 => match p.unlink(fs, &format!("/{name}")) {
                    Ok(_) | Err(Error::NotFound) => {
                        cur.remove(&name);
                        Ok(())
                    }
                    Err(e) => Err(e),
                },
                4 => p.maintain(500).map(|_| ()),
                _ => match p.resize_device(3, if r[3] % 2 == 0 { 32 * 256 } else { 48 * 256 }) {
                    Ok(_) | Err(Error::NoSpace) | Err(Error::Busy) => Ok(()),
                    Err(e) => Err(e),
                },
            };
            // Le operazioni di pool fanno commit da sole: dopo ognuna lo stato è quello corrente.
            let pool_op = r[1] % 6 >= 4;
            let res = res.and_then(|_| if step % 3 == 0 || pool_op { p.sync() } else { Ok(()) });
            match res {
                Ok(_) => {
                    if step % 3 == 0 || pool_op {
                        committed = cur.clone();
                    }
                }
                Err(_) => crashed = true,
            }
        }
        drop(p);
        for seed in 0..2u64 {
            let imgs: Vec<Shared> = disks.iter().enumerate().map(|(i, d)| Shared::from(d.0.borrow().crash_image(round * 13 + seed * 7 + i as u64 + 1))).collect();
            let mut p = Pool::mount(imgs.iter().map(|d| Some(Box::new(d.clone()) as Box<dyn BlockDevice>)).collect(), b"t").expect("deve montare dopo il crash");
            assert!(check(&mut p, fs, &committed) || check(&mut p, fs, &cur), "round {round} seed {seed}: stato intermedio");
            let v = p.verify().unwrap();
            assert!(v.errors.is_empty() && v.free_but_used == 0, "round {round}: {:?}", v);
            assert_eq!(p.scrub().unwrap().lost, 0, "round {round}");
        }
    }
}

/// La radice di un volume riscritta due volte nella stessa transazione può tornare sullo stesso posto: il
/// pool deve ricordare l'ultima. (Copiare un file scrive l'albero prima che la transazione si chiuda.)
#[test]
fn a_root_rewritten_in_place_is_the_new_one() {
    for seed in 0..40u64 {
        for parity in 0..=1u8 {
            let d: Vec<Shared> = (0..1 + 2 * parity).map(|_| Shared::new(16 * 256)).collect();
            let mut p = Pool::format(d.iter().map(|d| Box::new(d.clone()) as Box<dyn BlockDevice>).collect(), &seed.to_le_bytes()).unwrap();
            let fs = p.create_fs("v", FsOpts { props: Props { parity, ..Props::default() }, ..Default::default() }).unwrap();
            let mut m = Model::new();
            for i in 0..8 {
                for j in 0..4 {
                    let r = pat(3, seed * 1000 + i * 10 + j);
                    let (n, b) = (format!("f{}", r[0] % 9), pat(r[1] as usize * 40, r[2] as u64));
                    p.write_file(fs, &format!("/{n}"), &b).unwrap();
                    m.insert(n, b);
                }
                let from = m.keys().nth(seed as usize % m.len()).unwrap().clone();
                p.clone_file(fs, &format!("/{from}"), &format!("/c{i}")).unwrap();
                m.insert(format!("c{i}"), m[&from].clone());
                p.sync().unwrap();
                let t = p.txg() - 1;
                p = mount(&d.iter().map(Some).collect::<Vec<_>>()).unwrap();
                assert_eq!(p.mounted_txg, t, "seme {seed}, giro {i}: l'ultima transazione non si legge");
                assert!(check(&mut p, fs, &m));
            }
        }
    }
}
