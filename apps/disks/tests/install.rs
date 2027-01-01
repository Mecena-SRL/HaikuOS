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
    let files: [(&str, &[u8]); 10] = [
        ("EFI/BOOT/BOOTX64.EFI", b"efi"),
        ("boot/kernel.bin", &big),
        ("boot/kernel.bin.sig", b"firma"),
        ("boot/kernel32.bin", b"k32"),
        ("boot/kernel32.bin.sig", b"firma32"),
        ("boot/grub/grub.cfg", b"menuentry"),
        ("boot/grub/theme/bg.png", b"png"),
        ("boot/grub/theme/theme.txt", b""),
        ("BIOS/mbr.bin", &[0xEB; 440]),
        ("BIOS/core.bin", &big[..70_000]),
    ];
    assert_eq!(install::untar(&tar(&files)).len(), 10);
    let mut steps = Vec::new();
    install::install(&d, &install::untar(&tar(&files)), b"seme", install::Mode::Auto, &Default::default(), 0, &mut |s| steps.push(s)).unwrap();
    assert_eq!(steps, [1, 2, 3, 4]);
    let (t, h) = Table::read(&d).unwrap();
    assert!(h.ok());
    assert_eq!(t.parts.iter().map(|p| p.kind.clone()).collect::<Vec<_>>(), [Kind::BiosBoot, Kind::Efi, Kind::BasicData, Kind::BasicData, Kind::Kintsugi]);
    // Avvio BIOS: codice nel MBR (tabella protettiva intatta) e nucleo all'inizio della partizione BIOS.
    let s0 = sector::read(&d, 0, 1).unwrap();
    assert!(s0[..440].iter().all(|&b| b == 0xEB) && s0[510..] == [0x55, 0xAA], "MBR: boot code + firma");
    assert_eq!(t.parts[0].first, 2048);
    assert_eq!(sector::read(&d, 2048, 1).unwrap()[..64], big[..64]);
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
    assert_eq!(slots::read(&d).unwrap(), slots::Env { slot: b'b', try_: None, boot: Some(b'b'), tried: None, dma: None });
    // Protezione DMA: i tentativi di GRUB si azzerano solo se era accesa, e chi conferma uno slot non li tocca.
    for (dma, on, off, then) in [(b'1', true, false, None), (b'2', true, false, None), (b'2', false, false, Some(b'2')), (b'n', false, true, Some(b'n')), (b'n', true, false, None)] {
        slots::write(&d, &slots::Env { slot: b'b', tried: Some(b'b'), dma: Some(dma), ..Default::default() }).unwrap();
        slots::confirm(&d).unwrap();
        assert_eq!(slots::read(&d).unwrap().dma, Some(dma));
        assert_eq!(slots::started(&d, on), off);
        assert_eq!(slots::read(&d).unwrap().dma, then);
    }
    if Command::new("mtype").arg("--version").output().is_err() {
        return; // senza mtools: solo la tabella
    }
    let n = d.borrow().blocks();
    let mut img = vec![0u8; n as usize * 4096];
    d.borrow_mut().read(0, &mut img).unwrap();
    let path = std::env::temp_dir().join("haiku-install-test.img");
    std::fs::write(&path, &img).unwrap();
    let at = format!("{}@@{}", path.display(), t.parts[1].first * 512);
    let get = |f: &str| Command::new("mtype").env("MTOOLS_SKIP_CHECK", "1").args(["-i", &at, f]).output().unwrap();
    assert_eq!(get("::/boot/grub/grubenv").stdout.len(), 1024);
    let a = format!("{}@@{}", path.display(), t.parts[2].first * 512);
    assert_eq!(Command::new("mtype").env("MTOOLS_SKIP_CHECK", "1").args(["-i", &a, "::/boot/kernel.bin"]).output().unwrap().stdout, big);
    assert_eq!(get("::/EFI/BOOT/BOOTX64.EFI").stdout, b"efi");
    assert_eq!(get("::/boot/grub/grub.cfg").stdout, b"menuentry");
    // Il volume deve passare il controllo di dosfstools (FAT, cartelle, FSInfo).
    let part = path.with_extension("efi");
    std::fs::write(&part, &img[t.parts[1].first as usize * 512..(t.parts[1].last as usize + 1) * 512]).unwrap();
    let fsck = Command::new("fsck.fat").arg("-n").arg(&part).output();
    let _ = (std::fs::remove_file(&path), std::fs::remove_file(&part));
    if let Ok(o) = fsck {
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    }
    // Aggiornamento e ritorno: il formato nuovo si scrive solo se anche la copia a cui si torna lo legge.
    let (k, segno): (&str, &[u8]) = (slots::FORMAT, b"1\n");
    let vecchio = [("boot/kernel.bin", &b"vecchio"[..])];
    let nuovo = [("boot/kernel.bin", &b"nuovo"[..]), (k, segno)];
    slots::stage(&d, b'a', &vecchio, 1, 7).unwrap();
    assert!(!slots::all_read(&d, 1), "sistema vecchio solo");
    slots::stage(&d, b'b', &nuovo, 2, 7).unwrap();
    assert!(!slots::all_read(&d, 1), "appena aggiornato: si può tornare al vecchio");
    slots::stage(&d, b'a', &nuovo, 3, 7).unwrap();
    assert!(slots::all_read(&d, 1), "tutte e due le copie nuove");
    assert!(!slots::all_read(&d, 2), "un formato ancora più nuovo aspetta");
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
    assert_eq!(w.step, Step::Layout);
    w.handle(Act::Layout(2));
    assert_eq!(w.lay, Some(0), "disco vuoto: «accanto» rifiutato, resta il consigliato");
    w.handle(Act::Layout(3));
    w.handle(Act::Next);
    assert_eq!(w.step, Step::Manual);
    w.handle(Act::Back);
    w.handle(Act::Layout(0));
    w.handle(Act::Next);
    assert_eq!(w.step, Step::User);
    w.handle(Act::Next);
    assert_eq!(w.step, Step::User, "senza nome e password non si va avanti");
    for c in "ivan".chars() {
        w.handle(Act::Char(c));
    }
    w.handle(Act::Tab);
    for c in "segreta".chars() {
        w.handle(Act::Char(c));
    }
    w.handle(Act::Tab);
    for c in "segret".chars() {
        w.handle(Act::Char(c));
    }
    assert!(w.problem().is_some(), "password diverse");
    w.handle(Act::Char('a'));
    w.handle(Act::Field(0));
    w.handle(Act::Next);
    assert_eq!(w.step, Step::Confirm);
    let user = install::Setup { english: true, name: "ivan".into(), password: "segreta".into(), cover: None };
    assert_eq!(w.handle(Act::Next), Some(Cmd::Install(1, install::Mode::Auto, user, 0)));
    w.step = Step::Done;
    assert_eq!(w.handle(Act::Next), Some(Cmd::Reboot));
}

fn files() -> Vec<u8> {
    tar(&[("EFI/BOOT/BOOTX64.EFI", b"efi"), ("boot/kernel.bin", b"k"), ("boot/grub/grub.cfg", b"m")])
}

#[test]
fn partizione_unica_e_accanto() {
    use haiku_disks::gpt::Guid;
    use haiku_disks::ops::{self, Format, Op, View};
    let d: Dev = sector::share(Box::new(MemDev::new(4 * 256 * 1024)));
    // Prima un altro sistema: GPT con una partizione da 1 GiB all'inizio.
    let (v, _) = View::load(&d, Default::default());
    let g = Guid([7; 16]);
    let ops = [Op::NewTable { disk_guid: g }, Op::Create { guid: Guid([9; 16]), first: 2048, sectors: 2 << 20, kind: Kind::BasicData, name: "Altro".into(), format: Format::Wipe }];
    ops::apply(&d, &v, &ops, b"x").unwrap();
    install::install(&d, &install::untar(&files()), b"seme", install::Mode::Free, &Default::default(), 0, &mut |_| {}).unwrap();
    let (t, _) = Table::read(&d).unwrap();
    assert_eq!(t.parts.iter().map(|p| p.kind.clone()).collect::<Vec<_>>(), [Kind::BasicData, Kind::Efi, Kind::BasicData, Kind::BasicData, Kind::Kintsugi]);
    assert_eq!((t.parts[0].first, t.parts[0].name.as_str()), (2048, "Altro"));
    assert_eq!(slots::read(&d).map(|e| e.slot), Some(b'a'), "gli slot A/B ci sono anche accanto");
    assert_eq!(slots::build(&d, b'a'), Some(install::build()));
    // Poi cancella tutto con la partizione unica: due partizioni, nessuno slot.
    install::install(&d, &install::untar(&files()), b"seme", install::Mode::Single, &Default::default(), 0, &mut |_| {}).unwrap();
    let (t, _) = Table::read(&d).unwrap();
    assert_eq!(t.parts.iter().map(|p| p.kind.clone()).collect::<Vec<_>>(), [Kind::BiosBoot, Kind::Efi, Kind::Kintsugi]);
    // E reinstalla in automatico sopra il vecchio schema.
    install::install(&d, &install::untar(&files()), b"seme", install::Mode::Auto, &Default::default(), 0, &mut |_| {}).unwrap();
    assert_eq!(Table::read(&d).unwrap().0.parts.len(), 5);
    assert_eq!(slots::build(&d, b'a'), Some(install::build()));
}

#[test]
fn utente_e_lingua_nel_pool() {
    use kintsugi::{BlockDevice, Pool};
    let d: Dev = sector::share(Box::new(MemDev::new(900 * 256)));
    let u = install::Setup { english: true, name: "ivan".into(), password: "segreta".into(), cover: None };
    install::install(&d, &install::untar(&files()), b"seme", install::Mode::Single, &u, 0, &mut |_| {}).unwrap();
    let (t, _) = Table::read(&d).unwrap();
    let p = t.parts.iter().find(|p| p.kind == Kind::Kintsugi).unwrap();
    let pd = haiku_disks::probe::part_dev(&d, p).unwrap();
    let mut pool = Pool::mount(vec![Some(Box::new(pd) as Box<dyn BlockDevice>)], b"x").unwrap();
    let fs = pool.find("root").unwrap();
    assert_eq!(pool.read_file(fs, "/Library/Language").unwrap(), b"en\n");
    let mut a = haiku_accounts::Accounts::decode(&String::from_utf8(pool.read_file(fs, "/Library/Accounts").unwrap()).unwrap()).unwrap();
    assert!(a.needs_login() && a.by_name("admin").is_none());
    assert!(a.login("ivan", "segreta", 100).is_ok());
    assert!(a.login("ivan", "sbagliata", 200).is_err());
}

/// Dalla chiavetta «Recupera i file» c'è solo se c'è qualcosa da recuperare, e non copre gli altri pulsanti.
#[test]
fn recupera_i_file() {
    use haiku_disks::layout::Screen;
    use haiku_disks::wizard::{hit, regions, Act, Cmd, Step, Wizard};
    let mut w = Wizard::new(vec![]);
    assert!(w.handle(Act::Recover).is_none());
    for s in [Screen { w: 480, h: 272 }, Screen { w: 1280, h: 800 }, Screen { w: 3840, h: 2160 }] {
        w.recupera = false;
        assert!(regions(&w, s).iter().all(|r| r.1 != Act::Recover));
        w.recupera = true;
        let r = regions(&w, s);
        assert_eq!(r.len(), 3);
        for (q, a) in &r {
            assert_eq!(hit(&w, s, q.x + 1, q.y + 1), Some(*a));
            assert_eq!(hit(&w, s, q.x + q.w - 1, q.y + q.h - 1), Some(*a));
        }
    }
    assert_eq!(w.handle(Act::Recover), Some(Cmd::Recover));
    w.step = Step::Disk;
    assert!(w.handle(Act::Recover).is_none());
}

/// «Cifra il disco»: nasce già tutto cifrato, si apre con la password dell'utente o con la chiave di recupero, e
/// sul disco non resta niente di leggibile.
#[test]
fn installa_su_disco_cifrato() {
    use haiku_disks::layout::Screen;
    use haiku_disks::wizard::{Act, Step, Wizard};
    let mut w = Wizard::new(vec![]);
    (w.step, w.cifra, w.ia) = (Step::User, Some(false), Some((false, true)));
    w.handle(Act::Field(4));
    w.handle(Act::Field(5));
    assert_eq!((w.cifra, w.ia), (Some(true), Some((true, true))));
    // Dalla tastiera: Tab fino alla scelta, spazio la cambia; le lettere non finiscono nel nome.
    for a in [Act::Tab, Act::Tab, Act::Tab, Act::Char(' '), Act::Char('x'), Act::Erase, Act::Take(1)] {
        w.handle(a);
    }
    assert_eq!((w.field, w.cifra, w.user.name.as_str()), (4, Some(true), ""));
    (w.user.name, w.user.password, w.again) = ("ivan".into(), "segreta".into(), "segreta".into());
    assert!(w.problem().is_some_and(|p| p.contains("8 caratteri")));
    // Sulla PSP nemmeno sei righe finiscono sotto i pulsanti.
    for s in [Screen { w: 480, h: 272 }, Screen { w: 1280, h: 800 }] {
        let r = haiku_disks::wizard::regions(&w, s);
        let rows: Vec<_> = r.iter().filter(|x| matches!(x.1, Act::Field(_))).map(|x| x.0).collect();
        assert_eq!(rows.len(), 6);
        assert!(rows.windows(2).all(|p| p[0].y + p[0].h < p[1].y) && rows[5].y + rows[5].h <= r[0].0.y, "{rows:?}");
    }
    let d: Dev = sector::share(Box::new(MemDev::new(900 * 256)));
    let recovery = haiku_accounts::recovery::format(&[7; 15]);
    let kdf = kintsugi::argon2::Params { t: 1, m: 8, p: 1 };
    let u = install::Setup { english: false, name: "ivan".into(), password: "segreta1".into(), cover: Some(install::Cover { recovery: recovery.clone(), kdf, hint: vec![1, 0, 0] }) };
    install::install(&d, &install::untar(&files()), b"seme", install::Mode::Single, &u, 0, &mut |_| {}).unwrap();
    assert!(install::dati(&d, None).is_err() && install::dati(&d, Some("sbagliata")).is_err());
    let key = haiku_accounts::recovery::normalize(&recovery).unwrap();
    for s in ["segreta1", &key] {
        let mut p = install::dati(&d, Some(s)).unwrap();
        let c = p.cover().unwrap();
        assert!(c.on && c.done == c.total, "niente da convertire: {c:?}");
        let fs = p.find("root").unwrap();
        assert_eq!(p.read_file(fs, "/Library/Language").unwrap(), b"it\n");
    }
    let (t, _) = Table::read(&d).unwrap();
    let p = t.parts.iter().find(|p| p.kind == Kind::Kintsugi).unwrap();
    let raw = sector::read(&d, p.first, p.sectors()).unwrap();
    for word in [&b"Accounts"[..], b"Language", b"ivan", b"argon2"] {
        assert!(!raw.windows(word.len()).any(|x| x == word), "{word:?} in chiaro");
    }
}

#[test]
fn sceglie_il_windows_da_restringere() {
    use haiku_disks::gpt::{Guid, Part};
    use haiku_disks::ops::View;
    use haiku_disks::probe::{Fs, Volume};
    let gb = 2048 * 1024u64;
    let sectors = 300 * gb;
    let mut t = Table::new(sectors, Guid([9; 16]));
    let (a, b) = (Guid([1; 16]), Guid([2; 16]));
    t.parts.push(Part { kind: Kind::BasicData, guid: a, first: 2048, last: 100 * gb - 1, attrs: 0, name: "Windows".into() });
    t.parts.push(Part { kind: Kind::BasicData, guid: b, first: 100 * gb, last: 299 * gb - 1, attrs: 0, name: "Dati".into() });
    let mut v = View { sectors, table: Some(t), vols: Default::default(), protected: Default::default(), busy: false };
    v.vols.insert(a, Volume { fs: Fs::Ntfs, label: "C".into(), used: Some(40 << 30), pool: None });
    v.vols.insert(b, Volume { fs: Fs::Ntfs, label: "D".into(), used: Some(10 << 30), pool: None });
    assert!(install::gap(&v).is_none());
    let sh = install::shrink_plan(&v).unwrap();
    assert_eq!((sh.guid, sh.name.as_str(), sh.default_take()), (b, "Dati", 64 * gb), "prende dal volume con più spazio, al massimo 64 GiB");
    assert_eq!(sh.part - sh.default_take(), 199 * gb - 64 * gb, "nuova taglia");
    assert_eq!((sh.clamp(0), sh.clamp(u64::MAX), sh.step()), (install::MIN_FREE, sh.avail, 8 * gb), "cursore tra minimo e massimo");
    v.vols.get_mut(&b).unwrap().used = None;
    v.vols.get_mut(&a).unwrap().used = Some(99 << 30);
    assert!(install::shrink_plan(&v).is_none(), "NTFS non leggibile o pieno: niente");
}

/// Dallo slot al volume sigillato: stessa impronta di chi firma, sostituzione in un colpo, file contraffatti
/// rifiutati.
#[test]
fn volume_sigillato_dallo_slot() {
    use haiku_disks::system::{self, Job, NAME, NEW};
    use kintsugi::{Error, Pool};
    let d: Dev = sector::share(Box::new(MemDev::new(900 * 256)));
    let big: Vec<u8> = (0..700_001u32).map(|i| (i * 7 / 5) as u8).collect();
    let fw = tar(&[("ath9k/fw.bin", &big[..70_000]), ("ath9k/LICENCE.txt", b"licenza")]);
    let mut p = Pool::format(vec![Box::new(MemDev::new(4096))], b"p").unwrap();
    let sign = |sum: &[u8; 32]| kintsugi::blake3::keyed(&[3; 32], sum).to_vec();
    let ok = |sum: &[u8; 32], sig: &[u8]| sig == kintsugi::blake3::keyed(&[3; 32], sum);
    install::install(&d, &install::untar(&tar(&[("EFI/BOOT/BOOTX64.EFI", b"efi"), ("boot/kernel.bin", b"k")])), b"seme", install::Mode::Auto, &Default::default(), 0, &mut |_| {}).unwrap();
    let part = slots::parts(&d).unwrap()[2].clone();
    let mut run = |p: &mut Pool, files: &[(&str, &[u8])]| -> Result<bool, Error> {
        slots::stage(&d, b'b', files, 2, 7).unwrap();
        let Some(mut j) = Job::start(p, &d, &part, 1, 0)? else { return Ok(false) };
        while !j.step(p, &d)? {}
        j.finish(p, &ok).map(|_| true)
    };
    let one: [(&str, &[u8]); 5] = [("boot/loader.elf", b""), ("boot/kernel.bin", &big), ("boot/kernel.bin.sig", b"gpg"), ("boot/kernel32.bin", &big[..262_144]), ("boot/nvfw.tar", &fw)];
    let sig = sign(&system::digest(&one).unwrap());
    // Senza firma nello slot non si fa niente.
    assert_eq!(run(&mut p, &one), Ok(false));
    assert!(p.find(NAME).is_none() && p.find(NEW).is_none());
    let mut with = one.to_vec();
    with.push((system::SIG, &sig));
    assert_eq!(run(&mut p, &with), Ok(true));
    let s = p.find(NAME).unwrap();
    assert_eq!(p.read_file(s, "/Kernel/kernel.bin").unwrap(), big);
    assert_eq!(p.read_file(s, "/Kernel/kernel32.bin").unwrap(), &big[..262_144]);
    assert_eq!(p.read_file(s, "/Firmware/ath9k/fw.bin").unwrap(), &big[..70_000]);
    assert_eq!(p.write_file(s, "/Kernel/kernel.bin", b"x"), Err(Error::ReadOnly));
    // Un kernel cambiato nello slot con la firma di prima: il volume buono resta.
    let mut bad = big.clone();
    bad[400_000] ^= 1;
    let mut f = with.clone();
    f[1].1 = &bad;
    assert_eq!(run(&mut p, &f), Err(Error::BadSeal));
    assert_eq!(p.find(NAME), Some(s));
    assert_eq!(p.read_file(s, "/Kernel/kernel.bin").unwrap(), big);
    // Firmato di nuovo prende il posto (e ripulisce la copia rimasta a metà).
    assert!(p.find(NEW).is_some());
    let sig2 = sign(&system::digest(&f[..5]).unwrap());
    f[5].1 = &sig2;
    assert_eq!(run(&mut p, &f), Ok(true));
    let s = p.find(NAME).unwrap();
    assert!(p.find(NEW).is_none());
    assert_eq!(p.read_file(s, "/Kernel/kernel.bin").unwrap(), bad);
    let v = p.verify().unwrap();
    assert!(v.errors.is_empty() && v.leaked == 0 && v.free_but_used == 0, "{v:?}");
}

#[test]
fn firma_senza_il_suo_file() {
    let d: Dev = sector::share(Box::new(MemDev::new(900 * 256)));
    let mut files: Vec<(&str, &[u8])> = vec![("EFI/BOOT/BOOTX64.EFI", b"efi"), ("boot/kernel.bin", b"k"), ("boot/nvfw.tar.sig", b"firma")];
    let go = |f: &[(&str, &[u8])]| install::install(&d, f, b"seme", install::Mode::Auto, &Default::default(), 0, &mut |_| {});
    assert!(go(&files).unwrap_err().contains("boot/nvfw.tar"));
    // I firmware arrivano da un altro modulo (installmode.rs).
    files.push(("boot/nvfw.tar", b"fw"));
    go(&files).unwrap();
}
