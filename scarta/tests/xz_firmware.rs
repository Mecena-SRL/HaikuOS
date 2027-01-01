//! I firmware Wi-Fi viaggiano compressi come li fa `mkiso.sh` (`xz -9e`): riaperti sono identici.
use std::process::Command;

#[test]
fn firmware_wifi_uguali() {
    let base = concat!(env!("CARGO_MANIFEST_DIR"), "/../firmware/");
    let mut n = 0;
    for f in ["iwlwifi", "mt7921", "rtw89"].iter().flat_map(|d| std::fs::read_dir(format!("{base}{d}")).unwrap()) {
        let p = f.unwrap().path();
        if p.extension().is_none_or(|e| e == "md" || e == "txt" || e == "iwlwifi-firmware" || e == "mediatek") {
            continue;
        }
        let Ok(z) = Command::new("xz").args(["-9e", "-T1", "-c"]).arg(&p).output() else { return eprintln!("salto: manca xz") };
        let b = std::fs::read(&p).unwrap();
        assert!(haiku_scarta::mac::xz(&z.stdout, b.len()).as_deref() == Some(&b[..]), "{p:?}");
        assert!(haiku_scarta::mac::xz(&z.stdout, b.len() - 1).is_none(), "{p:?}: oltre il limite");
        n += 1;
    }
    assert!(n >= 5);
}

/// Gli archivi per famiglia di `mkfw.sh`, aperti come fa il kernel (`fwbox::unpack`, che si ferma a 16 MB).
#[test]
fn archivi_wifi_come_nel_kernel() {
    let base = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let dir = std::env::temp_dir().join(format!("haiku-fw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    if Command::new("xz").arg("--version").output().is_err() {
        return eprintln!("salto: manca xz");
    }
    for f in ["iwlwifi", "mt7921", "rtw89"] {
        let out = dir.join(f);
        assert!(Command::new("bash").arg(format!("{base}/x86/scripts/mkfw.sh")).arg(&out).arg(f).status().unwrap().success());
        let z = Command::new("tar").arg("-xOf").arg(&out).arg(format!("{f}/{f}.tar.lzma")).output().unwrap().stdout;
        let t = haiku_scarta::lzma::apri(&[&z[..5], &z[13..]].concat(), 16 << 20).unwrap_or_else(|| panic!("{f}: oltre 16 MB"));
        let (mut at, mut n) = (0, 0);
        while t[at] != 0 {
            let h = &t[at..at + 512];
            let name = std::str::from_utf8(&h[..h.iter().position(|c| *c == 0).unwrap()]).unwrap();
            let size = usize::from_str_radix(std::str::from_utf8(&h[124..135]).unwrap(), 8).unwrap();
            assert!(std::fs::read(format!("{base}/firmware/{f}/{name}")).unwrap() == t[at + 512..at + 512 + size], "{name}");
            at += 512 + size.next_multiple_of(512);
            n += 1;
        }
        assert!(n >= 3, "{f}: {n} file");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
