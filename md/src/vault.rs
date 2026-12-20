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
//! ```
use crate::{parse, Note, Val};
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::cmp::Ordering;

pub struct Entry {
    /// Percorso senza `.md`, con le cartelle (`Lavoro/Progetto A`).
    pub path: String,
    pub note: Note,
}

impl Entry {
    /// Nome mostrato: l'ultima parte del percorso.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
    /// Campo per le viste: proprietà, oppure `name`, `folder`, `tags`, `links`, `tasks`.
    pub fn field(&self, k: &str) -> Option<Val> {
        Some(match k {
            "name" | "nome" | "file" => Val::Text(String::from(self.name())),
            "folder" => Val::Text(String::from(self.path.rsplit_once('/').map(|p| p.0).unwrap_or(""))),
            "tags" => Val::List(self.note.tags()),
            "links" => Val::List(self.note.links()),
            "tasks" => {
                let t = self.note.tasks();
                Val::Num(t.iter().filter(|x| !x.1).count() as f64)
            }
            _ => return self.note.get(k).cloned(),
        })
    }
}

#[derive(Default)]
pub struct Vault {
    pub notes: Vec<Entry>,
}

impl Vault {
    pub fn add(&mut self, path: &str, src: &str) {
        let path = String::from(path.trim_end_matches(".md"));
        let note = parse(src);
        match self.notes.iter_mut().find(|e| e.path == path) {
            Some(e) => e.note = note,
            None => self.notes.push(Entry { path, note }),
        }
    }
    /// Nota a cui porta `[[t]]`: percorso intero o solo nome, senza badare a maiuscole; poi gli alias.
    pub fn resolve(&self, t: &str) -> Option<usize> {
        let t = t.split('#').next()?.trim().trim_end_matches(".md");
        let eq = |a: &str| a.eq_ignore_ascii_case(t);
        self.notes.iter().position(|e| eq(&e.path))
            .or_else(|| self.notes.iter().position(|e| eq(e.name())))
            .or_else(|| self.notes.iter().position(|e| match e.note.get("aliases") {
                Some(Val::List(l)) => l.iter().any(|a| eq(a)),
                Some(Val::Text(a)) => eq(a),
                _ => false,
            }))
    }
    /// Archi del grafo (da, a), senza doppioni; i collegamenti a note che non esistono restano fuori.
    pub fn edges(&self) -> Vec<(usize, usize)> {
        let mut v = Vec::new();
        for (i, e) in self.notes.iter().enumerate() {
            for l in e.note.links() {
                if let Some(j) = self.resolve(&l) {
                    if j != i && !v.contains(&(i, j)) {
                        v.push((i, j));
                    }
                }
            }
        }
        v
    }
    /// Chi porta alla nota `i`.
    pub fn backlinks(&self, i: usize) -> Vec<usize> {
        self.edges().into_iter().filter(|e| e.1 == i).map(|e| e.0).collect()
    }
    /// Collegamenti a note che non ci sono ancora (si creano con un clic).
    pub fn missing(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for e in &self.notes {
            for l in e.note.links() {
                if self.resolve(&l).is_none() && !v.iter().any(|x| x.eq_ignore_ascii_case(&l)) {
                    v.push(l);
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
            for t in e.note.tags() {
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
            let name = e.name().to_lowercase();
            let body: String = e.note.blocks.iter().map(|b| b.text().to_lowercase() + " ").collect();
            if words.iter().all(|w| name.contains(w.as_str()) || body.contains(w.as_str())) {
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
                "as" => v.layout = match x {
                    "board" => Layout::Board,
                    "calendar" => Layout::Calendar,
                    "list" => Layout::List,
                    "gallery" => Layout::Gallery,
                    _ => Layout::Table,
                },
                _ => {}
            }
        }
        v
    }

    fn keep(&self, e: &Entry) -> bool {
        let f = self.from.as_str();
        let from = if let Some(t) = f.strip_prefix('#') {
            let t = t.to_lowercase();
            e.note.tags().iter().any(|x| *x == t || x.starts_with(&(t.clone() + "/")))
        } else {
            f.is_empty() || e.path.starts_with(f.trim_end_matches('/')) && e.path[f.trim_end_matches('/').len()..].starts_with('/')
        };
        from && self.cond.iter().all(|c| {
            let v = e.field(&c.key);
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

    /// Esegue la vista: gruppi (uno solo, senza nome, se non si raggruppa) con le note in ordine.
    pub fn run(&self, vault: &Vault) -> Vec<(String, Vec<usize>)> {
        let mut rows: Vec<usize> = (0..vault.notes.len()).filter(|&i| self.keep(&vault.notes[i])).collect();
        rows.sort_by(|&a, &b| {
            for (k, desc) in &self.sort {
                let (x, y) = (vault.notes[a].field(k), vault.notes[b].field(k));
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
            let k = vault.notes[i].field(&self.group).map(|v| v.show()).unwrap_or_default();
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
