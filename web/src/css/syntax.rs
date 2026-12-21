//! CSS Syntax Module Level 3: tokenizer (§4) e parser (§5) fino a regole e dichiarazioni.
//!
//! Il tokenizer segue la specifica (numeri con esponente, escape, url(), bad-string, bad-url,
//! CDO/CDC). Il parser produce un foglio di regole qualificate e at-rule con blocchi; il
//! significato (selettori, proprietà, @media) è nei moduli successivi.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    Function(String),
    AtKeyword(String),
    /// `is_id`: il nome è un identificatore valido (utile per i selettori `#id`).
    Hash(String, bool),
    Str(String),
    BadStr,
    Url(String),
    BadUrl,
    Delim(char),
    Number(f32, bool),
    Percentage(f32),
    Dimension(f32, String),
    Ws,
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    LBracket,
    RBracket,
    LParen,
    RParen,
    LBrace,
    RBrace,
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

pub struct Tokenizer {
    c: Vec<char>,
    p: usize,
}

impl Tokenizer {
    pub fn new(input: &str) -> Self {
        // Pre-elaborazione (§3.3): CR, FF e CRLF diventano LF; NUL diventa U+FFFD.
        let mut c = Vec::with_capacity(input.len());
        let mut it = input.chars().peekable();
        while let Some(x) = it.next() {
            match x {
                '\r' => {
                    if it.peek() == Some(&'\n') {
                        it.next();
                    }
                    c.push('\n');
                }
                '\u{c}' => c.push('\n'),
                '\0' => c.push('\u{fffd}'),
                _ => c.push(x),
            }
        }
        Self { c, p: 0 }
    }

    fn at(&self, i: usize) -> Option<char> {
        self.c.get(self.p + i).copied()
    }

    fn valid_escape(a: Option<char>, b: Option<char>) -> bool {
        a == Some('\\') && b.map_or(false, |b| b != '\n')
    }

    fn starts_ident(a: Option<char>, b: Option<char>, c: Option<char>) -> bool {
        match a {
            Some('-') => b.map_or(false, |b| is_name_start(b) || b == '-') || Self::valid_escape(b, c),
            Some(x) if is_name_start(x) => true,
            Some('\\') => Self::valid_escape(a, b),
            _ => false,
        }
    }

    fn starts_number(a: Option<char>, b: Option<char>, c: Option<char>) -> bool {
        match a {
            Some('+' | '-') => {
                b.map_or(false, |b| b.is_ascii_digit()) || (b == Some('.') && c.map_or(false, |c| c.is_ascii_digit()))
            }
            Some('.') => b.map_or(false, |b| b.is_ascii_digit()),
            Some(x) => x.is_ascii_digit(),
            None => false,
        }
    }

    fn escape(&mut self) -> char {
        // Dopo il `\`.
        match self.at(0) {
            Some(h) if h.is_ascii_hexdigit() => {
                let mut v = 0u32;
                let mut n = 0;
                while n < 6 {
                    match self.at(0).and_then(|x| x.to_digit(16)) {
                        Some(d) => {
                            v = v * 16 + d;
                            self.p += 1;
                            n += 1;
                        }
                        None => break,
                    }
                }
                if self.at(0).map_or(false, is_ws) {
                    self.p += 1;
                }
                if v == 0 || (0xd800..=0xdfff).contains(&v) || v > 0x10ffff {
                    '\u{fffd}'
                } else {
                    char::from_u32(v).unwrap_or('\u{fffd}')
                }
            }
            None => '\u{fffd}',
            Some(x) => {
                self.p += 1;
                x
            }
        }
    }

    fn name(&mut self) -> String {
        let mut s = String::new();
        loop {
            match self.at(0) {
                Some(x) if is_name(x) => {
                    s.push(x);
                    self.p += 1;
                }
                Some('\\') if Self::valid_escape(self.at(0), self.at(1)) => {
                    self.p += 1;
                    s.push(self.escape());
                }
                _ => return s,
            }
        }
    }

    fn number(&mut self) -> (f32, bool) {
        let start = self.p;
        let mut int = true;
        if matches!(self.at(0), Some('+' | '-')) {
            self.p += 1;
        }
        while self.at(0).map_or(false, |x| x.is_ascii_digit()) {
            self.p += 1;
        }
        if self.at(0) == Some('.') && self.at(1).map_or(false, |x| x.is_ascii_digit()) {
            int = false;
            self.p += 1;
            while self.at(0).map_or(false, |x| x.is_ascii_digit()) {
                self.p += 1;
            }
        }
        if matches!(self.at(0), Some('e' | 'E')) {
            let (a, b) = (self.at(1), self.at(2));
            let ok = a.map_or(false, |x| x.is_ascii_digit())
                || (matches!(a, Some('+' | '-')) && b.map_or(false, |x| x.is_ascii_digit()));
            if ok {
                int = false;
                self.p += if a.map_or(false, |x| x.is_ascii_digit()) { 1 } else { 2 };
                while self.at(0).map_or(false, |x| x.is_ascii_digit()) {
                    self.p += 1;
                }
            }
        }
        let s: String = self.c[start..self.p].iter().collect();
        (parse_f32(&s), int)
    }

    fn numeric(&mut self) -> Tok {
        let (v, int) = self.number();
        if Self::starts_ident(self.at(0), self.at(1), self.at(2)) {
            let unit = self.name();
            Tok::Dimension(v, unit)
        } else if self.at(0) == Some('%') {
            self.p += 1;
            Tok::Percentage(v)
        } else {
            Tok::Number(v, int)
        }
    }

    fn string(&mut self, q: char) -> Tok {
        let mut s = String::new();
        loop {
            match self.at(0) {
                None => return Tok::Str(s),
                Some(x) if x == q => {
                    self.p += 1;
                    return Tok::Str(s);
                }
                Some('\n') => return Tok::BadStr,
                Some('\\') => {
                    self.p += 1;
                    match self.at(0) {
                        None => {}
                        Some('\n') => self.p += 1,
                        Some(_) => s.push(self.escape()),
                    }
                }
                Some(x) => {
                    s.push(x);
                    self.p += 1;
                }
            }
        }
    }

    fn url(&mut self) -> Tok {
        let mut s = String::new();
        while self.at(0).map_or(false, is_ws) {
            self.p += 1;
        }
        loop {
            match self.at(0) {
                None => return Tok::Url(s),
                Some(')') => {
                    self.p += 1;
                    return Tok::Url(s);
                }
                Some(x) if is_ws(x) => {
                    while self.at(0).map_or(false, is_ws) {
                        self.p += 1;
                    }
                    if matches!(self.at(0), Some(')') | None) {
                        if self.at(0).is_some() {
                            self.p += 1;
                        }
                        return Tok::Url(s);
                    }
                    self.bad_url_rest();
                    return Tok::BadUrl;
                }
                Some('"' | '\'' | '(') => {
                    self.bad_url_rest();
                    return Tok::BadUrl;
                }
                Some(x) if (x as u32) < 0x20 && x != '\t' || x == '\u{7f}' => {
                    self.bad_url_rest();
                    return Tok::BadUrl;
                }
                Some('\\') => {
                    if Self::valid_escape(self.at(0), self.at(1)) {
                        self.p += 1;
                        s.push(self.escape());
                    } else {
                        self.bad_url_rest();
                        return Tok::BadUrl;
                    }
                }
                Some(x) => {
                    s.push(x);
                    self.p += 1;
                }
            }
        }
    }

    fn bad_url_rest(&mut self) {
        loop {
            match self.at(0) {
                None => return,
                Some(')') => {
                    self.p += 1;
                    return;
                }
                Some('\\') if Self::valid_escape(self.at(0), self.at(1)) => {
                    self.p += 1;
                    self.escape();
                }
                _ => self.p += 1,
            }
        }
    }

    fn ident_like(&mut self) -> Tok {
        let name = self.name();
        if name.eq_ignore_ascii_case("url") && self.at(0) == Some('(') {
            self.p += 1;
            while self.at(0).map_or(false, is_ws) && self.at(1).map_or(false, is_ws) {
                self.p += 1;
            }
            let quoted = |c: Option<char>| matches!(c, Some('"' | '\''));
            if quoted(self.at(0)) || (self.at(0).map_or(false, is_ws) && quoted(self.at(1))) {
                return Tok::Function(name);
            }
            return self.url();
        }
        if self.at(0) == Some('(') {
            self.p += 1;
            return Tok::Function(name);
        }
        Tok::Ident(name)
    }

    pub fn next(&mut self) -> Option<Tok> {
        // Commenti.
        while self.at(0) == Some('/') && self.at(1) == Some('*') {
            self.p += 2;
            while self.at(0).is_some() && !(self.at(0) == Some('*') && self.at(1) == Some('/')) {
                self.p += 1;
            }
            self.p = (self.p + 2).min(self.c.len());
        }
        let c = self.at(0)?;
        let t = match c {
            x if is_ws(x) => {
                while self.at(0).map_or(false, is_ws) {
                    self.p += 1;
                }
                return Some(Tok::Ws);
            }
            '"' | '\'' => {
                self.p += 1;
                return Some(self.string(c));
            }
            '#' => {
                if self.at(1).map_or(false, is_name) || Self::valid_escape(self.at(1), self.at(2)) {
                    self.p += 1;
                    let is_id = Self::starts_ident(self.at(0), self.at(1), self.at(2));
                    return Some(Tok::Hash(self.name(), is_id));
                }
                Tok::Delim('#')
            }
            '(' => Tok::LParen,
            ')' => Tok::RParen,
            '[' => Tok::LBracket,
            ']' => Tok::RBracket,
            '{' => Tok::LBrace,
            '}' => Tok::RBrace,
            ',' => Tok::Comma,
            ':' => Tok::Colon,
            ';' => Tok::Semicolon,
            '+' | '.' if Self::starts_number(self.at(0), self.at(1), self.at(2)) => return Some(self.numeric()),
            '-' => {
                if Self::starts_number(self.at(0), self.at(1), self.at(2)) {
                    return Some(self.numeric());
                }
                if self.at(1) == Some('-') && self.at(2) == Some('>') {
                    self.p += 3;
                    return Some(Tok::Cdc);
                }
                if Self::starts_ident(self.at(0), self.at(1), self.at(2)) {
                    return Some(self.ident_like());
                }
                Tok::Delim('-')
            }
            '<' => {
                if self.at(1) == Some('!') && self.at(2) == Some('-') && self.at(3) == Some('-') {
                    self.p += 4;
                    return Some(Tok::Cdo);
                }
                Tok::Delim('<')
            }
            '@' => {
                if Self::starts_ident(self.at(1), self.at(2), self.at(3)) {
                    self.p += 1;
                    return Some(Tok::AtKeyword(self.name()));
                }
                Tok::Delim('@')
            }
            '\\' => {
                if Self::valid_escape(self.at(0), self.at(1)) {
                    return Some(self.ident_like());
                }
                Tok::Delim('\\')
            }
            x if x.is_ascii_digit() => return Some(self.numeric()),
            x if is_name_start(x) => return Some(self.ident_like()),
            x => Tok::Delim(x),
        };
        self.p += 1;
        Some(t)
    }
}

/// Numero CSS senza dipendere da `std` (parse di f32 è disponibile in `core`).
fn parse_f32(s: &str) -> f32 {
    s.parse::<f32>().unwrap_or(0.0)
}

pub fn tokenize(input: &str) -> Vec<Tok> {
    let mut t = Tokenizer::new(input);
    let mut out = Vec::new();
    while let Some(x) = t.next() {
        out.push(x);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Parser: valori componenti, blocchi, regole.

#[derive(Debug, Clone, PartialEq)]
pub enum Cv {
    Tok(Tok),
    Func(String, Vec<Cv>),
    /// Blocco `[...]`, `(...)` o `{...}`: carattere di apertura e contenuto.
    Block(char, Vec<Cv>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    /// Nome in minuscolo (le proprietà personalizzate `--x` restano come sono).
    pub name: String,
    pub value: Vec<Cv>,
    pub important: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Rule {
    /// Regola qualificata: preludio (selettori), dichiarazioni e regole annidate (CSS Nesting).
    Style { prelude: Vec<Cv>, decls: Vec<Declaration>, rules: Vec<Rule> },
    /// At-rule: nome in minuscolo, preludio e blocco grezzo opzionale.
    At { name: String, prelude: Vec<Cv>, block: Option<Vec<Cv>> },
}

/// Annidamento massimo di blocchi e funzioni: oltre, il contenuto si scarta.
const MAX_DEPTH: u32 = 64;

/// Token → valori componenti (blocchi e funzioni raggruppati).
fn components(t: &mut impl Iterator<Item = Tok>, end: Option<Tok>, depth: u32) -> Vec<Cv> {
    let mut v = Vec::new();
    while let Some(tok) = t.next() {
        if Some(&tok) == end.as_ref() {
            break;
        }
        let (open, name) = match tok {
            Tok::LBrace => ('{', None),
            Tok::LBracket => ('[', None),
            Tok::LParen => ('(', None),
            Tok::Function(n) => ('(', Some(n.to_ascii_lowercase())),
            other => {
                v.push(Cv::Tok(other));
                continue;
            }
        };
        let close = match open { '{' => Tok::RBrace, '[' => Tok::RBracket, _ => Tok::RParen };
        let inner = if depth < MAX_DEPTH { components(t, Some(close), depth + 1) } else { Vec::new() };
        v.push(match name {
            Some(n) => Cv::Func(n, inner),
            None => Cv::Block(open, inner),
        });
    }
    v
}

/// Testo CSS → valori componenti.
pub fn parse_values(input: &str) -> Vec<Cv> {
    components(&mut tokenize(input).into_iter(), None, 0)
}

/// Foglio di stile completo.
pub fn parse_stylesheet(input: &str) -> Vec<Rule> {
    parse_rule_list(parse_values(input))
}

/// Preludio fino al blocco (o al `;`) di una at-rule.
fn at_rule(name: String, it: &mut impl Iterator<Item = Cv>) -> Rule {
    let mut prelude = Vec::new();
    let mut block = None;
    for c in it.by_ref() {
        match c {
            Cv::Tok(Tok::Semicolon) => break,
            Cv::Block('{', b) => {
                block = Some(b);
                break;
            }
            c => prelude.push(c),
        }
    }
    Rule::At { name: name.to_ascii_lowercase(), prelude, block }
}

/// Regole contenute in un foglio o nel blocco di una at-rule (es. `@media`).
pub fn parse_rule_list(cvs: Vec<Cv>) -> Vec<Rule> {
    let mut out = Vec::new();
    let mut it = cvs.into_iter();
    let mut prelude = Vec::new();
    while let Some(c) = it.next() {
        match c {
            Cv::Tok(Tok::Ws | Tok::Cdo | Tok::Cdc) if prelude.is_empty() => {}
            Cv::Tok(Tok::AtKeyword(name)) if prelude.is_empty() => out.push(at_rule(name, &mut it)),
            Cv::Block('{', body) => {
                let (decls, rules) = parse_block(body);
                out.push(Rule::Style { prelude: core::mem::take(&mut prelude), decls, rules });
            }
            c => prelude.push(c),
        }
    }
    out
}

/// Contenuto di un blocco di stile: dichiarazioni e regole annidate.
pub fn parse_block(cvs: Vec<Cv>) -> (Vec<Declaration>, Vec<Rule>) {
    let (mut decls, mut rules) = (Vec::new(), Vec::new());
    let mut it = cvs.into_iter();
    let mut part: Vec<Cv> = Vec::new();
    loop {
        match it.next() {
            None => {
                decls.extend(declaration(part));
                return (decls, rules);
            }
            Some(Cv::Tok(Tok::Semicolon)) => decls.extend(declaration(core::mem::take(&mut part))),
            Some(Cv::Tok(Tok::Ws)) if part.is_empty() => {}
            Some(Cv::Tok(Tok::AtKeyword(name))) if part.is_empty() => rules.push(at_rule(name, &mut it)),
            // Un blocco fuori da una proprietà personalizzata apre una regola annidata.
            Some(Cv::Block('{', body)) if !matches!(part.first(), Some(Cv::Tok(Tok::Ident(n))) if n.starts_with("--")) => {
                let (d, r) = parse_block(body);
                rules.push(Rule::Style { prelude: core::mem::take(&mut part), decls: d, rules: r });
            }
            Some(c) => part.push(c),
        }
    }
}

/// Dichiarazioni di un attributo `style="..."`.
pub fn parse_declarations(input: &str) -> Vec<Declaration> {
    parse_values(input).split(|c| *c == Cv::Tok(Tok::Semicolon)).filter_map(|p| declaration(p.to_vec())).collect()
}

fn declaration(mut part: Vec<Cv>) -> Option<Declaration> {
    trim_ws(&mut part);
    let mut it = part.into_iter();
    let Some(Cv::Tok(Tok::Ident(name))) = it.next() else { return None };
    let mut it = it.skip_while(|c| *c == Cv::Tok(Tok::Ws));
    if it.next() != Some(Cv::Tok(Tok::Colon)) {
        return None;
    }
    let mut value: Vec<Cv> = it.collect();
    trim_ws(&mut value);
    // `! important` alla fine.
    let mut important = false;
    if matches!(value.last(), Some(Cv::Tok(Tok::Ident(i))) if i.eq_ignore_ascii_case("important")) {
        let bang = value.iter().rposition(|c| *c == Cv::Tok(Tok::Delim('!')));
        if let Some(b) = bang.filter(|&b| value[b + 1..value.len() - 1].iter().all(|c| *c == Cv::Tok(Tok::Ws))) {
            important = true;
            value.truncate(b);
            trim_ws(&mut value);
        }
    }
    let custom = name.starts_with("--");
    if value.is_empty() && !custom {
        return None;
    }
    let name = if custom { name } else { name.to_ascii_lowercase() };
    Some(Declaration { name, value, important })
}

fn trim_ws(v: &mut Vec<Cv>) {
    while v.last() == Some(&Cv::Tok(Tok::Ws)) {
        v.pop();
    }
    let n = v.iter().take_while(|c| **c == Cv::Tok(Tok::Ws)).count();
    v.drain(..n);
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec;

    fn s(x: &str) -> String {
        x.to_string()
    }

    #[test]
    fn tokens_basic() {
        assert_eq!(
            tokenize("a{color:red}"),
            vec![Tok::Ident(s("a")), Tok::LBrace, Tok::Ident(s("color")), Tok::Colon, Tok::Ident(s("red")), Tok::RBrace]
        );
        assert_eq!(tokenize("12px 50% -.5em +3 1e3"), vec![
            Tok::Dimension(12.0, s("px")), Tok::Ws, Tok::Percentage(50.0), Tok::Ws, Tok::Dimension(-0.5, s("em")), Tok::Ws,
            Tok::Number(3.0, true), Tok::Ws, Tok::Number(1000.0, false)
        ]);
        assert_eq!(tokenize("#fff #1a"), vec![Tok::Hash(s("fff"), true), Tok::Ws, Tok::Hash(s("1a"), false)]);
        assert_eq!(tokenize("@media"), vec![Tok::AtKeyword(s("media"))]);
        assert_eq!(tokenize("<!-- -->"), vec![Tok::Cdo, Tok::Ws, Tok::Cdc]);
        assert_eq!(tokenize("/* c */x"), vec![Tok::Ident(s("x"))]);
        assert_eq!(tokenize("--var"), vec![Tok::Ident(s("--var"))]);
        assert_eq!(tokenize("rgb(1"), vec![Tok::Function(s("rgb")), Tok::Number(1.0, true)]);
    }

    #[test]
    fn strings_escapes_urls() {
        assert_eq!(tokenize(r#""a\"b" 'c'"#), vec![Tok::Str(s("a\"b")), Tok::Ws, Tok::Str(s("c"))]);
        assert_eq!(tokenize("\"a\nb\""), vec![Tok::BadStr, Tok::Ws, Tok::Ident(s("b")), Tok::Str(s(""))]);
        assert_eq!(tokenize(r"\41 b"), vec![Tok::Ident(s("Ab"))]);
        assert_eq!(tokenize(r".a\:b"), vec![Tok::Delim('.'), Tok::Ident(s("a:b"))]);
        assert_eq!(tokenize("url( img.png )"), vec![Tok::Url(s("img.png"))]);
        assert_eq!(tokenize("url(\"x.png\")"), vec![Tok::Function(s("url")), Tok::Str(s("x.png")), Tok::RParen]);
        assert_eq!(tokenize("url(a b) x"), vec![Tok::BadUrl, Tok::Ws, Tok::Ident(s("x"))]);
    }

    #[test]
    fn stylesheet_rules_and_declarations() {
        let r = parse_stylesheet("p, h1 { color: red; margin : 0 auto !important; ; bogus } @import 'x.css'; @media screen { a { b: c } }");
        assert_eq!(r.len(), 3);
        match &r[0] {
            Rule::Style { decls, .. } => {
                assert_eq!(decls.len(), 2);
                assert_eq!(decls[0].name, "color");
                assert!(!decls[0].important);
                assert_eq!(decls[1].name, "margin");
                assert!(decls[1].important);
                assert_eq!(decls[1].value, vec![Cv::Tok(Tok::Number(0.0, true)), Cv::Tok(Tok::Ws), Cv::Tok(Tok::Ident(s("auto")))]);
            }
            _ => panic!(),
        }
        match &r[2] {
            Rule::At { name, block: Some(b), .. } => {
                assert_eq!(name, "media");
                let inner = parse_rule_list(b.clone());
                assert_eq!(inner.len(), 1);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn nested_rules() {
        let r = parse_stylesheet(".a { color: red; &:hover { color: blue } a:hover, b { x: y; } @media print { color: green } --v: { a: b }; top: 0 }");
        let Rule::Style { decls, rules, .. } = &r[0] else { panic!() };
        assert_eq!(decls.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["color", "--v", "top"]);
        assert_eq!(rules.len(), 3);
        assert!(matches!(&rules[1], Rule::Style { decls, .. } if decls.len() == 1 && decls[0].name == "x"));
        assert!(matches!(&rules[2], Rule::At { name, .. } if name == "media"));
        // Annidamento smisurato: niente crollo della pila.
        parse_stylesheet(&alloc::format!("a {{ b: {} }}", "(".repeat(100_000)));
    }

    #[test]
    fn style_attribute_and_recovery() {
        let d = parse_declarations("color: blue; background: url(a.png) no-repeat; x; :y; width: calc(100% - 2px)");
        assert_eq!(d.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["color", "background", "width"]);
        assert!(matches!(&d[2].value[0], Cv::Func(n, _) if n == "calc"));
        // Blocco non chiuso: la regola vale comunque fino alla fine.
        let r = parse_stylesheet("a { color: red");
        assert!(matches!(&r[0], Rule::Style { decls, .. } if decls.len() == 1));
    }
}
