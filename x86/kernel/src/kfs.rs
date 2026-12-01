//! Kintsugi nel kernel: il file system copy-on-write di HaikuOS sul disco ATA primario slave.
//! All'avvio monta il pool (o lo crea se il disco è vuoto), verifica l'integrità con uno
//! scrub e aggiorna in modo atomico un contatore di avvii. Logica e test: `kintsugi/`.

use crate::{ata, kprintln, rtc, timer};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ptr::addr_of_mut;
use kintsugi::dev::DevError;
use kintsugi::{BlockDevice, DsId, Error, FileType, Pool, BS};
use sysapps::vfs::{Id, Vfs, DEPTH_MAX, ROOT};

/// Cartella di Kintsugi che il desktop mostra come `/kintsugi`.
const USER: &str = "/utente";
/// Pool montato al boot, usato per salvare le modifiche del desktop.
static mut POOL: Option<Pool> = None;

const SPB: u64 = (BS / 512) as u64;

/// Disco ATA slave visto a blocchi da 4 KB.
pub struct AtaSlave {
    blocks: u64,
}

impl AtaSlave {
    pub fn probe() -> Option<AtaSlave> {
        let s = ata::sectors(true)? as u64;
        Some(AtaSlave { blocks: s / SPB })
    }
}

impl BlockDevice for AtaSlave {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        for (i, sec) in buf.chunks_mut(512).enumerate() {
            let s: &mut [u8; 512] = sec.try_into().map_err(|_| DevError)?;
            if !ata::read_sector_on(true, (lba * SPB) as u32 + i as u32, s) {
                return Err(DevError);
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        for (i, sec) in buf.chunks(512).enumerate() {
            let s: &[u8; 512] = sec.try_into().map_err(|_| DevError)?;
            if !ata::write_sector_on(true, (lba * SPB) as u32 + i as u32, s) {
                return Err(DevError);
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), DevError> {
        // Ogni scrittura PIO termina già con FLUSH CACHE.
        Ok(())
    }
}

fn seed() -> Vec<u8> {
    let (h, m) = rtc::time();
    let mut s = Vec::from(timer::now_us().to_le_bytes());
    s.push(h);
    s.push(m);
    s
}

fn run(dev: AtaSlave) -> Result<(u64, u32, u64), Error> {
    let fresh;
    let mut p = match Pool::mount(alloc::vec![Some(Box::new(AtaSlave { blocks: dev.blocks }) as Box<dyn BlockDevice>)], &seed()) {
        Ok(p) => {
            fresh = false;
            p
        }
        Err(_) => {
            fresh = true;
            Pool::format(alloc::vec![Box::new(dev) as Box<dyn BlockDevice>], &seed())?
        }
    };
    let fs = p.find("root").ok_or(Error::NotFound)?;
    let boots = match p.read_file(fs, "/sistema/avvii") {
        Ok(b) if b.len() == 4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => 0,
    } + 1;
    p.mkdir_all(fs, "/sistema")?;
    p.mkdir_all(fs, USER)?;
    p.write_file(fs, "/sistema/avvii", &boots.to_le_bytes())?;
    p.write_file(fs, "/sistema/ultimo.txt", format!("avvio {} - kintsugi\n", boots).as_bytes())?;
    p.sync()?;
    let rep = p.scrub()?;
    if rep.lost > 0 {
        return Err(Error::Corrupt);
    }
    let _ = fresh;
    let out = (p.txg(), boots, rep.blocks);
    // SAFETY: avvio single-thread; il pool resta in `POOL` per tutta la vita del sistema.
    unsafe { *addr_of_mut!(POOL) = Some(p) };
    Ok(out)
}

fn pool() -> Option<&'static mut Pool> {
    // SAFETY: il kernel è single-thread; nessun altro riferimento a `POOL` è attivo qui.
    unsafe { (*addr_of_mut!(POOL)).as_mut() }
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

/// Elenco ricorsivo dei file di `USER` come (percorso relativo, testo). Non testuali: saltati.
fn walk(p: &mut Pool, ds: DsId, rel: &str, out: &mut Vec<(String, Vec<u8>)>, depth: usize) {
    if depth > DEPTH_MAX {
        return;
    }
    let Ok(entries) = p.readdir(ds, &format!("{USER}{rel}")) else { return };
    for e in entries {
        let child = format!("{rel}/{}", e.name);
        match e.ftype {
            FileType::Dir => walk(p, ds, &child, out, depth + 1),
            FileType::File => {
                if let Ok(b) = p.read_file(ds, &format!("{USER}{child}")) {
                    out.push((child.trim_start_matches('/').to_string(), b));
                }
            }
            FileType::Symlink => {}
        }
    }
}

/// File salvati in `USER` per il desktop: (percorso relativo, testo). Vuoto se non c'è il pool.
pub fn load() -> &'static [(&'static str, &'static str)] {
    let Some(p) = pool() else { return &[] };
    let Some(ds) = p.find("root") else { return &[] };
    let mut raw = Vec::new();
    walk(p, ds, "", &mut raw, 0);
    let mut out = Vec::new();
    for (name, bytes) in raw {
        if let Ok(t) = core::str::from_utf8(&bytes) {
            out.push((leak(&name), leak(t)));
        }
    }
    Box::leak(out.into_boxed_slice())
}

/// File del desktop sotto `/kintsugi` come (percorso relativo, testo).
fn collect<const N: usize>(v: &Vfs<N>, dir: Id, rel: &str, out: &mut Vec<(String, &'static str)>, depth: usize) {
    if depth > DEPTH_MAX {
        return;
    }
    for id in v.children(dir) {
        let child = format!("{rel}/{}", v.name(id));
        if v.is_dir(id) {
            collect(v, id, &child, out, depth + 1);
        } else {
            out.push((child.trim_start_matches('/').to_string(), v.body(id)));
        }
    }
}

/// Riporta su Kintsugi le differenze di `/kintsugi`: scrive i file nuovi o cambiati,
/// rimuove quelli cancellati, poi `sync`. Le cartelle vuote restano.
pub fn save<const N: usize>(v: &Vfs<N>) {
    let Some(root) = v.resolve(ROOT, "/kintsugi") else { return };
    let Some(p) = pool() else { return };
    let Some(ds) = p.find("root") else { return };
    let mut want = Vec::new();
    collect(v, root, "", &mut want, 0);
    let mut have = Vec::new();
    walk(p, ds, "", &mut have, 0);
    for (name, _) in &have {
        if !want.iter().any(|(w, _)| w == name) {
            let _ = p.unlink(ds, &format!("{USER}/{name}"));
        }
    }
    for (name, body) in &want {
        if have.iter().any(|(h, b)| h == name && b.as_slice() == body.as_bytes()) {
            continue;
        }
        let path = format!("{USER}/{name}");
        if let Some((parent, _)) = path.rsplit_once('/') {
            let _ = p.mkdir_all(ds, parent);
        }
        let _ = p.write_file(ds, &path, body.as_bytes());
    }
    let _ = p.sync();
}

/// Chiamata all'avvio. Nessun disco slave: il file system resta spento.
pub fn boot() {
    let Some(dev) = AtaSlave::probe() else {
        kprintln!("[avviso] Kintsugi: nessun disco dati (ATA slave)");
        return;
    };
    let mb = dev.blocks * BS as u64 >> 20;
    let t0 = timer::now_us();
    match run(dev) {
        Ok((txg, boots, blocks)) => {
            let ms = (timer::now_us() - t0) / 1000;
            kprintln!(&format!("[ok] Kintsugi: pool da {} MB montato, avvio n. {} salvato (txg {}, {} blocchi verificati, {} ms)", mb, boots, txg, blocks, ms));
        }
        Err(e) => kprintln!(&format!("[errore] Kintsugi: {:?}", e)),
    }
}
