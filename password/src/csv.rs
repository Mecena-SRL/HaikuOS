//! Importa ed esporta CSV. Le colonne si riconoscono dal nome, così vanno bene i file di Chrome
//! (`name,url,username,password,note`), Firefox, Apple Password (`Title,URL,Username,Password,Notes,OTPAuth`),
//! Bitwarden (`login_uri,login_username,login_password,login_totp`), 1Password e KeePassXC.
use crate::vault::{Field, Item, Kind};
use crate::Rand;
use alloc::string::String;
use alloc::vec::Vec;

/// Righe del CSV (virgolette, `""` e a capo dentro le virgolette).
pub fn rows(s: &str) -> Vec<Vec<String>> {
    let (mut out, mut row, mut cell, mut q) = (Vec::new(), Vec::new(), String::new(), false);
    let mut it = s.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        match (q, c) {
            (true, '"') if it.peek() == Some(&'"') => {
                it.next();
                cell.push('"');
            }
            (_, '"') => q = !q,
            (false, ',') => row.push(core::mem::take(&mut cell)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(core::mem::take(&mut cell));
                out.push(core::mem::take(&mut row));
            }
            _ => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        out.push(row);
    }
    out.retain(|r| r.iter().any(|c| !c.is_empty()));
    out
}

/// Solo il nome del sito da un indirizzo: `https://www.poste.it/accedi` → `www.poste.it`.
pub fn host(url: &str) -> &str {
    let u = url.split_once("://").map_or(url, |x| x.1);
    let u = u.split(['/', '?', '#']).next().unwrap_or(u);
    let u = u.rsplit_once('@').map_or(u, |x| x.1);
    u.split(':').next().unwrap_or(u)
}

const COLS: &[(Field, &[&str])] = &[
    (Field::Title, &["title", "name"]),
    (Field::Site, &["url", "login_uri", "website", "web site", "uri"]),
    (Field::User, &["username", "login_username", "user", "login", "user name"]),
    (Field::Secret, &["password", "login_password"]),
    (Field::Notes, &["notes", "note", "extra", "comments"]),
    (Field::Totp, &["otpauth", "totp", "login_totp", "one-time password"]),
];

/// Voci dal CSV; `now` = ora in millisecondi; gli id nascono dalla casualità.
pub fn import(s: &str, now: u64, r: Rand) -> Vec<Item> {
    let mut rs = rows(s).into_iter();
    let Some(head) = rs.next() else { return Vec::new() };
    let head: Vec<String> = head.iter().map(|h| h.trim().to_ascii_lowercase()).collect();
    let col: Vec<(Field, usize)> = COLS
        .iter()
        .filter_map(|(f, names)| head.iter().position(|h| names.contains(&h.as_str())).map(|i| (*f, i)))
        .collect();
    let mut out = Vec::new();
    for row in rs {
        let mut fields = Vec::new();
        for (f, i) in &col {
            let v = row.get(*i).map(|v| v.trim()).unwrap_or("");
            let v = if *f == Field::Site { host(v) } else { v };
            if !v.is_empty() {
                fields.push((*f, v.as_bytes().to_vec()));
            }
        }
        if fields.is_empty() {
            continue;
        }
        let has = |f| fields.iter().any(|(k, _)| *k == f);
        let kind = if has(Field::Secret) || has(Field::Site) { Kind::Login } else { Kind::Note };
        let mut id = [0u8; 16];
        r(&mut id);
        out.push(Item { kind, id, when: now, fields });
    }
    out
}

/// Aggiunge le voci nuove saltando quelle già presenti (stesso sito, utente e password). Torna quante.
pub fn add_new(mine: &mut Vec<Item>, new: Vec<Item>) -> usize {
    // Senza segreto (note, codici) conta anche il titolo: due note non sono la stessa.
    let key = |i: &Item| {
        let g = |f| i.get(f).map(Vec::from);
        (g(Field::Site), g(Field::User), g(Field::Secret), i.get(Field::Secret).is_none().then(|| (g(Field::Title), g(Field::Notes))))
    };
    let mut n = 0;
    for it in new {
        if !mine.iter().any(|m| m.kind != Kind::Gone && key(m) == key(&it)) {
            mine.push(it);
            n += 1;
        }
    }
    n
}

fn cell(o: &mut String, v: Option<&[u8]>) {
    let v = v.map(String::from_utf8_lossy).unwrap_or_default();
    if v.contains([',', '"', '\n']) {
        o.push('"');
        o.push_str(&v.replace('"', "\"\""));
        o.push('"');
    } else {
        o.push_str(&v);
    }
}

/// CSV in chiaro con le colonne di Apple Password (le legge anche Chrome, Bitwarden e 1Password).
pub fn export(items: &[Item]) -> String {
    let mut o = String::from("Title,URL,Username,Password,Notes,OTPAuth\n");
    for it in items.iter().filter(|i| matches!(i.kind, Kind::Login | Kind::Note)) {
        for (n, f) in [Field::Title, Field::Site, Field::User, Field::Secret, Field::Notes, Field::Totp].into_iter().enumerate() {
            if n > 0 {
                o.push(',');
            }
            if f == Field::Site {
                o += it.get(f).map_or("", |_| "https://");
            }
            cell(&mut o, it.get(f));
        }
        o.push('\n');
    }
    o
}
