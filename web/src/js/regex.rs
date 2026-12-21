//! Espressioni regolari di JavaScript: parser e motore a ritorno indietro (backtracking) con
//! tetto di passi. Supporta classi, gruppi (anche con nome e non catturanti), alternanza,
//! quantificatori avidi e pigri, riferimenti all'indietro, `^ $ \b \B`, lookahead e le opzioni `i m s g y`.
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug)]
enum Item {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
    /// `\p{…}` / `\P{…}` (true = negato)
    Prop(String, bool),
}

#[derive(Debug)]
enum Node {
    Char(char),
    Any,
    Class(Vec<Item>, bool),
    Start,
    End,
    WordB(bool),
    Group(Box<Node>, Option<usize>),
    Alt(Vec<Node>),
    Seq(Vec<Node>),
    Repeat(Box<Node>, usize, usize, bool),
    Back(usize),
    Look(Box<Node>, bool),
    LookBehind(Box<Node>, bool),
    NamedBack(String),
}

pub type Caps = Vec<Option<(usize, usize)>>;

/// Un carattere che ogni corrispondenza contiene per forza.
fn required_char(n: &Node) -> Option<char> {
    match n {
        Node::Char(c) => Some(*c),
        Node::Seq(v) => v.iter().find_map(required_char),
        Node::Group(inner, _) => required_char(inner),
        Node::Repeat(inner, min, _, _) if *min >= 1 => required_char(inner),
        _ => None,
    }
}

/// I nodi a un carattere con cui ogni corrispondenza deve cominciare (false se non si sa).
fn first_nodes<'a>(n: &'a Node, out: &mut Vec<&'a Node>) -> bool {
    match n {
        Node::Char(_) | Node::Any | Node::Class(..) => {
            out.push(n);
            true
        }
        Node::Seq(v) => v.first().is_some_and(|f| first_nodes(f, out)),
        Node::Group(inner, _) => first_nodes(inner, out),
        Node::Repeat(inner, min, _, _) if *min >= 1 => first_nodes(inner, out),
        Node::Alt(v) => !v.is_empty() && v.iter().all(|a| first_nodes(a, out)),
        _ => false,
    }
}

#[derive(Debug)]
pub struct Regex {
    root: Node,
    pub ncaps: usize,
    pub names: Vec<(String, usize)>,
    pub source: String,
    pub flags: String,
    icase: bool,
    multi: bool,
    dotall: bool,
    pub global: bool,
    pub sticky: bool,
}

struct P<'a> {
    c: &'a [char],
    i: usize,
    ncaps: usize,
    names: Vec<(String, usize)>,
}

type R<T> = Result<T, String>;

impl P<'_> {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn alt(&mut self) -> R<Node> {
        let mut alts = alloc::vec![self.seq()?];
        while self.eat('|') {
            alts.push(self.seq()?);
        }
        Ok(if alts.len() == 1 { alts.pop().unwrap_or(Node::Seq(Vec::new())) } else { Node::Alt(alts) })
    }
    fn seq(&mut self) -> R<Node> {
        let mut v = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            v.push(self.quant(atom)?);
        }
        Ok(Node::Seq(v))
    }
    fn num(&mut self) -> Option<usize> {
        let s = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        if s == self.i {
            return None;
        }
        self.c[s..self.i].iter().collect::<String>().parse().ok()
    }
    fn quant(&mut self, atom: Node) -> R<Node> {
        let (min, max) = match self.peek() {
            Some('*') => (0, usize::MAX),
            Some('+') => (1, usize::MAX),
            Some('?') => (0, 1),
            Some('{') => {
                let save = self.i;
                self.i += 1;
                let lo = self.num();
                let r = match (lo, self.peek()) {
                    (Some(a), Some('}')) => Some((a, a)),
                    (Some(a), Some(',')) => {
                        self.i += 1;
                        let hi = self.num();
                        (self.peek() == Some('}')).then(|| (a, hi.unwrap_or(usize::MAX)))
                    }
                    _ => None,
                };
                match r {
                    Some(x) => {
                        self.i -= 0;
                        // posizione sul `}`
                        x
                    }
                    None => {
                        self.i = save;
                        return Ok(atom);
                    }
                }
            }
            _ => return Ok(atom),
        };
        self.i += 1;
        let greedy = !self.eat('?');
        if matches!(atom, Node::Start | Node::End | Node::WordB(_)) {
            return Err("quantificatore su un'asserzione".to_string());
        }
        Ok(Node::Repeat(Box::new(atom), min, max, greedy))
    }
    fn atom(&mut self) -> R<Node> {
        let c = self.peek().ok_or("fine inattesa")?;
        self.i += 1;
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                let mut cap = None;
                let mut look = None;
                let mut behind = false;
                if self.eat('?') {
                    if self.eat(':') {
                    } else if self.eat('=') {
                        look = Some(false);
                    } else if self.eat('!') {
                        look = Some(true);
                    } else if self.peek() == Some('<') && matches!(self.c.get(self.i + 1), Some('=' | '!')) {
                        behind = true;
                        look = Some(self.c[self.i + 1] == '!');
                        self.i += 2;
                    } else if self.eat('<') {
                        let s = self.i;
                        while self.peek().is_some_and(|c| c != '>') {
                            self.i += 1;
                        }
                        let name: String = self.c[s..self.i].iter().collect();
                        self.i += 1;
                        self.ncaps += 1;
                        cap = Some(self.ncaps);
                        self.names.push((name, self.ncaps));
                    } else {
                        return Err("gruppo non supportato".to_string());
                    }
                } else {
                    self.ncaps += 1;
                    cap = Some(self.ncaps);
                }
                let inner = self.alt()?;
                if !self.eat(')') {
                    return Err("gruppo non chiuso".to_string());
                }
                match look {
                    Some(neg) if behind => Node::LookBehind(Box::new(inner), neg),
                    Some(neg) => Node::Look(Box::new(inner), neg),
                    None => Node::Group(Box::new(inner), cap),
                }
            }
            '[' => {
                let neg = self.eat('^');
                let mut items = Vec::new();
                loop {
                    let c = self.peek().ok_or("classe non chiusa")?;
                    self.i += 1;
                    if c == ']' {
                        break;
                    }
                    let lo = if c == '\\' { self.class_escape(&mut items)? } else { Some(c) };
                    let Some(lo) = lo else { continue };
                    if self.peek() == Some('-') && self.c.get(self.i + 1).is_some_and(|&n| n != ']') {
                        self.i += 1;
                        let h = self.peek().ok_or("classe non chiusa")?;
                        self.i += 1;
                        let hi = if h == '\\' {
                            let mut tmp = Vec::new();
                            self.class_escape(&mut tmp)?.ok_or("intervallo non valido")?
                        } else {
                            h
                        };
                        if hi < lo {
                            return Err("intervallo fuori ordine".to_string());
                        }
                        items.push(Item::Range(lo, hi));
                    } else {
                        items.push(Item::Range(lo, lo));
                    }
                }
                Node::Class(items, neg)
            }
            '\\' => {
                let e = self.peek().ok_or("escape incompleto")?;
                self.i += 1;
                match e {
                    'd' | 'D' => Node::Class(alloc::vec![Item::Digit(e == 'D')], false),
                    'w' | 'W' => Node::Class(alloc::vec![Item::Word(e == 'W')], false),
                    's' | 'S' => Node::Class(alloc::vec![Item::Space(e == 'S')], false),
                    'b' => Node::WordB(true),
                    'B' => Node::WordB(false),
                    'p' | 'P' if self.peek() == Some('{') => {
                        let mut v = Vec::new();
                        self.prop(e == 'P', &mut v)?;
                        Node::Class(v, false)
                    }
                    'k' if self.peek() == Some('<') => {
                        self.i += 1;
                        let st = self.i;
                        while self.peek().is_some_and(|c| c != '>') {
                            self.i += 1;
                        }
                        let n: String = self.c[st..self.i].iter().collect();
                        self.i += 1;
                        Node::NamedBack(n)
                    }
                    '1'..='9' => {
                        self.i -= 1;
                        Node::Back(self.num().unwrap_or(0))
                    }
                    _ => Node::Char(self.simple_escape(e)?),
                }
            }
            '*' | '+' | '?' => return Err("quantificatore senza niente da ripetere".to_string()),
            c => Node::Char(c),
        })
    }
    fn simple_escape(&mut self, e: char) -> R<char> {
        Ok(match e {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\u{c}',
            'v' => '\u{b}',
            '0' => '\0',
            'u' if self.peek() == Some('{') => {
                // senza flag `u` un `\u{` sbagliato è una `u` letterale (Annex B)
                let Some(end) = self.c[self.i..].iter().position(|&x| x == '}') else { return Ok('u') };
                let s: String = self.c[self.i + 1..self.i + end].iter().collect();
                match u32::from_str_radix(&s, 16) {
                    Ok(v) => {
                        self.i += end + 1;
                        char::from_u32(v).unwrap_or('\u{fffd}')
                    }
                    Err(_) => 'u',
                }
            }
            'x' | 'u' => {
                let n = if e == 'x' { 2 } else { 4 };
                let s: Option<String> = self.c.get(self.i..self.i + n).map(|x| x.iter().collect());
                match s.as_deref().map(|s| (s.len(), u32::from_str_radix(s, 16))) {
                    Some((l, Ok(v))) if l == n && !s.as_deref().unwrap_or("").starts_with('+') => {
                        self.i += n;
                        char::from_u32(v).unwrap_or('\u{fffd}')
                    }
                    _ => e,
                }
            }
            c => c,
        })
    }
    fn class_escape(&mut self, items: &mut Vec<Item>) -> R<Option<char>> {
        let e = self.peek().ok_or("escape incompleto")?;
        self.i += 1;
        Ok(match e {
            'd' | 'D' => {
                items.push(Item::Digit(e == 'D'));
                None
            }
            'w' | 'W' => {
                items.push(Item::Word(e == 'W'));
                None
            }
            's' | 'S' => {
                items.push(Item::Space(e == 'S'));
                None
            }
            'b' => Some('\u{8}'),
            'p' | 'P' if self.peek() == Some('{') => {
                self.prop(e == 'P', items)?;
                None
            }
            _ => Some(self.simple_escape(e)?),
        })
    }
    /// `{Nome}` o `{Nome=Valore}` dopo `\p`.
    fn prop(&mut self, neg: bool, items: &mut Vec<Item>) -> R<()> {
        let end = self.c[self.i..].iter().position(|&x| x == '}').ok_or("\\p{ non chiuso")?;
        let name: String = self.c[self.i + 1..self.i + end].iter().collect();
        self.i += end + 1;
        let name = name.rsplit('=').next().unwrap_or("").to_string();
        items.push(Item::Prop(name, neg));
        Ok(())
    }
}

/// Proprietà Unicode più comuni di `\p{…}`.
fn has_prop(name: &str, c: char) -> bool {
    match name {
        "L" | "Letter" | "Alphabetic" | "Alpha" => c.is_alphabetic(),
        "Lu" | "Uppercase_Letter" | "Uppercase" => c.is_uppercase(),
        "Ll" | "Lowercase_Letter" | "Lowercase" => c.is_lowercase(),
        "N" | "Number" => c.is_numeric(),
        "Nd" | "Decimal_Number" | "digit" => c.is_numeric() && c.to_digit(10).is_some() || (c.is_numeric() && !c.is_ascii() && c.is_alphanumeric() && !c.is_alphabetic()),
        "P" | "Punctuation" | "punct" => c.is_ascii_punctuation() && !"$+<=>^`|~".contains(c) || matches!(c as u32, 0xA1 | 0xA7 | 0xAB | 0xB6 | 0xB7 | 0xBB | 0xBF | 0x2010..=0x2027 | 0x2030..=0x205E | 0x3001..=0x3003),
        "S" | "Symbol" => "$+<=>^`|~".contains(c) || matches!(c as u32, 0xA2..=0xA9 | 0x20A0..=0x20CF | 0x2100..=0x214F | 0x2190..=0x23FF | 0x2600..=0x27BF | 0x1F300..=0x1FAFF),
        "Z" | "Separator" | "Zs" | "Space_Separator" => c == ' ' || matches!(c as u32, 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000),
        "White_Space" | "space" => c.is_whitespace(),
        "ASCII" => c.is_ascii(),
        "Any" => true,
        "Emoji" | "Emoji_Presentation" | "Extended_Pictographic" => matches!(c as u32, 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x21AA | 0x231A..=0x23FF | 0x25AA..=0x25FE | 0x2600..=0x27BF | 0x2934 | 0x2935 | 0x2B05..=0x2B55 | 0x1F000..=0x1FAFF),
        "Latin" | "Latn" => c.is_alphabetic() && (c.is_ascii() || matches!(c as u32, 0xC0..=0x24F | 0x1E00..=0x1EFF)),
        "Greek" | "Grek" => matches!(c as u32, 0x370..=0x3FF | 0x1F00..=0x1FFF),
        "Cyrillic" | "Cyrl" => matches!(c as u32, 0x400..=0x52F),
        "Han" | "Hani" => matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF),
        "Hiragana" => matches!(c as u32, 0x3040..=0x309F),
        "Katakana" => matches!(c as u32, 0x30A0..=0x30FF),
        "Arabic" | "Arab" => matches!(c as u32, 0x600..=0x6FF | 0x750..=0x77F),
        "Hebrew" | "Hebr" => matches!(c as u32, 0x590..=0x5FF),
        _ => false,
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Regex {
    pub fn new(source: &str, flags: &str) -> Result<Regex, String> {
        if let Some(f) = flags.chars().find(|c| !"gimsuydv".contains(*c)) {
            return Err(alloc::format!("opzione non valida: {f}"));
        }
        let chars: Vec<char> = source.chars().collect();
        let mut p = P { c: &chars, i: 0, ncaps: 0, names: Vec::new() };
        let root = p.alt()?;
        if p.i < chars.len() {
            return Err("parentesi chiusa in più".to_string());
        }
        Ok(Regex {
            root,
            ncaps: p.ncaps,
            names: p.names,
            source: source.to_string(),
            flags: flags.to_string(),
            icase: flags.contains('i'),
            multi: flags.contains('m'),
            dotall: flags.contains('s'),
            global: flags.contains('g'),
            sticky: flags.contains('y'),
        })
    }

    fn class_has(&self, items: &[Item], neg: bool, c: char) -> bool {
        let hit = |c: char| {
            items.iter().any(|it| match it {
                Item::Range(a, b) => *a <= c && c <= *b,
                Item::Digit(n) => c.is_ascii_digit() != *n,
                Item::Word(n) => is_word(c) != *n,
                Item::Space(n) => c.is_whitespace() != *n,
                Item::Prop(name, n) => has_prop(name, c) != *n,
            })
        };
        let r = hit(c) || (self.icase && (hit(lower(c)) || hit(c.to_uppercase().next().unwrap_or(c))));
        r != neg
    }

    fn one(&self, n: &Node, s: &[char], i: usize) -> Option<bool> {
        // Some(true/false) se `n` è un nodo a un solo carattere
        Some(match n {
            Node::Char(c) => i < s.len() && (s[i] == *c || (self.icase && lower(s[i]) == lower(*c))),
            Node::Any => i < s.len() && (self.dotall || !matches!(s[i], '\n' | '\r' | '\u{2028}' | '\u{2029}')),
            Node::Class(items, neg) => i < s.len() && self.class_has(items, *neg, s[i]),
            _ => return None,
        })
    }

    fn m(&self, n: &Node, s: &[char], i: usize, caps: &mut Caps, steps: &mut u32, k: &mut dyn FnMut(usize, &mut Caps, &mut u32) -> bool) -> bool {
        *steps += 1;
        if *steps > 5_000_000 {
            return false;
        }
        match n {
            Node::Char(_) | Node::Any | Node::Class(..) => self.one(n, s, i) == Some(true) && k(i + 1, caps, steps),
            Node::Start => (i == 0 || (self.multi && s[i - 1] == '\n')) && k(i, caps, steps),
            Node::End => (i == s.len() || (self.multi && s[i] == '\n')) && k(i, caps, steps),
            Node::WordB(want) => {
                let a = i > 0 && is_word(s[i - 1]);
                let b = i < s.len() && is_word(s[i]);
                ((a != b) == *want) && k(i, caps, steps)
            }
            Node::Seq(v) => self.seq(v, 0, s, i, caps, steps, k),
            Node::Alt(v) => v.iter().any(|a| self.m(a, s, i, caps, steps, k)),
            Node::Group(inner, cap) => match cap {
                None => self.m(inner, s, i, caps, steps, k),
                Some(idx) => {
                    let old = caps[*idx];
                    let ok = self.m(inner, s, i, caps, steps, &mut |j, caps, st| {
                        let prev = caps[*idx];
                        caps[*idx] = Some((i, j));
                        if k(j, caps, st) {
                            true
                        } else {
                            caps[*idx] = prev;
                            false
                        }
                    });
                    if !ok {
                        caps[*idx] = old;
                    }
                    ok
                }
            },
            Node::Back(n) => match caps.get(*n).copied().flatten() {
                Some((a, b)) => {
                    let len = b - a;
                    i + len <= s.len() && (0..len).all(|d| s[a + d] == s[i + d] || (self.icase && lower(s[a + d]) == lower(s[i + d]))) && k(i + len, caps, steps)
                }
                None => k(i, caps, steps),
            },
            Node::LookBehind(inner, neg) => {
                let mut c2 = caps.clone();
                let found = (0..=i).rev().any(|j| self.m(inner, s, j, &mut c2, steps, &mut |e, _, _| e == i));
                (found != *neg) && k(i, caps, steps)
            }
            Node::NamedBack(name) => {
                let idx = self.names.iter().find(|n| n.0 == *name).map(|n| n.1);
                match idx.and_then(|n| caps.get(n).copied().flatten()) {
                    Some((a, b)) => {
                        let len = b - a;
                        i + len <= s.len() && (0..len).all(|d| s[a + d] == s[i + d] || (self.icase && lower(s[a + d]) == lower(s[i + d]))) && k(i + len, caps, steps)
                    }
                    None => k(i, caps, steps),
                }
            }
            Node::Look(inner, neg) => {
                let mut c2 = caps.clone();
                let found = self.m(inner, s, i, &mut c2, steps, &mut |_, _, _| true);
                if found && !*neg {
                    *caps = c2;
                }
                (found != *neg) && k(i, caps, steps)
            }
            Node::Repeat(inner, min, max, greedy) => {
                if self.one(inner, s, i).is_some() {
                    let mut n = 0;
                    while n < *max && self.one(inner, s, i + n) == Some(true) {
                        n += 1;
                    }
                    if n < *min {
                        return false;
                    }
                    if *greedy {
                        (*min..=n).rev().any(|c| k(i + c, caps, steps))
                    } else {
                        (*min..=n).any(|c| k(i + c, caps, steps))
                    }
                } else {
                    self.rep(inner, 0, *min, *max, *greedy, s, i, caps, steps, k, 0)
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn seq(&self, v: &[Node], idx: usize, s: &[char], i: usize, caps: &mut Caps, steps: &mut u32, k: &mut dyn FnMut(usize, &mut Caps, &mut u32) -> bool) -> bool {
        if idx == v.len() {
            return k(i, caps, steps);
        }
        self.m(&v[idx], s, i, caps, steps, &mut |j, caps, st| self.seq(v, idx + 1, s, j, caps, st, k))
    }

    #[allow(clippy::too_many_arguments)]
    fn rep(&self, n: &Node, count: usize, min: usize, max: usize, greedy: bool, s: &[char], i: usize, caps: &mut Caps, steps: &mut u32, k: &mut dyn FnMut(usize, &mut Caps, &mut u32) -> bool, depth: u32) -> bool {
        if depth > 1500 {
            return false;
        }
        let more = |me: &Self, caps: &mut Caps, steps: &mut u32, k: &mut dyn FnMut(usize, &mut Caps, &mut u32) -> bool| {
            count < max && me.m(n, s, i, caps, steps, &mut |j, caps, st| (j != i || count < min) && me.rep(n, count + 1, min, max, greedy, s, j, caps, st, k, depth + 1))
        };
        if greedy {
            more(self, caps, steps, k) || (count >= min && k(i, caps, steps))
        } else {
            (count >= min && k(i, caps, steps)) || more(self, caps, steps, k)
        }
    }

    /// Cerca la prima corrispondenza a partire da `start`; gruppi in posizioni di carattere.
    pub fn exec(&self, s: &[char], start: usize) -> Option<Caps> {
        let mut steps = 0u32;
        let last = if self.sticky { start } else { s.len() };
        // un carattere che deve comparire: se manca nel testo non c'è niente da cercare
        if let Some(c) = required_char(&self.root) {
            if !(self.icase && c.is_alphabetic()) && !s[start.min(s.len())..].contains(&c) {
                return None;
            }
        }
        // primo carattere obbligato: si saltano le posizioni dove non può cominciare
        let mut first = Vec::new();
        let pre = !self.sticky && first_nodes(&self.root, &mut first);
        let mut caps: Caps = alloc::vec![None; self.ncaps + 1];
        for st in start..=last.min(s.len()) {
            if pre && (st >= s.len() || !first.iter().any(|n| self.one(n, s, st) == Some(true))) {
                continue;
            }
            caps.iter_mut().for_each(|c| *c = None);
            if self.m(&self.root, s, st, &mut caps, &mut steps, &mut |j, caps, _| {
                caps[0] = Some((st, j));
                true
            }) {
                return Some(caps);
            }
            if steps > 5_000_000 {
                return None;
            }
        }
        None
    }
}
