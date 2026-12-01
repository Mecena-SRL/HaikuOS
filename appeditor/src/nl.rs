//! Da frasi semplici ad app. Regole fisse, niente modelli: veloce, prevedibile, adatto a PC lenti.
//! Sintassi: `tabella: campo, campo; altra: campo e campo`, oppure `tabella con campo, campo`.
//! Parole chiave: `crm`, `magazzino`, `rubrica` creano un modello pronto con dati d'esempio.

use crate::model::*;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

const STOP: &[&str] = &[
    "crea", "creami", "fai", "una", "uno", "un", "il", "lo", "la", "i", "le", "gli", "di", "per",
    "nuova", "nuovo", "tabella", "database", "app", "con", "dei", "delle", "del", "della",
];

type Preset = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

const CRM: Preset = (
    "crm",
    "clienti: nome, email, telefono, azienda; trattative: cliente, importo, stato, scadenza",
    &[
        ("clienti", "Mario Rossi|mario@example.com|3331234567|Acme"),
        (
            "clienti",
            "Lucia Bianchi|lucia@example.com|3339876543|Beta Srl",
        ),
        ("trattative", "Acme|1500|aperta|2027-01-15"),
    ],
);
const MAGAZZINO: Preset = (
    "magazzino",
    "prodotti: nome, quantita, prezzo, scorta",
    &[("prodotti", "Caffè|12|4.5|5")],
);
const RUBRICA: Preset = (
    "rubrica",
    "contatti: nome, telefono, email",
    &[("contatti", "Giulia Verdi|3471112233|giulia@example.com")],
);

/// Crea un'app da testo. `name` è il titolo dell'app.
pub fn from_text(name: &str, src: &str) -> Res<App> {
    let low = src.to_lowercase();
    let preset = if low.contains("crm") {
        Some(CRM)
    } else if low.contains("magazzino") {
        Some(MAGAZZINO)
    } else if low.contains("rubrica") {
        Some(RUBRICA)
    } else {
        None
    };
    let (spec, rows) = match preset {
        Some((_, spec, rows)) => (spec, rows),
        None => (src, &[][..]),
    };
    let mut app = App {
        name: name.to_string(),
        ..Default::default()
    };
    for clause in spec.split(';').map(str::trim).filter(|c| !c.is_empty()) {
        let (left, right) = clause
            .split_once(':')
            .or_else(|| clause.split_once(" con "))
            .ok_or_else(|| Error(format!("non capisco '{}': usa 'nome: campi'", clause)))?;
        let tname = words(left, "_");
        if tname.is_empty() {
            return err("manca il nome della tabella");
        }
        let mut t = Table {
            name: tname.clone(),
            ..Default::default()
        };
        for f in right.replace(" e ", ",").split(',') {
            let fname = words(f, "_");
            if fname.is_empty() {
                continue;
            }
            t.fields.push(Field {
                kind: guess(&fname),
                name: fname,
            });
        }
        if t.fields.is_empty() {
            return err("tabella senza campi");
        }
        app.tables.push(t);
        let idx = app.tables.len() - 1;
        app.views.push(View {
            name: tname.clone(),
            kind: ViewKind::Grid,
            table: idx,
        });
        app.views.push(View {
            name: format_form(&tname),
            kind: ViewKind::Form,
            table: idx,
        });
    }
    for (table, vals) in rows {
        let Some(t) = app.table_index(table) else {
            return err("dato d'esempio per tabella inesistente");
        };
        app.add_row(t, vals.split('|').map(|v| v.to_string()).collect())?;
    }
    Ok(app)
}

fn format_form(name: &str) -> String {
    let mut s = name.to_string();
    s.push_str("_scheda");
    s
}

/// Minuscole, solo lettere/cifre, parole vuote tolte, unite con `sep`.
fn words(s: &str, sep: &str) -> String {
    let l = s.to_lowercase();
    let parts: Vec<&str> = l
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !STOP.contains(w))
        .collect();
    parts.join(sep)
}

/// Tipo del campo dal nome. Regole semplici, modificabili.
fn guess(f: &str) -> Kind {
    const NUM: &[&str] = &["importo", "prezzo", "quantita", "scorta", "eta", "totale"];
    const BOOL: &[&str] = &["pagato", "attivo", "fatto", "chiuso"];
    if f.contains("data") || f.contains("scadenza") {
        Kind::Date
    } else if NUM.iter().any(|k| f.contains(k)) {
        Kind::Number
    } else if BOOL.iter().any(|k| f.contains(k)) {
        Kind::Bool
    } else {
        Kind::Text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crm_preset_has_data() {
        let app = from_text("CRM", "crea un CRM").unwrap();
        assert_eq!(app.tables.len(), 2);
        assert_eq!(app.tables[0].rows.len(), 2);
        assert_eq!(app.tables[1].fields[3].kind, Kind::Date);
    }

    #[test]
    fn natural_table() {
        let app = from_text(
            "x",
            "crea una tabella libri con titolo, autore e anno pagato",
        )
        .unwrap();
        assert_eq!(app.tables[0].name, "libri");
        let names: Vec<&str> = app.tables[0]
            .fields
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        assert_eq!(names, ["titolo", "autore", "anno_pagato"]);
        assert_eq!(app.tables[0].fields[2].kind, Kind::Bool);
    }

    #[test]
    fn moves_columns_and_views() {
        let mut app = from_text("x", "clienti: a, b, c").unwrap();
        app.add_row(0, vec!["1".into(), "2".into(), "3".into()])
            .unwrap();
        app.move_field(0, 0, 2).unwrap();
        assert_eq!(app.tables[0].fields[2].name, "a");
        assert_eq!(app.tables[0].rows[0][2], "1");
        app.move_view(0, 1).unwrap();
        assert_eq!(app.views[1].name, "clienti");
    }
}
