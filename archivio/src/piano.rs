//! Costruttore, strato locale (docs/costruttore.md §3): da una frase italiana a un elenco di pezzi proposti.
//! Niente modello: parole chiave e pochi verbi. Quello che non capisce resta fuori dalla proposta.
use crate::{Base, Kind, MODELLI};
use alloc::{format, string::String, vec::Vec};

#[derive(Clone, Debug, PartialEq)]
pub enum Pezzo {
    /// Tabelle (e viste) di un modello pronto, per indice in `MODELLI`.
    Modello(usize),
    Campo { tabella: String, nome: String, kind: Kind },
    Schermata { nome: String, src: String },
    Regola { nome: String, src: String },
}

impl Pezzo {
    pub fn titolo(&self) -> String {
        match self {
            Pezzo::Modello(i) => format!("Tabelle {}", MODELLI[*i].0),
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
    let fatture = has(&t, &["fattur", "scadenz", "incass"]) || (has(&t, &["client"]) && nuovo("Clienti"));
    if fatture && nuovo("Fatture") {
        v.push(Pezzo::Modello(0));
    }
    if has(&t, &["progett", "ore ", "attività"]) && nuovo("Progetti") {
        v.push(Pezzo::Modello(1));
    }
    if has(&t, &["magazzin", "scorte", "articol", "prodott", "riordin"]) && nuovo("Articoli") {
        v.push(Pezzo::Modello(2));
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
    if v.iter().any(|p| *p == Pezzo::Modello(0)) {
        v.push(Pezzo::Schermata { nome: "Cruscotto".into(), src: "tile Da incassare|sum(Totale) where Pagata = false\tchart Per cliente|Totale\tlist Da incassare".into() });
    }
    if has(&t, &["avvis", "ricord", "notific"]) && has(&t, &["scad", "fattur"]) {
        v.push(Pezzo::Regola { nome: "Avvisami".into(), src: "when Fatture.Scadenza within 7d and Pagata = false\tnotify me|Fattura {Numero} di {Cliente} scade il {Scadenza}".into() });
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
