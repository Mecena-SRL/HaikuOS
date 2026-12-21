//! Installazione: GPT + EFI FAT32 con i file dell'archivio + Kintsugi, letta con mtools.
use haiku_disks::gpt::{Kind, Table};
use haiku_disks::{install, slots};
use haiku_disks::sector::{self, Dev};
use kintsugi::MemDev;
use std::process::Command;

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

#[test]
fn installa_su_disco_vuoto() {
    let d: Dev = sector::share(Box::new(MemDev::new(900 * 256)));
    let big: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
    let files: [(&str, &[u8]); 5] = [
        ("EFI/BOOT/BOOTX64.EFI", b"efi"),
        ("boot/kernel.bin", &big),
        ("boot/grub/grub.cfg", b"menuentry"),
        ("boot/grub/theme/bg.png", b"png"),
        ("boot/grub/theme/theme.txt", b""),
    ];
    assert_eq!(install::untar(&tar(&files)).len(), 5);
    let mut steps = Vec::new();
    install::install(&d, &tar(&files), b"seme", &mut |s| steps.push(s)).unwrap();
    assert_eq!(steps, [1, 2, 3, 4]);
    let (t, h) = Table::read(&d).unwrap();
    assert!(h.ok());
    assert_eq!(t.parts.iter().map(|p| p.kind.clone()).collect::<Vec<_>>(), [Kind::Efi, Kind::BasicData, Kind::BasicData, Kind::Kintsugi]);
    // Stato d'avvio e slot.
    assert_eq!(slots::read(&d), Some(slots::Env { slot: b'a', ..Default::default() }));
    assert_eq!(slots::build(&d, b'a'), Some(install::build()));
    assert_eq!(slots::build(&d, b'b'), None);
    slots::stage(&d, b'b', &[("boot/kernel.bin", b"nuovo")], 2, 7).unwrap();
    assert_eq!(slots::build(&d, b'b'), Some(2));
    slots::arm(&d, b'b').unwrap();
    assert_eq!(slots::read(&d).unwrap().try_, Some(b'b'));
    // GRUB consuma il tentativo e segna lo slot avviato; il kernel conferma.
    let mut e = slots::read(&d).unwrap();
    e.try_ = None;
    e.boot = Some(b'b');
    e.tried = Some(b'b');
    slots::write(&d, &e).unwrap();
    assert_eq!(slots::confirm(&d), Ok(slots::Confirm::Promoted));
    assert_eq!(slots::read(&d).unwrap().slot, b'b');
    assert_eq!(slots::confirm(&d), Ok(slots::Confirm::Same));
    // Prova di A fallita: GRUB è ripartito da B.
    let mut e = slots::read(&d).unwrap();
    e.tried = Some(b'a');
    slots::write(&d, &e).unwrap();
    assert_eq!(slots::confirm(&d), Ok(slots::Confirm::RolledBack(b'a')));
    assert_eq!(slots::read(&d).unwrap(), slots::Env { slot: b'b', try_: None, boot: Some(b'b'), tried: None });
    if Command::new("mtype").arg("--version").output().is_err() {
        return; // senza mtools: solo la tabella
    }
    let n = d.borrow().blocks();
    let mut img = vec![0u8; n as usize * 4096];
    d.borrow_mut().read(0, &mut img).unwrap();
    let path = std::env::temp_dir().join("haiku-install-test.img");
    std::fs::write(&path, &img).unwrap();
    let at = format!("{}@@{}", path.display(), t.parts[0].first * 512);
    let get = |f: &str| Command::new("mtype").env("MTOOLS_SKIP_CHECK", "1").args(["-i", &at, f]).output().unwrap();
    assert_eq!(get("::/boot/grub/grubenv").stdout.len(), 1024);
    let a = format!("{}@@{}", path.display(), t.parts[1].first * 512);
    assert_eq!(Command::new("mtype").env("MTOOLS_SKIP_CHECK", "1").args(["-i", &a, "::/boot/kernel.bin"]).output().unwrap().stdout, big);
    assert_eq!(get("::/EFI/BOOT/BOOTX64.EFI").stdout, b"efi");
    assert_eq!(get("::/boot/grub/grub.cfg").stdout, b"menuentry");
    // Il volume deve passare il controllo di dosfstools (FAT, cartelle, FSInfo).
    let part = path.with_extension("efi");
    std::fs::write(&part, &img[t.parts[0].first as usize * 512..(t.parts[0].last as usize + 1) * 512]).unwrap();
    let fsck = Command::new("fsck.fat").arg("-n").arg(&part).output();
    let _ = (std::fs::remove_file(&path), std::fs::remove_file(&part));
    if let Ok(o) = fsck {
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    }
}

#[test]
fn procedura_guidata() {
    use haiku_disks::app::{Bus, Disk, DiskInfo};
    use haiku_disks::wizard::{Act, Cmd, Step, Wizard};
    let disk = |gb: u64| Disk::new(DiskInfo { model: "disco".into(), bus: Bus::Sata }, sector::share(Box::new(MemDev::new(gb * 256 * 1024))), Default::default());
    let mut w = Wizard::new(vec![disk(1), disk(3)]);
    assert_eq!(w.handle(Act::Next), None);
    assert_eq!(w.step, Step::Disk);
    w.handle(Act::Next);
    assert_eq!(w.step, Step::Disk, "senza disco scelto non si va avanti");
    w.handle(Act::Pick(0));
    assert_eq!(w.sel, None, "disco da 1 GB rifiutato");
    w.handle(Act::Pick(1));
    w.handle(Act::Next);
    assert_eq!(w.step, Step::Confirm);
    assert_eq!(w.handle(Act::Next), Some(Cmd::Install(1)));
    w.step = Step::Done;
    assert_eq!(w.handle(Act::Next), Some(Cmd::Reboot));
}
