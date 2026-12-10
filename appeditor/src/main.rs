//! CLI host: `haiku-appeditor <comando> FILE ...`. Posizioni in colonna/vista: base 1.
use haiku_appeditor::{fmt, model::*, nl};
use std::{env, fs};

fn load(p: &str) -> Result<App, String> {
    let s = fs::read_to_string(p).map_err(|e| e.to_string())?;
    fmt::decode(&s).map_err(|e| e.0)
}

fn save(p: &str, app: &App) -> Result<(), String> {
    fs::write(p, fmt::encode(app)).map_err(|e| e.to_string())
}

fn pos(s: Option<&String>) -> Result<usize, String> {
    let n: usize = s.and_then(|x| x.parse().ok()).ok_or("serve un numero")?;
    n.checked_sub(1).ok_or_else(|| "parte da 1".to_string())
}

fn show(app: &App) {
    println!("# {}", app.name);
    for t in &app.tables {
        let heads: Vec<String> = t
            .fields
            .iter()
            .map(|f| format!("{}({})", f.name, f.kind.name()))
            .collect();
        println!("\n## {}\n{}", t.name, heads.join(" | "));
        for r in &t.rows {
            println!("{}", r.join(" | "));
        }
    }
    println!("\nViste:");
    for (i, v) in app.views.iter().enumerate() {
        println!(
            "  {}. {} [{}] → {}",
            i + 1,
            v.name,
            v.kind.name(),
            app.tables[v.table].name
        );
    }
}

fn run(a: &[String]) -> Result<(), String> {
    let arg = |i: usize| a.get(i).cloned().unwrap_or_default();
    let file = arg(1);
    match arg(0).as_str() {
        "new" => {
            let app = nl::from_text(&file, &arg(2)).map_err(|e| e.0)?;
            let path = format!("{}.happ", file.replace(' ', "_"));
            save(&path, &app)?;
            show(&app);
            println!("\nSalvato in {path}");
        }
        "show" => show(&load(&file)?),
        "add" => {
            let mut app = load(&file)?;
            let t = app.table_index(&arg(2)).ok_or("tabella inesistente")?;
            let vals = arg(3).split('|').map(String::from).collect();
            app.add_row(t, vals).map_err(|e| e.0)?;
            save(&file, &app)?;
        }
        "move-field" => {
            let mut app = load(&file)?;
            let t = app.table_index(&arg(2)).ok_or("tabella inesistente")?;
            app.move_field(t, pos(a.get(3))?, pos(a.get(4))?).map_err(|e| e.0)?;
            save(&file, &app)?;
        }
        "move-view" => {
            let mut app = load(&file)?;
            app.move_view(pos(a.get(2))?, pos(a.get(3))?).map_err(|e| e.0)?;
            save(&file, &app)?;
        }
        _ => return Err("comandi: new FILE TESTO | show FILE | add FILE TABELLA v|v | move-field FILE TABELLA DA A | move-view FILE DA A".into()),
    }
    Ok(())
}

fn main() {
    let a: Vec<String> = env::args().skip(1).collect();
    if let Err(e) = run(&a) {
        eprintln!("errore: {e}");
        std::process::exit(1);
    }
}
