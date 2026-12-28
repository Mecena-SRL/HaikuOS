//! Prove su immagini, giudicate dagli strumenti originali: mke2fs, e2fsck, debugfs.
use haiku_ext::{check, format, format_as, repair, Ext};
use haiku_vol::test::Mem;
use haiku_vol::{Disk, Error, Fs, Why};
use std::path::PathBuf;
use std::process::Command;

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Temp {
        let d = std::env::temp_dir().join(format!("haiku-ext-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Temp(d)
    }
    fn file(&self, n: &str) -> String {
        self.0.join(n).to_str().unwrap().into()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(tool: &str, args: &[&str]) -> (i32, Vec<u8>, String) {
    let o = Command::new(tool).args(args).output().expect(tool);
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    (o.status.code().unwrap_or(-1), o.stdout, text)
}

fn fsck(t: &Temp, img: &[u8], what: &str) {
    let p = t.file("fsck.img");
    std::fs::write(&p, img).unwrap();
    let (code, _, text) = run("e2fsck", &["-fn", &p]);
    // Con -n i soli totali del superblocco non cambiano l'esito: si pretende il silenzio.
    assert!(code == 0 && !text.contains("Fix?") && !text.contains("wrong") && !text.contains("WARNING") && !text.contains("recovery"), "{what}:\n{text}");
}

fn content(seed: usize, len: usize) -> Vec<u8> {
    (0..len as u32).map(|x| (x.wrapping_mul(2_654_435_761) >> 13 ^ seed as u32) as u8).collect()
}

/// Un volume fatto da mke2fs con dentro `files`.
fn mke2fs(t: &Temp, mib: usize, opts: &[&str], files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let src = t.0.join("src");
    let _ = std::fs::remove_dir_all(&src);
    std::fs::create_dir_all(&src).unwrap();
    for (n, d) in files {
        let p = src.join(n);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, d).unwrap();
    }
    let img = t.file("mk.img");
    let _ = std::fs::remove_file(&img);
    let size = format!("{mib}M");
    let mut a = vec!["-q", "-F", "-d", src.to_str().unwrap()];
    a.extend_from_slice(opts);
    a.extend([img.as_str(), &size]);
    let (code, _, text) = run("mke2fs", &a);
    assert_eq!(code, 0, "{text}");
    std::fs::read(img).unwrap()
}

/// Il contenuto secondo debugfs.
fn dump(t: &Temp, img: &[u8], path: &str) -> Option<Vec<u8>> {
    let (p, out) = (t.file("dump.img"), t.file("dump.out"));
    std::fs::write(&p, img).unwrap();
    let _ = std::fs::remove_file(&out);
    run("debugfs", &["-R", &format!("dump \"{path}\" {out}"), &p]);
    std::fs::read(out).ok()
}

fn open(img: &[u8]) -> Ext<Mem> {
    Ext::open(Mem::new(img.to_vec())).unwrap()
}

fn all(fs: &mut impl Fs, path: &str) -> Result<Vec<u8>, Error> {
    let mut v = vec![0; 8 << 20];
    let n = fs.read(path, 0, &mut v)?;
    v.truncate(n);
    Ok(v)
}

/// Il disco di un volume chiuso (ogni operazione è già sul disco).
struct Shared(std::rc::Rc<std::cell::RefCell<Mem>>);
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

/// Esegue `f` su un volume e restituisce l'immagine risultante.
fn on(img: &[u8], f: impl FnOnce(&mut Ext<Shared>)) -> Vec<u8> {
    let mem = std::rc::Rc::new(std::cell::RefCell::new(Mem::new(img.to_vec())));
    let mut fs = Ext::open(Shared(mem.clone())).unwrap();
    f(&mut fs);
    drop(fs);
    let v = mem.borrow().data.clone();
    v
}

/// Tante operazioni, poi e2fsck e il confronto con debugfs.
fn exercise(t: &Temp, img: &[u8], name: &str) {
    let big = content(1, 3 << 20);
    let out = on(img, |fs| {
        assert_eq!(fs.info().unwrap().read_only, None, "{name}");
        fs.write("/nuovo", &content(2, 70_000)).unwrap();
        fs.write("/vuoto", &[]).unwrap();
        fs.write("/a.bin", &big).unwrap();
        fs.write("/a.bin", &content(3, 5)).unwrap();
        fs.write("/b.bin", &big).unwrap();
        fs.mkdir("/d").unwrap();
        fs.mkdir("/d/e").unwrap();
        assert_eq!(fs.mkdir("/d"), Err(Error::Exists));
        for i in 0..300 {
            fs.write(&format!("/d/file-con-un-nome-piuttosto-lungo-{i:04}"), &content(i, i % 3 * 700)).unwrap();
        }
        for i in (0..300).step_by(2) {
            fs.remove(&format!("/d/file-con-un-nome-piuttosto-lungo-{i:04}")).unwrap();
        }
        assert_eq!(fs.remove("/d"), Err(Error::NotEmpty));
        fs.rename("/nuovo", "/d/e/spostato").unwrap();
        fs.rename("/vuoto", "/b.bin").unwrap();
        fs.mkdir("/x").unwrap();
        fs.rename("/d/e", "/x/e2").unwrap();
        assert!(fs.rename("/x", "/x/e2/dentro").is_err());
        fs.mkdir("/y").unwrap();
        fs.remove("/y").unwrap();
        fs.remove("/a.bin").unwrap();
        fs.write("/grande", &big).unwrap();
        assert_eq!(fs.write("/troppo", &vec![0; img.len()]), Err(Error::Full));
    });
    fsck(t, &out, name);
    assert_eq!(dump(t, &out, "/x/e2/spostato").unwrap(), content(2, 70_000), "{name}");
    assert_eq!(dump(t, &out, "/grande").unwrap(), big);
    assert_eq!(dump(t, &out, "/b.bin").unwrap(), b"");
    assert_eq!(dump(t, &out, "/d/file-con-un-nome-piuttosto-lungo-0299").unwrap(), content(299, 1400));
    let mut fs = open(&out);
    assert_eq!(fs.list("/d").unwrap().len(), 150);
    assert_eq!(all(&mut fs, "/grande").unwrap(), big);
    assert!(check(&mut Mem::new(out.clone())).unwrap().ok(), "{name}: {:?}", check(&mut Mem::new(out.clone())));
}

const VARIANTS: &[(&str, &[&str])] = &[
    ("ext4", &["-t", "ext4"]),
    ("nocsum", &["-t", "ext4", "-O", "^metadata_csum"]),
    ("32bit", &["-t", "ext4", "-O", "^64bit"]),
    ("1k", &["-t", "ext4", "-b", "1024"]),
    ("2k", &["-t", "ext4", "-b", "2048", "-I", "128"]),
    ("nuovo", &["-t", "ext4", "-O", "orphan_file,metadata_csum_seed"]),
    ("gruppi", &["-t", "ext4", "-b", "1024", "-g", "1024", "-O", "^flex_bg"]),
];

#[test]
fn scrive_sui_volumi_di_mke2fs() {
    let t = Temp::new("scrive");
    for (name, opts) in VARIANTS {
        let img = mke2fs(&t, 64, opts, &[("a.bin", content(9, 100_000))]);
        exercise(&t, &img, name);
    }
}

#[test]
fn formatta() {
    let t = Temp::new("formatta");
    for mib in [8, 64, 129, 600] {
        let mut m = Mem::new(vec![0xA5; mib << 20]);
        format(&mut m, "Prova", 0x1234_5678).unwrap();
        fsck(&t, &m.data, "formato");
        let r = check(&mut m).unwrap();
        assert!(r.ok(), "{r:?}");
        let mut fs = open(&m.data);
        let i = fs.info().unwrap();
        assert_eq!((i.kind, i.label.as_str(), i.read_only), ("ext4", "Prova", None));
        if mib == 600 {
            exercise(&t, &m.data, "formato");
        } else if mib == 8 {
            let out = on(&m.data, |fs| fs.write("/f", &content(4, 100_000)).unwrap());
            fsck(&t, &out, "formato piccolo");
        }
    }
}

#[test]
fn formatta_ext2_ed_ext3() {
    let t = Temp::new("formatta23");
    // 1500 MiB: il registro passa per il doppio indiretto.
    for (version, mib) in [(2, 8), (2, 600), (3, 8), (3, 129), (3, 600), (3, 1500)] {
        let mut m = Mem::new(vec![0xA5; mib << 20]);
        format_as(&mut m, "Prova", 0x1234_5678, version).unwrap();
        fsck(&t, &m.data, &format!("ext{version} {mib}"));
        let r = check(&mut m).unwrap();
        assert!(r.ok(), "{r:?}");
        let i = open(&m.data).info().unwrap();
        assert_eq!((i.label.as_str(), i.read_only), ("Prova", Some(Why::NotYet)));
        assert_eq!(i.kind, format!("ext{version}"));
        // Il driver di Linux lo monta col suo nome, ci scrive e il volume resta sano (se si può).
        let (p, mnt) = (t.file("m.img"), t.file("mnt"));
        std::fs::create_dir_all(&mnt).unwrap();
        std::fs::write(&p, &m.data).unwrap();
        if run("mount", &["-t", &format!("ext{version}"), "-o", "loop", &p, &mnt]).0 != 0 {
            eprintln!("SALTATA: non si può montare");
            continue;
        }
        let wrote = std::fs::write(format!("{mnt}/f"), content(5, mib << 17));
        assert_eq!(run("umount", &[&mnt]).0, 0);
        wrote.unwrap();
        fsck(&t, &std::fs::read(&p).unwrap(), "dopo Linux");
    }
    assert!(format_as(&mut Mem::new(vec![0; 8 << 20]), "", 1, 5).is_err());
}

#[test]
fn legge_ext2_ext3_ext4() {
    let t = Temp::new("legge");
    let files = [("uno", content(1, 1)), ("dir/due", content(2, 5_000_000)), ("dir/sotto/tre", content(3, 12_345))];
    for (kind, bs) in [("ext2", "1024"), ("ext3", "4096"), ("ext4", "4096")] {
        let img = mke2fs(&t, 64, &["-t", kind, "-b", bs, "-L", "Dati"], &files);
        let mut fs = open(&img);
        let i = fs.info().unwrap();
        assert_eq!((i.kind, i.label.as_str()), (kind, "Dati"));
        assert_eq!(i.read_only, (kind != "ext4").then_some(Why::NotYet));
        for (n, d) in &files {
            assert_eq!(&all(&mut fs, &format!("/{n}")).unwrap(), d, "{kind} {n}");
        }
        let mut b = [0; 100];
        assert_eq!(fs.read("/dir/due", 4_999_950, &mut b), Ok(50));
        assert_eq!(b[..50], files[1].1[4_999_950..]);
        if kind != "ext4" {
            assert_eq!(fs.write("/z", b"z"), Err(Error::ReadOnly(Why::NotYet)));
        }
        assert!(check(&mut Mem::new(img.clone())).unwrap().ok(), "{kind}");
    }
}

#[test]
fn cartelle_con_indice_e_attributi() {
    let t = Temp::new("htree");
    let names: Vec<String> = (0..600).map(|i| format!("grande/nome-abbastanza-lungo-da-riempire-{i:04}")).collect();
    let files: Vec<(&str, Vec<u8>)> = names.iter().map(|n| (n.as_str(), content(1, 10))).chain([("altra/f", vec![1])]).collect();
    for opts in [&["-t", "ext4", "-b", "1024"][..], &["-t", "ext4", "-b", "1024", "-O", "^metadata_csum"]] {
        let img = mke2fs(&t, 32, opts, &files);
        let p = t.file("idx.img");
        std::fs::write(&p, &img).unwrap();
        run("e2fsck", &["-fyD", &p]);
        // Un attributo lungo (blocco a parte) condiviso da due file.
        let long = "v".repeat(300);
        for f in ["/altra/f", "/grande/nome-abbastanza-lungo-da-riempire-0001"] {
            run("debugfs", &["-w", "-R", &format!("ea_set {f} user.x {long}"), &p]);
        }
        let img = std::fs::read(&p).unwrap();
        assert!(run("debugfs", &["-R", "htree_dump /grande", &p]).2.contains("Root node"));
        fsck(&t, &img, "indice di partenza");
        let out = on(&img, |fs| {
            fs.remove("/grande/nome-abbastanza-lungo-da-riempire-0000").unwrap();
            fs.remove("/altra/f").unwrap();
            fs.write("/grande/nome-abbastanza-lungo-da-riempire-0001", b"cambiato").unwrap();
            fs.write("/grande/aggiunto", b"si").unwrap();
            fs.rename("/grande", "/altra/grande").unwrap();
            assert_eq!(fs.list("/altra/grande").unwrap().len(), 600);
        });
        fsck(&t, &out, "indice");
        assert_eq!(dump(&t, &out, "/altra/grande/aggiunto").unwrap(), b"si");
    }
}

/// Le copie di superblocco e descrittori bastano a e2fsck (disco vergine: con il primario perso
/// e2fsck legge anche le tabelle degli inode mai azzerate).
#[test]
fn copie_del_superblocco() {
    let t = Temp::new("copie");
    let mut m = Mem::new(vec![0; 300 << 20]);
    format(&mut m, "", 1).unwrap();
    m.data[1024..2048].fill(0);
    let p = t.file("copia.img");
    std::fs::write(&p, &m.data).unwrap();
    let (code, _, text) = run("e2fsck", &["-fy", "-b", "32768", "-B", "4096", &p]);
    assert!(code <= 1, "{text}");
    fsck(&t, &std::fs::read(&p).unwrap(), "dalla copia");
}

/// Toglie la corrente dopo ogni possibile numero di settori: dopo la riparazione e2fsck tace e
/// ogni percorso è tutto com'era prima o tutto come dopo.
fn power_cut(t: &Temp, img: &[u8], name: &str, op: impl Fn(&mut Ext<Shared>) -> Result<(), Error>) {
    let paths = ["/a", "/b", "/n", "/d", "/d/c", "/d/m", "/s", "/s/c"];
    let state = |img: &[u8]| {
        let mut fs = open(img);
        paths.map(|p| match all(&mut fs, p) {
            Ok(v) => Some(v),
            Err(Error::IsDir) => Some(b"<dir>".to_vec()),
            Err(Error::NotFound | Error::NotDir) => None,
            Err(e) => panic!("{p}: {e:?}"),
        })
    };
    let before = state(img);
    let mut after = None;
    let mut torn_e2fsck = 0;
    let mut cuts = 0;
    for power in 0.. {
        let mem = std::rc::Rc::new(std::cell::RefCell::new(Mem::new(img.to_vec())));
        let mut fs = Ext::open(Shared(mem.clone())).unwrap();
        mem.borrow_mut().power = power;
        let done = op(&mut fs).is_ok();
        let cut = mem.borrow().data.clone();
        if done {
            after = Some(state(&cut));
        }
        // La riparazione nostra.
        let mut m = Mem::new(cut.clone());
        let r = repair(&mut m).unwrap_or_else(|e| panic!("{name} {power}: {e:?}"));
        assert!(r.problems.iter().all(|p| p.fixable), "{name} {power}: {r:?}");
        fsck(t, &m.data, &format!("{name} dopo {power} settori"));
        let now = state(&m.data);
        // Aprire senza riparare deve dare lo stesso risultato.
        assert!(state(&cut) == now, "{name} {power}: open e repair diversi");
        // Corrente tolta anche mentre si ripara.
        if power % 9 == 0 && (name.starts_with("ext4") || name.starts_with("1k")) {
            for second in 0.. {
                let mut m = Mem::new(cut.clone());
                m.power = second;
                let done = repair(&mut m).is_ok();
                m.power = u64::MAX;
                repair(&mut m).unwrap_or_else(|e| panic!("{name} {power}+{second}: {e:?}"));
                fsck(t, &m.data, &format!("{name} {power}+{second}"));
                assert!(state(&m.data) == now, "{name} {power}+{second}");
                if done {
                    break;
                }
            }
        }
        // Anche e2fsck deve saper rileggere il nostro registro.
        let p = t.file("linux.img");
        std::fs::write(&p, &cut).unwrap();
        let (code, _, _) = run("e2fsck", &["-p", &p]);
        if code <= 1 {
            let linux = std::fs::read(&p).unwrap();
            fsck(t, &linux, &format!("{name} e2fsck -p dopo {power}"));
            assert!(state(&linux) == now, "{name} {power}: e2fsck vede altro");
        } else {
            torn_e2fsck += 1;
        }
        if done {
            break;
        }
        cuts += 1;
        // Deve essere o il prima o il dopo (il dopo si conosce alla fine).
        if now != before {
            SEEN.with(|s| s.borrow_mut().push(now));
        }
    }
    let after = after.unwrap();
    assert!(after != before, "{name}");
    SEEN.with(|s| {
        for x in s.borrow_mut().drain(..) {
            assert!(x == after, "{name}: stato a metà");
        }
    });
    println!("{name}: {cuts} tagli, {torn_e2fsck} in cui e2fsck -p chiede aiuto");
}
thread_local!(static SEEN: std::cell::RefCell<Vec<[Option<Vec<u8>>; 8]>> = Default::default());

#[test]
fn corrente_tolta_a_ogni_settore() {
    let t = Temp::new("corrente");
    for (name, opts) in VARIANTS.iter().chain(&[("formato", &[][..])]) {
        let base = if opts.is_empty() {
            let mut m = Mem::new(vec![0; 16 << 20]);
            format(&mut m, "", 7).unwrap();
            m.data
        } else {
            mke2fs(&t, 16, opts, &[])
        };
        let img = on(&base, |fs| {
            fs.write("/a", &content(1, 6000)).unwrap();
            fs.write("/b", &content(2, 3000)).unwrap();
            fs.mkdir("/d").unwrap();
            fs.mkdir("/s").unwrap();
            fs.write("/s/c", &content(3, 100)).unwrap();
        });
        power_cut(&t, &img, &format!("{name} sostituisci"), |fs| fs.write("/a", &content(4, 9000)));
        power_cut(&t, &img, &format!("{name} crea"), |fs| fs.write("/n", &content(5, 2000)));
        if *name == "ext4" || *name == "1k" {
            power_cut(&t, &img, &format!("{name} mkdir"), |fs| fs.mkdir("/d/m"));
            power_cut(&t, &img, &format!("{name} remove"), |fs| fs.remove("/b"));
            power_cut(&t, &img, &format!("{name} rename"), |fs| fs.rename("/a", "/b"));
            power_cut(&t, &img, &format!("{name} sposta cartella"), |fs| fs.rename("/s", "/d/m"));
        }
    }
}

#[test]
fn a_pezzi() {
    fn copy<D: Disk>(fs: &mut Ext<D>, path: &str, data: &[u8], step: usize) -> Result<(), Error> {
        let h = fs.create(path, true, None)?;
        for p in data.chunks(step) {
            fs.append(h, p)?;
        }
        fs.close(h, true)
    }
    let t = Temp::new("pezzi");
    let new = content(8, 70_000);
    for (name, opts) in [("ext4", &["-t", "ext4"][..]), ("1k", &["-t", "ext4", "-b", "1024"])] {
        let img = on(&mke2fs(&t, 16, opts, &[]), |fs| fs.write("/a", &content(1, 6000)).unwrap());
        let out = on(&img, |fs| {
            let free = fs.info().unwrap().free;
            // Abbandonato: non resta niente; un secondo scrittore aspetta.
            let h = fs.create("/a", true, None).unwrap();
            assert_eq!(fs.create("/altro", false, None), Err(Error::Busy));
            fs.append(h, &new).unwrap();
            fs.close(h, false).unwrap();
            assert_eq!(fs.info().unwrap().free, free);
            assert_eq!(fs.close(h, true), Err(Error::NotFound));
            assert_eq!(fs.create("/a", false, None), Err(Error::Exists));
            assert_eq!(all(fs, "/a").unwrap(), content(1, 6000));
            // Mentre è aperto si fa altro: i suoi blocchi non li prende nessuno.
            let h = fs.create("/n", false, None).unwrap();
            fs.append(h, &new[..30_000]).unwrap();
            fs.mkdir("/d").unwrap();
            fs.remove("/a").unwrap();
            fs.append(h, &new[30_000..]).unwrap();
            fs.close(h, true).unwrap();
            fs.write("/d/dopo", &content(2, 20_000)).unwrap();
            assert_eq!(all(fs, "/n").unwrap(), new);
            for (i, (size, step)) in [(0, 1), (700, 1), (1025, 511), (9000, 4097), (70_000, 513)].into_iter().enumerate() {
                let p = format!("/pezzi{i}");
                copy(fs, &p, &new[..size], step).unwrap();
                assert_eq!(all(fs, &p).unwrap(), new[..size], "{p}");
            }
        });
        fsck(&t, &out, "a pezzi");
        assert_eq!(dump(&t, &out, "/n").unwrap(), new);
        power_cut(&t, &img, &format!("{name} a pezzi sostituisci"), |fs| copy(fs, "/a", &new[..9000], 1000));
        power_cut(&t, &img, &format!("{name} a pezzi crea"), |fs| copy(fs, "/n", &new[..5000], 3000));
    }
}

/// Un registro scritto da e2fsprogs (checksum v3, revoche) si rigioca come fa e2fsck.
#[test]
fn rigioca_il_registro_di_e2fsprogs() {
    let t = Temp::new("registro");
    for (opts, jopts) in [(&["-t", "ext4"][..], "-c"), (&["-t", "ext4", "-O", "^metadata_csum"], ""), (&["-t", "ext3"], "")] {
        let img = mke2fs(&t, 32, opts, &[("f", content(1, 40_000))]);
        let p = t.file("j.img");
        std::fs::write(&p, &img).unwrap();
        let blocks = run("debugfs", &["-R", "blocks /f", &p]).1;
        let blocks: Vec<u64> = String::from_utf8(blocks).unwrap().split_whitespace().filter_map(|x| x.parse().ok()).collect();
        let (new, cmds) = (t.file("new"), t.file("cmds"));
        let mut data = content(7, 3 * 4096);
        data[4096..4100].copy_from_slice(&[0xC0, 0x3B, 0x39, 0x98]); // da mascherare
        std::fs::write(&new, &data).unwrap();
        let (a, b, c) = (blocks[0], blocks[1], blocks[2]);
        std::fs::write(&cmds, format!("journal_open {jopts}\njournal_write -b {a},{b},{c} {new}\njournal_write -r {c}\njournal_close\n")).unwrap();
        run("debugfs", &["-w", "-f", &cmds, &p]);
        let dirty = std::fs::read(&p).unwrap();
        let mut fs = open(&dirty);
        let got = all(&mut fs, "/f").unwrap();
        assert_eq!(got[..8192], data[..8192]);
        assert_eq!(got[8192..12288], content(1, 40_000)[8192..12288], "revocato {opts:?}");
        let mut m = Mem::new(dirty);
        let r = repair(&mut m).unwrap();
        assert!(r.problems.iter().all(|p| p.fixable) && !r.ok(), "{r:?}");
        fsck(&t, &m.data, "rigiocato");
        assert_eq!(dump(&t, &m.data, "/f").unwrap(), got);
    }
}

#[test]
fn controllo_e_riparazione() {
    let t = Temp::new("ripara");
    let img = mke2fs(&t, 32, &["-t", "ext4"], &[("f", content(1, 40_000))]);
    let p = t.file("r.img");
    std::fs::write(&p, &img).unwrap();
    let blocks = String::from_utf8(run("debugfs", &["-R", "blocks /f", &p]).1).unwrap();
    let first = blocks.split_whitespace().next().unwrap();
    run("debugfs", &["-w", "-R", &format!("freeb {first} 2"), &p]);
    let bad = std::fs::read(&p).unwrap();
    let mut m = Mem::new(bad.clone());
    let r = check(&mut m).unwrap();
    assert!(!r.ok() && m.written == 0, "{r:?}");
    repair(&mut m).unwrap();
    fsck(&t, &m.data, "riparato");
    assert!(check(&mut m).unwrap().ok());
    // Danni non riparabili: si segnalano e non si tocca niente.
    run("debugfs", &["-w", "-R", "sif /f links_count 5", &p]);
    let mut m = Mem::new(std::fs::read(&p).unwrap());
    let r = repair(&mut m).unwrap();
    assert!(r.problems.iter().any(|p| !p.fixable) && m.written == 0, "{r:?}");
    // Funzioni sconosciute e volume segnato con errori: sola lettura.
    run("debugfs", &["-w", "-R", "ssv state 2", &p]);
    let mut fs = open(&std::fs::read(&p).unwrap());
    assert_eq!(fs.write("/z", b"z"), Err(Error::ReadOnly(Why::Dirty)));
}

/// Volumi rovinati a caso: errori, mai un panico (questo codice gira anche nel kernel).
#[test]
fn rovinati_mai_un_panico() {
    let mut good = haiku_vol::test::Mem::new(vec![0; 16 << 20]);
    format(&mut good, "x", 7).unwrap();
    let mut v = Ext::open(&mut good).unwrap();
    v.mkdir("/a").unwrap();
    v.write("/a/f", &[7; 20000]).unwrap();
    let mut seed = 1u64;
    let mut rnd = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize
    };
    // Le zone usate: superblocco, tabelle, cartelle.
    let used: Vec<usize> = (0..good.data.len()).filter(|&i| good.data[i] != 0).collect();
    for _ in 0..3000 {
        let mut bad = haiku_vol::test::Mem::new(good.data.clone());
        for _ in 0..1 + rnd() % 8 {
            let at = used[rnd() % used.len()];
            bad.data[at] = rnd() as u8;
        }
        if let Ok(mut v) = Ext::open(&mut bad) {
            let _ = v.info();
            let _ = v.list("/");
            let _ = v.list("/a");
            let _ = v.read("/a/f", 0, &mut [0; 30000]);
        }
    }
}
