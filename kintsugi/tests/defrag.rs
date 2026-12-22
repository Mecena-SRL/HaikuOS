//! Deframmentazione dei dischi rigidi (`src/defrag.rs`): meno salti della testina, niente perso, snapshot
//! ancora condivisi, corrente che manca a ogni scrittura.
use kintsugi::dev::DevError;
use kintsugi::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Disco rigido che conta i salti in lettura: tutto ciò che non segue la lettura di prima (o quasi).
#[derive(Clone)]
struct Hdd(Shared, Rc<RefCell<(u64, u64)>>);

impl Hdd {
    fn new(mb: u64) -> Hdd {
        let s = Shared::new(mb * 256);
        s.0.borrow_mut().slow = true;
        Hdd(s, Rc::default())
    }
    fn seeks(&self) -> u64 {
        core::mem::take(&mut self.1.borrow_mut().1)
    }
    fn dev(&self) -> Box<dyn BlockDevice> {
        Box::new(self.clone())
    }
}

impl BlockDevice for Hdd {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        let mut c = self.1.borrow_mut();
        if !(c.0..=c.0 + 64).contains(&lba) {
            c.1 += 1;
        }
        c.0 = lba + (buf.len() / BS) as u64;
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        self.0.write(lba, buf)
    }
    fn flush(&mut self) -> Result<(), DevError> {
        self.0.flush()
    }
    fn rotational(&self) -> bool {
        true
    }
}

fn pat(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
}

fn clean(p: &mut Pool) {
    let r = p.verify().unwrap();
    assert!(r.errors.is_empty() && r.free_but_used == 0 && r.leaked == 0, "{:?}", r);
}

fn run(p: &mut Pool) -> Defrag {
    let mut st = Defrag::default();
    for _ in 0..10_000 {
        if p.defrag_step(&mut st).unwrap() {
            return st;
        }
    }
    panic!("non finisce: {st:?}");
}

/// Un file di `mb` riscritto a pezzi da 64 KB in ordine sparso, con altri file in mezzo.
fn scattered(p: &mut Pool, fs: DsId, mb: usize) -> Vec<u8> {
    let mut d = pat(mb << 20, 1);
    p.write_file(fs, "/grande", &d).unwrap();
    let ino = p.lookup(fs, "/grande").unwrap();
    let n = mb * 16;
    for i in 0..n {
        let r = i * 37 % n;
        let new = pat(REC, 100 + i as u64);
        d[r * REC..(r + 1) * REC].copy_from_slice(&new);
        p.write(fs, ino, (r * REC) as u64, &new).unwrap();
        if i % 5 == 0 {
            p.write_file(fs, &format!("/p{i}"), &pat(20_000, i as u64)).unwrap();
            p.sync().unwrap();
        }
    }
    p.sync().unwrap();
    d
}

/// Salti per leggere tutto il file da un pool appena montato.
fn cost(disks: &[Hdd], fs: DsId, want: &[u8]) -> u64 {
    let mut p = Pool::mount(disks.iter().map(|d| Some(d.dev())).collect(), b"t").unwrap();
    let ino = p.lookup(fs, "/grande").unwrap();
    p.read(fs, ino, 0, 1).unwrap();
    disks.iter().for_each(|d| {
        d.seeks();
    });
    assert!(p.read_file(fs, "/grande").unwrap() == want);
    disks.iter().map(|d| d.seeks()).sum()
}

#[test]
fn a_scattered_file_reads_in_a_row() {
    for (disks, copies, parity) in [(1, 1, 0), (2, 2, 0), (3, 1, 1)] {
        let hdd: Vec<Hdd> = (0..disks).map(|_| Hdd::new(128)).collect();
        let mut p = Pool::format(hdd.iter().map(|d| d.dev()).collect(), b"s").unwrap();
        let fs = p.create_fs("dati", FsOpts { props: Props { compress: true, dedup: false, copies, parity }, ..Default::default() }).unwrap();
        let d = scattered(&mut p, fs, 16);
        drop(p);
        let before = cost(&hdd, fs, &d);
        let mut p = Pool::mount(hdd.iter().map(|d| Some(d.dev())).collect(), b"t").unwrap();
        let ino = p.lookup(fs, "/grande").unwrap();
        let f0 = p.fragments(fs, ino).unwrap();
        let st = run(&mut p);
        let f1 = p.fragments(fs, ino).unwrap();
        assert!(st.moved > 0 && f1.0 * 5 < f0.0, "{copies}+{parity}: {f0:?} -> {f1:?}");
        // Il secondo giro non trova più niente.
        assert_eq!(run(&mut p).moved, 0);
        clean(&mut p);
        drop(p);
        let after = cost(&hdd, fs, &d);
        println!("{disks} dischi, copie {copies}, parità {parity}: salti {before} -> {after}, pezzi {} -> {}", f0.0, f1.0);
        assert!(after * 4 < before, "{copies}+{parity}: {before} -> {after}");
    }
}

#[test]
fn snapshots_stay_shared() {
    let hdd = Hdd::new(128);
    let mut p = Pool::format(vec![hdd.dev()], b"s").unwrap();
    let fs = p.find("root").unwrap();
    let old = scattered(&mut p, fs, 16);
    let snap = p.snapshot(fs, "prima").unwrap();
    let mut new = old.clone();
    let ino = p.lookup(fs, "/grande").unwrap();
    for i in 0..40 {
        let (r, b) = (i * 6 + 1, pat(REC, 9000 + i as u64));
        new[r * REC..(r + 1) * REC].copy_from_slice(&b);
        p.write(fs, ino, (r * REC) as u64, &b).unwrap();
    }
    p.sync().unwrap();
    let free = p.space().0;
    let st = run(&mut p);
    for _ in 0..4 {
        p.sync().unwrap(); // fine della quarantena
    }
    let used = free as i64 - p.space().0 as i64;
    assert!(st.moved * BS as u64 > 8 << 20 && used < 1 << 20, "spostati {} blocchi, {used} byte in più", st.moved);
    assert!(p.read_file(fs, "/grande").unwrap() == new && p.read_file(snap, "/grande").unwrap() == old);
    clean(&mut p);
    // Tolto lo snapshot e poi il file, non resta traccia degli spostamenti.
    p.destroy(snap).unwrap();
    p.unlink(fs, "/grande").unwrap();
    p.sync().unwrap();
    clean(&mut p);
    assert!(p.debug_remap().len() < 20, "{}", p.debug_remap().len());
}

#[test]
fn nothing_to_do_on_an_ssd_or_a_full_disk() {
    let ssd = Shared::new(64 * 256);
    let mut p = Pool::format(vec![Box::new(ssd)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    scattered(&mut p, fs, 8);
    assert_eq!((p.has_slow(), run(&mut p).moved), (false, 0));
    let hdd = Hdd::new(64);
    let mut p = Pool::format(vec![hdd.dev()], b"s").unwrap();
    let fs = p.find("root").unwrap();
    let d = scattered(&mut p, fs, 8);
    let mut n = 0;
    while p.space().0 >= p.space().1 / 10 {
        p.write_file(fs, &format!("/pieno{n}"), &pat(1 << 20, n)).unwrap();
        p.sync().unwrap();
        n += 1;
    }
    assert_eq!((p.has_slow(), run(&mut p).moved), (true, 0));
    assert!(p.read_file(fs, "/grande").unwrap() == d);
}

#[test]
fn power_loss_at_every_write() {
    let base = Hdd::new(48);
    let mut p = Pool::format(vec![base.dev()], b"s").unwrap();
    let fs = p.find("root").unwrap();
    let d = scattered(&mut p, fs, 4);
    drop(p);
    let img = base.0 .0.borrow().crash_image(1);
    let start = |fail: Option<u64>| {
        let h = Hdd::new(1);
        *h.0 .0.borrow_mut() = img.crash_image(1);
        let mut p = Pool::mount(vec![Some(h.dev())], b"t").unwrap();
        h.0 .0.borrow_mut().writes = 0;
        h.0 .0.borrow_mut().fail_after = fail;
        let mut st = Defrag::default();
        while let Ok(false) = p.defrag_step(&mut st) {}
        (h, st)
    };
    let (h, st) = start(None);
    assert!(st.moved > 0);
    let n = { let b = h.0 .0.borrow(); b.writes + b.flushes };
    for k in 0..n {
        let (h, _) = start(Some(k));
        let after = Hdd::new(1);
        *after.0 .0.borrow_mut() = h.0 .0.borrow().crash_image(k * 7 + 3);
        let mut p = Pool::mount(vec![Some(after.dev())], b"t").unwrap();
        assert!(p.read_file(fs, "/grande").unwrap() == d, "scrittura {k} di {n}");
        clean(&mut p);
        run(&mut p);
        assert!(p.read_file(fs, "/grande").unwrap() == d);
    }
}
