//! File system: operazioni POSIX, persistenza, snapshot, cloni, reflink, deduplica,
//! cifratura, compressione, rollback, GC, verifica.

use kintsugi::*;

fn disk(mb: u64) -> Shared {
    Shared::new(mb * 256)
}

fn boxed(d: &Shared) -> Box<dyn BlockDevice> {
    Box::new(d.clone())
}

fn pat(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| ((i * 31 + seed as usize * 7) % 253) as u8).collect()
}

fn remount(d: &[&Shared]) -> Pool {
    Pool::mount(d.iter().map(|x| Some(boxed(x))).collect(), b"test").unwrap()
}

fn clean(p: &mut Pool) {
    let r = p.verify().unwrap();
    assert_eq!(r.free_but_used, 0, "{:?}", r);
    assert_eq!(r.leaked, 0, "{:?}", r);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
}

#[test]
fn posix_basics_and_persistence() {
    let d = disk(64);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.find("root").unwrap();
    p.mkdir(fs, "/docs").unwrap();
    p.mkdir_all(fs, "/a/b/c").unwrap();
    p.write_file(fs, "/docs/ciao.txt", b"ciao mondo").unwrap();
    let big = pat(300_000, 1);
    p.write_file(fs, "/a/b/c/big.bin", &big).unwrap();
    p.symlink(fs, "/link", "/docs/ciao.txt").unwrap();
    p.link(fs, "/docs/ciao.txt", "/hard").unwrap();
    p.set_xattr(fs, "/docs/ciao.txt", "user.colore", b"oro").unwrap();
    assert_eq!(p.mkdir(fs, "/docs"), Err(Error::Exists));
    assert_eq!(p.create(fs, "/nope/x"), Err(Error::NotFound));
    assert_eq!(p.rmdir(fs, "/a"), Err(Error::NotEmpty));
    assert_eq!(p.rename(fs, "/a", "/a/b/c/z"), Err(Error::Loop));
    p.sync().unwrap();
    drop(p);

    let mut p = remount(&[&d]);
    assert_eq!(p.read_file(fs, "/docs/ciao.txt").unwrap(), b"ciao mondo");
    assert_eq!(p.read_file(fs, "/a/b/c/big.bin").unwrap(), big);
    assert_eq!(p.readlink(fs, "/link").unwrap(), "/docs/ciao.txt");
    assert_eq!(p.read_file(fs, "/hard").unwrap(), b"ciao mondo");
    assert_eq!(p.get_xattr(fs, "/docs/ciao.txt", "user.colore").unwrap(), b"oro");
    let hi = p.lookup(fs, "/hard").unwrap();
    let st = p.stat(fs, hi).unwrap();
    assert_eq!(st.nlink, 2);
    let names: Vec<String> = p.readdir(fs, "/").unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["a", "docs", "hard", "link"]);

    // Scritture parziali, file sparsi, troncamento.
    let ino = p.lookup(fs, "/a/b/c/big.bin").unwrap();
    p.write(fs, ino, 70_000, b"XYZ").unwrap();
    p.write(fs, ino, 10_000_000, b"fine").unwrap();
    let r = p.read(fs, ino, 69_998, 7).unwrap();
    assert_eq!(&r[2..5], b"XYZ");
    assert_eq!(p.read(fs, ino, 5_000_000, 4).unwrap(), [0, 0, 0, 0]);
    assert_eq!(p.stat(fs, ino).unwrap().size, 10_000_004);
    p.truncate(fs, ino, 100).unwrap();
    assert_eq!(p.read_file(fs, "/a/b/c/big.bin").unwrap(), &big[..100]);
    p.rename(fs, "/a/b/c/big.bin", "/docs/ciao.txt").unwrap();
    assert_eq!(p.read_file(fs, "/hard").unwrap(), b"ciao mondo");
    assert_eq!(p.read_file(fs, "/docs/ciao.txt").unwrap(), &big[..100]);
    p.rename(fs, "/a/b", "/docs/b").unwrap();
    p.unlink(fs, "/hard").unwrap();
    p.rmdir(fs, "/docs/b/c").unwrap();
    clean(&mut p);
    drop(p);
    let mut p = remount(&[&d]);
    assert!(p.lookup(fs, "/docs/b").is_ok());
    assert_eq!(p.lookup(fs, "/a/b"), Err(Error::NotFound));
    clean(&mut p);
}

#[test]
fn many_files_and_space_returns() {
    let d = disk(128);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.find("root").unwrap();
    let (free0, _) = p.space();
    p.mkdir(fs, "/m").unwrap();
    for i in 0..3000 {
        p.write_file(fs, &format!("/m/f{i}"), &pat(100 + i % 5000, i as u8)).unwrap();
    }
    p.sync().unwrap();
    assert_eq!(p.readdir(fs, "/m").unwrap().len(), 3000);
    for i in (0..3000).step_by(7) {
        assert_eq!(p.read_file(fs, &format!("/m/f{i}")).unwrap(), pat(100 + i % 5000, i as u8));
    }
    clean(&mut p);
    for i in 0..3000 {
        p.unlink(fs, &format!("/m/f{i}")).unwrap();
    }
    p.rmdir(fs, "/m").unwrap();
    for _ in 0..4 {
        p.sync().unwrap();
    }
    let (free1, _) = p.space();
    // Tutto lo spazio torna libero (a parte qualche blocco di metadati e space map).
    assert!(free0 - free1 < 64 * 4096, "persi {} byte", free0 - free1);
    clean(&mut p);
}

#[test]
fn snapshots_clones_rollback_gc() {
    let d = disk(64);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.create_fs("casa", FsOpts::default()).unwrap();
    p.write_file(fs, "/a", &pat(200_000, 1)).unwrap();
    p.write_file(fs, "/b", b"versione 1").unwrap();
    p.sync().unwrap();
    let (f0, _) = p.space();
    let s1 = p.snapshot(fs, "lunedi").unwrap();
    let (f1, _) = p.space();
    assert!(f0 - f1 < 16 * 4096, "lo snapshot non deve copiare dati");
    p.write_file(fs, "/b", b"versione 2").unwrap();
    p.unlink(fs, "/a").unwrap();
    p.write_file(fs, "/c", b"nuovo").unwrap();
    assert_eq!(p.read_file(s1, "/b").unwrap(), b"versione 1");
    assert_eq!(p.read_file(s1, "/a").unwrap(), pat(200_000, 1));
    assert_eq!(p.write_file(s1, "/x", b"no"), Err(Error::ReadOnly));
    clean(&mut p);

    let c = p.clone_snapshot(s1, "prova").unwrap();
    p.write_file(c, "/b", b"nel clone").unwrap();
    assert_eq!(p.read_file(c, "/a").unwrap(), pat(200_000, 1));
    assert_eq!(p.read_file(fs, "/b").unwrap(), b"versione 2");
    assert_eq!(p.destroy(s1), Err(Error::Busy));
    clean(&mut p);

    p.rollback(fs, s1).unwrap();
    assert_eq!(p.read_file(fs, "/b").unwrap(), b"versione 1");
    assert_eq!(p.lookup(fs, "/c"), Err(Error::NotFound));
    clean(&mut p);

    p.destroy(c).unwrap();
    p.destroy(s1).unwrap();
    p.unlink(fs, "/a").unwrap();
    p.sync().unwrap();
    clean(&mut p);
    drop(p);
    let mut p = remount(&[&d]);
    assert_eq!(p.read_file(fs, "/b").unwrap(), b"versione 1");
    assert!(p.find("casa@lunedi").is_none());
    clean(&mut p);
}

#[test]
fn reflink_and_dedup() {
    let d = disk(64);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.create_fs("dd", FsOpts { props: Props { compress: false, dedup: true, copies: 1, parity: 0 }, ..Default::default() }).unwrap();
    let data = pat(1 << 20, 3);
    p.write_file(fs, "/orig", &data).unwrap();
    p.sync().unwrap();
    let (f0, _) = p.space();
    p.clone_file(fs, "/orig", "/copia").unwrap();
    p.sync().unwrap();
    let (f1, _) = p.space();
    assert!(f0 - f1 < 16 * 4096, "il reflink non copia: {} byte", f0 - f1);
    let ci = p.lookup(fs, "/copia").unwrap();
    p.write(fs, ci, 0, b"MODIFICA").unwrap();
    assert_eq!(&p.read_file(fs, "/orig").unwrap()[..8], &data[..8]);
    assert_eq!(&p.read_file(fs, "/copia").unwrap()[..8], b"MODIFICA");
    // Deduplica: stesso contenuto scritto da capo, nessun blocco nuovo.
    p.sync().unwrap();
    let (f2, _) = p.space();
    p.write_file(fs, "/terza", &data).unwrap();
    p.sync().unwrap();
    let (f3, _) = p.space();
    assert!(f2 - f3 < 16 * 4096, "deduplica: {} byte", f2 - f3);
    clean(&mut p);
    p.unlink(fs, "/orig").unwrap();
    p.unlink(fs, "/terza").unwrap();
    assert_eq!(&p.read_file(fs, "/copia").unwrap()[8..], &data[8..]);
    p.unlink(fs, "/copia").unwrap();
    for _ in 0..4 {
        p.sync().unwrap();
    }
    clean(&mut p);
    let (f4, _) = p.space();
    assert!(f4 >= f0 - 16 * 4096);
}

/// Un file solo con la deduplica, in un dataset che non la usa.
#[test]
fn share_one_file() {
    let d = disk(64);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.find("root").unwrap();
    // Dati che non si comprimono.
    let mut x = 7u64;
    let lib: Vec<u8> = (0..1 << 20).map(|_| { x = x.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1); (x >> 56) as u8 }).collect();
    let mut used = |p: &mut Pool, n: &str, share: bool, head: u8| {
        let (f0, _) = p.space();
        let i = p.create(fs, n).unwrap();
        if share {
            p.share(fs, i).unwrap();
        }
        // Come un'app: cose sue, poi la libreria comune a un multiplo di 64 KB.
        p.write(fs, i, 0, &pat(1000, head)).unwrap();
        for (k, c) in lib.chunks(100_000).enumerate() {
            p.write(fs, i, 65536 + k as u64 * 100_000, c).unwrap();
        }
        p.sync().unwrap();
        f0 - p.space().0
    };
    assert!(used(&mut p, "/a", true, 1) >= 1 << 20);
    assert!(used(&mut p, "/b", true, 2) < 40 * 4096, "la libreria non si riscrive");
    assert!(used(&mut p, "/c", false, 4) >= 1 << 20, "gli altri file no");
    p.unlink(fs, "/a").unwrap();
    p.sync().unwrap();
    assert_eq!(p.read_file(fs, "/b").unwrap()[65536..], lib[..]);
    clean(&mut p);
}

#[test]
fn compression_saves_space() {
    let d = disk(64);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.find("root").unwrap();
    p.sync().unwrap();
    let (f0, _) = p.space();
    let text = b"Kintsugi ripara la ceramica con l'oro; il file system ripara i dati. ".repeat(30_000);
    p.write_file(fs, "/testo", &text).unwrap();
    p.sync().unwrap();
    let (f1, _) = p.space();
    assert!((f0 - f1) * 5 < text.len() as u64, "compressione: {} su {}", f0 - f1, text.len());
    assert_eq!(p.read_file(fs, "/testo").unwrap(), text);
}

#[test]
fn encryption() {
    let d = disk(64);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let opts = FsOpts { passphrase: Some(b"parola segreta"), kdf: Some(kintsugi::argon2::Params { t: 1, m: 256, p: 1 }), ..Default::default() };
    let fs = p.create_fs("cassaforte", opts).unwrap();
    let secret = b"nome in codice: GIALLO-ORO-SEGRETISSIMO".repeat(100);
    p.write_file(fs, "/segreti-di-stato.txt", &secret).unwrap();
    let s = p.snapshot(fs, "s").unwrap();
    p.sync().unwrap();
    drop(p);
    // Nulla in chiaro sul disco: né contenuto né nomi.
    {
        let dev = d.0.borrow_mut();
        let mut img = dev.clone();
        let mut buf = vec![0u8; 256 * 64 * 4096];
        img.read(0, &mut buf).unwrap();
        let hay = &buf[..];
        assert!(!hay.windows(12).any(|w| w == b"GIALLO-ORO-S"));
        assert!(!hay.windows(13).any(|w| w == b"segreti-di-st"));
    }
    let mut p = remount(&[&d]);
    assert_eq!(p.read_file(fs, "/segreti-di-stato.txt"), Err(Error::Locked));
    assert!(p.is_locked(fs));
    assert_eq!(p.load_key(fs, b"sbagliata"), Err(Error::BadKey));
    assert!(p.is_locked(fs), "una chiave sbagliata non sblocca");
    // Lo scrub e la verifica dello spazio funzionano anche senza chiave.
    let r = p.scrub().unwrap();
    assert_eq!(r.lost, 0);
    p.load_key(fs, b"parola segreta").unwrap();
    assert!(!p.is_locked(fs));
    assert_eq!(p.read_file(fs, "/segreti-di-stato.txt").unwrap(), secret);
    p.change_key(fs, b"parola segreta", b"nuova").unwrap();
    p.sync().unwrap();
    drop(p);
    let mut p = remount(&[&d]);
    assert_eq!(p.load_key(fs, b"parola segreta"), Err(Error::BadKey));
    p.load_key(fs, b"nuova").unwrap();
    p.load_key(s, b"nuova").unwrap();
    assert_eq!(p.read_file(s, "/segreti-di-stato.txt").unwrap(), secret);
    clean(&mut p);
}

#[test]
fn send_receive_incremental() {
    let a = disk(64);
    let b = disk(64);
    let mut pa = Pool::format(vec![boxed(&a)], b"a").unwrap();
    let mut pb = Pool::format(vec![boxed(&b)], b"b").unwrap();
    let fs = pa.create_fs("foto", FsOpts::default()).unwrap();
    for i in 0..200 {
        pa.write_file(fs, &format!("/img{i}"), &pat(5000 + i * 100, i as u8)).unwrap();
    }
    let s1 = pa.snapshot(fs, "v1").unwrap();
    let full = kintsugi::send::send(&mut pa, None, s1).unwrap();
    let r1 = kintsugi::send::receive(&mut pb, "copia", &full).unwrap();
    let cb = pb.find("copia").unwrap();
    assert_eq!(pb.read_file(r1, "/img150").unwrap(), pat(20000, 150));
    for i in 0..5 {
        pa.write_file(fs, &format!("/img{i}"), b"modificata").unwrap();
    }
    pa.unlink(fs, "/img199").unwrap();
    pa.mkdir(fs, "/nuova").unwrap();
    let s2 = pa.snapshot(fs, "v2").unwrap();
    let inc = kintsugi::send::send(&mut pa, Some(s1), s2).unwrap();
    assert!(inc.len() * 10 < full.len(), "incrementale {} vs completo {}", inc.len(), full.len());
    kintsugi::send::receive(&mut pb, "copia", &inc).unwrap();
    assert_eq!(pb.read_file(cb, "/img3").unwrap(), b"modificata");
    assert_eq!(pb.lookup(cb, "/img199"), Err(Error::NotFound));
    assert!(pb.lookup(cb, "/nuova").is_ok());
    assert_eq!(pb.read_file(cb, "/img100").unwrap(), pat(15000, 100));
    // Flusso alterato: rifiutato.
    let mut bad = inc.clone();
    bad[100] ^= 1;
    assert_eq!(kintsugi::send::receive(&mut pb, "copia", &bad), Err(Error::Corrupt));
    clean(&mut pb);
}
