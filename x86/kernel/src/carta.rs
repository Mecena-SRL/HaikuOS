//! I documenti della suite su Kintsugi: nomi ammessi, scrittura atomica, elenco. Lo usano i kernel a 64 e 32 bit.
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_accounts::recovery::normalize;
use haiku_desk::app::HomeOp;
use kintsugi::{DsId, Error, Pool};

pub const CARTA: &str = "/carta";
pub const CARTA_MAX: u64 = 4 << 20;
pub const CARTA_FILES: usize = 64;

/// Nome di un documento, anche in sottocartelle fino a 3 livelli (`Lavoro/Clienti/Nota.md`).
pub fn name_ok(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    let ok = |p: &str| !p.is_empty() && p.len() <= 160 && !p.starts_with('.') && !p.contains('\\') && !p.chars().any(char::is_control);
    parts.len() <= 4
        && parts.iter().all(|p| ok(p))
        && [".hdoc", ".txt", ".md", ".canvas", ".hbase", ".diapason", ".docx", ".odt", ".xlsx", ".csv", ".pptx", ".pdf", ".ttf", ".otf", ".woff", ".woff2", ".wav", ".mp3", ".zip", ".ics", ".vcf", ".copia"].iter().any(|e| name.to_ascii_lowercase().ends_with(e))
}

pub fn write(p: &mut Pool, fs: DsId, root: &str, name: &str, data: &[u8], replace: bool) -> bool {
    if !name_ok(name) || data.len() as u64 > CARTA_MAX { return false; }
    let (dir, name) = match name.rsplit_once('/') {
        Some((a, b)) => (format!("{}/{}", root, a), b),
        None => (root.into(), name),
    };
    // Un carattere scritto vuoto è tolto (Caratteri → Rimuovi).
    if data.is_empty() && replace && dir.ends_with("/Caratteri") {
        return p.unlink(fs, &format!("{}/{}", dir, name)).and_then(|_| p.sync()).is_ok();
    }
    if p.mkdir_all(fs, &dir).is_err() { return false; }
    let Ok(list) = p.readdir(fs, &dir) else { return false };
    match list.iter().find(|e| e.name == name) {
        Some(e) if !replace || e.ftype != kintsugi::FileType::File => return false,
        None if list.len() >= CARTA_FILES => return false,
        _ => {}
    }
    let path = format!("{}/{}", dir, name);
    let Some(temp_name) = (0..CARTA_FILES)
        .map(|n| format!(".carta-salvataggio-{}", n))
        .find(|n| !list.iter().any(|e| e.name == *n))
    else { return false };
    let temp = format!("{}/{}", dir, temp_name);
    // Non troncare il documento precedente: scrittura completa su un inode
    // temporaneo, commit, poi sostituzione atomica del nome e commit.
    if p.write_file(fs, &temp, data).and_then(|_| p.save()).is_err() {
        let _ = p.unlink(fs, &temp);
        return false;
    }
    if p.rename(fs, &temp, &path).is_err() {
        let _ = p.unlink(fs, &temp);
        return false;
    }
    p.save().is_ok()
}

/// I documenti sotto `root`, fino a 3 cartelle di profondità (al più 512 file, 16 MB).
pub fn files(p: &mut Pool, fs: DsId, root: &str) -> Vec<(String, Vec<u8>)> {
    let (mut out, mut todo, mut bytes) = (Vec::new(), alloc::vec![String::new()], 0u64);
    while let Some(rel) = todo.pop() {
        let dir = if rel.is_empty() { String::from(root) } else { format!("{}/{}", root, rel) };
        let Ok(list) = p.readdir(fs, &dir) else { continue };
        for e in list.into_iter().take(CARTA_FILES) {
            let name = if rel.is_empty() { e.name.clone() } else { format!("{}/{}", rel, e.name) };
            if e.ftype == kintsugi::FileType::Dir {
                if !e.name.starts_with('.') && name.matches('/').count() < 3 { todo.push(name); }
                continue;
            }
            if e.ftype != kintsugi::FileType::File || !name_ok(&name) || out.len() >= 512 { continue; }
            let Ok(size) = p.stat(fs, e.ino).map(|f| f.size) else { continue };
            if size > CARTA_MAX || bytes + size > 16 << 20 { continue; }
            if let Ok(b) = p.read_file(fs, &format!("{}/{}", dir, e.name)) {
                bytes += size;
                out.push((name, b));
            }
        }
    }
    out
}

/// Apre (o crea), cambia o recupera la casa cifrata `dir`, e salva. Rende la chiave di recupero se è nuova.
pub fn casa(p: &mut Pool, fs: DsId, dir: &str, op: HomeOp) -> Result<Option<String>, Error> {
    let k = match op {
        HomeOp::Open(pw) => match p.vault_slots(fs, dir) {
            Ok(_) => p.unlock(fs, dir, pw.as_bytes()).map(|_| None),
            Err(_) => home_create(p, fs, dir, pw),
        },
        HomeOp::Reset { key, new } => p
            .unlock(fs, dir, key.as_bytes())
            .or_else(|e| normalize(key).ok_or(e).and_then(|k| p.unlock(fs, dir, k.as_bytes())))
            .and_then(|_| p.rekey_vault(fs, dir, 0, new.as_bytes()))
            .map(|_| None),
        HomeOp::Password(pw) => match p.vault_slots(fs, dir) {
            Ok(n) => p.rekey_vault(fs, dir, 0, pw.as_bytes()).and_then(|_| if n < 2 && !pw.is_empty() { recovery(p, fs, dir).map(Some) } else { Ok(None) }),
            Err(_) => home_create(p, fs, dir, pw),
        },
    }?;
    p.save()?;
    Ok(k)
}

/// Crea la casa cifrata. Alla prima casa i documenti di prima (`/carta`) entrano nella casa.
fn home_create(p: &mut Pool, fs: DsId, dir: &str, pw: &str) -> Result<Option<String>, Error> {
    p.mkdir_all(fs, dir)?;
    p.seal(fs, dir, pw.as_bytes(), None)?;
    let docs = format!("{}/Documents", dir);
    p.mkdir(fs, &docs)?;
    for e in p.readdir(fs, CARTA).unwrap_or_default() {
        let old = format!("{}/{}", CARTA, e.name);
        if let Ok(b) = p.read_file(fs, &old) {
            p.write_file(fs, &format!("{}/{}", docs, e.name), &b)?;
            p.unlink(fs, &old)?;
        }
    }
    if pw.is_empty() { Ok(None) } else { recovery(p, fs, dir).map(Some) }
}

/// Chiave di recupero nuova nel posto 1 della casa (mai scritta in chiaro, né sulla seriale).
fn recovery(p: &mut Pool, fs: DsId, dir: &str) -> Result<String, Error> {
    let mut b = [0u8; 15];
    b.copy_from_slice(&crate::rng::bytes32()[..15]);
    let k = haiku_accounts::recovery::format(&b);
    p.rekey_vault(fs, dir, 1, normalize(&k).unwrap_or_default().as_bytes())?;
    Ok(k)
}
