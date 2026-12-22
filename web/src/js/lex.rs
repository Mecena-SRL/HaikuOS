//! Lessico di JavaScript: numeri, stringhe, template, identificatori e punteggiatura.
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq)]
pub enum T {
    Num(f64),
    Str(String),
    /// Template: pezzi di testo e sorgenti delle espressioni `${…}`.
    Tpl(Vec<String>, Vec<String>, Vec<String>),
    Id(String),
    /// Letterale di espressione regolare: modello e opzioni.
    Re(String, String),
    P(&'static str),
    Eof,
}

#[derive(Clone, Debug)]
pub struct Tok {
    pub t: T,
    /// Preceduto da un a capo (serve all'inserimento automatico del `;`).
    pub nl: bool,
}

const PUNCT: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=",
    "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "**", "{", "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%", "&", "|", "^", "!", "~", "?", ":",
    "=", ".",
];

/// Da dopo `${` a dopo la `}` che la chiude, saltando stringhe e template annidati.
fn skip_braces(c: &[char], mut i: usize) -> Result<usize, String> {
    let mut depth = 1;
    while depth > 0 {
        let x = *c.get(i).ok_or("${ non chiuso")?;
        i += 1;
        match x {
            '{' => depth += 1,
            '}' => depth -= 1,
            '"' | '\'' => {
                while let Some(&y) = c.get(i) {
                    i += 1;
                    if y == '\\' {
                        i += 1;
                    } else if y == x || y == '\n' {
                        break;
                    }
                }
            }
            '/' if c.get(i) == Some(&'/') => i = c[i..].iter().position(|&y| y == '\n').map_or(c.len(), |k| i + k),
            '/' if c.get(i) == Some(&'*') => i = (i + 1..c.len()).find(|&k| c[k - 1] == '*' && c[k] == '/' && k > i + 1).map_or(c.len(), |k| k + 1),
            // regex: dopo un operatore o all'inizio (`${s.replace(/"/g, …)}`); le classi possono avere `/`
            '/' if c[..i - 1].iter().rev().find(|y| !y.is_whitespace()).is_none_or(|y| "(,=:[!&|?{};+-*%<>~^".contains(*y)) => {
                let mut class = false;
                while let Some(&y) = c.get(i) {
                    i += 1;
                    match y {
                        '\\' => i += 1,
                        '[' => class = true,
                        ']' => class = false,
                        '/' if !class => break,
                        '\n' => break,
                        _ => {}
                    }
                }
            }
            '`' => {
                while let Some(&y) = c.get(i) {
                    i += 1;
                    if y == '\\' {
                        i += 1;
                    } else if y == '`' {
                        break;
                    } else if y == '$' && c.get(i) == Some(&'{') {
                        i = skip_braces(c, i + 1)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(i)
}

fn escape(c: &[char], i: &mut usize, out: &mut String) -> Result<(), String> {
    let e = *c.get(*i).ok_or("sequenza di escape incompleta")?;
    *i += 1;
    let hex = |c: &[char], i: &mut usize, n: usize| -> Result<u32, String> {
        let s: String = c.get(*i..*i + n).ok_or("escape \\x/\\u incompleto")?.iter().collect();
        *i += n;
        u32::from_str_radix(&s, 16).map_err(|_| "escape non valido".to_string())
    };
    match e {
        'n' => out.push('\n'),
        't' => out.push('\t'),
        'r' => out.push('\r'),
        'b' => out.push('\u{8}'),
        'f' => out.push('\u{c}'),
        'v' => out.push('\u{b}'),
        '0' => out.push('\0'),
        'x' => out.push(char::from_u32(hex(c, i, 2)?).unwrap_or('\u{fffd}')),
        'u' => {
            let v = if c.get(*i) == Some(&'{') {
                let end = c[*i..].iter().position(|&x| x == '}').ok_or("\\u{ non chiuso")?;
                let s: String = c[*i + 1..*i + end].iter().collect();
                *i += end + 1;
                u32::from_str_radix(&s, 16).map_err(|_| "escape non valido".to_string())?
            } else {
                hex(c, i, 4)?
            };
            let mut v = v;
            if (0xD800..0xDC00).contains(&v) && c.get(*i) == Some(&'\\') && c.get(*i + 1) == Some(&'u') {
                let save = *i;
                *i += 2;
                match hex(c, i, 4) {
                    Ok(lo) if (0xDC00..0xE000).contains(&lo) => v = 0x10000 + ((v - 0xD800) << 10) + (lo - 0xDC00),
                    _ => *i = save,
                }
            }
            out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
        }
        '\n' => {}
        other => out.push(other),
    }
    Ok(())
}

/// Dopo questo simbolo una `/` apre un'espressione regolare (e non è una divisione).
fn regex_allowed(prev: Option<&T>) -> bool {
    match prev {
        None => true,
        Some(T::Num(_) | T::Str(_) | T::Tpl(..) | T::Re(..)) => false,
        Some(T::Id(k)) => matches!(k.as_str(), "return" | "typeof" | "instanceof" | "in" | "of" | "new" | "delete" | "void" | "throw" | "case" | "do" | "else" | "yield" | "await"),
        Some(T::P(p)) => !matches!(*p, ")" | "]" | "}"),
        Some(T::Eof) => true,
    }
}

pub fn lex(src: &str) -> Result<Vec<Tok>, String> {
    lex_da(src, &mut |_| {})
}

/// Come `lex`; di ogni parola dice prima da che lettera comincia.
pub fn lex_da(src: &str, da: &mut dyn FnMut(usize)) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = src.chars().collect();
    let mut i = 0;
    // riga `#!` iniziale (hashbang)
    if c.starts_with(&['#', '!']) {
        while i < c.len() && c[i] != '\n' {
            i += 1;
        }
    }
    let mut nl = false;
    let mut out = Vec::new();
    while i < c.len() {
        let ch = c[i];
        if ch == '\n' || ch == '\u{2028}' || ch == '\u{2029}' {
            nl = true;
            i += 1;
        } else if ch.is_whitespace() || ch == '\u{feff}' {
            i += 1;
        } else if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < c.len() && !(c[i] == '*' && c[i + 1] == '/') {
                nl |= c[i] == '\n';
                i += 1;
            }
            i += 2;
        } else {
            da(i);
            let t = if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
                let s = i;
                if ch == '0' && matches!(c.get(i + 1), Some('x' | 'X' | 'b' | 'B' | 'o' | 'O')) {
                    let radix = match c[i + 1] {
                        'x' | 'X' => 16,
                        'b' | 'B' => 2,
                        _ => 8,
                    };
                    i += 2;
                    let d: String = c[i..].iter().take_while(|x| x.is_digit(radix) || **x == '_').filter(|x| **x != '_').collect();
                    i += c[i..].iter().take_while(|x| x.is_digit(radix) || **x == '_').count();
                    T::Num(u64::from_str_radix(&d, radix).map_err(|_| "numero non valido".to_string())? as f64)
                } else {
                    while i < c.len() && (c[i].is_ascii_digit() || c[i] == '_') {
                        i += 1;
                    }
                    if c.get(i) == Some(&'.') {
                        i += 1;
                        while i < c.len() && (c[i].is_ascii_digit() || c[i] == '_') {
                            i += 1;
                        }
                    }
                    if matches!(c.get(i), Some('e' | 'E')) {
                        let mut j = i + 1;
                        if matches!(c.get(j), Some('+' | '-')) {
                            j += 1;
                        }
                        if c.get(j).is_some_and(|d| d.is_ascii_digit()) {
                            i = j;
                            while i < c.len() && c[i].is_ascii_digit() {
                                i += 1;
                            }
                        }
                    }
                    let txt: String = c[s..i].iter().filter(|x| **x != '_').collect();
                    T::Num(txt.parse::<f64>().map_err(|_| alloc::format!("numero non valido: {txt}"))?)
                }
            } else if ch.is_alphabetic() || matches!(ch, '_' | '$' | '\\' | '\u{2118}' | '\u{212e}' | '\u{309b}' | '\u{309c}') || (ch == '#' && c.get(i + 1).is_some_and(|d| d.is_alphabetic() || matches!(*d, '_' | '$' | '\\'))) {
                let mut name = String::new();
                if ch == '#' {
                    name.push('#');
                    i += 1;
                }
                while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | '$' | '\u{200c}' | '\u{200d}' | '\\' | '\u{2118}' | '\u{212e}' | '\u{309b}' | '\u{309c}' | '\u{b7}')) {
                    if c[i] == '\\' {
                        if c.get(i + 1) != Some(&'u') {
                            return Err("escape non valido".to_string());
                        }
                        i += 1;
                        escape(&c, &mut i, &mut name)?;
                    } else {
                        name.push(c[i]);
                        i += 1;
                    }
                }
                T::Id(name)
            } else if ch == '"' || ch == '\'' {
                i += 1;
                let mut s = String::new();
                loop {
                    let x = *c.get(i).ok_or("stringa non chiusa")?;
                    i += 1;
                    if x == ch {
                        break;
                    }
                    if x == '\\' {
                        escape(&c, &mut i, &mut s)?;
                    } else {
                        s.push(x);
                    }
                }
                T::Str(s)
            } else if ch == '`' {
                i += 1;
                let (mut parts, mut exprs, mut cur) = (Vec::new(), Vec::new(), String::new());
                let (mut raws, mut raw) = (Vec::new(), String::new());
                loop {
                    let x = *c.get(i).ok_or("template non chiuso")?;
                    i += 1;
                    if x == '`' {
                        break;
                    }
                    if x == '\\' {
                        let st = i - 1;
                        let mut tmp = String::new();
                        if escape(&c, &mut i, &mut tmp).is_err() {
                            // escape non valido: nei template con tag vale il testo grezzo
                            i = st + 2;
                            tmp = c[st + 1..i].iter().collect();
                        }
                        cur.push_str(&tmp);
                        raw.extend(c[st..i].iter());
                    } else if x == '$' && c.get(i) == Some(&'{') {
                        i += 1;
                        let s = i;
                        i = skip_braces(&c, i)?;
                        exprs.push(c[s..i - 1].iter().collect());
                        parts.push(core::mem::take(&mut cur));
                        raws.push(core::mem::take(&mut raw));
                    } else {
                        cur.push(x);
                        raw.push(x);
                    }
                }
                parts.push(cur);
                raws.push(raw);
                T::Tpl(parts, exprs, raws)
            } else if ch == '/' && regex_allowed(out.last().map(|t: &Tok| &t.t)) {
                i += 1;
                let s = i;
                let mut in_class = false;
                loop {
                    let x = *c.get(i).ok_or("espressione regolare non chiusa")?;
                    if x == '\\' {
                        i += 2;
                        continue;
                    }
                    if x == '\n' {
                        return Err("espressione regolare non chiusa".to_string());
                    }
                    if x == '[' {
                        in_class = true;
                    } else if x == ']' {
                        in_class = false;
                    } else if x == '/' && !in_class {
                        break;
                    }
                    i += 1;
                }
                let pat: String = c[s..i].iter().collect();
                i += 1;
                let fs = i;
                while i < c.len() && c[i].is_ascii_alphabetic() {
                    i += 1;
                }
                T::Re(pat, c[fs..i].iter().collect())
            } else {
                let rest: String = c[i..(i + 4).min(c.len())].iter().collect();
                let p = PUNCT.iter().find(|p| rest.starts_with(**p)).ok_or_else(|| alloc::format!("carattere inatteso: {ch}"))?;
                i += p.len();
                T::P(p)
            };
            out.push(Tok { t, nl });
            nl = false;
        }
    }
    da(c.len());
    out.push(Tok { t: T::Eof, nl });
    Ok(out)
}
