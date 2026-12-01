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

struct State {
    pool: Option<Pool>,
    fs: DsId,
    fresh: bool,
    pending: Vec<(&'static str, Box<dyn BlockDevice>)>,
}

static mut STATE: State = State { pool: None, fs: 0, fresh: false, pending: Vec::new() };

fn st() -> &'static mut State {
    // SAFETY: kernel a thread singolo, nessuna interruzione usa questo stato.
    unsafe { &mut *core::ptr::addr_of_mut!(STATE) }
}

/// Registra un disco per il file system di sistema (da chiamare prima di [`boot`]).
pub fn register(name: &'static str, dev: Box<dyn BlockDevice>) {
    st().pending.push((name, dev));
}

/// Disco ATA (canale primario) visto a blocchi da 4 KB.
pub struct AtaDisk {
    slave: bool,
    blocks: u64,
    rotational: bool,
}

impl AtaDisk {
    pub fn probe(slave: bool) -> Option<AtaDisk> {
        let sectors = ata::sectors(slave)?;
        // Classe SSD/HDD dalla parola 217 di IDENTIFY (non dichiarata: come SSD).
        let rotational = ata::identify(slave).map(|id| haiku_blk::ata::identify(&id).rotational == Some(true)).unwrap_or(false);
        Some(AtaDisk { slave, blocks: sectors as u64 / SPB, rotational })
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

/// Esamina un disco: partizioni Kintsugi della GPT, oppure disco intero.
fn classify(name: &str, dev: Box<dyn BlockDevice>, out: &mut Vec<(String, Role)>) {
    let shared: part::Shared = Rc::new(RefCell::new(dev));
    let gpt = part::read_gpt(&mut **shared.borrow_mut());
    if let Some(parts) = gpt {
        for (i, p) in parts.iter().enumerate().filter(|(_, p)| p.is_kintsugi()) {
            let Some(mut s) = Slice::new(shared.clone(), p) else { continue };
            let label = format!("{}p{}", name, i + 1);
            if part::has_pool(&mut s) {
                out.push((label, Role::Member(Box::new(s))));
            } else if blank(&mut s) {
                out.push((label, Role::Blank(Box::new(s))));
            } else {
                out.push((label, Role::Foreign));
            }
        }
        return;
    }
    let dev = match Rc::try_unwrap(shared) {
        Ok(c) => c.into_inner(),
        Err(_) => return,
    };
    let mut dev = dev;
    if part::has_pool(dev.as_mut()) {
        out.push((String::from(name), Role::Member(dev)));
    } else if blank(dev.as_mut()) {
        out.push((String::from(name), Role::Blank(dev)));
    } else {
        out.push((String::from(name), Role::Foreign));
    }
}

/// Monta il pool di sistema dai dispositivi che ne fanno parte. Se non c'è, lo crea su **un**
/// solo dispositivo vuoto (gli altri si aggiungono dall'app Dischi, scegliendo la ridondanza).
/// Dischi o partizioni con dati sconosciuti non vengono mai scritti.
pub fn boot() {
    if let Some(d) = AtaDisk::probe(true) {
        register("ide1", Box::new(d));
    }
    for (name, dev) in blkdev::take_for_fs() {
        match BlkDisk::new(dev) {
            Some(b) => register(Box::leak(name.into_boxed_str()), Box::new(b)),
            None => kprintln!(&format!("[avviso] Kintsugi: {} ha settori non adatti, ignorato", name)),
        }
    }
    let s = st();
    if s.pending.is_empty() {
        kprintln!("[avviso] Kintsugi: nessun disco dati");
        return;
    }
    let t0 = timer::now_us();
    let mut roles = Vec::new();
    for (name, dev) in core::mem::take(&mut s.pending) {
        classify(name, dev, &mut roles);
    }
    let names = |want: fn(&Role) -> bool, roles: &[(String, Role)]| roles.iter().filter(|r| want(&r.1)).map(|r| r.0.clone()).collect::<Vec<_>>().join(", ");
    let foreign = names(|r| matches!(r, Role::Foreign), &roles);
    if !foreign.is_empty() {
        kprintln!(&format!("[avviso] Kintsugi: {} con dati sconosciuti, non li tocco", foreign));
    }
    let member_names = names(|r| matches!(r, Role::Member(_)), &roles);
    let mut members = Vec::new();
    let mut blanks = Vec::new();
    for (name, r) in roles {
        match r {
            Role::Member(d) => members.push(Some(d)),
            Role::Blank(d) => blanks.push((name, d)),
            Role::Foreign => {}
        }
    }
    let (res, where_) = if !members.is_empty() {
        let n = members.len();
        (Pool::mount(members, &seed()).map(|p| (p, false)), format!("{} ({} dispositivi)", member_names, n))
    } else if let Some((name, d)) = blanks.into_iter().next() {
        (Pool::format(alloc::vec![d], &seed()).map(|p| (p, true)), name)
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
