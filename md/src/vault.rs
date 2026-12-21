//! Raccolta di note (una cartella): collegamenti nei due versi, etichette, grafo e viste.
//! Una vista è una «base» come in Obsidian o un database di Notion, ma i dati restano le
//! proprietà dei file: la vista li legge e li ordina, non li possiede.
//!
//! Una vista si scrive in un blocco di codice `view` (in inglese nel file, in italiano a schermo):
//! ```text
//! from: #progetto          (etichetta, cartella/ o niente = tutte)
//! where: stato != fatto and scadenza < 2027-01-01
//! sort: -priorità, nome
//! group: stato              (lavagna: una colonna per valore)
//! group: stato: da fare, in corso, fatto   (colonne fisse, in quest'ordine, anche vuote)
//! show: nome, stato, scadenza
//! as: table | board | calendar | list | gallery
//! formula: totale = prezzo * quantità; margine = totale - costo
//! calc: sum(totale), avg(prezzo), count
//! ```
use crate::{parse, Note, Val};
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::{cell::RefCell, cmp::Ordering};

/// Una riga per le viste: una nota, o una riga di un archivio (il Gestionale).
pub trait Row {
    fn field(&self, k: &str) -> Option<Val>;
    /// Percorso per `from: cartella/` (vuoto fuori dalle note).
    fn path(&self) -> &str {
        ""
    }
    /// Etichette per `from: #etichetta`.
    fn tags(&self) -> Vec<String> {
        Vec::new()
    }
}

impl Row for Entry {
    fn field(&self, k: &str) -> Option<Val> {
        Entry::field(self, k)
    }
    fn path(&self) -> &str {
        &self.path
    }
    fn tags(&self) -> Vec<String> {
        self.tags.clone()
    }
}

/// Una nota della raccolta, con quel che serve a ogni fotogramma già calcolato (migliaia di note).
pub struct Entry {
    /// Percorso senza `.md`, con le cartelle (`Lavoro/Progetto A`).
    pub path: String,
    pub note: Note,
    pub links: Vec<String>,
    pub tags: Vec<String>,
    /// Task ancora da fare.
    pub open: usize,
    /// Nome e testo in minuscolo, per la ricerca.
    pub low: String,
}

impl Entry {
    fn new(path: String, note: Note) -> Entry {
        let mut low = path.rsplit('/').next().unwrap_or(&path).to_lowercase();
        for b in &note.blocks {
            low.push('\n');
            low.push_str(&b.text().to_lowercase());
        }
        let open = note.tasks().iter().filter(|t| !t.1).count();
        Entry { links: note.links(), tags: note.tags(), open, low, path, note }
    }
    /// Nome mostrato: l'ultima parte del percorso.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
    /// Campo per le viste: proprietà, oppure `name`, `folder`, `tags`, `links`, `tasks`.
    pub fn field(&self, k: &str) -> Option<Val> {
        Some(match k {
            "name" | "nome" | "file" => Val::Text(String::from(self.name())),
            "folder" => Val::Text(String::from(self.path.rsplit_once('/').map(|p| p.0).unwrap_or(""))),
            "tags" => Val::List(self.tags.clone()),
            "links" => Val::List(self.links.clone()),
            "tasks" => Val::Num(self.open as f64),
            _ => return self.note.get(k).cloned(),
        })
    }
}

#[derive(Default)]
pub struct Vault {
    /// Si cambia solo con `add`, che svuota l'indice.
    pub notes: Vec<Entry>,
    idx: RefCell<Option<Index>>,
}

/// Nomi in minuscolo → nota, e archi del grafo; si rifà alla prima domanda dopo un `add`.
struct Index {
    paths: BTreeMap<String, usize>,
    names: BTreeMap<String, usize>,
    aliases: BTreeMap<String, usize>,
    edges: Vec<(usize, usize)>,
}

impl Vault {
    pub fn add(&mut self, path: &str, src: &str) {
        let path = String::from(path.trim_end_matches(".md"));
        let note = parse(src);
        let e = Entry::new(path, note);
        // Scrivere una nota che non cambia collegamenti né alias non rifà l'indice.
        let al = |e: &Entry| e.note.get("aliases").cloned();
        let same = match self.notes.iter().position(|x| x.path == e.path) {
            Some(i) => {
                let same = self.notes[i].links == e.links && al(&self.notes[i]) == al(&e);
                self.notes[i] = e;
                same
            }
            None => {
                self.notes.push(e);
                false
            }
        };
        if !same {
            *self.idx.borrow_mut() = None;
        }
    }
    fn index<T>(&self, f: impl FnOnce(&Index) -> T) -> T {
        if self.idx.borrow().is_none() {
            let mut x = Index { paths: BTreeMap::new(), names: BTreeMap::new(), aliases: BTreeMap::new(), edges: Vec::new() };
            for (i, e) in self.notes.iter().enumerate() {
                x.paths.entry(e.path.to_ascii_lowercase()).or_insert(i);
                x.names.entry(e.name().to_ascii_lowercase()).or_insert(i);
                let al = match e.note.get("aliases") {
                    Some(Val::List(l)) => l.clone(),
                    Some(Val::Text(a)) => alloc::vec![a.clone()],
                    _ => Vec::new(),
                };
                for a in al {
                    x.aliases.entry(a.to_ascii_lowercase()).or_insert(i);
                }
            }
            for (i, e) in self.notes.iter().enumerate() {
                for l in &e.links {
                    if let Some(j) = x.find(l).filter(|&j| j != i) {
                        x.edges.push((i, j));
                    }
                }
            }
            x.edges.sort_unstable();
            x.edges.dedup();
            *self.idx.borrow_mut() = Some(x);
        }
        f(self.idx.borrow().as_ref().unwrap())
    }
    /// Nota a cui porta `[[t]]`: percorso intero o solo nome, senza badare a maiuscole; poi gli alias.
    pub fn resolve(&self, t: &str) -> Option<usize> {
        self.index(|x| x.find(t))
    }
    /// Archi del grafo (da, a), senza doppioni; i collegamenti a note che non esistono restano fuori.
    pub fn edges(&self) -> Vec<(usize, usize)> {
        self.index(|x| x.edges.clone())
    }
    /// Chi porta alla nota `i`.
    pub fn backlinks(&self, i: usize) -> Vec<usize> {
        self.index(|x| x.edges.iter().filter(|e| e.1 == i).map(|e| e.0).collect())
    }
    /// Collegamenti a note che non ci sono ancora (si creano con un clic).
    pub fn missing(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for e in &self.notes {
            for l in &e.links {
                if self.resolve(l).is_none() && !v.iter().any(|x| x.eq_ignore_ascii_case(l)) {
                    v.push(l.clone());
                }
            }
        }
        v
    }
    /// Etichette con quante note le usano; `a/b` conta anche per `a`.
    pub fn tags(&self) -> BTreeMap<String, u32> {
        let mut m = BTreeMap::new();
        for e in &self.notes {
            let mut seen: Vec<String> = Vec::new();
            for t in &e.tags {
                let mut p = t.as_str();
                loop {
                    if !seen.iter().any(|s| s == p) {
                        seen.push(String::from(p));
                        *m.entry(String::from(p)).or_insert(0) += 1;
                    }
                    match p.rsplit_once('/') {
                        Some((a, _)) => p = a,
                        None => break,
                    }
                }
            }
        }
        m
    }
    /// Ricerca veloce: note il cui nome o testo contiene tutte le parole (minuscole). Prima chi le ha nel nome.
    pub fn search(&self, q: &str) -> Vec<usize> {
        let words: Vec<String> = q.split_whitespace().map(|w| w.to_lowercase()).collect();
        let mut hits: Vec<(u8, usize)> = Vec::new();
        for (i, e) in self.notes.iter().enumerate() {
            if words.iter().all(|w| e.low.contains(w.as_str())) {
                let name = e.low.split('\n').next().unwrap_or("");
                hits.push((!words.iter().all(|w| name.contains(w.as_str())) as u8, i));
            }
        }
        hits.sort();
        hits.into_iter().map(|h| h.1).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// Contiene (testo o lista).
    Has,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cond {
    pub key: String,
    pub op: Op,
    pub val: Val,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Layout {
    #[default]
    Table,
    Board,
    Calendar,
    List,
    Gallery,
    /// Barre: una per gruppo, lunga quanto il primo `calc` (o il conto delle righe).
    Chart,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub from: String,
    pub cond: Vec<Cond>,
    /// Campo e verso (true = decrescente).
    pub sort: Vec<(String, bool)>,
    pub group: String,
    /// Colonne fisse della lavagna (anche vuote), prima di quelle trovate nelle note.
    pub cols: Vec<String>,
    pub show: Vec<String>,
    pub layout: Layout,
    /// Campi calcolati: nome e espressione (`+ - * /`, parentesi, numeri, campi).
    pub formulas: Vec<(String, String)>,
    /// Totali in fondo: funzione (`sum`, `avg`, `min`, `max`, `count`) e campo.
    pub calc: Vec<(String, String)>,
}

/// Espressione delle formule: somme di prodotti, parentesi, numeri, campi.
struct Ex<'a, F: Fn(&str) -> Option<f64>> {
    s: &'a [u8],
    i: usize,
    get: F,
}

impl<F: Fn(&str) -> Option<f64>> Ex<'_, F> {
    fn ws(&mut self) {
        while self.s.get(self.i) == Some(&b' ') {
            self.i += 1;
        }
    }
    fn sum(&mut self, d: u8) -> Option<f64> {
        let mut v = self.prod(d)?;
        loop {
            self.ws();
            match self.s.get(self.i) {
                Some(b'+') => {
                    self.i += 1;
                    v += self.prod(d)?;
                }
                Some(b'-') => {
                    self.i += 1;
                    v -= self.prod(d)?;
                }
                _ => return Some(v),
            }
        }
    }
    fn prod(&mut self, d: u8) -> Option<f64> {
        let mut v = self.atom(d)?;
        loop {
            self.ws();
            match self.s.get(self.i) {
                Some(b'*') => {
                    self.i += 1;
                    v *= self.atom(d)?;
                }
                Some(b'/') => {
                    self.i += 1;
                    let x = self.atom(d)?;
                    v = if x == 0.0 { return None } else { v / x };
                }
                _ => return Some(v),
            }
        }
    }
    fn atom(&mut self, d: u8) -> Option<f64> {
        self.ws();
        if d > 32 {
            return None;
        }
        match *self.s.get(self.i)? {
            b'(' => {
                self.i += 1;
                let v = self.sum(d + 1)?;
                self.ws();
                (self.s.get(self.i) == Some(&b')')).then_some(())?;
                self.i += 1;
                Some(v)
            }
            b'-' => {
                self.i += 1;
                Some(-self.atom(d + 1)?)
            }
            c if c.is_ascii_digit() || c == b'.' => {
                let a = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                    self.i += 1;
                }
                core::str::from_utf8(&self.s[a..self.i]).ok()?.parse().ok()
            }
            _ => {
                // Nome di campo: lettere (anche accentate), cifre, `_`.
                let a = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c >= 0x80) {
                    self.i += 1;
                }
                (self.i > a).then_some(())?;
                (self.get)(core::str::from_utf8(&self.s[a..self.i]).ok()?)
            }
        }
    }
}

fn num(v: &Val) -> Option<f64> {
    match v {
        Val::Num(n) => Some(*n),
        Val::Bool(b) => Some(*b as u8 as f64),
        Val::Text(t) => t.trim().replace(',', ".").parse().ok(),
        _ => None,
    }
}

fn cond(s: &str) -> Option<Cond> {
    for (m, op) in [("!=", Op::Ne), ("<=", Op::Le), (">=", Op::Ge), ("=", Op::Eq), ("<", Op::Lt), (">", Op::Gt), (" has ", Op::Has), (" contains ", Op::Has)] {
        if let Some((k, v)) = s.split_once(m) {
            return Some(Cond { key: String::from(k.trim()), op, val: Val::read(v) });
        }
    }
    None
}

impl View {
    /// Legge il corpo di un blocco `view`.
    pub fn parse(src: &str) -> View {
        let mut v = View::default();
        let list = |x: &str| -> Vec<String> { x.split(',').map(|s| String::from(s.trim())).filter(|s| !s.is_empty()).collect() };
        for l in src.lines() {
            let Some((k, x)) = l.split_once(':') else { continue };
            let x = x.trim();
            match k.trim() {
                "from" => v.from = String::from(x),
                "where" => v.cond = x.split(" and ").filter_map(cond).collect(),
                "sort" => v.sort = list(x).into_iter().map(|s| match s.strip_prefix('-') {
                    Some(r) => (String::from(r), true),
                    None => (s, false),
                }).collect(),
                "group" => match x.split_once(':') {
                    Some((g, c)) => {
                        v.group = String::from(g.trim());
                        v.cols = list(c);
                    }
                    None => v.group = String::from(x),
                },
                "show" => v.show = list(x),
                "formula" | "formulas" => v.formulas = x.split(';').filter_map(|f| f.split_once('=')).map(|(a, b)| (String::from(a.trim()), String::from(b.trim()))).collect(),
                "calc" => v.calc = list(x).into_iter().map(|c| match c.split_once('(') {
                    Some((f, k)) => (String::from(f.trim()), String::from(k.trim_end_matches(')').trim())),
                    None => (c, String::new()),
                }).collect(),
                "as" => v.layout = match x {
                    "board" => Layout::Board,
                    "calendar" => Layout::Calendar,
                    "list" => Layout::List,
                    "gallery" => Layout::Gallery,
                    "chart" => Layout::Chart,
                    _ => Layout::Table,
                },
                _ => {}
            }
        }
        v
    }

    /// Campo per la vista: formula (calcolata sugli altri campi) o campo della nota.
    pub fn value<R: Row>(&self, e: &R, k: &str) -> Option<Val> {
        self.value_in(e, k, 0)
    }

    fn value_in<R: Row>(&self, e: &R, k: &str, d: u8) -> Option<Val> {
        match self.formulas.iter().find(|f| f.0 == k) {
            Some((_, x)) if d < 8 => {
                let get = |name: &str| self.value_in(e, name, d + 1).as_ref().and_then(num);
                let mut p = Ex { s: x.as_bytes(), i: 0, get };
                let v = p.sum(0)?;
                p.ws();
                (p.i == x.len()).then_some(Val::Num(v))
            }
            Some(_) => None,
            None => e.field(k),
        }
    }

    /// Totali della vista sulle note `rows`: funzione, campo e valore.
    pub fn totals<R: Row>(&self, all: &[R], rows: &[usize]) -> Vec<(String, String, Val)> {
        self.calc.iter().map(|(f, k)| {
            let xs: Vec<f64> = rows.iter().filter_map(|&i| self.value(&all[i], k).as_ref().and_then(num)).collect();
            let n = xs.len() as f64;
            let v = match f.as_str() {
                "count" => Val::Num(if k.is_empty() { rows.len() as f64 } else { rows.iter().filter(|&&i| self.value(&all[i], k).is_some()).count() as f64 }),
                _ if xs.is_empty() => Val::Text(String::from("—")),
                "sum" => Val::Num(xs.iter().sum()),
                "avg" => Val::Num(xs.iter().sum::<f64>() / n),
                "min" => Val::Num(xs.iter().copied().fold(f64::MAX, f64::min)),
                "max" => Val::Num(xs.iter().copied().fold(f64::MIN, f64::max)),
                _ => Val::Text(String::from("?")),
            };
            (f.clone(), k.clone(), v)
        }).collect()
    }

    fn keep<R: Row>(&self, e: &R) -> bool {
        let f = self.from.as_str();
        let from = if let Some(t) = f.strip_prefix('#') {
            let t = t.to_lowercase();
            e.tags().iter().any(|x| *x == t || x.starts_with(&(t.clone() + "/")))
        } else {
            f.is_empty() || e.path().starts_with(f.trim_end_matches('/')) && e.path()[f.trim_end_matches('/').len()..].starts_with('/')
        };
        from && self.cond.iter().all(|c| {
            let v = self.value(e, &c.key);
            match (c.op, v) {
                (Op::Has, Some(Val::List(l))) => l.iter().any(|x| x.eq_ignore_ascii_case(&c.val.show())),
                (Op::Has, Some(v)) => v.show().to_lowercase().contains(&c.val.show().to_lowercase()),
                (Op::Ne, None) => true,
                (_, None) => false,
                (op, Some(v)) => {
                    let o = v.order(&c.val);
                    match op {
                        Op::Eq => o == Ordering::Equal,
                        Op::Ne => o != Ordering::Equal,
                        Op::Lt => o == Ordering::Less,
                        Op::Le => o != Ordering::Greater,
                        Op::Gt => o == Ordering::Greater,
                        _ => o != Ordering::Less,
                    }
                }
            }
        })
    }

    /// Barre del grafico: nome del gruppo e valore (il primo `calc`, o quante righe).
    pub fn chart<R: Row>(&self, all: &[R], groups: &[(String, Vec<usize>)]) -> Vec<(String, f64)> {
        groups.iter().map(|(n, rows)| {
            let v = match self.totals(all, rows).first() {
                Some((_, _, Val::Num(x))) => *x,
                _ => rows.len() as f64,
            };
            (n.clone(), v)
        }).collect()
    }

    /// Esegue la vista: gruppi (uno solo, senza nome, se non si raggruppa) con le note in ordine.
    pub fn run(&self, vault: &Vault) -> Vec<(String, Vec<usize>)> {
        self.rows(&vault.notes)
    }

    /// Come `run`, su righe qualsiasi.
    pub fn rows<R: Row>(&self, all: &[R]) -> Vec<(String, Vec<usize>)> {
        let mut rows: Vec<usize> = (0..all.len()).filter(|&i| self.keep(&all[i])).collect();
        rows.sort_by(|&a, &b| {
            for (k, desc) in &self.sort {
                let (x, y) = (self.value(&all[a], k), self.value(&all[b], k));
                // Chi non ha il campo va in fondo.
                let o = match (x, y) {
                    (Some(x), Some(y)) => if *desc { y.order(&x) } else { x.order(&y) },
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    _ => Ordering::Equal,
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
            Ordering::Equal
        });
        if self.group.is_empty() {
            return alloc::vec![(String::new(), rows)];
        }
        let mut g: Vec<(String, Vec<usize>)> = self.cols.iter().map(|c| (c.clone(), Vec::new())).collect();
        for i in rows {
            let k = self.value(&all[i], &self.group).map(|v| v.show()).unwrap_or_default();
            match g.iter_mut().find(|x| x.0.eq_ignore_ascii_case(&k)) {
                Some(x) => x.1.push(i),
                None => g.push((k, alloc::vec![i])),
            }
        }
        g
    }
}

/// Radice intera.
fn isqrt(v: i64) -> i64 {
    if v <= 0 {
        return 0;
    }
    let mut x = v;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + v / x) / 2;
    }
    x
}

impl Vault {
    /// Posizioni del grafo (molle sugli archi, repulsione fra tutte), solo interi: nessun float
    /// (il kernel non ha SSE). Coordinate in un quadrato di circa ±1000; sempre le stesse per gli stessi dati.
    pub fn layout(&self, iters: u32) -> Vec<(i32, i32)> {
        let n = self.notes.len();
        let edges = self.edges();
        // Partenza: spirale a passo d'oro fatta di interi (angoli da una tabella di 16 direzioni).
        const DIR: [(i64, i64); 16] = [(1000, 0), (924, 383), (707, 707), (383, 924), (0, 1000), (-383, 924), (-707, 707), (-924, 383), (-1000, 0), (-924, -383), (-707, -707), (-383, -924), (0, -1000), (383, -924), (707, -707), (924, -383)];
        let mut p: Vec<(i64, i64)> = (0..n).map(|i| {
            let d = DIR[i * 7 % 16];
            let r = 60 + isqrt(i as i64 * 6000);
            (d.0 * r / 1000, d.1 * r / 1000)
        }).collect();
        if n < 2 {
            return p.iter().map(|q| (q.0 as i32, q.1 as i32)).collect();
        }
        // Distanza ideale: cresce con la radice del numero di note.
        let k = 900 / isqrt(n as i64).max(1);
        let mut t = 200i64;
        for _ in 0..iters {
            let mut d = alloc::vec![(0i64, 0i64); n];
            for i in 0..n {
                for j in i + 1..n {
                    let (dx, dy) = (p[i].0 - p[j].0, p[i].1 - p[j].1);
                    let dist = isqrt(dx * dx + dy * dy).max(1);
                    let f = k * k / dist;
                    let (fx, fy) = (dx * f / dist, dy * f / dist);
                    d[i].0 += fx;
                    d[i].1 += fy;
                    d[j].0 -= fx;
                    d[j].1 -= fy;
                }
            }
            for &(a, b) in &edges {
                let (dx, dy) = (p[a].0 - p[b].0, p[a].1 - p[b].1);
                let dist = isqrt(dx * dx + dy * dy).max(1);
                let f = dist * dist / (k * 2);
                let (fx, fy) = (dx * f / dist, dy * f / dist);
                d[a].0 -= fx;
                d[a].1 -= fy;
                d[b].0 += fx;
                d[b].1 += fy;
            }
            for i in 0..n {
                // Un poco verso il centro: le note sole non scappano.
                d[i].0 -= p[i].0 / 8;
                d[i].1 -= p[i].1 / 8;
                let len = isqrt(d[i].0 * d[i].0 + d[i].1 * d[i].1).max(1);
                let m = len.min(t);
                p[i].0 += d[i].0 * m / len;
                p[i].1 += d[i].1 * m / len;
            }
            t = (t * 92 / 100).max(4);
        }
        p.iter().map(|q| (q.0 as i32, q.1 as i32)).collect()
    }
}

impl Index {
    /// Percorso intero o solo nome, senza badare a maiuscole; poi gli alias.
    fn find(&self, t: &str) -> Option<usize> {
        let t = t.split('#').next()?.trim().trim_end_matches(".md").to_ascii_lowercase();
        self.paths.get(&t).or_else(|| self.names.get(&t)).or_else(|| self.aliases.get(&t)).copied()
    }
}
