//! Immagini per `x86/scripts/test-recupero.sh`: un pool su un disco GPT con la casa di una persona chiusa a chiave,
//! rovinato finché non si monta più. Stampa per ogni file che si recupera la somma dei suoi byte, come il
//! nucleo con `usb-test`. Uso: `rovina <immagine> [cifrato]`. `cifrato`: un disco sano, chiuso con la stessa
//! password della casa (`segreta1`): così è quando si rompe il computer e non il disco.
use haiku_disks::gpt::{Guid, Kind};
use haiku_disks::ops::{self, Format, Op, View};
use haiku_disks::probe::part_dev;
use haiku_disks::relitto::Relitto;
use haiku_disks::sector::{self, Dev};
use haiku_vol::Fs;
use kintsugi::{BlockDevice, MemDev, Pool};
use std::collections::BTreeSet;

const MB: u64 = 64;

fn part(d: &Dev) -> Box<dyn BlockDevice> {
    let (v, _) = View::load(d, BTreeSet::new());
    Box::new(part_dev(d, v.part(guid(1)).unwrap()).unwrap())
}
fn guid(i: usize) -> Guid {
    Guid::parse(&format!("F0000000-0000-4000-8000-00000000030{i}")).unwrap()
}
fn disk(b: &[u8]) -> Dev {
    let mut d = MemDev::new(MB * 256);
    d.write(0, b).unwrap();
    sector::share(Box::new(d))
}
fn image(d: &Dev) -> Vec<u8> {
    let mut b = vec![0u8; (MB << 20) as usize];
    d.borrow_mut().read(0, &mut b).unwrap();
    b
}
fn walk(r: &mut Relitto, dir: &str, out: &mut Vec<(String, u64)>) {
    for e in r.list(if dir.is_empty() { "/" } else { dir }).unwrap_or_default() {
        let path = format!("{dir}/{}", e.name);
        if e.is_dir {
            walk(r, &path, out);
        } else {
            out.push((path, e.size));
        }
    }
}

fn main() {
    let to = std::env::args().nth(1).expect("uso: rovina <immagine>");
    let d = disk(&vec![0; (MB << 20) as usize]);
    let (v, _) = View::load(&d, BTreeSet::new());
    let create = Op::Create { guid: guid(1), first: 2048, sectors: (MB - 4) * 2048, kind: Kind::Kintsugi, name: "HaikuOS".into(), format: Format::Wipe };
    ops::apply(&d, &v, &[Op::NewTable { disk_guid: guid(2) }, create], b"rovina").unwrap();
    let kdf = kintsugi::argon2::Params { t: 1, m: 1024, p: 1 };
    let cifrato = std::env::args().nth(2).is_some_and(|a| a == "cifrato");
    let mut p = if cifrato {
        Pool::format_covered(vec![part(&d)], &[(kintsugi::velo::SlotKind::Password, b"segreta1")], kdf, b"rovina", &[0, 0, 0])
    } else {
        Pool::format(vec![part(&d)], b"rovina")
    }
    .unwrap();
    let fs = p.find("root").unwrap();
    p.mkdir_all(fs, "/Users/ivan").unwrap();
    p.mkdir_all(fs, "/prova").unwrap();
    p.seal(fs, "/Users/ivan", b"segreta1", Some(kdf)).unwrap();
    p.mkdir(fs, "/Users/ivan/Documents").unwrap();
    for n in 0..24u32 {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i.wrapping_mul(2_654_435_761).wrapping_add(n) >> 13) as u8).collect();
        p.write_file(fs, &format!("/{}/{n}.bin", if n % 2 == 0 { "prova" } else { "Users/ivan/Documents" }), &data).unwrap();
        p.sync().unwrap();
    }
    drop(p);
    let good = image(&d);
    if cifrato {
        let mut r = Relitto::open(vec![Some(part(&d))], Some(b"segreta1"), b"r").unwrap();
        assert!(r.apri("ivan", "segreta1"));
        let mut files = Vec::new();
        walk(&mut r, "", &mut files);
        for (path, size) in &files {
            let mut data = vec![0u8; *size as usize];
            assert_eq!(r.read(path, 0, &mut data), Ok(data.len()));
            println!("[usb] letto {} byte {size} somma {:08x}", path.rsplit('/').next().unwrap(), haiku_blk::fnv1a(haiku_blk::FNV_SEED, &data));
        }
        assert!(files.len() == 24 && r.buchi() == 0);
        std::fs::write(&to, good).unwrap();
        return;
    }
    let first = 2048 * 512 / 4096 + 8;
    let used: Vec<usize> = (first..first + (MB as usize - 4) * 256 - 16).filter(|b| good[b * 4096..][..4096].iter().any(|x| *x != 0)).collect();
    let mut x = 1u64;
    for _ in 0..2000 {
        let mut b = good.clone();
        for _ in 0..used.len() / 12 {
            x = x.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            b[used[(x >> 33) as usize % used.len()] * 4096..][..4096].fill(0xA5);
        }
        let mounts = Pool::mount(vec![Some(part(&disk(&b)))], b"m").is_ok_and(|mut p| p.find("root").is_some_and(|r| p.mkdir_all(r, "/sistema").is_ok()));
        if mounts {
            continue;
        }
        let Ok(mut r) = Relitto::open(vec![Some(part(&disk(&b)))], None, b"r") else { continue };
        if r.chiuse() != ["ivan"] || !r.apri("ivan", "segreta1") {
            continue;
        }
        let mut files = Vec::new();
        walk(&mut r, "", &mut files);
        if files.iter().filter(|f| f.0.starts_with("/Users/ivan/")).count() < 6 || files.len() < 14 {
            continue;
        }
        for (path, size) in &files {
            let mut data = vec![0u8; *size as usize];
            let ok = r.read(path, 0, &mut data) == Ok(data.len());
            let name = path.rsplit('/').next().unwrap();
            if ok {
                println!("[usb] letto {name} byte {size} somma {:08x}", haiku_blk::fnv1a(haiku_blk::FNV_SEED, &data));
            }
        }
        assert!(r.buchi() > 0, "nemmeno un file con dei buchi: la prova non lo guarderebbe");
        std::fs::write(&to, b).unwrap();
        return;
    }
    panic!("nessuna rovina adatta");
}
