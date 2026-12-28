//! Formule: parole, albero, traduzione italiano/inglese e spostamento dei riferimenti.
//! Nel foglio e nei file la formula è quella di Excel: nomi inglesi, «,» e punto.

use crate::{Err, MAXC, MAXR};
use alloc::{boxed::Box, format, rc::Rc, string::String, vec::Vec};

/// Funzioni: nome inglese (file), italiano (a schermo), che cosa fa (italiano, inglese).
#[rustfmt::skip]
pub const FUNCS: &[(&str, &str, &str, &str)] = &[
    ("SUM", "SOMMA", "somma le celle", "adds the cells"),
    ("AVERAGE", "MEDIA", "la media delle celle", "average of the cells"),
    ("COUNT", "CONTA.NUMERI", "quanti numeri ci sono", "how many numbers"),
    ("IF", "SE", "se è vero, se no", "if true, otherwise"),
    ("MIN", "MIN", "il più piccolo", "the smallest"),
    ("MAX", "MAX", "il più grande", "the largest"),
    ("COUNTA", "CONTA.VALORI", "quante celle piene", "how many filled cells"),
    ("COUNTBLANK", "CONTA.VUOTE", "quante celle vuote", "how many empty cells"),
    ("PRODUCT", "PRODOTTO", "moltiplica le celle", "multiplies the cells"),
    ("MEDIAN", "MEDIANA", "il valore di mezzo", "the middle value"),
    ("IFERROR", "SE.ERRORE", "che cosa mostrare se è un errore", "what to show on error"),
    ("AND", "E", "vero se lo sono tutti", "true if all are"),
    ("OR", "O", "vero se lo è almeno uno", "true if any is"),
    ("NOT", "NON", "il contrario", "the opposite"),
    ("ROUND", "ARROTONDA", "arrotonda", "rounds"),
    ("ROUNDUP", "ARROTONDA.PER.ECC", "arrotonda per eccesso", "rounds up"),
    ("ROUNDDOWN", "ARROTONDA.PER.DIF", "arrotonda per difetto", "rounds down"),
    ("INT", "INT", "la parte intera", "integer part"),
    ("ABS", "ASS", "senza segno", "absolute value"),
    ("SQRT", "RADQ", "radice quadrata", "square root"),
    ("POWER", "POTENZA", "elevamento a potenza", "power"),
    ("MOD", "RESTO", "il resto della divisione", "remainder"),
    ("PI", "PI.GRECO", "3,14159…", "3.14159…"),
    ("SUMIF", "SOMMA.SE", "somma dove vale il criterio", "adds where it matches"),
    ("COUNTIF", "CONTA.SE", "conta dove vale il criterio", "counts where it matches"),
    ("AVERAGEIF", "MEDIA.SE", "media dove vale il criterio", "averages where it matches"),
    ("VLOOKUP", "CERCA.VERT", "cerca in una colonna", "looks up in a column"),
    ("HLOOKUP", "CERCA.ORIZZ", "cerca in una riga", "looks up in a row"),
    ("INDEX", "INDICE", "la cella a una posizione", "cell at a position"),
    ("MATCH", "CONFRONTA", "la posizione di un valore", "position of a value"),
    ("SUMPRODUCT", "MATR.SOMMA.PRODOTTO", "somma dei prodotti", "sum of products"),
    ("LEN", "LUNGHEZZA", "quanti caratteri", "number of characters"),
    ("LEFT", "SINISTRA", "i primi caratteri", "first characters"),
    ("RIGHT", "DESTRA", "gli ultimi caratteri", "last characters"),
    ("MID", "STRINGA.ESTRAI", "un pezzo di testo", "part of a text"),
    ("UPPER", "MAIUSC", "tutto maiuscolo", "upper case"),
    ("LOWER", "MINUSC", "tutto minuscolo", "lower case"),
    ("TRIM", "ANNULLA.SPAZI", "toglie gli spazi in più", "removes extra spaces"),
    ("CONCATENATE", "CONCATENA", "unisce i testi", "joins texts"),
    ("CONCAT", "CONCAT", "unisce testi e celle", "joins texts and cells"),
    ("VALUE", "VALORE", "da testo a numero", "text to number"),
    ("FIND", "TROVA", "dove sta un testo", "position of a text"),
    ("SUBSTITUTE", "SOSTITUISCI", "cambia un testo", "replaces text"),
    ("TODAY", "OGGI", "la data di oggi", "today"),
    ("NOW", "ADESSO", "data e ora", "date and time"),
    ("DATE", "DATA", "data da anno, mese, giorno", "date from year, month, day"),
    ("YEAR", "ANNO", "l'anno di una data", "year of a date"),
    ("MONTH", "MESE", "il mese di una data", "month of a date"),
    ("DAY", "GIORNO", "il giorno di una data", "day of a date"),
    ("WEEKDAY", "GIORNO.SETTIMANA", "il giorno della settimana", "day of the week"),
    ("PMT", "RATA", "la rata di un prestito", "loan payment"),
    ("RANK", "RANGO", "la posizione in classifica", "rank"),
    ("LARGE", "GRANDE", "il k-esimo più grande", "k-th largest"),
    ("SMALL", "PICCOLO", "il k-esimo più piccolo", "k-th smallest"),
    ("STDEV", "DEV.ST", "deviazione standard", "standard deviation"),
    ("VAR", "VAR", "varianza", "variance"),
    ("SUMIFS", "SOMMA.PIÙ.SE", "somma con più criteri", "sum with several criteria"),
    ("COUNTIFS", "CONTA.PIÙ.SE", "conta con più criteri", "count with several criteria"),
    ("AVERAGEIFS", "MEDIA.PIÙ.SE", "media con più criteri", "average with several criteria"),
    ("MAXIFS", "MAX.PIÙ.SE", "il più grande con criteri", "largest with criteria"),
    ("MINIFS", "MIN.PIÙ.SE", "il più piccolo con criteri", "smallest with criteria"),
    ("IFS", "PIÙ.SE", "la prima condizione vera", "first true condition"),
    ("IFNA", "SE.NON.DISP.", "se non trovato", "if not found"),
    ("XLOOKUP", "CERCA.X", "cerca e prende accanto", "look up and fetch"),
    ("SUBTOTAL", "SUBTOTALE", "totale delle sole righe in vista", "total of visible rows"),
    ("TEXT", "TESTO", "un numero scritto col formato", "number as formatted text"),
    ("TEXTJOIN", "TESTO.UNISCI", "unisce con un separatore", "join with a separator"),
    ("PROPER", "MAIUSC.INIZ", "Iniziali Maiuscole", "Capital Initials"),
    ("SEARCH", "RICERCA", "dove sta, senza maiuscole", "find, ignoring case"),
    ("REPLACE", "RIMPIAZZA", "sostituisce per posizione", "replace by position"),
    ("REPT", "RIPETI", "ripete un testo", "repeat a text"),
    ("EXACT", "IDENTICO", "uguali anche le maiuscole", "equal including case"),
    ("ISBLANK", "VAL.VUOTO", "è vuota", "is empty"),
    ("ISNUMBER", "VAL.NUMERO", "è un numero", "is a number"),
    ("ISTEXT", "VAL.TESTO", "è un testo", "is text"),
    ("ISERROR", "VAL.ERRORE", "è un errore", "is an error"),
    ("ROW", "RIF.RIGA", "numero di riga", "row number"),
    ("COLUMN", "RIF.COLONNA", "numero di colonna", "column number"),
    ("ROWS", "RIGHE", "quante righe", "how many rows"),
    ("COLUMNS", "COLONNE", "quante colonne", "how many columns"),
    ("CHOOSE", "SCEGLI", "sceglie per numero", "choose by number"),
    ("DAYS", "GIORNI", "giorni tra due date", "days between dates"),
    ("EDATE", "DATA.MESE", "la data tra n mesi", "date n months away"),
    ("EOMONTH", "FINE.MESE", "fine del mese", "end of month"),
    ("DATEDIF", "DATA.DIFF", "anni, mesi o giorni tra date", "years, months or days"),
    ("HOUR", "ORA", "le ore", "the hour"),
    ("MINUTE", "MINUTO", "i minuti", "the minutes"),
    ("SECOND", "SECONDO", "i secondi", "the seconds"),
    ("TIME", "ORARIO", "un orario", "a time"),
    ("NETWORKDAYS", "GIORNI.LAVORATIVI.TOT", "giorni lavorativi tra date", "working days between"),
    ("WORKDAY", "GIORNO.LAVORATIVO", "la data tra n giorni lavorativi", "date n working days away"),
    ("TRUNC", "TRONCA", "taglia i decimali", "cut decimals"),
    ("CEILING", "ARROTONDA.ECCESSO", "al multiplo sopra", "up to a multiple"),
    ("FLOOR", "ARROTONDA.DIFETTO", "al multiplo sotto", "down to a multiple"),
    ("LN", "LN", "logaritmo naturale", "natural logarithm"),
    ("LOG", "LOG", "logaritmo", "logarithm"),
    ("EXP", "EXP", "e elevato a", "e to the power"),
    ("MODE", "MODA", "il valore più frequente", "most frequent value"),
];

pub fn func(name: &str) -> Option<usize> {
    FUNCS.iter().position(|f| f.0.eq_ignore_ascii_case(name))
}

/// Un estremo di riferimento; `abs_*` è il `$`. `row`/`col` assenti: colonna o riga intera.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct End {
    pub row: Option<u32>,
    pub col: Option<u16>,
    pub abs_row: bool,
    pub abs_col: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Ref {
    pub sheet: Option<String>,
    pub a: End,
    pub b: Option<End>,
}

impl Ref {
    /// Rettangolo (riga, colonna, riga, colonna) in ordine.
    pub fn area(&self) -> (u32, u16, u32, u16) {
        let b = self.b.unwrap_or(self.a);
        let (r0, r1) = (self.a.row.unwrap_or(0), b.row.unwrap_or(MAXR - 1));
        let (c0, c1) = (self.a.col.unwrap_or(0), b.col.unwrap_or(MAXC - 1));
        (r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1))
    }

    pub fn text(&self) -> String {
        let end = |e: &End| {
            let mut s = String::new();
            if let Some(c) = e.col {
                if e.abs_col { s.push('$'); }
                s.push_str(&col_name(c));
            }
            if let Some(r) = e.row {
                if e.abs_row { s.push('$'); }
                s.push_str(&format!("{}", r + 1));
            }
            s
        };
        let mut s = String::new();
        if let Some(n) = &self.sheet {
            if n.chars().all(|c| c.is_alphanumeric() || c == '_') { s.push_str(n); } else { s = format!("'{}'", n.replace('\'', "''")); }
            s.push('!');
        }
        s.push_str(&end(&self.a));
        if let Some(b) = &self.b {
            s.push(':');
            s.push_str(&end(b));
        }
        s
    }
}

pub fn col_name(c: u16) -> String {
    let (mut n, mut v) = (c as u32 + 1, Vec::new());
    while n > 0 {
        v.push(b'A' + ((n - 1) % 26) as u8);
        n = (n - 1) / 26;
    }
    v.iter().rev().map(|&b| b as char).collect()
}

pub fn cell_name(r: u32, c: u16) -> String {
    format!("{}{}", col_name(c), r + 1)
}

#[derive(Clone, PartialEq, Debug)]
pub enum Tok {
    Num(f64),
    Str(String),
    Name(String),
    Ref(Ref),
    Err(Err),
    Op(&'static str),
    Open,
    Close,
    Sep,
}

/// Un estremo all'inizio di `s`: lettere e/o cifre, con `$`. Ritorna i byte usati.
fn end(s: &[u8]) -> Option<(End, usize)> {
    let mut i = 0;
    let mut e = End { row: None, col: None, abs_row: false, abs_col: false };
    let dollar = s.first() == Some(&b'$');
    i += dollar as usize;
    let l = s[i..].iter().take_while(|b| b.is_ascii_alphabetic()).count();
    if l > 0 {
        if l > 3 { return None; }
        let n = s[i..i + l].iter().fold(0u32, |a, b| a * 26 + (b.to_ascii_uppercase() - b'A' + 1) as u32);
        if n > MAXC as u32 { return None; }
        e.col = Some(n as u16 - 1);
        e.abs_col = dollar;
        i += l;
    }
    let dollar2 = l > 0 && s.get(i) == Some(&b'$');
    i += dollar2 as usize;
    let d = s[i..].iter().take_while(|b| b.is_ascii_digit()).count();
    if d > 0 {
        let n = s[i..i + d].iter().try_fold(0u32, |a, b| a.checked_mul(10)?.checked_add((b - b'0') as u32))?;
        if n == 0 || n > MAXR { return None; }
        e.row = Some(n - 1);
        e.abs_row = if l > 0 { dollar2 } else { dollar };
        i += d;
    } else if dollar2 {
        return None;
    }
    (e.col.is_some() || e.row.is_some()).then_some((e, i))
}

fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b >= 0x80
}

/// Riferimento all'inizio di `s`, col foglio facoltativo.
fn reference(s: &str) -> Option<(Ref, usize)> {
    let b = s.as_bytes();
    let (mut sheet, mut i) = (None, 0);
    if b.first() == Some(&b'\'') {
        let mut n = String::new();
        let mut it = s[1..].char_indices().peekable();
        while let Some((k, c)) = it.next() {
            if c != '\'' { n.push(c); continue; }
            if it.peek().is_some_and(|p| p.1 == '\'') { it.next(); n.push('\''); continue; }
            if b.get(k + 2) != Some(&b'!') { return None; }
            (sheet, i) = (Some(n), k + 3);
            break;
        }
        sheet.as_ref()?;
    } else {
        let w = b.iter().take_while(|&&b| word_byte(b)).count();
        if w > 0 && b.get(w) == Some(&b'!') { (sheet, i) = (Some(s[..w].into()), w + 1); }
    }
    let (a, n) = end(&b[i..])?;
    i += n;
    let mut second = None;
    if b.get(i) == Some(&b':') {
        if let Some((e, n)) = end(&b[i + 1..]) {
            if e.row.is_some() == a.row.is_some() && e.col.is_some() == a.col.is_some() { (second, i) = (Some(e), i + 1 + n); }
        }
    }
    // Una cella sola vuole lettere e cifre; e non dev'essere l'inizio di un nome più lungo (LOG10().
    if second.is_none() && (a.row.is_none() || a.col.is_none()) { return None; }
    if b.get(i).is_some_and(|&c| word_byte(c) || c == b'(' || c == b'!') { return None; }
    Some((Ref { sheet, a, b: second }, i))
}

/// Le parole della formula (senza «=») con la posizione di ognuna.
pub fn lex(s: &str) -> Option<Vec<(Tok, usize, usize)>> {
    let b = s.as_bytes();
    let (mut v, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let start = i;
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let t = if c == b'"' {
            let mut o = String::new();
            let mut it = s[i + 1..].char_indices().peekable();
            loop {
                let (k, ch) = it.next()?;
                if ch != '"' { o.push(ch); continue; }
                if it.peek().is_some_and(|p| p.1 == '"') { it.next(); o.push('"'); continue; }
                i += k + 2;
                break;
            }
            Tok::Str(o)
        } else if let Some((r, n)) = reference(&s[i..]) {
            i += n;
            Tok::Ref(r)
        } else if c.is_ascii_digit() || c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') { i += 1; }
            if matches!(b.get(i), Some(b'e' | b'E')) && b.get(i + 1).is_some_and(|&d| d.is_ascii_digit() || d == b'+' || d == b'-') {
                i += 2;
                while i < b.len() && b[i].is_ascii_digit() { i += 1; }
            }
            Tok::Num(s[start..i].parse().ok()?)
        } else if c == b'#' {
            let e = Err::ALL.iter().find(|e| s[i..].starts_with(e.code()))?;
            i += e.code().len();
            Tok::Err(*e)
        } else if c.is_ascii_alphabetic() || c >= 0x80 {
            while i < b.len() && word_byte(b[i]) { i += 1; }
            Tok::Name(s[start..i].into())
        } else {
            i += 1;
            match c {
                b'(' => Tok::Open,
                b')' => Tok::Close,
                b',' | b';' => Tok::Sep,
                _ => {
                    let two = ["<=", ">=", "<>"].iter().find(|o| s[start..].starts_with(**o));
                    if let Some(o) = two {
                        i += 1;
                        Tok::Op(o)
                    } else {
                        Tok::Op(["+", "-", "*", "/", "^", "&", "=", "<", ">", "%"].iter().find(|o| o.as_bytes()[0] == c)?)
                    }
                }
            }
        };
        v.push((t, start, i));
    }
    Some(v)
}

#[derive(Debug)]
pub enum Expr {
    Num(f64),
    Str(Rc<str>),
    Bool(bool),
    Err(Err),
    Ref(Ref),
    Neg(Box<Expr>),
    Pct(Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Call(usize, Vec<Expr>),
    /// Argomento lasciato vuoto.
    Missing,
}

struct Parser {
    t: Vec<Tok>,
    i: usize,
    depth: u32,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn next(&mut self) -> Option<Tok> {
        self.i += 1;
        self.t.get(self.i - 1).cloned()
    }

    /// Precedenze di Excel: confronti, &, + -, * /, ^, segno, %.
    fn expr(&mut self, min: u8) -> Result<Expr, Err> {
        self.depth += 1;
        if self.depth > 64 { return Err(Err::Syntax); }
        let mut l = self.unary()?;
        while let Some(&Tok::Op(o)) = self.peek() {
            let p = match o {
                "=" | "<>" | "<" | ">" | "<=" | ">=" => 1,
                "&" => 2,
                "+" | "-" => 3,
                "*" | "/" => 4,
                "^" => 5,
                _ => break,
            };
            if p < min { break; }
            self.i += 1;
            let r = self.expr(p + 1)?;
            l = Expr::Bin(o, Box::new(l), Box::new(r));
        }
        self.depth -= 1;
        Ok(l)
    }

    fn unary(&mut self) -> Result<Expr, Err> {
        let mut e = match self.next().ok_or(Err::Syntax)? {
            Tok::Op("-") => return Ok(Expr::Neg(Box::new(self.expr(6)?))),
            Tok::Op("+") => return self.expr(6),
            Tok::Num(v) => Expr::Num(v),
            Tok::Str(s) => Expr::Str(s.into()),
            Tok::Ref(r) => Expr::Ref(r),
            Tok::Err(e) => Expr::Err(e),
            Tok::Open => {
                let e = self.expr(1)?;
                if self.next() != Some(Tok::Close) { return Err(Err::Syntax); }
                e
            }
            // LibreOffice scrive VERO() e FALSO() come funzioni.
            Tok::Name(n) if n.eq_ignore_ascii_case("TRUE") || n.eq_ignore_ascii_case("FALSE") => {
                if self.peek() == Some(&Tok::Open) {
                    self.i += 1;
                    if self.next() != Some(Tok::Close) { return Err(Err::Syntax); }
                }
                Expr::Bool(n.eq_ignore_ascii_case("TRUE"))
            }
            Tok::Name(n) if self.peek() == Some(&Tok::Open) => {
                let f = func(&n).ok_or(Err::Name)?;
                self.i += 1;
                let mut args = Vec::new();
                if self.peek() == Some(&Tok::Close) {
                    self.i += 1;
                } else {
                    loop {
                        args.push(if matches!(self.peek(), Some(Tok::Sep | Tok::Close)) { Expr::Missing } else { self.expr(1)? });
                        match self.next() {
                            Some(Tok::Sep) => {}
                            Some(Tok::Close) => break,
                            _ => return Err(Err::Syntax),
                        }
                    }
                }
                Expr::Call(f, args)
            }
            Tok::Name(_) => return Err(Err::Name),
            _ => return Err(Err::Syntax),
        };
        while self.peek() == Some(&Tok::Op("%")) {
            self.i += 1;
            e = Expr::Pct(Box::new(e));
        }
        Ok(e)
    }
}

/// L'albero di una formula senza «=».
pub fn parse(s: &str) -> Expr {
    let Some(t) = lex(s) else { return Expr::Err(Err::Syntax) };
    let mut p = Parser { t: t.into_iter().map(|x| x.0).collect(), i: 0, depth: 0 };
    match p.expr(1) {
        Ok(e) if p.i == p.t.len() => e,
        Ok(_) => Expr::Err(Err::Syntax),
        Result::Err(e) => Expr::Err(e),
    }
}

/// Riscrive i riferimenti di una formula (con «=»); `None` diventa #REF!. Il resto resta com'è.
pub fn map_refs(f: &str, mut map: impl FnMut(Ref) -> Option<Ref>) -> String {
    let Some(body) = f.strip_prefix('=') else { return f.into() };
    let Some(t) = lex(body) else { return f.into() };
    let (mut o, mut at) = (String::from("="), 0);
    for (t, a, b) in t {
        if let Tok::Ref(r) = t {
            o.push_str(&body[at..a]);
            o.push_str(&map(r).map_or_else(|| "#REF!".into(), |r| r.text()));
            at = b;
        }
    }
    o.push_str(&body[at..]);
    o
}

/// Come quando si copia una cella: i riferimenti senza `$` si spostano di (dr, dc).
pub fn shift(f: &str, dr: i64, dc: i64) -> String {
    if (dr, dc) == (0, 0) { return f.into(); }
    map_refs(f, |mut r| {
        let mv = |e: &mut End| {
            if let (Some(v), false) = (e.row, e.abs_row) { e.row = Some(u32::try_from(v as i64 + dr).ok().filter(|&v| v < MAXR)?); }
            if let (Some(v), false) = (e.col, e.abs_col) { e.col = Some(u16::try_from(v as i64 + dc).ok().filter(|&v| v < MAXC)?); }
            Some(())
        };
        mv(&mut r.a)?;
        if let Some(b) = &mut r.b { mv(b)?; }
        Some(r)
    })
}

/// Da che forma a che forma: a schermo in italiano, scritta in italiano, o scritta in inglese.
#[derive(Clone, Copy, PartialEq)]
pub enum Dir {
    ToIt,
    FromIt,
    Tidy,
}

/// Tra la forma del file (`SUM(A1,1.5)`) e quella italiana (`SOMMA(A1;1,5)`), anche a metà della
/// scrittura: cambia solo nomi, separatori e decimali (e le maiuscole), mai dentro le virgolette.
pub fn translate(s: &str, dir: Dir) -> String {
    let (to_it, from_it) = (dir == Dir::ToIt, dir == Dir::FromIt);
    let (mut o, mut i, mut quoted) = (String::new(), 0, false);
    let b = s.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    while i < b.len() {
        let ch = s[i..].chars().next().unwrap_or(' ');
        if ch == '"' { quoted = !quoted; }
        if !quoted && (ch.is_ascii_alphabetic() || ch == '$' || ch == '\'') {
            if let Some((_, n)) = reference(&s[i..]) {
                let at = i + s[i..i + n].rfind('!').map_or(0, |k| k + 1);
                o.push_str(&s[i..at]);
                o.push_str(&s[at..i + n].to_ascii_uppercase());
                i += n;
                continue;
            }
            let n = b[i..].iter().take_while(|&&b| word_byte(b)).count().max(ch.len_utf8());
            let w = &s[i..i + n];
            let call = b.get(i + n) == Some(&b'(');
            let found = FUNCS.iter().find(|f| w.eq_ignore_ascii_case(if from_it { f.1 } else { f.0 })).filter(|_| call);
            let truth = [("TRUE", "VERO"), ("FALSE", "FALSO")].iter().find(|t| w.eq_ignore_ascii_case(if from_it { t.1 } else { t.0 }));
            match (found, truth) {
                (Some(f), _) => o.push_str(if to_it { f.1 } else { f.0 }),
                (None, Some(t)) => o.push_str(if to_it { t.1 } else { t.0 }),
                _ => o.push_str(w),
            }
            i += n;
            continue;
        }
        o.push(match ch {
            ',' if !quoted && to_it => ';',
            '.' if !quoted && to_it && i > 0 && digit(i - 1) => ',',
            ';' if !quoted => if to_it { ';' } else { ',' },
            ',' if !quoted && from_it => '.',
            c => c,
        });
        i += ch.len_utf8();
    }
    o
}
