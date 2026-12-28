//! Cuore di Griglia (come LibreOffice Calc): fogli, celle, formati, formule e annulla. Senza disegno.
//! Le celle stanno in una mappa: pesa solo ciò che è scritto, non la misura del foglio.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod eval;
pub mod file;
pub mod formula;
pub mod numfmt;

use alloc::{boxed::Box, collections::BTreeMap, format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::RefCell;
use formula::Dir;
pub use numfmt::{Fmt, Kind};

/// Le misure di Excel e di Calc.
pub const MAXR: u32 = 1 << 20;
pub const MAXC: u16 = 1 << 14;
/// Caratteri di una cella (come Excel).
pub const CELL_MAX: usize = 32767;
/// Passi di Annulla.
const UNDO_MAX: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Err {
    Syntax,
    Name,
    Ref,
    Value,
    Div,
    Num,
    NA,
    Circ,
}

impl Err {
    pub const ALL: [Err; 8] = [Err::Ref, Err::Value, Err::Div, Err::Name, Err::Num, Err::NA, Err::Circ, Err::Syntax];

    /// Il codice mostrato nella cella, quello di Excel.
    pub fn code(self) -> &'static str {
        match self {
            Err::Syntax => "#ERROR!",
            Err::Name => "#NAME?",
            Err::Ref => "#REF!",
            Err::Value => "#VALUE!",
            Err::Div => "#DIV/0!",
            Err::Num => "#NUM!",
            Err::NA => "#N/A",
            Err::Circ => "#CIRC!",
        }
    }

    /// Spiegato in parole: (italiano, inglese).
    pub fn message(self) -> (&'static str, &'static str) {
        match self {
            Err::Syntax => ("La formula è scritta male: controlla parentesi e separatori", "The formula is malformed: check parentheses and separators"),
            Err::Name => ("Nome sconosciuto: controlla il nome della funzione", "Unknown name: check the function name"),
            Err::Ref => ("Riferimento a una cella o a un foglio che non c'è", "Reference to a missing cell or sheet"),
            Err::Value => ("Qui serve un numero, c'è del testo", "A number is needed here, not text"),
            Err::Div => ("Divisione per zero", "Division by zero"),
            Err::Num => ("Il risultato non è un numero valido", "The result is not a valid number"),
            Err::NA => ("Valore non trovato", "Value not found"),
            Err::Circ => ("La formula si riferisce a sé stessa", "The formula refers to itself"),
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Value {
    #[default]
    Empty,
    Num(f64),
    Text(Rc<str>),
    Bool(bool),
    Error(Err),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
pub enum Align {
    /// Testo a sinistra, numeri a destra.
    #[default]
    Auto,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
pub struct Style {
    pub fmt: Fmt,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub border: bool,
    pub align: Align,
    /// Colore del testo e del fondo: 0 nessuno, se no 0x01RRGGBB.
    pub color: u32,
    pub fill: u32,
    /// Il carattere: 0 quello normale, se no `Book::fonts[font - 1]`.
    pub font: u8,
}

/// Il numero del carattere `nome` in `fonts`, aggiunto se non c'è. Quelli di serie di Excel e Calc sono lo 0.
pub fn font_id(fonts: &mut Vec<String>, nome: &str) -> u8 {
    let nome = nome.trim_matches('\'');
    if matches!(nome, "" | "Calibri" | "Liberation Sans") {
        return 0;
    }
    let i = fonts.iter().position(|f| f == nome).unwrap_or_else(|| {
        fonts.push(nome.into());
        fonts.len() - 1
    });
    u8::try_from(i + 1).unwrap_or(0)
}

/// Una frase di un commento: chi, quando (minuti dal 1/1/2026) e che cosa.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Voce {
    pub chi: String,
    pub quando: u32,
    pub testo: String,
}

#[derive(Clone, Default)]
pub struct Cell {
    /// Come scritto: testo, numero col punto o formula «=…» in inglese.
    pub input: Box<str>,
    pub style: Style,
    /// Il commento sta con la cella: la segue ordinando, tagliando e inserendo righe.
    pub note: Option<Rc<Vec<Voce>>>,
    expr: Option<Rc<formula::Expr>>,
}

mod extra;
pub use extra::{Area, Condizione, Extra, Filtro, Regola, Tinta, REGOLE};
pub use haiku_grafici::{Dati, Tipo};

/// Un grafico posato sul foglio: che cosa mostra, da quale area, in quale cella sta il suo angolo e quanto è grande
/// (punti, con le celle alla misura normale: 78×23).
#[derive(Clone, PartialEq, Debug)]
pub struct Grafico {
    pub tipo: Tipo,
    pub area: (u32, u16, u32, u16),
    pub titolo: String,
    pub pos: (u32, u16),
    pub misura: (u16, u16),
}

#[derive(Clone, Default)]
pub struct Sheet {
    pub name: String,
    pub cells: BTreeMap<(u32, u16), Cell>,
    /// Larghezze cambiate, in caratteri × 256 come in Excel.
    pub widths: BTreeMap<u16, u16>,
    /// Righe e colonne bloccate in alto e a sinistra.
    pub freeze: (u32, u16),
    pub grafici: Vec<Grafico>,
    pub extra: Extra,
}

impl Sheet {
    /// Ultima riga e colonna scritte.
    pub fn used(&self) -> (u32, u16) {
        let r = self.cells.iter().rev().find(|c| !c.1.input.is_empty()).map_or(0, |c| c.0 .0);
        (r, self.cells.iter().filter(|c| !c.1.input.is_empty()).map(|c| c.0 .1).max().unwrap_or(0))
    }
}

/// Un cambiamento, tenuto col valore che c'era: applicarlo lo rigira.
enum Op {
    Cell(usize, (u32, u16), Option<Cell>),
    Width(usize, u16, Option<u16>),
    Grafici(usize, Vec<Grafico>),
    Extra(usize, Box<Extra>),
    /// Righe, colonne o fogli spostati: tutto com'era.
    Sheets(Vec<Sheet>),
}

pub struct Book {
    pub sheets: Vec<Sheet>,
    /// I nomi dei caratteri delle celle; si allunga soltanto, così Annulla resta valido.
    pub fonts: Vec<String>,
    cache: RefCell<BTreeMap<(u16, u32, u16), Value>>,
    /// Numero di serie di adesso, per OGGI e ADESSO.
    pub now: f64,
    step: Vec<Op>,
    undo: Vec<Vec<Op>>,
    redo: Vec<Vec<Op>>,
    /// Cresce a ogni modifica.
    pub version: u32,
}

impl Default for Book {
    fn default() -> Self {
        Self::new()
    }
}

/// Dove un cambiamento si è visto, per portarci il cursore.
pub type Spot = (usize, u32, u16);

impl Book {
    pub fn new() -> Self {
        Self::with(vec![Sheet { name: "Foglio1".into(), ..Sheet::default() }])
    }

    pub fn with(sheets: Vec<Sheet>) -> Self {
        Book { sheets, fonts: Vec::new(), cache: Default::default(), now: 0.0, step: Vec::new(), undo: Vec::new(), redo: Vec::new(), version: 0 }
    }

    /// Lo stesso libro, con niente da annullare.
    pub fn senza_storia(self) -> Self {
        Book { fonts: self.fonts, version: self.version, ..Self::with(self.sheets) }
    }

    pub fn font_name(&self, font: u8) -> Option<&str> {
        self.fonts.get((font as usize).checked_sub(1)?).map(String::as_str)
    }

    pub fn input(&self, s: usize, r: u32, c: u16) -> &str {
        self.sheets.get(s).and_then(|s| s.cells.get(&(r, c))).map_or("", |c| &c.input)
    }

    pub fn style(&self, s: usize, r: u32, c: u16) -> Style {
        self.sheets.get(s).and_then(|s| s.cells.get(&(r, c))).map_or_else(Style::default, |c| c.style)
    }

    fn make(input: &str, style: Style) -> Option<Cell> {
        if input.is_empty() && style == Style::default() { return None; }
        let expr = input.strip_prefix('=').filter(|f| !f.is_empty() && style.fmt.kind != Kind::Text).map(|f| Rc::new(formula::parse(f)));
        Some(Cell { input: input.into(), style, note: None, expr })
    }

    fn swap(&mut self, op: Op) -> Op {
        match op {
            Op::Cell(s, at, v) => {
                let m = &mut self.sheets[s].cells;
                Op::Cell(s, at, match v { Some(v) => m.insert(at, v), None => m.remove(&at) })
            }
            Op::Width(s, c, v) => {
                let m = &mut self.sheets[s].widths;
                Op::Width(s, c, match v { Some(v) => m.insert(c, v), None => m.remove(&c) })
            }
            Op::Grafici(s, v) => Op::Grafici(s, core::mem::replace(&mut self.sheets[s].grafici, v)),
            Op::Extra(s, v) => Op::Extra(s, Box::new(core::mem::replace(&mut self.sheets[s].extra, *v))),
            Op::Sheets(v) => Op::Sheets(core::mem::replace(&mut self.sheets, v)),
        }
    }

    fn apply(&mut self, op: Op) {
        let back = self.swap(op);
        self.step.push(back);
        self.changed();
    }

    fn changed(&mut self) {
        self.cache.get_mut().clear();
        self.version = self.version.wrapping_add(1);
    }

    /// Scrive una cella (senza chiudere il gesto: poi `commit`).
    pub fn set(&mut self, s: usize, r: u32, c: u16, input: &str) {
        self.put(s, r, c, input, self.style(s, r, c));
    }

    pub fn put(&mut self, s: usize, r: u32, c: u16, input: &str, style: Style) {
        if s >= self.sheets.len() || r >= MAXR || c >= MAXC || input.len() > CELL_MAX { return; }
        if self.input(s, r, c) == input && self.style(s, r, c) == style { return; }
        let note = self.sheets[s].cells.get(&(r, c)).and_then(|c| c.note.clone());
        let mut new = Self::make(input, style);
        if note.is_some() { new.get_or_insert_with(Cell::default).note = note; }
        self.apply(Op::Cell(s, (r, c), new));
    }

    pub fn cell(&self, s: usize, r: u32, c: u16) -> Option<&Cell> {
        self.sheets.get(s)?.cells.get(&(r, c))
    }

    /// Mette una cella intera, col suo commento (spostare, tagliare, ordinare).
    pub fn place(&mut self, s: usize, r: u32, c: u16, cell: Option<Cell>) {
        if s >= self.sheets.len() || r >= MAXR || c >= MAXC || cell.is_none() && self.cell(s, r, c).is_none() { return; }
        self.apply(Op::Cell(s, (r, c), cell));
    }

    pub fn note(&self, s: usize, r: u32, c: u16) -> &[Voce] {
        self.cell(s, r, c).and_then(|c| c.note.as_deref()).map_or(&[], |v| v)
    }

    pub fn set_note(&mut self, s: usize, r: u32, c: u16, voci: Vec<Voce>) {
        if self.note(s, r, c) == voci { return; }
        let mut cell = self.cell(s, r, c).cloned().unwrap_or_default();
        cell.note = (!voci.is_empty()).then(|| Rc::new(voci));
        let empty = cell.input.is_empty() && cell.style == Style::default() && cell.note.is_none();
        self.place(s, r, c, (!empty).then_some(cell));
    }

    /// Le celle commentate di un foglio, in ordine.
    pub fn notes(&self, s: usize) -> impl Iterator<Item = ((u32, u16), &[Voce])> {
        self.sheets[s].cells.iter().filter_map(|(k, c)| Some((*k, c.note.as_deref()?.as_slice())))
    }

    /// Come `put` su un foglio appena letto da un file: niente Annulla.
    fn load(sheet: &mut Sheet, r: u32, c: u16, input: &str, style: Style) {
        if let Some(cell) = Self::make(input, style) {
            if r < MAXR && c < MAXC { sheet.cells.insert((r, c), cell); }
        }
    }

    /// Quel che si scrive in una cella, nella lingua: numeri, date, percentuali e formule italiane
    /// diventano la forma del file, e il formato segue ciò che si è scritto.
    pub fn enter(&mut self, s: usize, r: u32, c: u16, typed: &str, it: bool) {
        let mut style = self.style(s, r, c);
        let year = numfmt::date_of(self.now).0;
        let input = if style.fmt.kind == Kind::Text {
            typed.into()
        } else if let Some(f) = typed.strip_prefix('=') {
            let f = formula::translate(f, if it { Dir::FromIt } else { Dir::Tidy });
            // Come Calc: il risultato di OGGI e DATA si vede come data.
            if style.fmt.kind == Kind::General && ["DATE(", "TODAY(", "NOW("].iter().any(|n| f.starts_with(n)) { style.fmt.kind = Kind::Date; }
            format!("={f}")
        } else if let Some((v, f)) = numfmt::parse(typed, it, year) {
            if f.kind != Kind::General && (style.fmt.kind == Kind::General || f.kind != style.fmt.kind && f.kind != Kind::Number) { style.fmt = f; }
            // «007» e simili restano scritti: sono codici.
            let t = typed.trim();
            if t.len() > 1 && t.starts_with('0') && t.bytes().all(|b| b.is_ascii_digit()) { typed.into() } else { format!("{v}") }
        } else {
            typed.into()
        };
        self.put(s, r, c, &input, style);
    }

    /// La cella come si scrive, nella lingua.
    pub fn local(&self, s: usize, r: u32, c: u16, it: bool) -> String {
        let t = self.input(s, r, c);
        if let Some(f) = t.strip_prefix('=') {
            return if it { format!("={}", formula::translate(f, Dir::ToIt)) } else { t.into() };
        }
        let f = self.style(s, r, c).fmt;
        match t.parse::<f64>() {
            Ok(v) if f.kind != Kind::Text && !(t.len() > 1 && t.starts_with('0') && !t.contains('.')) => match f.kind {
                Kind::Date | Kind::Time => numfmt::format(v, f, it),
                Kind::Percent => format!("{}%", numfmt::format(v * 100.0, Fmt::default(), it)),
                _ => numfmt::format(v, Fmt::default(), it),
            },
            _ => t.into(),
        }
    }

    /// Come si vede nella cella.
    pub fn shown(&self, s: usize, r: u32, c: u16, it: bool) -> String {
        match self.value(s, r, c) {
            Value::Empty => String::new(),
            Value::Num(v) => numfmt::format(v, self.style(s, r, c).fmt, it),
            Value::Text(t) => t.as_ref().into(),
            Value::Bool(b) => (match (b, it) { (true, true) => "VERO", (false, true) => "FALSO", (true, false) => "TRUE", _ => "FALSE" }).into(),
            Value::Error(e) => e.code().into(),
        }
    }

    pub fn width(&mut self, s: usize, c: u16, w: Option<u16>) {
        if self.sheets[s].widths.get(&c).copied() != w { self.apply(Op::Width(s, c, w)); }
    }

    /// Chiude il gesto: un passo di Annulla. Vero se qualcosa è cambiato.
    pub fn commit(&mut self) -> bool {
        if self.step.is_empty() { return false; }
        self.undo.push(core::mem::take(&mut self.step));
        if self.undo.len() > UNDO_MAX { self.undo.remove(0); }
        self.redo.clear();
        true
    }

    /// Disfa il gesto non ancora chiuso.
    pub fn rollback(&mut self) {
        for o in core::mem::take(&mut self.step).into_iter().rev() {
            self.swap(o);
        }
        self.changed();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, redo: bool) -> Option<Spot> {
        let step = if redo { self.redo.pop() } else { self.undo.pop() }?;
        let spot = step.first().and_then(|o| match o { Op::Cell(s, (r, c), _) => Some((*s, *r, *c)), _ => None });
        let back: Vec<Op> = step.into_iter().rev().map(|o| self.swap(o)).collect();
        if redo { self.undo.push(back) } else { self.redo.push(back) }
        self.changed();
        spot.or(Some((0, 0, 0)))
    }

    /// I grafici del foglio come devono essere (senza chiudere il gesto).
    pub fn set_grafici(&mut self, s: usize, g: Vec<Grafico>) {
        if self.sheets[s].grafici != g { self.apply(Op::Grafici(s, g)); }
    }

    /// I numeri di un'area, come li prende Calc: la prima riga di parole dà i nomi alle serie, la prima colonna di
    /// parole le categorie, ogni altra colonna coi numeri è una serie. Al più 1000 righe e 12 serie.
    pub fn serie(&self, s: usize, (r0, c0, r1, c1): (u32, u16, u32, u16), it: bool) -> Dati {
        let (rows, cols) = self.sheets[s].used();
        let (r1, c1) = (r1.min(rows), c1.min(cols));
        let parola = |r: u32, c: u16| matches!(self.value(s, r, c), Value::Text(_));
        let testa = r1 > r0 && (c0 + (c1 > c0) as u16..=c1).any(|c| parola(r0, c));
        let da = r0 + testa as u32;
        let r1 = r1.min(da.saturating_add(999));
        let nomi = c1 > c0 && (da..=r1).any(|r| parola(r, c0));
        let mut d = Dati { categorie: (da..=r1).map(|r| if nomi { self.shown(s, r, c0, it) } else { format!("{}", r - da + 1) }).collect(), serie: Vec::new() };
        for c in c0 + nomi as u16..=c1 {
            if d.serie.len() == 12 { break; }
            let v: Vec<f64> = (da..=r1).map(|r| match self.value(s, r, c) { Value::Num(n) => n, _ => f64::NAN }).collect();
            if v.iter().any(|v| !v.is_nan()) { d.serie.push((if testa { self.shown(s, r0, c, it) } else { formula::col_name(c) }, v)); }
        }
        d
    }

    fn structural(&mut self, f: impl FnOnce(&mut Vec<Sheet>)) {
        let mut new = self.sheets.clone();
        f(&mut new);
        self.apply(Op::Sheets(new));
        self.commit();
    }

    /// Riscrive le formule di tutti i fogli.
    fn rewrite(sheets: &mut [Sheet], mut f: impl FnMut(usize, &str) -> String) {
        for (i, s) in sheets.iter_mut().enumerate() {
            for cell in s.cells.values_mut() {
                if cell.expr.is_none() { continue; }
                let new = f(i, &cell.input);
                if *new != *cell.input {
                    cell.expr = Some(Rc::new(formula::parse(&new[1..])));
                    cell.input = new.into();
                }
            }
        }
    }

    /// Inserisce (`n` > 0) o toglie (`n` < 0) righe o colonne da `at`; le formule seguono.
    pub fn splice(&mut self, s: usize, rows: bool, at: u32, n: i64) {
        let name = self.sheets[s].name.clone();
        let max = if rows { MAXR } else { MAXC as u32 } as i64;
        let cut = if n < 0 { -n } else { 0 };
        // Dove finisce la riga (o colonna) `v`; `None` se è tra quelle tolte.
        let mv = move |v: u32| -> Option<u32> {
            if v < at { return Some(v); }
            if (v as i64) < at as i64 + cut { return None; }
            u32::try_from(v as i64 + n).ok().filter(|&v| (v as i64) < max)
        };
        self.structural(|sheets| {
            let sheet = &mut sheets[s];
            let old = core::mem::take(&mut sheet.cells);
            for ((r, c), cell) in old {
                let new = if rows { mv(r).map(|r| (r, c)) } else { mv(c as u32).map(|c| (r, c as u16)) };
                if let Some(k) = new { sheet.cells.insert(k, cell); }
            }
            if !rows {
                let w = core::mem::take(&mut sheet.widths);
                sheet.widths = w.into_iter().filter_map(|(c, w)| Some((mv(c as u32)? as u16, w))).collect();
            }
            sheet.extra.sposta(rows, at, mv);
            // I grafici seguono i loro dati, e l'angolo la sua cella.
            for g in &mut sheet.grafici {
                let (a, b) = if rows { (g.area.0, g.area.2) } else { (g.area.1 as u32, g.area.3 as u32) };
                let (a, b) = (mv(a).unwrap_or(at), mv(b).unwrap_or(at.saturating_sub(1)));
                let p = mv(if rows { g.pos.0 } else { g.pos.1 as u32 }).unwrap_or(at);
                if rows { (g.area.0, g.area.2, g.pos.0) = (a, b.max(a), p); } else { (g.area.1, g.area.3, g.pos.1) = (a as u16, b.max(a) as u16, p as u16); }
            }
            Self::rewrite(sheets, |i, f| {
                formula::map_refs(f, |mut r| {
                    if !r.sheet.as_ref().map_or(i == s, |n| n.eq_ignore_ascii_case(&name)) { return Some(r); }
                    let get = |e: &formula::End| if rows { e.row } else { e.col.map(u32::from) };
                    let set = |e: &mut formula::End, v: u32| if rows { e.row = Some(v) } else { e.col = Some(v as u16) };
                    let Some(a) = get(&r.a) else { return Some(r) };
                    match r.b.and_then(|b| get(&b)) {
                        None => {
                            set(&mut r.a, mv(a)?);
                        }
                        // Un intervallo si accorcia; sparisce solo se lo si toglie tutto.
                        Some(b) => {
                            let (lo, hi) = (a.min(b), a.max(b));
                            let lo = mv(lo).unwrap_or(at);
                            let hi = mv(hi).or_else(|| at.checked_sub(1))?;
                            if hi < lo { return None; }
                            set(&mut r.a, lo);
                            if let Some(e) = &mut r.b { set(e, hi); }
                        }
                    }
                    Some(r)
                })
            });
        });
    }

    fn free_name(&self) -> String {
        (1..).map(|n| format!("Foglio{n}")).find(|n| self.sheet_index(n).is_none()).unwrap_or_default()
    }

    pub fn sheet_index(&self, name: &str) -> Option<usize> {
        self.sheets.iter().position(|s| s.name.to_lowercase() == name.to_lowercase())
    }

    /// Un foglio nuovo (o la copia di `from`) dopo `after`.
    pub fn add_sheet(&mut self, after: usize, from: Option<usize>) -> usize {
        let name = self.free_name();
        let mut new = from.map_or_else(Sheet::default, |s| self.sheets[s].clone());
        new.name = name;
        let at = (after + 1).min(self.sheets.len());
        self.structural(|s| s.insert(at, new));
        at
    }

    pub fn remove_sheet(&mut self, s: usize) {
        if self.sheets.len() < 2 || s >= self.sheets.len() { return; }
        let name = self.sheets[s].name.clone();
        self.structural(|sheets| {
            sheets.remove(s);
            Self::rewrite(sheets, |_, f| formula::map_refs(f, |r| (!r.sheet.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(&name))).then_some(r)));
        });
    }

    pub fn move_sheet(&mut self, from: usize, to: usize) {
        if from != to && from < self.sheets.len() && to < self.sheets.len() {
            self.structural(|s| {
                let x = s.remove(from);
                s.insert(to, x);
            });
        }
    }

    /// Falso se il nome non va bene (vuoto, già preso, o con caratteri che Excel rifiuta).
    pub fn rename_sheet(&mut self, s: usize, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 31 || name.contains(['[', ']', ':', '*', '?', '/', '\\']) || self.sheet_index(name).is_some_and(|i| i != s) {
            return false;
        }
        let old = self.sheets[s].name.clone();
        if old != name {
            self.structural(|sheets| {
                sheets[s].name = name.into();
                Self::rewrite(sheets, |_, f| {
                    formula::map_refs(f, |mut r| {
                        if r.sheet.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(&old)) { r.sheet = Some(name.into()); }
                        Some(r)
                    })
                });
            });
        }
        true
    }

    /// La cella spostata di (dr, dc), coi riferimenti relativi che la seguono.
    pub fn moved(cell: &Cell, dr: i64, dc: i64) -> Cell {
        let mut new = Self::make(&formula::shift(&cell.input, dr, dc), cell.style).unwrap_or_default();
        new.note = cell.note.clone();
        new
    }

    /// Ordina le righe `r0..=r1` delle colonne `c0..=c1` sulla colonna `key`: numeri, testo, poi vuote.
    pub fn sort(&mut self, s: usize, (r0, c0, r1, c1): (u32, u16, u32, u16), key: u16, desc: bool) {
        let used = self.sheets[s].used();
        let (r1, c1) = (r1.min(used.0), c1.min(used.1));
        if r1 <= r0 || c1 < c0 { return; }
        let mut rows: Vec<(Value, u32)> = (r0..=r1).map(|r| (self.value(s, r, key), r)).collect();
        rows.sort_by(|a, b| {
            use core::cmp::Ordering;
            let empty = |v: &Value| *v == Value::Empty;
            match (empty(&a.0), empty(&b.0)) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                _ => {
                    let o = eval::compare(&a.0, &b.0);
                    if desc { o.reverse() } else { o }
                }
            }
        });
        let old: Vec<Vec<Option<Cell>>> = (r0..=r1).map(|r| (c0..=c1).map(|c| self.sheets[s].cells.get(&(r, c)).cloned()).collect()).collect();
        for (i, row) in rows.iter().enumerate() {
            let to = r0 + i as u32;
            if row.1 == to { continue; }
            for c in c0..=c1 {
                let new = old[(row.1 - r0) as usize][(c - c0) as usize].as_ref().map(|cell| Self::moved(cell, to as i64 - row.1 as i64, 0));
                self.place(s, to, c, new);
            }
        }
        self.commit();
    }
}

#[cfg(test)]
mod tests;
