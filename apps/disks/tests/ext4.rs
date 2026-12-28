//! Riduzione ext4 verificata con gli strumenti ufficiali (mke2fs, e2fsck, debugfs).
use haiku_disks::gpt::{Guid, Kind, Part};
use haiku_disks::sector::{self, Dev};
use kintsugi::dev::DevError;
use kintsugi::{BlockDevice, BS};
use std::io::{Read, Seek, SeekFrom, Write};
use std::process::Command;

struct FileDev(std::fs::File, u64);

impl BlockDevice for FileDev {
    fn blocks(&self) -> u64 {
        self.1
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        self.0.seek(SeekFrom::Start(lba * BS as u64)).map_err(|_| DevError)?;
        self.0.read_exact(buf).map_err(|_| DevError)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        self.0.seek(SeekFrom::Start(lba * BS as u64)).map_err(|_| DevError)?;
        self.0.write_all(buf).map_err(|_| DevError)
    }
    fn flush(&mut self) -> Result<(), DevError> {
        Ok(())
    }
}

fn tool(name: &str, args: &[&str]) -> Option<(bool, Vec<u8>, String)> {
    let o = Command::new(name).args(args).output().ok()?;
    let t = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    Some((o.status.success(), o.stdout, t))
}

fn content(i: usize) -> Vec<u8> {
    (0..(300_000 + i * 123_457) as u32).map(|x| (x.wrapping_mul(31) ^ i as u32) as u8).collect()
}

/// Cartella di prova: sparisce comunque vada (sono anche 2 GB per volume).
struct Temp(std::path::PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Crea un volume con `mke2fs`, ci mette dei file e lo riduce a `to` MiB; poi e2fsck e i file.
/// `Ok(None)` se mancano gli strumenti.
fn prova(name: &str, mib: u64, opts: &[&str], pre: &[&str], big_mb: usize, to: u64) -> Option<Result<u64, String>> {
    let dir = std::env::temp_dir().join(format!("haiku-ext4-{}-{name}", std::process::id()));
    let _temp = Temp(dir.clone());
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for i in 0..5 {
        std::fs::write(dir.join(format!("src/f{i}.bin")), content(i)).unwrap();
    }
    if big_mb > 0 {
        // Un file grande (dati sparsi su tanti gruppi, registro a metà volume).
        std::fs::write(dir.join("src/grande.bin"), vec![7u8; big_mb << 20]).unwrap();
    }
    let img = dir.join("v.img");
    let img_s = img.to_str().unwrap();
    std::fs::File::create(&img).unwrap().set_len(mib << 20).unwrap();
    let src = dir.join("src");
    let mut args: Vec<&str> = vec!["-q", "-F", "-d", src.to_str().unwrap()];
    args.extend_from_slice(opts);
    args.push(img_s);
    if tool("mke2fs", &args).is_none_or(|r| !r.0) {
        eprintln!("senza e2fsprogs: prova saltata");
        return None;
    }
    for c in pre {
        assert!(tool("debugfs", &["-w", "-R", c, img_s]).unwrap().0, "{c}");
    }
    let f = std::fs::OpenOptions::new().read(true).write(true).open(&img).unwrap();
    let d: Dev = sector::share(Box::new(FileDev(f, mib << 8)));
    let p = Part { kind: Kind::BasicData, guid: Guid([1; 16]), first: 0, last: (mib << 11) - 1, attrs: 0, name: "ext".into() };
    let ours = match haiku_disks::ext4::extent(&d, &p) {
        Ok(x) => x,
        Err(e) => return Some(Err(e)),
    };
    eprintln!("{name}: occupato {} MiB", ours >> 20);
    let new = to << 11;
    if let Err(e) = haiku_disks::ext4::shrink(&d, &p, new) {
        return Some(Err(e));
    }
    drop(d);
    std::fs::OpenOptions::new().write(true).open(&img).unwrap().set_len(new * 512).unwrap();
    let r = tool("e2fsck", &["-fn", img_s]).unwrap();
    assert!(r.0, "{name}: e2fsck\n{}", r.2);
    for i in 0..5 {
        let c = tool("debugfs", &["-R", &format!("cat /f{i}.bin"), img_s]).unwrap();
        assert!(c.1 == content(i), "{name}: file f{i} diverso");
    }
    Some(Ok(ours))
}

#[test]
fn riduce_ext4_come_resize2fs() {
    // Predefiniti (4 KiB, flex_bg, metadata_csum, resize_inode), poche decine di gruppi.
    let Some(r) = prova("base", 2048, &["-t", "ext4"], &[], 0, 700) else { return };
    let ours = r.unwrap();
    assert!(ours < 700 << 20 && ours > 10 << 20, "occupato {ours}");
    // Tanti gruppi: i blocchi GDT diminuiscono e diventano riservati (inode 7 rifatto).
    prova("gdt", 40 * 1024, &["-t", "ext4"], &[], 0, 6 * 1024).unwrap().unwrap();
    // Varianti: blocchi da 1 KiB, 64bit, senza metadata_csum, senza flex_bg, senza resize_inode.
    prova("1k", 1024, &["-t", "ext4", "-b", "1024"], &[], 0, 300).unwrap().unwrap();
    prova("64bit", 8192, &["-t", "ext4", "-O", "64bit"], &[], 0, 2048).unwrap().unwrap();
    prova("nocsum", 2048, &["-t", "ext4", "-O", "^metadata_csum"], &[], 0, 700).unwrap().unwrap();
    prova("noflex", 2048, &["-t", "ext4", "-O", "^flex_bg"], &[], 0, 700).unwrap().unwrap();
    // ext3: registro a mappa di blocchi (non a estensioni): rifiutato.
    let e = prova("ext3", 2048, &["-t", "ext3"], &[], 0, 700).unwrap().unwrap_err();
    assert!(e.contains("registro"), "{e}");
    // Senza registro (ext2) e con registro non a metà.
    prova("ext2", 2048, &["-t", "ext2"], &[], 0, 700).unwrap().unwrap();
    // Senza inode 7 il numero dei blocchi GDT deve restare: da 40 GiB a 6 non si può.
    let e = prova("nores", 40 * 1024, &["-t", "ext4", "-O", "^resize_inode"], &[], 0, 6 * 1024).unwrap().unwrap_err();
    assert!(e.contains("occupano"), "{e}");
    // Sotto l'occupato: rifiutato, niente cambia.
    let e = prova("pieno", 2048, &["-t", "ext4"], &[], 0, 4).unwrap().unwrap_err();
    assert!(e.contains("occupano"), "{e}");
    // Dati su tanti gruppi: si riduce fin dopo l'ultimo usato, non oltre (nessun file viene spostato).
    let e = prova("dati", 2048, &["-t", "ext4"], &[], 900, 700).unwrap().unwrap_err();
    assert!(e.contains("occupano"), "{e}");
    prova("dati2", 2048, &["-t", "ext4"], &[], 900, 1500).unwrap().unwrap();
    // Volume non spento bene: rifiutato.
    let e = prova("sporco", 2048, &["-t", "ext4"], &["feature needs_recovery"], 0, 700).unwrap().unwrap_err();
    assert!(e.contains("funzioni non gestite") || e.contains("spento"), "{e}");
    let e = prova("errori", 2048, &["-t", "ext4"], &["ssv state 2"], 0, 700).unwrap().unwrap_err();
    assert!(e.contains("spento"), "{e}");
}

fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut t = Vec::new();
    for (n, b) in files {
        let mut h = [0u8; 512];
        h[..n.len()].copy_from_slice(n.as_bytes());
        h[124..135].copy_from_slice(format!("{:011o}", b.len()).as_bytes());
        h[156] = b'0';
        t.extend_from_slice(&h);
        t.extend_from_slice(b);
        t.resize(t.len().div_ceil(512) * 512, 0);
    }
    t.extend_from_slice(&[0u8; 1024]);
    t
}

/// L'installer «accanto» su un disco pieno da una partizione Linux: la riduce e ci installa accanto.
#[test]
fn installa_accanto_a_linux() {
    use haiku_disks::gpt::Table;
    use haiku_disks::ops::{self, Format, Op, View};
    let dir = std::env::temp_dir().join(format!("haiku-ext4-inst-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for i in 0..5 {
        std::fs::write(dir.join(format!("src/f{i}.bin")), content(i)).unwrap();
    }
    let img = dir.join("d.img");
    let img_s = img.to_str().unwrap();
    let gib = 1u64 << 30;
    std::fs::File::create(&img).unwrap().set_len(5 * gib).unwrap();
    let f = std::fs::OpenOptions::new().read(true).write(true).open(&img).unwrap();
    let d: Dev = sector::share(Box::new(FileDev(f, 5 * gib / BS as u64)));
    let (v, _) = View::load(&d, Default::default());
    let part = 7 * gib / 2 / 512;
    let ops = [Op::NewTable { disk_guid: Guid([7; 16]) }, Op::Create { guid: Guid([9; 16]), first: 2048, sectors: part, kind: Kind::BasicData, name: "Linux".into(), format: Format::Wipe }];
    ops::apply(&d, &v, &ops, b"x").unwrap();
    let src = dir.join("src");
    let r = tool("mke2fs", &["-q", "-F", "-t", "ext4", "-d", src.to_str().unwrap(), "-E", "offset=1048576", img_s, &format!("{}k", part / 2)]);
    if r.is_none_or(|r| !r.0) {
        eprintln!("senza e2fsprogs: prova saltata");
        return;
    }
    let files = tar(&[("EFI/BOOT/BOOTX64.EFI", b"efi"), ("boot/kernel.bin", b"k"), ("boot/grub/grub.cfg", b"m")]);
    // La procedura guidata: «accanto» è ammesso, il cursore parte dal massimo e scende a passi di 1 GiB.
    use haiku_disks::app::{Bus, Disk, DiskInfo};
    use haiku_disks::wizard::{Act, Cmd, Step, Wizard};
    let mut w = Wizard::new(vec![Disk::new(DiskInfo { model: "d".into(), bus: Bus::Sata }, d.clone(), Default::default())]);
    for a in [Act::Next, Act::Pick(0), Act::Next, Act::Layout(2), Act::Next, Act::Char('i'), Act::Tab, Act::Char('a'), Act::Char('b'), Act::Char('c'), Act::Char('d'), Act::Tab, Act::Char('a'), Act::Char('b'), Act::Char('c'), Act::Char('d'), Act::Next] {
        w.handle(a);
    }
    assert_eq!(w.step, Step::Confirm);
    let sh = w.shrink().expect("c'è Linux da ridurre");
    assert!(!sh.ntfs && sh.name == "Linux" && w.take_now(&sh) == sh.avail, "parte dal massimo (sotto i 64 GiB)");
    let max = w.take_now(&sh);
    w.handle(Act::Take(-1));
    assert_eq!(w.take_now(&sh), max - (1 << 21), "un passo in meno");
    while w.take_now(&sh) > 2 * gib / 512 {
        w.handle(Act::Take(-1));
    }
    assert!(w.take_now(&sh) <= 2 * gib / 512);
    w.handle(Act::Take(1));
    let Some(Cmd::Install(0, haiku_disks::install::Mode::Free, _, take)) = w.handle(Act::Next) else { panic!("comando") };
    assert!(take >= 2 * gib / 512 && take <= max);
    haiku_disks::install::install(&d, &haiku_disks::install::untar(&files), b"seme", haiku_disks::install::Mode::Free, &Default::default(), take, &mut |_| {}).unwrap();
    let (t, _) = Table::read(&d).unwrap();
    assert_eq!(t.parts.iter().map(|p| p.kind.clone()).collect::<Vec<_>>(), [Kind::BasicData, Kind::Efi, Kind::BasicData, Kind::BasicData, Kind::Kintsugi]);
    assert_eq!((t.parts[0].name.as_str(), t.parts[0].sectors()), ("Linux", part - take), "Linux ristretto di quanto scelto");
    drop(d);
    let r = tool("e2fsck", &["-fn", &format!("{img_s}?offset=1048576")]).unwrap();
    assert!(r.0, "e2fsck\n{}", r.2);
    for i in 0..5 {
        let c = tool("debugfs", &["-R", &format!("cat /f{i}.bin"), &format!("{img_s}?offset=1048576")]).unwrap();
        assert!(c.1 == content(i), "file f{i} diverso");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
