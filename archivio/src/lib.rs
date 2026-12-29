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
pub mod piano;
pub mod regole;
pub mod deduci;
pub mod sdi;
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
    /// Testo lungo (Markdown): corpo di una lettera, di una scena, di un messaggio.
    Long,
    /// Numero progressivo: la riga nuova prende il più alto + 1 (fatture, scene).
    Serial,
    /// Dalle righe di un'altra tabella che indicano questa: `Righe.Importo` (somma) o `Scene.count`.
    Rollup(String),
    /// Importo in euro: un numero che si mostra come «1.250,00 €».
    Money,
    /// File allegati: percorsi nella casa, separati da `|`.
    File,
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
            Kind::Long => "long".into(),
            Kind::Serial => "serial".into(),
            Kind::Rollup(x) => format!("rollup {x}"),
            Kind::Money => "money".into(),
            Kind::File => "file".into(),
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
            "long" => Kind::Long,
            "serial" => Kind::Serial,
            "rollup" => Kind::Rollup(rest.into()),
            "money" => Kind::Money,
            "file" => Kind::File,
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
    /// Schermate del Costruttore (docs/costruttore.md): nome e sorgente, una frase per pezzo, separati da tab.
    pub screens: Vec<(String, String)>,
    /// Regole «quando… allora…»: nome e sorgente.
    pub rules: Vec<(String, String)>,
    /// Moduli della libreria che il programma usa (docs/costruttore.md §10): nome e impostazioni.
    pub modules: Vec<(String, String)>,
    /// Il Filo (docs/costruttore.md §15): quando e cosa (`fatto:`, `deciso:`, `da fare:`, `nota:`).
    pub filo: Vec<(String, String)>,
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

/// Cambia `old` con `new` dove è una parola intera.
fn word(s: &str, old: &str, new: &str) -> String {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
    let mut o = String::new();
    let mut at = 0;
    for (i, _) in s.match_indices(old) {
        if edge(s[..i].chars().next_back()) && edge(s[i + old.len()..].chars().next()) {
            o.push_str(&s[at..i]);
            o.push_str(new);
            at = i + old.len();
        }
    }
    o.push_str(&s[at..]);
    o
}

/// Numero scritto da una persona: `1.234,5`, `1234,5` o `1234.5`.
pub fn number(s: &str) -> Option<f64> {
    let s = s.trim().trim_start_matches('€').trim_end_matches('€').trim();
    // `1.200` all'italiana è mille e duecento (non `0.125`, che ha lo zero davanti).
    let groups: Vec<&str> = s.trim_start_matches('-').split('.').collect();
    let thousands = groups.len() > 1 && groups[0] != "0" && (1..=3).contains(&groups[0].len()) && groups[1..].iter().all(|g| g.len() == 3);
    let t = if s.contains(',') || thousands { s.replace('.', "").replace(',', ".") } else { String::from(s) };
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

/// Modelli pronti: nome a schermo e tabelle nel formato del file.
pub const MODELLI: [(&str, &str); 3] = [
    ("Clienti e fatture", "table Clienti\nfield Nome\ttext\nfield Email\ttext\nfield Telefono\ttext\nfield Partita IVA\ttext\ntable Fatture\nfield Numero\ttext\nfield Cliente\tlink Clienti\nfield Data\tdate\nfield Imponibile\tmoney\nfield IVA\tformula Imponibile * 0.22\nfield Totale\tformula Imponibile + IVA\nfield Scadenza\tdate\nfield Pagata\tbool\nview Da incassare\twhere: Pagata = false\\nsort: Scadenza\\ncalc: sum(Totale)\nview Per cliente\tgroup: Cliente\\ncalc: sum(Totale)\\nas: chart\n"),
    ("Progetti e ore", "table Progetti\nfield Nome\ttext\nfield Cliente\ttext\nfield Stato\tchoice Da iniziare|In corso|Finito\nfield Scadenza\tdate\nview Per stato\tgroup: Stato: Da iniziare, In corso, Finito\\nas: board\ntable Ore\nfield Attività\ttext\nfield Progetto\tlink Progetti\nfield Data\tdate\nfield Ore\tnum\nfield Tariffa\tmoney\nfield Importo\tformula Ore * Tariffa\nview Ore per progetto\tgroup: Progetto\\ncalc: sum(Ore)\\nas: chart\n"),
    ("Magazzino", "table Articoli\nfield Nome\ttext\nfield Codice\ttext\nfield Categoria\tchoice\nfield Prezzo\tmoney\nfield Scorta\tnum\nfield Minimo\tnum\nfield Mancano\tformula Minimo - Scorta\nfield Valore\tformula Prezzo * Scorta\nview Da riordinare\twhere: Mancano > 0\\nsort: -Mancano\nview Valore per categoria\tgroup: Categoria\\ncalc: sum(Valore)\\nas: chart\ntable Movimenti\nfield Nome\ttext\nfield Articolo\tlink Articoli\nfield Data\tdate\nfield Quantità\tnum\nfield Tipo\tchoice Carico|Scarico\n"),
];

/// Tabella da righe di testo (CSV, Excel): la prima riga dà i nomi, il tipo si indovina dai valori.
pub fn from_rows(name: &str, rows: &[Vec<String>]) -> Table {
    let mut t = Table { name: name.into(), next: 1, ..Table::default() };
    let Some(head) = rows.first() else { return Table::new(name) };
    let body = &rows[1..];
    for (c, h) in head.iter().enumerate() {
        let vals: Vec<&str> = body.iter().filter_map(|r| r.get(c)).map(|v| v.trim()).filter(|v| !v.is_empty()).collect();
        let n = if h.trim().is_empty() { format!("Campo {}", c + 1) } else { String::from(h.trim()) };
        let kind = if c > 0 && !vals.is_empty() && vals.iter().all(|v| v.contains('€') && number(v).is_some()) {
            Kind::Money
        } else if c > 0 && !vals.is_empty() && vals.iter().all(|v| number(v).is_some()) {
            Kind::Num
        } else if c > 0 && !vals.is_empty() && vals.iter().all(|v| day(v).is_some()) {
            Kind::Date
        } else {
            Kind::Text
        };
        t.fields.push(Field { name: n, kind });
    }
    if t.fields.is_empty() {
        return Table::new(name);
    }
    for r in body {
        let cells = (0..t.fields.len()).map(|c| {
            let v = r.get(c).map_or("", |v| v.trim());
            match t.fields[c].kind {
                Kind::Num | Kind::Money => number(v).map(|n| if n == (n as i64) as f64 { format!("{}", n as i64) } else { format!("{n}") }).unwrap_or_default(),
                Kind::Date => day(v).unwrap_or_default(),
                _ => String::from(v),
            }
        }).collect();
        t.rows.push(Rec { id: t.next, cells });
        t.next += 1;
    }
    t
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
            if matches!(k, "screen" | "rule" | "module" | "filo") {
                let (n, src) = rest.split_once('\t').unwrap_or((rest, ""));
                let v = match k { "screen" => &mut b.screens, "rule" => &mut b.rules, "filo" => &mut b.filo, _ => &mut b.modules };
                v.push((unesc(n), unesc(src)));
                continue;
            }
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
        for (k, v) in [("module", &self.modules), ("screen", &self.screens), ("rule", &self.rules), ("filo", &self.filo)] {
            for (n, src) in v {
                o.push_str(&format!("{k} {}\t{}\n", esc(n), esc(src)));
            }
        }
        o
    }

    pub fn table(&self, name: &str) -> Option<usize> {
        self.tables.iter().position(|t| t.name.eq_ignore_ascii_case(name))
    }

    /// Nome libero: `name`, o `name 2`, `name 3`…
    pub fn free(&self, name: &str) -> String {
        let mut n = String::from(name);
        let mut k = 2;
        while self.table(&n).is_some() {
            n = format!("{name} {k}");
            k += 1;
        }
        n
    }

    /// Aggiunge tabelle (da un modello o da un import), rinominando quelle che ci sono già: l'indice della prima.
    pub fn add_tables(&mut self, ts: Vec<Table>) -> usize {
        let first = self.tables.len();
        let mut renamed: Vec<(String, String)> = Vec::new();
        for mut t in ts {
            let n = self.free(&t.name);
            if n != t.name {
                renamed.push((core::mem::replace(&mut t.name, n.clone()), n));
            }
            self.tables.push(t);
        }
        for t in &mut self.tables[first..] {
            for f in &mut t.fields {
                if let Kind::Link(o) = &mut f.kind {
                    if let Some(r) = renamed.iter().find(|r| r.0 == *o) {
                        *o = r.1.clone();
                    }
                }
            }
        }
        first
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

    /// Cambia tipo a un campo rileggendo quel che si vedeva (`show`): torna quante celle non andavano bene.
    pub fn set_kind(&mut self, t: usize, f: usize, kind: Kind, show: &dyn Fn(&Val) -> String) -> usize {
        let old: Vec<String> = (0..self.tables[t].rows.len()).map(|r| self.value(t, r, f).map(|v| show(&v)).unwrap_or_default()).collect();
        let was_bool = self.tables[t].fields[f].kind == Kind::Bool;
        self.tables[t].fields[f].kind = kind.clone();
        let mut lost = 0;
        for (r, v) in old.iter().enumerate() {
            self.tables[t].rows[r].cells[f].clear();
            if matches!(kind, Kind::Formula(_) | Kind::Rollup(_)) || (was_bool && v == "no") {
                continue;
            }
            let ok = self.set(t, r, f, v).is_ok() && (v.is_empty() || kind == Kind::Bool || !self.tables[t].rows[r].cells[f].is_empty());
            lost += !ok as usize;
        }
        lost
    }

    /// Rinomina un campo, anche dove lo si nomina: formule, viste e somme dai collegati.
    pub fn rename_field(&mut self, t: usize, f: usize, name: &str) {
        let old = core::mem::replace(&mut self.tables[t].fields[f].name, name.into());
        let tn = self.tables[t].name.clone();
        let tb = &mut self.tables[t];
        for x in &mut tb.fields {
            if let Kind::Formula(e) = &mut x.kind {
                *e = word(e, &old, name);
            }
        }
        for v in &mut tb.views {
            v.1 = word(&v.1, &old, name);
        }
        for x in self.tables.iter_mut().flat_map(|t| &mut t.fields) {
            if let Kind::Rollup(e) = &mut x.kind {
                if *e == format!("{tn}.{old}") {
                    *e = format!("{tn}.{name}");
                }
            }
        }
    }

    /// Rinomina una tabella, con i collegamenti e le somme che la nominano.
    pub fn rename_table(&mut self, t: usize, name: &str) {
        let old = core::mem::replace(&mut self.tables[t].name, name.into());
        for f in self.tables.iter_mut().flat_map(|t| &mut t.fields) {
            match &mut f.kind {
                Kind::Link(n) if *n == old => *n = name.into(),
                Kind::Rollup(e) => {
                    if let Some(rest) = e.strip_prefix(old.as_str()).filter(|r| r.starts_with('.')) {
                        *e = format!("{name}{rest}");
                    }
                }
                _ => {}
            }
        }
    }

    /// Toglie una tabella (mai l'ultima): i collegamenti che la indicavano restano come testo, coi nomi.
    pub fn remove_table(&mut self, t: usize, show: &dyn Fn(&Val) -> String) -> bool {
        if self.tables.len() < 2 {
            return false;
        }
        let name = self.tables[t].name.clone();
        for ti in (0..self.tables.len()).filter(|&i| i != t) {
            for f in 0..self.tables[ti].fields.len() {
                match &self.tables[ti].fields[f].kind {
                    Kind::Link(n) if *n == name => _ = self.set_kind(ti, f, Kind::Text, show),
                    Kind::Rollup(e) if e.split_once('.').is_some_and(|x| x.0 == name) => _ = self.set_kind(ti, f, Kind::Num, show),
                    _ => {}
                }
            }
        }
        self.tables.remove(t);
        true
    }

    /// Scambia il campo `f` col vicino `g` (il primo, il nome, non si sposta).
    pub fn swap_fields(&mut self, t: usize, f: usize, g: usize) -> bool {
        let tb = &mut self.tables[t];
        if f == 0 || g == 0 || f >= tb.fields.len() || g >= tb.fields.len() {
            return false;
        }
        tb.fields.swap(f, g);
        for r in &mut tb.rows {
            r.cells.swap(f, g);
        }
        true
    }

    /// Copia di una riga (col numero progressivo nuovo): il suo indice.
    pub fn copy_row(&mut self, t: usize, r: usize) -> usize {
        let n = self.add_row(t);
        let tb = &mut self.tables[t];
        for f in 0..tb.fields.len() {
            if tb.fields[f].kind != Kind::Serial {
                tb.rows[n].cells[f] = tb.rows[r].cells[f].clone();
            }
        }
        n
    }

    /// Nuova riga vuota: il suo indice.
    pub fn add_row(&mut self, t: usize) -> usize {
        let tb = &mut self.tables[t];
        let mut cells = alloc::vec![String::new(); tb.fields.len()];
        for (f, c) in cells.iter_mut().enumerate().filter(|(f, _)| tb.fields[*f].kind == Kind::Serial) {
            *c = format!("{}", tb.rows.iter().filter_map(|r| r.cells[f].parse::<u32>().ok()).max().unwrap_or(0) + 1);
        }
        tb.rows.push(Rec { id: tb.next, cells });
        tb.next += 1;
        tb.rows.len() - 1
    }

    /// Riga nuova fatta oggi (`AAAA-MM-GG`): se la tabella ha un progressivo e una data, la data è oggi e il
    /// numero riparte ogni anno (fattura 1 del 2027 dopo la 48 del 2026).
    pub fn add_row_oggi(&mut self, t: usize, oggi: &str) -> usize {
        let r = self.add_row(t);
        let tb = &mut self.tables[t];
        let Some(d) = tb.fields.iter().position(|f| f.kind == Kind::Date).filter(|_| oggi.len() >= 4) else { return r };
        for s in (0..tb.fields.len()).filter(|&f| tb.fields[f].kind == Kind::Serial) {
            let anno = tb.rows[..r].iter().filter(|x| x.cells[d].get(..4) == oggi.get(..4));
            tb.rows[r].cells[s] = format!("{}", anno.filter_map(|x| x.cells[s].parse::<u32>().ok()).max().unwrap_or(0) + 1);
            tb.rows[r].cells[d] = oggi.into();
        }
        r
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
            Kind::Formula(_) | Kind::Rollup(_) => return Err(Bad::Formula),
            _ if text.is_empty() => String::new(),
            Kind::Text | Kind::Long | Kind::File => text.into(),
            Kind::Num | Kind::Serial | Kind::Money => {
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

    /// Il campo è un importo: in euro, o calcolato (formula senza divisioni, somma) da un importo.
    pub fn is_money(&self, t: usize, f: usize) -> bool {
        self.money(t, f, 0)
    }

    fn money(&self, t: usize, f: usize, d: u8) -> bool {
        match &self.tables[t].fields[f].kind {
            Kind::Money => true,
            Kind::Formula(x) if d < 4 && !x.contains('/') => (0..self.tables[t].fields.len()).any(|g| g != f && word(x, &self.tables[t].fields[g].name, "\u{1}") != *x && self.money(t, g, d + 1)),
            Kind::Rollup(x) if d < 4 => x.split_once('.').and_then(|(tn, fname)| {
                let o = self.table(tn)?;
                Some(self.money(o, self.tables[o].field(fname)?, d + 1))
            }) == Some(true),
            _ => false,
        }
    }

    /// Somma (o conta) sulle righe di un'altra tabella che indicano questa: `Righe.Importo`, `Scene.count`.
    pub fn rollup(&self, t: usize, r: usize, src: &str) -> Option<Val> {
        let (tn, fname) = src.split_once('.')?;
        let o = self.table(tn)?;
        let name = &self.tables[t].name;
        let k = self.tables[o].fields.iter().position(|f| matches!(&f.kind, Kind::Link(n) if n == name))?;
        let id = self.tables[t].rows[r].id;
        let rows = (0..self.tables[o].rows.len()).filter(|&i| self.tables[o].rows[i].cells[k].split(',').any(|x| x.parse() == Ok(id)));
        if fname == "count" {
            return Some(Val::Num(rows.count() as f64));
        }
        let f = self.tables[o].field(fname)?;
        Some(Val::Num(rows.filter_map(|i| match self.value(o, i, f)? { Val::Num(n) => Some(n), _ => None }).sum()))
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
        if let Kind::Rollup(src) = &tb.fields[f].kind {
            return self.base.rollup(self.t, self.r, src);
        }
        let c = tb.rows[self.r].cells.get(f)?;
        if c.is_empty() {
            return match tb.fields[f].kind {
                Kind::Bool => Some(Val::Bool(false)),
                _ => None,
            };
        }
        Some(match &tb.fields[f].kind {
            Kind::Num | Kind::Serial | Kind::Money => Val::Num(c.parse().ok()?),
            Kind::File => Val::List(c.split('|').filter(|x| !x.is_empty()).map(|x| String::from(x.rsplit('/').next().unwrap_or(x))).collect()),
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
