//! Recupero d'emergenza da un altro computer: copia in una cartella i file di un pool che non si monta più. I dischi
//! si leggono soltanto. Uso: `recupera <cartella> <disco, partizione o immagine>...`; le password si chiedono.
use kintsugi::rescue::Rescue;
use kintsugi::dev::DevError;
use kintsugi::{part, BlockDevice, DsId, DsKind, Error, FileType, BS};
use std::cell::RefCell;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

struct Disk(File, u64);

impl BlockDevice for Disk {
    fn blocks(&self) -> u64 {
        self.1
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        self.0.seek(SeekFrom::Start(lba * BS as u64)).and_then(|_| self.0.read_exact(buf)).map_err(|_| DevError)
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<(), DevError> {
        Err(DevError)
    }
    fn flush(&mut self) -> Result<(), DevError> {
        Ok(())
    }
}

fn open(path: &str) -> std::io::Result<Box<dyn BlockDevice>> {
    let mut f = File::open(path)?;
    let n = f.seek(SeekFrom::End(0))? / BS as u64;
    Ok(Box::new(Disk(f, n)))
}

fn ask(what: &str) -> String {
    eprint!("{what}: ");
    let mut l = String::new();
    std::io::stdin().read_line(&mut l).unwrap();
    l.trim_end_matches(['\r', '\n']).into()
}

#[derive(Default)]
struct Sum {
    files: u64,
    holed: u64,
    failed: u64,
}

fn copy(r: &mut Rescue, ds: DsId, dir: &str, to: &Path, sum: &mut Sum) {
    let mut list = r.pool.readdir(ds, dir);
    // Una cartella protetta, come la casa di un utente.
    while list == Err(Error::Locked) {
        let p = ask(&format!("Password di {dir} (vuota: salta)"));
        if p.is_empty() {
            break;
        }
        match r.pool.unlock(ds, dir, p.as_bytes()) {
            Err(Error::BadKey) => eprintln!("password sbagliata"),
            _ => list = r.pool.readdir(ds, dir),
        }
    }
    let list = match list {
        Ok(l) => l,
        Err(e) => return eprintln!("  {dir}: {e:?}"),
    };
    for e in list {
        let path = format!("{}/{}", dir.trim_end_matches('/'), e.name);
        // Un nome non deve mai uscire dalla cartella scelta, chiunque l'abbia scritto sul disco.
        let safe = e.name.replace(['/', '\\', '\0'], "_");
        let dest = to.join(if safe == "." || safe == ".." || safe.is_empty() { "_" } else { &safe });
        let done = match e.ftype {
            FileType::Dir => {
                let ok = std::fs::create_dir_all(&dest).is_ok();
                if ok {
                    copy(r, ds, &path, &dest, sum);
                }
                ok
            }
            // Un collegamento diventa un file di testo con dentro la sua meta: seguirlo potrebbe portare fuori.
            FileType::Symlink => r.pool.readlink(ds, &path).is_ok_and(|t| std::fs::write(&dest, t).is_ok()),
            FileType::File => match file(r, ds, e.ino, &dest) {
                Ok(0) => {
                    sum.files += 1;
                    true
                }
                Ok(n) => {
                    sum.holed += 1;
                    eprintln!("  {path}: {n} byte persi, al loro posto ci sono zeri");
                    true
                }
                Err(_) => false,
            },
        };
        if !done {
            sum.failed += 1;
            eprintln!("  {path}: non copiato");
        }
    }
}

fn file(r: &mut Rescue, ds: DsId, ino: u64, to: &PathBuf) -> Result<u64, Box<dyn std::error::Error>> {
    let size = r.pool.stat(ds, ino).map_err(|e| format!("{e:?}"))?.size;
    let (mut f, mut at, mut lost) = (File::create(to)?, 0, 0);
    while at < size {
        let (b, n) = r.read(ds, ino, at, 4 << 20).map_err(|e| format!("{e:?}"))?;
        if b.is_empty() {
            break;
        }
        f.write_all(&b)?;
        at += b.len() as u64;
        lost += n;
    }
    Ok(lost)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [to, disks @ ..] = &args[..] else { return eprintln!("uso: recupera <cartella> <disco>...") };
    if disks.is_empty() {
        return eprintln!("uso: recupera <cartella> <disco>...");
    }
    // Di un disco intero servono le partizioni Kintsugi.
    let members = || -> Vec<Option<Box<dyn BlockDevice>>> {
        let mut v = Vec::new();
        for d in disks {
            match open(d) {
                Ok(mut b) => match part::read_gpt(b.as_mut()) {
                    Some(t) => {
                        let d = Rc::new(RefCell::new(b));
                        let slices = t.iter().filter(|p| p.is_kintsugi()).filter_map(|p| part::Slice::new(d.clone(), p));
                        v.extend(slices.map(|s| Some(Box::new(s) as Box<dyn BlockDevice>)));
                    }
                    None => v.push(Some(b)),
                },
                Err(e) => eprintln!("{d}: {e}"),
            }
        }
        v
    };
    let mut secret: Option<String> = None;
    let mut r = loop {
        match Rescue::open(members(), secret.as_deref().map(str::as_bytes), b"recupera") {
            Ok(r) => break r,
            Err(e @ (Error::Locked | Error::BadKey)) => {
                if e == Error::BadKey {
                    eprintln!("password sbagliata");
                }
                secret = Some(ask("Password dei dischi"));
            }
            Err(Error::NotFound) => return eprintln!("qui non c'è un pool Kintsugi"),
            Err(e) => return eprintln!("niente da recuperare: {e:?}"),
        }
    };
    let missing = r.pool.missing();
    if !missing.is_empty() {
        eprintln!("mancano {} dischi del pool: se li hai, aggiungili al comando", missing.len());
    }
    let volumes: Vec<_> = r.pool.datasets().into_iter().filter(|d| d.kind == DsKind::Fs).collect();
    for v in volumes {
        println!("volume {}", v.name);
        let mut m = r.mend(v.id);
        while m == Err(Error::Locked) {
            let p = ask(&format!("Password di {} (vuota: salta)", v.name));
            if p.is_empty() {
                break;
            }
            m = r.pool.load_key(v.id, p.as_bytes()).and_then(|_| r.mend(v.id));
            if m == Err(Error::BadKey) {
                eprintln!("password sbagliata");
                m = Err(Error::Locked);
            }
        }
        let m = match m {
            Ok(m) => m,
            Err(e) => {
                eprintln!("  saltato: {e:?}");
                continue;
            }
        };
        if m.holes > 0 {
            println!("  rami rovinati: {}, di cui {} senza una versione precedente; {} oggetti senza nome in «{}»", m.holes, m.lost, m.found, kintsugi::rescue::FOUND);
        }
        let dest = Path::new(to).join(v.name.replace(['/', '\\'], "_"));
        if let Err(e) = std::fs::create_dir_all(&dest) {
            return eprintln!("{}: {e}", dest.display());
        }
        let mut s = Sum::default();
        copy(&mut r, v.id, "/", &dest, &mut s);
        println!("  {} file interi, {} con buchi, {} non copiati", s.files, s.holed, s.failed);
    }
}
