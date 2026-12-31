//! Pool tutto cifrato (`velo`, `cifra`): acceso e spento sul posto, a sistema in uso, con cadute di corrente in ogni
//! momento; password e chiave di recupero; dischi che entrano, mancano, tornano.
use kintsugi::argon2::Params;
use kintsugi::dev::DevError;
use kintsugi::velo::{hint, veiled, SlotKind::*};
use kintsugi::*;
use std::cell::Cell;
use std::rc::Rc;

/// Poco costo: qui non si prova Argon2.
const KDF: Params = Params { t: 1, m: 8, p: 1 };
const MARK: &[u8] = b"SEGRETO IN CHIARO";

fn boxed(d: &Shared) -> Box<dyn BlockDevice> {
    Box::new(d.clone())
}
fn all(d: &[Shared]) -> Vec<Option<Box<dyn BlockDevice>>> {
    d.iter().map(|d| Some(boxed(d))).collect()
}
fn disks(n: usize, mb: u64) -> Vec<Shared> {
    (0..n).map(|_| Shared::new(mb * 256)).collect()
}
fn props(copies: u8, parity: u8) -> FsOpts<'static> {
    FsOpts { props: Props { compress: false, dedup: false, copies, parity }, ..Default::default() }
}
/// Un segno in chiaro in ogni settore.
fn text(n: usize, seed: u64) -> Vec<u8> {
    let mut v: Vec<u8> = (0..n).map(|i| (i as u64 * 31 + seed * 7) as u8).collect();
    v.chunks_mut(512).filter(|c| c.len() >= MARK.len()).for_each(|c| c[..MARK.len()].copy_from_slice(MARK));
    v
}
fn raw(d: &Shared) -> Vec<u8> {
    let mut d = d.clone();
    let mut b = vec![0; d.blocks() as usize * BS];
    d.read(0, &mut b).unwrap();
    b
}
fn seen(d: &Shared, what: &[u8]) -> usize {
    raw(d).chunks(512).filter(|c| c.windows(what.len()).any(|w| w == what)).count()
}
fn clean(p: &mut Pool) {
    let r = p.verify().unwrap();
    assert!(r.errors.is_empty() && r.free_but_used == 0 && r.leaked == 0, "{r:?}");
    let s = p.scrub().unwrap();
    assert_eq!((s.lost, s.repaired), (0, 0), "{s:?}");
}
/// Come fa il sistema con un disco tornato: si rimette in pari, poi si raccoglie la sua vecchia mappa.
fn catch_up(p: &mut Pool) {
    if p.behind() {
        p.start_pass().unwrap();
        while p.pass_step(100).unwrap().is_none() {}
        assert!(p.may_leak());
        p.gc().unwrap();
    }
}
fn err(r: Result<Pool, Error>) -> Error {
    match r {
        Err(e) => e,
        Ok(_) => panic!("si è aperto"),
    }
}

#[test]
fn a_full_pool_is_covered_in_place_and_back() {
    let d = disks(1, 24);
    let mut p = Pool::format(vec![boxed(&d[0])], b"s").unwrap();
    let fs = p.create_fs("Nome-del-volume", props(1, 0)).unwrap();
    for i in 0..30 {
        p.write_file(fs, &format!("/f{i}"), &text(300_000, i)).unwrap();
    }
    p.sync().unwrap();
    p.snapshot(fs, "prima").unwrap();
    // File cancellati: il loro testo resta nello spazio libero.
    for i in 20..30 {
        p.write_file(fs, &format!("/f{i}"), &text(200_000, 100 + i)).unwrap();
        p.unlink(fs, &format!("/f{}", i - 10)).unwrap();
    }
    p.set_autotrim(false);
    p.sync().unwrap();
    assert!(seen(&d[0], MARK) > 10_000 && seen(&d[0], b"Nome-del-volume") > 0);
    assert!(p.cover().is_none() && p.cover_step(64).unwrap().is_none());
    p.encrypt(&[(Password, b"apriti"), (Recovery, b"scorta")], KDF, b"caso", b"it").unwrap();
    let c = p.cover().unwrap();
    assert!(c.on && c.done == 0 && c.total == 24 * 256);
    // Si lavora mentre il disco si copre.
    let mut i = 0;
    while p.cover_step(100).unwrap().is_some() {
        p.write_file(fs, &format!("/durante{}", i % 7), &text(90_000, i)).unwrap();
        p.read_file(fs, "/f3").unwrap();
        if i % 3 == 0 {
            p.save().unwrap();
        }
        i += 1;
    }
    assert!(i > 40);
    p.sync().unwrap();
    let c = p.cover().unwrap();
    assert!(c.on && c.done == c.total);
    assert_eq!((seen(&d[0], MARK), seen(&d[0], b"Nome-del-volume")), (0, 0));
    let check = |p: &mut Pool| {
        for k in 0..10 {
            assert_eq!(p.read_file(fs, &format!("/f{k}")).unwrap(), text(300_000, k));
        }
        let s = p.snapshots_of(fs)[0];
        for k in 0..30 {
            assert_eq!(p.read_file(s, &format!("/f{k}")).unwrap(), text(300_000, k));
        }
        assert_eq!(p.read_file(fs, &format!("/durante{}", (i - 1) % 7)).unwrap(), text(90_000, i - 1));
    };
    check(&mut p);
    clean(&mut p);
    drop(p);
    assert!(veiled(&mut d[0].clone()) && part::has_pool(&mut d[0].clone()));
    assert_eq!(hint(&mut d[0].clone()).unwrap()[..3], *b"it\0");
    assert_eq!(err(Pool::mount(all(&d), b"t")), Error::Locked);
    assert_eq!(err(Pool::peek(all(&d), b"t")), Error::Locked);
    assert_eq!(err(Pool::mount_locked(all(&d), b"t", b"sbagliata")), Error::BadKey);
    check(&mut Pool::mount_locked(all(&d), b"t", b"scorta").unwrap());
    let mut p = Pool::mount_locked(all(&d), b"t", b"apriti").unwrap();
    p.decrypt().unwrap();
    p.cover_finish().unwrap();
    assert!(p.cover().is_none() && !veiled(&mut d[0].clone()));
    check(&mut p);
    drop(p);
    let mut p = Pool::mount(all(&d), b"t").unwrap();
    check(&mut p);
    clean(&mut p);
}

#[test]
fn a_new_password_shuts_out_the_old_one() {
    let d = disks(3, 8);
    let mut p = Pool::format(d.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("dati", props(2, 0)).unwrap();
    p.write_file(fs, "/a", &text(90_000, 1)).unwrap();
    p.encrypt(&[(Password, b"vecchia"), (Recovery, b"scorta")], KDF, b"caso", b"").unwrap();
    p.cover_finish().unwrap();
    drop(p);
    // Cambia mentre il terzo disco non c'è.
    let mut p = Pool::mount_locked(vec![Some(boxed(&d[0])), Some(boxed(&d[1])), None], b"t", b"vecchia").unwrap();
    assert_eq!(p.missing(), [2]);
    p.encrypt(&[(Password, b"nuova")], KDF, b"caso", b"").unwrap();
    assert!(p.cover_opens(b"nuova") && p.cover_opens(b"scorta") && !p.cover_opens(b"vecchia"));
    drop(p);
    assert_eq!(err(Pool::mount_locked(all(&d), b"t", b"vecchia")), Error::BadKey);
    let mut p = Pool::mount_locked(all(&d), b"t", b"nuova").unwrap();
    assert!(p.missing().is_empty());
    catch_up(&mut p);
    clean(&mut p);
    drop(p);
    // Il disco tornato ha preso la password nuova: da solo non si apre più con quella vecchia.
    for one in &d {
        assert_ne!(Pool::mount_locked(vec![Some(boxed(one))], b"t", b"vecchia").err(), None);
    }
}

#[test]
fn disks_that_come_and_go() {
    let d = disks(3, 12);
    let mut p = Pool::format(d[..2].iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("dati", props(2, 0)).unwrap();
    for i in 0..10 {
        p.write_file(fs, &format!("/a{i}"), &text(90_000, i)).unwrap();
    }
    p.sync().unwrap();
    drop(p);
    // Il secondo disco manca quando si accende la cifratura: torna in chiaro e si copre anche lui.
    let mut p = Pool::mount(vec![Some(boxed(&d[0])), None], b"t").unwrap();
    p.encrypt(&[(Password, b"x")], KDF, b"caso", b"").unwrap();
    p.cover_finish().unwrap();
    p.write_file(fs, "/dopo", &text(90_000, 50)).unwrap();
    p.sync().unwrap();
    drop(p);
    let mut p = Pool::mount_locked(all(&d[..2]), b"t", b"x").unwrap();
    assert!(p.missing().is_empty());
    let c = p.cover().unwrap();
    assert!(c.done < c.total);
    catch_up(&mut p);
    p.cover_finish().unwrap();
    // Uno nuovo, che prima stava in un altro pool cifrato.
    let mut q = Pool::format(vec![boxed(&d[2])], b"altro").unwrap();
    q.encrypt(&[(Password, b"y")], KDF, b"caso2", b"").unwrap();
    q.cover_finish().unwrap();
    drop(q);
    let i = p.add_device(boxed(&d[2])).unwrap();
    assert_eq!(p.cover().unwrap(), Cover { on: true, done: 3 * 12 * 256, total: 3 * 12 * 256 });
    p.write_file(fs, "/tre", &text(400_000, 60)).unwrap();
    p.sync().unwrap();
    assert_eq!(i, 2);
    clean(&mut p);
    for d in &d {
        assert_eq!(seen(d, MARK), 0);
    }
    // Uno si rompe: il posto lo prende un disco nuovo, cifrato da subito.
    d[1].0.borrow_mut().failed = true;
    let new = Shared::new(12 * 256);
    p.replace_device(1, boxed(&new)).unwrap();
    assert_eq!(seen(&new, MARK), 0);
    assert!(veiled(&mut new.clone()));
    drop(p);
    let set = [d[0].clone(), new, d[2].clone()];
    assert_eq!(err(Pool::mount(all(&set), b"t")), Error::Locked);
    let mut p = Pool::mount_locked(all(&set), b"t", b"x").unwrap();
    for i in 0..10 {
        assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), text(90_000, i));
    }
    clean(&mut p);
    // Si scopre mentre uno manca: quando torna, ancora cifrato, vale come mancante finché non si dà la password.
    drop(p);
    let mut p = Pool::mount_locked(vec![Some(boxed(&set[0])), Some(boxed(&set[1])), None], b"t", b"x").unwrap();
    p.decrypt().unwrap();
    p.cover_finish().unwrap();
    drop(p);
    let mut p = Pool::mount(all(&set), b"t").unwrap();
    assert_eq!(p.missing(), [2]);
    for i in 0..10 {
        assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), text(90_000, i));
    }
    drop(p);
    let mut p = Pool::mount_locked(all(&set), b"t", b"x").unwrap();
    assert!(p.missing().is_empty());
    catch_up(&mut p);
    p.cover_finish().unwrap();
    clean(&mut p);
    drop(p);
    assert!(set.iter().all(|d| !veiled(&mut d.clone())));
    assert!(Pool::mount(all(&set), b"t").unwrap().missing().is_empty());
}

#[test]
fn a_disk_of_another_pool_does_not_get_in_the_way() {
    let (a, b) = (disks(1, 8), disks(1, 8));
    let make = |d: &Shared, name: &str, pass: &[u8]| {
        let mut p = Pool::format(vec![boxed(d)], name.as_bytes()).unwrap();
        p.create_fs(name, props(1, 0)).unwrap();
        p.sync().unwrap();
        p.encrypt(&[(Password, pass)], KDF, name.as_bytes(), b"").unwrap();
        p.cover_finish().unwrap();
        for _ in 0..3 {
            p.encrypt(&[(Password, pass)], KDF, name.as_bytes(), b"").unwrap();
        }
    };
    make(&a[0], "uno", b"1");
    make(&b[0], "due", b"2");
    let both = || vec![Some(boxed(&a[0])), Some(boxed(&b[0]))];
    assert!(Pool::mount_locked(both(), b"t", b"1").unwrap().find("uno").is_some());
    assert!(Pool::mount_locked(both(), b"t", b"2").unwrap().find("due").is_some());
    assert_eq!(err(Pool::mount_locked(both(), b"t", b"3")), Error::BadKey);
}

#[test]
fn a_lying_header_opens_nothing() {
    let d = disks(1, 8);
    let mut p = Pool::format(vec![boxed(&d[0])], b"s").unwrap();
    p.encrypt(&[(Password, b"x")], KDF, b"caso", b"").unwrap();
    p.cover_finish().unwrap();
    drop(p);
    // Una copia rovinata: ce ne sono altre.
    d[0].0.borrow_mut().corrupt(10, 100);
    d[0].0.borrow_mut().corrupt(11, 100);
    drop(Pool::mount_locked(all(&d), b"t", b"x").unwrap());
    // Il taglio spostato da chi ha in mano il disco, con un'impronta giusta: la firma non torna.
    let size = 8 * 256;
    for a in [10, 11, size - 12, size - 11] {
        let mut b = vec![0; BS];
        d[0].clone().read(a, &mut b).unwrap();
        if &b[..5] != b"KVELO" {
            continue;
        }
        b[8 + 16 + 24 + 1] ^= 1;
        let h = blake3::hash(&b[..BS - 32]);
        b[BS - 32..].copy_from_slice(&h);
        d[0].clone().write(a, &b).unwrap();
    }
    d[0].clone().flush().unwrap();
    assert!(Pool::mount_locked(all(&d), b"t", b"x").is_err());
}

/// La corrente di tutti i dischi: finisce insieme dopo un certo numero di scritture e barriere.
#[derive(Clone)]
struct Mains(Shared, Rc<Cell<u64>>);
impl Mains {
    fn tick(&self) -> Result<(), DevError> {
        let n = self.1.get();
        self.1.set(n.saturating_sub(1));
        if n == 0 { Err(DevError) } else { Ok(()) }
    }
}
impl BlockDevice for Mains {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, b: &mut [u8]) -> Result<(), DevError> {
        if self.1.get() == 0 { Err(DevError) } else { self.0.read(lba, b) }
    }
    fn write(&mut self, lba: u64, b: &[u8]) -> Result<(), DevError> {
        // L'ultima scrittura resta nella cache: può arrivare intera, a metà o per niente.
        let last = self.1.get() == 1;
        self.tick()?;
        self.0.write(lba, b)?;
        if last { Err(DevError) } else { Ok(()) }
    }
    fn flush(&mut self) -> Result<(), DevError> {
        self.tick()?;
        self.0.flush()
    }
}

/// Senza corrente in ogni momento possibile, mentre si copre o si scopre e intanto si scrive.
fn power_cuts(n: usize, copies: u8, on: bool, step: u64) {
    let base = disks(n, 3);
    let mut p = Pool::format(base.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("dati", props(copies, 0)).unwrap();
    for i in 0..8 {
        p.write_file(fs, &format!("/a{i}"), &text(70_000, i)).unwrap();
    }
    p.sync().unwrap();
    if !on {
        p.encrypt(&[(Password, b"x")], KDF, b"caso", b"").unwrap();
        p.cover_finish().unwrap();
        p.sync().unwrap();
    }
    drop(p);
    let (mut cut, mut ends) = (1, 0);
    while ends < 3 {
        let d: Vec<Shared> = base.iter().map(|d| Shared::from(d.0.borrow().crash_image(1))).collect();
        let left = Rc::new(Cell::new(u64::MAX));
        let devs = d.iter().map(|d| Some(Box::new(Mains(d.clone(), left.clone())) as Box<dyn BlockDevice>)).collect();
        let mut p = Pool::mount_locked(devs, b"t", b"x").unwrap();
        left.set(cut);
        let mut saved = Vec::new();
        let r = (|| -> Result<(), Error> {
            if on {
                p.encrypt(&[(Password, b"x")], KDF, b"caso", b"")?;
            } else {
                p.decrypt()?;
            }
            let mut i = 0;
            while p.cover_step(150)?.is_some() {
                p.write_file(fs, &format!("/b{}", i % 4), &text(20_000, 100 + i))?;
                if i % 2 == 0 { p.sync()? } else { let _ = p.save()?; }
                saved.push(i);
                i += 1;
            }
            Ok(())
        })();
        drop(p);
        ends += r.is_ok() as u32;
        left.set(u64::MAX);
        let img: Vec<Shared> = d.iter().enumerate().map(|(k, d)| Shared::from(d.0.borrow().crash_image(cut * 7 + k as u64))).collect();
        let mut p = Pool::mount_locked(all(&img), b"t", b"x").unwrap_or_else(|e| panic!("taglio {cut}: {e:?}"));
        for i in 0..8 {
            assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), text(70_000, i), "taglio {cut}");
        }
        // Di ogni nome vale l'ultimo salvato, o quello che si stava salvando.
        for name in 0..4 {
            let got = p.read_file(fs, &format!("/b{name}")).ok();
            let next = saved.len() as u64;
            let last = saved.iter().rev().find(|&&i| i % 4 == name).map(|&i| text(20_000, 100 + i));
            assert!(got == last || (next % 4 == name && got == Some(text(20_000, 100 + next))), "taglio {cut}, /b{name}");
        }
        catch_up(&mut p);
        p.set_autotrim(false);
        p.cover_finish().unwrap_or_else(|e| panic!("taglio {cut}: {e:?}"));
        clean(&mut p);
        let covered = p.cover().is_some();
        if covered {
            for d in &img {
                assert_eq!(seen(d, MARK), 0, "taglio {cut}");
            }
        }
        // Se si stava già cifrando si finisce da soli; uno spegnimento cominciato pure.
        assert!(covered == on || (cut < 12 && r.is_err()), "taglio {cut}");
        cut += step;
    }
    assert!(cut > 100, "solo {cut}");
}

#[test]
fn power_can_go_while_covering() {
    power_cuts(1, 1, true, 1);
}
#[test]
fn power_can_go_while_uncovering() {
    power_cuts(1, 1, false, 1);
}
#[test]
fn power_can_go_while_covering_a_mirror() {
    power_cuts(2, 2, true, 1);
}
#[test]
fn power_can_go_while_uncovering_a_mirror() {
    power_cuts(2, 2, false, 1);
}

#[test]
fn a_disk_can_die_while_covering() {
    for cut in (0..200).step_by(3) {
        let d = disks(2, 4);
        let mut p = Pool::format(d.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("dati", props(2, 0)).unwrap();
        for i in 0..8 {
            p.write_file(fs, &format!("/a{i}"), &text(90_000, i)).unwrap();
        }
        p.sync().unwrap();
        d[cut as usize % 2].0.borrow_mut().fail_after = Some(cut);
        p.encrypt(&[(Password, b"x")], KDF, b"caso", b"").unwrap();
        p.cover_finish().unwrap();
        for i in 0..8 {
            assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), text(90_000, i), "taglio {cut}");
        }
        p.write_file(fs, "/dopo", &text(90_000, 9)).unwrap();
        p.sync().unwrap();
        drop(p);
        let devs = d.iter().map(|d| if d.0.borrow().failed { None } else { Some(boxed(d)) }).collect();
        let mut p = Pool::mount_locked(devs, b"t", b"x").unwrap();
        assert_eq!(p.read_file(fs, "/dopo").unwrap(), text(90_000, 9));
    }
}

/// Più grande o più piccolo, un disco cifrato resta tale: anche i blocchi nuovi.
#[test]
fn a_covered_disk_can_change_size() {
    let big = Shared::new(24 * 256);
    #[derive(Clone)]
    struct Window(Shared, Rc<Cell<u64>>);
    impl BlockDevice for Window {
        fn blocks(&self) -> u64 {
            self.1.get()
        }
        fn read(&mut self, lba: u64, b: &mut [u8]) -> Result<(), DevError> {
            self.0.read(lba, b)
        }
        fn write(&mut self, lba: u64, b: &[u8]) -> Result<(), DevError> {
            self.0.write(lba, b)
        }
        fn flush(&mut self) -> Result<(), DevError> {
            self.0.flush()
        }
    }
    let size = Rc::new(Cell::new(8 * 256));
    let dev = || Box::new(Window(big.clone(), size.clone())) as Box<dyn BlockDevice>;
    let mut p = Pool::format(vec![dev()], b"s").unwrap();
    let fs = p.create_fs("dati", props(1, 0)).unwrap();
    p.write_file(fs, "/a", &text(900_000, 1)).unwrap();
    p.encrypt(&[(Password, b"x")], KDF, b"caso", b"").unwrap();
    p.cover_finish().unwrap();
    size.set(24 * 256);
    p.resize_device(0, 24 * 256).unwrap();
    for i in 0..12 {
        p.write_file(fs, &format!("/g{i}"), &text(1_000_000, i)).unwrap();
    }
    p.sync().unwrap();
    assert_eq!(seen(&big, MARK), 0);
    drop(p);
    let mut p = Pool::mount_locked(vec![Some(dev())], b"t", b"x").unwrap();
    for i in 0..12 {
        assert_eq!(p.read_file(fs, &format!("/g{i}")).unwrap(), text(1_000_000, i));
        p.unlink(fs, &format!("/g{i}")).unwrap();
    }
    for _ in 0..4 {
        p.write_file(fs, "/z", b"1").unwrap();
        p.sync().unwrap();
    }
    p.resize_device(0, 6 * 256).unwrap();
    drop(p);
    size.set(6 * 256);
    let mut p = Pool::mount_locked(vec![Some(dev())], b"t", b"x").unwrap();
    assert_eq!(p.read_file(fs, "/a").unwrap(), text(900_000, 1));
    clean(&mut p);
}

/// Un disco nuovo nasce coperto: niente da convertire e niente mai scritto in chiaro. Il kernel lo apre in due
/// tempi: prima i dischi, riprovando finché la password è giusta, poi il pool.
#[test]
fn a_new_pool_is_born_covered_and_opens_in_two_steps() {
    let d = disks(2, 16);
    let bad = Pool::format_covered(vec![boxed(&d[0])], &[(Password, b"")], KDF, b"s", b"");
    assert!(matches!(err(bad), Error::Invalid));
    let mut p = Pool::format_covered(d.iter().map(boxed).collect(), &[(Password, b"apriti"), (Recovery, b"scorta")], KDF, b"seme", b"it").unwrap();
    let c = p.cover().unwrap();
    assert!(c.on && c.done == c.total && p.cover_step(64).unwrap().is_none());
    let fs = p.create_fs("Nome-del-volume", props(2, 0)).unwrap();
    p.write_file(fs, "/f", &text(300_000, 1)).unwrap();
    p.sync().unwrap();
    drop(p);
    for d in &d {
        assert_eq!((seen(d, MARK), seen(d, b"Nome-del-volume")), (0, 0));
        assert_eq!(&hint(&mut d.clone()).unwrap()[..2], b"it");
    }
    for secret in [&b"apriti"[..], b"scorta"] {
        let mut devs: Vec<_> = all(&d).into_iter().map(|d| d.map(kintsugi::velo::Veil::wrap)).collect();
        assert!(matches!(kintsugi::velo::unlock(&mut devs, None), Err(Error::Locked)));
        assert!(matches!(kintsugi::velo::unlock(&mut devs, Some(b"no")), Err(Error::BadKey)));
        assert!(devs.iter().all(|d| d.is_some()), "si può riprovare");
        kintsugi::velo::unlock(&mut devs, Some(secret)).unwrap();
        let mut p = Pool::mount(devs, b"m").unwrap();
        assert_eq!(p.read_file(fs, "/f").unwrap(), text(300_000, 1));
        clean(&mut p);
    }
}
