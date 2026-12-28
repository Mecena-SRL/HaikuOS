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

/// Regole di accesso: la prima che corrisponde vince, le proprie prima delle ereditate; valgono per ciò che
/// c'è già, per i file nuovi e per quelli spostati; sopravvivono a rimontaggio, snapshot e invio.
#[test]
fn access_rules_inherit_and_persist() {
    use kintsugi::acl::*;
    let d = disk(64);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.find("root").unwrap();
    p.mkdir_all(fs, "/casa/conti/2025").unwrap();
    p.write_file(fs, "/casa/conti/2025/a.txt", b"a").unwrap();
    p.write_file(fs, "/casa/b.txt", b"b").unwrap();
    let (anna, luca) = (Subject { uid: Some(1000), groups: &[1] }, Subject { uid: Some(1001), groups: &[1, 50] });
    let guest = Subject { uid: None, groups: &[] };
    assert_eq!(p.rights(fs, "/casa/conti/2025/a.txt", &anna).unwrap(), Rights::default());

    // Anna tutto, il gruppo 50 legge, gli altri niente.
    let own = [Ace::new(true, Who::User(1000), ALL), Ace::new(true, Who::Group(50), ALL_READ), Ace::new(false, Who::Everyone, ALL)];
    p.set_acl(fs, "/casa/conti", &own).unwrap();
    clean(&mut p);
    let f = "/casa/conti/2025/a.txt";
    assert_eq!(p.rights(fs, f, &anna).unwrap(), Rights { allow: ALL, deny: 0 });
    assert_eq!(p.rights(fs, f, &luca).unwrap(), Rights { allow: ALL_READ, deny: ALL & !ALL_READ });
    assert_eq!(p.rights(fs, f, &guest), Err(Error::Denied));
    assert_eq!(p.rights(fs, "/casa/conti/manca", &guest), Err(Error::Denied), "non si scopre cosa manca");
    assert_eq!(p.rights(fs, "/casa/b.txt", &guest).unwrap(), Rights::default());
    assert!(p.acl(fs, f).unwrap().iter().all(|a| a.inherited));

    // I nuovi ereditano; le regole proprie vengono prima; quelle ereditate non si passano a mano.
    p.mkdir(fs, "/casa/conti/nuova").unwrap();
    p.write_file(fs, "/casa/conti/nuova/c.txt", b"c").unwrap();
    p.clone_file(fs, "/casa/b.txt", "/casa/conti/nuova/copia").unwrap();
    assert_eq!(p.rights(fs, "/casa/conti/nuova/copia", &luca).unwrap().deny & WRITE, WRITE);
    p.set_acl(fs, "/casa/conti/nuova/c.txt", &[Ace::new(true, Who::User(1001), WRITE)]).unwrap();
    assert_eq!(p.rights(fs, "/casa/conti/nuova/c.txt", &luca).unwrap().allow, ALL_READ | WRITE);
    let l = p.acl(fs, "/casa/conti/nuova/c.txt").unwrap();
    p.set_acl(fs, "/casa/conti/nuova/c.txt", &l).unwrap();
    assert_eq!(p.acl(fs, "/casa/conti/nuova/c.txt").unwrap(), l);

    // Un file spostato dentro prende le regole, uno spostato fuori le lascia (non le sue).
    p.mkdir(fs, "/fuori").unwrap();
    p.write_file(fs, "/fuori/x", b"x").unwrap();
    p.rename(fs, "/fuori", "/casa/conti/fuori").unwrap();
    assert_eq!(p.rights(fs, "/casa/conti/fuori/x", &luca).unwrap().deny & WRITE, WRITE);
    p.rename(fs, "/casa/conti/fuori/x", "/x").unwrap();
    assert!(p.acl(fs, "/x").unwrap().is_empty());
    p.rename(fs, "/casa/conti/nuova/c.txt", "/c.txt").unwrap();
    assert_eq!(p.acl(fs, "/c.txt").unwrap(), [Ace::new(true, Who::User(1001), WRITE)]);
    p.rename(fs, "/c.txt", "/casa/conti/c.txt").unwrap();
    assert_eq!(p.acl(fs, "/casa/conti/c.txt").unwrap(), l);
    // Un file spostato prima e poi regolato guarda la cartella dove sta adesso, non quella dove è nato.
    p.set_acl(fs, "/x", &[]).unwrap();
    assert!(p.acl(fs, "/x").unwrap().is_empty());
    clean(&mut p);

    // Snapshot, invio e rimontaggio le portano con sé; chmod non le tocca.
    p.chmod(fs, "/casa/conti", 0o700, 5, 6).unwrap();
    let s = p.snapshot(fs, "s").unwrap();
    let st = kintsugi::send::send(&mut p, None, s).unwrap();
    let r = kintsugi::send::receive(&mut p, "copia", &st).unwrap();
    assert_eq!(p.rights(r, f, &guest), Err(Error::Denied));
    p.sync().unwrap();
    drop(p);
    let mut p = remount(&[&d]);
    assert_eq!(p.rights(fs, f, &guest), Err(Error::Denied));
    let ino = p.lookup(fs, "/casa/conti").unwrap();
    let x = p.stat(fs, ino).unwrap();
    assert_eq!((x.mode, x.uid, x.gid, x.acl), (0o700, 5, 6, true));

    // Senza regole tutto torna come prima, anche sotto; i limiti rifiutano senza cambiare niente.
    assert_eq!(p.set_acl(fs, "/casa/conti", &[own[0]; OWN_MAX + 1]), Err(Error::TooBig));
    assert_eq!(p.set_acl(s, "/casa/conti", &[]), Err(Error::ReadOnly));
    p.set_acl(fs, "/casa/conti", &[]).unwrap();
    assert_eq!(p.rights(fs, f, &guest).unwrap(), Rights::default());
    assert_eq!(p.acl(fs, "/casa/conti/c.txt").unwrap(), [Ace::new(true, Who::User(1001), WRITE)]);
    p.unlink(fs, "/casa/conti/c.txt").unwrap();
    p.set_acl(fs, "/", &own).unwrap();
    assert_eq!(p.rights(fs, "/casa/b.txt", &guest), Err(Error::Denied));
    clean(&mut p);
}

#[test]
fn names_that_ignore_case() {
    let d = disk(64);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.create_fs("v", FsOpts { nocase: true, ..Default::default() }).unwrap();
    p.mkdir_all(fs, "/Foto/Città").unwrap();
    p.write_file(fs, "/Foto/Città/Mare.JPG", b"uno").unwrap();
    // Si apre comunque lo si scriva, anche con l'accento staccato, e resta scritto com'era.
    assert_eq!(p.read_file(fs, "/FOTO/citta\u{300}/mare.jpg").unwrap(), b"uno");
    assert_eq!(p.create(fs, "/foto/CITTÀ/MARE.jpg"), Err(Error::Exists));
    assert_eq!(p.mkdir(fs, "/foto"), Err(Error::Exists));
    p.write_file(fs, "/foto/città/MARE.jpg", b"due").unwrap();
    let names = |p: &mut Pool, fs, d: &str| p.readdir(fs, d).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
    assert_eq!(names(&mut p, fs, "/foto/città"), ["Mare.JPG"]);
    // Cambiare solo le maiuscole è una rinomina vera.
    p.rename(fs, "/foto/città/mare.jpg", "/foto/città/MARE.jpg").unwrap();
    p.rename(fs, "/foto", "/FOTO").unwrap();
    assert_eq!(names(&mut p, fs, "/foto/città"), ["MARE.jpg"]);
    assert_eq!(names(&mut p, fs, "/"), ["FOTO"]);
    assert_eq!(p.rename(fs, "/foto", "/Foto/città/x"), Err(Error::Loop));
    clean(&mut p);
    p.sync().unwrap();
    drop(p);
    let mut p = Pool::mount(vec![Some(boxed(&d))], b"m").unwrap();
    assert!(p.info(fs).unwrap().nocase);
    assert_eq!(p.read_file(fs, "/foto/CITTÀ/mare.JPG").unwrap(), b"due");
    p.unlink(fs, "/foto/città/Mare.jpg").unwrap();
    assert!(names(&mut p, fs, "/foto/città").is_empty());
    clean(&mut p);
}

#[test]
fn a_volume_starts_and_stops_ignoring_case() {
    use kintsugi::send::{receive, send};
    let (d, d2) = (disk(64), disk(64));
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.create_fs("v", FsOpts::default()).unwrap();
    p.mkdir_all(fs, "/Lavoro/Conti").unwrap();
    for i in 0..500 {
        p.write_file(fs, &format!("/Lavoro/Conti/File{i}"), &[i as u8]).unwrap();
    }
    p.write_file(fs, "/Lavoro/a", b"1").unwrap();
    p.write_file(fs, "/Lavoro/A", b"2").unwrap();
    p.mkdir(fs, "/Segreti").unwrap();
    p.seal(fs, "/Segreti", b"pw", Some(argon2::Params { t: 1, m: 64, p: 1 })).unwrap();
    p.write_file(fs, "/Segreti/Diario", b"caro").unwrap();
    // Due nomi che si scontrerebbero: lo dice e non cambia niente.
    let c = p.set_nocase(fs, true).unwrap().unwrap();
    assert_eq!((c.dir.as_str(), c.a.to_lowercase(), c.b.to_lowercase()), ("/Lavoro", "a".into(), "a".into()));
    assert!(!p.info(fs).unwrap().nocase);
    assert_eq!(p.read_file(fs, "/Lavoro/A").unwrap(), b"2");
    clean(&mut p);
    let s1 = p.snapshot(fs, "prima").unwrap();
    p.unlink(fs, "/Lavoro/A").unwrap();
    // Una cassaforte chiusa non si può convertire.
    p.lock(fs, "/Segreti").unwrap();
    assert_eq!(p.set_nocase(fs, true), Err(Error::Locked));
    p.unlock(fs, "/Segreti", b"pw").unwrap();
    assert_eq!(p.set_nocase(fs, true).unwrap(), None);
    clean(&mut p);
    assert_eq!(p.read_file(fs, "/lavoro/CONTI/file77").unwrap(), [77]);
    assert_eq!(p.read_file(fs, "/segreti/DIARIO").unwrap(), b"caro");
    assert_eq!(p.create(fs, "/segreti/diario"), Err(Error::Exists));
    p.rename(fs, "/segreti/diario", "/segreti/DIARIO").unwrap();
    assert_eq!(p.readdir(fs, "/segreti").unwrap()[0].name, "DIARIO");
    let s2 = p.snapshot(fs, "dopo").unwrap();
    // Lo snapshot di prima distingue ancora, e un clone fa come il suo snapshot.
    assert_eq!(p.read_file(s1, "/Lavoro/A").unwrap(), b"2");
    assert_eq!(p.lookup(s1, "/lavoro"), Err(Error::NotFound));
    let c = p.clone_snapshot(s2, "c").unwrap();
    assert_eq!(p.read_file(c, "/LAVORO/A").unwrap(), b"1");
    // Riapertura.
    p.sync().unwrap();
    drop(p);
    let mut p = Pool::mount(vec![Some(boxed(&d))], b"m").unwrap();
    assert_eq!(p.read_file(fs, "/LAVORO/a").unwrap(), b"1");
    assert_eq!(p.read_file(fs, "/segreti/diario"), Err(Error::Locked));
    clean(&mut p);
    // Invio: prima lo snapshot che distingue, poi la differenza che non distingue più.
    p.unlock(s1, "/Segreti", b"pw").unwrap();
    let (full, inc) = (send(&mut p, None, s1).unwrap(), send(&mut p, Some(s1), s2).unwrap());
    let mut q = Pool::format(vec![boxed(&d2)], b"altro").unwrap();
    receive(&mut q, "r", &full).unwrap();
    let r = q.find("r").unwrap();
    assert_eq!(q.lookup(r, "/lavoro"), Err(Error::NotFound));
    receive(&mut q, "r", &inc).unwrap();
    assert!(q.info(r).unwrap().nocase);
    assert_eq!(q.read_file(r, "/lavoro/conti/FILE499").unwrap(), [499u32 as u8]);
    clean(&mut q);
    // Tornare indietro: con lo snapshot, o togliendo la scelta.
    p.unlock(fs, "/segreti", b"pw").unwrap();
    assert_eq!(p.set_nocase(fs, false).unwrap(), None);
    assert_eq!(p.lookup(fs, "/lavoro"), Err(Error::NotFound));
    assert_eq!(p.read_file(fs, "/Segreti/DIARIO").unwrap(), b"caro");
    clean(&mut p);
    p.rollback(fs, s2).unwrap();
    assert_eq!(p.read_file(fs, "/lavoro/a").unwrap(), b"1");
    clean(&mut p);
    p.rollback(fs, s1).unwrap();
    assert_eq!(p.read_file(fs, "/Lavoro/A").unwrap(), b"2");
    clean(&mut p);
}

/// La chiusura prepara i nodi di tutti i volumi su più core, ma i posti si danno in fila: il disco che ne
/// esce è identico, byte per byte, a quello scritto da un core solo.
#[test]
fn parallel_commit_writes_the_same_disk() {
    let image = |threads: usize| {
        let d = Shared::new(64 * 256);
        let mut p = Pool::format(vec![Box::new(d.clone())], b"uguali").unwrap();
        p.set_executor(Box::new(kintsugi::par::Threads::new(threads)));
        let kdf = Some(kintsugi::argon2::Params { t: 1, m: 64, p: 1 });
        let v: Vec<DsId> = (0..4).map(|i| p.create_fs(&format!("v{i}"), FsOpts { passphrase: (i % 2 == 1).then_some(&b"chiave"[..]), kdf, ..Default::default() }).unwrap()).collect();
        for round in 0..3usize {
            for i in 0..1200 {
                p.write_file(v[i % 4], &format!("/f{}", i * 7 % 900), format!("{round} {i} ").repeat(1 + i % 60).as_bytes()).unwrap();
            }
            p.write_file(v[round], "/grande", &(0..300_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 11) as u8).collect::<Vec<u8>>()).unwrap();
            p.sync().unwrap();
        }
        let r = p.verify().unwrap();
        assert!(r.errors.is_empty() && r.free_but_used == 0 && r.leaked == 0, "{r:?}");
        drop(p);
        let mut out = vec![0; 64 << 20];
        d.clone().read(0, &mut out).unwrap();
        out
    };
    assert!(image(1) == image(4));
}

/// Zstd solo se acceso: di serie i record restano LZ, che i sistemi vecchi leggono; acceso, occupano meno e si
/// rileggono anche dopo il riavvio, misti a quelli di prima.
#[test]
fn zstd_solo_se_acceso() {
    let d = disk(64);
    let mut p = Pool::format(vec![boxed(&d)], b"seme").unwrap();
    let fs = p.find("root").unwrap();
    let testo: Vec<u8> = (0..20_000).flat_map(|i| format!("riga {i}: un documento qualunque, con parole che tornano\n").into_bytes()).collect();
    let usati = |p: &mut Pool, nome: &str| {
        let prima = p.space().0;
        p.write_file(fs, nome, &testo).unwrap();
        p.sync().unwrap();
        p.space().0.abs_diff(prima)
    };
    let lz = usati(&mut p, "/lz");
    p.set_zstd(true);
    let zstd = usati(&mut p, "/zstd");
    assert!(zstd * 3 < lz * 2, "zstd {zstd}, lz {lz}");
    drop(p);
    let mut p = remount(&[&d]);
    for nome in ["/lz", "/zstd"] {
        assert_eq!(p.read_file(fs, nome).unwrap(), testo);
    }
    clean(&mut p);
}
