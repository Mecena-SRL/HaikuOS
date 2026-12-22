//! Legge le risposte del configuratore (design/configurator/defaults.json) e le incorpora
//! come tabella `ANSWERS: &[(&str, &str)]`. Nessuna dipendenza: il JSON ha forma fissa.
use std::{env, fs, path::Path};

fn main() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../design/configurator/defaults.json");
    println!("cargo:rerun-if-changed={}", src.display());
    let text = fs::read_to_string(&src).expect("defaults.json del configuratore");
    let start = text.find("\"answers\"").expect("chiave answers");
    let open = start + text[start..].find('{').unwrap();
    let close = open + text[open..].find('}').unwrap();
    let mut out = String::from("/// Risposte del configuratore (generato da build.rs).\npub static ANSWERS: &[(&str, &str)] = &[\n");
    for line in text[open + 1..close].split(',') {
        let parts: Vec<&str> = line.split('"').collect();
        if parts.len() >= 4 {
            out += &format!("    ({:?}, {:?}),\n", parts[1], parts[3]);
        }
    }
    out += "];\n";
    out += &questions(&text);
    let dest = Path::new(&env::var("OUT_DIR").unwrap()).join("answers.rs");
    fs::write(dest, out).unwrap();
    art_hash();
}

/// Impronta (FNV-1a) del codice che genera i disegni salvati nella cache su disco: se cambia,
/// i file vecchi non valgono più (`rcache::ART_HASH`).
fn art_hash() {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in ["src/art.rs", "../hdraw/src/geom.rs", "../hdraw/src/px.rs", "../hdraw/src/riga.rs", "../hdraw/src/tela.rs"] {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(f);
        println!("cargo:rerun-if-changed={}", p.display());
        for b in fs::read(&p).expect("sorgente del disegno") {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    let dest = Path::new(&env::var("OUT_DIR").unwrap()).join("art_hash.rs");
    fs::write(dest, format!("/// Impronta del codice di disegno (generata da build.rs).\npub const ART_HASH: u64 = {h:#x};\n")).unwrap();
}

/// Tabella (id, categoria, domanda, etichetta scelta) da questions.json, per il pannello
/// "Configurazione" delle Impostazioni. Il file è indentato a una chiave per riga.
fn questions(answers: &str) -> String {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../design/configurator/questions.json");
    println!("cargo:rerun-if-changed={}", src.display());
    let text = fs::read_to_string(&src).expect("questions.json del configuratore");
    let val = |l: &str| -> String {
        let i = l.find(':').unwrap();
        let v = l[i + 1..].trim().trim_end_matches(',').trim();
        v.trim_matches('"').to_string()
    };
    let (mut cat, mut q, mut opt) = (String::new(), String::new(), String::new());
    let mut labels: Vec<(String, String)> = Vec::new();
    let mut out = String::from("/// Domande del configuratore: (id, categoria, domanda, scelta).\npub static QUESTIONS: &[(&str, &str, &str, &str)] = &[\n");
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("\"category\"") {
            cat = val(l);
            labels.clear();
        } else if l.starts_with("\"question\"") {
            q = val(l);
        } else if l.starts_with("\"label\"") {
            labels.push((opt.clone(), val(l)));
        } else if l.starts_with("\"id\"") {
            let id = val(l);
            if id.contains('-') {
                opt = id;
            } else {
                let key = format!("\"{}\": \"", id);
                let chosen = answers.find(&key).map(|i| {
                    let r = &answers[i + key.len()..];
                    r[..r.find('"').unwrap()].to_string()
                });
                let label = chosen
                    .and_then(|c| labels.iter().find(|(o, _)| *o == c).map(|(_, l)| l.clone()))
                    .unwrap_or_default();
                out += &format!("    ({:?}, {:?}, {:?}, {:?}),\n", id, cat, q, label);
            }
        }
    }
    out + "];\n"
}
