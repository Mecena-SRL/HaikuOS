//! Proprietà in testata, il sottoinsieme di YAML che usano Obsidian, Bear e Logseq:
//! `chiave: valore`, liste `[a, b]` o a righe `- a`. Il file resta leggibile da tutti.
use alloc::{string::String, vec::Vec};
use core::cmp::Ordering;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Text(String),
    Num(f64),
    Bool(bool),
    /// Data `AAAA-MM-GG` come AAAAMMGG (si ordina da sola).
    Date(u32),
    List(Vec<String>),
}

fn unquote(s: &str) -> &str {
    let s = s.trim();
    for q in ['"', '\''] {
        if s.len() >= 2 && s.starts_with(q) && s.ends_with(q) {
            return &s[1..s.len() - 1];
        }
    }
    s
}

/// `AAAA-MM-GG` → AAAAMMGG.
pub fn date(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let n = |r: core::ops::Range<usize>| s.get(r)?.parse::<u32>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some(y * 10000 + m * 100 + d)
}

impl Val {
    /// Un valore scritto a mano: numero, sì/no, data, lista o testo.
    pub fn read(s: &str) -> Val {
        let s = s.trim();
        if let Some(l) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            return Val::List(l.split(',').map(|x| String::from(unquote(x))).filter(|x| !x.is_empty()).collect());
        }
        let u = unquote(s);
        if u.len() == s.len() {
            match s {
                "true" | "sì" | "si" | "yes" => return Val::Bool(true),
                "false" | "no" => return Val::Bool(false),
                _ => {}
            }
            if let Ok(n) = s.parse::<f64>() {
                return Val::Num(n);
            }
        }
        match date(u) {
            Some(d) => Val::Date(d),
            None => Val::Text(String::from(u)),
        }
    }
    /// Come si mostra (e si confronta come testo).
    pub fn show(&self) -> String {
        use alloc::format;
        match self {
            Val::Text(t) => t.clone(),
            Val::Num(n) if *n == (*n as i64) as f64 => format!("{}", *n as i64),
            Val::Num(n) => format!("{n}"),
            Val::Bool(b) => String::from(if *b { "sì" } else { "no" }),
            Val::Date(d) => format!("{:04}-{:02}-{:02}", d / 10000, d / 100 % 100, d % 100),
            Val::List(l) => l.join(", "),
        }
    }
    /// Ordine per le viste: numeri e date per valore, il resto come testo senza maiuscole.
    pub fn order(&self, o: &Val) -> Ordering {
        match (self, o) {
            (Val::Num(a), Val::Num(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
            (Val::Date(a), Val::Date(b)) => a.cmp(b),
            _ => self.show().to_lowercase().cmp(&o.show().to_lowercase()),
        }
    }
}

/// Testata: (proprietà, righe da saltare).
pub fn front(ls: &[&str]) -> (Vec<(String, Val)>, usize) {
    let mut v: Vec<(String, Val)> = Vec::new();
    if ls.first().map(|l| l.trim_end()) != Some("---") {
        return (v, 0);
    }
    let Some(end) = ls.iter().skip(1).position(|l| l.trim_end() == "---" || l.trim_end() == "...") else {
        return (v, 0);
    };
    for l in &ls[1..end + 1] {
        let t = l.trim();
        if let Some(r) = t.strip_prefix("- ") {
            // `chiave:` seguita da righe `- voce`.
            if let Some(last) = v.last_mut() {
                if last.1 == Val::Text(String::new()) {
                    last.1 = Val::List(Vec::new());
                }
                if let Val::List(list) = &mut last.1 {
                    list.push(String::from(unquote(r)));
                }
            }
            continue;
        }
        if let Some((k, x)) = t.split_once(':') {
            if !k.is_empty() && !l.starts_with([' ', '\t']) {
                let x = x.trim();
                let val = if x.is_empty() { Val::Text(String::new()) } else { Val::read(x) };
                v.push((String::from(unquote(k)), val));
            }
        }
    }
    (v, end + 2)
}

/// Scrive la testata (per l'editor di proprietà): torna il sorgente nuovo con `k` impostata.
pub fn set(src: &str, k: &str, val: &str) -> String {
    let line = alloc::format!("{k}: {val}\n");
    let ls: Vec<&str> = src.lines().collect();
    let (_, skip) = front(&ls);
    if skip == 0 {
        return alloc::format!("---\n{line}---\n{src}");
    }
    let mut out = String::new();
    let mut done = false;
    let mut in_list = false;
    for (i, l) in src.split_inclusive('\n').enumerate() {
        let inside = i > 0 && i + 1 < skip;
        if inside && in_list && l.trim_start().starts_with("- ") {
            continue;
        }
        in_list = false;
        if inside && l.split_once(':').map(|(a, _)| unquote(a.trim()) == k).unwrap_or(false) {
            out.push_str(&line);
            done = true;
            in_list = true;
            continue;
        }
        if i + 1 == skip && !done {
            out.push_str(&line);
        }
        out.push_str(l);
    }
    out
}
