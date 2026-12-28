//! Espressioni scritte come si dicono: `2+3×4`, `(1+2)(3+4)`, `2π`, `sin(30)`, `√16`, `5!`,
//! `200+10%`, `17 mod 5`, `5 km in mi`. Virgola o punto per i decimali; `×` `*` `x`, `÷` `/` `:`.
pub use crate::num::R;
use crate::num::*;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fail {
    Syntax,
    Div,
    Domain,
    Big,
    Unknown,
}

impl Fail {
    pub fn text(self) -> &'static str {
        match self {
            Fail::Syntax => "Espressione non valida",
            Fail::Div => "Divisione per zero",
            Fail::Domain => "Valore fuori dal campo della funzione",
            Fail::Big => "Numero troppo grande",
            Fail::Unknown => "Funzione o unità sconosciuta",
        }
    }
}

/// Quello che l'espressione può chiamare: angoli in radianti o gradi, `Ans` e la memoria.
#[derive(Clone, Copy)]
pub struct Env {
    pub rad: bool,
    pub ans: Dec,
}

/// Valore e, se il termine è solo «n%», quel n (serve a «200 + 10%»).
type T = Result<(Dec, Option<Dec>), Fail>;

/// Grandezze e unità: nomi (il primo si scrive), fattore verso la base, grandezza.
/// Temperature (4): base il kelvin, con le differenze fatte a parte.
pub(crate) const UNITS: &[(&str, f64, u8)] = &[
    ("mm", 0.001, 0), ("cm", 0.01, 0), ("m|metri|metro", 1.0, 0), ("km", 1000.0, 0),
    ("pollici|pollice|inch", 0.0254, 0), ("ft|piedi|piede|feet|foot", 0.3048, 0), ("yd|iarde|iarda|yard", 0.9144, 0),
    ("mi|miglia|miglio|mile|miles", 1609.344, 0),
    ("mg", 1e-6, 1), ("g|grammi|grammo", 1e-3, 1), ("kg", 1.0, 1), ("t|tonnellate", 1000.0, 1),
    ("oz|once|oncia", 0.028_349_523_125, 1), ("lb|libbre|libbra", 0.453_592_37, 1),
    ("ml", 1e-3, 2), ("cl", 1e-2, 2), ("l|litri|litro", 1.0, 2), ("gal|galloni|gallone", 3.785_411_784, 2),
    ("s|sec|secondi", 1.0, 3), ("min|minuti|minuto", 60.0, 3), ("h|ore|ora", 3600.0, 3), ("giorni|giorno", 86_400.0, 3),
    ("°c|c|celsius", 1.0, 4), ("°f|f|fahrenheit", 1.0, 4), ("k|kelvin", 1.0, 4),
    ("kmh", 1.0 / 3.6, 5), ("mph", 0.447_04, 5), ("nodi|kn", 0.514_444, 5),
    ("kb", 1e3, 6), ("mb", 1e6, 6), ("gb", 1e9, 6), ("tb", 1e12, 6),
    ("kib", 1024.0, 6), ("mib", 1_048_576.0, 6), ("gib", 1_073_741_824.0, 6),
    ("mq", 1.0, 7), ("kmq", 1e6, 7), ("ha|ettari|ettaro", 1e4, 7), ("acri|acro", 4_046.856_422_4, 7),
    ("kpa", 1.0, 8), ("bar", 100.0, 8), ("atm", 101.325, 8), ("psi", 6.894_757_293_168, 8),
    ("kj", 1.0, 9), ("kcal", 4.184, 9), ("kwh", 3600.0, 9),
];

/// Posto dell'unità `n` (minuscolo) nella tabella.
fn unit(n: &str) -> Option<usize> {
    UNITS.iter().position(|u| u.0.split('|').any(|x| x == n))
}

pub fn unit_name(i: usize) -> &'static str {
    UNITS[i].0.split('|').next().unwrap_or("")
}

fn convert(v: Dec, a: usize, b: usize) -> R {
    let (ua, ub) = (&UNITS[a], &UNITS[b]);
    if ua.2 != ub.2 {
        return Err(Fail::Domain);
    }
    if ua.2 != 4 {
        return v.mul(Dec::from_f64(ua.1, 15)?)?.div(Dec::from_f64(ub.1, 15)?);
    }
    let (zero, f32) = (Dec::from_f64(273.15, 15)?, Dec::int(32));
    let (five, nine) = (Dec::int(5), Dec::int(9));
    let k = match a {
        22 => v.add(zero)?,
        23 => v.sub(f32)?.mul(five)?.div(nine)?.add(zero)?,
        _ => v,
    };
    match b {
        22 => k.sub(zero),
        23 => k.sub(zero)?.mul(nine)?.div(five)?.add(f32),
        _ => Ok(k),
    }
}

struct P<'a> {
    s: &'a [char],
    i: usize,
    env: Env,
}

fn hundredth(v: Dec) -> R {
    v.div(Dec::int(100))
}

impl P<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i) == Some(&' ') {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.ws();
        self.s.get(self.i).copied()
    }

    /// Il carattere dopo `i`, saltando gli spazi.
    fn after(&self, mut i: usize) -> Option<char> {
        while self.s.get(i) == Some(&' ') {
            i += 1;
        }
        self.s.get(i).copied()
    }

    /// Parola intera (non seguita da una lettera) a partire da qui.
    fn word(&self, w: &str) -> bool {
        let n = w.chars().count();
        self.s.len() >= self.i + n && self.s[self.i..self.i + n].iter().copied().eq(w.chars()) && !self.s.get(self.i + n).is_some_and(|c| c.is_alphabetic())
    }

    fn expr(&mut self) -> R {
        let mut v = self.term()?.0;
        while let Some(c @ ('+' | '−' | '-')) = self.peek() {
            self.i += 1;
            let (r, pct) = self.term()?;
            let r = match pct {
                Some(p) => hundredth(v.mul(p)?)?,
                None => r,
            };
            v = if c == '+' { v.add(r)? } else { v.sub(r)? };
        }
        Ok(v)
    }

    fn term(&mut self) -> T {
        let (mut v, mut pct) = self.unary()?;
        while let Some(c) = self.peek() {
            let op = match c {
                '×' | '*' => 1,
                '÷' | '/' | ':' => 2,
                'x' | 'X' if self.after(self.i + 1).is_some_and(|d| d.is_ascii_digit() || matches!(d, '(' | '.' | ',' | 'π' | '√')) => 1,
                'm' if self.word("mod") => 3,
                c if c.is_ascii_digit() || matches!(c, '(' | '.' | ',' | 'π' | '√') || c.is_alphabetic() => 0,
                _ => break,
            };
            self.i += [1, 1, 1, 3][op.min(3)] * (op != 0) as usize;
            let r = self.unary()?.0;
            v = match op {
                2 => v.div(r)?,
                3 => v.sub(r.mul(v.div(r)?.floor())?)?,
                _ => v.mul(r)?,
            };
            pct = None;
        }
        Ok((v, pct))
    }

    fn unary(&mut self) -> T {
        match self.peek() {
            Some('−' | '-') => {
                self.i += 1;
                Ok((self.unary()?.0.neg(), None))
            }
            Some('+') => {
                self.i += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> T {
        let (b, pct) = self.postfix()?;
        if self.peek() != Some('^') {
            return Ok((b, pct));
        }
        self.i += 1;
        let e = self.unary()?.0;
        Ok((b.pow(e)?, None))
    }

    fn postfix(&mut self) -> T {
        let (mut v, mut pct) = (self.primary()?, None);
        while let Some(c) = self.peek() {
            match c {
                '!' => (v, pct) = (v.fact()?, None),
                '%' => (v, pct) = (hundredth(v)?, Some(v)),
                '²' => (v, pct) = (v.mul(v)?, None),
                '³' => (v, pct) = (v.mul(v)?.mul(v)?, None),
                _ => break,
            }
            self.i += 1;
        }
        Ok((v, pct))
    }

    /// Argomento di una funzione: fra parentesi, o il numero che segue (`√16`, `sin 30`).
    fn arg(&mut self) -> R {
        match self.peek() {
            Some('−' | '-') => {
                self.i += 1;
                Ok(self.arg()?.neg())
            }
            Some('(') => self.primary(),
            _ => Ok(self.postfix()?.0),
        }
    }

    fn primary(&mut self) -> R {
        match self.peek().ok_or(Fail::Syntax)? {
            '(' => {
                self.i += 1;
                let v = self.expr()?;
                if self.peek() != Some(')') {
                    return Err(Fail::Syntax);
                }
                self.i += 1;
                Ok(v)
            }
            '0'..='9' | '.' | ',' => self.number(),
            'π' => {
                self.i += 1;
                Dec::from_f64(PI, 17)
            }
            '√' => {
                self.i += 1;
                let a = self.arg()?;
                a.sqrt()
            }
            c if c.is_alphabetic() => self.ident(),
            _ => Err(Fail::Syntax),
        }
    }

    fn number(&mut self) -> R {
        let mut t = String::new();
        let mut dot = false;
        while let Some(&c) = self.s.get(self.i) {
            if c.is_ascii_digit() {
                t.push(c);
            } else if matches!(c, '.' | ',') && !dot {
                dot = true;
                t.push('.');
            } else {
                break;
            }
            self.i += 1;
        }
        // Esponente: 1,5E3, 2e-3 (se dopo la E non vengono cifre, la E è un'altra cosa).
        if matches!(self.s.get(self.i), Some('E' | 'e')) {
            let mut j = self.i + 1;
            let neg = matches!(self.s.get(j), Some('-' | '−'));
            if neg || self.s.get(j) == Some(&'+') {
                j += 1;
            }
            if self.s.get(j).is_some_and(|c| c.is_ascii_digit()) {
                t.push_str(if neg { "e-" } else { "e" });
                while let Some(c) = self.s.get(j).filter(|c| c.is_ascii_digit()) {
                    t.push(*c);
                    j += 1;
                }
                self.i = j;
            }
        }
        if !t.contains(|c: char| c.is_ascii_digit()) {
            return Err(Fail::Syntax);
        }
        if t.starts_with('.') {
            t.insert(0, '0');
        }
        if t.ends_with('.') {
            t.push('0');
        }
        Dec::parse(&t).ok_or(Fail::Big)
    }

    fn ident(&mut self) -> R {
        let start = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_alphabetic() && *c != 'π' && *c != '√') {
            self.i += 1;
        }
        let mut name: String = self.s[start..self.i].iter().flat_map(|c| c.to_lowercase()).collect();
        // log2(…) e log10(…): il numero fa parte del nome solo se subito dopo c'è la parentesi.
        if name == "log" {
            for n in ["10", "2"] {
                if self.s[self.i..].iter().copied().take(n.len() + 1).eq(n.chars().chain(['('])) {
                    name.push_str(n);
                    self.i += n.len();
                    break;
                }
            }
        }
        let rad = self.env.rad;
        match name.as_str() {
            "pi" => return Dec::from_f64(PI, 17),
            "e" => return Dec::from_f64(E, 17),
            "ans" => return Ok(self.env.ans),
            _ => {}
        }
        const KNOWN: [&str; 17] = ["sin", "cos", "tan", "asin", "acos", "atan", "ln", "log", "log10", "lg", "log2", "exp", "sqrt", "radice", "cbrt", "abs", "fact"];
        if !KNOWN.contains(&name.as_str()) {
            return Err(Fail::Unknown);
        }
        let a = self.arg()?;
        match name.as_str() {
            "sqrt" | "radice" => return a.sqrt(),
            "abs" => return Ok(a.abs()),
            "fact" => return a.fact(),
            _ => {}
        }
        let x = a.to_f64();
        let y = match name.as_str() {
            "sin" => sin(x, rad),
            "cos" => cos(x, rad),
            "tan" => tan(x, rad).ok_or(Fail::Domain)?,
            "asin" | "acos" if abs(x) > 1.0 => return Err(Fail::Domain),
            "asin" => angle(asin(x), rad),
            "acos" => angle(PI / 2.0 - asin(x), rad),
            "atan" => angle(atan(x), rad),
            "ln" | "log" | "log10" | "lg" | "log2" if x <= 0.0 => return Err(Fail::Domain),
            "ln" => ln(x),
            "log" | "log10" | "lg" => log10(x),
            "log2" => log2(x),
            "exp" => exp(x),
            _ => cbrt(x),
        };
        if abs(y) == f64::INFINITY {
            return Err(Fail::Big);
        }
        Dec::from_f64(y, 15)
    }
}

/// Valore di un'espressione; il testo è già senza il «in unità».
pub fn eval(s: &str, env: &Env) -> R {
    let cs: Vec<char> = s.chars().collect();
    let mut p = P { s: &cs, i: 0, env: *env };
    let v = p.expr()?;
    p.ws();
    if p.i != cs.len() {
        return Err(Fail::Syntax);
    }
    Ok(v)
}

/// Valore e unità (0 nessuna, altrimenti posto nella tabella più uno): `5 km in mi`.
pub fn evaluate(s: &str, env: &Env) -> Result<(Dec, usize), Fail> {
    let low: String = s.chars().flat_map(|c| c.to_lowercase()).collect();
    let Some(at) = low.find(" in ") else { return eval(s, env).map(|v| (v, 0)) };
    let (left, right) = (low[..at].trim_end(), low[at + 4..].trim());
    let Some(to) = unit(right) else { return Err(Fail::Unknown) };
    // L'unità di partenza è l'ultima parola di sinistra (anche «°C»).
    let cut = left.char_indices().rev().take_while(|(_, c)| c.is_alphabetic() || *c == '°').last().map_or(left.len(), |(i, _)| i);
    let from = unit(&left[cut..]).ok_or(Fail::Unknown)?;
    let num = left[..cut].trim();
    let v = if num.is_empty() { Dec::int(1) } else { eval(num, env)? };
    convert(v, from, to).map(|r| (r, to + 1))
}

/// Il testo pronto per il calcolo anche se è incompleto: via gli operatori in coda, parentesi
/// chiuse.
pub fn complete(s: &str) -> String {
    let mut t: String = s.trim_end().into();
    while t.ends_with(['+', '−', '-', '×', '÷', '*', '/', '^', ':', '(', ' ']) {
        t.pop();
    }
    let open = t.chars().filter(|c| *c == '(').count().saturating_sub(t.chars().filter(|c| *c == ')').count());
    t.extend(core::iter::repeat_n(')', open));
    t
}

/// Un numero e basta (anche negativo): non c'è niente da anticipare.
pub fn bare(s: &str) -> bool {
    s.trim_start_matches(['−', '-']).chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '.'))
}

/// Per Cerca: il risultato se il testo è proprio un calcolo (un'operazione, una funzione o una
/// conversione) e non una parola qualsiasi.
pub fn calcola(q: &str) -> Option<(Dec, usize)> {
    let q = q.trim();
    let op = q.contains(['+', '−', '-', '×', '÷', '*', '/', '^', '%', '!', '²', '³', ':', '(']) || q.contains(" in ") || q.chars().skip(1).any(|c| c == 'x');
    if !op || bare(q) {
        return None;
    }
    evaluate(q, &Env { rad: false, ans: Dec::ZERO }).ok()
}
