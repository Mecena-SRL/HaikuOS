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
