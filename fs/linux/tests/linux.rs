//! Prove su immagini fatte dagli strumenti originali (mkfs.btrfs -r, mkfs.xfs -p) e, se si può
//! montare (root), dal kernel Linux: sottovolumi, compressione, cartelle grandi, registro sporco.
use haiku_linuxfs::{btrfs, xfs};
use haiku_vol::{Disk, Error, Fs, Report, Why};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

struct View<'a>(&'a [u8]);
impl Disk for View<'_> {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), Error> {
        let a = off as usize;
        buf.copy_from_slice(self.0.get(a..a + buf.len()).ok_or(Error::Io)?);
        Ok(())
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
        panic!("questi formati non si scrivono")
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Temp {
        let d = std::env::temp_dir().join(format!("haiku-linuxfs-{}-{name}", std::process::id()));
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::create_dir_all(d.join("mnt")).unwrap();
        Temp(d)
    }
    fn at(&self, n: &str) -> String {
        self.0.join(n).to_str().unwrap().into()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = Command::new("umount").arg(self.0.join("mnt")).output();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(tool: &str, args: &[&str]) {
    let o = Command::new(tool).args(args).output().expect(tool);
    assert!(o.status.success(), "{tool} {args:?}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

fn mount(t: &Temp, img: &str, opts: &str) -> bool {
    let ok = Command::new("mount").args(["-o", opts, img, &t.at("mnt")]).output().is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("SALTATA: non si può montare");
    }
    ok
}

fn content(seed: usize, len: usize) -> Vec<u8> {
    (0..len as u32).map(|x| (x.wrapping_mul(2_654_435_761) >> 13 ^ seed as u32) as u8).collect()
}

/// I file di prova, sotto `dir`: nome relativo → contenuto.
fn populate(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut m = BTreeMap::new();
    m.insert("piccolo".into(), content(1, 17));
    m.insert("vuoto".into(), Vec::new());
    m.insert("grande".into(), content(2, 9 << 20));
    m.insert("a/b/c/fondo".into(), content(3, 5000));
    for i in 0..10 {
        m.insert(format!("poche/f{i}"), content(i, i * 100));
    }
    for i in 0..1500 {
        m.insert(format!("tante/nome-abbastanza-lungo-{i:05}"), content(i, i % 50));
    }
    for (n, d) in &m {
        let p = dir.join(n);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, d).unwrap();
    }
    m
}

/// Ogni file si trova, è uguale (intero e a pezzi) e le cartelle hanno le voci giuste.
fn compare(fs: &mut impl Fs, files: &BTreeMap<String, Vec<u8>>) {
    let mut dirs: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    for n in files.keys() {
        let mut at = n.as_str();
        while !at.is_empty() && seen.insert(at.to_string()) {
            let up = at.rsplit_once('/').map_or("", |x| x.0);
            *dirs.entry(up.into()).or_default() += 1;
            at = up;
        }
    }
    for (d, n) in &dirs {
        let got = fs.list(&format!("/{d}")).unwrap();
        assert_eq!(got.len(), *n, "/{d}");
        for e in got.iter().filter(|e| !e.is_dir) {
            let p = if d.is_empty() { e.name.clone() } else { format!("{d}/{}", e.name) };
            assert_eq!(e.size, files[&p].len() as u64, "{p}");
        }
    }
    // Delle tante, una ogni cento: la ricerca del percorso è la stessa.
    for (n, d) in files.iter().enumerate().filter(|(i, f)| !f.0.starts_with("tante/") || i % 100 == 0).map(|x| x.1) {
        let mut got = vec![0; d.len() + 10];
        assert_eq!(fs.read(&format!("/{n}"), 0, &mut got).unwrap(), d.len(), "{n}");
        assert!(got[..d.len()] == d[..], "{n}");
        for off in [1, 4095, 131_000, d.len().saturating_sub(3)] {
            let mut piece = vec![7; 10_000];
            let k = fs.read(&format!("/{n}"), off as u64, &mut piece).unwrap();
            assert_eq!(k, d.len().saturating_sub(off).min(10_000), "{n}@{off}");
            assert!(piece[..k] == d[off.min(d.len())..][..k], "{n}@{off}");
        }
    }
    assert_eq!(fs.read("/non/esiste", 0, &mut [0]), Err(Error::NotFound));
    assert_eq!(fs.read("/a", 0, &mut [0]), Err(Error::IsDir));
    assert_eq!(fs.list("/piccolo").unwrap_err(), Error::NotDir);
}

fn healthy(r: Result<Report, Error>) {
    let r = r.unwrap();
    assert!(r.ok(), "{:?}", r.problems);
}

fn mkbtrfs(t: &Temp, extra: &[&str]) -> (Vec<u8>, BTreeMap<String, Vec<u8>>) {
    let files = populate(&t.0.join("src"));
    let img = t.at("img");
    std::fs::File::create(&img).unwrap().set_len(256 << 20).unwrap();
    let src = t.at("src");
    let mut a = vec!["-q", "-L", "prova", "-r", &src];
    a.extend_from_slice(extra);
    a.push(&img);
    run("mkfs.btrfs", &a);
    (std::fs::read(img).unwrap(), files)
}

/// Il protofile di mkfs.xfs per la cartella `dir`.
fn proto(dir: &Path, out: &mut String) {
    let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap()).collect();
    v.sort_by_key(|e| e.file_name());
    for e in v {
        let name = e.file_name().into_string().unwrap();
        if e.file_type().unwrap().is_dir() {
            out.push_str(&format!("{name} d--755 0 0\n"));
            proto(&e.path(), out);
            out.push_str("$\n");
        } else {
            out.push_str(&format!("{name} ---644 0 0 {}\n", e.path().display()));
        }
    }
}

fn mkxfs(t: &Temp, extra: &[&str]) -> (Vec<u8>, BTreeMap<String, Vec<u8>>) {
    let files = populate(&t.0.join("src"));
    let mut p = "dummy\n0 0\nd--755 0 0\n".to_string();
    proto(&t.0.join("src"), &mut p);
    p.push_str("$\n");
    std::fs::write(t.at("proto"), p).unwrap();
    let img = t.at("img");
    std::fs::File::create(&img).unwrap().set_len(320 << 20).unwrap();
    let (pr, img2) = (t.at("proto"), img.clone());
    let mut a = vec!["-q", "-f", "-L", "prova", "-p", &pr];
    a.extend_from_slice(extra);
    a.push(&img2);
    run("mkfs.xfs", &a);
    (std::fs::read(img).unwrap(), files)
}

#[test]
fn btrfs_da_mkfs() {
    for (name, extra) in [("base", &[][..]), ("dup", &["-m", "dup", "-d", "dup"]), ("nodo4k", &["-n", "4096"])] {
        let t = Temp::new(&format!("b-{name}"));
        let (img, files) = mkbtrfs(&t, extra);
        let mut fs = btrfs::Btrfs::open(View(&img)).unwrap();
        let i = fs.info().unwrap();
        assert_eq!((i.kind, i.label.as_str(), i.read_only), ("Btrfs", "prova", Some(Why::NotYet)));
        assert!(i.free > 0 && i.free < i.total);
        compare(&mut fs, &files);
        healthy(btrfs::check(&mut View(&img)));
        assert!(xfs::Xfs::open(View(&img)).is_err_and(|e| e == Error::Format));
    }
}

#[test]
fn xfs_da_mkfs() {
    for (name, extra) in [("base", &[][..]), ("blocchi", &["-b", "size=1024", "-n", "size=8192"]), ("rmap", &["-m", "rmapbt=1,reflink=1,bigtime=1", "-i", "nrext64=1"])] {
        let t = Temp::new(&format!("x-{name}"));
        let (img, files) = mkxfs(&t, extra);
        let mut fs = xfs::Xfs::open(View(&img)).unwrap();
        let i = fs.info().unwrap();
        assert_eq!((i.kind, i.label.as_str(), i.read_only), ("XFS", "prova", Some(Why::NotYet)), "{name}");
        assert!(i.free > 0 && i.free < i.total);
        compare(&mut fs, &files);
        healthy(xfs::check(&mut View(&img)));
        assert!(btrfs::Btrfs::open(View(&img)).is_err_and(|e| e == Error::Format));
    }
}

/// Buchi, preallocato e file a moltissimi pezzi, scritti dal kernel.
fn kernel_files(mnt: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
    use std::io::{Seek, SeekFrom, Write};
    let mut f = std::fs::File::create(mnt.join("bucato")).unwrap();
    let mut want = vec![0; 3 << 20];
    for at in [0, 1 << 20, (3 << 20) - 5] {
        f.seek(SeekFrom::Start(at as u64)).unwrap();
        f.write_all(b"qui!!").unwrap();
        want[at..at + 5].copy_from_slice(b"qui!!");
    }
    files.insert("bucato".into(), want);
    let mut f = std::fs::File::create(mnt.join("pezzi")).unwrap();
    let mut want = vec![0; 1500 * 8192];
    for i in 0..1500 {
        f.seek(SeekFrom::Start(i as u64 * 8192)).unwrap();
        let d = content(i, 4096);
        f.write_all(&d).unwrap();
        want[i * 8192..][..4096].copy_from_slice(&d);
    }
    want.truncate(1499 * 8192 + 4096);
    files.insert("pezzi".into(), want);
    let p = mnt.join("preallocato");
    run("fallocate", &["-l", "1M", p.to_str().unwrap()]);
    files.insert("preallocato".into(), vec![0; 1 << 20]);
}

#[test]
fn btrfs_dal_kernel() {
    let t = Temp::new("bk");
    let img = t.at("img");
    std::fs::File::create(&img).unwrap().set_len(256 << 20).unwrap();
    run("mkfs.btrfs", &["-q", &img]);
    if !mount(&t, &img, "loop") {
        return;
    }
    let mnt = t.0.join("mnt");
    let m = |p: &str| mnt.join(p).to_str().unwrap().to_string();
    let mut files = populate(&mnt);
    kernel_files(&mnt, &mut files);
    run("btrfs", &["subvolume", "create", &m("sotto")]);
    std::fs::write(mnt.join("sotto/dentro"), content(7, 100_000)).unwrap();
    run("btrfs", &["subvolume", "snapshot", &m("sotto"), &m("a/foto")]);
    std::fs::write(mnt.join("sotto/dopo"), b"x").unwrap();
    files.insert("sotto/dentro".into(), content(7, 100_000));
    files.insert("sotto/dopo".into(), b"x".to_vec());
    files.insert("a/foto/dentro".into(), content(7, 100_000));
    std::fs::File::create(mnt.join("compresso")).unwrap();
    run("btrfs", &["property", "set", &m("compresso"), "compression", "zstd"]);
    std::fs::write(mnt.join("compresso"), vec![5u8; 1 << 20]).unwrap();
    run("umount", &[&t.at("mnt")]);
    run("btrfs", &["check", &img]);
    let data = std::fs::read(&img).unwrap();
    let mut fs = btrfs::Btrfs::open(View(&data)).unwrap();
    assert_eq!(fs.read("/compresso", 0, &mut [0; 10]), Err(Error::Unsupported("btrfs: file compresso")));
    assert_eq!(fs.list("/").unwrap().iter().find(|e| e.name == "compresso").unwrap().size, 1 << 20);
    files.insert("compresso".into(), vec![5; 1 << 20]);
    let mut readable = files.clone();
    readable.remove("compresso");
    for (n, d) in &readable {
        if n.starts_with("tante/") {
            continue;
        }
        let mut got = vec![0; d.len()];
        assert_eq!(fs.read(&format!("/{n}"), 0, &mut got), Ok(d.len()), "{n}");
        assert!(got == *d, "{n}");
    }
    assert_eq!(fs.list("/tante").unwrap().len(), 1500);
    assert!(fs.list("/").unwrap().iter().any(|e| e.name == "sotto" && e.is_dir));
    healthy(btrfs::check(&mut View(&data)));
}

#[test]
fn xfs_dal_kernel_e_registro_sporco() {
    let t = Temp::new("xk");
    let img = t.at("img");
    std::fs::File::create(&img).unwrap().set_len(320 << 20).unwrap();
    run("mkfs.xfs", &["-q", "-f", &img]);
    if !mount(&t, &img, "loop") {
        return;
    }
    let mnt = t.0.join("mnt");
    let mut files = populate(&mnt);
    kernel_files(&mnt, &mut files);
    // Cartella a più livelli di indice.
    for i in 1500..6000 {
        let n = format!("tante/nome-abbastanza-lungo-{i:05}");
        std::fs::write(mnt.join(&n), b"").unwrap();
        files.insert(n, Vec::new());
    }
    run("umount", &[&t.at("mnt")]);
    run("xfs_repair", &["-n", &img]);
    let data = std::fs::read(&img).unwrap();
    let mut fs = xfs::Xfs::open(View(&data)).unwrap();
    assert_eq!(fs.info().unwrap().read_only, Some(Why::NotYet));
    compare(&mut fs, &files);
    healthy(xfs::check(&mut View(&data)));
    // Corrente tolta: il registro resta da rigiocare.
    assert!(mount(&t, &img, "loop"));
    for i in 0..200 {
        std::fs::write(mnt.join(format!("nuovo{i}")), b"x").unwrap();
    }
    run("xfs_io", &["-x", "-c", "shutdown -f", &t.at("mnt")]);
    run("umount", &[&t.at("mnt")]);
    let data = std::fs::read(&img).unwrap();
    assert_eq!(xfs::Xfs::open(View(&data)).unwrap().info().unwrap().read_only, Some(Why::Dirty));
    assert!(!xfs::check(&mut View(&data)).unwrap().ok());
}

#[test]
fn btrfs_formattato_da_noi() {
    for mib in [128, 700] {
        let t = Temp::new(&format!("bf-{mib}"));
        let img = t.at("img");
        // Sopra resti di un altro volume.
        let mut mem = haiku_vol::test::Mem::new(vec![0xA5; mib << 20]);
        btrfs::format(&mut mem, "nuovo", 0x1234_5678_9ABC).unwrap();
        std::fs::write(&img, &mem.data).unwrap();
        run("btrfs", &["check", &img]);
        healthy(btrfs::check(&mut View(&mem.data)));
        let mut fs = btrfs::Btrfs::open(View(&mem.data)).unwrap();
        assert_eq!(fs.info().unwrap().label, "nuovo");
        assert!(fs.list("/").unwrap().is_empty());
        if !mount(&t, &img, "loop") {
            return;
        }
        let mnt = t.0.join("mnt");
        let files = populate(&mnt);
        run("umount", &[&t.at("mnt")]);
        run("btrfs", &["check", &img]);
        let data = std::fs::read(&img).unwrap();
        compare(&mut btrfs::Btrfs::open(View(&data)).unwrap(), &files);
        healthy(btrfs::check(&mut View(&data)));
    }
    assert_eq!(btrfs::format(&mut haiku_vol::test::Mem::new(vec![0; 64 << 20]), "", 1), Err(Error::Full));
}

// ---- Guasti a caso ----

fn crc32c(b: &[u8]) -> u32 {
    let mut c = !0u32;
    for &x in b {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0x82F6_3B78 } else { c >> 1 };
        }
    }
    !c
}

/// Un blocco di metadati e dove sta il suo checksum: si rimette dopo il guasto, così il guasto
/// arriva fino a chi interpreta i campi.
#[derive(Clone, Copy)]
struct Meta {
    at: usize,
    len: usize,
    crc: usize,
    from: usize,
}

fn restamp(img: &mut [u8], m: Meta) {
    let b = &mut img[m.at..m.at + m.len];
    if m.from == 0 {
        b[m.crc..m.crc + 4].fill(0);
    }
    let c = crc32c(&b[m.from..]).to_le_bytes();
    b[m.crc..m.crc + 4].copy_from_slice(&c);
}

fn walk_all(fs: &mut impl Fs, path: &str, depth: u32, budget: &mut u32) {
    let _ = fs.info();
    let Ok(list) = fs.list(path) else { return };
    for e in list {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let p = format!("{path}/{}", e.name);
        if e.is_dir && depth < 5 {
            walk_all(fs, &p, depth + 1, budget);
        } else {
            let mut buf = [0; 9000];
            let _ = fs.read(&p, 0, &mut buf);
            let _ = fs.read(&p, e.size / 2, &mut buf);
        }
    }
}

fn storm(img: &mut [u8], meta: &[Meta], exercise: impl Fn(&[u8])) {
    assert!(meta.len() > 5);
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut rnd = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let rounds = std::env::var("GUASTI").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    for _ in 0..rounds {
        let mut undo = Vec::new();
        for _ in 0..1 + rnd(3) {
            // Il superblocco è il primo dell'elenco: ha la sua parte.
            let m = meta[if rnd(8) == 0 { 0 } else { rnd(meta.len()) }];
            undo.push((m.at, img[m.at..m.at + m.len].to_vec()));
            for _ in 0..1 + rnd(8) {
                // Spesso in testa, dove ci sono conteggi e puntatori.
                let p = m.at + if rnd(2) == 0 { rnd(m.len.min(320)) } else { rnd(m.len) };
                let v: u64 = match rnd(5) {
                    0 => 0,
                    1 => u64::MAX,
                    2 => 1 << rnd(64),
                    3 => rnd(70_000) as u64,
                    _ => (img[p] ^ (1 << rnd(8))) as u64,
                };
                let w = [1, 2, 4, 8][rnd(4)].min(m.at + m.len - p);
                let b = if rnd(2) == 0 { v.to_le_bytes() } else { v.rotate_left(8 * w as u32 % 64).to_be_bytes() };
                img[p..p + w].copy_from_slice(&b[..w]);
            }
            if rnd(10) != 0 {
                restamp(img, m);
            }
        }
        exercise(img);
        for (at, old) in undo.into_iter().rev() {
            img[at..at + old.len()].copy_from_slice(&old);
        }
    }
}

#[test]
fn btrfs_guasto_non_va_in_panico() {
    let t = Temp::new("bg");
    let (mut img, _) = mkbtrfs(&t, &["-n", "4096"]);
    let mut meta = vec![Meta { at: 0x1_0000, len: 4096, crc: 0, from: 32 }];
    let fsid = img[0x1_0020..0x1_0030].to_vec();
    for at in (0x2_0000..img.len() - 4096).step_by(4096) {
        if img[at + 32..at + 48] == fsid[..] && img[at + 96..at + 100] != [0; 4] {
            meta.push(Meta { at, len: 4096, crc: 0, from: 32 });
        }
    }
    storm(&mut img, &meta, |img| {
        if let Ok(mut fs) = btrfs::Btrfs::open(View(img)) {
            walk_all(&mut fs, "", 0, &mut 60);
        }
        let _ = btrfs::check(&mut View(img));
        let _ = btrfs::repair(&mut haiku_vol::test::Mem::new(img.to_vec()));
    });
}

#[test]
fn xfs_guasto_non_va_in_panico() {
    let t = Temp::new("xg");
    let (mut img, _) = mkxfs(&t, &["-d", "agcount=2"]);
    let sect = u16::from_be_bytes([img[102], img[103]]) as usize;
    let mut meta = vec![Meta { at: 0, len: sect, crc: 224, from: 0 }];
    for at in (512..img.len()).step_by(512) {
        let (len, crc) = match (&img[at..at + 4], &img[at + 8..at + 10]) {
            (b"XAGF", _) => (sect, 216),
            (b"XAGI", _) => (sect, 312),
            (b"XDB3" | b"XDD3", _) => (4096, 4),
            (b"AB3B" | b"AB3C" | b"IAB3" | b"FIB3" | b"R3FC", _) => (4096, 52),
            (b"BMA3", _) => (4096, 64),
            (m, _) if &m[..2] == b"IN" && m[2] != 0 => (512, 100),
            (_, [0x3D, 0xF1 | 0xFF]) => (4096, 12),
            _ => continue,
        };
        meta.push(Meta { at, len, crc, from: 0 });
    }
    // Il registro: guasti senza checksum da rimettere (non si verifica).
    let start = meta.len();
    storm(&mut img, &meta[..start], |img| {
        if let Ok(mut fs) = xfs::Xfs::open(View(img)) {
            walk_all(&mut fs, "", 0, &mut 60);
        }
        let _ = xfs::check(&mut View(img));
        let _ = xfs::repair(&mut haiku_vol::test::Mem::new(img.to_vec()));
    });
}

// ---- XFS formattato da noi ----

#[test]
fn xfs_formattato_da_noi() {
    use haiku_vol::test::Mem;
    for (mib, label) in [(300, "nuovo"), (1027, "dodici-lett.")] {
        let t = Temp::new(&format!("xf-{mib}"));
        let img = t.at("img");
        // Sopra resti di un altro volume.
        let mut mem = Mem::new(vec![0xA5; mib << 20]);
        xfs::format(&mut mem, label, 0x1234_5678_9ABC).unwrap();
        std::fs::write(&img, &mem.data).unwrap();
        run("xfs_repair", &["-n", &img]);
        healthy(xfs::check(&mut View(&mem.data)));
        let mut fs = xfs::Xfs::open(View(&mem.data)).unwrap();
        let i = fs.info().unwrap();
        assert_eq!((i.label.as_str(), i.read_only), (label, Some(Why::NotYet)));
        assert!(fs.list("/").unwrap().is_empty());
        if !mount(&t, &img, "loop") {
            return;
        }
        let mnt = t.0.join("mnt");
        let mut files = populate(&mnt);
        kernel_files(&mnt, &mut files);
        run("umount", &[&t.at("mnt")]);
        run("xfs_repair", &["-n", &img]);
        let data = std::fs::read(&img).unwrap();
        compare(&mut xfs::Xfs::open(View(&data)).unwrap(), &files);
        healthy(xfs::check(&mut View(&data)));
    }
    assert_eq!(xfs::format(&mut Mem::new(vec![0; 256 << 20]), "", 1), Err(Error::Full));
    assert_eq!(xfs::format(&mut Mem::new(vec![0; 300 << 20]), "tredici-lette", 1), Err(Error::Name));
}

// ---- Riparazione ----

type Fix = fn(&mut haiku_vol::test::Mem) -> Result<Report, Error>;

/// Ripara `bad`, anche con la corrente tolta a ogni settore scritto: rilanciando si arriva sempre
/// a un volume che lo strumento originale accetta.
fn repaired(t: &Temp, bad: &[u8], repair: Fix, tool: &[&str], what: &str) -> Vec<u8> {
    use haiku_vol::test::Mem;
    let p = t.at("rip");
    let accept = |data: &[u8]| {
        std::fs::write(&p, data).unwrap();
        let mut a = tool[1..].to_vec();
        a.push(&p);
        run(tool[0], &a);
    };
    let mut m = Mem::new(bad.to_vec());
    let r = repair(&mut m).unwrap();
    assert!(!r.ok() && r.problems.iter().all(|p| p.fixable), "{what}: {r:?}");
    accept(&m.data);
    let again = repair(&mut m).unwrap();
    assert!(again.ok(), "{what}: {again:?}");
    let total = m.written;
    for power in 0..total {
        let mut cut = Mem::new(bad.to_vec());
        cut.power = power;
        assert!(repair(&mut cut).is_err(), "{what}@{power}");
        cut.power = u64::MAX;
        repair(&mut cut).unwrap();
        assert!(repair(&mut cut).unwrap().ok(), "{what}@{power}");
        accept(&cut.data);
    }
    eprintln!("{what}: {total} settori, {:?}", r.problems.iter().map(|p| &p.what).collect::<Vec<_>>());
    m.data
}

/// Un guasto che non si sa trattare: non si scrive un solo settore.
fn untouched(bad: &[u8], repair: Fix, what: &str) {
    let mut m = haiku_vol::test::Mem::new(bad.to_vec());
    let r = repair(&mut m);
    assert!(m.written == 0 && r.as_ref().map_or(true, |r| r.problems.iter().any(|p| !p.fixable)), "{what}: {r:?}");
}

/// Cambia un campo big-endian di un'intestazione e rimette il checksum.
fn poke(img: &mut [u8], at: usize, crc: usize, field: usize, v: u32) {
    img[at + field..at + field + 4].copy_from_slice(&v.to_be_bytes());
    restamp(img, Meta { at, len: 512, crc, from: 0 });
}

#[test]
fn xfs_riparazione() {
    let t = Temp::new("xr");
    let (img, files) = mkxfs(&t, &[]);
    let tool = ["xfs_repair", "-n"];
    let agblocks = u32::from_be_bytes(img[84..88].try_into().unwrap()) as usize;
    let ag = |n: usize| n * agblocks * 4096;
    let same = |data: &[u8]| compare(&mut xfs::Xfs::open(View(data)).unwrap(), &files);

    let mut bad = img.clone();
    bad[..512].fill(0);
    assert!(xfs::Xfs::open(View(&bad)).is_err());
    assert!(!xfs::check(&mut View(&bad)).unwrap().ok());
    same(&repaired(&t, &bad, |d| xfs::repair(d), &tool, "superblocco azzerato"));

    let mut bad = img.clone();
    bad[60] ^= 1; // la radice, senza checksum giusto
    same(&repaired(&t, &bad, |d| xfs::repair(d), &tool, "superblocco guasto"));

    // Conti sbagliati: totali, gruppo 0 (spazio e inode), copia del gruppo 2.
    let mut bad = img.clone();
    poke(&mut bad, 0, 224, 148, 7);
    poke(&mut bad, 0, 224, 140, 9999);
    poke(&mut bad, 512, 216, 52, 3);
    poke(&mut bad, 512, 216, 56, 2);
    poke(&mut bad, 1024, 312, 28, 1);
    bad[ag(2) + 9] ^= 0xFF;
    same(&repaired(&t, &bad, |d| xfs::repair(d), &tool, "conteggi e copia"));

    // Con un guasto in più che non si sa trattare non si tocca niente.
    let root = xfs_root(&img);
    bad[root + 56] ^= 1;
    untouched(&bad, |d| xfs::repair(d), "radice rotta");
    // Senza le intestazioni del primo gruppo non si indovina.
    let mut bad = img.clone();
    bad[..1024].fill(0);
    untouched(&bad, |d| xfs::repair(d), "senza AGF");
    // Sopra un XFS è stato fatto un ext4: non si resuscita.
    let p = t.at("ext");
    std::fs::write(&p, &img).unwrap();
    run("mke2fs", &["-q", "-F", "-t", "ext4", &p]);
    untouched(&std::fs::read(&p).unwrap(), |d| xfs::repair(d), "riformattato ext4");
}

fn xfs_root(img: &[u8]) -> usize {
    u64::from_be_bytes(img[56..64].try_into().unwrap()) as usize * 512
}

#[test]
fn btrfs_riparazione() {
    let t = Temp::new("br");
    let (img, files) = mkbtrfs(&t, &["-m", "dup"]);
    let tool = ["btrfs", "check"];
    let same = |data: &[u8]| compare(&mut btrfs::Btrfs::open(View(data)).unwrap(), &files);
    const SB: usize = 0x1_0000;

    let mut bad = img.clone();
    bad[SB + 0x12B] ^= 1; // il nome, checksum sbagliato
    same(&repaired(&t, &bad, |d| btrfs::repair(d), &tool, "superblocco guasto"));
    let mut bad = img.clone();
    bad[SB..SB + 48].fill(0xEE); // resta la firma
    same(&repaired(&t, &bad, |d| btrfs::repair(d), &tool, "testa del superblocco"));
    let mut bad = img.clone();
    bad[SB..SB + 4096].fill(0);
    bad[SB + 32..SB + 48].copy_from_slice(&img[SB + 32..SB + 48]); // resta l'identificativo
    same(&repaired(&t, &bad, |d| btrfs::repair(d), &tool, "superblocco quasi azzerato"));
    let mut bad = img.clone();
    bad[0x400_0000 + 100] ^= 1;
    same(&repaired(&t, &bad, |d| btrfs::repair(d), &tool, "copia del superblocco"));

    // I blocchi d'albero in doppia copia: stesso indirizzo logico in due posti.
    let fsid = img[SB + 32..SB + 48].to_vec();
    let mut blocks: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for at in (0x10_0000..img.len() - 16384).step_by(4096) {
        if img[at + 32..at + 48] == fsid[..] && at != SB && at != 0x400_0000 && crc32c(&img[at + 32..at + 16384]).to_le_bytes() == img[at..at + 4] {
            blocks.entry(u64::from_le_bytes(img[at + 48..at + 56].try_into().unwrap())).or_default().push(at);
        }
    }
    // Solo quelli della generazione in uso (gli altri sono avanzi): la radice degli alberi.
    let root = u64::from_le_bytes(img[SB + 80..SB + 88].try_into().unwrap());
    let copies = blocks[&root].clone();
    assert_eq!(copies.len(), 2);
    for c in &copies {
        let mut bad = img.clone();
        bad[c + 200] ^= 1;
        same(&repaired(&t, &bad, |d| btrfs::repair(d), &tool, "una copia di un blocco"));
    }
    let mut bad = img.clone();
    copies.iter().for_each(|c| bad[c + 200] ^= 1);
    bad[0x400_0000 + 100] ^= 1;
    untouched(&bad, |d| btrfs::repair(d), "tutte le copie del blocco");
    let mut bad = img.clone();
    bad[SB..SB + 4096].fill(0);
    untouched(&bad, |d| btrfs::repair(d), "superblocco cancellato");
    let p = t.at("ext");
    std::fs::write(&p, &img).unwrap();
    run("mke2fs", &["-q", "-F", "-t", "ext4", &p]);
    untouched(&std::fs::read(&p).unwrap(), |d| btrfs::repair(d), "riformattato ext4");
}
