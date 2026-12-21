//! Kintsugi, il file system di sistema di HaikuOS, nel kernel.
//!
//! - I driver dei dischi registrano i loro dispositivi a blocchi con [`register`] (ATA, AHCI,
//!   NVMe: basta implementare `kintsugi::BlockDevice`). Il disco ATA slave si registra da solo.
//! - [`boot`] monta tutti i dischi registrati come un unico pool (mirror, RAID, tiering
//!   SSD/HDD: vedi `docs/kintsugi.md`). Se non c'è un pool lo crea, ma **solo** sui dischi
//!   vuoti: un disco con dati sconosciuti non viene mai formattato.
//! - Il resto del sistema legge e scrive file con [`read`], [`write`], [`documents`].
//!
//! Il kernel ha un solo thread: lo stato è una variabile statica usata solo da qui.

use crate::{ata, blkdev, rtc, timer};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use sysapps::vfs::{Vfs, ROOT};
use alloc::vec::Vec;
use kintsugi::dev::DevError;
use kintsugi::part::{self, Slice};
use kintsugi::{BlockDevice, DsId, Error, Pool, BS};
use core::cell::RefCell;
use alloc::rc::Rc;

const SPB: u64 = (BS / 512) as u64;
/// Cartella dei documenti dell'utente mostrata nel file manager.
pub const DOCS: &str = "/documenti";
pub const PREFS: &str = "/sistema/impostazioni";
/// Testo massimo per documento passato alla scrivania.
const DOC_MAX: usize = 8192;

/// Bus del disco (per l'app Dischi).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bus {
    Ide,
    Ahci,
    Nvme,
}

/// Un disco noto al file system di sistema, condiviso con l'app Dischi.
pub struct Entry {
    pub name: String,
    pub model: String,
    pub bus: Bus,
    pub dev: part::Shared,
    /// GUID delle partizioni usate dal pool di sistema (protette).
    pub protected: Vec<[u8; 16]>,
    /// Il pool di sistema occupa il disco intero.
    pub busy: bool,
    /// Disco di avvio (IDE master con l'immagine del sistema): solo lettura, mai nel pool.
    pub boot: bool,
}

struct Pending {
    boot: bool,
    name: &'static str,
    model: String,
    bus: Bus,
    dev: Box<dyn BlockDevice>,
}

struct State {
    pool: Option<Pool>,
    fs: DsId,
    fresh: bool,
    pending: Vec<Pending>,
    disks: Vec<Entry>,
    /// Per ogni dispositivo del pool (stesso indice): dove sta e nome leggibile.
    members: Vec<(Place, String)>,
}

static mut STATE: State = State { pool: None, fs: 0, fresh: false, pending: Vec::new(), disks: Vec::new(), members: Vec::new() };

fn st() -> &'static mut State {
    // SAFETY: kernel a thread singolo, nessuna interruzione usa questo stato.
    unsafe { &mut *core::ptr::addr_of_mut!(STATE) }
}

/// Registra un disco per il file system di sistema (da chiamare prima di [`boot`]).
pub fn register(name: &'static str, model: String, bus: Bus, dev: Box<dyn BlockDevice>) {
    st().pending.push(Pending { boot: false, name, model, bus, dev });
}

/// Dischi noti (per l'app Dischi): dispositivo condiviso, partizioni di sistema protette.
pub fn disks() -> &'static [Entry] {
    &st().disks
}

/// Disco ATA (canale primario) visto a blocchi da 4 KB.
pub struct AtaDisk {
    slave: bool,
    blocks: u64,
    rotational: bool,
    pub model: String,
}

impl AtaDisk {
    pub fn probe(slave: bool) -> Option<AtaDisk> {
        let sectors = ata::sectors(slave)?;
        // Classe SSD/HDD dalla parola 217 di IDENTIFY (non dichiarata: come SSD).
        let id = ata::identify(slave).map(|id| haiku_blk::ata::identify(&id));
        let rotational = id.as_ref().map(|i| i.rotational == Some(true)).unwrap_or(false);
        let model = id.map(|i| String::from(i.model.as_str().trim())).unwrap_or_else(|| String::from("Disco IDE"));
        Some(AtaDisk { slave, blocks: sectors as u64 / SPB, rotational, model })
    }
}

impl BlockDevice for AtaDisk {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        for (i, sec) in buf.chunks_mut(512).enumerate() {
            let s: &mut [u8; 512] = sec.try_into().map_err(|_| DevError)?;
            if !ata::read_sector_on(self.slave, (lba * SPB) as u32 + i as u32, s) {
                return Err(DevError);
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        for (i, sec) in buf.chunks(512).enumerate() {
            let s: &[u8; 512] = sec.try_into().map_err(|_| DevError)?;
            if !ata::write_sector_on(self.slave, (lba * SPB) as u32 + i as u32, s) {
                return Err(DevError);
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), DevError> {
        // Ogni scrittura PIO termina già con FLUSH CACHE.
        Ok(())
    }
    fn rotational(&self) -> bool {
        self.rotational
    }
}

/// Un disco del registro `blkdev` (NVMe, AHCI) come dispositivo di Kintsugi: blocchi da 4 KiB
/// tradotti in settori logici (512 o 4096 byte), TRIM se il disco lo dichiara.
pub struct BlkDisk {
    dev: Box<dyn haiku_blk::Block>,
    per_block: u64,
    blocks: u64,
}

impl BlkDisk {
    pub fn new(dev: Box<dyn haiku_blk::Block>) -> Option<BlkDisk> {
        let ss = dev.info().sector_size as u64;
        if ss == 0 || BS as u64 % ss != 0 {
            return None;
        }
        let per_block = BS as u64 / ss;
        let blocks = dev.info().sectors / per_block;
        Some(BlkDisk { dev, per_block, blocks })
    }
}

impl BlockDevice for BlkDisk {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        self.dev.read(lba * self.per_block, buf).map_err(|_| DevError)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        self.dev.write(lba * self.per_block, buf).map_err(|_| DevError)
    }
    fn flush(&mut self) -> Result<(), DevError> {
        self.dev.flush().map_err(|_| DevError)
    }
    fn discard(&mut self, lba: u64, n: u64) -> Result<(), DevError> {
        if !self.dev.info().trim {
            return Ok(());
        }
        self.dev.discard(lba * self.per_block, n * self.per_block).map_err(|_| DevError)
    }
    fn rotational(&self) -> bool {
        self.dev.info().rotational == Some(true)
    }
}

fn seed() -> Vec<u8> {
    let (h, m) = rtc::time();
    let mut s = Vec::from(timer::now_us().to_le_bytes());
    s.push(h);
    s.push(m);
    s
}

/// Un disco è vuoto se le aree delle etichette (inizio e fine) sono tutte a zero.
fn blank(d: &mut dyn BlockDevice) -> bool {
    let n = d.blocks();
    if n < 128 {
        return false;
    }
    let mut b = alloc::vec![0u8; BS];
    for lba in (0..16).chain(n - 16..n) {
        if d.read(lba, &mut b).is_err() || b.iter().any(|x| *x != 0) {
            return false;
        }
    }
    true
}

/// Ruolo di un dispositivo (disco intero o partizione) per il pool di sistema.
enum Role {
    /// Contiene già un pool Kintsugi.
    Member(Box<dyn BlockDevice>),
    /// Vuoto: si può formattare.
    Blank(Box<dyn BlockDevice>),
    /// Dati sconosciuti: non si tocca.
    Foreign,
}

/// Dove sta un dispositivo candidato: disco (indice in `disks`) e partizione (GUID) o disco intero.
type Place = (usize, Option<[u8; 16]>);

/// Esamina un disco: partizioni Kintsugi della GPT, oppure disco intero.
fn classify(idx: usize, e: &Entry, out: &mut Vec<(String, Place, Role)>) {
    let gpt = part::read_gpt(&mut **e.dev.borrow_mut());
    if let Some(parts) = gpt {
        for (i, p) in parts.iter().enumerate().filter(|(_, p)| p.is_kintsugi()) {
            let Some(mut s) = Slice::new(e.dev.clone(), p) else { continue };
            let label = format!("{}p{}", e.name, i + 1);
            let place = (idx, Some(p.guid));
            if part::has_pool(&mut s) {
                out.push((label, place, Role::Member(Box::new(s))));
            } else if blank(&mut s) {
                out.push((label, place, Role::Blank(Box::new(s))));
            } else {
                out.push((label, place, Role::Foreign));
            }
        }
        return;
    }
    let blocks = e.dev.borrow().blocks();
    let mut s = Slice { dev: e.dev.clone(), start: 0, blocks };
    let place = (idx, None);
    if part::has_pool(&mut s) {
        out.push((e.name.clone(), place, Role::Member(Box::new(s))));
    } else if blank(&mut s) {
        out.push((e.name.clone(), place, Role::Blank(Box::new(s))));
    } else {
        out.push((e.name.clone(), place, Role::Foreign));
    }
}

/// Monta il pool di sistema dai dispositivi che ne fanno parte. Se non c'è, lo crea su **un**
/// solo dispositivo vuoto (gli altri si aggiungono dall'app Dischi, scegliendo la ridondanza).
/// Dischi o partizioni con dati sconosciuti non vengono mai scritti.
pub fn boot() {
    // Il disco di avvio compare in Dischi in sola lettura; non entra mai nel pool.
    if let Some(d) = AtaDisk::probe(false) {
        let model = d.model.clone();
        st().pending.push(Pending { boot: true, name: "ide0", model, bus: Bus::Ide, dev: Box::new(d) });
    }
    if let Some(d) = AtaDisk::probe(true) {
        let model = d.model.clone();
        register("ide1", model, Bus::Ide, Box::new(d));
    }
    for (name, dev) in blkdev::take_for_fs() {
        let model = String::from(dev.info().model.as_str().trim());
        let bus = if dev.info().kind == haiku_blk::Kind::Nvme { Bus::Nvme } else { Bus::Ahci };
        match BlkDisk::new(dev) {
            Some(b) => register(Box::leak(name.into_boxed_str()), model, bus, Box::new(b)),
            None => kprintln!(&format!("[avviso] Kintsugi: {} ha settori non adatti, ignorato", name)),
        }
    }
    let s = st();
    for p in core::mem::take(&mut s.pending) {
        let dev: part::Shared = Rc::new(RefCell::new(p.dev));
        s.disks.push(Entry { name: String::from(p.name), model: p.model, bus: p.bus, dev, protected: Vec::new(), busy: p.boot, boot: p.boot });
    }
    if s.disks.iter().all(|e| e.boot) {
        kprintln!("[avviso] Kintsugi: nessun disco dati");
        return;
    }
    let t0 = timer::now_us();
    let mut roles = Vec::new();
    for (i, e) in s.disks.iter().enumerate().filter(|(_, e)| !e.boot) {
        classify(i, e, &mut roles);
    }
    let names = |want: fn(&Role) -> bool, roles: &[(String, Place, Role)]| roles.iter().filter(|r| want(&r.2)).map(|r| r.0.clone()).collect::<Vec<_>>().join(", ");
    let foreign = names(|r| matches!(r, Role::Foreign), &roles);
    if !foreign.is_empty() {
        kprintln!(&format!("[avviso] Kintsugi: {} con dati sconosciuti, non li tocco", foreign));
    }
    let member_names = names(|r| matches!(r, Role::Member(_)), &roles);
    let mut members = Vec::new();
    let mut member_places = Vec::new();
    let mut blanks = Vec::new();
    for (name, place, r) in roles {
        match r {
            Role::Member(d) => {
                members.push(Some(d));
                member_places.push((place, name));
            }
            Role::Blank(d) => blanks.push((name, place, d)),
            Role::Foreign => {}
        }
    }
    let (res, where_, used) = if !members.is_empty() {
        let n = members.len();
        (Pool::mount(members, &seed()).map(|p| (p, false)), format!("{} ({} dispositivi)", member_names, n), member_places)
    } else if let Some((name, place, d)) = blanks.into_iter().next() {
        (Pool::format(alloc::vec![d], &seed()).map(|p| (p, true)), name.clone(), alloc::vec![(place, name)])
    } else {
        kprintln!("[avviso] Kintsugi: nessun pool e nessun disco vuoto: file system di sistema spento");
        return;
    };
    match res.and_then(|(mut p, fresh)| {
        let fs = p.find("root").ok_or(Error::NotFound)?;
        p.mkdir_all(fs, "/sistema")?;
        p.mkdir_all(fs, DOCS)?;
        let boots = match p.read_file(fs, "/sistema/avvii") {
            Ok(b) if b.len() == 4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            _ => 0,
        } + 1;
        p.write_file(fs, "/sistema/avvii", &boots.to_le_bytes())?;
        p.sync()?;
        let rep = p.scrub()?;
        if rep.lost > 0 {
            return Err(Error::Corrupt);
        }
        Ok((p, fs, fresh, boots, rep.blocks))
    }) {
        Ok((p, fs, fresh, boots, blocks)) => {
            let ms = (timer::now_us() - t0) / 1000;
            let (_, total) = p.space();
            kprintln!(&format!(
                "[ok] Kintsugi: pool di sistema su {} ({} MB) {}, avvio n. {} (txg {}, {} blocchi verificati, {} ms)",
                where_,
                total >> 20,
                if fresh { "creato" } else { "montato" },
                boots,
                p.txg(),
                blocks,
                ms
            ));
            let s = st();
            s.pool = Some(p);
            s.fs = fs;
            s.fresh = fresh;
            // Le parti del disco usate dal sistema diventano protette nell'app Dischi.
            for ((i, g), _) in &used {
                match g {
                    Some(g) => s.disks[*i].protected.push(*g),
                    None => s.disks[*i].busy = true,
                }
            }
            s.members = used;
        }
        Err(e) => kprintln!(&format!("[errore] Kintsugi: {:?}", e)),
    }
}

pub fn ready() -> bool {
    st().pool.is_some()
}

/// Il pool è stato creato in questo avvio (si possono importare i documenti iniziali).
pub fn fresh() -> bool {
    st().fresh
}

pub fn read(path: &str) -> Option<Vec<u8>> {
    let s = st();
    s.pool.as_mut()?.read_file(s.fs, path).ok()
}

/// Scrive un file e chiude la transazione: al ritorno `true` il dato è sul disco.
pub fn write(path: &str, data: &[u8]) -> bool {
    let s = st();
    let Some(p) = s.pool.as_mut() else { return false };
    p.write_file(s.fs, path, data).and_then(|_| p.sync()).is_ok()
}

/// Copia nel pool i documenti iniziali (dal disco di avvio HAIKUFS1).
pub fn import(files: &[(&str, &str)]) -> usize {
    let s = st();
    let Some(p) = s.pool.as_mut() else { return 0 };
    let mut n = 0;
    for (name, text) in files {
        if p.write_file(s.fs, &format!("{}/{}", DOCS, name), text.as_bytes()).is_ok() {
            n += 1;
        }
    }
    let _ = p.sync();
    n
}

/// Documenti di testo dell'utente per la scrivania (nome, testo), letti dal pool.
pub fn documents() -> &'static [(&'static str, &'static str)] {
    let s = st();
    let Some(p) = s.pool.as_mut() else { return &[] };
    let Ok(list) = p.readdir(s.fs, DOCS) else { return &[] };
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    for e in list {
        if e.ftype != kintsugi::FileType::File {
            continue;
        }
        let Ok(mut b) = p.read_file(s.fs, &format!("{}/{}", DOCS, e.name)) else { continue };
        b.truncate(DOC_MAX);
        let text = String::from_utf8(b).unwrap_or_else(|_| String::from("(contenuto non testuale)"));
        out.push((Box::leak(e.name.into_boxed_str()), Box::leak(text.into_boxed_str())));
    }
    Box::leak(out.into_boxed_slice())
}

/// Riporta su Kintsugi la cartella `/disco` del file manager (i documenti di `DOCS`):
/// scrive i file nuovi o cambiati, rimuove quelli cancellati. Le sottocartelle non si salvano.
pub fn save_docs<const N: usize>(v: &Vfs<N>) {
    let Some(d) = v.resolve(ROOT, "/disco") else { return };
    let s = st();
    let fs = s.fs;
    let Some(p) = s.pool.as_mut() else { return };
    let want: Vec<(String, &'static str)> = v
        .children(d)
        .filter(|&id| !v.is_dir(id))
        .map(|id| (String::from(v.name(id)), v.body(id)))
        .collect();
    let _ = p.mkdir_all(fs, DOCS);
    let Ok(list) = p.readdir(fs, DOCS) else { return };
    for e in list.iter().filter(|e| e.ftype == kintsugi::FileType::File) {
        if !want.iter().any(|(w, _)| *w == e.name) {
            let _ = p.unlink(fs, &format!("{}/{}", DOCS, e.name));
        }
    }
    for (name, body) in &want {
        let path = format!("{}/{}", DOCS, name);
        if p.read_file(fs, &path).ok().as_deref() == Some(body.as_bytes()) {
            continue;
        }
        let _ = p.write_file(fs, &path, body.as_bytes());
    }
    let _ = p.sync();
}

/// Il pool di sistema per l'app Dischi: stato, aggiunta e rimozione di dischi a caldo,
/// verifica e TRIM. Dischi non monta mai il pool da sé: passa sempre da qui.
pub struct Host;

impl haiku_disks::pool::PoolHost for Host {
    fn status(&mut self) -> Option<haiku_disks::pool::PoolStatus> {
        let s = st();
        let p = s.pool.as_mut()?;
        let (free, total) = p.space();
        let devices = p
            .devices()
            .into_iter()
            .enumerate()
            .map(|(i, (f, t, removed))| haiku_disks::pool::PoolDev {
                name: s.members.get(i).map(|m| m.1.clone()).unwrap_or_else(|| format!("disco {}", i + 1)),
                total: t,
                free: f,
                removed,
                fast: p.tier(i) != Some(kintsugi::Tier::Slow),
            })
            .collect();
        let datasets = p.datasets().into_iter().filter(|d| d.kind == kintsugi::DsKind::Fs).map(|d| d.name).collect();
        Some(haiku_disks::pool::PoolStatus { devices, total, free, datasets, txg: p.txg() })
    }

    fn add(&mut self, dev: haiku_disks::sector::Dev, part: &haiku_disks::gpt::Part, name: String) -> Result<(), String> {
        let s = st();
        let idx = s.disks.iter().position(|e| Rc::ptr_eq(&e.dev, &dev)).ok_or("disco sconosciuto")?;
        if s.disks[idx].boot || s.disks[idx].busy {
            return Err("disco in uso dal sistema".into());
        }
        let p = s.pool.as_mut().ok_or("nessun pool di sistema")?;
        let d = haiku_disks::probe::part_dev(&dev, part).ok_or("partizione non allineata a 4 KB")?;
        p.add_device(Box::new(d)).map_err(|e| format!("{:?}", e))?;
        p.sync().map_err(|e| format!("{:?}", e))?;
        s.disks[idx].protected.push(part.guid.0);
        s.members.push(((idx, Some(part.guid.0)), name.clone()));
        kprintln!(&format!("[ok] Kintsugi: {} aggiunto al pool di sistema", name));
        Ok(())
    }

    fn remove(&mut self, idx: usize) -> Result<(), String> {
        let s = st();
        let p = s.pool.as_mut().ok_or("nessun pool di sistema")?;
        p.remove_device(idx).map_err(|e| format!("{:?}", e))?;
        p.sync().map_err(|e| format!("{:?}", e))?;
        // La partizione liberata torna modificabile in Dischi.
        if let Some(((di, g), name)) = s.members.get(idx).cloned() {
            match g {
                Some(g) => s.disks[di].protected.retain(|x| *x != g),
                None => s.disks[di].busy = false,
            }
            kprintln!(&format!("[ok] Kintsugi: {} tolto dal pool di sistema", name));
        }
        Ok(())
    }

    fn scrub(&mut self) -> Result<String, String> {
        let p = st().pool.as_mut().ok_or("nessun pool di sistema")?;
        let r = p.scrub().map_err(|e| format!("{:?}", e))?;
        Ok(format!("{} blocchi verificati, {} riparati, {} persi", r.blocks, r.repaired, r.lost))
    }

    fn trim(&mut self) -> Result<u64, String> {
        let p = st().pool.as_mut().ok_or("nessun pool di sistema")?;
        p.trim().map(|b| b * BS as u64).map_err(|e| format!("{:?}", e))
    }

    fn members(&self) -> Vec<haiku_disks::gpt::Guid> {
        let s = st();
        let removed: Vec<bool> = s.pool.as_ref().map(|p| p.devices().into_iter().map(|d| d.2).collect()).unwrap_or_default();
        s.members
            .iter()
            .enumerate()
            .filter(|(i, _)| !removed.get(*i).copied().unwrap_or(false))
            .filter_map(|(_, ((_, g), _))| g.map(haiku_disks::gpt::Guid))
            .collect()
    }
}
