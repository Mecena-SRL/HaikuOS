//! Il volume sigillato del sistema: gli stessi file dello slot avviato (kernel e firmware), messi in un
//! volume Kintsugi che si legge soltanto e che vale solo con la firma di chi pubblica HaikuOS
//! (docs/kintsugi.md). Chi firma (`devtools seal`) e chi installa (il kernel) devono arrivare alla stessa
//! impronta: qui c'è l'unica descrizione di cosa va dove.
use crate::prelude::*;
use crate::fat32;
use crate::gpt::Part;
use crate::sector::{self, Dev};
use kintsugi::{DsId, Error, FsOpts, Ino, MemDev, Pool, Props};

/// Nome del volume nel pool, e quello di una copia ancora da finire.
pub const NAME: &str = "System";
pub const NEW: &str = "System.nuovo";
/// Come lo mostra Dischi.
pub const SHOWN: &str = "Sistema firmato";
/// Firma nello slot, in un file a parte: `build` (4 byte) e firma Ed25519 (64).
pub const SIG: &str = "boot/system.sig";
/// File dello slot e posto nel volume. Un archivio si apre nella cartella indicata.
pub const FILES: [(&str, &str); 4] =
    [("boot/loader.elf", "/Kernel/loader.elf"), ("boot/kernel.bin", "/Kernel/kernel.bin"), ("boot/kernel32.bin", "/Kernel/kernel32.bin"), ("boot/nvfw.tar", "/Firmware/")];

/// Crea il volume vuoto `name`.
pub fn create(p: &mut Pool, name: &str, copies: u8, parity: u8) -> Result<DsId, Error> {
    let fs = p.create_fs(name, FsOpts { props: Props { compress: true, dedup: false, copies, parity }, ..Default::default() })?;
    p.mkdir(fs, "/Kernel")?;
    p.mkdir(fs, "/Firmware")?;
    Ok(fs)
}

/// File vuoto da riempire a pezzi (il kernel è grande).
pub fn start(p: &mut Pool, fs: DsId, to: &str) -> Result<Ino, Error> {
    p.create(fs, to)
}

/// Mette un archivio di firmware nella cartella `to`.
pub fn unpack(p: &mut Pool, fs: DsId, to: &str, tar: &[u8]) -> Result<(), Error> {
    for (name, data) in crate::install::untar(tar) {
        let path = format!("{to}{name}");
        p.mkdir_all(fs, path.rsplit_once('/').map_or("/", |x| x.0))?;
        p.write_file(fs, &path, data)?;
    }
    Ok(())
}

/// Impronta da firmare per i file di uno slot (percorsi `boot/...`; quelli che non servono si ignorano).
pub fn digest(files: &[(&str, &[u8])]) -> Result<[u8; 32], Error> {
    let bytes: usize = files.iter().map(|f| f.1.len()).sum();
    let mut p = Pool::format(vec![Box::new(MemDev::new((bytes / 4096 * 2) as u64 + 4096))], b"sigillo")?;
    let fs = create(&mut p, NAME, 1, 0)?;
    for (from, to) in FILES {
        let Some((_, data)) = files.iter().find(|f| f.0 == from) else { continue };
        if to.ends_with('/') {
            unpack(&mut p, fs, to, data)?;
        } else {
            let ino = start(&mut p, fs, to)?;
            p.write(fs, ino, 0, data)?;
        }
    }
    p.seal_digest(fs)
}

/// Copia a pezzi dallo slot al volume nuovo: la scrivania non si ferma.
pub struct Job {
    fs: DsId,
    /// Primo settore, byte e file d'arrivo.
    todo: Vec<(u64, u32, Ino)>,
    off: u64,
    sig: Vec<u8>,
}

/// Byte copiati a ogni passo.
pub const STEP: usize = 256 << 10;

impl Job {
    /// Comincia dallo slot `part` di `d`. `None`: lo slot non ha la firma (compilato in casa, o scritto da una
    /// versione più vecchia).
    pub fn start(p: &mut Pool, d: &Dev, part: &Part, copies: u8, parity: u8) -> Result<Option<Job>, Error> {
        let Some(sig) = fat32::read_file(d, part, SIG) else { return Ok(None) };
        clean(p)?;
        let fs = create(p, NEW, copies, parity)?;
        let mut j = Job { fs, todo: Vec::new(), off: 0, sig };
        for (from, to) in FILES {
            if to.ends_with('/') {
                if let Some(tar) = fat32::read_file(d, part, from) {
                    unpack(p, fs, to, &tar)?;
                }
            } else if let Some((lba, size)) = fat32::find(d, part, from) {
                j.todo.push((lba, size, start(p, fs, to)?));
            }
        }
        Ok(Some(j))
    }

    /// Un pezzo. Vero quando i file ci sono tutti.
    pub fn step(&mut self, p: &mut Pool, d: &Dev) -> Result<bool, Error> {
        let Some(&(lba, size, ino)) = self.todo.first() else { return Ok(true) };
        let n = (size as u64 - self.off).min(STEP as u64);
        if n > 0 {
            let mut b = sector::read(d, lba + self.off / 512, n.div_ceil(512)).map_err(|_| Error::Io)?;
            b.truncate(n as usize);
            p.write(self.fs, ino, self.off, &b)?;
            self.off += n;
        }
        if self.off % (4 << 20) == 0 || self.off == size as u64 {
            p.sync()?;
        }
        if self.off == size as u64 {
            self.todo.remove(0);
            self.off = 0;
        }
        Ok(self.todo.is_empty())
    }

    /// Sigilla e mette il volume al posto di quello di prima, in un colpo solo. `BadSeal`: i file dello slot
    /// non sono quelli firmati.
    pub fn finish(self, p: &mut Pool, ok: &dyn Fn(&[u8; 32], &[u8]) -> bool) -> Result<(), Error> {
        p.seal_volume(self.fs, &self.sig, ok)?;
        match p.find(NAME) {
            Some(old) => p.replace_fs(self.fs, old),
            None => p.rename_fs(self.fs, NAME),
        }
    }
}

/// Via la copia rimasta a metà (corrente mancata, spazio finito).
pub fn clean(p: &mut Pool) -> Result<(), Error> {
    p.find(NEW).map_or(Ok(()), |fs| p.destroy(fs))
}
