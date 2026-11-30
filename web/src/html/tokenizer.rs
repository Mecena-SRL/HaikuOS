//! Tokenizer HTML secondo lo standard (§13.2.5 "Tokenization"), con tutti gli stati:
//! dati, RCDATA, RAWTEXT, script (anche escaped e double-escaped), PLAINTEXT, tag, attributi,
//! commenti, DOCTYPE, CDATA e riferimenti a carattere con nome e numerici.
//!
//! L'input è disponibile per intero: i riferimenti a carattere guardano avanti invece di usare
//! gli stati "named/numeric character reference", con lo stesso risultato. Gli errori di parsing
//! vengono registrati con i codici della specifica (es. `eof-in-tag`).

use super::entities::ENTITIES;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Doctype { name: Option<String>, public_id: Option<String>, system_id: Option<String>, force_quirks: bool },
    StartTag { name: String, attrs: Vec<Attribute>, self_closing: bool },
    EndTag { name: String },
    Comment(String),
    Char(char),
    Eof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Data,
    Rcdata,
    Rawtext,
    ScriptData,
    Plaintext,
    TagOpen,
    EndTagOpen,
    TagName,
    RcdataLessThan,
    RcdataEndTagOpen,
    RcdataEndTagName,
    RawtextLessThan,
    RawtextEndTagOpen,
    RawtextEndTagName,
    ScriptDataLessThan,
    ScriptDataEndTagOpen,
    ScriptDataEndTagName,
    ScriptDataEscapeStart,
    ScriptDataEscapeStartDash,
    ScriptDataEscaped,
    ScriptDataEscapedDash,
    ScriptDataEscapedDashDash,
    ScriptDataEscapedLessThan,
    ScriptDataEscapedEndTagOpen,
    ScriptDataEscapedEndTagName,
    ScriptDataDoubleEscapeStart,
    ScriptDataDoubleEscaped,
    ScriptDataDoubleEscapedDash,
    ScriptDataDoubleEscapedDashDash,
    ScriptDataDoubleEscapedLessThan,
    ScriptDataDoubleEscapeEnd,
    BeforeAttrName,
    AttrName,
    AfterAttrName,
    BeforeAttrValue,
    AttrValueDouble,
    AttrValueSingle,
    AttrValueUnquoted,
    AfterAttrValueQuoted,
    SelfClosingStartTag,
    BogusComment,
    MarkupDeclarationOpen,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentLessThan,
    CommentLessThanBang,
    CommentLessThanBangDash,
    CommentLessThanBangDashDash,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    Doctype,
    BeforeDoctypeName,
    DoctypeName,
    AfterDoctypeName,
    AfterDoctypePublicKeyword,
    BeforeDoctypePublicId,
    DoctypePublicIdDouble,
    DoctypePublicIdSingle,
    AfterDoctypePublicId,
    BetweenDoctypePublicAndSystem,
    AfterDoctypeSystemKeyword,
    BeforeDoctypeSystemId,
    DoctypeSystemIdDouble,
    DoctypeSystemIdSingle,
    AfterDoctypeSystemId,
    BogusDoctype,
    CdataSection,
    CdataSectionBracket,
    CdataSectionEnd,
}

#[derive(Default)]
struct Tag {
    end: bool,
    name: String,
    attrs: Vec<Attribute>,
    self_closing: bool,
}

#[derive(Default)]
struct Doctype {
    name: Option<String>,
    public_id: Option<String>,
    system_id: Option<String>,
    force_quirks: bool,
}

pub struct Tokenizer {
    input: Vec<char>,
    pos: usize,
    /// L'ultimo `consume` ha restituito EOF (il "reconsume" non deve arretrare).
    at_eof: bool,
    pub state: State,
    queue: VecDeque<Token>,
    tag: Tag,
    attr_name: String,
    attr_value: String,
    attr_open: bool,
    comment: String,
    doctype: Doctype,
    temp: String,
    last_start_tag: String,
    /// Impostato dal tree builder: il nodo corrente aggiustato non è HTML (CDATA ammesso).
    pub allow_cdata: bool,
    pub errors: Vec<&'static str>,
    done: bool,
}

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{c}' | ' ')
}

/// Sostituzioni dei riferimenti numerici 0x80..0x9F (windows-1252), §13.2.5.80.
fn c1_replacement(n: u32) -> Option<char> {
    let t: [u16; 32] = [
        0x20ac, 0, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017d,
        0, 0, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0,
        0x017e, 0x0178,
    ];
    if (0x80..=0x9f).contains(&n) {
        let v = t[(n - 0x80) as usize];
        if v != 0 {
            return char::from_u32(v as u32);
        }
    }
    None
}

fn is_noncharacter(n: u32) -> bool {
    (0xfdd0..=0xfdef).contains(&n) || (n & 0xfffe) == 0xfffe
}

fn lookup_entity(name: &str) -> Option<&'static str> {
    ENTITIES.binary_search_by(|(k, _)| (*k).cmp(name)).ok().map(|i| ENTITIES[i].1)
}

impl Tokenizer {
    pub fn new(input: &str) -> Self {
        // Pre-elaborazione del flusso: CRLF e CR diventano LF (§13.2.3.5).
        let mut chars = Vec::with_capacity(input.len());
        let mut it = input.chars().peekable();
        while let Some(c) = it.next() {
            if c == '\r' {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                chars.push('\n');
            } else {
                chars.push(c);
            }
        }
        Self {
            input: chars,
            pos: 0,
            at_eof: false,
            state: State::Data,
            queue: VecDeque::new(),
            tag: Tag::default(),
            attr_name: String::new(),
            attr_value: String::new(),
            attr_open: false,
            comment: String::new(),
            doctype: Doctype::default(),
            temp: String::new(),
            last_start_tag: String::new(),
            allow_cdata: false,
            errors: Vec::new(),
            done: false,
        }
    }

    /// Per i test del tokenizer: stato iniziale e ultimo tag di apertura.
    pub fn set_last_start_tag(&mut self, name: &str) {
        self.last_start_tag = String::from(name);
    }

    fn consume(&mut self) -> Option<char> {
        match self.input.get(self.pos) {
            Some(&c) => {
                self.pos += 1;
                self.at_eof = false;
                Some(c)
            }
            None => {
                self.at_eof = true;
                None
            }
        }
    }

    fn reconsume(&mut self, s: State) {
        if !self.at_eof {
            self.pos -= 1;
        }
        self.state = s;
    }

    fn peek_matches(&self, s: &str, ci: bool) -> bool {
        let mut i = self.pos;
        for c in s.chars() {
            match self.input.get(i) {
                Some(&x) if x == c || (ci && x.to_ascii_lowercase() == c) => i += 1,
                _ => return false,
            }
        }
        true
    }

    fn err(&mut self, e: &'static str) {
        self.errors.push(e);
    }

    fn emit(&mut self, t: Token) {
        self.queue.push_back(t);
    }

    fn emit_char(&mut self, c: char) {
        self.queue.push_back(Token::Char(c));
    }

    fn emit_str(&mut self, s: &str) {
        for c in s.chars() {
            self.emit_char(c);
        }
    }

    fn new_tag(&mut self, end: bool) {
        self.tag = Tag { end, ..Tag::default() };
        self.attr_open = false;
    }

    fn start_attr(&mut self) {
        self.finish_attr();
        self.attr_open = true;
    }

    fn finish_attr(&mut self) {
        if self.attr_open {
            self.attr_open = false;
            let name = core::mem::take(&mut self.attr_name);
            let value = core::mem::take(&mut self.attr_value);
            if self.tag.attrs.iter().any(|a| a.name == name) {
                self.err("duplicate-attribute");
            } else {
                self.tag.attrs.push(Attribute { name, value });
            }
        }
    }

    fn emit_tag(&mut self) {
        self.finish_attr();
        let t = core::mem::take(&mut self.tag);
        if t.end {
            if !t.attrs.is_empty() {
                self.err("end-tag-with-attributes");
            }
            if t.self_closing {
                self.err("end-tag-with-trailing-solidus");
            }
            self.emit(Token::EndTag { name: t.name });
        } else {
            self.last_start_tag = t.name.clone();
            self.emit(Token::StartTag { name: t.name, attrs: t.attrs, self_closing: t.self_closing });
        }
    }

    fn emit_comment(&mut self) {
        let c = core::mem::take(&mut self.comment);
        self.emit(Token::Comment(c));
    }

    fn emit_doctype(&mut self) {
        let d = core::mem::take(&mut self.doctype);
        self.emit(Token::Doctype {
            name: d.name,
            public_id: d.public_id,
            system_id: d.system_id,
            force_quirks: d.force_quirks,
        });
    }

    fn appropriate_end_tag(&self) -> bool {
        self.tag.end && !self.last_start_tag.is_empty() && self.tag.name == self.last_start_tag
    }

    /// Prossimo token. Dopo `Eof` continua a restituire `Eof`.
    pub fn next_token(&mut self) -> Token {
        while self.queue.is_empty() {
            if self.done {
                return Token::Eof;
            }
            self.step();
        }
        self.queue.pop_front().unwrap()
    }

    /// Riferimento a carattere dopo `&` (già consumato). Restituisce il testo da emettere.
    fn char_ref(&mut self, in_attr: bool) -> String {
        let mut out = String::new();
        match self.input.get(self.pos) {
            Some(&c) if c.is_ascii_alphanumeric() => {
                // Corrispondenza più lunga nella tabella (nomi lunghi al massimo 32 caratteri).
                let mut cand = String::new();
                let mut best: Option<(usize, &'static str)> = None;
                for i in 0..32 {
                    match self.input.get(self.pos + i) {
                        Some(&x) if x.is_ascii_alphanumeric() || x == ';' => {
                            cand.push(x);
                            if let Some(v) = lookup_entity(&cand) {
                                best = Some((cand.len(), v));
                            }
                            if x == ';' {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                match best {
                    Some((len, value)) => {
                        let ends_semicolon = self.input[self.pos + len - 1] == ';';
                        let next = self.input.get(self.pos + len).copied();
                        if in_attr && !ends_semicolon && matches!(next, Some(n) if n == '=' || n.is_ascii_alphanumeric())
                        {
                            // Forma storica dentro un attributo: resta testo (`?a=1&copy=2`).
                            out.push('&');
                            for _ in 0..len {
                                out.push(self.input[self.pos]);
                                self.pos += 1;
                            }
                            return out;
                        }
                        if !ends_semicolon {
                            self.err("missing-semicolon-after-character-reference");
                        }
                        self.pos += len;
                        out.push_str(value);
                    }
                    None => {
                        // "Ambiguous ampersand": il testo resta com'è.
                        out.push('&');
                        let mut i = self.pos;
                        while matches!(self.input.get(i), Some(c) if c.is_ascii_alphanumeric()) {
                            i += 1;
                        }
                        if self.input.get(i) == Some(&';') {
                            self.err("unknown-named-character-reference");
                        }
                    }
                }
            }
            Some('#') => {
                let start = self.pos;
                self.pos += 1;
                let hex = matches!(self.input.get(self.pos), Some('x' | 'X'));
                if hex {
                    self.pos += 1;
                }
                let radix = if hex { 16 } else { 10 };
                let mut value: u32 = 0;
                let mut digits = 0;
                while let Some(d) = self.input.get(self.pos).and_then(|c| c.to_digit(radix)) {
                    value = value.saturating_mul(radix).saturating_add(d).min(0x11_0000);
                    self.pos += 1;
                    digits += 1;
                }
                if digits == 0 {
                    self.err("absence-of-digits-in-numeric-character-reference");
                    self.pos = start;
                    out.push('&');
                    return out;
                }
                if self.input.get(self.pos) == Some(&';') {
                    self.pos += 1;
                } else {
                    self.err("missing-semicolon-after-character-reference");
                }
                let c = if value == 0 {
                    self.err("null-character-reference");
                    '\u{fffd}'
                } else if value > 0x10ffff {
                    self.err("character-reference-outside-unicode-range");
                    '\u{fffd}'
                } else if (0xd800..=0xdfff).contains(&value) {
                    self.err("surrogate-character-reference");
                    '\u{fffd}'
                } else {
                    if is_noncharacter(value) {
                        self.err("noncharacter-character-reference");
                    }
                    let control = value == 0x0d
                        || ((value < 0x20 || (0x7f..=0x9f).contains(&value)) && !matches!(value, 0x09 | 0x0a | 0x0c | 0x20));
                    if control {
                        self.err("control-character-reference");
                    }
                    c1_replacement(value).unwrap_or_else(|| char::from_u32(value).unwrap_or('\u{fffd}'))
                };
                out.push(c);
            }
            _ => out.push('&'),
        }
        out
    }

    fn step(&mut self) {
        use State as S;
        let c = self.consume();
        match self.state {
            S::Data => match c {
                Some('&') => {
                    let s = self.char_ref(false);
                    self.emit_str(&s);
                }
                Some('<') => self.state = S::TagOpen,
                Some('\0') => {
                    self.err("unexpected-null-character");
                    self.emit_char('\0');
                }
                Some(x) => self.emit_char(x),
                None => self.eof(),
            },
            S::Rcdata => match c {
                Some('&') => {
                    let s = self.char_ref(false);
                    self.emit_str(&s);
                }
                Some('<') => self.state = S::RcdataLessThan,
                Some('\0') => self.null_replace(),
                Some(x) => self.emit_char(x),
                None => self.eof(),
            },
            S::Rawtext => match c {
                Some('<') => self.state = S::RawtextLessThan,
                Some('\0') => self.null_replace(),
                Some(x) => self.emit_char(x),
                None => self.eof(),
            },
            S::ScriptData => match c {
                Some('<') => self.state = S::ScriptDataLessThan,
                Some('\0') => self.null_replace(),
                Some(x) => self.emit_char(x),
                None => self.eof(),
            },
            S::Plaintext => match c {
                Some('\0') => self.null_replace(),
                Some(x) => self.emit_char(x),
                None => self.eof(),
            },
            S::TagOpen => match c {
                Some('!') => self.state = S::MarkupDeclarationOpen,
                Some('/') => self.state = S::EndTagOpen,
                Some(x) if x.is_ascii_alphabetic() => {
                    self.new_tag(false);
                    self.reconsume(S::TagName);
                }
                Some('?') => {
                    self.err("unexpected-question-mark-instead-of-tag-name");
                    self.comment.clear();
                    self.reconsume(S::BogusComment);
                }
                None => {
                    self.err("eof-before-tag-name");
                    self.emit_char('<');
                    self.eof();
                }
                Some(_) => {
                    self.err("invalid-first-character-of-tag-name");
                    self.emit_char('<');
                    self.reconsume(S::Data);
                }
            },
            S::EndTagOpen => match c {
                Some(x) if x.is_ascii_alphabetic() => {
                    self.new_tag(true);
                    self.reconsume(S::TagName);
                }
                Some('>') => {
                    self.err("missing-end-tag-name");
                    self.state = S::Data;
                }
                None => {
                    self.err("eof-before-tag-name");
                    self.emit_str("</");
                    self.eof();
                }
                Some(_) => {
                    self.err("invalid-first-character-of-tag-name");
                    self.comment.clear();
                    self.reconsume(S::BogusComment);
                }
            },
            S::TagName => match c {
                Some(x) if is_ws(x) => self.state = S::BeforeAttrName,
                Some('/') => self.state = S::SelfClosingStartTag,
                Some('>') => {
                    self.state = S::Data;
                    self.emit_tag();
                }
                Some('\0') => {
                    self.err("unexpected-null-character");
                    self.tag.name.push('\u{fffd}');
                }
                Some(x) => self.tag.name.push(x.to_ascii_lowercase()),
                None => self.eof_in_tag(),
            },
            S::RcdataLessThan | S::RawtextLessThan => {
                let (open, base) = if self.state == S::RcdataLessThan {
                    (S::RcdataEndTagOpen, S::Rcdata)
                } else {
                    (S::RawtextEndTagOpen, S::Rawtext)
                };
                if c == Some('/') {
                    self.temp.clear();
                    self.state = open;
                } else {
                    self.emit_char('<');
                    self.reconsume(base);
                }
            }
            S::RcdataEndTagOpen | S::RawtextEndTagOpen | S::ScriptDataEndTagOpen | S::ScriptDataEscapedEndTagOpen => {
                let (name, base) = match self.state {
                    S::RcdataEndTagOpen => (S::RcdataEndTagName, S::Rcdata),
                    S::RawtextEndTagOpen => (S::RawtextEndTagName, S::Rawtext),
                    S::ScriptDataEndTagOpen => (S::ScriptDataEndTagName, S::ScriptData),
                    _ => (S::ScriptDataEscapedEndTagName, S::ScriptDataEscaped),
                };
                match c {
                    Some(x) if x.is_ascii_alphabetic() => {
                        self.new_tag(true);
                        self.reconsume(name);
                    }
                    _ => {
                        self.emit_str("</");
                        self.reconsume(base);
                    }
                }
            }
            S::RcdataEndTagName | S::RawtextEndTagName | S::ScriptDataEndTagName | S::ScriptDataEscapedEndTagName => {
                let base = match self.state {
                    S::RcdataEndTagName => S::Rcdata,
                    S::RawtextEndTagName => S::Rawtext,
                    S::ScriptDataEndTagName => S::ScriptData,
                    _ => S::ScriptDataEscaped,
                };
                match c {
                    Some(x) if is_ws(x) && self.appropriate_end_tag() => self.state = S::BeforeAttrName,
                    Some('/') if self.appropriate_end_tag() => self.state = S::SelfClosingStartTag,
                    Some('>') if self.appropriate_end_tag() => {
                        self.state = S::Data;
                        self.emit_tag();
                    }
                    Some(x) if x.is_ascii_alphabetic() => {
                        self.tag.name.push(x.to_ascii_lowercase());
                        self.temp.push(x);
                    }
                    _ => {
                        self.emit_str("</");
                        let t = core::mem::take(&mut self.temp);
                        self.emit_str(&t);
                        self.reconsume(base);
                    }
                }
            }
            S::ScriptDataLessThan => match c {
                Some('/') => {
                    self.temp.clear();
                    self.state = S::ScriptDataEndTagOpen;
                }
                Some('!') => {
                    self.state = S::ScriptDataEscapeStart;
                    self.emit_str("<!");
                }
                _ => {
                    self.emit_char('<');
                    self.reconsume(S::ScriptData);
                }
            },
            S::ScriptDataEscapeStart | S::ScriptDataEscapeStartDash => {
                if c == Some('-') {
                    self.state = if self.state == S::ScriptDataEscapeStart {
                        S::ScriptDataEscapeStartDash
                    } else {
                        S::ScriptDataEscapedDashDash
                    };
                    self.emit_char('-');
                } else {
                    self.reconsume(S::ScriptData);
                }
            }
            S::ScriptDataEscaped | S::ScriptDataDoubleEscaped => {
                let double = self.state == S::ScriptDataDoubleEscaped;
                match c {
                    Some('-') => {
                        self.state = if double { S::ScriptDataDoubleEscapedDash } else { S::ScriptDataEscapedDash };
                        self.emit_char('-');
                    }
                    Some('<') => {
                        if double {
                            self.state = S::ScriptDataDoubleEscapedLessThan;
                            self.emit_char('<');
                        } else {
                            self.state = S::ScriptDataEscapedLessThan;
                        }
                    }
                    Some('\0') => self.null_replace(),
                    Some(x) => self.emit_char(x),
                    None => {
                        self.err("eof-in-script-html-comment-like-text");
                        self.eof();
                    }
                }
            }
            S::ScriptDataEscapedDash
            | S::ScriptDataEscapedDashDash
            | S::ScriptDataDoubleEscapedDash
            | S::ScriptDataDoubleEscapedDashDash => {
                let double = matches!(self.state, S::ScriptDataDoubleEscapedDash | S::ScriptDataDoubleEscapedDashDash);
                let dashdash = matches!(self.state, S::ScriptDataEscapedDashDash | S::ScriptDataDoubleEscapedDashDash);
                let base = if double { S::ScriptDataDoubleEscaped } else { S::ScriptDataEscaped };
                match c {
                    Some('-') => {
                        if !dashdash {
                            self.state =
                                if double { S::ScriptDataDoubleEscapedDashDash } else { S::ScriptDataEscapedDashDash };
                        }
                        self.emit_char('-');
                    }
                    Some('<') => {
                        if double {
                            self.state = S::ScriptDataDoubleEscapedLessThan;
                            self.emit_char('<');
                        } else {
                            self.state = S::ScriptDataEscapedLessThan;
                        }
                    }
                    Some('>') if dashdash => {
                        self.state = S::ScriptData;
                        self.emit_char('>');
                    }
                    Some('\0') => {
                        self.state = base;
                        self.null_replace();
                    }
                    Some(x) => {
                        self.state = base;
                        self.emit_char(x);
                    }
                    None => {
                        self.err("eof-in-script-html-comment-like-text");
                        self.eof();
                    }
                }
            }
            S::ScriptDataEscapedLessThan => match c {
                Some('/') => {
                    self.temp.clear();
                    self.state = S::ScriptDataEscapedEndTagOpen;
                }
                Some(x) if x.is_ascii_alphabetic() => {
                    self.temp.clear();
                    self.emit_char('<');
                    self.reconsume(S::ScriptDataDoubleEscapeStart);
                }
                _ => {
                    self.emit_char('<');
                    self.reconsume(S::ScriptDataEscaped);
                }
            },
            S::ScriptDataDoubleEscapeStart | S::ScriptDataDoubleEscapeEnd => {
                let start = self.state == S::ScriptDataDoubleEscapeStart;
                match c {
                    Some(x) if is_ws(x) || x == '/' || x == '>' => {
                        let is_script = self.temp == "script";
                        self.state = match (start, is_script) {
                            (true, true) | (false, false) => S::ScriptDataDoubleEscaped,
                            _ => S::ScriptDataEscaped,
                        };
                        self.emit_char(x);
                    }
                    Some(x) if x.is_ascii_alphabetic() => {
                        self.temp.push(x.to_ascii_lowercase());
                        self.emit_char(x);
                    }
                    _ => self.reconsume(if start { S::ScriptDataEscaped } else { S::ScriptDataDoubleEscaped }),
                }
            }
            S::ScriptDataDoubleEscapedLessThan => {
                if c == Some('/') {
                    self.temp.clear();
                    self.state = S::ScriptDataDoubleEscapeEnd;
                    self.emit_char('/');
                } else {
                    self.reconsume(S::ScriptDataDoubleEscaped);
                }
            }
            S::BeforeAttrName => match c {
                Some(x) if is_ws(x) => {}
                Some('/' | '>') | None => self.reconsume(S::AfterAttrName),
                Some('=') => {
                    self.err("unexpected-equals-sign-before-attribute-name");
                    self.start_attr();
                    self.attr_name.push('=');
                    self.state = S::AttrName;
                }
                Some(_) => {
                    self.start_attr();
                    self.reconsume(S::AttrName);
                }
            },
            S::AttrName => match c {
                Some(x) if is_ws(x) || x == '/' || x == '>' => self.reconsume(S::AfterAttrName),
                None => self.reconsume(S::AfterAttrName),
                Some('=') => self.state = S::BeforeAttrValue,
                Some('\0') => {
                    self.err("unexpected-null-character");
                    self.attr_name.push('\u{fffd}');
                }
                Some(x) => {
                    if matches!(x, '"' | '\'' | '<') {
                        self.err("unexpected-character-in-attribute-name");
                    }
                    self.attr_name.push(x.to_ascii_lowercase());
                }
            },
            S::AfterAttrName => match c {
                Some(x) if is_ws(x) => {}
                Some('/') => self.state = S::SelfClosingStartTag,
                Some('=') => self.state = S::BeforeAttrValue,
                Some('>') => {
                    self.state = S::Data;
                    self.emit_tag();
                }
                None => self.eof_in_tag(),
                Some(_) => {
                    self.start_attr();
                    self.reconsume(S::AttrName);
                }
            },
            S::BeforeAttrValue => match c {
                Some(x) if is_ws(x) => {}
                Some('"') => self.state = S::AttrValueDouble,
                Some('\'') => self.state = S::AttrValueSingle,
                Some('>') => {
                    self.err("missing-attribute-value");
                    self.state = S::Data;
                    self.emit_tag();
                }
                _ => self.reconsume(S::AttrValueUnquoted),
            },
            S::AttrValueDouble | S::AttrValueSingle => {
                let q = if self.state == S::AttrValueDouble { '"' } else { '\'' };
                match c {
                    Some(x) if x == q => self.state = S::AfterAttrValueQuoted,
                    Some('&') => {
                        let s = self.char_ref(true);
                        self.attr_value.push_str(&s);
                    }
                    Some('\0') => {
                        self.err("unexpected-null-character");
                        self.attr_value.push('\u{fffd}');
                    }
                    Some(x) => self.attr_value.push(x),
                    None => self.eof_in_tag(),
                }
            }
            S::AttrValueUnquoted => match c {
                Some(x) if is_ws(x) => self.state = S::BeforeAttrName,
                Some('&') => {
                    let s = self.char_ref(true);
                    self.attr_value.push_str(&s);
                }
                Some('>') => {
                    self.state = S::Data;
                    self.emit_tag();
                }
                Some('\0') => {
                    self.err("unexpected-null-character");
                    self.attr_value.push('\u{fffd}');
                }
                Some(x) => {
                    if matches!(x, '"' | '\'' | '<' | '=' | '`') {
                        self.err("unexpected-character-in-unquoted-attribute-value");
                    }
                    self.attr_value.push(x);
                }
                None => self.eof_in_tag(),
            },
            S::AfterAttrValueQuoted => match c {
                Some(x) if is_ws(x) => self.state = S::BeforeAttrName,
                Some('/') => self.state = S::SelfClosingStartTag,
                Some('>') => {
                    self.state = S::Data;
                    self.emit_tag();
                }
                None => self.eof_in_tag(),
                Some(_) => {
                    self.err("missing-whitespace-between-attributes");
                    self.reconsume(S::BeforeAttrName);
                }
            },
            S::SelfClosingStartTag => match c {
                Some('>') => {
                    self.tag.self_closing = true;
                    self.state = S::Data;
                    self.emit_tag();
                }
                None => self.eof_in_tag(),
                Some(_) => {
                    self.err("unexpected-solidus-in-tag");
                    self.reconsume(S::BeforeAttrName);
                }
            },
            S::BogusComment => match c {
                Some('>') => {
                    self.state = S::Data;
                    self.emit_comment();
                }
                None => {
                    self.emit_comment();
                    self.eof();
                }
                Some('\0') => {
                    self.err("unexpected-null-character");
                    self.comment.push('\u{fffd}');
                }
                Some(x) => self.comment.push(x),
            },
            S::MarkupDeclarationOpen => {
                // Il carattere consumato fa parte della sequenza da riconoscere: si arretra.
                self.reconsume(S::MarkupDeclarationOpen);
                if self.peek_matches("--", false) {
                    self.pos += 2;
                    self.comment.clear();
                    self.state = S::CommentStart;
                } else if self.peek_matches("doctype", true) {
                    self.pos += 7;
                    self.state = S::Doctype;
                } else if self.peek_matches("[CDATA[", false) {
                    self.pos += 7;
                    if self.allow_cdata {
                        self.state = S::CdataSection;
                    } else {
                        self.err("cdata-in-html-content");
                        self.comment = String::from("[CDATA[");
                        self.state = S::BogusComment;
                    }
                } else {
                    self.err("incorrectly-opened-comment");
                    self.comment.clear();
                    self.state = S::BogusComment;
                }
            }
            S::CommentStart => match c {
                Some('-') => self.state = S::CommentStartDash,
                Some('>') => {
                    self.err("abrupt-closing-of-empty-comment");
                    self.state = S::Data;
                    self.emit_comment();
                }
                _ => self.reconsume(S::Comment),
            },
            S::CommentStartDash => match c {
                Some('-') => self.state = S::CommentEnd,
                Some('>') => {
                    self.err("abrupt-closing-of-empty-comment");
                    self.state = S::Data;
                    self.emit_comment();
                }
                None => self.eof_in_comment(),
                Some(_) => {
                    self.comment.push('-');
                    self.reconsume(S::Comment);
                }
            },
            S::Comment => match c {
                Some('<') => {
                    self.comment.push('<');
                    self.state = S::CommentLessThan;
                }
                Some('-') => self.state = S::CommentEndDash,
                Some('\0') => {
                    self.err("unexpected-null-character");
                    self.comment.push('\u{fffd}');
                }
                Some(x) => self.comment.push(x),
                None => self.eof_in_comment(),
            },
            S::CommentLessThan => match c {
                Some('!') => {
                    self.comment.push('!');
                    self.state = S::CommentLessThanBang;
                }
                Some('<') => self.comment.push('<'),
                _ => self.reconsume(S::Comment),
            },
            S::CommentLessThanBang => {
                if c == Some('-') {
                    self.state = S::CommentLessThanBangDash;
                } else {
                    self.reconsume(S::Comment);
                }
            }
            S::CommentLessThanBangDash => {
                if c == Some('-') {
                    self.state = S::CommentLessThanBangDashDash;
                } else {
                    self.reconsume(S::CommentEndDash);
                }
            }
            S::CommentLessThanBangDashDash => {
                if !matches!(c, Some('>') | None) {
                    self.err("nested-comment");
                }
                self.reconsume(S::CommentEnd);
            }
            S::CommentEndDash => match c {
                Some('-') => self.state = S::CommentEnd,
                None => self.eof_in_comment(),
                Some(_) => {
                    self.comment.push('-');
                    self.reconsume(S::Comment);
                }
            },
            S::CommentEnd => match c {
                Some('>') => {
                    self.state = S::Data;
                    self.emit_comment();
                }
                Some('!') => self.state = S::CommentEndBang,
                Some('-') => self.comment.push('-'),
                None => self.eof_in_comment(),
                Some(_) => {
                    self.comment.push_str("--");
                    self.reconsume(S::Comment);
                }
            },
            S::CommentEndBang => match c {
                Some('-') => {
                    self.comment.push_str("--!");
                    self.state = S::CommentEndDash;
                }
                Some('>') => {
                    self.err("incorrectly-closed-comment");
                    self.state = S::Data;
                    self.emit_comment();
                }
                None => self.eof_in_comment(),
                Some(_) => {
                    self.comment.push_str("--!");
                    self.reconsume(S::Comment);
                }
            },
            S::Doctype => match c {
                Some(x) if is_ws(x) => self.state = S::BeforeDoctypeName,
                Some('>') => self.reconsume(S::BeforeDoctypeName),
                None => {
                    self.err("eof-in-doctype");
                    self.doctype = Doctype { force_quirks: true, ..Doctype::default() };
                    self.emit_doctype();
                    self.eof();
                }
                Some(_) => {
                    self.err("missing-whitespace-before-doctype-name");
                    self.reconsume(S::BeforeDoctypeName);
                }
            },
            S::BeforeDoctypeName => match c {
                Some(x) if is_ws(x) => {}
                Some('>') => {
                    self.err("missing-doctype-name");
                    self.doctype = Doctype { force_quirks: true, ..Doctype::default() };
                    self.state = S::Data;
                    self.emit_doctype();
                }
                None => {
                    self.err("eof-in-doctype");
                    self.doctype = Doctype { force_quirks: true, ..Doctype::default() };
                    self.emit_doctype();
                    self.eof();
                }
                Some(x) => {
                    self.doctype = Doctype::default();
                    let ch = if x == '\0' { '\u{fffd}' } else { x.to_ascii_lowercase() };
                    self.doctype.name = Some(String::from(ch));
                    self.state = S::DoctypeName;
                }
            },
            S::DoctypeName => match c {
                Some(x) if is_ws(x) => self.state = S::AfterDoctypeName,
                Some('>') => {
                    self.state = S::Data;
                    self.emit_doctype();
                }
                None => self.eof_in_doctype(),
                Some(x) => {
                    let ch = if x == '\0' { '\u{fffd}' } else { x.to_ascii_lowercase() };
                    self.doctype.name.get_or_insert_with(String::new).push(ch);
                }
            },
            S::AfterDoctypeName => match c {
                Some(x) if is_ws(x) => {}
                Some('>') => {
                    self.state = S::Data;
                    self.emit_doctype();
                }
                None => self.eof_in_doctype(),
                Some(_) => {
                    self.reconsume(S::AfterDoctypeName);
                    if self.peek_matches("public", true) {
                        self.pos += 6;
                        self.state = S::AfterDoctypePublicKeyword;
                    } else if self.peek_matches("system", true) {
                        self.pos += 6;
                        self.state = S::AfterDoctypeSystemKeyword;
                    } else {
                        self.err("invalid-character-sequence-after-doctype-name");
                        self.doctype.force_quirks = true;
                        self.pos += 1;
                        self.state = S::BogusDoctype;
                    }
                }
            },
            S::AfterDoctypePublicKeyword | S::BeforeDoctypePublicId => {
                let after_kw = self.state == S::AfterDoctypePublicKeyword;
                match c {
                    Some(x) if is_ws(x) => {
                        if after_kw {
                            self.state = S::BeforeDoctypePublicId;
                        }
                    }
                    Some(q @ ('"' | '\'')) => {
                        if after_kw {
                            self.err("missing-whitespace-after-doctype-public-keyword");
                        }
                        self.doctype.public_id = Some(String::new());
                        self.state = if q == '"' { S::DoctypePublicIdDouble } else { S::DoctypePublicIdSingle };
                    }
                    Some('>') => {
                        self.err("missing-doctype-public-identifier");
                        self.doctype.force_quirks = true;
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    None => self.eof_in_doctype(),
                    Some(_) => {
                        self.err("missing-quote-before-doctype-public-identifier");
                        self.doctype.force_quirks = true;
                        self.reconsume(S::BogusDoctype);
                    }
                }
            }
            S::DoctypePublicIdDouble | S::DoctypePublicIdSingle | S::DoctypeSystemIdDouble | S::DoctypeSystemIdSingle => {
                let q = if matches!(self.state, S::DoctypePublicIdDouble | S::DoctypeSystemIdDouble) { '"' } else { '\'' };
                let public = matches!(self.state, S::DoctypePublicIdDouble | S::DoctypePublicIdSingle);
                match c {
                    Some(x) if x == q => {
                        self.state = if public { S::AfterDoctypePublicId } else { S::AfterDoctypeSystemId };
                    }
                    Some('>') => {
                        self.err("abrupt-doctype-identifier");
                        self.doctype.force_quirks = true;
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    None => self.eof_in_doctype(),
                    Some(x) => {
                        let ch = if x == '\0' { '\u{fffd}' } else { x };
                        let field = if public { &mut self.doctype.public_id } else { &mut self.doctype.system_id };
                        field.get_or_insert_with(String::new).push(ch);
                    }
                }
            }
            S::AfterDoctypePublicId | S::BetweenDoctypePublicAndSystem => {
                let after = self.state == S::AfterDoctypePublicId;
                match c {
                    Some(x) if is_ws(x) => {
                        if after {
                            self.state = S::BetweenDoctypePublicAndSystem;
                        }
                    }
                    Some('>') => {
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    Some(q @ ('"' | '\'')) => {
                        if after {
                            self.err("missing-whitespace-between-doctype-public-and-system-identifiers");
                        }
                        self.doctype.system_id = Some(String::new());
                        self.state = if q == '"' { S::DoctypeSystemIdDouble } else { S::DoctypeSystemIdSingle };
                    }
                    None => self.eof_in_doctype(),
                    Some(_) => {
                        self.err("missing-quote-before-doctype-system-identifier");
                        self.doctype.force_quirks = true;
                        self.reconsume(S::BogusDoctype);
                    }
                }
            }
            S::AfterDoctypeSystemKeyword | S::BeforeDoctypeSystemId => {
                let after_kw = self.state == S::AfterDoctypeSystemKeyword;
                match c {
                    Some(x) if is_ws(x) => {
                        if after_kw {
                            self.state = S::BeforeDoctypeSystemId;
                        }
                    }
                    Some(q @ ('"' | '\'')) => {
                        if after_kw {
                            self.err("missing-whitespace-after-doctype-system-keyword");
                        }
                        self.doctype.system_id = Some(String::new());
                        self.state = if q == '"' { S::DoctypeSystemIdDouble } else { S::DoctypeSystemIdSingle };
                    }
                    Some('>') => {
                        self.err("missing-doctype-system-identifier");
                        self.doctype.force_quirks = true;
                        self.state = S::Data;
                        self.emit_doctype();
                    }
                    None => self.eof_in_doctype(),
                    Some(_) => {
                        self.err("missing-quote-before-doctype-system-identifier");
                        self.doctype.force_quirks = true;
                        self.reconsume(S::BogusDoctype);
                    }
                }
            }
            S::AfterDoctypeSystemId => match c {
                Some(x) if is_ws(x) => {}
                Some('>') => {
                    self.state = S::Data;
                    self.emit_doctype();
                }
                None => self.eof_in_doctype(),
                Some(_) => {
                    self.err("unexpected-character-after-doctype-system-identifier");
                    self.reconsume(S::BogusDoctype);
                }
            },
            S::BogusDoctype => match c {
                Some('>') => {
                    self.state = S::Data;
                    self.emit_doctype();
                }
                None => {
                    self.emit_doctype();
                    self.eof();
                }
                _ => {}
            },
            S::CdataSection => match c {
                Some(']') => self.state = S::CdataSectionBracket,
                Some(x) => self.emit_char(x),
                None => {
                    self.err("eof-in-cdata");
                    self.eof();
                }
            },
            S::CdataSectionBracket => {
                if c == Some(']') {
                    self.state = S::CdataSectionEnd;
                } else {
                    self.emit_char(']');
                    self.reconsume(S::CdataSection);
                }
            }
            S::CdataSectionEnd => match c {
                Some(']') => self.emit_char(']'),
                Some('>') => self.state = S::Data,
                _ => {
                    self.emit_str("]]");
                    self.reconsume(S::CdataSection);
                }
            },
        }
    }

    fn null_replace(&mut self) {
        self.err("unexpected-null-character");
        self.emit_char('\u{fffd}');
    }

    fn eof(&mut self) {
        self.emit(Token::Eof);
        self.done = true;
    }

    fn eof_in_tag(&mut self) {
        self.err("eof-in-tag");
        self.eof();
    }

    fn eof_in_comment(&mut self) {
        self.err("eof-in-comment");
        self.emit_comment();
        self.eof();
    }

    fn eof_in_doctype(&mut self) {
        self.err("eof-in-doctype");
        self.doctype.force_quirks = true;
        self.emit_doctype();
        self.eof();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec;

    /// Token con i caratteri consecutivi uniti, come nei test html5lib.
    #[derive(Debug, PartialEq)]
    enum T {
        Doc(Option<String>, Option<String>, Option<String>, bool),
        Start(String, Vec<(String, String)>, bool),
        End(String),
        Comment(String),
        Text(String),
    }

    fn run_in(input: &str, state: State, last: &str) -> (Vec<T>, Vec<&'static str>) {
        let mut t = Tokenizer::new(input);
        t.state = state;
        t.set_last_start_tag(last);
        let mut out: Vec<T> = Vec::new();
        loop {
            match t.next_token() {
                Token::Eof => break,
                Token::Char(c) => match out.last_mut() {
                    Some(T::Text(s)) => s.push(c),
                    _ => out.push(T::Text(c.to_string())),
                },
                Token::Comment(s) => out.push(T::Comment(s)),
                Token::EndTag { name } => out.push(T::End(name)),
                Token::StartTag { name, attrs, self_closing } => {
                    out.push(T::Start(name, attrs.into_iter().map(|a| (a.name, a.value)).collect(), self_closing))
                }
                Token::Doctype { name, public_id, system_id, force_quirks } => {
                    out.push(T::Doc(name, public_id, system_id, !force_quirks))
                }
            }
        }
        (out, t.errors)
    }

    fn run(input: &str) -> Vec<T> {
        run_in(input, State::Data, "").0
    }

    fn text(s: &str) -> T {
        T::Text(s.to_string())
    }
    fn start(n: &str, a: &[(&str, &str)]) -> T {
        T::Start(n.to_string(), a.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), false)
    }
    fn end(n: &str) -> T {
        T::End(n.to_string())
    }
    fn s(x: &str) -> Option<String> {
        Some(x.to_string())
    }

    // Casi ispirati a html5lib-tests/tokenizer (test1, test2, test3, entities, ...), scritti a mano.
    #[test]
    fn tags_and_attributes() {
        assert_eq!(run("<h1>x</h1>"), vec![start("h1", &[]), text("x"), end("h1")]);
        assert_eq!(run("<A B=1 c='2' D=\"3\" e>"), vec![start("a", &[("b", "1"), ("c", "2"), ("d", "3"), ("e", "")])]);
        assert_eq!(run("<br/>"), vec![T::Start("br".into(), vec![], true)]);
        let (t, e) = run_in("<a x=1 x=2>", State::Data, "");
        assert_eq!(t, vec![start("a", &[("x", "1")])]);
        assert_eq!(e, vec!["duplicate-attribute"]);
        assert_eq!(run("<a b='c'd>"), vec![start("a", &[("b", "c"), ("d", "")])]);
        assert_eq!(run("<a =b>"), vec![start("a", &[("=b", "")])]);
        assert_eq!(run("<a/b>"), vec![start("a", &[("b", "")])]);
    }

    #[test]
    fn malformed_tags() {
        assert_eq!(run("< a>"), vec![text("< a>")]);
        assert_eq!(run("<>"), vec![text("<>")]);
        assert_eq!(run("</>x"), vec![text("x")]);
        assert_eq!(run("</ x>"), vec![T::Comment(" x".into())]);
        assert_eq!(run("<?xml?>"), vec![T::Comment("?xml?".into())]);
        assert_eq!(run("<a"), vec![]);
        let (t, e) = run_in("<", State::Data, "");
        assert_eq!((t, e), (vec![text("<")], vec!["eof-before-tag-name"]));
        assert_eq!(run("</a b=1>"), vec![end("a")]);
    }

    #[test]
    fn comments() {
        assert_eq!(run("<!--x-->"), vec![T::Comment("x".into())]);
        assert_eq!(run("<!---->"), vec![T::Comment("".into())]);
        assert_eq!(run("<!-->"), vec![T::Comment("".into())]);
        assert_eq!(run("<!--->"), vec![T::Comment("".into())]);
        assert_eq!(run("<!--a--!>"), vec![T::Comment("a".into())]);
        assert_eq!(run("<!--a---->"), vec![T::Comment("a--".into())]);
        assert_eq!(run("<!--a<!--b-->"), vec![T::Comment("a<!--b".into())]);
        assert_eq!(run("<!--a"), vec![T::Comment("a".into())]);
        assert_eq!(run("<!x>"), vec![T::Comment("x".into())]);
        assert_eq!(run("<![CDATA[x]]>"), vec![T::Comment("[CDATA[x]]".into())]);
    }

    #[test]
    fn doctypes() {
        assert_eq!(run("<!DOCTYPE html>"), vec![T::Doc(s("html"), None, None, true)]);
        assert_eq!(run("<!doctype HTML>"), vec![T::Doc(s("html"), None, None, true)]);
        assert_eq!(
            run("<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01//EN\" 'http://www.w3.org/TR/html4/strict.dtd'>"),
            vec![T::Doc(s("html"), s("-//W3C//DTD HTML 4.01//EN"), s("http://www.w3.org/TR/html4/strict.dtd"), true)]
        );
        assert_eq!(run("<!DOCTYPE html SYSTEM 'about:legacy-compat'>"), vec![T::Doc(s("html"), None, s("about:legacy-compat"), true)]);
        assert_eq!(run("<!DOCTYPE>"), vec![T::Doc(None, None, None, false)]);
        assert_eq!(run("<!DOCTYPE html bogus>"), vec![T::Doc(s("html"), None, None, false)]);
        assert_eq!(run("<!DOCTYPE html PUBLIC>"), vec![T::Doc(s("html"), None, None, false)]);
        assert_eq!(run("<!DOCTYPE html"), vec![T::Doc(s("html"), None, None, false)]);
    }

    #[test]
    fn character_references() {
        assert_eq!(run("&amp;&lt;&gt;&quot;&apos;"), vec![text("&<>\"'")]);
        assert_eq!(run("&amp"), vec![text("&")]);
        assert_eq!(run("&notit;"), vec![text("¬it;")]);
        assert_eq!(run("&notin;"), vec![text("∉")]);
        assert_eq!(run("&nosuch;"), vec![text("&nosuch;")]);
        assert_eq!(run("&#65;&#x42;&#X43;&#0068"), vec![text("ABCD")]);
        assert_eq!(run("&#0;&#xD800;&#x110000;"), vec![text("\u{fffd}\u{fffd}\u{fffd}")]);
        assert_eq!(run("&#x80;&#x9F;&#150;"), vec![text("€Ÿ–")]);
        assert_eq!(run("&#;&#x;"), vec![text("&#;&#x;")]);
        assert_eq!(run("& x"), vec![text("& x")]);
        assert_eq!(run("&NotEqualTilde;"), vec![text("\u{2242}\u{338}")]);
        // Dentro gli attributi la forma storica seguita da = o alfanumerico resta testo.
        assert_eq!(run("<a href='?a=1&copy=2&lang&amp;x'>"), vec![start("a", &[("href", "?a=1&copy=2&lang&x")])]);
        assert_eq!(run("<a t='&copy;' u=&lt&gt>"), vec![start("a", &[("t", "©"), ("u", "<>")])]);
        let (_, e) = run_in("&#1;", State::Data, "");
        assert_eq!(e, vec!["control-character-reference"]);
    }

    #[test]
    fn rcdata_rawtext_script_plaintext() {
        let (t, _) = run_in("a&amp;<b></titlex></title>", State::Rcdata, "title");
        assert_eq!(t, vec![text("a&<b></titlex>"), end("title")]);
        let (t, _) = run_in("a&amp;<b></style >", State::Rawtext, "style");
        assert_eq!(t, vec![text("a&amp;<b>"), end("style")]);
        let (t, _) = run_in("if(a<b)x</script>", State::ScriptData, "script");
        assert_eq!(t, vec![text("if(a<b)x"), end("script")]);
        // Script "double escaped": </script> dentro <!-- <script> non chiude.
        let (t, _) = run_in("<!--<script>x</script>y--></script>", State::ScriptData, "script");
        assert_eq!(t, vec![text("<!--<script>x</script>y-->"), end("script")]);
        let (t, _) = run_in("<!-- </script>", State::ScriptData, "script");
        assert_eq!(t, vec![text("<!-- "), end("script")]);
        let (t, _) = run_in("</plaintext>&amp;", State::Plaintext, "plaintext");
        assert_eq!(t, vec![text("</plaintext>&amp;")]);
    }

    #[test]
    fn newlines_and_nulls() {
        assert_eq!(run("a\r\nb\rc"), vec![text("a\nb\nc")]);
        assert_eq!(run("<a\0b>"), vec![start("a\u{fffd}b", &[])]);
        let (t, _) = run_in("<x a='\0'>", State::Data, "");
        assert_eq!(t, vec![start("x", &[("a", "\u{fffd}")])]);
    }

    #[test]
    fn cdata_when_allowed() {
        let mut t = Tokenizer::new("<![CDATA[a]]b]]]>");
        t.allow_cdata = true;
        let mut s = String::new();
        loop {
            match t.next_token() {
                Token::Char(c) => s.push(c),
                Token::Eof => break,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(s, "a]]b]");
    }
}
