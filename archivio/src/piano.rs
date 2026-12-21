//! Costruttore, strato locale (docs/costruttore.md §3): da una frase italiana a un elenco di pezzi proposti.
//! Niente modello: parole chiave e pochi verbi. Quello che non capisce resta fuori dalla proposta.
use crate::{Base, Kind, MODELLI};

/// Programmi pronti (docs/costruttore.md §11): nome, parole che li scelgono, file. Sono anche la prova del Costruttore.
pub const PROGRAMMI: [(&str, &[&str], &str); 8] = [
    ("Fatture", &["fattur", "scadenz", "incass", "preventiv"], include_str!("../programmi/fatture.hbase")),
    ("Sceneggiatura", &["sceneggiatur", "copione", "scene", "film"], include_str!("../programmi/sceneggiatura.hbase")),
    ("Chat", &["chat", "messagg", "whatsapp", "conversazion"], include_str!("../programmi/chat.hbase")),
    ("Lettere e documenti", &["letter", "relazion", "verbal", "word"], include_str!("../programmi/lettere.hbase")),
    ("Clienti e trattative", &["crm", "trattativ", "contatti commerciali", "vendit"], include_str!("../programmi/clienti.hbase")),
    ("Prenotazioni", &["prenotazion", "appuntament", "agenda", "sala"], include_str!("../programmi/prenotazioni.hbase")),
    ("Biblioteca", &["libri", "biblioteca", "prestit", "collezion"], include_str!("../programmi/biblioteca.hbase")),
    ("Produzione", &["produzion", "movie magic", "piano di lavorazione", "spoglio", "riprese", "budget del film"], include_str!("../programmi/produzione.hbase")),
];
use alloc::{format, string::String, vec::Vec};

#[derive(Clone, Debug, PartialEq)]
pub enum Pezzo {
    /// Tabelle (e viste) di un modello pronto, per indice in `MODELLI`.
    Modello(usize),
    /// Un programma intero (tabelle, viste, moduli, schermate, regole), per indice in `PROGRAMMI`.
    Programma(usize),
    Campo { tabella: String, nome: String, kind: Kind },
    Schermata { nome: String, src: String },
    Regola { nome: String, src: String },
}

impl Pezzo {
    pub fn titolo(&self) -> String {
        match self {
            Pezzo::Modello(i) => format!("Tabelle {}", MODELLI[*i].0),
            Pezzo::Programma(i) => {
                let b = Base::parse(PROGRAMMI[*i].2);
                let ts: Vec<&str> = b.tables.iter().map(|t| t.name.as_str()).collect();
                format!("{}: {} · {} schermate · {} regole", PROGRAMMI[*i].0, ts.join(", "), b.screens.len(), b.rules.len())
            }
            Pezzo::Campo { tabella, nome, .. } => format!("Campo {nome} in {tabella}"),
            Pezzo::Schermata { nome, .. } => format!("Schermata «{nome}»"),
            Pezzo::Regola { nome, .. } => format!("Regola «{nome}»"),
        }
    }
}

fn has(t: &str, w: &[&str]) -> bool {
    w.iter().any(|w| t.contains(w))
}

/// Pezzi che la frase suggerisce, sulla base `b` (non ripete tabelle che ci sono già).
pub fn proponi(testo: &str, b: &Base) -> Vec<Pezzo> {
    let t = testo.to_lowercase();
    let mut v = Vec::new();
    let nuovo = |n: &str| b.table(n).is_none();
    for (i, (_, parole, src)) in PROGRAMMI.iter().enumerate() {
        // Si propone se manca almeno una delle sue tabelle (le altre si uniscono, vedi `applica`).
        if has(&t, parole) && Base::parse(src).tables.iter().any(|x| nuovo(&x.name)) {
            v.push(Pezzo::Programma(i));
        }
    }
    if has(&t, &["magazzin", "scorte", "articol", "prodott", "riordin"]) && nuovo("Articoli") {
        v.push(Pezzo::Modello(2));
    }
    if has(&t, &["progett", "ore lavorate", "attività"]) && nuovo("Progetti") && v.is_empty() {
        v.push(Pezzo::Modello(1));
    }
    // «aggiungi alle fatture un campo note», «aggiungi ai clienti il campo Città»
    if let Some(i) = t.find("campo") {
        let nome = testo[i + 5..].trim().trim_end_matches('.').trim();
        let nome = nome.strip_prefix("che si chiama").or(nome.strip_prefix("chiamato")).unwrap_or(nome).trim();
        let tab = b.tables.iter().find(|x| t.contains(&x.name.to_lowercase()[..x.name.len().saturating_sub(1).max(1)]));
        if let (Some(tab), false) = (tab, nome.is_empty()) {
            let kind = if has(&t, &["data", "scadenz"]) { Kind::Date } else if has(&t, &["importo", "numero", "quanti", "prezzo"]) { Kind::Num } else { Kind::Text };
            v.push(Pezzo::Campo { tabella: tab.name.clone(), nome: nome.chars().next().map(|c| c.to_uppercase().chain(nome.chars().skip(1)).collect()).unwrap_or_default(), kind });
        }
    }
    v
}

/// Scrive i pezzi nella base.
pub fn applica(b: &mut Base, pezzi: &[Pezzo]) {
    for p in pezzi {
        match p {
            Pezzo::Modello(i) => {
                let ts = Base::parse(MODELLI[*i].1).tables;
                b.add_tables(ts);
            }
            Pezzo::Programma(i) => {
                let mut p = Base::parse(PROGRAMMI[*i].2);
                // Le tabelle che ci sono già (Clienti…) prendono solo i campi che mancano; allora le righe
                // d'esempio non servono più, perché i loro collegamenti indicherebbero righe sbagliate.
                let unite = p.tables.iter().any(|t| b.table(&t.name).is_some());
                for mut t in p.tables.drain(..) {
                    if unite {
                        t.rows.clear();
                        t.next = 1;
                    }
                    match b.table(&t.name) {
                        Some(o) => {
                            for f in t.fields {
                                if b.tables[o].field(&f.name).is_none() {
                                    b.add_field(o, &f.name, f.kind);
                                }
                            }
                            for v in t.views {
                                if !b.tables[o].views.iter().any(|x| x.0 == v.0) {
                                    b.tables[o].views.push(v);
                                }
                            }
                        }
                        None => b.tables.push(t),
                    }
                }
                b.modules.extend(p.modules);
                b.screens.extend(p.screens);
                b.rules.extend(p.rules);
            }
            Pezzo::Campo { tabella, nome, kind } => {
                if let Some(t) = b.table(tabella) {
                    b.add_field(t, nome, kind.clone());
                }
            }
            Pezzo::Schermata { nome, src } => b.screens.push((nome.clone(), src.clone())),
            Pezzo::Regola { nome, src } => b.rules.push((nome.clone(), src.clone())),
        }
    }
}
