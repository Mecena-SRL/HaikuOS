//! Modello: app → tabelle (campi tipizzati + righe) → viste. Solo dati, nessuna grafica.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    Number,
    Bool,
    Date,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Number => "number",
            Kind::Bool => "bool",
            Kind::Date => "date",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "text" => Kind::Text,
            "number" => Kind::Number,
            "bool" => Kind::Bool,
            "date" => Kind::Date,
            _ => return None,
        })
    }

    /// Vero se `v` è un valore valido per il tipo. Il valore vuoto è sempre ammesso.
    pub fn accepts(self, v: &str) -> bool {
        if v.is_empty() {
            return true;
        }
        match self {
            Kind::Text => true,
            Kind::Number => v.parse::<f64>().is_ok(),
            Kind::Bool => matches!(v, "si" | "no" | "true" | "false"),
            Kind::Date => {
                // AAAA-MM-GG
                let b = v.as_bytes();
                b.len() == 10
                    && b[4] == b'-'
                    && b[7] == b'-'
                    && b.iter()
                        .enumerate()
                        .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewKind {
    Grid,
    Form,
}

impl ViewKind {
    pub fn name(self) -> &'static str {
        match self {
            ViewKind::Grid => "grid",
            ViewKind::Form => "form",
        }
    }

    pub fn parse(s: &str) -> Option<ViewKind> {
        match s {
            "grid" => Some(ViewKind::Grid),
            "form" => Some(ViewKind::Form),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Table {
    pub name: String,
    pub fields: Vec<Field>,
    /// `rows[r][c]`: stessa lunghezza di `fields` per ogni riga.
    pub rows: Vec<Vec<String>>,
}

/// Una vista su una tabella (griglia o scheda). `table` è l'indice in `App::tables`.
#[derive(Clone, PartialEq, Debug)]
pub struct View {
    pub name: String,
    pub kind: ViewKind,
    pub table: usize,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct App {
    pub name: String,
    pub tables: Vec<Table>,
    /// Ordine = ordine nella barra laterale (trascinabile).
    pub views: Vec<View>,
}

#[derive(Debug, PartialEq)]
pub struct Error(pub String);

pub type Res<T> = Result<T, Error>;

pub fn err<T>(msg: &str) -> Res<T> {
    Err(Error(msg.to_string()))
}

impl App {
    pub fn table_index(&self, name: &str) -> Option<usize> {
        self.tables.iter().position(|t| t.name == name)
    }

    /// Aggiunge una riga controllando numero di valori, separatori e tipi.
    pub fn add_row(&mut self, t: usize, vals: Vec<String>) -> Res<()> {
        let Some(tab) = self.tables.get_mut(t) else {
            return err("tabella inesistente");
        };
        if vals.len() != tab.fields.len() {
            return err("numero di valori diverso dai campi");
        }
        for (f, v) in tab.fields.iter().zip(&vals) {
            if v.contains('|') || v.contains('\n') {
                return err("valore con '|' o a capo");
            }
            if !f.kind.accepts(v) {
                return err(&format!("'{}' non è un {} valido", v, f.kind.name()));
            }
        }
        tab.rows.push(vals);
        Ok(())
    }

    /// Drag & drop di una colonna: il campo `from` va in posizione `to` (0 = primo).
    pub fn move_field(&mut self, t: usize, from: usize, to: usize) -> Res<()> {
        let Some(tab) = self.tables.get_mut(t) else {
            return err("tabella inesistente");
        };
        let n = tab.fields.len();
        if from >= n || to >= n {
            return err("posizione fuori intervallo");
        }
        let f = tab.fields.remove(from);
        tab.fields.insert(to, f);
        for r in &mut tab.rows {
            let v = r.remove(from);
            r.insert(to, v);
        }
        Ok(())
    }

    /// Drag & drop nella barra laterale: sposta la vista `from` in posizione `to`.
    pub fn move_view(&mut self, from: usize, to: usize) -> Res<()> {
        let n = self.views.len();
        if from >= n || to >= n {
            return err("posizione fuori intervallo");
        }
        let v = self.views.remove(from);
        self.views.insert(to, v);
        Ok(())
    }
}
