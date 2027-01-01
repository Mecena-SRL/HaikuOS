//! Il pool rovinato visto da File (`relitto`).
use haiku_disks::relitto::{Relitto, NOME};
use haiku_vol::{Error, Fs};
use kintsugi::argon2::Params;
use kintsugi::{BlockDevice, FsOpts, Pool, Shared, BS};

const KDF: Option<Params> = Some(Params { t: 1, m: 8, p: 1 });

fn dev(d: &Shared) -> Vec<Option<Box<dyn BlockDevice>>> {
    vec![Some(Box::new(d.clone()))]
}
fn names(r: &mut Relitto, dir: &str) -> Vec<String> {
    r.list(dir).unwrap().into_iter().map(|e| e.name).collect()
}

#[test]
fn case_chiuse_buchi_e_piu_volumi() {
    let d = Shared::new(4096);
    let mut p = Pool::format(vec![Box::new(d.clone())], b"s").unwrap();
    let fs = p.find("root").unwrap();
    p.mkdir_all(fs, "/Users/ivan").unwrap();
    p.mkdir_all(fs, "/Users/anna").unwrap();
    p.seal(fs, "/Users/ivan", b"di ivan", KDF).unwrap();
    p.write_file(fs, "/Users/ivan/nota", b"ciao").unwrap();
    let mut x = 7u32;
    let big: Vec<u8> = (0..300_000).map(|_| { x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (x >> 24) as u8 }).collect();
    p.write_file(fs, "/grande", &big).unwrap();
    p.symlink(fs, "/link", "/grande").unwrap();
    p.sync().unwrap();
    drop(p);
    let mut r = Relitto::open(dev(&d), None, b"r").unwrap();
    assert_eq!(r.info().unwrap().label, NOME);
    assert_eq!(names(&mut r, "/"), ["Users", "grande"], "un volume solo sta in cima, i collegamenti no");
    assert_eq!(r.chiuse(), ["ivan"]);
    assert!(matches!(r.list("/Users/ivan"), Err(Error::Unsupported(_))));
    assert!(!r.apri("ivan", "no") && r.apri("ivan", "di ivan") && r.chiuse().is_empty());
    let mut b = [0; 10];
    assert_eq!(r.read("/Users/ivan/nota", 0, &mut b), Ok(4));
    assert_eq!(&b[..4], b"ciao");
    let mut all = vec![0; big.len()];
    assert_eq!(r.read("/grande", 0, &mut all), Ok(big.len()));
    assert!(all == big && r.buchi() == 0);
    assert!(r.write("/x", b"").is_err() && r.mkdir("/x").is_err() && r.remove("/grande").is_err());
    drop(r);

    // Un pezzo di /grande perso: esce lo stesso, e si sa.
    let mut disk = d.clone();
    let mut raw = vec![0; 4096 * BS];
    disk.read(0, &mut raw).unwrap();
    let mid = &big[131_072..131_072 + 64];
    let at = raw.windows(64).position(|w| w == mid).expect("dato in chiaro");
    disk.write((at / BS) as u64, &[9; BS]).unwrap();
    let mut r = Relitto::open(dev(&d), None, b"r").unwrap();
    assert_eq!(r.read("/grande", 0, &mut all), Ok(big.len()));
    assert!(all != big && all[..131_072] == big[..131_072] && all[131_072..196_608].iter().all(|x| *x == 0) && all[196_608..] == big[196_608..]);
    r.read("/grande", 131_072, &mut b).unwrap();
    assert_eq!((r.buchi(), r.di_buchi()), (1, vec!["/grande".to_string()]));
    r.read("/grande", 131_072, &mut b).unwrap();
    assert_eq!(r.buchi(), 0, "si dice una volta sola");
    drop(r);

    // Due volumi: ognuno la sua cartella; quello con una password sua resta fuori.
    let mut p = Pool::mount(dev(&d), b"m").unwrap();
    let foto = p.create_fs("foto", FsOpts::default()).unwrap();
    p.write_file(foto, "/a", b"1").unwrap();
    p.create_fs("chiuso", FsOpts { passphrase: Some(b"x"), kdf: KDF, ..Default::default() }).unwrap();
    p.sync().unwrap();
    drop(p);
    let mut r = Relitto::open(dev(&d), None, b"r").unwrap();
    let mut top = names(&mut r, "/");
    top.sort();
    assert_eq!(top, ["foto", "root"]);
    assert_eq!(names(&mut r, "/foto"), ["a"]);
    assert_eq!(r.read("/foto/a", 0, &mut b), Ok(1));
    assert_eq!(r.list("/niente"), Err(Error::NotFound));
    assert_eq!(r.read("/foto", 0, &mut b), Err(Error::IsDir));
}
