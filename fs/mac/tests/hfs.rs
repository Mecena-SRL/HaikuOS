//! Prove su immagini, giudicate da fsck.hfsplus; il contenuto riletto anche da 7z, un secondo lettore.
use haiku_macfs::{check, format, repair, Hfs};
use haiku_vol::test::Mem;
use haiku_vol::{Disk, Error, Fs, Why};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::Command;
use std::rc::Rc;

fn temp(name: &str) -> String {
    let t = std::thread::current().name().unwrap_or("x").replace(':', "-");
    std::env::temp_dir().join(format!("haiku-mac-{}-{t}-{name}", std::process::id())).to_str().unwrap().into()
}

fn run(tool: &str, args: &[&str]) -> (i32, String) {
    let o = Command::new(tool).args(args).output().expect(tool);
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn fsck(img: &[u8], what: &str) {
    let p = temp("fsck.img");
    std::fs::write(&p, img).unwrap();
    let (code, text) = run("fsck.hfsplus", &["-fn", &p]);
    std::fs::remove_file(&p).unwrap();
    assert!(code == 0 && text.contains("appears to be OK") && !text.contains("needs to be"), "{what}: {code}\n{text}");
}

/// Copia dell'intestazione spenta: fsck.hfsplus vede solo quella da rifare, e rifatta da lui il resto è intatto.
fn copy_only(img: &[u8], what: &str) {
    let p = temp("copy.img");
    std::fs::write(&p, img).unwrap();
    let (_, text) = run("fsck.hfsplus", &["-fn", &p]);
    for bad in ["Invalid", "Incorrect", "Missing", "Overlapped", "Illegal", "Unused node"] {
        assert!(!text.contains(bad), "{what}:\n{text}");
    }
    let (code, text) = run("fsck.hfsplus", &["-fy", &p]);
    assert_eq!(code, 0, "{what}:\n{text}");
    fsck(&std::fs::read(&p).unwrap(), what);
    std::fs::remove_file(&p).unwrap();
}

fn mkfs(mib: usize, opts: &[&str]) -> Vec<u8> {
    let p = temp("mk.img");
    std::fs::File::create(&p).unwrap().set_len((mib as u64) << 20).unwrap();
    let mut a = opts.to_vec();
    a.extend(["-v", "Prova", &p]);
    let (code, text) = run("mkfs.hfsplus", &a);
    assert_eq!(code, 0, "{text}");
    let v = std::fs::read(&p).unwrap();
    std::fs::remove_file(&p).unwrap();
    v
}

fn ours(mib: usize) -> Vec<u8> {
    let mut m = Mem::new(vec![0xA5; mib << 20]);
    format(&mut m, "Prova", 7).unwrap();
    m.data
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Mem>>);
impl Shared {
    fn new(img: &[u8]) -> Shared {
        Shared(Rc::new(RefCell::new(Mem::new(img.to_vec()))))
    }
    fn image(&self) -> Vec<u8> {
        self.0.borrow().data.clone()
    }
}
impl Disk for Shared {
    fn len(&self) -> u64 {
        self.0.borrow().len()
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), Error> {
        self.0.borrow_mut().read(off, buf)
    }
    fn write(&mut self, off: u64, data: &[u8]) -> Result<(), Error> {
        self.0.borrow_mut().write(off, data)
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.0.borrow_mut().flush()
    }
}

fn content(seed: usize, len: usize) -> Vec<u8> {
    (0..len as u32).map(|x| (x.wrapping_mul(2_654_435_761) >> 13 ^ seed as u32) as u8).collect()
}

fn all(fs: &mut impl Fs, path: &str, size: u64) -> Vec<u8> {
    let mut v = vec![0; size as usize];
    let mut at = 0;
    // A pezzi di misura scomoda, per provare lo scorrimento.
    while at < v.len() {
        let end = (at + 70_001).min(v.len());
        let n = fs.read(path, at as u64, &mut v[at..end]).unwrap();
        assert!(n > 0);
        at += n;
    }
    assert_eq!(fs.read(path, size, &mut [0; 8]).unwrap(), 0);
    v
}

type Snap = BTreeMap<String, Option<Vec<u8>>>;

fn walk(fs: &mut impl Fs, dir: &str, out: &mut Snap) {
    for e in fs.list(dir).unwrap() {
        let p = format!("{}/{}", dir.trim_end_matches('/'), e.name);
        if e.is_dir {
            out.insert(p.clone(), None);
            walk(fs, &p, out);
        } else {
            let d = all(fs, &p, e.size);
            out.insert(p, Some(d));
        }
    }
}

fn snap(img: &[u8]) -> Snap {
    let mut s = Snap::new();
    walk(&mut Hfs::open(Mem::new(img.to_vec())).unwrap(), "/", &mut s);
    s
}

fn healthy(img: &[u8], what: &str) {
    let r = check(&mut Mem::new(img.to_vec())).unwrap();
    assert!(r.ok(), "{what}: {r:?}");
    fsck(img, what);
}

/// I file visti da 7z devono essere quelli visti da noi.
fn seven(img: &[u8]) {
    let (p, out) = (temp("7z.hfs"), temp("7z.out"));
    std::fs::write(&p, img).unwrap();
    let (code, text) = run("7z", &["x", "-y", &format!("-o{out}"), &p]);
    assert_eq!(code, 0, "{text}");
    let top = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().path()).find(|p| p.ends_with("Prova")).unwrap_or(out.clone().into());
    for (name, data) in snap(img) {
        let Some(data) = data else { continue };
        // 7z lascia i nomi scomposti e i `/` del disco come `_`: si confrontano solo i nomi ASCII.
        if name.is_ascii() && !name.contains(':') {
            assert!(std::fs::read(top.join(&name[1..])).unwrap() == data, "7z: {name}");
        }
    }
    std::fs::remove_dir_all(&out).unwrap();
    std::fs::remove_file(&p).unwrap();
}

fn exercise(img: Vec<u8>, what: &str) {
    healthy(&img, &format!("{what} vuoto"));
    let d = Shared::new(&img);
    let mut fs = Hfs::open(d.clone()).unwrap();
    assert_eq!(fs.info().unwrap().read_only, None, "{what}");
    assert_eq!(fs.info().unwrap().label, "Prova");
    let mut want = Snap::new();
    fs.mkdir("/Cartella").unwrap();
    fs.mkdir("/Cartella/sotto").unwrap();
    want.insert("/Cartella".into(), None);
    want.insert("/Cartella/sotto".into(), None);
    let big = content(1, 5 << 20);
    for (n, data) in [("/grande", big.clone()), ("/vuoto", vec![]), ("/Cartella/uno", content(2, 4096)), ("/Cartella/sotto/Perché così — Æ.txt", content(3, 10))] {
        fs.write(n, &data).unwrap();
        want.insert(n.into(), Some(data));
    }
    // Abbastanza voci per più livelli di indice.
    fs.mkdir("/tanti").unwrap();
    want.insert("/tanti".into(), None);
    for i in 0..700 {
        let n = format!("/tanti/{}-{i:04}-{}", if i % 2 == 0 { "File" } else { "file" }, "x".repeat(i % 90));
        let data = content(i, i % 7 * 100);
        fs.write(&n, &data).unwrap();
        want.insert(n, Some(data));
    }
    healthy(&d.image(), &format!("{what} pieno"));
    // A pezzi, con altre operazioni in mezzo.
    let h = fs.create("/a-pezzi", false, None).unwrap();
    assert_eq!(fs.create("/altro", false, None), Err(Error::Busy));
    for c in big.chunks(12_345).take(100) {
        fs.append(h, c).unwrap();
    }
    fs.mkdir("/in-mezzo").unwrap();
    fs.remove("/grande").unwrap();
    for c in big.chunks(12_345).skip(100) {
        fs.append(h, c).unwrap();
    }
    fs.close(h, true).unwrap();
    want.remove("/grande");
    want.insert("/in-mezzo".into(), None);
    want.insert("/a-pezzi".into(), Some(big.clone()));
    let h = fs.create("/buttato", false, None).unwrap();
    fs.append(h, &big).unwrap();
    fs.close(h, false).unwrap();

    assert_eq!(fs.mkdir("/cartella"), if what == "mkfs -s" { Ok(()) } else { Err(Error::Exists) });
    if what == "mkfs -s" {
        fs.remove("/cartella").unwrap();
    }
    assert_eq!(fs.remove("/Cartella"), Err(Error::NotEmpty));
    assert_eq!(fs.rename("/Cartella", "/Cartella/sotto/x"), Err(Error::Name));
    assert_eq!(fs.write("/Ω", b""), Err(Error::Name));
    fs.rename("/Cartella/sotto", "/in-mezzo/spostata").unwrap();
    fs.rename("/Cartella/uno", "/Cartella/UNO").unwrap();
    fs.write("/vuoto", b"ora pieno").unwrap();
    let s = want.remove("/Cartella/sotto").unwrap();
    want.insert("/in-mezzo/spostata".into(), s);
    let f = want.remove("/Cartella/sotto/Perché così — Æ.txt").unwrap();
    want.insert("/in-mezzo/spostata/Perché così — Æ.txt".into(), f);
    let f = want.remove("/Cartella/uno").unwrap();
    want.insert("/Cartella/UNO".into(), f);
    want.insert("/vuoto".into(), Some(b"ora pieno".to_vec()));
    for n in want.keys().filter(|k| k.starts_with("/tanti/")).cloned().collect::<Vec<_>>().into_iter().step_by(2) {
        fs.remove(&n).unwrap();
        want.remove(&n);
    }
    let img = d.image();
    healthy(&img, &format!("{what} fine"));
    assert!(snap(&img) == want, "{what}: contenuto diverso");
    seven(&img);
}

#[test]
fn nostro() {
    exercise(ours(48), "nostro");
}

#[test]
fn di_mkfs() {
    exercise(mkfs(48, &[]), "mkfs");
}

#[test]
fn con_registro() {
    exercise(mkfs(48, &["-J"]), "mkfs -J");
}

#[test]
fn con_maiuscole() {
    exercise(mkfs(48, &["-s"]), "mkfs -s");
}

#[test]
fn pieno() {
    let d = Shared::new(&ours(8));
    let mut fs = Hfs::open(d.clone()).unwrap();
    let mut n = 0;
    loop {
        match fs.write(&format!("/f{n}"), &content(n, 300_000)) {
            Ok(()) => n += 1,
            Err(e) => {
                assert_eq!(e, Error::Full);
                break;
            }
        }
    }
    assert!(n > 10);
    // Da pieno si cancella ancora.
    for i in 0..n {
        fs.remove(&format!("/f{i}")).unwrap();
    }
    healthy(&d.image(), "pieno");
}

/// La corrente tolta dopo ogni settore scritto: prima o dopo l'operazione, mai a metà.
fn cuts(start: Vec<u8>, what: &str) {
    type Op = fn(&mut Hfs<Shared>) -> Result<(), Error>;
    let ops: [(&str, Op); 6] = [
        ("mkdir", |f| f.mkdir("/nuova")),
        ("write", |f| f.write("/nuova/file", &content(5, 9000))),
        ("replace", |f| f.write("/nuova/file", &content(6, 3000))),
        ("rename", |f| f.rename("/nuova/file", "/spostato")),
        ("remove", |f| f.remove("/spostato")),
        ("rmdir", |f| f.remove("/nuova")),
    ];
    let mut img = start;
    for (name, op) in ops {
        let d = Shared::new(&img);
        op(&mut Hfs::open(d.clone()).unwrap()).unwrap();
        let (after, sectors) = (d.image(), d.0.borrow().written);
        healthy(&after, name);
        let (old, new) = (snap(&img), snap(&after));
        let (mut olds, mut news) = (0, 0);
        for cut in 0..sectors {
            let d = Shared::new(&img);
            d.0.borrow_mut().power = cut;
            let _ = op(&mut Hfs::open(d.clone()).unwrap());
            let got = d.image();
            let what = format!("{what} {name} taglio {cut}/{sectors}");
            let s = snap(&got);
            assert!(s == old || s == new, "{what}");
            if s == old {
                olds += 1;
            } else {
                news += 1;
            }
            // Al più resta da rifare la copia dell'intestazione: tutto il resto è a posto.
            let r = check(&mut Mem::new(got.clone())).unwrap();
            if r.ok() {
                fsck(&got, &what);
            } else {
                assert!(r.problems.len() == 1 && r.problems[0].what.starts_with("La copia"), "{what}: {r:?}");
                let n = got.len();
                assert!(got[n - 1024..n - 512].iter().all(|&b| b == 0), "{what}");
                copy_only(&got, &what);
                let mut m = Mem::new(got);
                repair(&mut m).unwrap();
                healthy(&m.data, &what);
                assert!(snap(&m.data) == s, "{what}");
            }
        }
        println!("{what} {name}: {sectors} tagli, {olds} vecchi, {news} nuovi");
        img = after;
    }
}

#[test]
fn corrente_nostro() {
    cuts(ours(8), "nostro");
}

#[test]
fn corrente_registro() {
    cuts(mkfs(8, &["-J", "-c", "c=16,a=16,e=16"]), "mkfs -J");
}

#[test]
fn sporco_e_riparazione() {
    let d = Shared::new(&mkfs(16, &[]));
    let mut fs = Hfs::open(d.clone()).unwrap();
    fs.mkdir("/a").unwrap();
    fs.write("/a/b", &content(1, 100_000)).unwrap();
    let good = d.image();
    let want = snap(&good);
    let both = |img: &mut Vec<u8>, at: usize, v: &[u8]| {
        let n = img.len();
        img[1024 + at..][..v.len()].copy_from_slice(v);
        img[n - 1024 + at..][..v.len()].copy_from_slice(v);
    };
    let repaired = |mut img: Vec<u8>, what: &str| {
        let mut m = Mem::new(img);
        let r = repair(&mut m).unwrap();
        assert!(!r.ok() && r.problems.iter().all(|p| p.fixable), "{what}: {r:?}");
        img = m.data;
        healthy(&img, what);
        assert!(snap(&img) == want, "{what}");
    };
    // Non smontato bene: sola lettura finché non si ripara.
    let mut img = good.clone();
    both(&mut img, 4, &[0, 0, 0, 0]);
    let mut fs = Hfs::open(Mem::new(img.clone())).unwrap();
    assert_eq!(fs.info().unwrap().read_only, Some(Why::Dirty));
    assert_eq!(fs.mkdir("/x"), Err(Error::ReadOnly(Why::Dirty)));
    repaired(img, "sporco");
    // Conteggi sbagliati.
    let mut img = good.clone();
    both(&mut img, 32, &[0, 0, 0, 99, 0, 0, 0, 99]);
    both(&mut img, 48, &[0, 0, 0, 1]);
    both(&mut img, 64, &[0, 0, 0, 16]);
    repaired(img, "conteggi");
    // Mappa dei blocchi azzerata.
    let mut img = good.clone();
    let at = u32::from_be_bytes(img[1024 + 128..][..4].try_into().unwrap()) as usize * 4096;
    img[at..at + 512].fill(0);
    repaired(img, "mappa");
    // Intestazione principale distrutta.
    let mut img = good.clone();
    img[1024..1536].fill(0);
    assert_eq!(Hfs::open(Mem::new(img.clone())).unwrap().info().unwrap().read_only, Some(Why::Dirty));
    repaired(img, "intestazione");
    // Catalogo distrutto: non si scrive niente.
    let mut img = good.clone();
    let at = u32::from_be_bytes(img[1024 + 288..][..4].try_into().unwrap()) as usize * 4096;
    img[at + 4096..at + 16384].fill(0x5A);
    let mut m = Mem::new(img.clone());
    let r = repair(&mut m).unwrap();
    assert!(r.problems.iter().any(|p| !p.fixable), "{r:?}");
    assert!(m.data == img);
}

/// Registro con modifiche in sospeso: sola lettura e nessuna riparazione.
#[test]
fn registro_pieno() {
    let mut img = mkfs(16, &["-J"]);
    let be = |b: &[u8], at: usize| u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let info = be(&img, 1024 + 12) * be(&img, 1024 + 40);
    let journal = be(&img, info + 40);
    if be(&img, info) & 4 != 0 {
        // Da inizializzare: si toglie il segno e si scrive una testa con inizio diverso da fine.
        img[info + 3] &= !4;
        img[journal..journal + 4].copy_from_slice(&0x4A4E_4C78u32.to_le_bytes());
    }
    img[journal + 8] ^= 1;
    let mut fs = Hfs::open(Mem::new(img.clone())).unwrap();
    assert_eq!(fs.info().unwrap().read_only, Some(Why::Dirty));
    assert_eq!(fs.write("/x", b""), Err(Error::ReadOnly(Why::Dirty)));
    let mut m = Mem::new(img.clone());
    assert!(repair(&mut m).unwrap().problems.iter().any(|p| !p.fixable));
    assert!(m.data == img);
}

/// Byte a caso: errori sì, mai un crollo.
#[test]
fn rotti() {
    let d = Shared::new(&ours(8));
    let mut fs = Hfs::open(d.clone()).unwrap();
    fs.mkdir("/a").unwrap();
    for i in 0..40 {
        fs.write(&format!("/a/{i}"), &content(i, 100)).unwrap();
    }
    let good = d.image();
    let full: Vec<usize> = (0..good.len() / 512).filter(|i| good[i * 512..][..512].iter().any(|&c| c != 0 && c != 0xA5)).collect();
    let mut s = 7u32;
    let mut rnd = move || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (s >> 8) as usize
    };
    for turn in 0..1500 {
        let mut img = good.clone();
        for _ in 0..1 + turn % 6 {
            let at = full[rnd() % full.len()] * 512 + rnd() % 512;
            img[at] = if turn % 3 == 0 { 0xFF } else { rnd() as u8 };
        }
        let mut m = Mem::new(img.clone());
        let _ = check(&mut m);
        let _ = repair(&mut m);
        if let Ok(mut fs) = Hfs::open(Mem::new(img)) {
            let _ = fs.info();
            for e in fs.list("/a").unwrap_or_default().iter().take(5) {
                let _ = fs.read(&format!("/a/{}", e.name), 0, &mut [0; 200]);
            }
            let _ = fs.write("/a/nuovo", b"abc");
            let _ = fs.remove("/a/1");
        }
    }
}

#[test]
fn misure() {
    for len in [4 << 20, (10 << 20) + 512, (10 << 20) + 2048, (11 << 20) - 512, 200 << 20] {
        let mut m = Mem::new(vec![0; len]);
        format(&mut m, "Perché", 1).unwrap();
        healthy(&m.data, &format!("{len}"));
        let d = Shared::new(&m.data);
        let mut fs = Hfs::open(d.clone()).unwrap();
        assert_eq!(fs.info().unwrap().label, "Perché");
        fs.write("/x", &content(1, 1 << 20)).unwrap();
        healthy(&d.image(), &format!("{len} con un file"));
    }
    assert!(format(&mut Mem::new(vec![0; 1 << 20]), "x", 1).is_err());
}
