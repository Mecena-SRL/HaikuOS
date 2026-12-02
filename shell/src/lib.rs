//! Shell minima di HaikuOS. Solo logica di comandi: niente I/O, così è testabile
//! sull'host. Il kernel fornisce la console (seriale) e chiama `run`.
//!
//! Comandi: `help`, `version`, `echo <testo>`.
//! `hdev install` e `hermes` rispondono che non sono ancora disponibili:
//! serve un runtime (Python 3.14) e uno stack di rete, che l'OS non ha ancora.

#![no_std]

pub const VERSION: &str = "HaikuOS 0.1 (shell minima)";

/// Risposta di un comando: testo da stampare.
pub type Reply = &'static str;

/// Esegue una riga di comando. Restituisce la risposta fissa, oppure `None` per le righe vuote e per `echo`.
pub fn run(line: &str) -> Result<Option<Reply>, &'static str> {
    let line = line.trim();
    let cmd = line.split(' ').next().unwrap_or("");
    match cmd {
        "" => Ok(None),
        "help" => Ok(Some(
            "comandi: help, version, echo <testo>, hdev, hermes",
        )),
        "version" => Ok(Some(VERSION)),
        "echo" => Ok(None), // il testo lo stampa il chiamante con `echo_text`
        "hdev" | "hermes" => Ok(Some(
            "non disponibile: serve un runtime Python 3.14 e lo stack di rete (vedi docs/architecture.md)",
        )),
        _ => Err("comando sconosciuto, scrivi 'help'"),
    }
}

/// Testo di `echo`: la parte dopo il comando.
pub fn echo_text(line: &str) -> Option<&str> {
    let line = line.trim();
    if line == "echo" {
        return Some("");
    }
    line.strip_prefix("echo ").map(str::trim_start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_line_is_noop() {
        assert_eq!(run("   "), Ok(None));
    }

    #[test]
    fn help_and_version() {
        assert!(run("help").unwrap().unwrap().contains("help"));
        assert_eq!(run("version"), Ok(Some(VERSION)));
    }

    #[test]
    fn hermes_and_hdev_say_unavailable() {
        assert!(run("hermes").unwrap().unwrap().starts_with("non disponibile"));
        assert!(run("hdev install x").is_ok());
    }

    #[test]
    fn unknown_command_errors() {
        assert!(run("rm -rf").is_err());
    }

    #[test]
    fn echo_keeps_text() {
        assert_eq!(echo_text("echo ciao mondo"), Some("ciao mondo"));
        assert_eq!(echo_text("echo"), Some(""));
        assert_eq!(echo_text("version"), None);
    }
}
