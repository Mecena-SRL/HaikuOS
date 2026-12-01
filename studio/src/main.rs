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
  play FILE           gioca dal terminale: w a s d, z = Ok, x = Annulla, m = menu, q = esci
  shot FILE OUT.ppm [LxA] [PASSI]
                      gioca i PASSI (separati da ';', es. \"goto 3 7;talk 4 3\") e salva lo schermo
  edit-shot FILE OUT.ppm [LxA] [MAPPA] [TASTI]
                      salva lo schermo dell'editor (sulla MAPPA, dopo i TASTI separati
                      da spazi: un carattere, up, down, left, right, enter, esc)
  wav FILE OUT.wav [CANZONE|SUONO] [SECONDI]
                      genera l'audio di una canzone o di un effetto (progetto o preset;
                      senza id la musica della mappa iniziale) e lo descrive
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
        (Some("play"), Some(f)) => play(f),
        (Some("shot"), Some(f)) => shot(f, arg(2), arg(3), arg(4), false),
        (Some("edit-shot"), Some(f)) => edit_shot(f, arg(2), arg(3), arg(4), arg(5)),
        (Some(c @ ("new" | "check" | "fmt" | "mcp" | "play" | "shot" | "edit-shot" | "wav")), None) => Err(format!("{c}: manca il file (haiku-studio help)")),
        (Some("wav"), Some(f)) => wav(f, arg(2), arg(3), arg(4)),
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

/// Gioca dal terminale: un tasto per carattere, ogni riga mostra lo stato.
fn play(f: &str) -> Result<(), String> {
    use haiku_studio::play::{Key, Play};
    use std::io::BufRead;
    let mut g = Play::new(&mcp::load(f)?);
    println!("{}", g.describe());
    for line in std::io::stdin().lock().lines() {
        for c in line.map_err(|e| e.to_string())?.chars() {
            let k = match c {
                'w' => Key::Up,
                's' => Key::Down,
                'a' => Key::Left,
                'd' => Key::Right,
                'z' => Key::Ok,
                'x' => Key::Cancel,
                'm' => Key::Menu,
                'q' => return Ok(()),
                _ => continue,
            };
            g.key(k);
            for _ in 0..30 {
                g.tick();
            }
        }
        println!("{}", g.describe());
        if g.won {
            return Ok(());
        }
    }
    Ok(())
}

/// Screenshot dell'editor sulla mappa `map` dopo i tasti `keys`.
fn edit_shot(f: &str, out: Option<&str>, size: Option<&str>, map: Option<&str>, keys: Option<&str>) -> Result<(), String> {
    if map.is_none() && keys.is_none() {
        return shot(f, out, size, None, true);
    }
    use haiku_studio::editor::{EdKey, Editor};
    let p = mcp::load(f)?;
    let mut ed = Editor::new(p);
    let (w, h) = wh(size)?;
    ed.resize(w, h);
    if let Some(m) = map.filter(|m| !m.is_empty()) {
        let i = ed.proj.maps.iter().position(|x| x.id == m).ok_or_else(|| format!("la mappa '{m}' non esiste"))?;
        ed.open_map(i);
    }
    for k in keys.unwrap_or("").split_whitespace() {
        ed.key(match k {
            "up" => EdKey::Up,
            "down" => EdKey::Down,
            "left" => EdKey::Left,
            "right" => EdKey::Right,
            "enter" => EdKey::Enter,
            "esc" => EdKey::Esc,
            k => EdKey::Char(k.chars().next().unwrap_or(' ')),
        });
    }
    let mut px = vec![0u32; (w * h) as usize];
    haiku_studio::ui::draw(&mut haiku_studio::art::Px { px: &mut px, w, h }, &ed, w, h);
    ppm(out.ok_or("manca il file PPM di uscita")?, w, h, &px)
}

fn wh(size: Option<&str>) -> Result<(i32, i32), String> {
    Ok(match size.and_then(|s| s.split_once('x')) {
        Some((a, b)) => (a.parse().map_err(|_| "larghezza non valida")?, b.parse().map_err(|_| "altezza non valida")?),
        None => (1280, 800),
    })
}

fn ppm(out: &str, w: i32, h: i32, px: &[u32]) -> Result<(), String> {
    let mut data = format!("P6\n{w} {h}\n255\n").into_bytes();
    for &c in px {
        data.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    }
    std::fs::write(out, data).map_err(|e| format!("{out}: {e}"))?;
    println!("{out}: salvato");
    Ok(())
}

/// Screenshot del gioco (dopo i passi del bot) o dell'editor, in PPM.
fn shot(f: &str, out: Option<&str>, size: Option<&str>, steps: Option<&str>, editor: bool) -> Result<(), String> {
    use haiku_studio::{art::Px, bot, editor::Editor, play::Play, ui, view};
    let out = out.ok_or("manca il file PPM di uscita")?;
    let (w, h) = match size.and_then(|s| s.split_once('x')) {
        Some((a, b)) => (a.parse().map_err(|_| "larghezza non valida")?, b.parse().map_err(|_| "altezza non valida")?),
        None => (1280, 800),
    };
    let p = mcp::load(f)?;
    let mut px = vec![0u32; (w * h) as usize];
    let mut s = Px { px: &mut px, w, h };
    if editor {
        let mut ed = Editor::new(p);
        ed.resize(w, h);
        ui::draw(&mut s, &ed, w, h);
    } else {
        let mut g = Play::new(&p);
        g.encounters = false;
        for st in steps.unwrap_or("settle").split(';') {
            bot::step(&mut g, st.trim()).map_err(|e| format!("passo '{st}': {e}"))?;
        }
        view::draw(&mut s, &g, w, h);
    }
    let mut data = format!("P6\n{w} {h}\n255\n").into_bytes();
    for c in px {
        data.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    }
    std::fs::write(out, data).map_err(|e| format!("{out}: {e}"))?;
    println!("{out}: salvato");
    Ok(())
}

/// Audio di una canzone o di un effetto in un file WAV (mono, 44,1 kHz).
fn wav(f: &str, out: Option<&str>, id: Option<&str>, secs: Option<&str>) -> Result<(), String> {
    let out = out.ok_or("manca il file WAV di uscita")?;
    let secs = secs.map(|s| s.parse::<f64>().map_err(|_| format!("secondi non validi: {s}"))).transpose()?;
    let (buf, rate, d) = mcp::render_audio(&mcp::load(f)?, id.unwrap_or(""), secs)?;
    std::fs::write(out, haiku_studio::synth::wav(&buf, rate, 1)).map_err(|e| format!("{out}: {e}"))?;
    println!("{d}\n{out}: salvato");
    Ok(())
}
