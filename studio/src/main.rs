//! CLI di Haiku Studio (host): crea, controlla e riformatta un gioco `.hgame`, avvia il server MCP.

use haiku_studio::{check, format, mcp, presets};
use std::process::exit;

const HELP: &str = "Haiku Studio: editor di giochi di ruolo

uso: haiku-studio COMANDO [ARGOMENTI]

  new FILE [TITOLO]   crea un gioco nuovo (database pronto, villaggio, casa, eroe)
  check FILE          errori e avvisi (codice di uscita 1 se ci sono errori)
  fmt FILE            riscrive il file in forma canonica
  mcp FILE            server MCP su stdin/stdout (crea FILE se manca)
  presets             tile, aspetti, mappe modello e database pronti
  play FILE           gioca (non ancora disponibile)
  shot FILE           screenshot (non ancora disponibile)
  help                questo aiuto
";

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| a.get(i).map(String::as_str);
    let r = match (arg(0), arg(1)) {
        (None | Some("help" | "-h" | "--help"), _) => {
            print!("{HELP}");
            Ok(())
        }
        (Some("presets"), _) => {
            print!("{}", mcp::presets_text());
            Ok(())
        }
        (Some("new"), Some(f)) => new(f, arg(2)),
        (Some("check"), Some(f)) => check_file(f),
        (Some("fmt"), Some(f)) => mcp::load(f).and_then(|p| mcp::save(f, &format::write(&p))).map(|_| println!("{f}: riscritto")),
        (Some("mcp"), Some(f)) => mcp::serve(f, std::io::stdin().lock(), std::io::stdout().lock()),
        // TODO: collegare al motore (play.rs, view.rs) quando sarà pronto.
        (Some("play" | "shot"), _) => Err("non ancora disponibile".into()),
        (Some(c @ ("new" | "check" | "fmt" | "mcp")), None) => Err(format!("{c}: manca il file (haiku-studio help)")),
        (Some(c), _) => Err(format!("comando sconosciuto '{c}' (haiku-studio help)")),
    };
    if let Err(e) = r {
        eprintln!("haiku-studio: {e}");
        exit(1);
    }
}

fn new(f: &str, title: Option<&str>) -> Result<(), String> {
    if std::path::Path::new(f).exists() {
        return Err(format!("{f} esiste già"));
    }
    let stem = std::path::Path::new(f).file_stem().and_then(|s| s.to_str()).unwrap_or("Gioco");
    let p = format::parse(&presets::starter(title.unwrap_or(stem))).map_err(|e| e.msg)?;
    mcp::save(f, &format::write(&p))?;
    println!("{f}: creato");
    Ok(())
}

fn check_file(f: &str) -> Result<(), String> {
    let v = check::check(&mcp::load(f)?);
    for i in &v {
        println!("{i}");
    }
    let e = v.iter().filter(|i| i.is_error()).count();
    println!("{f}: {e} errori, {} avvisi", v.len() - e);
    if e > 0 {
        exit(1);
    }
    Ok(())
}
