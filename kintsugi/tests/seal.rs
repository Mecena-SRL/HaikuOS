//! Volumi sigillati: impronta uguale ovunque, niente si cambia, niente di contraffatto si legge.

use kintsugi::acl::{Ace, Who};
use kintsugi::send::{receive, send};
use kintsugi::*;

/// Al posto di Ed25519: basta che dipenda da tutta l'impronta e da una chiave.
fn sign(sum: &[u8; 32]) -> Vec<u8> {
    blake3::keyed(&[7; 32], sum).to_vec()
}
fn good(sum: &[u8; 32], sig: &[u8]) -> bool {
    sig == sign(sum)
}

fn pool(disks: usize, seed: &[u8]) -> (Vec<Shared>, Pool) {
    let d: Vec<Shared> = (0..disks).map(|_| Shared::from(MemDev::new(16 * 256))).collect();
    let p = Pool::format(d.iter().map(|d| Box::new(d.clone()) as Box<dyn BlockDevice>).collect(), seed).unwrap();
    (d, p)
}
fn mount(d: &[Shared]) -> Pool {
    Pool::mount(d.iter().map(|d| Some(Box::new(d.clone()) as Box<dyn BlockDevice>)).collect(), b"m").unwrap()
}
fn noise(n: usize) -> Vec<u8> {
    let mut x = 9u32;
    (0..n).map(|i| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); if i % 9 < 4 { 0 } else { (x >> 24) as u8 } }).collect()
}

const FILES: [(&str, usize); 6] = [("/Kernel/kernel.bin", 200_000), ("/Kernel/vuoto", 0), ("/Firmware/a/uno.bin", 65536), ("/Firmware/a/due.bin", 65537), ("/versione", 12), ("/èàù/nota.txt", 3000)];

fn fill(p: &mut Pool, fs: DsId, back: bool) {
    let mut l: Vec<_> = FILES.into();
    if back {
        l.reverse();
    }
    for (path, n) in l {
        p.mkdir_all(fs, path.rsplit_once('/').unwrap().0).unwrap();
        p.write_file(fs, path, &noise(n)).unwrap();
    }
    p.symlink(fs, "/attuale", "/Kernel/kernel.bin").unwrap();
    p.set_xattr(fs, "/versione", "user.build", b"124").unwrap();
}

#[test]
fn the_digest_depends_only_on_the_content() {
    let (_d, mut a) = pool(1, b"uno");
    let fa = a.create_fs("System", FsOpts::default()).unwrap();
    fill(&mut a, fa, false);
    let sum = a.seal_digest(fa).unwrap();
    // Altri dischi, altra protezione, altro ordine, altre date, un file riscritto e uno nato e sparito.
    let (_d, mut b) = pool(4, b"due");
    b.set_time(77);
    b.create_fs("altro", FsOpts::default()).unwrap();
    let fb = b.create_fs("Nome", FsOpts { props: Props { compress: false, dedup: true, copies: 1, parity: 2 }, ..Default::default() }).unwrap();
    b.write_file(fb, "/versione", b"x").unwrap();
    fill(&mut b, fb, true);
    b.write_file(fb, "/via", b"x").unwrap();
    b.unlink(fb, "/via").unwrap();
    assert_eq!(b.seal_digest(fb).unwrap(), sum);
    // Qualunque cambiamento vero la cambia.
    let mut seen = vec![sum];
    let mut step = |p: &mut Pool, what: &str| {
        let s = p.seal_digest(fa).unwrap();
        assert!(!seen.contains(&s), "{what}");
        seen.push(s);
    };
    let ino = a.lookup(fa, "/Kernel/kernel.bin").unwrap();
    a.write(fa, ino, 131_073, b"!").unwrap();
    step(&mut a, "un byte");
    a.truncate(fa, ino, 200_001).unwrap();
    step(&mut a, "uno zero in fondo");
    a.chmod(fa, "/versione", 0o600, 0, 0).unwrap();
    step(&mut a, "permessi");
    a.chmod(fa, "/versione", 0o600, 5, 0).unwrap();
    step(&mut a, "proprietario");
    a.set_xattr(fa, "/versione", "user.build", b"125").unwrap();
    step(&mut a, "attributo");
    a.set_acl(fa, "/Firmware", &[Ace::new(false, Who::Everyone, acl::WRITE)]).unwrap();
    step(&mut a, "regole");
    a.rename(fa, "/èàù", "/eau").unwrap();
    step(&mut a, "nome");
    a.mkdir(fa, "/vuota").unwrap();
    step(&mut a, "cartella vuota");
    a.set_nocase(fa, true).unwrap();
    step(&mut a, "maiuscole");
}

#[test]
fn a_sealed_volume_only_reads_and_only_when_checked() {
    let (d, mut p) = pool(3, b"s");
    let fs = p.create_fs("System", FsOpts::default()).unwrap();
    fill(&mut p, fs, false);
    p.mkdir(fs, "/vuota").unwrap();
    let sum = p.seal_digest(fs).unwrap();
    // Una firma non buona non lascia traccia.
    assert_eq!(p.seal_volume(fs, b"no", &good), Err(Error::BadSeal));
    p.write_file(fs, "/prova", b"x").unwrap();
    p.unlink(fs, "/prova").unwrap();
    assert_eq!(p.seal_volume(fs, &sign(&sum), &good), Ok(sum));
    assert!(p.seal_checked(fs));
    assert_eq!(p.read_file(fs, "/Kernel/kernel.bin").unwrap(), noise(200_000));

    let ro = |r: Result<(), Error>| assert_eq!(r, Err(Error::ReadOnly));
    let ino = p.lookup(fs, "/versione").unwrap();
    ro(p.write(fs, ino, 0, b"x").map(drop));
    ro(p.truncate(fs, ino, 1));
    ro(p.write_file(fs, "/nuovo", b"x").map(drop));
    ro(p.write_file(fs, "/versione", b"x").map(drop));
    ro(p.mkdir(fs, "/n").map(drop));
    ro(p.symlink(fs, "/n", "/x").map(drop));
    ro(p.link(fs, "/versione", "/n"));
    ro(p.unlink(fs, "/versione"));
    ro(p.rmdir(fs, "/vuota"));
    ro(p.rename(fs, "/versione", "/n"));
    ro(p.clone_file(fs, "/versione", "/n").map(drop));
    ro(p.chmod(fs, "/versione", 0, 0, 0));
    ro(p.set_xattr(fs, "/versione", "user.a", b""));
    ro(p.remove_xattr(fs, "/versione", "user.build"));
    ro(p.set_acl(fs, "/", &[Ace::new(false, Who::Everyone, acl::WRITE)]));
    ro(p.set_nocase(fs, true).map(drop));
    ro(p.seal(fs, "/vuota", b"x", None));
    ro(p.seal_volume(fs, &sign(&sum), &good).map(drop));
    p.sync().unwrap();
    drop(p);

    // Rimontato, resta chiuso finché la firma non è controllata.
    let mut p = mount(&d);
    let fs = p.find("System").unwrap();
    assert!(p.info(fs).unwrap().sealed && !p.seal_checked(fs));
    assert_eq!(p.read_file(fs, "/versione"), Err(Error::BadSeal));
    assert_eq!(p.readdir(fs, "/"), Err(Error::BadSeal));
    assert_eq!(p.stat(fs, 1), Err(Error::BadSeal));
    assert_eq!(p.read(fs, 3, 0, 1), Err(Error::BadSeal));
    assert_eq!(p.check_seal(fs, &|_, _| false), Err(Error::BadSeal));
    assert_eq!(p.readdir(fs, "/"), Err(Error::BadSeal));
    assert_eq!(p.check_seal(fs, &good), Ok(sum));
    for (path, n) in FILES {
        assert_eq!(p.read_file(fs, path).unwrap(), noise(n));
    }
    let k = p.lookup(fs, "/Kernel/kernel.bin").unwrap();
    assert_eq!(p.read(fs, k, 65_000, 70_000).unwrap(), noise(200_000)[65_000..135_000]);
    assert_eq!(p.readlink(fs, "/attuale").unwrap(), "/Kernel/kernel.bin");
    // La manutenzione continua: protezione, limiti, verifica, snapshot, un disco che sparisce.
    p.set_protection(fs, 1, 1).unwrap();
    p.set_limits(fs, 8 << 20, 0).unwrap();
    let snap = p.snapshot(fs, "s").unwrap();
    assert_eq!(p.read_file(snap, "/versione"), Err(Error::BadSeal));
    assert_eq!(p.check_seal(snap, &good), Ok(sum));
    assert_eq!(p.read_file(snap, "/versione").unwrap(), noise(12));
    let c = p.clone_snapshot(snap, "copia").unwrap();
    assert_eq!(p.check_seal(c, &good), Ok(sum));
    assert_eq!(p.write_file(c, "/n", b"x"), Err(Error::ReadOnly));
    let r = p.verify().unwrap();
    assert!(r.errors.is_empty() && r.leaked == 0 && r.free_but_used == 0, "{r:?}");
    p.sync().unwrap();
    drop(p);
    let mut p = Pool::mount(vec![Some(Box::new(d[0].clone())), None, Some(Box::new(d[2].clone()))], b"m").unwrap();
    assert_eq!(p.check_seal(fs, &good), Ok(sum));
    assert_eq!(p.read_file(fs, "/Kernel/kernel.bin").unwrap(), noise(200_000));
}

#[test]
fn a_volume_changes_name() {
    let (d, mut p) = pool(1, b"nome");
    let a = p.create_fs("a", FsOpts::default()).unwrap();
    p.create_fs("b", FsOpts::default()).unwrap();
    p.write_file(a, "/x", b"x").unwrap();
    assert_eq!(p.rename_fs(a, "b"), Err(Error::Exists));
    assert_eq!(p.rename_fs(a, "c@d"), Err(Error::BadName));
    p.rename_fs(a, "c").unwrap();
    drop(p);
    let mut p = mount(&d);
    assert!(p.find("a").is_none());
    let c = p.find("c").unwrap();
    assert_eq!(p.read_file(c, "/x").unwrap(), b"x");
    p.snapshot(c, "s").unwrap();
    assert_eq!(p.rename_fs(c, "e"), Err(Error::Busy));
}

#[test]
fn what_cannot_be_sealed() {
    let (_d, mut p) = pool(1, b"n");
    let kdf = argon2::Params { t: 1, m: 8, p: 1 };
    let e = p.create_fs("e", FsOpts { passphrase: Some(b"x"), kdf: Some(kdf), ..Default::default() }).unwrap();
    assert_eq!(p.seal_digest(e), Err(Error::Invalid));
    let v = p.create_fs("v", FsOpts::default()).unwrap();
    p.mkdir(v, "/c").unwrap();
    p.seal(v, "/c", b"x", Some(kdf)).unwrap();
    assert_eq!(p.seal_digest(v), Err(Error::Invalid));
}

/// Chi ha il disco in mano può rifare tutte le impronte del pool, ma non la firma. Qui si parte da un flusso
/// valido, se ne cambia un byte (o un pezzo) e si rifà l'impronta in coda: o il volume non si apre, o ogni
/// file che si legge è quello vero.
#[test]
fn a_forged_volume_never_shows_false_content() {
    let (_d, mut p) = pool(1, b"f");
    let fs = p.create_fs("System", FsOpts::default()).unwrap();
    fill(&mut p, fs, false);
    let sum = p.seal_digest(fs).unwrap();
    p.seal_volume(fs, &sign(&sum), &good).unwrap();
    let snap = p.snapshot(fs, "s").unwrap();
    let whole = send(&mut p, None, snap).unwrap();
    let (_d, mut q) = pool(1, b"q");
    let s = receive(&mut q, "System", &whole).unwrap();
    let r = q.find("System").unwrap();
    assert_eq!((q.check_seal(r, &good), q.check_seal(s, &good)), (Ok(sum), Ok(sum)));
    assert_eq!(q.write_file(r, "/n", b"x"), Err(Error::ReadOnly));

    let body = whole.len() - 32;
    let (mut refused, mut opened, mut blocked) = (0, 0, 0);
    let mut x = 5u64;
    let mut rnd = |n: usize| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (x >> 33) as usize % n };
    for i in 0..1500 {
        let mut f = whole[..body].to_vec();
        // Metà dei colpi fra le voci piccole (nomi, inode, elenco), dove c'è più da imbrogliare.
        let at = if i % 2 == 0 { rnd(body) } else { [rnd(4000), body - 1 - rnd(4000)][i / 2 % 2] };
        f[at] ^= 1 << rnd(8);
        let h = blake3::hash(&f);
        f.extend(h);
        let (_d, mut q) = pool(1, b"q");
        let Ok(_) = receive(&mut q, "System", &f) else { refused += 1; continue };
        let r = q.find("System").unwrap();
        if !q.info(r).unwrap().sealed || q.check_seal(r, &good).is_err() {
            assert!(!q.seal_checked(r));
            refused += 1;
            continue;
        }
        opened += 1;
        let mut names = Vec::new();
        let mut todo = vec![String::from("/")];
        while let Some(dir) = todo.pop() {
            for e in q.readdir(r, &dir).unwrap() {
                let path = format!("{}/{}", dir.trim_end_matches('/'), e.name);
                if e.ftype == FileType::Dir { todo.push(path) } else { names.push(path) }
            }
        }
        names.sort();
        let mut want: Vec<String> = FILES.iter().map(|f| f.0.into()).collect();
        want.push("/attuale".into());
        want.sort();
        assert_eq!(names, want);
        for (path, n) in FILES {
            match q.read_file(r, path) {
                Ok(b) => assert!(b == noise(n), "byte {at}: {path} falso"),
                Err(_) => blocked += 1,
            }
        }
    }
    println!("{refused} rifiutati, {opened} aperti, {blocked} letture bloccate");
    assert!(refused > 100 && opened > 300 && blocked > 300);
}

#[test]
fn a_new_version_takes_the_place_in_one_step() {
    let old = vec![1u8; 100_000];
    let new = vec![2u8; 120_000];
    let (mut olds, mut news) = (0, 0);
    for cut in 0.. {
        let (d, mut p) = pool(1, b"r");
        let build = |p: &mut Pool, name: &str, b: &[u8]| -> Result<DsId, Error> {
            let fs = p.create_fs(name, FsOpts::default())?;
            p.write_file(fs, "/kernel", b)?;
            let sum = p.seal_digest(fs)?;
            p.seal_volume(fs, &sign(&sum), &good)?;
            Ok(fs)
        };
        let a = build(&mut p, "System", &old).unwrap();
        d[0].0.borrow_mut().fail_after = Some(cut);
        let done = build(&mut p, "System.nuovo", &new).and_then(|b| p.replace_fs(b, a));
        drop(p);
        let img = Shared::from(d[0].0.borrow().crash_image(cut + 1));
        let mut p = mount(&[img]);
        let s = p.find("System").expect("c'è sempre un sistema");
        p.check_seal(s, &good).unwrap();
        let got = p.read_file(s, "/kernel").unwrap();
        assert!(got == old || got == new);
        if done.is_ok() {
            assert!(got == new && p.find("System.nuovo").is_none());
            break;
        }
        if got == old { olds += 1 } else { news += 1 }
        let r = p.verify().unwrap();
        assert!(r.errors.is_empty() && r.free_but_used == 0, "taglio {cut}: {r:?}");
    }
    assert!(olds > 3, "{olds} {news}");
}
