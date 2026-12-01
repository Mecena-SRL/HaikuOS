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

use crate::{ata, rtc, timer};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use sysapps::vfs::{Vfs, ROOT};
use alloc::vec::Vec;
use kintsugi::dev::DevError;
use kintsugi::{BlockDevice, DsId, Error, Pool, BS};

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
        // La classe (SSD/HDD) arriverà dal registro dei dischi `blkdev` (IDENTIFY decodificato).
        let sectors = ata::sectors(slave)?;
        Some(AtaDisk { slave, blocks: sectors as u64 / SPB, rotational: false })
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

/// Monta (o crea, sui soli dischi vuoti) il pool di sistema.
pub fn boot() {
    if let Some(d) = AtaDisk::probe(true) {
        register("ata-slave", Box::new(d));
    }
    let s = st();
    if s.pending.is_empty() {
        kprintln!("[avviso] Kintsugi: nessun disco dati");
        return;
    }
    let devs = core::mem::take(&mut s.pending);
    let n = devs.len();
    let total: u64 = devs.iter().map(|d| d.1.blocks()).sum::<u64>() * BS as u64 >> 20;
    let t0 = timer::now_us();
    let mut devs = devs;
    let blanks: Vec<bool> = devs.iter_mut().map(|d| blank(d.1.as_mut())).collect();
    let all: Vec<Box<dyn BlockDevice>> = devs.into_iter().map(|d| d.1).collect();
    let res = if blanks.iter().all(|b| *b) {
        // Solo dischi vuoti: nuovo pool su tutti.
        Pool::format(all, &seed()).map(|p| (p, true))
    } else {
        // Un disco vuoto accanto a un pool esistente non entra da solo nel pool.
        Pool::mount(all.into_iter().map(Some).collect(), &seed()).map(|p| (p, false))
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
            kprintln!(&format!(
                "[ok] Kintsugi: pool di sistema su {} dischi ({} MB) {}, avvio n. {} (txg {}, {} blocchi verificati, {} ms)",
                n,
                total,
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
        Err(Error::NotFound) if blanks.iter().any(|b| !b) => {
            kprintln!("[avviso] Kintsugi: i dischi contengono dati sconosciuti, non li formatto");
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
