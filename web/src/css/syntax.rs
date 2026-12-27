//! CSS Syntax Module Level 3: tokenizer (§4) e parser (§5) fino a regole e dichiarazioni.
//!
//! Il tokenizer segue la specifica (numeri con esponente, escape, url(), bad-string, bad-url, CDO/CDC) e passa sul
//! testo senza copiarlo: un simbolo diventa un valore solo se qualcuno lo chiede. Così un foglio si legge un pezzo
//! alla volta (`item`); il significato (selettori, proprietà, @media) è nei moduli successivi.

use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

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

/// Che cos'è un simbolo, prima di farne un valore.
#[derive(Clone, Copy, PartialEq)]
enum K {
    Ws,
    Str,
    BadStr,
    Url,
    BadUrl,
    Hash,
    At,
    Ident,
    Func,
    Num(bool),
    Pct,
    Dim,
    Cdo,
    Cdc,
    Ch(u8),
}

// Preparazione del testo (§3.3): CR, FF e CRLF valgono LF, NUL vale U+FFFD. I byte sopra 127 sono pezzi di nomi.
const fn name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 || b == 0
}
const fn in_name(b: u8) -> bool {
    name_start(b) || b.is_ascii_digit() || b == b'-'
}
const fn newline(b: u8) -> bool {
    matches!(b, b'\n' | b'\r' | 0x0c)
}
const fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t') || newline(b)
}
const fn digit(b: u8) -> bool {
    b.is_ascii_digit()
}

/// Un pezzo di un foglio o di un blocco. Dopo `Rule`, e dopo un `At` con un blocco (vero), si è appena dentro.
pub enum Item {
    Decl,
    Rule,
    At(String, bool),
}

pub struct Tokenizer<'a> {
    s: &'a str,
    p: usize,
    /// L'ultimo simbolo: dove comincia, e il suo testo (senza virgolette, parentesi e segni; di un numero l'unità).
    from: usize,
    body: (usize, usize),
    /// Blocchi in cui si è entrati.
    deep: u32,
}

impl<'a> Tokenizer<'a> {
    pub fn new(s: &'a str) -> Self {
        Self { s, p: 0, from: 0, body: (0, 0), deep: 0 }
    }
    fn at(&self, i: usize) -> Option<u8> {
        self.s.as_bytes().get(self.p + i).copied()
    }
    fn is(&self, i: usize, f: fn(u8) -> bool) -> bool {
        self.at(i).is_some_and(f)
    }
    fn run(&mut self, f: fn(u8) -> bool) {
        while self.is(0, f) {
            self.p += 1;
        }
    }
    fn body(&self) -> &'a str {
        &self.s[self.body.0..self.body.1]
    }

    fn escapes(&self, i: usize) -> bool {
        self.at(i) == Some(b'\\') && self.at(i + 1).is_some_and(|b| !newline(b))
    }
    fn starts_ident(&self, i: usize) -> bool {
        match self.at(i) {
            Some(b'-') => self.is(i + 1, name_start) || self.at(i + 1) == Some(b'-') || self.escapes(i + 1),
            Some(b) => name_start(b) || self.escapes(i),
            None => false,
        }
    }
    fn starts_number(&self) -> bool {
        let sign = matches!(self.at(0), Some(b'+' | b'-')) as usize;
        self.is(sign, digit) || (self.at(sign) == Some(b'.') && self.is(sign + 1, digit))
    }

    fn line(&mut self) {
        self.p += 1 + (self.at(0) == Some(b'\r') && self.at(1) == Some(b'\n')) as usize;
    }
    /// Dopo il `\`.
    fn escape(&mut self) -> char {
        let rest = &self.s[self.p..];
        let hex = rest.bytes().take(6).take_while(u8::is_ascii_hexdigit).count();
        if hex == 0 {
            let Some(c) = rest.chars().next() else { return '\u{fffd}' };
            self.p += c.len_utf8();
            return if c == '\0' { '\u{fffd}' } else { c };
        }
        self.p += hex;
        if self.is(0, newline) {
            self.line();
        } else if self.is(0, space) {
            self.p += 1;
        }
        u32::from_str_radix(&rest[..hex], 16).ok().and_then(char::from_u32).filter(|c| *c != '\0').unwrap_or('\u{fffd}')
    }
    fn name(&mut self) {
        self.body.0 = self.p;
        loop {
            self.run(in_name);
            if !self.escapes(0) {
                break;
            }
            self.p += 1;
            self.escape();
        }
        self.body.1 = self.p;
    }

    fn numeric(&mut self) -> K {
        let mut int = true;
        self.p += matches!(self.at(0), Some(b'+' | b'-')) as usize;
        self.run(digit);
        if self.at(0) == Some(b'.') && self.is(1, digit) {
            int = false;
            self.p += 1;
            self.run(digit);
        }
        if matches!(self.at(0), Some(b'e' | b'E')) && (self.is(1, digit) || (matches!(self.at(1), Some(b'+' | b'-')) && self.is(2, digit))) {
            int = false;
            self.p += 2;
            self.run(digit);
        }
        self.body = (self.p, self.p);
        if self.starts_ident(0) {
            self.name();
            K::Dim
        } else if self.at(0) == Some(b'%') {
            self.p += 1;
            K::Pct
        } else {
            K::Num(int)
        }
    }

    fn string(&mut self, q: u8) -> K {
        self.p += 1;
        self.body.0 = self.p;
        loop {
            match self.at(0) {
                Some(b) if newline(b) => return K::BadStr,
                Some(b'\\') => {
                    self.p += 1;
                    if self.is(0, newline) {
                        self.line();
                    } else {
                        self.escape();
                    }
                }
                Some(b) if b != q => self.p += 1,
                end => {
                    self.body.1 = self.p;
                    self.p += end.is_some() as usize;
                    return K::Str;
                }
            }
        }
    }

    fn url(&mut self) -> K {
        self.run(space);
        self.body.0 = self.p;
        loop {
            match self.at(0) {
                None | Some(b')') => self.body.1 = self.p,
                Some(b) if space(b) => {
                    self.body.1 = self.p;
                    self.run(space);
                    if !matches!(self.at(0), None | Some(b')')) {
                        break;
                    }
                }
                Some(b'"' | b'\'' | b'(' | 1..0x20 | 0x7f) => break,
                Some(b'\\') => {
                    if !self.escapes(0) {
                        break;
                    }
                    self.p += 1;
                    self.escape();
                    continue;
                }
                _ => {
                    self.p += 1;
                    continue;
                }
            }
            self.p += self.at(0).is_some() as usize;
            return K::Url;
        }
        while let Some(b) = self.at(0) {
            if self.escapes(0) {
                self.p += 1;
                self.escape();
                continue;
            }
            self.p += 1;
            if b == b')' {
                break;
            }
        }
        K::BadUrl
    }

    fn ident_like(&mut self) -> K {
        self.name();
        if self.at(0) != Some(b'(') {
            return K::Ident;
        }
        self.p += 1;
        let (n, a) = (self.body(), self.p);
        if n.eq_ignore_ascii_case("url") || (n.contains('\\') && plain(n).eq_ignore_ascii_case("url")) {
            self.run(space);
            if !matches!(self.at(0), Some(b'"' | b'\'')) {
                return self.url();
            }
            self.p = a;
        }
        K::Func
    }

    /// Passa il prossimo simbolo, con i commenti che lo precedono.
    fn pass(&mut self) -> Option<K> {
        while self.at(0) == Some(b'/') && self.at(1) == Some(b'*') {
            self.p = self.s[self.p + 2..].find("*/").map_or(self.s.len(), |i| self.p + i + 4);
        }
        self.from = self.p;
        Some(match self.at(0)? {
            b if space(b) => {
                self.run(space);
                K::Ws
            }
            q @ (b'"' | b'\'') => self.string(q),
            b'#' if self.is(1, in_name) || self.escapes(1) => {
                self.p += 1;
                self.name();
                K::Hash
            }
            b'@' if self.starts_ident(1) => {
                self.p += 1;
                self.name();
                K::At
            }
            _ if self.starts_number() => self.numeric(),
            b'-' if self.at(1) == Some(b'-') && self.at(2) == Some(b'>') => {
                self.p += 3;
                K::Cdc
            }
            b'<' if self.s[self.p..].starts_with("<!--") => {
                self.p += 4;
                K::Cdo
            }
            _ if self.starts_ident(0) => self.ident_like(),
            b => {
                self.p += 1;
                K::Ch(b)
            }
        })
    }

    /// Il valore del simbolo appena passato.
    fn tok(&self, k: K) -> Tok {
        let num = || self.s[self.from..self.body.0].parse().unwrap_or(0.0);
        let name = || plain(self.body());
        match k {
            K::Ws => Tok::Ws,
            K::Str => Tok::Str(name()),
            K::BadStr => Tok::BadStr,
            K::Url => Tok::Url(name()),
            K::BadUrl => Tok::BadUrl,
            K::Hash => Tok::Hash(name(), Tokenizer::new(self.body()).starts_ident(0)),
            K::At => Tok::AtKeyword(name()),
            K::Ident => Tok::Ident(name()),
            K::Func => Tok::Function(name()),
            K::Num(int) => Tok::Number(num(), int),
            K::Pct => Tok::Percentage(num()),
            K::Dim => Tok::Dimension(num(), name()),
            K::Cdo => Tok::Cdo,
            K::Cdc => Tok::Cdc,
            K::Ch(b) => match b {
                b':' => Tok::Colon,
                b';' => Tok::Semicolon,
                b',' => Tok::Comma,
                b'[' => Tok::LBracket,
                b']' => Tok::RBracket,
                b'(' => Tok::LParen,
                b')' => Tok::RParen,
                b'{' => Tok::LBrace,
                b'}' => Tok::RBrace,
                b => Tok::Delim(b as char),
            },
        }
    }

    // ── Parser: valori componenti, blocchi, regole ───────────────────────────────────────────

    /// I valori fino alla chiusura `close` (0 = fino alla fine), con blocchi e funzioni raggruppati.
    fn values(&mut self, close: u8, depth: u32) -> Vec<Cv> {
        let mut v = Vec::new();
        while let Some(k) = self.pass().filter(|k| *k != K::Ch(close)) {
            let Some(end) = closer(k) else {
                v.push(Cv::Tok(self.tok(k)));
                continue;
            };
            let name = (k == K::Func).then(|| plain(self.body()).to_ascii_lowercase());
            let inner = if depth < MAX_DEPTH { self.values(end, depth + 1) } else { Vec::new() };
            v.push(match name {
                Some(n) => Cv::Func(n, inner),
                None => Cv::Block(match end { b'}' => '{', b']' => '[', _ => '(' }, inner),
            });
        }
        v.shrink_to_fit();
        v
    }
    /// Come `values`, senza farne niente.
    fn skip(&mut self, close: u8, depth: u32) {
        while let Some(k) = self.pass().filter(|k| *k != K::Ch(close)) {
            self.over(k, depth);
        }
    }
    /// Se `k` apre un blocco o una funzione, arriva dopo la sua chiusura.
    fn over(&mut self, k: K, depth: u32) {
        if let Some(end) = closer(k).filter(|_| depth < MAX_DEPTH) {
            self.skip(end, depth + 1);
        }
    }

    /// Dove si è arrivati, e dove comincia l'ultimo simbolo letto.
    pub fn here(&self) -> usize {
        self.p
    }
    pub fn last(&self) -> usize {
        self.from
    }
    /// In quanti blocchi si è entrati.
    pub fn depth(&self) -> u32 {
        self.deep
    }
    /// Esce dal blocco in cui si è entrati.
    pub fn leave(&mut self) {
        self.skip(b'}', self.deep);
        self.deep -= 1;
    }
    /// Il prossimo pezzo, con il testo che lo annuncia; `None`: il testo o il blocco è finito. `style`: dentro una regola
    /// di stile, dove ci sono anche dichiarazioni.
    pub fn item(&mut self, style: bool) -> Option<(Item, Range<usize>)> {
        loop {
            let first = self.pass()?;
            let mut a = self.from;
            let name = match first {
                K::Ws => continue,
                K::Cdo | K::Cdc if !style => continue,
                K::Ch(b';') if style => continue,
                K::Ch(b'}') if self.deep > 0 => {
                    self.deep -= 1;
                    return None;
                }
                K::At => {
                    a = self.p;
                    Some(plain(self.body()).to_ascii_lowercase())
                }
                _ => None,
            };
            // un blocco fuori da una proprietà personalizzata apre una regola annidata
            let (at, own) = (name.is_some(), style && first == K::Ident && self.body().starts_with("--"));
            let mut next = Some(first);
            let open = loop {
                match next {
                    Some(K::Ch(b'{')) if !own => break true,
                    Some(K::Ch(b';')) if style || at => break false,
                    Some(K::Ch(b'}')) if self.deep > 0 => {
                        self.p = self.from;
                        break false;
                    }
                    Some(k) => self.over(k, self.deep),
                    None => break false,
                }
                next = self.pass();
            };
            self.deep += open as u32;
            let it = match name {
                Some(n) => Item::At(n, open),
                None if open => Item::Rule,
                None if style => Item::Decl,
                None => continue,
            };
            return Some((it, a..self.from));
        }
    }
}

fn closer(k: K) -> Option<u8> {
    match k {
        K::Ch(b'{') => Some(b'}'),
        K::Ch(b'[') => Some(b']'),
        K::Ch(b'(') | K::Func => Some(b')'),
        _ => None,
    }
}

/// Il testo di un nome o di una stringa, con gli escape risolti.
fn plain(raw: &str) -> String {
    if !raw.bytes().any(|b| b == b'\\' || b == 0) {
        return raw.into();
    }
    let (mut t, mut out) = (Tokenizer::new(raw), String::with_capacity(raw.len()));
    while let Some(c) = raw[t.p..].chars().next() {
        t.p += c.len_utf8();
        match c {
            '\\' if t.at(0).is_none() => {}
            '\\' if t.is(0, newline) => t.line(),
            '\\' => out.push(t.escape()),
            '\0' => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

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

/// Annidamento massimo di blocchi e funzioni: oltre, il contenuto si scarta.
pub const MAX_DEPTH: u32 = 64;

/// Testo CSS → valori componenti.
pub fn parse_values(input: &str) -> Vec<Cv> {
    Tokenizer::new(input).values(0, 0)
}

/// Il valore che uno script dà a una proprietà, senza `;` né `!important`.
pub fn parse_value(input: &str) -> Option<Vec<Cv>> {
    let mut v = parse_values(input);
    trim_ws(&mut v);
    (!v.iter().any(|c| matches!(c, Cv::Tok(Tok::Semicolon | Tok::Delim('!'))))).then_some(v)
}

/// Quanti byte può occupare un testo dopo la lettura. Uno corto si stima, uno lungo si scorre: un'immagine scritta
/// nell'indirizzo è un simbolo solo.
pub fn weight(input: &str) -> usize {
    let mut t = Tokenizer::new(input);
    let n = if input.len() < 4096 { input.len() / 2 } else { core::iter::from_fn(|| t.pass()).count() };
    input.len() * 3 + n * 150
}

/// Le dichiarazioni di un blocco di stile o di un attributo `style="..."`; le regole annidate si saltano.
pub fn parse_declarations(input: &str) -> Vec<Declaration> {
    let (mut t, mut out) = (Tokenizer::new(input), Vec::new());
    while let Some((it, r)) = t.item(true) {
        match it {
            Item::Decl => out.extend(declaration(&input[r])),
            Item::Rule | Item::At(_, true) => t.leave(),
            Item::At(..) => {}
        }
    }
    out
}

fn declaration(text: &str) -> Option<Declaration> {
    let mut t = Tokenizer::new(text);
    let name = (t.pass()? == K::Ident).then(|| plain(t.body()))?;
    loop {
        match t.pass()? {
            K::Ws => {}
            K::Ch(b':') => break,
            _ => return None,
        }
    }
    let mut value = t.values(0, 0);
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
    value.shrink_to_fit();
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
    fn tokenize(css: &str) -> Vec<Tok> {
        let mut t = Tokenizer::new(css);
        core::iter::from_fn(|| t.pass().map(|k| t.tok(k))).collect()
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

    /// I pezzi di un foglio o di un blocco, con quello che contengono.
    fn items(t: &mut Tokenizer, style: bool) -> String {
        let mut out = String::new();
        while let Some((it, r)) = t.item(style) {
            out += &match it {
                Item::Decl => alloc::format!("{};", t.s[r].trim()),
                Item::Rule => alloc::format!("{}{{{}}}", t.s[r].trim(), items(t, true)),
                Item::At(n, true) => alloc::format!("@{n} {}{{{}}}", t.s[r].trim(), items(t, style)),
                Item::At(n, false) => alloc::format!("@{n} {};", t.s[r].trim()),
            };
        }
        out
    }
    fn sheet(css: &str) -> String {
        items(&mut Tokenizer::new(css), false)
    }

    #[test]
    fn stylesheet_rules_and_declarations() {
        assert_eq!(sheet("p, h1 { color: red; ; bogus } <!-- @Import 'x.css'; @media screen { a { b: c } } --> i { x: '}' }"), "p, h1{color: red;bogus;}@import 'x.css';@media screen{a{b: c;}}i{x: '}';}");
        // blocchi non chiusi, chiusure di troppo, una regola senza blocco in fondo a un gruppo
        assert_eq!(sheet("a { color: red"), "a{color: red;}");
        assert_eq!(sheet("} a { b: c } @media x { d } e { f: g }"), "} a{b: c;}@media x{}e{f: g;}");
        assert_eq!(sheet("a:is({;}) { b: (;}) ; c: d } @x y"), "a:is({;}){b: (;});c: d;}@x y;");
        let d = parse_declarations("color: red; margin : 0 auto !important; ; bogus");
        assert_eq!(d.iter().map(|d| (d.name.as_str(), d.important)).collect::<Vec<_>>(), [("color", false), ("margin", true)]);
        assert_eq!(d[1].value, vec![Cv::Tok(Tok::Number(0.0, true)), Cv::Tok(Tok::Ws), Cv::Tok(Tok::Ident(s("auto")))]);
    }

    #[test]
    fn nested_rules() {
        let css = "color: red; &:hover { color: blue } a:hover, b { x: y; } @media print { color: green } --v: { a: b }; top: 0";
        assert_eq!(parse_declarations(css).iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["color", "--v", "top"]);
        assert_eq!(sheet(&alloc::format!(".a {{{css}}}")), ".a{color: red;&:hover{color: blue;}a:hover, b{x: y;}@media print{color: green;}--v: { a: b };top: 0;}");
        // Annidamento smisurato: niente crollo della pila.
        assert_eq!(sheet(&alloc::format!("a {{ b: {} }}", "(".repeat(100_000))).len(), 100_009);
    }

    #[test]
    fn style_attribute_and_recovery() {
        let d = parse_declarations("color: blue; background: url(a.png) no-repeat; x; :y; width: calc(100% - 2px)");
        assert_eq!(d.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["color", "background", "width"]);
        assert!(matches!(&d[2].value[0], Cv::Func(n, _) if n == "calc"));
    }
}
