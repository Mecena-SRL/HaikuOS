//! Riduzione NTFS verificata con gli strumenti ufficiali (mkntfs, ntfsresize, ntfsfix, ntfsinfo).
use haiku_disks::gpt::{Guid, Kind, Part};
use haiku_disks::sector::{self, Dev};
use kintsugi::MemDev;
use std::process::Command;

fn tool(name: &str, args: &[&str]) -> Option<(bool, String)> {
    let o = Command::new(name).args(args).output().ok()?;
    Some((o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))))
}

#[test]
fn riduce_ntfs_come_ntfsresize() {
    let dir = std::env::temp_dir().join(format!("haiku-ntfs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let img = dir.join("v.img");
    let img = img.to_str().unwrap();
    let mb = 64u64;
    std::fs::File::create(img).unwrap().set_len(mb << 20).unwrap();
    if tool("mkntfs", &["-F", "-Q", "-q", "-s", "512", "-c", "4096", "-L", "PROVA", img]).is_none_or(|r| !r.0) {
        eprintln!("senza ntfs-3g: prova saltata");
        return;
    }
    // Qualche file, uno grande (~6 MB) in mezzo.
    let big = dir.join("grande.bin");
    std::fs::write(&big, (0..6_000_000u32).map(|i| (i * 31) as u8).collect::<Vec<u8>>()).unwrap();
    for (i, n) in ["a", "b", "c"].iter().enumerate() {
        assert!(tool("ntfscp", &["-f", img, big.to_str().unwrap(), &format!("/{n}{i}.bin")]).unwrap().0);
    }
    let want = std::fs::read(img).unwrap();
    let d: Dev = sector::share(Box::new(MemDev::new(mb * 256)));
    sector::write(&d, 0, &want).unwrap();
    let p = Part { kind: Kind::BasicData, guid: Guid([1; 16]), first: 0, last: mb * 2048 - 1, attrs: 0, name: "ntfs".into() };
    // Fin dove arriva l'occupato: non meno di quanto serve davvero (ntfsresize sposta i file, noi no:
    // mkntfs mette $MFTMirr a metà volume, quindi il nostro limite è più alto del suo).
    let ours = haiku_disks::ntfs::extent(&d, &p).unwrap();
    let info = tool("ntfsresize", &["-i", "-f", img]).unwrap().1;
    let theirs: u64 = info.lines().find_map(|l| l.strip_prefix("You might resize at ")?.split(' ').next()?.parse().ok()).expect(&info);
    assert!(ours + (1 << 20) >= theirs && ours < mb << 20, "occupato {ours}, ntfsresize {theirs}");
    // Ridurre sotto l'occupato: rifiutato, il disco non cambia.
    assert!(haiku_disks::ntfs::shrink(&d, &p, (ours / 512) - 8).is_err());
    // Ridurre a 56 MiB (sopra il $MFTMirr di mkntfs).
    let new = 56u64 << 11;
    haiku_disks::ntfs::shrink(&d, &p, new).unwrap();
    let mut out = sector::read(&d, 0, new).unwrap();
    out.truncate((new * 512) as usize);
    let small = dir.join("s.img");
    std::fs::write(&small, &out).unwrap();
    let small = small.to_str().unwrap();
    let r = tool("ntfsresize", &["-i", "-f", small]).unwrap();
    assert!(r.0 && !r.1.contains("inconsistent") && !r.1.contains("ERROR"), "{}", r.1);
    let r = tool("ntfsfix", &["-n", small]).unwrap();
    assert!(r.0, "{}", r.1);
    let r = tool("ntfsinfo", &["-f", "-F", "/a0.bin", small]).unwrap();
    assert!(r.0 && r.1.contains("Data Size"), "{}", r.1);
    let cat = Command::new("ntfscat").args(["-f", small, "/b1.bin"]).output().unwrap();
    assert_eq!(cat.stdout, std::fs::read(&big).unwrap(), "il file dopo la riduzione è identico");
    // Il volume è segnato sporco: una seconda riduzione è rifiutata finché Windows non lo sistema.
    let e = haiku_disks::ntfs::shrink(&d, &p, new - 2048).unwrap_err();
    assert!(e.contains("Windows"), "{e}");
    let _ = std::fs::remove_dir_all(dir);
}
