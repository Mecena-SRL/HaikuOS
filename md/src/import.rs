//! Note da altre app. Obsidian scrive già `.md` e `.canvas` come i nostri: basta copiarli. Notion
//! esporta Markdown e CSV con un codice di 32 cifre esadecimali nei nomi e collegamenti `[x](Pagina%20…md)`:
//! qui si tolgono i codici, i collegamenti diventano `[[Pagina]]`, le proprietà in testa vanno in testata e
//! ogni CSV (una base dati) diventa una nota con la vista più una nota per riga.
use alloc::{format, string::String, vec::Vec};

/// Nome senza il codice di Notion: «Idee 0a1b…(32).md» → «Idee.md» (anche per le cartelle).
pub fn clean_name(n: &str) -> String {
    let (base, ext) = match n.rfind('.') {
        Some(i) if i > 0 && !n[i..].contains(' ') => (&n[..i], &n[i..]),
        _ => (n, ""),
    };
    let b = base.as_bytes();
    let hex = b.len() > 33 && b[b.len() - 33] == b' ' && b[b.len() - 32..].iter().all(u8::is_ascii_hexdigit);
    format!("{}{ext}", if hex { &base[..base.len() - 33] } else { base })
}

/// L'archivio viene da Notion? (almeno un nome col codice)
pub fn is_notion(names: &[&str]) -> bool {
    names.iter().any(|p| p.split('/').any(|c| clean_name(c).len() != c.len()))
}

pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let h = |c: u8| (c as char).to_digit(16);
        match (b[i], b.get(i + 1).and_then(|&c| h(c)), b.get(i + 2).and_then(|&c| h(c))) {
            (b'%', Some(x), Some(y)) => {
                o.push((x * 16 + y) as u8);
                i += 3;
            }
            (c, ..) => {
                o.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(o).unwrap_or_else(|_| String::from(s))
}

/// Pagina di Notion → nota: collegamenti interni come `[[…]]`, righe «Chiave: valore» sotto il titolo in testata.
pub fn notion(src: &str) -> String {
    let mut out = String::new();
    let mut rest = src;
    // Collegamenti `[testo](qualcosa.md|.csv)` senza `://`; le immagini `![…](…)` restano.
    while let Some(i) = rest.find("](") {
        let Some(j) = rest[i..].find(')').map(|j| i + j) else { break };
        let open = rest[..i].rfind('[');
        let target = &rest[i + 2..j];
        let inner = target.ends_with(".md") || target.ends_with(".csv");
        match open {
            Some(a) if inner && !target.contains("://") && !rest[..a].ends_with('!') => {
                let text = &rest[a + 1..i];
                let path = unescape(target);
                let file = path.rsplit('/').next().unwrap_or(&path);
                let name = clean_name(file);
                let name = name.trim_end_matches(".md").trim_end_matches(".csv");
                out.push_str(&rest[..a]);
                if name == text {
                    out.push_str(&format!("[[{name}]]"));
                } else {
                    out.push_str(&format!("[[{name}|{text}]]"));
                }
            }
            _ => out.push_str(&rest[..j + 1]),
        }
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    // `# Titolo`, riga vuota, poi «Chiave: valore» fino alla riga vuota (le proprietà delle basi di Notion).
    let ls: Vec<&str> = out.lines().collect();
    if ls.first().is_some_and(|l| l.starts_with("# ")) && ls.get(1) == Some(&"") {
        let n = ls[2..].iter().take_while(|l| prop(l).is_some()).count();
        if n > 0 && ls.get(2 + n).is_none_or(|l| l.is_empty()) {
            let mut s = String::from("---\n");
            for l in &ls[2..2 + n] {
                let (k, v) = prop(l).unwrap();
                s.push_str(&format!("{k}: {v}\n"));
            }
            s.push_str("---\n");
            s.push_str(ls[0]);
            s.push('\n');
            for l in &ls[2 + n..] {
                s.push_str(l);
                s.push('\n');
            }
            return s;
        }
    }
    out
}

fn prop(l: &str) -> Option<(&str, &str)> {
    let (k, v) = l.split_once(": ")?;
    (!k.is_empty() && k.len() <= 40 && !k.starts_with(['#', '-', '*', '>', ' ']) && !k.contains(['[', '`'])).then(|| (k, v.trim()))
}

/// Righe di un CSV (virgolette, `""`, a capo dentro le virgolette; via il BOM).
pub fn csv(s: &str) -> Vec<Vec<String>> {
    let s = s.trim_start_matches('\u{feff}');
    let (mut rows, mut row, mut cell, mut q) = (Vec::new(), Vec::new(), String::new(), false);
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match (c, q) {
            ('"', true) if it.peek() == Some(&'"') => {
                cell.push('"');
                it.next();
            }
            ('"', _) => q = !q,
            (',', false) => row.push(core::mem::take(&mut cell)),
            ('\r', false) => {}
            ('\n', false) => {
                row.push(core::mem::take(&mut cell));
                rows.push(core::mem::take(&mut row));
            }
            _ => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.retain(|r: &Vec<String>| r.iter().any(|c| !c.is_empty()));
    rows
}

/// Base dati in CSV `name` → (nota con la vista, note delle righe). La prima colonna è il nome; ogni
/// riga porta `database: name` per farsi trovare dalla vista.
pub fn table(name: &str, src: &str) -> (String, Vec<(String, String)>) {
    let rows = csv(src);
    let head = rows.first().cloned().unwrap_or_default();
    let keys: Vec<String> = head.iter().map(|k| String::from(k.trim().trim_matches(':'))).collect();
    let mut notes = Vec::new();
    for r in rows.iter().skip(1) {
        let Some(title) = r.first().map(|t| t.trim()).filter(|t| !t.is_empty()) else { continue };
        let mut s = format!("---\ndatabase: {name}\n");
        for (k, v) in keys.iter().zip(r).skip(1) {
            let v = v.replace('\n', " ");
            if !k.is_empty() && !v.trim().is_empty() {
                s.push_str(&format!("{k}: {}\n", v.trim()));
            }
        }
        s.push_str(&format!("---\n# {title}\n"));
        notes.push((clean_name(title), s));
    }
    let show = keys.iter().skip(1).filter(|k| !k.is_empty()).map(String::as_str).collect::<Vec<_>>().join(", ");
    let view = format!("# {name}\n\nImportata da Notion.\n\n```view\nwhere: database = {name}\nshow: {show}\nas: table\n```\n");
    (view, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn da_notion() {
        assert_eq!(clean_name("Idee per Alba 0123456789abcdef0123456789abcdef.md"), "Idee per Alba.md");
        assert_eq!(clean_name("Progetti 0123456789abcdef0123456789abcdef"), "Progetti");
        assert_eq!(clean_name("Nota.md"), "Nota.md");
        assert!(is_notion(&["Lavoro 0123456789abcdef0123456789abcdef/Nota.md"]));
        assert!(!is_notion(&["Vault/Nota.md"]));
        let p = "# Sito\n\nStato: In corso\nBudget: 1200\n\nVedi [Piano](Lavoro%200123456789abcdef0123456789abcdef/Piano%20del%20sito%200123456789abcdef0123456789abcdef.md), [web](https://a.it/b.md) e ![x](img.png).\n";
        let n = notion(p);
        assert!(n.starts_with("---\nStato: In corso\nBudget: 1200\n---\n# Sito\n"), "{n}");
        assert!(n.contains("[[Piano del sito|Piano]]") && n.contains("[web](https://a.it/b.md)") && n.contains("![x](img.png)"), "{n}");
        let (view, rows) = table("Progetti", "\u{feff}Name,Stato,Tag\r\nSito,In corso,\"web, lavoro\"\r\n\"Mostra \"\"Alba\"\"\",Fatto,\n");
        assert!(view.contains("where: database = Progetti") && view.contains("show: Stato, Tag"), "{view}");
        assert_eq!(rows.len(), 2);
        assert!(rows[0].1.contains("Tag: web, lavoro") && rows[1].0 == "Mostra \"Alba\"", "{rows:?}");
        let mut v = crate::vault::Vault::default();
        for (p, t) in &rows {
            v.add(p, t);
        }
        v.add("Progetti", &view);
        let src = view.split("```view\n").nth(1).unwrap().split("```").next().unwrap();
        assert_eq!(crate::vault::View::parse(src).run(&v)[0].1.len(), 2);
    }
}
