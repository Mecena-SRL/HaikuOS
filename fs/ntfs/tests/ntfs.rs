//! Prove su immagini in memoria, controllate con gli strumenti di ntfs-3g.

use haiku_ntfs::{check, format, repair, Ntfs};
use haiku_vol::{test::Mem, Error, Fs, Why};
use std::collections::BTreeMap;
use std::process::Command;

const MB: usize = 1 << 20;

fn tmp(data: &[u8]) -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let p = std::env::temp_dir().join(format!(
        "haiku-ntfs-{}-{}.img",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&p, data).unwrap();
    p.to_str().unwrap().into()
}

fn run(cmd: &str, args: &[&str]) -> Vec<u8> {
    let o = Command::new(cmd).args(args).output().expect(cmd);
    assert!(
        o.status.success(),
        "{cmd} {args:?}: {}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    o.stdout
}

fn mkntfs(size: usize, extra: &[&str]) -> Vec<u8> {
    let p = tmp(&vec![0; size]);
    let mut a = vec!["-F", "-Q", "-q", "-p", "0", "-S", "63", "-H", "255", "-s", "512", "-L", "Prova"];
    a.extend(extra);
    a.push(&p);
    run("mkntfs", &a);
    let d = std::fs::read(&p).unwrap();
    std::fs::remove_file(p).unwrap();
    d
}

fn formatted(size: usize) -> Vec<u8> {
    let mut m = Mem::new(vec![0x5A; size]);
    format(&mut m, "Haiku", 0x1234_5678_9abc_def0).unwrap();
    m.data
}

/// Gli strumenti originali non trovano niente e vedono gli stessi file.
fn originals(data: &[u8], files: &BTreeMap<String, Vec<u8>>) {
    let p = tmp(data);
    run("ntfsfix", &["-n", &p]);
    run("ntfsresize", &["--info", "--force", "--no-progress-bar", &p]);
    for (name, want) in files {
        assert_eq!(&run("ntfscat", &[&p, name]), want, "ntfscat {name}");
    }
    std::fs::remove_file(p).unwrap();
}

/// Tutti i file (percorso → contenuto); le cartelle finiscono con `/`.
fn tree<F: Fs>(v: &mut F, dir: &str, out: &mut BTreeMap<String, Vec<u8>>) {
    for e in v.list(dir).unwrap() {
        let p = format!("{}/{}", dir.trim_end_matches('/'), e.name);
        if e.is_dir {
            out.insert(format!("{p}/"), Vec::new());
            tree(v, &p, out);
        } else {
            let mut b = vec![0; e.size as usize + 10];
            let n = v.read(&p, 0, &mut b).unwrap();
            assert_eq!(n as u64, e.size, "{p}");
            b.truncate(n);
            out.insert(p, b);
        }
    }
}

fn snapshot(data: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut v = Ntfs::open(Mem::new(data.to_vec())).unwrap();
    let mut t = BTreeMap::new();
    tree(&mut v, "/", &mut t);
    t
}

fn verify(data: &[u8], want: &BTreeMap<String, Vec<u8>>) {
    let mut m = Mem::new(data.to_vec());
    let r = check(&mut m).unwrap();
    assert!(r.ok(), "{r:?}");
    assert_eq!(m.written, 0);
    assert_eq!(&snapshot(data), want);
    let files = want.iter().filter(|(k, _)| !k.ends_with('/')).map(|(k, v)| (k.clone(), v.clone())).collect();
    originals(data, &files);
}

fn blob(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed) ^ (i >> 8) as u8).collect()
}

#[test]
fn format_is_accepted_by_the_originals() {
    for size in [17 * MB, 64 * MB, 300 * MB + 512 * 3] {
        let d = formatted(size);
        verify(&d, &BTreeMap::new());
        let p = tmp(&d);
        let info = String::from_utf8(run("ntfsinfo", &["-m", &p])).unwrap();
        assert!(info.contains("Volume Name: Haiku") && info.contains("Volume Version: 3.1"), "{info}");
        for i in 0..12 {
            run("ntfsinfo", &["-v", "-i", &i.to_string(), &p]);
        }
        // Anche ntfs-3g ci scrive sopra e noi rileggiamo.
        let src = tmp(&blob(100_000, 3));
        run("ntfscp", &[&p, &src, "/da-ntfscp.bin"]);
        let back = std::fs::read(&p).unwrap();
        assert_eq!(snapshot(&back)["/da-ntfscp.bin"], blob(100_000, 3));
    }
}

#[test]
fn reads_what_ntfs3g_wrote() {
    for cluster in ["512", "4096", "65536"] {
        let p = tmp(&mkntfs(64 * MB, &["-c", cluster]));
        let mut want = BTreeMap::new();
        for i in 0..120 {
            let name = format!("/file-con-un-nome-abbastanza-lungo-{i:03}.bin");
            let data = blob(if i % 7 == 0 { 70_000 + i } else { i * 3 }, i as u8);
            let src = tmp(&data);
            run("ntfscp", &[&p, &src, &name]);
            std::fs::remove_file(src).unwrap();
            want.insert(name, data);
        }
        let d = std::fs::read(&p).unwrap();
        let t = snapshot(&d);
        assert_eq!(t, want, "cluster {cluster}");
        let mut m = Mem::new(d);
        let r = check(&mut m).unwrap();
        assert!(r.ok(), "{cluster}: {r:?}");
    }
}

fn exercise(mut d: Vec<u8>) {
    let mut want = snapshot(&d);
    let mut v = Ntfs::open(Mem::new(std::mem::take(&mut d))).unwrap();
    assert_eq!(v.info().unwrap().read_only, None);
    let free = v.info().unwrap().free;
    let put = |v: &mut Ntfs<Mem>, want: &mut BTreeMap<String, Vec<u8>>, p: &str, data: Vec<u8>| {
        v.write(p, &data).unwrap_or_else(|e| panic!("{p}: {e:?}"));
        want.insert(p.into(), data);
    };
    put(&mut v, &mut want, "/piccolo.txt", b"ciao".to_vec());
    put(&mut v, &mut want, "/vuoto", Vec::new());
    put(&mut v, &mut want, "/grande.bin", blob(MB + 17, 1));
    put(&mut v, &mut want, "/grande.bin", blob(200_000, 2));
    put(&mut v, &mut want, "/piccolo.txt", blob(5000, 9));
    v.mkdir("/cartella").unwrap();
    want.insert("/cartella/".into(), Vec::new());
    v.mkdir("/cartella/dentro").unwrap();
    want.insert("/cartella/dentro/".into(), Vec::new());
    // Abbastanza file da spezzare l'indice su più livelli e allungare $MFT.
    for i in 0..400 {
        let p = format!("/cartella/Èlenco di prova numero {:04}.dat", (i * 263) % 400);
        put(&mut v, &mut want, &p, blob(i % 50 * 40, i as u8));
    }
    for i in (0..400).step_by(3) {
        let p = format!("/cartella/Èlenco di prova numero {i:04}.dat");
        v.remove(&p).unwrap();
        want.remove(&p);
    }
    v.rename("/grande.bin", "/cartella/dentro/spostato.bin").unwrap();
    let x = want.remove("/grande.bin").unwrap();
    want.insert("/cartella/dentro/spostato.bin".into(), x);
    v.rename("/piccolo.txt", "/Piccolo.TXT").unwrap();
    let x = want.remove("/piccolo.txt").unwrap();
    want.insert("/Piccolo.TXT".into(), x);
    v.rename("/vuoto", "/pieno").unwrap();
    want.remove("/vuoto");
    want.insert("/pieno".into(), Vec::new());
    v.mkdir("/a").unwrap();
    v.mkdir("/a/b").unwrap();
    v.rename("/a/b", "/b").unwrap();
    v.rename("/a", "/b/a").unwrap();
    want.insert("/b/".into(), Vec::new());
    want.insert("/b/a/".into(), Vec::new());

    assert_eq!(v.write("/cartella", b"x"), Err(Error::IsDir));
    assert_eq!(v.mkdir("/PIENO"), Err(Error::Exists));
    assert_eq!(v.rename("/b", "/b/a/c"), Err(Error::Name));
    assert_eq!(v.remove("/cartella"), Err(Error::NotEmpty));
    assert_eq!(v.remove("/manca"), Err(Error::NotFound));
    assert_eq!(v.write("/a:b", b""), Err(Error::Name));
    assert_eq!(v.write("/troppo", &vec![0; 100 * MB]), Err(Error::Full));
    assert!(v.remove("/$MFT").is_err());
    let mut t = BTreeMap::new();
    tree(&mut v, "/", &mut t);
    assert_eq!(t, want);
    assert_eq!(v.info().unwrap().read_only, None);
    assert!(v.info().unwrap().free < free);
    verify(&v.disk.data, &want);
}

#[test]
fn writes_on_our_format() {
    exercise(formatted(48 * MB));
}

#[test]
fn writes_on_mkntfs() {
    for cluster in ["512", "4096", "65536"] {
        exercise(mkntfs(64 * MB, &["-c", cluster]));
    }
}

/// Toglie la corrente dopo ogni possibile numero di settori scritti.
fn power_cut(base: &[u8], paths: &[(&str, Option<&str>)], op: &dyn Fn(&mut Ntfs<Mem>) -> Result<(), Error>) {
    let before = snapshot(base);
    let mut v = Ntfs::open(Mem::new(base.to_vec())).unwrap();
    op(&mut v).unwrap();
    let total = v.disk.written;
    let mut after = BTreeMap::new();
    tree(&mut v, "/", &mut after);
    verify(&v.disk.data, &after);
    for cut in 0..total {
        let mut m = Mem::new(base.to_vec());
        m.power = cut;
        let mut v = Ntfs::open(m).unwrap();
        assert!(op(&mut v).is_err(), "cut {cut}");
        let data = v.disk.data;

        // Subito dopo: ogni file è quello vecchio o quello nuovo.
        let now = snapshot(&data);
        let same = |p: &str, t: &BTreeMap<String, Vec<u8>>| now.get(p) == t.get(p);
        for p in before.keys().chain(after.keys()) {
            if !paths.iter().any(|x| x.0 == p || x.1 == Some(p)) {
                assert!(same(p, &before), "cut {cut}/{total}: {p} cambiato");
            }
        }
        for &(from, to) in paths {
            match to {
                None => assert!(same(from, &before) || same(from, &after), "cut {cut}/{total}: {from}"),
                Some(to) => assert!(
                    now.get(from) == before.get(from) || now.get(to) == after.get(to),
                    "cut {cut}/{total}: {from} e {to} persi"
                ),
            }
        }

        // Se qualcosa è a metà il volume è sporco, e la riparazione lo risistema.
        let mut m = Mem::new(data);
        let r = check(&mut m).unwrap();
        assert!(r.problems.iter().all(|p| p.fixable), "cut {cut}/{total}: {r:?}");
        if !r.ok() {
            let ro = Ntfs::open(Mem::new(m.data.clone())).unwrap().info().unwrap().read_only;
            assert_eq!(ro, Some(Why::Dirty), "cut {cut}/{total}: rovinato in silenzio {r:?}");
        }
        repair(&mut m).unwrap();
        let r = check(&mut m).unwrap();
        assert!(r.ok(), "cut {cut}/{total}: dopo la riparazione {r:?}");
        let fixed = snapshot(&m.data);
        for &(from, to) in paths {
            match to {
                None => assert!(
                    fixed.get(from) == before.get(from) || fixed.get(from) == after.get(from),
                    "cut {cut}: {from}"
                ),
                Some(to) => assert!(
                    (fixed == before) || (fixed == after),
                    "cut {cut}/{total}: {from} → {to} a metà dopo la riparazione"
                ),
            }
        }
        if cut % 9 == 0 || cut + 8 > total {
            originals(&m.data, &fixed.into_iter().filter(|(k, _)| !k.ends_with('/')).collect());
        }
    }
}

fn base(mut d: Vec<u8>, files: usize) -> Vec<u8> {
    let mut v = Ntfs::open(Mem::new(std::mem::take(&mut d))).unwrap();
    v.write("/vecchio.bin", &blob(20_000, 1)).unwrap();
    v.write("/nota.txt", b"vecchia").unwrap();
    v.mkdir("/d").unwrap();
    for i in 0..files {
        v.write(&format!("/d/file numero {i:03} con un nome lungo per riempire"), &blob(i, 0)).unwrap();
    }
    v.disk.data
}

fn all_cuts(b: &[u8]) {
    power_cut(b, &[("/nuovo.bin", None)], &|v| v.write("/nuovo.bin", &blob(9000, 4)));
    power_cut(b, &[("/vecchio.bin", None)], &|v| v.write("/vecchio.bin", &blob(30_000, 5)));
    power_cut(b, &[("/nota.txt", None)], &|v| v.write("/nota.txt", b"nuova"));
    power_cut(b, &[("/d/x", None)], &|v| v.write("/d/x", b"in mezzo a tanti"));
    power_cut(b, &[("/e/", None)], &|v| v.mkdir("/e"));
    power_cut(b, &[("/vecchio.bin", None)], &|v| v.remove("/vecchio.bin"));
    power_cut(b, &[("/vecchio.bin", Some("/altro.bin"))], &|v| v.rename("/vecchio.bin", "/altro.bin"));
    power_cut(b, &[("/vecchio.bin", Some("/d/spostato"))], &|v| v.rename("/vecchio.bin", "/d/spostato"));
    power_cut(b, &[("/nota.txt", Some("/Nota.TXT"))], &|v| v.rename("/nota.txt", "/Nota.TXT"));
}

#[test]
fn power_cut_on_our_format() {
    all_cuts(&base(formatted(17 * MB), 0));
    all_cuts(&base(formatted(17 * MB), 75));
}

/// Il record di una cartella col nome lungo passa il primo settore: cambiarlo vuol dire scriverne due.
#[test]
fn power_cut_on_a_two_sector_folder() {
    for img in [formatted(17 * MB), mkntfs(17 * MB, &["-c", "4096"])] {
        let mut v = Ntfs::open(Mem::new(img)).unwrap();
        let d = format!("/{}", "una cartella con un nome lungo ".repeat(4).trim_end());
        v.mkdir(&d).unwrap();
        let (a, b, c) = (format!("{d}/a.txt"), format!("{d}/b.txt"), format!("{d}/c.txt"));
        for i in 0..12 {
            v.write(&format!("{d}/file {i} con un nome lungo per riempire la cartella"), &blob(i, 0)).unwrap();
        }
        v.write(&a, b"vecchia").unwrap();
        v.write("/fuori.txt", b"fuori").unwrap();
        let x = v.disk.data;
        power_cut(&x, &[(&b, None)], &|v| v.write(&b, b"nuova"));
        power_cut(&x, &[(&a, None)], &|v| v.write(&a, b"cambiata"));
        power_cut(&x, &[(&a, None)], &|v| v.remove(&a));
        power_cut(&x, &[(&a, Some(&c))], &|v| v.rename(&a, &c));
        power_cut(&x, &[(&a, Some("/a.txt"))], &|v| v.rename(&a, "/a.txt"));
        power_cut(&x, &[("/fuori.txt", Some(&c))], &|v| v.rename("/fuori.txt", &c));
    }
}

#[test]
fn power_cut_on_mkntfs_and_mft_growth() {
    let b = base(mkntfs(17 * MB, &["-c", "4096"]), 30);
    all_cuts(&b);
    // Riempie fino all'ultimo record libero di $MFT: la creazione dopo lo allunga.
    let mut v = Ntfs::open(Mem::new(b)).unwrap();
    let mut i = 0;
    loop {
        let before = v.disk.data.clone();
        let size = |d: &[u8]| Ntfs::open(Mem::new(d.to_vec())).unwrap().mft_records();
        v.write(&format!("/riempi{i}"), b"").unwrap();
        i += 1;
        if size(&v.disk.data) != size(&before) {
            let name = format!("/riempi{}", i - 1);
            power_cut(&before, &[(&name, None)], &|v| v.write(&name, b""));
            break;
        }
    }
}

#[test]
fn a_pezzi() {
    fn copy(v: &mut Ntfs<Mem>, path: &str, data: &[u8], step: usize) -> Result<(), Error> {
        let h = v.create(path, true, None)?;
        for p in data.chunks(step) {
            v.append(h, p)?;
        }
        v.close(h, true)
    }
    for d in [formatted(17 * MB), mkntfs(17 * MB, &["-c", "65536"])] {
        let b = base(d, 5);
        let new = blob(70_000, 3);
        let mut want = snapshot(&b);
        let mut v = Ntfs::open(Mem::new(b.clone())).unwrap();
        let free = v.info().unwrap().free;
        // Abbandonato: non resta niente; un secondo scrittore aspetta.
        let h = v.create("/vecchio.bin", true, None).unwrap();
        assert_eq!(v.create("/altro", false, None), Err(Error::Busy));
        v.append(h, &new).unwrap();
        v.close(h, false).unwrap();
        assert_eq!(v.info().unwrap().free, free);
        assert_eq!(v.close(h, true), Err(Error::NotFound));
        assert_eq!(v.create("/vecchio.bin", false, None), Err(Error::Exists));
        assert_eq!(snapshot(&v.disk.data), want);
        // Mentre è aperto si fa altro: i suoi cluster non li prende nessuno.
        let h = v.create("/d/nuovo", false, None).unwrap();
        v.append(h, &new[..30_000]).unwrap();
        v.mkdir("/e").unwrap();
        v.remove("/nota.txt").unwrap();
        v.append(h, &new[30_000..]).unwrap();
        v.close(h, true).unwrap();
        v.write("/e/dopo", &blob(20_000, 8)).unwrap();
        want.remove("/nota.txt");
        want.insert("/d/nuovo".into(), new.clone());
        want.insert("/e/".into(), Vec::new());
        want.insert("/e/dopo".into(), blob(20_000, 8));
        for (i, (size, step)) in [(0, 1), (700, 1), (1025, 511), (9000, 4097), (70_000, 513)].into_iter().enumerate() {
            let p = format!("/pezzi{i}");
            copy(&mut v, &p, &new[..size], step).unwrap();
            want.insert(p, new[..size].to_vec());
        }
        verify(&v.disk.data, &want);
        power_cut(&b, &[("/vecchio.bin", None)], &|v| copy(v, "/vecchio.bin", &new, 3000));
        power_cut(&b, &[("/corto", None)], &|v| copy(v, "/corto", &new[..600], 100));
    }
}

/// `$LogFile` di Windows: chiuso bene lo si svuota prima di scrivere, altrimenti non si tocca.
#[test]
fn windows_log() {
    let mut d = base(mkntfs(17 * MB, &[]), 0);
    let at = log_file(&d);
    let mut page = vec![0u8; 4096];
    page[..4].copy_from_slice(b"RSTR");
    page[0x18] = 0x30;
    for flags in [0u8, 2] {
        page[0x30 + 14] = flags;
        d[at..at + 4096].copy_from_slice(&page);
        let ro = Ntfs::open(Mem::new(d.clone())).unwrap().info().unwrap().read_only;
        assert_eq!(ro, (flags == 0).then_some(Why::Dirty));
    }
    power_cut(&d, &[("/nota.txt", None)], &|v| v.write("/nota.txt", b"nuova"));
    let mut v = Ntfs::open(Mem::new(d)).unwrap();
    v.write("/y", b"y").unwrap();
    assert!(v.disk.data[at..at + 8192].iter().all(|&b| b == 0xFF));
}

/// Primo byte di `$LogFile`, da `ntfsinfo`.
fn log_file(d: &[u8]) -> usize {
    let p = tmp(d);
    let out = String::from_utf8(run("ntfsinfo", &["-v", "-i", "2", &p])).unwrap();
    let line = out.lines().skip_while(|l| !l.contains("Runlist:")).nth(1).unwrap();
    let lcn = line.split_whitespace().nth(1).unwrap().trim_start_matches("0x");
    usize::from_str_radix(lcn, 16).unwrap() * 4096
}

/// Anche la riparazione regge la corrente tolta.
#[test]
fn power_cut_during_repair() {
    let b = base(formatted(17 * MB), 40);
    let op = |v: &mut Ntfs<Mem>| v.rename("/vecchio.bin", "/d/spostato");
    let mut v = Ntfs::open(Mem::new(b.clone())).unwrap();
    op(&mut v).unwrap();
    let total = v.disk.written;
    let (before, after) = (snapshot(&b), snapshot(&v.disk.data));
    for cut in 0..total {
        let mut m = Mem::new(b.clone());
        m.power = cut;
        let mut v = Ntfs::open(m).unwrap();
        assert!(op(&mut v).is_err());
        let broken = v.disk.data;
        let mut m = Mem::new(broken.clone());
        repair(&mut m).unwrap();
        for again in 0..m.written {
            let mut m = Mem::new(broken.clone());
            m.power = again;
            assert!(repair(&mut m).is_err(), "cut {cut}+{again}");
            m.power = u64::MAX;
            repair(&mut m).unwrap();
            let r = check(&mut m).unwrap();
            assert!(r.ok(), "cut {cut}+{again}: {r:?}");
            let t = snapshot(&m.data);
            assert!(t == before || t == after, "cut {cut}+{again}");
        }
    }
}

/// Una cartella con migliaia di file, mescolati ai dati.
#[test]
fn big_directory() {
    let mut v = Ntfs::open(Mem::new(formatted(160 * MB))).unwrap();
    v.mkdir("/d").unwrap();
    let mut want = BTreeMap::from([("/d/".to_string(), Vec::new())]);
    // Prima il record della cartella, a cavallo di due settori, si fermava tra 4000 e 5000.
    for i in 0..6000 {
        let p = format!("/d/un file dal nome piuttosto lungo per riempire l'indice {:05}", (i * 1009) % 6000);
        let data = blob(if i % 20 == 0 { 5000 } else { 10 }, i as u8);
        v.write(&p, &data).unwrap_or_else(|e| panic!("{i}: {e:?}"));
        want.insert(p, data);
    }
    assert_eq!(v.info().unwrap().read_only, None);
    v.write("/fuori", b"ancora").unwrap();
    want.insert("/fuori".into(), b"ancora".to_vec());
    let mut m = Mem::new(v.disk.data);
    let r = check(&mut m).unwrap();
    assert!(r.ok(), "{r:?}");
    assert_eq!(snapshot(&m.data), want);
    originals(&m.data, &BTreeMap::new());
}

#[test]
fn refuses_to_write_when_it_should_not() {
    let good = base(mkntfs(17 * MB, &[]), 0);
    let why = |d: Vec<u8>| {
        let mut v = Ntfs::open(Mem::new(d)).unwrap();
        let w = v.info().unwrap().read_only;
        assert_eq!(v.write("/x", b"1").err(), w.map(Error::ReadOnly));
        if w.is_some() {
            assert_eq!(v.disk.written, 0);
        }
        w
    };
    assert_eq!(why(good.clone()), None);

    // Ibernato (o Avvio rapido).
    let mut v = Ntfs::open(Mem::new(good.clone())).unwrap();
    v.write("/hiberfil.sys", b"hibr....").unwrap();
    let mut d = v.disk.data;
    assert_eq!(why(d.clone()), Some(Why::Hibernated));
    let mut m = Mem::new(std::mem::take(&mut d));
    assert!(!repair(&mut m).unwrap().ok());
    assert_eq!(m.written, 0);

    // Versione mai vista e volume sporco: si cambia $VOLUME_INFORMATION del record 3 e della copia.
    let at = |d: &[u8]| {
        let mft = u64::from_le_bytes(d[0x30..0x38].try_into().unwrap()) as usize * 4096;
        let mirr = u64::from_le_bytes(d[0x38..0x40].try_into().unwrap()) as usize * 4096;
        let r = mft + 3 * 1024;
        let a = (r..r + 1000).step_by(8).find(|&o| d[o..o + 4] == [0x70, 0, 0, 0]).unwrap();
        [a + 24 + 8, mirr + 3 * 1024 + a - r + 24 + 8]
    };
    for (off, val, want) in [(0, 9, Why::UnknownFeature), (2, 1, Why::Dirty)] {
        let mut d = good.clone();
        for o in at(&d) {
            d[o + off] = val;
        }
        assert_eq!(why(d), Some(want));
    }
    // BitLocker e volumi che non sono NTFS.
    let mut d = good.clone();
    d[3..11].copy_from_slice(b"-FVE-FS-");
    assert_eq!(Ntfs::open(Mem::new(d)).err(), Some(Error::ReadOnly(Why::Encrypted)));
    assert_eq!(Ntfs::open(Mem::new(vec![0; MB])).err(), Some(Error::Format));
}

/// Byte a caso nei metadati: errori, mai un arresto.
#[test]
fn garbage_does_not_panic() {
    let good = base(formatted(17 * MB), 20);
    let mut x = 12345u64;
    let mut rnd = move |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    let used: Vec<usize> = (0..good.len() / 512)
        .filter(|&s| good[s * 512..][..512].iter().any(|&b| b != 0x5A && b != 0xFF && b != 0))
        .collect();
    for _ in 0..3000 {
        let mut d = good.clone();
        for _ in 0..1 + rnd(6) {
            let s = used[rnd(used.len() as u64) as usize];
            let span = if rnd(2) == 0 { 96 } else { 512 };
            d[s * 512 + rnd(span) as usize] = rnd(256) as u8;
        }
        let mut m = Mem::new(d);
        let _ = check(&mut m);
        if let Ok(mut v) = Ntfs::open(m) {
            let _ = v.info();
            let _ = v.list("/d");
            let _ = v.read("/vecchio.bin", 0, &mut [0; 100]);
            let _ = v.write("/y", &[1; 3000]);
            let _ = v.remove("/nota.txt");
        }
    }
}
