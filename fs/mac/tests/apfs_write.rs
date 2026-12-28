//! APFS scritto da noi, giudicato da `apfsck` (apfsprogs, solo come strumento esterno).
use haiku_macfs::{check_apfs, format_apfs, Apfs};
use haiku_vol::test::Mem;
use haiku_vol::{Disk, Error, Fs};
use std::os::unix::fs::FileExt;
use std::process::Command;

fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("haiku-apfsw-{}-{name}", std::process::id()))
}

/// `apfsck` senza una parola. `clean`: senza nemmeno i segni di un'interruzione (`-c`).
fn run(p: &std::path::Path, what: &str, clean: bool) {
    let o = Command::new("apfsck").arg(if clean { "-cuw" } else { "-uw" }).arg(p).output().expect("apfsck");
    let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success() && said.is_empty(), "{what}: {:?} {said} ({})", o.status, p.display());
}

fn fsck_file(p: &std::path::Path, what: &str) {
    run(p, what, true);
}

/// L'immagine in un file con i buchi.
fn judge(img: &[u8], p: &std::path::Path, what: &str, clean: bool) {
    let f = std::fs::File::create(p).unwrap();
    f.set_len(img.len() as u64).unwrap();
    for (i, b) in img.chunks(4096).enumerate() {
        if b != [0; 4096] {
            f.write_all_at(b, i as u64 * 4096).unwrap();
        }
    }
    run(p, what, clean);
}

fn fsck(img: &[u8], what: &str) {
    let p = temp(what);
    judge(img, &p, what, true);
    std::fs::remove_file(p).unwrap();
}

struct File(std::fs::File);
impl Disk for File {
    fn len(&self) -> u64 {
        self.0.metadata().unwrap().len()
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), Error> {
        self.0.read_exact_at(buf, off).map_err(|_| Error::Io)
    }
    fn write(&mut self, off: u64, data: &[u8]) -> Result<(), Error> {
        self.0.write_all_at(data, off).map_err(|_| Error::Io)
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

fn healthy(d: &mut impl Disk, what: &str) {
    let r = check_apfs(d).unwrap();
    assert!(r.ok(), "{what}: {r:?}");
}

const G: u64 = 1 << 30;

#[test]
fn formato() {
    for size in [G / 2, G / 2 + 4096 * 77, G - 4096, G, 4000 << 20, 4 * G, 20 * G, 70 * G, 200 * G, 1024 * G] {
        let p = temp("formato");
        let f = std::fs::File::options().read(true).write(true).create(true).truncate(true).open(&p).unwrap();
        f.set_len(size).unwrap();
        let mut d = File(f);
        format_apfs(&mut d, "Prova", 42).unwrap();
        fsck_file(&p, &format!("formato {size}"));
        healthy(&mut d, "formato");
        let mut fs = Apfs::open(d).unwrap();
        let i = fs.info().unwrap();
        assert_eq!((i.label.as_str(), i.total, i.read_only), ("Prova", size / 4096 * 4096, None));
        fs.mkdir("/a").unwrap();
        fs.write("/a/b", &[7; 100_000]).unwrap();
        fsck_file(&p, &format!("scritto {size}"));
        std::fs::remove_file(p).unwrap();
    }
}

fn blank() -> Mem {
    let mut d = Mem::new(vec![0; G as usize / 2]);
    format_apfs(&mut d, "Prova", 7).unwrap();
    d
}

fn text(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8 ^ seed).collect()
}

fn read(fs: &mut impl Fs, p: &str) -> Vec<u8> {
    let size = 1 << 22;
    let mut b = vec![0; size];
    let n = fs.read(p, 0, &mut b).unwrap();
    b.truncate(n);
    b
}

#[test]
fn scrittura() {
    let mut d = blank();
    let mut fs = Apfs::open(&mut d).unwrap();
    fs.mkdir("/Cartella").unwrap();
    fs.mkdir("/Cartella/Dentro").unwrap();
    fs.write("/vuoto", b"").unwrap();
    fs.write("/Cartella/città — 中.txt", &text(10_000, 1)).unwrap();
    assert_eq!(read(&mut fs, "/cartella/CITTA\u{300} — 中.TXT"), text(10_000, 1));
    assert_eq!(fs.mkdir("/CARTELLA"), Err(Error::Exists));
    assert_eq!(fs.mkdir("/Ελλ"), Err(Error::Name));
    assert_eq!(fs.remove("/Cartella"), Err(Error::NotEmpty));
    assert_eq!(fs.rename("/Cartella", "/Cartella/Dentro/x"), Err(Error::Name));
    assert_eq!(fs.rename("/vuoto", "/Cartella"), Err(Error::Exists));
    // Sostituire, rinominare (anche solo le maiuscole), spostare.
    fs.write("/Cartella/città — 中.txt", &text(5000, 2)).unwrap();
    fs.rename("/Cartella/città — 中.txt", "/Cartella/Dentro/lettera").unwrap();
    fs.rename("/Cartella/Dentro/lettera", "/Cartella/Dentro/Lettera").unwrap();
    fs.rename("/Cartella/Dentro", "/Spostata").unwrap();
    assert_eq!(read(&mut fs, "/Spostata/Lettera"), text(5000, 2));
    // A pezzi, con altre modifiche nel mezzo.
    let h = fs.create("/grande", false, None).unwrap();
    assert_eq!(fs.create("/altro", false, None), Err(Error::Busy));
    let big = text(3_000_000, 3);
    for (i, c) in big.chunks(70_001).enumerate() {
        fs.append(h, c).unwrap();
        if i % 9 == 0 {
            fs.mkdir(&format!("/mentre{i}")).unwrap();
        }
    }
    fs.close(h, true).unwrap();
    assert_eq!(read(&mut fs, "/grande"), big);
    let h = fs.create("/mai", false, None).unwrap();
    fs.append(h, &big).unwrap();
    fs.close(h, false).unwrap();
    assert_eq!(fs.list("/mai"), Err(Error::NotFound));
    // Tanti file: gli alberi crescono di livello; poi quasi tutti via.
    for i in 0..600 {
        fs.write(&format!("/Spostata/file numero {i}"), &text(i * 13 % 9000, i as u8)).unwrap();
    }
    drop(fs);
    fsck(&d.data, "molti");
    healthy(&mut d, "molti");
    let mut fs = Apfs::open(&mut d).unwrap();
    assert_eq!(fs.list("/Spostata").unwrap().len(), 601);
    for i in (0..600).step_by(97) {
        assert_eq!(read(&mut fs, &format!("/Spostata/file numero {i}")), text(i * 13 % 9000, i as u8));
    }
    for i in 0..600 {
        fs.remove(&format!("/Spostata/file numero {i}")).unwrap();
    }
    fs.remove("/grande").unwrap();
    fs.remove("/vuoto").unwrap();
    drop(fs);
    fsck(&d.data, "svuotato");
    healthy(&mut d, "svuotato");
}

/// Disco pieno: si rifiuta, si può ancora cancellare, niente si rompe.
#[test]
fn pieno() {
    let mut d = blank();
    let mut fs = Apfs::open(&mut d).unwrap();
    let block = vec![5u8; 16 << 20];
    let mut n = 0;
    let e = loop {
        match fs.write(&format!("/f{n}"), &block) {
            Ok(()) => n += 1,
            Err(e) => break e,
        }
    };
    assert_eq!(e, Error::Full);
    while fs.mkdir(&format!("/d{n}")).is_ok() && n < 100 {
        n += 1;
    }
    fs.remove("/f0").unwrap();
    fs.write("/dopo", &block).unwrap();
    drop(fs);
    fsck(&d.data, "pieno");
    healthy(&mut d, "pieno");
}

/// Su un volume di `mkapfs` (area dei salvataggi e disposizione non nostre).
#[test]
fn su_mkapfs() {
    for (i, opts) in [&[][..], &["-s"], &["-s", "-z"]].iter().enumerate() {
        let p = temp(&format!("su-mkapfs{i}"));
        std::fs::File::create(&p).unwrap().set_len(G).unwrap();
        assert!(Command::new("mkapfs").args(*opts).arg(&p).status().unwrap().success());
        let d = File(std::fs::File::options().read(true).write(true).open(&p).unwrap());
        let mut fs = Apfs::open(d).unwrap();
        for k in 0..80 {
            fs.mkdir(&format!("/d{k}")).unwrap();
            fs.write(&format!("/d{k}/f"), &text(9000, k)).unwrap();
        }
        fs.remove("/d1/f").unwrap();
        fsck_file(&p, "su mkapfs");
        std::fs::remove_file(p).unwrap();
    }
}

type Snap = Vec<(String, Option<Vec<u8>>)>;

fn snap(fs: &mut impl Fs, dir: &str, out: &mut Snap) {
    for e in fs.list(dir).unwrap() {
        let p = format!("{}/{}", dir.trim_end_matches('/'), e.name);
        if e.is_dir {
            out.push((p.clone(), None));
            snap(fs, &p, out);
        } else {
            let data = read(fs, &p);
            assert_eq!(data.len() as u64, e.size, "{p}");
            out.push((p, Some(data)));
        }
    }
}

fn state(d: &mut Mem) -> Snap {
    let mut s = Vec::new();
    snap(&mut Apfs::open(d).unwrap(), "/", &mut s);
    s.sort();
    s
}

/// Rimette il disco com'era, copiando solo i blocchi cambiati.
fn restore(d: &mut Mem, base: &[u8]) {
    for (a, b) in d.data.chunks_mut(4096).zip(base.chunks(4096)) {
        if a != b {
            a.copy_from_slice(b);
        }
    }
}

/// La corrente si toglie dopo ogni settore scritto: resta lo stato di prima o quello di dopo,
/// sano per noi e per `apfsck`, e ci si può scrivere ancora.
#[test]
fn corrente() {
    let mut d = blank();
    let mut fs = Apfs::open(&mut d).unwrap();
    fs.mkdir("/c").unwrap();
    fs.write("/c/vecchio", &text(9000, 1)).unwrap();
    fs.write("/c/altro", &text(100, 2)).unwrap();
    // Abbastanza voci da avere alberi a più nodi.
    for i in 0..60 {
        fs.write(&format!("/c/n{i}"), &text(50, i)).unwrap();
    }
    drop(fs);
    type Op = (&'static str, fn(&mut Apfs<&mut Mem>) -> Result<(), Error>);
    let ops: [Op; 7] = [
        ("crea", |f| f.write("/c/nuovo", &text(20_000, 3))),
        ("sostituisce", |f| f.write("/c/vecchio", &text(30_000, 4))),
        ("a pezzi", |f| {
            let h = f.create("/pezzi", false, None)?;
            for i in 0..4 {
                f.append(h, &text(3000, i))?;
            }
            f.close(h, true)
        }),
        ("cartella", |f| f.mkdir("/c/dir")),
        ("toglie", |f| f.remove("/c/vecchio")),
        ("rinomina", |f| f.rename("/c/vecchio", "/spostato")),
        ("formato nuovo nome", |f| f.rename("/c", "/C")),
    ];
    let base = d.data.clone();
    let before = state(&mut d);
    let p = temp("corrente");
    for (what, op) in ops {
        restore(&mut d, &base);
        d.written = 0;
        op(&mut Apfs::open(&mut d).unwrap()).unwrap();
        let (total, after) = (d.written, state(&mut d));
        assert_ne!(before, after, "{what}");
        let mut seen = [0, 0];
        for k in 0..total {
            restore(&mut d, &base);
            d.power = k;
            let r = Apfs::open(&mut d).and_then(|mut f| op(&mut f));
            d.power = u64::MAX;
            assert!(r.is_err(), "{what} {k}");
            let now = state(&mut d);
            assert!(now == before || now == after, "{what} {k}: né prima né dopo");
            seen[(now == after) as usize] += 1;
            healthy(&mut d, &format!("{what} {k}"));
            judge(&d.data, &p, &format!("{what} {k}"), false);
            Apfs::open(&mut d).unwrap().mkdir("/poi").unwrap();
            healthy(&mut d, &format!("{what} {k} poi"));
            judge(&d.data, &p, &format!("{what} {k} poi"), true);
        }
        println!("{what}: {total} tagli, {} vecchio, {} nuovo", seen[0], seen[1]);
    }
    std::fs::remove_file(p).unwrap();
}

/// Byte a caso nelle strutture (con le somme rifatte): niente crolli e, se il nostro controllo
/// dice sano, si scrive senza rovinare.
#[test]
#[ignore]
fn guasti() {
    let mut d = blank();
    let mut fs = Apfs::open(&mut d).unwrap();
    fs.mkdir("/c").unwrap();
    for i in 0..30 {
        fs.write(&format!("/c/n{i}"), &text(5000, i)).unwrap();
    }
    drop(fs);
    let base = d.data.clone();
    let used: Vec<usize> = (0..base.len() / 4096).filter(|i| base[i * 4096..][..4096] != [0; 4096]).collect();
    let p = temp("guasti");
    let mut s = 7u64;
    let mut rnd = move |n: usize| {
        s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (s >> 33) as usize % n
    };
    let (mut healthy_n, mut bad) = (0, Vec::new());
    for turn in 0..2500 {
        restore(&mut d, &base);
        let b = used[rnd(used.len())];
        let at = if turn % 2 == 0 { 32 + rnd(300) } else { 8 + rnd(4088) };
        d.data[b * 4096 + at] ^= 1 << rnd(8);
        seal(&mut d.data[b * 4096..][..4096]);
        let Ok(r) = check_apfs(&mut d) else { continue };
        if !r.ok() {
            continue;
        }
        let Ok(mut fs) = Apfs::open(&mut d) else { continue };
        if fs.mkdir("/dopo").is_err() {
            continue;
        }
        drop(fs);
        healthy_n += 1;
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(d.data.len() as u64).unwrap();
        for (i, c) in d.data.chunks(4096).enumerate() {
            if c != [0; 4096] {
                f.write_all_at(c, i as u64 * 4096).unwrap();
            }
        }
        let o = Command::new("apfsck").arg("-uw").arg(&p).output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        if !o.status.success() || !said.is_empty() {
            bad.push(format!("blocco {b} byte {at}: {}", said.trim()));
        }
    }
    println!("scritti {healthy_n}, apfsck contrario {}", bad.len());
    bad.sort_by_key(|l| l.split(':').nth(1).map(str::to_string));
    bad.dedup_by_key(|l| l.split(':').nth(1).map(str::to_string));
    for l in bad {
        println!("{l}");
    }
}

fn seal(b: &mut [u8]) {
    const M: u64 = 0xFFFF_FFFF;
    let (mut a, mut c) = (0u64, 0u64);
    for w in b[8..].chunks_exact(4) {
        a = (a + u32::from_le_bytes(w.try_into().unwrap()) as u64) % M;
        c = (c + a) % M;
    }
    let low = M - (a + c) % M;
    let sum = (M - (a + low) % M) << 32 | low;
    b[..8].copy_from_slice(&sum.to_le_bytes());
}
