//! Lessico di JavaScript, un simbolo alla volta: è il parser a sapere se una `/` divide o apre
//! un'espressione regolare e quando riprende un template.
use super::uni;
use super::value::{Atoms, Str};
use alloc::format;
use alloc::string::String;

macro_rules! words {
    ($($id:ident $s:literal)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Debug)]
        #[repr(u8)]
        pub enum Kw { No, $($id),* }
        const WORDS: &[(&str, Kw)] = &[$(($s, Kw::$id)),*];
    };
}
// Prima quelle sempre riservate (fino a `With`), poi quelle riservate solo in modalità strict (fino a
// `Yield`), infine le parole che contano solo in certi posti.
words! {
    Break "break" Case "case" Catch "catch" Class "class" Const "const" Continue "continue" Debugger "debugger"
    Default "default" Delete "delete" Do "do" Else "else" Enum "enum" Export "export" Extends "extends"
    False "false" Finally "finally" For "for" Function "function" If "if" Import "import" In "in"
    Instanceof "instanceof" New "new" Null "null" Return "return" Super "super" Switch "switch" This "this"
    Throw "throw" True "true" Try "try" Typeof "typeof" Var "var" Void "void" While "while" With "with"
    Implements "implements" Interface "interface" Let "let" Package "package" Private "private"
    Protected "protected" Public "public" Static "static" Yield "yield"
    Await "await" Async "async" Of "of" Get "get" Set "set" As "as" From "from" Eval "eval" Arguments "arguments"
}

/// Segna nella tabella dei nomi le parole del linguaggio.
pub fn mark_words(a: &mut Atoms) {
    for (s, k) in WORDS {
        a.get(s).kw.set(*k as u8);
    }
}

/// Un segno di punteggiatura (fino a 4 byte) in un numero.
pub const fn p(s: &str) -> u32 {
    let b = s.as_bytes();
    let (mut r, mut i) = (0, 0);
    while i < b.len() {
        r = r << 8 | b[i] as u32;
        i += 1;
    }
    r
}

#[derive(Clone, Debug, PartialEq)]
pub enum T {
    Eof,
    Num(f64),
    Big(Str),
    Str(Str),
    Id(Str),
    /// `#nome`
    Priv(Str),
    /// Pezzo di template: testo (se le sequenze sono valide), testo grezzo, è l'ultimo.
    Tpl(Option<Str>, Str, bool),
    Re(Str, Str),
    P(u32),
}

#[derive(Clone)]
pub struct Tok {
    pub t: T,
    /// Primo byte, e fine del simbolo prima.
    pub pos: u32,
    pub end: u32,
    /// Preceduto da un a capo.
    pub nl: bool,
    /// Identificatore scritto con `\u…` (non è mai una parola chiave) o testo con sequenze.
    pub esc: bool,
    /// Numero o testo con ottali vecchio stile (vietati in strict).
    pub octal: bool,
    /// Fine di questo simbolo.
    pub i: usize,
}

pub struct Lex<'a> {
    pub s: &'a str,
    b: &'a [u8],
    pub k: Tok,
    pub atoms: &'a mut Atoms,
    pub module: bool,
}

type R<X> = Result<X, String>;

/// Lettere che si riconoscono al volo; per le altre c'è la tabella.
fn letter(c: char) -> bool {
    matches!(c, 'a'..='z' | 'A'..='Z' | '$' | '_' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{2c1}' | '\u{388}'..='\u{3f5}' | '\u{400}'..='\u{481}' | '\u{4e00}'..='\u{9fff}')
        && c.is_alphabetic() | c.is_ascii()
}
fn in_table(c: char, name: &str) -> bool {
    c as u32 >= 0xaa && uni::property(name).is_some_and(|r| r.iter().any(|x| x.0 <= c as u32 && c as u32 <= x.1))
}
pub fn id_start(c: char) -> bool {
    letter(c) || in_table(c, "ID_Start")
}
pub fn id_part(c: char) -> bool {
    letter(c) || c.is_ascii_digit() || matches!(c, '\u{200c}' | '\u{200d}') || in_table(c, "ID_Continue")
}
pub fn is_space(c: char) -> bool {
    matches!(c, '\t' | '\u{b}' | '\u{c}' | ' ' | '\u{a0}' | '\u{feff}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}') || is_nl(c)
}
pub fn is_nl(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// Aggiunge un'unità o un punto di codice; due surrogati di fila diventano un carattere solo.
fn push(out: &mut String, v: u32) {
    if (0xDC00..0xE000).contains(&v) {
        if let Some(h) = out.chars().last().map(super::value::code_point).filter(|h| (0xD800..0xDC00).contains(h)) {
            out.pop();
            return super::value::push_point(out, 0x10000 + ((h - 0xD800) << 10) + v - 0xDC00);
        }
    }
    super::value::push_point(out, v);
}

impl<'a> Lex<'a> {
    pub fn new(s: &'a str, atoms: &'a mut Atoms, module: bool) -> Lex<'a> {
        let i = if s.starts_with("#!") { s.find(is_nl).unwrap_or(s.len()) } else { 0 };
        Lex { s, b: s.as_bytes(), k: Tok { t: T::Eof, pos: 0, end: 0, nl: true, esc: false, octal: false, i }, atoms, module }
    }
    fn at(&self, i: usize) -> u8 {
        self.b.get(i).copied().unwrap_or(0)
    }
    fn chr(&self, i: usize) -> Option<char> {
        self.s.get(i..)?.chars().next()
    }
    fn err<X>(&self, m: &str) -> R<X> {
        Err(String::from(m))
    }
    /// Nome o testo breve: nella tabella dei nomi; quelli lunghi restano fuori.
    fn text(&mut self, s: &str) -> Str {
        if s.len() <= 64 { self.atoms.get(s) } else { s.into() }
    }

    fn space(&mut self) -> R<()> {
        loop {
            let i = self.k.i;
            match self.at(i) {
                b' ' | b'\t' | 0xb | 0xc => self.k.i += 1,
                b'\n' | b'\r' => {
                    self.k.nl = true;
                    self.k.i += 1;
                }
                b'/' if self.at(i + 1) == b'/' => self.line(),
                b'/' if self.at(i + 1) == b'*' => {
                    let Some(n) = self.s[i + 2..].find("*/") else { return self.err("Invalid or unexpected token") };
                    self.k.nl |= self.s[i + 2..i + 2 + n].contains(is_nl);
                    self.k.i += n + 4;
                }
                b'<' if !self.module && self.b[i..].starts_with(b"<!--") => self.line(),
                b'-' if self.k.nl && !self.module && self.b[i..].starts_with(b"-->") => self.line(),
                c if c >= 128 => match self.chr(i) {
                    Some(c) if is_space(c) => {
                        self.k.nl |= is_nl(c);
                        self.k.i += c.len_utf8();
                    }
                    _ => return Ok(()),
                },
                _ => return Ok(()),
            }
        }
    }
    fn line(&mut self) {
        self.k.i += self.s[self.k.i..].find(is_nl).unwrap_or(self.b.len() - self.k.i);
    }

    pub fn next(&mut self) -> R<()> {
        self.k.end = self.k.i as u32;
        (self.k.nl, self.k.esc, self.k.octal) = (self.k.i == 0, false, false);
        self.space()?;
        let i = self.k.i;
        self.k.pos = i as u32;
        let c = self.at(i);
        self.k.t = match c {
            b'a'..=b'z' | b'A'..=b'Z' | b'$' | b'_' | b'\\' | 128.. => T::Id(self.ident()?),
            b'0'..=b'9' => self.number()?,
            b'.' if self.at(i + 1).is_ascii_digit() => self.number()?,
            b'"' | b'\'' => self.string(c)?,
            b'`' => self.tpl()?,
            b'#' => {
                self.k.i += 1;
                let n = self.ident()?;
                T::Priv(self.atoms.get(&format!("#{n}")))
            }
            0 if i >= self.b.len() => T::Eof,
            _ => {
                let n = self.punct();
                if n == 0 {
                    return self.err("Invalid or unexpected token");
                }
                self.k.i += n;
                T::P(p(&self.s[i..i + n]))
            }
        };
        Ok(())
    }

    fn punct(&self) -> usize {
        let i = self.k.i;
        let (c, d, e) = (self.at(i), self.at(i + 1), self.at(i + 2));
        match c {
            b'{' | b'}' | b'(' | b')' | b'[' | b']' | b';' | b',' | b'~' | b':' => 1,
            b'.' => if d == b'.' && e == b'.' { 3 } else { 1 },
            b'=' => match (d, e) {
                (b'=', b'=') => 3,
                (b'=' | b'>', _) => 2,
                _ => 1,
            },
            b'!' => if d != b'=' { 1 } else if e == b'=' { 3 } else { 2 },
            b'+' | b'-' => if d == c || d == b'=' { 2 } else { 1 },
            b'*' | b'&' | b'|' => if d == c { if e == b'=' { 3 } else { 2 } } else if d == b'=' { 2 } else { 1 },
            b'/' | b'%' | b'^' => if d == b'=' { 2 } else { 1 },
            b'<' => if d == b'<' { if e == b'=' { 3 } else { 2 } } else if d == b'=' { 2 } else { 1 },
            b'>' => {
                let n = self.b[i..].iter().take(3).take_while(|x| **x == b'>').count();
                n + (self.at(i + n) == b'=') as usize
            }
            b'?' => match d {
                b'?' => if e == b'=' { 3 } else { 2 },
                b'.' if !e.is_ascii_digit() => 2,
                _ => 1,
            },
            _ => 0,
        }
    }

    fn ident(&mut self) -> R<Str> {
        let s = self.k.i;
        let mut i = s;
        while matches!(self.at(i), b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'$' | b'_') {
            i += 1;
        }
        if self.at(i) < 128 && self.at(i) != b'\\' {
            if i == s || self.b[s].is_ascii_digit() {
                return self.err("Invalid or unexpected token");
            }
            self.k.i = i;
            return Ok(self.atoms.get(&self.s[s..i]));
        }
        // con le fughe il nome si riscrive: `n` arriva fino a `from`
        let (mut n, mut from) = (String::new(), s);
        while let Some(mut c) = self.chr(i) {
            let (esc, mut len) = (c == '\\', c.len_utf8());
            if esc {
                self.k.esc = true;
                self.k.i = i + 1;
                if self.at(i + 1) != b'u' {
                    return self.err("Invalid Unicode escape sequence");
                }
                let v = self.unicode()?;
                c = char::from_u32(v).unwrap_or('\0');
                len = self.k.i - i;
                if !id_part(c) {
                    return self.err("Invalid Unicode escape sequence");
                }
            }
            if !(if i == s { id_start(c) } else { id_part(c) }) {
                break;
            }
            if esc {
                n.push_str(&self.s[from..i]);
                n.push(c);
                from = i + len;
            }
            i += len;
        }
        if i == s {
            return self.err("Invalid or unexpected token");
        }
        self.k.i = i;
        if from == s {
            return Ok(self.atoms.get(&self.s[s..i]));
        }
        n.push_str(&self.s[from..i]);
        Ok(self.atoms.get(&n))
    }

    /// `uXXXX` o `u{…}` (l'indice è sulla `u`).
    fn unicode(&mut self) -> R<u32> {
        let i = self.k.i + 1;
        let (a, b, end) = if self.at(i) == b'{' {
            let n = self.s[i..].find('}').unwrap_or(0);
            (i + 1, i + n, i + n + 1)
        } else {
            (i, i + 4, i + 4)
        };
        let ok = self.b.get(a..b).filter(|h| !h.is_empty() && h.iter().all(u8::is_ascii_hexdigit));
        match ok.and_then(|_| u32::from_str_radix(self.s[a..b].trim_start_matches('0'), 16).ok().or(self.s[a..b].bytes().all(|c| c == b'0').then_some(0))) {
            Some(v) if v <= 0x10FFFF => {
                self.k.i = end;
                Ok(v)
            }
            _ => self.err("Invalid Unicode escape sequence"),
        }
    }

    fn number(&mut self) -> R<T> {
        let s = self.k.i;
        let mut i = s;
        let digits = |me: &Self, mut i: usize, r: u32| -> R<usize> {
            let a = i;
            while (me.at(i) as char).is_digit(r) || (me.at(i) == b'_' && i > a && me.at(i - 1) != b'_' && (me.at(i + 1) as char).is_digit(r)) {
                i += 1;
            }
            Ok(i)
        };
        let radix = match self.at(i + 1) | 32 {
            b'x' => 16,
            b'o' => 8,
            b'b' => 2,
            _ => 10,
        };
        // leggere un `BigInt` costa il quadrato delle cifre: sedicimila bastano a chi li scrive a mano
        let big = |it: &Self, i: usize| if i - s > 1 << 14 { it.err("Invalid BigInt syntax") } else { Ok(T::Big(it.s[s..i].replace('_', "").into())) };
        let t;
        if self.b[s] == b'0' && self.at(s + 1) == b'_' {
            return self.err("Numeric separator can not be used after leading 0");
        }
        if self.b[s] == b'0' && radix != 10 {
            i = digits(self, s + 2, radix)?;
            if i == s + 2 {
                return self.err("Invalid or unexpected token");
            }
            let txt = &self.s[s + 2..i];
            if self.at(i) == b'n' {
                t = big(self, i)?;
                i += 1;
            } else {
                t = T::Num(txt.bytes().filter(|c| *c != b'_').fold(0.0, |v, c| v * radix as f64 + (c as char).to_digit(radix).unwrap_or(0) as f64));
            }
        } else if self.b[s] == b'0' && self.at(s + 1).is_ascii_digit() {
            // ottale vecchio stile (`010`), o decimale con lo zero davanti (`089`)
            self.k.octal = true;
            i = digits(self, s, 10)?;
            let txt = &self.s[s..i];
            if txt.contains('_') {
                return self.err("Numeric separator can not be used after leading 0");
            }
            let oct = txt.bytes().all(|c| c < b'8');
            if !oct {
                if self.at(i) == b'.' {
                    i = digits(self, i + 1, 10)?;
                }
                i = self.exp(i);
            }
            t = T::Num(if oct { txt.bytes().fold(0.0, |v, c| v * 8.0 + (c - b'0') as f64) } else { self.s[s..i].parse().unwrap_or(f64::NAN) });
        } else {
            i = digits(self, i, 10)?;
            if self.at(i) == b'n' {
                t = big(self, i)?;
                i += 1;
            } else {
                if self.at(i) == b'.' {
                    if self.at(i + 1) == b'_' {
                        return self.err("Invalid or unexpected token");
                    }
                    i = digits(self, i + 1, 10)?;
                }
                i = self.exp(i);
                let txt = &self.s[s..i];
                t = T::Num(match txt.len() {
                    1..=9 if txt.bytes().all(|c| c.is_ascii_digit()) => txt.bytes().fold(0u32, |v, c| v * 10 + (c - b'0') as u32) as f64,
                    _ if txt.contains('_') => txt.replace('_', "").parse().unwrap_or(f64::NAN),
                    _ => txt.parse().unwrap_or(f64::NAN),
                });
            }
        }
        if self.at(i).is_ascii_digit() || self.at(i) == b'_' || self.at(i) == b'\\' || self.chr(i).is_some_and(id_start) {
            return self.err("Invalid or unexpected token");
        }
        self.k.i = i;
        Ok(t)
    }
    /// Salta l'esponente, se c'è.
    fn exp(&self, i: usize) -> usize {
        if self.at(i) | 32 != b'e' {
            return i;
        }
        let j = i + 1 + matches!(self.at(i + 1), b'+' | b'-') as usize;
        let mut e = j;
        while self.at(e).is_ascii_digit() || (self.at(e) == b'_' && e > j && self.at(e + 1).is_ascii_digit()) {
            e += 1;
        }
        if e == j { i } else { e }
    }

    fn string(&mut self, q: u8) -> R<T> {
        let s = self.k.i + 1;
        let mut i = s;
        while !matches!(self.at(i), b'\\' | b'\n' | b'\r' | 0) && self.at(i) != q {
            i += 1;
        }
        if self.at(i) == q {
            self.k.i = i + 1;
            let t = &self.s[s..i];
            return Ok(T::Str(self.text(t)));
        }
        self.k.esc = true;
        let mut out = String::from(&self.s[s..i]);
        loop {
            let Some(c) = self.chr(i) else { return self.err("Invalid or unexpected token") };
            i += c.len_utf8();
            match c {
                _ if c as u32 == q as u32 => break,
                '\n' | '\r' => return self.err("Invalid or unexpected token"),
                '\\' => {
                    self.k.i = i;
                    self.escape(&mut out, false)?;
                    i = self.k.i;
                }
                c => out.push(c),
            }
        }
        self.k.i = i;
        Ok(T::Str(self.text(&out)))
    }

    /// Sequenza dopo la `\` (l'indice è sul carattere dopo).
    fn escape(&mut self, out: &mut String, tpl: bool) -> R<()> {
        let Some(c) = self.chr(self.k.i) else { return self.err("Invalid or unexpected token") };
        let i = self.k.i;
        self.k.i += c.len_utf8();
        out.push(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            '0'..='9' => {
                if c == '0' && !self.at(i + 1).is_ascii_digit() {
                    out.push('\0');
                    return Ok(());
                }
                if tpl {
                    return self.err("Octal escape sequences are not allowed in template strings");
                }
                self.k.octal = true;
                if c >= '8' {
                    out.push(c);
                    return Ok(());
                }
                let mut v = c as u32 - 48;
                while matches!(self.at(self.k.i), b'0'..=b'7') && v * 8 + (self.at(self.k.i) as u32 - 48) < 256 {
                    v = v * 8 + self.at(self.k.i) as u32 - 48;
                    self.k.i += 1;
                }
                char::from_u32(v).unwrap_or('\0')
            }
            'x' => match self.b.get(i + 1..i + 3).filter(|h| h.iter().all(u8::is_ascii_hexdigit)) {
                Some(_) => {
                    self.k.i = i + 3;
                    char::from_u32(u32::from_str_radix(&self.s[i + 1..i + 3], 16).unwrap_or(0)).unwrap_or('\0')
                }
                None => return self.err("Invalid hexadecimal escape sequence"),
            },
            'u' => {
                self.k.i = i;
                let v = self.unicode()?;
                push(out, v);
                return Ok(());
            }
            '\r' => {
                if self.at(i + 1) == b'\n' {
                    self.k.i += 1;
                }
                return Ok(());
            }
            '\n' | '\u{2028}' | '\u{2029}' => return Ok(()),
            c => c,
        });
        Ok(())
    }

    /// Pezzo di template: l'indice è sull'apice inverso o sulla `}` che chiude un'espressione.
    fn tpl(&mut self) -> R<T> {
        self.k.i += 1;
        let s = self.k.i;
        let (mut out, mut ok, mut i) = (String::new(), true, s);
        let end = loop {
            let Some(c) = self.chr(i) else { return self.err("Unterminated template literal") };
            i += c.len_utf8();
            match c {
                '`' => break true,
                '$' if self.at(i) == b'{' => break false,
                '\\' => {
                    self.k.i = i;
                    ok &= self.escape(&mut out, true).is_ok();
                    i = self.k.i.max(i + 1);
                    while !self.s.is_char_boundary(i) {
                        i += 1;
                    }
                }
                '\r' => {
                    if self.at(i) == b'\n' {
                        i += 1;
                    }
                    out.push('\n');
                }
                c => out.push(c),
            }
        };
        self.k.i = i + !end as usize;
        let raw = &self.s[s..i - 1];
        let raw: Str = if raw.contains('\r') { raw.replace("\r\n", "\n").replace('\r', "\n").into() } else { self.text(raw) };
        let out = ok.then(|| self.text(&out));
        Ok(T::Tpl(out, raw, end))
    }
    /// Dopo la `}` (simbolo corrente) il template riprende.
    pub fn tpl_next(&mut self) -> R<()> {
        self.k.i = self.k.pos as usize;
        self.k.t = self.tpl()?;
        Ok(())
    }

    /// La `/` (o `/=`) corrente apre un'espressione regolare.
    pub fn regex(&mut self) -> R<()> {
        let s = self.k.pos as usize + 1;
        let (mut i, mut class) = (s, false);
        loop {
            let Some(c) = self.chr(i) else { return self.err("Invalid regular expression: missing /") };
            i += c.len_utf8();
            match c {
                '/' if !class => break,
                '[' => class = true,
                ']' => class = false,
                '\\' => i += self.chr(i).filter(|c| !is_nl(*c)).map_or(0, char::len_utf8),
                c if is_nl(c) => return self.err("Invalid regular expression: missing /"),
                _ => {}
            }
        }
        let f = i;
        if f - s > 1 << 20 {
            return self.err("Invalid regular expression: Regular expression too large");
        }
        while let Some(c) = self.chr(i).filter(|c| id_part(*c)) {
            i += c.len_utf8();
        }
        if self.at(i) == b'\\' {
            return self.err("Invalid regular expression flags");
        }
        self.k.i = i;
        self.k.t = T::Re(self.s[s..f - 1].into(), self.s[f..i].into());
        Ok(())
    }

    /// Parola chiave corrente (`Kw::No` se non lo è, o se è scritta con sequenze).
    pub fn kw(&self) -> Kw {
        match &self.k.t {
            T::Id(s) if !self.k.esc => word(s),
            _ => Kw::No,
        }
    }
}

/// Parola del linguaggio scritta in un nome della tabella.
pub fn word(s: &Str) -> Kw {
    match s.kw.get() {
        0 => Kw::No,
        n => WORDS[n as usize - 1].1,
    }
}
