//! Cuore del Gestionale (docs/gestionale.md): un archivio libero. L'utente crea tabelle e campi (testo,
//! numero, data, sì/no, scelta, collegamento a un'altra tabella, formula), le righe stanno tutte in un
//! file di testo `.hbase` che si legge anche a occhio. Filtri, ordini, gruppi, formule e totali sono quelli
//! delle viste di Appunti (`haiku_md::vault::View`), così le due app parlano la stessa lingua.
//!
//! File:
//! ```text
//! # haiku-base 1
//! table Clienti
//! field Nome	text
//! field Città	choice Roma|Milano
//! view Grandi	where: Fatturato > 10000\nsort: -Fatturato
//! row 1	Rossi Srl	Roma
//! ```
//! Celle separate da tabulazioni; `\t`, `\n` e `\\` dentro le celle. Una riga di collegamento tiene gli id.
#![no_std]
extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use haiku_md::vault::{Row, View};
use haiku_md::Val;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text,
    Num,
    Date,
    Bool,
    /// Scelta tra valori (si allunga da sola quando se ne scrive uno nuovo).
    Choice(Vec<String>),
    /// Righe di un'altra tabella (per nome): nella cella gli id separati da virgola.
    Link(String),
    /// Espressione sugli altri campi (`Prezzo * Quantità`): non ha celle.
    Formula(String),
}

impl Kind {
    fn write(&self) -> String {
        match self {
            Kind::Text => "text".into(),
            Kind::Num => "num".into(),
            Kind::Date => "date".into(),
            Kind::Bool => "bool".into(),
            Kind::Choice(v) => format!("choice {}", v.join("|")),
            Kind::Link(t) => format!("link {t}"),
            Kind::Formula(x) => format!("formula {x}"),
        }
    }
    fn read(s: &str) -> Kind {
        let (k, rest) = s.split_once(' ').unwrap_or((s, ""));
        match k {
            "num" => Kind::Num,
            "date" => Kind::Date,
            "bool" => Kind::Bool,
            "choice" => Kind::Choice(rest.split('|').filter(|x| !x.is_empty()).map(String::from).collect()),
            "link" => Kind::Link(rest.into()),
            "formula" => Kind::Formula(rest.into()),
            _ => Kind::Text,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub id: u32,
    /// Una cella per campo, già nella forma del file (numeri col punto, date AAAA-MM-GG, sì = `1`).
    pub cells: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub name: String,
    pub fields: Vec<Field>,
    pub rows: Vec<Rec>,
    /// Viste salvate: nome e sorgente (la stessa lingua dei blocchi ```view).
    pub views: Vec<(String, String)>,
    pub next: u32,
}

/// Perché una cella non è stata scritta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bad {
    NotNumber,
    NotDate,
    Formula,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Base {
    pub tables: Vec<Table>,
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

fn unesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('t') => o.push('\t'),
                Some('n') => o.push('\n'),
                Some(x) => o.push(x),
                None => {}
            },
            _ => o.push(c),
        }
    }
    o
}

/// Numero scritto da una persona: `1.234,5`, `1234,5` o `1234.5`.
pub fn number(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('€').trim();
    let t = if s.contains(',') { s.replace('.', "").replace(',', ".") } else { String::from(s) };
    t.parse().ok()
}

/// Data scritta da una persona: `2026-12-20` o `20/12/2026`.
pub fn day(s: &str) -> Option<String> {
    let s = s.trim();
    if haiku_md::props::date(s).is_some() {
        return Some(String::from(&s[..10]));
    }
    let mut p = s.split('/').map(|x| x.trim().parse::<u32>().ok());
    let (d, m, y) = (p.next()??, p.next()??, p.next()??);
    let y = if y < 100 { 2000 + y } else { y };
    let out = format!("{y:04}-{m:02}-{d:02}");
    haiku_md::props::date(&out).map(|_| out)
}

impl Table {
    pub fn new(name: &str) -> Table {
        Table { name: name.into(), fields: alloc::vec![Field { name: "Nome".into(), kind: Kind::Text }], rows: Vec::new(), views: Vec::new(), next: 1 }
    }

    pub fn field(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name.eq_ignore_ascii_case(name))
    }

    pub fn row(&self, id: u32) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    /// Nome della riga: il primo campo.
    pub fn title(&self, r: usize) -> &str {
        self.rows[r].cells.first().map_or("", |c| c.as_str())
    }
}

impl Base {
    pub fn parse(s: &str) -> Base {
        let mut b = Base::default();
        for l in s.lines() {
            let (k, rest) = l.split_once(' ').unwrap_or((l, ""));
            let Some(t) = b.tables.last_mut().filter(|_| k != "table") else {
                if k == "table" {
                    b.tables.push(Table { name: rest.into(), next: 1, ..Table::default() });
                }
                continue;
            };
            match k {
                "field" => {
                    let (n, kind) = rest.split_once('\t').unwrap_or((rest, "text"));
                    t.fields.push(Field { name: unesc(n), kind: Kind::read(kind) });
                }
                "view" => {
                    let (n, src) = rest.split_once('\t').unwrap_or((rest, ""));
                    t.views.push((unesc(n), unesc(src)));
                }
                "row" => {
                    let mut it = rest.split('\t');
                    let Some(id) = it.next().and_then(|x| x.parse::<u32>().ok()) else { continue };
                    let mut cells: Vec<String> = it.map(unesc).collect();
                    cells.resize(t.fields.len(), String::new());
                    t.next = t.next.max(id + 1);
                    t.rows.push(Rec { id, cells });
                }
                _ => {}
            }
        }
        b
    }

    pub fn write(&self) -> String {
        let mut o = String::from("# haiku-base 1\n");
        for t in &self.tables {
            o.push_str(&format!("table {}\n", t.name));
            for f in &t.fields {
                o.push_str(&format!("field {}\t{}\n", esc(&f.name), f.kind.write()));
            }
            for (n, src) in &t.views {
                o.push_str(&format!("view {}\t{}\n", esc(n), esc(src)));
            }
            for r in &t.rows {
                o.push_str(&format!("row {}", r.id));
                for c in &r.cells {
                    o.push('\t');
                    o.push_str(&esc(c));
                }
                o.push('\n');
            }
        }
        o
    }

    pub fn table(&self, name: &str) -> Option<usize> {
        self.tables.iter().position(|t| t.name.eq_ignore_ascii_case(name))
    }

    pub fn add_table(&mut self, name: &str) -> usize {
        self.tables.push(Table::new(name));
        self.tables.len() - 1
    }

    pub fn add_field(&mut self, t: usize, name: &str, kind: Kind) -> usize {
        let tb = &mut self.tables[t];
        tb.fields.push(Field { name: name.into(), kind });
        for r in &mut tb.rows {
            r.cells.push(String::new());
        }
        tb.fields.len() - 1
    }

    pub fn remove_field(&mut self, t: usize, f: usize) {
        let tb = &mut self.tables[t];
        if tb.fields.len() > 1 {
            tb.fields.remove(f);
            for r in &mut tb.rows {
                r.cells.remove(f);
            }
        }
    }

    /// Nuova riga vuota: il suo indice.
    pub fn add_row(&mut self, t: usize) -> usize {
        let tb = &mut self.tables[t];
        tb.rows.push(Rec { id: tb.next, cells: alloc::vec![String::new(); tb.fields.len()] });
        tb.next += 1;
        tb.rows.len() - 1
    }

    /// Toglie la riga e i collegamenti che la indicano.
    pub fn remove_row(&mut self, t: usize, r: usize) {
        let id = self.tables[t].rows.remove(r).id;
        let name = self.tables[t].name.clone();
        for tb in &mut self.tables {
            let ks: Vec<usize> = tb.fields.iter().enumerate().filter(|f| f.1.kind == Kind::Link(name.clone())).map(|f| f.0).collect();
            for row in &mut tb.rows {
                for &k in &ks {
                    let left: Vec<&str> = row.cells[k].split(',').filter(|x| !x.is_empty() && x.parse() != Ok(id)).collect();
                    row.cells[k] = left.join(",");
                }
            }
        }
    }

    /// Scrive una cella da quel che ha scritto la persona: controlla e normalizza per tipo.
    /// Un collegamento si scrive coi nomi separati da virgola (quelli nuovi diventano righe nuove).
    pub fn set(&mut self, t: usize, r: usize, f: usize, text: &str) -> Result<(), Bad> {
        let text = text.trim();
        let v = match self.tables[t].fields[f].kind.clone() {
            Kind::Formula(_) => return Err(Bad::Formula),
            _ if text.is_empty() => String::new(),
            Kind::Text => text.into(),
            Kind::Num => {
                let n = number(text).ok_or(Bad::NotNumber)?;
                if n == (n as i64) as f64 { format!("{}", n as i64) } else { format!("{n}") }
            }
            Kind::Date => day(text).ok_or(Bad::NotDate)?,
            Kind::Bool => String::from(if matches!(text.to_lowercase().as_str(), "sì" | "si" | "1" | "x" | "true" | "yes") { "1" } else { "" }),
            Kind::Choice(mut cs) => {
                let v = match cs.iter().find(|c| c.eq_ignore_ascii_case(text)) {
                    Some(c) => c.clone(),
                    None => {
                        cs.push(text.into());
                        text.into()
                    }
                };
                self.tables[t].fields[f].kind = Kind::Choice(cs);
                v
            }
            Kind::Link(other) => {
                let o = match self.table(&other) {
                    Some(o) => o,
                    None => self.add_table(&other),
                };
                let mut ids = Vec::new();
                for n in text.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                    let tb = &self.tables[o];
                    let i = match (0..tb.rows.len()).find(|&i| tb.title(i).eq_ignore_ascii_case(n)) {
                        Some(i) => i,
                        None => {
                            let i = self.add_row(o);
                            self.tables[o].rows[i].cells[0] = n.into();
                            i
                        }
                    };
                    ids.push(format!("{}", self.tables[o].rows[i].id));
                }
                ids.join(",")
            }
        };
        self.tables[t].rows[r].cells[f] = v;
        Ok(())
    }

    /// Righe della tabella pronte per le viste.
    pub fn cells(&self, t: usize) -> Vec<Cell<'_>> {
        (0..self.tables[t].rows.len()).map(|r| Cell { base: self, t, r }).collect()
    }

    /// Vista sulla tabella: la sorgente più le formule dei campi. Torna la vista e i gruppi di righe.
    pub fn view(&self, t: usize, src: &str) -> (View, Vec<(String, Vec<usize>)>) {
        let mut v = View::parse(src);
        for f in &self.tables[t].fields {
            if let Kind::Formula(x) = &f.kind {
                if !v.formulas.iter().any(|g| g.0.eq_ignore_ascii_case(&f.name)) {
                    v.formulas.push((f.name.clone(), x.clone()));
                }
            }
        }
        if v.show.is_empty() {
            v.show = self.tables[t].fields.iter().map(|f| f.name.clone()).collect();
        }
        let g = v.rows(&self.cells(t));
        (v, g)
    }

    /// Valore di una cella (formule comprese), per mostrarla.
    pub fn value(&self, t: usize, r: usize, f: usize) -> Option<Val> {
        self.view_of(t).value(&Cell { base: self, t, r }, &self.tables[t].fields[f].name)
    }

    fn view_of(&self, t: usize) -> View {
        let mut v = View::default();
        v.formulas = self.tables[t].fields.iter().filter_map(|f| if let Kind::Formula(x) = &f.kind { Some((f.name.clone(), x.clone())) } else { None }).collect();
        v
    }

    /// Chi indica questa riga: (tabella, riga) delle righe che la collegano.
    pub fn links_to(&self, t: usize, r: usize) -> Vec<(usize, usize)> {
        let (name, id) = (&self.tables[t].name, self.tables[t].rows[r].id);
        let mut out = Vec::new();
        for (ti, tb) in self.tables.iter().enumerate() {
            let ks: Vec<usize> = tb.fields.iter().enumerate().filter(|f| matches!(&f.1.kind, Kind::Link(n) if n == name)).map(|f| f.0).collect();
            for (ri, row) in tb.rows.iter().enumerate() {
                if ks.iter().any(|&k| row.cells[k].split(',').any(|x| x.parse() == Ok(id))) {
                    out.push((ti, ri));
                }
            }
        }
        out
    }
}

/// Una riga di una tabella vista dalle viste di `haiku_md`.
pub struct Cell<'a> {
    base: &'a Base,
    t: usize,
    r: usize,
}

impl Row for Cell<'_> {
    fn field(&self, k: &str) -> Option<Val> {
        let tb = &self.base.tables[self.t];
        let f = match k {
            "name" | "nome" => 0,
            _ => tb.field(k)?,
        };
        let c = tb.rows[self.r].cells.get(f)?;
        if c.is_empty() {
            return match tb.fields[f].kind {
                Kind::Bool => Some(Val::Bool(false)),
                _ => None,
            };
        }
        Some(match &tb.fields[f].kind {
            Kind::Num => Val::Num(c.parse().ok()?),
            Kind::Date => Val::Date(haiku_md::props::date(c)?),
            Kind::Bool => Val::Bool(true),
            Kind::Link(o) => {
                let o = &self.base.tables[self.base.table(o)?];
                Val::List(c.split(',').filter_map(|x| o.row(x.parse().ok()?)).map(|i| String::from(o.title(i))).collect())
            }
            Kind::Formula(_) => return None,
            _ => Val::Text(c.clone()),
        })
    }
}
