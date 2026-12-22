//! Partizioni GPT: immagini create con `sgdisk` (se installato) lette dal lettore di Kintsugi,
//! pool dentro una partizione, copia primaria rotta.

use kintsugi::part::{self, Slice};
use kintsugi::{BlockDevice, MemDev, Pool};
use std::cell::RefCell;
use std::process::Command;
use std::rc::Rc;

fn sgdisk() -> bool {
    Command::new("sgdisk").arg("--version").output().is_ok()
}

fn disk_from(path: &std::path::Path) -> MemDev {
    let img = std::fs::read(path).unwrap();
    let mut d = MemDev::new(img.len() as u64 / 4096);
    d.write(0, &img).unwrap();
    d.flush().unwrap();
    d
}

#[test]
fn finds_kintsugi_partitions_made_by_sgdisk() {
    if !sgdisk() {
        eprintln!("sgdisk non installato: test saltato");
        return;
    }
    let path = std::env::temp_dir().join("kintsugi-part.img");
    std::fs::write(&path, vec![0u8; 256 << 20]).unwrap();
    let st = Command::new("sgdisk")
        .args(["-n", "1:2048:+64M", "-t", "1:EF00", "-n", "2:0:+120M", "-t", "2:4B494E54-5355-4749-A0B0-4861696B754F", "-c", "2:Sistema"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
    let mut d = disk_from(&path);
    let parts = part::read_gpt(&mut d).unwrap();
    assert_eq!(parts.len(), 2);
    assert!(!parts[0].is_kintsugi());
    assert!(parts[1].is_kintsugi());
    assert_eq!(parts[1].first, 2048 + 64 * 2048);
    assert_eq!(parts[1].sectors, 120 * 2048);
    // Pool dentro la partizione, poi rimontato: niente esce dai confini della partizione.
    let shared: part::Shared = Rc::new(RefCell::new(Box::new(d)));
    let s = Slice::new(shared.clone(), &parts[1]).unwrap();
    let mut p = Pool::format(vec![Box::new(s) as Box<dyn BlockDevice>], b"t").unwrap();
    let fs = p.find("root").unwrap();
    p.write_file(fs, "/ciao", b"dentro la partizione").unwrap();
    p.sync().unwrap();
    drop(p);
    let mut s2 = Slice::new(shared.clone(), &parts[1]).unwrap();
    assert!(part::has_pool(&mut s2));
    let mut p = Pool::mount(vec![Some(Box::new(s2) as Box<dyn BlockDevice>)], b"t").unwrap();
    assert_eq!(p.read_file(fs, "/ciao").unwrap(), b"dentro la partizione");
    // La partizione EFI e la tabella sono intatte.
    let mut whole = shared.borrow_mut();
    assert_eq!(part::read_gpt(&mut **whole).unwrap(), parts);
    let mut efi = vec![0u8; 4096];
    whole.read(parts[0].first / 8, &mut efi).unwrap();
    assert!(efi.iter().all(|b| *b == 0));
    drop(whole);
    std::fs::write(&path, b"").unwrap();
    let _ = std::fs::remove_file(path);
}

#[test]
fn backup_copy_and_garbage() {
    if !sgdisk() {
        return;
    }
    let path = std::env::temp_dir().join("kintsugi-part2.img");
    std::fs::write(&path, vec![0u8; 64 << 20]).unwrap();
    Command::new("sgdisk").args(["-n", "1:2048:0", "-t", "1:4B494E54-5355-4749-A0B0-4861696B754F"]).arg(&path).output().unwrap();
    let mut d = disk_from(&path);
    let good = part::read_gpt(&mut d).unwrap();
    // Intestazione primaria rotta: si usa la copia di riserva.
    let mut b = vec![0u8; 4096];
    d.read(0, &mut b).unwrap();
    b[512 + 40] ^= 0xFF;
    d.write(0, &b).unwrap();
    assert_eq!(part::read_gpt(&mut d).unwrap(), good);
    // Disco vuoto o casuale: nessuna tabella.
    let mut z = MemDev::new(4096);
    assert!(part::read_gpt(&mut z).is_none());
    let mut x = 7u64;
    let junk: Vec<u8> = (0..16 * 4096).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect();
    z.write(0, &junk).unwrap();
    assert!(part::read_gpt(&mut z).is_none());
    assert!(!part::has_pool(&mut z));
    let _ = std::fs::remove_file(path);
}

/// `part::slot` dice il posto di un disco nel pool, qualunque sia l'ordine del montaggio; un disco
/// tolto mantiene il suo posto, segnato come rimosso.
#[test]
fn slot_follows_the_superblock_not_the_mount_order() {
    use kintsugi::Shared;
    let disks: Vec<Rc<RefCell<MemDev>>> = (0..3).map(|_| Rc::new(RefCell::new(MemDev::new(16_384)))).collect();
    let mut p = Pool::format(vec![Box::new(Shared(disks[0].clone()))], b"s").unwrap();
    p.add_device(Box::new(Shared(disks[1].clone()))).unwrap();
    p.add_device(Box::new(Shared(disks[2].clone()))).unwrap();
    p.sync().unwrap();
    p.remove_device(1).unwrap();
    p.sync().unwrap();
    drop(p);
    for (i, d) in disks.iter().enumerate() {
        assert_eq!(part::slot(&mut Shared(d.clone())).unwrap().0, i);
    }
    // Montaggio in ordine inverso: i posti restano quelli dei superblocchi.
    let p = Pool::mount(disks.iter().rev().map(|d| Some(Box::new(Shared(d.clone())) as Box<dyn BlockDevice>)).collect(), b"s").unwrap();
    let devs = p.devices();
    assert_eq!(devs.len(), 3);
    assert_eq!(devs.iter().map(|d| d.2).collect::<Vec<_>>(), vec![false, true, false]);
    // Il GUID dice chi c'è ancora: quello tolto ha solo una vecchia etichetta, anche col posto riusato.
    let known = |p: &Pool, d: &Rc<RefCell<MemDev>>| {
        let (i, g) = part::slot(&mut Shared(d.clone())).unwrap();
        p.device_guid(i) == Some(g)
    };
    assert_eq!(disks.iter().map(|d| known(&p, d)).collect::<Vec<_>>(), vec![true, false, true]);
    let mut p = p;
    let new = Rc::new(RefCell::new(MemDev::new(16_384)));
    assert_eq!(p.add_device(Box::new(Shared(new.clone()))).unwrap(), 1);
    assert!(known(&p, &new) && !known(&p, &disks[1]));
    assert_eq!(part::slot(&mut MemDev::new(16_384)), None);
}
