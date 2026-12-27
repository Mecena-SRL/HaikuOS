//! Immagine di un disco con HaikuOS installato (slot A/B e pool) dai file di `<cartella>/boot`, per
//! `x86/scripts/test-sigillo.sh`. Uso: `installato <immagine> <cartella>`.
use haiku_disks::install::{install, untar, Mode};
use haiku_disks::sector;
use kintsugi::{BlockDevice, Shared, BS};
use std::io::{Seek, SeekFrom, Write};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut tar = Vec::new();
    let mut add = |name: &str, b: &[u8]| {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[124..135].copy_from_slice(format!("{:011o}", b.len()).as_bytes());
        h[156] = b'0';
        tar.extend_from_slice(&h);
        tar.extend_from_slice(b);
        tar.resize(tar.len().div_ceil(512) * 512, 0);
    };
    add("EFI/BOOT/BOOTX64.EFI", b"prova");
    for e in std::fs::read_dir(format!("{}/boot", a[2])).unwrap() {
        let e = e.unwrap();
        add(&format!("boot/{}", e.file_name().to_str().unwrap()), &std::fs::read(e.path()).unwrap());
    }
    tar.resize(tar.len() + 1024, 0);
    let mut d = Shared::new(900 * 256);
    d.0.borrow_mut().slow = true; // disco rigido: la classe si decide qui, alla formattazione
    install(&sector::share(Box::new(d.clone())), &untar(&tar), b"installato", Mode::Auto, &Default::default(), 0, &mut |_| {}).unwrap();
    let mut f = std::fs::File::create(&a[1]).unwrap();
    f.set_len(d.blocks() * BS as u64).unwrap();
    let mut b = [0u8; BS];
    for i in 0..d.blocks() {
        d.read(i, &mut b).unwrap();
        if b.iter().any(|x| *x != 0) {
            f.seek(SeekFrom::Start(i * BS as u64)).unwrap();
            f.write_all(&b).unwrap();
        }
    }
}
