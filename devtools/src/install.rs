//! Installazione di un pacchetto da sorgente (repo git o cartella locale).
//! Il binario prodotto finisce in `<prefix>/bin/<name>`, quindi nel PATH
//! del terminale. Scrittura atomica: copia temporanea, poi rinomina.

use crate::manifest::Manifest;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Vero se `src` è un URL git (https, http, git@ o suffisso .git).
pub fn is_git(src: &str) -> bool {
    src.starts_with("https://")
        || src.starts_with("http://")
        || src.starts_with("git@")
        || src.ends_with(".git")
}

/// Ottiene il sorgente: clona un repo git (shallow) in `work`, oppure usa la cartella locale.
pub fn fetch(src: &str, work: &Path) -> Result<PathBuf, String> {
    if is_git(src) {
        let dir = work.join("src");
        let st = Command::new("git")
            .args(["clone", "--depth", "1", src])
            .arg(&dir)
            .status()
            .map_err(|e| format!("git: {e}"))?;
        return if st.success() { Ok(dir) } else { Err(format!("git clone fallito: {st}")) };
    }
    let p = PathBuf::from(src);
    if p.is_dir() { Ok(p) } else { Err(format!("{src}: non è un repo git né una cartella")) }
}

/// Compila (se il manifest ha `build`) e copia `bin` in `<prefix>/bin/<name>`.
pub fn install(src_dir: &Path, prefix: &Path) -> Result<PathBuf, String> {
    let text = fs::read_to_string(src_dir.join("haiku.toml")).map_err(|e| format!("haiku.toml: {e}"))?;
    let pkg = Manifest::parse(&text)?.package;
    if pkg.name.contains('/') || pkg.name.starts_with('.') {
        return Err(format!("nome pacchetto non valido: '{}'", pkg.name));
    }
    let bin = pkg.bin.clone().ok_or_else(|| format!("{}: campo `bin` mancante", pkg.name))?;
    if let Some(rev) = &pkg.rev {
        pin_rev(src_dir, rev)?;
    }
    if let Some(cmd) = &pkg.build {
        let st = Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .env("HDEV_PREFIX", prefix)
            .current_dir(src_dir)
            .status()
            .map_err(|e| format!("build: {e}"))?;
        if !st.success() {
            return Err(format!("{}: build fallita ({st})", pkg.name));
        }
    }
    let built = src_dir.join(&bin);
    if !built.is_file() {
        return Err(format!("{}: binario '{bin}' non trovato", pkg.name));
    }
    let bin_dir = prefix.join("bin");
    fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
    let tmp = bin_dir.join(format!(".{}.tmp", pkg.name));
    let dest = bin_dir.join(&pkg.name);
    fs::copy(&built, &tmp).map_err(|e| format!("{}: {e}", pkg.name))?;
    set_exec(&tmp)?;
    fs::rename(&tmp, &dest).map_err(|e| format!("{}: {e}", pkg.name))?;
    Ok(dest)
}

/// Verifica che la sorgente sia il commit `rev`: se è un repo git, lo recupera e lo fissa.
/// Errore se il commit non corrisponde.
fn pin_rev(src_dir: &Path, rev: &str) -> Result<(), String> {
    if !src_dir.join(".git").exists() {
        return Err(format!("rev {rev}: la sorgente non è un repo git"));
    }
    let git = |args: &[&str]| -> Result<(), String> {
        let st = Command::new("git").args(args).current_dir(src_dir).status().map_err(|e| e.to_string())?;
        if st.success() { Ok(()) } else { Err(format!("git {}: {st}", args[0])) }
    };
    let head = || -> Result<String, String> {
        let out = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(src_dir).output().map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    if head()? != rev {
        git(&["fetch", "--depth", "1", "origin", rev])?;
        git(&["checkout", "--detach", "FETCH_HEAD"])?;
    }
    let got = head()?;
    if got == rev { Ok(()) } else { Err(format!("rev non corrisponde: atteso {rev}, ottenuto {got}")) }
}

#[cfg(unix)]
fn set_exec(p: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn set_exec(_: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hdev-inst-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn src(tag: &str, toml: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = tmp(tag);
        fs::write(d.join("haiku.toml"), toml).unwrap();
        for (f, c) in files {
            fs::write(d.join(f), c).unwrap();
        }
        d
    }

    const OK: &str = "[package]\nname = \"tool\"\nversion = \"1\"\narchs = [\"host\"]\nbin = \"tool.sh\"\n";

    #[test]
    fn detects_git_urls() {
        assert!(is_git("https://github.com/x/y"));
        assert!(is_git("git@host:x/y.git"));
        assert!(!is_git("/home/user/pkg"));
    }

    #[test]
    fn installs_executable_bin() {
        let s = src("ok", OK, &[("tool.sh", "echo hi")]);
        let p = tmp("ok-prefix");
        let dest = install(&s, &p).unwrap();
        assert_eq!(dest, p.join("bin/tool"));
        assert_eq!(fs::read_to_string(&dest).unwrap(), "echo hi");
        assert!(!p.join("bin/.tool.tmp").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&dest).unwrap().permissions().mode() & 0o777, 0o755);
        }
    }

    #[test]
    fn missing_bin_field_errors() {
        let s = src("nobin", "[package]\nname = \"x\"\nversion = \"1\"\narchs = [\"host\"]\n", &[]);
        assert!(install(&s, &tmp("nobin-p")).unwrap_err().contains("bin"));
    }

    #[test]
    fn missing_artifact_errors() {
        let s = src("noart", OK, &[]);
        assert!(install(&s, &tmp("noart-p")).unwrap_err().contains("tool.sh"));
    }

    #[test]
    fn pins_exact_rev_and_rejects_wrong_one() {
        let s = src("pin", OK, &[("tool.sh", "x")]);
        let g = |a: &[&str]| assert!(Command::new("git").args(a).current_dir(&s).status().unwrap().success());
        g(&["init", "-q"]);
        g(&["add", "."]);
        g(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init"]);
        let sha = String::from_utf8(Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&s).output().unwrap().stdout).unwrap();
        let sha = sha.trim().to_string();
        assert!(pin_rev(&s, &sha).is_ok());
        assert!(pin_rev(&s, &"0".repeat(40)).is_err());
    }

    #[test]
    fn failing_build_installs_nothing() {
        let t = "[package]\nname = \"tool\"\nversion = \"1\"\narchs = [\"host\"]\nbin = \"tool.sh\"\nbuild = \"exit 3\"\n";
        let s = src("fail", t, &[("tool.sh", "x")]);
        let p = tmp("fail-p");
        assert!(install(&s, &p).unwrap_err().contains("build fallita"));
        assert!(!p.join("bin/tool").exists());
    }
}
