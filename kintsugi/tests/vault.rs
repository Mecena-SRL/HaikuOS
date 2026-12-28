//! Cassaforti: cartelle e file cifrati con una passphrase propria, dentro un volume.

use kintsugi::argon2::Params;
use kintsugi::*;

const KDF: Option<Params> = Some(Params { t: 1, m: 256, p: 1 });

fn boxed(d: &Shared) -> Box<dyn BlockDevice> {
    Box::new(d.clone())
}

fn on_disk(d: &Shared, needle: &[u8]) -> bool {
    let mut buf = vec![0u8; 64 * 256 * 4096];
    d.0.borrow_mut().clone().read(0, &mut buf).unwrap();
    buf.windows(needle.len()).any(|w| w == needle)
}

fn clean(p: &mut Pool) {
    let r = p.verify().unwrap();
    assert!(r.free_but_used == 0 && r.leaked == 0 && r.errors.is_empty(), "{:?}", r);
}

#[test]
fn folder_vault() {
    let d = Shared::new(64 * 256);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.find("root").unwrap();
    let big = b"DIARIO-SEGRETO-".repeat(9000); // più record
    p.mkdir(fs, "/privato").unwrap();
    p.write_file(fs, "/fuori.txt", b"pubblico").unwrap();
    p.mkdir(fs, "/aperto").unwrap();
    p.write_file(fs, "/aperto/diario-2025.txt", &b"QUADERNO-APERTO-".repeat(9000)).unwrap(); // controllo
    p.seal(fs, "/privato", b"chiave", KDF).unwrap();
    p.mkdir(fs, "/privato/anni").unwrap();
    p.write_file(fs, "/privato/anni/diario-2026.txt", &big).unwrap();
    p.write_file(fs, "/privato/nota-breve.txt", b"PIN-BANCOMAT-1234").unwrap(); // inline
    p.clone_file(fs, "/privato/nota-breve.txt", "/privato/copia.txt").unwrap();
    assert_eq!(p.clone_file(fs, "/privato/nota-breve.txt", "/copia.txt"), Err(Error::Invalid));
    assert_eq!(p.rename(fs, "/fuori.txt", "/privato/fuori.txt"), Err(Error::Invalid));
    assert_eq!(p.rename(fs, "/privato/nota-breve.txt", "/nota.txt"), Err(Error::Invalid));
    p.rename(fs, "/privato/nota-breve.txt", "/privato/anni/nota.txt").unwrap();
    p.sync().unwrap();
    drop(p);
    // Il volume non è cifrato, eppure nella cassaforte né contenuti né nomi sono in chiaro.
    for s in [&b"DIARIO-SEGR"[..], b"PIN-BANCOMAT", b"diario-2026", b"copia.txt"] {
        assert!(!on_disk(&d, s), "{}", String::from_utf8_lossy(s));
    }
    assert!(on_disk(&d, b"diario-2025") && on_disk(&d, b"QUADERNO-APE"), "fuori dalla cassaforte è in chiaro");
    let mut p = Pool::mount(vec![Some(boxed(&d))], b"seed").unwrap();
    assert_eq!(p.read_file(fs, "/fuori.txt").unwrap(), b"pubblico");
    assert_eq!(p.readdir(fs, "/privato"), Err(Error::Locked));
    assert_eq!(p.read_file(fs, "/privato/copia.txt"), Err(Error::Locked));
    assert_eq!(p.create(fs, "/privato/nuovo"), Err(Error::Locked));
    assert_eq!(p.unlock(fs, "/privato", b"sbagliata"), Err(Error::BadKey));
    p.unlock(fs, "/privato", b"chiave").unwrap();
    let names: Vec<String> = p.readdir(fs, "/privato").unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["anni", "copia.txt"]);
    assert_eq!(p.read_file(fs, "/privato/anni/diario-2026.txt").unwrap(), big);
    assert_eq!(p.read_file(fs, "/privato/anni/nota.txt").unwrap(), b"PIN-BANCOMAT-1234");
    assert_eq!(p.read_file(fs, "/privato/copia.txt").unwrap(), b"PIN-BANCOMAT-1234");
    p.unlink(fs, "/privato/copia.txt").unwrap();
    clean(&mut p);
    p.lock(fs, "/privato").unwrap();
    assert_eq!(p.read_file(fs, "/privato/anni/nota.txt"), Err(Error::Locked));
}

#[test]
fn file_vault_and_raw_backup() {
    let (a, b) = (Shared::new(64 * 256), Shared::new(64 * 256));
    let mut p = Pool::format(vec![boxed(&a)], b"a").unwrap();
    let fs = p.create_fs("casa", FsOpts::default()).unwrap();
    let doc = b"contratto riservato ".repeat(5000);
    p.write_file(fs, "/contratto.txt", &doc).unwrap();
    p.seal(fs, "/contratto.txt", b"firma", KDF).unwrap();
    assert_eq!(p.read_file(fs, "/contratto.txt").unwrap(), doc);
    p.lock(fs, "/contratto.txt").unwrap();
    assert_eq!(p.read_file(fs, "/contratto.txt"), Err(Error::Locked));
    // Il backup viaggia cifrato: chi lo riceve legge solo con la passphrase.
    let s = p.snapshot(fs, "s1").unwrap();
    let mut q = Pool::format(vec![boxed(&b)], b"b").unwrap();
    let r = kintsugi::send::receive(&mut q, "copia", &kintsugi::send::send(&mut p, None, s).unwrap()).unwrap();
    let c = q.find("copia").unwrap();
    assert_eq!(q.read_file(c, "/contratto.txt"), Err(Error::Locked));
    q.unlock(r, "/contratto.txt", b"firma").unwrap();
    assert_eq!(q.read_file(r, "/contratto.txt").unwrap(), doc);
    clean(&mut q);
}

/// Chiudere un file su un pool pieno: o riesce, o il file resta com'era, anche dopo un riavvio.
#[test]
fn sealing_a_file_on_a_full_pool_never_loses_it() {
    let mut refused = 0;
    for spare in (0..36u8).step_by(3) {
        let d = Shared::new(16 * 256);
        let mut p = Pool::format(vec![boxed(&d)], b"a").unwrap();
        let fs = p.create_fs("casa", FsOpts { props: Props { compress: false, ..Props::default() }, ..Default::default() }).unwrap();
        let doc: Vec<u8> = (0..2_000_000u32).map(|i| (i ^ i >> 8) as u8).collect();
        p.write_file(fs, "/doc", &doc).unwrap();
        for i in 0..spare {
            p.write_file(fs, &format!("/v{i}"), &vec![i; 250_000]).unwrap();
        }
        p.sync().unwrap();
        for i in 0..200 {
            if p.write_file(fs, &format!("/pieno{i}"), &vec![7; 250_000]).is_err() {
                break;
            }
        }
        for i in 0..spare {
            p.unlink(fs, &format!("/v{i}")).unwrap();
        }
        let r = p.seal(fs, "/doc", b"x", KDF);
        assert!(matches!(r, Ok(()) | Err(Error::NoSpace)), "{spare}: {r:?}");
        println!("{spare}: {r:?}");
        refused += r.is_err() as u32;
        assert!(p.read_file(fs, "/doc").unwrap() == doc, "{spare}: {r:?}");
        p.sync().unwrap();
        drop(p);
        let mut p = Pool::mount(vec![Some(boxed(&d))], b"s").unwrap();
        if r.is_ok() {
            p.unlock(fs, "/doc", b"x").unwrap();
        }
        assert!(p.read_file(fs, "/doc").unwrap() == doc, "{spare}: {r:?}");
        clean(&mut p);
    }
    assert!((1..12).contains(&refused), "{refused}");
}

#[test]
fn vault_recovery_key_and_new_password() {
    let d = Shared::new(64 * 256);
    let mut p = Pool::format(vec![boxed(&d)], b"seed").unwrap();
    let fs = p.find("root").unwrap();
    p.mkdir(fs, "/casa").unwrap();
    p.seal(fs, "/casa", b"vecchia", KDF).unwrap();
    p.write_file(fs, "/casa/nota", b"segreto").unwrap();
    assert_eq!(p.rekey_vault(fs, "/casa", 2, b"x"), Err(Error::Invalid), "posti senza buchi");
    assert_eq!((p.vault_slots(fs, "/casa"), p.vault_slots(fs, "/")), (Ok(1), Err(Error::Invalid)));
    p.rekey_vault(fs, "/casa", 1, b"RECUPERO").unwrap();
    assert_eq!(p.vault_slots(fs, "/casa"), Ok(2));
    p.lock(fs, "/casa").unwrap();
    assert_eq!(p.rekey_vault(fs, "/casa", 0, b"x"), Err(Error::Locked), "serve la cassaforte aperta");
    // Password dimenticata: si apre con la chiave di recupero e si sceglie una password nuova.
    p.unlock(fs, "/casa", b"RECUPERO").unwrap();
    p.rekey_vault(fs, "/casa", 0, b"nuova").unwrap();
    p.sync().unwrap();
    drop(p);
    let mut p = Pool::mount(vec![Some(boxed(&d))], b"seed").unwrap();
    assert_eq!(p.unlock(fs, "/casa", b"vecchia"), Err(Error::BadKey));
    for k in [&b"nuova"[..], b"RECUPERO"] {
        p.unlock(fs, "/casa", k).unwrap();
        assert_eq!(p.read_file(fs, "/casa/nota").unwrap(), b"segreto");
        p.lock(fs, "/casa").unwrap();
    }
    clean(&mut p);
}
