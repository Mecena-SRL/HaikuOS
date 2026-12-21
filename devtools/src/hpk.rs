//! `hdev hpk`: crea, legge e verifica i pacchetti nativi `.hpk` (docs/package-format.md).
//! Il formato vive in `haiku-pkg`; qui solo file, cargo e testo per chi lo usa.
use haiku_pkg::{Manifest, Package, EXEC};
use std::path::Path;
use std::process::Command;

pub const MANIFEST: &str = "haiku-package.toml";
/// Mai nel pacchetto: il manifest va a parte, il resto è roba di compilazione.
const SKIP: [&str; 5] = ["target", "src", "Cargo.toml", "Cargo.lock", "build.rs"];

fn err(e: haiku_pkg::Error) -> String {
    format!("pacchetto: {e:?}")
}

/// N byte da 2N cifre esadecimali.
pub fn unhex<const N: usize>(s: &str) -> Result<[u8; N], String> {
    let s = s.trim();
    let mut o = [0u8; N];
    if s.len() != 2 * N {
        return Err(format!("servono {} cifre esadecimali", 2 * N));
    }
    for (i, b) in o.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| "cifra non valida")?;
    }
    Ok(o)
}

fn walk(root: &Path, rel: &str, out: &mut Vec<(String, Vec<u8>, u32)>) -> Result<(), String> {
    let mut ents: Vec<_> = std::fs::read_dir(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?.flatten().collect();
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let name = e.file_name().into_string().map_err(|_| "nome di file non UTF-8")?;
        if name.starts_with('.') || (rel.is_empty() && (name == MANIFEST || SKIP.contains(&name.as_str()))) {
            continue;
        }
        let p = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        let t = e.file_type().map_err(|e| e.to_string())?;
        if t.is_dir() {
            walk(root, &p, out)?;
        } else if t.is_file() {
            #[cfg(unix)]
            let x = { use std::os::unix::fs::PermissionsExt; e.metadata().map_err(|e| e.to_string())?.permissions().mode() & 0o111 != 0 };
            #[cfg(not(unix))]
            let x = false;
            out.push((p.clone(), std::fs::read(root.join(&p)).map_err(|e| format!("{p}: {e}"))?, if x { EXEC } else { 0 }));
        } else {
            return Err(format!("{p}: solo file e cartelle (niente collegamenti)"));
        }
    }
    Ok(())
}

/// Compila (se `cargo_target`) e impacchetta `dir`. Con cargo, il binario `release` che ha il nome
/// dell'ultima parte di `entry` diventa `entry`. Ritorna il `.hpk` firmato con `dev_seed`.
pub fn build(dir: &Path, dev_seed: &[u8; 32], chain: &[u8; 64], cargo_target: Option<&str>) -> Result<Vec<u8>, String> {
    let text = std::fs::read_to_string(dir.join(MANIFEST)).map_err(|e| format!("{MANIFEST}: {e}"))?;
    let m = Manifest::parse(&text).map_err(err)?;
    let mut files = Vec::new();
    walk(dir, "", &mut files)?;
    if let Some(t) = cargo_target {
        let ok = Command::new("cargo").args(["build", "--release", "--target", t]).current_dir(dir).status().map_err(|e| e.to_string())?;
        if !ok.success() {
            return Err("cargo build non riuscito".into());
        }
        let bin = m.entry.rsplit('/').next().unwrap_or(m.entry);
        let p = dir.join("target").join(t).join("release").join(bin);
        let data = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        files.retain(|f| f.0 != m.entry);
        files.push((m.entry.to_string(), data, EXEC));
    }
    match files.iter_mut().find(|f| f.0 == m.entry) {
        Some(f) => f.2 |= EXEC,
        None => return Err(format!("entry «{}» non trovato nel pacchetto", m.entry)),
    }
    let refs: Vec<(&str, &[u8], u32)> = files.iter().map(|(p, d, f)| (p.as_str(), d.as_slice(), *f)).collect();
    haiku_pkg::pack(&text, &refs, dev_seed, chain).map_err(err)
}

/// Descrizione leggibile; con `root` verifica anche catena, firma e digest.
pub fn info(b: &[u8], root: Option<&[u8; 32]>) -> Result<String, String> {
    let p = Package::parse(b).map_err(err)?;
    let m = match root {
        Some(r) => p.verify(r).map_err(err)?,
        None => Manifest::parse(p.manifest).map_err(err)?,
    };
    let [a, b2, c] = m.version;
    let mut s = format!(
        "{} ({}) {a}.{b2}.{c}\nsviluppatore: {}\npermessi: {:#x}\nquota: {} thread, {} KB RAM, {} KB VRAM\n{}\n",
        m.name, m.id, crate::release::hex(p.dev_key), m.caps.bits(), m.quota.threads, m.quota.ram_kb, m.quota.vram_kb,
        if root.is_some() { "firma: valida" } else { "firma: NON verificata" }
    );
    for f in p.files() {
        s += &format!("{} {:>9} {}\n", if f.flags & EXEC != 0 { 'x' } else { '-' }, f.data.len(), f.path);
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_e_verifica() {
        let d = std::env::temp_dir().join(format!("hpk-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::create_dir_all(d.join("target")).unwrap();
        std::fs::write(d.join(MANIFEST), "id = \"org.prova.ciao\"\nname = \"Ciao\"\nversion = \"0.1.0\"\narch = \"any\"\nentry = \"bin/ciao\"\n").unwrap();
        std::fs::write(d.join("bin/ciao"), b"\x7fELF").unwrap();
        std::fs::write(d.join("leggimi.txt"), b"ciao").unwrap();
        std::fs::write(d.join(".nascosto"), b"no").unwrap();
        std::fs::write(d.join("target/x"), b"no").unwrap();
        let (root, dev) = ([1u8; 32], [2u8; 32]);
        let chain = haiku_pkg::sign_dev_key(&root, &haiku_pkg::public_key(&dev));
        let b = build(&d, &dev, &chain, None).unwrap();
        let s = info(&b, Some(&haiku_pkg::public_key(&root))).unwrap();
        assert!(s.starts_with("Ciao (org.prova.ciao) 0.1.0\n"), "{s}");
        assert!(s.contains("x         4 bin/ciao\n") && s.contains("-         4 leggimi.txt\n") && s.contains("firma: valida"), "{s}");
        assert!(!s.contains("nascosto") && !s.contains("target"));
        assert!(info(&b, Some(&[3; 32])).is_err());
        std::fs::remove_file(d.join("bin/ciao")).unwrap();
        assert!(build(&d, &dev, &chain, None).unwrap_err().contains("entry"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
