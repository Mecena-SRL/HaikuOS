//! Installazione di HaikuOS su un disco intero: GPT nuova, partizione EFI FAT32 con GRUB,
//! due slot di sistema A/B (docs/aggiornamenti.md) e pool Kintsugi sul resto. I file vengono
//! dall'archivio tar del modulo GRUB "inst": `boot/grub/` e `EFI/` nella EFI, il resto di `boot/` in A.
use crate::prelude::*;

use crate::gpt::{Guid, Kind, ALIGN};
use crate::ops::{self, Format, Op, View};
use crate::probe::Fs;
use crate::sector::{self, Dev};
use crate::fat32;
use crate::slots::{self, Env, SLOT};
use haiku_accounts::Accounts;

/// Build di questo sistema: `HAIKU_BUILD` a compilazione (la CI la imposta), se no 1.
pub fn build() -> u32 {
    option_env!("HAIKU_BUILD").and_then(|s| s.parse().ok()).unwrap_or(1)
}

/// Partizione «BIOS boot»: 8 MiB (il minimo di `ops`) all'inizio del disco (LBA 2048), dove va il nucleo di GRUB per BIOS.
pub const BIOS: u64 = 8 * 2048;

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

/// Lingua e primo utente scelti nell'installer. Senza nome non si scrive nulla: al primo avvio
/// resta l'amministratore senza password da proteggere.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub english: bool,
    pub name: String,
    pub password: String,
    /// I dischi nascono cifrati, con la password dell'utente.
    pub cover: Option<Cover>,
}

/// La cifratura del disco: la chiave di recupero (come la vede la persona), il costo della password e l'indizio
/// in chiaro per chi la chiede all'avvio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cover {
    pub recovery: String,
    pub kdf: kintsugi::argon2::Params,
    pub hint: Vec<u8>,
}

/// Il pool dei dati del disco appena installato; `secret` se è cifrato.
pub fn dati(d: &Dev, secret: Option<&str>) -> Result<kintsugi::Pool, String> {
    let (v, _) = View::load(d, Default::default());
    let p = v.table.as_ref().and_then(|t| t.parts.iter().find(|p| p.kind == Kind::Kintsugi)).ok_or("partizione dati assente")?;
    let pd = crate::probe::part_dev(d, p).ok_or("pool non raggiungibile")?;
    let devs = vec![Some(Box::new(pd) as Box<dyn kintsugi::BlockDevice>)];
    match secret {
        Some(s) => kintsugi::Pool::mount_locked(devs, b"dischi", s.as_bytes()),
        None => kintsugi::Pool::mount(devs, b"dischi"),
    }
    .map_err(|e| format!("pool: {e:?}"))
}

/// Scrive nel pool appena creato `/Library/Accounts` (Argon2id) e `/Library/Language`; la casa
/// cifrata e la chiave di recupero nascono al primo accesso, come sempre.
fn seed_pool(d: &Dev, p: &crate::gpt::Part, s: &Setup, seed: &[u8]) -> Result<(), String> {
    use kintsugi::{BlockDevice, Pool};
    let e = |e: kintsugi::Error| format!("pool: {e:?}");
    let pd = crate::probe::part_dev(d, p).ok_or("pool non raggiungibile")?;
    let pd = Box::new(pd) as Box<dyn BlockDevice>;
    let mut pool = match &s.cover {
        Some(c) => {
            use kintsugi::velo::SlotKind;
            let key = haiku_accounts::recovery::normalize(&c.recovery).ok_or("chiave di recupero non valida")?;
            Pool::format_covered(vec![pd], &[(SlotKind::Password, s.password.as_bytes()), (SlotKind::Recovery, key.as_bytes())], c.kdf, seed, &c.hint)
        }
        None => Pool::mount(vec![Some(pd)], b"dischi"),
    }
    .map_err(e)?;
    let fs = pool.find("root").ok_or("pool senza volume root")?;
    pool.mkdir_all(fs, "/Library").map_err(e)?;
    let mut acc = Accounts::new();
    let salt = kintsugi::crypto::Rng::new(seed).bytes::<16>();
    acc.add_user(&s.name, &s.password, &salt, true).map_err(|x| format!("utente: {x:?}"))?;
    pool.write_file(fs, "/Library/Accounts", acc.encode().as_bytes()).map_err(e)?;
    pool.write_file(fs, "/Library/Language", if s.english { b"en\n" } else { b"it\n" }).map_err(e)?;
    pool.sync().map_err(e)
}

/// Come partizionare. `Auto`: disco intero con due copie del sistema (A/B, aggiornamenti con
/// ritorno indietro). `Single`: disco intero, sistema nella EFI e nient'altro (niente A/B).
/// `Free`: come `Auto` ma nel più grande spazio libero, accanto agli altri sistemi, che non
/// vengono toccati.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Single,
    Free,
}

/// Spazio libero minimo per «accanto»: EFI, due slot e 1 GiB di dati.
pub const MIN_FREE: u64 = ESP + 2 * SLOT + 1024 * 2048;

/// Il più grande spazio libero del disco (primo, ultimo settore) se basta per installare.
pub fn gap(v: &View) -> Option<(u64, u64)> {
    let g = v.table.as_ref()?.free().into_iter().max_by_key(|&(a, b)| b - a)?;
    (g.1 + 1 - g.0 >= MIN_FREE).then_some(g)
}

/// Quanto si prende di solito a un volume di un altro sistema per fare posto: al massimo 64 GiB.
const TAKE_MAX: u64 = 64 * 1024 * 2048;

/// Il volume (NTFS o ext) da cui fare posto quando non c'è spazio libero.
pub struct Shrink {
    pub guid: Guid,
    pub name: String,
    pub ntfs: bool,
    /// Settori della partizione e quelli che se ne possono togliere (≥ `MIN_FREE`).
    pub part: u64,
    pub avail: u64,
}

impl Shrink {
    /// Quanto si prende se la persona non sceglie.
    pub fn default_take(&self) -> u64 {
        self.avail.min(TAKE_MAX)
    }
    /// Passo del cursore: 1 GiB, o 8 GiB sui volumi grandi.
    pub fn step(&self) -> u64 {
        (if self.avail <= 32 * 1024 * 2048 { 1 } else { 8 }) * 1024 * 2048
    }
    /// `t` portato tra il minimo e quanto c'è, allineato.
    pub fn clamp(&self, t: u64) -> u64 {
        (t.clamp(MIN_FREE, self.avail) / ALIGN * ALIGN).max(MIN_FREE)
    }
}

/// Se non c'è spazio libero: il volume NTFS o ext4 da cui si può togliere di più (almeno `MIN_FREE`).
/// Né NTFS né ext4 spostano file: si toglie solo la coda libera (`ntfs.rs`, `ext4.rs`).
pub fn shrink_plan(v: &View) -> Option<Shrink> {
    let t = v.table.as_ref()?;
    t.parts.iter().filter(|p| v.vols.get(&p.guid).is_some_and(|x| matches!(x.fs, Fs::Ntfs | Fs::Ext)) && !v.protected.contains(&p.guid)).filter_map(|p| {
        let avail = p.sectors().checked_sub(v.min_sectors(p.guid).ok()?)? / ALIGN * ALIGN;
        (avail >= MIN_FREE).then(|| Shrink { guid: p.guid, name: p.name.clone(), ntfs: v.vols[&p.guid].fs == Fs::Ntfs, part: p.sectors(), avail })
    }).max_by_key(|s| s.avail)
}

/// Operazioni sul disco e partizione EFI: tabella nuova (o spazio libero), EFI all'inizio,
/// Kintsugi sul resto, in mezzo (`Auto`) i due slot.
pub fn plan(v: &View, seed: &[u8], mode: Mode) -> Result<(Vec<Op>, Guid), String> {
    let mut rng = kintsugi::crypto::Rng::new(seed);
    let (disk_guid, efi, data) = (Guid::random(&mut rng), Guid::random(&mut rng), Guid::random(&mut rng));
    let (first, last) = if mode == Mode::Free {
        gap(v).ok_or("nessuno spazio libero abbastanza grande (servono 1,5 GB)")?
    } else {
        crate::gpt::Table::new(v.sectors, disk_guid).aligned_area()
    };
    let mut ops = if mode == Mode::Free { vec![] } else { vec![Op::NewTable { disk_guid }] };
    // Disco intero: prima la partizione per l'avvio BIOS, poi la EFI (avvio UEFI).
    let first = if mode == Mode::Free {
        first
    } else {
        ops.push(Op::Create { guid: Guid::random(&mut rng), first, sectors: BIOS, kind: Kind::BiosBoot, name: "BIOS".into(), format: Format::Wipe });
        first + BIOS
    };
    ops.push(Op::Create { guid: efi, first, sectors: ESP, kind: Kind::Efi, name: "EFI".into(), format: Format::Fat32 { label: "HAIKUOS".into() } });
    let mut sys = first + ESP;
    if mode != Mode::Single {
        for (i, s) in [b'a', b'b'].into_iter().enumerate() {
            let l = slots::label(s);
            ops.push(Op::Create { guid: Guid::random(&mut rng), first: sys + i as u64 * SLOT, sectors: SLOT, kind: Kind::BasicData, name: l.into(), format: Format::Fat32 { label: l.into() } });
        }
        sys += 2 * SLOT;
    }
    let rest = (last + 1 - sys) / ALIGN * ALIGN;
    ops.push(Op::Create { guid: data, first: sys, sectors: rest, kind: Kind::Kintsugi, name: "HaikuOS".into(), format: Format::Kintsugi { compress: true, passphrase: None } });
    ops::simulate(v, &ops).map_err(|(_, e)| e.text())?;
    Ok((ops, efi))
}

/// Avvio BIOS: codice di avvio nel MBR (senza toccare la tabella) e nucleo di GRUB nella partizione
/// «BIOS boot». I due blocchi (`BIOS/mbr.bin`, `BIOS/core.bin`) li prepara `mkiso.sh` con
/// `grub-bios-setup` e puntano al settore 2048: senza partizione BIOS (spazio libero) non si fa nulla.
fn bios_boot(d: &Dev, v: &View, files: &[(&str, &[u8])]) -> Result<(), String> {
    let get = |n: &str| files.iter().find(|(f, _)| *f == n).map(|(_, b)| *b);
    let (Some(mbr), Some(core)) = (get("BIOS/mbr.bin"), get("BIOS/core.bin")) else { return Ok(()) };
    let Some(p) = v.table.as_ref().and_then(|t| t.parts.iter().find(|p| p.kind == Kind::BiosBoot)) else { return Ok(()) };
    if p.first != 2048 || core.len() as u64 > p.bytes() || mbr.len() != 440 {
        return Err("avvio BIOS: blocchi non adatti alla partizione".into());
    }
    let io = |_| String::from("avvio BIOS: scrittura non riuscita");
    let mut s = sector::read(d, 0, 1).map_err(io)?;
    s[..440].copy_from_slice(mbr);
    sector::write(d, 0, &s).map_err(io)?;
    let mut c = core.to_vec();
    c.resize(c.len().div_ceil(512) * 512, 0);
    sector::write(d, p.first, &c).map_err(io)
}

/// `install` coi file della chiavetta live: l'archivio "inst" (già aperto) più ciò che non sta due volte sulla
/// chiavetta, perché il loader l'ha già in memoria. `coda` è il pacco dei file in coda a `kernel.bin`, `fw` e `uc`
/// firmware e microcodice.
#[allow(clippy::too_many_arguments)]
pub fn install_live(d: &Dev, tar: &[u8], coda: &[u8], fw: Option<&[u8]>, uc: Option<&[u8]>, seed: &[u8], mode: Mode, user: &Setup, take: u64, step: &mut dyn FnMut(u8)) -> Result<(), String> {
    let mut files = untar(tar);
    let kernel;
    if let Some(f) = files.iter_mut().find(|f| f.0 == "boot/kernel.bin") {
        kernel = [f.1, coda].concat();
        f.1 = &kernel;
    }
    files.extend(fw.map(|m| ("boot/nvfw.tar", m)));
    files.extend(uc.map(|m| ("boot/ucode.tar", m)));
    install(d, &files, seed, mode, user, take, step)
}

/// Installa: `step(n)` riceve il passo concluso (1..=4) per la barra di avanzamento. `take`: settori
/// da togliere a un altro sistema se in «accanto» non c'è spazio libero (0 = il solito).
pub fn install(d: &Dev, files: &[(&str, &[u8])], seed: &[u8], mode: Mode, user: &Setup, take: u64, step: &mut dyn FnMut(u8)) -> Result<(), String> {
    if !files.iter().any(|(n, _)| n.eq_ignore_ascii_case("EFI/BOOT/BOOTX64.EFI")) {
        return Err("archivio d'installazione senza EFI/BOOT/BOOTX64.EFI".into());
    }
    // Una firma senza il suo file: il disco partirebbe monco.
    if let Some((n, _)) = files.iter().find(|(n, _)| n.strip_suffix(".sig").is_some_and(|f| files.iter().all(|x| x.0 != f))) {
        return Err(format!("archivio d'installazione senza {}", &n[..n.len() - 4]));
    }
    let sys = |n: &str| n.starts_with("boot/") && !n.starts_with("boot/grub/");
    let bytes: u64 = files.iter().filter(|(n, _)| sys(n)).map(|(_, b)| b.len() as u64).sum();
    // Il sistema deve entrare con un po' di margine nello slot (o nella EFI senza slot).
    if bytes > (if mode != Mode::Single { SLOT } else { ESP - 32 * 2048 }) * 512 * 9 / 10 {
        return Err("il sistema non entra nello spazio previsto".into());
    }
    let (mut v, _) = View::load(d, Default::default());
    if mode == Mode::Free && gap(&v).is_none() {
        let sh = shrink_plan(&v).ok_or("nessuno spazio libero abbastanza grande (servono 1,5 GB)")?;
        let take = if take == 0 { sh.default_take() } else { sh.clamp(take) };
        ops::apply(d, &v, &[Op::Resize { guid: sh.guid, sectors: sh.part - take }], seed).map_err(|(_, e)| e.text())?;
        v = View::load(d, Default::default()).0;
    }
    let (ops, efi) = plan(&v, seed, mode)?;
    step(1);
    let v = ops::apply(d, &v, &ops, seed).map_err(|(_, e)| e.text())?;
    step(2);
    let esp = v.table.as_ref().and_then(|t| t.parts.iter().find(|p| p.guid == efi)).ok_or("partizione EFI assente")?;
    let auto = mode != Mode::Single;
    let env = Env { slot: b'a', ..Env::default() }.block();
    let mut on_efi: Vec<(&str, &[u8])> = files.iter().filter(|(n, _)| !n.starts_with("BIOS/") && (!auto || !sys(n))).copied().collect();
    if auto {
        on_efi.push((slots::ENV, &env));
    }
    fat32::write_files(d, esp, &on_efi).map_err(|e| format!("EFI: {e:?}"))?;
    bios_boot(d, &v, files)?;
    if auto {
        let a: Vec<(&str, &[u8])> = files.iter().filter(|(n, _)| sys(n)).copied().collect();
        let id = u32::from_le_bytes([seed.first().copied().unwrap_or(0), seed.get(1).copied().unwrap_or(0), 0xA, 0xB]);
        slots::stage(d, b'a', &a, build(), id)?;
    }
    if !user.name.is_empty() {
        let data = v.table.as_ref().and_then(|t| t.parts.iter().find(|p| p.kind == Kind::Kintsugi)).ok_or("partizione dati assente")?;
        seed_pool(d, data, user, seed)?;
    }
    step(3);
    sector::flush(d).map_err(|_| String::from("scrittura non confermata dal disco"))?;
    step(4);
    Ok(())
}
