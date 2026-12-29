//! Letture e scritture mandate insieme ai dischi (`BlockDevice::read_many`, `write_many`).

use kintsugi::dev::{BlockDevice, DevError, BS};
use kintsugi::*;
use std::cell::Cell;
use std::rc::Rc;

/// Disco che conta i gruppi e, dopo un certo numero di blocchi scritti, non scrive più (ma si legge).
#[derive(Clone)]
struct Disk {
    disk: Shared,
    left: Rc<Cell<u64>>,
    /// Gruppi di letture, comandi nel più grande, gruppi di scritture, comandi nel più grande.
    seen: Rc<Cell<[usize; 4]>>,
}
impl Disk {
    fn new(blocks: u64) -> Disk {
        Disk { disk: Shared::new(blocks), left: Rc::new(Cell::new(u64::MAX)), seen: Rc::default() }
    }
    fn note(&self, at: usize, n: usize) {
        let mut s = self.seen.get();
        (s[at], s[at + 1]) = (s[at] + 1, s[at + 1].max(n));
        self.seen.set(s);
    }
}
impl BlockDevice for Disk {
    fn blocks(&self) -> u64 {
        self.disk.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        self.disk.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        let left = self.left.get().checked_sub((buf.len() / BS) as u64);
        self.left.set(left.unwrap_or(0));
        left.ok_or(DevError)?;
        self.disk.write(lba, buf)
    }
    fn read_many(&mut self, r: &mut [(u64, Vec<u8>)]) -> Vec<bool> {
        self.note(0, r.len());
        r.iter_mut().map(|(lba, b)| self.read(*lba, b).is_ok()).collect()
    }
    fn write_many(&mut self, w: &[(u64, &[u8])]) -> Vec<bool> {
        self.note(2, w.len());
        let mut v: Vec<_> = w.iter().map(|w| w.0..w.0 + (w.1.len() / BS) as u64).collect();
        v.sort_by_key(|r| r.start);
        assert!(v.windows(2).all(|w| w[0].end <= w[1].start), "tratti sovrapposti");
        w.iter().map(|(lba, b)| self.write(*lba, b).is_ok()).collect()
    }
    fn flush(&mut self) -> Result<(), DevError> {
        if self.left.get() == 0 { Err(DevError) } else { self.disk.flush() }
    }
}

fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = 88172645463325252u64 ^ seed.wrapping_mul(0x9e3779b97f4a7c15);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}
fn boxed(d: &[Disk]) -> Vec<Box<dyn BlockDevice>> {
    d.iter().map(|d| Box::new(d.clone()) as Box<dyn BlockDevice>).collect()
}
fn mount(d: &[Disk]) -> Pool {
    Pool::mount(boxed(d).into_iter().map(Some).collect(), b"m").unwrap()
}

#[test]
fn commands_leave_together() {
    let d = [Disk::new(64 * 256)];
    let mut p = Pool::format(boxed(&d), b"f").unwrap();
    let fs = p.find("root").unwrap();
    let data = noise(16 << 20, 1);
    let w = d[0].disk.0.borrow().writes;
    p.write_file(fs, "/f", &data).unwrap();
    p.sync().unwrap();
    let w = d[0].disk.0.borrow().writes - w;
    // 256 record da 64 KB: in fila sul disco, quindi in pezzi da 1 MB.
    assert!(w < 60, "{w} scritture");
    // Un file riscritto a pezzi sta sparso: la lettura chiede i pezzi tutti insieme.
    let f = p_ino(&mut p, fs);
    for i in (0..256).step_by(3) {
        p.write(fs, f, i * 65536, &noise(65536, 100 + i)).unwrap();
        p.sync().unwrap();
    }
    drop(p);
    let mut p = mount(&d);
    d[0].seen.set([0; 4]);
    let f = p_ino(&mut p, fs);
    let got = p.read(fs, f, 0, data.len()).unwrap();
    assert!((0..256).all(|i| got[i * 65536..][..65536] == if i % 3 == 0 { noise(65536, 100 + i as u64) } else { data[i * 65536..][..65536].to_vec() }));
    let s = d[0].seen.get();
    assert!(s[1] > 100, "{s:?}");
}
fn p_ino(p: &mut Pool, fs: DsId) -> Ino {
    p.lookup(fs, "/f").unwrap()
}

/// Un disco smette di scrivere in un punto qualunque del gruppo: ciò che il salvataggio dà per fatto si legge,
/// anche dopo un riavvio e anche senza copie; ciò che non dà per fatto si può salvare di nuovo.
#[test]
fn a_disk_dies_inside_a_group() {
    for (copies, parity, n) in [(1, 0, 1), (1, 0, 2), (2, 0, 2), (1, 1, 3)] {
        for cut in 1..90u64 {
            let what = format!("copie {copies} parità {parity} dischi {n} taglio {cut}");
            let d: Vec<Disk> = (0..n).map(|_| Disk::new(16 * 256)).collect();
            let mut p = Pool::format(boxed(&d), b"f").unwrap();
            let fs = p.create_fs("dati", FsOpts { props: Props { copies, parity, ..Props::default() }, ..FsOpts::default() }).unwrap();
            p.write_file(fs, "/prima", &noise(100_000, 7)).unwrap();
            p.sync().unwrap();
            d[0].left.set(cut);
            for i in 0..12 {
                p.write_file(fs, &format!("/f{i}"), &noise(5000 + i * 3000, i as u64)).unwrap();
            }
            let check = |p: &mut Pool, when: &str| {
                assert_eq!(p.read_file(fs, "/prima").unwrap(), noise(100_000, 7), "{what}, {when}");
                for i in 0..12 {
                    assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), noise(5000 + i * 3000, i as u64), "{what}, {when}, file {i}");
                }
            };
            let r = p.sync();
            check(&mut p, "subito");
            if r.is_err() {
                // Con più dischi: qualcosa stava solo nella cache di quello uscito, e chi salva lo deve sapere.
                assert!(copies == 1 && parity == 0, "{what}: {r:?}");
                if n == 1 {
                    d[0].left.set(u64::MAX); // il cavo torna a posto: niente si è perso
                }
                p.sync().unwrap_or_else(|e| panic!("{what}: {e:?} dopo {r:?}"));
                check(&mut p, "di nuovo");
            }
            if n == 1 {
                d[0].left.set(u64::MAX); // `verify` scrive
            }
            let v = p.verify().unwrap();
            assert!(v.errors.is_empty() && v.free_but_used == 0 && v.leaked == 0, "{what}: {v:?}");
            drop(p);
            d[0].left.set(u64::MAX);
            check(&mut mount(&d), "riavviato");
        }
    }
}
