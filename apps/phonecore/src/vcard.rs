//! Biglietti da visita vCard: la rubrica intera in un testo e ritorno. Si scrive la 3.0
//! (RFC 2426), che leggono GNOME, KDE, Android e iOS; si legge anche la 4.0 (RFC 6350).
//! Preferiti come categoria «Preferiti»; compleanno senza anno come `--mmgg`.
use crate::contacts::{valid_address, Book, Contact, MAX_FIELDS};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// `\`, `,`, `;` e gli a capo protetti.
fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '\\' | ',' | ';' => {
                o.push('\\');
                o.push(c);
            }
            '\n' => o.push_str("\\n"),
            '\r' => {}
            _ => o.push(c),
        }
    }
    o
}

/// Le parti di un valore divise dai `;` non protetti, già sprotette.
fn parts(s: &str) -> Vec<String> {
    let (mut v, mut cur, mut it) = (Vec::new(), String::new(), s.chars());
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n' | 'N') => cur.push('\n'),
                Some(x) => cur.push(x),
                None => {}
            },
            ';' => v.push(core::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    v.push(cur);
    v
}

/// Le parti non vuote unite da «, » (ORG, ADR).
fn joined(s: &str) -> String {
    parts(s).iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
}

/// `aaaa-mm-gg`, `aaaammgg`, `--mm-gg` o `--mmgg` (l'ora dopo «T» non conta) → `aaaammgg`.
pub fn parse_bday(s: &str) -> u32 {
    let d: String = s.split('T').next().unwrap_or("").chars().filter(char::is_ascii_digit).collect();
    let n: u32 = d.parse().unwrap_or(0);
    let v = match (s.trim().starts_with("--"), d.len()) {
        (true, 4) => n,
        (false, 8) => n,
        _ => return 0,
    };
    let (m, g) = (v / 100 % 100, v % 100);
    if (1..=12).contains(&m) && (1..=31).contains(&g) {
        v
    } else {
        0
    }
}

impl Book {
    /// Tutta la rubrica in vCard 3.0, un biglietto per contatto.
    pub fn to_vcard(&self) -> String {
        let mut o = String::new();
        let mut put = |k: &str, v: &str| {
            if !v.is_empty() {
                o.push_str(&format!("{k}:{v}\r\n"));
            }
        };
        for c in self.all() {
            put("BEGIN", "VCARD");
            put("VERSION", "3.0");
            put("FN", &esc(&c.name));
            // N: cognome;nome (l'ultima parola è il cognome).
            let (given, family) = c.name.trim().rsplit_once(' ').unwrap_or(("", c.name.trim()));
            put("N", &format!("{};{};;;", esc(family), esc(given.trim())));
            put("ORG", &esc(&c.org));
            c.phones.iter().for_each(|p| put("TEL", p));
            c.emails.iter().for_each(|e| put("EMAIL", e));
            if !c.addr.is_empty() {
                put("ADR", &format!(";;{};;;;", esc(&c.addr)));
            }
            if c.bday != 0 {
                let (y, md) = (c.bday / 10000, c.bday % 10000);
                put("BDAY", &if y == 0 { format!("--{md:04}") } else { format!("{y:04}-{:02}-{:02}", md / 100, md % 100) });
            }
            put("URL", &esc(&c.web));
            put("NOTE", &esc(&c.note));
            let cats: Vec<String> = c.fav.then(|| "Preferiti".into()).into_iter().chain(c.groups.iter().map(|g| esc(g))).collect();
            put("CATEGORIES", &cats.join(","));
            put("END", "VCARD");
        }
        o
    }

    /// Aggiunge i biglietti di un testo vCard: (aggiunti, già presenti). Un contatto col nome di
    /// uno che c'era già prima non si raddoppia (due omonimi nello stesso testo restano due); senza nome prende quello dell'azienda.
    pub fn read_vcard(&mut self, s: &str) -> (usize, usize) {
        // Righe piegate: quelle che cominciano con uno spazio continuano la precedente.
        let mut lines: Vec<String> = Vec::new();
        for l in s.split('\n') {
            let l = l.strip_suffix('\r').unwrap_or(l);
            match (l.strip_prefix([' ', '\t']), lines.last_mut()) {
                (Some(rest), Some(last)) => last.push_str(rest),
                _ => lines.push(l.into()),
            }
        }
        let (mut c, mut n, prima) = (None::<Contact>, (0, 0), self.len());
        for l in &lines {
            let Some((key, val)) = l.split_once(':') else { continue };
            let name = key.split(';').next().unwrap_or("");
            // Gruppi come «item1.TEL».
            let name = name.rsplit('.').next().unwrap_or(name).to_ascii_uppercase();
            if name == "BEGIN" && val.trim().eq_ignore_ascii_case("VCARD") {
                c = Some(Contact::default());
                continue;
            }
            let Some(x) = c.as_mut() else { continue };
            match name.as_str() {
                "END" => {
                    let mut x = c.take().unwrap_or_default();
                    x.name = x.name.trim().into();
                    if x.name.is_empty() {
                        x.name = x.org.clone();
                    }
                    let had = self.all()[..prima].iter().any(|o| o.name.to_lowercase() == x.name.to_lowercase());
                    match had {
                        true => n.1 += 1,
                        false => n.0 += self.put(x).is_ok() as usize,
                    }
                }
                "FN" => x.name = parts(val).join(";"),
                "N" if x.name.is_empty() => {
                    let p = parts(val);
                    x.name = format!("{} {}", p.get(1).map_or("", |s| s.trim()), p[0].trim()).trim().into();
                }
                "TEL" => {
                    let t: String = val.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
                    if x.phones.len() < MAX_FIELDS && t.len() >= 3 && t.len() <= 20 && !t[1..].contains('+') {
                        x.phones.push(t);
                    }
                }
                "EMAIL" if x.emails.len() < MAX_FIELDS && valid_address(val.trim()) => x.emails.push(val.trim().into()),
                "ORG" => x.org = joined(val),
                "ADR" => x.addr = joined(val),
                "BDAY" => x.bday = parse_bday(val),
                "URL" => x.web = parts(val).join(";"),
                "NOTE" => x.note = parts(val).join(";"),
                "CATEGORIES" => {
                    for t in val.split(',').map(|t| t.trim()).filter(|t| !t.is_empty()) {
                        match t.to_lowercase().as_str() {
                            "preferiti" | "favorites" | "starred in android" => x.fav = true,
                            _ if x.groups.len() < MAX_FIELDS && !x.groups.iter().any(|g| g == t) => x.groups.push(t.into()),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        n
    }
}
