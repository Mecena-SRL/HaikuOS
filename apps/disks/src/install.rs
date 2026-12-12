//! Installazione di HaikuOS su un disco intero: GPT nuova, partizione EFI FAT32 con i file
//! d'avvio (archivio tar del modulo GRUB "inst") e pool Kintsugi sul resto.
use crate::prelude::*;

use crate::gpt::{Guid, Kind, ALIGN};
use crate::ops::{self, Format, Op, View};
use crate::sector::{self, Dev};
use crate::fat32;

/// Partizione EFI: 256 MiB (FAT32 vuole almeno 65525 cluster).
pub const ESP: u64 = 256 * 2048;

/// File regolari di un tar ustar: (percorso senza "./", contenuto).
pub fn untar(t: &[u8]) -> Vec<(&str, &[u8])> {
    let mut v = Vec::new();
    let mut o = 0;
    while o + 512 <= t.len() && t[o] != 0 {
        let h = &t[o..o + 512];
        let field = |a: usize, b: usize| core::str::from_utf8(&h[a..b]).unwrap_or("").trim_end_matches('\0');
        let size = usize::from_str_radix(field(124, 136).trim(), 8).unwrap_or(0);
        let name = field(0, 100).trim_start_matches("./");
        if matches!(h[156], b'0' | 0) && o + 512 + size <= t.len() {
            v.push((name, &t[o + 512..o + 512 + size]));
        }
        o += 512 + size.div_ceil(512) * 512;
    }
    v
}

/// Operazioni sul disco: tabella nuova, EFI all'inizio, Kintsugi sul resto.
pub fn plan(v: &View, seed: &[u8]) -> Result<Vec<Op>, ops::OpError> {
    let mut rng = kintsugi::crypto::Rng::new(seed);
    let (disk_guid, efi, data) = (Guid::random(&mut rng), Guid::random(&mut rng), Guid::random(&mut rng));
    let t = crate::gpt::Table::new(v.sectors, disk_guid);
    let (first, last) = t.aligned_area();
    let rest = (last + 1 - first - ESP) / ALIGN * ALIGN;
    let ops = vec![
        Op::NewTable { disk_guid },
        Op::Create { guid: efi, first, sectors: ESP, kind: Kind::Efi, name: "EFI".into(), format: Format::Fat32 { label: "HAIKUOS".into() } },
        Op::Create { guid: data, first: first + ESP, sectors: rest, kind: Kind::Kintsugi, name: "HaikuOS".into(), format: Format::Kintsugi { compress: true, passphrase: None } },
    ];
    ops::simulate(v, &ops).map_err(|(_, e)| e)?;
    Ok(ops)
}

/// Installa: `step(n)` riceve il passo concluso (1..=4) per la barra di avanzamento.
pub fn install(d: &Dev, tar: &[u8], seed: &[u8], step: &mut dyn FnMut(u8)) -> Result<(), String> {
    let files = untar(tar);
    if !files.iter().any(|(n, _)| n.eq_ignore_ascii_case("EFI/BOOT/BOOTX64.EFI")) {
        return Err("archivio d'installazione senza EFI/BOOT/BOOTX64.EFI".into());
    }
    let (v, _) = View::load(d, Default::default());
    let ops = plan(&v, seed).map_err(|e| e.text())?;
    step(1);
    let v = ops::apply(d, &v, &ops, seed).map_err(|(_, e)| e.text())?;
    step(2);
    let esp = v.table.as_ref().and_then(|t| t.parts.iter().find(|p| p.kind == Kind::Efi)).ok_or("partizione EFI assente")?;
    fat32::write_files(d, esp, &files).map_err(|e| format!("EFI: {e:?}"))?;
    step(3);
    sector::flush(d).map_err(|_| String::from("scrittura non confermata dal disco"))?;
    step(4);
    Ok(())
}
