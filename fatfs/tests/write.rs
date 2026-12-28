//! Scrittura, controllo e formattazione, verificati con gli strumenti originali su file immagine
//! (dosfstools, mtools, exfatprogs; senza, le prove che li usano si saltano). Corrente tolta dopo
//! ogni numero possibile di settori scritti.
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::process::Command;

use haiku_fatfs::{check, exfat, fat, repair, Vol};
use haiku_vol::test::Mem;
use haiku_vol::{Error, Fs, Why};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fmt {
    Fat16,
    Fat32,
    ExFat,
}
use Fmt::*;

fn have(tool: &str) -> bool {
    let ok = std::env::var("PATH").unwrap().split(':').chain(["/usr/sbin", "/sbin"]).any(|d| PathBuf::from(d).join(tool).exists());
    if !ok {
        eprintln!("manca {tool}: prova saltata");
    }
    ok
}

fn tools(f: Fmt) -> bool {
    let t = if f == ExFat { ["mkfs.exfat", "fsck.exfat"] } else { ["mkfs.fat", "fsck.fat"] };
    t.iter().all(|t| have(t))
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("haiku-fatfs-{}-{:?}-{name}", std::process::id(), std::thread::current().id()))
}

/// Il disco in un file (con i buchi).
fn save(path: &PathBuf, data: &[u8]) {
    let f = File::create(path).unwrap();
    f.set_len(data.len() as u64).unwrap();
    for (k, c) in data.chunks(4096).enumerate() {
        if c.iter().any(|&b| b != 0) {
            f.write_all_at(c, k as u64 * 4096).unwrap();
        }
    }
}

fn run(cmd: &mut Command) -> (bool, String) {
    let o = cmd.env("MTOOLS_SKIP_CHECK", "1").env("LC_ALL", "C.UTF-8").output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
}

fn fsck(f: Fmt, data: &[u8], what: &str) {
    if !tools(f) {
        return;
    }
    let p = temp("fsck.img");
    save(&p, data);
    let (ok, out) = run(Command::new(if f == ExFat { "fsck.exfat" } else { "fsck.fat" }).arg("-n").arg(&p));
    std::fs::remove_file(p).unwrap();
    assert!(ok, "{f:?} {what}:\n{out}");
}

/// Un volume vuoto fatto dallo strumento originale.
fn theirs(f: Fmt) -> Vec<u8> {
    let p = temp(&format!("mkfs-{f:?}.img"));
    let size: u64 = match f {
        Fat16 => 8 << 20,
        Fat32 => 34 << 20,
        ExFat => 8 << 20,
    };
    File::create(&p).unwrap().set_len(size).unwrap();
    let (ok, out) = match f {
        Fat16 => run(Command::new("mkfs.fat").args(["-F", "16", "-s", "1", "-n", "PROVA"]).arg(&p)),
        Fat32 => run(Command::new("mkfs.fat").args(["-F", "32", "-s", "1", "-n", "PROVA"]).arg(&p)),
        ExFat => run(Command::new("mkfs.exfat").args(["-c", "4K", "-L", "PROVA"]).arg(&p)),
    };
    assert!(ok, "{out}");
    let d = std::fs::read(&p).unwrap();
    std::fs::remove_file(p).unwrap();
    d
}

fn ours(f: Fmt) -> Vec<u8> {
    let size: usize = match f {
        Fat16 => 16 << 20,
        Fat32 => 300 << 20,
        ExFat => 64 << 20,
    };
    // Spazzatura all'inizio: il formato non deve contare su un disco azzerato.
    let mut d = Mem::new(vec![0; size]);
    d.data[..4 << 20].fill(0xA5);
    let format = if f == ExFat { exfat::format::<Mem> } else { fat::format::<Mem> };
    format(&mut d, "Nostro", 0x1234_5678).unwrap();
    d.data
}

fn open(data: Vec<u8>) -> Vol<Mem> {
    Vol::open(Mem::new(data)).unwrap()
}

fn get(v: &mut Vol<Mem>, path: &str) -> Option<Vec<u8>> {
    let mut b = vec![0; 100_000];
    match v.read(path, 0, &mut b) {
        Ok(n) => {
            b.truncate(n);
            Some(b)
        }
        Err(Error::NotFound) => None,
        Err(e) => panic!("{path}: {e:?}"),
    }
}

fn blob(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i / 7) as u8 ^ seed).collect()
}

fn ok(data: &mut Vec<u8>) {
    let mut m = Mem::new(std::mem::take(data));
    let r = check(&mut m).unwrap();
    assert!(r.ok(), "{:?}", r.problems);
    assert_eq!(m.written, 0);
    *data = m.data;
}

fn exercise(f: Fmt, data: Vec<u8>, label: &str) {
    let mut v = open(data);
    let info = v.info().unwrap();
    assert_eq!((info.label.as_str(), info.read_only), (label, None), "{f:?}");
    v.mkdir("/Cartella lunga è").unwrap();
    v.mkdir("/Cartella lunga è/SOTTO").unwrap();
    // Abbastanza nomi da far crescere la cartella, e da avere alias 8.3 ripetuti.
    for k in 0..200 {
        v.write(&format!("/Cartella lunga è/un file dal nome piuttosto lungo {k}.txt"), &blob(k * 13, k as u8)).unwrap();
    }
    v.write("/A.TXT", b"ciao").unwrap();
    v.write("/a.txt", &blob(50_000, 1)).unwrap(); // lo stesso file
    v.write("/vuoto", b"").unwrap();
    v.write(&format!("/{}", "n".repeat(255)), b"x").unwrap();
    assert_eq!(get(&mut v, "/A.txt").unwrap(), blob(50_000, 1));
    let mut part = [0; 100];
    assert_eq!(v.read("/a.txt", 49_950, &mut part).unwrap(), 50);
    assert_eq!(part[..50], blob(50_000, 1)[49_950..]);
    for k in (0..200).step_by(2) {
        v.remove(&format!("/cartella LUNGA È/un file dal nome piuttosto lungo {k}.txt")).unwrap();
    }
    assert_eq!(v.remove("/Cartella lunga è"), Err(Error::NotEmpty));
    assert_eq!(v.rename("/vuoto", "/a.txt"), Err(Error::Exists));
    assert_eq!(v.rename("/Cartella lunga è", "/Cartella lunga è/SOTTO/x"), Err(Error::Name));
    assert_eq!(v.write("/no:", b""), Err(Error::Name));
    assert_eq!(v.write("/SOTTO/x", b""), Err(Error::NotFound));
    v.rename("/a.txt", "/A.txt").unwrap();
    v.rename("/A.txt", "/Cartella lunga è/SOTTO/spostato.bin").unwrap();
    v.rename("/Cartella lunga è/SOTTO", "/SOTTO").unwrap();
    assert_eq!(get(&mut v, "/SOTTO/spostato.bin").unwrap(), blob(50_000, 1));
    assert_eq!(v.list("/Cartella lunga è").unwrap().len(), 100);
    let free = v.info().unwrap().free;
    assert!(matches!(v.write("/enorme", &vec![0; free as usize + 1]), Err(Error::Full)));
    assert_eq!(v.info().unwrap().read_only, None);
    let mut data = v.disk.data;
    ok(&mut data);
    fsck(f, &data, "dopo le scritture");
    let mut v = open(data);
    assert_eq!(get(&mut v, "/Cartella lunga è/un file dal nome piuttosto lungo 199.txt").unwrap(), blob(199 * 13, 199));
}

#[test]
fn our_volumes() {
    for f in [Fat16, Fat32, ExFat] {
        let mut d = ours(f);
        ok(&mut d);
        fsck(f, &d, "appena formattato");
        exercise(f, d, if f == ExFat { "Nostro" } else { "NOSTRO" });
    }
}

#[test]
fn their_volumes() {
    for f in [Fat16, Fat32, ExFat] {
        if tools(f) {
            let mut d = theirs(f);
            ok(&mut d);
            exercise(f, d, "PROVA");
        }
    }
}

/// mtools legge ciò che scriviamo, e noi ciò che scrive mtools.
#[test]
fn mtools() {
    if !have("mcopy") {
        return;
    }
    for f in [Fat16, Fat32] {
        if !tools(f) {
            continue;
        }
        let mut v = open(theirs(f));
        v.mkdir("/Dir nostra").unwrap();
        v.write("/Dir nostra/Nome lungo è ù.txt", &blob(5000, 3)).unwrap();
        v.write("/BREVE.TXT", b"breve").unwrap();
        let (img, out) = (temp("m.img"), temp("m.out"));
        save(&img, &v.disk.data);
        let mt = |tool: &str, args: &[&str]| {
            let (ok, text) = run(Command::new(tool).arg("-i").arg(&img).args(args));
            assert!(ok, "{tool} {args:?}: {text}");
            text
        };
        mt("mcopy", &["-n", "::Dir nostra/Nome lungo è ù.txt", out.to_str().unwrap()]);
        assert_eq!(std::fs::read(&out).unwrap(), blob(5000, 3));
        assert_eq!(mt("mtype", &["::BREVE.TXT"]), "breve");
        std::fs::write(&out, blob(7000, 9)).unwrap();
        mt("mcopy", &[out.to_str().unwrap(), "::Dir nostra/scritto da loro, nome lungo.bin"]);
        mt("mmd", &["::Loro"]);
        let mut v = open(std::fs::read(&img).unwrap());
        assert_eq!(v.info().unwrap().read_only, None);
        assert_eq!(get(&mut v, "/Dir nostra/scritto da loro, nome lungo.bin").unwrap(), blob(7000, 9));
        v.rename("/Dir nostra/scritto da loro, nome lungo.bin", "/Loro/preso.bin").unwrap();
        v.remove("/BREVE.TXT").unwrap();
        fsck(f, &v.disk.data, "misto");
        std::fs::remove_file(img).unwrap();
        std::fs::remove_file(out).unwrap();
    }
}

#[test]
fn dirty_is_read_only() {
    for f in [Fat16, Fat32, ExFat] {
        let mut d = ours(f);
        let (o, bit) = match f {
            Fat16 => (37, 1),
            Fat32 => (65, 1),
            ExFat => (106, 2),
        };
        d[o] |= bit;
        let mut v = open(d);
        assert_eq!(v.write("/x", b"x"), Err(Error::ReadOnly(Why::Dirty)));
        assert_eq!(v.disk.written, 0);
        let mut m = v.disk;
        assert!(!check(&mut m).unwrap().ok());
        assert_eq!(m.written, 0);
        repair(&mut m).unwrap();
        ok(&mut m.data);
        fsck(f, &m.data, "riparato");
    }
}

/// Taglia la corrente a ogni settore di `op`; dopo la riparazione `verify` guarda i file.
fn cut(f: Fmt, what: &str, base: &[u8], op: impl Fn(&mut Vol<Mem>) -> Result<(), Error>, verify: impl Fn(&mut Vol<Mem>) -> bool) {
    let mut v = open(base.to_vec());
    op(&mut v).unwrap();
    let total = v.disk.written;
    for k in 0..=total {
        let mut v = open(base.to_vec());
        v.disk.power = k;
        // A `total` i settori ci sono tutti, ma l'ultima barriera manca.
        assert!(op(&mut v).is_err());
        let mut m = v.disk;
        m.power = u64::MAX;
        let r = repair(&mut m).unwrap();
        assert!(r.problems.iter().all(|p| p.fixable), "{f:?} {what} {k}/{total}: {:?}", r.problems);
        ok(&mut m.data);
        fsck(f, &m.data, &format!("{what}, corrente tolta a {k}/{total}"));
        let mut v = open(m.data);
        assert_eq!(v.info().unwrap().read_only, None);
        assert!(verify(&mut v), "{f:?} {what} {k}/{total}");
    }
}

#[test]
fn power_cut() {
    for f in [Fat16, Fat32, ExFat] {
        if !tools(f) {
            continue;
        }
        let (old, new) = (blob(9000, 1), blob(12_000, 2));
        let mut v = open(theirs(f));
        let name = "/d/un nome lungo abbastanza da occupare più voci di cartella, proprio tante.txt";
        v.mkdir("/d").unwrap();
        v.mkdir("/e").unwrap();
        v.mkdir("/d/sub").unwrap();
        v.write("/d/sub/dentro", &old).unwrap();
        v.write(name, &old).unwrap();
        let base = v.disk.data.clone();
        let other = |v: &mut Vol<Mem>| get(v, "/d/sub/dentro").or_else(|| get(v, "/e/sub/dentro")).unwrap() == blob(9000, 1);

        cut(f, "sostituzione", &base, |v| v.write(name, &new), |v| {
            let x = get(v, name).unwrap();
            other(v) && (x == old || x == new)
        });
        cut(f, "file nuovo", &base, |v| v.write("/e/Nuovo file.bin", &new), |v| other(v) && get(v, name).unwrap() == old && get(v, "/e/Nuovo file.bin").is_none_or(|x| x == new));
        for to in ["/d/Altro nome ancora più lungo di prima, per stare in settori diversi.txt", "/e/x"] {
            cut(f, "spostamento", &base, |v| v.rename(name, to), |v| {
                let (a, b) = (get(v, name), get(v, to));
                other(v) && a.is_some() != b.is_some() && a.or(b).unwrap() == old
            });
        }
        let up = name.to_uppercase().replace("/D/", "/d/");
        cut(f, "solo maiuscole", &base, |v| v.rename(name, &up), |v| other(v) && get(v, name).unwrap() == old && v.list("/d").unwrap().len() == 2);
        cut(f, "spostamento di cartella", &base, |v| v.rename("/d/sub", "/e/sub"), |v| other(v) && v.list("/d/sub").is_ok() != v.list("/e/sub").is_ok());
        cut(f, "cancellazione", &base, |v| v.remove(name), |v| other(v) && get(v, name).is_none_or(|x| x == old));
        cut(f, "cartella nuova", &base, |v| v.mkdir("/d/Cartella nuova"), |v| other(v) && get(v, name).unwrap() == old);

        // Con la cartella quasi piena il file nuovo la fa crescere (exFAT: e cambia la sua voce).
        let mut v = open(base.clone());
        let mut n = 0;
        let full = loop {
            let before = v.disk.data.clone();
            let free = v.info().unwrap().free;
            v.write(&format!("/d/riempitivo {n}"), b"").unwrap();
            if v.info().unwrap().free < free {
                break before;
            }
            n += 1;
        };
        cut(f, "crescita", &full, |v| v.write(&format!("/d/riempitivo {n}"), b""), |v| other(v) && get(v, name).unwrap() == old && get(v, "/d/riempitivo 0").is_some());
    }
}

/// Altri possono lasciare un gruppo di voci exFAT a cavallo di due settori: va spostato prima
/// di cambiarlo, senza mai perderlo.
#[test]
fn power_cut_straddle() {
    if !tools(ExFat) {
        return;
    }
    let mut v = open(theirs(ExFat));
    v.write("/a cavallo", &blob(9000, 1)).unwrap();
    let mut d = v.disk.data;
    let at = (0..d.len()).step_by(32).find(|&i| d[i] == 0x85 && d[i + 32] == 0xC0).unwrap();
    let set = d[at..at + 96].to_vec();
    let slot = at % 512 / 32;
    for i in slot..15 {
        d[at / 512 * 512 + i * 32] = 0x05;
    }
    let to = at / 512 * 512 + 15 * 32;
    d[to..to + 96].copy_from_slice(&set);
    ok(&mut d);
    fsck(ExFat, &d, "a cavallo");
    let new = blob(12_000, 2);
    cut(ExFat, "sostituzione a cavallo", &d, |v| v.write("/a cavallo", &new), |v| {
        let x = get(v, "/a cavallo").unwrap();
        x == blob(9000, 1) || x == new
    });
}

#[test]
fn full_root() {
    let mut v = open(ours(Fat16));
    let full = (0..600).find_map(|k| v.write(&format!("/{k}"), b"x").err());
    assert_eq!(full, Some(Error::Full));
    assert_eq!(v.info().unwrap().read_only, None);
    ok(&mut v.disk.data);
    fsck(Fat16, &v.disk.data, "radice piena");
}

#[test]
fn a_pezzi() {
    for f in [Fat16, Fat32, ExFat] {
        if !tools(f) {
            continue;
        }
        let new = blob(70_000, 3);
        let copy = |v: &mut Vol<Mem>, path: &str| {
            let h = v.create(path, true, Some(new.len() as u64))?;
            for p in new.chunks(3000) {
                v.append(h, p)?;
            }
            v.close(h, true)
        };
        let mut v = open(theirs(f));
        v.write("/vecchio", &blob(9000, 1)).unwrap();
        let free = v.info().unwrap().free;
        // Abbandonato: non resta niente; un secondo scrittore aspetta.
        let h = v.create("/vecchio", true, None).unwrap();
        assert_eq!(v.create("/altro", false, None), Err(Error::Busy));
        v.append(h, &new).unwrap();
        v.close(h, false).unwrap();
        assert_eq!((v.info().unwrap().free, get(&mut v, "/vecchio").unwrap()), (free, blob(9000, 1)));
        assert_eq!(v.create("/vecchio", false, None), Err(Error::Exists));
        let base = v.disk.data.clone();
        copy(&mut v, "/vecchio").unwrap();
        assert_eq!(get(&mut v, "/vecchio").unwrap(), new);
        ok(&mut v.disk.data);
        fsck(f, &v.disk.data, "scrittura a pezzi");
        cut(f, "a pezzi", &base, |v| copy(v, "/vecchio"), |v| {
            let x = get(v, "/vecchio").unwrap();
            x == blob(9000, 1) || x == new
        });
    }
}
