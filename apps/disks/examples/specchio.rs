//! Immagini per `x86/scripts/test-kfs-sostituisci.sh`: un pool a specchio su due dischi GPT con
//! qualche file, più un disco nuovo con una partizione vuota. Uso: `specchio <cartella> [copie] [lenti|veloce]`
//! (di solito 2 copie). `lenti`: i due dischi risultano rotanti; `veloce`: in più il nuovo fa già da memoria veloce.

use haiku_disks::gpt::{Guid, Kind};
use haiku_disks::ops::{self, Format, Op, View};
use haiku_disks::probe::part_dev;
use haiku_disks::sector::{self, Dev};
use kintsugi::{BlockDevice, MemDev, Pool};
use std::collections::BTreeSet;

fn main() {
    let dir = std::env::args().nth(1).expect("uso: specchio <cartella> [copie]");
    let copies = std::env::args().nth(2).map_or(2, |c| c.parse().expect("copie"));
    let extra = std::env::args().nth(3).unwrap_or_default();
    // (nome, MiB del disco, MiB della partizione)
    let spec = [("spec-a", 64u64, 60u64), ("spec-b", 64, 60), ("spec-nuovo", 96, 90)];
    let guid = |i: usize| Guid::parse(&format!("F0000000-0000-4000-8000-00000000020{i}")).unwrap();
    let devs: Vec<Dev> = spec.iter().map(|s| sector::share(Box::new(MemDev::new(s.1 * 256)))).collect();
    for (i, d) in devs.iter().enumerate() {
        let (v, _) = View::load(d, BTreeSet::new());
        let kind = if i < 2 || extra == "veloce" { Kind::Kintsugi } else { Kind::BasicData };
        let create = Op::Create { guid: guid(i), first: 2048, sectors: spec[i].2 * 2048, kind, name: "HaikuOS".into(), format: Format::Wipe };
        ops::apply(d, &v, &[Op::NewTable { disk_guid: guid(i + 4) }, create], b"specchio").unwrap();
    }
    let part = |i: usize| -> Box<dyn BlockDevice> {
        let (v, _) = View::load(&devs[i], BTreeSet::new());
        Box::new(part_dev(&devs[i], v.part(guid(i)).unwrap()).unwrap())
    };
    let mut pool = Pool::format(vec![part(0), part(1)], b"specchio").unwrap();
    let fs = pool.find("root").unwrap();
    if !extra.is_empty() {
        (0..2).for_each(|i| pool.set_tier(i, kintsugi::Tier::Slow).unwrap());
    }
    if extra == "veloce" {
        pool.add_scia(part(2)).unwrap();
    }
    pool.set_protection(fs, copies, 0).unwrap();
    pool.mkdir_all(fs, "/prova").unwrap();
    for n in 0..8u32 {
        let data: Vec<u8> = (0..500_000u32).map(|i| (i.wrapping_mul(2_654_435_761).wrapping_add(n) >> 13) as u8).collect();
        pool.write_file(fs, &format!("/prova/{n}"), &data).unwrap();
    }
    pool.sync().unwrap();
    drop(pool);
    for (d, s) in devs.iter().zip(spec) {
        let mut b = vec![0u8; s.1 as usize * 256 * 4096];
        d.borrow_mut().read(0, &mut b).unwrap();
        std::fs::write(format!("{dir}/{}.img", s.0), b).unwrap();
    }
}
