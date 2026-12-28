//! Calcolo delle formule. I valori si calcolano quando servono e si ricordano fino alla prossima
//! modifica; le dipendenze si percorrono con una pila nostra, così una catena di 100.000 celle non
//! sfonda quella del programma.

use crate::formula::{Expr, Ref, FUNCS};
use crate::{numfmt, Book, Err, Value, MAXC, MAXR};
use alloc::{collections::BTreeSet, format, rc::Rc, string::String, vec, vec::Vec};
use core::cmp::Ordering;
use libm::{floor, fabs, pow, sqrt};

type Key = (u16, u32, u16);

/// Un rettangolo di un foglio.
#[derive(Clone, Copy)]
struct Area {
    s: usize,
    r0: u32,
    c0: u16,
    r1: u32,
    c1: u16,
}

impl Area {
    fn rows(&self) -> u32 {
        self.r1 - self.r0 + 1
    }
    fn cols(&self) -> u32 {
        (self.c1 - self.c0) as u32 + 1
    }
}

enum Arg {
    One(Value),
    Many(Area),
}

fn rank(v: &Value) -> u8 {
    match v {
        Value::Empty => 0,
        Value::Num(_) => 1,
        Value::Text(_) => 2,
        Value::Bool(_) => 3,
        Value::Error(_) => 4,
    }
}

/// Numeri prima del testo, il testo senza badare alle maiuscole, come in Calc.
pub(crate) fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Empty, Value::Num(y)) => 0.0f64.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Num(x), Value::Empty) => x.partial_cmp(&0.0).unwrap_or(Ordering::Equal),
        (Value::Empty, Value::Text(y)) => "".cmp(y),
        (Value::Text(x), Value::Empty) => x.as_ref().cmp(""),
        _ => rank(a).cmp(&rank(b)),
    }
}

fn finite(v: f64) -> Value {
    if v.is_finite() { Value::Num(v) } else { Value::Error(Err::Num) }
}

fn num(v: &Value) -> Result<f64, Err> {
    match v {
        Value::Empty => Ok(0.0),
        Value::Num(n) => Ok(*n),
        Value::Bool(b) => Ok(*b as u8 as f64),
        Value::Text(t) => numfmt::parse(t, false, 2000).map(|x| x.0).ok_or(Err::Value),
        Value::Error(e) => Result::Err(*e),
    }
}

fn text(v: &Value) -> Result<Rc<str>, Err> {
    Ok(match v {
        Value::Empty => "".into(),
        Value::Num(n) => numfmt::general(*n).into(),
        Value::Text(t) => t.clone(),
        Value::Bool(b) => (if *b { "TRUE" } else { "FALSE" }).into(),
        Value::Error(e) => return Result::Err(*e),
    })
}

fn truth(v: &Value) -> Result<bool, Err> {
    match v {
        Value::Text(t) if t.eq_ignore_ascii_case("true") => Ok(true),
        Value::Text(t) if t.eq_ignore_ascii_case("false") => Ok(false),
        _ => Ok(num(v)? != 0.0),
    }
}

/// Testo con `*` e `?`, senza badare alle maiuscole.
fn wild(pat: &[char], s: &[char]) -> bool {
    let (mut p, mut i, mut star, mut mark) = (0, 0, None, 0);
    while i < s.len() {
        if p < pat.len() && (pat[p] == '?' || pat[p] == s[i]) && pat[p] != '*' {
            (p, i) = (p + 1, i + 1);
        } else if p < pat.len() && pat[p] == '*' {
            (star, mark, p) = (Some(p), i, p + 1);
        } else if let Some(k) = star {
            mark += 1;
            (p, i) = (k + 1, mark);
        } else {
            return false;
        }
    }
    pat[p..].iter().all(|&c| c == '*')
}

/// Il criterio di SOMMA.SE e simili: «>5», «<>x», «a*», 3.
fn matches(v: &Value, crit: &Value) -> bool {
    let Value::Text(c) = crit else { return *v != Value::Empty && compare(v, crit) == Ordering::Equal };
    let (op, rest) = ["<=", ">=", "<>", "<", ">", "="].iter().find_map(|o| c.strip_prefix(o).map(|r| (*o, r))).unwrap_or(("=", c));
    let want = numfmt::parse(rest, false, 2000).map(|x| Value::Num(x.0));
    let eq = match &want {
        Some(w) => matches!(v, Value::Num(_)) && compare(v, w) == Ordering::Equal,
        None => {
            let low = |s: &str| s.to_lowercase().chars().collect::<Vec<_>>();
            wild(&low(rest), &low(&text(v).unwrap_or_else(|_| "".into())))
        }
    };
    if op == "=" { return eq; }
    if op == "<>" { return !eq; }
    let w = want.unwrap_or_else(|| Value::Text(rest.into()));
    if rank(v) != rank(&w) { return false; }
    let o = compare(v, &w);
    match op {
        "<" => o == Ordering::Less,
        ">" => o == Ordering::Greater,
        "<=" => o != Ordering::Greater,
        _ => o != Ordering::Less,
    }
}

impl Book {
    fn area_of(&self, r: &Ref, here: usize) -> Result<Area, Err> {
        let s = match &r.sheet { Some(n) => self.sheet_index(n).ok_or(Err::Ref)?, None => here };
        let (r0, c0, r1, c1) = r.area();
        Ok(Area { s, r0, c0, r1, c1 })
    }

    /// Le celle scritte dentro un rettangolo, per righe: non si visitano quelle vuote.
    fn filled(&self, a: Area) -> impl Iterator<Item = (u32, u16)> + '_ {
        self.sheets[a.s].cells.range((a.r0, 0)..=(a.r1.min(MAXR - 1), MAXC - 1)).map(|(k, _)| *k).filter(move |k| (a.c0..=a.c1).contains(&k.1))
    }

    /// Il valore di una cella già calcolata (o che non è una formula).
    fn done(&self, k: Key) -> Option<Value> {
        let Some(cell) = self.sheets[k.0 as usize].cells.get(&(k.1, k.2)) else { return Some(Value::Empty) };
        if cell.expr.is_some() { return self.cache.borrow().get(&k).cloned(); }
        let t = &*cell.input;
        Some(if t.is_empty() {
            Value::Empty
        } else if cell.style.fmt.kind == crate::Kind::Text {
            Value::Text(t.into())
        } else if let Ok(v) = t.parse::<f64>() {
            // «007» resta un codice; «inf» e «nan» sono parole.
            if v.is_finite() && !(t.len() > 1 && t.starts_with('0') && t.bytes().all(|b| b.is_ascii_digit())) { Value::Num(v) } else { Value::Text(t.into()) }
        } else if t == "TRUE" || t == "FALSE" {
            Value::Bool(t == "TRUE")
        } else {
            Value::Text(t.into())
        })
    }

    /// Le formule non ancora calcolate da cui dipende `e`.
    fn needs(&self, e: &Expr, here: usize, out: &mut Vec<Key>) {
        match e {
            Expr::Ref(r) => {
                let Ok(a) = self.area_of(r, here) else { return };
                let cells = &self.sheets[a.s].cells;
                let mut want = |k: (u32, u16)| {
                    let key = (a.s as u16, k.0, k.1);
                    if cells.get(&k).is_some_and(|c| c.expr.is_some()) && !self.cache.borrow().contains_key(&key) { out.push(key); }
                };
                if r.b.is_none() { want((a.r0, a.c0)) } else { self.filled(a).for_each(want) }
            }
            Expr::Neg(x) | Expr::Pct(x) => self.needs(x, here, out),
            Expr::Bin(_, a, b) => {
                self.needs(a, here, out);
                self.needs(b, here, out);
            }
            Expr::Call(_, args) => args.iter().for_each(|a| self.needs(a, here, out)),
            _ => {}
        }
    }

    pub fn value(&self, s: usize, r: u32, c: u16) -> Value {
        if s >= self.sheets.len() { return Value::Empty; }
        let first = (s as u16, r, c);
        if let Some(v) = self.done(first) { return v; }
        let (mut stack, mut open, mut need) = (vec![first], BTreeSet::new(), Vec::new());
        while let Some(&k) = stack.last() {
            if self.cache.borrow().contains_key(&k) {
                stack.pop();
                continue;
            }
            let Some(e) = self.sheets[k.0 as usize].cells.get(&(k.1, k.2)).and_then(|c| c.expr.clone()) else {
                stack.pop();
                continue;
            };
            if open.insert(k) {
                need.clear();
                self.needs(&e, k.0 as usize, &mut need);
                if need.iter().any(|n| open.contains(n)) {
                    self.cache.borrow_mut().insert(k, Value::Error(Err::Circ));
                } else {
                    stack.extend_from_slice(&need);
                }
                continue;
            }
            let v = match self.eval(&e, k.0 as usize, (k.1, k.2)) {
                Value::Empty => Value::Num(0.0),
                v => v,
            };
            self.cache.borrow_mut().insert(k, v);
            stack.pop();
        }
        self.done(first).unwrap_or(Value::Error(Err::Circ))
    }

    /// Il valore di un argomento: un intervallo dove serve un valore solo prende la riga (o colonna) della formula.
    fn eval(&self, e: &Expr, here: usize, at: (u32, u16)) -> Value {
        match self.try_eval(e, here, at) {
            Ok(v) => v,
            Result::Err(e) => Value::Error(e),
        }
    }

    fn try_eval(&self, e: &Expr, here: usize, at: (u32, u16)) -> Result<Value, Err> {
        let v = |e: &Expr| self.eval(e, here, at);
        Ok(match e {
            Expr::Num(n) => Value::Num(*n),
            Expr::Str(s) => Value::Text(s.clone()),
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Err(e) => return Result::Err(*e),
            Expr::Missing => Value::Empty,
            Expr::Ref(r) => {
                let a = self.area_of(r, here)?;
                let (row, col) = if a.r0 == a.r1 && a.c0 == a.c1 {
                    (a.r0, a.c0)
                } else if a.c0 == a.c1 && (a.r0..=a.r1).contains(&at.0) {
                    (at.0, a.c0)
                } else if a.r0 == a.r1 && (a.c0..=a.c1).contains(&at.1) {
                    (a.r0, at.1)
                } else {
                    return Result::Err(Err::Value);
                };
                self.done((a.s as u16, row, col)).unwrap_or(Value::Error(Err::Circ))
            }
            Expr::Neg(x) => Value::Num(-num(&v(x))?),
            Expr::Pct(x) => Value::Num(num(&v(x))? / 100.0),
            Expr::Bin(op, a, b) => {
                let (a, b) = (v(a), v(b));
                for x in [&a, &b] {
                    if let Value::Error(e) = x { return Result::Err(*e); }
                }
                let cmp = |f: fn(Ordering) -> bool| Ok::<_, Err>(Value::Bool(f(compare(&a, &b))));
                match *op {
                    "=" => cmp(Ordering::is_eq)?,
                    "<>" => cmp(Ordering::is_ne)?,
                    "<" => cmp(Ordering::is_lt)?,
                    ">" => cmp(Ordering::is_gt)?,
                    "<=" => cmp(Ordering::is_le)?,
                    ">=" => cmp(Ordering::is_ge)?,
                    "&" => Value::Text(format!("{}{}", text(&a)?, text(&b)?).into()),
                    op => {
                        let (x, y) = (num(&a)?, num(&b)?);
                        finite(match op {
                            "+" => x + y,
                            "-" => x - y,
                            "*" => x * y,
                            "/" if y == 0.0 => return Result::Err(Err::Div),
                            "/" => x / y,
                            _ => pow(x, y),
                        })
                    }
                }
            }
            Expr::Call(f, args) => self.call(FUNCS[*f].0, args, here, at)?,
        })
    }

    fn arg(&self, e: &Expr, here: usize, at: (u32, u16)) -> Result<Arg, Err> {
        Ok(match e {
            Expr::Ref(r) => Arg::Many(self.area_of(r, here)?),
            e => Arg::One(self.eval(e, here, at)),
        })
    }

    fn item(&self, a: Area, r: u32, c: u32) -> Value {
        let (r, c) = (a.r0 + r, a.c0 as u32 + c);
        if r >= MAXR || c >= MAXC as u32 { return Value::Error(Err::Ref); }
        self.done((a.s as u16, r, c as u16)).unwrap_or(Value::Error(Err::Circ))
    }

    /// Ogni valore degli argomenti; `typed`: scritto nella formula e non preso da una cella.
    fn each(&self, args: &[Expr], here: usize, at: (u32, u16), mut f: impl FnMut(Value, bool) -> Result<(), Err>) -> Result<(), Err> {
        for e in args {
            match self.arg(e, here, at)? {
                Arg::One(v) => f(v, true)?,
                Arg::Many(a) => {
                    for k in self.filled(a) {
                        f(self.done((a.s as u16, k.0, k.1)).unwrap_or(Value::Error(Err::Circ)), false)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// I numeri degli argomenti: dalle celle solo quelli veri, come in Calc.
    fn numbers(&self, args: &[Expr], here: usize, at: (u32, u16)) -> Result<Vec<f64>, Err> {
        let mut o = Vec::new();
        self.each(args, here, at, |v, typed| {
            match v {
                Value::Num(n) => o.push(n),
                Value::Error(e) => return Result::Err(e),
                v if typed && v != Value::Empty => o.push(num(&v)?),
                _ => {}
            }
            Ok(())
        })?;
        Ok(o)
    }

    fn call(&self, name: &str, args: &[Expr], here: usize, at: (u32, u16)) -> Result<Value, Err> {
        let n = args.len();
        let v = |i: usize| -> Value { args.get(i).map_or(Value::Empty, |e| self.eval(e, here, at)) };
        let f = |i: usize| num(&v(i));
        let t = |i: usize| text(&v(i));
        let want = |lo: usize, hi: usize| if (lo..=hi).contains(&n) { Ok(()) } else { Result::Err(Err::Syntax) };
        let area = |i: usize| match args.get(i) {
            Some(Expr::Ref(r)) => self.area_of(r, here),
            _ => Result::Err(Err::Value),
        };
        let number = |x: f64| Ok(finite(x));
        let word = |s: &str| Ok(Value::Text(s.into()));
        let chars = |i: usize| t(i).map(|s| s.chars().collect::<Vec<char>>());
        let join = |c: &[char]| Ok(Value::Text(c.iter().collect::<String>().into()));
        match name {
            "SUM" => number(self.numbers(args, here, at)?.iter().sum()),
            "AVERAGE" => {
                let x = self.numbers(args, here, at)?;
                if x.is_empty() { return Result::Err(Err::Div); }
                number(x.iter().sum::<f64>() / x.len() as f64)
            }
            "MIN" => number(self.numbers(args, here, at)?.into_iter().reduce(f64::min).unwrap_or(0.0)),
            "MAX" => number(self.numbers(args, here, at)?.into_iter().reduce(f64::max).unwrap_or(0.0)),
            "PRODUCT" => number(self.numbers(args, here, at)?.iter().product()),
            "COUNT" | "COUNTA" => {
                let mut k = 0u32;
                let all = name == "COUNTA";
                self.each(args, here, at, |v, typed| {
                    k += match v { Value::Empty => 0, Value::Num(_) => 1, v => (all || typed && num(&v).is_ok()) as u32 };
                    Ok(())
                })?;
                number(k as f64)
            }
            "COUNTBLANK" => {
                want(1, 1)?;
                let a = area(0)?;
                let full = self.filled(a).filter(|k| !matches!(self.done((a.s as u16, k.0, k.1)), Some(Value::Empty))).count();
                number(a.rows() as f64 * a.cols() as f64 - full as f64)
            }
            "MEDIAN" | "STDEV" | "VAR" => {
                let mut x = self.numbers(args, here, at)?;
                if x.len() < 1 + (name != "MEDIAN") as usize { return Result::Err(Err::Div); }
                if name == "MEDIAN" {
                    x.sort_by(f64::total_cmp);
                    let m = x.len() / 2;
                    return number(if x.len() % 2 == 1 { x[m] } else { (x[m - 1] + x[m]) / 2.0 });
                }
                let avg = x.iter().sum::<f64>() / x.len() as f64;
                let var = x.iter().map(|v| (v - avg) * (v - avg)).sum::<f64>() / (x.len() - 1) as f64;
                number(if name == "VAR" { var } else { sqrt(var) })
            }
            "IF" => {
                want(2, 3)?;
                Ok(if truth(&v(0))? { v(1) } else if n == 3 { v(2) } else { Value::Bool(false) })
            }
            "IFERROR" => {
                want(2, 2)?;
                Ok(match v(0) { Value::Error(_) => v(1), x => x })
            }
            "AND" | "OR" => {
                let and = name == "AND";
                let (mut out, mut seen) = (and, false);
                self.each(args, here, at, |v, typed| {
                    if !typed && matches!(v, Value::Text(_) | Value::Empty) { return Ok(()); }
                    let b = truth(&v)?;
                    seen = true;
                    out = if and { out && b } else { out || b };
                    Ok(())
                })?;
                if seen { Ok(Value::Bool(out)) } else { Result::Err(Err::Value) }
            }
            "NOT" => {
                want(1, 1)?;
                Ok(Value::Bool(!truth(&v(0))?))
            }
            "ROUND" | "ROUNDUP" | "ROUNDDOWN" => {
                want(1, 2)?;
                let (x, d) = (f(0)?, f(1)? as i32);
                let p = pow(10.0, d.clamp(-300, 300) as f64);
                let y = fabs(x) * p;
                // Il margine copre gli errori del binario: 1,005 si arrotonda a 1,01.
                let eps = y * 4.0 * f64::EPSILON;
                let m = match name { "ROUND" => floor(y + 0.5 + eps), "ROUNDUP" => libm::ceil(y - eps), _ => floor(y + eps) };
                number(if x < 0.0 { -m / p } else { m / p })
            }
            "INT" => number(floor(f(0)?)),
            "ABS" => number(fabs(f(0)?)),
            "SQRT" => number(sqrt(f(0)?)),
            "POWER" => number(pow(f(0)?, f(1)?)),
            "MOD" => {
                let (x, y) = (f(0)?, f(1)?);
                if y == 0.0 { return Result::Err(Err::Div); }
                number(x - y * floor(x / y))
            }
            "PI" => number(core::f64::consts::PI),
            "SUMIF" | "COUNTIF" | "AVERAGEIF" => {
                want(2, 3)?;
                let a = area(0)?;
                let sum = if n == 3 { area(2)? } else { a };
                let crit = v(1);
                let (mut total, mut k, mut hit) = (0.0, 0u32, 0u32);
                for (r, c) in self.filled(a) {
                    let (dr, dc) = (r - a.r0, (c - a.c0) as u32);
                    if !matches(&self.item(a, dr, dc), &crit) { continue; }
                    hit += 1;
                    if let Value::Num(x) = self.item(sum, dr, dc) {
                        total += x;
                        k += 1;
                    }
                }
                match name {
                    "COUNTIF" => number(hit as f64),
                    "SUMIF" => number(total),
                    _ if k == 0 => Result::Err(Err::Div),
                    _ => number(total / k as f64),
                }
            }
            "VLOOKUP" | "HLOOKUP" => {
                want(3, 4)?;
                let (key, a, k) = (v(0), area(1)?, f(2)? as i64);
                let down = name == "VLOOKUP";
                let (along, across) = if down { (a.rows(), a.cols()) } else { (a.cols(), a.rows()) };
                if k < 1 || k > across as i64 { return Result::Err(Err::Ref); }
                let near = n < 4 || truth(&v(3))?;
                let i = self.lookup(a, down, along, &key, near as i8).ok_or(Err::NA)?;
                let k = k as u32 - 1;
                Ok(if down { self.item(a, i, k) } else { self.item(a, k, i) })
            }
            "MATCH" => {
                want(2, 3)?;
                let (key, a) = (v(0), area(1)?);
                let kind = if n < 3 { 1.0 } else { f(2)? };
                let down = a.cols() == 1;
                let along = if down { a.rows() } else { a.cols() };
                let i = self.lookup(a, down, along, &key, if kind > 0.0 { 1 } else if kind < 0.0 { -1 } else { 0 }).ok_or(Err::NA)?;
                number(i as f64 + 1.0)
            }
            "INDEX" => {
                want(2, 3)?;
                let a = area(0)?;
                let (mut r, mut c) = (f(1)? as i64, if n == 3 { f(2)? as i64 } else { 1 });
                if n == 2 && a.rows() == 1 { (r, c) = (1, r); }
                if r < 1 || c < 1 || r > a.rows() as i64 || c > a.cols() as i64 { return Result::Err(Err::Ref); }
                Ok(self.item(a, r as u32 - 1, c as u32 - 1))
            }
            "SUMPRODUCT" => {
                want(1, 30)?;
                let areas = (0..n).map(area).collect::<Result<Vec<_>, _>>()?;
                let a = areas[0];
                if areas.iter().any(|b| b.rows() != a.rows() || b.cols() != a.cols()) { return Result::Err(Err::Value); }
                let mut total = 0.0;
                for (r, c) in self.filled(a) {
                    let (dr, dc) = (r - a.r0, (c - a.c0) as u32);
                    total += areas.iter().map(|&b| match self.item(b, dr, dc) { Value::Num(x) => x, _ => 0.0 }).product::<f64>();
                }
                number(total)
            }
            "LEN" => number(t(0)?.chars().count() as f64),
            "LEFT" | "RIGHT" => {
                want(1, 2)?;
                let c = chars(0)?;
                let k = if n == 2 { f(1)? } else { 1.0 };
                if k < 0.0 { return Result::Err(Err::Value); }
                let k = (k as usize).min(c.len());
                join(if name == "LEFT" { &c[..k] } else { &c[c.len() - k..] })
            }
            "MID" => {
                want(3, 3)?;
                let (c, from, len) = (chars(0)?, f(1)?, f(2)?);
                if from < 1.0 || len < 0.0 { return Result::Err(Err::Value); }
                let a = (from as usize - 1).min(c.len());
                join(&c[a..a.saturating_add(len as usize).min(c.len())])
            }
            "UPPER" => word(&t(0)?.to_uppercase()),
            "LOWER" => word(&t(0)?.to_lowercase()),
            "TRIM" => word(&t(0)?.split_whitespace().collect::<Vec<_>>().join(" ")),
            "CONCATENATE" | "CONCAT" => {
                let mut o = String::new();
                self.each(args, here, at, |v, _| {
                    o.push_str(&text(&v)?);
                    if o.len() > crate::CELL_MAX { Result::Err(Err::Value) } else { Ok(()) }
                })?;
                word(&o)
            }
            "VALUE" => number(num(&v(0))?),
            "FIND" => {
                want(2, 3)?;
                let (needle, s) = (t(0)?, t(1)?);
                let from = if n == 3 { (f(2)? as usize).max(1) - 1 } else { 0 };
                let at = s.char_indices().nth(from).map_or(s.len(), |x| x.0);
                let p = s[at..].find(&*needle).ok_or(Err::Value)?;
                number((s[..at + p].chars().count() + 1) as f64)
            }
            "SUBSTITUTE" => {
                want(3, 4)?;
                let (s, old, new) = (t(0)?, t(1)?, t(2)?);
                if old.is_empty() { return Ok(Value::Text(s)); }
                if n < 4 { return word(&s.replace(&*old, &new)); }
                let k = f(3)? as usize;
                Ok(Value::Text(match s.match_indices(&*old).nth(k.checked_sub(1).ok_or(Err::Value)?) {
                    Some((i, _)) => format!("{}{}{}", &s[..i], new, &s[i + old.len()..]).into(),
                    None => s.clone(),
                }))
            }
            "TODAY" => number(floor(self.now)),
            "NOW" => number(self.now),
            "DATE" => {
                want(3, 3)?;
                let (y, m, d) = (f(0)?, f(1)?, f(2)?);
                if !(0.0..10000.0).contains(&y) || fabs(m) > 1e5 || fabs(d) > 1e6 { return Result::Err(Err::Num); }
                let y = if y < 1900.0 { y + 1900.0 } else { y };
                number(numfmt::serial(y as i64, m as i64, d as i64))
            }
            "YEAR" | "MONTH" | "DAY" | "WEEKDAY" => {
                let x = f(0)?;
                if fabs(x) > 3e6 { return Result::Err(Err::Num); }
                let (y, m, d) = numfmt::date_of(x);
                number(match name {
                    "YEAR" => y as f64,
                    "MONTH" => m as f64,
                    "DAY" => d as f64,
                    _ => {
                        // 1 = domenica (tipo 1), o 1 = lunedì (tipo 2).
                        let w = (floor(x) as i64 + 6).rem_euclid(7);
                        if n == 2 && f(1)? == 2.0 { ((w + 6) % 7 + 1) as f64 } else { (w + 1) as f64 }
                    }
                })
            }
            "PMT" => {
                want(3, 5)?;
                let (rate, periods, pv, fv, due) = (f(0)?, f(1)?, f(2)?, f(3)?, f(4)?);
                if periods == 0.0 { return Result::Err(Err::Div); }
                number(if rate == 0.0 {
                    -(pv + fv) / periods
                } else {
                    let g = pow(1.0 + rate, periods);
                    -rate * (pv * g + fv) / ((g - 1.0) * if due != 0.0 { 1.0 + rate } else { 1.0 })
                })
            }
            "RANK" => {
                want(2, 3)?;
                let (x, all) = (f(0)?, self.numbers(&args[1..2], here, at)?);
                let up = n == 3 && f(2)? != 0.0;
                if !all.contains(&x) { return Result::Err(Err::NA); }
                number((1 + all.iter().filter(|&&y| if up { y < x } else { y > x }).count()) as f64)
            }
            "LARGE" | "SMALL" => {
                want(2, 2)?;
                let mut x = self.numbers(&args[..1], here, at)?;
                x.sort_by(f64::total_cmp);
                if name == "LARGE" { x.reverse(); }
                let k = f(1)?;
                if k < 1.0 || k > x.len() as f64 { return Result::Err(Err::Num); }
                number(x[k as usize - 1])
            }
            _ => self.call_more(name, args, here, at),
        }
    }

    /// I criteri a coppie (area, criterio): le posizioni che li passano tutti, dentro la prima area.
    fn scelte(&self, args: &[Expr], here: usize, at: (u32, u16)) -> Result<Vec<(u32, u32)>, Err> {
        if args.len() < 2 || args.len() % 2 != 0 { return Result::Err(Err::Syntax); }
        let mut pairs = Vec::new();
        for p in args.chunks(2) {
            let Expr::Ref(r) = &p[0] else { return Result::Err(Err::Value) };
            pairs.push((self.area_of(r, here)?, self.eval(&p[1], here, at)));
        }
        let first = pairs[0].0;
        if pairs.iter().any(|p| p.0.rows() != first.rows() || p.0.cols() != first.cols()) { return Result::Err(Err::Value); }
        Ok(self.filled(first).map(|(r, c)| (r - first.r0, (c - first.c0) as u32)).filter(|&(r, c)| pairs.iter().all(|p| matches(&self.item(p.0, r, c), &p.1))).collect())
    }

    fn call_more(&self, name: &str, args: &[Expr], here: usize, at: (u32, u16)) -> Result<Value, Err> {
        let n = args.len();
        let v = |i: usize| -> Value { args.get(i).map_or(Value::Empty, |e| self.eval(e, here, at)) };
        let f = |i: usize| num(&v(i));
        let t = |i: usize| text(&v(i));
        let want = |lo: usize, hi: usize| if (lo..=hi).contains(&n) { Ok(()) } else { Result::Err(Err::Syntax) };
        let area = |i: usize| match args.get(i) {
            Some(Expr::Ref(r)) => self.area_of(r, here),
            _ => Result::Err(Err::Value),
        };
        let number = |x: f64| Ok(finite(x));
        let word = |s: String| if s.len() > crate::CELL_MAX { Result::Err(Err::Value) } else { Ok(Value::Text(s.into())) };
        let yes = |b: bool| Ok(Value::Bool(b));
        let date = |i: usize| f(i).and_then(|x| if (-700_000.0..3e6).contains(&x) { Ok(floor(x)) } else { Result::Err(Err::Num) });
        // Lunedì = 0.
        let weekday = |d: f64| (d as i64 + 5).rem_euclid(7);
        match name {
            "COUNTIFS" => number(self.scelte(args, here, at)?.len() as f64),
            "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => {
                if n < 3 { return Result::Err(Err::Syntax); }
                let a = area(0)?;
                let x: Vec<f64> = self.scelte(&args[1..], here, at)?.into_iter().filter_map(|(r, c)| match self.item(a, r, c) { Value::Num(x) => Some(x), _ => None }).collect();
                match name {
                    "SUMIFS" => number(x.iter().sum()),
                    "MAXIFS" => number(x.into_iter().reduce(f64::max).unwrap_or(0.0)),
                    "MINIFS" => number(x.into_iter().reduce(f64::min).unwrap_or(0.0)),
                    _ if x.is_empty() => Result::Err(Err::Div),
                    _ => number(x.iter().sum::<f64>() / x.len() as f64),
                }
            }
            "IFS" => {
                if n < 2 || n % 2 != 0 { return Result::Err(Err::Syntax); }
                for k in (0..n).step_by(2) {
                    if truth(&v(k))? { return Ok(v(k + 1)); }
                }
                Result::Err(Err::NA)
            }
            "IFNA" => {
                want(2, 2)?;
                Ok(match v(0) { Value::Error(Err::NA) => v(1), x => x })
            }
            "XLOOKUP" => {
                want(3, 6)?;
                let (key, a, b) = (v(0), area(1)?, area(2)?);
                let down = a.cols() == 1;
                let along = if down { a.rows() } else { a.cols() };
                // Modo 0 uguale, -1 il più vicino sotto, 1 sopra (elenco in ordine).
                let mode = if n > 4 { f(4)? } else { 0.0 };
                let found = self.lookup(a, down, along, &key, if mode < 0.0 { 1 } else if mode > 0.0 { -1 } else { 0 });
                match found {
                    Some(i) => Ok(if down { self.item(b, i, 0) } else { self.item(b, 0, i) }),
                    None if n > 3 => Ok(v(3)),
                    None => Result::Err(Err::NA),
                }
            }
            "SUBTOTAL" => {
                want(2, 30)?;
                let k = f(0)? as i64 % 100;
                let mut x = Vec::new();
                let mut full = 0u32;
                for i in 1..n {
                    let a = area(i)?;
                    for (r, c) in self.filled(a) {
                        let sheet = &self.sheets[a.s];
                        if sheet.extra.hidden.contains(&r) || sheet.cells.get(&(r, c)).is_some_and(|c| c.input.starts_with("=SUBTOTAL(")) { continue; }
                        match self.item(a, r - a.r0, (c - a.c0) as u32) {
                            Value::Num(v) => x.push(v),
                            Value::Error(e) => return Result::Err(e),
                            Value::Empty => continue,
                            _ => {}
                        }
                        full += 1;
                    }
                }
                let avg = x.iter().sum::<f64>() / x.len().max(1) as f64;
                let var = x.iter().map(|v| (v - avg) * (v - avg)).sum::<f64>() / (x.len().max(2) - 1) as f64;
                match k {
                    1 if x.is_empty() => Result::Err(Err::Div),
                    1 => number(avg),
                    2 => number(x.len() as f64),
                    3 => number(full as f64),
                    4 => number(x.into_iter().reduce(f64::max).unwrap_or(0.0)),
                    5 => number(x.into_iter().reduce(f64::min).unwrap_or(0.0)),
                    6 => number(x.iter().product()),
                    7 => number(sqrt(var)),
                    9 => number(x.iter().sum()),
                    10 => number(var),
                    _ => Result::Err(Err::Value),
                }
            }
            "TEXT" => {
                want(2, 2)?;
                // Anche i codici scritti in italiano: gg/mm/aaaa.
                let code = t(1)?.to_lowercase().replace('g', "d").replace('a', "y");
                word(numfmt::format(f(0)?, crate::file::fmt_of(0, Some(&code)), true))
            }
            "TEXTJOIN" => {
                if n < 3 { return Result::Err(Err::Syntax); }
                let (sep, skip) = (t(0)?, truth(&v(1))?);
                let mut parts: Vec<Rc<str>> = Vec::new();
                let mut len = 0;
                self.each(&args[2..], here, at, |v, _| {
                    let s = text(&v)?;
                    len += s.len();
                    if !(skip && s.is_empty()) { parts.push(s); }
                    if len > crate::CELL_MAX { Result::Err(Err::Value) } else { Ok(()) }
                })?;
                word(parts.join(&*sep))
            }
            "PROPER" => {
                let (s, mut o, mut start) = (t(0)?, String::new(), true);
                for c in s.chars() {
                    if start { o.extend(c.to_uppercase()); } else { o.extend(c.to_lowercase()); }
                    start = !c.is_alphabetic();
                }
                word(o)
            }
            "SEARCH" => {
                want(2, 3)?;
                let low = |s: Rc<str>| s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect::<String>();
                let (needle, s) = (low(t(0)?), low(t(1)?));
                let from = if n == 3 { (f(2)? as usize).max(1) - 1 } else { 0 };
                let at = s.char_indices().nth(from).map_or(s.len(), |x| x.0);
                // Coi jolly come Excel: il primo punto da cui il modello combacia.
                let p = if needle.contains(['*', '?']) {
                    let pat: Vec<char> = needle.chars().chain(['*']).collect();
                    let c: Vec<char> = s[at..].chars().take(2000).collect();
                    let k = (0..c.len()).find(|&k| wild(&pat, &c[k..])).ok_or(Err::Value)?;
                    s[at..].char_indices().nth(k).map_or(0, |x| x.0)
                } else {
                    s[at..].find(&needle).ok_or(Err::Value)?
                };
                number((s[..at + p].chars().count() + 1) as f64)
            }
            "REPLACE" => {
                want(4, 4)?;
                let (s, from, len, new) = (t(0)?, f(1)?, f(2)?, t(3)?);
                if from < 1.0 || len < 0.0 { return Result::Err(Err::Value); }
                let c: Vec<char> = s.chars().collect();
                let a = (from as usize - 1).min(c.len());
                let b = a.saturating_add(len as usize).min(c.len());
                word(c[..a].iter().chain(new.chars().collect::<Vec<_>>().iter()).chain(&c[b..]).collect())
            }
            "REPT" => {
                want(2, 2)?;
                let (s, k) = (t(0)?, f(1)?);
                if k < 0.0 || k * s.len() as f64 > crate::CELL_MAX as f64 { return Result::Err(Err::Value); }
                word(s.repeat(k as usize))
            }
            "EXACT" => yes(t(0)? == t(1)?),
            "ISBLANK" => yes(v(0) == Value::Empty),
            "ISNUMBER" => yes(matches!(v(0), Value::Num(_))),
            "ISTEXT" => yes(matches!(v(0), Value::Text(_))),
            "ISERROR" => yes(matches!(v(0), Value::Error(_))),
            "ROW" => number(if n == 0 { at.0 } else { area(0)?.r0 } as f64 + 1.0),
            "COLUMN" => number(if n == 0 { at.1 } else { area(0)?.c0 } as f64 + 1.0),
            "ROWS" => number(area(0)?.rows() as f64),
            "COLUMNS" => number(area(0)?.cols() as f64),
            "CHOOSE" => {
                let k = f(0)?;
                if k < 1.0 || k as usize >= n { return Result::Err(Err::Value); }
                Ok(v(k as usize))
            }
            "DAYS" => number(date(0)? - date(1)?),
            "EDATE" | "EOMONTH" => {
                want(2, 2)?;
                let (y, m, d) = numfmt::date_of(date(0)?);
                let m = m + f(1)?.clamp(-120_000.0, 120_000.0) as i64;
                let fine = numfmt::serial(y, m + 1, 1) - 1.0;
                number(if name == "EOMONTH" { fine } else { numfmt::serial(y, m, d).min(fine) })
            }
            "DATEDIF" => {
                want(3, 3)?;
                let (a, b) = (date(0)?, date(1)?);
                if a > b { return Result::Err(Err::Num); }
                let ((y0, m0, d0), (y1, m1, d1)) = (numfmt::date_of(a), numfmt::date_of(b));
                let months = (y1 - y0) * 12 + m1 - m0 - (d1 < d0) as i64;
                number(match &*t(2)?.to_uppercase() {
                    "Y" => (months / 12) as f64,
                    "M" => months as f64,
                    "D" => b - a,
                    "YM" => (months % 12) as f64,
                    "MD" => b - numfmt::serial(y0, m0 + months, d0),
                    _ => return Result::Err(Err::Value),
                })
            }
            "HOUR" | "MINUTE" | "SECOND" => {
                let x = f(0)?;
                let s = floor((x - floor(x)) * 86400.0 + 0.5) as u64 % 86400;
                number(match name { "HOUR" => s / 3600, "MINUTE" => s / 60 % 60, _ => s % 60 } as f64)
            }
            "TIME" => {
                want(3, 3)?;
                let s = f(0)? * 3600.0 + f(1)? * 60.0 + f(2)?;
                if s < 0.0 { return Result::Err(Err::Num); }
                number((s / 86400.0) - floor(s / 86400.0))
            }
            "NETWORKDAYS" | "WORKDAY" => {
                want(2, 3)?;
                let mut off = Vec::new();
                if n == 3 { off = self.numbers(&args[2..], here, at)?.into_iter().map(floor).collect(); }
                let work = |d: f64| weekday(d) < 5 && !off.contains(&d);
                let a = date(0)?;
                if name == "WORKDAY" {
                    let mut left = f(1)? as i64;
                    if left.abs() > 100_000 { return Result::Err(Err::Num); }
                    let (mut d, step) = (a, if left < 0 { -1.0 } else { 1.0 });
                    while left != 0 {
                        d += step;
                        if work(d) { left -= left.signum(); }
                    }
                    number(d)
                } else {
                    let b = date(1)?;
                    if fabs(b - a) > 200_000.0 { return Result::Err(Err::Num); }
                    let k = (a.min(b) as i64..=a.max(b) as i64).filter(|&d| work(d as f64)).count() as f64;
                    number(if a > b { -k } else { k })
                }
            }
            "TRUNC" => {
                want(1, 2)?;
                let p = pow(10.0, f(1)?.clamp(-300.0, 300.0));
                number(libm::trunc(f(0)? * p) / p)
            }
            "CEILING" | "FLOOR" => {
                want(1, 2)?;
                let (x, m) = (f(0)?, if n == 2 { fabs(f(1)?) } else { 1.0 });
                if m == 0.0 { return number(0.0); }
                number(if name == "CEILING" { libm::ceil(x / m - 1e-9) } else { floor(x / m + 1e-9) } * m)
            }
            "LN" => number(libm::log(f(0)?)),
            "LOG" => number(libm::log(f(0)?) / libm::log(if n == 2 { f(1)? } else { 10.0 })),
            "EXP" => number(libm::exp(f(0)?)),
            "MODE" => {
                let mut x = self.numbers(args, here, at)?;
                x.sort_by(f64::total_cmp);
                let mut best = (1usize, None);
                for g in x.chunk_by(|a, b| a == b) {
                    if g.len() > best.0 { best = (g.len(), Some(g[0])); }
                }
                best.1.map_or(Result::Err(Err::NA), number)
            }
            _ => Result::Err(Err::Name),
        }
    }

    /// Posizione di `key` lungo la prima colonna (o riga) di `a`. `near` 1: l'ultimo non più grande
    /// (elenco crescente), -1: l'ultimo non più piccolo (decrescente), 0: uguale.
    fn lookup(&self, a: Area, down: bool, along: u32, key: &Value, near: i8) -> Option<u32> {
        let used = self.sheets[a.s].used();
        let last = if down { used.0.checked_sub(a.r0)? } else { (used.1 as u32).checked_sub(a.c0 as u32)? };
        let mut best = None;
        for i in 0..along.min(last + 1) {
            let v = if down { self.item(a, i, 0) } else { self.item(a, 0, i) };
            if near == 0 {
                let hit = match key { Value::Text(_) => matches!(v, Value::Text(_)) && matches(&v, key), _ => rank(&v) == rank(key) && compare(&v, key).is_eq() };
                if hit { return Some(i); }
            } else if rank(&v) == rank(key) {
                let o = compare(&v, key);
                if o == Ordering::Equal || o == if near > 0 { Ordering::Less } else { Ordering::Greater } { best = Some(i); } else { break; }
            }
        }
        best
    }
}
