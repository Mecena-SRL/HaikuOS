//! Chiave DeepSeek per Hermes: scrive `DEEPSEEK_API_KEY` in `<home>/.env`
//! (file letto da Hermes all'avvio), con permessi 0600 e scrittura atomica.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const VAR: &str = "DEEPSEEK_API_KEY";

/// Controllo di forma: `sk-...`, senza spazi né caratteri che rompono il file `.env`.
pub fn validate(key: &str) -> Result<(), String> {
    let bad = key.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '=' | '#'));
    if !key.starts_with("sk-") || key.len() < 20 || key.len() > 256 || bad {
        return Err("chiave non valida: attesa forma sk-... senza spazi".into());
    }
    Ok(())
}

/// Imposta la chiave in `<home>/.env`, sostituendo la riga esistente e lasciando le altre.
pub fn set_key(home: &Path, key: &str) -> Result<PathBuf, String> {
    validate(key)?;
    fs::create_dir_all(home).map_err(|e| e.to_string())?;
    let file = home.join(".env");
    let old = fs::read_to_string(&file).unwrap_or_default();
    let prefix = format!("{VAR}=");
    let mut lines: Vec<&str> = old.lines().filter(|l| !l.starts_with(&prefix)).collect();
    let line = format!("{prefix}{key}");
    lines.push(&line);
    let tmp = home.join(".env.tmp");
    write_private(&tmp, &(lines.join("\n") + "\n"))?;
    fs::rename(&tmp, &file).map_err(|e| e.to_string())?;
    Ok(file)
}

fn write_private(p: &Path, text: &str) -> Result<(), String> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(p).map_err(|e| e.to_string())?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hdev-ds-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    const K1: &str = "sk-aaaaaaaaaaaaaaaaaaaaaaaa";
    const K2: &str = "sk-bbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn rejects_bad_keys() {
        assert!(validate("abc").is_err());
        assert!(validate("sk-short").is_err());
        assert!(validate("sk-aaaa bbbbbbbbbbbbbbbbbbbb").is_err());
        assert!(validate("sk-aaaaaaaaaaaaaaaaaaaaaaaa\"").is_err());
        assert!(validate(K1).is_ok());
    }

    #[test]
    fn replaces_key_and_keeps_other_lines() {
        let d = tmp("replace");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join(".env"), "OTHER=1\nDEEPSEEK_API_KEY=sk-old-old-old-old-old-old\n").unwrap();
        let f = set_key(&d, K1).unwrap();
        set_key(&d, K2).unwrap();
        let text = fs::read_to_string(&f).unwrap();
        assert_eq!(text, format!("OTHER=1\nDEEPSEEK_API_KEY={K2}\n"));
        assert!(!d.join(".env.tmp").exists());
    }

    #[test]
    fn invalid_key_writes_nothing() {
        let d = tmp("bad");
        assert!(set_key(&d, "nope").is_err());
        assert!(!d.join(".env").exists());
    }

    #[cfg(unix)]
    #[test]
    fn file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("perm");
        let f = set_key(&d, K1).unwrap();
        assert_eq!(fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
