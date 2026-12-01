//! Formato testo `.happ`, una voce per riga. Leggibile e modificabile a mano:
//! `app N` · `table N` · `field N tipo` · `row v|v|v` · `view N tipo tabella`.
//! Nomi senza spazi (`clienti_chiusi`). Le righe passano da `add_row`: i tipi sono sempre controllati.

use crate::model::*;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

pub fn encode(app: &App) -> String {
    let mut s = format!("app {}\n", app.name);
    for t in &app.tables {
        s += &format!("table {}\n", t.name);
        for f in &t.fields {
            s += &format!("field {} {}\n", f.name, f.kind.name());
        }
        for r in &t.rows {
            s += &format!("row {}\n", r.join("|"));
        }
    }
    for v in &app.views {
        let table = &app.tables[v.table].name;
        s += &format!("view {} {} {}\n", v.name, v.kind.name(), table);
    }
    s
}

pub fn decode(src: &str) -> Res<App> {
    let mut app = App::default();
    for line in src.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "app" => app.name = rest.to_string(),
            "table" => app.tables.push(Table {
                name: rest.to_string(),
                ..Default::default()
            }),
            "field" => {
                let p: Vec<&str> = rest.split_whitespace().collect();
                let [name, kind] = p.as_slice() else {
                    return err("campo non valido");
                };
                let Some(kind) = Kind::parse(kind) else {
                    return err("tipo di campo sconosciuto");
                };
                let Some(t) = app.tables.last_mut() else {
                    return err("campo fuori da una tabella");
                };
                t.fields.push(Field {
                    name: name.to_string(),
                    kind,
                });
            }
            "row" => {
                let Some(t) = app.tables.len().checked_sub(1) else {
                    return err("riga fuori da una tabella");
                };
                let vals = rest.split('|').map(|v| v.to_string()).collect();
                app.add_row(t, vals)?;
            }
            "view" => {
                let p: Vec<&str> = rest.split_whitespace().collect();
                let [name, kind, table] = p.as_slice() else {
                    return err("vista non valida");
                };
                let Some(kind) = ViewKind::parse(kind) else {
                    return err("tipo di vista sconosciuto");
                };
                let Some(table) = app.table_index(table) else {
                    return err("vista su tabella inesistente");
                };
                app.views.push(View {
                    name: name.to_string(),
                    kind,
                    table,
                });
            }
            _ => return err("riga sconosciuta"),
        }
    }
    Ok(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nl;

    #[test]
    fn round_trip_crm() {
        let app = nl::from_text("Ciao", "crm").unwrap();
        let text = encode(&app);
        assert_eq!(decode(&text).unwrap(), app);
    }

    #[test]
    fn bad_type_is_rejected() {
        let src = "app x\ntable t\nfield n number\nrow abc\n";
        assert!(decode(src).is_err());
    }
}
