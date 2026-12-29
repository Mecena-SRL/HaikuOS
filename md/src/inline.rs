//! Testo in linea in tratti piatti: uno stile a bit per tratto, niente alberi.
//! I segni si aprono solo se più avanti c'è chi li chiude (altrimenti restano lettere).
use crate::*;

struct Out {
    v: Vec<Span>,
    buf: String,
    st: u16,
}

impl Out {
    fn flush(&mut self) {
        if !self.buf.is_empty() {
            let text = core::mem::take(&mut self.buf);
            match self.v.last_mut() {
                Some(l) if l.st == self.st && l.link.is_empty() => l.text.push_str(&text),
                _ => self.v.push(Span { text, st: self.st, link: String::new() }),
            }
        }
    }
    fn put(&mut self, text: &str, st: u16, link: &str) {
        self.flush();
        self.v.push(Span { text: String::from(text), st: self.st | st, link: String::from(link) });
    }
    fn flip(&mut self, bit: u16) {
        self.flush();
        self.st ^= bit;
    }
}

fn word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric())
}

/// Indirizzo nudo `https://…` (GFM): lunghezza in byte, senza la punteggiatura finale.
fn bare(s: &str) -> usize {
    if !(s.starts_with("https://") || s.starts_with("http://")) {
        return 0;
    }
    let n = s.find(|c: char| c.is_whitespace() || c == '<').unwrap_or(s.len());
    s[..n].trim_end_matches(['.', ',', ':', ';', ')', '!', '?', '"', '\'']).len()
}

/// Testo in linea → tratti.
pub fn inline(s: &str) -> Vec<Span> {
    let mut o = Out { v: Vec::new(), buf: String::new(), st: 0 };
    let mut i = 0;
    let prev = |i: usize| s[..i].chars().next_back();
    while i < s.len() {
        let r = &s[i..];
        let c = r.chars().next().unwrap();
        // Toggles: segno, bit. Chiude se è aperto, apre se più avanti c'è la chiusura.
        let mut done = false;
        for (m, bit) in [("**", BOLD), ("__", BOLD), ("~~", STRIKE), ("==", MARK), ("*", ITALIC), ("_", ITALIC)] {
            if !r.starts_with(m) {
                continue;
            }
            let after = r[m.len()..].chars().next();
            let under = m.starts_with('_');
            if o.st & bit != 0 {
                if !(under && word(after)) {
                    o.flip(bit);
                    i += m.len();
                    done = true;
                }
            } else if after.is_some_and(|a| !a.is_whitespace()) && !(under && word(prev(i))) && r[m.len()..].contains(m) {
                o.flip(bit);
                i += m.len();
                done = true;
            }
            break;
        }
        if done {
            continue;
        }
        match c {
            // Commento `%%…%%` e nome di blocco `^a1b2` in fondo alla riga (Obsidian): non si mostrano.
            '%' if r.starts_with("%%") => {
                if let Some(e) = r[2..].find("%%") {
                    i += e + 4;
                    continue;
                }
            }
            '^' if prev(i).is_some_and(|c| c == ' ') && r.len() > 1 && r[1..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') => {
                o.buf.truncate(o.buf.trim_end().len());
                break;
            }
            '\\' if r.len() > 1 && r[1..].starts_with(|c: char| c.is_ascii_punctuation()) => {
                let n = r[1..].chars().next().unwrap().len_utf8();
                o.buf.push_str(&r[1..1 + n]);
                i += 1 + n;
                continue;
            }
            '`' => {
                let n = r.bytes().take_while(|&b| b == b'`').count();
                if let Some(e) = r[n..].find(&r[..n]) {
                    let t = &r[n..n + e];
                    let t = if t.len() > 2 && t.starts_with(' ') && t.ends_with(' ') { &t[1..t.len() - 1] } else { t };
                    o.put(t, CODE, "");
                    i += 2 * n + e;
                    continue;
                }
            }
            '$' if !r[1..].starts_with([' ', '$']) && !word(prev(i)) => {
                if let Some(e) = r[1..].find('$').filter(|&e| e > 0 && !r[..1 + e].ends_with(' ')) {
                    o.put(&r[1..1 + e], MATH, "");
                    i += e + 2;
                    continue;
                }
            }
            '!' | '[' => {
                let img = c == '!';
                let r2 = if img { &r[1..] } else { r };
                if let Some(t) = r2.strip_prefix("[[") {
                    if let Some(e) = t.find("]]") {
                        let (dest, alias) = t[..e].split_once('|').unwrap_or((&t[..e], &t[..e]));
                        o.put(alias.trim(), if img { EMBED } else { WIKI }, dest.trim());
                        i += r.len() - r2.len() + e + 4;
                        continue;
                    }
                } else if let Some(t) = r2.strip_prefix('[') {
                    if let Some(e) = t.find("](") {
                        if let Some(f) = t[e + 2..].find(')') {
                            let url = t[e + 2..e + 2 + f].split_whitespace().next().unwrap_or("");
                            let url = url.trim_start_matches('<').trim_end_matches('>');
                            if img {
                                o.put(&t[..e], IMAGE, url);
                            } else {
                                // Il testo del collegamento può avere stili.
                                o.flush();
                                for mut sp in inline(&t[..e]) {
                                    sp.st |= o.st | LINK;
                                    sp.link = String::from(url);
                                    o.v.push(sp);
                                }
                            }
                            i += r.len() - r2.len() + e + f + 4;
                            continue;
                        }
                    }
                }
            }
            '<' if r.starts_with("<http") => {
                if let Some(e) = r.find('>') {
                    o.put(&r[1..e], LINK, &r[1..e]);
                    i += e + 1;
                    continue;
                }
            }
            'h' if !word(prev(i)) => {
                let n = bare(r);
                if n > 0 {
                    o.put(&r[..n], LINK, &r[..n]);
                    i += n;
                    continue;
                }
            }
            '#' if !word(prev(i)) && !matches!(prev(i), Some('#' | '&')) => {
                let n = r[1..].find(|c: char| !(c.is_alphanumeric() || "_-/".contains(c))).unwrap_or(r.len() - 1);
                let t = &r[1..1 + n];
                if t.chars().any(|c| !c.is_ascii_digit()) && !t.starts_with(['-', '/']) {
                    o.put(&r[..1 + n], TAG, t);
                    i += 1 + n;
                    continue;
                }
            }
            _ => {}
        }
        o.buf.push(c);
        i += c.len_utf8();
    }
    o.flush();
    o.v
}
